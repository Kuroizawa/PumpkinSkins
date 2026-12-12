//! Job driver for the pure core machines (plan C3, PARITY D7).
//!
//! A job owns one core state machine and one pending "io" slot: an event ready to be fed, a
//! request waiting for a free HTTP slot, a request in flight, or a wake-up time. The single
//! repeating task calls [`poll_jobs`] once per tick; nothing here ever blocks (rule R3).
//!
//! Completion is an enum ([`Kind`]) handled by [`crate::complete`], never a closure that
//! captures host handles (rule R2/R8).

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use pumpkin_plugin_api::Server;
use skins_core::connections::http::{HttpEvent, HttpRequest, HttpResponse, HttpStep};
use skins_core::connections::mojang::MojangSettings;
use skins_core::connections::recommendations::RecommendationsMachine;
use skins_core::connections::service_checker::{ServiceCheckResponse, ServiceCheckerMachine};
use skins_core::error::SkinsError;
use skins_core::model::{InputDataResult, MojangSkinDataResult, SkinProperty};
use skins_core::storage::{
    CacheUuidLookupMachine, FindOrCreateSkinDataMachine, FindSkinDataMachine, GetPlayerSkinMachine,
    GetSkinForPlayerMachine, PlayerStorageResult, StorageAdapter, StorageLog, UpdatePlayerSkinMachine,
};
use tracing::{debug, warn};
use uuid::Uuid;

use crate::boot::forward_logs;
use crate::http::{self, Poll};
use crate::state::{Core, state, with_core, with_jobs, with_marks};
use crate::util::{now_ms, now_secs};

/// Requests in flight at the same time (plan C2 default).
pub const MAX_CONCURRENT_HTTP: usize = http::DEFAULT_MAX_CONCURRENT;

/// What to do with the finished machine output (an enum, not a closure).
#[derive(Debug, Clone)]
pub enum Kind {
    /// Login resolution of a player (E1-E3).
    Login { uuid: Uuid, name: String },
    /// A command waiting for the answer of a job (`crate::commands`).
    Command { id: u64 },
    /// `skinsdebug refresh`: refresh the premium skin of the player from Mojang, then apply.
    DebugRefresh { target: Uuid },
    /// `skinsdebug http`: raw GET.
    DebugHttp { url: String },
    /// `apply_skin` of the plugin API: resolve, then apply the result (or the empty skin).
    IpcApply { uuid: Uuid },
    /// A job of the selftest.
    Selftest { name: &'static str },
    /// The recommendations feed (plan 05 A5): lives as long as the plugin.
    Recommendations,
    /// The update check (spec09 §1.8).
    UpdateCheck { cause: skins_core::update::UpdateCause },
}

/// State of a purge sweep.
pub struct PurgeJob {
    target_epoch_seconds: i64,
    cursor: Option<String>,
}

impl PurgeJob {
    #[must_use]
    pub const fn new(target_epoch_seconds: i64) -> Self {
        Self { target_epoch_seconds, cursor: None }
    }
}

/// Entries inspected per purge step.
const PURGE_STEP_ITEMS: usize = 200;

pub enum Machine {
    Find(Box<FindOrCreateSkinDataMachine>),
    Login(Box<GetSkinForPlayerMachine>),
    Update(Box<UpdatePlayerSkinMachine>),
    PlayerSkin(Box<GetPlayerSkinMachine>),
    FindSkin(Box<FindSkinDataMachine>),
    CacheUuid(Box<CacheUuidLookupMachine>),
    Status(Box<ServiceCheckerMachine>),
    /// `/sr purgeolddata`: bounded sweep steps, one per tick.
    Purge(PurgeJob),
    /// A single plain request (the request is taken on the first step).
    Raw(Option<HttpRequest>),
    /// `RecommendationsState.scheduleRecommendations` and its repeating fetch.
    Recs(Box<RecommendationsMachine>),
}

#[derive(Debug)]
pub enum Output {
    Find(Result<Option<InputDataResult>, SkinsError>),
    Login(Result<Option<PlayerStorageResult>, SkinsError>),
    Update(Result<Option<SkinProperty>, SkinsError>),
    PlayerSkin(Result<Option<MojangSkinDataResult>, SkinsError>),
    FindSkin(Option<InputDataResult>),
    CacheUuid(Result<Option<Uuid>, SkinsError>),
    Status(ServiceCheckResponse),
    Purge(bool),
    Raw(Result<HttpResponse, String>),
    /// The recommendations machine finished (fetching is disabled).
    Recs,
}

enum Io {
    /// Feed this event on the next step.
    Ready(HttpEvent),
    /// Waiting for a free HTTP slot.
    Queued(HttpRequest),
    /// Request in flight.
    Http(u64),
    /// Waiting for the clock (`HttpStep::WaitUntil`).
    Wait(i64),
}

pub struct Job {
    pub id: u64,
    pub kind: Kind,
    machine: Machine,
    io: Io,
    pub started_ms: i64,
}

/// The job table.
#[derive(Default)]
pub struct Jobs {
    list: Vec<Job>,
    /// In-flight request of the Mojang batch scheduler (C3).
    batch_http: Option<u64>,
}

impl Jobs {
    #[must_use]
    pub fn count(&self) -> usize {
        self.list.len()
    }

    /// Whether the recommendations feed job is alive.
    #[must_use]
    pub fn has_recommendations(&self) -> bool {
        self.list.iter().any(|j| matches!(j.kind, Kind::Recommendations))
    }

    pub fn clear(&mut self) {
        self.list.clear();
        self.batch_http = None;
    }
}

/// Add a job; the first step runs on the next tick.
pub fn spawn(kind: Kind, mut machine: Machine) -> u64 {
    mark_bedrock(&mut machine);
    let id = state().next_job_id.fetch_add(1, Ordering::Relaxed);
    let job = Job {
        id,
        kind,
        machine,
        io: Io::Ready(HttpEvent::Wake),
        started_ms: now_ms(),
    };
    with_jobs(|j| j.list.push(job));
    id
}

/// The Bedrock rule of the resolution chain for every caller (PARITY D15), like Java's check of
/// `FloodgateUtil.isFloodgateBedrockPlayer(uuid)` inside `getSkinForPlayer`: an online player by
/// what the login event saw, anybody else by the uuid hint.
fn mark_bedrock(machine: &mut Machine) {
    if let Machine::Login(m) = machine {
        let uuid = m.uuid();
        let known = with_marks(|mk| mk.bedrock.get(&uuid).copied());
        let bedrock = known
            .unwrap_or_else(|| skins_core::platform::looks_like_bedrock(uuid, m.player_name()));
        if bedrock {
            m.set_bedrock(true);
        }
    }
}

/// Add a job and run its first step at once (the stored-skin path of the login must not wait a
/// tick, E2). The first step is cheap: storage reads and, at most, starting a request.
pub async fn spawn_now(server: &Server, kind: Kind, mut machine: Machine) {
    mark_bedrock(&mut machine);
    let id = state().next_job_id.fetch_add(1, Ordering::Relaxed);
    let started_ms = now_ms();
    let mut job = Job {
        id,
        kind,
        machine,
        io: Io::Ready(HttpEvent::Wake),
        started_ms,
    };
    match advance(&mut job, Instant::now() + Duration::from_millis(3)) {
        Some(out) => crate::complete::on_complete(server, job.kind, out, started_ms).await,
        None => with_jobs(|j| j.list.push(job)),
    }
}

enum Stepped {
    Request(HttpRequest),
    Wait(i64),
    Done(Output),
}

fn from_step<T>(step: HttpStep<T>, wrap: impl FnOnce(T) -> Output) -> Stepped {
    match step {
        HttpStep::Request(r) => Stepped::Request(r),
        HttpStep::WaitUntil { wake_at_ms } => Stepped::Wait(wake_at_ms),
        HttpStep::Done(v) => Stepped::Done(wrap(v)),
    }
}

/// Step one machine under the core lock (pure code and small file I/O only).
fn step_machine(
    core: &mut Core,
    machine: &mut Machine,
    event: HttpEvent,
    logs: &mut Vec<StorageLog>,
) -> Stepped {
    let secs = now_secs();
    let ms = now_ms();
    let Core {
        cfg,
        adapter,
        recommendations,
        backoff,
        limiter,
        metrics,
        rng,
        mojang,
        mineskin,
        user_agent,
        ..
    } = core;
    let stepped = match machine {
        Machine::Find(m) => {
            let step = m.step(
                event,
                adapter,
                &cfg.storage,
                recommendations,
                mojang,
                backoff,
                mineskin,
                limiter,
                metrics,
                secs,
                ms,
            );
            logs.append(&mut m.take_logs());
            from_step(step, Output::Find)
        }
        Machine::Login(m) => {
            let step = m.step(
                event,
                adapter,
                &cfg.storage,
                &cfg.login,
                recommendations,
                mojang,
                backoff,
                mineskin,
                limiter,
                metrics,
                rng,
                secs,
                ms,
            );
            logs.append(&mut m.take_logs());
            from_step(step, Output::Login)
        }
        Machine::Update(m) => {
            let step = m.step(event, adapter, &cfg.storage, mojang, metrics, secs);
            logs.append(&mut m.take_logs());
            from_step(step, Output::Update)
        }
        Machine::PlayerSkin(m) => {
            let step = m.step(event, adapter, &cfg.storage, mojang, backoff, metrics, secs, ms);
            logs.append(&mut m.take_logs());
            from_step(step, Output::PlayerSkin)
        }
        Machine::FindSkin(m) => {
            let step = m.step(event, adapter, &cfg.storage, mojang, backoff, metrics, secs, ms);
            logs.append(&mut m.take_logs());
            from_step(step, Output::FindSkin)
        }
        Machine::CacheUuid(m) => {
            let step = m.step(event, adapter, &cfg.storage, mojang, backoff, metrics, secs, ms);
            logs.append(&mut m.take_logs());
            from_step(step, Output::CacheUuid)
        }
        Machine::Status(m) => {
            let step = m.step(event, mojang, backoff, metrics, ms);
            from_step(step, Output::Status)
        }
        Machine::Purge(p) => {
            adapter.set_now_secs(secs);
            match adapter.purge_stored_old_skins_step(
                p.target_epoch_seconds,
                p.cursor.as_deref(),
                PURGE_STEP_ITEMS,
            ) {
                Ok(r) => match r.next_cursor {
                    None => Stepped::Done(Output::Purge(true)),
                    Some(next) => {
                        p.cursor = Some(next);
                        Stepped::Wait(ms.saturating_add(1))
                    }
                },
                Err(_) => Stepped::Done(Output::Purge(false)),
            }
        }
        Machine::Recs(m) => {
            let step = m.step(
                event,
                recommendations,
                adapter.fs_mut(),
                cfg.api.fetch_recommended_skins,
                cfg.advanced.no_connections,
                user_agent,
                rng,
                ms,
            );
            logs.append(&mut m.take_logs());
            from_step(step, |()| Output::Recs)
        }
        Machine::Raw(request) => match event {
            HttpEvent::Wake => match request.take() {
                Some(r) => Stepped::Request(r),
                None => Stepped::Done(Output::Raw(Err("request already consumed".to_string()))),
            },
            HttpEvent::Response(resp) => Stepped::Done(Output::Raw(Ok(resp))),
            HttpEvent::TransportError(e) => Stepped::Done(Output::Raw(Err(e))),
        },
    };
    logs.append(&mut adapter.take_logs());
    stepped
}

/// Advance one job as far as it can go without waiting. Returns the finished output.
fn advance(job: &mut Job, deadline: Instant) -> Option<Output> {
    // Bounded number of immediate transitions per call (R4).
    for _ in 0..6 {
        let io = std::mem::replace(&mut job.io, Io::Wait(i64::MAX));
        match io {
            Io::Wait(until) => {
                if now_ms() >= until {
                    job.io = Io::Ready(HttpEvent::Wake);
                    continue;
                }
                job.io = Io::Wait(until);
                return None;
            }
            Io::Http(id) => match http::poll(id) {
                Poll::Pending => {
                    job.io = Io::Http(id);
                    return None;
                }
                Poll::Done(Ok(resp)) => job.io = Io::Ready(HttpEvent::Response(resp)),
                Poll::Done(Err(e)) => job.io = Io::Ready(HttpEvent::TransportError(e)),
            },
            Io::Queued(req) => {
                if http::active_count() >= MAX_CONCURRENT_HTTP {
                    job.io = Io::Queued(req);
                    return None;
                }
                match http::start(&req) {
                    Ok(id) => job.io = Io::Http(id),
                    Err(e) => job.io = Io::Ready(HttpEvent::TransportError(e)),
                }
            }
            Io::Ready(event) => {
                let mut logs = Vec::new();
                let stepped = with_core(|core| step_machine(core, &mut job.machine, event, &mut logs));
                forward_logs(logs);
                match stepped {
                    None => {
                        // Start-up did not finish: the machine cannot run.
                        return Some(failed_output(&job.machine));
                    }
                    Some(Stepped::Done(out)) => return Some(out),
                    Some(Stepped::Request(req)) => job.io = Io::Queued(req),
                    Some(Stepped::Wait(at)) => job.io = Io::Wait(at),
                }
            }
        }
        if Instant::now() >= deadline {
            return None;
        }
    }
    None
}

fn failed_output(machine: &Machine) -> Output {
    let err = || SkinsError::data_request("PumpkinSkins is not initialised");
    match machine {
        Machine::Find(_) => Output::Find(Err(err())),
        Machine::Login(_) => Output::Login(Err(err())),
        Machine::Update(_) => Output::Update(Err(err())),
        Machine::PlayerSkin(_) => Output::PlayerSkin(Err(err())),
        Machine::FindSkin(_) => Output::FindSkin(None),
        Machine::CacheUuid(_) => Output::CacheUuid(Err(err())),
        Machine::Status(_) => Output::Status(ServiceCheckResponse { results: Vec::new() }),
        Machine::Purge(_) => Output::Purge(false),
        Machine::Raw(_) => Output::Raw(Err("PumpkinSkins is not initialised".to_string())),
        Machine::Recs(_) => Output::Recs,
    }
}

/// Drive every job once (called from the tick). `budget` bounds the time spent.
pub async fn poll_jobs(server: &Server, budget: Duration) {
    let start = Instant::now();
    let deadline = start + budget;
    let mut batch: Vec<Job> = with_jobs(|j| std::mem::take(&mut j.list));
    if !batch.is_empty() {
        let mut unprocessed: Vec<Job> = Vec::new();
        let mut processed: Vec<Job> = Vec::new();
        let mut finished: Vec<(u64, Kind, Output, i64)> = Vec::new();
        for mut job in batch.drain(..) {
            if Instant::now() >= deadline {
                unprocessed.push(job);
                continue;
            }
            match advance(&mut job, deadline) {
                Some(out) => finished.push((job.id, job.kind, out, job.started_ms)),
                None => processed.push(job),
            }
        }
        // Rotate so jobs skipped for lack of budget go first next tick.
        unprocessed.append(&mut processed);
        with_jobs(|j| {
            let newly = std::mem::take(&mut j.list);
            j.list = unprocessed;
            j.list.extend(newly);
        });
        for (id, kind, out, started_ms) in finished {
            debug!("job {id} finished after {} ms: {:?}", now_ms().saturating_sub(started_ms), kind);
            crate::complete::on_complete(server, kind, out, started_ms).await;
        }
    }
    drive_batch();
}

/// Drive the Mojang batch scheduler owned by the plugin state (C3).
fn drive_batch() {
    let in_flight = with_jobs(|j| j.batch_http);
    if let Some(id) = in_flight {
        match http::poll(id) {
            Poll::Pending => return,
            Poll::Done(result) => {
                with_jobs(|j| j.batch_http = None);
                let completions = with_core(|core| {
                    let ms = now_ms();
                    match result {
                        Ok(resp) => core.batch.on_response(&resp, &mut core.backoff, &mut core.metrics, ms),
                        Err(e) => core.batch.on_transport_error(e),
                    }
                })
                .unwrap_or_default();
                for c in completions {
                    debug!("batch ticket {:?} completed: {:?}", c.ticket, c.result.is_ok());
                }
            }
        }
        return;
    }
    let queued = with_core(|core| core.batch.queued_len() > 0).unwrap_or(false);
    if !queued {
        return;
    }
    let out = with_core(|core| {
        let settings: MojangSettings = core.mojang.clone();
        let window = core.cfg.api.mojang_batch_window_seconds;
        core.batch.poll(&settings, window, &mut core.backoff, now_ms())
    });
    let Some(out) = out else { return };
    for c in out.completions {
        debug!("batch ticket {:?} completed early: {:?}", c.ticket, c.result.is_ok());
    }
    if let Some(req) = out.request {
        match http::start(&req) {
            Ok(id) => with_jobs(|j| j.batch_http = Some(id)),
            Err(e) => {
                warn!("Mojang batch request could not start: {e}");
                let _ = with_core(|core| core.batch.on_transport_error(e));
            }
        }
    }
}

/// Stop the login resolution job of `uuid` (and abort its request, if one is in flight).
pub fn cancel_login(uuid: Uuid) {
    let removed: Vec<Job> = with_jobs(|j| {
        let (gone, keep): (Vec<Job>, Vec<Job>) = std::mem::take(&mut j.list)
            .into_iter()
            .partition(|job| matches!(&job.kind, Kind::Login { uuid: u, .. } if *u == uuid));
        j.list = keep;
        gone
    });
    for job in removed {
        if let Io::Http(id) = job.io {
            http::cancel(id);
        }
    }
}

/// Plugin unload: drop every job and abort the HTTP requests.
pub fn shutdown() {
    with_jobs(Jobs::clear);
    http::cancel_all();
}
