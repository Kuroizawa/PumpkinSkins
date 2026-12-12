//! Global plugin state (plan A1): one `static STATE: OnceLock<State>` with fine-grained mutexes.
//!
//! Rule R2: a guard obtained from any accessor here is never kept across a host call or a `wasi`
//! call; accessors take closures that must not call the host.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64};
use std::sync::{Mutex, MutexGuard, OnceLock};

use skins_core::config::Config;
use skins_core::connections::mineskin::{MineSkinLimiter, MineSkinSettings};
use skins_core::connections::mojang::MojangSettings;
use skins_core::connections::recommendations::RecommendationsState;
use skins_core::connections::{MetricsCounter, MojangBatchScheduler, SplitMix64};
use skins_core::messages::LocaleRepository;
use skins_core::refresh::{LoginPhase, TransferMark, Trip};
use skins_core::storage::FileAdapter;
use skins_core::utils::RateLimitBackoff;
use uuid::Uuid;

use crate::fsx::RealFs;
use crate::jobs::Jobs;
use crate::tick::Sched;

/// Everything the pure machines of `skins-core` need, behind one mutex.
///
/// It is only held for the duration of a machine step or a storage access (pure code plus small
/// file I/O), never across a host call.
pub struct Core {
    pub cfg: Config,
    pub adapter: FileAdapter<RealFs>,
    pub recommendations: RecommendationsState,
    pub backoff: RateLimitBackoff,
    pub limiter: MineSkinLimiter,
    pub metrics: MetricsCounter,
    pub batch: MojangBatchScheduler,
    pub rng: SplitMix64,
    pub mojang: MojangSettings,
    pub mineskin: MineSkinSettings,
    pub user_agent: String,
}

/// Per-player runtime marks (rule R8: ids only, never handles).
#[derive(Default)]
pub struct Marks {
    pub login: HashMap<Uuid, LoginPhase>,
    pub transfers: HashMap<Uuid, TransferMark>,
    /// Players transferred for a skin lately (tick until which they are not transferred again).
    pub transferred: HashMap<Uuid, u64>,
    pub trips: HashMap<Uuid, Trip>,
    /// Trips of players who left mid-trip: where to send them when they come back.
    pub lost: HashMap<Uuid, Trip>,
    /// Tick at which the login resolution of a player started (stale entries are dropped).
    pub login_ts: HashMap<Uuid, u64>,
    /// The skins GUI each player has open (forgotten on close, quit and unload).
    pub guis: HashMap<Uuid, crate::gui::Open>,
    /// Menus opened for a player through this plugin, counted (wrapping at 100): a delayed close
    /// closes only the menu whose click queued it (`Later::CloseGui`).
    pub gui_opens: HashMap<Uuid, u32>,
    /// Players that logged in without online properties and still await the offline-mode warning
    /// (`OfflineModeWarningService.pendingWarnings`).
    pub pending_warnings: HashSet<Uuid>,
    /// Online players and whether they are Bedrock players (`as_bedrock()` at the login event;
    /// PARITY D15). Players not in here are judged by `skins_core::platform::looks_like_bedrock`.
    pub bedrock: HashMap<Uuid, bool>,
    /// Counters for `skinsdebug info` and the experiments.
    pub round_trips_done: u64,
    pub transfers_done: u64,
}

pub struct State {
    pub core: Mutex<Option<Core>>,
    pub locales: Mutex<Option<LocaleRepository>>,
    pub jobs: Mutex<Jobs>,
    pub marks: Mutex<Marks>,
    pub sched: Mutex<Sched>,
    /// Name of the limbo world while it exists.
    pub limbo: Mutex<Option<String>>,
    /// The plugin data folder (WASI preopen path).
    pub data_dir: Mutex<String>,
    pub tick_task: AtomicU32,
    pub next_job_id: AtomicU64,
    pub shutting_down: AtomicBool,
    /// Proxy backend mode (`server.proxyMode`, decided once at start; plan 06 D2).
    pub proxy_mode: AtomicBool,
}

static STATE: OnceLock<State> = OnceLock::new();

pub fn state() -> &'static State {
    STATE.get_or_init(|| State {
        core: Mutex::new(None),
        locales: Mutex::new(None),
        jobs: Mutex::new(Jobs::default()),
        marks: Mutex::new(Marks::default()),
        sched: Mutex::new(Sched::default()),
        limbo: Mutex::new(None),
        data_dir: Mutex::new(String::new()),
        tick_task: AtomicU32::new(u32::MAX),
        next_job_id: AtomicU64::new(1),
        shutting_down: AtomicBool::new(false),
        proxy_mode: AtomicBool::new(false),
    })
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Run `f` on the core when it is initialised (`None` when start-up did not get that far).
pub fn with_core<R>(f: impl FnOnce(&mut Core) -> R) -> Option<R> {
    let mut guard = lock(&state().core);
    guard.as_mut().map(f)
}

pub fn with_locales<R>(f: impl FnOnce(&LocaleRepository) -> R) -> Option<R> {
    let guard = lock(&state().locales);
    guard.as_ref().map(f)
}

pub fn with_jobs<R>(f: impl FnOnce(&mut Jobs) -> R) -> R {
    f(&mut lock(&state().jobs))
}

pub fn with_marks<R>(f: impl FnOnce(&mut Marks) -> R) -> R {
    f(&mut lock(&state().marks))
}

pub fn with_sched<R>(f: impl FnOnce(&mut Sched) -> R) -> R {
    f(&mut lock(&state().sched))
}

#[must_use]
pub fn limbo_name() -> Option<String> {
    lock(&state().limbo).clone()
}

pub fn set_limbo_name(name: Option<String>) {
    *lock(&state().limbo) = name;
}

/// The plugin data folder.
#[must_use]
pub fn data_dir() -> String {
    lock(&state().data_dir).clone()
}

pub fn set_data_dir(dir: &str) {
    *lock(&state().data_dir) = dir.to_string();
}

/// Is this server a backend behind a proxy (decided at start, never changed by a reload)?
#[must_use]
pub fn is_proxy_mode() -> bool {
    state().proxy_mode.load(std::sync::atomic::Ordering::Relaxed)
}
