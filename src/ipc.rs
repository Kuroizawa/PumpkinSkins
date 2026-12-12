//! The plugin-to-plugin API over Pumpkin IPC (plan 06 D1, PARITY D11). The protocol and the
//! storage operations live in `skins_core::api`; this module routes requests, queues the
//! operations that need the server handle (a plugin has no server handle outside of its own
//! tasks and handlers), and keeps the list of `SkinApplyEvent` subscribers.

use std::sync::Mutex;

use pumpkin_plugin_api::Server;
use skins_core::api::{
    Request, apply_event_message, error_reply, execute_storage, ok_flags, parse_apply_event_reply,
    parse_request, version_reply,
};
use skins_core::event::SkinApplyEvent;
use skins_core::model::SkinProperty;
use skins_core::storage::SkinStorage;
use tracing::{debug, warn};
use uuid::Uuid;

use crate::state::with_core;
use crate::tick::{Later, run_later};
use crate::util::{now_secs, to_wit};

/// Plugins that asked for the apply event (`EventBus.subscribe`; Java has no unsubscribe, the
/// IPC variant adds one). They live until the plugin unloads or the recipient disappears.
static SUBSCRIBERS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn subscribers() -> Vec<String> {
    SUBSCRIBERS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Plugin unload.
pub fn shutdown() {
    SUBSCRIBERS.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// `Plugin::handle_ipc_message`: always answers with a JSON object.
#[must_use]
pub fn handle(sender: &str, message: &[u8]) -> Vec<u8> {
    let request = match parse_request(message) {
        Ok(r) => r,
        Err(e) => {
            debug!("IPC request of {sender} rejected: {e}");
            return error_reply(&e);
        }
    };
    if !request.is_game_op() {
        if matches!(request, Request::Version) {
            return version_reply(env!("CARGO_PKG_VERSION"));
        }
        let reply = with_core(|c| {
            execute_storage(&request, &mut c.adapter, &c.recommendations, now_secs())
        });
        return match reply {
            Some(Some(bytes)) => bytes,
            _ => error_reply("PumpkinSkins is not initialised"),
        };
    }
    game_op(sender, request)
}

fn game_op(sender: &str, request: Request) -> Vec<u8> {
    match request {
        Request::SubscribeApply => {
            let mut list = SUBSCRIBERS.lock().unwrap_or_else(|e| e.into_inner());
            if !list.iter().any(|s| s == sender) {
                list.push(sender.to_string());
            }
            ok_flags(&[])
        }
        Request::UnsubscribeApply => {
            SUBSCRIBERS.lock().unwrap_or_else(|e| e.into_inner()).retain(|s| s != sender);
            ok_flags(&[])
        }
        Request::ApplySkinProperty { uuid, property } => {
            run_later(1, Later::IpcApply { uuid, property });
            ok_flags(&[("queued", true)])
        }
        Request::ApplySkinIdentifier { uuid, skin } => {
            // `SharedSkinApplier.applySkin(player, id)`: nothing happens when the data is missing.
            let found = with_core(|c| {
                SkinStorage::get_skin_data_by_identifier(
                    &mut c.adapter,
                    &c.recommendations,
                    &skin,
                    now_secs(),
                )
            })
            .flatten();
            match found {
                Some(property) => {
                    run_later(1, Later::IpcApply { uuid, property });
                    ok_flags(&[("found", true), ("queued", true)])
                }
                None => ok_flags(&[("found", false), ("queued", false)]),
            }
        }
        Request::ApplySkin { uuid } => {
            run_later(1, Later::IpcResolve { uuid });
            ok_flags(&[("queued", true), ("pending", true)])
        }
        _ => error_reply("not a game operation"),
    }
}

/// Offer `event` to every subscriber (insertion order); each may cancel or replace the property.
/// A failing listener is logged and skipped (spec01 §6.3); a vanished plugin is dropped.
pub async fn fire_to_subscribers(event: &mut SkinApplyEvent<Uuid>) {
    for plugin in subscribers() {
        let message = apply_event_message(event.player, &event.property, event.cancelled);
        match pumpkin_plugin_api::ipc::send_ipc_message(plugin.clone(), message).await {
            Ok(Ok(reply)) => {
                let (cancelled, property) = parse_apply_event_reply(&reply);
                if cancelled {
                    event.cancelled = true;
                }
                if let Some(p) = property {
                    event.property = p;
                }
            }
            Ok(Err(e)) => warn!("Error while calling event SkinApplyEvent in {plugin}: {e}"),
            Err(()) => {
                debug!("The subscriber {plugin} is gone");
                SUBSCRIBERS.lock().unwrap_or_else(|e| e.into_inner()).retain(|s| *s != plugin);
            }
        }
    }
}

/// `Later::IpcApply`: apply with the sound, like `SkinApplier.applySkin(player, property)`.
pub async fn run_apply(server: &Server, uuid: Uuid, property: SkinProperty) {
    crate::apply::apply_skin(server, uuid, property, true).await;
}

/// `Later::IpcResolve`: `applySkin(player)` resolves the skin of the player first.
pub fn run_resolve(server: &Server, uuid: Uuid) {
    let Some(player) = server.get_player_by_uuid(to_wit(uuid)) else { return };
    let name = player.get_name();
    drop(player);
    crate::jobs::spawn(
        crate::jobs::Kind::IpcApply { uuid },
        crate::jobs::Machine::Login(Box::new(
            skins_core::storage::GetSkinForPlayerMachine::for_property(uuid, name, false, false),
        )),
    );
}
