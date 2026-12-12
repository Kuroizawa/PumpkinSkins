//! Core text `Component` tree, styles, click/hover events, and plain / legacy (`§`)
//! serializers (spec07 §4 and Plan E3–E4).

use std::fmt::Write as _;

/// Standard 16 Minecraft named chat colors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NamedColor {
    Black,
    DarkBlue,
    DarkGreen,
    DarkAqua,
    DarkRed,
    DarkPurple,
    Gold,
    Gray,
    DarkGray,
    Blue,
    Green,
    Aqua,
    Red,
    LightPurple,
    Yellow,
    White,
}

impl NamedColor {
    /// All 16 named colors in standard Minecraft order.
    pub const ALL: [Self; 16] = [
        Self::Black,
        Self::DarkBlue,
        Self::DarkGreen,
        Self::DarkAqua,
        Self::DarkRed,
        Self::DarkPurple,
        Self::Gold,
        Self::Gray,
        Self::DarkGray,
        Self::Blue,
        Self::Green,
        Self::Aqua,
        Self::Red,
        Self::LightPurple,
        Self::Yellow,
        Self::White,
    ];

    /// Parse a MiniMessage color name (case-insensitive, supporting `grey`/`dark_grey` aliases).
    #[must_use]
    pub fn parse_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "black" => Some(Self::Black),
            "dark_blue" => Some(Self::DarkBlue),
            "dark_green" => Some(Self::DarkGreen),
            "dark_aqua" => Some(Self::DarkAqua),
            "dark_red" => Some(Self::DarkRed),
            "dark_purple" => Some(Self::DarkPurple),
            "gold" => Some(Self::Gold),
            "gray" | "grey" => Some(Self::Gray),
            "dark_gray" | "dark_grey" => Some(Self::DarkGray),
            "blue" => Some(Self::Blue),
            "green" => Some(Self::Green),
            "aqua" => Some(Self::Aqua),
            "red" => Some(Self::Red),
            "light_purple" => Some(Self::LightPurple),
            "yellow" => Some(Self::Yellow),
            "white" => Some(Self::White),
            _ => None,
        }
    }

    /// Legacy `§` code character (`'0'`..`'f'`).
    #[must_use]
    pub const fn legacy_code(self) -> char {
        match self {
            Self::Black => '0',
            Self::DarkBlue => '1',
            Self::DarkGreen => '2',
            Self::DarkAqua => '3',
            Self::DarkRed => '4',
            Self::DarkPurple => '5',
            Self::Gold => '6',
            Self::Gray => '7',
            Self::DarkGray => '8',
            Self::Blue => '9',
            Self::Green => 'a',
            Self::Aqua => 'b',
            Self::Red => 'c',
            Self::LightPurple => 'd',
            Self::Yellow => 'e',
            Self::White => 'f',
        }
    }

    /// Canonical sRGB values for Minecraft's 16 named colors.
    #[must_use]
    pub const fn rgb(self) -> (u8, u8, u8) {
        match self {
            Self::Black => (0x00, 0x00, 0x00),
            Self::DarkBlue => (0x00, 0x00, 0xAA),
            Self::DarkGreen => (0x00, 0xAA, 0x00),
            Self::DarkAqua => (0x00, 0xAA, 0xAA),
            Self::DarkRed => (0xAA, 0x00, 0x00),
            Self::DarkPurple => (0xAA, 0x00, 0xAA),
            Self::Gold => (0xFF, 0xAA, 0x00),
            Self::Gray => (0xAA, 0xAA, 0xAA),
            Self::DarkGray => (0x55, 0x55, 0x55),
            Self::Blue => (0x55, 0x55, 0xFF),
            Self::Green => (0x55, 0xFF, 0x55),
            Self::Aqua => (0x55, 0xFF, 0xFF),
            Self::Red => (0xFF, 0x55, 0x55),
            Self::LightPurple => (0xFF, 0x55, 0xFF),
            Self::Yellow => (0xFF, 0xFF, 0x55),
            Self::White => (0xFF, 0xFF, 0xFF),
        }
    }

    /// Nearest named color to an arbitrary RGB triplet (Euclidean distance in RGB space).
    #[must_use]
    pub fn nearest_to_rgb(r: u8, g: u8, b: u8) -> Self {
        let mut best = Self::White;
        let mut best_dist = u32::MAX;
        for candidate in Self::ALL {
            let (cr, cg, cb) = candidate.rgb();
            let dr = i32::from(r) - i32::from(cr);
            let dg = i32::from(g) - i32::from(cg);
            let db = i32::from(b) - i32::from(cb);
            let dist = (dr * dr + dg * dg + db * db).unsigned_abs();
            if dist < best_dist {
                best_dist = dist;
                best = candidate;
            }
        }
        best
    }
}

/// Text color (named Minecraft color or 24-bit `#RRGGBB` hex color).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Color {
    Named(NamedColor),
    Rgb(u8, u8, u8),
}

impl Color {
    /// Parse a `#RRGGBB` hex color string.
    #[must_use]
    pub fn parse_hex(s: &str) -> Option<Self> {
        let hex = s.strip_prefix('#')?;
        if hex.len() != 6 || !hex.is_ascii() {
            return None;
        }
        let r = u8::from_str_radix(hex.get(0..2)?, 16).ok()?;
        let g = u8::from_str_radix(hex.get(2..4)?, 16).ok()?;
        let b = u8::from_str_radix(hex.get(4..6)?, 16).ok()?;
        Some(Self::Rgb(r, g, b))
    }

    /// Downsample to a Minecraft named color (identity for `Named`).
    #[must_use]
    pub fn to_nearest_named(self) -> NamedColor {
        match self {
            Self::Named(n) => n,
            Self::Rgb(r, g, b) => NamedColor::nearest_to_rgb(r, g, b),
        }
    }
}

/// Click interaction attached to a [`Style`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClickEvent {
    OpenUrl(String),
    RunCommand(String),
    SuggestCommand(String),
    CopyToClipboard(String),
    ChangePage(String),
}

/// Hover tooltip attached to a [`Style`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HoverEvent {
    ShowText(Box<Component>),
}

/// Text formatting and interactivity attributes. `None` inherits from parent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Style {
    pub color: Option<Color>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underlined: Option<bool>,
    pub strikethrough: Option<bool>,
    pub obfuscated: Option<bool>,
    pub click_event: Option<ClickEvent>,
    pub hover_event: Option<HoverEvent>,
    pub insertion: Option<String>,
}

impl Style {
    /// True if no fields are set.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.color.is_none()
            && self.bold.is_none()
            && self.italic.is_none()
            && self.underlined.is_none()
            && self.strikethrough.is_none()
            && self.obfuscated.is_none()
            && self.click_event.is_none()
            && self.hover_event.is_none()
            && self.insertion.is_none()
    }

    /// Convenience constructor with just a named color.
    #[must_use]
    pub fn named_color(color: NamedColor) -> Self {
        Self {
            color: Some(Color::Named(color)),
            ..Self::default()
        }
    }

    /// Resolve this style on top of an inherited parent style (`self` overrides `parent`).
    #[must_use]
    pub fn merge_over(&self, parent: &Self) -> Self {
        Self {
            color: self.color.or(parent.color),
            bold: self.bold.or(parent.bold),
            italic: self.italic.or(parent.italic),
            underlined: self.underlined.or(parent.underlined),
            strikethrough: self.strikethrough.or(parent.strikethrough),
            obfuscated: self.obfuscated.or(parent.obfuscated),
            click_event: self
                .click_event
                .clone()
                .or_else(|| parent.click_event.clone()),
            hover_event: self
                .hover_event
                .clone()
                .or_else(|| parent.hover_event.clone()),
            insertion: self.insertion.clone().or_else(|| parent.insertion.clone()),
        }
    }
}

/// Content payload of a [`Component`] node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComponentContent {
    Text(String),
    /// Minecraft 1.21.9+ player-head chat sprite object (`<skin_head>`, spec07 §4.2).
    PlayerHead {
        value: String,
        signature: String,
    },
}

/// Core platform-independent text component tree (converted to Pumpkin `TextComponent` in step 03).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Component {
    pub content: ComponentContent,
    pub style: Style,
    pub children: Vec<Component>,
}

impl Default for Component {
    fn default() -> Self {
        Self::empty()
    }
}

impl Component {
    /// An empty unstyled text component.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            content: ComponentContent::Text(String::new()),
            style: Style {
                color: None,
                bold: None,
                italic: None,
                underlined: None,
                strikethrough: None,
                obfuscated: None,
                click_event: None,
                hover_event: None,
                insertion: None,
            },
            children: Vec::new(),
        }
    }

    /// Plain unstyled text component.
    #[must_use]
    pub fn text(s: impl Into<String>) -> Self {
        Self {
            content: ComponentContent::Text(s.into()),
            style: Style::default(),
            children: Vec::new(),
        }
    }

    /// Styled text component with optional children.
    #[must_use]
    pub fn styled(s: impl Into<String>, style: Style) -> Self {
        Self {
            content: ComponentContent::Text(s.into()),
            style,
            children: Vec::new(),
        }
    }

    /// Container component with style and children (empty own text).
    #[must_use]
    pub fn container(style: Style, children: Vec<Self>) -> Self {
        Self {
            content: ComponentContent::Text(String::new()),
            style,
            children,
        }
    }

    /// The JSON text component of a [`ComponentContent::PlayerHead`]: vanilla's `object`
    /// component with a `player` profile that holds only the `textures` property, as Adventure's
    /// `ObjectContents.playerHead().profileProperty(..)` builds it for the Java plugin (no name,
    /// no id, so the client draws the given texture and resolves nothing; `hat` left at its
    /// default, drawn). An empty signature is left out.
    #[must_use]
    pub fn player_head_json(value: &str, signature: &str) -> String {
        let property = if signature.is_empty() {
            serde_json::json!({ "name": "textures", "value": value })
        } else {
            serde_json::json!({ "name": "textures", "value": value, "signature": signature })
        };
        serde_json::json!({ "player": { "properties": [property] } }).to_string()
    }

    /// Player-head chat sprite component (`<skin_head>`).
    #[must_use]
    pub fn player_head(value: impl Into<String>, signature: impl Into<String>) -> Self {
        Self {
            content: ComponentContent::PlayerHead {
                value: value.into(),
                signature: signature.into(),
            },
            style: Style::default(),
            children: Vec::new(),
        }
    }

    /// True if this node is completely empty (empty text, empty style, no children).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        matches!(&self.content, ComponentContent::Text(s) if s.is_empty())
            && self.style.is_empty()
            && self.children.is_empty()
    }

    /// Flatten to plain text (all formatting, click/hover metadata, and player heads stripped).
    #[must_use]
    pub fn to_plain(&self) -> String {
        let mut out = String::new();
        self.write_plain(&mut out);
        out
    }

    fn write_plain(&self, out: &mut String) {
        if let ComponentContent::Text(s) = &self.content {
            out.push_str(s);
        }
        for child in &self.children {
            child.write_plain(out);
        }
    }

    /// Serialize to legacy `§` color/formatting codes (RGB downsampled to nearest 16 named
    /// colors, matching Adventure's `LegacyComponentSerializer.legacySection()`).
    #[must_use]
    pub fn to_legacy(&self) -> String {
        let mut out = String::new();
        let mut emitted = LegacyState::default();
        self.write_legacy(&Style::default(), false, &mut emitted, &mut out);
        out
    }

    /// Serialize to legacy `§` codes with `§x§R§R§G§G§B§B` hex support (`BukkitComponentHelper.toLegacy`).
    #[must_use]
    pub fn to_legacy_hex(&self) -> String {
        let mut out = String::new();
        let mut emitted = LegacyState::default();
        self.write_legacy(&Style::default(), true, &mut emitted, &mut out);
        out
    }

    fn write_legacy(
        &self,
        parent_style: &Style,
        allow_hex: bool,
        emitted: &mut LegacyState,
        out: &mut String,
    ) {
        let effective = self.style.merge_over(parent_style);
        if let ComponentContent::Text(s) = &self.content
            && !s.is_empty()
        {
            let target = LegacyState::from_style(&effective, allow_hex);
            emitted.transition_to(target, out);
            out.push_str(s);
        }
        for child in &self.children {
            child.write_legacy(&effective, allow_hex, emitted, out);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LegacyColor {
    Named(NamedColor),
    Rgb(u8, u8, u8),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct LegacyState {
    color: Option<LegacyColor>,
    bold: bool,
    italic: bool,
    underlined: bool,
    strikethrough: bool,
    obfuscated: bool,
}

impl LegacyState {
    fn from_style(style: &Style, allow_hex: bool) -> Self {
        let color = style.color.map(|c| match c {
            Color::Named(n) => LegacyColor::Named(n),
            Color::Rgb(r, g, b) if allow_hex => LegacyColor::Rgb(r, g, b),
            Color::Rgb(r, g, b) => LegacyColor::Named(NamedColor::nearest_to_rgb(r, g, b)),
        });
        Self {
            color,
            bold: style.bold.unwrap_or(false),
            italic: style.italic.unwrap_or(false),
            underlined: style.underlined.unwrap_or(false),
            strikethrough: style.strikethrough.unwrap_or(false),
            obfuscated: style.obfuscated.unwrap_or(false),
        }
    }

    fn transition_to(&mut self, target: Self, out: &mut String) {
        if *self == target {
            return;
        }
        let color_changed = self.color != target.color;
        let turned_off_deco = (self.bold && !target.bold)
            || (self.italic && !target.italic)
            || (self.underlined && !target.underlined)
            || (self.strikethrough && !target.strikethrough)
            || (self.obfuscated && !target.obfuscated);

        if color_changed || turned_off_deco {
            match target.color {
                Some(LegacyColor::Named(n)) => {
                    out.push('§');
                    out.push(n.legacy_code());
                }
                Some(LegacyColor::Rgb(r, g, b)) => {
                    let mut hex = String::with_capacity(6);
                    let _ = write!(hex, "{r:02x}{g:02x}{b:02x}");
                    out.push_str("§x");
                    for ch in hex.chars() {
                        out.push('§');
                        out.push(ch);
                    }
                }
                None => {
                    out.push_str("§r");
                }
            }
            if target.obfuscated {
                out.push_str("§k");
            }
            if target.bold {
                out.push_str("§l");
            }
            if target.strikethrough {
                out.push_str("§m");
            }
            if target.underlined {
                out.push_str("§n");
            }
            if target.italic {
                out.push_str("§o");
            }
        } else {
            // Same color and no decoration turned off — emit only newly added decorations.
            if target.obfuscated && !self.obfuscated {
                out.push_str("§k");
            }
            if target.bold && !self.bold {
                out.push_str("§l");
            }
            if target.strikethrough && !self.strikethrough {
                out.push_str("§m");
            }
            if target.underlined && !self.underlined {
                out.push_str("§n");
            }
            if target.italic && !self.italic {
                out.push_str("§o");
            }
        }

        *self = target;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_head_json_is_the_vanilla_player_object() {
        let v: serde_json::Value = serde_json::from_str(&Component::player_head_json("VAL", "SIG")).expect("json");
        assert_eq!(
            v,
            serde_json::json!({"player": {"properties": [{"name": "textures", "value": "VAL", "signature": "SIG"}]}})
        );
        let v: serde_json::Value = serde_json::from_str(&Component::player_head_json("V\"\\", "")).expect("json");
        assert_eq!(v, serde_json::json!({"player": {"properties": [{"name": "textures", "value": "V\"\\"}]}}));
    }
}
