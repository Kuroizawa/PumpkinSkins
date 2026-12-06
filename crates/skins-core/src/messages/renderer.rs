//! Message rendering pipeline: parent chain (`<message>`), prefix (`PREFIX_FORMAT` /
//! `messages.disablePrefix`), empty-string suppression, and localized duration formatting
//! (`SkinsRestorerLocale.getMessageInternal`, spec07 §4.3 & §4.5, Plan E4).

use crate::utils::LocaleTag;

use super::component::Component;
use super::message::{Message, PumpkinMessage};
use super::minimessage::{Placeholder, parse_minimessage};
use super::repository::LocaleRepository;

/// Render a [`Message`] for `locale` with the full SkinsRestorer parent + prefix pipeline
/// (`SkinsRestorerLocale.getMessageOptional`, spec07 §4.3).
///
/// Returns `None` if the message template (or any active parent template) is empty (`""`)
/// or missing from `repo`.
#[must_use]
pub fn render_message(
    repo: &LocaleRepository,
    locale: &LocaleTag,
    key: Message,
    placeholders: &[Placeholder],
    disable_prefix: bool,
) -> Option<Component> {
    let raw = repo.get_raw(locale, key)?;
    if raw.is_empty() {
        return None;
    }

    let component = parse_minimessage(raw, placeholders);
    if let Some(parent) = key.parent()
        && (parent != Message::PrefixFormat || !disable_prefix)
    {
        let mut next = Vec::with_capacity(placeholders.len() + 1);
        next.extend_from_slice(placeholders);
        next.push(Placeholder::component("message", component));
        return render_message(repo, locale, parent, &next, disable_prefix);
    }

    Some(component)
}

/// Render a [`Message`], turning a suppressed/empty result into [`Component::empty()`]
/// (`SkinsRestorerLocale.getMessageRequired`).
#[must_use]
pub fn render_message_required(
    repo: &LocaleRepository,
    locale: &LocaleTag,
    key: Message,
    placeholders: &[Placeholder],
    disable_prefix: bool,
) -> Component {
    render_message(repo, locale, key, placeholders, disable_prefix).unwrap_or_else(Component::empty)
}

/// Format a cooldown duration in seconds using the localized `DURATION_*` messages
/// (`SRHelpers.durationFormat`, spec07 §4.5).
#[must_use]
pub fn format_duration_localized(
    repo: &LocaleRepository,
    locale: &LocaleTag,
    duration_secs: i64,
) -> String {
    let total = if duration_secs <= 0 { 1 } else { duration_secs };
    let days = total / 86_400;
    let hours = (total % 86_400) / 3_600;
    let minutes = (total % 3_600) / 60;
    let seconds = total % 60;

    let mut out = String::new();
    let unit = |msg: Message| -> String {
        render_message_required(repo, locale, msg, &[], true).to_plain()
    };

    if days > 0 {
        let u = unit(if days == 1 {
            Message::DurationDay
        } else {
            Message::DurationDays
        });
        out.push_str(&format!("{days}{u} "));
    }
    if hours > 0 {
        let u = unit(if hours == 1 {
            Message::DurationHour
        } else {
            Message::DurationHours
        });
        out.push_str(&format!("{hours}{u} "));
    }
    if minutes > 0 {
        let u = unit(if minutes == 1 {
            Message::DurationMinute
        } else {
            Message::DurationMinutes
        });
        out.push_str(&format!("{minutes}{u} "));
    }
    if seconds > 0 || out.is_empty() {
        let u = unit(if seconds == 1 {
            Message::DurationSecond
        } else {
            Message::DurationSeconds
        });
        out.push_str(&format!("{seconds}{u}"));
    }

    out.trim().to_string()
}


/// Render a [`PumpkinMessage`] through the same parent + prefix pipeline as [`render_message`].
#[must_use]
pub fn render_pumpkin_message(
    repo: &LocaleRepository,
    locale: &LocaleTag,
    key: PumpkinMessage,
    placeholders: &[Placeholder],
    disable_prefix: bool,
) -> Option<Component> {
    let raw = repo.get_pumpkin_raw(locale, key)?;
    if raw.is_empty() {
        return None;
    }

    let component = parse_minimessage(raw, placeholders);
    if let Some(parent) = key.parent()
        && (parent != Message::PrefixFormat || !disable_prefix)
    {
        let mut next = Vec::with_capacity(placeholders.len() + 1);
        next.extend_from_slice(placeholders);
        next.push(Placeholder::component("message", component));
        return render_message(repo, locale, parent, &next, disable_prefix);
    }

    Some(component)
}
