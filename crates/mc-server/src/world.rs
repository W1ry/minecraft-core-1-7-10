//! Phase A world: a hardcoded superflat overworld (the default
//! `2;7,2x3,2;1` preset: bedrock, two dirt, grass, plains) with world time
//! and a per-chunk compressed-payload cache.
//!
//! Each chunk column caches its zlib-compressed `S21` payload as
//! [`Bytes`]. Compression runs on the `rayon` pool, never on the tick thread;
//! the tick thread collects finished payloads with [`FlatWorld::poll_compressed`]
//! and a chunk whose payload is not ready yet simply stays in a player's send
//! queue (vanilla skips chunks that are not ready the same way). A dirty
//! chunk drops its cached payload and is recompressed on next demand.
//!
//! The full `mc-world` chunk/generator stack replaces this module in Phase B.

use std::sync::mpsc;

use bytes::Bytes;
use mc_protocol::chunk::{
    BIOMES_LEN, BLOCKS_LEN, NIBBLE_LEN, SECTIONS, SectionView, compress, extract_chunk,
};
use mc_protocol::packets::play::clientbound::ChunkData;
use rustc_hash::FxHashMap;
use tracing::error;

/// Chunk column coordinates.
pub type ChunkPos = (i32, i32);

/// Block ids used by the flat preset.
const BEDROCK: u8 = 7;
const DIRT: u8 = 3;
const GRASS: u8 = 2;
/// `BiomeGenBase.plains`.
const PLAINS: u8 = 1;
/// First air layer: players stand at `y = 4`.
pub const SURFACE_Y: i32 = 4;

/// One 16x16x16 section's arrays.
#[derive(Debug, Clone)]
struct Section {
    blocks: Box<[u8; BLOCKS_LEN]>,
    metadata: Box<[u8; NIBBLE_LEN]>,
    block_light: Box<[u8; NIBBLE_LEN]>,
    sky_light: Box<[u8; NIBBLE_LEN]>,
}

impl Section {
    fn flat_bottom() -> Self {
        let mut blocks = Box::new([0u8; BLOCKS_LEN]);
        // ExtendedBlockStorage index: y << 8 | z << 4 | x.
        for (y, id) in [(0, BEDROCK), (1, DIRT), (2, DIRT), (3, GRASS)] {
            blocks[y << 8..(y + 1) << 8].fill(id);
        }
        // Sky light: 0 inside the solid layers, 15 from the surface up.
        // NibbleArray: index i lives in byte i >> 1.
        let mut sky_light = Box::new([0u8; NIBBLE_LEN]);
        sky_light[(SURFACE_Y as usize * 256) >> 1..].fill(0xFF);
        Self {
            blocks,
            metadata: Box::new([0; NIBBLE_LEN]),
            block_light: Box::new([0; NIBBLE_LEN]),
            sky_light,
        }
    }

    fn view(&self) -> SectionView<'_> {
        SectionView {
            blocks: &self.blocks,
            metadata: &self.metadata,
            block_light: &self.block_light,
            sky_light: &self.sky_light,
            add: None,
        }
    }
}

/// A chunk column and its cached network payload.
#[derive(Debug)]
struct Column {
    /// `ExtendedBlockStorage[16]`, `None` for empty (all-air) sections.
    sections: [Option<Box<Section>>; SECTIONS],
    biomes: Box<[u8; BIOMES_LEN]>,
    /// Compressed full-chunk payload, valid while not dirty.
    cached: Option<ChunkPayload>,
    /// A compression job for the current generation is in flight.
    compressing: bool,
    /// Bumped on every change; results for older generations are discarded.
    generation: u64,
}

/// A ready `S21` payload (primary mask + compressed bytes).
#[derive(Debug, Clone)]
pub struct ChunkPayload {
    primary_bit_mask: u16,
    add_bit_mask: u16,
    compressed: Bytes,
}

impl ChunkPayload {
    /// `S21PacketChunkData(chunk, true, 65535)` for `pos`; the bytes are
    /// shared, not copied.
    #[must_use]
    pub fn packet(&self, pos: ChunkPos) -> ChunkData {
        ChunkData {
            x: pos.0,
            z: pos.1,
            ground_up_continuous: true,
            primary_bit_mask: self.primary_bit_mask,
            add_bit_mask: self.add_bit_mask,
            compressed: self.compressed.clone(),
        }
    }
}

struct Compressed {
    pos: ChunkPos,
    generation: u64,
    payload: Result<ChunkPayload, mc_protocol::ProtocolError>,
}

/// The overworld.
pub struct FlatWorld {
    columns: FxHashMap<ChunkPos, Column>,
    done_tx: mpsc::Sender<Compressed>,
    done_rx: mpsc::Receiver<Compressed>,
    /// `getTotalWorldTime()`.
    pub total_time: i64,
    /// `getWorldTime()` (time of day).
    pub world_time: i64,
    /// `doDaylightCycle` game rule.
    pub do_daylight_cycle: bool,
    /// World spawn point (`SpawnX/Y/Z`).
    pub spawn: (i32, i32, i32),
}

impl std::fmt::Debug for FlatWorld {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FlatWorld")
            .field("columns", &self.columns.len())
            .field("total_time", &self.total_time)
            .field("world_time", &self.world_time)
            .finish_non_exhaustive()
    }
}

impl Default for FlatWorld {
    fn default() -> Self {
        Self::new()
    }
}

impl FlatWorld {
    /// An empty world with spawn at the origin surface.
    #[must_use]
    pub fn new() -> Self {
        let (done_tx, done_rx) = mpsc::channel();
        Self {
            columns: FxHashMap::default(),
            done_tx,
            done_rx,
            total_time: 0,
            world_time: 0,
            do_daylight_cycle: true,
            spawn: (0, SURFACE_Y, 0),
        }
    }

    /// `WorldServer.tick` time advance.
    pub fn tick_time(&mut self) {
        self.total_time += 1;
        if self.do_daylight_cycle {
            self.world_time += 1;
        }
    }

    /// `getTopSolidOrLiquidBlock(x, z)`: the flat surface everywhere.
    #[must_use]
    pub fn top_solid_block(&self, _x: i32, _z: i32) -> i32 {
        SURFACE_Y
    }

    /// Loads (generates) `pos` and schedules compression if needed. Returns
    /// the payload when it is ready.
    pub fn payload(&mut self, pos: ChunkPos) -> Option<&ChunkPayload> {
        let column = self.columns.entry(pos).or_insert_with(|| {
            let mut sections: [Option<Box<Section>>; SECTIONS] = Default::default();
            sections[0] = Some(Box::new(Section::flat_bottom()));
            Column {
                sections,
                biomes: Box::new([PLAINS; BIOMES_LEN]),
                cached: None,
                compressing: false,
                generation: 0,
            }
        });
        if column.cached.is_none() && !column.compressing {
            column.compressing = true;
            let views: [Option<SectionView<'_>>; SECTIONS] =
                std::array::from_fn(|i| column.sections[i].as_deref().map(Section::view));
            // Snapshot the uncompressed payload on the tick thread (a memcpy),
            // compress it on the rayon pool.
            let extracted = extract_chunk(&views, true, Some(&column.biomes));
            let tx = self.done_tx.clone();
            let generation = column.generation;
            rayon::spawn(move || {
                let payload = compress(&extracted.data).map(|compressed| ChunkPayload {
                    primary_bit_mask: extracted.primary_bit_mask,
                    add_bit_mask: extracted.add_bit_mask,
                    compressed,
                });
                let _ = tx.send(Compressed {
                    pos,
                    generation,
                    payload,
                });
            });
        }
        column.cached.as_ref()
    }

    /// Collects payloads finished by the compression workers.
    pub fn poll_compressed(&mut self) {
        while let Ok(done) = self.done_rx.try_recv() {
            let Some(column) = self.columns.get_mut(&done.pos) else {
                continue;
            };
            if done.generation != column.generation {
                // The chunk changed while this payload was being compressed.
                continue;
            }
            column.compressing = false;
            match done.payload {
                Ok(p) => column.cached = Some(p),
                Err(e) => error!("failed to compress chunk {:?}: {e}", done.pos),
            }
        }
    }

    /// Invalidates the cached payload after a block/light/biome change.
    pub fn mark_dirty(&mut self, pos: ChunkPos) {
        if let Some(column) = self.columns.get_mut(&pos) {
            column.cached = None;
            column.compressing = false;
            column.generation += 1;
        }
    }

    /// Unloads at most `limit` columns matching `unload` (no saving in
    /// Phase A; the flat generator recreates them identically).
    pub fn unload_where(&mut self, limit: usize, mut unload: impl FnMut(ChunkPos) -> bool) {
        let victims: Vec<ChunkPos> = self
            .columns
            .keys()
            .copied()
            .filter(|&p| unload(p))
            .take(limit)
            .collect();
        for pos in victims {
            self.columns.remove(&pos);
        }
    }

    /// Number of generated columns.
    #[must_use]
    pub fn loaded_columns(&self) -> usize {
        self.columns.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn wait_ready(world: &mut FlatWorld, pos: ChunkPos) -> ChunkPayload {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(p) = world.payload(pos) {
                return p.clone();
            }
            assert!(Instant::now() < deadline, "compression never finished");
            std::thread::sleep(Duration::from_millis(5));
            world.poll_compressed();
        }
    }

    #[test]
    fn flat_layers_and_light() {
        let mut world = FlatWorld::new();
        let p = wait_ready(&mut world, (3, -2));
        let packet = p.packet((3, -2));
        assert_eq!((packet.x, packet.z, packet.primary_bit_mask), (3, -2, 1));
        let data = packet.inflate().unwrap();
        // blocks
        assert_eq!(data[0], BEDROCK);
        assert_eq!(data[256 + 17], DIRT);
        assert_eq!(data[3 * 256 + 255], GRASS);
        assert_eq!(data[4 * 256], 0);
        // metadata, block light, then sky light (all present for one section)
        let sky = &data[BLOCKS_LEN + 2 * NIBBLE_LEN..BLOCKS_LEN + 3 * NIBBLE_LEN];
        assert_eq!(sky[0], 0, "no sky light inside the ground");
        assert_eq!(sky[(4 * 256) >> 1], 0xFF);
        // biomes follow the section arrays
        assert_eq!(data[BLOCKS_LEN + 3 * NIBBLE_LEN], PLAINS);
    }

    #[test]
    fn cache_is_shared_and_dirty_invalidates() {
        let mut world = FlatWorld::new();
        let a = wait_ready(&mut world, (0, 0));
        let b = world.payload((0, 0)).unwrap().clone();
        assert_eq!(
            a.compressed.as_ptr(),
            b.compressed.as_ptr(),
            "cached bytes are reused"
        );
        world.mark_dirty((0, 0));
        assert!(
            world.payload((0, 0)).is_none(),
            "dirty chunk is recompressed"
        );
        let c = wait_ready(&mut world, (0, 0));
        assert_eq!(c.compressed, a.compressed);
    }

    #[test]
    fn unload_is_bounded_and_selective() {
        let mut world = FlatWorld::new();
        for x in 0..10 {
            let _ = world.payload((x, 0));
        }
        world.unload_where(3, |(x, _)| x >= 5);
        assert_eq!(world.loaded_columns(), 7);
        world.unload_where(100, |(x, _)| x >= 5);
        assert_eq!(world.loaded_columns(), 5);
        assert!(world.columns.keys().all(|&(x, _)| x < 5));
        // A late compression result for an unloaded column is ignored.
        std::thread::sleep(Duration::from_millis(50));
        world.poll_compressed();
        assert_eq!(world.loaded_columns(), 5);
    }

    #[test]
    fn time_advances() {
        let mut world = FlatWorld::new();
        world.tick_time();
        world.do_daylight_cycle = false;
        world.tick_time();
        assert_eq!((world.total_time, world.world_time), (2, 1));
    }
}
