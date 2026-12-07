//! `/skin`, `/skins`, `/sr`, `/skull` (plan 04 section B).
//!
//! Every root is one Pumpkin command with a greedy `args` argument; **all** parsing lives in
//! `skins_core::commands` (spec06 §2, §7). A parsed command becomes a [`Runner`] that is stepped
//! with the answers to its [`Need`]s: permission lookups are answered at once, everything that
//! needs the network or a storage sweep is a job (`jobs.rs`) whose completion resumes the runner
//! (`on_job`). A runner of a player who left is dropped silently (B6).

use std::collections::BTreeMap;
use std::sync::Mutex;

use pumpkin_plugin_api::command::{
    ArgumentType, Command, CommandError, CommandNode, CommandSender, CommandSuggestion,
    CommandSuggestions, ConsumedArgs, StringType, SuggestionRequest,
};
use pumpkin_plugin_api::commands::{CommandHandler, CommandSuggestionHandler};
use pumpkin_plugin_api::common::NamedColor as WitColor;
use pumpkin_plugin_api::data_components::DataComponent;
use pumpkin_plugin_api::permission::{
    Permission, PermissionChild, PermissionDefault, PermissionLevel,
};
use pumpkin_plugin_api::player::Player;
use pumpkin_plugin_api::text::TextComponent;
use pumpkin_plugin_api::{Context, ItemStack, Server};
use skins_core::commands::perm::{self, PermDefault};
use skins_core::commands::skull::skull_profile_component;
use skins_core::commands::{
    Answer, Cmd, DispatchCtx, Effect, Env, Need, OnlinePlayer, Out, Perm, PermSet, Root, Runner,
    Sender, dispatch, suggest,
};
use skins_core::commands::run::{LogKind, pre_check};
use skins_core::connections::dump::{
    DumpBuildInfo, DumpEnvironmentInfo, DumpInfo, DumpOsInfo, DumpPlatformInfo, DumpPluginEntry,
    build_dump_plugin_info, build_dump_request, parse_dump_response,
};
use skins_core::connections::service_checker::ServiceCheckerMachine;
use skins_core::messages::Message;
use skins_core::model::{SkinProperty, get_skin_texture_hash};
use skins_core::storage::{
    CacheUuidLookupMachine, FindOrCreateSkinDataMachine, FindSkinDataMachine,
    GetSkinForPlayerMachine, PlayerStorage, StorageAdapter, UpdatePlayerSkinMachine,
};
use tracing::{debug, info, warn};
use uuid::Uuid;

use crate::jobs::{self, Kind, Machine, Output, PurgeJob};
use crate::msg::{self, Target};
use crate::state::{state, with_core};
use crate::util::{now_secs, to_uuid, to_wit};

/// The gate every root is registered with: it is the `command` node (default: everyone), so the
/// real checks run in the dispatcher and the Java "no permission" text is shown (spec06 §2.4).
pub const GATE: &str = "PumpkinSkins:command";

/// Proxy-backend mode (spec06 §4.32, decided at start): only `/sr`, `/sr help`, `/sr status` and
/// `/sr dump` exist then (`SRProxyCommand`).
fn proxy_mode() -> bool {
    crate::state::is_proxy_mode()
}

/// Run-time of an interrupted command: the runner and who runs it.
struct Active {
    id: u64,
    runner: Runner,
    sender: Sender,
}

static ACTIVE: Mutex<Vec<Active>> = Mutex::new(Vec::new());

fn take_active(id: u64) -> Option<Active> {
    let mut list = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
    let pos = list.iter().position(|a| a.id == id)?;
    Some(list.swap_remove(pos))
}

/// Plugin unload: forget every waiting command.
pub fn shutdown() {
    ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

// ---------------------------------------------------------------------------------------------
// Registration
// ---------------------------------------------------------------------------------------------

fn perm_default(d: PermDefault) -> PermissionDefault {
    match d {
        PermDefault::Everyone => PermissionDefault::Allow,
        // Bukkit's `op` default: any operator.
        PermDefault::Op => PermissionDefault::Op(PermissionLevel::One),
    }
}

fn register_permissions(context: &Context) {
    let reg = |p: Permission| {
        if let Err(e) = context.register_permission(&p) {
            warn!("Could not register the permission {}: {e}", p.node);
        }
    };
    for p in perm::ALL {
        reg(Permission {
            node: p.node(),
            description: format!("{} ({})", p.java_node(), p.suffix()),
            default: perm_default(p.default()),
            children: Vec::new(),
        });
    }
    for g in perm::groups() {
        for node in [&g.base, &g.wildcard] {
            reg(Permission {
                node: node.clone(),
                description: format!("{} / {}", g.java_base, g.java_wildcard),
                default: perm_default(g.default),
                children: g
                    .members
                    .iter()
                    .map(|m| PermissionChild { node: m.node(), value: true })
                    .collect(),
            });
        }
    }
}

struct Entry(Root);
struct Suggester(Root);

fn simple(args: &ConsumedArgs) -> String {
    match args.get_value("args") {
        pumpkin_plugin_api::command::Arg::Simple(s) => s,
        _ => String::new(),
    }
}

fn sender_of(sender: &CommandSender) -> Sender {
    match sender.as_player() {
        Some(p) => Sender::Player { uuid: to_uuid(p.get_id()), name: p.get_name() },
        None => Sender::Console,
    }
}

fn online_players(server: &Server) -> Vec<OnlinePlayer> {
    server
        .get_all_players()
        .into_iter()
        .map(|p| OnlinePlayer { uuid: to_uuid(p.get_id()), name: p.get_name() })
        .collect()
}

fn dismissed(sender: &Sender) -> bool {
    match sender.uuid() {
        Some(u) => with_core(|c| {
            PlayerStorage::is_offline_mode_warning_dismissed(&mut c.adapter, u, now_secs())
        })
        .unwrap_or(false),
        None => false,
    }
}

impl CommandHandler for Entry {
    fn handle(
        &self,
        sender: CommandSender,
        server: Server,
        args: ConsumedArgs,
    ) -> Result<i32, CommandError> {
        let who = sender_of(&sender);
        let has = |p: Perm| sender.has_permission(&server, &p.node());
        run_line(&server, self.0, &simple(&args), &who, &has);
        Ok(1)
    }
}

impl CommandSuggestionHandler for Suggester {
    fn suggest(
        &self,
        sender: CommandSender,
        server: Server,
        request: SuggestionRequest,
    ) -> CommandSuggestions {
        let who = sender_of(&sender);
        let online = online_players(&server);
        let has = |p: Perm| sender.has_permission(&server, &p.node());
        let ctx = DispatchCtx {
            sender: &who,
            online: &online,
            has: &has,
            offline_warning_dismissed: dismissed(&who),
        };
        let values = suggest(self.0, &request.remaining, &ctx)
            .into_iter()
            .map(|value| CommandSuggestion { value, tooltip: None })
            .collect();
        CommandSuggestions { start: request.start, length: 0, values }
    }
}

fn root_description(root: Root) -> &'static str {
    match root {
        Root::Skin => "Change your skin",
        Root::Skins => "Open the skins menu",
        Root::Sr => "SkinsRestorer administration",
        Root::Skull => "Get a skull",
    }
}

/// Register the permissions and the command roots (the `disable*Command` flags are read here,
/// once, like Java does at start-up: spec06 §4.0).
pub fn register(context: &Context) {
    register_permissions(context);
    let (skin_off, skull_off, gui_off) = with_core(|c| {
        (
            c.cfg.commands.disable_skin_command,
            c.cfg.commands.disable_skull_command,
            c.cfg.commands.disable_gui_command,
        )
    })
    .unwrap_or((false, false, false));
    for root in Root::ALL {
        let disabled = match root {
            Root::Skin => skin_off,
            Root::Skull => skull_off,
            Root::Skins => gui_off,
            Root::Sr => false,
        } || (proxy_mode() && root != Root::Sr);
        if disabled {
            info!("The /{} command is disabled by the configuration", root.name());
            continue;
        }
        let mut names = vec![root.name().to_string()];
        names.extend(root.aliases().iter().map(|a| (*a).to_string()));
        let command = Command::new(&names, root_description(root))
            .execute(Entry(root))
            .then(
                CommandNode::argument("args", &ArgumentType::String(StringType::Greedy))
                    .execute(Entry(root))
                    .suggest(Suggester(root)),
            );
        context.register_command(command, GATE);
    }
}

// ---------------------------------------------------------------------------------------------
// Dispatch
// ---------------------------------------------------------------------------------------------

/// Run one command line (`line` is everything after the root word) for `sender`.
pub fn run_line(server: &Server, root: Root, line: &str, sender: &Sender, has: &dyn Fn(Perm) -> bool) {
    let online = online_players(server);
    let ctx = DispatchCtx {
        sender,
        online: &online,
        has,
        offline_warning_dismissed: dismissed(sender),
    };
    let parsed = match dispatch(root, line, &ctx) {
        Ok(p) => p,
        Err(e) => {
            execute(server, sender, vec![e.to_effect()]);
            return;
        }
    };
    if proxy_mode() && !matches!(parsed.cmd, Cmd::Sr | Cmd::SrHelp | Cmd::SrHelpQuery | Cmd::SrStatus | Cmd::SrDump) {
        return;
    }
    let bypass = sender.uuid().is_none() || has(Perm::BypassCooldown);
    let blocked = with_core(|c| pre_check(&parsed, sender, &mut c.adapter, bypass, now_secs())).flatten();
    if let Some(effect) = blocked {
        execute(server, sender, vec![effect]);
        return;
    }
    let id = state().next_job_id.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let active = Active { id, runner: Runner::new(sender.clone(), parsed), sender: sender.clone() };
    drive(server, active, Answer::Start);
}

/// Run a command as the console (`skinsdebug` uses the real handlers, plan B5).
pub fn run_console(server: &Server, root: Root, line: &str) {
    run_line(server, root, line, &Sender::Console, &|_| true);
}

/// Quote a token for the core tokenizer (backslash escapes inside quotes).
#[must_use]
pub fn quote(token: &str) -> String {
    let escaped = token.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}

enum Next {
    Now(Answer),
    Spawned,
    Abort,
}

fn resolve_perms(server: &Server, sender: &Sender, nodes: &[String]) -> Option<PermSet> {
    match sender {
        Sender::Console => Some(PermSet::new(true)),
        Sender::Player { uuid, .. } => {
            let player = server.get_player_by_uuid(to_wit(*uuid))?;
            let mut set = PermSet::new(false);
            for node in nodes {
                set.insert(node.clone(), player.has_permission(node));
            }
            Some(set)
        }
    }
}

/// The platform section of the dump (A6): what the host exposes is the server version, and with
/// the `sys.info.os` permission the operating system. The plugin list is not available through
/// the API (PARITY A6), so it only holds this plugin.
fn dump_request(server: &Server) -> Option<skins_core::connections::http::HttpRequest> {
    let sys = server.get_sys_info();
    with_core(|c| {
        let info = DumpInfo {
            build_info: DumpBuildInfo {
                version: env!("CARGO_PKG_VERSION").to_string(),
                commit: env!("PUMPKINSKINS_COMMIT").to_string(),
                branch: env!("PUMPKINSKINS_BRANCH").to_string(),
                build_time: env!("PUMPKINSKINS_BUILD_TIME").to_string(),
                ci_name: "unknown".to_string(),
                ci_build_number: "unknown".to_string(),
            },
            plugin_info: build_dump_plugin_info(&c.cfg, Some(proxy_mode())),
            environment_info: DumpEnvironmentInfo {
                hybrid: false,
                platform: "pumpkin".to_string(),
                platform_type: "server".to_string(),
            },
            platform_info: DumpPlatformInfo {
                platform_name: "Pumpkin".to_string(),
                platform_vendor: "Pumpkin MC".to_string(),
                platform_version: sys.pumpkin_version.clone(),
                plugins: vec![DumpPluginEntry {
                    enabled: true,
                    id: "PumpkinSkins".to_string(),
                    name: "PumpkinSkins".to_string(),
                    version: env!("CARGO_PKG_VERSION").to_string(),
                    entry_point: "wasm".to_string(),
                    links: BTreeMap::new(),
                    authors: vec!["PumpkinSkins Contributors".to_string()],
                }],
            },
            os_info: DumpOsInfo {
                name: sys.os_name.clone().unwrap_or_else(|| std::env::consts::OS.to_string()),
                version: sys.os_version.clone().unwrap_or_default(),
                arch: std::env::consts::ARCH.to_string(),
            },
        };
        build_dump_request(&info, c.cfg.advanced.no_connections, &c.user_agent)
    })?
    .ok()
}

fn start_need(server: &Server, id: u64, sender: &Sender, need: Need) -> Next {
    let kind = Kind::Command { id };
    match need {
        Need::Perms(nodes) => match resolve_perms(server, sender, &nodes) {
            Some(set) => Next::Now(Answer::Perms(set)),
            None => Next::Abort,
        },
        Need::Find { input, variant } => {
            jobs::spawn(kind, Machine::Find(Box::new(FindOrCreateSkinDataMachine::new(input, variant))));
            Next::Spawned
        }
        Need::FindSkin { input } => {
            jobs::spawn(kind, Machine::FindSkin(Box::new(FindSkinDataMachine::new(input, None))));
            Next::Spawned
        }
        Need::Resolve { uuid, name, for_id } => {
            let machine = if for_id {
                GetSkinForPlayerMachine::for_id(uuid, name, false, false)
            } else {
                GetSkinForPlayerMachine::for_property(uuid, name, false, false)
            };
            jobs::spawn(kind, Machine::Login(Box::new(machine)));
            Next::Spawned
        }
        Need::Update { uuid } => {
            jobs::spawn(kind, Machine::Update(Box::new(UpdatePlayerSkinMachine::refresh(uuid))));
            Next::Spawned
        }
        Need::CacheUuid { name } => {
            jobs::spawn(kind, Machine::CacheUuid(Box::new(CacheUuidLookupMachine::new(name, false))));
            Next::Spawned
        }
        Need::Status => match with_core(|c| ServiceCheckerMachine::new(&mut c.rng)) {
            Some(m) => {
                jobs::spawn(kind, Machine::Status(Box::new(m)));
                Next::Spawned
            }
            None => Next::Abort,
        },
        Need::Dump => match dump_request(server) {
            Some(req) => {
                jobs::spawn(kind, Machine::Raw(Some(req)));
                Next::Spawned
            }
            None => Next::Now(Answer::Dump(Err("could not build the dump request".to_string()))),
        },
        Need::Reload => {
            crate::boot::reload();
            Next::Now(Answer::Reloaded)
        }
        Need::Purge { days } => {
            let target = now_secs().saturating_sub(i64::from(days).saturating_mul(86_400));
            jobs::spawn(kind, Machine::Purge(PurgeJob::new(target)));
            Next::Spawned
        }
    }
}

/// Step `active` with `answer` until it finishes or waits for a job.
fn drive(server: &Server, mut active: Active, mut answer: Answer) {
    // Bounded: a runner asks for at most a few inline answers in a row (R4).
    for _ in 0..64 {
        // Host calls first, with no lock held.
        let player: Option<Player> = match &active.sender {
            Sender::Player { uuid, .. } => match server.get_player_by_uuid(to_wit(*uuid)) {
                Some(p) => Some(p),
                None => {
                    debug!("command of {uuid} dropped: the player left");
                    return;
                }
            },
            Sender::Console => None,
        };
        let online = online_players(server);
        let cmd = active.runner.command();
        let sender_skin: Option<SkinProperty> = if cmd == Cmd::SkinEdit {
            player
                .as_ref()
                .and_then(Player::get_skin)
                .map(|s| SkinProperty::of(s.value, s.signature.unwrap_or_default()))
        } else {
            None
        };
        let target = match &player {
            Some(p) => Target::Player(p),
            None => Target::Console,
        };
        let help_text = if matches!(
            cmd,
            Cmd::Skin | Cmd::SkinHelp | Cmd::SkinHelpQuery | Cmd::Sr | Cmd::SrHelp
                | Cmd::SrHelpQuery | Cmd::Skull | Cmd::SkullHelp | Cmd::SkullHelpQuery
        ) {
            msg::help_text(&target)
        } else {
            Default::default()
        };
        let platform_version = if cmd == Cmd::SrStatus {
            server.get_sys_info().pumpkin_version
        } else {
            String::new()
        };
        let step_answer = std::mem::replace(&mut answer, Answer::Start);
        let runner = &mut active.runner;
        let out: Option<Out> = with_core(|core| {
            let skins_core_state = &mut *core;
            let mut env = Env {
                cfg: &skins_core_state.cfg,
                adapter: &mut skins_core_state.adapter,
                recs: &skins_core_state.recommendations,
                rng: &mut skins_core_state.rng,
                now_secs: now_secs(),
                online: &online,
                sender_skin: sender_skin.as_ref(),
                help_text: &help_text,
                platform_version: &platform_version,
                plugin_version: env!("CARGO_PKG_VERSION"),
                commit: env!("PUMPKINSKINS_COMMIT"),
                proxy_mode: proxy_mode(),
            };
            let out = runner.step(&mut env, step_answer);
            let logs = env.adapter.take_logs();
            (out, logs)
        })
        .map(|(out, logs)| {
            crate::boot::forward_logs(logs);
            out
        });
        let Some(out) = out else {
            warn!("A command was dropped: PumpkinSkins is not initialised");
            return;
        };
        execute(server, &active.sender, out.effects);
        let Some(need) = out.need else { return };
        match start_need(server, active.id, &active.sender, need) {
            Next::Now(a) => answer = a,
            Next::Abort => return,
            Next::Spawned => {
                ACTIVE.lock().unwrap_or_else(|e| e.into_inner()).push(active);
                return;
            }
        }
    }
    warn!("A command was stopped: too many inline steps");
}

/// A command job finished (`complete.rs`).
pub fn on_job(server: &Server, id: u64, out: Output) {
    let Some(active) = take_active(id) else { return };
    let answer = match out {
        Output::Find(r) => Answer::Find(r),
        Output::FindSkin(r) => Answer::FindSkin(r),
        Output::Login(r) => Answer::Resolved(r),
        Output::Update(r) => Answer::Updated(r),
        Output::CacheUuid(r) => Answer::CacheUuid(r),
        Output::Status(r) => Answer::Status(r),
        Output::Purge(ok) => Answer::Purged(ok),
        Output::Raw(r) => Answer::Dump(match r {
            Ok(resp) => parse_dump_response(&resp).map_err(|e| e.to_string()),
            Err(e) => Err(e),
        }),
        Output::PlayerSkin(_) | Output::Recs => return,
    };
    drive(server, active, answer);
}

// ---------------------------------------------------------------------------------------------
// Effects
// ---------------------------------------------------------------------------------------------

/// Run the effects in order. Messages go to the sender only while the sender is still there.
fn execute(server: &Server, sender: &Sender, effects: Vec<Effect>) {
    let player = match sender {
        Sender::Player { uuid, .. } => server.get_player_by_uuid(to_wit(*uuid)),
        Sender::Console => None,
    };
    let target = match (&player, sender) {
        (Some(p), _) => Some(Target::Player(p)),
        (None, Sender::Console) => Some(Target::Console),
        (None, Sender::Player { .. }) => None,
    };
    for effect in effects {
        match effect {
            Effect::Send(key, placeholders) => {
                if let Some(t) = &target {
                    msg::send(t, key, &placeholders);
                }
            }
            Effect::Component(c) => {
                if let Some(t) = &target {
                    msg::deliver(t, &c);
                }
            }
            Effect::MiniMessage(text) => {
                if let Some(t) = &target {
                    msg::send_minimessage(t, &text);
                }
            }
            Effect::Cooldown { remaining_secs } => {
                if let Some(t) = &target {
                    msg::send_cooldown(t, remaining_secs);
                }
            }
            Effect::PermDoc { prefix, desc, suffix } => {
                if let Some(t) = &target {
                    let line = format!("{prefix}{}{suffix}", msg::plain_of(t, desc));
                    msg::send_plain(t, &line);
                }
            }
            Effect::Apply { player: uuid, property } => {
                crate::apply::apply_skin(server, uuid, property, true);
            }
            Effect::GiveHead { player: uuid, item_name, property } => {
                give_head(server, uuid, &item_name, &property);
            }
            Effect::OpenGui { player: uuid } => crate::gui::open_menu(server, uuid),
            Effect::ScheduleCooldownDeletion { owner, group, at_secs } => {
                if at_secs <= now_secs() {
                    // A zero-second cooldown (`commands.skinChangeCooldown: 0`): Java's executor runs
                    // the deletion task at once; waiting for the next tick would refuse a second
                    // command that arrives within the same second.
                    crate::state::with_core(|c| {
                        skins_core::storage::CooldownStore::remove(&mut c.adapter, owner, &group);
                    });
                } else {
                    crate::tick::schedule_cooldown_deletions(vec![(at_secs, owner, group)]);
                }
            }
            Effect::Log(kind, text) => match kind {
                LogKind::Debug => debug!("{text}"),
                LogKind::Warning => warn!("{text}"),
                LogKind::Severe => tracing::error!("{text}"),
            },
            Effect::InternalError(detail) => {
                warn!("An internal error occurred while executing a command: {detail}");
                if let Some(Target::Player(p)) = &target {
                    p.send_system_message(
                        TextComponent::text(
                            "An internal error occurred while attempting to perform this command.",
                        )
                        .color_named(WitColor::Red),
                        false,
                    );
                } else if target.is_some() {
                    info!("An internal error occurred while attempting to perform this command.");
                }
            }
            Effect::Notice(text) => {
                if let Some(t) = &target {
                    msg::send_plain(t, &text);
                }
            }
        }
    }
    let _ = Message::Divider; // (keeps the import used when effects are empty)
}

/// `adapter.giveSkullItem`: a player head with the `profile` component, put into the first free
/// slot; Java ignores the `addItem` overflow, so a full inventory discards the head (spec06
/// §4.36, spec09 §6).
fn give_head(server: &Server, uuid: Uuid, item_name: &str, property: &SkinProperty) {
    let Some(player) = server.get_player_by_uuid(to_wit(uuid)) else { return };
    let Ok(hash) = get_skin_texture_hash(&property.value) else {
        warn!("The skull of {} has no texture hash", player.get_name());
        return;
    };
    let stack = ItemStack::new("player_head", 1);
    stack.set_component(DataComponent::Profile, &skull_profile_component(&hash));
    stack.set_custom_name(Some(TextComponent::text(item_name)));
    give_stack(&player, stack);
}

/// Put `stack` into the first free inventory slot; a full inventory discards it (as in Java).
pub(crate) fn give_stack(player: &Player, stack: ItemStack) {
    for slot in 0u8..36 {
        if player.get_inventory_item(slot).is_none() {
            player.set_inventory_item(slot, Some(stack));
            return;
        }
    }
    debug!("The inventory of {} is full: the skull is discarded (as in Java)", player.get_name());
}
