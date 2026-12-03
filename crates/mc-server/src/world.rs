//! The overworld on the server side (`WorldServer` + `ChunkProviderServer`
//! subset): loaded chunks, world time, and a compressed-payload cache per
//! chunk for `S21`.
//!
//! Chunks come from the [`ChunkIo`] worker (read from `.mca` or generated)
//! and are saved back through it: on unload, on auto-save and at shutdown.
//! Each loaded chunk caches its zlib-compressed `S21` payload as [`Bytes`],
//! compressed on the `rayon` pool; a chunk that is still loading or
//! compressing simply stays in a player's send queue (vanilla skips chunks
//! that are not ready the same way). A chunk whose blocks or light changed
//! since its payload was snapshotted drops the payload and is recompressed
//! on next demand.
//!
//! Each tick the chunks around players are ticked for lighting
//! (`setActivePlayerChunksAndCheckLight` + `Chunk.func_150804_b`).
//!
//! Block edits go through [`World::view`]; changed positions are collected
//! per chunk (`PlayerInstance.flagChunkForUpdate`) and turned into
//! `S23`/`S22`/`S21` packets once per tick by [`World::take_block_updates`].

use std::sync::{Arc, mpsc};

use bytes::Bytes;
use mc_core::JavaRandom;
use mc_protocol::chunk::{BIOMES_LEN, SECTIONS, SectionView, compress, extract_chunk};
use mc_protocol::packets::play::PlayClientbound;
use mc_protocol::packets::play::clientbound::{
    BlockChange, ChunkData, MultiBlockChange, UpdateSign, UpdateTileEntity,
};
use mc_world::edit::{TickRun, WorldSound};
use mc_world::entity::falling::{self as entity_falling, EntityFallingBlock};
use mc_world::entity::item::{self as entity_item, EntityItem};
use mc_world::entity::list::EntityList;
use mc_world::entity::xp::EntityXpOrb;
use mc_world::entity::{Entity, WorldEntity};
use mc_world::random_tick::RandomTicks;
use mc_world::tick::TickList;
use mc_world::{BlockRegistry, Chunk, ChunkMap, LightQueue, Lighting};
use mc_world::{ItemRegistry, ItemStack};
use rustc_hash::{FxHashMap, FxHashSet};
use tracing::error;

use crate::chunk_io::{ChunkIo, chunk_to_blob};

/// Chunk column coordinates.
pub type ChunkPos = (i32, i32);

/// A loaded chunk and its cached network payload.
#[derive(Debug)]
pub struct Column {
    chunk: Chunk,
    /// Compressed full-chunk payload, valid while not dirty.
    cached: Option<ChunkPayload>,
    /// A compression job for the current generation is in flight.
    compressing: bool,
    /// Bumped on every change; results for older generations are discarded.
    generation: u64,
    /// `chunk.revision()` the current payload generation was taken from.
    revision: u64,
}

/// The loaded columns; as a [`ChunkMap`] they are the world the lighting
/// engine and block edits work on.
#[derive(Debug, Default)]
pub struct Columns(FxHashMap<ChunkPos, Column>);

impl std::ops::Deref for Columns {
    type Target = FxHashMap<ChunkPos, Column>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for Columns {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl ChunkMap for Columns {
    fn chunk(&self, x: i32, z: i32) -> Option<&Chunk> {
        self.0.get(&(x, z)).map(|c| &c.chunk)
    }

    fn chunk_mut(&mut self, x: i32, z: i32) -> Option<&mut Chunk> {
        self.0.get_mut(&(x, z)).map(|c| &mut c.chunk)
    }
}

/// `PlayerInstance` update state: up to 64 changed positions
/// (`x << 12 | z << 8 | y`) and the sections they touch.
#[derive(Debug, Default)]
struct PendingUpdate {
    tiles: Vec<u16>,
    sections: u16,
}

/// The packet `PlayerInstance.sendChunkUpdate` sends for one chunk.
#[derive(Debug, Clone)]
pub enum BlockUpdate {
    /// One block: `S23`.
    Single(BlockChange),
    /// 2..=63 blocks: `S22`.
    Multi(MultiBlockChange),
    /// 64 or more: the touched sections as a non-continuous `S21`.
    Sections(ChunkData),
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
pub struct World {
    blocks: Arc<BlockRegistry>,
    items: Arc<ItemRegistry>,
    /// The loaded entities (item entities; players live in the server).
    pub entities: EntityList,
    /// `updateLCG`, `ambientTickCountdown` and the active chunk set.
    random_ticks: RandomTicks,
    /// `Entity.nextEntityID`, shared by players and other entities.
    next_entity_id: i32,
    /// `Math.random()`'s generator.
    math_random: JavaRandom,
    io: ChunkIo,
    columns: Columns,
    /// Chunks with block changes this tick, in flagging order
    /// (`chunkWatcherWithPlayers`).
    pending_updates: Vec<(ChunkPos, PendingUpdate)>,
    /// Scheduled block updates (`NextTickListEntry`).
    ticks: TickList,
    /// Sounds edits played, for the server to send.
    sounds: Vec<WorldSound>,
    loading: FxHashSet<ChunkPos>,
    done_tx: mpsc::Sender<Compressed>,
    done_rx: mpsc::Receiver<Compressed>,
    /// Source of payload generations, unique across reloads of a position.
    next_generation: u64,
    has_sky: bool,
    /// `lightUpdateBlockList`.
    light_queue: LightQueue,
    /// `World.rand` (unseeded in vanilla).
    rand: JavaRandom,
    /// `getTotalWorldTime()`.
    pub total_time: i64,
    /// `getWorldTime()` (time of day).
    pub world_time: i64,
    /// `doDaylightCycle` game rule.
    pub do_daylight_cycle: bool,
    /// The `doTileDrops` game rule.
    pub tile_drops: bool,
    /// The `keepInventory` game rule.
    pub keep_inventory: bool,
    /// The `naturalRegeneration` game rule.
    pub natural_regeneration: bool,
    /// The `doMobLoot` game rule.
    pub do_mob_loot: bool,
    /// `EnchantmentHelper.enchantmentRand`.
    pub enchantment_rand: JavaRandom,
    /// `skylightSubtracted`: the time of day's dimming of sky light.
    skylight_subtracted: i32,
    /// The `doFireTick` game rule.
    pub fire_tick: bool,
    /// `difficultySetting` (0 peaceful .. 3 hard).
    pub difficulty: i32,
    /// `Item.itemRand` (unseeded, shared by every item).
    item_rand: JavaRandom,
    /// `WorldServer.field_147490_S`: queued block events.
    block_events: mc_world::tile::BlockEventQueue,
    /// Block events run this tick, for the server to send (`S24`).
    pub sent_block_events: Vec<mc_world::tile::BlockEvent>,
    /// `loadedTileEntityList` (piston tile entities).
    tile_list: mc_world::tile::TileList,
    /// The players' boxes (`getEntitiesWithinAABB` sees players too).
    pub player_boxes: Vec<mc_world::entity::EntityBox>,
    /// Players' open chest containers, updated before each tick.
    pub open_chests: Vec<mc_world::tile::OpenChestViewer>,
    /// Furnace smelting recipes and fuel burn times.
    pub furnace_recipes: mc_world::crafting::FurnaceRecipes,
    /// Vanilla + mod enchantments.
    pub enchantments: mc_world::enchant::EnchantmentRegistry,
    /// `playerEntities`: each player's entity id and feet (orbs fly to
    /// them).
    pub player_positions: Vec<(i32, [f64; 3])>,
    /// `BlockRedstoneTorch.field_150112_b` for this world.
    torch_toggles: Vec<(i32, i32, i32, i64)>,
    /// `playAuxSFXAtEntity` calls of edits, for the server to send.
    effects: Vec<mc_world::edit::AuxEffect>,
    /// Workbench GUI requested by `BlockWorkbench.onBlockActivated`.
    open_workbench: Option<(i32, i32, i32)>,
    /// Chest GUI requested by `BlockChest.onBlockActivated`: `(upper, lower)`.
    open_chest: Option<mc_world::tile::ChestCoords>,
    /// Furnace GUI requested by `BlockFurnace.onBlockActivated`.
    open_furnace: Option<(i32, i32, i32)>,
    /// Brewing stand GUI requested by `BlockBrewingStand.onBlockActivated`.
    open_brewing_stand: Option<(i32, i32, i32)>,
    /// Enchantment table GUI requested by `BlockEnchantmentTable.onBlockActivated`.
    open_enchantment_table: Option<(i32, i32, i32, Option<String>)>,
    /// Ender chest GUI requested by `BlockEnderChest.onBlockActivated`:
    /// the tile entity's position and identity.
    open_ender_chest: Option<((i32, i32, i32), u64)>,
    /// Dispenser / dropper GUI requested by `BlockDispenser.onBlockActivated`.
    open_dispenser: Option<(i32, i32, i32)>,
    /// World spawn point (`SpawnX/Y/Z`).
    pub spawn: (i32, i32, i32),
}

impl std::fmt::Debug for World {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("World")
            .field("columns", &self.columns.len())
            .field("loading", &self.loading.len())
            .field("total_time", &self.total_time)
            .field("world_time", &self.world_time)
            .finish_non_exhaustive()
    }
}

/// Section arrays as the `S21` extractor wants them.
fn section_view(s: &mc_core::chunk::ChunkSection, has_sky: bool) -> SectionView<'_> {
    static EMPTY: [u8; 2048] = [0; 2048];
    // Sections hold 2048-byte nibble arrays (validated when loaded).
    fn as_nibbles(a: &[u8]) -> &[u8; 2048] {
        a.try_into().unwrap_or(&EMPTY)
    }
    SectionView {
        blocks: s.blocks_lsb(),
        metadata: as_nibbles(s.metadata_array().as_bytes()),
        block_light: as_nibbles(s.block_light_array().as_bytes()),
        sky_light: if has_sky {
            s.sky_light_array()
                .map_or(&EMPTY, |a| as_nibbles(a.as_bytes()))
        } else {
            &EMPTY
        },
        add: s.blocks_msb().map(|a| as_nibbles(a.as_bytes())),
    }
}

/// What one world view recorded for the server to act on.
struct Recorded {
    marks: Vec<(i32, i32, i32)>,
    schedules: Vec<mc_world::edit::Scheduled>,
    sounds: Vec<WorldSound>,
    drops: Vec<mc_world::edit::BlockDrop>,
    xp_orbs: Vec<mc_world::edit::XpDrop>,
    effects: Vec<mc_world::edit::AuxEffect>,
    falling: Vec<mc_world::edit::FallingSpawn>,
    block_events: Vec<mc_world::tile::BlockEvent>,
    tiles_added: mc_world::tile::TileList,
    open_workbench: Option<(i32, i32, i32)>,
    open_chest: Option<mc_world::tile::ChestCoords>,
    open_furnace: Option<(i32, i32, i32)>,
    open_brewing_stand: Option<(i32, i32, i32)>,
    open_enchantment_table: Option<(i32, i32, i32, Option<String>)>,
    open_ender_chest: Option<((i32, i32, i32), u64)>,
    open_dispenser: Option<(i32, i32, i32)>,
}

impl Recorded {
    fn take(view: &mut Lighting<'_, Columns>) -> Self {
        Self {
            marks: std::mem::take(&mut view.marks),
            schedules: std::mem::take(&mut view.schedules),
            sounds: std::mem::take(&mut view.sounds),
            drops: std::mem::take(&mut view.drops),
            xp_orbs: std::mem::take(&mut view.xp_orbs),
            effects: std::mem::take(&mut view.effects),
            falling: std::mem::take(&mut view.falling),
            block_events: std::mem::take(&mut view.block_events),
            tiles_added: std::mem::take(&mut view.tiles_added),
            open_workbench: view.open_workbench.take(),
            open_chest: view.open_chest.take(),
            open_furnace: view.open_furnace.take(),
            open_brewing_stand: view.open_brewing_stand.take(),
            open_enchantment_table: view.open_enchantment_table.take(),
            open_ender_chest: view.open_ender_chest.take(),
            open_dispenser: view.open_dispenser.take(),
        }
    }
}

impl World {
    /// An overworld served by `io`.
    #[must_use]
    pub fn new(blocks: Arc<BlockRegistry>, items: Arc<ItemRegistry>, io: ChunkIo) -> Self {
        let (done_tx, done_rx) = mpsc::channel();
        let mut rand = JavaRandom::new_unseeded();
        // World(): updateLCG = new Random().nextInt(), then
        // ambientTickCountdown = rand.nextInt(12000).
        let random_ticks = RandomTicks::new(JavaRandom::new_unseeded().next_int(), &mut rand);
        Self {
            random_ticks,
            blocks,
            items,
            entities: EntityList::new(),
            next_entity_id: 0,
            math_random: JavaRandom::new_unseeded(),
            io,
            columns: Columns::default(),
            pending_updates: Vec::new(),
            ticks: TickList::new(),
            sounds: Vec::new(),
            loading: FxHashSet::default(),
            done_tx,
            done_rx,
            next_generation: 0,
            has_sky: true,
            light_queue: LightQueue::default(),
            rand,
            total_time: 0,
            world_time: 0,
            do_daylight_cycle: true,
            tile_drops: true,
            keep_inventory: false,
            natural_regeneration: true,
            do_mob_loot: true,
            enchantment_rand: JavaRandom::new_unseeded(),
            skylight_subtracted: mc_world::light::skylight_subtracted(0),
            fire_tick: true,
            difficulty: 1,
            item_rand: JavaRandom::new_unseeded(),
            torch_toggles: Vec::new(),
            player_boxes: Vec::new(),
            open_chests: Vec::new(),
            furnace_recipes: mc_world::crafting::FurnaceRecipes::vanilla(),
            enchantments: mc_world::enchant::EnchantmentRegistry::vanilla(),
            player_positions: Vec::new(),
            block_events: mc_world::tile::BlockEventQueue::default(),
            sent_block_events: Vec::new(),
            tile_list: Vec::new(),
            effects: Vec::new(),
            open_workbench: None,
            open_chest: None,
            open_furnace: None,
            open_brewing_stand: None,
            open_enchantment_table: None,
            open_ender_chest: None,
            open_dispenser: None,
            spawn: (0, 4, 0),
        }
    }

    /// Block properties.
    #[must_use]
    pub fn blocks(&self) -> &BlockRegistry {
        &self.blocks
    }

    pub fn items(&self) -> &ItemRegistry {
        &self.items
    }

    /// Consumes a workbench open request recorded by `BlockWorkbench.onBlockActivated`.
    pub fn take_open_workbench(&mut self) -> Option<(i32, i32, i32)> {
        self.open_workbench.take()
    }

    /// Consumes a chest open request recorded by `BlockChest.onBlockActivated`.
    pub fn take_open_chest(&mut self) -> Option<mc_world::tile::ChestCoords> {
        self.open_chest.take()
    }

    /// Consumes a furnace open request recorded by `BlockFurnace.onBlockActivated`.
    pub fn take_open_furnace(&mut self) -> Option<(i32, i32, i32)> {
        self.open_furnace.take()
    }

    /// Consumes a brewing stand open request recorded by `BlockBrewingStand.onBlockActivated`.
    pub fn take_open_brewing_stand(&mut self) -> Option<(i32, i32, i32)> {
        self.open_brewing_stand.take()
    }

    /// Consumes an enchantment table open request recorded by
    /// `BlockEnchantmentTable.onBlockActivated`.
    pub fn take_open_enchantment_table(&mut self) -> Option<(i32, i32, i32, Option<String>)> {
        self.open_enchantment_table.take()
    }

    /// Read-only `ChunkMap` view of loaded columns.
    #[must_use]
    pub fn chunk_map(&self) -> &Columns {
        &self.columns
    }

    /// Consumes an ender chest open request recorded by
    /// `BlockEnderChest.onBlockActivated`.
    pub fn take_open_ender_chest(&mut self) -> Option<((i32, i32, i32), u64)> {
        self.open_ender_chest.take()
    }

    /// The identity of the ender chest tile entity at `(x, y, z)`, if any.
    #[must_use]
    pub fn ender_chest_serial(&self, (x, y, z): (i32, i32, i32)) -> Option<u64> {
        if !(0..256).contains(&y) {
            return None;
        }
        let key = mc_world::tile::local_key(x, y, z);
        self.columns
            .get(&(x >> 4, z >> 4))?
            .chunk
            .ender_chests
            .get(&key)
            .map(|t| t.serial)
    }

    /// `TileEntityEnderChest.func_145969_a` (`InventoryEnderChest.openChest`).
    pub fn open_ender_chest_tile(&mut self, pos: (i32, i32, i32), serial: u64) {
        self.edit(|view| view.open_ender_chest_tile(pos, serial));
    }

    /// `TileEntityEnderChest.func_145970_b` (`InventoryEnderChest.closeChest`).
    pub fn close_ender_chest_tile(&mut self, pos: (i32, i32, i32), serial: u64) {
        self.edit(|view| view.close_ender_chest_tile(pos, serial));
    }

    /// Consumes a dispenser / dropper open request recorded by
    /// `BlockDispenser.onBlockActivated`.
    pub fn take_open_dispenser(&mut self) -> Option<(i32, i32, i32)> {
        self.open_dispenser.take()
    }

    /// The dispenser or dropper tile entity at `(x, y, z)`.
    #[must_use]
    pub fn dispenser_tile(
        &self,
        (x, y, z): (i32, i32, i32),
    ) -> Option<&mc_world::tile::DispenserTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        let key = mc_world::tile::local_key(x, y, z);
        self.columns
            .get(&(x >> 4, z >> 4))?
            .chunk
            .dispensers
            .get(&key)
    }

    /// Mutable access to the dispenser or dropper tile entity at `(x, y,
    /// z)`; its chunk is marked modified.
    pub fn dispenser_tile_mut(
        &mut self,
        (x, y, z): (i32, i32, i32),
    ) -> Option<&mut mc_world::tile::DispenserTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        let key = mc_world::tile::local_key(x, y, z);
        let col = self.columns.get_mut(&(x >> 4, z >> 4))?;
        col.chunk.modified = true;
        col.chunk.dispensers.get_mut(&key)
    }

    /// Whether a furnace tile entity exists at `(x, y, z)`.
    #[must_use]
    pub fn furnace_exists(&self, (x, y, z): (i32, i32, i32)) -> bool {
        if !(0..256).contains(&y) {
            return false;
        }
        let key = mc_world::tile::local_key(x, y, z);
        self.columns
            .get(&(x >> 4, z >> 4))
            .is_some_and(|c| c.chunk.furnaces.contains_key(&key))
    }

    /// Read-only access to the furnace tile entity at `(x, y, z)`.
    #[must_use]
    pub fn furnace_tile(&self, (x, y, z): (i32, i32, i32)) -> Option<&mc_world::tile::FurnaceTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        let key = mc_world::tile::local_key(x, y, z);
        self.columns
            .get(&(x >> 4, z >> 4))?
            .chunk
            .furnaces
            .get(&key)
    }

    /// Mutable access to the furnace tile entity at `(x, y, z)`.
    pub fn furnace_tile_mut(
        &mut self,
        (x, y, z): (i32, i32, i32),
    ) -> Option<&mut mc_world::tile::FurnaceTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        let key = mc_world::tile::local_key(x, y, z);
        let col = self.columns.get_mut(&(x >> 4, z >> 4))?;
        col.chunk.modified = true;
        col.chunk.furnaces.get_mut(&key)
    }

    /// Whether a brewing stand tile entity exists at `(x, y, z)`.
    #[must_use]
    pub fn brewing_stand_exists(&self, (x, y, z): (i32, i32, i32)) -> bool {
        if !(0..256).contains(&y) {
            return false;
        }
        let key = mc_world::tile::local_key(x, y, z);
        self.columns
            .get(&(x >> 4, z >> 4))
            .is_some_and(|c| c.chunk.brewing_stands.contains_key(&key))
    }

    /// Read access to the brewing stand tile entity at `(x, y, z)`.
    #[must_use]
    pub fn brewing_stand_tile(
        &self,
        (x, y, z): (i32, i32, i32),
    ) -> Option<&mc_world::tile::BrewingStandTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        let key = mc_world::tile::local_key(x, y, z);
        self.columns
            .get(&(x >> 4, z >> 4))?
            .chunk
            .brewing_stands
            .get(&key)
    }

    /// Mutable access to the brewing stand tile entity at `(x, y, z)`.
    pub fn brewing_stand_tile_mut(
        &mut self,
        (x, y, z): (i32, i32, i32),
    ) -> Option<&mut mc_world::tile::BrewingStandTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        let key = mc_world::tile::local_key(x, y, z);
        let col = self.columns.get_mut(&(x >> 4, z >> 4))?;
        col.chunk.modified = true;
        col.chunk.brewing_stands.get_mut(&key)
    }

    /// Whether a chest tile entity exists at `(x, y, z)`.
    #[must_use]
    pub fn chest_exists(&self, (x, y, z): (i32, i32, i32)) -> bool {
        if !(0..256).contains(&y) {
            return false;
        }
        let key = mc_world::tile::local_key(x, y, z);
        self.columns
            .get(&(x >> 4, z >> 4))
            .is_some_and(|c| c.chunk.chests.contains_key(&key))
    }

    /// Read-only view of a single or double chest's slots.
    #[must_use]
    pub fn chest_inv(
        &self,
        upper: (i32, i32, i32),
        lower: Option<(i32, i32, i32)>,
    ) -> Option<mc_world::inventory::ChestInv<'_>> {
        let get = |(x, y, z): (i32, i32, i32)| {
            if !(0..256).contains(&y) {
                return None;
            }
            let key = mc_world::tile::local_key(x, y, z);
            self.columns
                .get(&(x >> 4, z >> 4))?
                .chunk
                .chests
                .get(&key)
                .map(|t| &t.contents)
        };
        let u = get(upper)?;
        match lower {
            Some(l) => Some(mc_world::inventory::ChestInv::Double(u, get(l)?)),
            None => Some(mc_world::inventory::ChestInv::Single(u)),
        }
    }

    /// Mutable view of a single or double chest's slots.
    pub fn chest_inv_mut(
        &mut self,
        upper: (i32, i32, i32),
        lower: Option<(i32, i32, i32)>,
    ) -> Option<mc_world::inventory::ChestInvMut<'_>> {
        let Some(lower_pos) = lower else {
            if !(0..256).contains(&upper.1) {
                return None;
            }
            let key = mc_world::tile::local_key(upper.0, upper.1, upper.2);
            let tile = self
                .columns
                .get_mut(&(upper.0 >> 4, upper.2 >> 4))?
                .chunk
                .chests
                .get_mut(&key)?;
            return Some(mc_world::inventory::ChestInvMut::Single(&mut tile.contents));
        };
        if !(0..256).contains(&upper.1) || !(0..256).contains(&lower_pos.1) {
            return None;
        }
        let cp1 = (upper.0 >> 4, upper.2 >> 4);
        let cp2 = (lower_pos.0 >> 4, lower_pos.2 >> 4);
        let k1 = mc_world::tile::local_key(upper.0, upper.1, upper.2);
        let k2 = mc_world::tile::local_key(lower_pos.0, lower_pos.1, lower_pos.2);
        if cp1 == cp2 {
            let col = self.columns.get_mut(&cp1)?;
            let mut first = None;
            let mut second = None;
            for (&k, t) in &mut col.chunk.chests {
                if k == k1 {
                    first = Some(&mut t.contents);
                } else if k == k2 {
                    second = Some(&mut t.contents);
                }
            }
            Some(mc_world::inventory::ChestInvMut::Double(first?, second?))
        } else {
            let mut first = None;
            let mut second = None;
            for (&cp, col) in &mut self.columns.0 {
                if cp == cp1 {
                    first = col.chunk.chests.get_mut(&k1).map(|t| &mut t.contents);
                } else if cp == cp2 {
                    second = col.chunk.chests.get_mut(&k2).map(|t| &mut t.contents);
                }
            }
            Some(mc_world::inventory::ChestInvMut::Double(first?, second?))
        }
    }

    /// Marks the chunk(s) containing a chest modified (after `slotClick`).
    pub fn mark_chest_modified(&mut self, upper: (i32, i32, i32), lower: Option<(i32, i32, i32)>) {
        if let Some(col) = self.columns.get_mut(&(upper.0 >> 4, upper.2 >> 4)) {
            col.chunk.modified = true;
        }
        if let Some(l) = lower
            && let Some(col) = self.columns.get_mut(&(l.0 >> 4, l.2 >> 4))
        {
            col.chunk.modified = true;
        }
    }

    /// `World.func_147453_f`: notifies adjacent comparators after a container
    /// inventory change.
    pub fn notify_comparators(&mut self, (x, y, z): (i32, i32, i32)) {
        self.edit(|w| {
            let block = w.block_id(x, y, z);
            mc_world::block::behavior::notify_comparators(w, x, y, z, block);
        });
    }

    /// `TileEntityChest.openChest()` on `upper` and optional `lower`,
    /// returning `(inventory_name, is_custom_name, slot_count)`.
    pub fn open_chest_tiles(
        &mut self,
        upper: (i32, i32, i32),
        lower: Option<(i32, i32, i32)>,
    ) -> Option<(String, bool, u8)> {
        let (title, custom, slot_count) = {
            let get = |(x, y, z): (i32, i32, i32)| {
                let key = mc_world::tile::local_key(x, y, z);
                self.columns.get(&(x >> 4, z >> 4))?.chunk.chests.get(&key)
            };
            let u = get(upper)?;
            match lower {
                Some(lp) => {
                    let l = get(lp)?;
                    if u.is_custom_name() {
                        (u.inventory_name().to_owned(), true, 54)
                    } else if l.is_custom_name() {
                        (l.inventory_name().to_owned(), true, 54)
                    } else {
                        ("container.chestDouble".to_owned(), false, 54)
                    }
                }
                None => (u.inventory_name().to_owned(), u.is_custom_name(), 27),
            }
        };
        self.edit(|view| {
            view.open_chest_tile(upper.0, upper.1, upper.2);
            if let Some(l) = lower {
                view.open_chest_tile(l.0, l.1, l.2);
            }
        });
        Some((title, custom, slot_count))
    }

    /// `TileEntityChest.closeChest()` on `upper` and optional `lower`.
    pub fn close_chest_tiles(&mut self, upper: (i32, i32, i32), lower: Option<(i32, i32, i32)>) {
        self.edit(|view| {
            view.close_chest_tile(upper.0, upper.1, upper.2);
            if let Some(l) = lower {
                view.close_chest_tile(l.0, l.1, l.2);
            }
        });
    }

    /// `Entity.nextEntityID++`.
    pub fn next_entity_id(&mut self) -> i32 {
        let id = self.next_entity_id;
        self.next_entity_id += 1;
        id
    }

    /// A new entity's `Entity` part: the next id, its own `new Random()`
    /// and `UUID.randomUUID()`.
    fn new_entity_base(&mut self) -> Entity {
        let id = self.next_entity_id();
        let mut rand = JavaRandom::new_unseeded();
        // randomUUID: version 4, IETF variant.
        let most = (rand.next_long() & !0xf000) | 0x4000;
        let least = (rand.next_long() & 0x3fff_ffff_ffff_ffff) | i64::MIN;
        Entity::new(id, JavaRandom::new_unseeded(), (most, least), 0)
    }

    /// `new EntityItem(world, x, y, z, stack)`.
    pub fn new_item(&mut self, x: f64, y: f64, z: f64, stack: ItemStack) -> EntityItem {
        let base = self.new_entity_base();
        EntityItem::new(base, x, y, z, stack, &mut self.math_random, &self.items)
    }

    /// `spawnEntityInWorld(item)`: false when its chunk is not loaded.
    pub fn spawn_item(&mut self, item: EntityItem) -> bool {
        let view = Lighting::new(
            &mut self.columns,
            &self.blocks,
            self.has_sky,
            &mut self.light_queue,
        );
        self.entities.spawn(&view, WorldEntity::Item(item))
    }

    /// `World.updateEntities` for the item entities, with what their
    /// moves did to blocks and the sounds they played.
    pub fn update_entities(&mut self) {
        let tile_drops = self.tile_drops;
        let skylight = self.skylight_subtracted;
        let world_time = self.world_time;
        let (fire_tick, difficulty) = (self.fire_tick, self.difficulty);
        let total_time = self.total_time;
        let boxes = self.entity_boxes();
        let recorded = {
            let mut view = Lighting::new(
                &mut self.columns,
                &self.blocks,
                self.has_sky,
                &mut self.light_queue,
            )
            .with_rand(&mut self.rand)
            .with_item_rand(&mut self.item_rand)
            .with_torch_toggles(&mut self.torch_toggles);
            view.tile_drops = tile_drops;
            view.skylight_subtracted = skylight;
            view.world_time = world_time;
            view.items = Some(&self.items);
            view.furnace_recipes = Some(&self.furnace_recipes);
            view.fire_tick = fire_tick;
            view.difficulty = difficulty;
            view.total_time = total_time;
            view.entity_boxes = boxes;
            view.players.clone_from(&self.player_positions);
            self.entities.update(&mut view, &self.items);
            // Then the tile entities.
            view.tick_tiles(
                &mut self.entities,
                &self.items,
                &self.furnace_recipes,
                &mut self.tile_list,
                &self.open_chests,
            );
            Recorded::take(&mut view)
        };
        self.finish_edit(recorded);
    }

    /// Every entity's box for block queries: the players, then the other
    /// entities in tick order.
    fn entity_boxes(&self) -> Vec<mc_world::entity::EntityBox> {
        let mut boxes = self.player_boxes.clone();
        boxes.extend(self.entities.boxes());
        boxes
    }

    /// `dropXpOnBlockBreak`-style orbs at a position (an entity's death).
    pub fn spawn_xp(&mut self, pos: (f64, f64, f64), amount: i32) {
        let mut amount = amount;
        while amount > 0 {
            let value = mc_world::entity::xp::xp_split(amount);
            amount -= value;
            let base = self.new_entity_base();
            let orb = EntityXpOrb::new(base, pos.0, pos.1, pos.2, value, &mut self.math_random);
            let view = Lighting::new(
                &mut self.columns,
                &self.blocks,
                self.has_sky,
                &mut self.light_queue,
            );
            self.entities.spawn(&view, WorldEntity::XpOrb(orb));
        }
    }

    /// `World.rand`.
    pub fn rand(&mut self) -> &mut JavaRandom {
        &mut self.rand
    }

    /// `World.rand` and `EnchantmentHelper.enchantmentRand` together.
    pub fn rands(&mut self) -> (&mut JavaRandom, &mut JavaRandom) {
        (&mut self.rand, &mut self.enchantment_rand)
    }

    /// `playSoundEffect` / `playSoundAtEntity` from outside a world edit.
    pub fn play_sound(&mut self, sound: WorldSound) {
        self.sounds.push(sound);
    }

    /// `AnvilChunkLoader.loadEntities`: the saved item entities and
    /// falling blocks of a newly loaded chunk join the world. Other entity
    /// kinds (and falling blocks that hurt or carry tile-entity data) are
    /// not ported; they stay in the chunk's raw entity list and are written
    /// back unchanged.
    fn load_entities(&mut self, pos: ChunkPos) {
        let Some(column) = self.columns.get_mut(&pos) else {
            return;
        };
        let saved = std::mem::take(&mut column.chunk.extras.entities);
        let mut others = Vec::new();
        let mut loaded = Vec::new();
        for nbt in saved {
            let id = nbt.get_string("id");
            if id == entity_item::SAVE_ID {
                let base = self.new_entity_base();
                loaded.push(WorldEntity::Item(EntityItem::from_nbt(
                    base,
                    &nbt,
                    &self.items,
                )));
            } else if id == mc_world::entity::xp::SAVE_ID {
                let base = self.new_entity_base();
                loaded.push(WorldEntity::XpOrb(EntityXpOrb::from_nbt(base, &nbt)));
            } else if id == entity_falling::SAVE_ID {
                let base = self.new_entity_base();
                let e = EntityFallingBlock::from_nbt(base, &nbt, &self.blocks);
                if e.is_ported() {
                    loaded.push(WorldEntity::FallingBlock(e));
                } else {
                    others.push(nbt);
                }
            } else {
                others.push(nbt);
            }
        }
        if let Some(column) = self.columns.get_mut(&pos) {
            column.chunk.extras.entities = others;
        }
        self.entities.load_chunk(pos.0, pos.1, loaded);
    }
    /// `WorldServer.tick` time advance.
    pub fn tick_time(&mut self) {
        // calculateSkylightSubtracted(1.0) before the clock moves on.
        self.skylight_subtracted = mc_world::light::skylight_subtracted(self.world_time);
        self.total_time += 1;
        if self.do_daylight_cycle {
            self.world_time += 1;
        }
    }

    /// The loaded chunk at `pos`.
    #[must_use]
    pub fn chunk(&self, pos: ChunkPos) -> Option<&Chunk> {
        self.columns.get(&pos).map(|c| &c.chunk)
    }

    /// `getTopSolidOrLiquidBlock(x, z)`: one above the highest block whose
    /// material blocks movement and is not leaves; `Some(-1)` when there is
    /// none; `None` while the chunk is not loaded.
    #[must_use]
    pub fn top_solid_block(&self, x: i32, z: i32) -> Option<i32> {
        let chunk = self.chunk((x >> 4, z >> 4))?;
        let (lx, lz) = ((x & 15) as usize, (z & 15) as usize);
        let mut y = chunk.top_filled_segment() + 15;
        while y > 0 {
            let id = chunk.block_id(lx, y, lz);
            let def = self.blocks.def(id);
            let leaves = def.is_some_and(|d| d.material.name == "leaves");
            if self.blocks.fast(id).blocks_movement && !leaves {
                return Some(y + 1);
            }
            y -= 1;
        }
        Some(-1)
    }

    /// `WorldServer.func_147456_g`: the active chunks around `players`
    /// (`radius` = the view distance), the light check near a random player,
    /// cave ambience, water freezing, chunk light ticks and random block
    /// ticks ([`mc_world::random_tick`]).
    pub fn tick_chunks(&mut self, players: &[(f64, f64, f64)], radius: i32) {
        let tile_drops = self.tile_drops;
        let skylight = self.skylight_subtracted;
        let world_time = self.world_time;
        let (fire_tick, difficulty) = (self.fire_tick, self.difficulty);
        let total_time = self.total_time;
        let boxes = self.entity_boxes();
        let recorded = {
            let mut view = Lighting::new(
                &mut self.columns,
                &self.blocks,
                self.has_sky,
                &mut self.light_queue,
            )
            .with_rand(&mut self.rand)
            .with_item_rand(&mut self.item_rand)
            .with_torch_toggles(&mut self.torch_toggles);
            view.tile_drops = tile_drops;
            view.skylight_subtracted = skylight;
            view.world_time = world_time;
            view.items = Some(&self.items);
            view.furnace_recipes = Some(&self.furnace_recipes);
            view.fire_tick = fire_tick;
            view.difficulty = difficulty;
            view.total_time = total_time;
            view.entity_boxes = boxes;
            self.random_ticks.tick(&mut view, players, radius);
            Recorded::take(&mut view)
        };
        self.finish_edit(recorded);
    }

    /// The loaded world for reads and block edits (lighting included).
    pub fn view(&mut self) -> Lighting<'_, Columns> {
        Lighting::new(
            &mut self.columns,
            &self.blocks,
            self.has_sky,
            &mut self.light_queue,
        )
    }

    /// Runs block edits on the world view (with `World.rand`), then flags
    /// every position the edits marked (`markBlockForUpdate`) for the
    /// watching players, adds the updates they scheduled and keeps the
    /// sounds they played for [`Self::take_sounds`].
    pub fn edit<R>(&mut self, f: impl FnOnce(&mut Lighting<'_, Columns>) -> R) -> R {
        let tile_drops = self.tile_drops;
        let skylight = self.skylight_subtracted;
        let world_time = self.world_time;
        let (fire_tick, difficulty) = (self.fire_tick, self.difficulty);
        let total_time = self.total_time;
        let boxes = self.entity_boxes();
        let (result, recorded) = {
            let mut view = Lighting::new(
                &mut self.columns,
                &self.blocks,
                self.has_sky,
                &mut self.light_queue,
            )
            .with_rand(&mut self.rand)
            .with_item_rand(&mut self.item_rand)
            .with_torch_toggles(&mut self.torch_toggles);
            view.tile_drops = tile_drops;
            view.skylight_subtracted = skylight;
            view.world_time = world_time;
            view.items = Some(&self.items);
            view.furnace_recipes = Some(&self.furnace_recipes);
            view.fire_tick = fire_tick;
            view.difficulty = difficulty;
            view.total_time = total_time;
            view.entity_boxes = boxes;
            let result = f(&mut view);
            (result, Recorded::take(&mut view))
        };
        self.finish_edit(recorded);
        result
    }

    /// What a world view recorded: block marks for the players, scheduled
    /// updates for the tick list, sounds for [`Self::take_sounds`], and
    /// the stacks blocks dropped, spawned as item entities with
    /// `dropBlockAsItem`'s 10-tick pickup delay.
    fn finish_edit(&mut self, recorded: Recorded) {
        let Recorded {
            marks,
            schedules,
            sounds,
            drops,
            xp_orbs,
            effects,
            falling,
            block_events,
            tiles_added,
            open_workbench,
            open_chest,
            open_furnace,
            open_brewing_stand,
            open_enchantment_table,
            open_ender_chest,
            open_dispenser,
        } = recorded;
        if open_ender_chest.is_some() {
            self.open_ender_chest = open_ender_chest;
        }
        if open_workbench.is_some() {
            self.open_workbench = open_workbench;
        }
        if open_chest.is_some() {
            self.open_chest = open_chest;
        }
        if open_furnace.is_some() {
            self.open_furnace = open_furnace;
        }
        if open_brewing_stand.is_some() {
            self.open_brewing_stand = open_brewing_stand;
        }
        if open_enchantment_table.is_some() {
            self.open_enchantment_table = open_enchantment_table;
        }
        if open_dispenser.is_some() {
            self.open_dispenser = open_dispenser;
        }
        for e in block_events {
            self.block_events.add(e);
        }
        self.tile_list.extend(tiles_added);
        for f in falling {
            let base = self.new_entity_base();
            let e = EntityFallingBlock::new(base, f.pos.0, f.pos.1, f.pos.2, f.block, f.metadata);
            let view = Lighting::new(
                &mut self.columns,
                &self.blocks,
                self.has_sky,
                &mut self.light_queue,
            );
            self.entities.spawn(&view, WorldEntity::FallingBlock(e));
        }
        self.effects.extend(effects);
        for d in drops {
            let mut item = self.new_item(d.pos.0, d.pos.1, d.pos.2, d.stack);
            if let Some(motion) = d.motion {
                item.base.motion = motion.into();
            }
            item.pickup_delay = d.pickup_delay;
            self.spawn_item(item);
        }
        for o in xp_orbs {
            let base = self.new_entity_base();
            let (x, y, z) = o.pos;
            let orb = EntityXpOrb::new(base, x, y, z, o.value, &mut self.math_random);
            let view = Lighting::new(
                &mut self.columns,
                &self.blocks,
                self.has_sky,
                &mut self.light_queue,
            );
            self.entities.spawn(&view, WorldEntity::XpOrb(orb));
        }
        for (x, y, z) in marks {
            self.mark_block_for_update(x, y, z);
        }
        for s in schedules {
            if s.probe {
                self.ticks.consume_probe_id();
                continue;
            }
            let (x, y, z) = s.pos;
            let loaded = (0..256).contains(&y) && self.columns.contains_key(&(x >> 4, z >> 4));
            self.ticks.schedule(
                &self.blocks,
                s.pos,
                s.block,
                s.delay,
                s.priority,
                self.total_time,
                loaded,
            );
        }
        self.sounds.extend(sounds);
    }

    /// `func_147488_Z`: runs the queued block events (each in its own
    /// edit); those that happened are kept for the server to send.
    pub fn run_block_events(&mut self) {
        let mut queue = std::mem::take(&mut self.block_events);
        let mut sent = Vec::new();
        let run = queue.run(|e| {
            let (outcome, queued) = self.edit(|w| {
                let o = w.run_block_event(e);
                (o, std::mem::take(&mut w.block_events))
            });
            (outcome, queued)
        });
        sent.extend(run);
        // Events queued by other edits meanwhile.
        for e in std::mem::take(&mut self.block_events.clone_pending()) {
            queue.add(e);
        }
        self.block_events = queue;
        self.sent_block_events.extend(sent);
    }

    /// `WorldServer.tickUpdates(false)`: runs the due scheduled updates.
    /// An update that needs behaviour that is not ported is tried again
    /// after the block's tick rate instead of running.
    pub fn tick_updates(&mut self) {
        let now = self.total_time;
        let due = self.ticks.take_due(&self.blocks, now);
        for (i, entry) in due.iter().enumerate() {
            let rest = TickList::this_tick_keys(&self.blocks, &due[i + 1..]);
            let (run, rate) = self.edit(|w| {
                w.pending_this_tick = rest;
                let run = w.run_tick(entry);
                let rate = w
                    .blocks
                    .behavior(entry.block)
                    .cloned()
                    .map_or(1, |b| b.tick_rate(w));
                (run, rate)
            });
            match run {
                // Re-scheduling for a missing chunk fails in vanilla, but
                // still consumes an entry id.
                TickRun::ChunkMissing => self.ticks.consume_probe_id(),
                TickRun::Deferred(_) => {
                    let pos = (entry.x, entry.y, entry.z);
                    self.ticks.schedule(
                        &self.blocks,
                        pos,
                        entry.block,
                        rate,
                        entry.priority,
                        now,
                        true,
                    );
                }
                TickRun::Ran | TickRun::Skipped => {}
            }
        }
    }

    /// The aux effects (`S28`) played since the last call.
    pub fn take_effects(&mut self) -> Vec<mc_world::edit::AuxEffect> {
        std::mem::take(&mut self.effects)
    }

    /// The sounds played since the last call.
    pub fn take_sounds(&mut self) -> Vec<WorldSound> {
        std::mem::take(&mut self.sounds)
    }

    /// `World.markBlockForUpdate` -> `PlayerManager.markBlockForUpdate` ->
    /// `PlayerInstance.flagChunkForUpdate`.
    ///
    /// Vanilla only flags chunks that are ticked, populated and lit
    /// (`func_150802_k`); chunks here are sent before that (population is
    /// not ported), so every loaded chunk is flagged.
    pub fn mark_block_for_update(&mut self, x: i32, y: i32, z: i32) {
        if !(0..256).contains(&y) {
            return;
        }
        let pos = (x >> 4, z >> 4);
        let index = match self.pending_updates.iter().position(|(p, _)| *p == pos) {
            Some(i) => i,
            None => {
                self.pending_updates.push((pos, PendingUpdate::default()));
                self.pending_updates.len() - 1
            }
        };
        let update = &mut self.pending_updates[index].1;
        update.sections |= 1 << (y >> 4);
        if update.tiles.len() < 64 {
            let tile = ((x & 15) << 12 | (z & 15) << 8 | y) as u16;
            if !update.tiles.contains(&tile) {
                update.tiles.push(tile);
            }
        }
    }

    /// The registered block id and metadata at a position, as `S23` sends
    /// them (`getBlock`/`getBlockMetadata`; air outside the world).
    #[must_use]
    pub fn block_change(&mut self, x: i32, y: i32, z: i32) -> BlockChange {
        let view = self.view();
        let id = view.block_id(x, y, z);
        let id = if view.blocks.def_exact(id).is_some() {
            id
        } else {
            0
        };
        BlockChange {
            x,
            y: y as u8,
            z,
            block_id: i32::from(id),
            metadata: view.block_metadata(x, y, z),
        }
    }

    /// `TileEntity.getDescriptionPacket` of the tile entity at a position
    /// in a loaded chunk (`None` for tile entities without one): `S35`
    /// for a flower pot, `S33` for a sign.
    fn tile_description(chunk: &Chunk, x: i32, y: i32, z: i32) -> Option<PlayClientbound> {
        if !(0..256).contains(&y) {
            return None;
        }
        let key = mc_world::tile::local_key(x, y, z);
        if let Some(sign) = chunk.signs.get(&key) {
            return Some(
                UpdateSign {
                    x,
                    y: y as i16,
                    z,
                    lines: sign.text.clone(),
                }
                .into(),
            );
        }
        let pot = chunk.flower_pots.get(&key)?;
        Some(
            UpdateTileEntity {
                x,
                y: y as i16,
                z,
                action: 5,
                nbt: Some(pot.to_nbt(x, y, z)),
            }
            .into(),
        )
    }

    /// The description packets of the tile entities in a chunk whose block
    /// rows `y_min..y_max` are given (`func_147486_a` over the chunk), in
    /// position order.
    fn chunk_descriptions(chunk: &Chunk, y_min: i32, y_max: i32) -> Vec<PlayClientbound> {
        let mut keys: Vec<u16> = chunk
            .flower_pots
            .keys()
            .chain(chunk.signs.keys())
            .copied()
            .collect();
        keys.sort_unstable();
        keys.into_iter()
            .filter_map(|k| {
                let (x, y, z) = (
                    chunk.x * 16 + i32::from(k & 15),
                    i32::from(k >> 8),
                    chunk.z * 16 + i32::from((k >> 4) & 15),
                );
                (y_min..y_max)
                    .contains(&y)
                    .then(|| Self::tile_description(chunk, x, y, z))
                    .flatten()
            })
            .collect()
    }

    /// The description packets `EntityPlayerMP.onUpdate` sends after a
    /// chunk goes to a player.
    #[must_use]
    pub fn chunk_tile_descriptions(&self, pos: ChunkPos) -> Vec<PlayClientbound> {
        self.columns
            .get(&pos)
            .map_or_else(Vec::new, |c| Self::chunk_descriptions(&c.chunk, 0, 256))
    }

    /// `PlayerInstance.sendChunkUpdate`: the packet per flagged chunk,
    /// built from the current world state, and the description packets of
    /// the tile entities at the changed blocks (or in the changed sections).
    pub fn take_block_updates(&mut self) -> Vec<(ChunkPos, BlockUpdate, Vec<PlayClientbound>)> {
        let pending = std::mem::take(&mut self.pending_updates);
        let mut out = Vec::with_capacity(pending.len());
        for (pos, update) in pending {
            let Some(column) = self.columns.get(&pos) else {
                continue;
            };
            let chunk = &column.chunk;
            let state = |tile: u16| {
                let (x, z, y) = (
                    usize::from(tile >> 12 & 15),
                    usize::from(tile >> 8 & 15),
                    i32::from(tile & 255),
                );
                let id = chunk.block_id(x, y, z);
                let id = if self.blocks.def_exact(id).is_some() {
                    id
                } else {
                    0
                };
                (id, chunk.metadata(x, y, z))
            };
            let at = |tile: u16| {
                Self::tile_description(
                    chunk,
                    pos.0 * 16 + i32::from(tile >> 12 & 15),
                    i32::from(tile & 255),
                    pos.1 * 16 + i32::from(tile >> 8 & 15),
                )
            };
            let descriptions: Vec<PlayClientbound> = if update.tiles.len() >= 64 {
                (0..SECTIONS as i32)
                    .filter(|i| update.sections & (1 << i) != 0)
                    .flat_map(|i| Self::chunk_descriptions(chunk, i * 16, i * 16 + 16))
                    .collect()
            } else {
                update.tiles.iter().filter_map(|&t| at(t)).collect()
            };
            let packet = match update.tiles.len() {
                0 => continue,
                1 => {
                    let tile = update.tiles[0];
                    let (id, metadata) = state(tile);
                    BlockUpdate::Single(BlockChange {
                        x: pos.0 * 16 + i32::from(tile >> 12 & 15),
                        y: (tile & 255) as u8,
                        z: pos.1 * 16 + i32::from(tile >> 8 & 15),
                        block_id: i32::from(id),
                        metadata,
                    })
                }
                64 => {
                    // S21PacketChunkData(chunk, false, sections): every
                    // existing flagged section, empty or not, no biomes.
                    let has_sky = self.has_sky;
                    let views: [Option<SectionView<'_>>; SECTIONS] = std::array::from_fn(|i| {
                        chunk.sections()[i]
                            .as_deref()
                            .filter(|_| update.sections & (1 << i) != 0)
                            .map(|s| section_view(s, has_sky))
                    });
                    let extracted = extract_chunk(&views, has_sky, None);
                    match compress(&extracted.data) {
                        Ok(compressed) => BlockUpdate::Sections(ChunkData {
                            x: pos.0,
                            z: pos.1,
                            ground_up_continuous: false,
                            primary_bit_mask: extracted.primary_bit_mask,
                            add_bit_mask: extracted.add_bit_mask,
                            compressed,
                        }),
                        Err(e) => {
                            error!("failed to compress chunk {pos:?} update: {e}");
                            continue;
                        }
                    }
                }
                _ => BlockUpdate::Multi(MultiBlockChange {
                    chunk_x: pos.0,
                    chunk_z: pos.1,
                    records: update
                        .tiles
                        .iter()
                        .map(|&tile| {
                            let (id, metadata) = state(tile);
                            (tile, (id & 4095) << 4 | u16::from(metadata & 15))
                        })
                        .collect(),
                }),
            };
            out.push((pos, packet, descriptions));
        }
        out
    }

    /// Loads `pos` (asynchronously) and schedules compression if needed.
    /// Returns the payload once it is ready.
    pub fn payload(&mut self, pos: ChunkPos) -> Option<&ChunkPayload> {
        let has_sky = self.has_sky;
        let Some(column) = self.columns.get_mut(&pos) else {
            if self.loading.insert(pos) {
                self.io.request_load(pos);
            }
            return None;
        };
        if column.chunk.revision() != column.revision {
            // Blocks or light changed since the payload was snapshotted.
            column.revision = column.chunk.revision();
            column.cached = None;
            column.compressing = false;
            self.next_generation += 1;
            column.generation = self.next_generation;
        }
        if column.cached.is_none() && !column.compressing {
            column.compressing = true;
            let views: [Option<SectionView<'_>>; SECTIONS] = std::array::from_fn(|i| {
                column.chunk.sections()[i]
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .map(|s| section_view(s, has_sky))
            });
            let biomes: &[u8; BIOMES_LEN] = column.chunk.biomes();
            // Snapshot the uncompressed payload on the tick thread (a memcpy),
            // compress it on the rayon pool.
            let extracted = extract_chunk(&views, has_sky, Some(biomes));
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

    /// Collects chunks loaded by the I/O worker and payloads finished by the
    /// compression workers.
    pub fn poll_compressed(&mut self) {
        let loaded: Vec<_> = self.io.poll().collect();
        for l in loaded {
            if !self.loading.remove(&l.pos) {
                continue;
            }
            self.next_generation += 1;
            let generation = self.next_generation;
            let mut chunk = l.chunk;
            // readChunkFromNBT: the saved scheduled updates join the list.
            if let Some(saved) = chunk.extras.tile_ticks.take() {
                self.ticks.load_nbt(&self.blocks, &saved, self.total_time);
            }
            let revision = chunk.revision();
            self.columns.insert(
                l.pos,
                Column {
                    chunk,
                    cached: None,
                    compressing: false,
                    generation,
                    revision,
                },
            );
            self.load_entities(l.pos);
            // onChunkLoad: its tile entities start ticking.
            if let Some(column) = self.columns.get(&l.pos) {
                let (cx, cz) = (column.chunk.x, column.chunk.z);
                let mut keys: Vec<_> = column
                    .chunk
                    .pistons
                    .iter()
                    .map(|(k, t)| (*k, t.serial))
                    .collect();
                keys.sort_unstable();
                for (k, serial) in keys {
                    let (x, y, z) = (
                        cx * 16 + i32::from(k & 15),
                        i32::from(k >> 8),
                        cz * 16 + i32::from((k >> 4) & 15),
                    );
                    self.tile_list.push(((x, y, z), serial));
                }
                let mut brewing_keys: Vec<_> = column
                    .chunk
                    .brewing_stands
                    .iter()
                    .map(|(k, t)| (*k, t.serial))
                    .collect();
                brewing_keys.sort_unstable();
                for (k, serial) in brewing_keys {
                    let (x, y, z) = (
                        cx * 16 + i32::from(k & 15),
                        i32::from(k >> 8),
                        cz * 16 + i32::from((k >> 4) & 15),
                    );
                    self.tile_list.push(((x, y, z), serial));
                }
                let mut chest_keys: Vec<_> = column
                    .chunk
                    .chests
                    .iter()
                    .map(|(k, t)| (*k, t.serial))
                    .collect();
                chest_keys.sort_unstable();
                for (k, serial) in chest_keys {
                    let (x, y, z) = (
                        cx * 16 + i32::from(k & 15),
                        i32::from(k >> 8),
                        cz * 16 + i32::from((k >> 4) & 15),
                    );
                    self.tile_list.push(((x, y, z), serial));
                }
                let mut brewing_keys: Vec<_> = column
                    .chunk
                    .brewing_stands
                    .iter()
                    .map(|(k, t)| (*k, t.serial))
                    .collect();
                brewing_keys.sort_unstable();
                for (k, serial) in brewing_keys {
                    let (x, y, z) = (
                        cx * 16 + i32::from(k & 15),
                        i32::from(k >> 8),
                        cz * 16 + i32::from((k >> 4) & 15),
                    );
                    self.tile_list.push(((x, y, z), serial));
                }
                let mut furnace_keys: Vec<_> = column
                    .chunk
                    .furnaces
                    .iter()
                    .map(|(k, t)| (*k, t.serial))
                    .collect();
                furnace_keys.sort_unstable();
                for (k, serial) in furnace_keys {
                    let (x, y, z) = (
                        cx * 16 + i32::from(k & 15),
                        i32::from(k >> 8),
                        cz * 16 + i32::from((k >> 4) & 15),
                    );
                    self.tile_list.push(((x, y, z), serial));
                }
                let mut brewing_keys: Vec<_> = column
                    .chunk
                    .brewing_stands
                    .iter()
                    .map(|(k, t)| (*k, t.serial))
                    .collect();
                brewing_keys.sort_unstable();
                for (k, serial) in brewing_keys {
                    let (x, y, z) = (
                        cx * 16 + i32::from(k & 15),
                        i32::from(k >> 8),
                        cz * 16 + i32::from((k >> 4) & 15),
                    );
                    self.tile_list.push(((x, y, z), serial));
                }
                let mut dl_keys: Vec<_> = column
                    .chunk
                    .daylight_detectors
                    .iter()
                    .map(|(k, t)| (*k, t.serial))
                    .collect();
                dl_keys.sort_unstable();
                for (k, serial) in dl_keys {
                    let (x, y, z) = (
                        cx * 16 + i32::from(k & 15),
                        i32::from(k >> 8),
                        cz * 16 + i32::from((k >> 4) & 15),
                    );
                    self.tile_list.push(((x, y, z), serial));
                }
                let mut brewing_keys: Vec<_> = column
                    .chunk
                    .brewing_stands
                    .iter()
                    .map(|(k, t)| (*k, t.serial))
                    .collect();
                brewing_keys.sort_unstable();
                for (k, serial) in brewing_keys {
                    let (x, y, z) = (
                        cx * 16 + i32::from(k & 15),
                        i32::from(k >> 8),
                        cz * 16 + i32::from((k >> 4) & 15),
                    );
                    self.tile_list.push(((x, y, z), serial));
                }
                let mut ender_keys: Vec<_> = column
                    .chunk
                    .ender_chests
                    .iter()
                    .map(|(k, t)| (*k, t.serial))
                    .collect();
                ender_keys.sort_unstable();
                for (k, serial) in ender_keys {
                    let (x, y, z) = (
                        cx * 16 + i32::from(k & 15),
                        i32::from(k >> 8),
                        cz * 16 + i32::from((k >> 4) & 15),
                    );
                    self.tile_list.push(((x, y, z), serial));
                }
                let mut brewing_keys: Vec<_> = column
                    .chunk
                    .brewing_stands
                    .iter()
                    .map(|(k, t)| (*k, t.serial))
                    .collect();
                brewing_keys.sort_unstable();
                for (k, serial) in brewing_keys {
                    let (x, y, z) = (
                        cx * 16 + i32::from(k & 15),
                        i32::from(k >> 8),
                        cz * 16 + i32::from((k >> 4) & 15),
                    );
                    self.tile_list.push(((x, y, z), serial));
                }
            }
        }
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
            self.next_generation += 1;
            column.generation = self.next_generation;
        }
    }

    /// Snapshots the chunk for the I/O worker (which builds the NBT).
    fn save_column(
        io: &mut ChunkIo,
        ticks: &TickList,
        entities: &EntityList,
        column: &mut Column,
        total_time: i64,
    ) {
        let mut blob = chunk_to_blob(&column.chunk, total_time);
        // The chunk's entity lists: the unported kinds as loaded, then the
        // item entities.
        let (cx, cz) = (column.chunk.x, column.chunk.z);
        blob.entities.extend(
            entities
                .chunk_entities(cx, cz)
                .into_iter()
                .filter_map(WorldEntity::to_nbt),
        );
        // getPendingBlockUpdates(chunk, false): the list keeps them.
        blob.tile_ticks = ticks.to_nbt(column.chunk.x, column.chunk.z, total_time);
        io.save((column.chunk.x, column.chunk.z), blob);
        column.chunk.modified = false;
    }

    /// `ChunkProviderServer.saveChunks(true)`: queues every chunk that
    /// `needsSaving(true)`: modified, or one that has held entities.
    pub fn save_chunks(&mut self) {
        let time = self.total_time;
        for column in self.columns.values_mut() {
            let (cx, cz) = (column.chunk.x, column.chunk.z);
            if column.chunk.modified || self.entities.has_had_entities(cx, cz) {
                Self::save_column(&mut self.io, &self.ticks, &self.entities, column, time);
            }
        }
    }

    /// `unloadQueuedChunks`: unloads at most `limit` chunks matching
    /// `unload`, saving the modified ones (vanilla rewrites every unloaded
    /// chunk; an unmodified one would only refresh `LastUpdate`).
    pub fn unload_where(&mut self, limit: usize, mut unload: impl FnMut(ChunkPos) -> bool) {
        let victims: Vec<ChunkPos> = self
            .columns
            .keys()
            .copied()
            .filter(|&p| unload(p))
            .take(limit)
            .collect();
        let time = self.total_time;
        for pos in victims {
            if let Some(mut column) = self.columns.remove(&pos)
                && (column.chunk.modified || self.entities.has_had_entities(pos.0, pos.1))
            {
                Self::save_column(&mut self.io, &self.ticks, &self.entities, &mut column, time);
            }
            // onChunkUnload: its entities leave the world.
            self.entities.unload_chunk(pos.0, pos.1);
        }
    }

    /// Saves every modified chunk and waits for the writes (`saveExtraData`).
    pub fn flush(&mut self) {
        self.save_chunks();
        self.io.flush();
    }

    /// Number of loaded chunks.
    #[must_use]
    pub fn loaded_columns(&self) -> usize {
        self.columns.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk_io::ChunkSource;
    use mc_storage::SaveHandler;
    use mc_world::worldgen::flat::FlatGenerator;
    use std::time::{Duration, Instant};

    fn world(dir: &std::path::Path) -> World {
        let blocks = Arc::new(BlockRegistry::vanilla());
        let items = Arc::new(ItemRegistry::vanilla());
        let handler = Arc::new(SaveHandler::open(dir, "world").unwrap());
        let io = ChunkIo::start(ChunkSource {
            world_dir: handler.world_dir().to_path_buf(),
            save_handler: handler,
            blocks: Arc::clone(&blocks),
            items: Arc::clone(&items),
            generator: FlatGenerator::new("", &blocks),
            has_sky: true,
        })
        .unwrap();
        World::new(blocks, items, io)
    }

    fn wait_ready(world: &mut World, pos: ChunkPos) -> ChunkPayload {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(p) = world.payload(pos) {
                return p.clone();
            }
            assert!(Instant::now() < deadline, "chunk never became ready");
            std::thread::sleep(Duration::from_millis(5));
            world.poll_compressed();
        }
    }

    fn temp_dir() -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        std::env::temp_dir().join(format!(
            "mc-world-{}-{}-{}",
            std::process::id(),
            mc_core::java_date::now_millis(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ))
    }

    #[test]
    fn water_flows_and_pending_ticks_survive_a_restart() {
        let dir = temp_dir();
        let mut world = world(&dir);
        for x in -1..=1 {
            for z in -1..=1 {
                wait_ready(&mut world, (x, z));
            }
        }
        // Flowing water on the grass (surface y = 4).
        assert!(world.edit(|w| w.set_block(8, 4, 8, 8, 0)));
        for _ in 0..60 {
            world.tick_time();
            world.tick_updates();
        }
        let block = |w: &World, x: i32, z: i32| {
            w.chunk((0, 0)).unwrap().block_id(x as usize, 4, z as usize)
        };
        assert_eq!(block(&world, 8, 8), 9, "the source settled to still water");
        assert_eq!(block(&world, 15, 8), 9, "spread 7 blocks");
        assert_eq!(block(&world, 8, 1), 9);
        assert!(world.ticks.is_empty(), "everything settled");
        // Saved while a flow is still pending: the tick is in TileTicks.
        world.edit(|w| w.set_block(3, 4, 3, 8, 0));
        assert_eq!(world.ticks.len(), 1);
        world.flush();
        drop(world);
        let mut world = self::world(&dir);
        world.total_time = 60;
        wait_ready(&mut world, (0, 0));
        assert_eq!(world.ticks.len(), 1, "restored from TileTicks");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn generated_chunk_payload_and_surface() {
        let dir = temp_dir();
        let mut world = world(&dir);
        let p = wait_ready(&mut world, (3, -2));
        let packet = p.packet((3, -2));
        assert_eq!((packet.x, packet.z, packet.primary_bit_mask), (3, -2, 1));
        let data = packet.inflate().unwrap();
        assert_eq!((data[0], data[3 * 256 + 255], data[4 * 256]), (7, 2, 0));
        assert_eq!(world.top_solid_block(50, -20), Some(4));
        assert_eq!(world.top_solid_block(5000, 0), None, "not loaded");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unreadable_record_is_not_overwritten() {
        let dir = temp_dir();
        let region_dir = dir.join("world").join("region");
        std::fs::create_dir_all(&region_dir).unwrap();
        let path = region_dir.join("r.0.0.mca");
        {
            let mut region = mc_storage::RegionFile::open(&path).unwrap();
            region
                .write_raw_at(5, 5, b"definitely not zlib", 1)
                .unwrap();
        }
        let before = std::fs::read(&path).unwrap();
        let mut world = world(&dir);
        wait_ready(&mut world, (5, 5));
        assert!(
            !world.chunk((5, 5)).unwrap().modified,
            "stand-in chunk is not saved"
        );
        world.unload_where(100, |_| true);
        world.flush();
        assert_eq!(
            std::fs::read(&path).unwrap(),
            before,
            "the damaged record is kept"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn chunks_survive_unload_and_restart() {
        let dir = temp_dir();
        {
            let mut world = world(&dir);
            wait_ready(&mut world, (0, 0));
            // Change a block and unload: it is saved and reloaded through the queue.
            if let Some(column) = world.columns.get_mut(&(0, 0)) {
                let lookup = mc_world::block::lookup::RegistryLookup(&world.blocks);
                column.chunk.sections_mut()[0]
                    .as_mut()
                    .unwrap()
                    .set_block_id(1, 3, 1, 57, &lookup);
                column.chunk.modified = true;
            }
            world.unload_where(100, |_| true);
            assert_eq!(world.loaded_columns(), 0);
            wait_ready(&mut world, (0, 0));
            assert_eq!(world.chunk((0, 0)).unwrap().block_id(1, 3, 1), 57);
            world.flush();
        }
        let region = dir.join("world").join("region").join("r.0.0.mca");
        assert!(region.is_file());
        let mut world = world(&dir);
        wait_ready(&mut world, (0, 0));
        let chunk = world.chunk((0, 0)).unwrap();
        assert_eq!(chunk.block_id(1, 3, 1), 57, "diamond block persisted");
        assert!(!chunk.modified);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
