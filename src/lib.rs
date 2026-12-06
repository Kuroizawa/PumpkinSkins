//! PumpkinSkins — SkinsRestorer port for Pumpkin MC (WASM plugin entrypoint).

#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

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

    fn on_load(&self, _context: Context) -> pumpkin_plugin_api::Result<()> {
        info!("PumpkinSkins {} enabled", env!("CARGO_PKG_VERSION"));
        Ok(())
    }

    fn on_unload(&self, _context: Context) -> pumpkin_plugin_api::Result<()> {
        info!("PumpkinSkins {} unloaded", env!("CARGO_PKG_VERSION"));
        Ok(())
    }
}

pumpkin_plugin_api::register_plugin!(PumpkinSkins);
