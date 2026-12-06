//! Layout snapshots, decoration, click paths and the two-pass permission flow (plan 05 A6).

#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use uuid::Uuid;

use super::*;
use crate::commands::perm::{CONSENT_MESSAGE, PermSet, can_set_skin_nodes};
use crate::commands::run::json_to_component;
use crate::commands::{DispatchCtx, Root, Sender, dispatch};
use crate::config::Config;
use crate::connections::recommendations::{RecommendationsState, SkinInfo};
use crate::messages::LocaleRepository;
use crate::model::{FavouriteData, HistoryData, SkinIdentifier, SkinProperty, base64_encode};
use crate::storage::file_adapter::FileAdapter;
use crate::storage::fs::MemFs;
use crate::storage::{PageInfo, PageType, PlayerStorage, SkinStorage, gui_storage_get_page};
use crate::utils::LocaleTag;

const NOW: i64 = 1_733_400_000;

fn player() -> Uuid {
    Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap()
}

fn prop(hash: &str) -> SkinProperty {
    let json = format!(
        r#"{{"timestamp":1733400000000,"profileId":"069a79f444e94726a5befca90e38aaf5","profileName":"Notch","textures":{{"SKIN":{{"url":"https://textures.minecraft.net/texture/{hash}"}}}}}}"#
    );
    SkinProperty::of(base64_encode(&json), "sig==")
}

struct Fixture {
    cfg: Config,
    adapter: FileAdapter<MemFs>,
    recs: RecommendationsState,
    locales: LocaleRepository,
}

impl Fixture {
    fn new(custom: usize) -> Self {
        let cfg = Config::default();
        let mut adapter = FileAdapter::open(MemFs::new(), cfg.gui.clone(), NOW).unwrap();
        for i in 0..custom {
            SkinStorage::set_custom_skin_data(&mut adapter, &format!("skin_{i:03}"), prop(&format!("hash{i:03}")));
        }
        Self { cfg, adapter, recs: RecommendationsState::new(), locales: LocaleRepository::load_bundled().unwrap() }
    }

    fn page(&mut self, page: i32, ty: PageType) -> PageInfo {
        gui_storage_get_page(
            player(),
            &LocaleTag::english(),
            &self.locales,
            &self.cfg,
            &mut self.adapter,
            &self.recs,
            &crate::storage::gui_storage::AllowAllPermissions,
            page,
            ty,
            NOW,
        )
    }

    fn built(&mut self, page: i32, ty: PageType) -> GuiPage {
        let info = self.page(page, ty);
        self.build(&info)
    }

    fn build(&self, info: &PageInfo) -> GuiPage {
        create_gui_page(&self.locales, &LocaleTag::english(), self.cfg.messages.disable_prefix, info)
    }
}

fn plain(c: &crate::model::ComponentString) -> String {
    json_to_component(c.as_str()).to_plain()
}

/// `slot:material:name` of every item, in slot order.
fn snapshot(inv: &SRInventory) -> Vec<String> {
    inv.items
        .iter()
        .map(|(slot, item)| format!("{slot}:{}:{}", item.material.item_key(), plain(&item.display_name)))
        .collect()
}

fn slots(inv: &SRInventory) -> Vec<usize> {
    inv.items.keys().copied().collect()
}

#[test]
fn select_page_has_exactly_the_four_buttons() {
    let mut f = Fixture::new(5);
    let info = f.page(0, PageType::Select);
    assert!(info.skin_list.is_empty());
    let page = f.build(&info);
    assert!(page.warnings.is_empty());
    assert_eq!(page.inventory.rows, 6);
    assert_eq!(page.inventory.size(), 54);
    assert_eq!(plain(&page.inventory.title), "Select a Menu");
    assert_eq!(slots(&page.inventory), vec![20, 22, 24, 49]);
    let snap = snapshot(&page.inventory);
    assert_eq!(snap[0], "20:bookshelf:[ Skins Menu ]");
    assert_eq!(snap[1], "22:ender_eye:[ History Menu ]");
    assert_eq!(snap[2], "24:enchanting_table:[ Favourites Menu ]");
    assert_eq!(snap[3], "49:barrier:[ Remove Skin ]");
    let open = |slot: usize, ty: PageType| {
        click_action(&page.inventory, slot, ClickEventType::Left).cloned().map(|a| (slot, a, ty))
    };
    let (_, a, _) = open(20, PageType::Main).unwrap();
    assert_eq!(a, ClickEventAction::single(GuiActionPayload::OpenPage { page: 0, page_type: PageType::Main }, false));
    let (_, a, _) = open(22, PageType::History).unwrap();
    assert_eq!(a.payloads, vec![GuiActionPayload::OpenPage { page: 0, page_type: PageType::History }]);
    let (_, a, _) = open(24, PageType::Favourites).unwrap();
    assert_eq!(a.payloads, vec![GuiActionPayload::OpenPage { page: 0, page_type: PageType::Favourites }]);
    let (_, clear, _) = open(49, PageType::Select).unwrap();
    assert_eq!(clear, ClickEventAction::single(GuiActionPayload::ClearSkin, true));
}

#[test]
fn first_page_has_back_arrow_and_next() {
    let mut f = Fixture::new(50);
    let info = f.page(0, PageType::Main);
    let page = f.build(&info);
    assert_eq!(plain(&page.inventory.title), "Skins Menu - Page 1");
    let mut want: Vec<usize> = (0..36).collect();
    want.extend([48, 49, 50]);
    assert_eq!(slots(&page.inventory), want);
    for slot in 0..36 {
        assert_eq!(page.inventory.items[&slot].material, MaterialType::Skull, "slot {slot}");
    }
    let snap = snapshot(&page.inventory);
    assert_eq!(snap[36], "48:arrow:« Select Menu «");
    assert_eq!(snap[37], "49:barrier:[ Remove Skin ]");
    assert_eq!(snap[38], "50:arrow:» Next Page »");
    let back = click_action(&page.inventory, 48, ClickEventType::Left).unwrap();
    assert_eq!(back.payloads, vec![GuiActionPayload::OpenPage { page: 0, page_type: PageType::Select }]);
    assert!(!back.close_inventory);
    let next = click_action(&page.inventory, 50, ClickEventType::Left).unwrap();
    assert_eq!(next.payloads, vec![GuiActionPayload::OpenPage { page: 1, page_type: PageType::Main }]);
}

#[test]
fn middle_and_last_pages() {
    let mut f = Fixture::new(100);
    let mid = f.built(1, PageType::Main);
    assert_eq!(plain(&mid.inventory.title), "Skins Menu - Page 2");
    let mut want: Vec<usize> = (0..36).collect();
    want.extend([48, 49, 50]);
    assert_eq!(slots(&mid.inventory), want);
    assert_eq!(snapshot(&mid.inventory)[36], "48:arrow:« Previous Page «");
    let prev = click_action(&mid.inventory, 48, ClickEventType::Left).unwrap();
    assert_eq!(prev.payloads, vec![GuiActionPayload::OpenPage { page: 0, page_type: PageType::Main }]);
    let next = click_action(&mid.inventory, 50, ClickEventType::Left).unwrap();
    assert_eq!(next.payloads, vec![GuiActionPayload::OpenPage { page: 2, page_type: PageType::Main }]);

    // 100 custom skins: page 2 holds the last 28 and has no next arrow
    let last = f.built(2, PageType::Main);
    let mut want: Vec<usize> = (0..28).collect();
    want.extend([48, 49]);
    assert_eq!(slots(&last.inventory), want);
    assert_eq!(plain(&last.inventory.title), "Skins Menu - Page 3");
    // there is no "back to select" button on pages >= 1 (spec08 §4)
    assert!(snapshot(&last.inventory).iter().all(|s| !s.contains("Select Menu")));
}

#[test]
fn empty_pages_of_every_type() {
    let mut f = Fixture::new(0);
    for (ty, title) in [
        (PageType::Main, "Skins Menu - Page 1"),
        (PageType::History, "History Menu - Page 1"),
        (PageType::Favourites, "Favourites Menu - Page 1"),
    ] {
        let page = f.built(0, ty);
        assert_eq!(slots(&page.inventory), vec![48, 49], "{ty:?}");
        assert_eq!(plain(&page.inventory.title), title);
    }
}

#[test]
fn negative_page_is_clamped_to_zero() {
    let mut f = Fixture::new(40);
    let info = f.page(-5, PageType::Main);
    assert_eq!(info.page, 0);
    assert!(!info.has_previous);
    assert_eq!(info.skin_list.len(), 36);
}

#[test]
fn page_arithmetic_for_history_and_favourites() {
    let mut f = Fixture::new(40);
    for i in 0..40 {
        let id = SkinIdentifier::of_custom(&format!("skin_{i:03}"));
        PlayerStorage::add_favourite(&mut f.adapter, &f.cfg.commands, player(), FavouriteData::of(NOW + i, id.clone()), NOW);
        PlayerStorage::push_to_history(&mut f.adapter, &f.cfg.commands, player(), HistoryData::of(NOW + i, id), NOW);
    }
    // favourites: 40 stored, limit 180 -> 36 + 4
    let p0 = f.page(0, PageType::Favourites);
    assert_eq!((p0.skin_list.len(), p0.has_next, p0.has_previous), (36, true, false));
    let p1 = f.page(1, PageType::Favourites);
    assert_eq!((p1.skin_list.len(), p1.has_next, p1.has_previous), (4, false, true));
    assert!(p1.skin_list.iter().all(|e| e.is_favourite));
    // history is capped at commands.maxHistoryLength (36): exactly one page
    let h0 = f.page(0, PageType::History);
    assert_eq!((h0.skin_list.len(), h0.has_next), (36, false));
    let h1 = f.page(1, PageType::History);
    assert!(h1.skin_list.is_empty());
    // the SELECT page has no sources at all
    assert!(f.page(0, PageType::Select).skin_list.is_empty());
    // MAIN is not affected by the favourites
    assert_eq!(f.page(0, PageType::Main).skin_list.len(), 36);
}

#[test]
fn page_boundary_bug_is_kept_in_the_gui_flow() {
    // spec08 §9 quirk 1 (PARITY D10): custom 50, recommendations 30, page 1 holds only the
    // 14 remaining custom skins; the recommendations source is skipped on that page.
    let mut f = Fixture::new(50);
    f.recs.set_entries(
        (0..30)
            .map(|i| {
                let p = prop(&format!("rec{i:02}"));
                SkinInfo { skin_name: format!("Rec {i}"), skin_id: format!("rec{i}"), value: p.value, signature: p.signature }
            })
            .collect(),
    );
    let page1 = f.page(1, PageType::Main);
    assert_eq!(page1.skin_list.len(), 14);
    assert!(page1.skin_list.iter().all(|e| !e.skin_identifier.identifier.starts_with("sr-recommendation-")));
}

#[test]
fn more_than_36_entries_log_the_warning_and_stop() {
    let mut f = Fixture::new(0);
    let mut info = f.page(0, PageType::Main);
    let entry = crate::storage::GUISkinEntry {
        skin_identifier: SkinIdentifier::of_custom("a"),
        skin_name: crate::storage::convert_plain_to_json("a"),
        texture_hash: "h".into(),
        lore: Vec::new(),
        is_favourite: false,
    };
    info.skin_list = vec![entry; 37];
    let page = f.build(&info);
    assert_eq!(page.warnings, vec!["SkinsGUI: Skin count is more than 36, skipping...".to_string()]);
    assert!(!page.inventory.items.contains_key(&36));
    assert!(page.inventory.items.contains_key(&35));
}

#[test]
fn decoration_favourite_glow_lore_and_handlers() {
    let mut f = Fixture::new(3);
    let id1 = SkinIdentifier::of_custom("skin_001");
    PlayerStorage::add_favourite(&mut f.adapter, &f.cfg.commands, player(), FavouriteData::of(NOW, id1.clone()), NOW);
    let info = f.page(0, PageType::Main);
    let page = f.build(&info);

    let plain_lore = |slot: usize| -> Vec<String> {
        page.inventory.items[&slot].lore.iter().map(plain).collect()
    };
    // not a favourite: select + add
    assert_eq!(plain_lore(0), vec!["Click to select this skin", "Shift + click to add to favourites"]);
    assert!(!page.inventory.items[&0].enchantment_glow);
    // favourite: select + remove + since
    let lore1 = plain_lore(1);
    assert_eq!(lore1[0], "Click to select this skin");
    assert_eq!(lore1[1], "Shift + click to remove from favourites");
    assert!(lore1[2].starts_with("Favourite since "), "{lore1:?}");
    assert!(page.inventory.items[&1].enchantment_glow);
    assert_eq!(page.inventory.items[&1].texture_hash.as_deref(), Some("hash001"));

    // handlers: LEFT sets the skin and closes, SHIFT_LEFT toggles and re-opens the page
    let it0 = &page.inventory.items[&0];
    assert_eq!(
        it0.click_handlers[&ClickEventType::Left],
        ClickEventAction::single(GuiActionPayload::SetSkin(SkinIdentifier::of_custom("skin_000")), true)
    );
    assert_eq!(
        it0.click_handlers[&ClickEventType::ShiftLeft],
        ClickEventAction {
            payloads: vec![
                GuiActionPayload::AddFavourite(SkinIdentifier::of_custom("skin_000")),
                GuiActionPayload::OpenPage { page: 0, page_type: PageType::Main },
            ],
            close_inventory: false,
        }
    );
    let it1 = &page.inventory.items[&1];
    assert_eq!(
        it1.click_handlers[&ClickEventType::ShiftLeft].payloads[0],
        GuiActionPayload::RemoveFavourite(id1)
    );
    assert_eq!(it0.click_handlers.len(), 2);
}

#[test]
fn history_entries_carry_the_time_line() {
    let mut f = Fixture::new(2);
    PlayerStorage::push_to_history(
        &mut f.adapter,
        &f.cfg.commands,
        player(),
        HistoryData::of(NOW, SkinIdentifier::of_custom("skin_000")),
        NOW,
    );
    let page = f.built(0, PageType::History);
    let lore: Vec<String> = page.inventory.items[&0].lore.iter().map(plain).collect();
    assert_eq!(lore.len(), 3, "{lore:?}");
    assert!(lore[2].starts_with("Skin from "), "{lore:?}");
}

#[test]
fn locked_entries_show_the_lock_texture_and_one_lore_line() {
    let mut f = Fixture::new(2);
    f.cfg.commands.per_skin_permissions = true;
    f.cfg.commands.per_skin_permissions_consent = CONSENT_MESSAGE.to_string();

    // pass 1: record the identifiers
    let rec = RecordingPerms::new(true, true);
    let _ = gui_storage_get_page(
        player(), &LocaleTag::english(), &f.locales, &f.cfg, &mut f.adapter, &f.recs, &rec, 0, PageType::Main, NOW,
    );
    let asked = rec.asked();
    assert_eq!(asked, vec!["skin_000".to_string(), "skin_001".to_string()]);

    // the plugin resolves the nodes: only skin_001 is granted
    let mut perms = PermSet::new(false);
    for id in &asked {
        for node in can_set_skin_nodes(&f.cfg, id) {
            perms.insert(node.clone(), node == "PumpkinSkins:skin.skin_001");
        }
    }
    let snap = SnapshotPerms { cfg: &f.cfg, sender_name: Some("Steve"), perms: &perms, undo: true, favourite: true };
    let info = gui_storage_get_page(
        player(), &LocaleTag::english(), &f.locales, &f.cfg, &mut f.adapter, &f.recs, &snap, 0, PageType::Main, NOW,
    );
    assert_eq!(info.skin_list.len(), 2);
    let locked = &info.skin_list[0];
    assert_eq!(locked.texture_hash, f.cfg.gui.not_unlocked_skin);
    assert_eq!(locked.lore.len(), 1);
    assert_eq!(plain(&locked.lore[0]), "You do not have permission to use this skin.");
    assert!(!locked.is_favourite);
    let open = &info.skin_list[1];
    assert_eq!(open.texture_hash, "hash001");
    assert_eq!(open.lore.len(), 2);
    // a locked entry still gets the favourite handler (quirk 10)
    let page = f.build(&info);
    assert!(matches!(
        page.inventory.items[&0].click_handlers[&ClickEventType::ShiftLeft].payloads[0],
        GuiActionPayload::AddFavourite(_)
    ));
}

#[test]
fn click_lookup_follows_the_bukkit_holder() {
    let mut f = Fixture::new(1);
    let page = f.built(0, PageType::Main);
    // an empty slot does nothing
    assert!(click_action(&page.inventory, 10, ClickEventType::Left).is_none());
    assert!(click_action(&page.inventory, 53, ClickEventType::Left).is_none());
    // only LEFT and SHIFT_LEFT are bound: right, middle, number key, drop ... are not
    for raw in [RawClick::Right, RawClick::Middle, RawClick::NumberKey, RawClick::Drop, RawClick::DoubleClick, RawClick::ShiftRight] {
        assert!(click_action(&page.inventory, 0, raw.event_type()).is_none(), "{raw:?}");
    }
    assert!(click_action(&page.inventory, 0, RawClick::Left.event_type()).is_some());
    assert!(click_action(&page.inventory, 0, RawClick::ShiftLeft.event_type()).is_some());
    // the barrier only reacts to LEFT
    assert!(click_action(&page.inventory, 49, RawClick::ShiftLeft.event_type()).is_none());
}

#[test]
fn actions_run_in_order_and_reuse_the_storage_rules() {
    let mut f = Fixture::new(2);
    let id = SkinIdentifier::of_custom("skin_000");

    // add + open page: the favourite is stored, the page is re-opened
    let effects = handle_actions(
        &mut f.adapter,
        &f.cfg.commands,
        player(),
        &[
            GuiActionPayload::AddFavourite(id.clone()),
            GuiActionPayload::OpenPage { page: 0, page_type: PageType::Main },
        ],
        NOW,
    );
    assert_eq!(effects, vec![GuiEffect::OpenPage { page: 0, page_type: PageType::Main }]);
    assert!(PlayerStorage::get_favourite_data(&mut f.adapter, &f.cfg.commands, player(), &id, NOW).is_some());

    // adding again is a no-op (no duplicate)
    handle_actions(&mut f.adapter, &f.cfg.commands, player(), &[GuiActionPayload::AddFavourite(id.clone())], NOW + 5);
    assert_eq!(PlayerStorage::get_favourite_count(&mut f.adapter, &f.cfg.commands, player(), NOW), 1);

    // remove
    handle_actions(&mut f.adapter, &f.cfg.commands, player(), &[GuiActionPayload::RemoveFavourite(id.clone())], NOW);
    assert!(PlayerStorage::get_favourite_data(&mut f.adapter, &f.cfg.commands, player(), &id, NOW).is_none());

    // maxFavouriteLength <= 0: the add is a no-op
    f.cfg.commands.max_favourite_length = 0;
    handle_actions(&mut f.adapter, &f.cfg.commands, player(), &[GuiActionPayload::AddFavourite(id.clone())], NOW);
    f.cfg.commands.max_favourite_length = 180;
    assert_eq!(PlayerStorage::get_favourite_count(&mut f.adapter, &f.cfg.commands, player(), NOW), 0);

    // set / clear / unknown
    let effects = handle_actions(
        &mut f.adapter,
        &f.cfg.commands,
        player(),
        &[GuiActionPayload::SetSkin(id), GuiActionPayload::ClearSkin, GuiActionPayload::Unknown],
        NOW,
    );
    assert_eq!(effects.len(), 3);
    assert_eq!(effects[0], GuiEffect::Command { root: Root::Skin, line: "set \"skin_000\"".into() });
    assert_eq!(effects[1], GuiEffect::Command { root: Root::Skin, line: "clear".into() });
    assert!(matches!(&effects[2], GuiEffect::Warn(w) if w.starts_with("Received unknown action payload from server")));
}

#[test]
fn command_lines_dispatch_through_the_real_command_tree() {
    let sender = Sender::Player { uuid: player(), name: "Steve".into() };
    let all: Vec<crate::commands::Perm> = crate::commands::perm::ALL.to_vec();
    let has = |p: crate::commands::Perm| all.contains(&p);
    let ctx = DispatchCtx { sender: &sender, online: &[], has: &has, offline_warning_dismissed: true };
    let mut f = Fixture::new(0);
    let effects = handle_actions(
        &mut f.adapter,
        &f.cfg.commands,
        player(),
        &[
            GuiActionPayload::SetSkin(SkinIdentifier::of_custom("sr-recommendation-space-suit")),
            GuiActionPayload::SetSkin(SkinIdentifier::of_custom("with space")),
            GuiActionPayload::ClearSkin,
        ],
        NOW,
    );
    let GuiEffect::Command { root, line } = &effects[0] else { panic!() };
    let parsed = dispatch(*root, line, &ctx).unwrap();
    assert_eq!(parsed.cmd, crate::commands::Cmd::SkinSet);
    assert_eq!(parsed.args.text("skinName"), Some("sr-recommendation-space-suit"));
    let GuiEffect::Command { root, line } = &effects[1] else { panic!() };
    assert_eq!(dispatch(*root, line, &ctx).unwrap().args.text("skinName"), Some("with space"));
    let GuiEffect::Command { root, line } = &effects[2] else { panic!() };
    assert_eq!(dispatch(*root, line, &ctx).unwrap().cmd, crate::commands::Cmd::SkinClear);
}

#[test]
fn recording_perms_lists_each_identifier_once() {
    let rec = RecordingPerms::new(false, true);
    let c = &rec as &dyn crate::storage::GUIPermissionChecker;
    assert!(c.can_set_skin("a"));
    assert!(c.can_set_skin("b"));
    assert!(c.can_set_skin("a"));
    assert_eq!(rec.asked(), vec!["a".to_string(), "b".to_string()]);
    assert!(!c.has_skin_undo());
    assert!(c.has_skin_favourite());
}

#[test]
fn titles_and_buttons_round_trip_through_the_component_json() {
    let mut f = Fixture::new(0);
    let page = f.built(0, PageType::Select);
    let barrier = json_to_component(page.inventory.items[&49].display_name.as_str());
    // <red><bold>[</bold> <gray>Remove Skin</gray> <bold>]</bold>
    assert_eq!(barrier.to_plain(), "[ Remove Skin ]");
    let title = json_to_component(page.inventory.title.as_str());
    assert_eq!(title.style.color, Some(crate::messages::Color::Named(crate::messages::NamedColor::Blue)));
}
