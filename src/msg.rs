//! Message rendering and delivery (plan B3): locale selection per spec07 §5.4, rendering through
//! the core pipeline (parent chain, prefix), delivery as a Pumpkin text component.

use pumpkin_plugin_api::player::Player;
use skins_core::commands::{HelpText, help_messages};
use skins_core::messages::{
    Component, Message, Placeholder, PumpkinMessage, format_duration_localized, parse_minimessage,
    render_message, render_pumpkin_message,
};
use skins_core::utils::{LocaleTag, parse_locale};
use tracing::info;

use crate::state::{with_core, with_locales};
use crate::text::to_text_component;

/// Who receives a message.
pub enum Target<'a> {
    Console,
    Player(&'a Player),
}

pub struct LocaleChoice {
    pub locale: LocaleTag,
    pub disable_prefix: bool,
}

pub fn choose(target: &Target<'_>) -> LocaleChoice {
    // Host call first (no lock held), then the config snapshot.
    let client_locale = match target {
        Target::Console => None,
        Target::Player(p) => Some(p.get_locale()),
    };
    with_core(|core| {
        let m = &core.cfg.messages;
        let locale = match (target, client_locale) {
            (Target::Console, _) => m.console_locale.clone(),
            (Target::Player(_), Some(raw)) if m.per_issuer_locale => {
                parse_locale(&raw).unwrap_or_else(|| m.locale.clone())
            }
            _ => m.locale.clone(),
        };
        LocaleChoice {
            locale,
            disable_prefix: m.disable_prefix,
        }
    })
    .unwrap_or(LocaleChoice {
        locale: LocaleTag::english(),
        disable_prefix: false,
    })
}

/// Render `key` for `target` (`None` when the template is empty/suppressed or no catalogue).
#[must_use]
pub fn render(target: &Target<'_>, key: Message, placeholders: &[Placeholder]) -> Option<Component> {
    let choice = choose(target);
    with_locales(|repo| render_message(repo, &choice.locale, key, placeholders, choice.disable_prefix))
        .flatten()
}

/// Render a Pumpkin-specific message.
#[must_use]
pub fn render_extra(
    target: &Target<'_>,
    key: PumpkinMessage,
    placeholders: &[Placeholder],
) -> Option<Component> {
    let choice = choose(target);
    with_locales(|repo| {
        render_pumpkin_message(repo, &choice.locale, key, placeholders, choice.disable_prefix)
    })
    .flatten()
}

/// Deliver a rendered component: players get a system message, the console a plain log line.
pub fn deliver(target: &Target<'_>, component: &Component) {
    match target {
        Target::Console => info!("{}", component.to_plain()),
        Target::Player(p) => p.send_system_message(to_text_component(component), false),
    }
}

/// Send a catalogue message (no-op when the message renders to nothing).
pub fn send(target: &Target<'_>, key: Message, placeholders: &[Placeholder]) {
    if let Some(component) = render(target, key, placeholders) {
        deliver(target, &component);
    }
}

/// Send a Pumpkin-specific message.
pub fn send_extra(target: &Target<'_>, key: PumpkinMessage, placeholders: &[Placeholder]) {
    if let Some(component) = render_extra(target, key, placeholders) {
        deliver(target, &component);
    }
}

/// `SKIN_COOLDOWN` with the remaining time formatted in the receiver's locale.
pub fn send_cooldown(target: &Target<'_>, remaining_secs: i64) {
    let choice = choose(target);
    let component = with_locales(|repo| {
        let time = format_duration_localized(repo, &choice.locale, remaining_secs);
        render_message(
            repo,
            &choice.locale,
            Message::SkinCooldown,
            &[Placeholder::parsed("time", time)],
            choice.disable_prefix,
        )
    })
    .flatten();
    if let Some(c) = component {
        deliver(target, &c);
    }
}

/// The plain text of `key` in the receiver's locale (no prefix, no placeholders).
#[must_use]
pub fn plain_of(target: &Target<'_>, key: Message) -> String {
    let choice = choose(target);
    with_locales(|repo| {
        repo.get_raw(&choice.locale, key)
            .map(|raw| parse_minimessage(raw, &[]).to_plain())
    })
    .flatten()
    .unwrap_or_default()
}

/// The translated `HELP_*` descriptions for the receiver (plain text).
#[must_use]
pub fn help_text(target: &Target<'_>) -> HelpText {
    let mut out = HelpText::new();
    for m in help_messages() {
        out.insert(m, plain_of(target, m));
    }
    out
}

/// A MiniMessage line sent without prefix (`sender.sendMessage(MiniMessage...)`).
pub fn send_minimessage(target: &Target<'_>, text: &str) {
    deliver(target, &parse_minimessage(text, &[]));
}

/// A plain text line (no locale involved).
pub fn send_plain(target: &Target<'_>, text: &str) {
    deliver(target, &Component::text(text));
}
