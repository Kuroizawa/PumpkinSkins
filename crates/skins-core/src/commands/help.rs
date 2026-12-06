//! Help output (`CommandHelpService` over Cloud's `MinecraftHelp`, spec06 §3).
//!
//! Reproduced from the description in spec06 §3.3: header/footer width 46, index, verbose and
//! "multiple" outputs, the root-alias query quirk (Q3). The exact Cloud layout of a few lines is
//! approximated (see the plan report).

use std::collections::HashMap;

use super::perm::PermSet;
use super::run::Effect;
use super::tree::{DEFS, Def, Root, SenderReq, syntax_of};
use super::Sender;
use crate::messages::{ClickEvent, Color, Component, HoverEvent, Message, NamedColor, Style};

/// Translated `HELP_*` descriptions in the sender's locale (plain text).
pub type HelpText = HashMap<Message, String>;

const WIDTH: usize = 46;
/// `MinecraftHelp.DEFAULT_MAX_RESULTS_PER_PAGE`.
const PAGE_SIZE: usize = 6;

fn color(c: NamedColor) -> Style {
    Style::named_color(c)
}

fn text(s: impl Into<String>, c: NamedColor) -> Component {
    Component::styled(s, color(c))
}

fn dashes(n: usize) -> Component {
    let mut style = color(NamedColor::Gold);
    style.strikethrough = Some(true);
    Component::styled("-".repeat(n), style)
}

fn line(children: Vec<Component>) -> Effect {
    Effect::Component(Component::container(Style::default(), children))
}

fn header(title: &str) -> Effect {
    let side = WIDTH.saturating_sub(title.chars().count()) / 2;
    line(vec![dashes(side), text(title, NamedColor::Gold), dashes(side)])
}

fn footer(page: usize, pages: usize, name: &str, query: &str) -> Effect {
    if pages <= 1 {
        return line(vec![dashes(WIDTH)]);
    }
    let go = |p: usize, label: &str, hover: &str| {
        let mut st = color(NamedColor::Yellow);
        let q = if query.is_empty() { String::new() } else { format!("{query} ") };
        st.click_event = Some(ClickEvent::RunCommand(format!("/{name} help {q}{p}")));
        st.hover_event = Some(HoverEvent::ShowText(Box::new(text(hover, NamedColor::Gray))));
        Component::styled(label, st)
    };
    let mut kids = vec![dashes(6)];
    if page > 1 {
        kids.push(go(page - 1, " [←]", "Click for previous page"));
    }
    kids.push(text(format!(" Page {page}/{pages} "), NamedColor::Gold));
    if page < pages {
        kids.push(go(page + 1, "[→] ", "Click for next page"));
    }
    kids.push(dashes(6));
    line(kids)
}

fn query_line(query: &str) -> Effect {
    line(vec![
        text("Showing search results for query: ", NamedColor::Gray),
        text(format!("\"/{query}\""), NamedColor::Green),
    ])
}

struct Entry {
    syntax: String,
    desc: Message,
    def: &'static Def,
}

fn is_var(token: &str) -> bool {
    token.starts_with('<') || token.starts_with('[')
}

/// Hover/click on a syntax line.
fn syntax_component(prefix: &str, syntax: &str, name: &str, hover: String) -> Component {
    let mut st = color(NamedColor::Green);
    st.click_event = Some(ClickEvent::RunCommand(format!("/{name} help {syntax}")));
    st.hover_event = Some(HoverEvent::ShowText(Box::new(text(hover, NamedColor::Gray))));
    let mut parts = vec![text(prefix, NamedColor::DarkGray)];
    parts.push(Component::container(
        st,
        vec![Component::text(format!("/{syntax}"))],
    ));
    Component::container(Style::default(), parts)
}

/// `sendRootHelp` (`query == None && root`) and `sendQueryHelp` (spec06 §3.1, §3.2).
#[must_use]
pub fn help_effects(
    root: Root,
    query: Option<&str>,
    root_help: bool,
    sender: &Sender,
    perms: &PermSet,
    desc_text: &HelpText,
) -> Vec<Effect> {
    let name = root.name();
    let describe = |m: Message| desc_text.get(&m).cloned().unwrap_or_default();
    let mut entries: Vec<Entry> = DEFS
        .iter()
        .filter(|d| d.root == root && !d.help_hidden)
        .filter_map(|d| d.desc.map(|desc| (d, desc)))
        .filter(|(d, _)| (d.sender == SenderReq::Any || sender.is_player()) && perms.has(d.perm))
        .map(|(d, desc)| Entry { syntax: syntax_of(d), desc, def: d })
        .collect();
    entries.sort_by(|a, b| a.syntax.cmp(&b.syntax));

    // `queryCommands`: a trailing integer token is the page.
    let raw = query.unwrap_or("").trim();
    let mut tokens: Vec<&str> = raw.split(' ').filter(|t| !t.is_empty()).collect();
    let mut page = 1usize;
    if let Some(last) = tokens.last()
        && let Ok(n) = last.parse::<i64>()
    {
        page = usize::try_from(n).unwrap_or(0);
        tokens.pop();
    }
    let q = tokens.join(" ");
    let per_page = if root_help { usize::MAX } else { PAGE_SIZE };

    // The first query token is matched against the root alias, not against subcommands (Q3).
    let matched: Vec<&Entry> = if tokens.is_empty() {
        entries.iter().collect()
    } else {
        let first = tokens.first().copied().unwrap_or("");
        let exact_root = Root::from_name(first) == Some(root);
        let rest: Vec<&str> = tokens.iter().skip(1).copied().collect();
        if exact_root {
            entries
                .iter()
                .filter(|e| {
                    let parts: Vec<&str> = e.syntax.split(' ').skip(1).collect();
                    rest.len() <= parts.len()
                        && rest.iter().zip(parts.iter()).all(|(q, p)| {
                            is_var(p) || p.eq_ignore_ascii_case(q) || is_var(q)
                        })
                })
                .collect()
        } else if tokens.len() == 1
            && (name.starts_with(&first.to_lowercase())
                || root.aliases().iter().any(|a| a.starts_with(&first.to_lowercase())))
        {
            entries.iter().collect()
        } else {
            Vec::new()
        }
    };

    let mut out = Vec::new();
    if matched.is_empty() {
        out.push(header(" Help "));
        out.push(line(vec![
            text("No results for query: ", NamedColor::Gray),
            text(format!("\"/{q}\""), NamedColor::Green),
        ]));
        out.push(footer(1, 1, name, &q));
        return out;
    }

    let exact_one = tokens.len() > 1
        && matched.len() == 1
        && matched
            .first()
            .is_some_and(|e| e.syntax.split(' ').count() == tokens.len());
    if exact_one && let Some(e) = matched.first() {
        // Verbose output.
        out.push(header(" Help "));
        out.push(query_line(&q));
        out.push(line(vec![
            text("└─ Command: ", NamedColor::Gray),
            text(format!("/{}", e.syntax), NamedColor::Green),
        ]));
        let has_args = e.def.syntax_args().next().is_some();
        let branch = if has_args { "   ├─ " } else { "   └─ " };
        out.push(line(vec![
            text(format!("{branch}Description: "), NamedColor::DarkGray),
            text(describe(e.desc), NamedColor::Gray),
        ]));
        if has_args {
            out.push(line(vec![text("   └─ Arguments:", NamedColor::DarkGray)]));
            let args: Vec<String> = e.def.syntax_args().collect();
            let n = args.len();
            for (i, a) in args.into_iter().enumerate() {
                let branch = if i + 1 == n { "       └─ " } else { "       ├─ " };
                let optional = a.starts_with('[');
                let mut kids = vec![
                    text(branch, NamedColor::DarkGray),
                    text(a, NamedColor::Green),
                ];
                if optional {
                    kids.push(text(" (Optional)", NamedColor::Gray));
                }
                out.push(line(kids));
            }
        }
        out.push(footer(1, 1, name, &q));
        return out;
    }

    // "Multiple" output: the query fixed a path, the matches are its children.
    if !tokens.is_empty() && Root::from_name(tokens.first().copied().unwrap_or("")) == Some(root) && tokens.len() > 1 {
        let longest = q.clone();
        out.push(header(" Help "));
        out.push(query_line(&q));
        out.push(line(vec![text(format!("└─ /{longest}"), NamedColor::Gray)]));
        let pad = " ".repeat(longest.chars().count());
        for e in &matched {
            let mut c = syntax_component(&format!("{pad}├─ "), &e.syntax, name, "Click to show help for this command".to_string());
            c.style.insertion = None;
            out.push(Effect::Component(c));
        }
        out.push(footer(1, 1, name, &q));
        return out;
    }

    // Index output (paginated).
    let total = matched.len();
    let pages = total.div_ceil(per_page.min(total.max(1))).max(1);
    if page < 1 || page > pages {
        out.push(Effect::Component(text(
            format!("Error: Page {page} is not in range. Must be in range [1, {pages}]"),
            NamedColor::Red,
        )));
        return out;
    }
    out.push(header(&format!(" Help ({page}/{pages}) ")));
    out.push(query_line(&q));
    out.push(line(vec![text("└─ Available Commands:", NamedColor::Gray)]));
    let skip = (page - 1).saturating_mul(per_page.min(total));
    let shown: Vec<&&Entry> = matched.iter().skip(skip).take(per_page).collect();
    let n = shown.len();
    for (i, e) in shown.into_iter().enumerate() {
        let branch = if i + 1 == n { "   └─ " } else { "   ├─ " };
        out.push(Effect::Component(syntax_component(branch, &e.syntax, name, describe(e.desc))));
    }
    out.push(footer(page, pages, name, &q));
    out
}

impl Def {
    /// The argument nodes of the command as `<name>` / `[name]` strings.
    fn syntax_args(&self) -> impl Iterator<Item = String> + '_ {
        syntax_of(self)
            .split(' ')
            .skip(1)
            .filter(|t| is_var(t))
            .map(str::to_string)
            .collect::<Vec<_>>()
            .into_iter()
    }
}

/// Plain color check used by tests.
#[must_use]
pub fn is_gold(c: &Component) -> bool {
    c.style.color == Some(Color::Named(NamedColor::Gold))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use super::super::perm::{ALL, Perm};
    use uuid::Uuid;

    fn text_of(effects: &[Effect]) -> Vec<String> {
        effects
            .iter()
            .map(|e| match e {
                Effect::Component(c) => c.to_plain(),
                other => format!("{other:?}"),
            })
            .collect()
    }

    fn describe_all() -> HelpText {
        Message::ALL
            .iter()
            .filter(|m| m.key().contains("help_"))
            .map(|m| (*m, format!("desc:{}", m.key())))
            .collect()
    }

    fn all_perms() -> PermSet {
        let mut p = PermSet::new(false);
        for perm in ALL {
            p.insert(perm.node(), true);
        }
        p
    }

    #[test]
    fn root_help_is_one_page_sorted_and_hides_undescribed_commands() {
        let out = text_of(&help_effects(Root::Skin, None, true, &Sender::Console, &all_perms(), &describe_all()));
        assert!(out[0].contains("Help (1/1)"), "{out:?}");
        assert_eq!(out[1], "Showing search results for query: \"/\"");
        assert_eq!(out[2], "└─ Available Commands:");
        assert!(out.iter().any(|l| l.contains("/skin clear <selector>")));
        assert!(!out.iter().any(|l| l.contains("menu")), "menu has no description");
        assert!(!out.iter().any(|l| l.contains("notification")));
        // console does not see player-only commands (`/skin clear` is player only, the other form is not)
        assert!(!out.iter().any(|l| l.ends_with("/skin clear")), "{out:?}");
        assert!(out.last().unwrap().chars().all(|c| c == '-') && out.last().unwrap().len() == 46);
        // optional tail is one entry
        assert!(out.iter().any(|l| l.contains("/skin set <skinName> <selector> <skinVariant>")), "{out:?}");
        let sorted: Vec<&String> = out.iter().filter(|l| l.contains("├─") || l.contains("└─ /")).collect();
        assert!(sorted.len() > 10);
    }

    #[test]
    fn players_without_permission_do_not_see_a_command() {
        let mut perms = PermSet::new(false);
        perms.insert(Perm::SkinSet.node(), true);
        let sender = Sender::Player { uuid: Uuid::from_u128(1), name: "A".into() };
        let out = text_of(&help_effects(Root::Skin, None, true, &sender, &perms, &describe_all()));
        assert!(out.iter().any(|l| l.contains("/skin set <skinName>")));
        assert!(!out.iter().any(|l| l.contains("/skin clear")));
    }

    #[test]
    fn query_help_matches_the_root_alias_not_the_subcommand_q3() {
        let d = describe_all();
        let none = text_of(&help_effects(Root::Skin, Some("set"), false, &Sender::Console, &all_perms(), &d));
        assert!(none[0].contains("Help"), "{none:?}");
        assert!(none.iter().any(|l| l.contains("No results for query: \"/set\"")), "{none:?}");
        let ok = text_of(&help_effects(Root::Skin, Some("skin set"), false, &Sender::Console, &all_perms(), &d));
        assert!(ok.iter().any(|l| l.contains("└─ /skin set")), "{ok:?}");
        assert!(ok.iter().any(|l| l.contains("├─ /skin set <skinName> <selector>")), "{ok:?}");
    }

    #[test]
    fn exact_command_gives_the_verbose_page() {
        let d = describe_all();
        let out = text_of(&help_effects(Root::Sr, Some("sr reload"), false, &Sender::Console, &all_perms(), &d));
        assert!(out.iter().any(|l| l == "└─ Command: /sr reload"), "{out:?}");
        assert!(out.iter().any(|l| l.starts_with("   └─ Description: desc:skinsrestorer.help_sr_reload")), "{out:?}");
        let out = text_of(&help_effects(Root::Sr, Some("sr drop player <target>"), false, &Sender::Console, &all_perms(), &d));
        assert!(out.iter().any(|l| l.contains("Arguments:")), "{out:?}");
        assert!(out.iter().any(|l| l.contains("└─ <target>")), "{out:?}");
    }

    #[test]
    fn query_pages_split_at_six_and_report_out_of_range() {
        let d = describe_all();
        let p1 = text_of(&help_effects(Root::Skin, Some("skin"), false, &Sender::Console, &all_perms(), &d));
        assert!(p1[0].contains("Help (1/"), "{p1:?}");
        let shown = p1.iter().filter(|l| l.contains("├─ /") || l.contains("└─ /skin")).count();
        assert_eq!(shown, 6);
        let bad = text_of(&help_effects(Root::Skin, Some("skin 99"), false, &Sender::Console, &all_perms(), &d));
        assert!(bad[0].starts_with("Error: Page 99 is not in range. Must be in range [1, "), "{bad:?}");
    }
}
