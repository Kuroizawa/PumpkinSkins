//! The limbo world of the refresh round trip (plan D2, feasibility §4.1).
//!
//! A void overworld with one bedrock platform at `y = 99` under the chunk of [`LIMBO_POS`], so a
//! parked player never falls while the return teleport is on its way. Pumpkin does not reload
//! plugin-created worlds: the world and its generator are set up on every start.

use std::sync::atomic::{AtomicU32, Ordering};

use pumpkin_plugin_api::worldgen::PluginBiome;
use pumpkin_plugin_api::{
    ChunkBuffer, ChunkGenerator, Dimension, GeneratorManager, PersistentDataHolder, Server,
};
use pumpkin_plugin_api::world::resolve_block_state;
use tracing::{debug, error, info, warn};

use crate::state::{limbo_name, set_limbo_name};

/// Namespace and key of the marker that makes a world "ours" (A3). Only a world carrying it is
/// ever reused or unloaded by the plugin.
const MARK_NS: &str = "PumpkinSkins";
const MARK_KEY: &str = "limbo";

/// Bedrock block state id for the platform (0 = not resolved yet = no platform).
static PLATFORM_STATE: AtomicU32 = AtomicU32::new(0);

/// Chunk coordinates of the platform (`LIMBO_POS` = block 8, 8 = chunk 0, 0).
const PLATFORM_Y: i32 = 99;

struct VoidWithPlatform;

impl ChunkGenerator for VoidWithPlatform {
    async fn generate_biomes(&self, chunk: ChunkBuffer) {
        chunk.fill_biome(PluginBiome::Plains);
    }

    async fn generate_noise(&self, chunk: ChunkBuffer) {
        let state = PLATFORM_STATE.load(Ordering::Relaxed);
        if state == 0 || chunk.x() != 0 || chunk.z() != 0 {
            return;
        }
        if let Ok(state) = u16::try_from(state) {
            chunk.fill_cuboid(0, PLATFORM_Y, 0, 15, PLATFORM_Y, 15, state);
        }
    }
}

/// Create the limbo world. Returns `true` when it exists afterwards.
pub async fn init(server: &Server, name: &str) -> bool {
    if name.trim().is_empty() {
        warn!("pumpkin.limboWorld is empty: the other players will not see skin changes immediately");
        return false;
    }
    // A3: `create_world` returns an existing world of that name. Never adopt a world that is not
    // ours (a typo like `world` would park players in the real overworld and later unload it).
    if server.has_world(name) {
        let ours = server
            .get_world_by_name(name)
            .is_some_and(|w| w.has_custom_data(MARK_NS, MARK_KEY));
        if !ours {
            error!(
                "pumpkin.limboWorld '{name}' is the name of a world that PumpkinSkins did not create; \
                 it is left alone and the limbo world is disabled (choose another name)"
            );
            return false;
        }
        debug!("limbo world '{name}' is still loaded from an earlier start of the plugin");
    }
    if let Some(state) = resolve_block_state("minecraft:bedrock", &[]) {
        PLATFORM_STATE.store(u32::from(state), Ordering::Relaxed);
    }
    let generator = GeneratorManager::register(VoidWithPlatform);
    let world = server.create_world(name.to_string(), Dimension::Overworld).await;
    world.set_chunk_generator(generator);
    world.set_string(MARK_NS, MARK_KEY, "1").await;
    set_limbo_name(Some(name.to_string()));
    info!("Limbo world '{name}' ready");
    true
}

/// Plugin stop (A3): unload the limbo world if (and only if) it carries our marker and nobody is
/// inside. The host offers no per-world "never save" switch and the plugin has no file access
/// outside its data folder, so the unload (which saves it a last time) is all that can be done.
pub async fn teardown(server: &Server) {
    let Some(name) = limbo_name() else { return };
    set_limbo_name(None);
    let ours = server
        .get_world_by_name(&name)
        .is_some_and(|w| w.has_custom_data(MARK_NS, MARK_KEY));
    if !ours {
        return;
    }
    match server.unload_world(name.clone()).await {
        Ok(()) => info!("Limbo world '{name}' unloaded"),
        Err(e) => debug!("Limbo world '{name}' stays loaded: {e}"),
    }
}
