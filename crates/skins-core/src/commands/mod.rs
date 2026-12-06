//! Command layer without the host (plan 04 section A, spec06).
//!
//! - [`tree`]: the command table, the tokenizer/dispatcher that reproduces Cloud (spec06 §2, §7),
//!   suggestions and syntax strings.
//! - [`selector`]: the `<selector>` argument (spec06 §5).
//! - [`perm`]: the permission table, defaults and `canSetSkin` (spec06 §6, spec07 §2).
//! - [`help`]: `MinecraftHelp` output (spec06 §3).
//! - [`run`]: every command body as a resumable machine that returns [`Effect`]s and asks the
//!   plugin for [`Need`]s (permission lookups, lookups through the job system).

pub mod help;
pub mod perm;
pub mod run;
pub mod selector;
pub mod skull;
pub mod tree;

use uuid::Uuid;

pub use help::{HelpText, help_effects};
pub use perm::{Perm, PermDefault, PermSet, can_set_skin, can_set_skin_nodes};
pub use run::{Answer, Effect, Env, Need, Out, Runner};
pub use selector::{Selector, SelectorError, parse_selector};
pub use tree::{
    Args, Cmd, DispatchCtx, DispatchError, Parsed, Root, SenderReq, ArgValue, dispatch, help_messages, suggest,
};

/// An online player as the command layer sees it (handles never cross into the core).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnlinePlayer {
    pub uuid: Uuid,
    pub name: String,
}

/// Who runs a command (`SRCommandSender`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sender {
    Console,
    Player { uuid: Uuid, name: String },
}

impl Sender {
    #[must_use]
    pub const fn is_player(&self) -> bool {
        matches!(self, Self::Player { .. })
    }

    #[must_use]
    pub const fn uuid(&self) -> Option<Uuid> {
        match self {
            Self::Console => None,
            Self::Player { uuid, .. } => Some(*uuid),
        }
    }

    #[must_use]
    pub fn name(&self) -> Option<&str> {
        match self {
            Self::Console => None,
            Self::Player { name, .. } => Some(name),
        }
    }
}
