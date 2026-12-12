//! Configuration model, YAML parser, migrations, post-load corrections, and commented
//! `config.yml` renderer (spec04 §1–§12 and Plan D1–D7).
//!
//! Only the options that have an effect on Pumpkin are modelled (audit:
//! `docs/port/config-audit.md`). Settings that only exist for Java servers are recognised when a
//! SkinsRestorer or PumpkinSkins 1.0.x file still holds them ([`REMOVED_KEYS`]), reported once
//! and dropped by the next rewrite; see [`ParseReport`] and [`load_notices`].

pub mod migrate;
mod render;

use std::fmt;

use yaml_rust2::{Yaml, YamlLoader};

use crate::utils::{LocaleTag, parse_locale};
use migrate::{MigrationReport, get_path, migrate_yaml};

/// Required consent string for `commands.perSkinPermissionsConsent` (spec04 §4).
pub const CONSENT_MESSAGE: &str = "I will follow the rules";

/// Default `commands.maxHistoryLength` (`SharedGUI.HEAD_COUNT_PER_PAGE = 9 * 4`).
pub const HEAD_COUNT_PER_PAGE: i32 = 36;

/// Proxy mode detection (`ServerConfig.ProxyMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProxyMode {
    Enabled,
    Disabled,
    Auto,
}

impl ProxyMode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Enabled => "ENABLED",
            Self::Disabled => "DISABLED",
            Self::Auto => "AUTO",
        }
    }

    #[must_use]
    pub fn parse_str(s: &str) -> Option<Self> {
        if s.eq_ignore_ascii_case("ENABLED") {
            Some(Self::Enabled)
        } else if s.eq_ignore_ascii_case("DISABLED") {
            Some(Self::Disabled)
        } else if s.eq_ignore_ascii_case("AUTO") {
            Some(Self::Auto)
        } else {
            None
        }
    }
}

/// Pumpkin-specific live self-refresh strategy (PARITY D8 / Plan D6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SelfRefresh {
    Transfer,
    Notice,
    /// The round trip plus the player's own tab entry replaced while parked in the limbo world:
    /// the respawn of the way back shows the new skin without a reconnect (plan 07 W1).
    Respawn,
}

impl SelfRefresh {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Transfer => "TRANSFER",
            Self::Notice => "NOTICE",
            Self::Respawn => "RESPAWN",
        }
    }

    #[must_use]
    pub fn parse_str(s: &str) -> Option<Self> {
        if s.eq_ignore_ascii_case("TRANSFER") {
            Some(Self::Transfer)
        } else if s.eq_ignore_ascii_case("NOTICE") {
            Some(Self::Notice)
        } else if s.eq_ignore_ascii_case("RESPAWN") {
            Some(Self::Respawn)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessagesConfig {
    pub locale: LocaleTag,
    pub console_locale: LocaleTag,
    pub disable_prefix: bool,
    pub per_issuer_locale: bool,
    pub date_format: String,
}

impl Default for MessagesConfig {
    fn default() -> Self {
        Self {
            locale: LocaleTag::english(),
            console_locale: LocaleTag::english(),
            disable_prefix: false,
            per_issuer_locale: true,
            date_format: "dd MMMM yyyy".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestrictSkinUrlsConfig {
    pub enabled: bool,
    pub list: Vec<String>,
}

impl Default for RestrictSkinUrlsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            list: vec![
                "https://i.imgur.com".to_string(),
                "http://i.imgur.com".to_string(),
                "https://storage.googleapis.com".to_string(),
                "http://storage.googleapis.com".to_string(),
                "https://cdn.discordapp.com".to_string(),
                "http://cdn.discordapp.com".to_string(),
                "https://textures.minecraft.net".to_string(),
                "http://textures.minecraft.net".to_string(),
            ],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisabledSkinsConfig {
    pub enabled: bool,
    pub list: Vec<String>,
}

impl Default for DisabledSkinsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            list: vec!["steve".to_string(), "owner".to_string()],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomHelpConfig {
    pub enabled: bool,
    pub message: Vec<String>,
}

impl Default for CustomHelpConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            message: vec![
                "<yellow>Skin plugin Help".to_string(),
                "<gray>---------------------".to_string(),
                "<gray>/skin set <skin> - <yellow>Set your skin".to_string(),
            ],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandsConfig {
    pub skin_change_cooldown: i32,
    pub skull_get_cooldown: i32,
    pub skin_error_cooldown: i32,
    pub skull_error_cooldown: i32,
    pub restrict_skin_urls: RestrictSkinUrlsConfig,
    pub disabled_skins: DisabledSkinsConfig,
    pub per_skin_permissions_consent: String,
    pub per_skin_permissions: bool,
    pub max_history_length: i32,
    pub max_favourite_length: i32,
    pub custom_help: CustomHelpConfig,
    pub disable_skin_command: bool,
    pub disable_skull_command: bool,
    pub disable_gui_command: bool,
}

impl Default for CommandsConfig {
    fn default() -> Self {
        Self {
            skin_change_cooldown: 30,
            skull_get_cooldown: 30,
            skin_error_cooldown: 5,
            skull_error_cooldown: 5,
            restrict_skin_urls: RestrictSkinUrlsConfig::default(),
            disabled_skins: DisabledSkinsConfig::default(),
            per_skin_permissions_consent: String::new(),
            per_skin_permissions: false,
            max_history_length: HEAD_COUNT_PER_PAGE,
            max_favourite_length: HEAD_COUNT_PER_PAGE * 5,
            custom_help: CustomHelpConfig::default(),
            disable_skin_command: false,
            disable_skull_command: false,
            disable_gui_command: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuiSectionConfig {
    pub enabled: bool,
    pub index: i32,
    pub only_show_list: bool,
    pub list: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuiConfig {
    pub not_unlocked_skin: String,
    pub custom: GuiSectionConfig,
    pub players: GuiSectionConfig,
    pub recommendations: GuiSectionConfig,
}

impl Default for GuiConfig {
    fn default() -> Self {
        Self {
            not_unlocked_skin:
                "c10591e6909e6a281b371836e462d67a2c78fa0952e910f32b41a26c48c1757c".to_string(),
            custom: GuiSectionConfig {
                enabled: true,
                index: 0,
                only_show_list: false,
                list: vec!["xknat".to_string(), "pistonmaster".to_string()],
            },
            players: GuiSectionConfig {
                enabled: false,
                index: 1,
                only_show_list: false,
                list: vec![
                    "7dcfc130-344a-4719-9fbe-3176bc2075c6".to_string(),
                    "b1ae0778-4817-436c-96a3-a72c67cda060".to_string(),
                ],
            },
            recommendations: GuiSectionConfig {
                enabled: true,
                index: 2,
                only_show_list: false,
                list: vec!["vampire".to_string(), "space-suit".to_string()],
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefaultSkinsConfig {
    pub enabled: bool,
    pub apply_for_premium: bool,
    pub list: Vec<String>,
}

impl Default for DefaultSkinsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            apply_for_premium: false,
            list: vec![
                "xknat".to_string(),
                "pistonmaster".to_string(),
                "<random>".to_string(),
            ],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageConfig {
    pub default_skins: DefaultSkinsConfig,
    pub disallow_auto_update_skin: bool,
    pub skin_expires_after: i32,
    pub uuid_expires_after: i32,
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self {
            default_skins: DefaultSkinsConfig::default(),
            disallow_auto_update_skin: false,
            skin_expires_after: 15,
            uuid_expires_after: 60,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoundConfig {
    pub enabled: bool,
    pub value: String,
}

impl Default for SoundConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            value: "ENTITY_PLAYER_TELEPORT, 0.7".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyModeConfig {
    pub detection: ProxyMode,
}

impl Default for ProxyModeConfig {
    fn default() -> Self {
        Self {
            detection: ProxyMode::Auto,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerConfig {
    pub dismount_player_on_skin_update: bool,
    pub remount_player_on_skin_update: bool,
    pub dismount_passengers_on_skin_update: bool,
    pub sound: SoundConfig,
    pub proxy_mode: ProxyModeConfig,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            dismount_player_on_skin_update: true,
            remount_player_on_skin_update: true,
            dismount_passengers_on_skin_update: false,
            sound: SoundConfig::default(),
            proxy_mode: ProxyModeConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginConfig {
    pub no_skin_if_login_canceled: bool,
    pub always_apply_premium: bool,
    pub offline_mode_warning_enabled: bool,
}

impl Default for LoginConfig {
    fn default() -> Self {
        Self {
            no_skin_if_login_canceled: true,
            always_apply_premium: false,
            offline_mode_warning_enabled: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiConfig {
    pub mineskin_api_key: String,
    pub mineskin_secret_skins: bool,
    pub fetch_recommended_skins: bool,
    pub mojang_batch_window_seconds: i32,
    pub ely_by_enabled: bool,
}

impl Default for ApiConfig {
    fn default() -> Self {
        Self {
            mineskin_api_key: "key".to_string(),
            mineskin_secret_skins: false,
            fetch_recommended_skins: true,
            mojang_batch_window_seconds: 1,
            ely_by_enabled: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AdvancedConfig {
    pub disable_on_join_skins: bool,
    pub no_connections: bool,
    pub player_head_chat_objects: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DevConfig {
    pub debug: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PumpkinConfig {
    pub self_refresh: SelfRefresh,
    pub transfer_host: String,
    pub transfer_port: i32,
    pub limbo_world: String,
}

impl Default for PumpkinConfig {
    fn default() -> Self {
        Self {
            self_refresh: SelfRefresh::Transfer,
            transfer_host: String::new(),
            transfer_port: 0,
            limbo_world: "pumpkinskins_limbo".to_string(),
        }
    }
}

/// Complete typed PumpkinSkins configuration: the 59 SkinsRestorer keys that work on Pumpkin plus
/// the 4 `pumpkin.*` keys.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Config {
    pub messages: MessagesConfig,
    pub commands: CommandsConfig,
    pub gui: GuiConfig,
    pub storage: StorageConfig,
    pub server: ServerConfig,
    pub login: LoginConfig,
    pub api: ApiConfig,
    pub advanced: AdvancedConfig,
    pub dev: DevConfig,
    pub pumpkin: PumpkinConfig,
}

/// Fatal YAML parse error (distinct from missing/wrong-type keys so callers can quarantine
/// corrupt files under rule R6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    pub message: String,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid config YAML: {}", self.message)
    }
}

impl std::error::Error for ConfigError {}

/// Settings of SkinsRestorer (and of PumpkinSkins 1.0.x, which copied them) that have no effect
/// on Pumpkin and are no longer written. `true` marks a whole section. Includes the pre-v14 names
/// of the same options, which the migration no longer moves.
pub const REMOVED_KEYS: &[(&str, bool)] = &[
    ("database", true),
    ("commands.forceDefaultPermissions", false),
    ("proxy", true),
    ("server.resourcePackFix", false),
    ("server.proxyMode.api", false),
    ("advanced.enablePaperJoinListener", false),
    ("advanced.teleportRefresh", false),
    // pre-v14 layout (spec04 §12.3)
    ("MySQL", true),
    ("SkinWithoutPerm", false),
    ("NotAllowedCommandServers", true),
    ("ResourcePackFix", false),
    ("EnablePaperJoinListener", false),
];

/// At most this many key names are listed in one notice line.
const NOTICE_LIST_MAX: usize = 12;

/// Report returned alongside a parsed [`Config`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParseReport {
    /// True when the file should be written again: a key was missing or invalid, a migration ran,
    /// or the file still holds removed settings. A file rendered by [`Config::render`] never needs
    /// a rewrite, so a rewrite happens once and not on every start.
    pub needs_rewrite: bool,
    /// Paths of keys that were missing or invalid and fell back to defaults.
    pub defaulted_keys: Vec<&'static str>,
    /// The part of `defaulted_keys` that was present but unusable (wrong type or value).
    pub invalid_keys: Vec<&'static str>,
    /// Removed settings found in the file, as `REMOVED_KEYS` names them (`database.*` for a section).
    pub removed_keys: Vec<String>,
    /// Keys that are neither read nor known removed settings (typos, other plugins' keys...).
    pub unknown_keys: Vec<String>,
    /// `MYSQL` or `POSTGRESQL` when the file asks for database storage (`database.type`, or the
    /// older `database.enabled` / `MySQL.Enabled`). Pumpkin always uses FILE storage.
    pub requested_storage: Option<&'static str>,
    /// The file held at least one key (an empty or comment-only file is not worth a backup).
    pub file_had_keys: bool,
    /// Details of any v14 / GUI migrations that ran.
    pub migration: MigrationReport,
    /// Every key path the parser reads, in order (the kept options).
    read_keys: Vec<&'static str>,
}

impl ParseReport {
    /// Keep a copy of the file before it is rewritten. Every rewrite of a file that had keys is
    /// backed up: the rewrite drops removed and unknown keys, invalid values and the admin's own
    /// comments, and none of that may be lost.
    #[must_use]
    pub const fn backup_before_rewrite(&self) -> bool {
        self.needs_rewrite && self.file_had_keys
    }

    /// Every key path a current `config.yml` holds, in file order.
    #[must_use]
    pub fn kept_keys(&self) -> &[&'static str] {
        &self.read_keys
    }
}

/// The log lines that describe what loading `config.yml` found and did, at most one per kind.
/// `rewritten`: the file is being written again from the parsed values; `backup`: the name of the
/// copy kept before that.
#[must_use]
pub fn load_notices(report: &ParseReport, rewritten: bool, backup: Option<&str>) -> Vec<PostLoadLog> {
    let mut logs = Vec::new();
    let saved = backup.map_or_else(String::new, |b| format!(" The previous file is saved as {b}."));
    if let Some(kind) = report.requested_storage {
        logs.push(PostLoadLog {
            level: LogLevel::Error,
            message: format!(
                "database.type {kind} is not supported on Pumpkin: an SQL driver would block the whole \
                 server. Skins and player data are stored as files in the data folder (FILE)."
            ),
        });
    }
    if !report.removed_keys.is_empty() {
        logs.push(PostLoadLog {
            level: LogLevel::Warn,
            message: format!(
                "config.yml holds settings that have no effect on Pumpkin and {}: {}.{saved}",
                if rewritten { "were removed from the file" } else { "are ignored" },
                list_keys(&report.removed_keys)
            ),
        });
    }
    if !report.unknown_keys.is_empty() {
        let what = if rewritten {
            format!("removed from the file.{saved}")
        } else {
            "delete or correct them.".to_string()
        };
        logs.push(PostLoadLog {
            level: LogLevel::Warn,
            message: format!(
                "config.yml has unknown keys, ignored: {}; {what}",
                list_keys(&report.unknown_keys)
            ),
        });
    }
    if !report.invalid_keys.is_empty() {
        logs.push(PostLoadLog {
            level: LogLevel::Warn,
            message: format!(
                "config.yml has invalid values, the defaults are used: {}.{}",
                list_keys(&report.invalid_keys),
                if report.removed_keys.is_empty() && report.unknown_keys.is_empty() { saved.as_str() } else { "" }
            ),
        });
    }
    let missing = report.defaulted_keys.len().saturating_sub(report.invalid_keys.len());
    if report.file_had_keys && missing > 0 {
        let names: Vec<&str> = report
            .defaulted_keys
            .iter()
            .filter(|k| !report.invalid_keys.contains(k))
            .copied()
            .collect();
        logs.push(PostLoadLog {
            level: LogLevel::Info,
            message: format!("config.yml: missing keys, the defaults are used: {}", list_keys(&names)),
        });
    }
    if report.migration.migrated {
        logs.push(PostLoadLog {
            level: LogLevel::Info,
            message: format!(
                "config.yml: moved {} keys of an older SkinsRestorer layout to their current names",
                report.migration.logs.len()
            ),
        });
    }
    logs
}

fn list_keys<S: AsRef<str>>(keys: &[S]) -> String {
    let mut out: Vec<&str> = keys.iter().take(NOTICE_LIST_MAX).map(AsRef::as_ref).collect();
    let rest = keys.len().saturating_sub(NOTICE_LIST_MAX);
    let more = format!("and {rest} more");
    if rest > 0 {
        out.push(&more);
    }
    out.join(", ")
}

/// Log severity emitted by [`apply_post_load_corrections`] and [`load_notices`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

/// A single diagnostic log message produced by [`apply_post_load_corrections`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostLoadLog {
    pub level: LogLevel,
    pub message: String,
}

impl Config {
    /// Parse a YAML `config.yml` string into `(Config, ParseReport)`.
    ///
    /// - Syntactically broken YAML returns `Err(ConfigError)`.
    /// - Empty or comment-only YAML parses as an empty mapping → all defaults + `needs_rewrite = true`.
    /// - Migrations (v14 layout, `customGUI.*`) run on the parsed YAML tree before reading
    ///   properties.
    /// - Missing keys or invalid types fall back to defaults and set `needs_rewrite = true`.
    /// - Capped integers clamp silently and count as valid (do NOT set `needs_rewrite`).
    /// - Removed settings ([`REMOVED_KEYS`]) set `needs_rewrite`; unknown keys are only reported.
    pub fn parse(yaml_text: &str) -> Result<(Self, ParseReport), ConfigError> {
        let docs = YamlLoader::load_from_str(yaml_text).map_err(|e| ConfigError {
            message: e.to_string(),
        })?;

        let mut root = match docs.into_iter().next() {
            None | Some(Yaml::Null) => Yaml::Hash(yaml_rust2::yaml::Hash::new()),
            Some(doc @ Yaml::Hash(_)) => doc,
            Some(_) => {
                return Err(ConfigError {
                    message: "top-level YAML value must be a mapping".to_string(),
                });
            }
        };

        let file_had_keys = matches!(&root, Yaml::Hash(map) if !map.is_empty());
        let migration = migrate_yaml(&mut root);
        let mut report = ParseReport {
            needs_rewrite: migration.migrated,
            file_had_keys,
            requested_storage: requested_storage(&root),
            migration,
            ..ParseReport::default()
        };

        let d = Self::default();
        let cfg = Self {
            messages: MessagesConfig {
                locale: read_locale(&root, "messages.locale", d.messages.locale, &mut report),
                console_locale: read_locale(
                    &root,
                    "messages.consoleLocale",
                    d.messages.console_locale,
                    &mut report,
                ),
                disable_prefix: read_bool(
                    &root,
                    "messages.disablePrefix",
                    d.messages.disable_prefix,
                    &mut report,
                ),
                per_issuer_locale: read_bool(
                    &root,
                    "messages.perIssuerLocale",
                    d.messages.per_issuer_locale,
                    &mut report,
                ),
                date_format: read_string(
                    &root,
                    "messages.dateFormat",
                    d.messages.date_format,
                    &mut report,
                ),
            },
            commands: CommandsConfig {
                skin_change_cooldown: read_capped_int(
                    &root,
                    "commands.skinChangeCooldown",
                    d.commands.skin_change_cooldown,
                    0,
                    i32::MAX,
                    &mut report,
                ),
                skull_get_cooldown: read_capped_int(
                    &root,
                    "commands.skullGetCooldown",
                    d.commands.skull_get_cooldown,
                    0,
                    i32::MAX,
                    &mut report,
                ),
                skin_error_cooldown: read_capped_int(
                    &root,
                    "commands.skinErrorCooldown",
                    d.commands.skin_error_cooldown,
                    0,
                    i32::MAX,
                    &mut report,
                ),
                skull_error_cooldown: read_capped_int(
                    &root,
                    "commands.skullErrorCooldown",
                    d.commands.skull_error_cooldown,
                    0,
                    i32::MAX,
                    &mut report,
                ),
                restrict_skin_urls: RestrictSkinUrlsConfig {
                    enabled: read_bool(
                        &root,
                        "commands.restrictSkinUrls.enabled",
                        d.commands.restrict_skin_urls.enabled,
                        &mut report,
                    ),
                    list: read_string_list(
                        &root,
                        "commands.restrictSkinUrls.list",
                        d.commands.restrict_skin_urls.list,
                        &mut report,
                    ),
                },
                disabled_skins: DisabledSkinsConfig {
                    enabled: read_bool(
                        &root,
                        "commands.disabledSkins.enabled",
                        d.commands.disabled_skins.enabled,
                        &mut report,
                    ),
                    list: read_string_list(
                        &root,
                        "commands.disabledSkins.list",
                        d.commands.disabled_skins.list,
                        &mut report,
                    ),
                },
                per_skin_permissions_consent: read_string(
                    &root,
                    "commands.perSkinPermissionsConsent",
                    d.commands.per_skin_permissions_consent,
                    &mut report,
                ),
                per_skin_permissions: read_bool(
                    &root,
                    "commands.perSkinPermissions",
                    d.commands.per_skin_permissions,
                    &mut report,
                ),
                max_history_length: read_capped_int(
                    &root,
                    "commands.maxHistoryLength",
                    d.commands.max_history_length,
                    0,
                    i32::MAX,
                    &mut report,
                ),
                max_favourite_length: read_capped_int(
                    &root,
                    "commands.maxFavouriteLength",
                    d.commands.max_favourite_length,
                    0,
                    i32::MAX,
                    &mut report,
                ),
                custom_help: CustomHelpConfig {
                    enabled: read_bool(
                        &root,
                        "commands.customHelp.enabled",
                        d.commands.custom_help.enabled,
                        &mut report,
                    ),
                    message: read_string_list(
                        &root,
                        "commands.customHelp.message",
                        d.commands.custom_help.message,
                        &mut report,
                    ),
                },
                disable_skin_command: read_bool(
                    &root,
                    "commands.disableSkinCommand",
                    d.commands.disable_skin_command,
                    &mut report,
                ),
                disable_skull_command: read_bool(
                    &root,
                    "commands.disableSkullCommand",
                    d.commands.disable_skull_command,
                    &mut report,
                ),
                disable_gui_command: read_bool(
                    &root,
                    "commands.disableGUICommand",
                    d.commands.disable_gui_command,
                    &mut report,
                ),
            },
            gui: GuiConfig {
                not_unlocked_skin: read_string(
                    &root,
                    "gui.notUnlockedSkin",
                    d.gui.not_unlocked_skin,
                    &mut report,
                ),
                custom: GuiSectionConfig {
                    enabled: read_bool(
                        &root,
                        "gui.custom.enabled",
                        d.gui.custom.enabled,
                        &mut report,
                    ),
                    index: read_capped_int(
                        &root,
                        "gui.custom.index",
                        d.gui.custom.index,
                        0,
                        i32::MAX,
                        &mut report,
                    ),
                    only_show_list: read_bool(
                        &root,
                        "gui.custom.onlyShowList",
                        d.gui.custom.only_show_list,
                        &mut report,
                    ),
                    list: read_string_list(
                        &root,
                        "gui.custom.list",
                        d.gui.custom.list,
                        &mut report,
                    ),
                },
                players: GuiSectionConfig {
                    enabled: read_bool(
                        &root,
                        "gui.players.enabled",
                        d.gui.players.enabled,
                        &mut report,
                    ),
                    index: read_capped_int(
                        &root,
                        "gui.players.index",
                        d.gui.players.index,
                        0,
                        i32::MAX,
                        &mut report,
                    ),
                    only_show_list: read_bool(
                        &root,
                        "gui.players.onlyShowList",
                        d.gui.players.only_show_list,
                        &mut report,
                    ),
                    list: read_string_list(
                        &root,
                        "gui.players.list",
                        d.gui.players.list,
                        &mut report,
                    ),
                },
                recommendations: GuiSectionConfig {
                    enabled: read_bool(
                        &root,
                        "gui.recommendations.enabled",
                        d.gui.recommendations.enabled,
                        &mut report,
                    ),
                    index: read_capped_int(
                        &root,
                        "gui.recommendations.index",
                        d.gui.recommendations.index,
                        0,
                        i32::MAX,
                        &mut report,
                    ),
                    only_show_list: read_bool(
                        &root,
                        "gui.recommendations.onlyShowList",
                        d.gui.recommendations.only_show_list,
                        &mut report,
                    ),
                    list: read_string_list(
                        &root,
                        "gui.recommendations.list",
                        d.gui.recommendations.list,
                        &mut report,
                    ),
                },
            },
            storage: StorageConfig {
                default_skins: DefaultSkinsConfig {
                    enabled: read_bool(
                        &root,
                        "storage.defaultSkins.enabled",
                        d.storage.default_skins.enabled,
                        &mut report,
                    ),
                    apply_for_premium: read_bool(
                        &root,
                        "storage.defaultSkins.applyForPremium",
                        d.storage.default_skins.apply_for_premium,
                        &mut report,
                    ),
                    list: read_default_skins_list(
                        &root,
                        "storage.defaultSkins.list",
                        d.storage.default_skins.list,
                        &mut report,
                    ),
                },
                disallow_auto_update_skin: read_bool(
                    &root,
                    "storage.disallowAutoUpdateSkin",
                    d.storage.disallow_auto_update_skin,
                    &mut report,
                ),
                skin_expires_after: read_capped_int(
                    &root,
                    "storage.skinExpiresAfter",
                    d.storage.skin_expires_after,
                    0,
                    i32::MAX,
                    &mut report,
                ),
                uuid_expires_after: read_capped_int(
                    &root,
                    "storage.uuidExpiresAfter",
                    d.storage.uuid_expires_after,
                    0,
                    i32::MAX,
                    &mut report,
                ),
            },
            server: ServerConfig {
                dismount_player_on_skin_update: read_bool(
                    &root,
                    "server.dismountPlayerOnSkinUpdate",
                    d.server.dismount_player_on_skin_update,
                    &mut report,
                ),
                remount_player_on_skin_update: read_bool(
                    &root,
                    "server.remountPlayerOnSkinUpdate",
                    d.server.remount_player_on_skin_update,
                    &mut report,
                ),
                dismount_passengers_on_skin_update: read_bool(
                    &root,
                    "server.dismountPassengersOnSkinUpdate",
                    d.server.dismount_passengers_on_skin_update,
                    &mut report,
                ),
                sound: SoundConfig {
                    enabled: read_bool(
                        &root,
                        "server.sound.enabled",
                        d.server.sound.enabled,
                        &mut report,
                    ),
                    value: read_string(
                        &root,
                        "server.sound.value",
                        d.server.sound.value,
                        &mut report,
                    ),
                },
                proxy_mode: ProxyModeConfig {
                    detection: read_enum(
                        &root,
                        "server.proxyMode.detection",
                        d.server.proxy_mode.detection,
                        ProxyMode::parse_str,
                        &mut report,
                    ),
                },
            },
            login: LoginConfig {
                no_skin_if_login_canceled: read_bool(
                    &root,
                    "login.noSkinIfLoginCanceled",
                    d.login.no_skin_if_login_canceled,
                    &mut report,
                ),
                always_apply_premium: read_bool(
                    &root,
                    "login.alwaysApplyPremium",
                    d.login.always_apply_premium,
                    &mut report,
                ),
                offline_mode_warning_enabled: read_bool(
                    &root,
                    "login.offlineModeWarning.enabled",
                    d.login.offline_mode_warning_enabled,
                    &mut report,
                ),
            },
            api: ApiConfig {
                mineskin_api_key: read_string(
                    &root,
                    "api.mineskinAPIKey",
                    d.api.mineskin_api_key,
                    &mut report,
                ),
                mineskin_secret_skins: read_bool(
                    &root,
                    "api.mineskinSecretSkins",
                    d.api.mineskin_secret_skins,
                    &mut report,
                ),
                fetch_recommended_skins: read_bool(
                    &root,
                    "api.fetchRecommendedSkins",
                    d.api.fetch_recommended_skins,
                    &mut report,
                ),
                mojang_batch_window_seconds: read_uncapped_int(
                    &root,
                    "api.mojangBatchWindowSeconds",
                    d.api.mojang_batch_window_seconds,
                    &mut report,
                ),
                ely_by_enabled: read_bool(
                    &root,
                    "api.elyByEnabled",
                    d.api.ely_by_enabled,
                    &mut report,
                ),
            },
            advanced: AdvancedConfig {
                disable_on_join_skins: read_bool(
                    &root,
                    "advanced.disableOnJoinSkins",
                    d.advanced.disable_on_join_skins,
                    &mut report,
                ),
                no_connections: read_bool(
                    &root,
                    "advanced.noConnections",
                    d.advanced.no_connections,
                    &mut report,
                ),
                player_head_chat_objects: read_bool(
                    &root,
                    "advanced.playerHeadChatObjects",
                    d.advanced.player_head_chat_objects,
                    &mut report,
                ),
            },
            dev: DevConfig {
                debug: read_bool(&root, "dev.debug", d.dev.debug, &mut report),
            },
            pumpkin: PumpkinConfig {
                self_refresh: read_enum(
                    &root,
                    "pumpkin.selfRefresh",
                    d.pumpkin.self_refresh,
                    SelfRefresh::parse_str,
                    &mut report,
                ),
                transfer_host: read_string(
                    &root,
                    "pumpkin.transferHost",
                    d.pumpkin.transfer_host,
                    &mut report,
                ),
                transfer_port: read_capped_int(
                    &root,
                    "pumpkin.transferPort",
                    d.pumpkin.transfer_port,
                    0,
                    65535,
                    &mut report,
                ),
                limbo_world: read_string(
                    &root,
                    "pumpkin.limboWorld",
                    d.pumpkin.limbo_world,
                    &mut report,
                ),
            },
        };

        let mut removed = Vec::new();
        let mut unknown = Vec::new();
        classify_keys(&root, "", &report.read_keys, &mut removed, &mut unknown);
        if !removed.is_empty() {
            report.needs_rewrite = true;
        }
        report.removed_keys = removed;
        report.unknown_keys = unknown;

        Ok((cfg, report))
    }
}

/// The storage the file asks for, if it is a database (same precedence as the SkinsRestorer
/// migration, spec04 §12.4: `database.enabled`, then `MySQL.Enabled`, then `database.type`).
fn requested_storage(root: &Yaml) -> Option<&'static str> {
    let flag = get_path(root, "database.enabled")
        .and_then(Yaml::as_bool)
        .or_else(|| get_path(root, "MySQL.Enabled").and_then(Yaml::as_bool));
    if let Some(enabled) = flag {
        return enabled.then_some("MYSQL");
    }
    let kind = get_path(root, "database.type").and_then(Yaml::as_str)?;
    if kind.eq_ignore_ascii_case("MYSQL") {
        Some("MYSQL")
    } else if kind.eq_ignore_ascii_case("POSTGRESQL") {
        Some("POSTGRESQL")
    } else {
        None
    }
}

/// Walk the file and sort every key that is not read into removed settings and unknown keys.
fn classify_keys(
    node: &Yaml,
    path: &str,
    read: &[&'static str],
    removed: &mut Vec<String>,
    unknown: &mut Vec<String>,
) {
    if !path.is_empty() {
        if read.contains(&path) {
            return;
        }
        if let Some((name, section)) = REMOVED_KEYS
            .iter()
            .find(|(k, _)| path == *k || path.strip_prefix(k).is_some_and(|r| r.starts_with('.')))
        {
            let shown = if *section { format!("{name}.*") } else { (*name).to_string() };
            if !removed.contains(&shown) {
                removed.push(shown);
            }
            return;
        }
    }
    match node {
        // An empty mapping holds no value (the migration leaves the old parents of moved keys).
        Yaml::Hash(map) => {
            for (key, value) in map {
                let key = yaml_to_scalar_string(key).unwrap_or_else(|| "?".to_string());
                let child = if path.is_empty() { key } else { format!("{path}.{key}") };
                classify_keys(value, &child, read, removed, unknown);
            }
        }
        _ if path.is_empty() => {}
        _ => unknown.push(path.to_string()),
    }
}

/// Apply SkinsRestorer's post-load in-memory corrections (`SRPlugin.revertSettings`, spec04 §9.1).
/// The `ForceDefaultPermissions` rule is gone with its option: Pumpkin registers default
/// permissions itself, so Java always switched it off here.
///
/// These changes are intentionally NOT written back to `config.yml`.
pub fn apply_post_load_corrections(config: &mut Config) -> Vec<PostLoadLog> {
    let mut logs = Vec::new();

    if config.storage.default_skins.enabled && config.storage.default_skins.list.is_empty() {
        logs.push(PostLoadLog {
            level: LogLevel::Warn,
            message: "[Config] DefaultSkins.List is empty, disabling DefaultSkins.".to_string(),
        });
        config.storage.default_skins.enabled = false;
    }

    if config.commands.disabled_skins.enabled && config.commands.disabled_skins.list.is_empty() {
        logs.push(PostLoadLog {
            level: LogLevel::Warn,
            message: "[Config] DisabledSkins.List is empty, disabling DisabledSkins.".to_string(),
        });
        config.commands.disabled_skins.enabled = false;
    }

    if config.commands.restrict_skin_urls.enabled
        && config.commands.restrict_skin_urls.list.is_empty()
    {
        logs.push(PostLoadLog {
            level: LogLevel::Warn,
            message: "[Config] RestrictSkinUrls.List is empty, disabling RestrictSkinUrls."
                .to_string(),
        });
        config.commands.restrict_skin_urls.enabled = false;
    }

    if config.commands.per_skin_permissions
        && !CONSENT_MESSAGE.eq_ignore_ascii_case(&config.commands.per_skin_permissions_consent)
    {
        logs.push(PostLoadLog {
            level: LogLevel::Warn,
            message: "You must agree to the rules at 'commands.perSkinPermissionsConsent' in the config to use per skin permissions.".to_string(),
        });
    }

    if !config.server.dismount_player_on_skin_update {
        config.server.remount_player_on_skin_update = false;
    }

    logs
}

// ---------------------------------------------------------------------------
// YAML extraction helpers (spec04 §1.3 & §1.4)
// ---------------------------------------------------------------------------

fn mark_defaulted(root: &Yaml, report: &mut ParseReport, path: &'static str) {
    report.needs_rewrite = true;
    report.defaulted_keys.push(path);
    // A key that exists but was rejected is invalid, not missing.
    if get_path(root, path).is_some() {
        report.invalid_keys.push(path);
    }
}

/// Look a key up and remember that it is read (the kept options, for [`classify_keys`]).
fn lookup<'a>(root: &'a Yaml, path: &'static str, report: &mut ParseReport) -> Option<&'a Yaml> {
    report.read_keys.push(path);
    get_path(root, path)
}

fn read_bool(root: &Yaml, path: &'static str, default: bool, report: &mut ParseReport) -> bool {
    match lookup(root, path, report) {
        Some(Yaml::Boolean(b)) => *b,
        _ => {
            mark_defaulted(root, report, path);
            default
        }
    }
}

fn yaml_to_scalar_string(val: &Yaml) -> Option<String> {
    match val {
        Yaml::String(s) => Some(s.clone()),
        Yaml::Integer(i) => Some(i.to_string()),
        Yaml::Real(r) => Some(r.clone()),
        Yaml::Boolean(b) => Some(b.to_string()),
        _ => None,
    }
}

fn read_string(
    root: &Yaml,
    path: &'static str,
    default: String,
    report: &mut ParseReport,
) -> String {
    match lookup(root, path, report).and_then(yaml_to_scalar_string) {
        Some(s) => s,
        None => {
            mark_defaulted(root, report, path);
            default
        }
    }
}

fn yaml_to_i32_trunc(val: &Yaml) -> Option<i32> {
    match val {
        Yaml::Integer(i) => {
            // Java Number.intValue() truncates to i32; clamp to i32 range on 64-bit YAML ints
            // for capped properties, or check range for uncapped.
            Some(i32::try_from(*i).unwrap_or(if *i < 0 { i32::MIN } else { i32::MAX }))
        }
        Yaml::Real(s) => {
            let f: f64 = s.parse().ok()?;
            if !f.is_finite() {
                return None;
            }
            let t = f.trunc();
            if t < f64::from(i32::MIN) {
                Some(i32::MIN)
            } else if t > f64::from(i32::MAX) {
                Some(i32::MAX)
            } else {
                // `t` is finite, truncated and inside the i32 range (checked above).
                #[allow(clippy::cast_possible_truncation)]
                Some(t as i32)
            }
        }
        _ => None,
    }
}

fn read_capped_int(
    root: &Yaml,
    path: &'static str,
    default: i32,
    min: i32,
    max: i32,
    report: &mut ParseReport,
) -> i32 {
    match lookup(root, path, report).and_then(yaml_to_i32_trunc) {
        Some(n) => n.clamp(min, max),
        None => {
            mark_defaulted(root, report, path);
            default
        }
    }
}

fn read_uncapped_int(
    root: &Yaml,
    path: &'static str,
    default: i32,
    report: &mut ParseReport,
) -> i32 {
    match lookup(root, path, report) {
        Some(Yaml::Integer(i)) => match i32::try_from(*i) {
            Ok(n) => n,
            Err(_) => {
                mark_defaulted(root, report, path);
                default
            }
        },
        Some(Yaml::Real(s)) => {
            if let Ok(f) = s.parse::<f64>()
                && f.is_finite()
            {
                let t = f.trunc();
                if t >= f64::from(i32::MIN) && t <= f64::from(i32::MAX) {
                    // `t` is finite, truncated and inside the i32 range (checked just above).
                    #[allow(clippy::cast_possible_truncation)]
                    return t as i32;
                }
            }
            mark_defaulted(root, report, path);
            default
        }
        _ => {
            mark_defaulted(root, report, path);
            default
        }
    }
}

fn read_enum<T, F>(
    root: &Yaml,
    path: &'static str,
    default: T,
    parser: F,
    report: &mut ParseReport,
) -> T
where
    F: Fn(&str) -> Option<T>,
{
    match lookup(root, path, report)
        .and_then(Yaml::as_str)
        .and_then(parser)
    {
        Some(v) => v,
        None => {
            mark_defaulted(root, report, path);
            default
        }
    }
}

fn read_locale(
    root: &Yaml,
    path: &'static str,
    default: LocaleTag,
    report: &mut ParseReport,
) -> LocaleTag {
    match lookup(root, path, report)
        .and_then(yaml_to_scalar_string)
        .and_then(|s| parse_locale(&s))
    {
        Some(loc) => loc,
        None => {
            mark_defaulted(root, report, path);
            default
        }
    }
}

fn read_string_list(
    root: &Yaml,
    path: &'static str,
    default: Vec<String>,
    report: &mut ParseReport,
) -> Vec<String> {
    let Some(Yaml::Array(arr)) = lookup(root, path, report) else {
        mark_defaulted(root, report, path);
        return default;
    };
    let mut out = Vec::with_capacity(arr.len());
    let mut had_error = false;
    for item in arr {
        if let Some(s) = yaml_to_scalar_string(item) {
            out.push(s);
        } else {
            had_error = true;
        }
    }
    if had_error {
        mark_defaulted(root, report, path);
    }
    out
}

fn read_default_skins_list(
    root: &Yaml,
    path: &'static str,
    default: Vec<String>,
    report: &mut ParseReport,
) -> Vec<String> {
    let list = read_string_list(root, path, default, report);
    list.into_iter()
        .map(|s| s.replace(".skin", ""))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn self_refresh_defaults_to_transfer_and_keeps_a_user_value() {
        assert_eq!(Config::default().pumpkin.self_refresh, SelfRefresh::Transfer);
        let rendered = Config::default().render();
        assert!(rendered.contains("selfRefresh: TRANSFER"));
        // An existing file keeps its value (NOTICE) when it is parsed and migrated.
        let notice = rendered.replace("selfRefresh: TRANSFER", "selfRefresh: NOTICE");
        let (c, _) = Config::parse(&notice).expect("parse");
        assert_eq!(c.pumpkin.self_refresh, SelfRefresh::Notice);
        let respawn = rendered.replace("selfRefresh: TRANSFER", "selfRefresh: respawn");
        let (c, _) = Config::parse(&respawn).expect("parse");
        assert_eq!(c.pumpkin.self_refresh, SelfRefresh::Respawn);
        assert!(c.render().contains("selfRefresh: RESPAWN"));
        // A file without the key gets the default and the other user values survive.
        let without: String = rendered
            .lines()
            .filter(|l| !l.trim_start().starts_with("selfRefresh:"))
            .map(|l| format!("{l}\n"))
            .collect::<String>()
            .replace("transferPort: 0", "transferPort: 25600");
        let (c, _) = Config::parse(&without).expect("parse");
        assert_eq!(c.pumpkin.self_refresh, SelfRefresh::Transfer);
        assert_eq!(c.pumpkin.transfer_port, 25600);
    }

    #[test]
    fn default_render_round_trips_cleanly() {
        let def = Config::default();
        let rendered = def.render();
        let (parsed, report) = Config::parse(&rendered).expect("rendered default must parse");
        assert_eq!(parsed, def);
        assert!(
            !report.needs_rewrite,
            "defaulted keys: {:?}",
            report.defaulted_keys
        );
        assert!(report.defaulted_keys.is_empty());
        assert!(!report.migration.migrated);
    }

    #[test]
    fn custom_values_and_exotic_strings_round_trip() {
        let mut cfg = Config::default();
        cfg.messages.locale = LocaleTag::new("de", Some("DE"));
        cfg.messages.console_locale = LocaleTag::new("tr", None);
        cfg.messages.disable_prefix = true;
        cfg.messages.date_format = "yyyy-MM-dd: 'HH:mm' #1\nline2".to_string();
        cfg.api.mineskin_api_key = "true".to_string();
        cfg.pumpkin.transfer_host = "123".to_string();
        cfg.commands.skin_change_cooldown = 0;
        cfg.commands.per_skin_permissions_consent = CONSENT_MESSAGE.to_string();
        cfg.commands.disabled_skins.list = vec![
            "".to_string(),
            "null".to_string(),
            "a: b".to_string(),
            "'quoted'".to_string(),
            "<random>".to_string(),
        ];
        cfg.commands.custom_help.message = Vec::new();
        cfg.server.proxy_mode.detection = ProxyMode::Enabled;
        cfg.api.mojang_batch_window_seconds = -5;
        cfg.pumpkin.self_refresh = SelfRefresh::Transfer;
        cfg.pumpkin.transfer_host = "play.example.com".to_string();
        cfg.pumpkin.transfer_port = 25640;
        cfg.pumpkin.limbo_world = "custom_limbo".to_string();

        let rendered = cfg.render();
        let (parsed, report) = Config::parse(&rendered).expect("rendered custom must parse");
        assert_eq!(parsed, cfg);
        assert!(
            !report.needs_rewrite,
            "defaulted keys: {:?}",
            report.defaulted_keys
        );
    }

    #[test]
    fn empty_yaml_yields_defaults_and_needs_rewrite() {
        let (cfg, report) = Config::parse("").expect("empty yaml is valid");
        assert_eq!(cfg, Config::default());
        assert!(report.needs_rewrite);
        assert_eq!(report.defaulted_keys.len(), 63);
        assert!(report.invalid_keys.is_empty());
        assert!(!report.file_had_keys);
        assert!(!report.backup_before_rewrite(), "an empty file is not worth a backup");
        // a comment-only file is the same
        let (_, r2) = Config::parse("# nothing here\n").expect("comment-only yaml is valid");
        assert!(r2.needs_rewrite && !r2.backup_before_rewrite());
        assert!(load_notices(&r2, true, None).is_empty(), "a new file needs no notice");
    }

    #[test]
    fn transfer_port_defaults_to_the_servers_own_and_keeps_a_user_value() {
        let rendered = Config::default().render();
        assert_eq!(Config::default().pumpkin.transfer_port, 0);
        assert!(rendered.contains("transferPort: 0\n"));
        // A 1.0.x file wrote 25565: an explicit port is an override (NAT, proxy) and is kept.
        let old = rendered.replace("transferPort: 0\n", "transferPort: 25565\n");
        let (c, report) = Config::parse(&old).expect("parse");
        assert_eq!(c.pumpkin.transfer_port, 25565);
        assert!(!report.needs_rewrite);
        // Below the range: the server's own port.
        let neg = rendered.replace("transferPort: 0\n", "transferPort: -4\n");
        assert_eq!(Config::parse(&neg).expect("parse").0.pumpkin.transfer_port, 0);
    }

    #[test]
    fn corrupt_yaml_returns_error() {
        assert!(Config::parse("messages:\n  locale: [unclosed").is_err());
        assert!(Config::parse("- just\n- a\n- list").is_err());
    }

    #[test]
    fn capped_ints_clamp_without_rewrite_and_reject_strings() {
        let mut yaml = Config::default().render();
        yaml = yaml.replace("skinChangeCooldown: 30", "skinChangeCooldown: -10");
        yaml = yaml.replace("skullGetCooldown: 30", "skullGetCooldown: 2.9");
        yaml = yaml.replace("transferPort: 0", "transferPort: 70000");

        let (cfg, report) = Config::parse(&yaml).expect("valid yaml");
        assert_eq!(cfg.commands.skin_change_cooldown, 0);
        assert_eq!(cfg.commands.skull_get_cooldown, 2);
        assert_eq!(cfg.pumpkin.transfer_port, 65535);
        assert!(
            !report.needs_rewrite,
            "clamped ints should NOT trigger rewrite: {:?}",
            report.defaulted_keys
        );

        // Quoted string for capped int -> default + rewrite
        let bad = Config::default()
            .render()
            .replace("skinChangeCooldown: 30", "skinChangeCooldown: '30'");
        let (cfg2, report2) = Config::parse(&bad).expect("valid yaml");
        assert_eq!(cfg2.commands.skin_change_cooldown, 30);
        assert!(report2.needs_rewrite);
        assert!(report2
            .defaulted_keys
            .contains(&"commands.skinChangeCooldown"));
    }

    #[test]
    fn locale_property_rules() {
        // EN_us normalises to en_US
        let y1 = Config::default()
            .render()
            .replace("locale: en", "locale: EN_us");
        let (c1, r1) = Config::parse(&y1).expect("parse");
        assert_eq!(c1.messages.locale, LocaleTag::new("en", Some("US")));
        assert!(!r1.needs_rewrite);

        // en-US has no underscore -> language "en-us", no region, valid
        let y2 = Config::default()
            .render()
            .replace("locale: en", "locale: en-US");
        let (c2, r2) = Config::parse(&y2).expect("parse");
        assert_eq!(c2.messages.locale.language, "en-us");
        assert_eq!(c2.messages.locale.region, None);
        assert!(!r2.needs_rewrite);

        // a_b_c -> invalid -> default + rewrite
        let y3 = Config::default()
            .render()
            .replace("locale: en", "locale: a_b_c");
        let (c3, r3) = Config::parse(&y3).expect("parse");
        assert_eq!(c3.messages.locale, LocaleTag::english());
        assert!(r3.needs_rewrite);
        assert!(r3.defaulted_keys.contains(&"messages.locale"));
    }

    #[test]
    fn default_skins_list_strips_dot_skin() {
        let yaml = r#"
storage:
  defaultSkins:
    list:
      - xknat.skin
      - nested.skin.skin
      - "<random>"
"#;
        let (cfg, _report) = Config::parse(yaml).expect("parse");
        assert_eq!(cfg.storage.default_skins.list, vec!["xknat", "nested", "<random>"]);
    }

    #[test]
    fn enum_parsing_case_insensitive_and_invalid_fallback() {
        let y = Config::default()
            .render()
            .replace("detection: AUTO", "detection: disabled")
            .replace("selfRefresh: TRANSFER", "selfRefresh: notice");
        let (c, r) = Config::parse(&y).expect("parse");
        assert_eq!(c.server.proxy_mode.detection, ProxyMode::Disabled);
        assert_eq!(c.pumpkin.self_refresh, SelfRefresh::Notice);
        assert!(!r.needs_rewrite);

        let bad = Config::default()
            .render()
            .replace("detection: AUTO", "detection: SOMETIMES");
        let (c2, r2) = Config::parse(&bad).expect("parse");
        assert_eq!(c2.server.proxy_mode.detection, ProxyMode::Auto);
        assert!(r2.needs_rewrite);
        assert_eq!(r2.invalid_keys, vec!["server.proxyMode.detection"]);
    }

    #[test]
    fn post_load_corrections_all_five_rules() {
        let mut cfg = Config::default();
        cfg.storage.default_skins.enabled = true;
        cfg.storage.default_skins.list.clear();
        cfg.commands.disabled_skins.enabled = true;
        cfg.commands.disabled_skins.list.clear();
        cfg.commands.restrict_skin_urls.enabled = true;
        cfg.commands.restrict_skin_urls.list.clear();
        cfg.commands.per_skin_permissions = true;
        cfg.commands.per_skin_permissions_consent = "nope".to_string();
        cfg.server.dismount_player_on_skin_update = false;
        cfg.server.remount_player_on_skin_update = true;

        let logs = apply_post_load_corrections(&mut cfg);
        assert!(!cfg.storage.default_skins.enabled);
        assert!(!cfg.commands.disabled_skins.enabled);
        assert!(!cfg.commands.restrict_skin_urls.enabled);
        assert!(cfg.commands.per_skin_permissions); // warn only, not mutated
        assert!(!cfg.server.remount_player_on_skin_update);
        assert_eq!(logs.len(), 4);
        assert!(logs.iter().all(|l| l.level == LogLevel::Warn));

        // The consent is compared case-insensitively; a default config logs nothing.
        let mut cfg2 = Config::default();
        cfg2.commands.per_skin_permissions = true;
        cfg2.commands.per_skin_permissions_consent = "i will follow the rules".to_string();
        assert!(apply_post_load_corrections(&mut cfg2).is_empty());
        assert!(apply_post_load_corrections(&mut Config::default()).is_empty());
    }

    #[test]
    fn migration_v14_layout_moves_kept_keys_and_reports_removed_ones() {
        let yaml = r#"
Debug: true
MySQL:
  Enabled: true
  Host: db.example.com
  Port: 3307
  Password: secret
  SkinTable: LegacySkins
SkinWithoutPerm: false
SkinChangeCooldown: 45
SkinErrorCooldown: 9
DefaultSkins:
  Enabled: true
  ApplyForPremium: true
  Names:
    - notch.skin
    - jeb
DisabledSkins:
  Enabled: true
  Names:
    - blocked1
NotAllowedCommandServers:
  Enabled: false
  List:
    - lobby
CustomGUI:
  Enabled: false
  ShowOnlyCustomGUI: true
  Names:
    - hero
PerSkinPermissions: true
SkinExpiresAfter: 99
NoSkinIfLoginCanceled: false
AlwaysApplyPremium: true
RestrictSkinUrls:
  Enabled: true
  List:
    - https://example.com
MineskinAPIKey: ms_key_123
ResourcePackFix: false
DismountPlayerOnSkinUpdate: false
RemountPlayerOnSkinUpdate: false
DismountPassengersOnSkinUpdate: true
DisableOnJoinSkins: true
DisallowAutoUpdateSkin: true
EnablePaperJoinListener: false
"#;

        let (cfg, report) = Config::parse(yaml).expect("v14 migration must parse");
        assert!(report.migration.migrated);
        assert!(report.needs_rewrite);
        assert!(report.backup_before_rewrite());
        assert_eq!(report.requested_storage, Some("MYSQL"));
        assert_eq!(
            report.removed_keys,
            vec!["MySQL.*", "SkinWithoutPerm", "NotAllowedCommandServers.*", "ResourcePackFix", "EnablePaperJoinListener"]
        );
        assert!(report.unknown_keys.is_empty(), "{:?}", report.unknown_keys);

        assert!(cfg.dev.debug);
        assert_eq!(cfg.commands.skin_change_cooldown, 45);
        assert_eq!(cfg.commands.skin_error_cooldown, 9);
        assert!(cfg.storage.default_skins.enabled);
        assert!(cfg.storage.default_skins.apply_for_premium);
        assert_eq!(cfg.storage.default_skins.list, vec!["notch", "jeb"]);
        assert!(cfg.commands.disabled_skins.enabled);
        assert_eq!(cfg.commands.disabled_skins.list, vec!["blocked1"]);
        assert!(!cfg.gui.custom.enabled);
        assert!(cfg.gui.custom.only_show_list);
        assert_eq!(cfg.gui.custom.list, vec!["hero"]);
        assert!(cfg.commands.per_skin_permissions);
        assert_eq!(cfg.storage.skin_expires_after, 99);
        assert!(!cfg.login.no_skin_if_login_canceled);
        assert!(cfg.login.always_apply_premium);
        assert!(cfg.commands.restrict_skin_urls.enabled);
        assert_eq!(cfg.commands.restrict_skin_urls.list, vec!["https://example.com"]);
        assert_eq!(cfg.api.mineskin_api_key, "ms_key_123");
        assert!(!cfg.server.dismount_player_on_skin_update);
        assert!(!cfg.server.remount_player_on_skin_update);
        assert!(cfg.server.dismount_passengers_on_skin_update);
        assert!(cfg.advanced.disable_on_join_skins);
        assert!(cfg.storage.disallow_auto_update_skin);
        assert_rewrite_is_final(&cfg);
    }

    #[test]
    fn requested_storage_follows_the_java_precedence() {
        let cases: [(&str, Option<&str>); 9] = [
            ("database:\n  type: FILE", None),
            ("database:\n  type: mysql", Some("MYSQL")),
            ("database:\n  type: PostgreSQL", Some("POSTGRESQL")),
            ("database:\n  type: SQLITE", None),
            ("storage:\n  type: MYSQL", None), // not a SkinsRestorer key: an unknown key, see below
            // database.enabled overrides database.type and wins over MySQL.Enabled
            ("database:\n  type: MYSQL\n  enabled: false\nMySQL:\n  Enabled: true", None),
            ("database:\n  type: FILE\n  enabled: true", Some("MYSQL")),
            ("MySQL:\n  Enabled: true", Some("MYSQL")),
            ("MySQL:\n  Enabled: false\ndatabase:\n  type: POSTGRESQL", None),
        ];
        for (yaml, want) in cases {
            let (cfg, report) = Config::parse(yaml).expect(yaml);
            assert_eq!(report.requested_storage, want, "{yaml}");
            assert_eq!(cfg, Config::default(), "{yaml}");
        }
        let (_, r) = Config::parse("storage:\n  type: MYSQL").expect("parse");
        assert_eq!(r.unknown_keys, vec!["storage.type"]);
    }

    #[test]
    fn migration_new_gui_layout_and_existing_new_key_wins() {
        let yaml = r#"
customGUI:
  enabled: false
  showOnlyCustomGUI: true
  list:
    - alpha
    - beta
"#;
        let (cfg, report) = Config::parse(yaml).expect("parse");
        assert!(report.migration.migrated);
        assert!(!cfg.gui.custom.enabled);
        assert!(cfg.gui.custom.only_show_list);
        assert_eq!(cfg.gui.custom.list, vec!["alpha", "beta"]);

        // Existing new key wins over deprecated old key
        let yaml2 = r#"
Debug: true
dev:
  debug: false
"#;
        let (cfg2, report2) = Config::parse(yaml2).expect("parse");
        assert!(report2.migration.migrated);
        assert!(!cfg2.dev.debug);
        assert!(report2
            .migration
            .logs
            .iter()
            .any(|l| l.contains("Detected deprecated property Debug")));
    }

    #[test]
    fn migration_every_moved_key_individually() {
        type Check = Box<dyn Fn(&Config) -> bool>;
        let cases: Vec<(&str, &str, Check)> = vec![
            ("Debug", "Debug: true", Box::new(|c| c.dev.debug)),
            ("SkinChangeCooldown", "SkinChangeCooldown: 77", Box::new(|c| c.commands.skin_change_cooldown == 77)),
            ("SkinErrorCooldown", "SkinErrorCooldown: 12", Box::new(|c| c.commands.skin_error_cooldown == 12)),
            ("DefaultSkins.Enabled", "DefaultSkins:\n  Enabled: true", Box::new(|c| c.storage.default_skins.enabled)),
            ("DefaultSkins.ApplyForPremium", "DefaultSkins:\n  ApplyForPremium: true", Box::new(|c| c.storage.default_skins.apply_for_premium)),
            ("DefaultSkins.Names", "DefaultSkins:\n  Names:\n    - a.skin", Box::new(|c| c.storage.default_skins.list == vec!["a"])),
            ("DisabledSkins.Enabled", "DisabledSkins:\n  Enabled: true", Box::new(|c| c.commands.disabled_skins.enabled)),
            ("DisabledSkins.Names", "DisabledSkins:\n  Names:\n    - bad", Box::new(|c| c.commands.disabled_skins.list == vec!["bad"])),
            ("CustomGUI.Enabled", "CustomGUI:\n  Enabled: false", Box::new(|c| !c.gui.custom.enabled)),
            ("CustomGUI.ShowOnlyCustomGUI", "CustomGUI:\n  ShowOnlyCustomGUI: true", Box::new(|c| c.gui.custom.only_show_list)),
            ("CustomGUI.Names", "CustomGUI:\n  Names:\n    - s1", Box::new(|c| c.gui.custom.list == vec!["s1"])),
            ("PerSkinPermissions", "PerSkinPermissions: true", Box::new(|c| c.commands.per_skin_permissions)),
            ("SkinExpiresAfter", "SkinExpiresAfter: 42", Box::new(|c| c.storage.skin_expires_after == 42)),
            ("NoSkinIfLoginCanceled", "NoSkinIfLoginCanceled: false", Box::new(|c| !c.login.no_skin_if_login_canceled)),
            ("AlwaysApplyPremium", "AlwaysApplyPremium: true", Box::new(|c| c.login.always_apply_premium)),
            ("RestrictSkinUrls.Enabled", "RestrictSkinUrls:\n  Enabled: true", Box::new(|c| c.commands.restrict_skin_urls.enabled)),
            ("RestrictSkinUrls.List", "RestrictSkinUrls:\n  List:\n    - https://x.example", Box::new(|c| c.commands.restrict_skin_urls.list == vec!["https://x.example"])),
            ("MineskinAPIKey", "MineskinAPIKey: k999", Box::new(|c| c.api.mineskin_api_key == "k999")),
            ("DismountPlayerOnSkinUpdate", "DismountPlayerOnSkinUpdate: false", Box::new(|c| !c.server.dismount_player_on_skin_update)),
            ("RemountPlayerOnSkinUpdate", "RemountPlayerOnSkinUpdate: false", Box::new(|c| !c.server.remount_player_on_skin_update)),
            ("DismountPassengersOnSkinUpdate", "DismountPassengersOnSkinUpdate: true", Box::new(|c| c.server.dismount_passengers_on_skin_update)),
            ("DisableOnJoinSkins", "DisableOnJoinSkins: true", Box::new(|c| c.advanced.disable_on_join_skins)),
            ("DisallowAutoUpdateSkin", "DisallowAutoUpdateSkin: true", Box::new(|c| c.storage.disallow_auto_update_skin)),
            ("customGUI.enabled", "customGUI:\n  enabled: false", Box::new(|c| !c.gui.custom.enabled)),
            ("customGUI.showOnlyCustomGUI", "customGUI:\n  showOnlyCustomGUI: true", Box::new(|c| c.gui.custom.only_show_list)),
            ("customGUI.list", "customGUI:\n  list:\n    - g1", Box::new(|c| c.gui.custom.list == vec!["g1"])),
        ];

        assert_eq!(cases.len(), 26);
        for (name, yaml, check) in cases {
            let (cfg, report) = Config::parse(yaml).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(report.migration.migrated, "key {name} should trigger migration");
            assert!(report.needs_rewrite, "key {name} should trigger rewrite");
            assert!(check(&cfg), "key {name} did not land in expected target field");
        }
    }

    // ---------------------------------------------------------------------------------------
    // Compatibility matrix (docs/port/config-audit.md, "Loading old files")
    // ---------------------------------------------------------------------------------------

    const SKINSRESTORER: &str = include_str!("fixtures/skinsrestorer.yml");
    const PUMPKINSKINS_100: &str = include_str!("fixtures/pumpkinskins-1.0.0.yml");
    const PUMPKINSKINS_101: &str = include_str!("fixtures/pumpkinskins-1.0.1.yml");

    /// Every removed setting a SkinsRestorer 15 / PumpkinSkins 1.0.x file holds.
    const ALL_REMOVED: [&str; 7] = [
        "database.*",
        "commands.forceDefaultPermissions",
        "proxy.*",
        "server.resourcePackFix",
        "server.proxyMode.api",
        "advanced.enablePaperJoinListener",
        "advanced.teleportRefresh",
    ];

    /// The file written for `cfg` keeps every value and is never rewritten again.
    fn assert_rewrite_is_final(cfg: &Config) {
        let rendered = cfg.render();
        let (again, report) = Config::parse(&rendered).expect("a rendered file parses");
        assert_eq!(&again, cfg, "the rewrite must keep every value");
        assert!(!report.needs_rewrite, "{report:?}");
        assert!(report.removed_keys.is_empty() && report.unknown_keys.is_empty());
        assert!(load_notices(&report, false, None).is_empty());
    }

    fn levels(logs: &[PostLoadLog]) -> Vec<LogLevel> {
        logs.iter().map(|l| l.level).collect()
    }

    #[test]
    fn rendered_file_holds_exactly_the_kept_keys() {
        let rendered = Config::default().render();
        let (_, report) = Config::parse(&rendered).expect("parse");
        assert_eq!(report.kept_keys().len(), 63);
        assert!(report.removed_keys.is_empty());
        assert!(report.unknown_keys.is_empty(), "{:?}", report.unknown_keys);
        // no kept key is also listed as removed
        for key in report.kept_keys() {
            assert!(
                !REMOVED_KEYS.iter().any(|(r, _)| key == r || key.starts_with(&format!("{r}."))),
                "{key}"
            );
        }
        // every kept key is really in the file (classification sees no unknown leaf, and the
        // empty parse reports all of them missing)
        let (_, empty) = Config::parse("").expect("parse");
        assert_eq!(empty.defaulted_keys, report.kept_keys());
    }

    #[test]
    fn rendered_file_has_no_java_only_text() {
        let rendered = Config::default().render();
        for banned in [
            "SkinsRestorer config", "database", "MySQL", "POSTGRESQL", "Spigot", "Paper", "Bukkit API",
            "BungeeCord plugin", "bStats", "AuthMe", "SkinSystem", "Arclight", "hybrid", "dump",
            "skinsrestorer.net", "plugins/SkinsRestorer", "javadoc", "docs.oracle.com",
            "notAllowedCommandServers", "forceDefaultPermissions", "resourcePackFix", "teleportRefresh",
            "enablePaperJoinListener", "skinsrestorer.",
        ] {
            assert!(!rendered.contains(banned), "rendered config.yml still mentions {banned:?}");
        }
        assert!(rendered.contains("PumpkinSkins"));
        assert!(rendered.lines().count() < 260, "{} lines", rendered.lines().count());
    }

    #[test]
    fn skinsrestorer_file_with_mysql_loads_with_one_line_per_problem() {
        let (cfg, report) = Config::parse(SKINSRESTORER).expect("a SkinsRestorer file loads");
        assert_eq!(report.removed_keys, ALL_REMOVED);
        assert!(report.unknown_keys.is_empty(), "{:?}", report.unknown_keys);
        assert!(report.invalid_keys.is_empty(), "{:?}", report.invalid_keys);
        assert_eq!(report.requested_storage, Some("MYSQL"));
        // the pumpkin section is missing: defaults, and a rewrite with a backup
        assert_eq!(
            report.defaulted_keys,
            vec!["pumpkin.selfRefresh", "pumpkin.transferHost", "pumpkin.transferPort", "pumpkin.limboWorld"]
        );
        assert!(report.needs_rewrite && report.backup_before_rewrite());

        // the admin's values survive
        assert_eq!(cfg.messages.locale, LocaleTag::new("fr", None));
        assert_eq!(cfg.commands.skin_change_cooldown, 60);
        assert_eq!(cfg.pumpkin, PumpkinConfig::default());

        let logs = load_notices(&report, true, Some("config.yml.backup-1"));
        assert_eq!(levels(&logs), vec![LogLevel::Error, LogLevel::Warn, LogLevel::Info]);
        assert!(logs[0].message.contains("database.type MYSQL is not supported"));
        assert!(logs[1].message.contains("database.*, commands.forceDefaultPermissions, proxy.*"));
        assert!(logs[1].message.contains("were removed from the file"));
        assert!(logs[1].message.contains("config.yml.backup-1"));
        assert!(!logs.iter().any(|l| l.message.contains("S3cret")), "secrets never reach the log");
        assert_rewrite_is_final(&cfg);
    }

    #[test]
    fn pumpkinskins_1_0_0_file_keeps_its_values() {
        let (cfg, report) = Config::parse(PUMPKINSKINS_100).expect("parse");
        assert_eq!(report.removed_keys, ALL_REMOVED);
        assert!(report.defaulted_keys.is_empty() && report.unknown_keys.is_empty());
        assert_eq!(report.requested_storage, None);
        assert!(report.needs_rewrite && report.backup_before_rewrite());
        assert_eq!(cfg.pumpkin.self_refresh, SelfRefresh::Notice, "1.0.0 wrote NOTICE; it is kept");
        assert_eq!(cfg.pumpkin.transfer_port, 25565, "1.0.0 wrote 25565; an explicit port is kept");
        let mut expected = Config::default();
        expected.pumpkin.self_refresh = SelfRefresh::Notice;
        expected.pumpkin.transfer_port = 25565;
        assert_eq!(cfg, expected);
        let logs = load_notices(&report, true, Some("config.yml.backup-1"));
        assert_eq!(levels(&logs), vec![LogLevel::Warn], "{logs:?}");
        assert_rewrite_is_final(&cfg);
    }

    #[test]
    fn pumpkinskins_1_0_1_file_keeps_every_admin_value() {
        let (cfg, report) = Config::parse(PUMPKINSKINS_101).expect("parse");
        assert_eq!(report.removed_keys, ALL_REMOVED);
        assert!(report.defaulted_keys.is_empty(), "{:?}", report.defaulted_keys);
        assert!(report.unknown_keys.is_empty());
        assert_eq!(report.requested_storage, None);

        let mut e = Config::default();
        e.messages.locale = LocaleTag::new("de", None);
        e.messages.console_locale = LocaleTag::new("tr", None);
        e.messages.date_format = "yyyy-MM-dd HH:mm".to_string();
        e.commands.skin_change_cooldown = 12;
        e.commands.disabled_skins = DisabledSkinsConfig { enabled: true, list: vec!["herobrine".to_string()] };
        e.commands.per_skin_permissions_consent = CONSENT_MESSAGE.to_string();
        e.commands.per_skin_permissions = true;
        e.commands.max_history_length = 10;
        e.gui.players.enabled = true;
        e.storage.skin_expires_after = 99;
        e.server.sound.value = "minecraft:block.note_block.pling, 0.5".to_string();
        e.server.proxy_mode.detection = ProxyMode::Enabled;
        e.login.always_apply_premium = true;
        e.api.mineskin_api_key = "ms-0123456789abcdef".to_string();
        e.api.ely_by_enabled = true;
        e.advanced.no_connections = true;
        e.dev.debug = true;
        e.pumpkin = PumpkinConfig {
            self_refresh: SelfRefresh::Notice,
            transfer_host: "play.example.com".to_string(),
            transfer_port: 25570,
            limbo_world: "my_limbo".to_string(),
        };
        assert_eq!(cfg, e);
        assert_rewrite_is_final(&cfg);
    }

    #[test]
    fn unknown_keys_are_reported_but_never_cause_a_rewrite() {
        let yaml = Config::default()
            .render()
            .replace("commands:\n", "commands:\n    skinChangeCooldwn: 5\n")
            .replace("pumpkin:\n", "otherPlugin:\n    a: 1\n    b: [x]\npumpkin:\n");
        let (cfg, report) = Config::parse(&yaml).expect("parse");
        assert_eq!(cfg, Config::default());
        assert_eq!(report.unknown_keys, vec!["commands.skinChangeCooldwn", "otherPlugin.a", "otherPlugin.b"]);
        assert!(!report.needs_rewrite, "unknown keys alone must not rewrite the file on every start");
        let logs = load_notices(&report, false, None);
        assert_eq!(levels(&logs), vec![LogLevel::Warn]);
        assert!(logs[0].message.contains("delete or correct them"));

        // when the file is rewritten anyway (a missing key), they go to the backup
        let yaml2 = yaml.replace("    debug: false\n", "");
        let (cfg2, report2) = Config::parse(&yaml2).expect("parse");
        assert!(report2.needs_rewrite && report2.backup_before_rewrite());
        let logs2 = load_notices(&report2, true, Some("config.yml.backup-7"));
        assert_eq!(levels(&logs2), vec![LogLevel::Warn, LogLevel::Info]);
        assert!(logs2[0].message.contains("removed from the file. The previous file is saved as config.yml.backup-7"));
        assert!(logs2[1].message.contains("dev.debug"));
        assert_rewrite_is_final(&cfg2);
    }

    #[test]
    fn wrong_types_fall_back_and_are_backed_up() {
        let yaml = Config::default()
            .render()
            .replace("skinChangeCooldown: 30", "skinChangeCooldown: soon")
            .replace("    noConnections: false", "    noConnections: 'no'")
            .replace("        - steve\n", "        - steve\n        - {a: 1}\n");
        let (cfg, report) = Config::parse(&yaml).expect("parse");
        assert_eq!(cfg.commands.skin_change_cooldown, 30);
        assert!(!cfg.advanced.no_connections);
        assert_eq!(cfg.commands.disabled_skins.list, vec!["steve", "owner"], "valid items are kept");
        assert_eq!(
            report.invalid_keys,
            vec!["commands.skinChangeCooldown", "commands.disabledSkins.list", "advanced.noConnections"]
        );
        assert_eq!(report.defaulted_keys, report.invalid_keys, "nothing is missing");
        assert!(report.needs_rewrite && report.backup_before_rewrite());
        let logs = load_notices(&report, true, Some("b"));
        assert_eq!(levels(&logs), vec![LogLevel::Warn]);
        assert!(logs[0].message.contains("saved as b"));

        // a section that is a scalar: its keys are missing and the scalar is an unknown leaf
        let (c2, r2) = Config::parse("messages: 5\n").expect("parse");
        assert_eq!(c2.messages, MessagesConfig::default());
        assert_eq!(r2.unknown_keys, vec!["messages"]);
        assert!(r2.backup_before_rewrite());

        // a removed section that is empty or a scalar is still recognised
        let (_, r3) = Config::parse("proxy: {}\ndatabase: off\n").expect("parse");
        assert_eq!(r3.removed_keys, vec!["proxy.*", "database.*"]);
        assert!(r3.unknown_keys.is_empty());

        // not a mapping at all: an error, so the caller quarantines the file (rule R6)
        assert!(Config::parse("just a string").is_err());
    }

    #[test]
    fn a_file_with_a_few_keys_is_completed_and_backed_up() {
        let yaml = "# my notes\ncommands:\n  skinChangeCooldown: 5\npumpkin:\n  selfRefresh: NOTICE\n";
        let (cfg, report) = Config::parse(yaml).expect("parse");
        assert_eq!(cfg.commands.skin_change_cooldown, 5);
        assert_eq!(cfg.pumpkin.self_refresh, SelfRefresh::Notice);
        assert_eq!(report.defaulted_keys.len(), 61);
        assert!(report.invalid_keys.is_empty());
        assert!(report.needs_rewrite && report.backup_before_rewrite(), "the admin's comments go to the backup");
        let logs = load_notices(&report, true, Some("b"));
        assert_eq!(levels(&logs), vec![LogLevel::Info]);
        assert!(logs[0].message.ends_with("and 49 more"), "{}", logs[0].message);
        assert_rewrite_is_final(&cfg);
    }

    #[test]
    fn notices_when_the_backup_failed_and_the_file_stays() {
        let (_, report) = Config::parse(PUMPKINSKINS_100).expect("parse");
        let logs = load_notices(&report, false, None);
        assert_eq!(levels(&logs), vec![LogLevel::Warn]);
        assert!(logs[0].message.contains("are ignored"));
        assert!(!logs[0].message.contains("saved as"));
    }
}
