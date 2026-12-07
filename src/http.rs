//! Non-blocking `wasi:http` driver (plan C2, feasibility §6.3, PARITY D7).
//!
//! `start` builds the request, hands it to `outgoing_handler::handle` and returns at once;
//! `poll` is called from the single repeating task and advances exactly one request by a bounded
//! amount of work (never blocks, never `pollable.block()`). Resources are dropped child before
//! parent on every path. No lock is ever held across a `wasi` call (rule R2): the client lives
//! in a `thread_local` (the guest is single-threaded) and is only touched from the tick task.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use skins_core::connections::http::{HttpMethod, HttpRequest, HttpResponse};
use wasi::http::outgoing_handler;
use wasi::http::types::{
    Fields, FutureIncomingResponse, IncomingBody, IncomingResponse, Method, OutgoingBody,
    OutgoingRequest, RequestOptions, Scheme,
};
use wasi::io::poll::Pollable;
use wasi::io::streams::{InputStream, OutputStream, StreamError};

/// Hard cap of a response body (plan C2).
pub const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
/// Default number of concurrent requests (plan C2).
pub const DEFAULT_MAX_CONCURRENT: usize = 8;
/// Bytes read from one body stream per `poll` call.
const READ_CHUNK: u64 = 64 * 1024;
/// Maximum bytes read per request and tick, so one big body cannot eat the tick budget.
const READ_PER_POLL: usize = 256 * 1024;

/// Result of one `poll` call.
#[derive(Debug)]
pub enum Poll {
    Pending,
    Done(Result<HttpResponse, String>),
}

enum Phase {
    /// Request body still being written (streams are children of `body`: stream drops first).
    Sending {
        stream: Option<OutputStream>,
        body: Option<OutgoingBody>,
        data: Vec<u8>,
        offset: usize,
        future: FutureIncomingResponse,
    },
    /// The pollable is a child of the future: it is declared (and so dropped) first. In
    /// wasmtime-wasi-http the future only turns ready when its pollable is polled, so
    /// `future.get()` alone never completes.
    Waiting {
        pollable: Pollable,
        future: FutureIncomingResponse,
    },
    Reading {
        stream: Option<InputStream>,
        body: Option<IncomingBody>,
        response: Option<IncomingResponse>,
        status: u16,
        headers: Vec<(String, String)>,
        buf: Vec<u8>,
    },
}

struct Active {
    id: u64,
    deadline: Instant,
    phase: Phase,
}

/// The set of in-flight requests.
pub struct HttpClient {
    next_id: u64,
    active: Vec<Active>,
}

thread_local! {
    static CLIENT: RefCell<HttpClient> = const { RefCell::new(HttpClient { next_id: 1, active: Vec::new() }) };
}

fn with_client<R>(f: impl FnOnce(&mut HttpClient) -> R) -> R {
    CLIENT.with(|c| f(&mut c.borrow_mut()))
}

thread_local! {
    /// Test-only loopback host map (see `load_hostmap`): `(host, port)`.
    static HOSTMAP: RefCell<Vec<(String, u16)>> = const { RefCell::new(Vec::new()) };
}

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
    HOSTMAP.with(|h| *h.borrow_mut() = map);
}

fn mapped_port(host: &str) -> Option<u16> {
    HOSTMAP.with(|h| h.borrow().iter().find(|(n, _)| n.eq_ignore_ascii_case(host)).map(|(_, p)| *p))
}

/// Number of requests in flight.
#[must_use]
pub fn active_count() -> usize {
    with_client(|c| c.active.len())
}

/// Start a request. Never blocks. Returns the request id used with [`poll`].
pub fn start(req: &HttpRequest) -> Result<u64, String> {
    with_client(|c| c.start(req))
}

/// Advance one request by a bounded amount of work.
pub fn poll(id: u64) -> Poll {
    with_client(|c| c.poll(id))
}

/// Abort one request (its resources are dropped child before parent).
pub fn cancel(id: u64) {
    with_client(|c| c.active.retain(|a| a.id != id));
}

/// Abort everything (plugin unload).
pub fn cancel_all() {
    with_client(|c| c.active.clear());
}

fn map_method(m: HttpMethod) -> Method {
    match m {
        HttpMethod::Get => Method::Get,
        HttpMethod::Post => Method::Post,
        HttpMethod::Put => Method::Put,
        HttpMethod::Delete => Method::Delete,
    }
}

fn nanos(ms: u32) -> u64 {
    u64::from(ms).saturating_mul(1_000_000)
}

impl HttpClient {
    fn start(&mut self, req: &HttpRequest) -> Result<u64, String> {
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
        let request = OutgoingRequest::new(headers);
        request
            .set_method(&map_method(req.method))
            .map_err(|()| "cannot set method".to_string())?;
        request
            .set_scheme(Some(if mapped.is_some() { &Scheme::Http } else { &Scheme::Https }))
            .map_err(|()| "cannot set scheme".to_string())?;
        request
            .set_authority(Some(&authority))
            .map_err(|()| "cannot set authority".to_string())?;
        request
            .set_path_with_query(Some(&path))
            .map_err(|()| "cannot set path".to_string())?;

        let options = RequestOptions::new();
        let t = nanos(req.timeout_ms);
        // A host that does not support a timeout reports an error; the own deadline still applies.
        let _ = options.set_connect_timeout(Some(t));
        let _ = options.set_first_byte_timeout(Some(t));
        let _ = options.set_between_bytes_timeout(Some(t));

        let body_data = req.body.as_ref().map(|b| b.clone().into_bytes());
        let (body, stream) = if body_data.is_some() {
            let body = request.body().map_err(|()| "cannot open request body".to_string())?;
            let stream = body.write().map_err(|()| "cannot open body stream".to_string())?;
            (Some(body), Some(stream))
        } else {
            (None, None)
        };

        let future = outgoing_handler::handle(request, Some(options))
            .map_err(|e| format!("request rejected: {e:?}"))?;

        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let deadline = Instant::now() + Duration::from_millis(u64::from(req.timeout_ms));
        let phase = match body_data {
            Some(data) => Phase::Sending {
                stream,
                body,
                data,
                offset: 0,
                future,
            },
            None => {
                let pollable = future.subscribe();
                Phase::Waiting { pollable, future }
            }
        };
        self.active.push(Active { id, deadline, phase });
        Ok(id)
    }

    fn poll(&mut self, id: u64) -> Poll {
        let Some(pos) = self.active.iter().position(|a| a.id == id) else {
            return Poll::Done(Err("unknown request".to_string()));
        };
        let result = match self.active.get_mut(pos) {
            Some(active) => advance(active),
            None => return Poll::Done(Err("unknown request".to_string())),
        };
        match result {
            Poll::Pending => Poll::Pending,
            done @ Poll::Done(_) => {
                // Dropping the entry drops its resources (children first by field order).
                self.active.remove(pos);
                done
            }
        }
    }
}

/// Advance one request. EVERY path hands the phase back to `active.phase` before it returns, so
/// the resources are always dropped by the field order of [`Phase`] (child before parent). Letting
/// the destructured locals drop instead would release them in reverse order and trap the guest
/// with "resource has children" (found by the HTTP failure matrix, plan 06 C3).
fn advance(active: &mut Active) -> Poll {
    if Instant::now() >= active.deadline {
        return Poll::Done(Err("request timed out".to_string()));
    }
    let phase = std::mem::replace(
        &mut active.phase,
        Phase::Reading {
            stream: None,
            body: None,
            response: None,
            status: 0,
            headers: Vec::new(),
            buf: Vec::new(),
        },
    );
    let (next, poll) = step(phase);
    active.phase = next;
    poll
}

fn step(phase: Phase) -> (Phase, Poll) {
    match phase {
        Phase::Sending {
            stream,
            mut body,
            data,
            mut offset,
            future,
        } => {
            let mut failure: Option<String> = None;
            if let Some(out) = stream.as_ref() {
                loop {
                    let remaining = data.len().saturating_sub(offset);
                    if remaining == 0 {
                        break;
                    }
                    let permitted = match out.check_write() {
                        Ok(n) => usize::try_from(n).unwrap_or(usize::MAX),
                        Err(e) => {
                            failure = Some(format!("request body write failed: {e:?}"));
                            break;
                        }
                    };
                    if permitted == 0 {
                        break;
                    }
                    let take = remaining.min(permitted).min(64 * 1024);
                    let Some(chunk) = data.get(offset..offset.saturating_add(take)) else {
                        failure = Some("request body slice out of range".to_string());
                        break;
                    };
                    if let Err(e) = out.write(chunk) {
                        failure = Some(format!("request body write failed: {e:?}"));
                        break;
                    }
                    offset = offset.saturating_add(take);
                }
            }
            if let Some(msg) = failure {
                return (Phase::Sending { stream, body, data, offset, future }, Poll::Done(Err(msg)));
            }
            if offset >= data.len() {
                // Child stream first, then finish the body.
                let mut stream = stream;
                drop(stream.take());
                if let Some(b) = body.take()
                    && let Err(e) = OutgoingBody::finish(b, None)
                {
                    return (
                        Phase::Sending { stream: None, body: None, data, offset, future },
                        Poll::Done(Err(format!("request body finish failed: {e:?}"))),
                    );
                }
                let pollable = future.subscribe();
                (Phase::Waiting { pollable, future }, Poll::Pending)
            } else {
                (Phase::Sending { stream, body, data, offset, future }, Poll::Pending)
            }
        }
        Phase::Waiting { pollable, future } => match if pollable.ready() { future.get() } else { None } {
            None => (Phase::Waiting { pollable, future }, Poll::Pending),
            Some(Err(())) => (
                Phase::Waiting { pollable, future },
                Poll::Done(Err("response future already consumed".to_string())),
            ),
            Some(Ok(Err(code))) => (
                Phase::Waiting { pollable, future },
                Poll::Done(Err(format!("transport error: {code:?}"))),
            ),
            Some(Ok(Ok(response))) => {
                let status = response.status();
                let headers = response
                    .headers()
                    .entries()
                    .into_iter()
                    .map(|(k, v)| (k, String::from_utf8_lossy(&v).into_owned()))
                    .collect();
                let Ok(body) = response.consume() else {
                    return (
                        Phase::Reading { stream: None, body: None, response: Some(response), status, headers, buf: Vec::new() },
                        Poll::Done(Err("cannot consume response body".to_string())),
                    );
                };
                let Ok(stream) = body.stream() else {
                    return (
                        Phase::Reading { stream: None, body: Some(body), response: Some(response), status, headers, buf: Vec::new() },
                        Poll::Done(Err("cannot open response stream".to_string())),
                    );
                };
                // The pollable is a child of the future: drop it first.
                drop(pollable);
                drop(future);
                (
                    Phase::Reading {
                        stream: Some(stream),
                        body: Some(body),
                        response: Some(response),
                        status,
                        headers,
                        buf: Vec::new(),
                    },
                    Poll::Pending,
                )
            }
        },
        Phase::Reading {
            mut stream,
            mut body,
            mut response,
            status,
            headers,
            mut buf,
        } => {
            let mut read_now = 0usize;
            let mut closed = false;
            let mut failure: Option<String> = None;
            if let Some(input) = stream.as_ref() {
                loop {
                    if read_now >= READ_PER_POLL {
                        break;
                    }
                    match input.read(READ_CHUNK) {
                        Ok(bytes) => {
                            if bytes.is_empty() {
                                break;
                            }
                            read_now = read_now.saturating_add(bytes.len());
                            if buf.len().saturating_add(bytes.len()) > MAX_RESPONSE_BYTES {
                                failure = Some("response too large".to_string());
                                break;
                            }
                            buf.extend_from_slice(&bytes);
                        }
                        Err(StreamError::Closed) => {
                            closed = true;
                            break;
                        }
                        Err(StreamError::LastOperationFailed(e)) => {
                            failure = Some(format!("response read failed: {}", e.to_debug_string()));
                            break;
                        }
                    }
                }
            }
            if let Some(msg) = failure {
                return (
                    Phase::Reading { stream, body, response, status, headers, buf: Vec::new() },
                    Poll::Done(Err(msg)),
                );
            }
            if closed {
                drop(stream.take());
                if let Some(b) = body.take() {
                    drop(IncomingBody::finish(b));
                }
                drop(response.take());
                let text = String::from_utf8_lossy(&buf).into_owned();
                return (
                    Phase::Reading { stream: None, body: None, response: None, status, headers: Vec::new(), buf: Vec::new() },
                    Poll::Done(Ok(HttpResponse::new(status, text, headers))),
                );
            }
            (Phase::Reading { stream, body, response, status, headers, buf }, Poll::Pending)
        }
    }
}
