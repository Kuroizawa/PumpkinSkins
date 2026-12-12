//! Example consumer of the PumpkinSkins plugin API (JSON over Pumpkin IPC, see `docs/API.md`).
//!
//! Console command `skinsapi`:
//!
//! - `skinsapi send <json>` sends the request to PumpkinSkins and logs `API-REPLY <json>`.
//! - `skinsapi subscribe` / `skinsapi unsubscribe` (un)subscribe to the apply event.
//! - `skinsapi mode pass|cancel|replace:<textures value>` decides what the subscriber answers.
//!
//! Every apply event that arrives is logged as `API-EVENT <json>`.

#![forbid(unsafe_code)]

use std::sync::Mutex;

use pumpkin_plugin_api::command::{
    Arg, ArgumentType, Command, CommandError, CommandNode, CommandSender, ConsumedArgs, StringType,
};
use pumpkin_plugin_api::commands::CommandHandler;
use pumpkin_plugin_api::permission::{Permission, PermissionDefault, PermissionLevel};
use pumpkin_plugin_api::text::TextComponent;
use pumpkin_plugin_api::{Context, Plugin, PluginMetadata, Server};
use tracing::info;

const PERMISSION: &str = "SkinsApiExample:use";
const SKINS: &str = "PumpkinSkins";

/// What the subscriber answers to an apply event.
static MODE: Mutex<String> = Mutex::new(String::new());

struct Example;

fn say(sender: &CommandSender, text: &str) {
    sender.send_message(TextComponent::text(text));
}

fn greedy(args: &ConsumedArgs) -> String {
    match args.get_value("text") {
        Arg::Simple(s) => s,
        _ => String::new(),
    }
}

async fn call(request: &str) -> String {
    match pumpkin_plugin_api::ipc::send_ipc_message(SKINS.to_string(), request.as_bytes().to_vec()).await {
        Ok(Ok(reply)) => String::from_utf8_lossy(&reply).into_owned(),
        Ok(Err(e)) => format!("{{\"ok\":false,\"error\":\"{e}\"}}"),
        Err(()) => "{\"ok\":false,\"error\":\"PumpkinSkins is not loaded\"}".to_string(),
    }
}

struct Send;
impl CommandHandler for Send {
    async fn handle(&self, sender: CommandSender, _server: Server, args: ConsumedArgs) -> Result<i32, CommandError> {
        let reply = call(&greedy(&args)).await;
        info!("API-REPLY {reply}");
        say(&sender, &reply);
        Ok(1)
    }
}

struct Subscribe(&'static str);
impl CommandHandler for Subscribe {
    async fn handle(&self, sender: CommandSender, _server: Server, _args: ConsumedArgs) -> Result<i32, CommandError> {
        let reply = call(self.0).await;
        info!("API-REPLY {reply}");
        say(&sender, &reply);
        Ok(1)
    }
}

struct Mode;
impl CommandHandler for Mode {
    async fn handle(&self, sender: CommandSender, _server: Server, args: ConsumedArgs) -> Result<i32, CommandError> {
        *MODE.lock().unwrap_or_else(|e| e.into_inner()) = greedy(&args);
        info!("API-MODE {}", greedy(&args));
        say(&sender, "mode set");
        Ok(1)
    }
}

fn text_arg() -> CommandNode {
    CommandNode::argument("text", &ArgumentType::String(StringType::Greedy))
}

impl Plugin for Example {
    fn new() -> Self {
        Self
    }

    fn metadata(&self) -> PluginMetadata {
        PluginMetadata {
            name: "SkinsApiExample".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            authors: vec!["PumpkinSkins Contributors".into()],
            description: env!("CARGO_PKG_DESCRIPTION").into(),
            dependencies: vec![],
            permissions: vec![],
        }
    }

    async fn on_load(&self, context: Context) -> pumpkin_plugin_api::Result<()> {
        let _ = context.register_permission(&Permission {
            node: PERMISSION.to_string(),
            description: "Use the skinsapi example command".to_string(),
            default: PermissionDefault::Op(PermissionLevel::Four),
            children: Vec::new(),
        });
        let command = Command::new(&["skinsapi".to_string()], "PumpkinSkins API example")
            .then(CommandNode::literal("send").then(text_arg().execute(Send)))
            .then(CommandNode::literal("subscribe").execute(Subscribe("{\"op\":\"subscribe_apply\"}")))
            .then(CommandNode::literal("unsubscribe").execute(Subscribe("{\"op\":\"unsubscribe_apply\"}")))
            .then(CommandNode::literal("mode").then(text_arg().execute(Mode)));
        context.register_command(command, PERMISSION.to_string()).await;
        info!("SkinsApiExample {} enabled", env!("CARGO_PKG_VERSION"));
        Ok(())
    }

    async fn on_unload(&self, _context: Context) -> pumpkin_plugin_api::Result<()> {
        Ok(())
    }

    /// The apply event of PumpkinSkins: answer according to the mode.
    async fn handle_ipc_message(&self, sender: String, message: Vec<u8>) -> Result<Vec<u8>, String> {
        if sender != SKINS {
            return Err("only PumpkinSkins may send events".to_string());
        }
        info!("API-EVENT {}", String::from_utf8_lossy(&message));
        let mode = MODE.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let reply = if mode == "cancel" {
            "{\"cancelled\":true}".to_string()
        } else if let Some(value) = mode.strip_prefix("replace:") {
            format!("{{\"property\":{{\"value\":\"{value}\",\"signature\":\"\"}}}}")
        } else {
            "{}".to_string()
        };
        Ok(reply.into_bytes())
    }
}

pumpkin_plugin_api::register_plugin!(Example);
