//! Non-blocking `wasi:http@0.3.0` driver (plan C2, feasibility §6.3, PARITY D7; API v0.2 since
//! 1.1.0, `docs/port/research/api-v0.2-migration.md` §2).
//!
//! The host's single plugin permit is held across every `.await` of a guest call, so no handler
//! may wait for the network. `start` builds the request and hands it to a future spawned with
//! `wit_bindgen::spawn_local`: that future runs inside the component-model task of the export that
//! started it, after the export returned (and released the permit). It only does `wasi:http` I/O
//! and stores the outcome in a static table; `poll` (called from the single repeating task) only
//! reads that table. Not a `thread_local!`: on `wasm32-wasip3` every async export call runs in its
//! own task context and sees a fresh thread-local (verified by a smoke run: a request started in
//! one tick was gone in the next). Every request carries its own deadline (a clock race inside the future),
//! so a spawned future always ends and the server's stop never waits for it.

use std::collections::HashMap;
use std::future::Future;
use std::pin::pin;
use std::sync::Mutex;
use std::task::Poll as TaskPoll;
use std::time::{Duration, Instant};

use skins_core::connections::http::{HttpMethod, HttpRequest, HttpResponse};
use futures::future::{AbortHandle, abortable};

mod io {
    wit_bindgen::generate!({
        path: "wit",
        world: "host-io",
        generate_all,
    });
}

use io::wasi::clocks::monotonic_clock;
use io::wasi::http::client;
use io::wasi::http::types::{ErrorCode, Fields, Method, Request, RequestOptions, Response, Scheme, Trailers};

/// Hard cap of a response body (plan C2).
pub const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
/// Default number of concurrent requests (plan C2).
pub const DEFAULT_MAX_CONCURRENT: usize = 8;
/// Bytes asked for per stream read.
const READ_CHUNK: usize = 64 * 1024;
/// Extra time the tick grants a request past its own deadline before it gives up on it.
const POLL_GRACE: Duration = Duration::from_secs(2);

/// Result of one `poll` call.
#[derive(Debug)]
pub enum Poll {
    Pending,
    Done(Result<HttpResponse, String>),
}

struct Slot {
    deadline: Instant,
    result: Option<Result<HttpResponse, String>>,
    /// Cancels the spawned future (`JoinHandle` is not `Send`, so it cannot live in the static
    /// table; dropping it detaches the task, it does not cancel it).
    abort: AbortHandle,
}

/// The set of in-flight requests.
pub struct HttpClient {
    next_id: u64,
    slots: HashMap<u64, Slot>,
}

static CLIENT: Mutex<Option<HttpClient>> = Mutex::new(None);

/// The only access to the table. The closure makes no host call and never awaits.
fn with_client<R>(f: impl FnOnce(&mut HttpClient) -> R) -> R {
    let mut guard = CLIENT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    f(guard.get_or_insert_with(|| HttpClient { next_id: 1, slots: HashMap::new() }))
}

/// Test-only loopback host map (see `load_hostmap`): `(host, port)`.
static HOSTMAP: Mutex<Vec<(String, u16)>> = Mutex::new(Vec::new());

/// Name of the fixture file that switches the host map on. It only ever exists in test data
/// folders (the bot harness copies it there); a production data folder never has it.
pub const HOSTMAP_FILE: &str = "DEBUG-HTTP-HOSTMAP-TEST-ONLY.txt";

/// Parse the host map file: one `host=port` per line, `#` comments. Only loopback is ever
/// contacted: a mapped host is sent as plain HTTP to `127.0.0.1:<port>` with the path
/// `/<host>/<original path>`, so a local stub can tell the providers apart.
#[must_use]
pub fn parse_hostmap(text: &str) -> Vec<(String, u16)> {
    text.lines()
        .filter_map(|l| {
            let l = l.trim();
            if l.is_empty() || l.starts_with('#') {
                return None;
            }
            let (host, port) = l.split_once('=')?;
            Some((host.trim().to_ascii_lowercase(), port.trim().parse::<u16>().ok()?))
        })
        .collect()
}

/// Install the host map. An empty list turns the feature off (the default).
pub fn set_hostmap(map: Vec<(String, u16)>) {
    *HOSTMAP.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = map;
}

fn mapped_port(host: &str) -> Option<u16> {
    HOSTMAP
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(host))
        .map(|(_, p)| *p)
}

/// Number of requests in flight.
#[must_use]
pub fn active_count() -> usize {
    with_client(|c| c.slots.values().filter(|s| s.result.is_none()).count())
}

/// Start a request. Never blocks. Returns the request id used with [`poll`].
///
/// Must be called from inside a plugin callback (the spawned future joins that callback's task).
pub fn start(req: &HttpRequest) -> Result<u64, String> {
    let built = build(req)?;
    let timeout = Duration::from_millis(u64::from(req.timeout_ms));
    let id = with_client(|c| c.next_id);
    let (task, abort) = abortable(async move {
        let outcome = with_deadline(timeout, run(built)).await;
        with_client(|c| {
            if let Some(slot) = c.slots.get_mut(&id) {
                slot.result = Some(outcome);
            }
        });
    });
    with_client(|c| {
        c.next_id = id.saturating_add(1);
        c.slots.insert(
            id,
            Slot { deadline: Instant::now() + timeout, result: None, abort },
        );
    });
    // Detached: the result goes into the table, the slot keeps the abort handle.
    drop(wit_bindgen::spawn_local(async move {
        let _ = task.await;
    }));
    Ok(id)
}

/// Look at one request; finished requests are handed out once.
pub fn poll(id: u64) -> Poll {
    let now = Instant::now();
    let (outcome, stale) = with_client(|c| {
        let Some(slot) = c.slots.get(&id) else {
            return (Some(Err("unknown request".to_string())), None);
        };
        if slot.result.is_some() {
            let result = c.slots.remove(&id).and_then(|s| s.result);
            return (result, None);
        }
        if now >= slot.deadline + POLL_GRACE {
            // The future's own deadline should have ended it: give up and cancel it.
            let abort = c.slots.remove(&id).map(|s| s.abort);
            return (Some(Err("request timed out".to_string())), abort);
        }
        (None, None)
    });
    if let Some(abort) = stale {
        abort.abort();
    }
    match outcome {
        Some(result) => Poll::Done(result),
        None => Poll::Pending,
    }
}

/// Abort one request.
pub fn cancel(id: u64) {
    if let Some(abort) = with_client(|c| c.slots.remove(&id).map(|s| s.abort)) {
        abort.abort();
    }
}

/// Abort everything (plugin unload).
pub fn cancel_all() {
    let aborts: Vec<AbortHandle> = with_client(|c| c.slots.drain().map(|(_, s)| s.abort).collect());
    for abort in aborts {
        abort.abort();
    }
}

fn map_method(m: HttpMethod) -> Method {
    match m {
        HttpMethod::Get => Method::Get,
        HttpMethod::Post => Method::Post,
        HttpMethod::Put => Method::Put,
        HttpMethod::Delete => Method::Delete,
    }
}

fn nanos(d: Duration) -> u64 {
    u64::try_from(d.as_nanos()).unwrap_or(u64::MAX)
}

/// A request ready to send: the resource and its body bytes.
struct Built {
    request: Request,
    body: Option<(wit_bindgen::StreamWriter<u8>, Vec<u8>)>,
}

/// Build the `wasi:http` request (sync host calls only).
fn build(req: &HttpRequest) -> Result<Built, String> {
    let url = url::Url::parse(&req.url).map_err(|e| format!("invalid URL: {e}"))?;
    if url.scheme() != "https" {
        return Err("only https is supported".to_string());
    }
    let host = url.host_str().ok_or_else(|| "URL has no host".to_string())?;
    let mapped = mapped_port(host);
    let authority = match (mapped, url.port()) {
        (Some(port), _) => format!("127.0.0.1:{port}"),
        (None, Some(p)) => format!("{host}:{p}"),
        (None, None) => host.to_string(),
    };
    let mut path = match mapped {
        Some(_) => format!("/{host}{}", url.path()),
        None => url.path().to_string(),
    };
    if let Some(q) = url.query() {
        path.push('?');
        path.push_str(q);
    }

    let entries: Vec<(String, Vec<u8>)> = req
        .headers
        .iter()
        .map(|(k, v)| (k.clone(), v.clone().into_bytes()))
        .collect();
    let headers = Fields::from_list(&entries).map_err(|e| format!("invalid headers: {e:?}"))?;

    let options = RequestOptions::new();
    let t = nanos(Duration::from_millis(u64::from(req.timeout_ms)));
    // A host that does not support a timeout reports an error; the own deadline still applies.
    let _ = options.set_connect_timeout(Some(t));
    let _ = options.set_first_byte_timeout(Some(t));
    let _ = options.set_between_bytes_timeout(Some(t));

    let (contents, body) = match req.body.as_ref() {
        Some(b) => {
            let (writer, reader) = io::wit_stream::new::<u8>();
            (Some(reader), Some((writer, b.clone().into_bytes())))
        }
        None => (None, None),
    };
    // No trailers: the writer is dropped, which hands the reader its default.
    let (trailers_w, trailers_r) =
        io::wit_future::new::<Result<Option<Trailers>, ErrorCode>>(|| Ok(None));
    drop(trailers_w);
    let (request, _transmitted) = Request::new(headers, contents, trailers_r, Some(options));
    request
        .set_method(&map_method(req.method))
        .map_err(|()| "cannot set method".to_string())?;
    request
        .set_scheme(Some(&if mapped.is_some() { Scheme::Http } else { Scheme::Https }))
        .map_err(|()| "cannot set scheme".to_string())?;
    request
        .set_authority(Some(&authority))
        .map_err(|()| "cannot set authority".to_string())?;
    request
        .set_path_with_query(Some(&path))
        .map_err(|()| "cannot set path".to_string())?;
    Ok(Built { request, body })
}

/// Race `work` against a timer of `timeout`.
async fn with_deadline(
    timeout: Duration,
    work: impl Future<Output = Result<HttpResponse, String>>,
) -> Result<HttpResponse, String> {
    let mut work = pin!(work);
    let mut timer = pin!(monotonic_clock::wait_for(nanos(timeout)));
    std::future::poll_fn(|cx| {
        if let TaskPoll::Ready(r) = work.as_mut().poll(cx) {
            return TaskPoll::Ready(r);
        }
        if timer.as_mut().poll(cx).is_ready() {
            return TaskPoll::Ready(Err("request timed out".to_string()));
        }
        TaskPoll::Pending
    })
    .await
}

/// Send the request, write its body alongside, read the whole response (capped).
async fn run(built: Built) -> Result<HttpResponse, String> {
    let Built { request, body } = built;
    let send = client::send(request);
    let response = match body {
        None => send.await,
        Some((mut writer, data)) => {
            // The body is written while the request is being sent (the host reads it then).
            let mut send = pin!(send);
            let mut write = pin!(async move {
                let rest = writer.write_all(data).await;
                drop(writer);
                rest.is_empty()
            });
            let mut written: Option<bool> = None;
            std::future::poll_fn(|cx| {
                if written.is_none()
                    && let TaskPoll::Ready(ok) = write.as_mut().poll(cx)
                {
                    written = Some(ok);
                }
                send.as_mut().poll(cx)
            })
            .await
        }
    };
    let response = response.map_err(|e| format!("transport error: {e:?}"))?;
    read_response(response).await
}

async fn read_response(response: Response) -> Result<HttpResponse, String> {
    let status = response.get_status_code();
    let headers: Vec<(String, String)> = response
        .get_headers()
        .copy_all()
        .into_iter()
        .map(|(k, v)| (k, String::from_utf8_lossy(&v).into_owned()))
        .collect();
    let (done_w, done_r) = io::wit_future::new::<Result<(), ErrorCode>>(|| Ok(()));
    let (mut stream, trailers) = Response::consume_body(response, done_r);
    let mut buf: Vec<u8> = Vec::new();
    loop {
        let (result, chunk) = stream.read(Vec::with_capacity(READ_CHUNK)).await;
        if buf.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
            drop(done_w);
            return Err("response too large".to_string());
        }
        buf.extend_from_slice(&chunk);
        match result {
            wit_bindgen::StreamResult::Complete(_) => {}
            wit_bindgen::StreamResult::Dropped | wit_bindgen::StreamResult::Cancelled => break,
        }
    }
    drop(done_w);
    // The end of the stream alone does not mean the body is complete: a body cut short (fewer
    // bytes than its Content-Length, a dropped connection) is reported through the trailers
    // future. It is a transport error, as it was on wasi:http 0.2 (the lookup retries it).
    if let Err(e) = trailers.await {
        return Err(format!("response body failed: {e:?}"));
    }
    let text = String::from_utf8_lossy(&buf).into_owned();
    Ok(HttpResponse::new(status, text, headers))
}
