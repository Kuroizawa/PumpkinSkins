//! File-backed `StorageAdapter` over an abstract [`Fs`] (spec02 §3, Plan A2–A5).
//!
//! Features:
//! - Byte-compatible compact JSON via [`crate::storage::file_models`].
//! - Exact folder layout and file names (spec02 §3.2), using ASCII/`Locale.ROOT`
//!   lower-casing for legacy file names (Plan A2).
//! - Exact startup migrations (`Skins`→`skins`, `Players`→`players`, `.skin`, `.player`).
//! - Rule R6 corruption quarantine: unparseable files are renamed to
//!   `<path>.corrupt-<unix_secs>` and treated as absent.
//! - In-memory cache + sorted indexes (`BTreeSet`) eliminating repeated directory scans
//!   and redundant file reads, plus bounded iterative purge (`purge_stored_old_skins_step`).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Bound;

use serde::de::DeserializeOwned;
use uuid::Uuid;

use crate::config::GuiConfig;
use crate::model::{
    CustomSkinData, FavouriteData, HistoryData, LegacyPlayerData, LegacySkinData, MojangCacheData,
    PlayerData, PlayerSkinData, SkinIdentifier, SkinProperty, SkinVariant, StorageCooldown,
    URLIndexData, URLSkinData, get_skin_texture_hash,
};
use crate::storage::file_models::{
    CooldownFile, CustomSkinFile, LegacyPlayerFile, LegacySkinFile, MojangCacheFile, PlayerFile,
    PlayerSkinFile, URLIndexFile, URLSkinFile,
};
use crate::storage::fs::{Fs, join_rel};
use crate::storage::gui_storage::GUIRawSkinEntry;
use crate::storage::skin_storage::RECOMMENDATION_PREFIX;
use crate::storage::{
    LogLevel, PurgeStepResult, StorageAdapter, StorageError, StorageLog, convert_plain_to_json,
    is_legacy_custom_skin_timestamp,
};
use crate::utils::hash_sha256_str_to_hex;
use crate::uuid_utils::{parse_unique_id_nullable, try_parse_unique_id};
use crate::validation::sanitize_custom_skin_name;

const SKINS_DIR: &str = "skins";
const PLAYERS_DIR: &str = "players";
const COOLDOWNS_DIR: &str = "cooldowns";
const CACHE_DIR: &str = "cache";
const LEGACY_SKINS_DIR: &str = "legacy/skins";
const LEGACY_PLAYERS_DIR: &str = "legacy/players";

/// File-backed [`StorageAdapter`] parameterised over any [`Fs`] implementation.
#[derive(Debug)]
pub struct FileAdapter<F: Fs> {
    fs: F,
    gui_config: GuiConfig,
    now_secs: i64,
    initialized: bool,
    logs: Vec<StorageLog>,

    // In-memory parsed caches (Plan A5). `Some(None)` caches confirmed absence.
    players_cache: HashMap<Uuid, Option<PlayerFile>>,
    player_skins_cache: HashMap<Uuid, Option<PlayerSkinData>>,
    url_skins_cache: HashMap<(String, SkinVariant), Option<URLSkinData>>,
    url_index_cache: HashMap<String, Option<URLIndexData>>,
    custom_skins_cache: HashMap<String, Option<CustomSkinData>>,
    legacy_skins_cache: HashMap<String, Option<LegacySkinData>>,
    legacy_players_cache: HashMap<String, Option<LegacyPlayerData>>,
    mojang_cache: HashMap<String, Option<MojangCacheData>>,
    cooldowns_cache: HashMap<(Uuid, String), Option<StorageCooldown>>,

    // Sorted filename indexes built once on init() and maintained on writes/deletes (Plan A5).
    // Entries are immediate file names (e.g. `"myskin.customskin"`, `"<uuid>.playerskin"`,
    // `"<uuid>_skin.cooldown"`).
    custom_skin_index: BTreeSet<String>,
    player_skin_index: BTreeSet<String>,
    cooldown_index: BTreeSet<String>,
}

impl<F: Fs> FileAdapter<F> {
    /// Construct an uninitialised `FileAdapter`. Call [`StorageAdapter::init`] before use,
    /// or use [`Self::open`].
    #[must_use]
    pub fn new(fs: F, gui_config: GuiConfig, now_secs: i64) -> Self {
        Self {
            fs,
            gui_config,
            now_secs,
            initialized: false,
            logs: Vec::new(),
            players_cache: HashMap::new(),
            player_skins_cache: HashMap::new(),
            url_skins_cache: HashMap::new(),
            url_index_cache: HashMap::new(),
            custom_skins_cache: HashMap::new(),
            legacy_skins_cache: HashMap::new(),
            legacy_players_cache: HashMap::new(),
            mojang_cache: HashMap::new(),
            cooldowns_cache: HashMap::new(),
            custom_skin_index: BTreeSet::new(),
            player_skin_index: BTreeSet::new(),
            cooldown_index: BTreeSet::new(),
        }
    }

    /// Construct and immediately run [`StorageAdapter::init`] (migrations, dir creation, indexing).
    pub fn open(fs: F, gui_config: GuiConfig, now_secs: i64) -> Result<Self, StorageError> {
        let mut adapter = Self::new(fs, gui_config, now_secs);
        adapter.init()?;
        Ok(adapter)
    }

    /// Borrow the underlying [`Fs`] (useful in tests and step 03 inspection).
    #[must_use]
    pub const fn fs(&self) -> &F {
        &self.fs
    }

    /// Mutably borrow the underlying [`Fs`] (primarily for tests injecting errors/files).
    pub fn fs_mut(&mut self) -> &mut F {
        &mut self.fs
    }

    /// Update the GUI filter config (e.g. after `/sr reload`).
    pub fn set_gui_config(&mut self, gui_config: GuiConfig) {
        self.gui_config = gui_config;
    }

    /// Current clock value in Unix epoch seconds.
    #[must_use]
    pub const fn now_secs(&self) -> i64 {
        self.now_secs
    }

    /// Drop all in-memory caches and rebuild filename indexes from disk (e.g. for tests).
    pub fn reload_indexes(&mut self) -> Result<(), StorageError> {
        self.players_cache.clear();
        self.player_skins_cache.clear();
        self.url_skins_cache.clear();
        self.url_index_cache.clear();
        self.custom_skins_cache.clear();
        self.legacy_skins_cache.clear();
        self.legacy_players_cache.clear();
        self.mojang_cache.clear();
        self.cooldowns_cache.clear();
        self.rebuild_indexes()
    }

    fn log(&mut self, level: LogLevel, message: impl Into<String>) {
        self.logs.push(StorageLog::new(level, message));
    }

    // --- File path resolvers (spec02 §3.2) ---

    #[must_use]
    pub fn resolve_player_file(uuid: Uuid) -> String {
        format!("{PLAYERS_DIR}/{uuid}.player")
    }

    #[must_use]
    pub fn resolve_player_skin_file(uuid: Uuid) -> String {
        format!("{SKINS_DIR}/{uuid}.playerskin")
    }

    #[must_use]
    pub fn resolve_url_skin_file(url: &str, variant: SkinVariant) -> String {
        let hash = hash_sha256_str_to_hex(url);
        format!("{SKINS_DIR}/{hash}_{}.urlskin", variant.as_str())
    }

    #[must_use]
    pub fn resolve_url_index_file(url: &str) -> String {
        let hash = hash_sha256_str_to_hex(url);
        format!("{SKINS_DIR}/{hash}.urlindex")
    }

    #[must_use]
    pub fn resolve_custom_skin_file(skin_name: &str) -> String {
        let lower = sanitize_custom_skin_name(skin_name);
        format!("{SKINS_DIR}/{lower}.customskin")
    }

    /// Resolve legacy skin path using ASCII/`Locale.ROOT` lower-casing (Plan A2).
    #[must_use]
    pub fn resolve_legacy_skin_file(skin_name: &str) -> String {
        let lower = skin_name.to_lowercase();
        format!("{LEGACY_SKINS_DIR}/{lower}.legacyskin")
    }

    /// Resolve legacy player path using ASCII/`Locale.ROOT` lower-casing (Plan A2).
    #[must_use]
    pub fn resolve_legacy_player_file(player_name: &str) -> String {
        let lower = player_name.to_lowercase();
        format!("{LEGACY_PLAYERS_DIR}/{lower}.legacyplayer")
    }

    #[must_use]
    pub fn resolve_cooldown_file(owner: Uuid, group_name: &str) -> String {
        format!("{COOLDOWNS_DIR}/{owner}_{group_name}.cooldown")
    }

    /// Resolve Mojang name cache path with raw case preserved (spec02 §3.2, §12 Quirk 2).
    #[must_use]
    pub fn resolve_cache_file(player_name: &str) -> String {
        format!("{CACHE_DIR}/{player_name}.mojangcache")
    }

    // --- Startup migrations (spec02 §3.1 & §3.6) ---

    fn run_migrations(&mut self) -> Result<(), StorageError> {
        self.rename_folder_dance("Skins", "skins")?;
        self.rename_folder_dance("Players", "players")?;
        self.migrate_skins();
        self.migrate_players();
        Ok(())
    }

    /// Mirrors `SRHelpers.renameFile(parent, oldName, newName)`:
    /// lists root children; if `old_name` exists (exact case-sensitive match) and neither
    /// `<new_name>_temp` nor `new_name` exists, moves `old -> new_temp -> new`.
    fn rename_folder_dance(&mut self, old_name: &str, new_name: &str) -> Result<(), StorageError> {
        let entries = self.fs.list_dir("")?;
        let names: Vec<String> = entries.into_iter().map(|e| e.name).collect();
        let temp_name = format!("{new_name}_temp");
        let has_old = names.iter().any(|n| n == old_name);
        let has_temp = names.iter().any(|n| n == &temp_name);
        let has_new = names.iter().any(|n| n == new_name);
        if has_old && !has_temp && !has_new {
            self.fs.rename(old_name, &temp_name)?;
            self.fs.rename(&temp_name, new_name)?;
        }
        Ok(())
    }

    fn migrate_skins(&mut self) {
        if !self.fs.is_dir(SKINS_DIR) {
            return;
        }
        let entries = match self.fs.list_dir(SKINS_DIR) {
            Ok(e) => e,
            Err(e) => {
                self.log(
                    LogLevel::Warning,
                    format!("Failed to migrate legacy skin files: {e}"),
                );
                return;
            }
        };

        let mut generated_folder = false;
        for entry in entries {
            if entry.is_dir {
                continue;
            }
            let Some(skin_name) = entry.name.strip_suffix(".skin") else {
                continue;
            };

            if !generated_folder {
                generated_folder = true;
                if let Err(e) = self.fs.create_dirs(LEGACY_SKINS_DIR) {
                    self.log(
                        LogLevel::Warning,
                        format!("Failed to migrate legacy skin files: {e}"),
                    );
                    return;
                }
                self.log(LogLevel::Info, "Migrating legacy skin files to new format...");
            }

            let legacy_skin_path = Self::resolve_legacy_skin_file(skin_name);
            if self.fs.exists(&legacy_skin_path) {
                continue;
            }

            let old_path = join_rel(SKINS_DIR, &entry.name);
            let res: Result<(), String> = (|| {
                let bytes = self
                    .fs
                    .read(&old_path)
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| format!("missing file: {old_path}"))?;
                let content = String::from_utf8(bytes).map_err(|e| e.to_string())?;
                let lines = java_split_newline(&content);
                if lines.len() < 2 {
                    return Err(format!(
                        "Invalid skin file format: expected at least 2 lines, got {}",
                        lines.len()
                    ));
                }
                let value = lines.first().copied().unwrap_or("").trim();
                let signature = lines.get(1).copied().unwrap_or("").trim();
                let prop = SkinProperty::of(value, signature);

                let is_custom = if lines.len() == 2 {
                    true
                } else {
                    let ts_str = lines.get(2).copied().unwrap_or("").trim();
                    let ts: i64 = ts_str.parse().map_err(|e| format!("{e}"))?;
                    is_legacy_custom_skin_timestamp(ts)
                };

                if is_custom {
                    let custom = CustomSkinData::of(skin_name, None, prop);
                    let custom_path = Self::resolve_custom_skin_file(skin_name);
                    let json = serde_json::to_string(&CustomSkinFile::from_data(&custom))
                        .map_err(|e| e.to_string())?;
                    self.fs
                        .write_if_needed(&custom_path, json.as_bytes())
                        .map_err(|e| e.to_string())?;
                } else {
                    let legacy = LegacySkinData {
                        skin_name: skin_name.to_string(),
                        property: prop,
                    };
                    let json = serde_json::to_string(&LegacySkinFile::from_data(&legacy))
                        .map_err(|e| e.to_string())?;
                    self.fs
                        .write_if_needed(&legacy_skin_path, json.as_bytes())
                        .map_err(|e| e.to_string())?;
                }

                self.fs.delete(&old_path).map_err(|e| e.to_string())?;
                Ok(())
            })();

            if let Err(e) = res {
                self.log(
                    LogLevel::Warning,
                    format!("Failed to migrate legacy skin file: {}: {e}", entry.name),
                );
            }
        }

        if generated_folder {
            self.log(LogLevel::Info, "Skin files migration complete!");
        }
    }

    fn migrate_players(&mut self) {
        if !self.fs.is_dir(PLAYERS_DIR) {
            return;
        }
        let entries = match self.fs.list_dir(PLAYERS_DIR) {
            Ok(e) => e,
            Err(e) => {
                self.log(
                    LogLevel::Warning,
                    format!("Failed to migrate legacy player files: {e}"),
                );
                return;
            }
        };

        let mut generated_folder = false;
        for entry in entries {
            if entry.is_dir {
                continue;
            }
            let Some(player_name) = entry.name.strip_suffix(".player") else {
                continue;
            };

            // Spec02 §3.6 & §12 Quirk 12: finding any UUID-named `.player` file aborts the
            // entire migration immediately.
            if try_parse_unique_id(player_name).is_some() {
                return;
            }

            if !generated_folder {
                generated_folder = true;
                if let Err(e) = self.fs.create_dirs(LEGACY_PLAYERS_DIR) {
                    self.log(
                        LogLevel::Warning,
                        format!("Failed to migrate legacy player files: {e}"),
                    );
                    return;
                }
                self.log(
                    LogLevel::Info,
                    "Migrating legacy player files to new format...",
                );
            }

            let legacy_player_path = Self::resolve_legacy_player_file(player_name);
            if self.fs.exists(&legacy_player_path) {
                continue;
            }

            let old_path = join_rel(PLAYERS_DIR, &entry.name);
            let res: Result<(), String> = (|| {
                let bytes = self
                    .fs
                    .read(&old_path)
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| format!("missing file: {old_path}"))?;
                // Spec02 §3.6 & §12 Quirk 12: content is intentionally NOT trimmed.
                let skin_name = String::from_utf8(bytes).map_err(|e| e.to_string())?;
                let legacy = LegacyPlayerData {
                    player_name: player_name.to_string(),
                    skin_name,
                };
                let json = serde_json::to_string(&LegacyPlayerFile::from_data(&legacy))
                    .map_err(|e| e.to_string())?;
                self.fs
                    .write_if_needed(&legacy_player_path, json.as_bytes())
                    .map_err(|e| e.to_string())?;
                self.fs.delete(&old_path).map_err(|e| e.to_string())?;
                Ok(())
            })();

            if let Err(e) = res {
                self.log(
                    LogLevel::Warning,
                    format!("Failed to migrate legacy player file: {}: {e}", entry.name),
                );
            }
        }

        if generated_folder {
            self.log(LogLevel::Info, "Player files migration complete!");
        }
    }

    fn rebuild_indexes(&mut self) -> Result<(), StorageError> {
        self.custom_skin_index.clear();
        self.player_skin_index.clear();
        self.cooldown_index.clear();

        if self.fs.is_dir(SKINS_DIR) {
            for entry in self.fs.list_dir(SKINS_DIR)? {
                if entry.is_dir {
                    continue;
                }
                if entry.name.ends_with(".customskin") {
                    self.custom_skin_index.insert(entry.name);
                } else if entry.name.ends_with(".playerskin") {
                    self.player_skin_index.insert(entry.name);
                }
            }
        }

        if self.fs.is_dir(COOLDOWNS_DIR) {
            for entry in self.fs.list_dir(COOLDOWNS_DIR)? {
                if !entry.is_dir && entry.name.ends_with(".cooldown") {
                    self.cooldown_index.insert(entry.name);
                }
            }
        }

        Ok(())
    }

    // --- Rule R6 JSON reader with quarantine ---

    /// Read and deserialize JSON from `path`.
    /// - Missing file → `Ok(None)`.
    /// - Filesystem I/O error → `Err(StorageError)`.
    /// - Invalid UTF-8 or JSON parse error → rename to `<path>.corrupt-<now_secs>` (Rule R6,
    ///   Plan A4), log warning, and return `Ok(None)`.
    fn read_json_or_quarantine<T: DeserializeOwned>(
        &mut self,
        path: &str,
    ) -> Result<Option<T>, StorageError> {
        let Some(bytes) = self.fs.read(path)? else {
            return Ok(None);
        };
        let parsed: Result<T, String> = std::str::from_utf8(&bytes)
            .map_err(|e| e.to_string())
            .and_then(|s| serde_json::from_str::<T>(s).map_err(|e| e.to_string()));
        match parsed {
            Ok(val) => Ok(Some(val)),
            Err(parse_err) => {
                let corrupt_path = format!("{path}.corrupt-{}", self.now_secs);
                if let Err(rename_err) = self.fs.rename(path, &corrupt_path) {
                    self.log(
                        LogLevel::Warning,
                        format!(
                            "Failed to quarantine corrupt file {path} -> {corrupt_path}: {rename_err}"
                        ),
                    );
                } else {
                    self.log(
                        LogLevel::Warning,
                        format!(
                            "Quarantined corrupt file {path} -> {corrupt_path} ({parse_err})"
                        ),
                    );
                }
                Ok(None)
            }
        }
    }

    fn write_json_file<T: serde::Serialize>(
        &mut self,
        path: &str,
        value: &T,
        warn_prefix: &str,
        warn_key: &str,
    ) -> bool {
        match serde_json::to_string(value) {
            Ok(json) => match self.fs.write_if_needed(path, json.as_bytes()) {
                Ok(_) => true,
                Err(e) => {
                    self.log(LogLevel::Warning, format!("{warn_prefix}{warn_key}: {e}"));
                    false
                }
            },
            Err(e) => {
                self.log(LogLevel::Warning, format!("{warn_prefix}{warn_key}: {e}"));
                false
            }
        }
    }

    fn load_player_file_cached(&mut self, uuid: Uuid) -> Result<Option<PlayerFile>, StorageError> {
        if let Some(cached) = self.players_cache.get(&uuid) {
            return Ok(cached.clone());
        }
        let path = Self::resolve_player_file(uuid);
        let loaded = self.read_json_or_quarantine::<PlayerFile>(&path)?;
        self.players_cache.insert(uuid, loaded.clone());
        Ok(loaded)
    }

    /// Load a player file for mutating writes (`setPlayerData`, history, favourites).
    /// Corrupt files are quarantined by `read_json_or_quarantine` (Rule R6) instead of
    /// silently overwritten; I/O errors are logged like Java's `loadPlayerFile`.
    fn load_player_file_for_write(&mut self, uuid: Uuid) -> Option<PlayerFile> {
        match self.load_player_file_cached(uuid) {
            Ok(file) => file,
            Err(e) => {
                self.log(
                    LogLevel::Warning,
                    format!("Failed to load player file for {uuid}: {e}"),
                );
                None
            }
        }
    }

    fn custom_gui_skin_names(&self, offset: usize, limit: usize) -> Vec<String> {
        let only_list = self.gui_config.custom.only_show_list;
        let only_set: HashSet<String> = if only_list {
            self.gui_config
                .custom
                .list
                .iter()
                .map(|s| sanitize_custom_skin_name(s))
                .collect()
        } else {
            HashSet::new()
        };

        let mut files = Vec::new();
        let mut skin_index = 0usize;
        for file_name in &self.custom_skin_index {
            let Some((name, ext)) = split_last_dot(file_name) else {
                continue;
            };
            if name.starts_with(RECOMMENDATION_PREFIX) || ext != "customskin" {
                continue;
            }
            if only_list && !only_set.contains(&name.to_lowercase()) {
                continue;
            }
            if skin_index < offset {
                skin_index += 1;
                continue;
            }
            files.push(name.to_string());
            skin_index += 1;
            // Reproduces Java FileAdapter.java:700-706 (spec08 §9 Quirk 2):
            // adds one entry BEFORE checking `files.len() >= limit`, so `limit == 0` yields 1 entry.
            if files.len() >= limit {
                break;
            }
        }
        files
    }

    fn player_gui_skin_names(&self, offset: usize, limit: usize) -> Vec<String> {
        let only_list = self.gui_config.players.only_show_list;
        let only_set: HashSet<String> = if only_list {
            self.gui_config
                .players
                .list
                .iter()
                .map(|s| s.to_lowercase())
                .collect()
        } else {
            HashSet::new()
        };

        let mut files = Vec::new();
        let mut skin_index = 0usize;
        for file_name in &self.player_skin_index {
            let Some((name, ext)) = split_last_dot(file_name) else {
                continue;
            };
            if ext != "playerskin" {
                continue;
            }
            if only_list && !only_set.contains(&name.to_lowercase()) {
                continue;
            }
            if skin_index < offset {
                skin_index += 1;
                continue;
            }
            files.push(name.to_string());
            skin_index += 1;
            // Same Java FileAdapter.java:779-785 limit == 0 quirk.
            if files.len() >= limit {
                break;
            }
        }
        files
    }
}

/// Mimics Java `String.split("\n")` (drops trailing empty strings).
fn java_split_newline(s: &str) -> Vec<&str> {
    let mut parts: Vec<&str> = s.split('\n').collect();
    while parts.last().is_some_and(|p| p.is_empty()) {
        parts.pop();
    }
    parts
}

fn split_last_dot(file_name: &str) -> Option<(&str, &str)> {
    let idx = file_name.rfind('.')?;
    let name = file_name.get(..idx)?;
    let ext = file_name.get(idx + 1..)?;
    Some((name, ext))
}

impl<F: Fs> StorageAdapter for FileAdapter<F> {
    fn init(&mut self) -> Result<(), StorageError> {
        self.run_migrations()?;
        for dir in [SKINS_DIR, PLAYERS_DIR, COOLDOWNS_DIR, CACHE_DIR] {
            if !self.fs.is_dir(dir) {
                self.fs
                    .create_dirs(dir)
                    .map_err(|e| StorageError::new(format!("Failed to create directories: {dir}: {e}")))?;
            }
        }
        self.rebuild_indexes()?;
        self.initialized = true;
        Ok(())
    }

    fn set_now_secs(&mut self, now_secs: i64) {
        self.now_secs = now_secs;
    }

    fn take_logs(&mut self) -> Vec<StorageLog> {
        std::mem::take(&mut self.logs)
    }

    // --- Player data ---

    fn get_player_data(&mut self, uuid: Uuid) -> Result<Option<PlayerData>, StorageError> {
        Ok(self
            .load_player_file_cached(uuid)?
            .map(|pf| pf.to_player_data()))
    }

    fn set_player_data(&mut self, uuid: Uuid, data: &PlayerData) {
        let mut player_file = self
            .load_player_file_for_write(uuid)
            .unwrap_or_else(|| PlayerFile::create(uuid));
        player_file.apply_player_data(data);
        let path = Self::resolve_player_file(uuid);
        if self.write_json_file(
            &path,
            &player_file,
            "Failed to save player data for ",
            &uuid.to_string(),
        ) {
            self.players_cache.insert(uuid, Some(player_file));
        }
    }

    // --- History ---

    fn get_player_history(
        &mut self,
        uuid: Uuid,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<HistoryData>, StorageError> {
        let Some(player_file) = self.load_player_file_for_write(uuid) else {
            return Ok(Vec::new());
        };
        let mut list = player_file.history_data();
        // Stable descending sort by timestamp (ties keep file order, spec02 §3.5).
        list.sort_by_key(|a| std::cmp::Reverse(a.timestamp));
        Ok(list.into_iter().skip(offset).take(limit).collect())
    }

    fn get_player_history_count(&mut self, uuid: Uuid) -> Result<usize, StorageError> {
        Ok(self
            .load_player_file_for_write(uuid)
            .map_or(0, |pf| pf.history_data().len()))
    }

    fn add_player_history(&mut self, uuid: Uuid, data: HistoryData) {
        let mut player_file = self
            .load_player_file_for_write(uuid)
            .unwrap_or_else(|| PlayerFile::create(uuid));
        let mut list = player_file.history_data();
        list.push(data);
        player_file.set_history_data(&list);
        let path = Self::resolve_player_file(uuid);
        if self.write_json_file(
            &path,
            &player_file,
            "Failed to add player history for ",
            &uuid.to_string(),
        ) {
            self.players_cache.insert(uuid, Some(player_file));
        }
    }

    fn remove_player_history(&mut self, uuid: Uuid, timestamp: i64) {
        let Some(mut player_file) = self.load_player_file_for_write(uuid) else {
            return;
        };
        let mut list = player_file.history_data();
        list.retain(|entry| entry.timestamp != timestamp);
        player_file.set_history_data(&list);
        let path = Self::resolve_player_file(uuid);
        if self.write_json_file(
            &path,
            &player_file,
            "Failed to remove player history for ",
            &uuid.to_string(),
        ) {
            self.players_cache.insert(uuid, Some(player_file));
        }
    }

    fn trim_player_history(&mut self, uuid: Uuid, keep_count: usize) {
        let Some(mut player_file) = self.load_player_file_for_write(uuid) else {
            return;
        };
        let mut list = player_file.history_data();
        if list.len() <= keep_count {
            return;
        }
        list.sort_by_key(|a| std::cmp::Reverse(a.timestamp));
        list.truncate(keep_count);
        player_file.set_history_data(&list);
        let path = Self::resolve_player_file(uuid);
        if self.write_json_file(
            &path,
            &player_file,
            "Failed to trim player history for ",
            &uuid.to_string(),
        ) {
            self.players_cache.insert(uuid, Some(player_file));
        }
    }

    // --- Favourites ---

    fn get_player_favourites(
        &mut self,
        uuid: Uuid,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<FavouriteData>, StorageError> {
        let Some(player_file) = self.load_player_file_for_write(uuid) else {
            return Ok(Vec::new());
        };
        let mut list = player_file.favourites_data();
        list.sort_by_key(|a| std::cmp::Reverse(a.timestamp));
        Ok(list.into_iter().skip(offset).take(limit).collect())
    }

    fn get_player_favourite_count(&mut self, uuid: Uuid) -> Result<usize, StorageError> {
        Ok(self
            .load_player_file_for_write(uuid)
            .map_or(0, |pf| pf.favourites_data().len()))
    }

    fn add_player_favourite(&mut self, uuid: Uuid, data: FavouriteData) {
        let mut player_file = self
            .load_player_file_for_write(uuid)
            .unwrap_or_else(|| PlayerFile::create(uuid));
        let mut list = player_file.favourites_data();
        list.push(data);
        player_file.set_favourites_data(&list);
        let path = Self::resolve_player_file(uuid);
        if self.write_json_file(
            &path,
            &player_file,
            "Failed to add player favourite for ",
            &uuid.to_string(),
        ) {
            self.players_cache.insert(uuid, Some(player_file));
        }
    }

    fn remove_player_favourite(&mut self, uuid: Uuid, identifier: &SkinIdentifier) {
        let Some(mut player_file) = self.load_player_file_for_write(uuid) else {
            return;
        };
        let mut list = player_file.favourites_data();
        list.retain(|entry| &entry.skin_identifier != identifier);
        player_file.set_favourites_data(&list);
        let path = Self::resolve_player_file(uuid);
        if self.write_json_file(
            &path,
            &player_file,
            "Failed to remove player favourite for ",
            &uuid.to_string(),
        ) {
            self.players_cache.insert(uuid, Some(player_file));
        }
    }

    fn trim_player_favourites(&mut self, uuid: Uuid, keep_count: usize) {
        let Some(mut player_file) = self.load_player_file_for_write(uuid) else {
            return;
        };
        let mut list = player_file.favourites_data();
        if list.len() <= keep_count {
            return;
        }
        list.sort_by_key(|a| std::cmp::Reverse(a.timestamp));
        list.truncate(keep_count);
        player_file.set_favourites_data(&list);
        let path = Self::resolve_player_file(uuid);
        if self.write_json_file(
            &path,
            &player_file,
            "Failed to trim player favourites for ",
            &uuid.to_string(),
        ) {
            self.players_cache.insert(uuid, Some(player_file));
        }
    }

    // --- Player skins ---

    fn get_player_skin_data(&mut self, uuid: Uuid) -> Result<Option<PlayerSkinData>, StorageError> {
        if let Some(cached) = self.player_skins_cache.get(&uuid) {
            return Ok(cached.clone());
        }
        let path = Self::resolve_player_skin_file(uuid);
        let loaded = self
            .read_json_or_quarantine::<PlayerSkinFile>(&path)?
            .map(|f| f.to_data());
        if loaded.is_none() {
            self.player_skin_index.remove(&format!("{uuid}.playerskin"));
        }
        self.player_skins_cache.insert(uuid, loaded.clone());
        Ok(loaded)
    }

    fn remove_player_skin_data(&mut self, uuid: Uuid) {
        let path = Self::resolve_player_skin_file(uuid);
        match self.fs.delete(&path) {
            Ok(_) => {
                self.player_skins_cache.insert(uuid, None);
                self.player_skin_index.remove(&format!("{uuid}.playerskin"));
            }
            Err(e) => {
                self.log(
                    LogLevel::Warning,
                    format!("Failed to remove player skin data for {uuid}: {e}"),
                );
            }
        }
    }

    fn set_player_skin_data(&mut self, uuid: Uuid, skin_data: PlayerSkinData) {
        let path = Self::resolve_player_skin_file(uuid);
        let file = PlayerSkinFile::from_data(&skin_data);
        if self.write_json_file(
            &path,
            &file,
            "Failed to save player skin data for ",
            &uuid.to_string(),
        ) {
            self.player_skins_cache.insert(uuid, Some(skin_data));
            self.player_skin_index.insert(format!("{uuid}.playerskin"));
        }
    }

    // --- URL skins & URL index ---

    fn get_url_skin_data(
        &mut self,
        url: &str,
        skin_variant: SkinVariant,
    ) -> Result<Option<URLSkinData>, StorageError> {
        let key = (url.to_string(), skin_variant);
        if let Some(cached) = self.url_skins_cache.get(&key) {
            return Ok(cached.clone());
        }
        let path = Self::resolve_url_skin_file(url, skin_variant);
        let loaded = self
            .read_json_or_quarantine::<URLSkinFile>(&path)?
            .map(|f| f.to_data());
        self.url_skins_cache.insert(key, loaded.clone());
        Ok(loaded)
    }

    fn remove_url_skin_data(&mut self, url: &str, skin_variant: SkinVariant) {
        let path = Self::resolve_url_skin_file(url, skin_variant);
        match self.fs.delete(&path) {
            Ok(_) => {
                self.url_skins_cache
                    .insert((url.to_string(), skin_variant), None);
            }
            Err(e) => {
                self.log(
                    LogLevel::Warning,
                    format!("Failed to remove URL skin data for {url}: {e}"),
                );
            }
        }
    }

    fn set_url_skin_data(&mut self, url: &str, skin_data: URLSkinData) {
        let variant = skin_data.skin_variant;
        let path = Self::resolve_url_skin_file(url, variant);
        let file = URLSkinFile::from_data(&skin_data);
        if self.write_json_file(&path, &file, "Failed to save URL skin data for ", url) {
            self.url_skins_cache
                .insert((url.to_string(), variant), Some(skin_data));
        }
    }

    fn get_url_skin_index(&mut self, url: &str) -> Result<Option<URLIndexData>, StorageError> {
        if let Some(cached) = self.url_index_cache.get(url) {
            return Ok(cached.clone());
        }
        let path = Self::resolve_url_index_file(url);
        let loaded = self
            .read_json_or_quarantine::<URLIndexFile>(&path)?
            .map(|f| f.to_data());
        self.url_index_cache.insert(url.to_string(), loaded.clone());
        Ok(loaded)
    }

    fn remove_url_skin_index(&mut self, url: &str) {
        let path = Self::resolve_url_index_file(url);
        match self.fs.delete(&path) {
            Ok(_) => {
                self.url_index_cache.insert(url.to_string(), None);
            }
            Err(e) => {
                self.log(
                    LogLevel::Warning,
                    format!("Failed to remove URL skin index for {url}: {e}"),
                );
            }
        }
    }

    fn set_url_skin_index(&mut self, url: &str, skin_data: URLIndexData) {
        let path = Self::resolve_url_index_file(url);
        let file = URLIndexFile::from_data(&skin_data);
        if self.write_json_file(&path, &file, "Failed to save URL skin index for ", url) {
            self.url_index_cache
                .insert(url.to_string(), Some(skin_data));
        }
    }

    // --- Custom skins ---

    fn get_custom_skin_data(
        &mut self,
        skin_name: &str,
    ) -> Result<Option<CustomSkinData>, StorageError> {
        let lower = sanitize_custom_skin_name(skin_name);
        if let Some(cached) = self.custom_skins_cache.get(&lower) {
            return Ok(cached.clone());
        }
        let path = Self::resolve_custom_skin_file(&lower);
        let loaded = self
            .read_json_or_quarantine::<CustomSkinFile>(&path)?
            .map(|f| f.to_data());
        if loaded.is_none() {
            self.custom_skin_index.remove(&format!("{lower}.customskin"));
        }
        self.custom_skins_cache.insert(lower, loaded.clone());
        Ok(loaded)
    }

    fn remove_custom_skin_data(&mut self, skin_name: &str) {
        let lower = sanitize_custom_skin_name(skin_name);
        let path = Self::resolve_custom_skin_file(&lower);
        match self.fs.delete(&path) {
            Ok(_) => {
                self.custom_skin_index.remove(&format!("{lower}.customskin"));
                self.custom_skins_cache.insert(lower, None);
            }
            Err(e) => {
                self.log(
                    LogLevel::Warning,
                    format!("Failed to remove custom skin data for {lower}: {e}"),
                );
            }
        }
    }

    fn set_custom_skin_data(&mut self, skin_name: &str, skin_data: CustomSkinData) {
        let lower = sanitize_custom_skin_name(skin_name);
        let path = Self::resolve_custom_skin_file(&lower);
        let file = CustomSkinFile::from_data(&skin_data);
        if self.write_json_file(&path, &file, "Failed to save custom skin data for ", &lower) {
            self.custom_skin_index.insert(format!("{lower}.customskin"));
            self.custom_skins_cache.insert(lower, Some(skin_data));
        }
    }

    // --- Legacy skins & players ---

    fn get_legacy_skin_data(
        &mut self,
        skin_name: &str,
    ) -> Result<Option<LegacySkinData>, StorageError> {
        let lower = skin_name.to_lowercase();
        if let Some(cached) = self.legacy_skins_cache.get(&lower) {
            return Ok(cached.clone());
        }
        let path = Self::resolve_legacy_skin_file(&lower);
        let loaded = self
            .read_json_or_quarantine::<LegacySkinFile>(&path)?
            .map(|f| f.to_data());
        self.legacy_skins_cache.insert(lower, loaded.clone());
        Ok(loaded)
    }

    fn remove_legacy_skin_data(&mut self, skin_name: &str) {
        let lower = skin_name.to_lowercase();
        let path = Self::resolve_legacy_skin_file(&lower);
        match self.fs.delete(&path) {
            Ok(_) => {
                self.legacy_skins_cache.insert(lower, None);
            }
            Err(e) => {
                self.log(
                    LogLevel::Warning,
                    format!("Failed to remove legacy skin data for {skin_name}: {e}"),
                );
            }
        }
    }

    fn get_legacy_player_data(
        &mut self,
        player_name: &str,
    ) -> Result<Option<LegacyPlayerData>, StorageError> {
        let lower = player_name.to_lowercase();
        if let Some(cached) = self.legacy_players_cache.get(&lower) {
            return Ok(cached.clone());
        }
        let path = Self::resolve_legacy_player_file(&lower);
        let loaded = self
            .read_json_or_quarantine::<LegacyPlayerFile>(&path)?
            .map(|f| f.to_data());
        self.legacy_players_cache.insert(lower, loaded.clone());
        Ok(loaded)
    }

    fn remove_legacy_player_data(&mut self, player_name: &str) {
        let lower = player_name.to_lowercase();
        let path = Self::resolve_legacy_player_file(&lower);
        match self.fs.delete(&path) {
            Ok(_) => {
                self.legacy_players_cache.insert(lower, None);
            }
            Err(e) => {
                self.log(
                    LogLevel::Warning,
                    format!("Failed to remove legacy player data for {player_name}: {e}"),
                );
            }
        }
    }

    // --- GUI queries ---

    fn get_total_custom_skins(&mut self) -> usize {
        self.custom_gui_skin_names(0, usize::MAX).len()
    }

    fn get_custom_gui_skins(&mut self, offset: usize, limit: usize) -> Vec<GUIRawSkinEntry> {
        let names = self.custom_gui_skin_names(offset, limit);
        let mut out = Vec::with_capacity(names.len());
        for name in names {
            match self.get_custom_skin_data(&name) {
                Ok(Some(data)) => match get_skin_texture_hash(&data.property.value) {
                    Ok(texture_hash) => {
                        let display = data
                            .display_name
                            .unwrap_or_else(|| convert_plain_to_json(&name));
                        out.push(GUIRawSkinEntry {
                            skin_identifier: SkinIdentifier::of_custom(&name),
                            skin_name: display,
                            texture_hash,
                            extra_lore: Vec::new(),
                        });
                    }
                    Err(e) => {
                        self.log(
                            LogLevel::Warning,
                            format!("Failed to decode texture hash for custom skin {name}: {e}"),
                        );
                    }
                },
                Ok(None) => {}
                Err(e) => {
                    self.log(
                        LogLevel::Warning,
                        format!("Failed to load skin data for {name}: {e}"),
                    );
                }
            }
        }
        out
    }

    fn get_total_player_skins(&mut self) -> usize {
        self.player_gui_skin_names(0, usize::MAX).len()
    }

    fn get_player_gui_skins(&mut self, offset: usize, limit: usize) -> Vec<GUIRawSkinEntry> {
        let names = self.player_gui_skin_names(offset, limit);
        let mut out = Vec::with_capacity(names.len());
        for name in names {
            let Ok(uuid) = Uuid::parse_str(&name) else {
                self.log(
                    LogLevel::Warning,
                    format!("Skipping non-UUID player skin file: {name}"),
                );
                continue;
            };
            match self.get_player_skin_data(uuid) {
                Ok(Some(data)) => match get_skin_texture_hash(&data.property.value) {
                    Ok(texture_hash) => {
                        out.push(GUIRawSkinEntry {
                            skin_identifier: SkinIdentifier::of_player(uuid),
                            skin_name: convert_plain_to_json(&data.last_known_name),
                            texture_hash,
                            extra_lore: Vec::new(),
                        });
                    }
                    Err(e) => {
                        self.log(
                            LogLevel::Warning,
                            format!("Failed to decode texture hash for player skin {name}: {e}"),
                        );
                    }
                },
                Ok(None) => {}
                Err(e) => {
                    self.log(
                        LogLevel::Warning,
                        format!("Failed to load skin data for {name}: {e}"),
                    );
                }
            }
        }
        out
    }

    // --- Purge ---

    fn purge_stored_old_skins(&mut self, target_epoch_seconds: i64) -> Result<(), StorageError> {
        let mut cursor: Option<String> = None;
        loop {
            let step = self.purge_stored_old_skins_step(
                target_epoch_seconds,
                cursor.as_deref(),
                usize::MAX,
            )?;
            if step.next_cursor.is_none() {
                return Ok(());
            }
            cursor = step.next_cursor;
        }
    }

    fn purge_stored_old_skins_step(
        &mut self,
        target_epoch_seconds: i64,
        cursor: Option<&str>,
        max_items: usize,
    ) -> Result<PurgeStepResult, StorageError> {
        if max_items == 0 {
            let has_any = match cursor {
                None => !self.player_skin_index.is_empty(),
                Some(c) => self
                    .player_skin_index
                    .range::<str, _>((Bound::Excluded(c), Bound::Unbounded))
                    .next()
                    .is_some(),
            };
            return Ok(PurgeStepResult {
                checked: 0,
                deleted: 0,
                next_cursor: if has_any {
                    cursor.map(str::to_string)
                } else {
                    None
                },
            });
        }

        let batch: Vec<String> = match cursor {
            None => self
                .player_skin_index
                .iter()
                .take(max_items)
                .cloned()
                .collect(),
            Some(c) => self
                .player_skin_index
                .range::<str, _>((Bound::Excluded(c), Bound::Unbounded))
                .take(max_items)
                .cloned()
                .collect(),
        };

        let mut checked = 0usize;
        let mut deleted = 0usize;
        let mut last_seen: Option<String> = None;

        for file_name in &batch {
            checked += 1;
            last_seen = Some(file_name.clone());

            let path = join_rel(SKINS_DIR, file_name);
            let uuid_opt = file_name
                .strip_suffix(".playerskin")
                .and_then(|s| Uuid::parse_str(s).ok());

            let skin_data = if let Some(uuid) = uuid_opt {
                self.get_player_skin_data(uuid)?
            } else {
                let loaded = self
                    .read_json_or_quarantine::<PlayerSkinFile>(&path)?
                    .map(|f| f.to_data());
                if loaded.is_none() {
                    self.player_skin_index.remove(file_name);
                }
                loaded
            };

            // Spec02 §3.5 & §12 Quirk 17: file backend deletes when `timestamp != 0 && timestamp < target`.
            if let Some(data) = skin_data
                && data.timestamp != 0
                && data.timestamp < target_epoch_seconds
            {
                self.fs.delete(&path)?;
                self.player_skin_index.remove(file_name);
                if let Some(uuid) = uuid_opt {
                    self.player_skins_cache.insert(uuid, None);
                }
                deleted += 1;
            }
        }

        let has_more = last_seen.as_deref().is_some_and(|last| {
            self.player_skin_index
                .range::<str, _>((Bound::Excluded(last), Bound::Unbounded))
                .next()
                .is_some()
        });

        Ok(PurgeStepResult {
            checked,
            deleted,
            next_cursor: if has_more { last_seen } else { None },
        })
    }

    // --- Mojang UUID cache ---

    fn get_cached_uuid(
        &mut self,
        player_name: &str,
    ) -> Result<Option<MojangCacheData>, StorageError> {
        if let Some(cached) = self.mojang_cache.get(player_name) {
            return Ok(cached.clone());
        }
        let path = Self::resolve_cache_file(player_name);
        let loaded = self
            .read_json_or_quarantine::<MojangCacheFile>(&path)?
            .map(|f| f.to_data());
        self.mojang_cache
            .insert(player_name.to_string(), loaded.clone());
        Ok(loaded)
    }

    fn set_cached_uuid(&mut self, player_name: &str, cache_data: MojangCacheData) {
        let path = Self::resolve_cache_file(player_name);
        let file = MojangCacheFile::from_data(&cache_data);
        if self.write_json_file(&path, &file, "Failed to save cached UUID for ", player_name) {
            self.mojang_cache
                .insert(player_name.to_string(), Some(cache_data));
        }
    }

    // --- Cooldowns ---

    fn get_all_cooldown_profiles(&mut self) -> Result<Vec<Uuid>, StorageError> {
        let mut profiles = Vec::new();
        for file_name in &self.cooldown_index {
            // Spec02 §3.5 & §12 Quirk 18: split on '_' must yield exactly 2 parts
            // (group names containing '_' are ignored); returns one UUID per file.
            let parts: Vec<&str> = file_name.split('_').collect();
            if parts.len() != 2 {
                continue;
            }
            let Some(uuid_str) = parts.first().copied() else {
                continue;
            };
            // Rule R1: skip invalid UUID filenames safely instead of crashing with IllegalArgumentException.
            if let Some(uuid) = parse_unique_id_nullable(uuid_str) {
                profiles.push(uuid);
            }
        }
        Ok(profiles)
    }

    fn get_cooldowns(&mut self, owner: Uuid) -> Result<Vec<StorageCooldown>, StorageError> {
        let candidates: Vec<(String, String)> = self
            .cooldown_index
            .iter()
            .filter_map(|file_name| {
                let parts: Vec<&str> = file_name.split('_').collect();
                if parts.len() != 2 {
                    return None;
                }
                let uuid_str = *parts.first()?;
                let parsed = parse_unique_id_nullable(uuid_str)?;
                if parsed != owner {
                    return None;
                }
                let group = parts.get(1)?.strip_suffix(".cooldown")?.to_string();
                Some((file_name.clone(), group))
            })
            .collect();

        let mut out = Vec::new();
        for (file_name, group) in candidates {
            let cache_key = (owner, group.clone());
            if let Some(cached) = self.cooldowns_cache.get(&cache_key) {
                if let Some(cd) = cached {
                    out.push(cd.clone());
                }
                continue;
            }
            let path = join_rel(COOLDOWNS_DIR, &file_name);
            match self.read_json_or_quarantine::<CooldownFile>(&path) {
                Ok(Some(file)) => {
                    let cd = file.to_data();
                    self.cooldowns_cache.insert(cache_key, Some(cd.clone()));
                    out.push(cd);
                }
                Ok(None) => {
                    self.cooldown_index.remove(&file_name);
                    self.cooldowns_cache.insert(cache_key, None);
                }
                Err(e) => {
                    self.log(
                        LogLevel::Debug,
                        format!("Failed to load cooldown data for {owner}: {e}"),
                    );
                }
            }
        }
        Ok(out)
    }

    fn set_cooldown(&mut self, owner: Uuid, group_name: &str, creation_time: i64, duration: i64) {
        let data = StorageCooldown {
            owner,
            group_name: group_name.to_string(),
            creation_time,
            duration,
        };
        let path = Self::resolve_cooldown_file(owner, group_name);
        let file = CooldownFile::from_data(&data);
        if self.write_json_file(
            &path,
            &file,
            "Failed to save cooldown data for ",
            &owner.to_string(),
        ) {
            self.cooldown_index
                .insert(format!("{owner}_{group_name}.cooldown"));
            self.cooldowns_cache
                .insert((owner, group_name.to_string()), Some(data));
        }
    }

    fn remove_cooldown(&mut self, owner: Uuid, group_name: &str) {
        let path = Self::resolve_cooldown_file(owner, group_name);
        match self.fs.delete(&path) {
            Ok(_) => {
                self.cooldown_index
                    .remove(&format!("{owner}_{group_name}.cooldown"));
                self.cooldowns_cache
                    .insert((owner, group_name.to_string()), None);
            }
            Err(e) => {
                self.log(
                    LogLevel::Warning,
                    format!("Failed to remove cooldown data for {owner}: {e}"),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ComponentString, SkinType, base64_encode};
    use crate::storage::fs::MemFs;

    fn sample_texture_property(hash: &str) -> SkinProperty {
        let json = format!(
            r#"{{"timestamp":1733400000000,"profileId":"069a79f444e94726a5befca90e38aaf5","profileName":"Notch","textures":{{"SKIN":{{"url":"https://textures.minecraft.net/texture/{hash}"}}}}}}"#
        );
        SkinProperty::of(base64_encode(&json), "sig==")
    }

    fn open_adapter() -> FileAdapter<MemFs> {
        FileAdapter::open(MemFs::new(), GuiConfig::default(), 1_733_400_000).unwrap()
    }

    #[test]
    fn init_creates_expected_directories_without_legacy() {
        let adapter = open_adapter();
        assert!(adapter.fs().is_dir("skins"));
        assert!(adapter.fs().is_dir("players"));
        assert!(adapter.fs().is_dir("cooldowns"));
        assert!(adapter.fs().is_dir("cache"));
        assert!(!adapter.fs().is_dir("legacy"));
    }

    #[test]
    fn url_and_cache_file_naming_matches_spec02_section_3_2() {
        let url = "https://example.com/skin.png";
        assert_eq!(
            FileAdapter::<MemFs>::resolve_url_skin_file(url, SkinVariant::Classic),
            "skins/546c300ea109be60e6b15a0c198b808af90a46bc79c359c3fbec48a236537c02_CLASSIC.urlskin"
        );
        assert_eq!(
            FileAdapter::<MemFs>::resolve_url_index_file(url),
            "skins/546c300ea109be60e6b15a0c198b808af90a46bc79c359c3fbec48a236537c02.urlindex"
        );
        assert_eq!(
            FileAdapter::<MemFs>::resolve_cache_file("NoTcH"),
            "cache/NoTcH.mojangcache"
        );
    }

    // Ported AdapterHelper CRUD tests (player, history, favourites, all skin types, cache, cooldowns)
    #[test]
    fn adapter_helper_player_crud_and_history_favourites() {
        let mut adapter = open_adapter();
        let uuid = Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap();

        assert_eq!(adapter.get_player_data(uuid).unwrap(), None);
        let id = SkinIdentifier::of_custom("xknat");
        let pd = PlayerData::of(uuid, Some(id.clone()), true);
        adapter.set_player_data(uuid, &pd);
        assert_eq!(adapter.get_player_data(uuid).unwrap(), Some(pd.clone()));

        // Add history out of timestamp order + tie on timestamp
        let h1 = HistoryData::of(100, SkinIdentifier::of_custom("first"));
        let h2 = HistoryData::of(200, SkinIdentifier::of_custom("second_a"));
        let h3 = HistoryData::of(200, SkinIdentifier::of_custom("second_b"));
        let h4 = HistoryData::of(300, SkinIdentifier::of_custom("third"));
        adapter.add_player_history(uuid, h1.clone());
        adapter.add_player_history(uuid, h2.clone());
        adapter.add_player_history(uuid, h3.clone());
        adapter.add_player_history(uuid, h4.clone());

        assert_eq!(adapter.get_player_history_count(uuid).unwrap(), 4);
        // Descending by timestamp; ties preserve file order (second_a before second_b)
        assert_eq!(
            adapter.get_player_history(uuid, 0, 10).unwrap(),
            vec![h4.clone(), h2.clone(), h3.clone(), h1.clone()]
        );
        assert_eq!(
            adapter.get_player_history(uuid, 1, 2).unwrap(),
            vec![h2.clone(), h3.clone()]
        );

        // set_player_data preserves history
        adapter.set_player_data(uuid, &PlayerData::of(uuid, None, false));
        assert_eq!(adapter.get_player_history_count(uuid).unwrap(), 4);

        // remove_player_history removes ALL entries with equal timestamp (spec02 §12 Quirk 8)
        adapter.remove_player_history(uuid, 200);
        assert_eq!(
            adapter.get_player_history(uuid, 0, 10).unwrap(),
            vec![h4.clone(), h1.clone()]
        );

        // trim keeps newest N
        adapter.trim_player_history(uuid, 1);
        assert_eq!(adapter.get_player_history(uuid, 0, 10).unwrap(), vec![h4]);
        adapter.trim_player_history(uuid, 0);
        assert_eq!(adapter.get_player_history_count(uuid).unwrap(), 0);

        // Favourites
        let f1 = FavouriteData::of(10, SkinIdentifier::of_custom("a"));
        let f2 = FavouriteData::of(20, SkinIdentifier::of_custom("b"));
        let f3 = FavouriteData::of(30, SkinIdentifier::of_custom("c"));
        adapter.add_player_favourite(uuid, f1.clone());
        adapter.add_player_favourite(uuid, f2.clone());
        adapter.add_player_favourite(uuid, f3.clone());
        assert_eq!(adapter.get_player_favourite_count(uuid).unwrap(), 3);
        assert_eq!(
            adapter.get_player_favourites(uuid, 0, 2).unwrap(),
            vec![f3.clone(), f2.clone()]
        );
        adapter.remove_player_favourite(uuid, &SkinIdentifier::of_custom("b"));
        assert_eq!(
            adapter.get_player_favourites(uuid, 0, 10).unwrap(),
            vec![f3.clone(), f1]
        );
        adapter.trim_player_favourites(uuid, 1);
        assert_eq!(adapter.get_player_favourites(uuid, 0, 10).unwrap(), vec![f3]);
    }

    #[test]
    fn adapter_helper_all_skin_types_and_cache() {
        let mut adapter = open_adapter();
        let uuid = Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap();
        let prop = sample_texture_property("abc123");

        // Player skin
        let ps = PlayerSkinData {
            unique_id: uuid,
            last_known_name: "Notch".to_string(),
            property: prop.clone(),
            timestamp: 1_733_400_000,
        };
        adapter.set_player_skin_data(uuid, ps.clone());
        assert_eq!(adapter.get_player_skin_data(uuid).unwrap(), Some(ps));
        adapter.remove_player_skin_data(uuid);
        assert_eq!(adapter.get_player_skin_data(uuid).unwrap(), None);

        // URL skin + index
        let url = "https://example.com/skin.png";
        let us = URLSkinData {
            url: url.to_string(),
            mine_skin_id: "ms1".to_string(),
            property: prop.clone(),
            skin_variant: SkinVariant::Slim,
        };
        adapter.set_url_skin_data(url, us.clone());
        assert_eq!(
            adapter.get_url_skin_data(url, SkinVariant::Slim).unwrap(),
            Some(us)
        );
        assert_eq!(
            adapter.get_url_skin_data(url, SkinVariant::Classic).unwrap(),
            None
        );
        let ui = URLIndexData {
            url: url.to_string(),
            skin_variant: SkinVariant::Slim,
        };
        adapter.set_url_skin_index(url, ui.clone());
        assert_eq!(adapter.get_url_skin_index(url).unwrap(), Some(ui));
        adapter.remove_url_skin_data(url, SkinVariant::Slim);
        // Index remains untouched when URL skin removed
        assert!(adapter.get_url_skin_index(url).unwrap().is_some());
        adapter.remove_url_skin_index(url);
        assert_eq!(adapter.get_url_skin_index(url).unwrap(), None);

        // Custom skin (lower-cased)
        let cs = CustomSkinData::of(
            "MyCustom",
            Some(ComponentString::new(r#"{"text":"My Custom"}"#)),
            prop.clone(),
        );
        adapter.set_custom_skin_data("MYCUSTOM", cs.clone());
        assert_eq!(adapter.get_custom_skin_data("mycustom").unwrap(), Some(cs));
        adapter.remove_custom_skin_data("MyCustom");
        assert_eq!(adapter.get_custom_skin_data("mycustom").unwrap(), None);

        // Mojang cache (case-sensitive filename, spec02 §12 Quirk 2)
        let mc = MojangCacheData {
            unique_id: Some(uuid),
            timestamp: 1000,
        };
        adapter.set_cached_uuid("Notch", mc.clone());
        assert_eq!(adapter.get_cached_uuid("Notch").unwrap(), Some(mc));
        assert_eq!(adapter.get_cached_uuid("notch").unwrap(), None);
    }

    #[test]
    fn startup_migration_renames_capitalized_folders_and_migrates_legacy_skins() {
        let mut fs = MemFs::new();
        // Pre-v15 capitalized folders
        fs.seed_str("Skins/TwoLine.skin", "val1\nsig1\n");
        fs.seed_str("Skins/SentinelZero.skin", "val2\nsig2\n0");
        fs.seed_str("Skins/SentinelNeg.skin", "val3\nsig3\n-1");
        fs.seed_str("Skins/SentinelFuture.skin", "val4\nsig4\n4102444800000");
        fs.seed_str("Skins/OldPlayer.skin", "val5\nsig5\n1600000000000");
        fs.seed_str("Skins/Broken.skin", "only_one_line");

        let mut adapter = FileAdapter::open(fs, GuiConfig::default(), 1_733_400_000).unwrap();

        assert!(!adapter.fs().exists("Skins"));
        assert!(adapter.fs().is_dir("skins"));

        // 2-line and sentinel timestamps become custom skins (lower-cased)
        assert_eq!(
            adapter.get_custom_skin_data("twoline").unwrap().unwrap().property,
            SkinProperty::of("val1", "sig1")
        );
        assert!(adapter.get_custom_skin_data("sentinelzero").unwrap().is_some());
        assert!(adapter.get_custom_skin_data("sentinelneg").unwrap().is_some());
        assert!(adapter.get_custom_skin_data("sentinelfuture").unwrap().is_some());
        assert!(!adapter.fs().exists("skins/TwoLine.skin"));

        // Normal timestamp becomes legacy skin
        let legacy = adapter.get_legacy_skin_data("OldPlayer").unwrap().unwrap();
        assert_eq!(legacy.skin_name, "OldPlayer");
        assert_eq!(legacy.property, SkinProperty::of("val5", "sig5"));
        assert!(!adapter.fs().exists("skins/OldPlayer.skin"));

        // Broken file failed cleanly with warning and was left untouched
        assert!(adapter.fs().exists("skins/Broken.skin"));
        assert!(
            adapter
                .take_logs()
                .iter()
                .any(|l| l.message.contains("Failed to migrate legacy skin file: Broken.skin"))
        );
    }

    #[test]
    fn quirk_spec02_12_legacy_player_migration_preserves_newline_and_aborts_on_uuid() {
        // Part 1: trailing newline is NOT trimmed
        let mut fs = MemFs::new();
        fs.seed_str("Players/Steve123.player", "notch\n");
        let mut adapter = FileAdapter::open(fs, GuiConfig::default(), 1_733_400_000).unwrap();
        assert!(!adapter.fs().exists("Players"));
        let lp = adapter.get_legacy_player_data("steve123").unwrap().unwrap();
        assert_eq!(lp.player_name, "Steve123");
        assert_eq!(lp.skin_name, "notch\n");
        assert!(!adapter.fs().exists("players/Steve123.player"));

        // Part 2: encountering a UUID-named .player file aborts migration of later files
        let mut fs2 = MemFs::new();
        // '069a...' sorts before 'Zed.player' in BTreeMap/MemFs list_dir
        fs2.seed_str("players/069a79f4-44e9-4726-a5be-fca90e38aaf5.player", "{}");
        fs2.seed_str("players/Zed.player", "notch");
        let mut adapter2 = FileAdapter::open(fs2, GuiConfig::default(), 1_733_400_000).unwrap();
        assert!(adapter2.fs().exists("players/Zed.player"));
        assert_eq!(adapter2.get_legacy_player_data("Zed").unwrap(), None);
    }

    #[test]
    fn rule_r6_corrupt_files_are_quarantined_with_unix_timestamp_and_treated_as_absent() {
        let mut fs = MemFs::new();
        let uuid = Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap();
        fs.seed_str(&format!("players/{uuid}.player"), "{not valid json");
        fs.seed_str("skins/badcustom.customskin", "<<<corrupt>>>");
        fs.seed_str(&format!("skins/{uuid}.playerskin"), "corrupt!");

        let mut adapter = FileAdapter::open(fs, GuiConfig::default(), 1_700_000_123).unwrap();

        // Corrupt player file is quarantined and treated as absent
        assert_eq!(adapter.get_player_data(uuid).unwrap(), None);
        assert!(!adapter.fs().exists(&format!("players/{uuid}.player")));
        assert_eq!(
            adapter
                .fs()
                .get_str(&format!("players/{uuid}.player.corrupt-1700000123"))
                .as_deref(),
            Some("{not valid json")
        );

        // Corrupt custom skin is quarantined and removed from GUI index
        assert_eq!(adapter.get_custom_skin_data("badcustom").unwrap(), None);
        assert!(
            adapter
                .fs()
                .exists("skins/badcustom.customskin.corrupt-1700000123")
        );
        assert_eq!(adapter.get_total_custom_skins(), 0);

        // Corrupt player skin during purge is quarantined instead of aborting purge
        adapter.set_now_secs(1_700_000_999);
        adapter.purge_stored_old_skins(1_700_000_500).unwrap();
        assert!(
            adapter
                .fs()
                .exists(&format!("skins/{uuid}.playerskin.corrupt-1700000999"))
        );
    }

    #[test]
    fn plan_a5_in_memory_cache_and_indexes_avoid_redundant_fs_reads_and_lists() {
        let mut fs = MemFs::new();
        let prop = sample_texture_property("deadbeef");
        let cs = CustomSkinFile::from_data(&CustomSkinData::of("alpha", None, prop.clone()));
        fs.seed_str("skins/alpha.customskin", &serde_json::to_string(&cs).unwrap());

        let mut adapter = FileAdapter::open(fs, GuiConfig::default(), 1_733_400_000).unwrap();
        adapter.fs_mut().reset_counters();

        // First read hits Fs once
        assert!(adapter.get_custom_skin_data("alpha").unwrap().is_some());
        assert_eq!(adapter.fs().read_count(), 1);

        // Second read is served from cache (0 Fs reads)
        assert!(adapter.get_custom_skin_data("alpha").unwrap().is_some());
        assert_eq!(adapter.fs().read_count(), 1);

        // GUI total & listing use the in-memory index and cache (0 Fs lists, 0 extra reads)
        assert_eq!(adapter.get_total_custom_skins(), 1);
        let entries = adapter.get_custom_gui_skins(0, 36);
        assert_eq!(entries.len(), 1);
        assert_eq!(adapter.fs().list_count(), 0);
        assert_eq!(adapter.fs().read_count(), 1);
    }

    #[test]
    fn quirk_spec02_17_purge_uses_strict_less_than_and_skips_zero_and_supports_bounded_steps() {
        let mut adapter = open_adapter();
        let prop = sample_texture_property("1111");
        let u1 = Uuid::parse_str("00000000-0000-0000-0000-000000000001").unwrap();
        let u2 = Uuid::parse_str("00000000-0000-0000-0000-000000000002").unwrap();
        let u3 = Uuid::parse_str("00000000-0000-0000-0000-000000000003").unwrap();
        let u4 = Uuid::parse_str("00000000-0000-0000-0000-000000000004").unwrap();

        // u1: timestamp 0 (skipped!)
        adapter.set_player_skin_data(
            u1,
            PlayerSkinData {
                unique_id: u1,
                last_known_name: "Zero".into(),
                property: prop.clone(),
                timestamp: 0,
            },
        );
        // u2: timestamp 999 (< 1000 -> deleted)
        adapter.set_player_skin_data(
            u2,
            PlayerSkinData {
                unique_id: u2,
                last_known_name: "Old".into(),
                property: prop.clone(),
                timestamp: 999,
            },
        );
        // u3: timestamp 1000 (== 1000 -> kept by FileAdapter strict `<`)
        adapter.set_player_skin_data(
            u3,
            PlayerSkinData {
                unique_id: u3,
                last_known_name: "Exact".into(),
                property: prop.clone(),
                timestamp: 1000,
            },
        );
        // u4: timestamp 500 (< 1000 -> deleted)
        adapter.set_player_skin_data(
            u4,
            PlayerSkinData {
                unique_id: u4,
                last_known_name: "Older".into(),
                property: prop,
                timestamp: 500,
            },
        );

        // Run bounded steps of 2 items each
        let s1 = adapter.purge_stored_old_skins_step(1000, None, 2).unwrap();
        assert_eq!(s1.checked, 2);
        assert_eq!(s1.deleted, 1);
        assert!(s1.next_cursor.is_some());

        let s2 = adapter
            .purge_stored_old_skins_step(1000, s1.next_cursor.as_deref(), 2)
            .unwrap();
        assert_eq!(s2.checked, 2);
        assert_eq!(s2.deleted, 1);
        assert!(s2.next_cursor.is_none());

        assert!(adapter.get_player_skin_data(u1).unwrap().is_some());
        assert!(adapter.get_player_skin_data(u2).unwrap().is_none());
        assert!(adapter.get_player_skin_data(u3).unwrap().is_some());
        assert!(adapter.get_player_skin_data(u4).unwrap().is_none());
    }

    #[test]
    fn quirk_spec02_18_cooldown_split_underscore_and_duplicate_profiles() {
        let mut adapter = open_adapter();
        let u1 = Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap();

        adapter.set_cooldown(u1, "skin", 100, 30);
        adapter.set_cooldown(u1, "skull", 110, 20);
        // Group name containing '_' is written, but ignored on split('_') == 2 (Quirk 18)
        adapter.set_cooldown(u1, "bad_group", 120, 10);
        // Garbage non-UUID filename doesn't panic (Rule R1)
        adapter
            .fs_mut()
            .seed_str("cooldowns/notauuid_skin.cooldown", "{}");
        adapter.reload_indexes().unwrap();

        let profiles = adapter.get_all_cooldown_profiles().unwrap();
        // Returns one UUID per matching file (duplicates possible)
        assert_eq!(profiles, vec![u1, u1]);

        let cds = adapter.get_cooldowns(u1).unwrap();
        assert_eq!(cds.len(), 2);
        assert!(cds.iter().any(|c| c.group_name == "skin"));
        assert!(cds.iter().any(|c| c.group_name == "skull"));
        assert!(!cds.iter().any(|c| c.group_name == "bad_group"));
    }

    #[test]
    fn quirk_spec08_2_file_adapter_limit_zero_returns_one_entry() {
        let mut adapter = open_adapter();
        let prop = sample_texture_property("cafe");
        adapter.set_custom_skin_data("a", CustomSkinData::of("a", None, prop.clone()));
        adapter.set_custom_skin_data("b", CustomSkinData::of("b", None, prop));

        // limit == 0 returns 1 item because FileAdapter appends before checking `size >= limit`
        let res = adapter.get_custom_gui_skins(0, 0);
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].skin_identifier, SkinIdentifier::of_custom("a"));
    }

    #[test]
    fn quirk_spec08_4_only_show_list_empty_shows_nothing_and_excludes_recommendations() {
        let mut cfg = GuiConfig::default();
        cfg.custom.only_show_list = true;
        cfg.custom.list = Vec::new();

        let mut adapter = FileAdapter::open(MemFs::new(), cfg, 1_733_400_000).unwrap();
        let prop = sample_texture_property("beef");
        adapter.set_custom_skin_data("myskin", CustomSkinData::of("myskin", None, prop.clone()));
        assert_eq!(adapter.get_total_custom_skins(), 0);
        assert!(adapter.get_custom_gui_skins(0, 36).is_empty());

        // Disable filter: myskin shows, sr-recommendation-* excluded
        let mut cfg2 = GuiConfig::default();
        cfg2.custom.only_show_list = false;
        adapter.set_gui_config(cfg2);
        adapter.set_custom_skin_data(
            "sr-recommendation-vampire",
            CustomSkinData::of("sr-recommendation-vampire", None, prop),
        );
        assert_eq!(adapter.get_total_custom_skins(), 1);
    }

    #[test]
    fn migrate_legacy_player_maps_to_custom_or_legacy_and_deletes_legacy_record() {
        let mut fs = MemFs::new();
        fs.seed_str("players/Alice.player", "MyCustom");
        fs.seed_str("players/Bob.player", "MissingSkin");
        let mut adapter = FileAdapter::open(fs, GuiConfig::default(), 1_733_400_000).unwrap();

        let prop = sample_texture_property("1234");
        adapter.set_custom_skin_data("mycustom", CustomSkinData::of("mycustom", None, prop));

        let alice_uuid = Uuid::parse_str("00000000-0000-0000-0000-000000000010").unwrap();
        let bob_uuid = Uuid::parse_str("00000000-0000-0000-0000-000000000011").unwrap();

        assert!(adapter.migrate_legacy_player("Alice", alice_uuid).unwrap());
        assert_eq!(
            adapter.get_player_data(alice_uuid).unwrap(),
            Some(PlayerData::of(
                alice_uuid,
                Some(SkinIdentifier::of_custom("mycustom")),
                false
            ))
        );
        assert_eq!(adapter.get_legacy_player_data("Alice").unwrap(), None);

        assert!(adapter.migrate_legacy_player("Bob", bob_uuid).unwrap());
        assert_eq!(
            adapter.get_player_data(bob_uuid).unwrap(),
            Some(PlayerData::of(
                bob_uuid,
                Some(SkinIdentifier::of("MissingSkin", None, SkinType::Legacy)),
                false
            ))
        );
        assert!(!adapter.migrate_legacy_player("Bob", bob_uuid).unwrap());
    }
}
