//! Mojang name → UUID cache storage (`storage/CacheStorageImpl.java`, spec02 §9, Plan B3).
//!
//! Reproduces Java's exact TTL semantics (spec02 §12 Quirk 1):
//! - `storage.uuidExpiresAfter` is compared in **seconds** (default 60 = 60 s).
//! - `storage.uuidExpiresAfter <= 0` means **never expires**.
//! - Cache keys use the raw player name as typed (case-sensitive in `FileAdapter`).

use uuid::Uuid;

use crate::config::StorageConfig;
use crate::connections::http::{HttpEvent, HttpStep};
use crate::connections::mojang::{MojangSettings, UuidLookupMachine};
use crate::connections::MetricsCounter;
use crate::error::SkinsError;
use crate::model::MojangCacheData;
use crate::storage::{LogLevel, StorageAdapter, StorageError, StorageLog};
use crate::utils::RateLimitBackoff;
use crate::validation::invalid_minecraft_username;

/// Pure facade for UUID cache lookups over any [`StorageAdapter`].
#[derive(Debug, Default, Clone, Copy)]
pub struct CacheStorage;

impl CacheStorage {
    /// Returns `true` if a cached UUID timestamp is still valid at `now_secs`
    /// (`CacheStorageImpl.isValidUUIDTimestamp`, spec02 §9 & §12 Quirk 1).
    ///
    /// Reproduces Java's seconds-not-minutes unit and `<= 0` = never-expires quirk.
    #[must_use]
    pub const fn is_valid_uuid_timestamp(
        timestamp_secs: i64,
        uuid_expires_after: i32,
        now_secs: i64,
    ) -> bool {
        // `i64::from` is not const; i32 -> i64 widening is lossless.
        #[allow(clippy::cast_lossless)]
        let expires_after = uuid_expires_after as i64;
        expires_after <= 0 || now_secs.saturating_sub(timestamp_secs) <= expires_after
    }

    /// Look up cached UUID metadata without performing any network call
    /// (`CacheStorageImpl.getCachedData`).
    pub fn get_cached_data<A: StorageAdapter>(
        adapter: &mut A,
        storage_cfg: &StorageConfig,
        player_name: &str,
        allow_expired: bool,
        now_secs: i64,
    ) -> Result<Option<MojangCacheData>, StorageError> {
        adapter.set_now_secs(now_secs);
        let Some(data) = adapter.get_cached_uuid(player_name)? else {
            return Ok(None);
        };
        if allow_expired
            || Self::is_valid_uuid_timestamp(
                data.timestamp,
                storage_cfg.uuid_expires_after,
                now_secs,
            )
        {
            Ok(Some(data))
        } else {
            Ok(None)
        }
    }
}

/// Resumable pure state machine mirroring `CacheStorageImpl.getUUID(playerName, allowExpired)`
/// (spec02 §9).
#[derive(Debug)]
pub struct CacheUuidLookupMachine {
    player_name: String,
    allow_expired: bool,
    state: CacheUuidState,
    logs: Vec<StorageLog>,
}

#[derive(Debug)]
enum CacheUuidState {
    Start,
    Fetching(UuidLookupMachine),
    Done,
}

impl CacheUuidLookupMachine {
    /// Begin a cached name → UUID lookup.
    #[must_use]
    pub fn new(player_name: impl Into<String>, allow_expired: bool) -> Self {
        Self {
            player_name: player_name.into(),
            allow_expired,
            state: CacheUuidState::Start,
            logs: Vec::new(),
        }
    }

    /// Drain diagnostic logs produced during the lookup.
    pub fn take_logs(&mut self) -> Vec<StorageLog> {
        std::mem::take(&mut self.logs)
    }

    /// Advance the lookup state machine.
    ///
    /// Pass `HttpEvent::Wake` on the initial call, then `HttpEvent::Response` /
    /// `HttpEvent::TransportError` / `HttpEvent::Wake` according to the yielded [`HttpStep`].
    #[allow(clippy::too_many_arguments)]
    pub fn step<A: StorageAdapter>(
        &mut self,
        event: HttpEvent,
        adapter: &mut A,
        storage_cfg: &StorageConfig,
        mojang_settings: &MojangSettings,
        backoff: &mut RateLimitBackoff,
        metrics: &mut MetricsCounter,
        now_secs: i64,
        now_ms: i64,
    ) -> HttpStep<Result<Option<Uuid>, SkinsError>> {
        match std::mem::replace(&mut self.state, CacheUuidState::Done) {
            CacheUuidState::Start => {
                if invalid_minecraft_username(&self.player_name) {
                    return HttpStep::Done(Ok(None));
                }

                match CacheStorage::get_cached_data(
                    adapter,
                    storage_cfg,
                    &self.player_name,
                    self.allow_expired,
                    now_secs,
                ) {
                    Ok(Some(cached)) => {
                        return HttpStep::Done(Ok(cached.unique_id));
                    }
                    Ok(None) => {}
                    Err(e) => {
                        self.logs.push(StorageLog::new(
                            LogLevel::Warning,
                            format!("Failed to get UUID from cache for {}: {e}", self.player_name),
                        ));
                        return HttpStep::Done(Ok(None));
                    }
                }

                let mut machine = UuidLookupMachine::new(&self.player_name);
                let step = machine.step(HttpEvent::Wake, mojang_settings, backoff, metrics, now_ms);
                self.handle_uuid_step(machine, step, adapter, now_secs)
            }
            CacheUuidState::Fetching(mut machine) => {
                let step = machine.step(event, mojang_settings, backoff, metrics, now_ms);
                self.handle_uuid_step(machine, step, adapter, now_secs)
            }
            CacheUuidState::Done => HttpStep::Done(Err(SkinsError::data_request(
                "CacheUuidLookupMachine already finished",
            ))),
        }
    }

    fn handle_uuid_step<A: StorageAdapter>(
        &mut self,
        machine: UuidLookupMachine,
        step: HttpStep<Result<Option<Uuid>, SkinsError>>,
        adapter: &mut A,
        now_secs: i64,
    ) -> HttpStep<Result<Option<Uuid>, SkinsError>> {
        match step {
            HttpStep::Request(req) => {
                self.state = CacheUuidState::Fetching(machine);
                HttpStep::Request(req)
            }
            HttpStep::WaitUntil { wake_at_ms } => {
                self.state = CacheUuidState::Fetching(machine);
                HttpStep::WaitUntil { wake_at_ms }
            }
            HttpStep::Done(Ok(uuid_opt)) => {
                adapter.set_now_secs(now_secs);
                adapter.set_cached_uuid(
                    &self.player_name,
                    MojangCacheData {
                        unique_id: uuid_opt,
                        timestamp: now_secs,
                    },
                );
                HttpStep::Done(Ok(uuid_opt))
            }
            HttpStep::Done(Err(err)) => {
                self.logs.push(StorageLog::new(
                    LogLevel::Debug,
                    format!("Failed to get UUID from Mojang for {}: {err}", self.player_name),
                ));
                HttpStep::Done(Err(err))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::GuiConfig;
    use crate::connections::http::{HttpResponse, plugin_user_agent};
    use crate::storage::file_adapter::FileAdapter;
    use crate::storage::fs::MemFs;

    fn settings() -> MojangSettings {
        MojangSettings {
            ely_by_enabled: false,
            no_connections: false,
            user_agent: plugin_user_agent("15.0.0"),
        }
    }

    #[test]
    fn quirk_spec02_1_uuid_cache_ttl_is_seconds_and_zero_never_expires() {
        // Default uuidExpiresAfter = 60 means 60 SECONDS, not 60 minutes!
        assert!(CacheStorage::is_valid_uuid_timestamp(1_000, 60, 1_060));
        assert!(!CacheStorage::is_valid_uuid_timestamp(1_000, 60, 1_061));

        // uuidExpiresAfter == 0 means NEVER expires (despite config comment)
        assert!(CacheStorage::is_valid_uuid_timestamp(1_000, 0, 9_999_999));
        assert!(CacheStorage::is_valid_uuid_timestamp(1_000, -5, 9_999_999));
    }

    #[test]
    fn quirk_spec02_2_uuid_cache_is_case_sensitive_and_caches_negative_results() {
        let mut adapter = FileAdapter::open(MemFs::new(), GuiConfig::default(), 1_000).unwrap();
        let storage_cfg = StorageConfig::default(); // uuid_expires_after = 60
        let mojang_cfg = settings();
        let mut backoff = RateLimitBackoff::default();
        let mut metrics = MetricsCounter::new();

        // Lookup "Notch" -> network -> cached
        let mut m = CacheUuidLookupMachine::new("Notch", false);
        let req = match m.step(
            HttpEvent::Wake,
            &mut adapter,
            &storage_cfg,
            &mojang_cfg,
            &mut backoff,
            &mut metrics,
            1_000,
            1_000_000,
        ) {
            HttpStep::Request(r) => r,
            other => panic!("expected request, got {other:?}"),
        };
        assert!(req.url.contains("api.minecraftservices.com"));

        let resp = HttpResponse::new(
            200,
            r#"[{"id":"069a79f444e94726a5befca90e38aaf5","name":"Notch"}]"#,
            Vec::new(),
        );
        let done = m.step(
            HttpEvent::Response(resp),
            &mut adapter,
            &storage_cfg,
            &mojang_cfg,
            &mut backoff,
            &mut metrics,
            1_000,
            1_000_000,
        );
        let notch_uuid = Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap();
        assert_eq!(done, HttpStep::Done(Ok(Some(notch_uuid))));

        // Second lookup within 60s hits cache (zero network calls)
        let mut m2 = CacheUuidLookupMachine::new("Notch", false);
        let done2 = m2.step(
            HttpEvent::Wake,
            &mut adapter,
            &storage_cfg,
            &mojang_cfg,
            &mut backoff,
            &mut metrics,
            1_050,
            1_050_000,
        );
        assert_eq!(done2, HttpStep::Done(Ok(Some(notch_uuid))));

        // Case-sensitive miss: "notch" (lowercase) misses cache and triggers network!
        let mut m3 = CacheUuidLookupMachine::new("notch", false);
        assert!(matches!(
            m3.step(
                HttpEvent::Wake,
                &mut adapter,
                &storage_cfg,
                &mojang_cfg,
                &mut backoff,
                &mut metrics,
                1_050,
                1_050_000,
            ),
            HttpStep::Request(_)
        ));

        // Negative result cached: empty bulk response -> caches None -> subsequent call skips network
        let mut m4 = CacheUuidLookupMachine::new("NoSuchUser", false);
        assert!(matches!(
            m4.step(
                HttpEvent::Wake,
                &mut adapter,
                &storage_cfg,
                &mojang_cfg,
                &mut backoff,
                &mut metrics,
                1_050,
                1_050_000,
            ),
            HttpStep::Request(_)
        ));
        let neg_done = m4.step(
            HttpEvent::Response(HttpResponse::new(200, "[]", Vec::new())),
            &mut adapter,
            &storage_cfg,
            &mojang_cfg,
            &mut backoff,
            &mut metrics,
            1_050,
            1_050_000,
        );
        assert_eq!(neg_done, HttpStep::Done(Ok(None)));

        // Cached negative result returns Ok(None) without network
        let mut m5 = CacheUuidLookupMachine::new("NoSuchUser", false);
        let cached_neg = m5.step(
            HttpEvent::Wake,
            &mut adapter,
            &storage_cfg,
            &mojang_cfg,
            &mut backoff,
            &mut metrics,
            1_060,
            1_060_000,
        );
        assert_eq!(cached_neg, HttpStep::Done(Ok(None)));
    }
}
