//! `Chunk`: a 16x256x16 column of sections with its height map, biomes and
//! the raw data the simulation does not model yet (entities, tile entities,
//! scheduled ticks), which is carried through load/save unchanged.

use mc_core::chunk::{BlockLookup, ChunkSection};
use mc_core::nbt::NbtCompound;

use crate::block::BlockRegistry;
use crate::light::LightType;

/// Sections per column.
pub const SECTIONS: usize = 16;

/// Data kept as NBT until the simulation models it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChunkExtras {
    /// `Entities`.
    pub entities: Vec<NbtCompound>,
    /// `TileEntities`.
    pub tile_entities: Vec<NbtCompound>,
    /// `TileTicks` (`None` = no tag).
    pub tile_ticks: Option<Vec<NbtCompound>>,
}

/// A chunk column.
#[derive(Debug, Clone)]
pub struct Chunk {
    /// Chunk x.
    pub x: i32,
    /// Chunk z.
    pub z: i32,
    pub(crate) sections: Box<[Option<Box<ChunkSection>>; SECTIONS]>,
    biomes: Box<[u8; 256]>,
    pub(crate) height_map: Box<[i32; 256]>,
    pub(crate) precipitation_height: Box<[i32; 256]>,
    pub(crate) height_map_minimum: i32,
    /// `updateSkylightColumns` (index `x + z * 16`): columns whose height
    /// changed and whose neighbours' sky light needs rechecking.
    pub(crate) update_skylight_columns: Box<[bool; 256]>,
    /// `isGapLightingUpdated`: some column above is flagged.
    pub(crate) gap_lighting_updated: bool,
    /// `queuedLightChecks`: progress of the gradual relight (0..4096;
    /// starts finished).
    pub(crate) queued_light_checks: i32,
    /// `field_150815_m`: ticked at least once by the world.
    pub ticked: bool,
    /// Bumped on every block or light change (not saved); lets caches of
    /// derived data (the network payload) notice changes.
    revision: u64,
    /// `isTerrainPopulated`.
    pub terrain_populated: bool,
    /// `isLightPopulated`.
    pub light_populated: bool,
    /// `inhabitedTime`.
    pub inhabited_time: i64,
    /// `isModified`: needs saving.
    pub modified: bool,
    /// Unmodelled data.
    pub extras: ChunkExtras,
    /// `TileEntityPiston`s, by [`crate::tile::local_key`].
    pub pistons: rustc_hash::FxHashMap<u16, crate::tile::PistonTile>,
    /// `TileEntityChest`s, by [`crate::tile::local_key`].
    pub chests: rustc_hash::FxHashMap<u16, crate::tile::ChestTile>,
    /// `TileEntityFurnace`s, by [`crate::tile::local_key`].
    pub furnaces: rustc_hash::FxHashMap<u16, crate::tile::FurnaceTile>,
    /// `TileEntityBrewingStand`s, by [`crate::tile::local_key`].
    pub brewing_stands: rustc_hash::FxHashMap<u16, crate::tile::BrewingStandTile>,
    /// `TileEntityComparator`s, by [`crate::tile::local_key`].
    pub comparators: rustc_hash::FxHashMap<u16, crate::tile::ComparatorTile>,
    /// `TileEntityDaylightDetector`s, by [`crate::tile::local_key`].
    pub daylight_detectors: rustc_hash::FxHashMap<u16, crate::tile::DaylightDetectorTile>,
    /// `TileEntityNote`s, by [`crate::tile::local_key`].
    pub notes: rustc_hash::FxHashMap<u16, crate::tile::NoteTile>,
    /// `TileEntityFlowerPot`s, by [`crate::tile::local_key`].
    pub flower_pots: rustc_hash::FxHashMap<u16, crate::tile::FlowerPotTile>,
    /// `TileEntitySign`s, by [`crate::tile::local_key`].
    pub signs: rustc_hash::FxHashMap<u16, crate::tile::SignTile>,
    /// `TileEntityJukebox`es, by [`crate::tile::local_key`].
    pub jukeboxes: rustc_hash::FxHashMap<u16, crate::tile::JukeboxTile>,
    /// `TileEntityEnchantmentTable`s, by [`crate::tile::local_key`].
    pub enchant_tables: rustc_hash::FxHashMap<u16, crate::tile::EnchantTableTile>,
    /// `TileEntityEnderChest`s, by [`crate::tile::local_key`].
    pub ender_chests: rustc_hash::FxHashMap<u16, crate::tile::EnderChestTile>,
    /// `TileEntityDispenser`s and `TileEntityDropper`s, by
    /// [`crate::tile::local_key`].
    pub dispensers: rustc_hash::FxHashMap<u16, crate::tile::DispenserTile>,
}

impl Chunk {
    /// `new Chunk(world, x, z)`: no sections, biomes `-1`, unknown
    /// precipitation heights (`-999`).
    #[must_use]
    pub fn new(x: i32, z: i32) -> Self {
        Self {
            x,
            z,
            sections: Box::default(),
            biomes: Box::new([0xFF; 256]),
            height_map: Box::new([0; 256]),
            precipitation_height: Box::new([-999; 256]),
            height_map_minimum: 0,
            update_skylight_columns: Box::new([false; 256]),
            gap_lighting_updated: false,
            // Only the Nether generator resets it, so overworld chunks never
            // run the gradual relight.
            queued_light_checks: 4096,
            ticked: false,
            revision: 0,
            terrain_populated: false,
            light_populated: false,
            inhabited_time: 0,
            modified: false,
            extras: ChunkExtras::default(),
            pistons: rustc_hash::FxHashMap::default(),
            chests: rustc_hash::FxHashMap::default(),
            furnaces: rustc_hash::FxHashMap::default(),
            brewing_stands: rustc_hash::FxHashMap::default(),
            comparators: rustc_hash::FxHashMap::default(),
            daylight_detectors: rustc_hash::FxHashMap::default(),
            notes: rustc_hash::FxHashMap::default(),
            flower_pots: rustc_hash::FxHashMap::default(),
            signs: rustc_hash::FxHashMap::default(),
            jukeboxes: rustc_hash::FxHashMap::default(),
            enchant_tables: rustc_hash::FxHashMap::default(),
            ender_chests: rustc_hash::FxHashMap::default(),
            dispensers: rustc_hash::FxHashMap::default(),
        }
    }

    /// Change counter (see the field); never persisted.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Records a block or light change: `isModified` and a new revision.
    pub(crate) fn touch(&mut self) {
        self.modified = true;
        self.revision = self.revision.wrapping_add(1);
    }

    /// `isGapLightingUpdated`.
    #[must_use]
    pub fn gap_lighting_updated(&self) -> bool {
        self.gap_lighting_updated
    }

    /// `queuedLightChecks`.
    #[must_use]
    pub fn queued_light_checks(&self) -> i32 {
        self.queued_light_checks
    }

    /// `resetRelightChecks()`: restarts the gradual relight
    /// ([`crate::Lighting::enqueue_relight_checks`]).
    pub fn reset_relight_checks(&mut self) {
        self.queued_light_checks = 0;
    }

    /// `updateSkylightColumns` (index `x + z * 16`).
    #[must_use]
    pub fn update_skylight_columns(&self) -> &[bool; 256] {
        &self.update_skylight_columns
    }

    /// `func_150802_k`: the chunk has been ticked, populated and lit, so
    /// vanilla would send it to players.
    #[must_use]
    pub fn is_ready_to_send(&self) -> bool {
        self.ticked && self.terrain_populated && self.light_populated
    }

    /// `getBlockStorageArray()`.
    #[must_use]
    pub fn sections(&self) -> &[Option<Box<ChunkSection>>; SECTIONS] {
        &self.sections
    }

    /// Mutable sections (counts as a change).
    pub fn sections_mut(&mut self) -> &mut [Option<Box<ChunkSection>>; SECTIONS] {
        self.revision = self.revision.wrapping_add(1);
        &mut self.sections
    }

    /// Writes a block straight into its section, creating the section when
    /// needed (`ExtendedBlockStorage.func_150818_a` + `setExtBlockMetadata`),
    /// without touching height map or light. Generators use this before
    /// `generate_skylight_map`.
    #[allow(clippy::too_many_arguments)]
    pub fn set_block_raw(
        &mut self,
        lookup: &dyn BlockLookup,
        has_sky: bool,
        x: usize,
        y: i32,
        z: usize,
        id: u16,
        metadata: u8,
    ) {
        let Ok(yu) = usize::try_from(y) else { return };
        let Some(slot) = self.sections.get_mut(yu >> 4) else {
            return;
        };
        let section =
            slot.get_or_insert_with(|| Box::new(ChunkSection::new((yu as i32 >> 4) << 4, has_sky)));
        section.set_block_id(x, yu & 15, z, id, lookup);
        section.set_metadata(x, yu & 15, z, metadata);
        self.revision = self.revision.wrapping_add(1);
    }

    /// Replaces all sections (`setStorageArrays`).
    pub fn set_sections(&mut self, sections: Box<[Option<Box<ChunkSection>>; SECTIONS]>) {
        self.sections = sections;
    }

    /// `getBiomeArray()`.
    #[must_use]
    pub fn biomes(&self) -> &[u8; 256] {
        &self.biomes
    }

    /// Mutable biomes.
    pub fn biomes_mut(&mut self) -> &mut [u8; 256] {
        &mut self.biomes
    }

    /// `heightMap` (index `z << 4 | x`).
    #[must_use]
    pub fn height_map(&self) -> &[i32; 256] {
        &self.height_map
    }

    /// Replaces the height map (loading).
    pub fn set_height_map(&mut self, height_map: Box<[i32; 256]>) {
        self.height_map = height_map;
    }

    /// `getHeightValue(x, z)`.
    #[must_use]
    pub fn height(&self, x: usize, z: usize) -> i32 {
        self.height_map[(z << 4) | x]
    }

    /// Lowest height-map value after the last recompute.
    #[must_use]
    pub fn height_map_minimum(&self) -> i32 {
        self.height_map_minimum
    }

    /// `getTopFilledSegment()`: `yBase` of the highest non-null section.
    #[must_use]
    pub fn top_filled_segment(&self) -> i32 {
        self.sections
            .iter()
            .rev()
            .flatten()
            .next()
            .map_or(0, |s| s.y_base())
    }

    /// Block id at chunk-local coordinates (air outside the column).
    #[must_use]
    pub fn block_id(&self, x: usize, y: i32, z: usize) -> u16 {
        let Ok(y) = usize::try_from(y) else { return 0 };
        match self.sections.get(y >> 4) {
            Some(Some(s)) => s.block_id(x, y & 15, z),
            _ => 0,
        }
    }

    /// `getBlockMetadata`.
    #[must_use]
    pub fn metadata(&self, x: usize, y: i32, z: usize) -> u8 {
        let Ok(y) = usize::try_from(y) else { return 0 };
        match self.sections.get(y >> 4) {
            Some(Some(s)) => s.metadata(x, y & 15, z),
            _ => 0,
        }
    }

    /// `func_150808_b`: light opacity of the block at a position.
    #[must_use]
    pub fn light_opacity(&self, blocks: &BlockRegistry, x: usize, y: i32, z: usize) -> i32 {
        i32::from(blocks.fast(self.block_id(x, y, z)).light_opacity)
    }

    /// Scans one column down from the top filled segment for the first
    /// block with non-zero opacity; `None` when it reaches y = 0 (the
    /// height-map entry is then left unchanged, as in vanilla).
    fn column_height(&self, blocks: &BlockRegistry, x: usize, z: usize, top: i32) -> Option<i32> {
        let mut y = top + 16 - 1;
        while y > 0 {
            if self.light_opacity(blocks, x, y - 1, z) == 0 {
                y -= 1;
                continue;
            }
            return Some(y);
        }
        None
    }

    /// `generateHeightMap()`.
    pub fn generate_height_map(&mut self, blocks: &BlockRegistry) {
        let top = self.top_filled_segment();
        self.height_map_minimum = i32::MAX;
        for x in 0..16 {
            for z in 0..16 {
                self.precipitation_height[x + (z << 4)] = -999;
                if let Some(h) = self.column_height(blocks, x, z, top) {
                    self.height_map[(z << 4) | x] = h;
                    self.height_map_minimum = self.height_map_minimum.min(h);
                }
            }
        }
        self.touch();
    }

    /// `generateSkylightMap()`: the height map plus the vertical sky-light
    /// pass of every column (horizontal spreading is the lighting engine's job).
    pub fn generate_skylight_map(&mut self, blocks: &BlockRegistry, has_sky: bool) {
        let top = self.top_filled_segment();
        self.height_map_minimum = i32::MAX;
        for x in 0..16 {
            for z in 0..16 {
                self.precipitation_height[x + (z << 4)] = -999;
                if let Some(h) = self.column_height(blocks, x, z, top) {
                    self.height_map[(z << 4) | x] = h;
                    self.height_map_minimum = self.height_map_minimum.min(h);
                }
                if !has_sky {
                    continue;
                }
                let mut light = 15;
                let mut y = top + 16 - 1;
                loop {
                    let mut opacity = self.light_opacity(blocks, x, y, z);
                    if opacity == 0 && light != 15 {
                        opacity = 1;
                    }
                    light -= opacity;
                    if light > 0
                        && let Some(Some(section)) = usize::try_from(y >> 4)
                            .ok()
                            .and_then(|i| self.sections.get_mut(i))
                    {
                        section.set_sky_light(x, (y & 15) as usize, z, light as u8);
                    }
                    y -= 1;
                    if !(y > 0 && light > 0) {
                        break;
                    }
                }
            }
        }
        self.touch();
    }

    /// `canBlockSeeTheSky(x, y, z)`: at or above the height-map entry.
    #[must_use]
    pub fn can_see_sky(&self, x: usize, y: i32, z: usize) -> bool {
        y >= self.height_map[(z << 4) | x]
    }

    /// `getSavedLightValue(type, x, y, z)` for `y` in `0..256`. A missing
    /// section reads as the type's default where the sky is visible and 0
    /// elsewhere (even without sky, as in vanilla).
    #[must_use]
    pub fn saved_light(&self, ty: LightType, has_sky: bool, x: usize, y: i32, z: usize) -> i32 {
        let Ok(yu) = usize::try_from(y) else { return 0 };
        match self.sections.get(yu >> 4) {
            Some(Some(s)) => match ty {
                LightType::Sky if !has_sky => 0,
                LightType::Sky => i32::from(s.sky_light(x, yu & 15, z).unwrap_or(0)),
                LightType::Block => i32::from(s.block_light(x, yu & 15, z)),
            },
            _ => {
                if self.can_see_sky(x, y, z) {
                    ty.default_value()
                } else {
                    0
                }
            }
        }
    }

    /// `setLightValue(type, x, y, z, value)` for `y` in `0..256`. A missing
    /// section is created and the whole sky-light map regenerated first.
    #[allow(clippy::too_many_arguments)]
    pub fn set_light(
        &mut self,
        blocks: &BlockRegistry,
        has_sky: bool,
        ty: LightType,
        x: usize,
        y: i32,
        z: usize,
        value: i32,
    ) {
        let Ok(yu) = usize::try_from(y) else { return };
        let i = yu >> 4;
        if i >= SECTIONS {
            return;
        }
        if self.sections[i].is_none() {
            self.sections[i] = Some(Box::new(ChunkSection::new((i as i32) << 4, has_sky)));
            self.generate_skylight_map(blocks, has_sky);
        }
        self.touch();
        if let Some(s) = self.sections[i].as_deref_mut() {
            let v = (value & 15) as u8;
            match ty {
                LightType::Sky => {
                    if has_sky {
                        s.set_sky_light(x, yu & 15, z, v);
                    }
                }
                LightType::Block => s.set_block_light(x, yu & 15, z, v),
            }
        }
    }

    /// `getBlockLightValue(x, y, z, skylightSubtracted)`: the brighter of
    /// block light and sky light minus `subtracted`.
    #[must_use]
    pub fn block_light_value(
        &self,
        has_sky: bool,
        x: usize,
        y: i32,
        z: usize,
        subtracted: i32,
    ) -> i32 {
        let Ok(yu) = usize::try_from(y) else { return 0 };
        match self.sections.get(yu >> 4) {
            Some(Some(s)) => {
                let sky = if has_sky {
                    i32::from(s.sky_light(x, yu & 15, z).unwrap_or(0))
                } else {
                    0
                };
                (sky - subtracted).max(i32::from(s.block_light(x, yu & 15, z)))
            }
            _ => {
                let full = LightType::Sky.default_value();
                if has_sky && subtracted < full {
                    full - subtracted
                } else {
                    0
                }
            }
        }
    }

    /// `propagateSkylightOcclusion(x, z)`: flags the column for the gap
    /// recheck on the next chunk tick.
    pub fn propagate_skylight_occlusion(&mut self, x: usize, z: usize) {
        self.update_skylight_columns[x + z * 16] = true;
        self.gap_lighting_updated = true;
    }

    /// `getPrecipitationHeight(x, z)`: first y above a block that blocks
    /// movement or is liquid (cached until the height map is recomputed).
    pub fn precipitation_height(&mut self, blocks: &BlockRegistry, x: usize, z: usize) -> i32 {
        let i = x | (z << 4);
        if self.precipitation_height[i] == -999 {
            let mut y = self.top_filled_segment() + 15;
            let mut found = -1;
            while y > 0 && found == -1 {
                let fast = blocks.fast(self.block_id(x, y, z));
                if !fast.blocks_movement && !fast.is_liquid {
                    y -= 1;
                } else {
                    found = y + 1;
                }
            }
            self.precipitation_height[i] = found;
        }
        self.precipitation_height[i]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::BlockRegistry;
    use crate::block::lookup::RegistryLookup;

    #[test]
    fn height_map_and_skylight_over_a_platform() {
        let blocks = BlockRegistry::vanilla();
        let lookup = RegistryLookup(&blocks);
        let mut chunk = Chunk::new(0, 0);
        let mut section = ChunkSection::new(0, true);
        for x in 0..16 {
            for z in 0..16 {
                section.set_block_id(x, 3, z, 1, &lookup);
            }
        }
        // A glass block (opacity 0) and a leaf block (opacity 1) above stone.
        section.set_block_id(5, 6, 5, 20, &lookup);
        section.set_block_id(7, 6, 7, 18, &lookup);
        chunk.sections_mut()[0] = Some(Box::new(section));
        chunk.generate_skylight_map(&blocks, true);

        assert_eq!(chunk.height(0, 0), 4, "first air above stone");
        assert_eq!(chunk.height(5, 5), 4, "glass does not block the height map");
        assert_eq!(chunk.height(7, 7), 7, "leaves do");
        let s = chunk.sections()[0].as_ref().unwrap();
        assert_eq!(s.sky_light(0, 15, 0), Some(15));
        assert_eq!(s.sky_light(0, 4, 0), Some(15));
        assert_eq!(s.sky_light(0, 3, 0), Some(0), "inside stone");
        assert_eq!(s.sky_light(7, 5, 7), Some(13), "below leaves: 15 - 1 - 1");
        assert_eq!(chunk.precipitation_height(&blocks, 0, 0), 4);
        assert_eq!(chunk.top_filled_segment(), 0);
        assert!(chunk.modified);
    }
}
