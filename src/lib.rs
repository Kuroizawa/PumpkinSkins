//! PumpkinSkins — SkinsRestorer port for Pumpkin MC (WASM plugin entrypoint).

#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod apply;
mod boot;
mod commands;
mod complete;
mod debugcmd;
mod fsx;
mod gui;
mod http;
mod ipc;
mod jobs;
mod listener;
mod msg;
mod proxy;
mod selftest;
mod state;
mod text;
mod update;
mod tick;
mod util;
mod worlds;

/// The GPL-3.0 text, carried in the binary.
const LICENSE_TEXT: &str = include_str!("../LICENSE");

use std::sync::atomic::Ordering;

use pumpkin_plugin_api::{Context, Plugin, PluginMetadata, permissions};
use tracing::info;

struct PumpkinSkins;

impl Plugin for PumpkinSkins {
    fn new() -> Self {
        Self
    }

    fn metadata(&self) -> PluginMetadata {
        PluginMetadata {
            name: "PumpkinSkins".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            authors: vec!["PumpkinSkins Contributors".into()],
            description: env!("CARGO_PKG_DESCRIPTION").into(),
            dependencies: vec![],
            permissions: vec![
                permissions::HTTP_OUTBOUND.into(),
                permissions::FS_READ_DATA.into(),
                permissions::FS_WRITE_DATA.into(),
            ],
        }
    }

    async fn on_load(&self, context: Context) -> pumpkin_plugin_api::Result<()> {
        state::state().shutting_down.store(false, Ordering::Relaxed);
        // Spec05 §2 order: data folder -> config -> locales -> storage -> connections. A failing
        // stage logs its error and leaves the plugin half-initialised (spec05 fact 14).
        boot::boot(&context.get_data_folder());
        // The licence travels inside the module and is written next to the config (GPL-3.0 §4, §6).
        let licence = std::path::Path::new(&context.get_data_folder()).join("LICENSE.txt");
        if !licence.exists()
            && let Err(e) = std::fs::write(&licence, LICENSE_TEXT)
        {
            tracing::debug!("Could not write LICENSE.txt: {e}");
        }

        // Proxy backend mode (spec05 §2.5) is decided before commands and login handlers exist.
        proxy::init(&context);
        let server = context.get_server();
        boot::start_recommendations(&server).await;
        update::init(&server);
        let limbo = state::with_core(|c| c.cfg.pumpkin.limbo_world.clone());
        if let Some(name) = limbo {
            worlds::init(&server, &name).await;
        }

        listener::register(&context);
        gui::register(&context);
        commands::register(&context).await;
        debugcmd::register(&context).await;
        tick::start();

        info!("PumpkinSkins {} enabled", env!("CARGO_PKG_VERSION"));
        Ok(())
    }

    async fn handle_ipc_message(
        &self,
        sender: String,
        message: Vec<u8>,
    ) -> Result<Vec<u8>, String> {
        Ok(ipc::handle(&sender, &message))
    }

    async fn on_unload(&self, context: Context) -> pumpkin_plugin_api::Result<()> {
        state::state().shutting_down.store(true, Ordering::Relaxed);
        tick::stop();
        // Players parked in the limbo world go home first, then the world is unloaded (A3).
        let server = context.get_server();
        if let Some(limbo) = state::limbo_name() {
            // Live trips are abandoned: their origin is where the rescue sends the player.
            state::with_marks(|m| {
                let trips: Vec<_> = m.trips.drain().collect();
                m.lost.extend(trips);
            });
            for player in server.get_all_players() {
                if player.get_world().get_name() == limbo {
                    apply::rescue_from_limbo(&server, util::to_uuid(player.get_id())).await;
                }
            }
        }
        worlds::teardown(&server).await;
        jobs::shutdown();
        commands::shutdown();
        ipc::shutdown();
        gui::shutdown();
        // Storage writes through on every change; nothing else to flush.
        info!("PumpkinSkins {} unloaded", env!("CARGO_PKG_VERSION"));
        Ok(())
    }
}

pumpkin_plugin_api::register_plugin!(PumpkinSkins);
