//! The command table and the Cloud-compatible dispatcher (spec06 §2.2, §2.3, §2.4, §7).
//!
//! Every Java command method is one [`Def`] (a path of literal and argument nodes). Cloud's tree
//! is derived from the table: literal children win over argument children (exclusive: once a
//! literal matches, the argument children are not tried), permission is checked while entering
//! a node (the OR of every command below it), argument parsers run next, the sender-type check
//! happens at the command node. The Pumpkin command tree only feeds the raw argument text in.

use super::perm::Perm;
use super::run::Effect;
use super::selector::{Selector, SelectorError, parse_selector, suggest_selector};
use super::{OnlinePlayer, Sender};
use crate::messages::{Component, Message, NamedColor, Style};
use crate::model::SkinVariant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Root {
    Skin,
    Skins,
    Sr,
    Skull,
}

impl Root {
    pub const ALL: [Self; 4] = [Self::Skin, Self::Skins, Self::Sr, Self::Skull];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Skin => "skin",
            Self::Skins => "skins",
            Self::Sr => "sr",
            Self::Skull => "skull",
        }
    }

    #[must_use]
    pub const fn aliases(self) -> &'static [&'static str] {
        match self {
            Self::Sr => &["skinsrestorer"],
            _ => &[],
        }
    }

    /// Match a root by name or alias (case-insensitive).
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| {
            r.name().eq_ignore_ascii_case(name)
                || r.aliases().iter().any(|a| a.eq_ignore_ascii_case(name))
        })
    }
}

/// Which senders may run a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SenderReq {
    Any,
    Player,
}

/// One command method of the Java classes (spec06 §4.38).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Cmd {
    Skin,
    SkinHelp,
    SkinHelpQuery,
    SkinSetShort,
    SkinSetShortOther,
    SkinClear,
    SkinClearOther,
    SkinRandom,
    SkinRandomOther,
    SkinSearch,
    SkinEdit,
    SkinUpload,
    SkinUpdate,
    SkinUpdateOther,
    SkinSet,
    SkinSetOther,
    SkinSetOtherVariant,
    SkinUrl,
    SkinUrlVariant,
    SkinUndo,
    SkinUndoOther,
    SkinHistory,
    SkinHistoryOther,
    SkinFavourite,
    SkinFavouriteOther,
    SkinFavourites,
    SkinFavouritesOther,
    SkinMenu,
    SkinNotification,
    Skins,
    Sr,
    SrHelp,
    SrHelpQuery,
    SrReload,
    SrDocsPermissions,
    SrStatus,
    SrDropPlayer,
    SrDropSkin,
    SrInfoPlayer,
    SrInfoSkin,
    SrApplySkin,
    SrCreateCustom,
    SrCreateCustomVariant,
    SrSetCustomName,
    SrPurgeOldData,
    SrDump,
    Skull,
    SkullHelp,
    SkullHelpQuery,
    SkullGetShort,
    SkullGetShortOther,
    SkullRandom,
    SkullRandomOther,
    SkullGet,
    SkullGetOther,
    SkullGetOtherVariant,
    SkullUrl,
    SkullUrlVariant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArgKind {
    /// Cloud `StringParser` SINGLE.
    Word,
    /// `@Quoted String`.
    Quoted,
    /// `@Greedy String`.
    Greedy,
    Int,
    Variant,
    Selector,
}

#[derive(Debug, Clone, Copy)]
enum N {
    /// A literal with its aliases (the first name is the primary one).
    L(&'static [&'static str]),
    /// A required argument.
    A(&'static str, ArgKind),
    /// An optional trailing argument (`[name]`); the shorter command is a separate [`Def`].
    O(&'static str, ArgKind),
}

impl N {
    fn display(self) -> String {
        match self {
            Self::L(names) => names.first().copied().unwrap_or("").to_string(),
            Self::A(n, _) => format!("<{n}>"),
            Self::O(n, _) => format!("[{n}]"),
        }
    }

    fn is_literal(self) -> bool {
        matches!(self, Self::L(_))
    }
}

/// A command definition.
#[derive(Debug, Clone, Copy)]
pub struct Def {
    pub cmd: Cmd,
    pub root: Root,
    nodes: &'static [N],
    pub perm: Perm,
    pub sender: SenderReq,
    /// Cooldown group (`@SRCooldownGroup`).
    pub group: Option<&'static str>,
    /// Help description (`@CommandDescription`); `None` hides the command from help.
    pub desc: Option<Message>,
    /// The shorter half of an optional-argument pair: not listed in help.
    pub help_hidden: bool,
    /// `@ConsoleOnly`.
    pub console_only: bool,
}

const fn d(
    cmd: Cmd,
    root: Root,
    nodes: &'static [N],
    perm: Perm,
    sender: SenderReq,
    group: Option<&'static str>,
    desc: Option<Message>,
) -> Def {
    Def { cmd, root, nodes, perm, sender, group, desc, help_hidden: false, console_only: false }
}

static FALLBACK_DEF: Def = d(Cmd::Skin, Root::Skin, &[], Perm::Skin, SenderReq::Any, None, None);

const fn hidden(mut def: Def) -> Def {
    def.help_hidden = true;
    def
}

const fn console_only(mut def: Def) -> Def {
    def.console_only = true;
    def
}

use ArgKind as K;
use Message as M;
use Root::{Skin as RSkin, Skins as RSkins, Skull as RSkull, Sr as RSr};
use SenderReq::{Any, Player as Pl};

const SKIN: Option<&str> = Some("skin");
const SKULL_G: Option<&str> = Some("skull");

const SKIN_NAME: N = N::A("skinName", K::Quoted);
const SELECTOR: N = N::A("selector", K::Selector);
const VARIANT: N = N::A("skinVariant", K::Variant);
const OPT_VARIANT: N = N::O("skinVariant", K::Variant);
const HELP: N = N::L(&["help"]);

/// The table (spec06 §4.38). Order is irrelevant for parsing; help sorts by syntax.
pub const DEFS: &[Def] = &[
    // /skin
    d(Cmd::Skin, RSkin, &[], Perm::Skin, Any, None, None),
    hidden(d(Cmd::SkinHelp, RSkin, &[HELP], Perm::Skin, Any, None, Some(M::HelpSkin))),
    d(Cmd::SkinHelpQuery, RSkin, &[HELP, N::O("query", K::Greedy)], Perm::Skin, Any, None, Some(M::HelpSkin)),
    d(Cmd::SkinSetShort, RSkin, &[SKIN_NAME], Perm::SkinSet, Pl, SKIN, Some(M::HelpSkinSet)),
    d(Cmd::SkinSetShortOther, RSkin, &[SKIN_NAME, SELECTOR], Perm::SkinSetOther, Pl, SKIN, Some(M::HelpSkinSetOther)),
    d(Cmd::SkinClear, RSkin, &[N::L(&["clear", "reset"])], Perm::SkinClear, Pl, SKIN, Some(M::HelpSkinClear)),
    d(Cmd::SkinClearOther, RSkin, &[N::L(&["clear", "reset"]), SELECTOR], Perm::SkinClearOther, Any, SKIN, Some(M::HelpSkinClearOther)),
    d(Cmd::SkinRandom, RSkin, &[N::L(&["random"])], Perm::SkinRandom, Pl, SKIN, Some(M::HelpSkinRandom)),
    d(Cmd::SkinRandomOther, RSkin, &[N::L(&["random"]), SELECTOR], Perm::SkinRandomOther, Any, SKIN, Some(M::HelpSkinRandomOther)),
    d(Cmd::SkinSearch, RSkin, &[N::L(&["search"]), N::A("searchString", K::Greedy)], Perm::SkinSearch, Any, SKIN, Some(M::HelpSkinSearch)),
    d(Cmd::SkinEdit, RSkin, &[N::L(&["edit"])], Perm::SkinEdit, Pl, SKIN, Some(M::HelpSkinEdit)),
    d(Cmd::SkinUpload, RSkin, &[N::L(&["upload"])], Perm::SkinSetUrl, Pl, None, Some(M::HelpSkinUpload)),
    d(Cmd::SkinUpdate, RSkin, &[N::L(&["update", "refresh"])], Perm::SkinUpdate, Pl, SKIN, Some(M::HelpSkinUpdate)),
    d(Cmd::SkinUpdateOther, RSkin, &[N::L(&["update", "refresh"]), SELECTOR], Perm::SkinUpdateOther, Any, SKIN, Some(M::HelpSkinUpdateOther)),
    d(Cmd::SkinSet, RSkin, &[N::L(&["set", "select"]), SKIN_NAME], Perm::SkinSet, Pl, SKIN, Some(M::HelpSkinSet)),
    d(Cmd::SkinSetOther, RSkin, &[N::L(&["set", "select"]), SKIN_NAME, SELECTOR], Perm::SkinSetOther, Any, SKIN, Some(M::HelpSkinSetOther)),
    d(Cmd::SkinSetOtherVariant, RSkin, &[N::L(&["set", "select"]), SKIN_NAME, SELECTOR, VARIANT], Perm::SkinSetOther, Any, SKIN, Some(M::HelpSkinSetOther)),
    hidden(d(Cmd::SkinUrl, RSkin, &[N::L(&["url"]), N::A("url", K::Quoted)], Perm::SkinSetUrl, Pl, SKIN, Some(M::HelpSkinSetUrl))),
    d(Cmd::SkinUrlVariant, RSkin, &[N::L(&["url"]), N::A("url", K::Quoted), OPT_VARIANT], Perm::SkinSetUrl, Pl, SKIN, Some(M::HelpSkinSetUrl)),
    d(Cmd::SkinUndo, RSkin, &[N::L(&["undo", "revert"])], Perm::SkinUndo, Pl, SKIN, Some(M::HelpSkinUndo)),
    d(Cmd::SkinUndoOther, RSkin, &[N::L(&["undo", "revert"]), SELECTOR], Perm::SkinUndoOther, Any, SKIN, Some(M::HelpSkinUndoOther)),
    d(Cmd::SkinHistory, RSkin, &[N::L(&["history"])], Perm::SkinUndo, Pl, SKIN, Some(M::HelpSkinUndo)),
    d(Cmd::SkinHistoryOther, RSkin, &[N::L(&["history"]), SELECTOR], Perm::SkinUndoOther, Any, SKIN, Some(M::HelpSkinUndoOther)),
    d(Cmd::SkinFavourite, RSkin, &[N::L(&["favourite"])], Perm::SkinFavourite, Pl, SKIN, Some(M::HelpSkinFavourite)),
    d(Cmd::SkinFavouriteOther, RSkin, &[N::L(&["favourite"]), SELECTOR], Perm::SkinFavouriteOther, Any, SKIN, Some(M::HelpSkinFavouriteOther)),
    d(Cmd::SkinFavourites, RSkin, &[N::L(&["favourites"])], Perm::SkinFavourite, Pl, SKIN, Some(M::HelpSkinFavourite)),
    d(Cmd::SkinFavouritesOther, RSkin, &[N::L(&["favourites"]), SELECTOR], Perm::SkinFavouriteOther, Any, SKIN, Some(M::HelpSkinFavouriteOther)),
    d(Cmd::SkinMenu, RSkin, &[N::L(&["menu", "gui"])], Perm::Skins, Pl, None, None),
    d(Cmd::SkinNotification, RSkin, &[N::L(&["notification"]), N::L(&["ignore-cracked-client"])], Perm::Skin, Pl, None, None),
    // /skins
    d(Cmd::Skins, RSkins, &[], Perm::Skins, Pl, None, Some(M::HelpSkins)),
    // /sr
    d(Cmd::Sr, RSr, &[], Perm::Sr, Any, None, None),
    hidden(d(Cmd::SrHelp, RSr, &[HELP], Perm::Sr, Any, None, Some(M::HelpSr))),
    d(Cmd::SrHelpQuery, RSr, &[HELP, N::O("query", K::Greedy)], Perm::Sr, Any, None, Some(M::HelpSr)),
    d(Cmd::SrReload, RSr, &[N::L(&["reload"])], Perm::SrReload, Any, None, Some(M::HelpSrReload)),
    d(Cmd::SrDocsPermissions, RSr, &[N::L(&["docs"]), N::L(&["permissions"])], Perm::Sr, Any, None, None),
    d(Cmd::SrStatus, RSr, &[N::L(&["status"])], Perm::SrStatus, Any, None, Some(M::HelpSrStatus)),
    d(Cmd::SrDropPlayer, RSr, &[N::L(&["drop", "remove"]), N::L(&["player"]), N::A("target", K::Word)], Perm::SrDrop, Any, None, Some(M::HelpSrDrop)),
    d(Cmd::SrDropSkin, RSr, &[N::L(&["drop", "remove"]), N::L(&["skin"]), N::A("target", K::Word)], Perm::SrDrop, Any, None, Some(M::HelpSrDrop)),
    d(Cmd::SrInfoPlayer, RSr, &[N::L(&["info", "props", "lookup"]), N::L(&["player"]), N::A("input", K::Word)], Perm::SrInfo, Any, None, Some(M::HelpSrInfo)),
    d(Cmd::SrInfoSkin, RSr, &[N::L(&["info", "props", "lookup"]), N::L(&["skin"]), N::A("input", K::Word)], Perm::SrInfo, Any, None, Some(M::HelpSrInfo)),
    d(Cmd::SrApplySkin, RSr, &[N::L(&["applyskin"]), SELECTOR], Perm::SrApplySkin, Any, None, Some(M::HelpSrApplySkin)),
    d(Cmd::SrCreateCustom, RSr, &[N::L(&["createcustom"]), N::A("skinName", K::Word), N::A("skinInput", K::Quoted)], Perm::SrCreateCustom, Any, None, Some(M::HelpSrCreateCustom)),
    d(Cmd::SrCreateCustomVariant, RSr, &[N::L(&["createcustom"]), N::A("skinName", K::Word), N::A("skinInput", K::Quoted), VARIANT], Perm::SrCreateCustom, Any, None, Some(M::HelpSrCreateCustom)),
    d(Cmd::SrSetCustomName, RSr, &[N::L(&["setcustomname"]), N::A("skinName", K::Word), N::A("displayName", K::Greedy)], Perm::SrCreateCustom, Any, None, Some(M::HelpSrCreateCustom)),
    console_only(d(Cmd::SrPurgeOldData, RSr, &[N::L(&["purgeolddata"]), N::A("days", K::Int)], Perm::SrPurgeOldData, Any, None, Some(M::HelpSrPurgeOldData))),
    d(Cmd::SrDump, RSr, &[N::L(&["dump"])], Perm::SrDump, Any, None, Some(M::HelpSrDump)),
    // /skull
    d(Cmd::Skull, RSkull, &[], Perm::Skull, Any, None, None),
    hidden(d(Cmd::SkullHelp, RSkull, &[HELP], Perm::Skull, Any, None, Some(M::HelpSkull))),
    d(Cmd::SkullHelpQuery, RSkull, &[HELP, N::O("query", K::Greedy)], Perm::Skull, Any, None, Some(M::HelpSkull)),
    d(Cmd::SkullGetShort, RSkull, &[SKIN_NAME], Perm::SkullGet, Pl, SKULL_G, Some(M::HelpSkullGet)),
    d(Cmd::SkullGetShortOther, RSkull, &[SKIN_NAME, SELECTOR], Perm::SkullGetOther, Pl, SKULL_G, Some(M::HelpSkullGetOther)),
    d(Cmd::SkullRandom, RSkull, &[N::L(&["random"])], Perm::SkullRandom, Pl, SKULL_G, Some(M::HelpSkullRandom)),
    d(Cmd::SkullRandomOther, RSkull, &[N::L(&["random"]), SELECTOR], Perm::SkullRandomOther, Any, SKULL_G, Some(M::HelpSkullRandomOther)),
    d(Cmd::SkullGet, RSkull, &[N::L(&["get", "give"]), SKIN_NAME], Perm::SkullGet, Pl, SKULL_G, Some(M::HelpSkullGet)),
    d(Cmd::SkullGetOther, RSkull, &[N::L(&["get", "give"]), SKIN_NAME, SELECTOR], Perm::SkullGetOther, Any, SKULL_G, Some(M::HelpSkullGetOther)),
    d(Cmd::SkullGetOtherVariant, RSkull, &[N::L(&["get", "give"]), SKIN_NAME, SELECTOR, VARIANT], Perm::SkullGetOther, Any, SKULL_G, Some(M::HelpSkullGetOther)),
    hidden(d(Cmd::SkullUrl, RSkull, &[N::L(&["url"]), N::A("url", K::Quoted)], Perm::SkullGetUrl, Pl, SKULL_G, Some(M::HelpSkullGetUrl))),
    d(Cmd::SkullUrlVariant, RSkull, &[N::L(&["url"]), N::A("url", K::Quoted), OPT_VARIANT], Perm::SkullGetUrl, Pl, SKULL_G, Some(M::HelpSkullGetUrl)),
];

impl Cmd {
    /// The definition of this command.
    #[must_use]
    pub fn def(self) -> &'static Def {
        // `DEFS` has one entry per variant (tested); the first entry is a never-taken fallback.
        DEFS.iter().find(|d| d.cmd == self).unwrap_or(&FALLBACK_DEF)
    }

    /// `help <query>` (the greedy form).
    #[must_use]
    pub fn is_help_query(self) -> bool {
        matches!(self, Self::SkinHelpQuery | Self::SrHelpQuery | Self::SkullHelpQuery)
    }
}

/// A parsed argument value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgValue {
    Text(String),
    Int(i32),
    Variant(SkinVariant),
    Selector(Selector),
}

/// Parsed arguments by name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Args(Vec<(&'static str, ArgValue)>);

impl Args {
    fn get(&self, name: &str) -> Option<&ArgValue> {
        self.0.iter().find(|(n, _)| *n == name).map(|(_, v)| v)
    }

    #[must_use]
    pub fn text(&self, name: &str) -> Option<&str> {
        match self.get(name) {
            Some(ArgValue::Text(s)) => Some(s),
            _ => None,
        }
    }

    #[must_use]
    pub fn selector(&self, name: &str) -> Option<&Selector> {
        match self.get(name) {
            Some(ArgValue::Selector(s)) => Some(s),
            _ => None,
        }
    }

    #[must_use]
    pub fn variant(&self, name: &str) -> Option<SkinVariant> {
        match self.get(name) {
            Some(ArgValue::Variant(v)) => Some(*v),
            _ => None,
        }
    }

    #[must_use]
    pub fn int(&self, name: &str) -> Option<i32> {
        match self.get(name) {
            Some(ArgValue::Int(i)) => Some(*i),
            _ => None,
        }
    }

    pub fn push(&mut self, name: &'static str, value: ArgValue) {
        self.0.push((name, value));
    }
}

/// A successful parse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed {
    pub root: Root,
    pub cmd: Cmd,
    pub args: Args,
}

/// Why an argument failed to parse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgError {
    Selector(SelectorError),
    /// `'<input>' is not one of the following: classic, slim`.
    Variant(String),
    /// `'<input>' is not a valid number in the range -2147483648 to 2147483647`.
    Int(String),
    /// A quote that is never closed.
    UnclosedQuote(String),
}

/// A dispatch failure (`InvalidSyntaxException`, `NoPermissionException`,
/// `InvalidCommandSenderException`, `ArgumentParseException`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DispatchError {
    /// The syntax of the longest parsed chain plus its children, without the leading slash.
    InvalidSyntax(String),
    NoPermission,
    OnlyPlayer,
    InvalidArgument(ArgError),
}

impl DispatchError {
    /// The message Cloud (or the SR override) shows (spec06 §2.4 / Q1: the selector errors show
    /// their intended text, not Cloud's `null`).
    #[must_use]
    pub fn to_effect(&self) -> Effect {
        let red = || Style::named_color(NamedColor::Red);
        let gray = || Style::named_color(NamedColor::Gray);
        match self {
            Self::OnlyPlayer => Effect::send(Message::OnlyAllowedOnPlayer),
            Self::NoPermission => Effect::Component(Component::styled(
                "I'm sorry, but you do not have permission to perform this command.",
                red(),
            )),
            Self::InvalidSyntax(syntax) => Effect::Component(Component::container(
                red(),
                vec![
                    Component::text("Invalid command syntax. Correct command syntax is: "),
                    Component::styled(format!("/{syntax}"), gray()),
                    Component::text("."),
                ],
            )),
            Self::InvalidArgument(ArgError::Selector(SelectorError::UnknownPlayer(name))) => {
                Effect::Send(Message::CommandUnknownPlayer, vec![crate::messages::Placeholder::unparsed("name", name.clone())])
            }
            Self::InvalidArgument(ArgError::Selector(SelectorError::NoTargets)) => {
                Effect::send(Message::CommandNoTargetsSupplied)
            }
            Self::InvalidArgument(e) => {
                let cause = match e {
                    ArgError::Variant(i) => {
                        format!("'{i}' is not one of the following: classic, slim")
                    }
                    ArgError::Int(i) => format!(
                        "'{i}' is not a valid number in the range -2147483648 to 2147483647"
                    ),
                    ArgError::UnclosedQuote(i) => {
                        format!("'{i}' is not a valid string of type quoted string")
                    }
                    ArgError::Selector(_) => String::new(),
                };
                Effect::Component(Component::container(
                    red(),
                    vec![
                        Component::text("Invalid command argument: "),
                        Component::styled(cause, gray()),
                        Component::text("."),
                    ],
                ))
            }
        }
    }
}

/// Everything the dispatcher needs to know about the sender.
pub struct DispatchCtx<'a> {
    pub sender: &'a Sender,
    pub online: &'a [OnlinePlayer],
    /// Permission lookup (the plugin resolves it through the host, no lock held).
    pub has: &'a dyn Fn(Perm) -> bool,
    /// `playerStorage.isOfflineModeWarningDismissed(sender)` (for `/skin notification ...`).
    pub offline_warning_dismissed: bool,
}

impl DispatchCtx<'_> {
    /// `@CommandPermission` (and the `@UndismissedOfflineModeWarning` predicate).
    fn permitted(&self, def: &Def) -> bool {
        if def.cmd == Cmd::SkinNotification {
            return self.sender.is_player()
                && (self.has)(Perm::Skin)
                && !self.offline_warning_dismissed;
        }
        (self.has)(def.perm)
    }

    fn sender_ok(&self, def: &Def) -> bool {
        def.sender == SenderReq::Any || self.sender.is_player()
    }
}

/// Raw input cursor (Cloud `CommandInput`).
struct Input<'a> {
    rest: &'a str,
}

impl<'a> Input<'a> {
    fn new(s: &'a str) -> Self {
        Self { rest: s.trim_start_matches(' ') }
    }

    fn is_empty(&self) -> bool {
        self.rest.trim_matches(' ').is_empty()
    }

    fn peek_token(&self) -> &'a str {
        self.rest.split(' ').next().unwrap_or("")
    }

    fn read_token(&mut self) -> &'a str {
        let token = self.peek_token();
        self.rest = self.rest.get(token.len()..).unwrap_or("").trim_start_matches(' ');
        token
    }

    /// `@Quoted`: a leading `"` or `'` starts a quoted string (backslash escapes), otherwise one token.
    fn read_quoted(&mut self) -> Result<String, String> {
        let mut chars = self.rest.char_indices();
        let Some((_, quote)) = chars.next() else { return Ok(String::new()) };
        if quote != '"' && quote != '\'' {
            return Ok(self.read_token().to_string());
        }
        let mut out = String::new();
        let mut escaped = false;
        for (i, c) in chars {
            if escaped {
                out.push(c);
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == quote {
                let end = i + c.len_utf8();
                self.rest = self.rest.get(end..).unwrap_or("").trim_start_matches(' ');
                return Ok(out);
            } else {
                out.push(c);
            }
        }
        let bad = self.read_token().to_string();
        Err(bad)
    }

    fn read_greedy(&mut self) -> String {
        let all = self.rest.trim_end_matches(' ').to_string();
        self.rest = "";
        all
    }
}

fn parse_arg(kind: ArgKind, input: &mut Input<'_>, ctx: &DispatchCtx<'_>) -> Result<ArgValue, ArgError> {
    match kind {
        ArgKind::Word => Ok(ArgValue::Text(input.read_token().to_string())),
        ArgKind::Quoted => input.read_quoted().map(ArgValue::Text).map_err(ArgError::UnclosedQuote),
        ArgKind::Greedy => Ok(ArgValue::Text(input.read_greedy())),
        ArgKind::Int => {
            let t = input.read_token();
            t.parse::<i32>().map(ArgValue::Int).map_err(|_| ArgError::Int(t.to_string()))
        }
        ArgKind::Variant => {
            let t = input.read_token();
            SkinVariant::parse(t).map(ArgValue::Variant).ok_or_else(|| ArgError::Variant(t.to_string()))
        }
        ArgKind::Selector => {
            let t = input.read_token();
            parse_selector(t, ctx.online).map(ArgValue::Selector).map_err(ArgError::Selector)
        }
    }
}

fn node_kind(n: N) -> Option<ArgKind> {
    match n {
        N::A(_, k) | N::O(_, k) => Some(k),
        N::L(_) => None,
    }
}

fn node_name(n: N) -> &'static str {
    match n {
        N::A(name, _) | N::O(name, _) => name,
        N::L(names) => names.first().copied().unwrap_or(""),
    }
}

/// The state of a descent through the table.
struct Walk {
    cands: Vec<&'static Def>,
    depth: usize,
    chain: Vec<String>,
    args: Args,
}

fn node_at(def: &Def, depth: usize) -> Option<N> {
    def.nodes.get(depth).copied()
}

fn subtree_permitted(defs: &[&'static Def], ctx: &DispatchCtx<'_>) -> bool {
    defs.iter().any(|d| ctx.permitted(d))
}

/// Walk all the input. Stops with the Cloud error at the first problem.
fn walk(root: Root, input: &mut Input<'_>, ctx: &DispatchCtx<'_>) -> Result<Walk, DispatchError> {
    let mut w = Walk {
        cands: DEFS.iter().filter(|d| d.root == root).collect(),
        depth: 0,
        chain: vec![root.name().to_string()],
        args: Args::default(),
    };
    while !input.is_empty() {
        let token = input.peek_token();
        let conts: Vec<&'static Def> =
            w.cands.iter().copied().filter(|d| d.nodes.len() > w.depth).collect();
        let lit: Vec<&'static Def> = conts
            .iter()
            .copied()
            .filter(|d| match node_at(d, w.depth) {
                Some(N::L(names)) => names.iter().any(|n| n.eq_ignore_ascii_case(token)),
                _ => false,
            })
            .collect();
        if !lit.is_empty() {
            if !subtree_permitted(&lit, ctx) {
                return Err(DispatchError::NoPermission);
            }
            let primary = lit.first().and_then(|d| node_at(d, w.depth)).map(N::display);
            w.chain.push(primary.unwrap_or_default());
            input.read_token();
            w.cands = lit;
            w.depth += 1;
            continue;
        }
        let args_c: Vec<&'static Def> = conts
            .iter()
            .copied()
            .filter(|d| node_at(d, w.depth).is_some_and(|n| !n.is_literal()))
            .collect();
        let Some(first) = args_c.first().and_then(|d| node_at(d, w.depth)) else {
            return Err(DispatchError::InvalidSyntax(format!(
                "{}{}",
                w.chain.join(" "),
                syntax_tail(&w.cands, w.depth)
            )));
        };
        if !subtree_permitted(&args_c, ctx) {
            return Err(DispatchError::NoPermission);
        }
        let Some(kind) = node_kind(first) else {
            return Err(DispatchError::InvalidSyntax(w.chain.join(" ")));
        };
        let value = parse_arg(kind, input, ctx).map_err(DispatchError::InvalidArgument)?;
        w.args.push(node_name(first), value);
        w.chain.push(first.display());
        w.cands = args_c;
        w.depth += 1;
    }
    Ok(w)
}

/// `StandardCommandSyntaxFormatter`: the parsed chain followed by the children of the node
/// (approximation: alternatives are written `(a|b)`, optional continuations in `[...]`).
fn syntax_tail(cands: &[&'static Def], depth: usize) -> String {
    let mut next: Vec<N> = Vec::new();
    for d in cands {
        if let Some(n) = node_at(d, depth)
            && !next.iter().any(|m| m.display() == n.display())
        {
            next.push(n);
        }
    }
    let ends_here = cands.iter().any(|d| d.nodes.len() == depth);
    match next.as_slice() {
        [] => String::new(),
        [only] => {
            let sub: Vec<&'static Def> = cands
                .iter()
                .copied()
                .filter(|d| node_at(d, depth).is_some_and(|n| n.display() == only.display()))
                .collect();
            let text = format!("{}{}", only.display(), tail_suffix(&syntax_tail(&sub, depth + 1)));
            if ends_here && !text.starts_with('[') { format!(" [{text}]") } else { format!(" {text}") }
        }
        many => {
            let alts: Vec<String> = many.iter().map(|n| n.display()).collect();
            let text = format!("({})", alts.join("|"));
            if ends_here { format!(" [{text}]") } else { format!(" {text}") }
        }
    }
}

fn tail_suffix(s: &str) -> &str {
    s
}

/// Run the whole line `input` (everything after the root word) for `root`.
pub fn dispatch(root: Root, input: &str, ctx: &DispatchCtx<'_>) -> Result<Parsed, DispatchError> {
    let mut cursor = Input::new(input);
    let w = walk(root, &mut cursor, ctx)?;
    let Some(def) = w.cands.iter().copied().find(|d| d.nodes.len() == w.depth) else {
        let syntax = format!("{}{}", w.chain.join(" "), syntax_tail(&w.cands, w.depth));
        return Err(DispatchError::InvalidSyntax(syntax));
    };
    if !ctx.permitted(def) {
        return Err(DispatchError::NoPermission);
    }
    if !ctx.sender_ok(def) {
        return Err(DispatchError::OnlyPlayer);
    }
    Ok(Parsed { root, cmd: def.cmd, args: w.args })
}

/// Completions for the text after the root word (`input` is everything typed so far). The values
/// are full replacements of the whole text (the host replaces the argument text, not the token).
#[must_use]
pub fn suggest(root: Root, input: &str, ctx: &DispatchCtx<'_>) -> Vec<String> {
    // The greedy `query` of `help` swallows the rest of the line: suggest against all of it.
    if let Some((first, rest)) = input.split_once(' ')
        && first.eq_ignore_ascii_case("help")
        && DEFS.iter().any(|d| d.root == root && d.cmd.is_help_query())
    {
        let lower = rest.to_lowercase();
        let mut out: Vec<String> = Vec::new();
        for s in help_query_suggestions(root, ctx) {
            if s.to_lowercase().starts_with(&lower) && !out.contains(&s) {
                out.push(format!("{first} {s}"));
            }
        }
        return out;
    }
    let (done, partial) = match input.rfind(' ') {
        Some(i) => (input.get(..i).unwrap_or(""), input.get(i + 1..).unwrap_or("")),
        None => ("", input),
    };
    let mut cursor = Input::new(done);
    // Errors while walking the finished tokens: nothing to suggest (Cloud suggests nothing).
    let Ok(w) = walk(root, &mut cursor, ctx) else { return Vec::new() };
    let lead = if done.is_empty() { String::new() } else { format!("{} ", done.trim_end_matches(' ')) };
    let lower = partial.to_lowercase();
    let conts: Vec<&'static Def> = w
        .cands
        .iter()
        .copied()
        .filter(|d| d.nodes.len() > w.depth && ctx.sender_ok(d) && ctx.permitted(d))
        .collect();
    let mut out: Vec<String> = Vec::new();
    let push = |s: String, out: &mut Vec<String>| {
        if !out.contains(&s) {
            out.push(s);
        }
    };
    for d in &conts {
        match node_at(d, w.depth) {
            Some(N::L(names)) => {
                for n in names {
                    if n.starts_with(&lower) {
                        push(format!("{lead}{n}"), &mut out);
                    }
                }
            }
            Some(N::A(_, ArgKind::Selector) | N::O(_, ArgKind::Selector)) => {
                let names: Vec<String> = ctx.online.iter().map(|p| p.name.clone()).collect();
                for s in suggest_selector(partial, &names) {
                    push(format!("{lead}{s}"), &mut out);
                }
            }
            Some(N::A(_, ArgKind::Variant) | N::O(_, ArgKind::Variant)) => {
                for v in ["classic", "slim"] {
                    if v.starts_with(&lower) {
                        push(format!("{lead}{v}"), &mut out);
                    }
                }
            }
            Some(N::O("query", ArgKind::Greedy)) => {
                for s in help_query_suggestions(root, ctx) {
                    if s.to_lowercase().starts_with(&lower) {
                        push(format!("{lead}{s}"), &mut out);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Every help description key (the plugin translates these for `help_effects`).
#[must_use]
pub fn help_messages() -> Vec<Message> {
    let mut out: Vec<Message> = Vec::new();
    for d in DEFS {
        if let Some(m) = d.desc
            && !out.contains(&m)
        {
            out.push(m);
        }
    }
    out
}

/// The syntax string of a definition (`skin set <skinName> <selector>`), with the primary names.
#[must_use]
pub fn syntax_of(def: &Def) -> String {
    let mut parts = vec![def.root.name().to_string()];
    parts.extend(def.nodes.iter().map(|n| n.display()));
    parts.join(" ")
}

/// `suggestHelpQueries` (spec06 §3.4): the syntax of every command the sender may use (the
/// description filter is not applied; permission and sender type are).
#[must_use]
pub fn help_query_suggestions(root: Root, ctx: &DispatchCtx<'_>) -> Vec<String> {
    let mut list: Vec<String> = DEFS
        .iter()
        .filter(|d| d.root == root && !d.help_hidden && !d.nodes.is_empty())
        .filter(|d| ctx.sender_ok(d) && ctx.permitted(d))
        .map(syntax_of)
        .collect();
    list.sort();
    list.dedup();
    list
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use uuid::Uuid;

    fn online() -> Vec<OnlinePlayer> {
        vec![
            OnlinePlayer { uuid: Uuid::from_u128(1), name: "Alice".into() },
            OnlinePlayer { uuid: Uuid::from_u128(2), name: "Bob".into() },
        ]
    }

    fn player() -> Sender {
        Sender::Player { uuid: Uuid::from_u128(1), name: "Alice".into() }
    }

    fn run(root: Root, line: &str, sender: &Sender, allowed: &[Perm]) -> Result<Parsed, DispatchError> {
        let set: HashSet<Perm> = allowed.iter().copied().collect();
        let on = online();
        let has = |p: Perm| matches!(sender, Sender::Console) || set.contains(&p);
        let ctx = DispatchCtx { sender, online: &on, has: &has, offline_warning_dismissed: false };
        dispatch(root, line, &ctx)
    }

    const PLAYER_PERMS: &[Perm] = &[
        Perm::Skin, Perm::SkinSet, Perm::SkinSetUrl, Perm::SkinClear, Perm::SkinUndo,
        Perm::SkinFavourite, Perm::SkinRandom, Perm::SkinUpdate, Perm::SkinSearch, Perm::SkinEdit,
        Perm::Skins,
    ];

    #[test]
    fn every_command_has_exactly_one_definition() {
        let mut seen = HashSet::new();
        for d in DEFS {
            assert!(seen.insert(d.cmd), "{:?} twice", d.cmd);
            assert_eq!(Cmd::def(d.cmd).cmd, d.cmd);
        }
        assert_eq!(DEFS.len(), 58);
    }

    #[test]
    fn literal_beats_argument_and_short_form_is_the_fallback() {
        let p = run(Root::Skin, "clear", &player(), PLAYER_PERMS).unwrap();
        assert_eq!(p.cmd, Cmd::SkinClear);
        let p = run(Root::Skin, "RESET", &player(), PLAYER_PERMS).unwrap();
        assert_eq!(p.cmd, Cmd::SkinClear);
        let p = run(Root::Skin, "Notch", &player(), PLAYER_PERMS).unwrap();
        assert_eq!(p.cmd, Cmd::SkinSetShort);
        assert_eq!(p.args.text("skinName"), Some("Notch"));
        // a reserved word is never a skin name (spec06 §4.3), `set` is the way out
        let p = run(Root::Skin, "set clear", &player(), PLAYER_PERMS).unwrap();
        assert_eq!(p.cmd, Cmd::SkinSet);
        assert_eq!(p.args.text("skinName"), Some("clear"));
    }

    #[test]
    fn quoted_skin_names_and_urls() {
        let p = run(Root::Skin, "set \"my skin\"", &player(), PLAYER_PERMS).unwrap();
        assert_eq!(p.args.text("skinName"), Some("my skin"));
        let p = run(Root::Skin, "set 'a\\'b'", &player(), PLAYER_PERMS).unwrap();
        assert_eq!(p.args.text("skinName"), Some("a'b"));
        let p = run(Root::Skin, "https://i.imgur.com/a.png", &player(), PLAYER_PERMS).unwrap();
        assert_eq!(p.args.text("skinName"), Some("https://i.imgur.com/a.png"));
        assert_eq!(
            run(Root::Skin, "set \"open", &player(), PLAYER_PERMS),
            Err(DispatchError::InvalidArgument(ArgError::UnclosedQuote("\"open".into())))
        );
    }

    #[test]
    fn extra_tokens_are_invalid_syntax_with_the_chain() {
        let all: Vec<Perm> = super::super::perm::ALL.to_vec();
        let err = run(Root::Skin, "a Bob c", &player(), &all).unwrap_err();
        assert_eq!(err, DispatchError::InvalidSyntax("skin <skinName> <selector>".into()));
        let err = run(Root::Sr, "bogus", &player(), &all).unwrap_err();
        assert!(matches!(err, DispatchError::InvalidSyntax(ref s) if s.starts_with("sr ")), "{err:?}");
        let err = run(Root::Skins, "x", &player(), &all).unwrap_err();
        assert_eq!(err, DispatchError::InvalidSyntax("skins".into()));
    }

    #[test]
    fn missing_arguments_list_the_children() {
        let err = run(Root::Skin, "set", &player(), PLAYER_PERMS).unwrap_err();
        match err {
            DispatchError::InvalidSyntax(s) => assert_eq!(s, "skin set <skinName> [<selector> [<skinVariant>]]"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn permission_is_checked_per_node_before_arguments() {
        // no .other permission: the selector argument is refused before it is parsed
        assert_eq!(
            run(Root::Skin, "clear Bob", &player(), PLAYER_PERMS),
            Err(DispatchError::NoPermission)
        );
        assert_eq!(
            run(Root::Skin, "clear Nobody", &player(), PLAYER_PERMS),
            Err(DispatchError::NoPermission)
        );
        // a sender without `command` can still `set` (spec06 §7.5)
        let only_set = [Perm::SkinSet];
        assert_eq!(run(Root::Skin, "Notch", &player(), &only_set).unwrap().cmd, Cmd::SkinSetShort);
        assert_eq!(run(Root::Skin, "", &player(), &only_set), Err(DispatchError::NoPermission));
    }

    #[test]
    fn sender_type_is_checked_at_the_command_node() {
        // console `/skin Foo` -> ONLY_ALLOWED_ON_PLAYER, console `/skin set Foo Alice` works (Q8)
        assert_eq!(run(Root::Skin, "Notch", &Sender::Console, &[]), Err(DispatchError::OnlyPlayer));
        assert_eq!(run(Root::Skin, "Notch Alice", &Sender::Console, &[]), Err(DispatchError::OnlyPlayer));
        assert_eq!(run(Root::Skin, "set Notch Alice", &Sender::Console, &[]).unwrap().cmd, Cmd::SkinSetOther);
        assert_eq!(run(Root::Skin, "clear Alice", &Sender::Console, &[]).unwrap().cmd, Cmd::SkinClearOther);
        assert_eq!(run(Root::Skull, "Notch", &Sender::Console, &[]), Err(DispatchError::OnlyPlayer));
        assert_eq!(run(Root::Skin, "random", &Sender::Console, &[]), Err(DispatchError::OnlyPlayer));
    }

    #[test]
    fn argument_errors_use_the_cloud_texts() {
        let all: Vec<Perm> = super::super::perm::ALL.to_vec();
        assert_eq!(
            run(Root::Skin, "set Notch Alice purple", &player(), &all),
            Err(DispatchError::InvalidArgument(ArgError::Variant("purple".into())))
        );
        assert_eq!(
            run(Root::Sr, "purgeolddata ten", &Sender::Console, &[]),
            Err(DispatchError::InvalidArgument(ArgError::Int("ten".into())))
        );
        let p = run(Root::Sr, "purgeolddata -5", &Sender::Console, &[]).unwrap();
        assert_eq!(p.args.int("days"), Some(-5));
        assert_eq!(
            run(Root::Skin, "set Notch Nobody", &player(), &all),
            Err(DispatchError::InvalidArgument(ArgError::Selector(SelectorError::UnknownPlayer("Nobody".into()))))
        );
        let p = run(Root::Skin, "set Notch Alice SLIM", &player(), &all).unwrap();
        assert_eq!(p.args.variant("skinVariant"), Some(SkinVariant::Slim));
    }

    #[test]
    fn optional_trailing_arguments_and_greedy_tails() {
        let all: Vec<Perm> = super::super::perm::ALL.to_vec();
        assert_eq!(run(Root::Skin, "help", &player(), &all).unwrap().cmd, Cmd::SkinHelp);
        let p = run(Root::Skin, "help skin set", &player(), &all).unwrap();
        assert_eq!(p.cmd, Cmd::SkinHelpQuery);
        assert_eq!(p.args.text("query"), Some("skin set"));
        assert_eq!(run(Root::Skin, "url https://x.test/a.png", &player(), &all).unwrap().cmd, Cmd::SkinUrl);
        assert_eq!(run(Root::Skin, "url https://x.test/a.png slim", &player(), &all).unwrap().cmd, Cmd::SkinUrlVariant);
        let p = run(Root::Skin, "search red  dragon", &player(), &all).unwrap();
        assert_eq!(p.args.text("searchString"), Some("red  dragon"));
        let p = run(Root::Sr, "setcustomname knight <red>Knight <bold>One", &Sender::Console, &[]).unwrap();
        assert_eq!(p.args.text("displayName"), Some("<red>Knight <bold>One"));
    }

    #[test]
    fn sr_aliases_and_sub_literals() {
        assert_eq!(Root::from_name("SkinsRestorer"), Some(Root::Sr));
        for line in ["drop player Bob", "remove player Bob", "REMOVE PLAYER Bob"] {
            assert_eq!(run(Root::Sr, line, &Sender::Console, &[]).unwrap().cmd, Cmd::SrDropPlayer);
        }
        for line in ["info skin x", "props skin x", "lookup skin x"] {
            assert_eq!(run(Root::Sr, line, &Sender::Console, &[]).unwrap().cmd, Cmd::SrInfoSkin);
        }
        assert_eq!(run(Root::Sr, "docs permissions", &Sender::Console, &[]).unwrap().cmd, Cmd::SrDocsPermissions);
        assert_eq!(run(Root::Sr, "drop", &Sender::Console, &[]), Err(DispatchError::InvalidSyntax("sr drop (player|skin)".into())));
    }

    #[test]
    fn the_notification_command_needs_the_undismissed_predicate() {
        let sender = player();
        let on = online();
        let has = |_: Perm| true;
        let ctx = DispatchCtx { sender: &sender, online: &on, has: &has, offline_warning_dismissed: false };
        assert_eq!(dispatch(Root::Skin, "notification ignore-cracked-client", &ctx).unwrap().cmd, Cmd::SkinNotification);
        let ctx = DispatchCtx { sender: &sender, online: &on, has: &has, offline_warning_dismissed: true };
        assert_eq!(dispatch(Root::Skin, "notification ignore-cracked-client", &ctx), Err(DispatchError::NoPermission));
    }

    #[test]
    fn suggestions_follow_the_position() {
        let all: Vec<Perm> = super::super::perm::ALL.to_vec();
        let sender = player();
        let on = online();
        let set: HashSet<Perm> = all.iter().copied().collect();
        let has = |p: Perm| set.contains(&p);
        let ctx = DispatchCtx { sender: &sender, online: &on, has: &has, offline_warning_dismissed: false };
        let s = suggest(Root::Skin, "cl", &ctx);
        assert_eq!(s, vec!["clear"]);
        let s = suggest(Root::Skin, "clear ", &ctx);
        assert_eq!(s, vec!["clear -all", "clear -random", "clear Alice", "clear Bob"]);
        let s = suggest(Root::Skin, "set Notch Alice ", &ctx);
        assert_eq!(s, vec!["set Notch Alice classic", "set Notch Alice slim"]);
        assert!(suggest(Root::Skin, "set ", &ctx).is_empty(), "no suggestions for skin names");
        let s = suggest(Root::Skin, "help skin se", &ctx);
        assert!(s.contains(&"help skin set <skinName>".to_string()), "{s:?}");
        // a sender without permission gets nothing for that branch
        let none = |_: Perm| false;
        let ctx = DispatchCtx { sender: &sender, online: &on, has: &none, offline_warning_dismissed: false };
        assert!(suggest(Root::Skin, "cl", &ctx).is_empty());
    }
}
