//! `SharedGUI.createGUIPage` (spec08 §4): slot numbers, filler, navigation, titles.

use std::collections::BTreeMap;

use super::model::{ClickEventAction, ClickEventType, GuiActionPayload, GuiItem, MaterialType, SRInventory};
use crate::messages::{LocaleRepository, Message, Placeholder, render_message_required};
use crate::model::ComponentString;
use crate::storage::{PageInfo, PageType, component_to_json_string};
use crate::utils::LocaleTag;

/// `SharedGUI.HEAD_COUNT_PER_PAGE`.
pub const HEAD_COUNT_PER_PAGE: usize = 9 * 4;
/// Slot of the previous / back button.
pub const SLOT_PREVIOUS: usize = 48;
/// Slot of the remove-skin barrier.
pub const SLOT_CLEAR: usize = 49;
/// Slot of the next button.
pub const SLOT_NEXT: usize = 50;
/// SELECT page buttons.
pub const SLOT_MAIN_BUTTON: usize = 20;
pub const SLOT_HISTORY_BUTTON: usize = 22;
pub const SLOT_FAVOURITES_BUTTON: usize = 24;

/// A built page and the warnings `SharedGUI` logs while building it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuiPage {
    pub inventory: SRInventory,
    pub warnings: Vec<String>,
}

fn button(
    material: MaterialType,
    name: ComponentString,
    action: ClickEventAction,
) -> GuiItem {
    GuiItem {
        material,
        display_name: name,
        lore: Vec::new(),
        texture_hash: None,
        enchantment_glow: false,
        click_handlers: BTreeMap::from([(ClickEventType::Left, action)]),
    }
}

fn open_page(page: i32, page_type: PageType) -> ClickEventAction {
    ClickEventAction::single(GuiActionPayload::OpenPage { page, page_type }, false)
}

/// Build the inventory of `info` for a player with `locale`.
#[must_use]
pub fn create_gui_page(
    locales: &LocaleRepository,
    locale: &LocaleTag,
    disable_prefix: bool,
    info: &PageInfo,
) -> GuiPage {
    let msg = |key: Message, ph: &[Placeholder]| -> ComponentString {
        component_to_json_string(&render_message_required(locales, locale, key, ph, disable_prefix))
    };
    let mut items: BTreeMap<usize, GuiItem> = BTreeMap::new();
    let mut warnings = Vec::new();

    for (count, entry) in info.skin_list.iter().enumerate() {
        if count >= HEAD_COUNT_PER_PAGE {
            warnings.push("SkinsGUI: Skin count is more than 36, skipping...".to_string());
            break;
        }
        let toggle = if entry.is_favourite {
            GuiActionPayload::RemoveFavourite(entry.skin_identifier.clone())
        } else {
            GuiActionPayload::AddFavourite(entry.skin_identifier.clone())
        };
        let handlers = BTreeMap::from([
            (
                ClickEventType::Left,
                ClickEventAction::single(GuiActionPayload::SetSkin(entry.skin_identifier.clone()), true),
            ),
            (
                ClickEventType::ShiftLeft,
                ClickEventAction {
                    payloads: vec![
                        toggle,
                        GuiActionPayload::OpenPage { page: info.page, page_type: info.page_type },
                    ],
                    close_inventory: false,
                },
            ),
        ]);
        items.insert(
            count,
            GuiItem {
                material: MaterialType::Skull,
                display_name: entry.skin_name.clone(),
                lore: entry.lore.clone(),
                texture_hash: Some(entry.texture_hash.clone()),
                enchantment_glow: entry.is_favourite,
                click_handlers: handlers,
            },
        );
    }

    if info.has_previous {
        items.insert(
            SLOT_PREVIOUS,
            button(
                MaterialType::Arrow,
                msg(Message::SkinsmenuPreviousPage, &[]),
                open_page(info.page.saturating_sub(1), info.page_type),
            ),
        );
    } else if info.page_type != PageType::Select {
        items.insert(
            SLOT_PREVIOUS,
            button(
                MaterialType::Arrow,
                msg(Message::SkinsmenuBackSelectButton, &[]),
                open_page(0, PageType::Select),
            ),
        );
    }

    items.insert(
        SLOT_CLEAR,
        button(
            MaterialType::Barrier,
            msg(Message::SkinsmenuClearSkin, &[]),
            ClickEventAction::single(GuiActionPayload::ClearSkin, true),
        ),
    );

    if info.has_next {
        items.insert(
            SLOT_NEXT,
            button(
                MaterialType::Arrow,
                msg(Message::SkinsmenuNextPage, &[]),
                open_page(info.page.saturating_add(1), info.page_type),
            ),
        );
    }

    if info.page_type == PageType::Select {
        items.insert(
            SLOT_MAIN_BUTTON,
            button(MaterialType::Bookshelf, msg(Message::SkinsmenuMainButton, &[]), open_page(0, PageType::Main)),
        );
        items.insert(
            SLOT_HISTORY_BUTTON,
            button(MaterialType::EnderEye, msg(Message::SkinsmenuHistoryButton, &[]), open_page(0, PageType::History)),
        );
        items.insert(
            SLOT_FAVOURITES_BUTTON,
            button(
                MaterialType::EnchantingTable,
                msg(Message::SkinsmenuFavouritesButton, &[]),
                open_page(0, PageType::Favourites),
            ),
        );
    }

    let title = msg(
        info.page_type.title_message(),
        &[Placeholder::parsed("page_number", info.page.saturating_add(1).to_string())],
    );
    GuiPage { inventory: SRInventory { rows: 6, title, items }, warnings }
}
