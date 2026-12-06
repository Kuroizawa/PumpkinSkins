//! The plugin-to-plugin API (plan 06 D1, PARITY D11): the operations of SkinsRestorer's public
//! API (`SkinApplier`, `SkinStorage`, `PlayerStorage`, the `SkinApplyEvent`, spec01 §4-§6) as a
//! JSON protocol that travels over Pumpkin's IPC (`send_ipc_message` / `handle_ipc_message`).
//!
//! Requests are JSON objects with an `op` field, replies are JSON objects with `ok` (and
//! `error` when `ok` is false). This module is pure: parsing, validation, the storage
//! operations and the reply encoding. The plugin executes the operations that touch the game
//! ([`Request::is_game_op`]).
//!
//! | `op` | fields | reply fields | Java |
//! |---|---|---|---|
//! | `version` | | `plugin`, `version`, `api` | `SkinsRestorerProvider`/`VersionProvider` |
//! | `get_skin_id_of_player` | `uuid` | `skin` or `null` | `PlayerStorage.getSkinIdOfPlayer` |
//! | `set_skin_id_of_player` | `uuid`, `skin` | | `setSkinIdOfPlayer` |
//! | `remove_skin_id_of_player` | `uuid` | | `removeSkinIdOfPlayer` |
//! | `get_skin_of_player` | `uuid` | `property` or `null` | `getSkinOfPlayer` |
//! | `get_skin_data_by_identifier` | `skin` | `property` or `null` | `SkinStorage.getSkinDataByIdentifier` |
//! | `set_custom_skin_data` | `name`, `property` | | `setCustomSkinData` |
//! | `remove_skin_data` | `skin` | | `removeSkinData` |
//! | `apply_skin_property` | `uuid`, `property` | `applied` | `SkinApplier.applySkin(player, property)` |
//! | `apply_skin_identifier` | `uuid`, `skin` | `applied` | `applySkin(player, SkinIdentifier)` |
//! | `apply_skin` | `uuid` | `pending` | `applySkin(player)` (resolves, may use the network) |
//! | `subscribe_apply` / `unsubscribe_apply` | | | `EventBus.subscribe(SkinApplyEvent)` |
//!
//! `skin` is `{"identifier": "...", "type": "PLAYER|URL|CUSTOM", "skinVariant": "CLASSIC|SLIM"}`
//! (the storage `IdentifierFile` shape), `property` is `{"value": "...", "signature": "..."}`.
//!
//! A subscriber is sent `{"event":"skin_apply","player":"<uuid>","property":{..},"cancelled":false}`
//! synchronously before a skin is applied and may answer `{"cancelled":true}` and/or
//! `{"property":{..}}` (`SkinApplyEvent.setCancelled` / `setProperty`).

use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::connections::recommendations::RecommendationsState;
use crate::model::{SkinIdentifier, SkinProperty};
use crate::storage::{PlayerStorage, SkinStorage, StorageAdapter};

/// Protocol version (bumped on incompatible changes).
pub const API_VERSION: u32 = 1;

/// Largest request accepted (a signed skin property is about 2 KiB).
pub const MAX_REQUEST_BYTES: usize = 64 * 1024;

/// A parsed request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Version,
    GetSkinIdOfPlayer { uuid: Uuid },
    SetSkinIdOfPlayer { uuid: Uuid, skin: SkinIdentifier },
    RemoveSkinIdOfPlayer { uuid: Uuid },
    GetSkinOfPlayer { uuid: Uuid },
    GetSkinDataByIdentifier { skin: SkinIdentifier },
    SetCustomSkinData { name: String, property: SkinProperty },
    RemoveSkinData { skin: SkinIdentifier },
    ApplySkinProperty { uuid: Uuid, property: SkinProperty },
    ApplySkinIdentifier { uuid: Uuid, skin: SkinIdentifier },
    ApplySkin { uuid: Uuid },
    SubscribeApply,
    UnsubscribeApply,
}

impl Request {
    /// Operations the plugin has to carry out itself (they touch players or other plugins).
    #[must_use]
    pub const fn is_game_op(&self) -> bool {
        matches!(
            self,
            Self::ApplySkinProperty { .. }
                | Self::ApplySkinIdentifier { .. }
                | Self::ApplySkin { .. }
                | Self::SubscribeApply
                | Self::UnsubscribeApply
        )
    }
}

fn uuid_field(obj: &Map<String, Value>, key: &str) -> Result<Uuid, String> {
    let text = obj
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("missing string field '{key}'"))?;
    Uuid::parse_str(text).map_err(|_| format!("field '{key}' is not a UUID"))
}

fn skin_field(obj: &Map<String, Value>, key: &str) -> Result<SkinIdentifier, String> {
    let value = obj.get(key).ok_or_else(|| format!("missing object field '{key}'"))?;
    let skin: SkinIdentifier =
        serde_json::from_value(value.clone()).map_err(|e| format!("field '{key}': {e}"))?;
    if skin.identifier.is_empty() {
        return Err(format!("field '{key}': empty identifier"));
    }
    Ok(skin)
}

fn property_field(obj: &Map<String, Value>, key: &str) -> Result<SkinProperty, String> {
    let value = obj.get(key).ok_or_else(|| format!("missing object field '{key}'"))?;
    serde_json::from_value(value.clone()).map_err(|e| format!("field '{key}': {e}"))
}

/// Parse a request. Never panics; any malformed input is an `Err` with a short reason.
pub fn parse_request(bytes: &[u8]) -> Result<Request, String> {
    if bytes.len() > MAX_REQUEST_BYTES {
        return Err(format!("request larger than {MAX_REQUEST_BYTES} bytes"));
    }
    let value: Value = serde_json::from_slice(bytes).map_err(|e| format!("not JSON: {e}"))?;
    let obj = value.as_object().ok_or("request is not a JSON object")?;
    let op = obj.get("op").and_then(Value::as_str).ok_or("missing string field 'op'")?;
    Ok(match op {
        "version" => Request::Version,
        "get_skin_id_of_player" => Request::GetSkinIdOfPlayer { uuid: uuid_field(obj, "uuid")? },
        "set_skin_id_of_player" => Request::SetSkinIdOfPlayer {
            uuid: uuid_field(obj, "uuid")?,
            skin: skin_field(obj, "skin")?,
        },
        "remove_skin_id_of_player" => Request::RemoveSkinIdOfPlayer { uuid: uuid_field(obj, "uuid")? },
        "get_skin_of_player" => Request::GetSkinOfPlayer { uuid: uuid_field(obj, "uuid")? },
        "get_skin_data_by_identifier" => Request::GetSkinDataByIdentifier { skin: skin_field(obj, "skin")? },
        "set_custom_skin_data" => {
            let name = obj
                .get("name")
                .and_then(Value::as_str)
                .filter(|n| !n.is_empty())
                .ok_or("missing string field 'name'")?
                .to_string();
            Request::SetCustomSkinData { name, property: property_field(obj, "property")? }
        }
        "remove_skin_data" => Request::RemoveSkinData { skin: skin_field(obj, "skin")? },
        "apply_skin_property" => Request::ApplySkinProperty {
            uuid: uuid_field(obj, "uuid")?,
            property: property_field(obj, "property")?,
        },
        "apply_skin_identifier" => Request::ApplySkinIdentifier {
            uuid: uuid_field(obj, "uuid")?,
            skin: skin_field(obj, "skin")?,
        },
        "apply_skin" => Request::ApplySkin { uuid: uuid_field(obj, "uuid")? },
        "subscribe_apply" => Request::SubscribeApply,
        "unsubscribe_apply" => Request::UnsubscribeApply,
        other => return Err(format!("unknown op '{other}'")),
    })
}

/// `{"ok":false,"error":...}`.
#[must_use]
pub fn error_reply(message: &str) -> Vec<u8> {
    json!({"ok": false, "error": message}).to_string().into_bytes()
}

/// `{"ok":true, ...fields}`.
#[must_use]
pub fn ok_reply(fields: Value) -> Vec<u8> {
    let mut obj = match fields {
        Value::Object(map) => map,
        _ => Map::new(),
    };
    obj.insert("ok".to_string(), Value::Bool(true));
    Value::Object(obj).to_string().into_bytes()
}

/// `{"ok":true}` plus boolean flags (`queued`, `found`, ...).
#[must_use]
pub fn ok_flags(flags: &[(&str, bool)]) -> Vec<u8> {
    let map: Map<String, Value> =
        flags.iter().map(|(k, v)| ((*k).to_string(), Value::Bool(*v))).collect();
    ok_reply(Value::Object(map))
}

fn property_json(p: Option<SkinProperty>) -> Value {
    p.map_or(Value::Null, |p| json!({"value": p.value, "signature": p.signature}))
}

/// The `version` reply.
#[must_use]
pub fn version_reply(plugin_version: &str) -> Vec<u8> {
    ok_reply(json!({"plugin": "PumpkinSkins", "version": plugin_version, "api": API_VERSION}))
}

/// Run a storage operation. Returns `None` for game operations (see [`Request::is_game_op`]) and
/// for `version`.
pub fn execute_storage<A: StorageAdapter>(
    request: &Request,
    adapter: &mut A,
    recommendations: &RecommendationsState,
    now_secs: i64,
) -> Option<Vec<u8>> {
    Some(match request {
        Request::GetSkinIdOfPlayer { uuid } => {
            let id = PlayerStorage::get_skin_id_of_player(adapter, *uuid, now_secs);
            ok_reply(json!({"skin": id.and_then(|i| serde_json::to_value(i).ok())}))
        }
        Request::SetSkinIdOfPlayer { uuid, skin } => {
            PlayerStorage::set_skin_id_of_player(adapter, *uuid, skin.clone(), now_secs);
            ok_reply(json!({}))
        }
        Request::RemoveSkinIdOfPlayer { uuid } => {
            PlayerStorage::remove_skin_id_of_player(adapter, *uuid, now_secs);
            ok_reply(json!({}))
        }
        Request::GetSkinOfPlayer { uuid } => ok_reply(
            json!({"property": property_json(PlayerStorage::get_skin_of_player(adapter, recommendations, *uuid, now_secs))}),
        ),
        Request::GetSkinDataByIdentifier { skin } => ok_reply(json!({
            "property": property_json(SkinStorage::get_skin_data_by_identifier(adapter, recommendations, skin, now_secs))
        })),
        Request::SetCustomSkinData { name, property } => {
            SkinStorage::set_custom_skin_data(adapter, name, property.clone());
            ok_reply(json!({}))
        }
        Request::RemoveSkinData { skin } => {
            SkinStorage::remove_skin_data(adapter, skin);
            ok_reply(json!({}))
        }
        Request::Version
        | Request::ApplySkinProperty { .. }
        | Request::ApplySkinIdentifier { .. }
        | Request::ApplySkin { .. }
        | Request::SubscribeApply
        | Request::UnsubscribeApply => return None,
    })
}

/// The message a subscriber receives before a skin is applied.
#[must_use]
pub fn apply_event_message(player: Option<Uuid>, property: &SkinProperty, cancelled: bool) -> Vec<u8> {
    json!({
        "event": "skin_apply",
        "player": player.map(|u| u.to_string()),
        "property": {"value": property.value, "signature": property.signature},
        "cancelled": cancelled,
    })
    .to_string()
    .into_bytes()
}

/// What a subscriber's answer changes: `(cancelled, replacement property)`. Anything that is not
/// a JSON object with the known fields changes nothing.
#[must_use]
pub fn parse_apply_event_reply(bytes: &[u8]) -> (bool, Option<SkinProperty>) {
    let Ok(Value::Object(obj)) = serde_json::from_slice::<Value>(bytes) else {
        return (false, None);
    };
    let cancelled = obj.get("cancelled").and_then(Value::as_bool).unwrap_or(false);
    let property = obj
        .get("property")
        .and_then(|p| serde_json::from_value::<SkinProperty>(p.clone()).ok());
    (cancelled, property)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{FileAdapter, MemFs};

    const ID: &str = "069a79f4-44e9-4726-a5be-fca90e38aaf5";

    fn adapter() -> FileAdapter<MemFs> {
        FileAdapter::open(MemFs::new(), crate::config::Config::default().gui, 1_000).unwrap()
    }

    fn run(a: &mut FileAdapter<MemFs>, json: &str) -> Value {
        let req = parse_request(json.as_bytes()).unwrap();
        let recs = RecommendationsState::new();
        let reply = execute_storage(&req, a, &recs, 1_000).unwrap();
        serde_json::from_slice(&reply).unwrap()
    }

    #[test]
    fn round_trip_of_the_storage_operations() {
        let mut a = adapter();
        let r = run(
            &mut a,
            r#"{"op":"set_custom_skin_data","name":"Knight","property":{"value":"dg==","signature":"c2ln"}}"#,
        );
        assert_eq!(r["ok"], true);
        let r = run(
            &mut a,
            r#"{"op":"get_skin_data_by_identifier","skin":{"identifier":"knight","type":"CUSTOM"}}"#,
        );
        assert_eq!(r["property"]["value"], "dg==");
        let r = run(
            &mut a,
            &format!(r#"{{"op":"set_skin_id_of_player","uuid":"{ID}","skin":{{"identifier":"knight","type":"CUSTOM"}}}}"#),
        );
        assert_eq!(r["ok"], true);
        let r = run(&mut a, &format!(r#"{{"op":"get_skin_id_of_player","uuid":"{ID}"}}"#));
        assert_eq!(r["skin"]["identifier"], "knight");
        assert_eq!(r["skin"]["type"], "CUSTOM");
        let r = run(&mut a, &format!(r#"{{"op":"get_skin_of_player","uuid":"{ID}"}}"#));
        assert_eq!(r["property"]["signature"], "c2ln");
        run(&mut a, &format!(r#"{{"op":"remove_skin_id_of_player","uuid":"{ID}"}}"#));
        let r = run(&mut a, &format!(r#"{{"op":"get_skin_id_of_player","uuid":"{ID}"}}"#));
        assert!(r["skin"].is_null());
        run(&mut a, r#"{"op":"remove_skin_data","skin":{"identifier":"knight","type":"CUSTOM"}}"#);
        let r = run(
            &mut a,
            r#"{"op":"get_skin_data_by_identifier","skin":{"identifier":"knight","type":"CUSTOM"}}"#,
        );
        assert!(r["property"].is_null());
    }

    #[test]
    fn malformed_requests_are_errors_never_panics() {
        let cases: [&[u8]; 12] = [
            b"",
            b"not json",
            b"[]",
            b"{}",
            br#"{"op":5}"#,
            br#"{"op":"nope"}"#,
            br#"{"op":"get_skin_id_of_player"}"#,
            br#"{"op":"get_skin_id_of_player","uuid":"zzz"}"#,
            br#"{"op":"set_skin_id_of_player","uuid":"069a79f4-44e9-4726-a5be-fca90e38aaf5","skin":{"identifier":"","type":"CUSTOM"}}"#,
            br#"{"op":"set_custom_skin_data","name":"","property":{"value":"a","signature":"b"}}"#,
            br#"{"op":"apply_skin_property","uuid":"069a79f4-44e9-4726-a5be-fca90e38aaf5","property":{"value":1}}"#,
            &[0xff, 0xfe, 0x00],
        ];
        for case in cases {
            assert!(parse_request(case).is_err(), "{:?}", String::from_utf8_lossy(case));
        }
        let big = vec![b' '; MAX_REQUEST_BYTES + 1];
        assert!(parse_request(&big).is_err());
    }

    #[test]
    fn game_ops_are_not_run_by_the_storage_executor() {
        let mut a = adapter();
        let recs = RecommendationsState::new();
        for json in [
            format!(r#"{{"op":"apply_skin","uuid":"{ID}"}}"#),
            r#"{"op":"subscribe_apply"}"#.to_string(),
            r#"{"op":"version"}"#.to_string(),
        ] {
            let req = parse_request(json.as_bytes()).unwrap();
            assert!(execute_storage(&req, &mut a, &recs, 1).is_none());
        }
        assert!(parse_request(br#"{"op":"subscribe_apply"}"#).unwrap().is_game_op());
        assert!(!parse_request(br#"{"op":"version"}"#).unwrap().is_game_op());
    }

    #[test]
    fn event_message_and_reply() {
        let p = SkinProperty::of("v", "s");
        let msg: Value = serde_json::from_slice(&apply_event_message(Some(Uuid::nil()), &p, false)).unwrap();
        assert_eq!(msg["event"], "skin_apply");
        assert_eq!(msg["property"]["value"], "v");
        assert_eq!(parse_apply_event_reply(br#"{"cancelled":true}"#), (true, None));
        assert_eq!(
            parse_apply_event_reply(br#"{"property":{"value":"x","signature":"y"}}"#),
            (false, Some(SkinProperty::of("x", "y")))
        );
        assert_eq!(parse_apply_event_reply(b"garbage"), (false, None));
        assert_eq!(parse_apply_event_reply(br#"{"cancelled":"yes"}"#), (false, None));
    }
}
