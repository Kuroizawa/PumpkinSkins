//! Diagnostic dump payload builder and bytebin request/response codec (`/sr dump`, spec03 §10,
//! Plan C6, rule R9).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::config::{Config, DatabaseType};
use crate::connections::http::{
    HTTP_TIMEOUT_SERVICES_MS, HttpMethod, HttpRequest, HttpResponse, build_http_request,
};
use crate::error::SkinsError;

pub const BYTEBIN_POST_URL: &str = "https://bytebin.lucko.me/post";
pub const BYTEBIN_VIEW_PREFIX: &str = "https://bytebin.lucko.me/";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum DumpStorageType {
    None,
    File,
    Mysql,
    Postgresql,
}

impl From<DatabaseType> for DumpStorageType {
    fn from(value: DatabaseType) -> Self {
        match value {
            DatabaseType::File => Self::File,
            DatabaseType::Mysql => Self::Mysql,
            DatabaseType::Postgresql => Self::Postgresql,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DumpBuildInfo {
    pub version: String,
    pub commit: String,
    pub branch: String,
    #[serde(rename = "buildTime")]
    pub build_time: String,
    #[serde(rename = "ciName")]
    pub ci_name: String,
    #[serde(rename = "ciBuildNumber")]
    pub ci_build_number: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DumpPluginInfo {
    #[serde(rename = "proxyMode")]
    pub proxy_mode: Option<bool>,
    #[serde(rename = "storageType")]
    pub storage_type: DumpStorageType,
    #[serde(rename = "configData")]
    pub config_data: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DumpEnvironmentInfo {
    pub hybrid: bool,
    pub platform: String,
    #[serde(rename = "platformType")]
    pub platform_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DumpPluginEntry {
    pub enabled: bool,
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(rename = "entryPoint")]
    pub entry_point: String,
    pub links: BTreeMap<String, String>,
    pub authors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DumpPlatformInfo {
    #[serde(rename = "platformName")]
    pub platform_name: String,
    #[serde(rename = "platformVendor")]
    pub platform_vendor: String,
    #[serde(rename = "platformVersion")]
    pub platform_version: String,
    pub plugins: Vec<DumpPluginEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DumpOsInfo {
    pub name: String,
    pub version: String,
    pub arch: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DumpInfo {
    #[serde(rename = "buildInfo")]
    pub build_info: DumpBuildInfo,
    #[serde(rename = "pluginInfo")]
    pub plugin_info: DumpPluginInfo,
    #[serde(rename = "environmentInfo")]
    pub environment_info: DumpEnvironmentInfo,
    #[serde(rename = "platformInfo")]
    pub platform_info: DumpPlatformInfo,
    #[serde(rename = "osInfo")]
    pub os_info: DumpOsInfo,
}

/// Build the `DumpPluginInfo` with secrets redacted (rule R9, spec03 §10 steps 1–3).
#[must_use]
pub fn build_dump_plugin_info(cfg: &Config, proxy_mode: Option<bool>) -> DumpPluginInfo {
    let storage_type = if proxy_mode == Some(true) {
        DumpStorageType::None
    } else {
        DumpStorageType::from(cfg.database.db_type)
    };
    DumpPluginInfo {
        proxy_mode,
        storage_type,
        config_data: config_to_redacted_json(cfg),
    }
}

/// Serialize [`Config`] into a nested JSON object matching SkinsRestorer's `DumpService`,
/// stripping all `database.*` keys and `api.mineskinAPIKey` (spec03 §10 step 2, rule R9).
#[must_use]
pub fn config_to_redacted_json(cfg: &Config) -> Value {
    let mut root = Map::new();

    root.insert(
        "messages".to_string(),
        json!({
            "locale": cfg.messages.locale.to_string(),
            "console": cfg.messages.console_locale.to_string(),
            "disablePrefix": cfg.messages.disable_prefix,
            "perIssuerLocale": cfg.messages.per_issuer_locale,
            "dateFormat": cfg.messages.date_format,
        }),
    );

    // Intentionally omit `database.*` (password, host, username, etc.) per spec03 §10 & rule R9.

    root.insert(
        "commands".to_string(),
        json!({
            "forceDefaultPermissions": cfg.commands.force_default_permissions,
            "skinChangeCooldown": cfg.commands.skin_change_cooldown,
            "skullGetCooldown": cfg.commands.skull_get_cooldown,
            "skinErrorCooldown": cfg.commands.skin_error_cooldown,
            "skullErrorCooldown": cfg.commands.skull_error_cooldown,
            "restrictSkinUrls": {
                "enabled": cfg.commands.restrict_skin_urls.enabled,
                "list": cfg.commands.restrict_skin_urls.list,
            },
            "disabledSkins": {
                "enabled": cfg.commands.disabled_skins.enabled,
                "list": cfg.commands.disabled_skins.list,
            },
            "perSkinPermissionsConsent": cfg.commands.per_skin_permissions_consent,
            "perSkinPermissions": cfg.commands.per_skin_permissions,
            "maxHistoryLength": cfg.commands.max_history_length,
            "maxFavouriteLength": cfg.commands.max_favourite_length,
            "customHelp": {
                "enabled": cfg.commands.custom_help.enabled,
                "message": cfg.commands.custom_help.message,
            },
            "disableSkinCommand": cfg.commands.disable_skin_command,
            "disableSkullCommand": cfg.commands.disable_skull_command,
            "disableGUICommand": cfg.commands.disable_gui_command,
        }),
    );

    root.insert(
        "gui".to_string(),
        json!({
            "notUnlockedSkin": cfg.gui.not_unlocked_skin,
            "custom": {
                "enabled": cfg.gui.custom.enabled,
                "index": cfg.gui.custom.index,
                "onlyShowList": cfg.gui.custom.only_show_list,
                "list": cfg.gui.custom.list,
            },
            "players": {
                "enabled": cfg.gui.players.enabled,
                "index": cfg.gui.players.index,
                "onlyShowList": cfg.gui.players.only_show_list,
                "list": cfg.gui.players.list,
            },
            "recommendations": {
                "enabled": cfg.gui.recommendations.enabled,
                "index": cfg.gui.recommendations.index,
                "onlyShowList": cfg.gui.recommendations.only_show_list,
                "list": cfg.gui.recommendations.list,
            },
        }),
    );

    root.insert(
        "storage".to_string(),
        json!({
            "defaultSkins": {
                "enabled": cfg.storage.default_skins.enabled,
                "applyForPremium": cfg.storage.default_skins.apply_for_premium,
                "list": cfg.storage.default_skins.list,
            },
            "disallowAutoUpdateSkin": cfg.storage.disallow_auto_update_skin,
            "skinExpiresAfter": cfg.storage.skin_expires_after,
            "uuidExpiresAfter": cfg.storage.uuid_expires_after,
        }),
    );

    root.insert(
        "proxy".to_string(),
        json!({
            "notAllowedCommandServers": {
                "enabled": cfg.proxy.not_allowed_command_servers.enabled,
                "ifNoServerBlockCommand": cfg.proxy.not_allowed_command_servers.if_no_server_block_command,
                "allowList": cfg.proxy.not_allowed_command_servers.allow_list,
                "list": cfg.proxy.not_allowed_command_servers.list,
            },
        }),
    );

    root.insert(
        "server".to_string(),
        json!({
            "resourcePackFix": cfg.server.resource_pack_fix,
            "dismountPlayerOnSkinUpdate": cfg.server.dismount_player_on_skin_update,
            "remountPlayerOnSkinUpdate": cfg.server.remount_player_on_skin_update,
            "dismountPassengersOnSkinUpdate": cfg.server.dismount_passengers_on_skin_update,
            "sound": {
                "enabled": cfg.server.sound.enabled,
                "value": cfg.server.sound.value,
            },
            "proxyMode": {
                "detection": cfg.server.proxy_mode.detection.as_str(),
                "api": cfg.server.proxy_mode.api,
            },
        }),
    );

    root.insert(
        "login".to_string(),
        json!({
            "noSkinIfLoginCanceled": cfg.login.no_skin_if_login_canceled,
            "alwaysApplyPremium": cfg.login.always_apply_premium,
            "offlineModeWarningEnabled": cfg.login.offline_mode_warning_enabled,
        }),
    );

    // Intentionally omit `api.mineskinAPIKey` per spec03 §10 & rule R9.
    root.insert(
        "api".to_string(),
        json!({
            "mineskinSecretSkins": cfg.api.mineskin_secret_skins,
            "fetchRecommendedSkins": cfg.api.fetch_recommended_skins,
            "mojangBatchWindowSeconds": cfg.api.mojang_batch_window_seconds,
            "elyByEnabled": cfg.api.ely_by_enabled,
        }),
    );

    root.insert(
        "advanced".to_string(),
        json!({
            "disableOnJoinSkins": cfg.advanced.disable_on_join_skins,
            "enablePaperJoinListener": cfg.advanced.enable_paper_join_listener,
            "teleportRefresh": cfg.advanced.teleport_refresh,
            "noConnections": cfg.advanced.no_connections,
            "playerHeadChatObjects": cfg.advanced.player_head_chat_objects,
        }),
    );

    root.insert(
        "dev".to_string(),
        json!({
            "debug": cfg.dev.debug,
        }),
    );

    root.insert(
        "pumpkin".to_string(),
        json!({
            "selfRefresh": cfg.pumpkin.self_refresh.as_str(),
            "transferHost": cfg.pumpkin.transfer_host,
            "transferPort": cfg.pumpkin.transfer_port,
            "limboWorld": cfg.pumpkin.limbo_world,
        }),
    );

    Value::Object(root)
}

/// Build the bytebin POST request (`DumpService.dump`, 20 s timeout, plugin UA).
pub fn build_dump_request(
    dump_info: &DumpInfo,
    no_connections: bool,
    user_agent: &str,
) -> Result<HttpRequest, SkinsError> {
    let body = serde_json::to_string(dump_info)
        .map_err(|e| SkinsError::data_request(format!("Failed to serialize dump info: {e}")))?;
    build_http_request(
        no_connections,
        HttpMethod::Post,
        BYTEBIN_POST_URL,
        user_agent,
        &[],
        Some(body),
        HTTP_TIMEOUT_SERVICES_MS,
    )
}

#[derive(Debug, Deserialize)]
struct BytebinResponse {
    key: Option<String>,
}

/// Parse bytebin's response: HTTP 201 + `{"key":"..."}` → `Ok(Some(key))`; non-201 → `Ok(None)`.
pub fn parse_dump_response(resp: &HttpResponse) -> Result<Option<String>, SkinsError> {
    if resp.status != 201 {
        return Ok(None);
    }
    let parsed: BytebinResponse = serde_json::from_str(&resp.body)
        .map_err(|e| SkinsError::data_request(format!("Invalid bytebin JSON: {e}")))?;
    Ok(parsed.key)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::connections::http::plugin_user_agent;

    #[test]
    fn dump_redacts_mineskin_key_and_database_secrets_rule_r9() {
        let mut cfg = Config::default();
        cfg.api.mineskin_api_key = "SUPER_SECRET_MINESKIN_KEY".to_string();
        cfg.database.password = "SUPER_SECRET_DB_PASS".to_string();
        cfg.database.username = "db_secret_user".to_string();
        cfg.database.host = "secret-db.internal".to_string();

        let plugin_info = build_dump_plugin_info(&cfg, Some(false));
        assert_eq!(plugin_info.storage_type, DumpStorageType::File);

        let dump = DumpInfo {
            build_info: DumpBuildInfo {
                version: "0.1.0".into(),
                commit: "abc".into(),
                branch: "main".into(),
                build_time: "2026-01-01".into(),
                ci_name: "local".into(),
                ci_build_number: "0".into(),
            },
            plugin_info,
            environment_info: DumpEnvironmentInfo {
                hybrid: false,
                platform: "PUMPKIN".into(),
                platform_type: "SERVER".into(),
            },
            platform_info: DumpPlatformInfo {
                platform_name: "Pumpkin".into(),
                platform_vendor: "Pumpkin-MC".into(),
                platform_version: "0.2.2".into(),
                plugins: vec![],
            },
            os_info: DumpOsInfo {
                name: "wasm32".into(),
                version: "wasip2".into(),
                arch: "wasm32".into(),
            },
        };

        let req = build_dump_request(&dump, false, &plugin_user_agent("0.1.0")).unwrap();
        assert_eq!(req.url, BYTEBIN_POST_URL);
        assert_eq!(req.timeout_ms, 20_000);
        let body = req.body.unwrap();
        assert!(!body.contains("SUPER_SECRET_MINESKIN_KEY"));
        assert!(!body.contains("mineskinAPIKey"));
        assert!(!body.contains("SUPER_SECRET_DB_PASS"));
        assert!(!body.contains("db_secret_user"));
        assert!(!body.contains("secret-db.internal"));
        assert!(!body.contains("\"database\""));

        // Proxy mode sets storageType = NONE
        let proxy_plugin_info = build_dump_plugin_info(&cfg, Some(true));
        assert_eq!(proxy_plugin_info.storage_type, DumpStorageType::None);

        // Bytebin 201 returns key; non-201 returns None
        assert_eq!(
            parse_dump_response(&HttpResponse::new(201, r#"{"key":"abc123"}"#, vec![])).unwrap(),
            Some("abc123".to_string())
        );
        assert_eq!(
            parse_dump_response(&HttpResponse::new(500, "err", vec![])).unwrap(),
            None
        );
    }
}
