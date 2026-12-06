//! MiniMessage parser with Adventure-compatible tag resolvers (spec07 §4.2 and Plan E3).

use super::component::{ClickEvent, Color, Component, ComponentContent, HoverEvent, NamedColor, Style};

/// Value carried by a MiniMessage [`Placeholder`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaceholderValue {
    /// Inserted as literal text in message bodies (MiniMessage tags inside are NOT parsed).
    /// Also substituted literally inside `click` and `insertion` string arguments.
    Unparsed(String),
    /// Pre-processed into the MiniMessage source before tag parsing (MiniMessage tags inside ARE parsed).
    Parsed(String),
    /// An already-built [`Component`] subtree inserted directly, inheriting the enclosing style.
    Component(Component),
}

/// A named placeholder passed to [`parse_minimessage`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placeholder {
    pub name: String,
    pub value: PlaceholderValue,
}

impl Placeholder {
    /// Construct an unparsed (literal text) placeholder (`Placeholder.unparsed`).
    #[must_use]
    pub fn unparsed(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: PlaceholderValue::Unparsed(value.into()),
        }
    }

    /// Construct a parsed MiniMessage placeholder (`Placeholder.parsed`).
    #[must_use]
    pub fn parsed(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: PlaceholderValue::Parsed(value.into()),
        }
    }

    /// Construct a component placeholder (`Placeholder.component`).
    #[must_use]
    pub fn component(name: impl Into<String>, component: Component) -> Self {
        Self {
            name: name.into(),
            value: PlaceholderValue::Component(component),
        }
    }
}

/// Parse a MiniMessage string with the given placeholders into a [`Component`] tree.
#[must_use]
pub fn parse_minimessage(input: &str, placeholders: &[Placeholder]) -> Component {
    let preprocessed = preprocess_parsed_placeholders(input, placeholders);
    parse_tokens(&preprocessed, placeholders)
}

/// Single-pass pre-processing for `PlaceholderValue::Parsed` tags (respecting `\<` escapes).
fn preprocess_parsed_placeholders(input: &str, placeholders: &[Placeholder]) -> String {
    let has_parsed = placeholders
        .iter()
        .any(|p| matches!(p.value, PlaceholderValue::Parsed(_)));
    if !has_parsed {
        return input.to_string();
    }

    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i < bytes.len() {
        let Some(&b) = bytes.get(i) else {
            break;
        };
        if b == b'\\' && bytes.get(i + 1) == Some(&b'<') {
            out.push_str("\\<");
            i += 2;
            continue;
        }
        if b == b'<' {
            // Find matching simple `<name>` (identifier chars only: ASCII alphanumeric / '_' / '-')
            let start = i + 1;
            let mut j = start;
            while let Some(&c) = bytes.get(j) {
                if c.is_ascii_alphanumeric() || c == b'_' || c == b'-' {
                    j += 1;
                } else {
                    break;
                }
            }
            if j > start
                && bytes.get(j) == Some(&b'>')
                && let Some(tag_name) = input.get(start..j)
                && let Some(val) = find_parsed_placeholder(placeholders, tag_name)
            {
                out.push_str(val);
                i = j + 1;
                continue;
            }
        }
        // Advance by one UTF-8 char.
        if let Some(ch) = input.get(i..).and_then(|s| s.chars().next()) {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    out
}

fn find_parsed_placeholder<'a>(placeholders: &'a [Placeholder], name: &str) -> Option<&'a str> {
    // Later resolvers win (matches Adventure TagResolver.resolver(a, b) override behavior).
    placeholders.iter().rev().find_map(|p| {
        if p.name.eq_ignore_ascii_case(name)
            && let PlaceholderValue::Parsed(val) = &p.value
        {
            return Some(val.as_str());
        }
        None
    })
}

fn find_placeholder<'a>(placeholders: &'a [Placeholder], name: &str) -> Option<&'a PlaceholderValue> {
    placeholders.iter().rev().find_map(|p| {
        if p.name.eq_ignore_ascii_case(name) {
            Some(&p.value)
        } else {
            None
        }
    })
}

/// Substitute `<name>` for `Parsed` and `Unparsed` placeholders literally inside string
/// tag arguments (`click` values, `insertion` values).
fn substitute_string_placeholders(raw: &str, placeholders: &[Placeholder]) -> String {
    if !raw.contains('<') {
        return raw.to_string();
    }
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;

    while i < bytes.len() {
        let Some(&b) = bytes.get(i) else {
            break;
        };
        if b == b'<' {
            let start = i + 1;
            let mut j = start;
            while let Some(&c) = bytes.get(j) {
                if c.is_ascii_alphanumeric() || c == b'_' || c == b'-' {
                    j += 1;
                } else {
                    break;
                }
            }
            if j > start
                && bytes.get(j) == Some(&b'>')
                && let Some(tag_name) = raw.get(start..j)
                && let Some(val) = find_placeholder(placeholders, tag_name)
            {
                match val {
                    PlaceholderValue::Unparsed(s) | PlaceholderValue::Parsed(s) => {
                        out.push_str(s);
                        i = j + 1;
                        continue;
                    }
                    PlaceholderValue::Component(c) => {
                        out.push_str(&c.to_plain());
                        i = j + 1;
                        continue;
                    }
                }
            }
        }
        if let Some(ch) = raw.get(i..).and_then(|s| s.chars().next()) {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    out
}

/// Identifies an open tag on the parser stack so closing tags match properly.
#[derive(Debug, Clone, PartialEq, Eq)]
enum TagKind {
    Root,
    Color(Option<NamedColor>),
    Bold,
    Italic,
    Underlined,
    Strikethrough,
    Obfuscated,
    Click,
    Hover,
    Insertion,
    Gradient,
    Rainbow,
    Transition,
}

impl TagKind {
    fn matches_close(&self, close_name: &str) -> bool {
        let lower = close_name.to_ascii_lowercase();
        match self {
            Self::Root => false,
            Self::Color(named) => {
                if matches!(lower.as_str(), "color" | "colour" | "c") {
                    return true;
                }
                if lower.starts_with('#') && lower.len() == 7 {
                    return true;
                }
                if let (Some(open_named), Some(close_named)) = (named, NamedColor::parse_name(&lower))
                {
                    return *open_named == close_named;
                }
                false
            }
            Self::Bold => matches!(lower.as_str(), "bold" | "b" | "!bold" | "!b"),
            Self::Italic => matches!(lower.as_str(), "italic" | "i" | "em" | "!italic" | "!i" | "!em"),
            Self::Underlined => matches!(lower.as_str(), "underlined" | "u" | "!underlined" | "!u"),
            Self::Strikethrough => {
                matches!(lower.as_str(), "strikethrough" | "st" | "!strikethrough" | "!st")
            }
            Self::Obfuscated => matches!(lower.as_str(), "obfuscated" | "obf" | "!obfuscated" | "!obf"),
            Self::Click => lower == "click",
            Self::Hover => lower == "hover",
            Self::Insertion => lower == "insertion",
            Self::Gradient => lower == "gradient",
            Self::Rainbow => lower == "rainbow",
            Self::Transition => lower == "transition",
        }
    }
}

struct Frame {
    kind: TagKind,
    style: Style,
    children: Vec<Component>,
}

impl Frame {
    fn push_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if let Some(last) = self.children.last_mut()
            && last.style.is_empty()
            && last.children.is_empty()
            && let ComponentContent::Text(existing) = &mut last.content
        {
            existing.push_str(text);
            return;
        }
        self.children.push(Component::text(text));
    }

    fn push_component(&mut self, comp: Component) {
        if comp.is_empty() {
            return;
        }
        // Merge plain unstyled text component into previous plain text child.
        if comp.style.is_empty()
            && comp.children.is_empty()
            && let ComponentContent::Text(s) = &comp.content
        {
            self.push_text(s);
            return;
        }
        self.children.push(comp);
    }

    fn into_component(mut self) -> Component {
        if self.children.is_empty() {
            return Component::empty();
        }
        if self.children.len() == 1
            && let Some(only) = self.children.pop()
        {
            if self.style.is_empty() {
                return only;
            }
            if only.style.is_empty()
                && only.children.is_empty()
                && let ComponentContent::Text(text) = only.content
            {
                return Component::styled(text, self.style);
            }
            return Component::container(self.style, vec![only]);
        }
        Component::container(self.style, self.children)
    }
}

enum ParsedTag {
    Open(TagKind, Style),
    Close(String),
    Reset,
    Newline,
    InsertText(String),
    InsertComponent(Component),
}

fn parse_tokens(input: &str, placeholders: &[Placeholder]) -> Component {
    let mut stack = vec![Frame {
        kind: TagKind::Root,
        style: Style::default(),
        children: Vec::new(),
    }];

    let bytes = input.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        let Some(&b) = bytes.get(i) else {
            break;
        };

        // Escape sequence `\<` -> literal `<`
        if b == b'\\' && bytes.get(i + 1) == Some(&b'<') {
            if let Some(top) = stack.last_mut() {
                top.push_text("<");
            }
            i += 2;
            continue;
        }

        if b == b'<'
            && let Some((tag_end, raw_inner)) = scan_tag(input, i)
        {
            if let Some(parsed) = interpret_tag(raw_inner, placeholders) {
                match parsed {
                    ParsedTag::Open(kind, style) => {
                        stack.push(Frame {
                            kind,
                            style,
                            children: Vec::new(),
                        });
                    }
                    ParsedTag::Close(close_name) => {
                        // Find innermost matching open tag (skip root at index 0).
                        let match_idx = stack
                            .iter()
                            .enumerate()
                            .skip(1)
                            .rev()
                            .find_map(|(idx, frame)| {
                                frame.kind.matches_close(&close_name).then_some(idx)
                            });
                        if let Some(target_idx) = match_idx {
                            while stack.len() > target_idx {
                                close_top_frame(&mut stack);
                            }
                        } else if let Some(literal) = input.get(i..=tag_end)
                            && let Some(top) = stack.last_mut()
                        {
                            top.push_text(literal);
                        }
                    }
                    ParsedTag::Reset => {
                        while stack.len() > 1 {
                            close_top_frame(&mut stack);
                        }
                    }
                    ParsedTag::Newline => {
                        if let Some(top) = stack.last_mut() {
                            top.push_text("\n");
                        }
                    }
                    ParsedTag::InsertText(text) => {
                        if let Some(top) = stack.last_mut() {
                            top.push_text(&text);
                        }
                    }
                    ParsedTag::InsertComponent(comp) => {
                        if let Some(top) = stack.last_mut() {
                            top.push_component(comp);
                        }
                    }
                }
                i = tag_end + 1;
                continue;
            }
            // Unknown tag -> emit literally from `<` through `>`.
            if let Some(literal) = input.get(i..=tag_end)
                && let Some(top) = stack.last_mut()
            {
                top.push_text(literal);
            }
            i = tag_end + 1;
            continue;
        }

        // Plain character (or unmatched `<`).
        if let Some(ch) = input.get(i..).and_then(|s| s.chars().next()) {
            let next_i = i + ch.len_utf8();
            if let Some(slice) = input.get(i..next_i)
                && let Some(top) = stack.last_mut()
            {
                top.push_text(slice);
            }
            i = next_i;
        } else {
            break;
        }
    }

    while stack.len() > 1 {
        close_top_frame(&mut stack);
    }

    stack.pop().map_or_else(Component::empty, Frame::into_component)
}

fn close_top_frame(stack: &mut Vec<Frame>) {
    if stack.len() <= 1 {
        return;
    }
    if let Some(frame) = stack.pop() {
        let comp = frame.into_component();
        if let Some(parent) = stack.last_mut() {
            parent.push_component(comp);
        }
    }
}

/// Scan from `<` at `start` to its matching `>`, respecting single/double quotes and
/// backslash escapes inside quotes. Returns `Some((close_index, inner_str))` or `None`
/// if an unquoted `<` or EOF is encountered first.
fn scan_tag(input: &str, start: usize) -> Option<(usize, &str)> {
    let bytes = input.as_bytes();
    if bytes.get(start) != Some(&b'<') {
        return None;
    }
    let mut i = start + 1;
    let mut quote: Option<u8> = None;

    while let Some(&b) = bytes.get(i) {
        if let Some(q) = quote {
            if b == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }

        match b {
            b'\'' | b'"' => {
                quote = Some(b);
                i += 1;
            }
            b'>' => {
                let inner = input.get(start + 1..i)?;
                if inner.is_empty() {
                    return None;
                }
                return Some((i, inner));
            }
            b'<' => {
                // Unquoted `<` before `>` means `start` was a literal `<`, not a tag.
                return None;
            }
            _ => {
                i += 1;
            }
        }
    }

    None
}

fn interpret_tag(raw: &str, placeholders: &[Placeholder]) -> Option<ParsedTag> {
    if let Some(close_name) = raw.strip_prefix('/') {
        let trimmed = close_name.trim();
        if trimmed.is_empty() {
            return None;
        }
        return Some(ParsedTag::Close(trimmed.to_string()));
    }

    // Check placeholder first (simple tag name with no `:`).
    if !raw.contains(':')
        && let Some(ph) = find_placeholder(placeholders, raw)
    {
        return match ph {
            PlaceholderValue::Unparsed(s) => Some(ParsedTag::InsertText(s.clone())),
            PlaceholderValue::Parsed(s) => {
                Some(ParsedTag::InsertComponent(parse_minimessage(s, &[])))
            }
            PlaceholderValue::Component(c) => Some(ParsedTag::InsertComponent(c.clone())),
        };
    }

    let (name_raw, rest) = match raw.find(':') {
        Some(pos) => (raw.get(..pos)?, raw.get(pos + 1..)),
        None => (raw, None),
    };
    let name = name_raw.to_ascii_lowercase();

    match name.as_str() {
        "reset" if rest.is_none() => return Some(ParsedTag::Reset),
        "newline" | "br" if rest.is_none() => return Some(ParsedTag::Newline),
        "bold" | "b" => {
            let val = parse_optional_bool(rest)?;
            return Some(ParsedTag::Open(
                TagKind::Bold,
                Style {
                    bold: Some(val),
                    ..Style::default()
                },
            ));
        }
        "!bold" | "!b" if rest.is_none() => {
            return Some(ParsedTag::Open(
                TagKind::Bold,
                Style {
                    bold: Some(false),
                    ..Style::default()
                },
            ));
        }
        "italic" | "i" | "em" => {
            let val = parse_optional_bool(rest)?;
            return Some(ParsedTag::Open(
                TagKind::Italic,
                Style {
                    italic: Some(val),
                    ..Style::default()
                },
            ));
        }
        "!italic" | "!i" | "!em" if rest.is_none() => {
            return Some(ParsedTag::Open(
                TagKind::Italic,
                Style {
                    italic: Some(false),
                    ..Style::default()
                },
            ));
        }
        "underlined" | "u" => {
            let val = parse_optional_bool(rest)?;
            return Some(ParsedTag::Open(
                TagKind::Underlined,
                Style {
                    underlined: Some(val),
                    ..Style::default()
                },
            ));
        }
        "!underlined" | "!u" if rest.is_none() => {
            return Some(ParsedTag::Open(
                TagKind::Underlined,
                Style {
                    underlined: Some(false),
                    ..Style::default()
                },
            ));
        }
        "strikethrough" | "st" => {
            let val = parse_optional_bool(rest)?;
            return Some(ParsedTag::Open(
                TagKind::Strikethrough,
                Style {
                    strikethrough: Some(val),
                    ..Style::default()
                },
            ));
        }
        "!strikethrough" | "!st" if rest.is_none() => {
            return Some(ParsedTag::Open(
                TagKind::Strikethrough,
                Style {
                    strikethrough: Some(false),
                    ..Style::default()
                },
            ));
        }
        "obfuscated" | "obf" => {
            let val = parse_optional_bool(rest)?;
            return Some(ParsedTag::Open(
                TagKind::Obfuscated,
                Style {
                    obfuscated: Some(val),
                    ..Style::default()
                },
            ));
        }
        "!obfuscated" | "!obf" if rest.is_none() => {
            return Some(ParsedTag::Open(
                TagKind::Obfuscated,
                Style {
                    obfuscated: Some(false),
                    ..Style::default()
                },
            ));
        }
        "color" | "colour" | "c" => {
            let arg = unquote(rest?);
            if let Some(named) = NamedColor::parse_name(&arg) {
                return Some(ParsedTag::Open(
                    TagKind::Color(Some(named)),
                    Style::named_color(named),
                ));
            }
            if let Some(rgb) = Color::parse_hex(&arg) {
                return Some(ParsedTag::Open(
                    TagKind::Color(None),
                    Style {
                        color: Some(rgb),
                        ..Style::default()
                    },
                ));
            }
            return None;
        }
        "click" => {
            let after_click = rest?;
            let colon = after_click.find(':')?;
            let action = unquote(after_click.get(..colon)?).to_ascii_lowercase();
            let raw_val = unquote(after_click.get(colon + 1..)?);
            let value = substitute_string_placeholders(&raw_val, placeholders);
            let event = match action.as_str() {
                "open_url" => ClickEvent::OpenUrl(value),
                "run_command" => ClickEvent::RunCommand(value),
                "suggest_command" => ClickEvent::SuggestCommand(value),
                "copy_to_clipboard" => ClickEvent::CopyToClipboard(value),
                "change_page" => ClickEvent::ChangePage(value),
                _ => return None,
            };
            return Some(ParsedTag::Open(
                TagKind::Click,
                Style {
                    click_event: Some(event),
                    ..Style::default()
                },
            ));
        }
        "hover" => {
            let after_hover = rest?;
            let colon = after_hover.find(':')?;
            let action = unquote(after_hover.get(..colon)?).to_ascii_lowercase();
            if action != "show_text" {
                return None;
            }
            let raw_mm = unquote(after_hover.get(colon + 1..)?);
            let tooltip = parse_minimessage(&raw_mm, placeholders);
            return Some(ParsedTag::Open(
                TagKind::Hover,
                Style {
                    hover_event: Some(HoverEvent::ShowText(Box::new(tooltip))),
                    ..Style::default()
                },
            ));
        }
        "insertion" => {
            let raw_val = unquote(rest?);
            let value = substitute_string_placeholders(&raw_val, placeholders);
            return Some(ParsedTag::Open(
                TagKind::Insertion,
                Style {
                    insertion: Some(value),
                    ..Style::default()
                },
            ));
        }
        // Per Plan E3: no shipped locale uses gradient/rainbow/transition; render inner text uncoloured.
        "gradient" => return Some(ParsedTag::Open(TagKind::Gradient, Style::default())),
        "rainbow" => return Some(ParsedTag::Open(TagKind::Rainbow, Style::default())),
        "transition" => return Some(ParsedTag::Open(TagKind::Transition, Style::default())),
        _ => {}
    }

    if rest.is_none() {
        if let Some(named) = NamedColor::parse_name(&name) {
            return Some(ParsedTag::Open(
                TagKind::Color(Some(named)),
                Style::named_color(named),
            ));
        }
        if let Some(rgb) = Color::parse_hex(name_raw) {
            return Some(ParsedTag::Open(
                TagKind::Color(None),
                Style {
                    color: Some(rgb),
                    ..Style::default()
                },
            ));
        }
    }

    None
}

fn parse_optional_bool(rest: Option<&str>) -> Option<bool> {
    match rest {
        None => Some(true),
        Some(s) => {
            let u = unquote(s);
            if u.eq_ignore_ascii_case("true") {
                Some(true)
            } else if u.eq_ignore_ascii_case("false") {
                Some(false)
            } else {
                None
            }
        }
    }
}

/// Strip matching surrounding `'...'` or `"..."` quotes and unescape `\\`, `\'`, `\"`.
fn unquote(raw: &str) -> String {
    let bytes = raw.as_bytes();
    if bytes.len() >= 2
        && let (Some(&first), Some(&last)) = (bytes.first(), bytes.last())
        && (first == b'\'' || first == b'"')
        && first == last
        && let Some(inner) = raw.get(1..raw.len() - 1)
    {
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                if let Some(next) = chars.next() {
                    out.push(next);
                } else {
                    out.push('\\');
                }
            } else {
                out.push(c);
            }
        }
        return out;
    }
    raw.to_string()
}
