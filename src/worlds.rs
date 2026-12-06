//! The limbo world of the refresh round trip (plan D2, feasibility §4.1).
//!
//! A void overworld with one bedrock platform at `y = 99` under the chunk of [`LIMBO_POS`], so a
//! parked player never falls while the return teleport is on its way. Pumpkin does not reload
//! plugin-created worlds: the world and its generator are set up on every start.

use std::sync::atomic::{AtomicU32, Ordering};

use pumpkin_plugin_api::worldgen::PluginBiome;
use pumpkin_plugin_api::{ChunkBuffer, ChunkGenerator, Dimension, GeneratorManager, Server};
use pumpkin_plugin_api::world::resolve_block_state;
use tracing::{info, warn};

use crate::state::set_limbo_name;

/// Bedrock block state id for the platform (0 = not resolved yet = no platform).
static PLATFORM_STATE: AtomicU32 = AtomicU32::new(0);

/// Chunk coordinates of the platform (`LIMBO_POS` = block 8, 8 = chunk 0, 0).
const PLATFORM_Y: i32 = 99;

struct VoidWithPlatform;

impl ChunkGenerator for VoidWithPlatform {
    fn generate_biomes(&self, chunk: &mut ChunkBuffer) {
        chunk.fill_biome(PluginBiome::Plains);
    }

    fn generate_noise(&self, chunk: &mut ChunkBuffer) {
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
pub fn init(server: &Server, name: &str) -> bool {
    if name.trim().is_empty() {
        warn!("pumpkin.limboWorld is empty: the other players will not see skin changes immediately");
        return false;
    }
    if let Some(state) = resolve_block_state("minecraft:bedrock", &[]) {
        PLATFORM_STATE.store(u32::from(state), Ordering::Relaxed);
    }
    let generator = GeneratorManager::register(VoidWithPlatform);
    let world = server.create_world(name, Dimension::Overworld);
    world.set_chunk_generator(generator);
    set_limbo_name(Some(name.to_string()));
    info!("Limbo world '{name}' ready");
    true
}
