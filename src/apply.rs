//! Applying a skin (plan D, PARITY D8, feasibility §3-§4, spec01 §7, spec09 §3).
//!
//! `player.set_skin` is the server-side truth: every tab entry the server builds afterwards
//! carries the new value. Entries the clients already hold are refreshed by
//! - a world round trip through the void limbo world (viewers, feasibility §4.1), and
//! - for the player themself a transfer (reconnect), a notice, or (`RESPAWN`, plan 07 W1) their
//!   own tab entry replaced while parked in the limbo world, per `pumpkin.selfRefresh`
//!   (feasibility §3.2).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use pumpkin_plugin_api::java_packets::{CRemovePlayerInfo, ClientboundPacket};
use pumpkin_plugin_api::player::{JavaMinecraftVersion, PlayerSkin, Player};
use pumpkin_plugin_api::wit::pumpkin::plugin::common::GameMode;
use pumpkin_plugin_api::wit::pumpkin::plugin::sounds::SoundCategory;
use pumpkin_plugin_api::world::World;
use pumpkin_plugin_api::Server;
use skins_core::config::SelfRefresh;
use skins_core::event::SkinApplyEvent;
use skins_core::messages::PumpkinMessage;
use skins_core::model::SkinProperty;
use skins_core::packets;
use skins_core::platform::{RefreshPlan, refresh_plan};
use skins_core::refresh::{TRIP_TIMEOUT_TICKS, TransferMark, Trip, TripAction};
use skins_core::utils::{parse_sound, sound_to_minecraft_key};
use tracing::{debug, info, warn};
use uuid::Uuid;

use crate::msg::Target;
use crate::state::{limbo_name, with_core, with_marks};
use crate::tick::{Later, now_tick, run_later};
use crate::util::{to_uuid, to_wit, value_hash};

/// Where the player is parked in the limbo world (a bedrock platform, see `worlds.rs`).
pub const LIMBO_POS: (f64, f64, f64) = (8.5, 100.0, 8.5);

/// A listener of the internal `SkinApplyEvent` (spec01 §6; later exposed over IPC, D11).
pub type ApplyHook = fn(&mut SkinApplyEvent<Uuid>);

static HOOKS: Mutex<Vec<ApplyHook>> = Mutex::new(Vec::new());

/// Register a listener of the internal apply event.
pub fn subscribe(hook: ApplyHook) {
    HOOKS.lock().unwrap_or_else(|e| e.into_inner()).push(hook);
}

/// Run the listeners over `event` (cancel / replace the property).
pub async fn fire_apply_event(event: &mut SkinApplyEvent<Uuid>) {
    let hooks: Vec<ApplyHook> = HOOKS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    for hook in hooks {
        hook(event);
    }
    // Other plugins (D1): subscribers of the IPC API.
    crate::ipc::fire_to_subscribers(event).await;
}

/// `name|dimension`: the unique key of a world (the name alone is shared by the default levels).
#[must_use]
pub fn world_key(world: &World) -> String {
    format!("{}|{}", world.get_name(), world.get_dimension())
}

/// The world with `key`, if it exists.
#[must_use]
pub fn find_world(server: &Server, key: &str) -> Option<World> {
    let (name, dimension) = key.split_once('|')?;
    server
        .get_all_worlds()
        .into_iter()
        .find(|w| w.get_name() == name && w.get_dimension() == dimension)
}

fn default_world(server: &Server) -> Option<World> {
    let worlds = server.get_all_worlds();
    let idx = worlds
        .iter()
        .position(|w| w.get_dimension() == "minecraft:overworld")
        .or(if worlds.is_empty() { None } else { Some(0) })?;
    worlds.into_iter().nth(idx)
}

/// Set the textures property of the player (empty property = the empty skin, spec09 §3.4).
pub fn set_property(player: &Player, property: &SkinProperty) {
    let signature = if property.signature.is_empty() {
        None
    } else {
        Some(property.signature.clone())
    };
    player.set_skin(&PlayerSkin {
        value: property.value.clone(),
        signature,
    });
}

/// `SharedSkinApplier.applySkin(player, property)`: event, `set_skin`, sound, refresh.
///
/// `sound` is `true` for the command/API path and `false` for the join path (spec01 fact 12).
pub async fn apply_skin(server: &Server, uuid: Uuid, property: SkinProperty, sound: bool) {
    let Some(player) = server.get_player_by_uuid(to_wit(uuid)) else {
        return; // not online (spec09 §3.2)
    };
    let mut event = SkinApplyEvent::new(Some(uuid), property);
    fire_apply_event(&mut event).await;
    if event.is_cancelled() {
        info!("APPLY-CANCELLED {uuid}: a SkinApplyEvent listener cancelled the apply");
        return;
    }
    let property = event.property;
    // The dismount protects the round trip; without a Java connection there is none (D15).
    if player.as_java().is_some() {
        dismount(&player, uuid).await;
    }
    set_property(&player, &property);
    info!(
        "APPLY {} value={} signed={}",
        player.get_name(),
        value_hash(&property.value),
        !property.signature.is_empty()
    );
    if sound {
        play_sound(&player);
    }
    drop(player);
    refresh(server, uuid).await;
}

/// `SpigotPassengerUtil` (spec09 §3.7), run before anything else of the apply.
///
/// 1. `server.dismountPlayerOnSkinUpdate`: the player leaves the vehicle; with
///    `server.remountPlayerOnSkinUpdate` they are put back one tick later (here: once the refresh
///    round trip is over), but only if the vehicle still exists (Java's `vehicle.isValid()`).
/// 2. `server.dismountPassengersOnSkinUpdate`: everybody riding the player is removed, never
///    put back (spec09 Q15).
async fn dismount(player: &Player, uuid: Uuid) {
    let Some((dismount_player, remount, dismount_passengers)) = with_core(|c| {
        (
            c.cfg.server.dismount_player_on_skin_update,
            c.cfg.server.remount_player_on_skin_update,
            c.cfg.server.dismount_passengers_on_skin_update,
        )
    }) else {
        return;
    };
    if !dismount_player && !dismount_passengers {
        return;
    }
    let me = player.as_entity();
    if dismount_player && let Some(vehicle) = me.get_vehicle() {
        let vehicle_uuid = to_uuid(vehicle.get_uuid());
        let vehicle_world = world_key(&vehicle.get_world());
        vehicle.remove_passenger(player.as_entity()).await;
        debug!("{} left their vehicle {vehicle_uuid}", player.get_name());
        if remount {
            run_later(
                1,
                Later::Remount { uuid, vehicle: vehicle_uuid, world: vehicle_world, tries: 0 },
            );
        }
    }
    if dismount_passengers {
        let riders = me.get_passengers();
        if !riders.is_empty() {
            debug!("{} dropped {} passengers", player.get_name(), riders.len());
        }
        for rider in riders {
            me.remove_passenger(rider).await;
        }
    }
}

/// `vehicle.addPassenger(player)` after the refresh (spec09 §3.7 step 1, Q15).
async fn remount(server: &Server, uuid: Uuid, vehicle: Uuid, world: &str, tries: u8) {
    // A round trip is still running: the player is parked in the limbo world. Wait (bounded).
    if with_marks(|m| m.trips.contains_key(&uuid)) {
        if tries < 80 {
            run_later(
                2,
                Later::Remount { uuid, vehicle, world: world.to_string(), tries: tries.saturating_add(1) },
            );
        }
        return;
    }
    let Some(player) = server.get_player_by_uuid(to_wit(uuid)) else { return };
    let Some(vehicle_world) = find_world(server, world) else { return };
    // `vehicle.isValid()`: the entity must still exist in its world.
    let found = vehicle_world
        .get_entities()
        .into_iter()
        .find(|e| to_uuid(e.get_uuid()) == vehicle);
    let Some(vehicle_entity) = found else {
        debug!("The vehicle {vehicle} of {} is gone: not remounted", player.get_name());
        return;
    };
    if world_key(&player.get_world()) != world {
        debug!("{} is not in the world of their vehicle: not remounted", player.get_name());
        return;
    }
    vehicle_entity.add_passenger(player.as_entity()).await;
    info!("REMOUNT {} onto {vehicle}", player.get_name());
}

/// Refresh the clients after `set_skin` (D8; the plan is `skins_core::platform::refresh_plan`).
///
/// A Bedrock player is not refreshed (PARITY D15): neither they nor Bedrock viewers can see a
/// `textures` skin, and the round trip that would refresh Java viewers is untried on a Bedrock
/// client. Java viewers get the new skin with the next tab entry (join, world change).
pub async fn refresh(server: &Server, uuid: Uuid) {
    let Some(player) = server.get_player_by_uuid(to_wit(uuid)) else {
        return;
    };
    let has_java = player.as_java().is_some();
    let mode = with_core(|c| c.cfg.pumpkin.self_refresh).unwrap_or(SelfRefresh::Notice);
    match refresh_plan(has_java, mode) {
        RefreshPlan::Nothing => {
            debug!("{}: no Java connection, no refresh", player.get_name());
        }
        RefreshPlan::Transfer => {
            drop(player);
            if !transfer(server, uuid).await {
                start_trip(server, uuid, true).await;
            }
        }
        RefreshPlan::RoundTrip => {
            drop(player);
            start_trip(server, uuid, true).await;
        }
        RefreshPlan::RoundTripWithSelf => {
            // The hand-encoded entry follows protocol 778 only: another client version gets the
            // round trip and the notice, as NOTICE does.
            let notice = !speaks_self_entry(&player);
            if notice {
                debug!("{}: client is not on protocol {}, notice instead of RESPAWN", player.get_name(), packets::PROTOCOL);
            }
            drop(player);
            start_trip(server, uuid, notice).await;
        }
    }
}

/// The Java client speaks the protocol of `skins_core::packets` (26.4, protocol 778).
fn speaks_self_entry(player: &Player) -> bool {
    player.as_java().is_some_and(|j| j.get_version() == JavaMinecraftVersion::V264)
}

/// `RESPAWN` (plan 07 W1): replace the player's own tab entry while they are parked in the limbo
/// world. The client builds a new local player on the Respawn of the way back, and that player
/// reads its skin from the entry it holds then (the old local player keeps the entry it cached).
///
/// v0.2 has no host call for this: `set-skin` only updates the server's fields (`player.wit:1258`),
/// and the typed `c-player-info-update` can neither carry `textures` (its `add-player` reuses the
/// attribute `property` record, `java-packets.wit:1778-1781`) nor be sent (no serializer,
/// `pumpkin-wasm-host/src/generated_packets.rs:1140`). So: a typed REMOVE, then the ADD hand-encoded
/// with the flags of the server's own join ADD and sent with `send-raw-packet` (`player.wit:1497`);
/// both go through the connection's one outgoing queue, in this order. The ADD carries no display
/// name, so a custom tab-list name is set again afterwards.
async fn send_self_entry(player: &Player) -> bool {
    if !speaks_self_entry(player) {
        return false;
    }
    let Some(java) = player.as_java() else {
        return false;
    };
    let skin = player.get_skin();
    let textures = skin.as_ref().map(|s| (s.value.as_str(), s.signature.as_deref()));
    let game_mode = match player.get_gamemode() {
        GameMode::Survival => 0,
        GameMode::Creative => 1,
        GameMode::Adventure => 2,
        GameMode::Spectator => 3,
    };
    let name = player.get_name();
    let payload = match packets::player_info_add(to_uuid(player.get_id()), &name, textures, game_mode) {
        Ok(payload) => payload,
        Err(e) => {
            warn!("Cannot encode the tab entry of {name}: {e}");
            return false;
        }
    };
    java.send_packet(ClientboundPacket::CRemovePlayerInfo(CRemovePlayerInfo {
        players: vec![player.get_id()],
    }))
    .await;
    java.send_raw_packet(packets::PLAYER_INFO_UPDATE_ID, &payload);
    if let Some(tab_name) = player.get_tab_list_name() {
        player.set_tab_list_name(Some(tab_name));
    }
    info!("SELF-ENTRY {name}");
    true
}

/// Warned once per run that no transfer host can be determined.
static WARNED_NO_HOST: AtomicBool = AtomicBool::new(false);
/// Told once per run that `pumpkin.transferPort` is not the port the server listens on.
static NOTED_OTHER_PORT: AtomicBool = AtomicBool::new(false);

fn category(name: &str) -> SoundCategory {
    match name.to_ascii_uppercase().as_str() {
        "MUSIC" => SoundCategory::Music,
        "RECORDS" => SoundCategory::Records,
        "WEATHER" => SoundCategory::Weather,
        "BLOCKS" => SoundCategory::Blocks,
        "HOSTILE" => SoundCategory::Hostile,
        "NEUTRAL" => SoundCategory::Neutral,
        "PLAYERS" => SoundCategory::Players,
        "AMBIENT" => SoundCategory::Ambient,
        "VOICE" => SoundCategory::Voice,
        "UI" => SoundCategory::Ui,
        _ => SoundCategory::Master,
    }
}

/// `SoundUtil.playSound` (spec09 §7.2): the configured sound, to this player only.
pub fn play_sound(player: &Player) {
    let Some((enabled, value)) = with_core(|c| {
        (c.cfg.server.sound.enabled, c.cfg.server.sound.value.clone())
    }) else {
        return;
    };
    if !enabled {
        return;
    }
    match parse_sound(&value) {
        Ok(Some(rec)) => {
            let key = sound_to_minecraft_key(&rec.sound);
            player.play_custom_sound(&key, category(&rec.category), rec.volume, rec.pitch);
        }
        Ok(None) => warn!("Invalid sound value in config: {value}"),
        Err(e) => warn!("Invalid sound value in config: {value} ({e:?})"),
    }
}

// ---------------------------------------------------------------------------------------------
// Self: transfer
// ---------------------------------------------------------------------------------------------

/// `pumpkin.selfRefresh = TRANSFER`: reconnect the player (feasibility §3.2).
///
/// The host is `pumpkin.transferHost`, else the address the client connected with
/// (`JavaPlayer.get-server-address`, the handshake address); the port is `pumpkin.transferPort`,
/// with 0 (the default) the port the server listens on (`server.get-port`, `server.wit:287`; the
/// handshake port is still not exposed, and `player.get-port` is the client's remote port). Returns `false` when the player is not
/// transferred (no usable host, a transfer was done lately): the caller then uses the NOTICE
/// refresh. Players without a Java connection never get here (`refresh_plan`).
pub async fn transfer(server: &Server, uuid: Uuid) -> bool {
    let Some(player) = server.get_player_by_uuid(to_wit(uuid)) else {
        return true; // gone: nothing to refresh
    };
    let Some(java) = player.as_java() else {
        return true; // no Java connection: nothing to refresh (PARITY D15)
    };
    let tick = now_tick();
    // Loop guard: a player transferred lately (the join after it applies the stored skin).
    if with_marks(|m| m.transferred.get(&uuid).is_some_and(|until| *until > tick)) {
        debug!("{} was transferred lately: notice instead of another transfer", player.get_name());
        return false;
    }
    let Some((host_cfg, port)) = with_core(|c| {
        (c.cfg.pumpkin.transfer_host.clone(), c.cfg.pumpkin.transfer_port)
    }) else {
        return true;
    };
    let Some(host) = skins_core::refresh::transfer_host(&host_cfg, &java.get_server_address()) else {
        if !WARNED_NO_HOST.swap(true, Ordering::Relaxed) {
            warn!(
                "No host to transfer players to for the skin refresh: the address a player connected with is unusable. \
                 Set pumpkin.transferHost (and pumpkin.transferPort), or set pumpkin.selfRefresh to NOTICE. \
                 Players get the NOTICE refresh until then."
            );
        }
        return false;
    };
    let own = server.get_port();
    let port = match u16::try_from(port) {
        Ok(0) | Err(_) => own,
        Ok(port) => port,
    };
    // Files written before 1.1.0 hold 25565 (the old default) whether chosen or not: kept, as
    // the port players may reach the server on, with a hint when it is not the server's own.
    if port != own && !NOTED_OTHER_PORT.swap(true, Ordering::Relaxed) {
        info!(
            "pumpkin.transferPort is {port}, this server listens on {own}: players are transferred to {port}. \
             Set it to 0 unless players reach the server on {port} (port forwarding, a proxy)."
        );
    }
    let name = player.get_name();
    with_marks(|m| {
        m.transfers.insert(uuid, TransferMark::new(tick));
        m.transferred.insert(uuid, tick.saturating_add(skins_core::refresh::TRANSFER_GUARD_TICKS));
        m.transfers_done = m.transfers_done.saturating_add(1);
    });
    info!("TRANSFER {name} -> {host}:{port}");
    if !player.transfer(host.clone(), port).await {
        warn!("TRANSFER of {name} was not queued by the server");
    }
    true
}

// ---------------------------------------------------------------------------------------------
// Others: world round trip
// ---------------------------------------------------------------------------------------------

/// Start (or extend) the round trip of `uuid`. `notice` sends the rejoin hint afterwards.
pub async fn start_trip(server: &Server, uuid: Uuid, notice: bool) {
    // A trip is already running: do one more when it ends (the property may have changed
    // after the viewers received the entry).
    let running = with_marks(|m| {
        m.trips.get_mut(&uuid).map(|t| {
            t.again = true;
            t.notice |= notice;
        })
    });
    if running.is_some() {
        return;
    }
    let Some(limbo) = limbo_name() else {
        warn!("No limbo world: the skin of {uuid} is not refreshed for the other players");
        return;
    };
    let Some(player) = server.get_player_by_uuid(to_wit(uuid)) else {
        return;
    };
    if player.as_java().is_none() {
        return; // Bedrock or simulated player: no round trip (PARITY D15)
    }
    let world = player.get_world();
    if world.get_name() == limbo {
        return; // already parked; the join handler sends it home
    }
    if player.get_health() <= 0.0 {
        // Dead players have no entity to refresh: try again shortly (bounded).
        run_later(20, Later::RetryRefresh { uuid, tries: 1 });
        return;
    }
    let key = world_key(&world);
    let pos = player.get_position();
    let (yaw, pitch) = (player.get_yaw(), player.get_pitch());
    drop(world);
    hygiene(server, uuid, &key).await;
    let Some(limbo_world) = server.get_world_by_name(&limbo) else {
        warn!("Limbo world {limbo} does not exist: the skin of {uuid} is not refreshed for the others");
        return;
    };
    let mut trip = Trip::new(key, pos, yaw, pitch);
    trip.notice = notice;
    let generation = trip.generation;
    with_marks(|m| m.trips.insert(uuid, trip));
    run_later(TRIP_TIMEOUT_TICKS, Later::TripTimeout { uuid, generation });
    info!("TRIP {} to limbo", player.get_name());
    player.teleport(LIMBO_POS, Some(0.0), Some(0.0), limbo_world).await;
}

/// Drop stale tab entries of `target` for players in other worlds (feasibility §1.2, §4.1 step 2):
/// the vanilla client ignores a later ADD for a uuid it still holds.
async fn hygiene(server: &Server, target: Uuid, target_world: &str) {
    let players = server.get_all_players();
    for viewer in players {
        if to_uuid(viewer.get_id()) == target {
            continue;
        }
        let Some(java) = viewer.as_java() else {
            continue;
        };
        if world_key(&viewer.get_world()) == target_world {
            continue;
        }
        java.send_packet(ClientboundPacket::CRemovePlayerInfo(CRemovePlayerInfo {
            players: vec![to_wit(target)],
        }))
        .await;
        debug!("hygiene: CRemovePlayerInfo({target}) to {}", viewer.get_name());
    }
}

/// `PlayerChangedWorldEvent`: advance the round trip of the player.
pub fn on_changed_world(server: &Server, player: &Player, to_world: &World) {
    let uuid = to_uuid(player.get_id());
    let Some(limbo) = limbo_name() else { return };
    let to_name = to_world.get_name();
    // Cheap pre-check: no trip, no host calls.
    if with_marks(|m| !m.trips.contains_key(&uuid)) {
        return;
    }
    let arg = if to_name == limbo { limbo.clone() } else { world_key(to_world) };
    let action = with_marks(|m| m.trips.get_mut(&uuid).map(|t| t.on_changed_world(&arg, &limbo)));
    match action {
        Some(TripAction::ReturnToOrigin) => {
            info!("TRIP {} in limbo, returning", player.get_name());
            run_later(1, Later::TripReturn { uuid });
        }
        Some(TripAction::Finish { again, notice }) => {
            with_marks(|m| {
                m.trips.remove(&uuid);
                m.round_trips_done = m.round_trips_done.saturating_add(1);
            });
            info!("TRIP {} done", player.get_name());
            run_later(2, Later::Resend { uuid });
            if notice {
                run_later(3, Later::Notice { uuid });
            }
            if again {
                run_later(4, Later::RetryRefresh { uuid, tries: 0 });
            }
        }
        _ => {}
    }
    let _ = server;
}

/// Teleport the player of a trip back to the remembered position.
async fn return_to_origin(server: &Server, uuid: Uuid, trip: &Trip) {
    let Some(player) = server.get_player_by_uuid(to_wit(uuid)) else {
        return;
    };
    let world = find_world(server, &trip.origin_world).or_else(|| default_world(server));
    let Some(world) = world else {
        warn!("No world to return {} to", player.get_name());
        return;
    };
    player.teleport(trip.pos, Some(trip.yaw), Some(trip.pitch), world).await;
}

/// XP and effects are not resent by the server after a world change (feasibility §3.4; still so
/// on 0.3.0: `teleport_world` sends abilities, held slot and health only,
/// `pumpkin-core/src/entity/player.rs:5290-5320`). Both go through host calls: setting the XP
/// points to their own value makes the server send the XP bar again (`Player::set_experience`
/// resets `last_sent_xp`, `player.rs:6880-6898`), and re-adding an effect sends it.
async fn resend_state(player: &Player) {
    player.set_experience_points(player.get_experience_points()).await;
    for effect in player.get_active_effects() {
        player.add_effect(effect).await;
    }
}

/// Run one piece of delayed work.
pub async fn run_job(server: &Server, job: Later) {
    match job {
        Later::TripReturn { uuid } => {
            let trip = with_marks(|m| m.trips.get(&uuid).cloned());
            if let Some(trip) = trip {
                let respawn = with_core(|c| c.cfg.pumpkin.self_refresh) == Some(SelfRefresh::Respawn);
                if respawn {
                    let player = server.get_player_by_uuid(to_wit(uuid));
                    let in_limbo = player.as_ref().is_some_and(|p| Some(p.get_world().get_name()) == limbo_name());
                    if let Some(player) = player.filter(|_| in_limbo) {
                        send_self_entry(&player).await;
                    }
                }
                return_to_origin(server, uuid, &trip).await;
            }
        }
        Later::TripTimeout { uuid, generation } => {
            let action = with_marks(|m| m.trips.get(&uuid).map(|t| t.on_timeout(generation)));
            if action == Some(TripAction::Rollback) {
                let trip = with_marks(|m| m.trips.remove(&uuid));
                warn!("TRIP of {uuid} timed out: rolling back");
                if let Some(trip) = trip {
                    let in_limbo = server
                        .get_player_by_uuid(to_wit(uuid))
                        .is_some_and(|p| Some(p.get_world().get_name()) == limbo_name());
                    if in_limbo {
                        return_to_origin(server, uuid, &trip).await;
                    }
                }
            }
        }
        Later::CloseGui { uuid, opens } => crate::gui::close_now(server, uuid, opens).await,
        Later::GuiActions { uuid, payloads } => crate::gui::run_actions(server, uuid, &payloads).await,
        Later::ProxyGuiActions { uuid, payloads } => crate::proxy::send_gui_actions(server, uuid, &payloads).await,
        Later::ProxyApply { uuid, property, ack } => crate::proxy::apply(server, uuid, property, ack).await,
        Later::ProxyGiveSkull { uuid, display_name, texture_hash, tries } => {
            crate::proxy::give_skull(server, uuid, display_name, texture_hash, tries).await;
        }
        Later::ProxyOpenGui { uuid, inv } => crate::gui::open_proxy_inventory(server, uuid, *inv).await,
        Later::Resend { uuid } => {
            if let Some(player) = server.get_player_by_uuid(to_wit(uuid)) {
                resend_state(&player).await;
            }
        }
        Later::Notice { uuid } => {
            if let Some(player) = server.get_player_by_uuid(to_wit(uuid)) {
                crate::msg::send_extra(&Target::Player(&player), PumpkinMessage::SelfRefreshNotice, &[]);
            }
        }
        Later::LimboRescue { uuid } => rescue_from_limbo(server, uuid).await,
        Later::OfflineWarning { uuid } => offline_warning(server, uuid).await,
        Later::UpdateCheck => crate::update::scheduled(server),
        Later::OutdatedNotice { uuid } => crate::update::notify_admin(server, uuid).await,
        Later::IpcApply { uuid, property } => crate::ipc::run_apply(server, uuid, property).await,
        Later::IpcResolve { uuid } => crate::ipc::run_resolve(server, uuid),
        Later::Remount { uuid, vehicle, world, tries } => remount(server, uuid, vehicle, &world, tries).await,
        Later::RetryRefresh { uuid, tries } => {
            let alive = server
                .get_player_by_uuid(to_wit(uuid))
                .is_some_and(|p| p.get_health() > 0.0);
            if alive || tries >= 10 {
                if alive {
                    start_trip(server, uuid, false).await;
                }
            } else {
                run_later(20, Later::RetryRefresh { uuid, tries: tries.saturating_add(1) });
            }
        }
    }
}

/// A player standing in the limbo world with no trip (relog during a trip, crash): send them
/// to their remembered position, else the default world spawn (plan D2).
pub async fn rescue_from_limbo(server: &Server, uuid: Uuid) {
    let Some(player) = server.get_player_by_uuid(to_wit(uuid)) else {
        return;
    };
    let in_limbo = Some(player.get_world().get_name()) == limbo_name();
    if !in_limbo {
        return;
    }
    if with_marks(|m| m.trips.contains_key(&uuid)) {
        return; // a live trip brings them back itself
    }
    if let Some(lost) = with_marks(|m| m.lost.remove(&uuid))
        && let Some(world) = find_world(server, &lost.origin_world).or_else(|| default_world(server))
    {
        info!("LIMBO {} sent back to their remembered position", player.get_name());
        player.teleport(lost.pos, Some(lost.yaw), Some(lost.pitch), world).await;
        return;
    }
    let Some(world) = default_world(server) else {
        return;
    };
    let spawn = world.get_spawn_location();
    let pos = (
        f64::from(spawn.pos.x) + 0.5,
        f64::from(spawn.pos.y),
        f64::from(spawn.pos.z) + 0.5,
    );
    info!("LIMBO {} sent to the world spawn", player.get_name());
    player.teleport(pos, Some(spawn.yaw), Some(spawn.pitch), world).await;
}

/// `OfflineModeWarningService.handleConnect` (spec09 §1.11), steps 1 to 5 in order. Proxy mode
/// (step 2) does not exist on Pumpkin (PARITY D12).
async fn offline_warning(server: &Server, uuid: Uuid) {
    if !with_marks(|m| m.pending_warnings.remove(&uuid)) {
        return;
    }
    let enabled = with_core(|c| c.cfg.login.offline_mode_warning_enabled).unwrap_or(false);
    if !enabled {
        return;
    }
    let dismissed = with_core(|c| {
        skins_core::storage::PlayerStorage::is_offline_mode_warning_dismissed(
            &mut c.adapter,
            uuid,
            crate::util::now_secs(),
        )
    })
    .unwrap_or(false);
    if dismissed {
        return;
    }
    if let Some(player) = server.get_player_by_uuid(to_wit(uuid)) {
        crate::msg::send(&Target::Player(&player), skins_core::messages::Message::OfflineModeSkinWarning, &[]);
    }
}
