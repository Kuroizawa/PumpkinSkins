//! Pure-Rust storage layer: abstract filesystem, byte-compatible `FileAdapter`,
//! cooldowns, hardcoded skins, cache/skin/player storage, and GUI page assembly
//! (spec02, spec06 §2.6, spec08 §2–§3).

pub mod cache_storage;
pub mod cooldown;
pub mod file_adapter;
pub mod file_models;
pub mod fs;
pub mod gui_storage;
pub mod hardcoded;
pub mod player_storage;
#[cfg(test)]
mod robustness;
pub mod skin_storage;

use std::fmt;

use serde_json::{Map, Value};
use uuid::Uuid;

use crate::messages::{ClickEvent, Color, Component, ComponentContent, HoverEvent, NamedColor};
use crate::model::{
    ComponentString, CustomSkinData, FavouriteData, HistoryData, LegacyPlayerData, LegacySkinData,
    MojangCacheData, PlayerData, PlayerSkinData, SkinIdentifier, SkinType, SkinVariant,
    StorageCooldown, URLIndexData, URLSkinData,
};

pub use cache_storage::{CacheStorage, CacheUuidLookupMachine};
pub use cooldown::{
    CooldownCheckResult, CooldownCleanupResult, CooldownStore, GROUP_SKIN, GROUP_SKULL,
};
pub use file_adapter::FileAdapter;
pub use fs::{DirEntry, Fs, FsError, MemFs};
pub use gui_storage::{
    GUIDataSource, GUIPermissionChecker, GUIRawSkinEntry, GUISkinEntry, PageInfo, PageType,
    gui_storage_get_page, gui_utils_get_page,
};
pub use hardcoded::HardcodedSkins;
pub use player_storage::{
    GetSkinForPlayerMachine, PlayerStorage, PlayerStorageResult,
};
pub use skin_storage::{
    FindOrCreateSkinDataMachine, FindSkinDataMachine, GetPlayerSkinMachine,
    PreloadDefaultSkinsMachine, PreloadReport, RECOMMENDATION_PREFIX, SkinStorage,
    UpdatePlayerSkinMachine,
};

/// Sentinel timestamp threshold (2100-01-01T00:00:00Z in milliseconds) used by pre-v15
/// SkinsRestorer to mark custom skins (`StorageAdapter.isLegacyCustomSkinTimestamp`).
pub const LEGACY_CUSTOM_SKIN_TIMESTAMP_THRESHOLD_MS: i64 = 4_102_444_800_000;

/// Storage layer failure (`StorageAdapter.StorageException`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageError(pub String);

impl StorageError {
    #[must_use]
    pub fn new(msg: impl Into<String>) -> Self {
        Self(msg.into())
    }
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StorageError {}

impl From<FsError> for StorageError {
    fn from(value: FsError) -> Self {
        Self(value.to_string())
    }
}

/// Log severity emitted by pure storage operations so callers/tests can forward or inspect them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Debug,
    Info,
    Warning,
    Severe,
}

/// Structured log entry produced by pure storage components.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageLog {
    pub level: LogLevel,
    pub message: String,
}

impl StorageLog {
    #[must_use]
    pub fn new(level: LogLevel, message: impl Into<String>) -> Self {
        Self {
            level,
            message: message.into(),
        }
    }
}

/// Outcome of one bounded step of [`StorageAdapter::purge_stored_old_skins_step`] (Plan A5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PurgeStepResult {
    /// Number of player-skin entries inspected in this step.
    pub checked: usize,
    /// Number of expired player-skin entries deleted in this step.
    pub deleted: usize,
    /// Opaque key cursor to pass to the next call, or `None` when the sweep finished.
    pub next_cursor: Option<String>,
}

/// Legacy pre-v15 custom skin timestamp check (`StorageAdapter.java:132-138`).
///
/// Old SkinsRestorer wrote `0`, `-1`, or `>= 4_102_444_800_000` (year 2100 in ms)
/// as sentinel timestamps for permanent custom skins.
#[must_use]
pub const fn is_legacy_custom_skin_timestamp(timestamp: i64) -> bool {
    timestamp == 0 || timestamp == -1 || timestamp >= LEGACY_CUSTOM_SKIN_TIMESTAMP_THRESHOLD_MS
}

/// Convert plain text into a Minecraft JSON text component string (`ComponentHelper.convertPlainToJson`).
#[must_use]
pub fn convert_plain_to_json(text: &str) -> ComponentString {
    let mut map = Map::new();
    map.insert("text".to_string(), Value::String(text.to_string()));
    ComponentString::new(Value::Object(map).to_string())
}

/// Serialize a rendered [`Component`] into a Minecraft JSON text component string.
#[must_use]
pub fn component_to_json_string(component: &Component) -> ComponentString {
    ComponentString::new(component_to_json_value(component).to_string())
}


fn named_color_str(color: NamedColor) -> &'static str {
    match color {
        NamedColor::Black => "black",
        NamedColor::DarkBlue => "dark_blue",
        NamedColor::DarkGreen => "dark_green",
        NamedColor::DarkAqua => "dark_aqua",
        NamedColor::DarkRed => "dark_red",
        NamedColor::DarkPurple => "dark_purple",
        NamedColor::Gold => "gold",
        NamedColor::Gray => "gray",
        NamedColor::DarkGray => "dark_gray",
        NamedColor::Blue => "blue",
        NamedColor::Green => "green",
        NamedColor::Aqua => "aqua",
        NamedColor::Red => "red",
        NamedColor::LightPurple => "light_purple",
        NamedColor::Yellow => "yellow",
        NamedColor::White => "white",
    }
}

fn component_to_json_value(component: &Component) -> Value {
    let mut map = Map::new();
    match &component.content {
        ComponentContent::Text(s) => {
            map.insert("text".to_string(), Value::String(s.clone()));
        }
        ComponentContent::PlayerHead { value, signature } => {
            map.insert("text".to_string(), Value::String(String::new()));
            let mut prop = Map::new();
            prop.insert("name".to_string(), Value::String("textures".to_string()));
            prop.insert("value".to_string(), Value::String(value.clone()));
            if !signature.is_empty() {
                prop.insert("signature".to_string(), Value::String(signature.clone()));
            }
            let mut player = Map::new();
            player.insert("properties".to_string(), Value::Array(vec![Value::Object(prop)]));
            map.insert("player".to_string(), Value::Object(player));
        }
    }

    if let Some(color) = component.style.color {
        let color_str = match color {
            Color::Named(named) => named_color_str(named).to_string(),
            Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        };
        map.insert("color".to_string(), Value::String(color_str));
    }
    if let Some(b) = component.style.bold {
        map.insert("bold".to_string(), Value::Bool(b));
    }
    if let Some(b) = component.style.italic {
        map.insert("italic".to_string(), Value::Bool(b));
    }
    if let Some(b) = component.style.underlined {
        map.insert("underlined".to_string(), Value::Bool(b));
    }
    if let Some(b) = component.style.strikethrough {
        map.insert("strikethrough".to_string(), Value::Bool(b));
    }
    if let Some(b) = component.style.obfuscated {
        map.insert("obfuscated".to_string(), Value::Bool(b));
    }
    if let Some(ins) = &component.style.insertion {
        map.insert("insertion".to_string(), Value::String(ins.clone()));
    }
    if let Some(click) = &component.style.click_event {
        let (action, value) = match click {
            ClickEvent::OpenUrl(v) => ("open_url", v.as_str()),
            ClickEvent::RunCommand(v) => ("run_command", v.as_str()),
            ClickEvent::SuggestCommand(v) => ("suggest_command", v.as_str()),
            ClickEvent::CopyToClipboard(v) => ("copy_to_clipboard", v.as_str()),
            ClickEvent::ChangePage(v) => ("change_page", v.as_str()),
        };
        let mut ev = Map::new();
        ev.insert("action".to_string(), Value::String(action.to_string()));
        ev.insert("value".to_string(), Value::String(value.to_string()));
        map.insert("clickEvent".to_string(), Value::Object(ev));
    }
    if let Some(HoverEvent::ShowText(hover)) = &component.style.hover_event {
        let mut ev = Map::new();
        ev.insert("action".to_string(), Value::String("show_text".to_string()));
        ev.insert("contents".to_string(), component_to_json_value(hover));
        map.insert("hoverEvent".to_string(), Value::Object(ev));
    }
    if !component.children.is_empty() {
        let extra = component
            .children
            .iter()
            .map(component_to_json_value)
            .collect();
        map.insert("extra".to_string(), Value::Array(extra));
    }
    Value::Object(map)
}

/// Backend storage contract matching Java's `StorageAdapter` (spec02 §6).
///
/// Getters return `Result<..., StorageError>`; setters and removers swallow write I/O
/// failures after recording a warning log (matching Java's `StorageAdapter`).
pub trait StorageAdapter {
    /// Initialise storage directories, run startup migrations, and populate indexes.
    fn init(&mut self) -> Result<(), StorageError>;

    /// Update the adapter's current Unix-epoch-seconds clock (used for Rule R6
    /// `<name>.corrupt-<unix_secs>` quarantine names).
    fn set_now_secs(&mut self, _now_secs: i64) {}

    /// Drain accumulated structured logs (for forwarding to host logger or test assertions).
    fn take_logs(&mut self) -> Vec<StorageLog> {
        Vec::new()
    }

    // --- Player data ---

    fn get_player_data(&mut self, uuid: Uuid) -> Result<Option<PlayerData>, StorageError>;
    fn set_player_data(&mut self, uuid: Uuid, data: &PlayerData);

    // --- History ---

    fn get_player_history(
        &mut self,
        uuid: Uuid,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<HistoryData>, StorageError>;
    fn get_player_history_count(&mut self, uuid: Uuid) -> Result<usize, StorageError>;
    fn add_player_history(&mut self, uuid: Uuid, data: HistoryData);
    fn remove_player_history(&mut self, uuid: Uuid, timestamp: i64);
    fn trim_player_history(&mut self, uuid: Uuid, keep_count: usize);

    // --- Favourites ---

    fn get_player_favourites(
        &mut self,
        uuid: Uuid,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<FavouriteData>, StorageError>;
    fn get_player_favourite_count(&mut self, uuid: Uuid) -> Result<usize, StorageError>;
    fn add_player_favourite(&mut self, uuid: Uuid, data: FavouriteData);
    fn remove_player_favourite(&mut self, uuid: Uuid, identifier: &SkinIdentifier);
    fn trim_player_favourites(&mut self, uuid: Uuid, keep_count: usize);

    // --- Player skins ---

    fn get_player_skin_data(&mut self, uuid: Uuid) -> Result<Option<PlayerSkinData>, StorageError>;
    fn remove_player_skin_data(&mut self, uuid: Uuid);
    fn set_player_skin_data(&mut self, uuid: Uuid, skin_data: PlayerSkinData);

    // --- URL skins & URL index ---

    fn get_url_skin_data(
        &mut self,
        url: &str,
        skin_variant: SkinVariant,
    ) -> Result<Option<URLSkinData>, StorageError>;
    fn remove_url_skin_data(&mut self, url: &str, skin_variant: SkinVariant);
    fn set_url_skin_data(&mut self, url: &str, skin_data: URLSkinData);

    fn get_url_skin_index(&mut self, url: &str) -> Result<Option<URLIndexData>, StorageError>;
    fn remove_url_skin_index(&mut self, url: &str);
    fn set_url_skin_index(&mut self, url: &str, skin_data: URLIndexData);

    // --- Custom skins ---

    fn get_custom_skin_data(
        &mut self,
        skin_name: &str,
    ) -> Result<Option<CustomSkinData>, StorageError>;
    fn remove_custom_skin_data(&mut self, skin_name: &str);
    fn set_custom_skin_data(&mut self, skin_name: &str, skin_data: CustomSkinData);

    // --- Legacy skins & players ---

    fn get_legacy_skin_data(
        &mut self,
        skin_name: &str,
    ) -> Result<Option<LegacySkinData>, StorageError>;
    fn remove_legacy_skin_data(&mut self, skin_name: &str);

    fn get_legacy_player_data(
        &mut self,
        player_name: &str,
    ) -> Result<Option<LegacyPlayerData>, StorageError>;
    fn remove_legacy_player_data(&mut self, player_name: &str);

    // --- GUI queries ---

    fn get_total_custom_skins(&mut self) -> usize;
    fn get_custom_gui_skins(&mut self, offset: usize, limit: usize) -> Vec<GUIRawSkinEntry>;

    fn get_total_player_skins(&mut self) -> usize;
    fn get_player_gui_skins(&mut self, offset: usize, limit: usize) -> Vec<GUIRawSkinEntry>;

    // --- Purge ---

    /// Full purge of player skins older than `target_epoch_seconds` (skipping `timestamp == 0`).
    fn purge_stored_old_skins(&mut self, target_epoch_seconds: i64) -> Result<(), StorageError>;

    /// Bounded iterative step of player-skin purge (Plan A5).
    ///
    /// Pass `cursor = None` to start; continue while `result.next_cursor.is_some()`.
    fn purge_stored_old_skins_step(
        &mut self,
        target_epoch_seconds: i64,
        cursor: Option<&str>,
        max_items: usize,
    ) -> Result<PurgeStepResult, StorageError>;

    // --- Mojang UUID cache ---

    fn get_cached_uuid(
        &mut self,
        player_name: &str,
    ) -> Result<Option<MojangCacheData>, StorageError>;
    fn set_cached_uuid(&mut self, player_name: &str, cache_data: MojangCacheData);

    // --- Cooldowns ---

    fn get_all_cooldown_profiles(&mut self) -> Result<Vec<Uuid>, StorageError>;
    fn get_cooldowns(&mut self, owner: Uuid) -> Result<Vec<StorageCooldown>, StorageError>;
    fn set_cooldown(&mut self, owner: Uuid, group_name: &str, creation_time: i64, duration: i64);
    fn remove_cooldown(&mut self, owner: Uuid, group_name: &str);

    /// Default lazy legacy-player migration invoked on join (`StorageAdapter.migrateLegacyPlayer`,
    /// spec02 §8.5). Returns `Ok(true)` if a legacy player record was migrated.
    fn migrate_legacy_player(
        &mut self,
        player_name: &str,
        uuid: Uuid,
    ) -> Result<bool, StorageError> {
        let Some(legacy) = self.get_legacy_player_data(player_name)? else {
            return Ok(false);
        };
        let custom = self.get_custom_skin_data(&legacy.skin_name)?;
        let identifier = match custom {
            Some(c) => SkinIdentifier::of_custom(&c.skin_name),
            None => SkinIdentifier::of(legacy.skin_name, None, SkinType::Legacy),
        };
        // Mirrors Java: PlayerData.of(uuid, identifier) resets offlineModeWarningDismissed to false
        // and overwrites any existing identifier while preserving history/favourites in FileAdapter.
        self.set_player_data(uuid, &PlayerData::of(uuid, Some(identifier), false));
        self.remove_legacy_player_data(player_name);
        Ok(true)
    }
}
