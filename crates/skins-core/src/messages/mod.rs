//! Complete SkinsRestorer message catalogue, 60-locale repository, MiniMessage parser,
//! and parent/prefix rendering pipeline (spec07 §3–§8 and Plan E1–E5).

pub mod component;
pub mod message;
pub mod minimessage;
pub mod renderer;
pub mod repository;

pub use component::{ClickEvent, Color, Component, ComponentContent, HoverEvent, NamedColor, Style};
pub use message::{Message, PumpkinMessage};
pub use minimessage::{Placeholder, PlaceholderValue, parse_minimessage};
pub use renderer::{format_duration_localized, render_message, render_message_required, render_pumpkin_message};
pub use repository::{
    BUNDLED_LOCALES, CustomLoadReport, LocaleError, LocaleRepository, get_translation_locale,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::LocaleTag;

    /// Check that no `<...>` placeholder or MiniMessage tag leaked into plain text,
    /// click values, insertion values, or hover tooltips.
    fn find_leftover_tag(comp: &Component) -> Option<String> {
        if let ComponentContent::Text(s) = &comp.content
            && let Some(tag) = find_angle_tag(s)
        {
            return Some(format!("text: {tag} in {s:?}"));
        }
        if let Some(click) = &comp.style.click_event {
            let val = match click {
                ClickEvent::OpenUrl(s)
                | ClickEvent::RunCommand(s)
                | ClickEvent::SuggestCommand(s)
                | ClickEvent::CopyToClipboard(s)
                | ClickEvent::ChangePage(s) => s,
            };
            if let Some(tag) = find_angle_tag(val) {
                return Some(format!("click: {tag} in {val:?}"));
            }
        }
        if let Some(ins) = &comp.style.insertion
            && let Some(tag) = find_angle_tag(ins)
        {
            return Some(format!("insertion: {tag} in {ins:?}"));
        }
        if let Some(HoverEvent::ShowText(hover)) = &comp.style.hover_event
            && let Some(found) = find_leftover_tag(hover)
        {
            return Some(format!("hover -> {found}"));
        }
        for child in &comp.children {
            if let Some(found) = find_leftover_tag(child) {
                return Some(found);
            }
        }
        None
    }

    fn find_angle_tag(s: &str) -> Option<&str> {
        let bytes = s.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes.get(i) == Some(&b'<') {
                let mut j = i + 1;
                while j < bytes.len() && bytes.get(j) != Some(&b'>') && bytes.get(j) != Some(&b'<')
                {
                    j += 1;
                }
                if bytes.get(j) == Some(&b'>') && j > i + 1 {
                    return s.get(i..=j);
                }
            }
            i += 1;
        }
        None
    }

    /// Placeholders per key matching spec07 §7 and Java call sites.
    fn placeholders_for(msg: Message) -> Vec<Placeholder> {
        let head = Component::empty();
        let skin_comp = Component::text("Notch");
        match msg {
            Message::PrefixFormat | Message::SuccessGeneric | Message::ErrorGeneric => {
                vec![Placeholder::component("message", Component::text("Body"))]
            }
            Message::SuccessSkinChange
            | Message::SuccessSkinClear
            | Message::SuccessUpdatingSkin
            | Message::SuccessSkullGet => vec![Placeholder::component("skin_head", head)],
            Message::SuccessSkinChangeOther
            | Message::SuccessSkinClearOther
            | Message::SuccessUpdatingSkinOther
            | Message::SuccessSkullGetOther => vec![
                Placeholder::unparsed("name", "Alex"),
                Placeholder::component("skin_head", head),
            ],
            Message::SuccessSkinUndo | Message::SuccessSkinUnfavourite => vec![
                Placeholder::component("skin", skin_comp),
                Placeholder::parsed("timestamp", "01 January 2026"),
                Placeholder::component("skin_head", head),
            ],
            Message::SuccessSkinUndoOther | Message::SuccessSkinUnfavouriteOther => vec![
                Placeholder::unparsed("name", "Alex"),
                Placeholder::component("skin", skin_comp),
                Placeholder::parsed("timestamp", "01 January 2026"),
                Placeholder::component("skin_head", head),
            ],
            Message::SuccessSkinFavourite => vec![
                Placeholder::component("skin", skin_comp),
                Placeholder::component("skin_head", head),
            ],
            Message::SuccessSkinFavouriteOther => vec![
                Placeholder::unparsed("name", "Alex"),
                Placeholder::component("skin", skin_comp),
                Placeholder::component("skin_head", head),
            ],
            Message::SuccessAdminCreatecustom => vec![Placeholder::unparsed("skin", "knight")],
            Message::SuccessAdminSetcustomname => vec![
                Placeholder::unparsed("skin", "knight"),
                Placeholder::component("display_name", Component::text("Knight")),
            ],
            Message::SuccessAdminDrop => vec![
                Placeholder::unparsed("type", "player"),
                Placeholder::unparsed("target", "Steve"),
            ],
            Message::SuccessHistoryLine | Message::SuccessFavouritesLine => vec![
                Placeholder::parsed("timestamp", "01 January 2026"),
                Placeholder::parsed("skin_id", "Notch"),
                Placeholder::component("skin", skin_comp),
                Placeholder::component("skin_head", head),
            ],
            Message::AdmincommandStatusUuidApi | Message::AdmincommandStatusProfileApi => vec![
                Placeholder::unparsed("count", "2"),
                Placeholder::unparsed("total", "2"),
            ],
            Message::AdmincommandStatusSummaryVersion
            | Message::AdmincommandStatusSummaryServer => {
                vec![Placeholder::parsed("version", "15.10.1")]
            }
            Message::AdmincommandStatusSummaryProxymode => {
                vec![Placeholder::unparsed("proxy_mode", "false")]
            }
            Message::AdmincommandStatusSummaryCommit => {
                vec![Placeholder::unparsed("hash", "abc1234")]
            }
            Message::AdmincommandDropPlayerNotFound => {
                vec![Placeholder::unparsed("player", "Steve")]
            }
            Message::AdmincommandDropSkinNotFound
            | Message::AdmincommandInfoHardcodedSkin
            | Message::AdmincommandInfoCustomSkin => {
                vec![Placeholder::unparsed("skin", "knight")]
            }
            Message::AdmincommandInfoPlayer => vec![
                Placeholder::unparsed("uuid", "069a79f4-44e9-4726-a5be-fca90e38aaf5"),
                Placeholder::unparsed("identifier", "Notch"),
                Placeholder::unparsed("variant", "CLASSIC"),
                Placeholder::unparsed("type", "PLAYER"),
            ],
            Message::AdmincommandInfoUrlSkin => vec![
                Placeholder::parsed("url", "https://example.com/skin.png"),
                Placeholder::unparsed("mine_skin_id", "ms123"),
            ],
            Message::AdmincommandInfoPlayerSkin => vec![
                Placeholder::unparsed("skin", "Notch"),
                Placeholder::parsed("timestamp", "01 January 2026"),
                Placeholder::parsed("expires", "02 January 2026"),
            ],
            Message::AdmincommandInfoGeneric => vec![
                Placeholder::parsed("url", "https://textures.minecraft.net/texture/abc"),
                Placeholder::unparsed("variant", "CLASSIC"),
                Placeholder::unparsed("uuid", "069a79f4-44e9-4726-a5be-fca90e38aaf5"),
                Placeholder::unparsed("name", "Notch"),
                Placeholder::parsed("request_time", "01 January 2026"),
            ],
            Message::AdmincommandDumpSuccess | Message::SkinEditMessage => {
                vec![Placeholder::parsed("url", "https://bytebin.lucko.me/abc")]
            }
            Message::CommandServerNotAllowedMessage => {
                vec![Placeholder::unparsed("server", "auth")]
            }
            Message::CommandUnknownPlayer => vec![Placeholder::unparsed("name", "Nobody")],
            Message::InvalidPlayer => vec![Placeholder::unparsed("input", "bad!name")],
            Message::SkinCooldown => vec![Placeholder::parsed("time", "30 seconds")],
            Message::SkinsmenuTitleMain
            | Message::SkinsmenuTitleHistory
            | Message::SkinsmenuTitleFavourites => vec![Placeholder::parsed("page_number", "1")],
            Message::SkinsmenuHistoryLore | Message::SkinsmenuFavouriteSinceLore => {
                vec![Placeholder::parsed("time", "01 January 2026")]
            }
            Message::SkinSearchMessage => vec![Placeholder::unparsed("search", "knight")],
            Message::Outdated => vec![Placeholder::parsed("platform", "Pumpkin")],
            Message::UnsupportedJava => vec![
                Placeholder::parsed("version", "17"),
                Placeholder::parsed("platform", "Pumpkin"),
            ],
            _ => Vec::new(),
        }
    }

    #[test]
    fn bundled_locales_and_message_enum_consistency() {
        assert_eq!(Message::ALL.len(), 190);
        assert_eq!(BUNDLED_LOCALES.len(), 60);

        for msg in Message::ALL {
            assert_eq!(Message::from_key(msg.key()), Some(msg));
        }
        assert_eq!(Message::from_key("skinsrestorer.does_not_exist"), None);

        let repo = LocaleRepository::load_bundled().expect("bundled locales must load and verify");
        assert!(repo.get_raw(&LocaleTag::english(), Message::PrefixFormat).is_some());
    }

    #[test]
    fn every_english_key_renders_without_leftover_tags() {
        let repo = LocaleRepository::load_bundled().expect("bundled locales");
        let en = LocaleTag::english();

        for msg in Message::ALL {
            let phs = placeholders_for(msg);
            let comp = render_message(&repo, &en, msg, &phs, false)
                .unwrap_or_else(|| panic!("English key {} rendered as None", msg.key()));
            if let Some(leftover) = find_leftover_tag(&comp) {
                panic!(
                    "English key {} left unresolved tag: {} (plain={:?})",
                    msg.key(),
                    leftover,
                    comp.to_plain()
                );
            }
        }
    }

    #[test]
    fn four_known_empty_translations_are_suppressed() {
        let repo = LocaleRepository::load_bundled().expect("bundled locales");

        let cases = [
            (LocaleTag::new("az", None), Message::HelpSkullRandom),
            (LocaleTag::new("id", None), Message::SkinSearchMessage),
            (LocaleTag::new("id", None), Message::SkinEditMessage),
            (LocaleTag::new("th", None), Message::HelpSkinSet),
        ];

        for (locale, msg) in cases {
            assert_eq!(
                render_message(&repo, &locale, msg, &placeholders_for(msg), false),
                None,
                "expected {locale} {} to be suppressed",
                msg.key()
            );
            assert_eq!(
                render_message_required(&repo, &locale, msg, &placeholders_for(msg), false),
                Component::empty()
            );
        }
    }

    #[test]
    fn custom_override_wins_and_fallback_order() {
        let mut repo = LocaleRepository::load_bundled().expect("bundled locales");

        // Fallback: de_DE -> de -> en (every translation lacks admincommand_status_summary_version)
        let de_de = LocaleTag::new("de", Some("DE"));
        let summary_de = repo
            .get_raw(&de_de, Message::AdmincommandStatusSummaryVersion)
            .expect("falls back to English");
        let summary_en = repo
            .get_raw(&LocaleTag::english(), Message::AdmincommandStatusSummaryVersion)
            .expect("English exists");
        assert_eq!(summary_de, summary_en);

        // de_AT has its own translation distinct from de_DE/en when present, and falls back to de otherwise
        let de_at = LocaleTag::new("de", Some("AT"));
        assert!(repo.get_raw(&de_at, Message::ErrorNoUndo).is_some());

        // Custom override wins (and unknown key is reported, not fatal)
        let report = repo
            .load_custom_json(
                "locale_de.json",
                r#"{
                    "skinsrestorer.error_no_undo": "Custom German undo error",
                    "skinsrestorer.success_skin_clear": "",
                    "skinsrestorer.unknown_extra_key": "ignored"
                }"#,
            )
            .expect("custom load");
        assert_eq!(report.locale, Some(LocaleTag::new("de", None)));
        assert_eq!(report.loaded_count, 2);
        assert_eq!(report.unknown_keys, vec!["skinsrestorer.unknown_extra_key"]);

        let rendered = render_message(&repo, &de_de, Message::ErrorNoUndo, &[], true)
            .expect("custom German message");
        assert_eq!(rendered.to_plain(), "Fehler: Custom German undo error");

        // Custom empty string suppresses the message
        assert_eq!(
            render_message(&repo, &de_de, Message::SuccessSkinClear, &[], false),
            None
        );

        // Non-locale_ custom filename overrides English (spec07 §10 #10)
        repo.load_custom_json(
            "my_overrides.json",
            r#"{"skinsrestorer.skinsmenu_title_select": "<gold>Custom Menu"}"#,
        )
        .expect("non-locale_ file maps to English");
        let title = render_message(
            &repo,
            &LocaleTag::english(),
            Message::SkinsmenuTitleSelect,
            &[],
            false,
        )
        .expect("custom title");
        assert_eq!(title, Component::styled("Custom Menu", Style::named_color(NamedColor::Gold)));

        // Invalid filename locale_a_b_c.json errors
        assert!(repo.load_custom_json("locale_a_b_c.json", "{}").is_err());
    }

    #[test]
    fn hand_written_component_trees_success_error_and_prefixless() {
        let repo = LocaleRepository::load_bundled().expect("bundled locales");
        let en = LocaleTag::english();

        // 1. Success key (spec07 §4.3 worked example): SUCCESS_SKIN_CHANGE with empty skin_head
        let success_with_prefix = render_message(
            &repo,
            &en,
            Message::SuccessSkinChange,
            &[Placeholder::component("skin_head", Component::empty())],
            false,
        )
        .expect("success");

        let expected_success = Component::container(
            Style::named_color(NamedColor::Yellow),
            vec![
                Component::text("["),
                Component::styled("SkinsRestorer", Style::named_color(NamedColor::DarkGreen)),
                Component::text("] "),
                Component::styled(
                    "Your skin changed. ",
                    Style::named_color(NamedColor::DarkGreen),
                ),
            ],
        );
        assert_eq!(success_with_prefix, expected_success);
        assert_eq!(
            success_with_prefix.to_plain(),
            "[SkinsRestorer] Your skin changed. "
        );
        assert_eq!(
            success_with_prefix.to_legacy(),
            "§e[§2SkinsRestorer§e] §2Your skin changed. "
        );

        // With disable_prefix = true: PREFIX_FORMAT is skipped, SUCCESS_GENERIC <dark_green> remains
        let success_no_prefix = render_message(
            &repo,
            &en,
            Message::SuccessSkinChange,
            &[Placeholder::component("skin_head", Component::empty())],
            true,
        )
        .expect("success no prefix");
        assert_eq!(
            success_no_prefix,
            Component::styled(
                "Your skin changed. ",
                Style::named_color(NamedColor::DarkGreen),
            )
        );
        assert_eq!(success_no_prefix.to_legacy(), "§2Your skin changed. ");

        // 2. Error key: ERROR_NO_UNDO -> ERROR_GENERIC -> PREFIX_FORMAT
        let error_with_prefix = render_message(&repo, &en, Message::ErrorNoUndo, &[], false)
            .expect("error");

        let expected_error_body = Component::container(
            Style::named_color(NamedColor::DarkRed),
            vec![
                Component::text("Error"),
                Component::container(
                    Style::named_color(NamedColor::DarkGray),
                    vec![
                        Component::text(": "),
                        Component::styled(
                            "You have no previous skin to restore.",
                            Style::named_color(NamedColor::Red),
                        ),
                    ],
                ),
            ],
        );
        let expected_error = Component::container(
            Style::named_color(NamedColor::Yellow),
            vec![
                Component::text("["),
                Component::styled("SkinsRestorer", Style::named_color(NamedColor::DarkGreen)),
                Component::text("] "),
                expected_error_body.clone(),
            ],
        );
        assert_eq!(error_with_prefix, expected_error);
        assert_eq!(
            error_with_prefix.to_plain(),
            "[SkinsRestorer] Error: You have no previous skin to restore."
        );
        assert_eq!(
            error_with_prefix.to_legacy(),
            "§e[§2SkinsRestorer§e] §4Error§8: §cYou have no previous skin to restore."
        );

        let error_no_prefix =
            render_message(&repo, &en, Message::ErrorNoUndo, &[], true).expect("error no prefix");
        assert_eq!(error_no_prefix, expected_error_body);
        assert_eq!(
            error_no_prefix.to_legacy(),
            "§4Error§8: §cYou have no previous skin to restore."
        );

        // 3. Prefix-less key: SKINSMENU_TITLE_SELECT ("<blue>Menu Select")
        assert!(!Message::SkinsmenuTitleSelect.has_prefix());
        let menu_title = render_message(&repo, &en, Message::SkinsmenuTitleSelect, &[], false)
            .expect("menu title");
        assert_eq!(
            menu_title,
            Component::styled("Select a Menu", Style::named_color(NamedColor::Blue))
        );
        assert_eq!(menu_title.to_legacy(), "§9Select a Menu");

        // 4. Prefix-less interactive key: SUCCESS_HISTORY_LINE
        let history_line = render_message(
            &repo,
            &en,
            Message::SuccessHistoryLine,
            &[
                Placeholder::parsed("timestamp", "01 January 2026"),
                Placeholder::parsed("skin_id", "Notch"),
                Placeholder::component("skin", Component::text("Notch")),
                Placeholder::component("skin_head", Component::empty()),
            ],
            false,
        )
        .expect("history line");

        let expected_tooltip = Component::container(
            Style::named_color(NamedColor::DarkGreen),
            vec![
                Component::text("Click to use "),
                Component::styled("Notch", Style::named_color(NamedColor::Yellow)),
            ],
        );
        let expected_history = Component::container(
            Style::named_color(NamedColor::DarkGreen),
            vec![
                Component::text("- "),
                Component::container(
                    Style {
                        hover_event: Some(HoverEvent::ShowText(Box::new(expected_tooltip))),
                        ..Style::default()
                    },
                    vec![Component::container(
                        Style {
                            click_event: Some(ClickEvent::RunCommand(
                                "/skin set \"Notch\"".to_string(),
                            )),
                            ..Style::default()
                        },
                        vec![Component::styled(
                            "Notch",
                            Style::named_color(NamedColor::Yellow),
                        )],
                    )],
                ),
                Component::text(" from "),
                Component::styled("01 January 2026", Style::named_color(NamedColor::Yellow)),
                Component::text(" "),
            ],
        );
        assert_eq!(history_line, expected_history);
        assert_eq!(history_line.to_plain(), "- Notch from 01 January 2026 ");
    }

    #[test]
    fn minimessage_tags_escapes_autoclose_and_placeholders() {
        // Unparsed never parses MiniMessage tags; Parsed does.
        let c1 = parse_minimessage(
            "<green>Hi <name> and <fmt>",
            &[
                Placeholder::unparsed("name", "<red>Evil"),
                Placeholder::parsed("fmt", "<bold>Good</bold>"),
            ],
        );
        assert_eq!(c1.to_plain(), "Hi <red>Evil and Good");
        assert_eq!(c1.to_legacy(), "§aHi <red>Evil and §lGood");

        // Escape \< keeps literal <
        let c2 = parse_minimessage(r"\<red>not red <red>is red", &[]);
        assert_eq!(c2.to_plain(), "<red>not red is red");
        assert_eq!(c2.to_legacy(), "<red>not red §cis red");

        // Auto-close: closing outer <red> closes inner <bold>
        let c3 = parse_minimessage("<red><bold>rb</red>plain", &[]);
        assert_eq!(c3.to_legacy(), "§c§lrb§rplain");

        // Reset closes all open tags
        let c4 = parse_minimessage("<gold><u>under<reset>plain", &[]);
        assert_eq!(c4.to_legacy(), "§6§nunder§rplain");

        // Hex color downsampling vs legacy_hex
        let c5 = parse_minimessage("<#FF0000>bright", &[]);
        assert_eq!(c5.to_legacy(), "§4bright"); // (255,0,0) is closer to DarkRed (170,0,0) than Red (255,85,85)
        assert_eq!(c5.to_legacy_hex(), "§x§f§f§0§0§0§0bright");

        // Unknown tags stay literal
        let c6 = parse_minimessage("<green><unknown>hi</unknown>", &[]);
        assert_eq!(c6.to_plain(), "<unknown>hi</unknown>");

        // Gradient / rainbow / transition render inner text uncolored
        let c7 = parse_minimessage("<gradient:red:blue>grad</gradient> <rainbow>rb</rainbow>", &[]);
        assert_eq!(c7.to_plain(), "grad rb");
        assert_eq!(c7.to_legacy(), "grad rb");

        // Newline and br
        let c8 = parse_minimessage("a<newline>b<br>c", &[]);
        assert_eq!(c8.to_plain(), "a\nb\nc");

        // Insertion
        let c9 = parse_minimessage("<insertion:'shift-<val>'>click</insertion>", &[Placeholder::unparsed("val", "ok")]);
        assert_eq!(c9.style.insertion.as_deref(), Some("shift-ok"));
        assert_eq!(c9.to_plain(), "click");

        // Localized duration formatting
        let repo = LocaleRepository::load_bundled().expect("bundled");
        let en = LocaleTag::english();
        assert_eq!(format_duration_localized(&repo, &en, 0), "1 second");
        assert_eq!(format_duration_localized(&repo, &en, 65), "1 minute 5 seconds");
        assert_eq!(format_duration_localized(&repo, &en, 2 * 86_400 + 3), "2 days 3 seconds");
    }

    #[test]
    fn pumpkin_self_refresh_notice_renders_and_supports_custom_override() {
        let mut repo = LocaleRepository::load_bundled().expect("bundled");
        let en = LocaleTag::english();

        let rendered = render_pumpkin_message(&repo, &en, PumpkinMessage::SelfRefreshNotice, &[], false)
            .expect("default notice");
        assert!(rendered.to_plain().starts_with("[SkinsRestorer] "));
        assert!(rendered.to_plain().contains("Rejoin"));

        let no_prefix = render_pumpkin_message(&repo, &en, PumpkinMessage::SelfRefreshNotice, &[], true)
            .expect("no prefix notice");
        assert!(!no_prefix.to_plain().starts_with("[SkinsRestorer]"));

        // Custom override via locales/custom/locale_de.json works and is not treated as unknown
        let report = repo
            .load_custom_json(
                "locale_de.json",
                r#"{"pumpkinskins.self_refresh_notice": "<green>Neu verbinden!"}"#,
            )
            .expect("custom override");
        assert_eq!(report.loaded_count, 1);
        assert!(report.unknown_keys.is_empty());

        let de = LocaleTag::new("de", None);
        let de_rendered = render_pumpkin_message(&repo, &de, PumpkinMessage::SelfRefreshNotice, &[], true)
            .expect("de override");
        assert_eq!(de_rendered.to_plain(), "Neu verbinden!");
    }
}
