//! Proxy backend mode (plan 06 D2, spec05 §2.5 / §4, spec09 §4).
//!
//! When this server sits behind a proxy that runs the Java SkinsRestorer, the proxy tells it what
//! to do over the plugin channel `sr:messagechannel`: apply a skin (`skinUpdateV3`, `SkinUpdateV2`),
//! hand out a skull (`giveSkull`) or show a GUI (`openGUI`), and the backend answers with an `ack`
//! or the actions of a GUI click (`guiActionList`). The wire format is `skins_core::proxy`.
//!
//! What the platform allows (plugin API v0.1):
//! - Receiving: `PlayerCustomPayloadEvent` (fired for every serverbound custom payload of a Java
//!   player, `pumpkin-core/src/net/java/mod.rs:1227` at f8a6960).
//! - Sending: `player.send_custom_payload(channel, data)` (`player.wit:1354`).
//! - NOT possible: detecting that the host itself runs behind a proxy (`server.proxyMode.detection
//!   = AUTO`): API v0.1 exposes neither the host's proxy settings nor `pumpkin.toml` (no `proxy`
//!   in `server.wit` / `context.wit`, and the plugin may only read its own data folder). AUTO is
//!   therefore "off" unless the deprecated marker file `enableProxyMode.txt` exists; use
//!   `ENABLED` in `config.yml` behind a proxy.

use std::sync::atomic::{AtomicBool, Ordering};

use pumpkin_plugin_api::data_components::DataComponent;
use pumpkin_plugin_api::events::{EventHandler, EventPriority, PlayerCustomPayloadEvent};
use pumpkin_plugin_api::events_wit::PlayerCustomPayloadEventData;
use pumpkin_plugin_api::{Context, ItemStack, Server};
use skins_core::commands::run::json_to_component;
use skins_core::commands::skull::skull_profile_component;
use skins_core::gui::GuiActionPayload;
use skins_core::model::SkinProperty;
use skins_core::proxy::{
    Ack, MESSAGE_CHANNEL, PROXY_MODE_BANNER, ServerMessage, WARN_PROXY_API_FILE,
    WARN_PROXY_API_NO_DB, WARN_PROXY_OUTDATED, WARN_PROXY_UNKNOWN, decode_server_message,
    detect_proxy, encode_ack, encode_gui_action_list, warn_proxy_version,
};
use tracing::{debug, error, info, warn};
use uuid::Uuid;

use crate::state::{data_dir, state, with_core};
use crate::text::to_text_component;
use crate::tick::{Later, run_later};
use crate::util::{to_uuid, to_wit};

/// `RunOnce` of the `SkinUpdateV2` warning.
static WARNED_V2: AtomicBool = AtomicBool::new(false);

/// The legacy file `SRServerPlugin.checkProxyMode` deletes.
const LEGACY_README: &str = "(README) Use proxy config for settings! (README).txt";

fn marker(name: &str) -> bool {
    std::path::Path::new(&data_dir()).join(name).exists()
}

/// `checkProxyMode()` + the proxy part of `startupPlatform` (spec05 §2.5): decides the mode, logs
/// the verbatim lines and registers the message channel handler. Call before the commands and the
/// login handlers are registered (they depend on [`crate::state::is_proxy_mode`]).
pub fn init(context: &Context) {
    // The legacy README of an old proxy setup is removed in every mode.
    let legacy = std::path::Path::new(&data_dir()).join(LEGACY_README);
    if legacy.exists()
        && let Err(e) = std::fs::remove_file(&legacy)
    {
        error!("Failed to create proxy warning file: {e}");
    }

    let Some(detection) = with_core(|c| c.cfg.server.proxy_mode.detection) else {
        return;
    };
    let mut warns = Vec::new();
    let proxy = detect_proxy(detection, marker("enableProxyMode.txt"), marker("disableProxyMode.txt"), &mut warns);
    for w in &warns {
        warn!("{w}");
    }
    state().proxy_mode.store(proxy, Ordering::Relaxed);
    if !proxy {
        return;
    }
    for line in PROXY_MODE_BANNER {
        info!("{line}");
    }
    let api_file = marker("enableSkinStorageAPI.txt");
    if api_file {
        warn!("{WARN_PROXY_API_FILE}");
        // The storage is always FILE on Pumpkin (no SQL driver) and `server.proxyMode.api` is not
        // read any more: only the marker file can still ask for the proxy storage API.
        warn!("{WARN_PROXY_API_NO_DB}");
    }
    if let Err(e) = context.register_event_handler(Payload, EventPriority::Normal, false) {
        error!("Could not register the proxy message handler: {e}");
    }
}

struct Payload;
impl EventHandler<PlayerCustomPayloadEvent> for Payload {
    fn handle(&self, _server: Server, event: PlayerCustomPayloadEventData) -> PlayerCustomPayloadEventData {
        if event.channel == MESSAGE_CHANNEL {
            on_message(to_uuid(event.player.get_id()), &event.data);
        }
        event
    }
}

/// Decode (bounded, pure) and queue the work: the handler never touches the game itself.
fn on_message(uuid: Uuid, data: &[u8]) {
    match decode_server_message(data) {
        Ok(ServerMessage::OpenGui(inv)) => run_later(1, Later::ProxyOpenGui { uuid, inv: Box::new(inv) }),
        Ok(ServerMessage::SkinUpdateV2(property)) => {
            if !WARNED_V2.swap(true, Ordering::Relaxed) {
                warn!("{WARN_PROXY_OUTDATED}");
            }
            run_later(1, Later::ProxyApply { uuid, property, ack: None });
        }
        Ok(ServerMessage::SkinUpdateV3 { property, ack }) => run_later(1, Later::ProxyApply { uuid, property, ack }),
        Ok(ServerMessage::GiveSkull { display_name, texture_hash }) => {
            run_later(1, Later::ProxyGiveSkull { uuid, display_name: display_name.0, texture_hash, tries: 0 });
        }
        Ok(ServerMessage::Unknown) => warn!("{WARN_PROXY_UNKNOWN}"),
        Err(e) => warn!("Could not decode a message of the proxy: {e}"),
    }
}

/// `skinUpdateV2/V3`: apply (through the `SkinApplyEvent`), then answer the ack.
pub fn apply(server: &Server, uuid: Uuid, property: SkinProperty, ack: Option<Ack>) {
    // The handle is taken first: while the apply moves the player through the limbo world the lookup by UUID fails.
    let player = server.get_player_by_uuid(to_wit(uuid));
    crate::apply::apply_skin(server, uuid, property, true);
    let Some(ack) = ack else { return };
    let version = env!("CARGO_PKG_VERSION");
    if ack.proxy_version.eq_ignore_ascii_case(version) {
        debug!("The proxy runs the same version of SkinsRestorer ({version})");
    } else {
        warn!("{}", warn_proxy_version(&ack.proxy_version, version));
    }
    let Some(player) = player else { return };
    match encode_ack(ack.id, version) {
        Ok(bytes) => send(&player, &bytes),
        Err(e) => error!("Could not encode the ack: {e}"),
    }
}

/// `giveSkull`: a player head with the proxy's display name and the texture hash.
/// While the player is on a skin round trip (limbo) the lookup fails: it is retried for a few seconds.
pub fn give_skull(server: &Server, uuid: Uuid, display_name: String, texture_hash: String, tries: u8) {
    let Some(player) = server.get_player_by_uuid(to_wit(uuid)) else {
        if tries < 20 {
            run_later(5, Later::ProxyGiveSkull { uuid, display_name, texture_hash, tries: tries + 1 });
        }
        return;
    };
    let (display_name, texture_hash) = (display_name.as_str(), texture_hash.as_str());
    let stack = ItemStack::new("player_head", 1);
    stack.set_component(DataComponent::Profile, &skull_profile_component(texture_hash));
    stack.set_custom_name(Some(to_text_component(&json_to_component(display_name))));
    crate::commands::give_stack(&player, stack);
}

/// The actions of a click in a proxy GUI go back to the proxy as `guiActionList`.
pub fn send_gui_actions(server: &Server, uuid: Uuid, payloads: &[GuiActionPayload]) {
    let Some(player) = server.get_player_by_uuid(to_wit(uuid)) else { return };
    match encode_gui_action_list(payloads) {
        Ok(bytes) => send(&player, &bytes),
        Err(e) => error!("Could not encode the GUI actions: {e}"),
    }
}

/// Backend -> proxy: a clientbound plugin message on the player's connection (`WrapperPlayer.sendPluginMessage`).
fn send(player: &pumpkin_plugin_api::player::Player, bytes: &[u8]) {
    match player.as_java() {
        Some(java) => java.send_custom_payload(MESSAGE_CHANNEL, bytes),
        // Bedrock players reach a Pumpkin backend on its own Bedrock listener, never through the
        // Java proxy, so the proxy's SkinsRestorer does not know them (PARITY D15).
        None => debug!("No plugin message for {}: no Java connection", player.get_name()),
    }
}
