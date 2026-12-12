//! `skinsdebug`: the temporary console command of step 03 (plan F1). The real `/skin` tree is
//! step 04. Console only; results of asynchronous work are logged (`info!`) because the command
//! handle is gone when the job finishes.

use pumpkin_plugin_api::command::{
    Arg, ArgumentType, Command, CommandError, CommandNode, CommandSender, ConsumedArgs, StringType,
};
use pumpkin_plugin_api::commands::CommandHandler;
use pumpkin_plugin_api::common::NamedColor;
use pumpkin_plugin_api::permission::{Permission, PermissionDefault, PermissionLevel};
use pumpkin_plugin_api::player::Player;
use pumpkin_plugin_api::text::TextComponent;
use pumpkin_plugin_api::{Context, Server};
use skins_core::commands::Root;
use skins_core::config::SelfRefresh;
use skins_core::connections::http::{HttpMethod, build_http_request};
use skins_core::model::SkinIdentifier;
use skins_core::model::SkinProperty;
use skins_core::storage::{
    PlayerStorage, SkinStorage,
    UpdatePlayerSkinMachine,
};
use tracing::info;
use uuid::Uuid;

use crate::apply;
use crate::commands;
use crate::jobs::{self, Kind, Machine};
use crate::state::{limbo_name, with_core, with_jobs, with_marks, with_sched};
use crate::util::{now_secs, to_uuid, value_hash};

pub const PERMISSION: &str = "PumpkinSkins:debug";

fn fail(msg: &str) -> CommandError {
    CommandError::CommandFailed(TextComponent::text(msg).color_named(NamedColor::Red))
}

fn say(sender: &CommandSender, text: &str) {
    info!("skinsdebug: {text}");
    sender.send_message(TextComponent::text(text));
}

fn simple(args: &ConsumedArgs, key: &str) -> String {
    match args.get_value(key) {
        Arg::Simple(s) => s,
        _ => String::new(),
    }
}

fn target(server: &Server, args: &ConsumedArgs) -> Result<Player, CommandError> {
    let name = simple(args, "player");
    server
        .get_player_by_name(&name)
        .ok_or_else(|| fail(&format!("Player {name} is not online.")))
}

/// The sub-commands (an enum, not function pointers: some of them are async).
#[derive(Clone, Copy)]
enum Cmd {
    Http,
    Set,
    SetRaw,
    Clear,
    Apply,
    Update,
    Refresh,
    Trip,
    Transfer,
    Info,
    Jobs,
    Selftest,
}

struct Run(Cmd);

impl CommandHandler for Run {
    async fn handle(
        &self,
        sender: CommandSender,
        server: Server,
        args: ConsumedArgs,
    ) -> Result<i32, CommandError> {
        if !sender.is_console() {
            return Err(fail("skinsdebug is a console command."));
        }
        let (sender, server, args) = (&sender, &server, &args);
        match self.0 {
            Cmd::Http => cmd_http(sender, server, args),
            Cmd::Set => cmd_set(sender, server, args).await,
            Cmd::SetRaw => cmd_setraw(sender, server, args).await,
            Cmd::Clear => cmd_clear(sender, server, args).await,
            Cmd::Apply => cmd_apply(sender, server, args).await,
            Cmd::Update => cmd_update(sender, server, args),
            Cmd::Refresh => cmd_refresh(sender, server, args).await,
            Cmd::Trip => cmd_trip(sender, server, args).await,
            Cmd::Transfer => cmd_transfer(sender, server, args).await,
            Cmd::Info => cmd_info(sender, server, args),
            Cmd::Jobs => cmd_jobs(sender, server, args),
            Cmd::Selftest => cmd_selftest(sender, server, args).await,
        }
    }
}

fn word(name: &str) -> CommandNode {
    CommandNode::argument(name, &ArgumentType::String(StringType::SingleWord))
}

fn greedy(name: &str) -> CommandNode {
    CommandNode::argument(name, &ArgumentType::String(StringType::Greedy))
}

fn player_cmd(name: &str, cmd: Cmd) -> CommandNode {
    CommandNode::literal(name).then(word("player").execute(Run(cmd)))
}

fn cmd_http(sender: &CommandSender, _server: &Server, args: &ConsumedArgs) -> Result<i32, CommandError> {
    let url = simple(args, "url");
    let ua = with_core(|c| (c.user_agent.clone(), c.cfg.advanced.no_connections))
        .ok_or_else(|| fail("PumpkinSkins is not initialised."))?;
    let request = build_http_request(ua.1, HttpMethod::Get, &url, &ua.0, &[], None, 10_000)
        .map_err(|e| fail(&format!("{e}")))?;
    jobs::spawn(Kind::DebugHttp { url: url.clone() }, Machine::Raw(Some(request)));
    say(sender, &format!("GET {url} started"));
    Ok(1)
}

/// `set <player> <input>`: the real `/skin set <input> <player>` handler, run as the console.
async fn cmd_set(sender: &CommandSender, server: &Server, args: &ConsumedArgs) -> Result<i32, CommandError> {
    let player = target(server, args)?;
    let input = simple(args, "input");
    say(sender, &format!("resolving '{input}' for {}", player.get_name()));
    let line = format!("set {} {}", commands::quote(&input), player.get_name());
    commands::run_console(server, Root::Skin, &line).await;
    Ok(1)
}

/// `setraw <player> <value> [signature]`: inject a property without any network (offline tests).
/// It is stored as the custom skin `raw_<name>` so the login path re-applies it.
async fn cmd_setraw(sender: &CommandSender, server: &Server, args: &ConsumedArgs) -> Result<i32, CommandError> {
    let player = target(server, args)?;
    let value = simple(args, "value");
    let signature = simple(args, "signature");
    let uuid = to_uuid(player.get_id());
    let skin_name = format!("raw_{}", player.get_name().to_lowercase());
    let property = SkinProperty::of(value, signature);
    let stored = with_core(|c| {
        SkinStorage::set_custom_skin_data(&mut c.adapter, &skin_name, property.clone());
        PlayerStorage::set_skin_id_of_player(
            &mut c.adapter,
            uuid,
            SkinIdentifier::of_custom(&skin_name),
            now_secs(),
        );
    });
    if stored.is_none() {
        return Err(fail("PumpkinSkins is not initialised."));
    }
    say(sender, &format!("raw skin {skin_name} value={} stored", value_hash(&property.value)));
    apply::apply_skin(server, uuid, property, true).await;
    Ok(1)
}

/// `clear <player>`: the real `/skin clear <player>` handler, run as the console.
async fn cmd_clear(sender: &CommandSender, server: &Server, args: &ConsumedArgs) -> Result<i32, CommandError> {
    let player = target(server, args)?;
    say(sender, &format!("clearing the stored skin of {}", player.get_name()));
    commands::run_console(server, Root::Skin, &format!("clear {}", player.get_name())).await;
    Ok(1)
}

/// `apply <player>`: the real `/sr applyskin <player>` handler, run as the console.
async fn cmd_apply(sender: &CommandSender, server: &Server, args: &ConsumedArgs) -> Result<i32, CommandError> {
    let player = target(server, args)?;
    say(sender, &format!("re-resolving the skin of {}", player.get_name()));
    commands::run_console(server, Root::Sr, &format!("applyskin {}", player.get_name())).await;
    Ok(1)
}

fn cmd_update(sender: &CommandSender, server: &Server, args: &ConsumedArgs) -> Result<i32, CommandError> {
    let player = target(server, args)?;
    let uuid = to_uuid(player.get_id());
    jobs::spawn(
        Kind::DebugRefresh { target: uuid },
        Machine::Update(Box::new(UpdatePlayerSkinMachine::refresh(uuid))),
    );
    say(sender, &format!("updating the Mojang skin of {}", player.get_name()));
    Ok(1)
}

async fn cmd_refresh(sender: &CommandSender, server: &Server, args: &ConsumedArgs) -> Result<i32, CommandError> {
    let player = target(server, args)?;
    apply::refresh(server, to_uuid(player.get_id())).await;
    say(sender, &format!("refresh of {} started", player.get_name()));
    Ok(1)
}

async fn cmd_trip(sender: &CommandSender, server: &Server, args: &ConsumedArgs) -> Result<i32, CommandError> {
    let player = target(server, args)?;
    apply::start_trip(server, to_uuid(player.get_id()), false).await;
    say(sender, &format!("round trip of {} started", player.get_name()));
    Ok(1)
}

async fn cmd_transfer(sender: &CommandSender, server: &Server, args: &ConsumedArgs) -> Result<i32, CommandError> {
    let player = target(server, args)?;
    let _ = apply::transfer(server, to_uuid(player.get_id())).await;
    say(sender, &format!("transfer of {} started", player.get_name()));
    Ok(1)
}

fn cmd_info(sender: &CommandSender, server: &Server, args: &ConsumedArgs) -> Result<i32, CommandError> {
    let player = target(server, args)?;
    let uuid: Uuid = to_uuid(player.get_id());
    let textures = match player.get_skin() {
        Some(s) => format!(
            "value={} signed={} len={}",
            value_hash(&s.value),
            s.signature.is_some(),
            s.value.len()
        ),
        None => "none".to_string(),
    };
    let stored = with_core(|c| {
        PlayerStorage::get_skin_id_of_player(&mut c.adapter, uuid, now_secs())
            .map(|id| format!("{}:{}", id.skin_type.as_str(), id.identifier))
    })
    .flatten()
    .unwrap_or_else(|| "none".to_string());
    let (trip, transfers, trips_done, transfers_done, login) = with_marks(|m| {
        (
            m.trips.contains_key(&uuid),
            m.transfers.contains_key(&uuid),
            m.round_trips_done,
            m.transfers_done,
            m.login.get(&uuid).map(|p| format!("{p:?}")),
        )
    });
    let (tick, last_us, max_us, over, later, cooldowns) = with_sched(|s| {
        (
            s.tick,
            s.last_tick_us,
            s.max_tick_us,
            s.ticks_over_hard_cap,
            s.pending_later(),
            s.pending_cooldowns(),
        )
    });
    let jobs = with_jobs(|j| j.count());
    let mode = with_core(|c| c.cfg.pumpkin.self_refresh).unwrap_or(SelfRefresh::Notice);
    say(
        sender,
        &format!(
            "INFO {} uuid={uuid} textures[{textures}] stored[{stored}] login[{login:?}] trip={trip} \
             transferMark={transfers} tripsDone={trips_done} transfersDone={transfers_done} \
             selfRefresh={} limbo={:?} jobs={jobs} http={} tick={tick} lastTickUs={last_us} \
             maxTickUs={max_us} overHardCap={over} later={later} cooldownDeletions={cooldowns}",
            player.get_name(),
            mode.as_str(),
            limbo_name(),
            crate::http::active_count()
        ),
    );
    Ok(1)
}

/// `skinsdebug jobs`: the number of queued jobs and in-flight HTTP requests (no player needed).
fn cmd_jobs(sender: &CommandSender, _server: &Server, _args: &ConsumedArgs) -> Result<i32, CommandError> {
    let jobs = with_jobs(|j| j.count());
    let (tick, last_us, max_us, over, later, handler_us) = with_sched(|s| {
        (s.tick, s.last_tick_us, s.max_tick_us, s.ticks_over_hard_cap, s.pending_later(), s.max_handler_us)
    });
    say(
        sender,
        &format!(
            "JOBS jobs={jobs} http={} later={later} tick={tick} lastTickUs={last_us} maxTickUs={max_us} overHardCap={over} maxHandlerUs={handler_us}",
            crate::http::active_count()
        ),
    );
    Ok(1)
}

async fn cmd_selftest(sender: &CommandSender, server: &Server, _args: &ConsumedArgs) -> Result<i32, CommandError> {
    say(sender, "selftest started");
    crate::selftest::run(server).await;
    Ok(1)
}

/// Register the permission and the command.
pub async fn register(context: &Context) {
    let _ = context.register_permission(&Permission {
        node: PERMISSION.to_string(),
        description: "Use the temporary skinsdebug console command".to_string(),
        default: PermissionDefault::Op(PermissionLevel::Four),
        children: Vec::new(),
    });
    let command = Command::new(&["skinsdebug".to_string()], "PumpkinSkins step-03 debug command")
        .then(CommandNode::literal("http").then(greedy("url").execute(Run(Cmd::Http))))
        .then(
            CommandNode::literal("set")
                .then(word("player").then(greedy("input").execute(Run(Cmd::Set)))),
        )
        .then(
            CommandNode::literal("setraw").then(
                word("player").then(
                    word("value")
                        .execute(Run(Cmd::SetRaw))
                        .then(word("signature").execute(Run(Cmd::SetRaw))),
                ),
            ),
        )
        .then(player_cmd("clear", Cmd::Clear))
        .then(player_cmd("apply", Cmd::Apply))
        .then(player_cmd("update", Cmd::Update))
        .then(player_cmd("refresh", Cmd::Refresh))
        .then(player_cmd("trip", Cmd::Trip))
        .then(player_cmd("transfer", Cmd::Transfer))
        .then(player_cmd("info", Cmd::Info))
        .then(CommandNode::literal("jobs").execute(Run(Cmd::Jobs)))
        .then(CommandNode::literal("selftest").execute(Run(Cmd::Selftest)));
    context.register_command(command, PERMISSION.to_string()).await;
}
