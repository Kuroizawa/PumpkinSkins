//! The skins GUI on Pumpkin (plan 05 section B, spec08 §5).
//!
//! `skins_core::gui` builds the platform-neutral [`SRInventory`]; this module turns it into a
//! locked 6-row chest window, receives the clicks and runs the resulting actions.
//!
//! What the platform allows (`.reference/pumpkin-master`, checked for this step):
//! - `Gui` with `allow_grab_items = allow_put_items = false` is tamper-proof: shift-click, drag,
//!   number keys, double click and drops never move an item, and the click event still fires.
//! - A plugin cannot close a window (`player.close_handled_screen` exists only in the v0.2 host
//!   API). The window is closed on the client with `CCloseContainer` (the vanilla client ignores
//!   the container id of that packet). The server keeps the screen handler as its current screen
//!   until the client sends its next close packet (deviation, see `docs/port/plans/05-gui.md`
//!   report).
//! - `open_gui` while a window is open closes the old one first and fires `InventoryCloseEvent`
//!   synchronously inside the call, so page changes need no explicit close.
//! - Bedrock players do not get the menu (`refuse_bedrock`, PARITY D15).

use std::collections::HashSet;

use pumpkin_plugin_api::data_components::DataComponent;
use pumpkin_plugin_api::events::{EventData, EventHandler, EventPriority, InventoryClickEvent, InventoryCloseEvent};
use pumpkin_plugin_api::events_wit::{InventoryClickEventData, InventoryCloseEventData};
use pumpkin_plugin_api::gui::Gui;
use pumpkin_plugin_api::java_packets::{CCloseContainer, ClientboundPacket};
use pumpkin_plugin_api::player::Player;
use pumpkin_plugin_api::text::TextComponent;
use pumpkin_plugin_api::{Context, ItemStack, Screen, Server};
use skins_core::commands::perm::PermSet;
use skins_core::commands::run::json_to_component;
use skins_core::commands::{Perm, Sender, can_set_skin_nodes};
use skins_core::commands::skull::skull_profile_component;
use skins_core::gui::{
    GuiEffect, GuiItem, GuiActionPayload, RawClick, RecordingPerms, SRInventory,
    SnapshotPerms, click_action, create_gui_page, handle_actions,
};
use skins_core::storage::{PageType, StorageAdapter, gui_storage_get_page};
use tracing::{debug, warn};
use uuid::Uuid;

use crate::msg::{self, Target};
use crate::state::{with_core, with_locales, with_marks};
use crate::text::to_text_component;
use crate::tick::{Later, run_later};
use crate::util::{now_secs, to_uuid, to_wit};

/// The window of an inventory of `rows` rows (the skins pages use 6; a proxy may send 1 to 6).
const fn screen_for(rows: u8) -> Screen {
    match rows {
        1 => Screen::Generic9x1,
        2 => Screen::Generic9x2,
        3 => Screen::Generic9x3,
        4 => Screen::Generic9x4,
        5 => Screen::Generic9x5,
        _ => Screen::Generic9x6,
    }
}

/// A GUI a player has open: the abstract inventory the clicks are resolved against.
pub struct Open {
    inv: SRInventory,
    /// Opened by the proxy (`openGUI`): the actions of a click go back to the proxy.
    proxy: bool,
}

pub fn register(context: &Context) -> pumpkin_plugin_api::Result<()> {
    // Blocking: the click handler must be able to cancel, and the close handler must run inside
    // `open_gui` (before the new window is registered), not later.
    context.register_event_handler(Click, EventPriority::Normal, true)?;
    context.register_event_handler(Close, EventPriority::Normal, true)?;
    Ok(())
}

/// Plugin unload: forget every open GUI.
pub fn shutdown() {
    with_marks(|m| {
        m.guis.clear();
        m.gui_opens.clear();
    });
}

/// A player left.
pub fn forget(uuid: Uuid) {
    with_marks(|m| {
        m.guis.remove(&uuid);
        m.gui_opens.remove(&uuid);
    });
}

// ---------------------------------------------------------------------------------------------
// Opening
// ---------------------------------------------------------------------------------------------

/// `/skins`: the SELECT page (`GUICommand`, spec08 §1.1 steps 2-4; the chat line is an effect of
/// the command itself).
pub fn open_menu(server: &Server, uuid: Uuid) {
    open_page(server, uuid, 0, PageType::Select);
}

/// `adapter.openGUI(player, createGUIPage(getGUIPage(player, page, type)))`.
pub fn open_page(server: &Server, uuid: Uuid, page: i32, page_type: PageType) {
    let Some(player) = server.get_player_by_uuid(to_wit(uuid)) else {
        debug!("GUI page of {uuid} dropped: the player left");
        return;
    };
    if refuse_bedrock(&player) {
        return;
    }
    let Some(inv) = build_page(&player, uuid, page, page_type) else {
        warn!("The skins GUI could not be built: PumpkinSkins is not initialised");
        return;
    };
    let gui = render(&inv);
    // No lock across the host call: opening over another window fires the close event inside.
    player.open_gui(gui);
    with_marks(|m| {
        let n = m.gui_opens.entry(uuid).or_insert(0);
        *n = *n % 100 + 1;
        m.guis.insert(uuid, Open { inv, proxy: false });
    });
}

/// `openGUI` from the proxy (plan 06 D2): the inventory the proxy built, shown as it is; its clicks
/// are sent back as `guiActionList`.
pub fn open_proxy_inventory(server: &Server, uuid: Uuid, inv: SRInventory) {
    let Some(player) = server.get_player_by_uuid(to_wit(uuid)) else {
        debug!("proxy GUI of {uuid} dropped: the player left");
        return;
    };
    if refuse_bedrock(&player) {
        return;
    }
    let gui = render(&inv);
    player.open_gui(gui);
    with_marks(|m| {
        let n = m.gui_opens.entry(uuid).or_insert(0);
        *n = *n % 100 + 1;
        m.guis.insert(uuid, Open { inv, proxy: true });
    });
}

/// The chest menu is not opened for a Bedrock player (PARITY D15): Pumpkin applies Bedrock
/// inventory actions in `handle_item_stack_request` (`pumpkin-core/src/net/bedrock/play/
/// item_stack_request.rs`), which neither fires `InventoryClickEvent` nor honours the window's
/// `allow_grab_items` / `allow_put_items` (those are checked only on the Java click path,
/// `pumpkin-inventory/src/screen_handler.rs:866`). The menu would not react to clicks and its
/// heads could be taken out. `true` = refused (the player is told).
fn refuse_bedrock(player: &Player) -> bool {
    if player.as_bedrock().is_none() {
        return false;
    }
    debug!("skins GUI not opened for the Bedrock player {}", player.get_name());
    // No locale key exists for this yet: the generic error line carries the reason, like the
    // text of a `SkinsError` (listed in the report of this change).
    msg::send(
        &Target::Player(player),
        skins_core::messages::Message::ErrorGeneric,
        &[skins_core::messages::Placeholder::unparsed(
            "message",
            "The skins menu is not available on Bedrock Edition. Use /skin set <skin> instead.",
        )],
    );
    true
}

/// `GUIStorage.getGUIPage` + `SharedGUI.createGUIPage` with the permission answers of `player`.
///
/// The storage layer asks `canSetSkin` per entry while it holds the core lock, and the host must
/// not be called there: a first pass records which identifiers are asked about, the plugin then
/// resolves their nodes, and a second pass runs against that snapshot.
fn build_page(player: &Player, uuid: Uuid, page: i32, page_type: PageType) -> Option<SRInventory> {
    // Host calls first.
    let name = player.get_name();
    let undo = player.has_permission(&Perm::SkinUndo.node());
    let favourite = player.has_permission(&Perm::SkinFavourite.node());
    let choice = msg::choose(&Target::Player(player));
    let now = now_secs();

    // Pass 1: everything allowed, the asked identifiers are recorded.
    let recording = RecordingPerms::new(undo, favourite);
    let nodes: Vec<String> = with_core(|c| {
        c.adapter.set_now_secs(now);
        with_locales(|repo| {
            let _ = gui_storage_get_page(
                uuid,
                &choice.locale,
                repo,
                &c.cfg,
                &mut c.adapter,
                &c.recommendations,
                &recording,
                page,
                page_type,
                now,
            );
        })?;
        let mut seen = HashSet::new();
        let mut nodes = Vec::new();
        for id in recording.asked() {
            for node in can_set_skin_nodes(&c.cfg, &id) {
                if seen.insert(node.clone()) {
                    nodes.push(node);
                }
            }
        }
        Some(nodes)
    })??;

    // Host calls again, no lock held.
    let mut perms = PermSet::new(false);
    for node in nodes {
        let allowed = player.has_permission(&node);
        perms.insert(node, allowed);
    }

    // Pass 2: the real thing.
    let page = with_core(|c| {
        with_locales(|repo| {
            let snapshot = SnapshotPerms {
                cfg: &c.cfg,
                sender_name: Some(name.as_str()),
                perms: &perms,
                undo,
                favourite,
            };
            let info = gui_storage_get_page(
                uuid,
                &choice.locale,
                repo,
                &c.cfg,
                &mut c.adapter,
                &c.recommendations,
                &snapshot,
                page,
                page_type,
                now,
            );
            let built = create_gui_page(repo, &choice.locale, choice.disable_prefix, &info);
            let logs = c.adapter.take_logs();
            (built, logs)
        })
    })??;
    let (built, logs) = page;
    crate::boot::forward_logs(logs);
    for w in &built.warnings {
        warn!("{w}");
    }
    Some(built.inventory)
}

// ---------------------------------------------------------------------------------------------
// Rendering (spec08 §5.2, §6)
// ---------------------------------------------------------------------------------------------

fn component(json: &str) -> TextComponent {
    to_text_component(&json_to_component(json))
}

/// `BukkitGUI.createItem`.
fn make_item(item: &GuiItem) -> ItemStack {
    let stack = ItemStack::new(item.material.item_key(), 1);
    if let Some(hash) = &item.texture_hash {
        stack.set_component(DataComponent::Profile, &skull_profile_component(hash));
    }
    stack.set_custom_name(Some(component(item.display_name.as_str())));
    if !item.lore.is_empty() {
        stack.set_lore(item.lore.iter().map(|l| component(l.as_str())).collect());
    }
    if item.enchantment_glow {
        // `enchantment_glint_override = true` instead of Bukkit's hidden Lure enchantment.
        stack.set_component(DataComponent::EnchantmentGlintOverride, &[0x01]);
    }
    stack
}

/// `BukkitGUI.createGUI`: the chest window of `inv`, locked against every item movement.
fn render(inv: &SRInventory) -> Gui {
    let gui = Gui::new(screen_for(inv.rows), component(inv.title.as_str()));
    // Both flags are copied at open time: set them before `open_gui`.
    gui.set_allow_grab_items(false);
    gui.set_allow_put_items(false);
    let size = u32::try_from(inv.size()).unwrap_or(0);
    for (slot, item) in &inv.items {
        if let Ok(slot) = u32::try_from(*slot)
            && slot < size
        {
            gui.set_item(slot, make_item(item));
        }
    }
    gui
}

// ---------------------------------------------------------------------------------------------
// Closing
// ---------------------------------------------------------------------------------------------

/// `player.closeInventory()`: there is no host call for it on API v0.1, so the client is told to
/// close its window. The client ignores the id; the guess is the plugin's own open counter.
fn close_gui(player: &Player, uuid: Uuid) {
    let sync_id = with_marks(|m| {
        m.guis.remove(&uuid);
        m.gui_opens.get(&uuid).copied().unwrap_or(1)
    });
    if let Some(java) = player.as_java() {
        java.send_packet(&ClientboundPacket::CCloseContainer(CCloseContainer {
            sync_id: i32::try_from(sync_id).unwrap_or(1),
        }));
    }
    // Without a Java connection there is nothing to send; Bedrock players never get this menu
    // (`refuse_bedrock`).
}

// ---------------------------------------------------------------------------------------------
// Events
// ---------------------------------------------------------------------------------------------

struct Click;
impl EventHandler<InventoryClickEvent> for Click {
    fn handle(&self, _server: Server, mut ev: EventData<InventoryClickEvent>) -> EventData<InventoryClickEvent> {
        click(&mut ev);
        ev
    }
}

/// `InventoryListener.onInventoryClick` + `BukkitGUIHolder.onClick` (spec08 §5.3).
fn click(ev: &mut InventoryClickEventData) {
    let uuid = to_uuid(ev.player.get_id());
    // Cheap exit for everybody who has no skins GUI open.
    let open = with_marks(|m| m.guis.get(&uuid).map(|o| (o.inv.size(), o.inv.rows, o.proxy)));
    let Some((size, rows, proxy)) = open else { return };
    if ev.window_type != Some(screen_for(rows)) {
        return;
    }
    // `ignoreCancelled = true`: another plugin that cancelled first keeps the click.
    if ev.cancelled {
        return;
    }
    // Every click while the GUI is open is cancelled, in the window or in the player inventory.
    ev.cancelled = true;
    let Ok(slot) = usize::try_from(ev.raw_slot) else { return };
    if slot >= size {
        return;
    }
    let kind = raw_click(ev.click_type).event_type();
    let action = with_marks(|m| {
        m.guis
            .get(&uuid)
            .and_then(|o| click_action(&o.inv, slot, kind).cloned())
    });
    let Some(action) = action else { return };
    // `ActionDataCallback.handle`: the actions run afterwards (Java: on the async pool), the
    // window closes at once.
    if !action.payloads.is_empty() {
        if proxy {
            run_later(1, Later::ProxyGuiActions { uuid, payloads: action.payloads });
        } else {
            run_later(1, Later::GuiActions { uuid, payloads: action.payloads });
        }
    }
    if action.close_inventory {
        close_gui(&ev.player, uuid);
    }
}

const fn raw_click(c: pumpkin_plugin_api::common::ClickType) -> RawClick {
    use pumpkin_plugin_api::common::ClickType as C;
    match c {
        C::Left => RawClick::Left,
        C::Right => RawClick::Right,
        C::ShiftLeft => RawClick::ShiftLeft,
        C::ShiftRight => RawClick::ShiftRight,
        C::Middle => RawClick::Middle,
        C::Drop => RawClick::Drop,
        C::ControlDrop => RawClick::ControlDrop,
        C::DoubleClick => RawClick::DoubleClick,
        C::NumberKey => RawClick::NumberKey,
        C::Unknown => RawClick::Unknown,
    }
}

struct Close;
impl EventHandler<InventoryCloseEvent> for Close {
    fn handle(&self, _server: Server, ev: EventData<InventoryCloseEvent>) -> EventData<InventoryCloseEvent> {
        close_event(&ev);
        ev
    }
}

/// Any closed window of a player with a skins GUI means the GUI is gone (a new window of ours is
/// registered after `open_gui` returns, so it is never removed by the close of the old one).
fn close_event(ev: &InventoryCloseEventData) {
    let uuid = to_uuid(ev.player.get_id());
    with_marks(|m| m.guis.remove(&uuid));
}

// ---------------------------------------------------------------------------------------------
// Actions (spec08 §5.4)
// ---------------------------------------------------------------------------------------------

/// `GUIActionListener.handle(player, payloads)`: in list order. Commands go through the same
/// dispatcher as typed ones (permission, cooldown, messages).
pub fn run_actions(server: &Server, uuid: Uuid, payloads: &[GuiActionPayload]) {
    let Some(player) = server.get_player_by_uuid(to_wit(uuid)) else {
        debug!("GUI actions of {uuid} dropped: the player left");
        return;
    };
    let name = player.get_name();
    let now = now_secs();
    let effects = with_core(|c| {
        c.adapter.set_now_secs(now);
        let effects = handle_actions(&mut c.adapter, &c.cfg.commands, uuid, payloads, now);
        let logs = c.adapter.take_logs();
        (effects, logs)
    });
    let Some((effects, logs)) = effects else { return };
    crate::boot::forward_logs(logs);
    for effect in effects {
        match effect {
            GuiEffect::OpenPage { page, page_type } => open_page(server, uuid, page, page_type),
            GuiEffect::Command { root, line } => {
                let sender = Sender::Player { uuid, name: name.clone() };
                let has = |p: Perm| player.has_permission(&p.node());
                crate::commands::run_line(server, root, &line, &sender, &has);
            }
            GuiEffect::Warn(text) => warn!("{text}"),
        }
    }
}
