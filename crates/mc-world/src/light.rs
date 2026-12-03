//! The lighting engine: `World.updateLightByType` and `computeLightValue`,
//! plus the `Chunk` sky-light maintenance that calls back into the world
//! (`relightBlock`, `recheckGaps`, `func_150809_p`, `enqueueRelightChecks`).
//!
//! This is a line-by-line port, not a re-design: the vanilla engine is
//! already iterative (a fixed 32768-entry queue of positions packed as
//! 6-bit offsets from the origin plus a 4-bit level), and its limits — the
//! 17-block radius, the queue capacity, the clamping of `y` when reading —
//! decide which blocks end up lit. A different algorithm (Starlight-style)
//! would produce different light values, which vanilla clients would then
//! see in `S21` payloads.
//!
//! The world is any [`ChunkMap`]; a position in a chunk that is not loaded
//! reads as air with the type's default light, as vanilla's
//! `getSavedLightValue` does. (Vanilla `getBlock` would load such a chunk
//! synchronously; the engine only touches unloaded chunks in the cases
//! noted on [`Lighting::populate_light`] and [`Lighting::enqueue_relight_checks`].)

use crate::block::BlockRegistry;
use crate::chunk::Chunk;

/// `EnumSkyBlock`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LightType {
    /// Sky light.
    Sky,
    /// Block light (torches, lava, glowstone).
    Block,
}

impl LightType {
    /// `defaultLightValue`: 15 for sky, 0 for block light.
    #[must_use]
    pub const fn default_value(self) -> i32 {
        match self {
            Self::Sky => 15,
            Self::Block => 0,
        }
    }
}

/// Loaded chunks by chunk coordinates (`IChunkProvider.chunkExists` +
/// `provideChunk` restricted to loaded chunks).
pub trait ChunkMap {
    /// The loaded chunk at `(x, z)`.
    fn chunk(&self, x: i32, z: i32) -> Option<&Chunk>;
    /// The loaded chunk at `(x, z)`, mutably.
    fn chunk_mut(&mut self, x: i32, z: i32) -> Option<&mut Chunk>;
}

/// Capacity of `lightUpdateBlockList`.
pub const LIGHT_QUEUE_LEN: usize = 32768;

/// `World.lightUpdateBlockList`, reused between updates.
#[derive(Clone)]
pub struct LightQueue {
    list: Box<[i32]>,
}

impl Default for LightQueue {
    fn default() -> Self {
        Self {
            list: vec![0; LIGHT_QUEUE_LEN].into_boxed_slice(),
        }
    }
}

impl std::fmt::Debug for LightQueue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LightQueue").finish_non_exhaustive()
    }
}

/// Horizontal world border used by the `World` accessors.
const WORLD_LIMIT: i32 = 30_000_000;

fn in_world(x: i32, z: i32) -> bool {
    x >= -WORLD_LIMIT && z >= -WORLD_LIMIT && x < WORLD_LIMIT && z < WORLD_LIMIT
}

/// `Facing.offsets{X,Y,Z}ForSide`: down, up, north, south, west, east.
const FACING: [(i32, i32, i32); 6] = [
    (0, -1, 0),
    (0, 1, 0),
    (0, 0, -1),
    (0, 0, 1),
    (-1, 0, 0),
    (1, 0, 0),
];

/// Packs a position relative to `origin` (6 bits per axis, biased by 32).
fn pack(x: i32, y: i32, z: i32, origin: (i32, i32, i32)) -> i32 {
    (x - origin.0 + 32) | ((y - origin.1 + 32) << 6) | ((z - origin.2 + 32) << 12)
}

/// The lighting engine over a set of loaded chunks.
pub struct Lighting<'a, M: ChunkMap + ?Sized> {
    /// Loaded chunks.
    pub chunks: &'a mut M,
    /// Block properties (opacity, light emission).
    pub blocks: &'a BlockRegistry,
    /// `!provider.hasNoSky`.
    pub has_sky: bool,
    /// The reusable update queue.
    pub queue: &'a mut LightQueue,
    /// Positions changed with flag 2 (`markBlockForUpdate`) for the caller
    /// to send to watching players.
    pub marks: Vec<(i32, i32, i32)>,
    /// `scheduleBlockUpdate` calls, in call order, for the caller's
    /// [`crate::tick::TickList`].
    pub schedules: Vec<crate::edit::Scheduled>,
    /// `playSoundEffect` calls for the caller to send.
    pub sounds: Vec<crate::edit::WorldSound>,
    /// Item stacks blocks dropped (`Block.dropBlockAsItem`), for the caller
    /// to spawn as item entities.
    pub drops: Vec<crate::edit::BlockDrop>,
    /// The `doTileDrops` game rule.
    pub tile_drops: bool,
    /// `World.skylightSubtracted`: how much sky light the time of day takes
    /// away ([`skylight_subtracted`]).
    pub skylight_subtracted: i32,
    /// `World.worldInfo.getWorldTime()`: used for celestial angle in
    /// `BlockDaylightDetector`.
    pub world_time: i64,
    /// Item registry, if available (used for `calcRedstoneFromInventory`).
    pub items: Option<&'a crate::item::ItemRegistry>,
    /// `playAuxSFXAtEntity` calls, for the caller to send.
    pub effects: Vec<crate::edit::AuxEffect>,
    /// Wear on the tool used in this edit (`ItemHoe`'s `damageItem(1)`),
    /// for the caller to apply to the player's stack.
    pub tool_damage: i32,
    /// Falling blocks to spawn (`new EntityFallingBlock`).
    pub falling: Vec<crate::edit::FallingSpawn>,
    /// The `doFireTick` game rule.
    pub fire_tick: bool,
    /// `getTotalWorldTime()`.
    pub total_time: i64,
    /// Tile entities set by this view, for the caller's ticking list.
    pub tiles_added: crate::tile::TileList,
    /// `addBlockEvent` calls, for the caller's queue.
    pub block_events: Vec<crate::tile::BlockEvent>,
    /// Workbench GUI requested by `BlockWorkbench.onBlockActivated`.
    pub open_workbench: Option<(i32, i32, i32)>,
    /// Chest GUI requested by `BlockChest.onBlockActivated`: `(upper, lower)`.
    pub open_chest: Option<crate::tile::ChestCoords>,
    /// Furnace GUI requested by `BlockFurnace.onBlockActivated`.
    pub open_furnace: Option<(i32, i32, i32)>,
    /// Enchantment table GUI requested by `BlockEnchantmentTable.onBlockActivated`.
    pub open_enchantment_table: Option<(i32, i32, i32, Option<String>)>,
    /// Anvil GUI requested by `BlockAnvil.onBlockActivated`.
    pub open_anvil: Option<(i32, i32, i32)>,
    /// Ender chest GUI requested by `BlockEnderChest.onBlockActivated`: the
    /// tile entity's position and identity.
    pub open_ender_chest: Option<((i32, i32, i32), u64)>,
    /// Dispenser / dropper GUI requested by `BlockDispenser.onBlockActivated`.
    pub open_dispenser: Option<(i32, i32, i32)>,
    /// Furnace recipes and fuels, if available (`isItemFuel` of a dropper
    /// filling a furnace; vanilla's otherwise).
    pub furnace_recipes: Option<&'a crate::crafting::FurnaceRecipes>,
    /// `BlockFurnace.field_149934_M`: skips dropping contents while switching
    /// between `furnace` and `lit_furnace`.
    pub keep_furnace_inventory: bool,
    /// The entities' boxes as `getEntitiesWithinAABB` sees them now.
    pub entity_boxes: Vec<crate::entity::EntityBox>,
    /// `playerEntities`: each player's entity id and feet.
    pub players: Vec<(i32, [f64; 3])>,
    /// Experience orbs edits spawned (`dropXpOnBlockBreak`).
    pub xp_orbs: Vec<crate::edit::XpDrop>,
    /// Living entities hit by a falling block (`EntityFallingBlock.fall`).
    pub falling_hits: Vec<crate::entity::falling::FallingHit>,
    /// `pendingTickListEntriesThisTick`: the scheduled updates of this tick
    /// not run yet, as (x, y, z, tick class of the block).
    pub pending_this_tick: Vec<(i32, i32, i32, u16)>,
    /// Recent redstone torch toggles (a private list when the caller gave
    /// none).
    pub(crate) torch_toggles: Option<&'a mut Vec<(i32, i32, i32, i64)>>,
    pub(crate) own_torch_toggles: Vec<(i32, i32, i32, i64)>,
    /// `World.difficultySetting` (0 peaceful .. 3 hard).
    pub difficulty: i32,
    /// `World.rand` (a private one when the caller gave none).
    pub(crate) rand: Option<&'a mut mc_core::JavaRandom>,
    pub(crate) own_rand: Option<mc_core::JavaRandom>,
    /// `Item.itemRand`, shared by every item (a private one when the
    /// caller gave none).
    pub(crate) item_rand: Option<&'a mut mc_core::JavaRandom>,
    pub(crate) own_item_rand: Option<mc_core::JavaRandom>,
}

impl<M: ChunkMap + ?Sized> std::fmt::Debug for Lighting<'_, M> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lighting")
            .field("has_sky", &self.has_sky)
            .finish_non_exhaustive()
    }
}

impl<'a, M: ChunkMap + ?Sized> Lighting<'a, M> {
    /// The engine over `chunks`.
    pub fn new(
        chunks: &'a mut M,
        blocks: &'a BlockRegistry,
        has_sky: bool,
        queue: &'a mut LightQueue,
    ) -> Self {
        Self {
            chunks,
            blocks,
            has_sky,
            queue,
            marks: Vec::new(),
            schedules: Vec::new(),
            sounds: Vec::new(),
            drops: Vec::new(),
            tile_drops: true,
            skylight_subtracted: 0,
            world_time: 0,
            items: None,
            effects: Vec::new(),
            falling: Vec::new(),
            tool_damage: 0,
            fire_tick: true,
            total_time: 0,
            tiles_added: Vec::new(),
            block_events: Vec::new(),
            open_workbench: None,
            open_chest: None,
            open_furnace: None,
            open_enchantment_table: None,
            open_anvil: None,
            open_ender_chest: None,
            open_dispenser: None,
            furnace_recipes: None,
            keep_furnace_inventory: false,
            entity_boxes: Vec::new(),
            players: Vec::new(),
            xp_orbs: Vec::new(),
            falling_hits: Vec::new(),
            pending_this_tick: Vec::new(),
            torch_toggles: None,
            own_torch_toggles: Vec::new(),
            difficulty: 2,
            rand: None,
            own_rand: None,
            item_rand: None,
            own_item_rand: None,
        }
    }

    /// Uses `toggles` as the world's redstone torch toggles.
    #[must_use]
    pub fn with_torch_toggles(mut self, toggles: &'a mut Vec<(i32, i32, i32, i64)>) -> Self {
        self.torch_toggles = Some(toggles);
        self
    }

    /// Uses `rand` as `Item.itemRand`.
    #[must_use]
    pub fn with_item_rand(mut self, rand: &'a mut mc_core::JavaRandom) -> Self {
        self.item_rand = Some(rand);
        self
    }

    /// `Item.itemRand`.
    pub fn item_rand(&mut self) -> &mut mc_core::JavaRandom {
        match self.item_rand {
            Some(ref mut r) => r,
            None => self
                .own_item_rand
                .get_or_insert_with(mc_core::JavaRandom::new_unseeded),
        }
    }

    /// Uses `rand` as `World.rand`.
    #[must_use]
    pub fn with_rand(mut self, rand: &'a mut mc_core::JavaRandom) -> Self {
        self.rand = Some(rand);
        self
    }

    fn chunk_at(&self, x: i32, z: i32) -> Option<&Chunk> {
        self.chunks.chunk(x >> 4, z >> 4)
    }

    /// `checkChunksExist(x1, y1, z1, x2, y2, z2)`.
    #[must_use]
    pub fn check_chunks_exist(&self, x1: i32, y1: i32, z1: i32, x2: i32, y2: i32, z2: i32) -> bool {
        if y2 < 0 || y1 >= 256 {
            return false;
        }
        for cx in (x1 >> 4)..=(x2 >> 4) {
            for cz in (z1 >> 4)..=(z2 >> 4) {
                if self.chunks.chunk(cx, cz).is_none() {
                    return false;
                }
            }
        }
        true
    }

    /// `doChunksNearChunkExist(x, y, z, radius)`.
    #[must_use]
    pub fn do_chunks_near_chunk_exist(&self, x: i32, y: i32, z: i32, r: i32) -> bool {
        self.check_chunks_exist(x - r, y - r, z - r, x + r, y + r, z + r)
    }

    /// `getBlock(x, y, z)` as an id (air outside the world or when not loaded).
    #[must_use]
    pub fn block_id(&self, x: i32, y: i32, z: i32) -> u16 {
        if in_world(x, z) && (0..256).contains(&y) {
            self.chunk_at(x, z)
                .map_or(0, |c| c.block_id((x & 15) as usize, y, (z & 15) as usize))
        } else {
            0
        }
    }

    fn light_value_at(&self, x: i32, y: i32, z: i32) -> i32 {
        i32::from(self.blocks.fast(self.block_id(x, y, z)).light_value)
    }

    /// `getSavedLightValue(type, x, y, z)`: `y` is clamped to `0..=255`.
    #[must_use]
    pub fn saved_light(&self, ty: LightType, x: i32, y: i32, z: i32) -> i32 {
        let y = y.clamp(0, 255);
        if !in_world(x, z) {
            return ty.default_value();
        }
        match self.chunk_at(x, z) {
            Some(c) => c.saved_light(ty, self.has_sky, (x & 15) as usize, y, (z & 15) as usize),
            None => ty.default_value(),
        }
    }

    /// `World.getBlockLightValue(x, y, z)`: sky light less the time of
    /// day's dimming, or block light, whichever is brighter; blocks that use
    /// their neighbours' brightness (slabs, stairs, farmland) take the
    /// brightest of the five around them.
    #[must_use]
    pub fn block_light_value(&self, x: i32, y: i32, z: i32) -> i32 {
        self.block_light_value_do(x, y, z, true)
    }

    fn block_light_value_do(&self, x: i32, y: i32, z: i32, neighbours: bool) -> i32 {
        if !in_world(x, z) {
            return 15;
        }
        if neighbours
            && self
                .blocks
                .fast(self.block_id(x, y, z))
                .use_neighbor_brightness
        {
            let mut v = self.block_light_value_do(x, y + 1, z, false);
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                v = v.max(self.block_light_value_do(x + dx, y, z + dz, false));
            }
            return v;
        }
        if y < 0 {
            return 0;
        }
        let y = y.min(255);
        self.chunk_at(x, z).map_or(0, |c| {
            c.block_light_value(
                self.has_sky,
                (x & 15) as usize,
                y,
                (z & 15) as usize,
                self.skylight_subtracted,
            )
        })
    }

    /// `World.getPrecipitationHeight(x, z)` (0 where no chunk is loaded).
    pub fn precipitation_height(&mut self, x: i32, z: i32) -> i32 {
        let blocks = self.blocks;
        self.chunks.chunk_mut(x >> 4, z >> 4).map_or(0, |c| {
            c.precipitation_height(blocks, (x & 15) as usize, (z & 15) as usize)
        })
    }

    /// `World.getFullBlockLightValue(x, y, z)`: the brighter of sky and
    /// block light, without the time of day (0 below the world, the top
    /// layer above it, 0 where no chunk is loaded).
    #[must_use]
    pub fn full_block_light_value(&self, x: i32, y: i32, z: i32) -> i32 {
        if y < 0 {
            return 0;
        }
        let y = y.min(255);
        self.chunk_at(x, z).map_or(0, |c| {
            c.block_light_value(self.has_sky, (x & 15) as usize, y, (z & 15) as usize, 0)
        })
    }

    /// `setLightValue(type, x, y, z, value)`: ignored outside `0..256` or
    /// in a chunk that is not loaded.
    pub fn set_light(&mut self, ty: LightType, x: i32, y: i32, z: i32, value: i32) {
        if !in_world(x, z) || !(0..256).contains(&y) {
            return;
        }
        let (blocks, has_sky) = (self.blocks, self.has_sky);
        if let Some(c) = self.chunks.chunk_mut(x >> 4, z >> 4) {
            c.set_light(
                blocks,
                has_sky,
                ty,
                (x & 15) as usize,
                y,
                (z & 15) as usize,
                value,
            );
        }
    }

    /// `canBlockSeeTheSky(x, y, z)`.
    #[must_use]
    pub fn can_block_see_the_sky(&self, x: i32, y: i32, z: i32) -> bool {
        self.chunk_at(x, z)
            .is_some_and(|c| c.can_see_sky((x & 15) as usize, y, (z & 15) as usize))
    }

    /// `getHeightValue(x, z)`: 0 when not loaded, 64 outside the world.
    #[must_use]
    pub fn height_value(&self, x: i32, z: i32) -> i32 {
        if !in_world(x, z) {
            return 64;
        }
        self.chunk_at(x, z)
            .map_or(0, |c| c.height((x & 15) as usize, (z & 15) as usize))
    }

    /// `getChunkHeightMapMinimum(x, z)`: 0 when not loaded, 64 outside the
    /// world.
    #[must_use]
    pub fn chunk_height_map_minimum(&self, x: i32, z: i32) -> i32 {
        if !in_world(x, z) {
            return 64;
        }
        self.chunk_at(x, z).map_or(0, Chunk::height_map_minimum)
    }

    /// `computeLightValue(x, y, z, type)`: the level the block should have
    /// given its own emission and its neighbours' saved light.
    #[must_use]
    pub fn compute_light_value(&self, x: i32, y: i32, z: i32, ty: LightType) -> i32 {
        if ty == LightType::Sky && self.can_block_see_the_sky(x, y, z) {
            return 15;
        }
        let fast = self.blocks.fast(self.block_id(x, y, z));
        let emitted = i32::from(fast.light_value);
        let mut light = if ty == LightType::Sky { 0 } else { emitted };
        let mut opacity = i32::from(fast.light_opacity);
        if opacity >= 15 && emitted > 0 {
            opacity = 1;
        }
        if opacity < 1 {
            opacity = 1;
        }
        if opacity >= 15 {
            return 0;
        }
        if light >= 14 {
            return light;
        }
        for (dx, dy, dz) in FACING {
            let n = self.saved_light(ty, x + dx, y + dy, z + dz) - opacity;
            if n > light {
                light = n;
            }
            if light >= 14 {
                return light;
            }
        }
        light
    }

    /// `updateLightByType(type, x, y, z)`: darkens what the old value lit
    /// (when it dropped), then re-lights outwards. Returns `false` when the
    /// chunks within 17 blocks are not all loaded.
    #[allow(clippy::too_many_lines)]
    pub fn update_light_by_type(&mut self, ty: LightType, x: i32, y: i32, z: i32) -> bool {
        if !self.do_chunks_near_chunk_exist(x, y, z, 17) {
            return false;
        }
        let origin = (x, y, z);
        let len = LIGHT_QUEUE_LEN;
        let mut read = 0usize;
        let mut write = 0usize;
        let saved = self.saved_light(ty, x, y, z);
        let computed = self.compute_light_value(x, y, z, ty);

        if computed > saved {
            self.queue.list[write] = 133_152;
            write += 1;
        } else if computed < saved {
            self.queue.list[write] = 133_152 | (saved << 18);
            write += 1;
            while read < write {
                let entry = self.queue.list[read];
                read += 1;
                let ex = (entry & 63) - 32 + x;
                let ey = ((entry >> 6) & 63) - 32 + y;
                let ez = ((entry >> 12) & 63) - 32 + z;
                let level = (entry >> 18) & 15;
                if self.saved_light(ty, ex, ey, ez) != level {
                    continue;
                }
                self.set_light(ty, ex, ey, ez, 0);
                if level <= 0 {
                    continue;
                }
                let dist = (ex - x).abs() + (ey - y).abs() + (ez - z).abs();
                if dist >= 17 {
                    continue;
                }
                for (dx, dy, dz) in FACING {
                    let (nx, ny, nz) = (ex + dx, ey + dy, ez + dz);
                    let opacity =
                        i32::from(self.blocks.fast(self.block_id(nx, ny, nz)).light_opacity).max(1);
                    let n = self.saved_light(ty, nx, ny, nz);
                    if n == level - opacity && write < len {
                        self.queue.list[write] =
                            pack(nx, ny, nz, origin) | ((level - opacity) << 18);
                        write += 1;
                    }
                }
            }
            read = 0;
        }

        while read < write {
            let entry = self.queue.list[read];
            read += 1;
            let ex = (entry & 63) - 32 + x;
            let ey = ((entry >> 6) & 63) - 32 + y;
            let ez = ((entry >> 12) & 63) - 32 + z;
            let old = self.saved_light(ty, ex, ey, ez);
            let new = self.compute_light_value(ex, ey, ez, ty);
            if new == old {
                continue;
            }
            self.set_light(ty, ex, ey, ez, new);
            if new <= old {
                continue;
            }
            let dist = (ex - x).abs() + (ey - y).abs() + (ez - z).abs();
            let room = write < len - 6;
            if dist < 17 && room {
                // -x, +x, -y, +y, -z, +z
                for (dx, dy, dz) in [
                    (-1, 0, 0),
                    (1, 0, 0),
                    (0, -1, 0),
                    (0, 1, 0),
                    (0, 0, -1),
                    (0, 0, 1),
                ] {
                    let (nx, ny, nz) = (ex + dx, ey + dy, ez + dz);
                    if self.saved_light(ty, nx, ny, nz) < new {
                        self.queue.list[write] = pack(nx, ny, nz, origin);
                        write += 1;
                    }
                }
            }
        }
        true
    }

    /// `updateAllLightTypes(x, y, z)` (`func_147451_t`): sky (when the world
    /// has sky), then block light.
    pub fn update_all_light_types(&mut self, x: i32, y: i32, z: i32) -> bool {
        let mut changed = false;
        if self.has_sky {
            changed |= self.update_light_by_type(LightType::Sky, x, y, z);
        }
        changed |= self.update_light_by_type(LightType::Block, x, y, z);
        changed
    }

    /// `markBlocksDirtyVertical(x, z, y1, y2)`: re-lights the sky light of a
    /// column span (the render-update half is client-only).
    pub fn mark_blocks_dirty_vertical(&mut self, x: i32, z: i32, y1: i32, y2: i32) {
        let (lo, hi) = if y1 > y2 { (y2, y1) } else { (y1, y2) };
        if self.has_sky {
            for y in lo..=hi {
                self.update_light_by_type(LightType::Sky, x, y, z);
            }
        }
    }

    /// `Chunk.relightBlock(x, y, z)` for chunk `(cx, cz)`: moves the column's
    /// height-map entry after a change at `y`, rewrites its vertical sky
    /// light and re-lights the neighbouring columns.
    pub fn relight_block(&mut self, cx: i32, cz: i32, x: usize, y: i32, z: usize) {
        let (blocks, has_sky) = (self.blocks, self.has_sky);
        // Vanilla callers pass y in 0..=256 (`y + 1` at the build limit).
        if x >= 16 || z >= 16 || !(0..=256).contains(&y) {
            return;
        }
        let index = (z << 4) | x;
        let Some(chunk) = self.chunks.chunk(cx, cz) else {
            return;
        };
        let old = chunk.height_map[index] & 255;
        let mut height = old.max(y);
        while height > 0 && chunk.light_opacity(blocks, x, height - 1, z) == 0 {
            height -= 1;
        }
        if height == old {
            return;
        }
        let (wx, wz) = (cx * 16 + x as i32, cz * 16 + z as i32);
        // The world re-lights the span before the height map moves.
        self.mark_blocks_dirty_vertical(wx, wz, height, old);
        let Some(chunk) = self.chunks.chunk_mut(cx, cz) else {
            return;
        };
        chunk.height_map[index] = height;
        if has_sky {
            let fill = if height < old {
                height..old
            } else {
                old..height
            };
            let value = if height < old { 15 } else { 0 };
            for yy in fill {
                if let Some(s) = chunk
                    .sections
                    .get_mut((yy >> 4) as usize)
                    .and_then(|s| s.as_deref_mut())
                {
                    s.set_sky_light(x, (yy & 15) as usize, z, value);
                }
            }
            let mut light = 15;
            let mut yy = height;
            while yy > 0 && light > 0 {
                yy -= 1;
                let opacity = chunk.light_opacity(blocks, x, yy, z).max(1);
                light = (light - opacity).max(0);
                if let Some(s) = chunk
                    .sections
                    .get_mut((yy >> 4) as usize)
                    .and_then(|s| s.as_deref_mut())
                {
                    s.set_sky_light(x, (yy & 15) as usize, z, light as u8);
                }
            }
        }
        let new = chunk.height_map[index];
        let (lo, hi) = if new < old { (new, old) } else { (old, new) };
        if new < chunk.height_map_minimum {
            chunk.height_map_minimum = new;
        }
        chunk.touch();
        if has_sky {
            for (nx, nz) in [
                (wx - 1, wz),
                (wx + 1, wz),
                (wx, wz - 1),
                (wx, wz + 1),
                (wx, wz),
            ] {
                self.update_skylight_neighbor_height(cx, cz, nx, nz, lo, hi);
            }
        }
        if let Some(chunk) = self.chunks.chunk_mut(cx, cz) {
            chunk.touch();
        }
    }

    /// `Chunk.updateSkylightNeighborHeight(x, z, lo, hi)` called by chunk
    /// `owner`, which is marked modified.
    fn update_skylight_neighbor_height(
        &mut self,
        ocx: i32,
        ocz: i32,
        x: i32,
        z: i32,
        lo: i32,
        hi: i32,
    ) {
        if hi > lo && self.do_chunks_near_chunk_exist(x, 0, z, 16) {
            for y in lo..hi {
                self.update_light_by_type(LightType::Sky, x, y, z);
            }
            if let Some(owner) = self.chunks.chunk_mut(ocx, ocz) {
                owner.modified = true;
            }
        }
    }

    /// `Chunk.checkSkylightNeighborHeight(x, z, height)`.
    fn check_skylight_neighbor_height(&mut self, ocx: i32, ocz: i32, x: i32, z: i32, height: i32) {
        let h = self.height_value(x, z);
        if h > height {
            self.update_skylight_neighbor_height(ocx, ocz, x, z, height, h + 1);
        } else if h < height {
            self.update_skylight_neighbor_height(ocx, ocz, x, z, h, height + 1);
        }
    }

    /// `Chunk.recheckGaps(false)`: re-lights around every column flagged by
    /// [`Chunk::propagate_skylight_occlusion`].
    pub fn recheck_gaps(&mut self, cx: i32, cz: i32) {
        if !self.do_chunks_near_chunk_exist(cx * 16 + 8, 0, cz * 16 + 8, 16) {
            return;
        }
        for x in 0..16usize {
            for z in 0..16usize {
                let Some(chunk) = self.chunks.chunk_mut(cx, cz) else {
                    return;
                };
                if !chunk.update_skylight_columns[x + z * 16] {
                    continue;
                }
                chunk.update_skylight_columns[x + z * 16] = false;
                let h = chunk.height(x, z);
                let (wx, wz) = (cx * 16 + x as i32, cz * 16 + z as i32);
                let mut min = self.chunk_height_map_minimum(wx - 1, wz);
                for (nx, nz) in [(wx + 1, wz), (wx, wz - 1), (wx, wz + 1)] {
                    min = min.min(self.chunk_height_map_minimum(nx, nz));
                }
                self.check_skylight_neighbor_height(cx, cz, wx, wz, min);
                for (nx, nz) in [(wx - 1, wz), (wx + 1, wz), (wx, wz - 1), (wx, wz + 1)] {
                    self.check_skylight_neighbor_height(cx, cz, nx, nz, h);
                }
            }
        }
        if let Some(chunk) = self.chunks.chunk_mut(cx, cz) {
            chunk.gap_lighting_updated = false;
        }
    }

    /// `Chunk.func_150804_b(false)`, the per-tick chunk update: the gap
    /// recheck, the ticked flag, and the first full light pass once the
    /// terrain is populated.
    pub fn tick_chunk(&mut self, cx: i32, cz: i32) {
        let has_sky = self.has_sky;
        let Some(chunk) = self.chunks.chunk(cx, cz) else {
            return;
        };
        if chunk.gap_lighting_updated && has_sky {
            self.recheck_gaps(cx, cz);
        }
        let Some(chunk) = self.chunks.chunk_mut(cx, cz) else {
            return;
        };
        chunk.ticked = true;
        if !chunk.light_populated && chunk.terrain_populated {
            self.populate_light(cx, cz);
        }
    }

    /// `Chunk.func_150809_p()`: marks the chunk populated and runs the full
    /// sky-light pass when the chunks west and north of it are loaded; on
    /// success the facing edges of the four neighbours are re-lit.
    ///
    /// The east and south neighbours are not covered by vanilla's existence
    /// check either; vanilla loads them on demand, this skips them when they
    /// are not loaded.
    pub fn populate_light(&mut self, cx: i32, cz: i32) {
        let Some(chunk) = self.chunks.chunk_mut(cx, cz) else {
            return;
        };
        chunk.terrain_populated = true;
        chunk.light_populated = true;
        if !self.has_sky {
            return;
        }
        if !self.check_chunks_exist(cx * 16 - 1, 0, cz * 16 - 1, cx * 16 + 1, 63, cz * 16 + 1) {
            if let Some(chunk) = self.chunks.chunk_mut(cx, cz) {
                chunk.light_populated = false;
            }
            return;
        }
        let mut lit = true;
        for x in 0..16 {
            for z in 0..16 {
                if !self.relight_column(cx, cz, x, z) {
                    lit = false;
                    // Vanilla breaks out of the inner loop only.
                    break;
                }
            }
        }
        if let Some(chunk) = self.chunks.chunk_mut(cx, cz) {
            chunk.light_populated = lit;
        }
        if lit {
            self.relight_edge(cx - 1, cz, 3);
            self.relight_edge(cx + 1, cz, 1);
            self.relight_edge(cx, cz - 1, 0);
            self.relight_edge(cx, cz + 1, 2);
        }
    }

    /// `Chunk.func_150801_a(side)`: re-lights one edge of a populated chunk
    /// (3 = east edge, 1 = west, 0 = south, 2 = north).
    fn relight_edge(&mut self, cx: i32, cz: i32, side: u8) {
        if !self
            .chunks
            .chunk(cx, cz)
            .is_some_and(|c| c.terrain_populated)
        {
            return;
        }
        for i in 0..16 {
            let (x, z) = match side {
                3 => (15, i),
                1 => (0, i),
                0 => (i, 15),
                2 => (i, 0),
                _ => return,
            };
            self.relight_column(cx, cz, x, z);
        }
    }

    /// `Chunk.func_150811_f(x, z)`: re-lights the air gaps under the first
    /// opaque block of a column, then every light source below. Returns
    /// `false` when an update could not run (chunks missing).
    fn relight_column(&mut self, cx: i32, cz: i32, x: usize, z: usize) -> bool {
        let blocks = self.blocks;
        let Some(chunk) = self.chunks.chunk(cx, cz) else {
            return true;
        };
        let (wx, wz) = (cx * 16 + x as i32, cz * 16 + z as i32);
        let mut y = chunk.top_filled_segment() + 16 - 1;
        let mut covered = false;
        let mut deep = false;
        while y > 63 || (y > 0 && !deep) {
            let opacity = self
                .chunks
                .chunk(cx, cz)
                .map_or(0, |c| c.light_opacity(blocks, x, y, z));
            if opacity == 255 && y < 63 {
                deep = true;
            }
            if !covered && opacity > 0 {
                covered = true;
            } else if covered && opacity == 0 && !self.update_all_light_types(wx, y, wz) {
                return false;
            }
            y -= 1;
        }
        while y > 0 {
            let emits = self
                .chunks
                .chunk(cx, cz)
                .is_some_and(|c| blocks.fast(c.block_id(x, y, z)).light_value > 0);
            if emits {
                self.update_all_light_types(wx, y, wz);
            }
            y -= 1;
        }
        true
    }

    /// `Chunk.enqueueRelightChecks()`: re-lights the next 8 of the chunk's
    /// 4096 column-section slices (air blocks, and the six neighbours that
    /// emit light), so that light becomes correct gradually over 512 ticks.
    ///
    /// A neighbour in a chunk that is not loaded reads as air (vanilla would
    /// load that chunk to look at the block).
    pub fn enqueue_relight_checks(&mut self, cx: i32, cz: i32) {
        let blocks = self.blocks;
        for _ in 0..8 {
            let Some(chunk) = self.chunks.chunk_mut(cx, cz) else {
                return;
            };
            if chunk.queued_light_checks >= 4096 {
                return;
            }
            let q = chunk.queued_light_checks;
            let section = (q % 16) as usize;
            let lx = (q / 16 % 16) as usize;
            let lz = (q / 256) as usize;
            chunk.queued_light_checks += 1;
            let (wx, wz) = ((cx << 4) + lx as i32, (cz << 4) + lz as i32);
            for ly in 0..16usize {
                let y = ((section as i32) << 4) + ly as i32;
                let check = match self
                    .chunks
                    .chunk(cx, cz)
                    .map(|c| c.sections[section].as_deref())
                {
                    None => return,
                    Some(None) => ly == 0 || ly == 15 || lx == 0 || lx == 15 || lz == 0 || lz == 15,
                    Some(Some(s)) => blocks.fast(s.block_id(lx, ly, lz)).is_air,
                };
                if !check {
                    continue;
                }
                for (nx, ny, nz) in [
                    (wx, y - 1, wz),
                    (wx, y + 1, wz),
                    (wx - 1, y, wz),
                    (wx + 1, y, wz),
                    (wx, y, wz - 1),
                    (wx, y, wz + 1),
                ] {
                    if self.light_value_at(nx, ny, nz) > 0 {
                        self.update_all_light_types(nx, ny, nz);
                    }
                }
                self.update_all_light_types(wx, y, wz);
            }
        }
    }
}

/// `WorldProvider.calculateCelestialAngle(worldTime, 1.0)`.
#[must_use]
pub fn celestial_angle(world_time: i64) -> f32 {
    let ticks = (world_time % 24000) as i32;
    let mut angle = (ticks as f32 + 1.0) / 24000.0 - 0.25;
    if angle < 0.0 {
        angle += 1.0;
    }
    if angle > 1.0 {
        angle -= 1.0;
    }
    let raw = angle;
    angle = 1.0 - (((f64::from(angle) * std::f64::consts::PI).cos() + 1.0) / 2.0) as f32;
    raw + (angle - raw) / 3.0
}

/// `World.getCelestialAngleRadians(1.0)`.
#[must_use]
pub fn celestial_angle_radians(world_time: i64) -> f32 {
    celestial_angle(world_time) * std::f32::consts::PI * 2.0
}

/// `World.calculateSkylightSubtracted(1.0)` at a world time (without rain
/// or thunder): 0 by day up to 11 at night.
#[must_use]
pub fn skylight_subtracted(world_time: i64) -> i32 {
    let angle = celestial_angle(world_time);
    let mut v = 1.0 - (mc_core::math::cos(angle * std::f32::consts::PI * 2.0) * 2.0 + 0.5);
    v = v.clamp(0.0, 1.0);
    v = 1.0 - v;
    // Rain and thunder strength are 0 (no weather).
    v = (f64::from(v) * (1.0 - 0.0 / 16.0)) as f32;
    v = (f64::from(v) * (1.0 - 0.0 / 16.0)) as f32;
    v = 1.0 - v;
    (v * 11.0) as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::lookup::RegistryLookup;

    struct One(Vec<Chunk>);

    impl ChunkMap for One {
        fn chunk(&self, x: i32, z: i32) -> Option<&Chunk> {
            self.0.iter().find(|c| c.x == x && c.z == z)
        }
        fn chunk_mut(&mut self, x: i32, z: i32) -> Option<&mut Chunk> {
            self.0.iter_mut().find(|c| c.x == x && c.z == z)
        }
    }

    fn grid(blocks: &BlockRegistry, has_sky: bool) -> One {
        let lookup = RegistryLookup(blocks);
        let mut chunks = Vec::new();
        for cx in -2..=2 {
            for cz in -2..=2 {
                let mut c = Chunk::new(cx, cz);
                for x in 0..16 {
                    for z in 0..16 {
                        c.set_block_raw(&lookup, has_sky, x, 0, z, 1, 0);
                    }
                }
                c.generate_skylight_map(blocks, has_sky);
                chunks.push(c);
            }
        }
        One(chunks)
    }

    #[test]
    fn torch_lights_and_unlights_without_sky() {
        let blocks = BlockRegistry::vanilla();
        let lookup = RegistryLookup(&blocks);
        let mut chunks = grid(&blocks, false);
        let mut queue = LightQueue::default();
        chunks
            .chunk_mut(0, 0)
            .unwrap()
            .set_block_raw(&lookup, false, 4, 1, 4, 50, 5);
        let mut light = Lighting::new(&mut chunks, &blocks, false, &mut queue);
        assert!(light.update_all_light_types(4, 1, 4));
        assert_eq!(light.saved_light(LightType::Block, 4, 1, 4), 14);
        assert_eq!(light.saved_light(LightType::Block, 5, 1, 4), 13);
        assert_eq!(
            light.saved_light(LightType::Block, 4, 1, -3),
            7,
            "across the chunk border"
        );
        assert_eq!(
            light.saved_light(LightType::Block, 4, 0, 4),
            0,
            "inside stone"
        );
        assert_eq!(
            light.saved_light(LightType::Sky, 5, 1, 4),
            0,
            "no sky light stored"
        );

        light
            .chunks
            .chunk_mut(0, 0)
            .unwrap()
            .set_block_raw(&lookup, false, 4, 1, 4, 0, 0);
        assert!(light.update_all_light_types(4, 1, 4));
        for (x, z) in [(4, 4), (5, 4), (4, -3), (10, 10)] {
            assert_eq!(light.saved_light(LightType::Block, x, 1, z), 0);
        }
    }

    #[test]
    fn unloaded_neighbourhood_blocks_updates() {
        let blocks = BlockRegistry::vanilla();
        let mut chunks = grid(&blocks, true);
        let mut queue = LightQueue::default();
        let mut light = Lighting::new(&mut chunks, &blocks, true, &mut queue);
        // 17 blocks west of x = -16 is chunk -3, which is not loaded.
        assert!(!light.update_all_light_types(-16, 5, 0));
        assert!(light.update_all_light_types(0, 5, 0));
        // Outside the loaded area the defaults apply.
        assert_eq!(light.saved_light(LightType::Sky, 1000, 5, 0), 15);
        assert_eq!(light.saved_light(LightType::Block, 1000, 5, 0), 0);
        assert_eq!(light.block_id(1000, 5, 0), 0);
        assert_eq!(light.height_value(1000, 0), 0);
        assert_eq!(light.height_value(40_000_000, 0), 64);
    }
}
