//! Event handlers (plan E, PARITY D9, feasibility §7).
//!
//! Only cheap events are registered (rule R5): async pre-login, login, join, leave and
//! changed-world. Each handler is O(1) apart from the first step of the login machine, which
//! reads the in-memory storage.

use pumpkin_plugin_api::events::{
    AsyncPlayerPreLoginEvent, EventHandler, EventPriority, PlayerChangedWorldEvent, PlayerJoinEvent,
    PlayerLeaveEvent, PlayerLoginEvent,
};
use pumpkin_plugin_api::events_wit::{
    AsyncPlayerPreLoginEventData, PlayerChangedWorldEventData, PlayerJoinEventData,
    PlayerLeaveEventData, PlayerLoginEventData,
};
use pumpkin_plugin_api::{Context, Server};
use skins_core::refresh::{LoginDecision, LoginPhase};
use skins_core::storage::{GetSkinForPlayerMachine, StorageAdapter};
use tracing::{debug, error, info};
use uuid::Uuid;

use crate::apply;
use crate::jobs::{self, Kind, Machine};
use crate::state::{limbo_name, with_core, with_marks};
use crate::tick::{Later, now_tick, run_later};
use crate::util::{to_uuid, value_hash};

/// Register every handler. Blocking handlers are the ones that change the event.
pub fn register(context: &Context) -> pumpkin_plugin_api::Result<()> {
    context.register_event_handler(PreLogin, EventPriority::Normal, false)?;
    context.register_event_handler(Login, EventPriority::Normal, false)?;
    context.register_event_handler(Join, EventPriority::Normal, true)?;
    context.register_event_handler(Leave, EventPriority::Normal, true)?;
    context.register_event_handler(ChangedWorld, EventPriority::Normal, false)?;
    Ok(())
}

/// E1: start the resolution for a connecting player (never waits).
fn start_resolution(server: &Server, name: &str, uuid: Uuid) {
    let Some(disabled) = with_core(|c| c.cfg.advanced.disable_on_join_skins) else {
        return;
    };
    if disabled {
        return;
    }
    // E4: `isOnlineMode` from the server configuration (WIT `server.is-online-mode`).
    let online = server.is_online_mode();
    // spec09 §2.1 step 1: lazy legacy player migration.
    let migrated = with_core(|c| {
        c.adapter.set_now_secs(crate::util::now_secs());
        c.adapter.migrate_legacy_player(name, uuid)
    });
    if let Some(Err(e)) = migrated {
        error!(
            "There was a bug while migrating a legacy player to the new format, contact us on Discord \
             and provide this error message: {e}"
        );
    }
    let tick = now_tick();
    with_marks(|m| {
        m.login.insert(uuid, LoginPhase::Resolving);
        m.login_ts.insert(uuid, tick);
    });
    let machine = GetSkinForPlayerMachine::for_property(uuid, name, online, false);
    jobs::spawn_now(
        server,
        Kind::Login {
            uuid,
            name: name.to_string(),
        },
        Machine::Login(Box::new(machine)),
    );
}

struct PreLogin;
impl EventHandler<AsyncPlayerPreLoginEvent> for PreLogin {
    fn handle(&self, server: Server, event: AsyncPlayerPreLoginEventData) -> AsyncPlayerPreLoginEventData {
        if event.cancelled {
            return event;
        }
        match Uuid::parse_str(&event.player_uuid) {
            Ok(uuid) => start_resolution(&server, &event.player_name, uuid),
            Err(e) => debug!("pre-login: bad uuid {}: {e}", event.player_uuid),
        }
        event
    }
}

struct Login;
impl EventHandler<PlayerLoginEvent> for Login {
    fn handle(&self, server: Server, event: PlayerLoginEventData) -> PlayerLoginEventData {
        let uuid = to_uuid(event.player.get_id());
        let name = event.player.get_name();
        if event.player.as_java().is_none() {
            // Floodgate rule (spec02 §8.4 step 2): Bedrock players get no Java skin.
            with_marks(|m| {
                m.login.remove(&uuid);
                m.login_ts.remove(&uuid);
            });
            return event;
        }
        let mut phase = with_marks(|m| m.login.remove(&uuid));
        if phase.is_none() && !event.cancelled {
            // The pre-login handler did not run (plugin loaded late): resolve now.
            start_resolution(&server, &name, uuid);
            phase = with_marks(|m| m.login.remove(&uuid));
        }
        let Some(phase) = phase else { return event };
        let (decision, next) = phase.on_login();
        with_marks(|m| m.login.insert(uuid, next));
        match decision {
            LoginDecision::ApplyNow(property) => {
                // E2: before the join broadcast nobody holds a tab entry: no refresh needed.
                apply::set_property(&event.player, &property);
                info!(
                    "LOGIN-APPLY {name} value={} signed={}",
                    value_hash(&property.value),
                    !property.signature.is_empty()
                );
            }
            LoginDecision::Wait => debug!("login of {name}: the skin is still being resolved"),
            LoginDecision::Nothing => {}
        }
        event
    }
}

struct Join;
impl EventHandler<PlayerJoinEvent> for Join {
    fn handle(&self, _server: Server, mut event: PlayerJoinEventData) -> PlayerJoinEventData {
        let uuid = to_uuid(event.player.get_id());
        let hide = with_marks(|m| match m.transfers.get(&uuid) {
            Some(mark) if mark.left => {
                m.transfers.remove(&uuid);
                true
            }
            _ => false,
        });
        if hide {
            event.cancelled = true;
            info!("TRANSFER join message of {} hidden", event.player.get_name());
        }
        let in_limbo = Some(event.player.get_world().get_name()) == limbo_name();
        let lost = with_marks(|m| m.lost.contains_key(&uuid));
        if in_limbo || lost {
            run_later(5, Later::LimboRescue { uuid });
        }
        event
    }
}

struct Leave;
impl EventHandler<PlayerLeaveEvent> for Leave {
    fn handle(&self, _server: Server, mut event: PlayerLeaveEventData) -> PlayerLeaveEventData {
        let uuid = to_uuid(event.player.get_id());
        crate::gui::forget(uuid);
        let hide = with_marks(|m| {
            m.login.remove(&uuid);
            m.login_ts.remove(&uuid);
            if let Some(trip) = m.trips.remove(&uuid) {
                m.lost.insert(uuid, trip);
            }
            match m.transfers.get_mut(&uuid) {
                Some(mark) => {
                    mark.left = true;
                    true
                }
                None => false,
            }
        });
        if hide {
            event.cancelled = true;
            info!("TRANSFER leave message of {} hidden", event.player.get_name());
        }
        event
    }
}

struct ChangedWorld;
impl EventHandler<PlayerChangedWorldEvent> for ChangedWorld {
    fn handle(&self, server: Server, event: PlayerChangedWorldEventData) -> PlayerChangedWorldEventData {
        apply::on_changed_world(&server, &event.player, &event.to_world);
        event
    }
}
