//! The skins GUI without the host (plan 05 section A, spec08).
//!
//! - [`model`]: `SRInventory`, items, click types and action payloads (spec08 §2).
//! - [`layout`]: `SharedGUI.createGUIPage` (spec08 §4).
//! - [`click`]: click lookup and `GUIActionListener.handle` (spec08 §5.3-§5.4).
//! - [`perms`]: the permission checkers used while a page is assembled.
//!
//! Page assembly itself (`GUIStorage.getGUIPage`, spec08 §3) lives in
//! [`crate::storage::gui_storage`] and is reused unchanged.

pub mod click;
pub mod layout;
pub mod model;
pub mod perms;

#[cfg(test)]
mod tests;

pub use click::{GuiEffect, click_action, handle_actions};
pub use layout::{GuiPage, create_gui_page};
pub use model::{
    ClickEventAction, ClickEventType, GuiActionPayload, GuiItem, MaterialType, RawClick,
    SRInventory,
};
pub use perms::{RecordingPerms, SnapshotPerms};
