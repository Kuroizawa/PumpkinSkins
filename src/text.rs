//! Core [`Component`] -> Pumpkin `TextComponent` (plan B4).
//!
//! Colours (named and hex), decorations, click, hover, insertion and children are mapped with the
//! chainable builders. A `PlayerHead` (`<skin_head>`, `advanced.playerHeadChatObjects`) has no
//! builder; it goes through `text-component.from-json` (`text.wit:24`), whose parser reads vanilla's
//! `player` object as `TextContent::PlayerSprite` (`pumpkin-util/src/text/mod.rs:2193-2200` at
//! `0.3.0+26.4-26.70`). Pumpkin sends the object to clients from 26.1 on and the profile's name
//! (none here, so the word `player_sprite`) to older ones (`mod.rs:118-129`).

use pumpkin_plugin_api::common::{NamedColor as WitColor, RgbColor};
use pumpkin_plugin_api::text::TextComponent;
use skins_core::messages::{ClickEvent, Color, Component, ComponentContent, HoverEvent, NamedColor};

const fn named(c: NamedColor) -> WitColor {
    match c {
        NamedColor::Black => WitColor::Black,
        NamedColor::DarkBlue => WitColor::DarkBlue,
        NamedColor::DarkGreen => WitColor::DarkGreen,
        NamedColor::DarkAqua => WitColor::DarkAqua,
        NamedColor::DarkRed => WitColor::DarkRed,
        NamedColor::DarkPurple => WitColor::DarkPurple,
        NamedColor::Gold => WitColor::Gold,
        NamedColor::Gray => WitColor::Gray,
        NamedColor::DarkGray => WitColor::DarkGray,
        NamedColor::Blue => WitColor::Blue,
        NamedColor::Green => WitColor::Green,
        NamedColor::Aqua => WitColor::Aqua,
        NamedColor::Red => WitColor::Red,
        NamedColor::LightPurple => WitColor::LightPurple,
        NamedColor::Yellow => WitColor::Yellow,
        NamedColor::White => WitColor::White,
    }
}

/// Convert a rendered core component into a host text component.
#[must_use]
pub fn to_text_component(component: &Component) -> TextComponent {
    let mut out = match &component.content {
        ComponentContent::Text(s) => TextComponent::text(s),
        ComponentContent::PlayerHead { value, signature } => {
            TextComponent::from_json(&Component::player_head_json(value, signature)).unwrap_or_else(|e| {
                tracing::debug!("head component rejected by the host: {e}");
                TextComponent::text("")
            })
        }
    };
    let style = &component.style;
    if let Some(color) = style.color {
        out = match color {
            Color::Named(n) => out.color_named(named(n)),
            Color::Rgb(r, g, b) => out.color_rgb(RgbColor { r, g, b }),
        };
    }
    if let Some(v) = style.bold {
        out = out.bold(v);
    }
    if let Some(v) = style.italic {
        out = out.italic(v);
    }
    if let Some(v) = style.underlined {
        out = out.underlined(v);
    }
    if let Some(v) = style.strikethrough {
        out = out.strikethrough(v);
    }
    if let Some(v) = style.obfuscated {
        out = out.obfuscated(v);
    }
    if let Some(ins) = &style.insertion {
        out = out.insertion(ins);
    }
    if let Some(click) = &style.click_event {
        out = match click {
            ClickEvent::OpenUrl(v) => out.click_open_url(v),
            ClickEvent::RunCommand(v) => out.click_run_command(v),
            ClickEvent::SuggestCommand(v) => out.click_suggest_command(v),
            ClickEvent::CopyToClipboard(v) => out.click_copy_to_clipboard(v),
            ClickEvent::ChangePage(v) => match v.trim().parse::<u32>() {
                Ok(page) => out.click_change_page(page),
                Err(_) => out,
            },
        };
    }
    if let Some(HoverEvent::ShowText(hover)) = &style.hover_event {
        out = out.hover_show_text(to_text_component(hover));
    }
    for child in &component.children {
        out = out.add_child(to_text_component(child));
    }
    out
}
