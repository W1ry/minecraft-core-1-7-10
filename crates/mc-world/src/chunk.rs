//! `Chunk`: a 16x256x16 column of sections with its height map, biomes and
//! the raw data the simulation does not model yet (entities, tile entities,
//! scheduled ticks), which is carried through load/save unchanged.

use mc_core::chunk::ChunkSection;
use mc_core::nbt::NbtCompound;

use crate::block::BlockRegistry;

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
    sections: Box<[Option<Box<ChunkSection>>; SECTIONS]>,
    biomes: Box<[u8; 256]>,
    height_map: Box<[i32; 256]>,
    precipitation_height: Box<[i32; 256]>,
    height_map_minimum: i32,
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
            terrain_populated: false,
            light_populated: false,
            inhabited_time: 0,
            modified: false,
            extras: ChunkExtras::default(),
        }
    }

    /// `getBlockStorageArray()`.
    #[must_use]
    pub fn sections(&self) -> &[Option<Box<ChunkSection>>; SECTIONS] {
        &self.sections
    }

    /// Mutable sections.
    pub fn sections_mut(&mut self) -> &mut [Option<Box<ChunkSection>>; SECTIONS] {
        &mut self.sections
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
        self.modified = true;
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
        self.modified = true;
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
