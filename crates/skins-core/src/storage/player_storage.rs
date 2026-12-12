//! Player skin selection, history, favourites, and join-time resolution chain
//! (`storage/PlayerStorageImpl.java`, spec02 §8, Plan B2).

use uuid::Uuid;

use crate::config::{CommandsConfig, LoginConfig, StorageConfig};
use crate::connections::http::{HttpEvent, HttpStep};
use crate::connections::mineskin::{MineSkinLimiter, MineSkinSettings};
use crate::connections::mojang::MojangSettings;
use crate::connections::recommendations::RecommendationsState;
use crate::connections::{MetricsCounter, Rng};
use crate::error::SkinsError;
use crate::model::{
    FavouriteData, HistoryData, InputDataResult, MojangSkinDataResult, PlayerData, SkinIdentifier,
    SkinProperty,
};
use crate::storage::skin_storage::{
    FindOrCreateSkinDataMachine, GetPlayerSkinMachine, RECOMMENDATION_PREFIX, SkinStorage,
};
use crate::storage::{LogLevel, StorageAdapter, StorageLog};
use crate::utils::RateLimitBackoff;

/// Result of resolving a player's effective skin (identifier plus optional property).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerStorageResult {
    pub identifier: SkinIdentifier,
    pub property: Option<SkinProperty>,
}

/// Pure facade for player-record, history, and favourites operations (`PlayerStorageImpl`,
/// spec02 §8.1–§8.3).
#[derive(Debug, Default, Clone, Copy)]
pub struct PlayerStorage;

impl PlayerStorage {
    // --- Simple accessors (spec02 §8.1) ---

    #[must_use]
    pub fn get_skin_id_of_player<A: StorageAdapter>(
        adapter: &mut A,
        uuid: Uuid,
        now_secs: i64,
    ) -> Option<SkinIdentifier> {
        adapter.set_now_secs(now_secs);
        adapter
            .get_player_data(uuid)
            .ok()
            .flatten()
            .and_then(|d| d.skin_identifier)
    }

    pub fn set_skin_id_of_player<A: StorageAdapter>(
        adapter: &mut A,
        uuid: Uuid,
        identifier: SkinIdentifier,
        now_secs: i64,
    ) {
        let mut data = Self::get_player_data_or_default(adapter, uuid, now_secs);
        data.skin_identifier = Some(identifier);
        adapter.set_player_data(uuid, &data);
    }

    pub fn remove_skin_id_of_player<A: StorageAdapter>(
        adapter: &mut A,
        uuid: Uuid,
        now_secs: i64,
    ) {
        let mut data = Self::get_player_data_or_default(adapter, uuid, now_secs);
        data.skin_identifier = None;
        adapter.set_player_data(uuid, &data);
    }

    #[must_use]
    pub fn is_offline_mode_warning_dismissed<A: StorageAdapter>(
        adapter: &mut A,
        uuid: Uuid,
        now_secs: i64,
    ) -> bool {
        adapter.set_now_secs(now_secs);
        adapter
            .get_player_data(uuid)
            .ok()
            .flatten()
            .is_some_and(|d| d.offline_mode_warning_dismissed)
    }

    pub fn set_offline_mode_warning_dismissed<A: StorageAdapter>(
        adapter: &mut A,
        uuid: Uuid,
        dismissed: bool,
        now_secs: i64,
    ) {
        let mut data = Self::get_player_data_or_default(adapter, uuid, now_secs);
        data.offline_mode_warning_dismissed = dismissed;
        adapter.set_player_data(uuid, &data);
    }

    #[must_use]
    pub fn get_skin_of_player<A: StorageAdapter>(
        adapter: &mut A,
        recommendations: &RecommendationsState,
        uuid: Uuid,
        now_secs: i64,
    ) -> Option<SkinProperty> {
        let id = Self::get_skin_id_of_player(adapter, uuid, now_secs)?;
        SkinStorage::get_skin_data_by_identifier(adapter, recommendations, &id, now_secs)
    }

    fn get_player_data_or_default<A: StorageAdapter>(
        adapter: &mut A,
        uuid: Uuid,
        now_secs: i64,
    ) -> PlayerData {
        adapter.set_now_secs(now_secs);
        adapter
            .get_player_data(uuid)
            .ok()
            .flatten()
            .unwrap_or_else(|| PlayerData::of(uuid, None, false))
    }

    // --- History (spec02 §8.2) ---

    fn max_history(commands_cfg: &CommandsConfig) -> usize {
        usize::try_from(commands_cfg.max_history_length.max(0)).unwrap_or(0)
    }

    #[must_use]
    pub fn get_top_of_history<A: StorageAdapter>(
        adapter: &mut A,
        commands_cfg: &CommandsConfig,
        uuid: Uuid,
        skip: usize,
        now_secs: i64,
    ) -> Option<HistoryData> {
        let max = Self::max_history(commands_cfg);
        if skip >= max {
            return None;
        }
        adapter.set_now_secs(now_secs);
        adapter
            .get_player_history(uuid, skip, 1)
            .ok()
            .and_then(|mut list| list.drain(..).next())
    }

    #[must_use]
    pub fn get_history_count<A: StorageAdapter>(
        adapter: &mut A,
        commands_cfg: &CommandsConfig,
        uuid: Uuid,
        now_secs: i64,
    ) -> usize {
        let max = Self::max_history(commands_cfg);
        adapter.set_now_secs(now_secs);
        adapter
            .get_player_history_count(uuid)
            .map_or(0, |count| count.min(max))
    }

    #[must_use]
    pub fn get_history_entries<A: StorageAdapter>(
        adapter: &mut A,
        commands_cfg: &CommandsConfig,
        uuid: Uuid,
        skip: usize,
        limit: usize,
        now_secs: i64,
    ) -> Vec<HistoryData> {
        let max = Self::max_history(commands_cfg);
        if skip >= max {
            return Vec::new();
        }
        let effective_limit = limit.min(max - skip);
        adapter.set_now_secs(now_secs);
        adapter
            .get_player_history(uuid, skip, effective_limit)
            .unwrap_or_default()
    }

    pub fn push_to_history<A: StorageAdapter>(
        adapter: &mut A,
        commands_cfg: &CommandsConfig,
        uuid: Uuid,
        data: HistoryData,
        now_secs: i64,
    ) {
        let max = Self::max_history(commands_cfg);
        if max == 0 {
            return;
        }
        if let Some(top) = Self::get_top_of_history(adapter, commands_cfg, uuid, 0, now_secs)
            && top.skin_identifier == data.skin_identifier
        {
            return;
        }
        adapter.set_now_secs(now_secs);
        adapter.add_player_history(uuid, data);
        adapter.trim_player_history(uuid, max);
    }

    pub fn remove_from_history<A: StorageAdapter>(
        adapter: &mut A,
        uuid: Uuid,
        data: &HistoryData,
    ) {
        adapter.remove_player_history(uuid, data.timestamp);
    }

    // --- Favourites (spec02 §8.3) ---

    fn max_favourites(commands_cfg: &CommandsConfig) -> usize {
        usize::try_from(commands_cfg.max_favourite_length.max(0)).unwrap_or(0)
    }

    #[must_use]
    pub fn get_favourite_data<A: StorageAdapter>(
        adapter: &mut A,
        commands_cfg: &CommandsConfig,
        uuid: Uuid,
        identifier: &SkinIdentifier,
        now_secs: i64,
    ) -> Option<FavouriteData> {
        let max = Self::max_favourites(commands_cfg);
        if max == 0 {
            return None;
        }
        adapter.set_now_secs(now_secs);
        adapter
            .get_player_favourites(uuid, 0, max)
            .ok()
            .and_then(|list| {
                list.into_iter()
                    .find(|fav| &fav.skin_identifier == identifier)
            })
    }

    #[must_use]
    pub fn get_favourite_count<A: StorageAdapter>(
        adapter: &mut A,
        commands_cfg: &CommandsConfig,
        uuid: Uuid,
        now_secs: i64,
    ) -> usize {
        let max = Self::max_favourites(commands_cfg);
        adapter.set_now_secs(now_secs);
        adapter
            .get_player_favourite_count(uuid)
            .map_or(0, |count| count.min(max))
    }

    #[must_use]
    pub fn get_favourite_entries<A: StorageAdapter>(
        adapter: &mut A,
        commands_cfg: &CommandsConfig,
        uuid: Uuid,
        skip: usize,
        limit: usize,
        now_secs: i64,
    ) -> Vec<FavouriteData> {
        let max = Self::max_favourites(commands_cfg);
        if skip >= max {
            return Vec::new();
        }
        let effective_limit = limit.min(max - skip);
        adapter.set_now_secs(now_secs);
        adapter
            .get_player_favourites(uuid, skip, effective_limit)
            .unwrap_or_default()
    }

    pub fn add_favourite<A: StorageAdapter>(
        adapter: &mut A,
        commands_cfg: &CommandsConfig,
        uuid: Uuid,
        data: FavouriteData,
        now_secs: i64,
    ) {
        let max = Self::max_favourites(commands_cfg);
        if max == 0 {
            return;
        }
        if Self::get_favourite_data(adapter, commands_cfg, uuid, &data.skin_identifier, now_secs)
            .is_some()
        {
            return;
        }
        adapter.set_now_secs(now_secs);
        adapter.add_player_favourite(uuid, data);
        adapter.trim_player_favourites(uuid, max);
    }

    pub fn remove_favourite<A: StorageAdapter>(
        adapter: &mut A,
        uuid: Uuid,
        identifier: &SkinIdentifier,
    ) {
        adapter.remove_player_favourite(uuid, identifier);
    }
}

// ---------------------------------------------------------------------------
// GetSkinForPlayerMachine (spec02 §8.4)
// ---------------------------------------------------------------------------

/// Resumable state machine implementing `PlayerStorageImpl.getSkinForPlayerResult`
/// (spec02 §8.4, Plan B2).
#[derive(Debug)]
pub struct GetSkinForPlayerMachine {
    uuid: Uuid,
    player_name: String,
    is_online_mode: bool,
    is_bedrock: bool,
    require_property: bool,
    state: GetSkinForPlayerState,
    logs: Vec<StorageLog>,
}

#[derive(Debug)]
enum GetSkinForPlayerState {
    Start,
    FetchingPremium {
        default_skins_enabled: bool,
        machine: GetPlayerSkinMachine,
    },
    FetchingDefault {
        selected: String,
        machine: FindOrCreateSkinDataMachine,
    },
    Done,
}

impl GetSkinForPlayerMachine {
    /// Full resolution for `getSkinForPlayer(uuid, name, isOnlineMode)` (`require_property = true`).
    #[must_use]
    pub fn for_property(
        uuid: Uuid,
        player_name: impl Into<String>,
        is_online_mode: bool,
        is_bedrock: bool,
    ) -> Self {
        Self {
            uuid,
            player_name: player_name.into(),
            is_online_mode,
            is_bedrock,
            require_property: true,
            state: GetSkinForPlayerState::Start,
            logs: Vec::new(),
        }
    }

    /// Identifier-only resolution for `getSkinIdForPlayer(uuid, name, isOnlineMode)`
    /// (`require_property = false`).
    #[must_use]
    pub fn for_id(
        uuid: Uuid,
        player_name: impl Into<String>,
        is_online_mode: bool,
        is_bedrock: bool,
    ) -> Self {
        Self {
            uuid,
            player_name: player_name.into(),
            is_online_mode,
            is_bedrock,
            require_property: false,
            state: GetSkinForPlayerState::Start,
            logs: Vec::new(),
        }
    }

    pub fn take_logs(&mut self) -> Vec<StorageLog> {
        std::mem::take(&mut self.logs)
    }

    /// The player this machine resolves.
    #[must_use]
    pub fn uuid(&self) -> Uuid {
        self.uuid
    }

    /// The name of the player this machine resolves.
    #[must_use]
    pub fn player_name(&self) -> &str {
        &self.player_name
    }

    /// Mark the player as a Bedrock player (Java asks `FloodgateUtil.isFloodgateBedrockPlayer(uuid)`
    /// inside `getSkinForPlayer`, so every caller gets the rule; the plugin decides it from the uuid
    /// when the job is spawned). Only effective before the first step.
    pub fn set_bedrock(&mut self, is_bedrock: bool) {
        if matches!(self.state, GetSkinForPlayerState::Start) {
            self.is_bedrock = is_bedrock;
        }
    }

    /// Advance the join-time resolution chain.
    #[allow(clippy::too_many_arguments)]
    pub fn step<A: StorageAdapter, R: Rng>(
        &mut self,
        event: HttpEvent,
        adapter: &mut A,
        storage_cfg: &StorageConfig,
        login_cfg: &LoginConfig,
        recommendations: &RecommendationsState,
        mojang_settings: &MojangSettings,
        mojang_backoff: &mut RateLimitBackoff,
        mineskin_settings: &MineSkinSettings,
        mineskin_limiter: &mut MineSkinLimiter,
        metrics: &mut MetricsCounter,
        rng: &mut R,
        now_secs: i64,
        now_ms: i64,
    ) -> HttpStep<Result<Option<PlayerStorageResult>, SkinsError>> {
        match std::mem::replace(&mut self.state, GetSkinForPlayerState::Done) {
            GetSkinForPlayerState::Start => {
                // Step 1: Explicitly set skin.
                if let Some(set_skin) =
                    PlayerStorage::get_skin_id_of_player(adapter, self.uuid, now_secs)
                {
                    if self.require_property {
                        // Spec02 §8.4 step 1 & §12 Quirk 4: if stored data is missing, return
                        // empty with NO fallback to defaults/premium.
                        let prop = SkinStorage::get_skin_data_by_identifier(
                            adapter,
                            recommendations,
                            &set_skin,
                            now_secs,
                        );
                        return HttpStep::Done(Ok(prop.map(|p| PlayerStorageResult {
                            identifier: set_skin,
                            property: Some(p),
                        })));
                    }
                    return HttpStep::Done(Ok(Some(PlayerStorageResult {
                        identifier: set_skin,
                        property: None,
                    })));
                }

                // Step 2: Bedrock player (PARITY D15; Java: the Floodgate rule, which stops here).
                // On Pumpkin a Bedrock player has no `textures` at all, so Java viewers see
                // Steve/Alex: the default skins apply like for any player without a skin. Never
                // the own-skin lookup: a Bedrock name is not a Java account name (`platform`).
                if self.is_bedrock {
                    self.logs.push(StorageLog::new(
                        LogLevel::Debug,
                        format!(
                            "Player {} is a Bedrock player, not searching for a Java skin by name.",
                            self.player_name
                        ),
                    ));
                    if !storage_cfg.default_skins.enabled {
                        return HttpStep::Done(Ok(None));
                    }
                    return self.start_default_skin(
                        adapter,
                        storage_cfg,
                        recommendations,
                        mojang_settings,
                        mojang_backoff,
                        mineskin_settings,
                        mineskin_limiter,
                        metrics,
                        rng,
                        now_secs,
                        now_ms,
                    );
                }

                // Step 3: Online-mode player without login.alwaysApplyPremium.
                if self.is_online_mode && !login_cfg.always_apply_premium {
                    return HttpStep::Done(Ok(None));
                }

                // Step 4: Default skins with applyForPremium skips Mojang premium lookup.
                let default_skins_enabled = storage_cfg.default_skins.enabled;
                if default_skins_enabled && storage_cfg.default_skins.apply_for_premium {
                    return self.start_default_skin(
                        adapter,
                        storage_cfg,
                        recommendations,
                        mojang_settings,
                        mojang_backoff,
                        mineskin_settings,
                        mineskin_limiter,
                        metrics,
                        rng,
                        now_secs,
                        now_ms,
                    );
                }

                // Step 5: Own premium skin by name.
                let mut machine = GetPlayerSkinMachine::new(&self.player_name, false, false);
                let step = machine.step(
                    HttpEvent::Wake,
                    adapter,
                    storage_cfg,
                    mojang_settings,
                    mojang_backoff,
                    metrics,
                    now_secs,
                    now_ms,
                );
                self.handle_premium_step(
                    default_skins_enabled,
                    machine,
                    step,
                    adapter,
                    storage_cfg,
                    recommendations,
                    mojang_settings,
                    mojang_backoff,
                    mineskin_settings,
                    mineskin_limiter,
                    metrics,
                    rng,
                    now_secs,
                    now_ms,
                )
            }
            GetSkinForPlayerState::FetchingPremium {
                default_skins_enabled,
                mut machine,
            } => {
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
                self.handle_premium_step(
                    default_skins_enabled,
                    machine,
                    step,
                    adapter,
                    storage_cfg,
                    recommendations,
                    mojang_settings,
                    mojang_backoff,
                    mineskin_settings,
                    mineskin_limiter,
                    metrics,
                    rng,
                    now_secs,
                    now_ms,
                )
            }
            GetSkinForPlayerState::FetchingDefault {
                selected,
                mut machine,
            } => {
                let step = machine.step(
                    event,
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
                );
                self.handle_default_step(selected, machine, step)
            }
            GetSkinForPlayerState::Done => HttpStep::Done(Err(SkinsError::data_request(
                "GetSkinForPlayerMachine already finished",
            ))),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_premium_step<A: StorageAdapter, R: Rng>(
        &mut self,
        default_skins_enabled: bool,
        mut machine: GetPlayerSkinMachine,
        step: HttpStep<Result<Option<MojangSkinDataResult>, SkinsError>>,
        adapter: &mut A,
        storage_cfg: &StorageConfig,
        recommendations: &RecommendationsState,
        mojang_settings: &MojangSettings,
        mojang_backoff: &mut RateLimitBackoff,
        mineskin_settings: &MineSkinSettings,
        mineskin_limiter: &mut MineSkinLimiter,
        metrics: &mut MetricsCounter,
        rng: &mut R,
        now_secs: i64,
        now_ms: i64,
    ) -> HttpStep<Result<Option<PlayerStorageResult>, SkinsError>> {
        match step {
            HttpStep::Request(req) => {
                self.state = GetSkinForPlayerState::FetchingPremium {
                    default_skins_enabled,
                    machine,
                };
                HttpStep::Request(req)
            }
            HttpStep::WaitUntil { wake_at_ms } => {
                self.state = GetSkinForPlayerState::FetchingPremium {
                    default_skins_enabled,
                    machine,
                };
                HttpStep::WaitUntil { wake_at_ms }
            }
            HttpStep::Done(Ok(Some(res))) => {
                self.logs.extend(machine.take_logs());
                HttpStep::Done(Ok(Some(PlayerStorageResult {
                    identifier: SkinIdentifier::of_player(res.unique_id),
                    property: Some(res.skin_property),
                })))
            }
            HttpStep::Done(Ok(None)) => {
                self.logs.extend(machine.take_logs());
                if default_skins_enabled {
                    self.start_default_skin(
                        adapter,
                        storage_cfg,
                        recommendations,
                        mojang_settings,
                        mojang_backoff,
                        mineskin_settings,
                        mineskin_limiter,
                        metrics,
                        rng,
                        now_secs,
                        now_ms,
                    )
                } else {
                    HttpStep::Done(Ok(None))
                }
            }
            HttpStep::Done(Err(err)) => {
                self.logs.extend(machine.take_logs());
                HttpStep::Done(Err(err))
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn start_default_skin<A: StorageAdapter, R: Rng>(
        &mut self,
        adapter: &mut A,
        storage_cfg: &StorageConfig,
        recommendations: &RecommendationsState,
        mojang_settings: &MojangSettings,
        mojang_backoff: &mut RateLimitBackoff,
        mineskin_settings: &MineSkinSettings,
        mineskin_limiter: &mut MineSkinLimiter,
        metrics: &mut MetricsCounter,
        rng: &mut R,
        now_secs: i64,
        now_ms: i64,
    ) -> HttpStep<Result<Option<PlayerStorageResult>, SkinsError>> {
        let skins = &storage_cfg.default_skins.list;
        let selected_raw = match skins.len() {
            0 => return HttpStep::Done(Ok(None)),
            1 => match skins.first() {
                Some(s) => s.clone(),
                None => return HttpStep::Done(Ok(None)),
            },
            len => {
                let idx = rng.gen_range_usize(len);
                match skins.get(idx) {
                    Some(s) => s.clone(),
                    None => return HttpStep::Done(Ok(None)),
                }
            }
        };

        let selected = if selected_raw.eq_ignore_ascii_case("<random>") {
            match recommendations.get_random_recommendation(rng) {
                Some(rec) => format!("{RECOMMENDATION_PREFIX}{}", rec.skin_id),
                None => {
                    self.logs.push(StorageLog::new(
                        LogLevel::Warning,
                        "No recommendations available for default skin, please ensure SkinsRestorer can reach the internet.",
                    ));
                    return HttpStep::Done(Ok(None));
                }
            }
        } else {
            selected_raw
        };

        let mut machine = FindOrCreateSkinDataMachine::new(&selected, None);
        let step = machine.step(
            HttpEvent::Wake,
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
        );
        self.handle_default_step(selected, machine, step)
    }

    fn handle_default_step(
        &mut self,
        selected: String,
        mut machine: FindOrCreateSkinDataMachine,
        step: HttpStep<Result<Option<InputDataResult>, SkinsError>>,
    ) -> HttpStep<Result<Option<PlayerStorageResult>, SkinsError>> {
        match step {
            HttpStep::Request(req) => {
                self.state = GetSkinForPlayerState::FetchingDefault { selected, machine };
                HttpStep::Request(req)
            }
            HttpStep::WaitUntil { wake_at_ms } => {
                self.state = GetSkinForPlayerState::FetchingDefault { selected, machine };
                HttpStep::WaitUntil { wake_at_ms }
            }
            HttpStep::Done(Ok(opt)) => {
                self.logs.extend(machine.take_logs());
                HttpStep::Done(Ok(opt.map(|res| PlayerStorageResult {
                    identifier: res.identifier,
                    property: Some(res.property),
                })))
            }
            HttpStep::Done(Err(e)) => {
                self.logs.extend(machine.take_logs());
                self.logs.push(StorageLog::new(
                    LogLevel::Warning,
                    format!("Failed to get default skin data for {selected}: {e}"),
                ));
                HttpStep::Done(Ok(None))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::GuiConfig;
    use crate::connections::http::{HttpResponse, plugin_user_agent};
    use crate::connections::recommendations::SkinInfo;
    use crate::connections::SplitMix64;
    use crate::storage::file_adapter::FileAdapter;
    use crate::storage::fs::MemFs;
    use crate::storage::hardcoded::HardcodedSkins;

    fn open_adapter() -> FileAdapter<MemFs> {
        FileAdapter::open(MemFs::new(), GuiConfig::default(), 1_000).unwrap()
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

    #[test]
    fn history_dedups_top_trims_to_max_and_favourites_dedup_and_trim() {
        let mut adapter = open_adapter();
        let cmd_cfg = CommandsConfig {
            max_history_length: 2,
            max_favourite_length: 2,
            ..Default::default()
        };
        let p = Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap();

        let s1 = SkinIdentifier::of_custom("one");
        let s2 = SkinIdentifier::of_custom("two");
        let s3 = SkinIdentifier::of_custom("three");

        // Push s1 twice -> second is ignored (same top identifier)
        PlayerStorage::push_to_history(
            &mut adapter,
            &cmd_cfg,
            p,
            HistoryData::of(10, s1.clone()),
            10,
        );
        PlayerStorage::push_to_history(
            &mut adapter,
            &cmd_cfg,
            p,
            HistoryData::of(11, s1.clone()),
            11,
        );
        assert_eq!(PlayerStorage::get_history_count(&mut adapter, &cmd_cfg, p, 11), 1);

        // Push s2, s3 -> trimmed to max=2 (keeps s3, s2)
        PlayerStorage::push_to_history(
            &mut adapter,
            &cmd_cfg,
            p,
            HistoryData::of(20, s2.clone()),
            20,
        );
        PlayerStorage::push_to_history(
            &mut adapter,
            &cmd_cfg,
            p,
            HistoryData::of(30, s3.clone()),
            30,
        );
        assert_eq!(PlayerStorage::get_history_count(&mut adapter, &cmd_cfg, p, 30), 2);
        let entries = PlayerStorage::get_history_entries(&mut adapter, &cmd_cfg, p, 0, 10, 30);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].skin_identifier, s3);
        assert_eq!(entries[1].skin_identifier, s2);
        assert_eq!(
            PlayerStorage::get_top_of_history(&mut adapter, &cmd_cfg, p, 1, 30)
                .unwrap()
                .skin_identifier,
            s2
        );
        // skip >= max returns empty
        assert!(PlayerStorage::get_history_entries(&mut adapter, &cmd_cfg, p, 2, 10, 30).is_empty());

        // Favourites: duplicate ignored, trims to max=2
        PlayerStorage::add_favourite(
            &mut adapter,
            &cmd_cfg,
            p,
            FavouriteData::of(10, s1.clone()),
            10,
        );
        PlayerStorage::add_favourite(
            &mut adapter,
            &cmd_cfg,
            p,
            FavouriteData::of(15, s1.clone()),
            15,
        );
        assert_eq!(
            PlayerStorage::get_favourite_count(&mut adapter, &cmd_cfg, p, 15),
            1
        );
        PlayerStorage::add_favourite(
            &mut adapter,
            &cmd_cfg,
            p,
            FavouriteData::of(20, s2.clone()),
            20,
        );
        PlayerStorage::add_favourite(
            &mut adapter,
            &cmd_cfg,
            p,
            FavouriteData::of(30, s3.clone()),
            30,
        );
        assert_eq!(
            PlayerStorage::get_favourite_count(&mut adapter, &cmd_cfg, p, 30),
            2
        );
        assert!(PlayerStorage::get_favourite_data(&mut adapter, &cmd_cfg, p, &s1, 30).is_none());
        assert!(PlayerStorage::get_favourite_data(&mut adapter, &cmd_cfg, p, &s3, 30).is_some());
    }

    #[test]
    fn quirk_spec02_4_set_skin_with_missing_data_returns_empty_without_fallback() {
        let mut adapter = open_adapter();
        let mut storage_cfg = StorageConfig::default();
        storage_cfg.default_skins.enabled = true;
        storage_cfg.default_skins.list = vec!["steve".to_string()];
        let login_cfg = LoginConfig::default();
        let recs = RecommendationsState::new();
        let m_cfg = mojang_cfg();
        let ms_cfg = mineskin_cfg();
        let mut mojang_backoff = RateLimitBackoff::default();
        let mut ms_limiter = MineSkinLimiter::new();
        let mut metrics = MetricsCounter::new();
        let mut rng = SplitMix64::new(1);

        let p = Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap();
        PlayerStorage::set_skin_id_of_player(
            &mut adapter,
            p,
            SkinIdentifier::of_custom("deleted_skin"),
            1_000,
        );

        let mut m = GetSkinForPlayerMachine::for_property(p, "Steve", false, false);
        let res = m.step(
            HttpEvent::Wake,
            &mut adapter,
            &storage_cfg,
            &login_cfg,
            &recs,
            &m_cfg,
            &mut mojang_backoff,
            &ms_cfg,
            &mut ms_limiter,
            &mut metrics,
            &mut rng,
            1_000,
            1_000_000,
        );
        assert_eq!(res, HttpStep::Done(Ok(None)));

        let mut m_id = GetSkinForPlayerMachine::for_id(p, "Steve", false, false);
        let res_id = m_id.step(
            HttpEvent::Wake,
            &mut adapter,
            &storage_cfg,
            &login_cfg,
            &recs,
            &m_cfg,
            &mut mojang_backoff,
            &ms_cfg,
            &mut ms_limiter,
            &mut metrics,
            &mut rng,
            1_000,
            1_000_000,
        );
        assert_eq!(
            res_id,
            HttpStep::Done(Ok(Some(PlayerStorageResult {
                identifier: SkinIdentifier::of_custom("deleted_skin"),
                property: None,
            })))
        );
    }

    /// First step of a resolution with fresh limiters (`now` = 1 000 s).
    fn first_step(
        m: &mut GetSkinForPlayerMachine,
        adapter: &mut FileAdapter<MemFs>,
        storage_cfg: &StorageConfig,
        login_cfg: &LoginConfig,
    ) -> HttpStep<Result<Option<PlayerStorageResult>, SkinsError>> {
        m.step(
            HttpEvent::Wake,
            adapter,
            storage_cfg,
            login_cfg,
            &RecommendationsState::new(),
            &mojang_cfg(),
            &mut RateLimitBackoff::default(),
            &mineskin_cfg(),
            &mut MineSkinLimiter::new(),
            &mut MetricsCounter::new(),
            &mut SplitMix64::new(1),
            1_000,
            1_000_000,
        )
    }

    /// PARITY D15 matrix: a Bedrock player never gets the own-skin lookup by name, whatever the
    /// online mode and `login.alwaysApplyPremium` say; without default skins nothing is resolved.
    #[test]
    fn bedrock_without_default_skins_resolves_nothing_and_requests_nothing() {
        let mut adapter = open_adapter();
        let storage_cfg = StorageConfig::default();
        assert!(!storage_cfg.default_skins.enabled);
        let p = Uuid::parse_str("00000000-0000-0000-0000-0000000000b1").unwrap();
        for online in [false, true] {
            for always in [false, true] {
                let login_cfg = LoginConfig {
                    always_apply_premium: always,
                    ..LoginConfig::default()
                };
                let mut m = GetSkinForPlayerMachine::for_property(p, "Some_Player", online, true);
                assert_eq!(
                    first_step(&mut m, &mut adapter, &storage_cfg, &login_cfg),
                    HttpStep::Done(Ok(None)),
                    "online={online} always={always}"
                );
                let logs = m.take_logs();
                assert!(logs.iter().any(|l| l.message.contains("is a Bedrock player")));
            }
        }
        // The same Java player (offline mode) would look their name up at Mojang.
        let mut java = GetSkinForPlayerMachine::for_property(p, "Some_Player", false, false);
        assert!(matches!(
            first_step(&mut java, &mut adapter, &storage_cfg, &LoginConfig::default()),
            HttpStep::Request(_)
        ));
    }

    /// Default skins apply to a Bedrock player, also when `applyForPremium` is off and the
    /// server is in online mode (a Bedrock player has no Mojang skin to keep).
    #[test]
    fn bedrock_gets_default_skin_regardless_of_online_mode_and_apply_for_premium() {
        let mut adapter = open_adapter();
        let mut storage_cfg = StorageConfig::default();
        storage_cfg.default_skins.enabled = true;
        storage_cfg.default_skins.apply_for_premium = false;
        storage_cfg.default_skins.list = vec!["steve".to_string()];
        let steve = HardcodedSkins::steve().unwrap();
        let p = Uuid::parse_str("00000000-0000-0000-0000-0000000000b2").unwrap();
        for online in [false, true] {
            let mut m = GetSkinForPlayerMachine::for_property(p, "Some_Player", online, true);
            assert_eq!(
                first_step(&mut m, &mut adapter, &storage_cfg, &LoginConfig::default()),
                HttpStep::Done(Ok(Some(PlayerStorageResult {
                    identifier: steve.identifier.clone(),
                    property: Some(steve.property.clone()),
                }))),
                "online={online}"
            );
        }
        // The identifier-only variant (`/skin` info paths) follows the same chain.
        let mut m_id = GetSkinForPlayerMachine::for_id(p, "Some_Player", false, true);
        assert!(matches!(
            first_step(&mut m_id, &mut adapter, &storage_cfg, &LoginConfig::default()),
            HttpStep::Done(Ok(Some(PlayerStorageResult { .. })))
        ));
    }

    /// A stored skin wins for Bedrock players exactly as for Java players (step 1).
    #[test]
    fn bedrock_with_stored_skin_gets_it() {
        let mut adapter = open_adapter();
        let mut storage_cfg = StorageConfig::default();
        storage_cfg.default_skins.enabled = true;
        storage_cfg.default_skins.list = vec!["steve".to_string()];
        let alex = HardcodedSkins::alex().unwrap();
        let p = Uuid::parse_str("00000000-0000-0000-0000-0000000000b3").unwrap();
        PlayerStorage::set_skin_id_of_player(&mut adapter, p, alex.identifier.clone(), 1_000);
        let mut m = GetSkinForPlayerMachine::for_property(p, "Some_Player", false, true);
        assert_eq!(
            first_step(&mut m, &mut adapter, &storage_cfg, &LoginConfig::default()),
            HttpStep::Done(Ok(Some(PlayerStorageResult {
                identifier: alex.identifier,
                property: Some(alex.property),
            })))
        );
    }

    /// `set_bedrock` turns the rule on for machines built by callers that do not know the
    /// platform (commands, API).
    #[test]
    fn set_bedrock_turns_the_rule_on() {
        let mut adapter = open_adapter();
        let storage_cfg = StorageConfig::default();
        let p = Uuid::parse_str("00000000-0000-0000-0000-0000000000b4").unwrap();
        let mut m = GetSkinForPlayerMachine::for_property(p, "Some_Player", false, false);
        assert_eq!(m.uuid(), p);
        assert_eq!(m.player_name(), "Some_Player");
        m.set_bedrock(true);
        assert_eq!(
            first_step(&mut m, &mut adapter, &storage_cfg, &LoginConfig::default()),
            HttpStep::Done(Ok(None))
        );
    }

    #[test]
    fn resolution_chain_bedrock_online_always_apply_premium_and_apply_for_premium() {
        let mut adapter = open_adapter();
        let mut storage_cfg = StorageConfig::default();
        storage_cfg.default_skins.enabled = true;
        storage_cfg.default_skins.apply_for_premium = true;
        storage_cfg.default_skins.list = vec!["steve".to_string()];
        let mut login_cfg = LoginConfig::default();
        let recs = RecommendationsState::new();
        let m_cfg = mojang_cfg();
        let ms_cfg = mineskin_cfg();
        let mut mojang_backoff = RateLimitBackoff::default();
        let mut ms_limiter = MineSkinLimiter::new();
        let mut metrics = MetricsCounter::new();
        let mut rng = SplitMix64::new(1);
        let p = Uuid::parse_str("00000000-0000-0000-0000-000000000099").unwrap();

        // PARITY D15: a Bedrock player gets the default skin (Java's Floodgate rule returned none).
        let mut m_bedrock = GetSkinForPlayerMachine::for_property(p, ".BedrockUser", false, true);
        let steve_default = HardcodedSkins::steve().unwrap();
        assert_eq!(
            m_bedrock.step(
                HttpEvent::Wake,
                &mut adapter,
                &storage_cfg,
                &login_cfg,
                &recs,
                &m_cfg,
                &mut mojang_backoff,
                &ms_cfg,
                &mut ms_limiter,
                &mut metrics,
                &mut rng,
                1_000,
                1_000_000,
            ),
            HttpStep::Done(Ok(Some(PlayerStorageResult {
                identifier: steve_default.identifier,
                property: Some(steve_default.property),
            })))
        );

        let mut m_online = GetSkinForPlayerMachine::for_property(p, "OnlineUser", true, false);
        assert_eq!(
            m_online.step(
                HttpEvent::Wake,
                &mut adapter,
                &storage_cfg,
                &login_cfg,
                &recs,
                &m_cfg,
                &mut mojang_backoff,
                &ms_cfg,
                &mut ms_limiter,
                &mut metrics,
                &mut rng,
                1_000,
                1_000_000,
            ),
            HttpStep::Done(Ok(None))
        );

        login_cfg.always_apply_premium = true;
        let mut m_always = GetSkinForPlayerMachine::for_property(p, "OnlineUser", true, false);
        let steve = HardcodedSkins::steve().unwrap();
        assert_eq!(
            m_always.step(
                HttpEvent::Wake,
                &mut adapter,
                &storage_cfg,
                &login_cfg,
                &recs,
                &m_cfg,
                &mut mojang_backoff,
                &ms_cfg,
                &mut ms_limiter,
                &mut metrics,
                &mut rng,
                1_000,
                1_000_000,
            ),
            HttpStep::Done(Ok(Some(PlayerStorageResult {
                identifier: steve.identifier,
                property: Some(steve.property),
            })))
        );
    }

    #[test]
    fn quirk_spec02_9_default_skin_random_repicks_and_persists_recommendation_as_custom() {
        let mut adapter = open_adapter();
        let mut storage_cfg = StorageConfig::default();
        storage_cfg.default_skins.enabled = true;
        storage_cfg.default_skins.apply_for_premium = true;
        storage_cfg.default_skins.list = vec!["<random>".to_string()];
        let login_cfg = LoginConfig::default();
        let m_cfg = mojang_cfg();
        let ms_cfg = mineskin_cfg();
        let mut mojang_backoff = RateLimitBackoff::default();
        let mut ms_limiter = MineSkinLimiter::new();
        let mut metrics = MetricsCounter::new();
        let mut rng = SplitMix64::new(7);

        let mut recs = RecommendationsState::new();
        recs.set_entries(vec![
            SkinInfo {
                skin_name: "Vampire".into(),
                skin_id: "vampire".into(),
                value: "v1".into(),
                signature: "s1".into(),
            },
            SkinInfo {
                skin_name: "Space Suit".into(),
                skin_id: "space-suit".into(),
                value: "v2".into(),
                signature: "s2".into(),
            },
        ]);

        let p = Uuid::parse_str("00000000-0000-0000-0000-000000000077").unwrap();
        let mut m = GetSkinForPlayerMachine::for_property(p, "CrackedUser", false, false);
        let res = match m.step(
            HttpEvent::Wake,
            &mut adapter,
            &storage_cfg,
            &login_cfg,
            &recs,
            &m_cfg,
            &mut mojang_backoff,
            &ms_cfg,
            &mut ms_limiter,
            &mut metrics,
            &mut rng,
            1_000,
            1_000_000,
        ) {
            HttpStep::Done(Ok(Some(r))) => r,
            other => panic!("expected recommendation default skin, got {other:?}"),
        };
        assert!(res.identifier.identifier.starts_with(RECOMMENDATION_PREFIX));
        assert!(
            adapter
                .get_custom_skin_data(&res.identifier.identifier)
                .unwrap()
                .is_some()
        );
        assert_eq!(PlayerStorage::get_skin_id_of_player(&mut adapter, p, 1_000), None);
    }

    #[test]
    fn non_premium_player_falls_back_to_default_skin_after_mojang_miss() {
        let mut adapter = open_adapter();
        let mut storage_cfg = StorageConfig::default();
        storage_cfg.default_skins.enabled = true;
        storage_cfg.default_skins.apply_for_premium = false;
        storage_cfg.default_skins.list = vec!["alex".to_string()];
        let login_cfg = LoginConfig::default();
        let recs = RecommendationsState::new();
        let m_cfg = mojang_cfg();
        let ms_cfg = mineskin_cfg();
        let mut mojang_backoff = RateLimitBackoff::default();
        let mut ms_limiter = MineSkinLimiter::new();
        let mut metrics = MetricsCounter::new();
        let mut rng = SplitMix64::new(1);

        let p = Uuid::parse_str("00000000-0000-0000-0000-000000000088").unwrap();
        let mut m = GetSkinForPlayerMachine::for_property(p, "CrackedPlayer", false, false);
        assert!(matches!(
            m.step(
                HttpEvent::Wake,
                &mut adapter,
                &storage_cfg,
                &login_cfg,
                &recs,
                &m_cfg,
                &mut mojang_backoff,
                &ms_cfg,
                &mut ms_limiter,
                &mut metrics,
                &mut rng,
                1_000,
                1_000_000,
            ),
            HttpStep::Request(_)
        ));
        let alex = HardcodedSkins::alex().unwrap();
        let done = m.step(
            HttpEvent::Response(HttpResponse::new(200, "[]", Vec::new())),
            &mut adapter,
            &storage_cfg,
            &login_cfg,
            &recs,
            &m_cfg,
            &mut mojang_backoff,
            &ms_cfg,
            &mut ms_limiter,
            &mut metrics,
            &mut rng,
            1_000,
            1_000_000,
        );
        assert_eq!(
            done,
            HttpStep::Done(Ok(Some(PlayerStorageResult {
                identifier: alex.identifier,
                property: Some(alex.property),
            })))
        );
    }

    #[test]
    fn quirk_spec02_8_same_second_history_kept_in_file_backend_and_remove_deletes_all() {
        let mut adapter = open_adapter();
        let cmd_cfg = CommandsConfig::default();
        let player = Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap();
        let s1 = SkinIdentifier::of_custom("alpha");
        let s2 = SkinIdentifier::of_custom("beta");
        PlayerStorage::push_to_history(&mut adapter, &cmd_cfg, player, HistoryData::of(500, s1.clone()), 500);
        PlayerStorage::push_to_history(&mut adapter, &cmd_cfg, player, HistoryData::of(500, s2.clone()), 500);
        // File backend keeps both entries at timestamp 500
        assert_eq!(PlayerStorage::get_history_count(&mut adapter, &cmd_cfg, player, 500), 2);
        // removePlayerHistory removes ALL entries with timestamp 500
        adapter.remove_player_history(player, 500);
        assert_eq!(PlayerStorage::get_history_count(&mut adapter, &cmd_cfg, player, 500), 0);
    }
}
