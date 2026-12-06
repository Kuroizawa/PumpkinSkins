//! Permission table (PARITY D3, spec06 §6, spec07 §2).
//!
//! One row per fixed node of `PermissionRegistry`. The Pumpkin node is `PumpkinSkins:<suffix>`,
//! the Java node `skinsrestorer.<suffix>`. Defaults follow the registered Bukkit defaults:
//! PLAYER group members are allowed for everyone, ADMIN members and the ungrouped nodes are for
//! operators.

use std::collections::HashMap;

use crate::config::Config;
use crate::messages::Message;
use crate::validation::valid_skin_url;

/// Pumpkin namespace of every node.
pub const NAMESPACE: &str = "PumpkinSkins:";
/// Java namespace (documentation only).
pub const JAVA_NAMESPACE: &str = "skinsrestorer.";
/// Consent string of `commands.perSkinPermissionsConsent` (spec06 §4.9.1).
pub const CONSENT_MESSAGE: &str = "I will follow the rules";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Perm {
    Skin,
    Sr,
    Skull,
    Skins,
    SkinSet,
    SkinSetOther,
    SkinSetUrl,
    SkinClear,
    SkinClearOther,
    SkinRandom,
    SkinRandomOther,
    SkinSearch,
    SkinEdit,
    SkinUpdate,
    SkinUpdateOther,
    SkinUndo,
    SkinUndoOther,
    SkinFavourite,
    SkinFavouriteOther,
    SkullGet,
    SkullGetOther,
    SkullGetUrl,
    SkullRandom,
    SkullRandomOther,
    SrReload,
    SrStatus,
    SrDrop,
    SrInfo,
    SrApplySkin,
    SrCreateCustom,
    SrPurgeOldData,
    SrDump,
    BypassCooldown,
    BypassDisabled,
    OwnSkin,
}

/// The default group of a node (`PermissionGroup`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Player,
    Admin,
    None,
}

/// Registered default of a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermDefault {
    Everyone,
    Op,
}

struct Row {
    perm: Perm,
    suffix: &'static str,
    desc: Message,
    group: Group,
}

macro_rules! row {
    ($p:ident, $s:expr, $d:ident, $g:ident) => {
        Row { perm: Perm::$p, suffix: $s, desc: Message::$d, group: Group::$g }
    };
}

// Declaration order of `PermissionRegistry.java:25-60` (used by `/sr docs permissions`).
const TABLE: [Row; 35] = [
    row!(Skin, "command", PermissionCommand, Player),
    row!(Sr, "admincommand", PermissionAdmincommand, Admin),
    // Java quirk: SKULL uses the PERMISSION_COMMAND description (spec07 §2.3).
    row!(Skull, "command.skull", PermissionCommand, None),
    row!(Skins, "command.gui", PermissionCommandGui, Player),
    row!(SkinSet, "command.set", PermissionCommandSet, Player),
    row!(SkinSetOther, "command.set.other", PermissionCommandSetOther, Admin),
    row!(SkinSetUrl, "command.set.url", PermissionCommandSetUrl, Player),
    row!(SkinClear, "command.clear", PermissionCommandClear, Player),
    row!(SkinClearOther, "command.clear.other", PermissionCommandClearOther, Admin),
    row!(SkinRandom, "command.random", PermissionCommandRandom, Player),
    row!(SkinRandomOther, "command.random.other", PermissionCommandRandomOther, Admin),
    row!(SkinSearch, "command.search", PermissionCommandSearch, Player),
    row!(SkinEdit, "command.edit", PermissionCommandEdit, Player),
    row!(SkinUpdate, "command.update", PermissionCommandUpdate, Player),
    row!(SkinUpdateOther, "command.update.other", PermissionCommandUpdateOther, Admin),
    row!(SkinUndo, "command.undo", PermissionCommandUndo, Player),
    row!(SkinUndoOther, "command.undo.other", PermissionCommandUndoOther, Admin),
    row!(SkinFavourite, "command.favourite", PermissionCommandFavourite, Player),
    row!(SkinFavouriteOther, "command.favourite.other", PermissionCommandFavouriteOther, Admin),
    row!(SkullGet, "admincommand.skull.get", PermissionAdmincommandSkullGet, Admin),
    row!(SkullGetOther, "admincommand.skull.get.other", PermissionAdmincommandSkullGetOther, Admin),
    row!(SkullGetUrl, "admincommand.skull.get.url", PermissionAdmincommandSkullGetUrl, Admin),
    row!(SkullRandom, "admincommand.skull.random", PermissionAdmincommandSkullRandom, Admin),
    row!(SkullRandomOther, "admincommand.skull.random.other", PermissionAdmincommandSkullRandomOther, Admin),
    row!(SrReload, "admincommand.reload", PermissionAdmincommandReload, None),
    row!(SrStatus, "admincommand.status", PermissionAdmincommandStatus, Admin),
    row!(SrDrop, "admincommand.drop", PermissionAdmincommandDrop, Admin),
    row!(SrInfo, "admincommand.info", PermissionAdmincommandInfo, Admin),
    row!(SrApplySkin, "admincommand.applyskin", PermissionAdmincommandApplyskin, Admin),
    row!(SrCreateCustom, "admincommand.createcustom", PermissionAdmincommandCreatecustom, Admin),
    row!(SrPurgeOldData, "admincommand.purgeolddata", PermissionAdmincommandPurgeolddata, None),
    row!(SrDump, "admincommand.dump", PermissionAdmincommandDump, None),
    row!(BypassCooldown, "bypasscooldown", PermissionBypasscooldown, Admin),
    row!(BypassDisabled, "bypassdisabled", PermissionBypassdisabled, Admin),
    row!(OwnSkin, "ownskin", PermissionOwnskin, None),
];

/// Every fixed node in declaration order.
#[allow(clippy::indexing_slicing)] // const loop bounded by `TABLE.len()`, which is checked to equal 35
pub const ALL: [Perm; 35] = {
    let mut out = [Perm::Skin; 35];
    let mut i = 0;
    while i < TABLE.len() {
        out[i] = TABLE[i].perm;
        i += 1;
    }
    out
};

fn row(p: Perm) -> &'static Row {
    // The table has one row per variant; the first row is only a never-taken fallback.
    TABLE.iter().find(|r| r.perm == p).unwrap_or(&TABLE[0])
}

impl Perm {
    /// Suffix after the namespace (`command.set`).
    #[must_use]
    pub fn suffix(self) -> &'static str {
        row(self).suffix
    }

    /// The Pumpkin node (`PumpkinSkins:command.set`).
    #[must_use]
    pub fn node(self) -> String {
        format!("{NAMESPACE}{}", self.suffix())
    }

    /// The Java node (`skinsrestorer.command.set`).
    #[must_use]
    pub fn java_node(self) -> String {
        format!("{JAVA_NAMESPACE}{}", self.suffix())
    }

    #[must_use]
    pub fn description(self) -> Message {
        row(self).desc
    }

    #[must_use]
    pub fn group(self) -> Group {
        row(self).group
    }

    #[must_use]
    pub fn default(self) -> PermDefault {
        match self.group() {
            Group::Player => PermDefault::Everyone,
            Group::Admin | Group::None => PermDefault::Op,
        }
    }
}

/// `PermissionRegistry.forSkin(name)`: `skin.<name lower-cased>` (spec06 §4.9.1).
#[must_use]
pub fn skin_node(input: &str) -> String {
    format!("{NAMESPACE}skin.{}", input.to_lowercase())
}

/// Group node pair: base node and wildcard node (`PermissionGroup`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupNodes {
    pub base: String,
    pub wildcard: String,
    pub java_base: String,
    pub java_wildcard: String,
    pub description: Message,
    /// Members of the group and its parents (child nodes of the registered group nodes).
    pub members: Vec<Perm>,
    /// Members of the parent group alone, for the docs table.
    pub parents: Vec<&'static str>,
    pub default: PermDefault,
}

/// `PLAYER` and `ADMIN` in registration order (`SRBukkitInit.java:250-259`).
#[must_use]
pub fn groups() -> [GroupNodes; 2] {
    let player: Vec<Perm> = ALL.iter().copied().filter(|p| p.group() == Group::Player).collect();
    let mut admin: Vec<Perm> = player.clone();
    admin.extend(ALL.iter().copied().filter(|p| p.group() == Group::Admin));
    [
        GroupNodes {
            base: format!("{NAMESPACE}player"),
            wildcard: format!("{NAMESPACE}command.*"),
            java_base: format!("{JAVA_NAMESPACE}player"),
            java_wildcard: format!("{JAVA_NAMESPACE}command.*"),
            description: Message::PermissionPlayerWildcard,
            members: player,
            parents: Vec::new(),
            default: PermDefault::Everyone,
        },
        GroupNodes {
            base: format!("{NAMESPACE}admin"),
            wildcard: format!("{NAMESPACE}admincommand.*"),
            java_base: format!("{JAVA_NAMESPACE}admin"),
            java_wildcard: format!("{JAVA_NAMESPACE}admincommand.*"),
            description: Message::PermissionAdminWildcard,
            members: admin,
            parents: vec!["player"],
            default: PermDefault::Op,
        },
    ]
}

/// A snapshot of permission answers (Pumpkin node -> allowed) resolved by the plugin.
#[derive(Debug, Clone, Default)]
pub struct PermSet {
    map: HashMap<String, bool>,
    /// The sender is the console (every permission).
    console: bool,
}

impl PermSet {
    #[must_use]
    pub fn new(console: bool) -> Self {
        Self { map: HashMap::new(), console }
    }

    pub fn insert(&mut self, node: impl Into<String>, value: bool) {
        self.map.insert(node.into(), value);
    }

    pub fn extend(&mut self, other: Self) {
        self.map.extend(other.map);
    }

    /// Answer for a Pumpkin node. Unknown nodes are `false` (console: `true`).
    #[must_use]
    pub fn has_node(&self, node: &str) -> bool {
        self.console || self.map.get(node).copied().unwrap_or(false)
    }

    #[must_use]
    pub fn has(&self, perm: Perm) -> bool {
        self.has_node(&perm.node())
    }
}

/// Every fixed node as a Pumpkin string (used to resolve a whole snapshot, e.g. for help).
#[must_use]
pub fn all_nodes() -> Vec<String> {
    ALL.iter().map(|p| p.node()).collect()
}

fn per_skin_active(cfg: &Config) -> bool {
    cfg.commands.per_skin_permissions
        && cfg
            .commands
            .per_skin_permissions_consent
            .eq_ignore_ascii_case(CONSENT_MESSAGE)
}

/// The nodes [`can_set_skin`] may consult for `input` (the plugin resolves them first).
#[must_use]
pub fn can_set_skin_nodes(cfg: &Config, input: &str) -> Vec<String> {
    let mut nodes = vec![
        Perm::BypassDisabled.node(),
        Perm::SkinSetUrl.node(),
        Perm::OwnSkin.node(),
    ];
    if per_skin_active(cfg) {
        nodes.push(skin_node(input));
    }
    nodes
}

/// `SkinPermissionManager.canSetSkin` (spec06 §4.9.1). `None` = allowed, `Some(message)` = refused.
/// The checks run on the raw input, in the Java order.
#[must_use]
pub fn can_set_skin(
    cfg: &Config,
    sender_name: Option<&str>,
    perms: &PermSet,
    input: &str,
) -> Option<Message> {
    let c = &cfg.commands;
    if per_skin_active(cfg)
        && !perms.has_node(&skin_node(input))
        && !(perms.has(Perm::OwnSkin)
            && sender_name.is_some_and(|n| input.eq_ignore_ascii_case(n)))
    {
        return Some(Message::PlayerHasNoPermissionSkin);
    }
    if c.disabled_skins.enabled
        && c.disabled_skins.list.iter().any(|s| s.eq_ignore_ascii_case(input))
        && !perms.has(Perm::BypassDisabled)
    {
        return Some(Message::ErrorSkinDisabled);
    }
    if valid_skin_url(input) {
        if !perms.has(Perm::SkinSetUrl) {
            return Some(Message::PlayerHasNoPermissionUrl);
        }
        if c.restrict_skin_urls.enabled
            && !c.restrict_skin_urls.list.iter().any(|p| input.starts_with(p.as_str()))
        {
            return Some(Message::ErrorSkinurlDisallowed);
        }
    }
    None
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// The permissions table of the README, generated from the registry.
    fn readme_table() -> String {
        let mut out = String::from("| Node | Default | Java node |\n|---|---|---|\n");
        for p in ALL {
            let d = match p.default() {
                PermDefault::Everyone => "everyone",
                PermDefault::Op => "op",
            };
            out.push_str(&format!("| `{}` | {d} | `{}` |\n", p.node(), p.java_node()));
        }
        out
    }

    #[test]
    fn readme_permissions_table_is_generated_from_the_registry() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../README.md");
        let readme = std::fs::read_to_string(path).unwrap();
        let begin = "<!-- permissions:begin -->\n";
        let end = "<!-- permissions:end -->";
        let a = readme.find(begin).unwrap() + begin.len();
        let b = readme.find(end).unwrap();
        let expected = readme_table();
        if readme.get(a..b) != Some(expected.as_str()) {
            // Regenerate with `UPDATE_README=1 scripts/dev.sh test`.
            if std::env::var_os("UPDATE_README").is_some() {
                let fixed = format!("{}{}{}", &readme[..a], expected, &readme[b..]);
                std::fs::write(path, fixed).unwrap();
            } else {
                panic!("README permissions table is stale; run with UPDATE_README=1");
            }
        }
    }

    #[test]
    fn nodes_and_defaults_follow_the_java_registry() {
        assert_eq!(Perm::SkinSet.node(), "PumpkinSkins:command.set");
        assert_eq!(Perm::SkinSet.java_node(), "skinsrestorer.command.set");
        assert_eq!(Perm::SkinSet.default(), PermDefault::Everyone);
        assert_eq!(Perm::SkinSetOther.default(), PermDefault::Op);
        // ungrouped nodes are for operators
        for p in [Perm::Skull, Perm::SrReload, Perm::SrPurgeOldData, Perm::SrDump, Perm::OwnSkin] {
            assert_eq!(p.group(), Group::None);
            assert_eq!(p.default(), PermDefault::Op);
        }
        assert_eq!(ALL.len(), 35);
        let mut nodes = all_nodes();
        nodes.sort();
        nodes.dedup();
        assert_eq!(nodes.len(), 35, "every node is unique");
    }

    #[test]
    fn player_group_has_eleven_members_admin_inherits_them() {
        let [player, admin] = groups();
        assert_eq!(player.members.len(), 11);
        assert_eq!(admin.members.len(), 11 + 19);
        assert!(admin.members.contains(&Perm::SkinSet));
        assert!(!player.members.contains(&Perm::Skull));
        assert_eq!(admin.wildcard, "PumpkinSkins:admincommand.*");
    }

    #[test]
    fn dynamic_skin_node_is_lower_cased() {
        assert_eq!(skin_node("Notch"), "PumpkinSkins:skin.notch");
    }

    fn cfg_with_per_skin(consent: &str) -> Config {
        let mut cfg = Config::default();
        cfg.commands.per_skin_permissions = true;
        cfg.commands.per_skin_permissions_consent = consent.to_string();
        cfg
    }

    #[test]
    fn per_skin_permission_needs_the_consent_string() {
        let perms = PermSet::new(false);
        // without consent the per-skin check is inactive
        assert_eq!(can_set_skin(&cfg_with_per_skin("nope"), Some("A"), &perms, "Notch"), None);
        let cfg = cfg_with_per_skin("i will FOLLOW the rules");
        assert_eq!(
            can_set_skin(&cfg, Some("A"), &perms, "Notch"),
            Some(Message::PlayerHasNoPermissionSkin)
        );
        let mut granted = PermSet::new(false);
        granted.insert("PumpkinSkins:skin.notch", true);
        assert_eq!(can_set_skin(&cfg, Some("A"), &granted, "Notch"), None);
        // ownskin + own name
        let mut own = PermSet::new(false);
        own.insert(Perm::OwnSkin.node(), true);
        assert_eq!(can_set_skin(&cfg, Some("notch"), &own, "Notch"), None);
        assert_eq!(
            can_set_skin(&cfg, Some("other"), &own, "Notch"),
            Some(Message::PlayerHasNoPermissionSkin)
        );
        assert!(can_set_skin_nodes(&cfg, "Notch").contains(&"PumpkinSkins:skin.notch".to_string()));
    }

    #[test]
    fn disabled_skins_and_bypass() {
        let mut cfg = Config::default();
        cfg.commands.disabled_skins.enabled = true;
        let none = PermSet::new(false);
        assert_eq!(can_set_skin(&cfg, None, &none, "STEVE"), Some(Message::ErrorSkinDisabled));
        assert_eq!(can_set_skin(&cfg, None, &none, "Notch"), None);
        let mut bypass = PermSet::new(false);
        bypass.insert(Perm::BypassDisabled.node(), true);
        assert_eq!(can_set_skin(&cfg, None, &bypass, "steve"), None);
    }

    #[test]
    fn url_permission_then_domain_prefix() {
        let mut cfg = Config::default();
        let none = PermSet::new(false);
        let url = "https://i.imgur.com/a.png";
        assert_eq!(can_set_skin(&cfg, None, &none, url), Some(Message::PlayerHasNoPermissionUrl));
        let mut url_perm = PermSet::new(false);
        url_perm.insert(Perm::SkinSetUrl.node(), true);
        assert_eq!(can_set_skin(&cfg, None, &url_perm, url), None);
        cfg.commands.restrict_skin_urls.enabled = true;
        assert_eq!(can_set_skin(&cfg, None, &url_perm, url), None);
        assert_eq!(
            can_set_skin(&cfg, None, &url_perm, "https://example.com/a.png"),
            Some(Message::ErrorSkinurlDisallowed)
        );
        // startsWith, not a host match
        assert_eq!(
            can_set_skin(&cfg, None, &url_perm, "https://i.imgur.com.evil.test/a.png"),
            None
        );
    }

    #[test]
    fn console_has_every_permission() {
        let console = PermSet::new(true);
        assert!(console.has(Perm::SrReload));
        assert!(console.has_node("PumpkinSkins:anything"));
    }
}
