//! Command bodies as resumable machines (spec06 §4, plan A6).
//!
//! A [`Runner`] is created for a parsed command and stepped with an [`Answer`]. Every step
//! returns [`Effect`]s (what to show or do, in order) and at most one [`Need`] (what the plugin
//! must fetch or run before the next step). The runner never touches the host: permission
//! lookups, lookups through the job system, `/sr reload`, the purge and the dump are all
//! needs. Same message keys, same order and same error mapping as the Java code.

use std::collections::VecDeque;

use serde_json::Value;
use uuid::Uuid;

use super::help::{HelpText, help_effects};
use super::perm::{self, Perm, PermSet, all_nodes, can_set_skin, can_set_skin_nodes};
use super::selector::NobodyOnline;
use super::tree::{Cmd, Parsed, Root};
use super::{OnlinePlayer, Sender};
use crate::config::Config;
use crate::connections::SplitMix64;
use crate::connections::recommendations::RecommendationsState;
use crate::connections::service_checker::{ServiceCheckResponse, ServiceCheckType};
use crate::error::SkinsError;
use crate::messages::{Color, Component, Message, NamedColor, Placeholder, Style, parse_minimessage};
use crate::model::{
    FavouriteData, HistoryData, InputDataResult, SkinIdentifier, SkinProperty, SkinType,
    SkinVariant, get_skin_texture_url,
};
use crate::storage::{
    CooldownCheckResult, CooldownStore, GROUP_SKIN, GROUP_SKULL, HardcodedSkins, PlayerStorage,
    PlayerStorageResult, RECOMMENDATION_PREFIX, SkinStorage, StorageAdapter,
    component_to_json_string,
};
use crate::utils::format_epoch_seconds;
use crate::uuid_utils::{format_dashed, try_parse_unique_id};
use crate::validation::valid_skin_url;

/// Log severity of an [`Effect::Log`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogKind {
    Debug,
    Warning,
    Severe,
}

/// What the plugin must do, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// A catalogue message to the sender (locale, parents and prefix are applied).
    Send(Message, Vec<Placeholder>),
    /// A ready component, sent as is.
    Component(Component),
    /// A MiniMessage line parsed and sent without prefix (custom help, status lines).
    MiniMessage(String),
    /// `SKIN_COOLDOWN` with the remaining time formatted in the sender's locale.
    Cooldown { remaining_secs: i64 },
    /// A line of `/sr docs permissions`: `prefix` + plain description + `suffix`.
    PermDoc { prefix: String, desc: Message, suffix: String },
    /// `skinApplier.applySkin(player, property)` (event, set_skin, sound, refresh).
    Apply { player: Uuid, property: SkinProperty },
    /// `adapter.giveSkullItem`.
    GiveHead { player: Uuid, item_name: String, property: SkinProperty },
    /// Open the skins GUI.
    OpenGui { player: Uuid },
    /// Delete a cooldown row at the given time (the row was written by the runner).
    ScheduleCooldownDeletion { owner: Uuid, group: String, at_secs: i64 },
    /// A log line.
    Log(LogKind, String),
    /// Cloud's "internal error" message (the detail goes to the log).
    InternalError(String),
    /// A plain English notice that is not part of the locale files (temporary, plan B4).
    Notice(String),
}

impl Effect {
    #[must_use]
    pub fn send(message: Message) -> Self {
        Self::Send(message, Vec::new())
    }
}

/// What the plugin must provide before the next step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Need {
    /// Resolve these Pumpkin permission nodes for the sender.
    Perms(Vec<String>),
    /// `findOrCreateSkinData`.
    Find { input: String, variant: Option<SkinVariant> },
    /// `findSkinData` (lookup only).
    FindSkin { input: String },
    /// `getSkinForPlayer` (`for_id == false`) / `getSkinIdForPlayer` (`for_id == true`).
    Resolve { uuid: Uuid, name: String, for_id: bool },
    /// `updatePlayerSkinData(uuid)`.
    Update { uuid: Uuid },
    /// `cacheStorage.getUUID(name, false)`.
    CacheUuid { name: String },
    /// `serviceCheckerService.checkServices()`.
    Status,
    /// `dumpService.dump()`.
    Dump,
    /// `plugin.loadConfig/loadLocales/loadStorage`.
    Reload,
    /// `skinStorage.purgeOldSkins(days)`.
    Purge { days: i32 },
}

/// The result of a [`Need`].
#[derive(Debug)]
pub enum Answer {
    Start,
    Perms(PermSet),
    Find(Result<Option<InputDataResult>, SkinsError>),
    FindSkin(Option<InputDataResult>),
    Resolved(Result<Option<PlayerStorageResult>, SkinsError>),
    Updated(Result<Option<SkinProperty>, SkinsError>),
    CacheUuid(Result<Option<Uuid>, SkinsError>),
    Status(ServiceCheckResponse),
    /// `Ok(Some(key))` uploaded, `Ok(None)` rejected, `Err` I/O or data request failure.
    Dump(Result<Option<String>, String>),
    Reloaded,
    Purged(bool),
}

/// Everything a step may read or write synchronously.
pub struct Env<'a, A: StorageAdapter> {
    pub cfg: &'a Config,
    pub adapter: &'a mut A,
    pub recs: &'a RecommendationsState,
    pub rng: &'a mut SplitMix64,
    pub now_secs: i64,
    /// Online players at the time of the step (`adapter.getPlayer(sender, uuid)`).
    pub online: &'a [OnlinePlayer],
    /// The textures currently on the sender's game profile (`/skin edit`).
    pub sender_skin: Option<&'a SkinProperty>,
    /// Translated `HELP_*` texts of the sender's locale.
    pub help_text: &'a HelpText,
    pub platform_version: &'a str,
    pub plugin_version: &'a str,
    pub commit: &'a str,
    /// Proxy backend mode (`SRServerPlugin.isProxyMode()`).
    pub proxy_mode: bool,
}

/// The result of one step.
#[derive(Debug, Default)]
pub struct Out {
    pub effects: Vec<Effect>,
    pub need: Option<Need>,
}

impl Out {
    fn send(&mut self, m: Message, p: Vec<Placeholder>) {
        self.effects.push(Effect::Send(m, p));
    }

    fn plain(&mut self, m: Message) {
        self.effects.push(Effect::send(m));
    }

    fn log(&mut self, k: LogKind, s: impl Into<String>) {
        self.effects.push(Effect::Log(k, s.into()));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flow {
    Skin,
    Skull,
}

#[derive(Debug, Clone)]
enum Ret {
    Set,
    Undo(HistoryData),
}

#[derive(Debug, Clone)]
struct SetCtx {
    input: String,
    variant: Option<SkinVariant>,
    insert_history: bool,
    ret: Ret,
    flow: Flow,
}

#[derive(Debug)]
enum St {
    Start,
    Done,
    Help { root: Root, query: Option<String>, root_help: bool },
    SetPerms(SetCtx),
    SetFind(SetCtx),
    ClearResolve { target: Uuid },
    UpdateId { target: Uuid },
    UpdateFetch { target: Uuid, current: Option<SkinIdentifier> },
    UpdateActive { target: Uuid },
    ApplyResolve { target: Uuid, name: String },
    DropPlayer { raw: String },
    DropSkin { raw: String },
    InfoSkinCache { input: String },
    CreateFind { name: String },
    Status,
    Dump,
    Reload,
    Purge,
}

/// What a per-target step wants the loop to do next.
enum Step {
    /// The Java loop moves on to the next target (`continue` or end of the loop body).
    Next,
    /// A need was issued; the loop resumes with its answer.
    Wait,
    /// The Java code `return`s: the remaining targets are skipped.
    Stop,
}

/// One running command.
pub struct Runner {
    sender: Sender,
    parsed: Parsed,
    st: St,
    targets: VecDeque<Uuid>,
    cur: Option<Uuid>,
    /// The recommendation shared by every target of `random` (spec06 §4.5).
    random_input: Option<String>,
}

/// The pipeline checks that run before the body (`ConsoleOnly`, then the cooldown check).
/// `bypass` is "console or `bypasscooldown`" (spec06 §2.6).
pub fn pre_check<A: StorageAdapter>(
    parsed: &Parsed,
    sender: &Sender,
    adapter: &mut A,
    bypass: bool,
    now_secs: i64,
) -> Option<Effect> {
    let def = parsed.cmd.def();
    if def.console_only && sender.is_player() {
        return Some(Effect::send(Message::OnlyAllowedOnConsole));
    }
    let group = def.group?;
    let owner = sender.uuid()?;
    if bypass {
        return None;
    }
    match CooldownStore::check(adapter, owner, group, false, now_secs) {
        Ok(CooldownCheckResult::OnCooldown { remaining_secs, .. }) => {
            Some(Effect::Cooldown { remaining_secs })
        }
        _ => None,
    }
}

fn steve() -> SkinProperty {
    HardcodedSkins::steve().map_or_else(SkinProperty::empty, |r| r.property)
}

fn head(cfg: &Config, p: &SkinProperty) -> Placeholder {
    let c = if cfg.advanced.player_head_chat_objects {
        Component::player_head(p.value.clone(), p.signature.clone())
    } else {
        Component::empty()
    };
    Placeholder::component("skin_head", c)
}

/// `ComponentHelper.convertJsonToComponent` for the JSON the storage keeps.
#[must_use]
pub fn json_to_component(json: &str) -> Component {
    fn conv(v: &Value) -> Component {
        match v {
            Value::String(s) => Component::text(s.clone()),
            Value::Array(items) => Component::container(Style::default(), items.iter().map(conv).collect()),
            Value::Object(m) => {
                let mut style = Style::default();
                if let Some(c) = m.get("color").and_then(Value::as_str) {
                    style.color = Color::parse_hex(c)
                        .or_else(|| NamedColor::parse_name(c).map(Color::Named));
                }
                let flag = |k: &str| m.get(k).and_then(Value::as_bool);
                style.bold = flag("bold");
                style.italic = flag("italic");
                style.underlined = flag("underlined");
                style.strikethrough = flag("strikethrough");
                style.obfuscated = flag("obfuscated");
                let text = m.get("text").and_then(Value::as_str).unwrap_or("");
                let mut c = Component::styled(text, style);
                if let Some(Value::Array(extra)) = m.get("extra") {
                    c.children = extra.iter().map(conv).collect();
                }
                c
            }
            _ => Component::empty(),
        }
    }
    serde_json::from_str::<Value>(json).map_or_else(|_| Component::text(json), |v| conv(&v))
}

fn exception_effects(out: &mut Out, e: &SkinsError) {
    if e.translatable_message().is_none() {
        out.log(LogKind::Warning, format!("An unexpected error occurred while executing a command: {e}"));
    }
    let (m, args) = e.to_message_and_args();
    out.send(m, args);
}

fn fmt_ts(cfg: &Config, secs: i64) -> String {
    format_epoch_seconds(&cfg.messages.date_format, secs).unwrap_or_else(|_| secs.to_string())
}

impl Runner {
    #[must_use]
    pub fn new(sender: Sender, parsed: Parsed) -> Self {
        Self {
            sender,
            parsed,
            st: St::Start,
            targets: VecDeque::new(),
            cur: None,
            random_input: None,
        }
    }

    #[must_use]
    pub fn command(&self) -> Cmd {
        self.parsed.cmd
    }

    #[must_use]
    pub fn sender(&self) -> &Sender {
        &self.sender
    }

    /// Advance with the answer to the previous need (`Answer::Start` for the first step).
    pub fn step<A: StorageAdapter>(&mut self, env: &mut Env<'_, A>, answer: Answer) -> Out {
        let mut out = Out::default();
        match (std::mem::replace(&mut self.st, St::Done), answer) {
            (St::Start, _) => self.start(env, &mut out),
            (St::Help { root, query, root_help }, Answer::Perms(p)) => {
                out.effects.extend(help_effects(
                    root,
                    query.as_deref(),
                    root_help,
                    &self.sender,
                    &p,
                    env.help_text,
                ));
            }
            (St::SetPerms(ctx), Answer::Perms(p)) => {
                let step = self.set_after_perms(env, &mut out, ctx, &p);
                self.finish(env, &mut out, step);
            }
            (St::SetFind(ctx), Answer::Find(res)) => {
                let step = self.set_found(env, &mut out, ctx, res);
                self.finish(env, &mut out, step);
            }
            (St::ClearResolve { target }, Answer::Resolved(res)) => {
                let step = self.clear_resolved(env, &mut out, target, res);
                self.finish(env, &mut out, step);
            }
            (St::UpdateId { target }, Answer::Resolved(res)) => {
                let step = match res {
                    Ok(r) => self.update_with_current(env, &mut out, target, true, r.map(|r| r.identifier)),
                    Err(e) => self.update_failed(env, &mut out, &e),
                };
                self.finish(env, &mut out, step);
            }
            (St::UpdateFetch { target, current }, Answer::Updated(res)) => {
                let step = match res {
                    Ok(Some(p)) => self.update_finish(env, &mut out, target, true, current.is_some(), p),
                    Ok(None) => {
                        out.plain(Message::ErrorUpdatingSkin);
                        Step::Stop
                    }
                    Err(e) => self.update_failed(env, &mut out, &e),
                };
                self.finish(env, &mut out, step);
            }
            (St::UpdateActive { target }, Answer::Resolved(res)) => {
                let step = match res {
                    Ok(r) => {
                        let active = r.and_then(|r| r.property);
                        self.update_done(env, &mut out, target, active)
                    }
                    Err(e) => self.update_failed(env, &mut out, &e),
                };
                self.finish(env, &mut out, step);
            }
            (St::ApplyResolve { target, name }, Answer::Resolved(res)) => {
                match res {
                    Ok(r) => {
                        let prop = r.and_then(|r| r.property).unwrap_or_else(SkinProperty::empty);
                        out.effects.push(Effect::Apply { player: target, property: prop });
                        out.send(Message::SuccessAdminApplyskin, vec![Placeholder::unparsed("player", name)]);
                    }
                    Err(e) => exception_effects(&mut out, &e),
                }
                self.finish(env, &mut out, Step::Next);
            }
            (St::DropPlayer { raw }, Answer::CacheUuid(res)) => match res {
                Ok(None) => out.send(
                    Message::AdmincommandDropPlayerNotFound,
                    vec![Placeholder::unparsed("player", raw)],
                ),
                Ok(Some(id)) => {
                    PlayerStorage::remove_skin_id_of_player(env.adapter, id, env.now_secs);
                    out.send(
                        Message::SuccessAdminDrop,
                        vec![Placeholder::unparsed("type", "player"), Placeholder::unparsed("target", raw)],
                    );
                }
                Err(_) => out.plain(Message::AdmincommandDropUuidError),
            },
            (St::DropSkin { raw }, Answer::FindSkin(res)) => match res {
                None => out.send(
                    Message::AdmincommandDropSkinNotFound,
                    vec![Placeholder::unparsed("skin", raw)],
                ),
                Some(found) => {
                    SkinStorage::remove_skin_data(env.adapter, &found.identifier);
                    out.send(
                        Message::SuccessAdminDrop,
                        vec![Placeholder::unparsed("type", "skin"), Placeholder::unparsed("target", raw)],
                    );
                }
            },
            (St::InfoSkinCache { input }, Answer::CacheUuid(res)) => {
                self.info_skin_cached(env, &mut out, &input, res);
            }
            (St::CreateFind { name }, Answer::Find(res)) => match res {
                Ok(None) => out.plain(Message::NotPremium),
                Ok(Some(found)) => {
                    SkinStorage::set_custom_skin_data(env.adapter, &name, found.property);
                    out.send(Message::SuccessAdminCreatecustom, vec![Placeholder::unparsed("skin", name)]);
                }
                Err(e) => exception_effects(&mut out, &e),
            },
            (St::Status, Answer::Status(resp)) => self.status_done(env, &mut out, &resp),
            (St::Dump, Answer::Dump(res)) => match res {
                Ok(Some(key)) => out.send(
                    Message::AdmincommandDumpSuccess,
                    vec![Placeholder::parsed("url", format!("https://bytebin.lucko.me/{key}"))],
                ),
                Ok(None) => out.plain(Message::AdmincommandDumpError),
                Err(e) => {
                    out.log(LogKind::Severe, format!("Failed to dump data: {e}"));
                    out.plain(Message::AdmincommandDumpError);
                }
            },
            (St::Reload, Answer::Reloaded) => out.plain(Message::SuccessAdminReload),
            (St::Purge, Answer::Purged(ok)) => out.plain(if ok {
                Message::AdmincommandPurgeolddataSuccess
            } else {
                Message::AdmincommandPurgeolddataError
            }),
            // A mismatching answer ends the command (cannot happen with a correct plugin).
            (_, _) => {}
        }
        out
    }

    // ------------------------------------------------------------------ helpers

    fn finish<A: StorageAdapter>(&mut self, env: &mut Env<'_, A>, out: &mut Out, step: Step) {
        match step {
            Step::Next => self.advance(env, out),
            Step::Wait => {}
            Step::Stop => {
                self.targets.clear();
                self.st = St::Done;
            }
        }
    }

    fn tname<A: StorageAdapter>(env: &Env<'_, A>, uuid: Uuid) -> (bool, String) {
        env.online
            .iter()
            .find(|p| p.uuid == uuid)
            .map_or_else(|| (false, uuid.to_string()), |p| (true, p.name.clone()))
    }

    fn sender_equal(&self, uuid: Uuid) -> bool {
        self.sender.uuid() == Some(uuid)
    }

    fn set_cooldown<A: StorageAdapter>(
        &self,
        env: &mut Env<'_, A>,
        out: &mut Out,
        group: &'static str,
        secs: i32,
    ) {
        let Some(owner) = self.sender.uuid() else { return };
        let s = CooldownStore::set(env.adapter, owner, group, env.now_secs, i64::from(secs));
        out.effects.push(Effect::ScheduleCooldownDeletion {
            owner,
            group: group.to_string(),
            at_secs: s.delete_at_secs,
        });
    }

    fn skin_changed_cooldown<A: StorageAdapter>(&self, env: &mut Env<'_, A>, out: &mut Out) {
        let secs = env.cfg.commands.skin_change_cooldown;
        self.set_cooldown(env, out, GROUP_SKIN, secs);
    }

    fn skin_error_cooldown<A: StorageAdapter>(&self, env: &mut Env<'_, A>, out: &mut Out) {
        let secs = env.cfg.commands.skin_error_cooldown;
        self.set_cooldown(env, out, GROUP_SKIN, secs);
    }

    fn skin_name_component<A: StorageAdapter>(env: &mut Env<'_, A>, id: &SkinIdentifier) -> Component {
        let json = SkinStorage::resolve_skin_name(env.adapter, env.recs, id, env.now_secs);
        json_to_component(json.as_str())
    }

    /// `selector.resolve(sender)` or the sender alone; `false` = the command ended.
    fn resolve_targets<A: StorageAdapter>(&mut self, env: &mut Env<'_, A>, out: &mut Out) -> bool {
        let list = match self.parsed.args.selector("selector") {
            Some(sel) => match sel.resolve(env.online, env.rng) {
                Ok(list) => list,
                Err(NobodyOnline) => {
                    out.effects.push(Effect::InternalError(
                        "IllegalArgumentException: bound must be positive (-random with nobody online)".into(),
                    ));
                    return false;
                }
            },
            None => self.sender.uuid().into_iter().collect(),
        };
        self.targets = list.into();
        true
    }

    fn start_perms(&mut self, out: &mut Out, nodes: Vec<String>, next: St) {
        out.need = Some(Need::Perms(nodes));
        self.st = next;
    }

    fn start_help(&mut self, out: &mut Out, root: Root, query: Option<String>, root_help: bool) {
        self.start_perms(out, all_nodes(), St::Help { root, query, root_help });
    }

    fn random_recommendation<A: StorageAdapter>(&mut self, env: &mut Env<'_, A>, out: &mut Out) -> bool {
        match env.recs.get_random_recommendation(env.rng) {
            Some(rec) => {
                self.random_input = Some(format!("{RECOMMENDATION_PREFIX}{}", rec.skin_id));
                true
            }
            None => {
                out.log(LogKind::Warning, "No random skins available, skipping");
                false
            }
        }
    }

    // ------------------------------------------------------------------ start

    fn start<A: StorageAdapter>(&mut self, env: &mut Env<'_, A>, out: &mut Out) {
        let args = self.parsed.args.clone();
        let cfg = env.cfg;
        let me = self.sender.uuid();
        let cmd = self.parsed.cmd;
        let custom_help = |out: &mut Out| -> bool {
            if cfg.commands.custom_help.enabled {
                for l in &cfg.commands.custom_help.message {
                    out.effects.push(Effect::MiniMessage(l.clone()));
                }
                true
            } else {
                false
            }
        };
        match cmd {
            Cmd::Skin => {
                if !custom_help(out) {
                    self.start_help(out, Root::Skin, None, true);
                }
            }
            Cmd::SkinHelp | Cmd::SkinHelpQuery => {
                if !custom_help(out) {
                    self.start_help(out, Root::Skin, args.text("query").map(str::to_string), false);
                }
            }
            Cmd::Sr => self.start_help(out, Root::Sr, None, true),
            Cmd::SrHelp | Cmd::SrHelpQuery => {
                self.start_help(out, Root::Sr, args.text("query").map(str::to_string), false);
            }
            Cmd::Skull => self.start_help(out, Root::Skull, None, true),
            Cmd::SkullHelp | Cmd::SkullHelpQuery => {
                self.start_help(out, Root::Skull, args.text("query").map(str::to_string), false);
            }
            Cmd::Skins => self.open_gui(out),
            Cmd::SkinMenu => {
                // `commandManager.execute(player, "skins")`; nothing happens when /skins is disabled.
                if !cfg.commands.disable_gui_command {
                    self.open_gui(out);
                }
            }
            Cmd::SkinSearch => out.send(
                Message::SkinSearchMessage,
                vec![Placeholder::unparsed("search", args.text("searchString").unwrap_or_default())],
            ),
            Cmd::SkinEdit => {
                let prop = env.sender_skin.cloned().unwrap_or_else(steve);
                let tex = get_skin_texture_url(&prop.value).unwrap_or_default();
                out.send(
                    Message::SkinEditMessage,
                    vec![Placeholder::parsed("url", format!("https://minecraft.novaskin.me/?skin={tex}"))],
                );
            }
            Cmd::SkinUpload => out.plain(Message::SkinUploadMessage),
            Cmd::SkinNotification => {
                if let Some(u) = me {
                    PlayerStorage::set_offline_mode_warning_dismissed(env.adapter, u, true, env.now_secs);
                    out.plain(Message::SuccessOfflineModeSkinWarningIgnored);
                }
            }
            Cmd::SkinSetShort | Cmd::SkinSet | Cmd::SkinSetShortOther | Cmd::SkinSetOther
            | Cmd::SkinSetOtherVariant => {
                if self.resolve_targets(env, out) {
                    let input = args.text("skinName").unwrap_or_default().to_string();
                    self.random_input = Some(input);
                    self.advance(env, out);
                }
            }
            Cmd::SkinUrl | Cmd::SkinUrlVariant => {
                let url = args.text("url").unwrap_or_default().to_string();
                if !valid_skin_url(&url) {
                    out.plain(Message::ErrorInvalidUrlskin);
                } else if self.resolve_targets(env, out) {
                    self.random_input = Some(url);
                    self.advance(env, out);
                }
            }
            Cmd::SkinRandom | Cmd::SkinRandomOther | Cmd::SkullRandom | Cmd::SkullRandomOther => {
                if self.random_recommendation(env, out) && self.resolve_targets(env, out) {
                    self.advance(env, out);
                }
            }
            Cmd::SkullGetShort | Cmd::SkullGet | Cmd::SkullGetShortOther | Cmd::SkullGetOther
            | Cmd::SkullGetOtherVariant => {
                if self.resolve_targets(env, out) {
                    self.random_input = Some(args.text("skinName").unwrap_or_default().to_string());
                    self.advance(env, out);
                }
            }
            Cmd::SkullUrl | Cmd::SkullUrlVariant => {
                let url = args.text("url").unwrap_or_default().to_string();
                if !valid_skin_url(&url) {
                    out.plain(Message::ErrorInvalidUrlskin);
                } else if self.resolve_targets(env, out) {
                    self.random_input = Some(url);
                    self.advance(env, out);
                }
            }
            Cmd::SkinClear | Cmd::SkinClearOther | Cmd::SkinUpdate | Cmd::SkinUpdateOther
            | Cmd::SkinUndo | Cmd::SkinUndoOther | Cmd::SkinHistory | Cmd::SkinHistoryOther
            | Cmd::SkinFavourite | Cmd::SkinFavouriteOther | Cmd::SkinFavourites
            | Cmd::SkinFavouritesOther | Cmd::SrApplySkin => {
                if self.resolve_targets(env, out) {
                    self.advance(env, out);
                }
            }
            Cmd::SrReload => {
                out.need = Some(Need::Reload);
                self.st = St::Reload;
            }
            Cmd::SrDocsPermissions => Self::docs_permissions(out),
            Cmd::SrStatus => {
                out.plain(Message::AdmincommandStatusChecking);
                out.plain(Message::Divider);
                out.need = Some(Need::Status);
                self.st = St::Status;
            }
            Cmd::SrDropPlayer => {
                let raw = args.text("target").unwrap_or_default().to_string();
                out.need = Some(Need::CacheUuid { name: raw.clone() });
                self.st = St::DropPlayer { raw };
            }
            Cmd::SrDropSkin => {
                let raw = args.text("target").unwrap_or_default().to_string();
                out.need = Some(Need::FindSkin { input: raw.clone() });
                self.st = St::DropSkin { raw };
            }
            Cmd::SrInfoPlayer => self.info_player(env, out, args.text("input").unwrap_or_default()),
            Cmd::SrInfoSkin => self.info_skin(env, out, args.text("input").unwrap_or_default()),
            Cmd::SrCreateCustom | Cmd::SrCreateCustomVariant => {
                let name = args.text("skinName").unwrap_or_default().to_string();
                out.need = Some(Need::Find {
                    input: args.text("skinInput").unwrap_or_default().to_string(),
                    variant: args.variant("skinVariant"),
                });
                self.st = St::CreateFind { name };
            }
            Cmd::SrSetCustomName => {
                let name = args.text("skinName").unwrap_or_default().to_string();
                let display = args.text("displayName").unwrap_or_default();
                let comp = parse_minimessage(display, &[]);
                let json = component_to_json_string(&comp);
                match SkinStorage::set_custom_skin_display_name(env.adapter, &name, json, env.now_secs) {
                    Ok(()) => out.send(
                        Message::SuccessAdminSetcustomname,
                        vec![
                            Placeholder::unparsed("skin", name),
                            Placeholder::component("display_name", comp),
                        ],
                    ),
                    // Q12: the IllegalArgumentException is not caught in Java.
                    Err(e) if e.0 == "Skin not found" => {
                        out.effects.push(Effect::InternalError(format!("IllegalArgumentException: {e}")));
                    }
                    Err(e) => exception_effects(out, &SkinsError::data_request(e.0)),
                }
            }
            Cmd::SrPurgeOldData => {
                out.need = Some(Need::Purge { days: args.int("days").unwrap_or(0) });
                self.st = St::Purge;
            }
            Cmd::SrDump => {
                out.plain(Message::AdmincommandDumpUploading);
                out.need = Some(Need::Dump);
                self.st = St::Dump;
            }
        }
    }

    fn open_gui(&self, out: &mut Out) {
        if let Some(player) = self.sender.uuid() {
            out.plain(Message::SkinsmenuOpen);
            out.effects.push(Effect::OpenGui { player });
        }
    }

    // ------------------------------------------------------------------ the target loop

    fn advance<A: StorageAdapter>(&mut self, env: &mut Env<'_, A>, out: &mut Out) {
        loop {
            let Some(target) = self.targets.pop_front() else {
                self.st = St::Done;
                return;
            };
            self.cur = Some(target);
            let step = self.begin_target(env, out, target);
            match step {
                Step::Next => {}
                Step::Wait => return,
                Step::Stop => {
                    self.targets.clear();
                    self.st = St::Done;
                    return;
                }
            }
        }
    }

    fn begin_target<A: StorageAdapter>(&mut self, env: &mut Env<'_, A>, out: &mut Out, t: Uuid) -> Step {
        match self.parsed.cmd {
            Cmd::SkinSetShort | Cmd::SkinSet | Cmd::SkinSetShortOther | Cmd::SkinSetOther
            | Cmd::SkinSetOtherVariant | Cmd::SkinUrl | Cmd::SkinUrlVariant | Cmd::SkinRandom
            | Cmd::SkinRandomOther => {
                let input = self.random_input.clone().unwrap_or_default();
                let variant = self.parsed.args.variant("skinVariant");
                self.set_skin(env.cfg, out, SetCtx { input, variant, insert_history: true, ret: Ret::Set, flow: Flow::Skin })
            }
            Cmd::SkullGetShort | Cmd::SkullGet | Cmd::SkullGetShortOther | Cmd::SkullGetOther
            | Cmd::SkullGetOtherVariant | Cmd::SkullUrl | Cmd::SkullUrlVariant | Cmd::SkullRandom
            | Cmd::SkullRandomOther => {
                let input = self.random_input.clone().unwrap_or_default();
                let variant = self.parsed.args.variant("skinVariant");
                self.set_skin(env.cfg, out, SetCtx { input, variant, insert_history: false, ret: Ret::Set, flow: Flow::Skull })
            }
            Cmd::SkinClear | Cmd::SkinClearOther => self.clear_begin(env, out, t),
            Cmd::SkinUpdate | Cmd::SkinUpdateOther => self.update_begin(env, out, t),
            Cmd::SkinUndo | Cmd::SkinUndoOther => self.undo_begin(env, out, t),
            Cmd::SkinHistory | Cmd::SkinHistoryOther => self.list_begin(env, out, t, false),
            Cmd::SkinFavourites | Cmd::SkinFavouritesOther => self.list_begin(env, out, t, true),
            Cmd::SkinFavourite | Cmd::SkinFavouriteOther => self.favourite_begin(env, out, t),
            Cmd::SrApplySkin => {
                let (online, name) = Self::tname(env, t);
                if !online {
                    return Step::Next; // `continue`, silently
                }
                out.need = Some(Need::Resolve { uuid: t, name: name.clone(), for_id: false });
                self.st = St::ApplyResolve { target: t, name };
                Step::Wait
            }
            _ => Step::Stop,
        }
    }

    // ------------------------------------------------------------------ set / skull

    /// `setSkin(sender, target, input, variant, insertHistory)` / `giveSkull`: first `canSetSkin`.
    fn set_skin(&mut self, cfg: &Config, out: &mut Out, ctx: SetCtx) -> Step {
        out.need = Some(Need::Perms(can_set_skin_nodes(cfg, &ctx.input)));
        self.st = St::SetPerms(ctx);
        Step::Wait
    }

    fn set_after_perms<A: StorageAdapter>(
        &mut self,
        env: &mut Env<'_, A>,
        out: &mut Out,
        ctx: SetCtx,
        perms: &PermSet,
    ) -> Step {
        if let Some(msg) = can_set_skin(env.cfg, self.sender.name(), perms, &ctx.input) {
            out.plain(msg);
            return Step::Stop; // no cooldown
        }
        if valid_skin_url(&ctx.input) {
            out.plain(Message::MsUploadingSkin);
        }
        out.need = Some(Need::Find { input: ctx.input.clone(), variant: ctx.variant });
        self.st = St::SetFind(ctx);
        Step::Wait
    }

    fn set_found<A: StorageAdapter>(
        &mut self,
        env: &mut Env<'_, A>,
        out: &mut Out,
        ctx: SetCtx,
        res: Result<Option<InputDataResult>, SkinsError>,
    ) -> Step {
        let Some(target) = self.cur else { return Step::Stop };
        let (online, name) = Self::tname(env, target);
        let cfg = env.cfg;
        let found = match res {
            Ok(Some(f)) => f,
            Ok(None) => {
                out.plain(Message::NotPremium);
                return Step::Stop; // returns before any cooldown
            }
            Err(e) => {
                if matches!(e, SkinsError::MineSkin { .. }) {
                    out.log(LogKind::Debug, format!("Could not generate skin url: {}", ctx.input));
                    out.plain(Message::ErrorInvalidUrlskin);
                } else {
                    exception_effects(out, &e);
                }
                if ctx.flow == Flow::Skull {
                    self.set_cooldown(env, out, GROUP_SKULL, cfg.commands.skull_error_cooldown);
                } else {
                    self.skin_error_cooldown(env, out);
                }
                return Step::Stop;
            }
        };
        let property = found.property.clone();
        let own = self.sender_equal(target);
        match ctx.flow {
            Flow::Skin => {
                PlayerStorage::set_skin_id_of_player(env.adapter, target, found.identifier.clone(), env.now_secs);
                if online {
                    out.effects.push(Effect::Apply { player: target, property: property.clone() });
                }
                self.skin_changed_cooldown(env, out);
                if ctx.insert_history && online && own {
                    PlayerStorage::push_to_history(
                        env.adapter,
                        &cfg.commands,
                        target,
                        HistoryData::of(env.now_secs, found.identifier.clone()),
                        env.now_secs,
                    );
                }
                match ctx.ret {
                    Ret::Set => out.send(
                        if own { Message::SuccessSkinChange } else { Message::SuccessSkinChangeOther },
                        vec![
                            Placeholder::unparsed("name", name),
                            Placeholder::unparsed("skin", ctx.input),
                            head(cfg, &property),
                        ],
                    ),
                    Ret::Undo(h) => {
                        let skin = Self::skin_name_component(env, &h.skin_identifier);
                        out.send(
                            if own { Message::SuccessSkinUndo } else { Message::SuccessSkinUndoOther },
                            vec![
                                Placeholder::unparsed("name", name),
                                Placeholder::component("skin", skin),
                                Placeholder::parsed("timestamp", fmt_ts(cfg, h.timestamp)),
                                head(cfg, &property),
                            ],
                        );
                    }
                }
            }
            Flow::Skull => {
                if !online {
                    return Step::Stop; // `// TODO: Send message`: silent, no cooldown
                }
                let item_name = match found.identifier.skin_type {
                    SkinType::Url => "Custom skull".to_string(),
                    _ => ctx.input.clone(),
                };
                out.effects.push(Effect::GiveHead { player: target, item_name, property: property.clone() });
                self.set_cooldown(env, out, GROUP_SKULL, cfg.commands.skull_get_cooldown);
                out.send(
                    if own { Message::SuccessSkullGet } else { Message::SuccessSkullGetOther },
                    vec![
                        Placeholder::unparsed("name", name),
                        Placeholder::unparsed("skin", ctx.input),
                        head(cfg, &property),
                    ],
                );
            }
        }
        Step::Next
    }

    // ------------------------------------------------------------------ undo

    fn undo_begin<A: StorageAdapter>(&mut self, env: &mut Env<'_, A>, out: &mut Out, t: Uuid) -> Step {
        let cfg = env.cfg;
        let Some(mut h) = PlayerStorage::get_top_of_history(env.adapter, &cfg.commands, t, 0, env.now_secs)
        else {
            out.plain(Message::ErrorNoUndo);
            return Step::Stop;
        };
        let current = PlayerStorage::get_skin_id_of_player(env.adapter, t, env.now_secs);
        if current.as_ref() == Some(&h.skin_identifier) {
            let Some(h2) = PlayerStorage::get_top_of_history(env.adapter, &cfg.commands, t, 1, env.now_secs)
            else {
                out.plain(Message::ErrorNoUndo);
                return Step::Stop;
            };
            PlayerStorage::remove_from_history(env.adapter, t, &h);
            h = h2;
        }
        let ctx = SetCtx {
            input: h.skin_identifier.identifier.clone(),
            variant: h.skin_identifier.skin_variant,
            insert_history: false,
            ret: Ret::Undo(h),
            flow: Flow::Skin,
        };
        self.set_skin(env.cfg, out, ctx)
    }

    // ------------------------------------------------------------------ clear

    fn clear_begin<A: StorageAdapter>(&mut self, env: &mut Env<'_, A>, out: &mut Out, t: Uuid) -> Step {
        let (online, name) = Self::tname(env, t);
        PlayerStorage::remove_skin_id_of_player(env.adapter, t, env.now_secs);
        if online {
            out.need = Some(Need::Resolve { uuid: t, name, for_id: false });
            self.st = St::ClearResolve { target: t };
            return Step::Wait;
        }
        self.clear_done(env, out, t, steve());
        Step::Next
    }

    fn clear_resolved<A: StorageAdapter>(
        &mut self,
        env: &mut Env<'_, A>,
        out: &mut Out,
        t: Uuid,
        res: Result<Option<PlayerStorageResult>, SkinsError>,
    ) -> Step {
        match res {
            Ok(r) => {
                let prop = r.and_then(|r| r.property);
                out.effects.push(Effect::Apply {
                    player: t,
                    property: prop.clone().unwrap_or_else(SkinProperty::empty),
                });
                self.clear_done(env, out, t, prop.unwrap_or_else(steve));
            }
            Err(e) => {
                out.log(LogKind::Severe, format!("Error while clearing skin: {e}"));
                out.plain(Message::ErrorUpdatingSkin);
                self.skin_error_cooldown(env, out);
            }
        }
        Step::Next // Clear continues with the next target after a failure
    }

    fn clear_done<A: StorageAdapter>(&self, env: &mut Env<'_, A>, out: &mut Out, t: Uuid, new_skin: SkinProperty) {
        let (_, name) = Self::tname(env, t);
        let own = self.sender_equal(t);
        out.send(
            if own { Message::SuccessSkinClear } else { Message::SuccessSkinClearOther },
            vec![Placeholder::unparsed("name", name), head(env.cfg, &new_skin)],
        );
        self.skin_changed_cooldown(env, out);
    }

    // ------------------------------------------------------------------ update

    fn update_begin<A: StorageAdapter>(&mut self, env: &mut Env<'_, A>, out: &mut Out, t: Uuid) -> Step {
        let (online, name) = Self::tname(env, t);
        if online {
            out.need = Some(Need::Resolve { uuid: t, name, for_id: true });
            self.st = St::UpdateId { target: t };
            return Step::Wait;
        }
        let current = PlayerStorage::get_skin_id_of_player(env.adapter, t, env.now_secs);
        self.update_with_current(env, out, t, false, current)
    }

    fn update_failed<A: StorageAdapter>(&mut self, env: &mut Env<'_, A>, out: &mut Out, e: &SkinsError) -> Step {
        exception_effects(out, e);
        self.skin_error_cooldown(env, out);
        Step::Next
    }

    fn update_with_current<A: StorageAdapter>(
        &mut self,
        env: &mut Env<'_, A>,
        out: &mut Out,
        t: Uuid,
        online: bool,
        current: Option<SkinIdentifier>,
    ) -> Step {
        let Some(id) = current.clone() else {
            return self.update_finish(env, out, t, online, false, steve());
        };
        if id.skin_type == SkinType::Player
            && let Ok(uuid) = id.player_unique_id()
        {
            out.need = Some(Need::Update { uuid });
            self.st = St::UpdateFetch { target: t, current };
            return Step::Wait;
        }
        let prop = SkinStorage::get_skin_data_by_identifier(env.adapter, env.recs, &id, env.now_secs)
            .unwrap_or_else(steve);
        self.update_finish(env, out, t, online, true, prop)
    }

    fn update_finish<A: StorageAdapter>(
        &mut self,
        env: &mut Env<'_, A>,
        out: &mut Out,
        t: Uuid,
        online: bool,
        has_current: bool,
        new_skin: SkinProperty,
    ) -> Step {
        if !online {
            self.update_success(env, out, t, &new_skin);
            return Step::Next;
        }
        if !has_current {
            // `currentSkin.isEmpty() ? empty : getSkinForPlayer`
            return self.update_done(env, out, t, None);
        }
        let (_, name) = Self::tname(env, t);
        out.need = Some(Need::Resolve { uuid: t, name, for_id: false });
        self.st = St::UpdateActive { target: t };
        Step::Wait
    }

    fn update_done<A: StorageAdapter>(
        &mut self,
        env: &mut Env<'_, A>,
        out: &mut Out,
        t: Uuid,
        active: Option<SkinProperty>,
    ) -> Step {
        out.effects.push(Effect::Apply {
            player: t,
            property: active.clone().unwrap_or_else(SkinProperty::empty),
        });
        let shown = active.unwrap_or_else(steve);
        self.update_success(env, out, t, &shown);
        Step::Next
    }

    fn update_success<A: StorageAdapter>(&self, env: &mut Env<'_, A>, out: &mut Out, t: Uuid, shown: &SkinProperty) {
        let (_, name) = Self::tname(env, t);
        let own = self.sender_equal(t);
        out.send(
            if own { Message::SuccessUpdatingSkin } else { Message::SuccessUpdatingSkinOther },
            vec![Placeholder::unparsed("name", name), head(env.cfg, shown)],
        );
        self.skin_changed_cooldown(env, out);
    }

    // ------------------------------------------------------------------ history / favourites

    fn list_begin<A: StorageAdapter>(&mut self, env: &mut Env<'_, A>, out: &mut Out, t: Uuid, favourites: bool) -> Step {
        let cfg = env.cfg;
        let now = env.now_secs;
        let entries: Vec<(i64, SkinIdentifier)> = if favourites {
            PlayerStorage::get_favourite_entries(env.adapter, &cfg.commands, t, 0, usize::MAX, now)
                .into_iter()
                .map(|e| (e.timestamp, e.skin_identifier))
                .collect()
        } else {
            PlayerStorage::get_history_entries(env.adapter, &cfg.commands, t, 0, usize::MAX, now)
                .into_iter()
                .map(|e| (e.timestamp, e.skin_identifier))
                .collect()
        };
        if entries.is_empty() {
            // Q9: the favourites list reports ERROR_NO_HISTORY as well.
            out.plain(Message::ErrorNoHistory);
            return Step::Stop;
        }
        out.plain(Message::Divider);
        for (ts, id) in entries {
            let resolved = SkinStorage::get_skin_data_by_identifier(env.adapter, env.recs, &id, now)
                .unwrap_or_else(steve);
            let skin = Self::skin_name_component(env, &id);
            out.send(
                Message::SuccessHistoryLine,
                vec![
                    Placeholder::parsed("timestamp", fmt_ts(cfg, ts)),
                    Placeholder::parsed("skin_id", id.identifier.clone()),
                    Placeholder::component("skin", skin),
                    head(cfg, &resolved),
                ],
            );
        }
        out.plain(Message::Divider);
        Step::Next
    }

    fn favourite_begin<A: StorageAdapter>(&mut self, env: &mut Env<'_, A>, out: &mut Out, t: Uuid) -> Step {
        let cfg = env.cfg;
        let now = env.now_secs;
        let (_, name) = Self::tname(env, t);
        let own = self.sender_equal(t);
        let Some(current) = PlayerStorage::get_skin_id_of_player(env.adapter, t, now) else {
            out.plain(Message::ErrorNoSkinToFavourite);
            return Step::Stop;
        };
        let resolved = SkinStorage::get_skin_data_by_identifier(env.adapter, env.recs, &current, now)
            .unwrap_or_else(steve);
        let skin = Self::skin_name_component(env, &current);
        if let Some(fav) = PlayerStorage::get_favourite_data(env.adapter, &cfg.commands, t, &current, now) {
            PlayerStorage::remove_favourite(env.adapter, t, &fav.skin_identifier);
            out.send(
                if own { Message::SuccessSkinUnfavourite } else { Message::SuccessSkinUnfavouriteOther },
                vec![
                    Placeholder::unparsed("name", name),
                    Placeholder::component("skin", skin),
                    Placeholder::parsed("timestamp", fmt_ts(cfg, fav.timestamp)),
                    head(cfg, &resolved),
                ],
            );
        } else {
            PlayerStorage::add_favourite(env.adapter, &cfg.commands, t, FavouriteData::of(now, current), now);
            // Q10: reported even when nothing was stored.
            out.send(
                if own { Message::SuccessSkinFavourite } else { Message::SuccessSkinFavouriteOther },
                vec![Placeholder::unparsed("name", name), Placeholder::component("skin", skin), head(cfg, &resolved)],
            );
        }
        Step::Next
    }

    // ------------------------------------------------------------------ /sr

    fn docs_permissions(out: &mut Out) {
        for p in perm::ALL {
            out.effects.push(Effect::PermDoc {
                prefix: format!("| `{}` | ", p.node()),
                desc: p.description(),
                suffix: " |".to_string(),
            });
        }
        for g in perm::groups() {
            let children = g
                .members
                .iter()
                .map(|p| format!("`{}`", p.node()))
                .collect::<Vec<_>>()
                .join(", ");
            let parents = g.parents.iter().map(|p| format!("`{}{p}`", perm::NAMESPACE)).collect::<Vec<_>>();
            let mut cell = parents;
            cell.push(children);
            out.effects.push(Effect::PermDoc {
                prefix: format!("| `{}` / `{}` | ", g.base, g.wildcard),
                desc: g.description,
                suffix: format!(" | {} |", cell.join(", ")),
            });
        }
    }

    fn info_player<A: StorageAdapter>(&mut self, env: &mut Env<'_, A>, out: &mut Out, input: &str) {
        out.plain(Message::AdmincommandInfoChecking);
        out.plain(Message::Divider);
        match try_parse_unique_id(input) {
            None => out.plain(Message::AdmincommandInfoInvalidUuid),
            Some(uuid) => match PlayerStorage::get_skin_id_of_player(env.adapter, uuid, env.now_secs) {
                Some(id) => out.send(
                    Message::AdmincommandInfoPlayer,
                    vec![
                        Placeholder::parsed("uuid", uuid.to_string()),
                        Placeholder::parsed("identifier", id.identifier.clone()),
                        Placeholder::parsed(
                            "variant",
                            id.skin_variant.map_or_else(|| "null".to_string(), |v| v.as_str().to_string()),
                        ),
                        Placeholder::parsed("type", id.skin_type.as_str()),
                    ],
                ),
                None => out.plain(Message::AdmincommandInfoNoSetSkin),
            },
        }
        out.plain(Message::Divider);
    }

    fn generic_info<A: StorageAdapter>(env: &Env<'_, A>, p: &SkinProperty) -> Effect {
        let url = get_skin_texture_url(&p.value).unwrap_or_default();
        let variant = crate::model::get_skin_variant(&p.value).map(|v| v.as_lower()).unwrap_or_default();
        let (uuid, name, ts) = match p.profile_data() {
            Ok(d) => (
                d.profile_id
                    .as_deref()
                    .and_then(crate::uuid_utils::convert_to_dashed)
                    .map(format_dashed)
                    .unwrap_or_default(),
                d.profile_name.unwrap_or_default(),
                d.timestamp,
            ),
            Err(_) => (String::new(), String::new(), 0),
        };
        Effect::Send(
            Message::AdmincommandInfoGeneric,
            vec![
                Placeholder::parsed("url", url),
                Placeholder::parsed("variant", variant),
                Placeholder::parsed("uuid", uuid),
                Placeholder::parsed("name", name),
                Placeholder::parsed("request_time", fmt_ts(env.cfg, ts.div_euclid(1000))),
            ],
        )
    }

    fn info_skin_reply<A: StorageAdapter>(out: &mut Out, msgs: Vec<Effect>) {
        let _ = std::marker::PhantomData::<A>;
        out.plain(Message::AdmincommandInfoChecking);
        out.plain(Message::Divider);
        out.effects.extend(msgs);
        out.plain(Message::Divider);
    }

    fn info_skin_error<A: StorageAdapter>(out: &mut Out, e: &str) {
        out.log(LogKind::Severe, format!("Failed to get data: {e}"));
        out.plain(Message::ErrorGeneric); // no `message` resolver (Q11)
        let _ = std::marker::PhantomData::<A>;
    }

    fn info_skin<A: StorageAdapter>(&mut self, env: &mut Env<'_, A>, out: &mut Out, input: &str) {
        let no_data = || vec![Effect::send(Message::NoSkinData)];
        if valid_skin_url(input) {
            let msgs = match env.adapter.get_url_skin_index(input) {
                Err(e) => return Self::info_skin_error::<A>(out, &e.0),
                Ok(None) => no_data(),
                Ok(Some(idx)) => match env.adapter.get_url_skin_data(input, idx.skin_variant) {
                    Err(e) => return Self::info_skin_error::<A>(out, &e.0),
                    Ok(None) => no_data(),
                    Ok(Some(d)) => vec![
                        Effect::Send(
                            Message::AdmincommandInfoUrlSkin,
                            vec![
                                Placeholder::parsed("url", input),
                                Placeholder::parsed("mine_skin_id", d.mine_skin_id.clone()),
                            ],
                        ),
                        Self::generic_info(env, &d.property),
                    ],
                },
            };
            return Self::info_skin_reply::<A>(out, msgs);
        }
        if let Some(h) = HardcodedSkins::get_hardcoded_skin(input) {
            let msgs = vec![
                Effect::Send(
                    Message::AdmincommandInfoHardcodedSkin,
                    vec![Placeholder::parsed("skin", h.identifier.identifier.clone())],
                ),
                Self::generic_info(env, &h.property),
            ];
            return Self::info_skin_reply::<A>(out, msgs);
        }
        match env.adapter.get_custom_skin_data(input) {
            Err(e) => return Self::info_skin_error::<A>(out, &e.0),
            Ok(Some(c)) => {
                let msgs = vec![
                    Effect::Send(Message::AdmincommandInfoCustomSkin, vec![Placeholder::parsed("skin", input)]),
                    Self::generic_info(env, &c.property),
                ];
                return Self::info_skin_reply::<A>(out, msgs);
            }
            Ok(None) => {}
        }
        out.need = Some(Need::CacheUuid { name: input.to_string() });
        self.st = St::InfoSkinCache { input: input.to_string() };
    }

    fn info_skin_cached<A: StorageAdapter>(
        &mut self,
        env: &mut Env<'_, A>,
        out: &mut Out,
        input: &str,
        res: Result<Option<Uuid>, SkinsError>,
    ) {
        let uuid = match res {
            Err(e) => return Self::info_skin_error::<A>(out, &e.to_string()),
            Ok(None) => return Self::info_skin_reply::<A>(out, vec![Effect::send(Message::NoSkinData)]),
            Ok(Some(u)) => u,
        };
        match env.adapter.get_player_skin_data(uuid) {
            Err(e) => Self::info_skin_error::<A>(out, &e.0),
            Ok(None) => Self::info_skin_reply::<A>(out, vec![Effect::send(Message::NoSkinData)]),
            Ok(Some(d)) => {
                let expires = d
                    .timestamp
                    .saturating_add(i64::from(env.cfg.storage.skin_expires_after).saturating_mul(60));
                let msgs = vec![
                    Effect::Send(
                        Message::AdmincommandInfoPlayerSkin,
                        vec![
                            Placeholder::parsed("skin", input),
                            Placeholder::parsed("timestamp", fmt_ts(env.cfg, d.timestamp)),
                            Placeholder::parsed("expires", fmt_ts(env.cfg, expires)),
                        ],
                    ),
                    Self::generic_info(env, &d.property),
                ];
                Self::info_skin_reply::<A>(out, msgs);
            }
        }
    }

    fn status_done<A: StorageAdapter>(&self, env: &mut Env<'_, A>, out: &mut Out, resp: &ServiceCheckResponse) {
        for r in &resp.results {
            if !r.success || env.cfg.dev.debug {
                out.effects.push(Effect::MiniMessage(r.message.clone()));
            }
        }
        let count = |t| resp.success_count(t).to_string();
        let total = |t| resp.total_count(t).to_string();
        for (m, t) in [
            (Message::AdmincommandStatusUuidApi, ServiceCheckType::Uuid),
            (Message::AdmincommandStatusProfileApi, ServiceCheckType::Profile),
        ] {
            out.send(m, vec![Placeholder::parsed("count", count(t)), Placeholder::parsed("total", total(t))]);
        }
        if resp.all_fully_successful() {
            out.plain(Message::AdmincommandStatusWorking);
        } else if resp.min_one_service_unavailable() {
            out.plain(Message::AdmincommandStatusBroken);
            out.plain(Message::AdmincommandStatusFirewall);
        } else {
            out.plain(Message::AdmincommandStatusDegraded);
        }
        out.plain(Message::Divider);
        out.send(Message::AdmincommandStatusSummaryVersion, vec![Placeholder::parsed("version", env.plugin_version)]);
        out.send(Message::AdmincommandStatusSummaryServer, vec![Placeholder::parsed("version", env.platform_version)]);
        out.send(Message::AdmincommandStatusSummaryProxymode, vec![Placeholder::parsed("proxy_mode", env.proxy_mode.to_string())]);
        out.send(Message::AdmincommandStatusSummaryCommit, vec![Placeholder::parsed("hash", env.commit)]);
        out.plain(Message::Divider);
    }
}

/// Perm re-export for the plugin glue.
#[must_use]
pub fn bypass_cooldown_node() -> String {
    Perm::BypassCooldown.node()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::super::tree::{DispatchCtx, dispatch};
    use super::*;
    use crate::storage::file_adapter::FileAdapter;
    use crate::storage::fs::MemFs;

    fn uid(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }

    fn online() -> Vec<OnlinePlayer> {
        vec![
            OnlinePlayer { uuid: uid(1), name: "Alice".into() },
            OnlinePlayer { uuid: uid(2), name: "Bob".into() },
        ]
    }

    struct World {
        cfg: Config,
        adapter: FileAdapter<MemFs>,
        recs: RecommendationsState,
        rng: SplitMix64,
        help: HelpText,
        online: Vec<OnlinePlayer>,
        now: i64,
    }

    impl World {
        fn new() -> Self {
            Self {
                cfg: Config::default(),
                adapter: FileAdapter::open(MemFs::new(), crate::config::GuiConfig::default(), 1_000).unwrap(),
                recs: RecommendationsState::new(),
                rng: SplitMix64::new(7),
                help: HelpText::new(),
                online: online(),
                now: 1_000,
            }
        }

        fn parse(&self, root: Root, line: &str, sender: &Sender) -> Result<Parsed, super::super::tree::DispatchError> {
            let has = |_: Perm| true;
            let ctx = DispatchCtx { sender, online: &self.online, has: &has, offline_warning_dismissed: false };
            dispatch(root, line, &ctx)
        }

        /// Run a command to completion with scripted answers (called for every need).
        fn run(
            &mut self,
            root: Root,
            line: &str,
            sender: &Sender,
            mut answer: impl FnMut(&Need) -> Answer,
        ) -> (Vec<Effect>, Vec<Need>) {
            let parsed = self.parse(root, line, sender).unwrap();
            let mut runner = Runner::new(sender.clone(), parsed);
            let mut effects = Vec::new();
            let mut needs = Vec::new();
            let mut ans = Answer::Start;
            for _ in 0..50 {
                let mut env = Env {
                    cfg: &self.cfg,
                    adapter: &mut self.adapter,
                    recs: &self.recs,
                    rng: &mut self.rng,
                    now_secs: self.now,
                    online: &self.online,
                    sender_skin: None,
                    help_text: &self.help,
                    platform_version: "1.0",
                    plugin_version: "2.0",
                    commit: "abc",
                    proxy_mode: false,
                };
                let out = runner.step(&mut env, ans);
                effects.extend(out.effects);
                match out.need {
                    None => break,
                    Some(n) => {
                        ans = answer(&n);
                        needs.push(n);
                    }
                }
            }
            (effects, needs)
        }
    }

    fn alice() -> Sender {
        Sender::Player { uuid: uid(1), name: "Alice".into() }
    }

    fn all_perms() -> Answer {
        let mut p = PermSet::new(false);
        for n in all_nodes() {
            p.insert(n, true);
        }
        p.insert("PumpkinSkins:skin.notch", true);
        Answer::Perms(p)
    }

    fn found(name: &str) -> Answer {
        let id = SkinIdentifier::of_custom(name);
        Answer::Find(Ok(Some(InputDataResult::of(id, SkinProperty::of("v", "s")))))
    }

    fn msgs(e: &[Effect]) -> Vec<Message> {
        e.iter()
            .filter_map(|e| match e {
                Effect::Send(m, _) => Some(*m),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn set_own_skin_applies_stores_and_sets_the_cooldown() {
        let mut w = World::new();
        let (e, needs) = w.run(Root::Skin, "set Notch", &alice(), |n| match n {
            Need::Perms(_) => all_perms(),
            Need::Find { .. } => found("notch"),
            other => panic!("{other:?}"),
        });
        assert_eq!(needs.len(), 2);
        assert!(e.iter().any(|x| matches!(x, Effect::Apply { player, .. } if *player == uid(1))));
        assert!(e.iter().any(|x| matches!(x, Effect::ScheduleCooldownDeletion { .. })));
        assert_eq!(msgs(&e), vec![Message::SuccessSkinChange]);
        assert!(PlayerStorage::get_skin_id_of_player(&mut w.adapter, uid(1), 1_000).is_some());
        let has = PlayerStorage::get_top_of_history(&mut w.adapter, &w.cfg.commands, uid(1), 0, 1_000);
        assert!(has.is_some(), "own set is written to history");
    }

    #[test]
    fn set_other_uses_the_other_message_and_no_history() {
        let mut w = World::new();
        let (e, _) = w.run(Root::Skin, "set Notch Bob", &alice(), |n| match n {
            Need::Perms(_) => all_perms(),
            _ => found("notch"),
        });
        assert_eq!(msgs(&e), vec![Message::SuccessSkinChangeOther]);
        assert!(e.iter().any(|x| matches!(x, Effect::Apply { player, .. } if *player == uid(2))));
        assert!(PlayerStorage::get_top_of_history(&mut w.adapter, &w.cfg.commands, uid(2), 0, 1_000).is_none());
    }

    #[test]
    fn set_denied_by_can_set_skin_gives_the_message_and_no_cooldown() {
        let mut w = World::new();
        w.cfg.commands.restrict_skin_urls.enabled = true;
        let (e, needs) = w.run(Root::Skin, "set https://evil.example/a.png", &alice(), |n| match n {
            Need::Perms(_) => Answer::Perms(PermSet::new(false)),
            other => panic!("{other:?}"),
        });
        assert_eq!(needs.len(), 1);
        assert_eq!(msgs(&e), vec![Message::PlayerHasNoPermissionUrl]);
        assert!(!e.iter().any(|x| matches!(x, Effect::ScheduleCooldownDeletion { .. })));
    }

    #[test]
    fn not_premium_returns_before_any_cooldown() {
        let mut w = World::new();
        let (e, _) = w.run(Root::Skin, "set Nobody", &alice(), |n| match n {
            Need::Perms(_) => all_perms(),
            _ => Answer::Find(Ok(None)),
        });
        assert_eq!(msgs(&e), vec![Message::NotPremium]);
        assert!(!e.iter().any(|x| matches!(x, Effect::ScheduleCooldownDeletion { .. })));
    }

    #[test]
    fn clear_applies_empty_for_online_and_sets_the_cooldown() {
        let mut w = World::new();
        PlayerStorage::set_skin_id_of_player(&mut w.adapter, uid(1), SkinIdentifier::of_custom("x"), 1_000);
        let (e, _) = w.run(Root::Skin, "clear", &alice(), |n| match n {
            Need::Resolve { .. } => Answer::Resolved(Ok(None)),
            other => panic!("{other:?}"),
        });
        assert_eq!(msgs(&e), vec![Message::SuccessSkinClear]);
        assert!(PlayerStorage::get_skin_id_of_player(&mut w.adapter, uid(1), 1_000).is_none());
        assert!(e.iter().any(|x| matches!(x, Effect::ScheduleCooldownDeletion { .. })));
    }

    #[test]
    fn undo_without_history_reports_error_no_undo() {
        let mut w = World::new();
        let (e, _) = w.run(Root::Skin, "undo", &alice(), |_| all_perms());
        assert_eq!(msgs(&e), vec![Message::ErrorNoUndo]);
    }

    #[test]
    fn history_and_favourites_report_no_history_when_empty() {
        let mut w = World::new();
        let (e, _) = w.run(Root::Skin, "history", &alice(), |_| all_perms());
        assert_eq!(msgs(&e), vec![Message::ErrorNoHistory]);
        let (e, _) = w.run(Root::Skin, "favourites", &alice(), |_| all_perms());
        assert_eq!(msgs(&e), vec![Message::ErrorNoHistory], "Q9");
    }

    #[test]
    fn favourite_without_skin_and_toggle() {
        let mut w = World::new();
        let (e, _) = w.run(Root::Skin, "favourite", &alice(), |_| all_perms());
        assert_eq!(msgs(&e), vec![Message::ErrorNoSkinToFavourite]);
        PlayerStorage::set_skin_id_of_player(&mut w.adapter, uid(1), SkinIdentifier::of_custom("x"), 1_000);
        let (e, _) = w.run(Root::Skin, "favourite", &alice(), |_| all_perms());
        assert_eq!(msgs(&e), vec![Message::SuccessSkinFavourite]);
        let (e, _) = w.run(Root::Skin, "favourite", &alice(), |_| all_perms());
        assert_eq!(msgs(&e), vec![Message::SuccessSkinUnfavourite]);
    }

    #[test]
    fn url_command_rejects_an_invalid_url_before_anything() {
        let mut w = World::new();
        let (e, needs) = w.run(Root::Skin, "url notaurl", &alice(), |_| all_perms());
        assert!(needs.is_empty());
        assert_eq!(msgs(&e), vec![Message::ErrorInvalidUrlskin]);
    }

    #[test]
    fn skull_get_gives_a_head_and_sets_the_skull_cooldown() {
        let mut w = World::new();
        let (e, _) = w.run(Root::Skull, "get Notch", &alice(), |n| match n {
            Need::Perms(_) => all_perms(),
            _ => found("notch"),
        });
        assert!(e.iter().any(|x| matches!(x, Effect::GiveHead { player, .. } if *player == uid(1))));
        assert_eq!(msgs(&e), vec![Message::SuccessSkullGet]);
        assert!(e.iter().any(|x| matches!(x, Effect::ScheduleCooldownDeletion { group, .. } if group == "skull")));
    }

    #[test]
    fn console_selector_all_runs_each_target() {
        let mut w = World::new();
        PlayerStorage::set_skin_id_of_player(&mut w.adapter, uid(1), SkinIdentifier::of_custom("x"), 1_000);
        let (e, needs) = w.run(Root::Skin, "clear -all", &Sender::Console, |_| Answer::Resolved(Ok(None)));
        assert_eq!(needs.len(), 2);
        assert_eq!(msgs(&e), vec![Message::SuccessSkinClearOther, Message::SuccessSkinClearOther]);
    }

    #[test]
    fn sr_drop_player_unknown_and_known() {
        let mut w = World::new();
        let (e, _) = w.run(Root::Sr, "drop player Ghost", &Sender::Console, |_| Answer::CacheUuid(Ok(None)));
        assert_eq!(msgs(&e), vec![Message::AdmincommandDropPlayerNotFound]);
        PlayerStorage::set_skin_id_of_player(&mut w.adapter, uid(9), SkinIdentifier::of_custom("x"), 1_000);
        let (e, _) = w.run(Root::Sr, "drop player Ghost", &Sender::Console, |_| Answer::CacheUuid(Ok(Some(uid(9)))));
        assert_eq!(msgs(&e), vec![Message::SuccessAdminDrop]);
        assert!(PlayerStorage::get_skin_id_of_player(&mut w.adapter, uid(9), 1_000).is_none());
    }

    #[test]
    fn sr_info_player_forms() {
        let mut w = World::new();
        let (e, _) = w.run(Root::Sr, "info player nope", &Sender::Console, |_| Answer::Start);
        assert_eq!(
            msgs(&e),
            vec![Message::AdmincommandInfoChecking, Message::Divider, Message::AdmincommandInfoInvalidUuid, Message::Divider]
        );
        let line = format!("info player {}", uid(5));
        let (e, _) = w.run(Root::Sr, &line, &Sender::Console, |_| Answer::Start);
        assert!(msgs(&e).contains(&Message::AdmincommandInfoNoSetSkin));
    }

    #[test]
    fn sr_reload_status_dump_purge_flow() {
        let mut w = World::new();
        let (e, n) = w.run(Root::Sr, "reload", &Sender::Console, |_| Answer::Reloaded);
        assert_eq!(n, vec![Need::Reload]);
        assert_eq!(msgs(&e), vec![Message::SuccessAdminReload]);
        let (e, _) = w.run(Root::Sr, "dump", &Sender::Console, |_| Answer::Dump(Ok(Some("k".into()))));
        assert_eq!(msgs(&e), vec![Message::AdmincommandDumpUploading, Message::AdmincommandDumpSuccess]);
        let (e, _) = w.run(Root::Sr, "dump", &Sender::Console, |_| Answer::Dump(Ok(None)));
        assert_eq!(msgs(&e), vec![Message::AdmincommandDumpUploading, Message::AdmincommandDumpError]);
        let (e, n) = w.run(Root::Sr, "purgeolddata 5", &Sender::Console, |_| Answer::Purged(true));
        assert_eq!(n, vec![Need::Purge { days: 5 }]);
        assert_eq!(msgs(&e), vec![Message::AdmincommandPurgeolddataSuccess]);
    }

    #[test]
    fn createcustom_and_setcustomname() {
        let mut w = World::new();
        let (e, _) = w.run(Root::Sr, "createcustom mine Notch", &Sender::Console, |_| found("x"));
        assert_eq!(msgs(&e), vec![Message::SuccessAdminCreatecustom]);
        let (e, _) = w.run(Root::Sr, "setcustomname mine <red>Mine", &Sender::Console, |_| Answer::Start);
        assert_eq!(msgs(&e), vec![Message::SuccessAdminSetcustomname]);
        let (e, _) = w.run(Root::Sr, "setcustomname nothere x", &Sender::Console, |_| Answer::Start);
        assert!(matches!(e.as_slice(), [Effect::InternalError(_)]), "Q12: {e:?}");
    }

    #[test]
    fn help_asks_for_permissions_then_renders() {
        let mut w = World::new();
        let (e, n) = w.run(Root::Skin, "help", &alice(), |_| all_perms());
        assert!(matches!(n.as_slice(), [Need::Perms(_)]));
        assert!(!e.is_empty());
    }

    #[test]
    fn custom_help_replaces_skin_help() {
        let mut w = World::new();
        w.cfg.commands.custom_help.enabled = true;
        w.cfg.commands.custom_help.message = vec!["<red>hi".into()];
        let (e, n) = w.run(Root::Skin, "", &alice(), |_| all_perms());
        assert!(n.is_empty());
        assert_eq!(e, vec![Effect::MiniMessage("<red>hi".into())]);
    }

    #[test]
    fn pre_check_console_only_and_cooldown() {
        let mut w = World::new();
        let p = w.parse(Root::Sr, "purgeolddata 1", &alice());
        assert!(p.is_ok(), "dispatch itself does not check ConsoleOnly");
        let p = p.unwrap();
        assert_eq!(
            pre_check(&p, &alice(), &mut w.adapter, false, 1_000),
            Some(Effect::send(Message::OnlyAllowedOnConsole))
        );
        let p = w.parse(Root::Skin, "clear", &alice()).unwrap();
        assert_eq!(pre_check(&p, &alice(), &mut w.adapter, false, 1_000), None);
        let _ = CooldownStore::set(&mut w.adapter, uid(1), GROUP_SKIN, 1_000, 30);
        assert!(matches!(
            pre_check(&p, &alice(), &mut w.adapter, false, 1_001),
            Some(Effect::Cooldown { .. })
        ));
        assert_eq!(pre_check(&p, &alice(), &mut w.adapter, true, 1_001), None, "bypass");
    }

    #[test]
    fn json_components_convert() {
        let c = json_to_component(r#"{"text":"hi","color":"red","bold":true}"#);
        assert_eq!(c.to_plain(), "hi");
    }
}
