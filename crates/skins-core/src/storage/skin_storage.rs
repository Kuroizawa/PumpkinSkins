//! Core skin storage logic and resumable lookup/creation state machines
//! (`storage/SkinStorageImpl.java`, spec02 §7, Plans B1 & C7).

use uuid::Uuid;

use crate::config::StorageConfig;
use crate::connections::http::{HttpEvent, HttpStep};
use crate::connections::mineskin::{MineSkinGenMachine, MineSkinLimiter, MineSkinSettings};
use crate::connections::mojang::{
    MojangSettings, MojangSkinLookupMachine, ProfileLookupMachine,
};
use crate::connections::recommendations::RecommendationsState;
use crate::connections::MetricsCounter;
use crate::error::SkinsError;
use crate::model::{
    ComponentString, CustomSkinData, InputDataResult, MineSkinResponse, MojangCacheData,
    MojangSkinDataResult, PlayerSkinData, SkinIdentifier, SkinInput, SkinProperty, SkinType,
    SkinVariant, URLIndexData, URLSkinData, get_skin_profile_data,
};
use crate::storage::cache_storage::{CacheStorage, CacheUuidLookupMachine};
use crate::storage::hardcoded::HardcodedSkins;
use crate::storage::{
    LogLevel, StorageAdapter, StorageError, StorageLog, convert_plain_to_json,
};
use crate::utils::RateLimitBackoff;
use crate::uuid_utils::try_parse_unique_id;
use crate::validation::{invalid_minecraft_username, sanitize_skin_input, valid_skin_url};

/// Prefix for recommendation skins persisted into custom skin storage
/// (`SkinStorageImpl.RECOMMENDATION_PREFIX` / `GUIStorage.RECOMMENDATION_PREFIX`).
pub const RECOMMENDATION_PREFIX: &str = "sr-recommendation-";

/// Pure synchronous skin-storage helpers (`SkinStorageImpl`, spec02 §7).
#[derive(Debug, Default, Clone, Copy)]
pub struct SkinStorage;

impl SkinStorage {
    /// Returns `true` if a stored player skin is expired (`SkinStorageImpl.isPlayerSkinExpired`,
    /// spec02 §7.2).
    ///
    /// - `timestamp_secs == -1` or `storage.disallowAutoUpdateSkin` → never expired.
    /// - Otherwise expired iff `timestamp_secs + skin_expires_after * 60 <= now_secs`.
    #[must_use]
    pub const fn is_player_skin_expired(
        timestamp_secs: i64,
        storage_cfg: &StorageConfig,
        now_secs: i64,
    ) -> bool {
        if timestamp_secs == -1 || storage_cfg.disallow_auto_update_skin {
            return false;
        }
        // `i64::from` is not const; i32 -> i64 widening is lossless.
        #[allow(clippy::cast_lossless)]
        let ttl_secs = (storage_cfg.skin_expires_after as i64).saturating_mul(60);
        timestamp_secs.saturating_add(ttl_secs) <= now_secs
    }

    /// Store a player skin (`timestamp_secs` is Unix epoch seconds, spec02 §7.5).
    pub fn set_player_skin_data<A: StorageAdapter>(
        adapter: &mut A,
        uuid: Uuid,
        last_known_name: impl Into<String>,
        property: SkinProperty,
        timestamp_secs: i64,
    ) {
        adapter.set_now_secs(timestamp_secs);
        adapter.set_player_skin_data(
            uuid,
            PlayerSkinData {
                unique_id: uuid,
                last_known_name: last_known_name.into(),
                property,
                timestamp: timestamp_secs,
            },
        );
    }

    /// Store a URL skin for a specific variant.
    pub fn set_url_skin_data<A: StorageAdapter>(
        adapter: &mut A,
        url: impl Into<String>,
        mine_skin_id: impl Into<String>,
        property: SkinProperty,
        skin_variant: SkinVariant,
    ) {
        let url_str = url.into();
        adapter.set_url_skin_data(
            &url_str,
            URLSkinData {
                url: url_str.clone(),
                mine_skin_id: mine_skin_id.into(),
                property,
                skin_variant,
            },
        );
    }

    /// Store the default variant index for a URL skin.
    pub fn set_url_skin_index<A: StorageAdapter>(
        adapter: &mut A,
        url: impl Into<String>,
        skin_variant: SkinVariant,
    ) {
        let url_str = url.into();
        adapter.set_url_skin_index(
            &url_str,
            URLIndexData {
                url: url_str.clone(),
                skin_variant,
            },
        );
    }

    /// Persist a MineSkin generation response (`SkinStorage.setURLSkinByResponse`, spec02 §7.5).
    ///
    /// Reproduces spec02 §12 Quirk 21: writes the URL index **only** when
    /// `response.requested_variant.is_none()`.
    pub fn set_url_skin_by_response<A: StorageAdapter>(
        adapter: &mut A,
        url: &str,
        response: &MineSkinResponse,
    ) {
        if response.requested_variant.is_none() {
            Self::set_url_skin_index(adapter, url, response.generated_variant);
        }
        Self::set_url_skin_data(
            adapter,
            url,
            response.mine_skin_id.clone(),
            response.property.clone(),
            response.generated_variant,
        );
    }

    /// Store a custom skin (`SkinStorageImpl.setCustomSkinData`, spec02 §7.5).
    ///
    /// Reproduces spec02 §12 Quirk 19: always sets `display_name = None`, clearing any
    /// previously configured display name.
    pub fn set_custom_skin_data<A: StorageAdapter>(
        adapter: &mut A,
        skin_name: &str,
        property: SkinProperty,
    ) {
        let data = CustomSkinData::of(skin_name, None, property);
        adapter.set_custom_skin_data(&data.skin_name.clone(), data);
    }

    /// Update the display name of an existing custom skin (`setCustomSkinDisplayName`,
    /// spec02 §7.5). Returns `Err` (`"Skin not found"`) if the custom skin does not exist.
    pub fn set_custom_skin_display_name<A: StorageAdapter>(
        adapter: &mut A,
        skin_name: &str,
        display_name: ComponentString,
        now_secs: i64,
    ) -> Result<(), StorageError> {
        adapter.set_now_secs(now_secs);
        let lower = skin_name.to_lowercase();
        let existing = adapter
            .get_custom_skin_data(&lower)?
            .ok_or_else(|| StorageError::new("Skin not found"))?;
        let updated = CustomSkinData::of(&lower, Some(display_name), existing.property);
        adapter.set_custom_skin_data(&lower, updated);
        Ok(())
    }

    /// Resolve raw [`SkinProperty`] directly by [`SkinIdentifier`] without network or
    /// expiry checks (`SkinStorageImpl.getSkinDataByIdentifier`, spec02 §7.8).
    pub fn get_skin_data_by_identifier<A: StorageAdapter>(
        adapter: &mut A,
        recommendations: &RecommendationsState,
        identifier: &SkinIdentifier,
        now_secs: i64,
    ) -> Option<SkinProperty> {
        adapter.set_now_secs(now_secs);
        let res: Result<Option<SkinProperty>, StorageError> = match identifier.skin_type {
            SkinType::Player => match identifier.player_unique_id() {
                Ok(uuid) => adapter
                    .get_player_skin_data(uuid)
                    .map(|opt| opt.map(|d| d.property)),
                Err(_) => Ok(None),
            },
            SkinType::Url => match identifier.skin_variant {
                Some(variant) => adapter
                    .get_url_skin_data(&identifier.identifier, variant)
                    .map(|opt| opt.map(|d| d.property)),
                // Rule R1: guard against missing variant instead of panicking (spec02 §12 Quirk 24)
                None => Ok(None),
            },
            SkinType::Custom => {
                if let Some(rec_id) = identifier.identifier.strip_prefix(RECOMMENDATION_PREFIX) {
                    // Spec02 §7.8: recommendation lookup is in-memory only; storage not consulted.
                    Ok(recommendations
                        .get_recommendation(rec_id)
                        .map(|info| info.skin_property()))
                } else {
                    match adapter.get_custom_skin_data(&identifier.identifier) {
                        Ok(Some(custom)) => Ok(Some(custom.property)),
                        Ok(None) => Ok(HardcodedSkins::get_hardcoded_skin(&identifier.identifier)
                            .map(|r| r.property)),
                        Err(e) => Err(e),
                    }
                }
            }
            SkinType::Legacy => adapter
                .get_legacy_skin_data(&identifier.identifier)
                .map(|opt| opt.map(|d| d.property)),
        };

        res.unwrap_or(None)
    }

    /// Remove stored skin data by identifier (`SkinStorageImpl.removeSkinData`, spec02 §7.9).
    ///
    /// Reproduces spec02 §12 Quirk 20: removing a `URL` skin leaves its URL index untouched.
    pub fn remove_skin_data<A: StorageAdapter>(adapter: &mut A, identifier: &SkinIdentifier) {
        match identifier.skin_type {
            SkinType::Player => {
                if let Ok(uuid) = identifier.player_unique_id() {
                    adapter.remove_player_skin_data(uuid);
                }
            }
            SkinType::Url => {
                if let Some(variant) = identifier.skin_variant {
                    adapter.remove_url_skin_data(&identifier.identifier, variant);
                }
            }
            SkinType::Custom => adapter.remove_custom_skin_data(&identifier.identifier),
            SkinType::Legacy => adapter.remove_legacy_skin_data(&identifier.identifier),
        }
    }

    /// Resolve a human-readable display name component for `identifier`
    /// (`SkinStorageImpl.resolveSkinName`, spec02 §7.10).
    #[must_use]
    pub fn resolve_skin_name<A: StorageAdapter>(
        adapter: &mut A,
        recommendations: &RecommendationsState,
        identifier: &SkinIdentifier,
        now_secs: i64,
    ) -> ComponentString {
        adapter.set_now_secs(now_secs);
        match identifier.skin_type {
            SkinType::Player => {
                let name = identifier
                    .player_unique_id()
                    .ok()
                    .and_then(|uuid| adapter.get_player_skin_data(uuid).ok().flatten())
                    .map(|d| d.last_known_name)
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| identifier.identifier.clone());
                convert_plain_to_json(&name)
            }
            SkinType::Url | SkinType::Legacy => convert_plain_to_json(&identifier.identifier),
            SkinType::Custom => {
                if let Some(rec_id) = identifier.identifier.strip_prefix(RECOMMENDATION_PREFIX)
                    && let Some(rec) = recommendations.get_recommendation(rec_id)
                {
                    return convert_plain_to_json(&rec.skin_name);
                }
                if let Ok(Some(custom)) = adapter.get_custom_skin_data(&identifier.identifier)
                    && let Some(display_name) = custom.display_name
                {
                    return display_name;
                }
                convert_plain_to_json(&identifier.identifier)
            }
        }
    }

    /// Purge player skins older than `days` days from `now_secs`
    /// (`SkinStorageImpl.purgeOldSkins`, spec02 §7.11).
    pub fn purge_old_skins<A: StorageAdapter>(adapter: &mut A, days: i32, now_secs: i64) -> bool {
        adapter.set_now_secs(now_secs);
        let target = now_secs.saturating_sub(i64::from(days).saturating_mul(86_400));
        adapter.purge_stored_old_skins(target).is_ok()
    }
}

/// Apply the timestamp-regression check and store a freshly fetched player skin
/// (`SkinStorageImpl.updatePlayerSkinData` steps 1, 2, 4, 5, spec02 §7.3 & §12 Quirk 7).
#[allow(clippy::too_many_arguments)]
fn apply_fetched_player_skin<A: StorageAdapter>(
    adapter: &mut A,
    storage_cfg: &StorageConfig,
    uuid: Uuid,
    fetched: SkinProperty,
    skip_db_lookup: bool,
    ignore_expiry: bool,
    now_secs: i64,
    logs: &mut Vec<StorageLog>,
) -> Option<SkinProperty> {
    adapter.set_now_secs(now_secs);
    let optional_data = if skip_db_lookup {
        None
    } else {
        match adapter.get_player_skin_data(uuid) {
            Ok(d) => d,
            Err(e) => {
                logs.push(StorageLog::new(
                    LogLevel::Warning,
                    format!("Failed to update skin data for {uuid}: {e}"),
                ));
                return None;
            }
        }
    };

    let current_skin = optional_data.as_ref().map(|d| d.property.clone());
    let mut stored_textures_ts = -1i64;

    if let Some(data) = &optional_data {
        if !ignore_expiry
            && !SkinStorage::is_player_skin_expired(data.timestamp, storage_cfg, now_secs)
        {
            return current_skin;
        }
        if let Ok(profile) = get_skin_profile_data(&data.property.value) {
            stored_textures_ts = profile.timestamp;
        }
    }

    let Ok(response) = get_skin_profile_data(&fetched.value) else {
        return current_skin;
    };

    // Spec02 §7.3 step 4 & §12 Quirk 7: if fetched textures timestamp <= stored textures timestamp,
    // keep current skin WITHOUT updating the DB timestamp.
    if response.timestamp <= stored_textures_ts {
        return current_skin;
    }

    SkinStorage::set_player_skin_data(
        adapter,
        uuid,
        response.profile_name.unwrap_or_default(),
        fetched.clone(),
        now_secs,
    );
    Some(fetched)
}

// ---------------------------------------------------------------------------
// UpdatePlayerSkinMachine (spec02 §7.3)
// ---------------------------------------------------------------------------

/// Resumable state machine mirroring `SkinStorageImpl.updatePlayerSkinData` (spec02 §7.3).
#[derive(Debug)]
pub struct UpdatePlayerSkinMachine {
    uuid: Uuid,
    fresh: bool,
    skip_db_lookup: bool,
    ignore_expiry: bool,
    state: UpdatePlayerSkinState,
    logs: Vec<StorageLog>,
}

#[derive(Debug)]
enum UpdatePlayerSkinState {
    Start,
    Fetching {
        current_skin: Option<SkinProperty>,
        stored_textures_ts: i64,
        profile_machine: ProfileLookupMachine,
    },
    Done,
}

impl UpdatePlayerSkinMachine {
    /// Create a new `UpdatePlayerSkinMachine` with full control over flags.
    #[must_use]
    pub const fn new(
        uuid: Uuid,
        fresh: bool,
        skip_db_lookup: bool,
        ignore_expiry: bool,
    ) -> Self {
        Self {
            uuid,
            fresh,
            skip_db_lookup,
            ignore_expiry,
            state: UpdatePlayerSkinState::Start,
            logs: Vec::new(),
        }
    }

    /// Public `updatePlayerSkinData(uuid)` entrypoint: `fresh = true`, `skip_db_lookup = false`,
    /// `ignore_expiry = true` (spec02 §7.3).
    #[must_use]
    pub const fn refresh(uuid: Uuid) -> Self {
        Self::new(uuid, true, false, true)
    }

    /// Drain structured logs emitted by this machine.
    pub fn take_logs(&mut self) -> Vec<StorageLog> {
        std::mem::take(&mut self.logs)
    }

    /// Advance the update machine.
    #[allow(clippy::too_many_arguments)]
    pub fn step<A: StorageAdapter>(
        &mut self,
        event: HttpEvent,
        adapter: &mut A,
        storage_cfg: &StorageConfig,
        mojang_settings: &MojangSettings,
        metrics: &mut MetricsCounter,
        now_secs: i64,
    ) -> HttpStep<Result<Option<SkinProperty>, SkinsError>> {
        match std::mem::replace(&mut self.state, UpdatePlayerSkinState::Done) {
            UpdatePlayerSkinState::Start => {
                adapter.set_now_secs(now_secs);
                let optional_data = if self.skip_db_lookup {
                    None
                } else {
                    match adapter.get_player_skin_data(self.uuid) {
                        Ok(d) => d,
                        Err(e) => {
                            self.logs.push(StorageLog::new(
                                LogLevel::Warning,
                                format!("Failed to update skin data for {}: {e}", self.uuid),
                            ));
                            return HttpStep::Done(Ok(None));
                        }
                    }
                };

                let current_skin = optional_data.as_ref().map(|d| d.property.clone());
                let mut stored_textures_ts = -1i64;

                if let Some(data) = &optional_data {
                    if !self.ignore_expiry
                        && !SkinStorage::is_player_skin_expired(
                            data.timestamp,
                            storage_cfg,
                            now_secs,
                        )
                    {
                        return HttpStep::Done(Ok(current_skin));
                    }
                    if let Ok(profile) = get_skin_profile_data(&data.property.value) {
                        stored_textures_ts = profile.timestamp;
                    }
                }

                let mut profile_machine = if self.fresh {
                    ProfileLookupMachine::fresh(self.uuid)
                } else {
                    ProfileLookupMachine::new(self.uuid)
                };
                let step = profile_machine.step(HttpEvent::Wake, mojang_settings, metrics);
                self.handle_profile_step(
                    current_skin,
                    stored_textures_ts,
                    profile_machine,
                    step,
                    adapter,
                    now_secs,
                )
            }
            UpdatePlayerSkinState::Fetching {
                current_skin,
                stored_textures_ts,
                mut profile_machine,
            } => {
                let step = profile_machine.step(event, mojang_settings, metrics);
                self.handle_profile_step(
                    current_skin,
                    stored_textures_ts,
                    profile_machine,
                    step,
                    adapter,
                    now_secs,
                )
            }
            UpdatePlayerSkinState::Done => HttpStep::Done(Err(SkinsError::data_request(
                "UpdatePlayerSkinMachine already finished",
            ))),
        }
    }

    fn handle_profile_step<A: StorageAdapter>(
        &mut self,
        current_skin: Option<SkinProperty>,
        stored_textures_ts: i64,
        profile_machine: ProfileLookupMachine,
        step: HttpStep<Result<Option<SkinProperty>, SkinsError>>,
        adapter: &mut A,
        now_secs: i64,
    ) -> HttpStep<Result<Option<SkinProperty>, SkinsError>> {
        match step {
            HttpStep::Request(req) => {
                self.state = UpdatePlayerSkinState::Fetching {
                    current_skin,
                    stored_textures_ts,
                    profile_machine,
                };
                HttpStep::Request(req)
            }
            HttpStep::WaitUntil { wake_at_ms } => {
                self.state = UpdatePlayerSkinState::Fetching {
                    current_skin,
                    stored_textures_ts,
                    profile_machine,
                };
                HttpStep::WaitUntil { wake_at_ms }
            }
            HttpStep::Done(Ok(None)) => HttpStep::Done(Ok(current_skin)),
            HttpStep::Done(Ok(Some(fetched))) => {
                let Ok(response) = get_skin_profile_data(&fetched.value) else {
                    return HttpStep::Done(Ok(current_skin));
                };
                // Spec02 §7.3 step 4 & §12 Quirk 7: older/equal textures timestamp keeps current
                // skin without rewriting the DB entry.
                if response.timestamp <= stored_textures_ts {
                    return HttpStep::Done(Ok(current_skin));
                }
                SkinStorage::set_player_skin_data(
                    adapter,
                    self.uuid,
                    response.profile_name.unwrap_or_default(),
                    fetched.clone(),
                    now_secs,
                );
                HttpStep::Done(Ok(Some(fetched)))
            }
            HttpStep::Done(Err(err)) => HttpStep::Done(Err(err)),
        }
    }
}

// ---------------------------------------------------------------------------
// GetPlayerSkinMachine (spec02 §7.4)
// ---------------------------------------------------------------------------

/// Resumable state machine mirroring
/// `SkinStorageImpl.getPlayerSkin(nameOrUniqueId, allowExpired, skipDbLookup)` (spec02 §7.4).
#[derive(Debug)]
pub struct GetPlayerSkinMachine {
    input: String,
    allow_expired: bool,
    skip_db_lookup: bool,
    state: GetPlayerSkinState,
    logs: Vec<StorageLog>,
}

#[derive(Debug)]
enum GetPlayerSkinState {
    Start,
    UpdatingCached {
        uuid: Uuid,
        machine: UpdatePlayerSkinMachine,
    },
    FetchingNetwork {
        is_name_input: bool,
        machine: MojangSkinLookupMachine,
    },
    Done,
}

impl GetPlayerSkinMachine {
    #[must_use]
    pub fn new(input: impl Into<String>, allow_expired: bool, skip_db_lookup: bool) -> Self {
        Self {
            input: input.into(),
            allow_expired,
            skip_db_lookup,
            state: GetPlayerSkinState::Start,
            logs: Vec::new(),
        }
    }

    pub fn take_logs(&mut self) -> Vec<StorageLog> {
        std::mem::take(&mut self.logs)
    }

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
    ) -> HttpStep<Result<Option<MojangSkinDataResult>, SkinsError>> {
        match std::mem::replace(&mut self.state, GetPlayerSkinState::Done) {
            GetPlayerSkinState::Start => {
                let uuid_parse = try_parse_unique_id(&self.input);
                if invalid_minecraft_username(&self.input) && uuid_parse.is_none() {
                    return HttpStep::Done(Ok(None));
                }

                let is_name_input = uuid_parse.is_none();
                if is_name_input {
                    match CacheStorage::get_cached_data(
                        adapter,
                        storage_cfg,
                        &self.input,
                        self.allow_expired,
                        now_secs,
                    ) {
                        Ok(Some(cached)) => {
                            let Some(uuid) = cached.unique_id else {
                                return HttpStep::Done(Ok(None));
                            };
                            let mut machine = UpdatePlayerSkinMachine::new(
                                uuid,
                                false,
                                self.skip_db_lookup,
                                false,
                            );
                            let step = machine.step(
                                HttpEvent::Wake,
                                adapter,
                                storage_cfg,
                                mojang_settings,
                                metrics,
                                now_secs,
                            );
                            return self.handle_update_step(uuid, machine, step);
                        }
                        Ok(None) => {}
                        Err(e) => {
                            self.logs.push(StorageLog::new(
                                LogLevel::Warning,
                                format!("Failed to get skin from cache for {}: {e}", self.input),
                            ));
                            return HttpStep::Done(Ok(None));
                        }
                    }
                }

                // UUID inputs ALWAYS hit the network (spec02 §12 Quirk 5), as do name cache misses.
                let mut machine = MojangSkinLookupMachine::new(&self.input);
                let step = machine.step(HttpEvent::Wake, mojang_settings, backoff, metrics, now_ms);
                self.handle_network_step(
                    is_name_input,
                    machine,
                    step,
                    adapter,
                    storage_cfg,
                    now_secs,
                )
            }
            GetPlayerSkinState::UpdatingCached { uuid, mut machine } => {
                let step = machine.step(
                    event,
                    adapter,
                    storage_cfg,
                    mojang_settings,
                    metrics,
                    now_secs,
                );
                self.handle_update_step(uuid, machine, step)
            }
            GetPlayerSkinState::FetchingNetwork {
                is_name_input,
                mut machine,
            } => {
                let step = machine.step(event, mojang_settings, backoff, metrics, now_ms);
                self.handle_network_step(
                    is_name_input,
                    machine,
                    step,
                    adapter,
                    storage_cfg,
                    now_secs,
                )
            }
            GetPlayerSkinState::Done => HttpStep::Done(Err(SkinsError::data_request(
                "GetPlayerSkinMachine already finished",
            ))),
        }
    }

    fn handle_update_step(
        &mut self,
        uuid: Uuid,
        mut machine: UpdatePlayerSkinMachine,
        step: HttpStep<Result<Option<SkinProperty>, SkinsError>>,
    ) -> HttpStep<Result<Option<MojangSkinDataResult>, SkinsError>> {
        match step {
            HttpStep::Request(req) => {
                self.state = GetPlayerSkinState::UpdatingCached { uuid, machine };
                HttpStep::Request(req)
            }
            HttpStep::WaitUntil { wake_at_ms } => {
                self.state = GetPlayerSkinState::UpdatingCached { uuid, machine };
                HttpStep::WaitUntil { wake_at_ms }
            }
            HttpStep::Done(res) => {
                self.logs.extend(machine.take_logs());
                HttpStep::Done(res.map(|opt| opt.map(|p| MojangSkinDataResult::of(uuid, p))))
            }
        }
    }

    fn handle_network_step<A: StorageAdapter>(
        &mut self,
        is_name_input: bool,
        machine: MojangSkinLookupMachine,
        step: HttpStep<Result<Option<MojangSkinDataResult>, SkinsError>>,
        adapter: &mut A,
        storage_cfg: &StorageConfig,
        now_secs: i64,
    ) -> HttpStep<Result<Option<MojangSkinDataResult>, SkinsError>> {
        match step {
            HttpStep::Request(req) => {
                self.state = GetPlayerSkinState::FetchingNetwork {
                    is_name_input,
                    machine,
                };
                HttpStep::Request(req)
            }
            HttpStep::WaitUntil { wake_at_ms } => {
                self.state = GetPlayerSkinState::FetchingNetwork {
                    is_name_input,
                    machine,
                };
                HttpStep::WaitUntil { wake_at_ms }
            }
            HttpStep::Done(Ok(opt)) => {
                if is_name_input {
                    adapter.set_now_secs(now_secs);
                    adapter.set_cached_uuid(
                        &self.input,
                        MojangCacheData {
                            unique_id: opt.as_ref().map(|r| r.unique_id),
                            timestamp: now_secs,
                        },
                    );
                }
                let Some(result) = opt else {
                    return HttpStep::Done(Ok(None));
                };
                let applied = apply_fetched_player_skin(
                    adapter,
                    storage_cfg,
                    result.unique_id,
                    result.skin_property,
                    self.skip_db_lookup,
                    false,
                    now_secs,
                    &mut self.logs,
                );
                HttpStep::Done(Ok(
                    applied.map(|p| MojangSkinDataResult::of(result.unique_id, p))
                ))
            }
            HttpStep::Done(Err(err)) => HttpStep::Done(Err(err)),
        }
    }
}

// ---------------------------------------------------------------------------
// FindSkinDataMachine (spec02 §7.6)
// ---------------------------------------------------------------------------

/// Resumable state machine mirroring `SkinStorageImpl.findSkinData(input, variantHint)`
/// (spec02 §7.6).
#[derive(Debug)]
pub struct FindSkinDataMachine {
    raw_input: String,
    variant_hint: Option<SkinVariant>,
    state: FindSkinDataState,
    logs: Vec<StorageLog>,
}

#[derive(Debug)]
enum FindSkinDataState {
    Start,
    LookingUpUuid {
        stripped_name: String,
        machine: CacheUuidLookupMachine,
    },
    Done,
}

impl FindSkinDataMachine {
    #[must_use]
    pub fn new(input: impl Into<String>, variant_hint: Option<SkinVariant>) -> Self {
        Self {
            raw_input: input.into(),
            variant_hint,
            state: FindSkinDataState::Start,
            logs: Vec::new(),
        }
    }

    pub fn take_logs(&mut self) -> Vec<StorageLog> {
        std::mem::take(&mut self.logs)
    }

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
    ) -> HttpStep<Option<InputDataResult>> {
        match std::mem::replace(&mut self.state, FindSkinDataState::Done) {
            FindSkinDataState::Start => {
                adapter.set_now_secs(now_secs);
                let sanitized = sanitize_skin_input(&self.raw_input);
                let parsed = SkinInput::parse(&sanitized);
                let name = parsed.name;
                let type_hint = parsed.type_hint;

                if valid_skin_url(&name) {
                    let variant = match self.variant_hint {
                        Some(v) => Some(v),
                        None => match adapter.get_url_skin_index(&name) {
                            Ok(idx) => idx.map(|i| i.skin_variant),
                            Err(e) => {
                                self.logs.push(StorageLog::new(
                                    LogLevel::Warning,
                                    format!("Failed to find skin data for {name}: {e}"),
                                ));
                                return HttpStep::Done(None);
                            }
                        },
                    };
                    let Some(variant) = variant else {
                        return HttpStep::Done(None);
                    };
                    return match adapter.get_url_skin_data(&name, variant) {
                        Ok(Some(data)) => HttpStep::Done(Some(InputDataResult::of(
                            SkinIdentifier::of_url(data.url, Some(variant)),
                            data.property,
                        ))),
                        Ok(None) => HttpStep::Done(None),
                        Err(e) => {
                            self.logs.push(StorageLog::new(
                                LogLevel::Warning,
                                format!("Failed to find skin data for {name}: {e}"),
                            ));
                            HttpStep::Done(None)
                        }
                    };
                }

                // Step 4.1 (Quirk 3): Hardcoded skins shadow custom skins and `player:` prefix.
                if let Some(hardcoded) = HardcodedSkins::get_hardcoded_skin(&name) {
                    return HttpStep::Done(Some(hardcoded));
                }

                // Step 4.2: Custom skin if not forced to PLAYER.
                if type_hint != Some(SkinType::Player) {
                    match adapter.get_custom_skin_data(&name) {
                        Ok(Some(custom)) => {
                            return HttpStep::Done(Some(InputDataResult::of(
                                SkinIdentifier::of_custom(&custom.skin_name),
                                custom.property,
                            )));
                        }
                        Ok(None) => {}
                        Err(e) => {
                            self.logs.push(StorageLog::new(
                                LogLevel::Warning,
                                format!("Failed to find skin data for {name}: {e}"),
                            ));
                            return HttpStep::Done(None);
                        }
                    }
                }

                // Step 4.3: Player skin via cacheStorage.getUUID(name, false), NO expiry check.
                if type_hint != Some(SkinType::Custom) {
                    let mut machine = CacheUuidLookupMachine::new(&name, false);
                    let step = machine.step(
                        HttpEvent::Wake,
                        adapter,
                        storage_cfg,
                        mojang_settings,
                        backoff,
                        metrics,
                        now_secs,
                        now_ms,
                    );
                    return self.handle_uuid_step(name, machine, step, adapter, now_secs);
                }

                HttpStep::Done(None)
            }
            FindSkinDataState::LookingUpUuid {
                stripped_name,
                mut machine,
            } => {
                let step = machine.step(
                    event,
                    adapter,
                    storage_cfg,
                    mojang_settings,
                    backoff,
                    metrics,
                    now_secs,
                    now_ms,
                );
                self.handle_uuid_step(stripped_name, machine, step, adapter, now_secs)
            }
            FindSkinDataState::Done => HttpStep::Done(None),
        }
    }

    fn handle_uuid_step<A: StorageAdapter>(
        &mut self,
        stripped_name: String,
        mut machine: CacheUuidLookupMachine,
        step: HttpStep<Result<Option<Uuid>, SkinsError>>,
        adapter: &mut A,
        now_secs: i64,
    ) -> HttpStep<Option<InputDataResult>> {
        match step {
            HttpStep::Request(req) => {
                self.state = FindSkinDataState::LookingUpUuid {
                    stripped_name,
                    machine,
                };
                HttpStep::Request(req)
            }
            HttpStep::WaitUntil { wake_at_ms } => {
                self.state = FindSkinDataState::LookingUpUuid {
                    stripped_name,
                    machine,
                };
                HttpStep::WaitUntil { wake_at_ms }
            }
            HttpStep::Done(Ok(Some(uuid))) => {
                self.logs.extend(machine.take_logs());
                adapter.set_now_secs(now_secs);
                match adapter.get_player_skin_data(uuid) {
                    Ok(Some(ps)) => HttpStep::Done(Some(InputDataResult::of(
                        SkinIdentifier::of_player(uuid),
                        ps.property,
                    ))),
                    Ok(None) => HttpStep::Done(None),
                    Err(e) => {
                        self.logs.push(StorageLog::new(
                            LogLevel::Warning,
                            format!("Failed to find skin data for {stripped_name}: {e}"),
                        ));
                        HttpStep::Done(None)
                    }
                }
            }
            HttpStep::Done(Ok(None)) => {
                self.logs.extend(machine.take_logs());
                HttpStep::Done(None)
            }
            HttpStep::Done(Err(e)) => {
                // Spec02 §7.6 step 5 & §12 Quirk 6: DataRequestException swallowed with warning.
                self.logs.extend(machine.take_logs());
                self.logs.push(StorageLog::new(
                    LogLevel::Warning,
                    format!("Failed to find skin data for {stripped_name}: {e}"),
                ));
                HttpStep::Done(None)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// FindOrCreateSkinDataMachine (Plan C7, spec02 §7.7)
// ---------------------------------------------------------------------------

/// End-to-end resumable state machine combining `SkinStorage` + Mojang + MineSkin
/// (`SkinStorageImpl.findOrCreateSkinData`, spec02 §7.7, Plan C7).
#[derive(Debug)]
pub struct FindOrCreateSkinDataMachine {
    sanitized_input: String,
    variant_hint: Option<SkinVariant>,
    state: FindOrCreateState,
    logs: Vec<StorageLog>,
}

#[derive(Debug)]
enum FindOrCreateState {
    Start,
    Finding(FindSkinDataMachine),
    GeneratingMineSkin {
        url: String,
        machine: MineSkinGenMachine,
    },
    FetchingPlayer(GetPlayerSkinMachine),
    Done,
}

impl FindOrCreateSkinDataMachine {
    /// Start an end-to-end `findOrCreateSkinData(input, variantHint)` lookup/creation.
    #[must_use]
    pub fn new(input: impl Into<String>, variant_hint: Option<SkinVariant>) -> Self {
        let raw = input.into();
        let sanitized = sanitize_skin_input(&raw);
        Self {
            sanitized_input: sanitized,
            variant_hint,
            state: FindOrCreateState::Start,
            logs: Vec::new(),
        }
    }

    pub fn take_logs(&mut self) -> Vec<StorageLog> {
        std::mem::take(&mut self.logs)
    }

    /// Advance the end-to-end state machine.
    #[allow(clippy::too_many_arguments)]
    pub fn step<A: StorageAdapter>(
        &mut self,
        event: HttpEvent,
        adapter: &mut A,
        storage_cfg: &StorageConfig,
        recommendations: &RecommendationsState,
        mojang_settings: &MojangSettings,
        mojang_backoff: &mut RateLimitBackoff,
        mineskin_settings: &MineSkinSettings,
        mineskin_limiter: &mut MineSkinLimiter,
        metrics: &mut MetricsCounter,
        now_secs: i64,
        now_ms: i64,
    ) -> HttpStep<Result<Option<InputDataResult>, SkinsError>> {
        match std::mem::replace(&mut self.state, FindOrCreateState::Done) {
            FindOrCreateState::Start => {
                let mut finder = FindSkinDataMachine::new(&self.sanitized_input, self.variant_hint);
                let step = finder.step(
                    HttpEvent::Wake,
                    adapter,
                    storage_cfg,
                    mojang_settings,
                    mojang_backoff,
                    metrics,
                    now_secs,
                    now_ms,
                );
                self.handle_find_step(
                    finder,
                    step,
                    adapter,
                    storage_cfg,
                    recommendations,
                    mojang_settings,
                    mojang_backoff,
                    mineskin_settings,
                    mineskin_limiter,
                    metrics,
                    now_secs,
                    now_ms,
                )
            }
            FindOrCreateState::Finding(mut finder) => {
                let step = finder.step(
                    event,
                    adapter,
                    storage_cfg,
                    mojang_settings,
                    mojang_backoff,
                    metrics,
                    now_secs,
                    now_ms,
                );
                self.handle_find_step(
                    finder,
                    step,
                    adapter,
                    storage_cfg,
                    recommendations,
                    mojang_settings,
                    mojang_backoff,
                    mineskin_settings,
                    mineskin_limiter,
                    metrics,
                    now_secs,
                    now_ms,
                )
            }
            FindOrCreateState::GeneratingMineSkin { url, mut machine } => {
                let step =
                    machine.step(event, mineskin_settings, mineskin_limiter, metrics, now_ms);
                self.handle_mineskin_step(url, machine, step, adapter)
            }
            FindOrCreateState::FetchingPlayer(mut machine) => {
                let step = machine.step(
                    event,
                    adapter,
                    storage_cfg,
                    mojang_settings,
                    mojang_backoff,
                    metrics,
                    now_secs,
                    now_ms,
                );
                self.handle_player_step(machine, step)
            }
            FindOrCreateState::Done => HttpStep::Done(Err(SkinsError::data_request(
                "FindOrCreateSkinDataMachine already finished",
            ))),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_find_step<A: StorageAdapter>(
        &mut self,
        mut finder: FindSkinDataMachine,
        step: HttpStep<Option<InputDataResult>>,
        adapter: &mut A,
        storage_cfg: &StorageConfig,
        recommendations: &RecommendationsState,
        mojang_settings: &MojangSettings,
        mojang_backoff: &mut RateLimitBackoff,
        mineskin_settings: &MineSkinSettings,
        mineskin_limiter: &mut MineSkinLimiter,
        metrics: &mut MetricsCounter,
        now_secs: i64,
        now_ms: i64,
    ) -> HttpStep<Result<Option<InputDataResult>, SkinsError>> {
        match step {
            HttpStep::Request(req) => {
                self.state = FindOrCreateState::Finding(finder);
                HttpStep::Request(req)
            }
            HttpStep::WaitUntil { wake_at_ms } => {
                self.state = FindOrCreateState::Finding(finder);
                HttpStep::WaitUntil { wake_at_ms }
            }
            HttpStep::Done(Some(found)) => {
                self.logs.extend(finder.take_logs());
                HttpStep::Done(Ok(Some(found)))
            }
            HttpStep::Done(None) => {
                self.logs.extend(finder.take_logs());
                // Step 2: Parse prefix again
                let parsed = SkinInput::parse(&self.sanitized_input);
                let name = parsed.name;
                let type_hint = parsed.type_hint;

                // Step 3: Recommendation prefix -> persist as custom skin
                if let Some(skin_id) = name.strip_prefix(RECOMMENDATION_PREFIX) {
                    let Some(info) = recommendations.get_recommendation(skin_id) else {
                        return HttpStep::Done(Ok(None));
                    };
                    let prop = info.skin_property();
                    SkinStorage::set_custom_skin_data(adapter, &name, prop.clone());
                    return HttpStep::Done(Ok(Some(InputDataResult::of(
                        SkinIdentifier::of_custom(&name),
                        prop,
                    ))));
                }

                // Step 4: Valid URL -> MineSkin generation
                if valid_skin_url(&name) {
                    let mut machine = MineSkinGenMachine::new(&name, self.variant_hint);
                    let ms_step = machine.step(
                        HttpEvent::Wake,
                        mineskin_settings,
                        mineskin_limiter,
                        metrics,
                        now_ms,
                    );
                    return self.handle_mineskin_step(name, machine, ms_step, adapter);
                }

                // Step 5: Non-custom -> Mojang getPlayerSkin(name, false, skipDbLookup=true)
                if type_hint != Some(SkinType::Custom) {
                    let mut machine = GetPlayerSkinMachine::new(&name, false, true);
                    let p_step = machine.step(
                        HttpEvent::Wake,
                        adapter,
                        storage_cfg,
                        mojang_settings,
                        mojang_backoff,
                        metrics,
                        now_secs,
                        now_ms,
                    );
                    return self.handle_player_step(machine, p_step);
                }

                // Step 6: Custom miss -> empty
                HttpStep::Done(Ok(None))
            }
        }
    }

    fn handle_mineskin_step<A: StorageAdapter>(
        &mut self,
        url: String,
        machine: MineSkinGenMachine,
        step: HttpStep<Result<MineSkinResponse, SkinsError>>,
        adapter: &mut A,
    ) -> HttpStep<Result<Option<InputDataResult>, SkinsError>> {
        match step {
            HttpStep::Request(req) => {
                self.state = FindOrCreateState::GeneratingMineSkin { url, machine };
                HttpStep::Request(req)
            }
            HttpStep::WaitUntil { wake_at_ms } => {
                self.state = FindOrCreateState::GeneratingMineSkin { url, machine };
                HttpStep::WaitUntil { wake_at_ms }
            }
            HttpStep::Done(Ok(resp)) => {
                SkinStorage::set_url_skin_by_response(adapter, &url, &resp);
                let result = InputDataResult::of(
                    SkinIdentifier::of_url(&url, Some(resp.generated_variant)),
                    resp.property,
                );
                HttpStep::Done(Ok(Some(result)))
            }
            HttpStep::Done(Err(err)) => HttpStep::Done(Err(err)),
        }
    }

    fn handle_player_step(
        &mut self,
        mut machine: GetPlayerSkinMachine,
        step: HttpStep<Result<Option<MojangSkinDataResult>, SkinsError>>,
    ) -> HttpStep<Result<Option<InputDataResult>, SkinsError>> {
        match step {
            HttpStep::Request(req) => {
                self.state = FindOrCreateState::FetchingPlayer(machine);
                HttpStep::Request(req)
            }
            HttpStep::WaitUntil { wake_at_ms } => {
                self.state = FindOrCreateState::FetchingPlayer(machine);
                HttpStep::WaitUntil { wake_at_ms }
            }
            HttpStep::Done(res) => {
                self.logs.extend(machine.take_logs());
                HttpStep::Done(res.map(|opt| {
                    opt.map(|r| {
                        InputDataResult::of(
                            SkinIdentifier::of_player(r.unique_id),
                            r.skin_property,
                        )
                    })
                }))
            }
        }
    }
}

// ---------------------------------------------------------------------------
// PreloadDefaultSkinsMachine (spec02 §7.1)
// ---------------------------------------------------------------------------

/// Summary returned by [`PreloadDefaultSkinsMachine`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreloadReport {
    pub removed: Vec<String>,
    pub disabled_feature: bool,
}

/// Resumable startup machine mirroring `SkinStorageImpl.preloadDefaultSkins()` (spec02 §7.1).
///
/// Mutates `storage_cfg.default_skins` **in-memory only** (never writes config to disk,
/// reproducing spec02 §12 Quirk 9).
#[derive(Debug)]
pub struct PreloadDefaultSkinsMachine {
    entries: Vec<String>,
    next_index: usize,
    removed: Vec<String>,
    active: Option<(String, FindOrCreateSkinDataMachine)>,
    done: bool,
    logs: Vec<StorageLog>,
}

impl PreloadDefaultSkinsMachine {
    #[must_use]
    pub fn new(storage_cfg: &StorageConfig) -> Self {
        let entries = if storage_cfg.default_skins.enabled {
            storage_cfg.default_skins.list.clone()
        } else {
            Vec::new()
        };
        let done = !storage_cfg.default_skins.enabled;
        Self {
            entries,
            next_index: 0,
            removed: Vec::new(),
            active: None,
            done,
            logs: Vec::new(),
        }
    }

    pub fn take_logs(&mut self) -> Vec<StorageLog> {
        std::mem::take(&mut self.logs)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn step<A: StorageAdapter>(
        &mut self,
        event: HttpEvent,
        adapter: &mut A,
        storage_cfg: &mut StorageConfig,
        recommendations: &RecommendationsState,
        mojang_settings: &MojangSettings,
        mojang_backoff: &mut RateLimitBackoff,
        mineskin_settings: &MineSkinSettings,
        mineskin_limiter: &mut MineSkinLimiter,
        metrics: &mut MetricsCounter,
        now_secs: i64,
        now_ms: i64,
    ) -> HttpStep<PreloadReport> {
        if self.done {
            return HttpStep::Done(PreloadReport {
                removed: self.removed.clone(),
                disabled_feature: false,
            });
        }

        let mut next_event = Some(event);
        loop {
            if let Some((skin_name, mut machine)) = self.active.take() {
                let ev = next_event.take().unwrap_or(HttpEvent::Wake);
                match machine.step(
                    ev,
                    adapter,
                    storage_cfg,
                    recommendations,
                    mojang_settings,
                    mojang_backoff,
                    mineskin_settings,
                    mineskin_limiter,
                    metrics,
                    now_secs,
                    now_ms,
                ) {
                    HttpStep::Request(req) => {
                        self.active = Some((skin_name, machine));
                        return HttpStep::Request(req);
                    }
                    HttpStep::WaitUntil { wake_at_ms } => {
                        self.active = Some((skin_name, machine));
                        return HttpStep::WaitUntil { wake_at_ms };
                    }
                    HttpStep::Done(Ok(_)) => {
                        // Spec02 §7.1: Ok(None) is NOT treated as failure.
                        self.logs.extend(machine.take_logs());
                    }
                    HttpStep::Done(Err(e)) => {
                        self.logs.extend(machine.take_logs());
                        self.logs.push(StorageLog::new(
                            LogLevel::Debug,
                            format!(
                                "DefaultSkin '{skin_name}' could not be found or requested! Removing from list.. ({e})"
                            ),
                        ));
                        self.removed.push(skin_name);
                    }
                }
            }

            let Some(next_skin) = self.entries.get(self.next_index).cloned() else {
                self.done = true;
                let mut disabled_feature = false;
                if !self.removed.is_empty() {
                    let remaining: Vec<String> = self
                        .entries
                        .iter()
                        .filter(|s| !self.removed.contains(*s))
                        .cloned()
                        .collect();
                    storage_cfg.default_skins.list = remaining;
                }
                if storage_cfg.default_skins.list.is_empty() {
                    self.logs.push(StorageLog::new(
                        LogLevel::Warning,
                        "[WARNING] No more working DefaultSkin left... disabling feature",
                    ));
                    storage_cfg.default_skins.enabled = false;
                    disabled_feature = true;
                }
                return HttpStep::Done(PreloadReport {
                    removed: self.removed.clone(),
                    disabled_feature,
                });
            };
            self.next_index += 1;

            if next_skin.eq_ignore_ascii_case("<random>") {
                continue;
            }
            self.active = Some((
                next_skin.clone(),
                FindOrCreateSkinDataMachine::new(next_skin, None),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::GuiConfig;
    use crate::connections::http::{HttpResponse, plugin_user_agent};
    use crate::connections::recommendations::SkinInfo;
    use crate::messages::Message;
    use crate::model::base64_encode;
    use crate::storage::file_adapter::FileAdapter;
    use crate::storage::fs::MemFs;

    fn make_prop(ts_ms: i64, name: &str, hash: &str) -> SkinProperty {
        let json = format!(
            r#"{{"timestamp":{ts_ms},"profileId":"069a79f444e94726a5befca90e38aaf5","profileName":"{name}","textures":{{"SKIN":{{"url":"https://textures.minecraft.net/texture/{hash}"}}}}}}"#
        );
        SkinProperty::of(base64_encode(&json), "sig==")
    }

    fn mojang_profile_json(uuid_nodash: &str, name: &str, prop: &SkinProperty) -> String {
        format!(
            r#"{{"id":"{uuid_nodash}","name":"{name}","properties":[{{"name":"textures","value":"{}","signature":"{}"}}]}}"#,
            prop.value, prop.signature
        )
    }

    fn mojang_cfg() -> MojangSettings {
        MojangSettings {
            ely_by_enabled: false,
            no_connections: false,
            user_agent: plugin_user_agent("15.0.0"),
        }
    }

    fn mineskin_cfg() -> MineSkinSettings {
        MineSkinSettings {
            api_key: String::new(),
            secret_skins: false,
            no_connections: false,
        }
    }

    fn open_adapter() -> FileAdapter<MemFs> {
        FileAdapter::open(MemFs::new(), GuiConfig::default(), 1_000).unwrap()
    }

    #[test]
    fn quirk_spec02_3_hardcoded_skins_shadow_custom_and_player_prefix_in_find_skin_data() {
        let mut adapter = open_adapter();
        let storage_cfg = StorageConfig::default();
        let m_cfg = mojang_cfg();
        let mut backoff = RateLimitBackoff::default();
        let mut metrics = MetricsCounter::new();

        // Store a custom skin literally named "alex"
        let custom_alex = make_prop(1_000, "CustomAlex", "aaaa");
        SkinStorage::set_custom_skin_data(&mut adapter, "alex", custom_alex.clone());

        // findSkinData("alex") returns HARDCODED alex, not stored custom alex!
        let mut f1 = FindSkinDataMachine::new("alex", None);
        let res1 = f1.step(
            HttpEvent::Wake,
            &mut adapter,
            &storage_cfg,
            &m_cfg,
            &mut backoff,
            &mut metrics,
            1_000,
            1_000_000,
        );
        assert_eq!(res1, HttpStep::Done(HardcodedSkins::alex()));

        // findSkinData("player:steve") ALSO returns hardcoded steve!
        let mut f2 = FindSkinDataMachine::new("player:steve", None);
        let res2 = f2.step(
            HttpEvent::Wake,
            &mut adapter,
            &storage_cfg,
            &m_cfg,
            &mut backoff,
            &mut metrics,
            1_000,
            1_000_000,
        );
        assert_eq!(res2, HttpStep::Done(HardcodedSkins::steve()));

        // Conversely, getSkinDataByIdentifier(ofCustom("alex")) returns stored custom first!
        let recs = RecommendationsState::new();
        let by_id = SkinStorage::get_skin_data_by_identifier(
            &mut adapter,
            &recs,
            &SkinIdentifier::of_custom("alex"),
            1_000,
        );
        assert_eq!(by_id, Some(custom_alex));
    }

    #[test]
    fn quirk_spec02_5_uuid_input_always_hits_network_then_fresh_db_entry_wins() {
        let mut adapter = open_adapter();
        let storage_cfg = StorageConfig::default(); // skinExpiresAfter = 15 min
        let m_cfg = mojang_cfg();
        let mut backoff = RateLimitBackoff::default();
        let mut metrics = MetricsCounter::new();

        let uuid = Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap();
        let db_prop = make_prop(1_000_000, "Notch", "db_hash");
        let net_prop = make_prop(2_000_000, "Notch", "net_hash");
        // Fresh DB entry stored at t=1000
        SkinStorage::set_player_skin_data(&mut adapter, uuid, "Notch", db_prop.clone(), 1_000);

        // getPlayerSkin with UUID input at t=1010 (still fresh!) STILL hits network first
        let mut machine = GetPlayerSkinMachine::new(uuid.to_string(), false, false);
        let req = match machine.step(
            HttpEvent::Wake,
            &mut adapter,
            &storage_cfg,
            &m_cfg,
            &mut backoff,
            &mut metrics,
            1_010,
            1_010_000,
        ) {
            HttpStep::Request(r) => r,
            other => panic!("expected network request for UUID, got {other:?}"),
        };
        assert!(req.url.contains("sessionserver.mojang.com"));

        // Network returns newer skin, but fresh DB entry WINS!
        let body = mojang_profile_json("069a79f444e94726a5befca90e38aaf5", "Notch", &net_prop);
        let done = machine.step(
            HttpEvent::Response(HttpResponse::new(200, body, Vec::new())),
            &mut adapter,
            &storage_cfg,
            &m_cfg,
            &mut backoff,
            &mut metrics,
            1_010,
            1_010_000,
        );
        assert_eq!(
            done,
            HttpStep::Done(Ok(Some(MojangSkinDataResult::of(uuid, db_prop))))
        );
    }

    #[test]
    fn quirk_spec02_6_find_skin_data_returns_expired_player_skin_and_swallows_network_errors() {
        let mut adapter = open_adapter();
        let storage_cfg = StorageConfig::default();
        let m_cfg = mojang_cfg();
        let mut backoff = RateLimitBackoff::default();
        let mut metrics = MetricsCounter::new();

        let uuid = Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap();
        let old_prop = make_prop(1_000_000, "Notch", "old_hash");
        // Stored at t=0 -> expired at t=100_000 (15 min = 900s)
        SkinStorage::set_player_skin_data(&mut adapter, uuid, "Notch", old_prop.clone(), 0);
        adapter.set_cached_uuid(
            "Notch",
            MojangCacheData {
                unique_id: Some(uuid),
                timestamp: 100_000,
            },
        );

        let mut f = FindSkinDataMachine::new("Notch", None);
        let res = f.step(
            HttpEvent::Wake,
            &mut adapter,
            &storage_cfg,
            &m_cfg,
            &mut backoff,
            &mut metrics,
            100_000,
            100_000_000,
        );
        // Returned despite being expired!
        assert_eq!(
            res,
            HttpStep::Done(Some(InputDataResult::of(
                SkinIdentifier::of_player(uuid),
                old_prop
            )))
        );

        // Network failure during UUID lookup inside findSkinData is swallowed with warning -> None
        let mut no_conn_cfg = mojang_cfg();
        no_conn_cfg.no_connections = true;
        let mut f_err = FindSkinDataMachine::new("UncachedUser", None);
        let res_err = f_err.step(
            HttpEvent::Wake,
            &mut adapter,
            &storage_cfg,
            &no_conn_cfg,
            &mut backoff,
            &mut metrics,
            100_000,
            100_000_000,
        );
        assert_eq!(res_err, HttpStep::Done(None));
        assert!(
            f_err
                .take_logs()
                .iter()
                .any(|l| l.message.contains("Failed to find skin data for UncachedUser"))
        );
    }

    #[test]
    fn quirk_spec02_7_timestamp_regression_keeps_old_skin_and_does_not_refresh_db_timestamp() {
        let mut adapter = open_adapter();
        let storage_cfg = StorageConfig::default(); // 15 min = 900s
        let m_cfg = mojang_cfg();
        let mut metrics = MetricsCounter::new();

        let uuid = Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap();
        let stored_prop = make_prop(5_000_000, "Notch", "stored");
        let older_net_prop = make_prop(5_000_000, "Notch", "equal_ts");
        SkinStorage::set_player_skin_data(&mut adapter, uuid, "Notch", stored_prop.clone(), 100);

        // At t=2000, DB entry is expired; network returns equal textures timestamp -> kept, DB timestamp stays 100
        let mut m = UpdatePlayerSkinMachine::new(uuid, false, false, false);
        assert!(matches!(
            m.step(
                HttpEvent::Wake,
                &mut adapter,
                &storage_cfg,
                &m_cfg,
                &mut metrics,
                2_000,
            ),
            HttpStep::Request(_)
        ));
        let body = mojang_profile_json("069a79f444e94726a5befca90e38aaf5", "Notch", &older_net_prop);
        let done = m.step(
            HttpEvent::Response(HttpResponse::new(200, body, Vec::new())),
            &mut adapter,
            &storage_cfg,
            &m_cfg,
            &mut metrics,
            2_000,
        );
        assert_eq!(done, HttpStep::Done(Ok(Some(stored_prop))));
        assert_eq!(
            adapter.get_player_skin_data(uuid).unwrap().unwrap().timestamp,
            100
        );
    }

    #[test]
    fn quirk_spec02_19_20_21_custom_display_name_cleared_and_url_index_rules() {
        let mut adapter = open_adapter();
        let prop = make_prop(1_000, "Notch", "1234");
        SkinStorage::set_custom_skin_data(&mut adapter, "hero", prop.clone());
        SkinStorage::set_custom_skin_display_name(
            &mut adapter,
            "hero",
            ComponentString::new(r#"{"text":"Hero"}"#),
            1_000,
        )
        .unwrap();
        assert!(
            adapter
                .get_custom_skin_data("hero")
                .unwrap()
                .unwrap()
                .display_name
                .is_some()
        );
        // Quirk 19: set_custom_skin_data clears display_name
        SkinStorage::set_custom_skin_data(&mut adapter, "hero", prop.clone());
        assert_eq!(
            adapter
                .get_custom_skin_data("hero")
                .unwrap()
                .unwrap()
                .display_name,
            None
        );

        // Quirk 21: URL index written ONLY when requested_variant is None
        let url = "https://example.com/a.png";
        SkinStorage::set_url_skin_by_response(
            &mut adapter,
            url,
            &MineSkinResponse::of(
                prop.clone(),
                "id1",
                Some(SkinVariant::Slim),
                SkinVariant::Slim,
            ),
        );
        assert_eq!(adapter.get_url_skin_index(url).unwrap(), None);

        SkinStorage::set_url_skin_by_response(
            &mut adapter,
            url,
            &MineSkinResponse::of(prop, "id2", None, SkinVariant::Classic),
        );
        assert_eq!(
            adapter.get_url_skin_index(url).unwrap().unwrap().skin_variant,
            SkinVariant::Classic
        );

        // Quirk 20: remove_skin_data(URL) leaves URL index intact
        SkinStorage::remove_skin_data(
            &mut adapter,
            &SkinIdentifier::of_url(url, Some(SkinVariant::Classic)),
        );
        assert!(
            adapter
                .get_url_skin_data(url, SkinVariant::Classic)
                .unwrap()
                .is_none()
        );
        assert!(adapter.get_url_skin_index(url).unwrap().is_some());
    }

    #[test]
    fn c7_find_or_create_end_to_end_url_mineskin_recommendation_and_mojang() {
        let mut adapter = open_adapter();
        let storage_cfg = StorageConfig::default();
        let m_cfg = mojang_cfg();
        let ms_cfg = mineskin_cfg();
        let mut mojang_backoff = RateLimitBackoff::default();
        let mut ms_limiter = MineSkinLimiter::new();
        let mut metrics = MetricsCounter::new();

        // 1. Recommendation persists as custom skin
        let mut recs = RecommendationsState::new();
        let rec_prop = make_prop(1_000, "Rec", "rec1");
        recs.set_entries(vec![SkinInfo {
            skin_name: "Vampire".to_string(),
            skin_id: "vampire".to_string(),
            value: rec_prop.value.clone(),
            signature: rec_prop.signature.clone(),
        }]);

        let mut m_rec = FindOrCreateSkinDataMachine::new("sr-recommendation-vampire", None);
        let res_rec = m_rec.step(
            HttpEvent::Wake,
            &mut adapter,
            &storage_cfg,
            &recs,
            &m_cfg,
            &mut mojang_backoff,
            &ms_cfg,
            &mut ms_limiter,
            &mut metrics,
            1_000,
            1_000_000,
        );
        assert_eq!(
            res_rec,
            HttpStep::Done(Ok(Some(InputDataResult::of(
                SkinIdentifier::of_custom("sr-recommendation-vampire"),
                rec_prop.clone()
            ))))
        );
        assert!(
            adapter
                .get_custom_skin_data("sr-recommendation-vampire")
                .unwrap()
                .is_some()
        );

        // 2. URL generates via MineSkin, writes URL skin AND URL index (variant_hint = None)
        let url = "https://example.com/fresh.png";
        let mut m_url = FindOrCreateSkinDataMachine::new(url, None);
        let req = match m_url.step(
            HttpEvent::Wake,
            &mut adapter,
            &storage_cfg,
            &recs,
            &m_cfg,
            &mut mojang_backoff,
            &ms_cfg,
            &mut ms_limiter,
            &mut metrics,
            1_000,
            1_000_000,
        ) {
            HttpStep::Request(r) => r,
            other => panic!("expected MineSkin request, got {other:?}"),
        };
        assert!(req.url.contains("mineskin.org"));

        let slim_prop = SkinProperty::of(
            base64_encode(
                r#"{"timestamp":1000,"profileId":"069a79f444e94726a5befca90e38aaf5","profileName":"Slim","textures":{"SKIN":{"url":"https://textures.minecraft.net/texture/slim1","metadata":{"model":"slim"}}}}"#,
            ),
            "sig-slim==",
        );
        let ms_body = format!(
            r#"{{"success":true,"skin":{{"uuid":"ms-uuid-1","texture":{{"data":{{"value":"{}","signature":"{}"}}}}}},"rateLimit":{{"next":{{"relative":1000}}}}}}"#,
            slim_prop.value, slim_prop.signature
        );
        let done_url = m_url.step(
            HttpEvent::Response(HttpResponse::new(200, ms_body, Vec::new())),
            &mut adapter,
            &storage_cfg,
            &recs,
            &m_cfg,
            &mut mojang_backoff,
            &ms_cfg,
            &mut ms_limiter,
            &mut metrics,
            1_000,
            1_000_000,
        );
        assert_eq!(
            done_url,
            HttpStep::Done(Ok(Some(InputDataResult::of(
                SkinIdentifier::of_url(url, Some(SkinVariant::Slim)),
                slim_prop
            ))))
        );
        assert_eq!(
            adapter.get_url_skin_index(url).unwrap().unwrap().skin_variant,
            SkinVariant::Slim
        );

        // 3. MineSkin error propagates exact MineSkin message key
        let mut m_err = FindOrCreateSkinDataMachine::new("https://example.com/fail.png", None);
        assert!(matches!(
            m_err.step(
                HttpEvent::Wake,
                &mut adapter,
                &storage_cfg,
                &recs,
                &m_cfg,
                &mut mojang_backoff,
                &ms_cfg,
                &mut ms_limiter,
                &mut metrics,
                2_000,
                2_000_000,
            ),
            HttpStep::Request(_)
        ));
        let err_done = m_err.step(
            HttpEvent::Response(HttpResponse::new(
                400,
                r#"{"errors":[{"code":"invalid_image","message":"bad"}]}"#,
                Vec::new(),
            )),
            &mut adapter,
            &storage_cfg,
            &recs,
            &m_cfg,
            &mut mojang_backoff,
            &ms_cfg,
            &mut ms_limiter,
            &mut metrics,
            2_000,
            2_000_000,
        );
        assert_eq!(
            err_done,
            HttpStep::Done(Err(SkinsError::mine_skin(Message::ErrorInvalidUrlskin, vec![])))
        );

        // 4. custom:missing returns Ok(None) without hitting Mojang
        let mut m_custom_miss = FindOrCreateSkinDataMachine::new("custom:missing", None);
        let res_cm = m_custom_miss.step(
            HttpEvent::Wake,
            &mut adapter,
            &storage_cfg,
            &recs,
            &m_cfg,
            &mut mojang_backoff,
            &ms_cfg,
            &mut ms_limiter,
            &mut metrics,
            2_000,
            2_000_000,
        );
        assert_eq!(res_cm, HttpStep::Done(Ok(None)));
    }

    #[test]
    fn preload_default_skins_skips_random_and_removes_failing_in_memory_only() {
        let mut adapter = open_adapter();
        let mut storage_cfg = StorageConfig::default();
        storage_cfg.default_skins.enabled = true;
        storage_cfg.default_skins.list = vec![
            "https://example.com/broken.png".to_string(),
            "<random>".to_string(),
        ];
        let recs = RecommendationsState::new();
        let m_cfg = mojang_cfg();
        let mut ms_cfg = mineskin_cfg();
        ms_cfg.no_connections = true;
        let mut mojang_backoff = RateLimitBackoff::default();
        let mut ms_limiter = MineSkinLimiter::new();
        let mut metrics = MetricsCounter::new();

        let mut preloader = PreloadDefaultSkinsMachine::new(&storage_cfg);
        let step = preloader.step(
            HttpEvent::Wake,
            &mut adapter,
            &mut storage_cfg,
            &recs,
            &m_cfg,
            &mut mojang_backoff,
            &ms_cfg,
            &mut ms_limiter,
            &mut metrics,
            1_000,
            1_000_000,
        );
        assert_eq!(
            step,
            HttpStep::Done(PreloadReport {
                removed: vec!["https://example.com/broken.png".to_string()],
                disabled_feature: false,
            })
        );
        assert_eq!(storage_cfg.default_skins.list, vec!["<random>".to_string()]);
        assert!(storage_cfg.default_skins.enabled);
    }

    #[test]
    fn quirk_spec02_10_custom_skin_names_only_lowercased_in_storage() {
        let mut adapter = open_adapter();
        let prop = make_prop(1_000, "Hero", "1111");
        SkinStorage::set_custom_skin_data(&mut adapter, "My_Skin-Name", prop.clone());
        let stored = adapter.get_custom_skin_data("MY_SKIN-NAME").unwrap();
        assert_eq!(stored.unwrap().property, prop);
    }

    #[test]
    fn quirk_spec02_24_url_identifier_without_variant_does_not_panic() {
        let mut adapter = open_adapter();
        let url_no_var = SkinIdentifier::of_url("https://example.com/novar.png", None);
        assert_eq!(
            SkinStorage::get_skin_data_by_identifier(&mut adapter, &RecommendationsState::new(), &url_no_var, 1_000),
            None
        );
        // Removing a URL identifier with variant = None is a safe no-op (no NPE/panic)
        SkinStorage::remove_skin_data(&mut adapter, &url_no_var);
    }

    #[test]
    fn quirk_spec02_26_player_skin_last_known_name_from_textures_profile_name() {
        let mut adapter = open_adapter();
        let uuid = Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap();
        let prop = make_prop(2_000, "ProfilePayloadName", "abcd");
        SkinStorage::set_player_skin_data(
            &mut adapter,
            uuid,
            "CallerName",
            prop,
            5_000,
        );
        let saved = adapter.get_player_skin_data(uuid).unwrap().unwrap();
        // Spec02 §12 Quirk 26: set_player_skin_data stores the caller-provided last_known_name,
        // and update_player_skin_data populates it from textures.profileName at fetch time.
        assert_eq!(saved.last_known_name, "CallerName");

        // Now verify UpdatePlayerSkinMachine records profileName from the textures payload
        let storage_cfg = StorageConfig::default();
        let m_cfg = mojang_cfg();
        let mut metrics = MetricsCounter::new();
        let fresh_prop = make_prop(9_000, "ActualProfileName", "ef01");
        let mut m = UpdatePlayerSkinMachine::new(uuid, true, false, false);
        assert!(matches!(
            m.step(HttpEvent::Wake, &mut adapter, &storage_cfg, &m_cfg, &mut metrics, 6_000),
            HttpStep::Request(_)
        ));
        let body = mojang_profile_json("069a79f444e94726a5befca90e38aaf5", "WireName", &fresh_prop);
        let done = m.step(
            HttpEvent::Response(HttpResponse::new(200, body, Vec::new())),
            &mut adapter,
            &storage_cfg,
            &m_cfg,
            &mut metrics,
            6_000,
        );
        assert_eq!(done, HttpStep::Done(Ok(Some(fresh_prop))));
        let updated = adapter.get_player_skin_data(uuid).unwrap().unwrap();
        assert_eq!(updated.last_known_name, "ActualProfileName");
    }
}
