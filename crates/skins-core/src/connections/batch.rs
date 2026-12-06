//! Pure Mojang batch UUID lookup scheduler over an injected clock (spec03 §5, Plan C3).
//!
//! Fixes the three documented concurrency/data-corruption bugs in Java's `MojangBatchAPI`
//! (spec03 §12 Quirks 2–4, PARITY D14):
//! 1. **Batch overflow (> 10 names)**: only pops at most `DEFAULT_BATCH_SIZE` (10) names per
//!    HTTP request, leaving names 11+ queued for the next batch instead of completing them
//!    as `None` ("does not exist") and polluting the UUID cache.
//! 2. **Lost wake-up**: completing a batch clears `in_flight` while preserving any remaining
//!    queued names so `next_dispatch_at_ms` / `poll_batch` immediately schedules the next
//!    chunk instead of stranding callers until the 1-minute timeout.
//! 3. **Non-atomic dedupe & stale timed-out futures**: pending lookup entries own a single
//!    waiter list keyed by lowercase name (no duplicate queue entries, no overwritten futures),
//!    and `expire_timed_out` evicts timed-out waiters and cleans up empty entries.

use std::collections::{HashMap, VecDeque};

use uuid::Uuid;

use crate::connections::http::{HttpRequest, HttpResponse};
use crate::connections::mojang::{
    MojangSettings, build_mojang_batch_request, parse_mojang_batch_uuid_response,
};
use crate::connections::{MetricsCounter, Service};
use crate::error::SkinsError;
use crate::utils::RateLimitBackoff;
use crate::validation::invalid_minecraft_username;

/// Maximum names per Mojang bulk lookup request (`MojangBatchAPI.DEFAULT_BATCH_SIZE`).
pub const DEFAULT_BATCH_SIZE: usize = 10;

/// Per-caller timeout matching `batchAPI.getUUID(name).get(1, MINUTES)` (spec03 §4.4).
pub const CALLER_TIMEOUT_MS: i64 = 60_000;

/// Opaque ticket returned when a caller enqueues a username into [`MojangBatchScheduler`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BatchTicket(pub u64);

/// Immediate outcome of [`MojangBatchScheduler::enqueue`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnqueueResult {
    /// Username failed `invalid_minecraft_username`; caller should treat as `Ok(None)`.
    InvalidUsername,
    /// Caller is registered and will be resolved when its batch finishes or times out.
    Queued(BatchTicket),
}

/// Completion delivered back to a caller for a [`BatchTicket`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchCompletion {
    pub ticket: BatchTicket,
    pub result: Result<Option<Uuid>, SkinsError>,
}

/// Output of [`MojangBatchScheduler::poll`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchPollOutput {
    /// Any tickets that completed immediately (e.g. timed out, rate-limited, or `no_connections`).
    pub completions: Vec<BatchCompletion>,
    /// Optional HTTP request the driver must dispatch now.
    pub request: Option<HttpRequest>,
}

#[derive(Debug, Clone)]
struct Waiter {
    ticket: BatchTicket,
    deadline_ms: i64,
}

#[derive(Debug, Clone)]
struct PendingEntry {
    original_name: String,
    waiters: Vec<Waiter>,
}

/// Pure, clock-injected Mojang bulk UUID batch scheduler.
#[derive(Debug, Clone)]
pub struct MojangBatchScheduler {
    endpoint: String,
    next_ticket_id: u64,
    last_batch_ms: i64,
    /// Lower-case name -> pending entry (both queued and in-flight).
    pending: HashMap<String, PendingEntry>,
    /// FIFO queue of lower-case names waiting to be dispatched (deduplicated).
    queue: VecDeque<String>,
    /// Original-case names currently in flight in an HTTP request (len <= 10).
    in_flight: Option<Vec<String>>,
}

impl MojangBatchScheduler {
    /// Create a scheduler for `endpoint` (`UUID_MOJANG_NEW` or `UUID_MOJANG_LEGACY`).
    ///
    /// Matches Java (`lastBatchTime` initialized at construction, spec03 §12 Quirk 5):
    /// the very first lookup `>= window` after construction dispatches immediately.
    #[must_use]
    pub fn new(endpoint: impl Into<String>, created_at_ms: i64) -> Self {
        Self {
            endpoint: endpoint.into(),
            next_ticket_id: 1,
            last_batch_ms: created_at_ms,
            pending: HashMap::new(),
            queue: VecDeque::new(),
            in_flight: None,
        }
    }

    #[must_use]
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    #[must_use]
    pub fn queued_len(&self) -> usize {
        self.queue.len()
    }

    #[must_use]
    pub fn is_in_flight(&self) -> bool {
        self.in_flight.is_some()
    }

    /// Enqueue `player_name` at `now_ms`. Deduplicates case-insensitively (`to_lowercase()`).
    pub fn enqueue(&mut self, player_name: &str, now_ms: i64) -> EnqueueResult {
        if invalid_minecraft_username(player_name) {
            return EnqueueResult::InvalidUsername;
        }

        let ticket = BatchTicket(self.next_ticket_id);
        self.next_ticket_id = self.next_ticket_id.saturating_add(1);
        let waiter = Waiter {
            ticket,
            deadline_ms: now_ms.saturating_add(CALLER_TIMEOUT_MS),
        };

        let lower = player_name.to_lowercase();
        if let Some(entry) = self.pending.get_mut(&lower) {
            entry.waiters.push(waiter);
        } else {
            self.pending.insert(
                lower.clone(),
                PendingEntry {
                    original_name: player_name.to_string(),
                    waiters: vec![waiter],
                },
            );
            self.queue.push_back(lower);
        }

        EnqueueResult::Queued(ticket)
    }

    /// Earliest timestamp (`ms`) when the next batch should be dispatched, or `None` if
    /// nothing is queued or a batch is already in flight.
    #[must_use]
    pub fn next_dispatch_at_ms(&self, window_seconds: i32, now_ms: i64) -> Option<i64> {
        if self.in_flight.is_some() || self.queue.is_empty() {
            return None;
        }
        if self.queue.len() >= DEFAULT_BATCH_SIZE {
            return Some(now_ms);
        }
        let window_ms = i64::from(window_seconds.max(0)).saturating_mul(1000);
        let target = self.last_batch_ms.saturating_add(window_ms);
        Some(target.max(now_ms))
    }

    /// Expire any queued or in-flight callers past their 1-minute timeout.
    pub fn expire_timed_out(&mut self, now_ms: i64) -> Vec<BatchCompletion> {
        let mut expired = Vec::new();
        let mut empty_keys = Vec::new();

        for (lower, entry) in &mut self.pending {
            let mut remaining = Vec::with_capacity(entry.waiters.len());
            for w in entry.waiters.drain(..) {
                if now_ms >= w.deadline_ms {
                    expired.push(BatchCompletion {
                        ticket: w.ticket,
                        result: Err(SkinsError::data_request("Mojang batch UUID lookup timed out")),
                    });
                } else {
                    remaining.push(w);
                }
            }
            entry.waiters = remaining;
            if entry.waiters.is_empty() {
                empty_keys.push(lower.clone());
            }
        }

        for key in empty_keys {
            self.pending.remove(&key);
            self.queue.retain(|q| q != &key);
        }

        expired
    }

    /// Advance the scheduler at `now_ms`.
    ///
    /// Expires timed-out tickets and, if ready, dequeues up to `DEFAULT_BATCH_SIZE` (10)
    /// names and builds a POST request (or completes them immediately if rate-limited /
    /// `no_connections`).
    pub fn poll(
        &mut self,
        settings: &MojangSettings,
        window_seconds: i32,
        backoff: &mut RateLimitBackoff,
        now_ms: i64,
    ) -> BatchPollOutput {
        let mut completions = self.expire_timed_out(now_ms);

        let Some(dispatch_at) = self.next_dispatch_at_ms(window_seconds, now_ms) else {
            return BatchPollOutput {
                completions,
                request: None,
            };
        };

        if now_ms < dispatch_at {
            return BatchPollOutput {
                completions,
                request: None,
            };
        }

        let mut batch_names = Vec::with_capacity(DEFAULT_BATCH_SIZE);
        let mut batch_keys = Vec::with_capacity(DEFAULT_BATCH_SIZE);
        while batch_names.len() < DEFAULT_BATCH_SIZE {
            let Some(lower) = self.queue.pop_front() else {
                break;
            };
            if let Some(entry) = self.pending.get(&lower) {
                batch_names.push(entry.original_name.clone());
                batch_keys.push(lower);
            }
        }

        if batch_names.is_empty() {
            return BatchPollOutput {
                completions,
                request: None,
            };
        }

        self.last_batch_ms = now_ms;

        match build_mojang_batch_request(settings, &self.endpoint, &batch_names, backoff, now_ms) {
            Ok(req) => {
                self.in_flight = Some(batch_names);
                BatchPollOutput {
                    completions,
                    request: Some(req),
                }
            }
            Err(err) => {
                for key in batch_keys {
                    if let Some(entry) = self.pending.remove(&key) {
                        for waiter in entry.waiters {
                            completions.push(BatchCompletion {
                                ticket: waiter.ticket,
                                result: Err(err.clone()),
                            });
                        }
                    }
                }
                BatchPollOutput {
                    completions,
                    request: None,
                }
            }
        }
    }

    /// Complete the in-flight batch with an HTTP response.
    pub fn on_response(
        &mut self,
        resp: &HttpResponse,
        backoff: &mut RateLimitBackoff,
        metrics: &mut MetricsCounter,
        now_ms: i64,
    ) -> Vec<BatchCompletion> {
        let Some(batch_names) = self.in_flight.take() else {
            return Vec::new();
        };

        // Spec03 §5.3 step 5 & Quirk 22: increment MOJANG_UUID once per HTTP response.
        metrics.increment(Service::MojangUuid);

        let parsed = parse_mojang_batch_uuid_response(
            &self.endpoint,
            &batch_names,
            resp,
            backoff,
            now_ms,
        );

        let mut completions = Vec::new();
        match parsed {
            Ok(uuids) => {
                for (name, uuid_opt) in batch_names.into_iter().zip(uuids) {
                    let lower = name.to_lowercase();
                    if let Some(entry) = self.pending.remove(&lower) {
                        for waiter in entry.waiters {
                            completions.push(BatchCompletion {
                                ticket: waiter.ticket,
                                result: Ok(uuid_opt),
                            });
                        }
                    }
                }
            }
            Err(err) => {
                for name in batch_names {
                    let lower = name.to_lowercase();
                    if let Some(entry) = self.pending.remove(&lower) {
                        for waiter in entry.waiters {
                            completions.push(BatchCompletion {
                                ticket: waiter.ticket,
                                result: Err(err.clone()),
                            });
                        }
                    }
                }
            }
        }

        completions
    }

    /// Complete the in-flight batch with a transport error.
    pub fn on_transport_error(&mut self, error_msg: impl Into<String>) -> Vec<BatchCompletion> {
        let Some(batch_names) = self.in_flight.take() else {
            return Vec::new();
        };
        let err = SkinsError::data_request(error_msg);
        let mut completions = Vec::new();
        for name in batch_names {
            let lower = name.to_lowercase();
            if let Some(entry) = self.pending.remove(&lower) {
                for waiter in entry.waiters {
                    completions.push(BatchCompletion {
                        ticket: waiter.ticket,
                        result: Err(err.clone()),
                    });
                }
            }
        }
        completions
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::connections::http::plugin_user_agent;
    use crate::connections::mojang::UUID_MOJANG_NEW;

    fn settings() -> MojangSettings {
        MojangSettings {
            ely_by_enabled: false,
            no_connections: false,
            user_agent: plugin_user_agent("0.1.0"),
        }
    }

    #[test]
    fn quirk5_first_lookup_after_window_dispatches_immediately_then_waits_1s() {
        let mut sched = MojangBatchScheduler::new(UUID_MOJANG_NEW, 0);
        let mut backoff = RateLimitBackoff::new();
        let mut metrics = MetricsCounter::new();
        let cfg = settings();

        // At t = 1500ms (>= 1s after creation at 0), dispatch is immediate.
        let EnqueueResult::Queued(t1) = sched.enqueue("Notch", 1_500) else {
            panic!("expected queued");
        };
        assert_eq!(sched.next_dispatch_at_ms(1, 1_500), Some(1_500));

        let out = sched.poll(&cfg, 1, &mut backoff, 1_500);
        let req = out.request.unwrap();
        assert_eq!(req.body.as_deref(), Some(r#"["Notch"]"#));

        let done = sched.on_response(
            &HttpResponse::new(
                200,
                r#"[{"id":"069a79f444e94726a5befca90e38aaf5","name":"Notch"}]"#,
                vec![],
            ),
            &mut backoff,
            &mut metrics,
            1_600,
        );
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].ticket, t1);
        assert!(done[0].result.as_ref().unwrap().is_some());
        assert_eq!(metrics.get(Service::MojangUuid), 1);

        // Next lookup at t = 1800ms must wait until last_batch_ms (1500) + 1000 = 2500ms.
        let _ = sched.enqueue("jeb_", 1_800);
        assert_eq!(sched.next_dispatch_at_ms(1, 1_800), Some(2_500));
        assert!(sched.poll(&cfg, 1, &mut backoff, 2_499).request.is_none());
        assert!(sched.poll(&cfg, 1, &mut backoff, 2_500).request.is_some());
    }

    #[test]
    fn fix_quirk2_and_quirk3_overflow_12_names_chunks_into_10_plus_2_without_losing_wakeup() {
        let mut sched = MojangBatchScheduler::new(UUID_MOJANG_NEW, 0);
        let mut backoff = RateLimitBackoff::new();
        let mut metrics = MetricsCounter::new();
        let cfg = settings();

        // Enqueue 12 distinct names at t = 500ms (inside initial 1s window, triggers immediate
        // dispatch because queue.len() >= 10).
        let mut tickets = Vec::new();
        for i in 0..12 {
            let EnqueueResult::Queued(t) = sched.enqueue(&format!("Player{i}"), 500) else {
                panic!("expected queued");
            };
            tickets.push(t);
        }

        // First poll sends exactly 10 names, leaving 2 queued (fixes Java overflow bug!).
        let out1 = sched.poll(&cfg, 1, &mut backoff, 500);
        let req1 = out1.request.unwrap();
        let sent1: Vec<String> = serde_json::from_str(req1.body.as_deref().unwrap()).unwrap();
        assert_eq!(sent1.len(), 10);
        assert_eq!(sched.queued_len(), 2);

        // While batch 1 is in flight, enqueueing another name does not lose wake-up.
        let EnqueueResult::Queued(t13) = sched.enqueue("Player12", 600) else {
            panic!("expected queued");
        };
        assert_eq!(sched.queued_len(), 3);
        assert!(sched.next_dispatch_at_ms(1, 600).is_none());

        // Complete batch 1.
        let done1 = sched.on_response(
            &HttpResponse::new(
                200,
                r#"[{"id":"00000000000000000000000000000001","name":"Player0"}]"#,
                vec![],
            ),
            &mut backoff,
            &mut metrics,
            700,
        );
        assert_eq!(done1.len(), 10);
        // Remaining 3 names are NOT marked not-found; they are still scheduled!
        assert_eq!(sched.next_dispatch_at_ms(1, 700), Some(1_500));

        // At t = 1500ms, batch 2 dispatches the remaining 3 names.
        let out2 = sched.poll(&cfg, 1, &mut backoff, 1_500);
        let req2 = out2.request.unwrap();
        let sent2: Vec<String> = serde_json::from_str(req2.body.as_deref().unwrap()).unwrap();
        assert_eq!(sent2, vec!["Player10", "Player11", "Player12"]);

        let done2 = sched.on_response(
            &HttpResponse::new(
                200,
                r#"[{"id":"00000000000000000000000000000012","name":"Player12"}]"#,
                vec![],
            ),
            &mut backoff,
            &mut metrics,
            1_600,
        );
        assert_eq!(done2.len(), 3);
        let p12 = done2.iter().find(|c| c.ticket == t13).unwrap();
        assert_eq!(
            p12.result.as_ref().unwrap(),
            &Some(Uuid::parse_str("00000000-0000-0000-0000-000000000012").unwrap())
        );
    }

    #[test]
    fn fix_quirk4_atomic_case_insensitive_dedupe_and_timeout_cleanup() {
        let mut sched = MojangBatchScheduler::new(UUID_MOJANG_NEW, 0);
        let mut backoff = RateLimitBackoff::new();
        let mut metrics = MetricsCounter::new();
        let cfg = settings();

        // Two callers ask for "Notch" and "notch" concurrently: only 1 name sent, both tickets resolve!
        let EnqueueResult::Queued(t1) = sched.enqueue("Notch", 1_000) else {
            panic!("expected queued");
        };
        let EnqueueResult::Queued(t2) = sched.enqueue("notch", 1_000) else {
            panic!("expected queued");
        };
        assert_eq!(sched.queued_len(), 1);

        let out = sched.poll(&cfg, 1, &mut backoff, 1_000);
        assert_eq!(out.request.unwrap().body.as_deref(), Some(r#"["Notch"]"#));
        let done = sched.on_response(
            &HttpResponse::new(
                200,
                r#"[{"id":"069a79f444e94726a5befca90e38aaf5","name":"Notch"}]"#,
                vec![],
            ),
            &mut backoff,
            &mut metrics,
            1_100,
        );
        assert_eq!(done.len(), 2);
        assert!(done.iter().any(|c| c.ticket == t1 && c.result.as_ref().unwrap().is_some()));
        assert!(done.iter().any(|c| c.ticket == t2 && c.result.as_ref().unwrap().is_some()));

        // Caller timeout after 60_000 ms cleans up pending entry so a new caller isn't stuck.
        let EnqueueResult::Queued(t_old) = sched.enqueue("TimeoutUser", 2_000) else {
            panic!("expected queued");
        };
        let expired = sched.expire_timed_out(62_000);
        assert_eq!(expired.len(), 1);
        assert_eq!(expired[0].ticket, t_old);
        assert!(expired[0].result.is_err());
        assert_eq!(sched.queued_len(), 0);
    }

    #[test]
    fn quirk6_429_backoff_fails_subsequent_batch_immediately() {
        let mut sched = MojangBatchScheduler::new(UUID_MOJANG_NEW, 0);
        let mut backoff = RateLimitBackoff::new();
        let mut metrics = MetricsCounter::new();
        let cfg = settings();

        let _ = sched.enqueue("Notch", 2_000);
        assert!(sched.poll(&cfg, 1, &mut backoff, 2_000).request.is_some());
        let done = sched.on_response(
            &HttpResponse::new(429, "", vec![("Retry-After".into(), "45".into())]),
            &mut backoff,
            &mut metrics,
            2_100,
        );
        assert_eq!(
            done[0].result,
            Err(SkinsError::data_request(
                "Please wait a minute before requesting that skin again. (Rate Limited)"
            ))
        );

        let EnqueueResult::Queued(t2) = sched.enqueue("jeb_", 5_000) else {
            panic!("expected queued");
        };
        let out2 = sched.poll(&cfg, 1, &mut backoff, 5_000);
        assert!(out2.request.is_none());
        assert_eq!(out2.completions.len(), 1);
        assert_eq!(out2.completions[0].ticket, t2);
        assert_eq!(
            out2.completions[0].result,
            Err(SkinsError::data_request(
                "Rate limited, retrying in 42 seconds. (Rate Limited)"
            ))
        );
    }
}
