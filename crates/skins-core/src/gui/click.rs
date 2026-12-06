//! Click handling (spec08 §5.3, §5.4): which click does what, and `GUIActionListener.handle`.

use uuid::Uuid;

use super::model::{ClickEventAction, ClickEventType, GuiActionPayload, SRInventory};
use crate::config::CommandsConfig;
use crate::commands::Root;
use crate::model::FavouriteData;
use crate::storage::{PageType, PlayerStorage, StorageAdapter};

/// `BukkitGUIHolder.onClick`: the action bound to `(slot, click)`, if any. Empty slots and
/// clicks without a handler do nothing (they are cancelled by the caller regardless).
#[must_use]
pub fn click_action(inv: &SRInventory, slot: usize, click: ClickEventType) -> Option<&ClickEventAction> {
    inv.items.get(&slot)?.click_handlers.get(&click)
}

/// What a processed payload asks the plugin to do (`GUIActionListener.handle`, spec08 §5.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuiEffect {
    /// `adapter.openGUI(player, createGUIPage(getGUIPage(player, page, type)))`: no message.
    OpenPage { page: i32, page_type: PageType },
    /// `commandManager.execute(player, "<root> <line>")`: the whole command pipeline.
    Command { root: Root, line: String },
    /// A warning for the log.
    Warn(String),
}

/// The text Java logs for an undecodable action.
pub const UNKNOWN_ACTION_WARNING: &str = "Received unknown action payload from server (Make sure the server and proxy are running the same version of SkinsRestorer) https://modrinth.com/plugin/skinsrestorer";

/// `GUIActionListener.handle(player, payloads)`: payloads in list order. Favourite changes are
/// written to the storage here (no permission check, no message, no cooldown: spec08 §9
/// quirk 10); the rest is returned in order.
pub fn handle_actions<A: StorageAdapter>(
    adapter: &mut A,
    commands_cfg: &CommandsConfig,
    player: Uuid,
    payloads: &[GuiActionPayload],
    now_secs: i64,
) -> Vec<GuiEffect> {
    let mut out = Vec::new();
    for payload in payloads {
        match payload {
            GuiActionPayload::OpenPage { page, page_type } => {
                out.push(GuiEffect::OpenPage { page: *page, page_type: *page_type });
            }
            GuiActionPayload::ClearSkin => out.push(GuiEffect::Command {
                root: Root::Skin,
                line: "clear".to_string(),
            }),
            GuiActionPayload::SetSkin(id) => out.push(GuiEffect::Command {
                root: Root::Skin,
                line: format!("set \"{}\"", id.identifier),
            }),
            GuiActionPayload::AddFavourite(id) => {
                PlayerStorage::add_favourite(
                    adapter,
                    commands_cfg,
                    player,
                    FavouriteData::of(now_secs, id.clone()),
                    now_secs,
                );
            }
            GuiActionPayload::RemoveFavourite(id) => {
                PlayerStorage::remove_favourite(adapter, player, id);
            }
            GuiActionPayload::Unknown => out.push(GuiEffect::Warn(UNKNOWN_ACTION_WARNING.to_string())),
        }
    }
    out
}
