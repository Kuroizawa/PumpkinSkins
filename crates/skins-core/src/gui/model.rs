//! Data model of the GUI (spec08 §2): platform neutral, no host types.

use std::collections::BTreeMap;

use crate::messages::Message;
use crate::model::{ComponentString, SkinIdentifier};
use crate::storage::PageType;

impl PageType {
    /// Wire id (`PageType.java`, spec08 §2.1).
    #[must_use]
    pub const fn wire_id(self) -> &'static str {
        match self {
            Self::Select => "select",
            Self::Main => "main",
            Self::History => "history",
            Self::Favourites => "favourites",
        }
    }

    /// An unknown wire id decodes to `SELECT` (`PageType.java:36`).
    #[must_use]
    pub fn from_wire_id(id: &str) -> Self {
        match id {
            "main" => Self::Main,
            "history" => Self::History,
            "favourites" => Self::Favourites,
            _ => Self::Select,
        }
    }

    /// The title message of the page type.
    #[must_use]
    pub const fn title_message(self) -> Message {
        match self {
            Self::Select => Message::SkinsmenuTitleSelect,
            Self::Main => Message::SkinsmenuTitleMain,
            Self::History => Message::SkinsmenuTitleHistory,
            Self::Favourites => Message::SkinsmenuTitleFavourites,
        }
    }
}

/// `ClickEventType` (spec08 §2.2). Only `Left` and `ShiftLeft` are ever bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ClickEventType {
    Left,
    Right,
    ShiftLeft,
    Other,
}

impl ClickEventType {
    /// Wire id (lower case).
    #[must_use]
    pub const fn wire_id(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::ShiftLeft => "shift_left",
            Self::Other => "other",
        }
    }

    /// An unknown wire id decodes to `OTHER`.
    #[must_use]
    pub fn from_wire_id(id: &str) -> Self {
        match id {
            "left" => Self::Left,
            "right" => Self::Right,
            "shift_left" => Self::ShiftLeft,
            _ => Self::Other,
        }
    }
}

/// What the host reports for a click (Bukkit's `ClickType`, Pumpkin's `click-type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RawClick {
    Left,
    Right,
    ShiftLeft,
    ShiftRight,
    Middle,
    Drop,
    ControlDrop,
    DoubleClick,
    NumberKey,
    Unknown,
}

impl RawClick {
    /// `BukkitGUIHolder.onClick`: `LEFT`, `RIGHT` and `SHIFT_LEFT` map to themselves, anything
    /// else (`SHIFT_RIGHT`, `MIDDLE`, `NUMBER_KEY`, `DOUBLE_CLICK`, `DROP`, ...) to `OTHER`.
    #[must_use]
    pub const fn event_type(self) -> ClickEventType {
        match self {
            Self::Left => ClickEventType::Left,
            Self::Right => ClickEventType::Right,
            Self::ShiftLeft => ClickEventType::ShiftLeft,
            _ => ClickEventType::Other,
        }
    }
}

/// `SRInventory.MaterialType` (spec08 §2.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MaterialType {
    Dirt,
    Skull,
    Arrow,
    Barrier,
    Bookshelf,
    EnderEye,
    EnchantingTable,
}

impl MaterialType {
    /// Wire id (lower case enum name, spec05 §4.6).
    #[must_use]
    pub const fn wire_id(self) -> &'static str {
        match self {
            Self::Dirt => "dirt",
            Self::Skull => "skull",
            Self::Arrow => "arrow",
            Self::Barrier => "barrier",
            Self::Bookshelf => "bookshelf",
            Self::EnderEye => "ender_eye",
            Self::EnchantingTable => "enchanting_table",
        }
    }

    /// An unknown wire id decodes to `DIRT` (`SRInventory.MaterialType`, spec05 §4.6).
    #[must_use]
    pub fn from_wire_id(id: &str) -> Self {
        match id {
            "skull" => Self::Skull,
            "arrow" => Self::Arrow,
            "barrier" => Self::Barrier,
            "bookshelf" => Self::Bookshelf,
            "ender_eye" => Self::EnderEye,
            "enchanting_table" => Self::EnchantingTable,
            _ => Self::Dirt,
        }
    }

    /// The Minecraft item key (`BukkitGUI.createItem` mapping, spec08 §5.2).
    #[must_use]
    pub const fn item_key(self) -> &'static str {
        match self {
            Self::Dirt => "dirt",
            Self::Skull => "player_head",
            Self::Arrow => "arrow",
            Self::Barrier => "barrier",
            Self::Bookshelf => "bookshelf",
            Self::EnderEye => "ender_eye",
            Self::EnchantingTable => "enchanting_table",
        }
    }
}

/// One action of a click (`GUIActionChannelPayload`, spec08 §2.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuiActionPayload {
    OpenPage { page: i32, page_type: PageType },
    ClearSkin,
    SetSkin(SkinIdentifier),
    AddFavourite(SkinIdentifier),
    RemoveFavourite(SkinIdentifier),
    /// Decode fallback.
    Unknown,
}

/// `SRInventory.ClickEventAction`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClickEventAction {
    pub payloads: Vec<GuiActionPayload>,
    pub close_inventory: bool,
}

impl ClickEventAction {
    /// The convenience constructor with a single payload.
    #[must_use]
    pub fn single(payload: GuiActionPayload, close_inventory: bool) -> Self {
        Self { payloads: vec![payload], close_inventory }
    }
}

/// `SRInventory.Item`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuiItem {
    pub material: MaterialType,
    pub display_name: ComponentString,
    pub lore: Vec<ComponentString>,
    pub texture_hash: Option<String>,
    pub enchantment_glow: bool,
    pub click_handlers: BTreeMap<ClickEventType, ClickEventAction>,
}

/// `SRInventory`: rows, title and slot -> item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SRInventory {
    pub rows: u8,
    pub title: ComponentString,
    pub items: BTreeMap<usize, GuiItem>,
}

impl SRInventory {
    /// Number of slots.
    #[must_use]
    pub fn size(&self) -> usize {
        usize::from(self.rows) * 9
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_ids_round_trip_and_unknown_fall_back() {
        for t in [PageType::Select, PageType::Main, PageType::History, PageType::Favourites] {
            assert_eq!(PageType::from_wire_id(t.wire_id()), t);
        }
        assert_eq!(PageType::from_wire_id("nope"), PageType::Select);
        for c in [ClickEventType::Left, ClickEventType::Right, ClickEventType::ShiftLeft, ClickEventType::Other] {
            assert_eq!(ClickEventType::from_wire_id(c.wire_id()), c);
        }
        assert_eq!(ClickEventType::from_wire_id("zzz"), ClickEventType::Other);
    }

    #[test]
    fn host_clicks_map_like_bukkit_gui_holder() {
        assert_eq!(RawClick::Left.event_type(), ClickEventType::Left);
        assert_eq!(RawClick::Right.event_type(), ClickEventType::Right);
        assert_eq!(RawClick::ShiftLeft.event_type(), ClickEventType::ShiftLeft);
        for other in [
            RawClick::ShiftRight,
            RawClick::Middle,
            RawClick::Drop,
            RawClick::ControlDrop,
            RawClick::DoubleClick,
            RawClick::NumberKey,
            RawClick::Unknown,
        ] {
            assert_eq!(other.event_type(), ClickEventType::Other);
        }
    }
}
