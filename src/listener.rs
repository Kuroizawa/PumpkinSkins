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
    // A backend in proxy mode registers no login listener (`SRServerPlugin.startupPlatform`, spec05 §2.5).
    if !crate::state::is_proxy_mode() {
        context.register_event_handler(PreLogin, EventPriority::Normal, false)?;
        context.register_event_handler(Login, EventPriority::Normal, false)?;
    }
    context.register_event_handler(Join, EventPriority::Normal, true)?;
    context.register_event_handler(Leave, EventPriority::Normal, true)?;
    context.register_event_handler(ChangedWorld, EventPriority::Normal, false)?;
    Ok(())
}

/// `LoginProfileListenerAdapter.handleLogin` steps 2 and 3 (spec09 §2.1): the offline-mode warning
/// is recorded when the login is not cancelled (and also when on-join skins are disabled), and the
/// skin work is skipped when `advanced.disableOnJoinSkins` or (`login.noSkinIfLoginCanceled` and
/// the login is cancelled). `true` = start the skin resolution.
fn login_gate(server: &Server, uuid: Uuid, cancelled: bool) -> bool {
    let Some((disabled, no_skin_if_canceled)) = with_core(|c| {
        (c.cfg.advanced.disable_on_join_skins, c.cfg.login.no_skin_if_login_canceled)
    }) else {
        return false;
    };
    if !cancelled {
        // `hasOnlineProperties` is the server's online mode (WIT `server.is-online-mode`).
        record_login(uuid, server.is_online_mode());
    }
    !(disabled || (no_skin_if_canceled && cancelled))
}

/// `OfflineModeWarningService.recordLogin`: online profiles (and Bedrock players, the Floodgate
/// rule) are never warned.
fn record_login(uuid: Uuid, has_online_properties: bool) {
    with_marks(|m| {
        if has_online_properties {
            m.pending_warnings.remove(&uuid);
        } else {
            m.pending_warnings.insert(uuid);
        }
    });
}

/// E1: start the resolution for a connecting player (never waits).
fn start_resolution(server: &Server, name: &str, uuid: Uuid, is_bedrock: bool) {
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
    let machine = GetSkinForPlayerMachine::for_property(uuid, name, online, is_bedrock);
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
        let _timer = crate::tick::HandlerTimer::start();
        match Uuid::parse_str(&event.player_uuid) {
            Ok(uuid) => {
                if login_gate(&server, uuid, event.cancelled) {
                    start_resolution(&server, &event.player_name, uuid, false);
                }
            }
            Err(e) => debug!("pre-login: bad uuid {}: {e}", event.player_uuid),
        }
        event
    }
}

struct Login;
impl EventHandler<PlayerLoginEvent> for Login {
    fn handle(&self, server: Server, event: PlayerLoginEventData) -> PlayerLoginEventData {
        let _timer = crate::tick::HandlerTimer::start();
        let uuid = to_uuid(event.player.get_id());
        let name = event.player.get_name();
        let is_bedrock = event.player.as_java().is_none();
        if is_bedrock {
            // Floodgate rule (spec02 §8.4 step 2, spec09 §1.11): a Bedrock player never gets the
            // premium/default lookups and no offline-mode warning. The pre-login handler could
            // not know (the event has no platform flag, the Bedrock uuid is a Microsoft id), so
            // its job is stopped here and the Floodgate-style resolution (an explicitly stored
            // skin only) replaces it.
            jobs::cancel_login(uuid);
            with_marks(|m| {
                m.pending_warnings.remove(&uuid);
                m.login.remove(&uuid);
                m.login_ts.remove(&uuid);
            });
            if !login_gate(&server, uuid, event.cancelled) {
                return event;
            }
            with_marks(|m| m.pending_warnings.remove(&uuid));
            start_resolution(&server, &name, uuid, true);
        }
        let mut phase = with_marks(|m| m.login.remove(&uuid));
        if phase.is_none() && !is_bedrock {
            // The pre-login handler did not run (plugin loaded late): resolve now.
            if login_gate(&server, uuid, event.cancelled) {
                start_resolution(&server, &name, uuid, false);
            }
            phase = with_marks(|m| m.login.remove(&uuid));
        }
        let Some(phase) = phase else { return event };
        // A login cancelled by another plugin with `noSkinIfLoginCanceled` does no skin work.
        let skip = event.cancelled
            && with_core(|c| c.cfg.login.no_skin_if_login_canceled).unwrap_or(true);
        if skip {
            debug!("login of {name} was cancelled: no skin work");
            return event;
        }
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
        let _timer = crate::tick::HandlerTimer::start();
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
        // `AdminInfoListenerAdapter.handleConnect` -> `OfflineModeWarningService.handleConnect`
        // (spec09 §2.6, §1.11); the Java code runs it asynchronously, so it is delayed a tick.
        if crate::update::is_outdated() {
            run_later(1, Later::OutdatedNotice { uuid });
        }
        if with_marks(|m| m.pending_warnings.contains(&uuid)) {
            run_later(1, Later::OfflineWarning { uuid });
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
        let _timer = crate::tick::HandlerTimer::start();
        let uuid = to_uuid(event.player.get_id());
        crate::gui::forget(uuid);
        let hide = with_marks(|m| {
            m.pending_warnings.remove(&uuid);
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
        let _timer = crate::tick::HandlerTimer::start();
        apply::on_changed_world(&server, &event.player, &event.to_world);
        event
    }
}
