//! Pure GUI page assembly (`storage/GUIStorage.java` + `gui/GUIUtils.java`,
//! spec02 §11, spec08 §2–§3, Plan B5).
//!
//! Faithfully reproduces Java's `GUIUtils.getGUIPage` pagination loop, including the
//! page-boundary bug where `currentIndex` is not incremented by `sourceTotal` after a
//! contributing source is consumed (PARITY D10, spec08 §9 Quirk 1).

use uuid::Uuid;

use crate::config::{Config, HEAD_COUNT_PER_PAGE};
use crate::connections::recommendations::RecommendationsState;
use crate::messages::{LocaleRepository, Message, Placeholder, render_message_required};
use crate::model::{ComponentString, SkinIdentifier, get_skin_texture_hash};
use crate::storage::player_storage::PlayerStorage;
use crate::storage::skin_storage::{RECOMMENDATION_PREFIX, SkinStorage};
use crate::storage::{
    StorageAdapter, component_to_json_string, convert_plain_to_json,
};
use crate::utils::{LocaleTag, format_epoch_seconds};

/// Page category for the skins GUI (`PageType.java`, spec08 §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PageType {
    Select,
    Main,
    History,
    Favourites,
}

/// Undecorated GUI skin entry returned by a [`GUIDataSource`] (`GUIUtils.GUIRawSkinEntry`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GUIRawSkinEntry {
    pub skin_identifier: SkinIdentifier,
    pub skin_name: ComponentString,
    pub texture_hash: String,
    pub extra_lore: Vec<ComponentString>,
}

/// Decorated GUI skin entry ready for slot rendering (`PageInfo.GUISkinEntry`, spec08 §3.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GUISkinEntry {
    pub skin_identifier: SkinIdentifier,
    pub skin_name: ComponentString,
    pub texture_hash: String,
    pub lore: Vec<ComponentString>,
    pub is_favourite: bool,
}

/// Assembled page metadata and head entries (`PageInfo.java`, spec08 §3.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageInfo {
    pub page: i32,
    pub page_type: PageType,
    pub has_previous: bool,
    pub has_next: bool,
    pub skin_list: Vec<GUISkinEntry>,
}

/// Permission checks queried while assembling a GUI page (spec08 §3.1, §3.5).
pub trait GUIPermissionChecker {
    /// Mirrors `permissionManager.canSetSkin(player, skinIdentifier.getIdentifier()).isEmpty()`.
    fn can_set_skin(&self, skin_identifier: &str) -> bool;

    /// Mirrors `PermissionRegistry.SKIN_UNDO` (enables the History source).
    fn has_skin_undo(&self) -> bool;

    /// Mirrors `PermissionRegistry.SKIN_FAVOURITE` (enables the Favourites source).
    fn has_skin_favourite(&self) -> bool;
}

/// Simple permission checker permitting every action (convenient for tests/defaults).
#[derive(Debug, Clone, Copy, Default)]
pub struct AllowAllPermissions;

impl GUIPermissionChecker for AllowAllPermissions {
    fn can_set_skin(&self, _skin_identifier: &str) -> bool {
        true
    }

    fn has_skin_undo(&self) -> bool {
        true
    }

    fn has_skin_favourite(&self) -> bool {
        true
    }
}

/// Abstract page data source (`GUIUtils.GUIDataSource`, spec08 §3.1–§3.2).
pub trait GUIDataSource<A: StorageAdapter> {
    fn is_enabled(&self) -> bool;
    fn page_type(&self) -> PageType;
    fn index(&self) -> i32;
    fn get_total_skins(&self, adapter: &mut A) -> usize;
    fn get_gui_skins(&self, adapter: &mut A, offset: usize, limit: usize) -> Vec<GUIRawSkinEntry>;
}

/// Pure implementation of `GUIUtils.getGUIPage` (spec08 §3.2 & §3.5).
///
/// Faithfully reproduces the Java page-boundary bug (spec08 §9 Quirk 1, PARITY D10):
/// after a source contributes entries to a page, `currentIndex` is **not** incremented by
/// `sourceTotal`, matching `GUIUtils.java:56-108`.
#[allow(clippy::too_many_arguments)]
pub fn gui_utils_get_page<A: StorageAdapter, P: GUIPermissionChecker>(
    player_uuid: Uuid,
    locale: &LocaleTag,
    locales: &LocaleRepository,
    config: &Config,
    adapter: &mut A,
    permissions: &P,
    page: i32,
    page_type: PageType,
    sources: &[&dyn GUIDataSource<A>],
    now_secs: i64,
) -> PageInfo {
    let page = page.max(0);
    let page_size = usize::try_from(HEAD_COUNT_PER_PAGE).unwrap_or(36);
    let page_size_isize = isize::try_from(page_size).unwrap_or(36);

    let mut enabled: Vec<&dyn GUIDataSource<A>> = sources
        .iter()
        .copied()
        .filter(|s| s.is_enabled() && s.page_type() == page_type)
        .collect();
    // Stable sort by index ascending; equal indexes preserve argument order.
    enabled.sort_by_key(|s| s.index());

    let offset = usize::try_from(page)
        .unwrap_or(0)
        .saturating_mul(page_size);
    let offset_isize = isize::try_from(offset).unwrap_or(isize::MAX);
    let mut skin_page: Vec<GUISkinEntry> = Vec::new();
    let mut has_next_page = false;
    let mut current_index: isize = 0;

    let disable_prefix = config.messages.disable_prefix;

    for source in enabled {
        let source_total = source.get_total_skins(adapter);
        let current_usize = usize::try_from(current_index.max(0)).unwrap_or(0);
        if current_usize.saturating_add(source_total) <= offset {
            current_index = current_index
                .saturating_add(isize::try_from(source_total).unwrap_or(isize::MAX));
            continue;
        }

        let mut source_offset = offset_isize.saturating_sub(current_index);
        let mut source_limit =
            page_size_isize.saturating_sub(isize::try_from(skin_page.len()).unwrap_or(isize::MAX));
        if source_offset < 0 {
            source_limit = source_limit.saturating_add(source_offset);
            source_offset = 0;
        }

        let off_usize = usize::try_from(source_offset.max(0)).unwrap_or(0);
        let lim_usize = usize::try_from(source_limit.max(0)).unwrap_or(0);
        let raw = source.get_gui_skins(adapter, off_usize, lim_usize);

        for base in &raw {
            let can_set = permissions.can_set_skin(&base.skin_identifier.identifier);
            let texture_hash = if can_set {
                base.texture_hash.clone()
            } else {
                config.gui.not_unlocked_skin.clone()
            };

            let mut lore = Vec::new();
            let favourite_data = if can_set {
                lore.push(component_to_json_string(&render_message_required(
                    locales,
                    locale,
                    Message::SkinsmenuSelectSkin,
                    &[],
                    disable_prefix,
                )));

                let fav = PlayerStorage::get_favourite_data(
                    adapter,
                    &config.commands,
                    player_uuid,
                    &base.skin_identifier,
                    now_secs,
                );

                let fav_toggle_key = if fav.is_some() {
                    Message::SkinsmenuRemoveFavouriteLore
                } else {
                    Message::SkinsmenuSetFavouriteLore
                };
                lore.push(component_to_json_string(&render_message_required(
                    locales,
                    locale,
                    fav_toggle_key,
                    &[],
                    disable_prefix,
                )));

                if let Some(fav_entry) = &fav {
                    let formatted = format_epoch_seconds(
                        &config.messages.date_format,
                        fav_entry.timestamp,
                    )
                    .unwrap_or_else(|_| fav_entry.timestamp.to_string());
                    lore.push(component_to_json_string(&render_message_required(
                        locales,
                        locale,
                        Message::SkinsmenuFavouriteSinceLore,
                        &[Placeholder::unparsed("time", formatted)],
                        disable_prefix,
                    )));
                }

                lore.extend(base.extra_lore.clone());
                fav
            } else {
                lore.push(component_to_json_string(&render_message_required(
                    locales,
                    locale,
                    Message::SkinsmenuNoPermission,
                    &[],
                    disable_prefix,
                )));
                None
            };

            skin_page.push(GUISkinEntry {
                skin_identifier: base.skin_identifier.clone(),
                skin_name: base.skin_name.clone(),
                texture_hash,
                lore,
                is_favourite: favourite_data.is_some(),
            });
        }

        let remaining = source_total.saturating_sub(off_usize);
        if raw.len() < remaining {
            has_next_page = true;
            break;
        }
        // INTENTIONALLY OMITTED (PARITY D10, spec08 §9 Quirk 1):
        // Java `GUIUtils.java:56-108` does not execute `currentIndex += sourceTotal;` here.
    }

    PageInfo {
        page,
        page_type,
        has_previous: page > 0,
        has_next: page < i32::MAX && has_next_page,
        skin_list: skin_page,
    }
}

// --- The 5 concrete GUIStorage sources (spec02 §11, spec08 §3.1) ---

struct CustomSkinsSource<'a> {
    config: &'a Config,
}

impl<A: StorageAdapter> GUIDataSource<A> for CustomSkinsSource<'_> {
    fn is_enabled(&self) -> bool {
        self.config.gui.custom.enabled
    }

    fn page_type(&self) -> PageType {
        PageType::Main
    }

    fn index(&self) -> i32 {
        self.config.gui.custom.index
    }

    fn get_total_skins(&self, adapter: &mut A) -> usize {
        adapter.get_total_custom_skins()
    }

    fn get_gui_skins(&self, adapter: &mut A, offset: usize, limit: usize) -> Vec<GUIRawSkinEntry> {
        adapter.get_custom_gui_skins(offset, limit)
    }
}

struct PlayerSkinsSource<'a> {
    config: &'a Config,
}

impl<A: StorageAdapter> GUIDataSource<A> for PlayerSkinsSource<'_> {
    fn is_enabled(&self) -> bool {
        self.config.gui.players.enabled
    }

    fn page_type(&self) -> PageType {
        PageType::Main
    }

    fn index(&self) -> i32 {
        self.config.gui.players.index
    }

    fn get_total_skins(&self, adapter: &mut A) -> usize {
        adapter.get_total_player_skins()
    }

    fn get_gui_skins(&self, adapter: &mut A, offset: usize, limit: usize) -> Vec<GUIRawSkinEntry> {
        adapter.get_player_gui_skins(offset, limit)
    }
}

struct RecommendationsSource<'a> {
    config: &'a Config,
    recommendations: &'a RecommendationsState,
}

impl<A: StorageAdapter> GUIDataSource<A> for RecommendationsSource<'_> {
    fn is_enabled(&self) -> bool {
        self.config.gui.recommendations.enabled
    }

    fn page_type(&self) -> PageType {
        PageType::Main
    }

    fn index(&self) -> i32 {
        self.config.gui.recommendations.index
    }

    fn get_total_skins(&self, _adapter: &mut A) -> usize {
        self.recommendations
            .get_recommendations_count(&self.config.gui.recommendations)
    }

    fn get_gui_skins(
        &self,
        _adapter: &mut A,
        offset: usize,
        limit: usize,
    ) -> Vec<GUIRawSkinEntry> {
        self.recommendations
            .get_recommendations_offset(offset, limit, &self.config.gui.recommendations)
            .into_iter()
            .filter_map(|info| {
                let hash = get_skin_texture_hash(&info.value).ok()?;
                Some(GUIRawSkinEntry {
                    skin_identifier: SkinIdentifier::of_custom(&format!(
                        "{RECOMMENDATION_PREFIX}{}",
                        info.skin_id
                    )),
                    skin_name: convert_plain_to_json(&info.skin_name),
                    texture_hash: hash,
                    extra_lore: Vec::new(),
                })
            })
            .collect()
    }
}

struct HistorySource<'a> {
    player_uuid: Uuid,
    enabled: bool,
    locale: &'a LocaleTag,
    locales: &'a LocaleRepository,
    config: &'a Config,
    recommendations: &'a RecommendationsState,
    now_secs: i64,
}

impl<A: StorageAdapter> GUIDataSource<A> for HistorySource<'_> {
    fn is_enabled(&self) -> bool {
        self.enabled
    }

    fn page_type(&self) -> PageType {
        PageType::History
    }

    fn index(&self) -> i32 {
        0
    }

    fn get_total_skins(&self, adapter: &mut A) -> usize {
        PlayerStorage::get_history_count(
            adapter,
            &self.config.commands,
            self.player_uuid,
            self.now_secs,
        )
    }

    fn get_gui_skins(&self, adapter: &mut A, offset: usize, limit: usize) -> Vec<GUIRawSkinEntry> {
        let entries = PlayerStorage::get_history_entries(
            adapter,
            &self.config.commands,
            self.player_uuid,
            offset,
            limit,
            self.now_secs,
        );
        let mut out = Vec::new();
        for entry in entries {
            let Some(prop) = SkinStorage::get_skin_data_by_identifier(
                adapter,
                self.recommendations,
                &entry.skin_identifier,
                self.now_secs,
            ) else {
                continue;
            };
            let Ok(hash) = get_skin_texture_hash(&prop.value) else {
                continue;
            };
            let name = SkinStorage::resolve_skin_name(
                adapter,
                self.recommendations,
                &entry.skin_identifier,
                self.now_secs,
            );
            let formatted = format_epoch_seconds(&self.config.messages.date_format, entry.timestamp)
                .unwrap_or_else(|_| entry.timestamp.to_string());
            let history_lore = component_to_json_string(&render_message_required(
                self.locales,
                self.locale,
                Message::SkinsmenuHistoryLore,
                &[Placeholder::parsed("time", formatted)],
                self.config.messages.disable_prefix,
            ));
            out.push(GUIRawSkinEntry {
                skin_identifier: entry.skin_identifier,
                skin_name: name,
                texture_hash: hash,
                extra_lore: vec![history_lore],
            });
        }
        out
    }
}

struct FavouritesSource<'a> {
    player_uuid: Uuid,
    enabled: bool,
    config: &'a Config,
    recommendations: &'a RecommendationsState,
    now_secs: i64,
}

impl<A: StorageAdapter> GUIDataSource<A> for FavouritesSource<'_> {
    fn is_enabled(&self) -> bool {
        self.enabled
    }

    fn page_type(&self) -> PageType {
        PageType::Favourites
    }

    fn index(&self) -> i32 {
        0
    }

    fn get_total_skins(&self, adapter: &mut A) -> usize {
        PlayerStorage::get_favourite_count(
            adapter,
            &self.config.commands,
            self.player_uuid,
            self.now_secs,
        )
    }

    fn get_gui_skins(&self, adapter: &mut A, offset: usize, limit: usize) -> Vec<GUIRawSkinEntry> {
        let entries = PlayerStorage::get_favourite_entries(
            adapter,
            &self.config.commands,
            self.player_uuid,
            offset,
            limit,
            self.now_secs,
        );
        let mut out = Vec::new();
        for entry in entries {
            let Some(prop) = SkinStorage::get_skin_data_by_identifier(
                adapter,
                self.recommendations,
                &entry.skin_identifier,
                self.now_secs,
            ) else {
                continue;
            };
            let Ok(hash) = get_skin_texture_hash(&prop.value) else {
                continue;
            };
            let name = SkinStorage::resolve_skin_name(
                adapter,
                self.recommendations,
                &entry.skin_identifier,
                self.now_secs,
            );
            out.push(GUIRawSkinEntry {
                skin_identifier: entry.skin_identifier,
                skin_name: name,
                texture_hash: hash,
                extra_lore: Vec::new(),
            });
        }
        out
    }
}

/// Assemble a GUI page using all five `GUIStorage` data sources in Java's exact order
/// (`GUIStorage.getGUIPage`, spec02 §11, spec08 §3.1):
/// 1. Custom skins (`MAIN`)
/// 2. Player skins (`MAIN`)
/// 3. Recommendations (`MAIN`)
/// 4. History (`HISTORY`, gated by `SKIN_UNDO`)
/// 5. Favourites (`FAVOURITES`, gated by `SKIN_FAVOURITE`)
#[allow(clippy::too_many_arguments)]
pub fn gui_storage_get_page<A: StorageAdapter, P: GUIPermissionChecker>(
    player_uuid: Uuid,
    locale: &LocaleTag,
    locales: &LocaleRepository,
    config: &Config,
    adapter: &mut A,
    recommendations: &RecommendationsState,
    permissions: &P,
    page: i32,
    page_type: PageType,
    now_secs: i64,
) -> PageInfo {
    let custom = CustomSkinsSource { config };
    let players = PlayerSkinsSource { config };
    let recs = RecommendationsSource {
        config,
        recommendations,
    };
    let history = HistorySource {
        player_uuid,
        enabled: permissions.has_skin_undo(),
        locale,
        locales,
        config,
        recommendations,
        now_secs,
    };
    let favourites = FavouritesSource {
        player_uuid,
        enabled: permissions.has_skin_favourite(),
        config,
        recommendations,
        now_secs,
    };

    let sources: [&dyn GUIDataSource<A>; 5] = [&custom, &players, &recs, &history, &favourites];
    gui_utils_get_page(
        player_uuid,
        locale,
        locales,
        config,
        adapter,
        permissions,
        page,
        page_type,
        &sources,
        now_secs,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connections::recommendations::SkinInfo;
    use crate::model::{FavouriteData, HistoryData, SkinProperty, base64_encode};
    use crate::storage::file_adapter::FileAdapter;
    use crate::storage::fs::MemFs;

    fn sample_prop(hash: &str) -> SkinProperty {
        let json = format!(
            r#"{{"timestamp":1733400000000,"profileId":"069a79f444e94726a5befca90e38aaf5","profileName":"Notch","textures":{{"SKIN":{{"url":"https://textures.minecraft.net/texture/{hash}"}}}}}}"#
        );
        SkinProperty::of(base64_encode(&json), "sig==")
    }

    struct VecSource {
        page_type: PageType,
        index: i32,
        entries: Vec<GUIRawSkinEntry>,
    }

    impl VecSource {
        fn named(prefix: &str, count: usize, index: i32) -> Self {
            let entries = (0..count)
                .map(|i| GUIRawSkinEntry {
                    skin_identifier: SkinIdentifier::of_custom(&format!("{prefix}_{i}")),
                    skin_name: convert_plain_to_json(&format!("{prefix}_{i}")),
                    texture_hash: format!("hash_{prefix}_{i}"),
                    extra_lore: Vec::new(),
                })
                .collect();
            Self {
                page_type: PageType::Main,
                index,
                entries,
            }
        }
    }

    impl<A: StorageAdapter> GUIDataSource<A> for VecSource {
        fn is_enabled(&self) -> bool {
            true
        }

        fn page_type(&self) -> PageType {
            self.page_type
        }

        fn index(&self) -> i32 {
            self.index
        }

        fn get_total_skins(&self, _adapter: &mut A) -> usize {
            self.entries.len()
        }

        fn get_gui_skins(
            &self,
            _adapter: &mut A,
            offset: usize,
            limit: usize,
        ) -> Vec<GUIRawSkinEntry> {
            self.entries
                .iter()
                .skip(offset)
                .take(limit)
                .cloned()
                .collect()
        }
    }

    /// Reproduces spec08 §9 Quirk 1 (PARITY D10, Plan B5) with BOTH exact examples from spec08 §9:
    /// Example A: custom = 10, recommendations = 50, third = 20 on pages 1 and 2.
    /// Example B: custom = 50, recommendations = 30 on pages 1 and 2.
    #[test]
    fn quirk_spec08_1_page_boundary_bug_matches_spec_numbers_exactly() {
        let mut adapter = FileAdapter::open(MemFs::new(), Default::default(), 1_000).unwrap();
        let locales = LocaleRepository::load_bundled().unwrap();
        let locale = LocaleTag::english();
        let config = Config::default();
        let player = Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap();

        // Example A: custom=10, recs=50, third=20
        let custom = VecSource::named("custom", 10, 0);
        let recs = VecSource::named("rec", 50, 1);
        let third = VecSource::named("third", 20, 2);
        let sources_a: [&dyn GUIDataSource<FileAdapter<MemFs>>; 3] = [&custom, &recs, &third];

        // Page 1 (offset 36):
        // - custom skipped (currentIndex = 10)
        // - recs gives [26..50) = 24 entries
        // - currentIndex is STILL 10 -> 10 + 20 <= 36 -> third is SKIPPED ENTIRELY!
        let p1 = gui_utils_get_page(
            player,
            &locale,
            &locales,
            &config,
            &mut adapter,
            &AllowAllPermissions,
            1,
            PageType::Main,
            &sources_a,
            1_000,
        );
        assert_eq!(p1.skin_list.len(), 24);
        assert_eq!(
            p1.skin_list.first().unwrap().skin_identifier,
            SkinIdentifier::of_custom("rec_26")
        );
        assert_eq!(
            p1.skin_list.last().unwrap().skin_identifier,
            SkinIdentifier::of_custom("rec_49")
        );
        assert!(!p1.has_next);

        // Page 2 (offset 72):
        // - custom skipped (currentIndex = 10)
        // - recs skipped (10 + 50 = 60 <= 72 -> currentIndex = 60)
        // - third starts at 72 - 60 = 12, so third_0..third_11 are NEVER SHOWN!
        let p2 = gui_utils_get_page(
            player,
            &locale,
            &locales,
            &config,
            &mut adapter,
            &AllowAllPermissions,
            2,
            PageType::Main,
            &sources_a,
            1_000,
        );
        assert_eq!(p2.skin_list.len(), 8);
        assert_eq!(
            p2.skin_list.first().unwrap().skin_identifier,
            SkinIdentifier::of_custom("third_12")
        );
        assert_eq!(
            p2.skin_list.last().unwrap().skin_identifier,
            SkinIdentifier::of_custom("third_19")
        );

        // Example B: custom=50, recs=30
        let custom50 = VecSource::named("c", 50, 0);
        let recs30 = VecSource::named("r", 30, 1);
        let sources_b: [&dyn GUIDataSource<FileAdapter<MemFs>>; 2] = [&custom50, &recs30];

        // Page 1 (offset 36): custom gives [36..50) = 14 entries; recs sees currentIndex=0 -> 0+30<=36 -> skipped!
        let b1 = gui_utils_get_page(
            player,
            &locale,
            &locales,
            &config,
            &mut adapter,
            &AllowAllPermissions,
            1,
            PageType::Main,
            &sources_b,
            1_000,
        );
        assert_eq!(b1.skin_list.len(), 14);
        assert_eq!(
            b1.skin_list.first().unwrap().skin_identifier,
            SkinIdentifier::of_custom("c_36")
        );
        assert!(!b1.has_next);

        // Page 2 (offset 72): custom skipped (currentIndex=50); recs starts at 72-50 = 22 -> r_0..r_21 never appear!
        let b2 = gui_utils_get_page(
            player,
            &locale,
            &locales,
            &config,
            &mut adapter,
            &AllowAllPermissions,
            2,
            PageType::Main,
            &sources_b,
            1_000,
        );
        assert_eq!(b2.skin_list.len(), 8);
        assert_eq!(
            b2.skin_list.first().unwrap().skin_identifier,
            SkinIdentifier::of_custom("r_22")
        );
    }

    #[test]
    fn quirk_spec08_2_exact_36_boundary_with_file_adapter_yields_37_entries_and_has_next() {
        let mut config = Config::default();
        config.gui.custom.enabled = true;
        config.gui.custom.index = 0;
        config.gui.players.enabled = true;
        config.gui.players.index = 1;
        config.gui.recommendations.enabled = false;

        let mut adapter = FileAdapter::open(MemFs::new(), config.gui.clone(), 1_000).unwrap();
        let prop = sample_prop("aabbcc");
        for i in 0..36 {
            let name = format!("skin_{i:02}");
            SkinStorage::set_custom_skin_data(&mut adapter, &name, prop.clone());
        }
        // Add 2 player skins in the next FileAdapter-backed source
        let u1 = Uuid::parse_str("00000000-0000-0000-0000-000000000001").unwrap();
        let u2 = Uuid::parse_str("00000000-0000-0000-0000-000000000002").unwrap();
        SkinStorage::set_player_skin_data(&mut adapter, u1, "P1", prop.clone(), 1_000);
        SkinStorage::set_player_skin_data(&mut adapter, u2, "P2", prop, 1_000);

        let locales = LocaleRepository::load_bundled().unwrap();
        let recs = RecommendationsState::new();
        let page0 = gui_storage_get_page(
            u1,
            &LocaleTag::english(),
            &locales,
            &config,
            &mut adapter,
            &recs,
            &AllowAllPermissions,
            0,
            PageType::Main,
            1_000,
        );
        // Spec08 §9 Quirk 2: 36 custom skins fill page 0, then players source is asked for (0, 0),
        // FileAdapter returns 1 entry -> 37 entries total & has_next == true!
        assert_eq!(page0.skin_list.len(), 37);
        assert!(page0.has_next);
        assert!(!page0.has_previous);
    }

    #[test]
    fn gui_storage_decorates_locked_favourites_history_and_recommendations() {
        struct Perms;
        impl GUIPermissionChecker for Perms {
            fn can_set_skin(&self, skin_identifier: &str) -> bool {
                skin_identifier != "locked_skin"
            }

            fn has_skin_undo(&self) -> bool {
                true
            }

            fn has_skin_favourite(&self) -> bool {
                true
            }
        }

        let config = Config::default();
        let mut adapter = FileAdapter::open(MemFs::new(), config.gui.clone(), 1_733_400_000).unwrap();
        let prop = sample_prop("deadbeef");
        SkinStorage::set_custom_skin_data(&mut adapter, "allowed_skin", prop.clone());
        SkinStorage::set_custom_skin_data(&mut adapter, "locked_skin", prop.clone());

        let player = Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap();
        PlayerStorage::add_favourite(
            &mut adapter,
            &config.commands,
            player,
            FavouriteData::of(1_733_400_000, SkinIdentifier::of_custom("allowed_skin")),
            1_733_400_000,
        );
        // History with one valid skin and one deleted skin (dropped per Quirk 3)
        PlayerStorage::push_to_history(
            &mut adapter,
            &config.commands,
            player,
            HistoryData::of(1_733_400_010, SkinIdentifier::of_custom("deleted_skin")),
            1_733_400_010,
        );
        PlayerStorage::push_to_history(
            &mut adapter,
            &config.commands,
            player,
            HistoryData::of(1_733_400_020, SkinIdentifier::of_custom("allowed_skin")),
            1_733_400_020,
        );

        let mut recs = RecommendationsState::new();
        recs.set_entries(vec![SkinInfo {
            skin_name: "Vampire".into(),
            skin_id: "vampire".into(),
            value: prop.value,
            signature: prop.signature,
        }]);

        let locales = LocaleRepository::load_bundled().unwrap();
        let main_page = gui_storage_get_page(
            player,
            &LocaleTag::english(),
            &locales,
            &config,
            &mut adapter,
            &recs,
            &Perms,
            0,
            PageType::Main,
            1_733_400_020,
        );
        // 2 custom skins + 1 recommendation (players disabled by default)
        assert_eq!(main_page.skin_list.len(), 3);

        let allowed_entry = main_page
            .skin_list
            .iter()
            .find(|e| e.skin_identifier == SkinIdentifier::of_custom("allowed_skin"))
            .unwrap();
        assert!(allowed_entry.is_favourite);
        assert_eq!(allowed_entry.texture_hash, "deadbeef");
        assert_eq!(allowed_entry.lore.len(), 3); // select + remove fav + fav since

        let locked_entry = main_page
            .skin_list
            .iter()
            .find(|e| e.skin_identifier == SkinIdentifier::of_custom("locked_skin"))
            .unwrap();
        assert!(!locked_entry.is_favourite);
        assert_eq!(locked_entry.texture_hash, config.gui.not_unlocked_skin);
        assert_eq!(locked_entry.lore.len(), 1); // no permission only

        let rec_entry = main_page
            .skin_list
            .iter()
            .find(|e| e.skin_identifier == SkinIdentifier::of_custom("sr-recommendation-vampire"))
            .unwrap();
        assert_eq!(rec_entry.skin_name, convert_plain_to_json("Vampire"));

        // History page: deleted_skin dropped, allowed_skin kept with history extra lore!
        let history_page = gui_storage_get_page(
            player,
            &LocaleTag::english(),
            &locales,
            &config,
            &mut adapter,
            &recs,
            &Perms,
            0,
            PageType::History,
            1_733_400_020,
        );
        assert_eq!(history_page.skin_list.len(), 1);
        assert_eq!(history_page.skin_list[0].lore.len(), 4); // select + remove fav + fav since + history time
        // Spec08 §9 Quirk 3: post-filter count (1) < total (2) -> spurious has_next = true!
        assert!(history_page.has_next);

        // Favourites page
        let fav_page = gui_storage_get_page(
            player,
            &LocaleTag::english(),
            &locales,
            &config,
            &mut adapter,
            &recs,
            &Perms,
            0,
            PageType::Favourites,
            1_733_400_020,
        );
        assert_eq!(fav_page.skin_list.len(), 1);
        assert!(fav_page.skin_list[0].is_favourite);
    }
}
