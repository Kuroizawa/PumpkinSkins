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
mod jobs;
mod listener;
mod msg;
mod selftest;
mod state;
mod text;
mod tick;
mod util;
mod worlds;

use std::sync::atomic::Ordering;

use pumpkin_plugin_api::{Context, Plugin, PluginMetadata, permissions};
use tracing::{error, info};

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

    fn on_load(&self, context: Context) -> pumpkin_plugin_api::Result<()> {
        state::state().shutting_down.store(false, Ordering::Relaxed);
        // Spec05 §2 order: data folder -> config -> locales -> storage -> connections. A failing
        // stage logs its error and leaves the plugin half-initialised (spec05 fact 14).
        boot::boot(&context.get_data_folder());

        let server = context.get_server();
        boot::start_recommendations(&server);
        let limbo = state::with_core(|c| c.cfg.pumpkin.limbo_world.clone());
        if let Some(name) = limbo {
            worlds::init(&server, &name);
        }

        if let Err(e) = listener::register(&context) {
            error!("Could not register the event handlers: {e}");
        }
        if let Err(e) = gui::register(&context) {
            error!("Could not register the GUI handlers: {e}");
        }
        commands::register(&context);
        debugcmd::register(&context);
        tick::start(&context);

        info!("PumpkinSkins {} enabled", env!("CARGO_PKG_VERSION"));
        Ok(())
    }

    fn on_unload(&self, _context: Context) -> pumpkin_plugin_api::Result<()> {
        state::state().shutting_down.store(true, Ordering::Relaxed);
        tick::stop();
        jobs::shutdown();
        commands::shutdown();
        gui::shutdown();
        // Storage writes through on every change; nothing else to flush.
        info!("PumpkinSkins {} unloaded", env!("CARGO_PKG_VERSION"));
        Ok(())
    }
}

pumpkin_plugin_api::register_plugin!(PumpkinSkins);
