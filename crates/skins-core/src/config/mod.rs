//! Configuration model, YAML parser, migrations, post-load corrections, and commented
//! `config.yml` renderer (spec04 §1–§12 and Plan D1–D7).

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

/// Storage backend selection (`DatabaseConfig.DatabaseType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DatabaseType {
    File,
    Mysql,
    Postgresql,
}

impl DatabaseType {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::File => "FILE",
            Self::Mysql => "MYSQL",
            Self::Postgresql => "POSTGRESQL",
        }
    }

    #[must_use]
    pub fn parse_str(s: &str) -> Option<Self> {
        if s.eq_ignore_ascii_case("FILE") {
            Some(Self::File)
        } else if s.eq_ignore_ascii_case("MYSQL") {
            Some(Self::Mysql)
        } else if s.eq_ignore_ascii_case("POSTGRESQL") {
            Some(Self::Postgresql)
        } else {
            None
        }
    }
}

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
}

impl SelfRefresh {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Transfer => "TRANSFER",
            Self::Notice => "NOTICE",
        }
    }

    #[must_use]
    pub fn parse_str(s: &str) -> Option<Self> {
        if s.eq_ignore_ascii_case("TRANSFER") {
            Some(Self::Transfer)
        } else if s.eq_ignore_ascii_case("NOTICE") {
            Some(Self::Notice)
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
pub struct DatabaseConfig {
    pub db_type: DatabaseType,
    pub host: String,
    pub port: i32,
    pub database: String,
    pub username: String,
    pub password: String,
    pub max_pool_size: i32,
    pub table_prefix: String,
    pub connection_options: String,
}

impl Default for DatabaseConfig {
    fn default() -> Self {
        Self {
            db_type: DatabaseType::File,
            host: "localhost".to_string(),
            port: 3306,
            database: "db".to_string(),
            username: "root".to_string(),
            password: "pass".to_string(),
            max_pool_size: 10,
            table_prefix: "sr_".to_string(),
            connection_options: "sslMode=trust&serverTimezone=UTC".to_string(),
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
    pub force_default_permissions: bool,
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
            force_default_permissions: true,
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
pub struct NotAllowedCommandServersConfig {
    pub enabled: bool,
    pub if_no_server_block_command: bool,
    pub allow_list: bool,
    pub list: Vec<String>,
}

impl Default for NotAllowedCommandServersConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            if_no_server_block_command: true,
            allow_list: false,
            list: vec!["auth".to_string()],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProxyConfig {
    pub not_allowed_command_servers: NotAllowedCommandServersConfig,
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
    pub api: bool,
}

impl Default for ProxyModeConfig {
    fn default() -> Self {
        Self {
            detection: ProxyMode::Auto,
            api: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerConfig {
    pub resource_pack_fix: bool,
    pub dismount_player_on_skin_update: bool,
    pub remount_player_on_skin_update: bool,
    pub dismount_passengers_on_skin_update: bool,
    pub sound: SoundConfig,
    pub proxy_mode: ProxyModeConfig,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            resource_pack_fix: true,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdvancedConfig {
    pub disable_on_join_skins: bool,
    pub enable_paper_join_listener: bool,
    pub teleport_refresh: bool,
    pub no_connections: bool,
    pub player_head_chat_objects: bool,
}

impl Default for AdvancedConfig {
    fn default() -> Self {
        Self {
            disable_on_join_skins: false,
            enable_paper_join_listener: true,
            teleport_refresh: false,
            no_connections: false,
            player_head_chat_objects: false,
        }
    }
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
            transfer_port: 25565,
            limbo_world: "pumpkinskins_limbo".to_string(),
        }
    }
}

/// Complete typed PumpkinSkins configuration (all 77 SkinsRestorer keys + 4 `pumpkin.*` keys).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Config {
    pub messages: MessagesConfig,
    pub database: DatabaseConfig,
    pub commands: CommandsConfig,
    pub gui: GuiConfig,
    pub storage: StorageConfig,
    pub proxy: ProxyConfig,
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

/// Report returned alongside a parsed [`Config`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParseReport {
    /// True when any declared key was missing or had an invalid type/value, or a migration ran.
    pub needs_rewrite: bool,
    /// Paths of keys that were missing or invalid and fell back to defaults.
    pub defaulted_keys: Vec<&'static str>,
    /// Details of any v14 / database / GUI migrations that ran.
    pub migration: MigrationReport,
}

/// Log severity emitted by [`apply_post_load_corrections`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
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
    /// - Migrations (v14 layout, `database.enabled`/`MySQL.Enabled`, `customGUI.*`) run on the
    ///   parsed YAML tree before reading properties.
    /// - Missing keys or invalid types fall back to defaults and set `needs_rewrite = true`.
    /// - Capped integers clamp silently and count as valid (do NOT set `needs_rewrite`).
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

        let migration = migrate_yaml(&mut root);
        let mut report = ParseReport {
            needs_rewrite: migration.migrated,
            defaulted_keys: Vec::new(),
            migration,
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
            database: DatabaseConfig {
                db_type: read_enum(
                    &root,
                    "database.type",
                    d.database.db_type,
                    DatabaseType::parse_str,
                    &mut report,
                ),
                host: read_string(&root, "database.host", d.database.host, &mut report),
                port: read_capped_int(
                    &root,
                    "database.port",
                    d.database.port,
                    1,
                    65535,
                    &mut report,
                ),
                database: read_string(&root, "database.database", d.database.database, &mut report),
                username: read_string(&root, "database.username", d.database.username, &mut report),
                password: read_string(&root, "database.password", d.database.password, &mut report),
                max_pool_size: read_capped_int(
                    &root,
                    "database.maxPoolSize",
                    d.database.max_pool_size,
                    1,
                    1000,
                    &mut report,
                ),
                table_prefix: read_string(
                    &root,
                    "database.tablePrefix",
                    d.database.table_prefix,
                    &mut report,
                ),
                connection_options: read_string(
                    &root,
                    "database.connectionOptions",
                    d.database.connection_options,
                    &mut report,
                ),
            },
            commands: CommandsConfig {
                force_default_permissions: read_bool(
                    &root,
                    "commands.forceDefaultPermissions",
                    d.commands.force_default_permissions,
                    &mut report,
                ),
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
            proxy: ProxyConfig {
                not_allowed_command_servers: NotAllowedCommandServersConfig {
                    enabled: read_bool(
                        &root,
                        "proxy.notAllowedCommandServers.enabled",
                        d.proxy.not_allowed_command_servers.enabled,
                        &mut report,
                    ),
                    if_no_server_block_command: read_bool(
                        &root,
                        "proxy.notAllowedCommandServers.ifNoServerBlockCommand",
                        d.proxy
                            .not_allowed_command_servers
                            .if_no_server_block_command,
                        &mut report,
                    ),
                    allow_list: read_bool(
                        &root,
                        "proxy.notAllowedCommandServers.allowList",
                        d.proxy.not_allowed_command_servers.allow_list,
                        &mut report,
                    ),
                    list: read_string_list(
                        &root,
                        "proxy.notAllowedCommandServers.list",
                        d.proxy.not_allowed_command_servers.list,
                        &mut report,
                    ),
                },
            },
            server: ServerConfig {
                resource_pack_fix: read_bool(
                    &root,
                    "server.resourcePackFix",
                    d.server.resource_pack_fix,
                    &mut report,
                ),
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
                    api: read_bool(
                        &root,
                        "server.proxyMode.api",
                        d.server.proxy_mode.api,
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
                enable_paper_join_listener: read_bool(
                    &root,
                    "advanced.enablePaperJoinListener",
                    d.advanced.enable_paper_join_listener,
                    &mut report,
                ),
                teleport_refresh: read_bool(
                    &root,
                    "advanced.teleportRefresh",
                    d.advanced.teleport_refresh,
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
                    1,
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

        Ok((cfg, report))
    }
}

/// Apply SkinsRestorer's 6 post-load in-memory corrections (`SRPlugin.revertSettings`, spec04 §9.1).
///
/// These changes are intentionally NOT written back to `config.yml`.
pub fn apply_post_load_corrections(
    config: &mut Config,
    supports_default_permissions: bool,
) -> Vec<PostLoadLog> {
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

    if config.commands.force_default_permissions {
        if supports_default_permissions {
            logs.push(PostLoadLog {
                level: LogLevel::Debug,
                message: "This platform supports default permissions, disabling ForceDefaultPermissions.".to_string(),
            });
            config.commands.force_default_permissions = false;
        } else {
            logs.push(PostLoadLog {
                level: LogLevel::Info,
                message: "ForceDefaultPermissions is enabled, all players will have default permissions.".to_string(),
            });
        }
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

fn mark_defaulted(report: &mut ParseReport, path: &'static str) {
    report.needs_rewrite = true;
    report.defaulted_keys.push(path);
}

fn read_bool(root: &Yaml, path: &'static str, default: bool, report: &mut ParseReport) -> bool {
    match get_path(root, path) {
        Some(Yaml::Boolean(b)) => *b,
        _ => {
            mark_defaulted(report, path);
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
    match get_path(root, path).and_then(yaml_to_scalar_string) {
        Some(s) => s,
        None => {
            mark_defaulted(report, path);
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
    match get_path(root, path).and_then(yaml_to_i32_trunc) {
        Some(n) => n.clamp(min, max),
        None => {
            mark_defaulted(report, path);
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
    match get_path(root, path) {
        Some(Yaml::Integer(i)) => match i32::try_from(*i) {
            Ok(n) => n,
            Err(_) => {
                mark_defaulted(report, path);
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
            mark_defaulted(report, path);
            default
        }
        _ => {
            mark_defaulted(report, path);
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
    match get_path(root, path)
        .and_then(Yaml::as_str)
        .and_then(parser)
    {
        Some(v) => v,
        None => {
            mark_defaulted(report, path);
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
    match get_path(root, path)
        .and_then(yaml_to_scalar_string)
        .and_then(|s| parse_locale(&s))
    {
        Some(loc) => loc,
        None => {
            mark_defaulted(report, path);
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
    let Some(Yaml::Array(arr)) = get_path(root, path) else {
        mark_defaulted(report, path);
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
        mark_defaulted(report, path);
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
        // A file without the key gets the default and the other user values survive.
        let without: String = rendered
            .lines()
            .filter(|l| !l.trim_start().starts_with("selfRefresh:"))
            .map(|l| format!("{l}\n"))
            .collect::<String>()
            .replace("transferPort: 25565", "transferPort: 25600");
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
        cfg.database.db_type = DatabaseType::Postgresql;
        cfg.database.port = 5432;
        cfg.database.password = "true".to_string();
        cfg.database.table_prefix = "123".to_string();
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
        assert_eq!(report.defaulted_keys.len(), 81);
    }

    #[test]
    fn corrupt_yaml_returns_error() {
        assert!(Config::parse("messages:\n  locale: [unclosed").is_err());
        assert!(Config::parse("- just\n- a\n- list").is_err());
    }

    #[test]
    fn capped_ints_clamp_without_rewrite_and_reject_strings() {
        let mut yaml = Config::default().render();
        yaml = yaml.replace("port: 3306", "port: 99999");
        yaml = yaml.replace("maxPoolSize: 10", "maxPoolSize: 0");
        yaml = yaml.replace("skinChangeCooldown: 30", "skinChangeCooldown: -10");
        yaml = yaml.replace("skullGetCooldown: 30", "skullGetCooldown: 2.9");
        yaml = yaml.replace("transferPort: 25565", "transferPort: 70000");

        let (cfg, report) = Config::parse(&yaml).expect("valid yaml");
        assert_eq!(cfg.database.port, 65535);
        assert_eq!(cfg.database.max_pool_size, 1);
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
            .replace("type: FILE", "type: mysql")
            .replace("detection: AUTO", "detection: disabled")
            .replace("selfRefresh: TRANSFER", "selfRefresh: notice");
        let (c, r) = Config::parse(&y).expect("parse");
        assert_eq!(c.database.db_type, DatabaseType::Mysql);
        assert_eq!(c.server.proxy_mode.detection, ProxyMode::Disabled);
        assert_eq!(c.pumpkin.self_refresh, SelfRefresh::Notice);
        assert!(!r.needs_rewrite);

        let bad = Config::default()
            .render()
            .replace("type: FILE", "type: SQLITE");
        let (c2, r2) = Config::parse(&bad).expect("parse");
        assert_eq!(c2.database.db_type, DatabaseType::File);
        assert!(r2.needs_rewrite);
        assert!(r2.defaulted_keys.contains(&"database.type"));
    }

    #[test]
    fn post_load_corrections_all_six_rules() {
        let mut cfg = Config::default();
        cfg.storage.default_skins.enabled = true;
        cfg.storage.default_skins.list.clear();
        cfg.commands.disabled_skins.enabled = true;
        cfg.commands.disabled_skins.list.clear();
        cfg.commands.restrict_skin_urls.enabled = true;
        cfg.commands.restrict_skin_urls.list.clear();
        cfg.commands.force_default_permissions = true;
        cfg.commands.per_skin_permissions = true;
        cfg.commands.per_skin_permissions_consent = "nope".to_string();
        cfg.server.dismount_player_on_skin_update = false;
        cfg.server.remount_player_on_skin_update = true;

        let logs = apply_post_load_corrections(&mut cfg, true);
        assert!(!cfg.storage.default_skins.enabled);
        assert!(!cfg.commands.disabled_skins.enabled);
        assert!(!cfg.commands.restrict_skin_urls.enabled);
        assert!(!cfg.commands.force_default_permissions);
        assert!(cfg.commands.per_skin_permissions); // warn only, not mutated
        assert!(!cfg.server.remount_player_on_skin_update);
        assert_eq!(logs.len(), 5);
        assert_eq!(logs[3].level, LogLevel::Debug);
        assert_eq!(logs[4].level, LogLevel::Warn);

        // When platform does NOT support default permissions, stays true and logs Info
        let mut cfg2 = Config::default();
        cfg2.commands.force_default_permissions = true;
        cfg2.commands.per_skin_permissions = true;
        cfg2.commands.per_skin_permissions_consent = "i will follow the rules".to_string();
        let logs2 = apply_post_load_corrections(&mut cfg2, false);
        assert!(cfg2.commands.force_default_permissions);
        assert_eq!(logs2.len(), 1);
        assert_eq!(logs2[0].level, LogLevel::Info);
    }

    #[test]
    fn migration_v14_all_39_keys_and_legacy_tables() {
        let yaml = r#"
Debug: true
MySQL:
  Enabled: true
  Host: db.example.com
  Port: 3307
  Database: skins_db
  Username: skins_user
  Password: secret
  ConnectionOptions: "sslMode=disable"
  SkinTable: LegacySkins
  PlayerTable: LegacyPlayers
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
  AllowList: true
  IfNoServerBlockCommand: false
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

        assert!(cfg.dev.debug);
        assert_eq!(cfg.database.db_type, DatabaseType::Mysql);
        assert_eq!(cfg.database.host, "db.example.com");
        assert_eq!(cfg.database.port, 3307);
        assert_eq!(cfg.database.database, "skins_db");
        assert_eq!(cfg.database.username, "skins_user");
        assert_eq!(cfg.database.password, "secret");
        assert_eq!(cfg.database.connection_options, "sslMode=disable");
        assert_eq!(
            report.migration.legacy_skin_table.as_deref(),
            Some("LegacySkins")
        );
        assert_eq!(
            report.migration.legacy_player_table.as_deref(),
            Some("LegacyPlayers")
        );
        assert!(!cfg.commands.force_default_permissions);
        assert_eq!(cfg.commands.skin_change_cooldown, 45);
        assert_eq!(cfg.commands.skin_error_cooldown, 9);
        assert!(cfg.storage.default_skins.enabled);
        assert!(cfg.storage.default_skins.apply_for_premium);
        assert_eq!(cfg.storage.default_skins.list, vec!["notch", "jeb"]);
        assert!(cfg.commands.disabled_skins.enabled);
        assert_eq!(cfg.commands.disabled_skins.list, vec!["blocked1"]);
        assert!(!cfg.proxy.not_allowed_command_servers.enabled);
        assert!(cfg.proxy.not_allowed_command_servers.allow_list);
        assert!(
            !cfg.proxy
                .not_allowed_command_servers
                .if_no_server_block_command
        );
        assert_eq!(cfg.proxy.not_allowed_command_servers.list, vec!["lobby"]);
        assert!(!cfg.gui.custom.enabled);
        assert!(cfg.gui.custom.only_show_list);
        assert_eq!(cfg.gui.custom.list, vec!["hero"]);
        assert!(cfg.commands.per_skin_permissions);
        assert_eq!(cfg.storage.skin_expires_after, 99);
        assert!(!cfg.login.no_skin_if_login_canceled);
        assert!(cfg.login.always_apply_premium);
        assert!(cfg.commands.restrict_skin_urls.enabled);
        assert_eq!(
            cfg.commands.restrict_skin_urls.list,
            vec!["https://example.com"]
        );
        assert_eq!(cfg.api.mineskin_api_key, "ms_key_123");
        assert!(!cfg.server.resource_pack_fix);
        assert!(!cfg.server.dismount_player_on_skin_update);
        assert!(!cfg.server.remount_player_on_skin_update);
        assert!(cfg.server.dismount_passengers_on_skin_update);
        assert!(cfg.advanced.disable_on_join_skins);
        assert!(cfg.storage.disallow_auto_update_skin);
        assert!(!cfg.advanced.enable_paper_join_listener);
    }

    #[test]
    fn migration_database_enabled_overrides_existing_type_and_precedes_mysql_enabled() {
        // database.enabled: false overrides database.type: MYSQL and wins over MySQL.Enabled: true
        let yaml = r#"
database:
  type: MYSQL
  enabled: false
MySQL:
  Enabled: true
  SkinTable: IgnoredWhenFile
"#;
        let (cfg, report) = Config::parse(yaml).expect("parse");
        assert!(report.migration.migrated);
        assert_eq!(cfg.database.db_type, DatabaseType::File);
        assert_eq!(report.migration.legacy_skin_table, None);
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
            ("MySQL.Host", "MySQL:\n  Host: h.test", Box::new(|c| c.database.host == "h.test")),
            ("MySQL.Port", "MySQL:\n  Port: 4406", Box::new(|c| c.database.port == 4406)),
            ("MySQL.Database", "MySQL:\n  Database: d.test", Box::new(|c| c.database.database == "d.test")),
            ("MySQL.Username", "MySQL:\n  Username: u.test", Box::new(|c| c.database.username == "u.test")),
            ("MySQL.Password", "MySQL:\n  Password: p.test", Box::new(|c| c.database.password == "p.test")),
            ("MySQL.ConnectionOptions", "MySQL:\n  ConnectionOptions: opt=1", Box::new(|c| c.database.connection_options == "opt=1")),
            ("database.enabled", "database:\n  enabled: true", Box::new(|c| c.database.db_type == DatabaseType::Mysql)),
            ("MySQL.Enabled", "MySQL:\n  Enabled: true", Box::new(|c| c.database.db_type == DatabaseType::Mysql)),
            ("SkinWithoutPerm", "SkinWithoutPerm: false", Box::new(|c| !c.commands.force_default_permissions)),
            ("SkinChangeCooldown", "SkinChangeCooldown: 77", Box::new(|c| c.commands.skin_change_cooldown == 77)),
            ("SkinErrorCooldown", "SkinErrorCooldown: 12", Box::new(|c| c.commands.skin_error_cooldown == 12)),
            ("DefaultSkins.Enabled", "DefaultSkins:\n  Enabled: true", Box::new(|c| c.storage.default_skins.enabled)),
            ("DefaultSkins.ApplyForPremium", "DefaultSkins:\n  ApplyForPremium: true", Box::new(|c| c.storage.default_skins.apply_for_premium)),
            ("DefaultSkins.Names", "DefaultSkins:\n  Names:\n    - a.skin", Box::new(|c| c.storage.default_skins.list == vec!["a"])),
            ("DisabledSkins.Enabled", "DisabledSkins:\n  Enabled: true", Box::new(|c| c.commands.disabled_skins.enabled)),
            ("DisabledSkins.Names", "DisabledSkins:\n  Names:\n    - bad", Box::new(|c| c.commands.disabled_skins.list == vec!["bad"])),
            ("NotAllowedCommandServers.Enabled", "NotAllowedCommandServers:\n  Enabled: false", Box::new(|c| !c.proxy.not_allowed_command_servers.enabled)),
            ("NotAllowedCommandServers.AllowList", "NotAllowedCommandServers:\n  AllowList: true", Box::new(|c| c.proxy.not_allowed_command_servers.allow_list)),
            ("NotAllowedCommandServers.IfNoServerBlockCommand", "NotAllowedCommandServers:\n  IfNoServerBlockCommand: false", Box::new(|c| !c.proxy.not_allowed_command_servers.if_no_server_block_command)),
            ("NotAllowedCommandServers.List", "NotAllowedCommandServers:\n  List:\n    - hub", Box::new(|c| c.proxy.not_allowed_command_servers.list == vec!["hub"])),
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
            ("ResourcePackFix", "ResourcePackFix: false", Box::new(|c| !c.server.resource_pack_fix)),
            ("DismountPlayerOnSkinUpdate", "DismountPlayerOnSkinUpdate: false", Box::new(|c| !c.server.dismount_player_on_skin_update)),
            ("RemountPlayerOnSkinUpdate", "RemountPlayerOnSkinUpdate: false", Box::new(|c| !c.server.remount_player_on_skin_update)),
            ("DismountPassengersOnSkinUpdate", "DismountPassengersOnSkinUpdate: true", Box::new(|c| c.server.dismount_passengers_on_skin_update)),
            ("DisableOnJoinSkins", "DisableOnJoinSkins: true", Box::new(|c| c.advanced.disable_on_join_skins)),
            ("DisallowAutoUpdateSkin", "DisallowAutoUpdateSkin: true", Box::new(|c| c.storage.disallow_auto_update_skin)),
            ("EnablePaperJoinListener", "EnablePaperJoinListener: false", Box::new(|c| !c.advanced.enable_paper_join_listener)),
            ("customGUI.enabled", "customGUI:\n  enabled: false", Box::new(|c| !c.gui.custom.enabled)),
            ("customGUI.showOnlyCustomGUI", "customGUI:\n  showOnlyCustomGUI: true", Box::new(|c| c.gui.custom.only_show_list)),
            ("customGUI.list", "customGUI:\n  list:\n    - g1", Box::new(|c| c.gui.custom.list == vec!["g1"])),
        ];

        assert_eq!(cases.len(), 41);
        for (name, yaml, check) in cases {
            let (cfg, report) = Config::parse(yaml).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(report.migration.migrated, "key {name} should trigger migration");
            assert!(report.needs_rewrite, "key {name} should trigger rewrite");
            assert!(check(&cfg), "key {name} did not land in expected target field");
        }
    }
}
