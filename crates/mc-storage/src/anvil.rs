//! `AnvilChunkLoader.writeChunkToNBT` / `readChunkFromNBT`: the `Level`
//! compound of a chunk record, as a plain data object ([`ChunkBlob`]).
//!
//! Entities, tile entities and scheduled ticks are kept as raw NBT so they
//! survive a load/save cycle untouched until the simulation models them.

use mc_core::chunk::{
    BlockLookup, ChunkSection, NibbleArray, SECTION_BLOCKS, SECTION_NIBBLE_BYTES,
};
use mc_core::nbt::{NbtCompound, NbtList, Tag, tag_id};

/// Sections in a column.
pub const SECTIONS: usize = 16;

/// A chunk column as stored on disk.
#[derive(Debug, Clone, PartialEq)]
pub struct ChunkBlob {
    /// `xPos`.
    pub x: i32,
    /// `zPos`.
    pub z: i32,
    /// `LastUpdate` (world total time when saved).
    pub last_update: i64,
    /// `HeightMap`; `None` when missing or not 256 entries (recompute it).
    pub height_map: Option<Box<[i32; 256]>>,
    /// `TerrainPopulated` (decorated).
    pub terrain_populated: bool,
    /// `LightPopulated`.
    pub light_populated: bool,
    /// `InhabitedTime`.
    pub inhabited_time: i64,
    /// `Sections` by `Y`.
    pub sections: Box<[Option<Box<ChunkSection>>; SECTIONS]>,
    /// `Biomes`; `None` when absent (vanilla keeps the all-`-1` default).
    pub biomes: Option<Box<[u8; 256]>>,
    /// `Entities`, untouched.
    pub entities: Vec<NbtCompound>,
    /// `TileEntities`, untouched.
    pub tile_entities: Vec<NbtCompound>,
    /// `TileTicks`, untouched (`None` = no tag).
    pub tile_ticks: Option<Vec<NbtCompound>>,
}

/// Why a chunk record could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChunkReadError {
    /// No `Level` compound ("is missing level data, skipping").
    #[error("Chunk file at {0},{1} is missing level data, skipping")]
    MissingLevel(i32, i32),
    /// No `Sections` list ("is missing block data, skipping").
    #[error("Chunk file at {0},{1} is missing block data, skipping")]
    MissingSections(i32, i32),
    /// A section is malformed (vanilla fails with an index exception later).
    #[error("Chunk file at {x},{z} has an invalid section: {reason}")]
    InvalidSection {
        /// Chunk x.
        x: i32,
        /// Chunk z.
        z: i32,
        /// What is wrong.
        reason: String,
    },
}

/// Result of [`ChunkBlob::from_nbt`].
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedChunk {
    /// The chunk, always positioned at the requested coordinates.
    pub blob: ChunkBlob,
    /// The record claimed other coordinates ("is in the wrong location; relocating").
    pub relocated_from: Option<(i32, i32)>,
}

fn compound_list(level: &NbtCompound, key: &str) -> Vec<NbtCompound> {
    level
        .get_list(key, tag_id::COMPOUND)
        .iter()
        .filter_map(|t| match t {
            Tag::Compound(c) => Some(c.clone()),
            _ => None,
        })
        .collect()
}

fn list_of(items: &[NbtCompound]) -> NbtList {
    let mut list = NbtList::default();
    for c in items {
        list.push(Tag::Compound(c.clone()));
    }
    list
}

fn nibbles(bytes: &[u8], what: &str, x: i32, z: i32) -> Result<NibbleArray, ChunkReadError> {
    if bytes.len() == SECTION_NIBBLE_BYTES {
        Ok(NibbleArray::from_bytes(bytes.to_vec(), 4))
    } else {
        Err(ChunkReadError::InvalidSection {
            x,
            z,
            reason: format!("{what} has {} bytes", bytes.len()),
        })
    }
}

impl ChunkBlob {
    /// An empty column at `(x, z)`.
    #[must_use]
    pub fn empty(x: i32, z: i32) -> Self {
        Self {
            x,
            z,
            last_update: 0,
            height_map: None,
            terrain_populated: false,
            light_populated: false,
            inhabited_time: 0,
            sections: Box::default(),
            biomes: None,
            entities: Vec::new(),
            tile_entities: Vec::new(),
            tile_ticks: None,
        }
    }

    /// `writeChunkToNBT`, wrapped in the root compound (`{Level: {...}}`).
    /// Without sky (`hasNoSky`), `SkyLight` is written as zeros.
    #[must_use]
    pub fn to_nbt(&self, has_sky: bool) -> NbtCompound {
        let mut level = NbtCompound::new();
        level.set_byte("V", 1);
        level.set_int("xPos", self.x);
        level.set_int("zPos", self.z);
        level.set_long("LastUpdate", self.last_update);
        level.set_int_array(
            "HeightMap",
            self.height_map
                .as_deref()
                .map_or_else(|| vec![0; 256], |h| h.to_vec()),
        );
        level.set_bool("TerrainPopulated", self.terrain_populated);
        level.set_bool("LightPopulated", self.light_populated);
        level.set_long("InhabitedTime", self.inhabited_time);
        let mut sections = NbtList::default();
        for section in self.sections.iter().flatten() {
            let mut s = NbtCompound::new();
            s.set_byte("Y", ((section.y_base() >> 4) & 255) as i8);
            s.set_byte_array("Blocks", section.blocks_lsb().to_vec());
            if let Some(add) = section.blocks_msb() {
                s.set_byte_array("Add", add.as_bytes().to_vec());
            }
            s.set_byte_array("Data", section.metadata_array().as_bytes().to_vec());
            s.set_byte_array(
                "BlockLight",
                section.block_light_array().as_bytes().to_vec(),
            );
            let sky = match (has_sky, section.sky_light_array()) {
                (true, Some(sky)) => sky.as_bytes().to_vec(),
                _ => vec![0; SECTION_NIBBLE_BYTES],
            };
            s.set_byte_array("SkyLight", sky);
            sections.push(Tag::Compound(s));
        }
        level.set_list("Sections", sections);
        level.set_byte_array(
            "Biomes",
            self.biomes
                .as_deref()
                .map_or_else(|| vec![0xFF; 256], |b| b.to_vec()),
        );
        level.set_list("Entities", list_of(&self.entities));
        level.set_list("TileEntities", list_of(&self.tile_entities));
        if let Some(ticks) = &self.tile_ticks {
            level.set_list("TileTicks", list_of(ticks));
        }
        let mut root = NbtCompound::new();
        root.set_compound("Level", level);
        root
    }

    /// `checkedReadChunkFromNBT` for the chunk expected at `(x, z)`.
    ///
    /// A record that claims other coordinates is relocated to `(x, z)`
    /// (vanilla tries to, but writes the corrected position into the wrong
    /// compound and keeps the bad one). Section reference counts are
    /// recomputed with `blocks` (`removeInvalidBlocks`).
    pub fn from_nbt(
        root: &NbtCompound,
        x: i32,
        z: i32,
        has_sky: bool,
        blocks: &dyn BlockLookup,
    ) -> Result<LoadedChunk, ChunkReadError> {
        if !root.has_key_of_type("Level", tag_id::COMPOUND) {
            return Err(ChunkReadError::MissingLevel(x, z));
        }
        let Ok(level) = root.get_compound("Level") else {
            return Err(ChunkReadError::MissingLevel(x, z));
        };
        if !level.has_key_of_type("Sections", tag_id::LIST) {
            return Err(ChunkReadError::MissingSections(x, z));
        }
        let (saved_x, saved_z) = (level.get_int("xPos"), level.get_int("zPos"));
        let relocated_from = ((saved_x, saved_z) != (x, z)).then_some((saved_x, saved_z));

        let height_map = level
            .get_int_array("HeightMap")
            .ok()
            .and_then(|h| <[i32; 256]>::try_from(h).ok())
            .map(Box::new);
        let mut sections: Box<[Option<Box<ChunkSection>>; SECTIONS]> = Box::default();
        for tag in level.get_list("Sections", tag_id::COMPOUND).iter() {
            let Tag::Compound(s) = tag else { continue };
            let bad = |reason: String| ChunkReadError::InvalidSection { x, z, reason };
            let y = s.get_byte("Y");
            let index = usize::try_from(y)
                .ok()
                .filter(|&i| i < SECTIONS)
                .ok_or_else(|| bad(format!("Y = {y}")))?;
            let lsb: Box<[u8; SECTION_BLOCKS]> = s
                .get_byte_array("Blocks")
                .ok()
                .and_then(|b| <[u8; SECTION_BLOCKS]>::try_from(b).ok())
                .map(Box::new)
                .ok_or_else(|| bad("Blocks is not 4096 bytes".into()))?;
            let add = if s.has_key_of_type("Add", tag_id::BYTE_ARRAY) {
                Some(nibbles(
                    s.get_byte_array("Add").unwrap_or_default(),
                    "Add",
                    x,
                    z,
                )?)
            } else {
                None
            };
            let data = nibbles(s.get_byte_array("Data").unwrap_or_default(), "Data", x, z)?;
            let block_light = nibbles(
                s.get_byte_array("BlockLight").unwrap_or_default(),
                "BlockLight",
                x,
                z,
            )?;
            let sky = if has_sky {
                Some(nibbles(
                    s.get_byte_array("SkyLight").unwrap_or_default(),
                    "SkyLight",
                    x,
                    z,
                )?)
            } else {
                None
            };
            let mut section =
                ChunkSection::from_arrays(i32::from(y) << 4, lsb, add, data, block_light, sky)
                    .ok_or_else(|| bad("nibble array length".into()))?;
            section.recalculate_ref_counts(blocks);
            sections[index] = Some(Box::new(section));
        }
        let biomes = if level.has_key_of_type("Biomes", tag_id::BYTE_ARRAY) {
            level
                .get_byte_array("Biomes")
                .ok()
                .and_then(|b| <[u8; 256]>::try_from(b).ok())
                .map(Box::new)
        } else {
            None
        };
        let blob = Self {
            x,
            z,
            last_update: level.get_long("LastUpdate"),
            height_map,
            terrain_populated: level.get_bool("TerrainPopulated"),
            light_populated: level.get_bool("LightPopulated"),
            inhabited_time: level.get_long("InhabitedTime"),
            sections,
            biomes,
            entities: compound_list(level, "Entities"),
            tile_entities: compound_list(level, "TileEntities"),
            tile_ticks: level
                .has_key_of_type("TileTicks", tag_id::LIST)
                .then(|| compound_list(level, "TileTicks")),
        };
        Ok(LoadedChunk {
            blob,
            relocated_from,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Ids;
    impl BlockLookup for Ids {
        fn is_air(&self, id: u16) -> bool {
            id == 0
        }
        fn ticks_randomly(&self, id: u16) -> bool {
            id == 2
        }
    }

    fn sample() -> ChunkBlob {
        let mut blob = ChunkBlob::empty(-3, 7);
        blob.last_update = 1234;
        blob.height_map = Some(Box::new([4; 256]));
        blob.terrain_populated = true;
        blob.light_populated = true;
        blob.inhabited_time = 99;
        let mut s = ChunkSection::new(16, true);
        s.set_block_id(1, 2, 3, 2, &Ids);
        s.set_block_id(4, 5, 6, 300, &Ids);
        s.set_metadata(1, 2, 3, 7);
        s.set_sky_light(0, 0, 0, 15);
        blob.sections[1] = Some(Box::new(s));
        blob.biomes = Some(Box::new([1; 256]));
        let mut e = NbtCompound::new();
        e.set_string("id", "Pig");
        blob.entities.push(e);
        blob.tile_ticks = Some(Vec::new());
        blob
    }

    #[test]
    fn round_trip() {
        let blob = sample();
        let nbt = blob.to_nbt(true);
        let level = nbt.get_compound("Level").unwrap();
        assert_eq!(level.get_byte("V"), 1);
        assert_eq!(level.get_list("Sections", tag_id::COMPOUND).len(), 1);
        let back = ChunkBlob::from_nbt(&nbt, -3, 7, true, &Ids).unwrap();
        assert_eq!(back.relocated_from, None);
        assert_eq!(back.blob, blob);
        let s = back.blob.sections[1].as_ref().unwrap();
        assert_eq!((s.block_ref_count(), s.tick_ref_count()), (2, 1));
        assert_eq!(s.block_id(4, 5, 6), 300);
    }

    #[test]
    fn no_sky_writes_zero_sky_light() {
        let nbt = sample().to_nbt(false);
        let level = nbt.get_compound("Level").unwrap();
        let section = level
            .get_list("Sections", tag_id::COMPOUND)
            .get_compound_at(0);
        assert!(
            section
                .get_byte_array("SkyLight")
                .unwrap()
                .iter()
                .all(|&b| b == 0)
        );
        let back = ChunkBlob::from_nbt(&nbt, -3, 7, false, &Ids).unwrap();
        assert!(
            back.blob.sections[1]
                .as_ref()
                .unwrap()
                .sky_light_array()
                .is_none()
        );
    }

    #[test]
    fn relocation_and_rejections() {
        let nbt = sample().to_nbt(true);
        let moved = ChunkBlob::from_nbt(&nbt, 10, 11, true, &Ids).unwrap();
        assert_eq!(moved.relocated_from, Some((-3, 7)));
        assert_eq!((moved.blob.x, moved.blob.z), (10, 11));

        assert_eq!(
            ChunkBlob::from_nbt(&NbtCompound::new(), 0, 0, true, &Ids),
            Err(ChunkReadError::MissingLevel(0, 0))
        );
        let mut no_sections = NbtCompound::new();
        no_sections.set_compound("Level", NbtCompound::new());
        assert_eq!(
            ChunkBlob::from_nbt(&no_sections, 0, 0, true, &Ids),
            Err(ChunkReadError::MissingSections(0, 0))
        );
        let mut bad = nbt.clone();
        if let Some(Tag::Compound(level)) = bad.get_mut("Level")
            && let Some(Tag::List(list)) = level.get_mut("Sections")
        {
            let mut s = list.get_compound_at(0).clone();
            s.set_byte("Y", 16);
            list.set(0, Tag::Compound(s));
        }
        assert!(matches!(
            ChunkBlob::from_nbt(&bad, -3, 7, true, &Ids),
            Err(ChunkReadError::InvalidSection { .. })
        ));
    }

    #[test]
    fn missing_optional_parts() {
        let mut level = NbtCompound::new();
        level.set_list("Sections", NbtList::default());
        let mut root = NbtCompound::new();
        root.set_compound("Level", level);
        let blob = ChunkBlob::from_nbt(&root, 0, 0, true, &Ids).unwrap().blob;
        assert!(blob.height_map.is_none() && blob.biomes.is_none() && blob.tile_ticks.is_none());
    }
}
