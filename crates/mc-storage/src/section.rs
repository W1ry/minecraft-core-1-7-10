//! `ExtendedBlockStorage`: one 16x16x16 chunk section.
//!
//! Index inside the section: `y << 8 | z << 4 | x`. Block ids are 12 bits:
//! the low 8 in `blocks_lsb`, the high 4 in the optional `Add` nibble array
//! (allocated on first id above 255). Block properties the reference counts
//! need (air, random ticking) come from a [`BlockLookup`] supplied by the
//! world layer, so this crate never depends on block implementations.

use crate::nibble::{NibbleArray, SECTION_NIBBLE_BYTES};

/// Bytes of block-id LSBs per section.
pub const SECTION_BLOCKS: usize = 4096;

/// The two block properties `ExtendedBlockStorage` reads.
pub trait BlockLookup {
    /// `Block.getBlockById(id) == Blocks.air`; unregistered ids resolve to
    /// air through the defaulted registry, so they must report `true`.
    fn is_air(&self, id: u16) -> bool;

    /// `getTickRandomly()`.
    fn ticks_randomly(&self, id: u16) -> bool;
}

/// A 16-block-tall slice of a chunk column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkSection {
    y_base: i32,
    block_ref_count: i32,
    tick_ref_count: i32,
    blocks_lsb: Box<[u8; SECTION_BLOCKS]>,
    blocks_msb: Option<NibbleArray>,
    metadata: NibbleArray,
    block_light: NibbleArray,
    sky_light: Option<NibbleArray>,
}

fn index(x: usize, y: usize, z: usize) -> usize {
    (y << 8) | (z << 4) | x
}

impl ChunkSection {
    /// `new ExtendedBlockStorage(yBase, hasSky)`: all air, no light.
    #[must_use]
    pub fn new(y_base: i32, has_sky: bool) -> Self {
        Self {
            y_base,
            block_ref_count: 0,
            tick_ref_count: 0,
            blocks_lsb: Box::new([0; SECTION_BLOCKS]),
            blocks_msb: None,
            metadata: NibbleArray::section(),
            block_light: NibbleArray::section(),
            sky_light: has_sky.then(NibbleArray::section),
        }
    }

    /// `getYLocation()`.
    #[must_use]
    pub fn y_base(&self) -> i32 {
        self.y_base
    }

    /// Block id at section-local coordinates (`getBlockByExtId` before the
    /// registry lookup).
    #[must_use]
    pub fn block_id(&self, x: usize, y: usize, z: usize) -> u16 {
        let mut id = u16::from(self.blocks_lsb[index(x, y, z)]);
        if let Some(msb) = &self.blocks_msb {
            id |= u16::from(msb.get(x, y, z)) << 8;
        }
        id
    }

    /// `setExtBlockID`: updates the reference counts and the `Add` array.
    pub fn set_block_id(
        &mut self,
        x: usize,
        y: usize,
        z: usize,
        id: u16,
        blocks: &dyn BlockLookup,
    ) {
        let old = self.block_id(x, y, z);
        if !blocks.is_air(old) {
            self.block_ref_count -= 1;
            if blocks.ticks_randomly(old) {
                self.tick_ref_count -= 1;
            }
        }
        if !blocks.is_air(id) {
            self.block_ref_count += 1;
            if blocks.ticks_randomly(id) {
                self.tick_ref_count += 1;
            }
        }
        self.blocks_lsb[index(x, y, z)] = (id & 0xFF) as u8;
        if id > 255 {
            self.blocks_msb
                .get_or_insert_with(NibbleArray::section)
                .set(x, y, z, ((id & 0xF00) >> 8) as u8);
        } else if let Some(msb) = &mut self.blocks_msb {
            msb.set(x, y, z, 0);
        }
    }

    /// `getExtBlockMetadata`.
    #[must_use]
    pub fn metadata(&self, x: usize, y: usize, z: usize) -> u8 {
        self.metadata.get(x, y, z)
    }

    /// `setExtBlockMetadata`.
    pub fn set_metadata(&mut self, x: usize, y: usize, z: usize, value: u8) {
        self.metadata.set(x, y, z, value);
    }

    /// `getExtBlocklightValue`.
    #[must_use]
    pub fn block_light(&self, x: usize, y: usize, z: usize) -> u8 {
        self.block_light.get(x, y, z)
    }

    /// `setExtBlocklightValue`.
    pub fn set_block_light(&mut self, x: usize, y: usize, z: usize, value: u8) {
        self.block_light.set(x, y, z, value);
    }

    /// `getExtSkylightValue`; `None` in dimensions without sky (vanilla
    /// would throw a `NullPointerException`).
    #[must_use]
    pub fn sky_light(&self, x: usize, y: usize, z: usize) -> Option<u8> {
        self.sky_light.as_ref().map(|s| s.get(x, y, z))
    }

    /// `setExtSkylightValue`; ignored without a sky array.
    pub fn set_sky_light(&mut self, x: usize, y: usize, z: usize, value: u8) {
        if let Some(s) = &mut self.sky_light {
            s.set(x, y, z, value);
        }
    }

    /// `isEmpty()`: no non-air blocks.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.block_ref_count == 0
    }

    /// `getNeedsRandomTick()`.
    #[must_use]
    pub fn needs_random_tick(&self) -> bool {
        self.tick_ref_count > 0
    }

    /// Non-air block count.
    #[must_use]
    pub fn block_ref_count(&self) -> i32 {
        self.block_ref_count
    }

    /// Randomly ticking block count.
    #[must_use]
    pub fn tick_ref_count(&self) -> i32 {
        self.tick_ref_count
    }

    /// `removeInvalidBlocks()`: recomputes both counts (after loading raw arrays).
    pub fn recalculate_ref_counts(&mut self, blocks: &dyn BlockLookup) {
        self.block_ref_count = 0;
        self.tick_ref_count = 0;
        for y in 0..16 {
            for z in 0..16 {
                for x in 0..16 {
                    let id = self.block_id(x, y, z);
                    if !blocks.is_air(id) {
                        self.block_ref_count += 1;
                        if blocks.ticks_randomly(id) {
                            self.tick_ref_count += 1;
                        }
                    }
                }
            }
        }
    }

    /// `getBlockLSBArray()`.
    #[must_use]
    pub fn blocks_lsb(&self) -> &[u8; SECTION_BLOCKS] {
        &self.blocks_lsb
    }

    /// `getBlockMSBArray()` (`Add`).
    #[must_use]
    pub fn blocks_msb(&self) -> Option<&NibbleArray> {
        self.blocks_msb.as_ref()
    }

    /// `getMetadataArray()`.
    #[must_use]
    pub fn metadata_array(&self) -> &NibbleArray {
        &self.metadata
    }

    /// `getBlocklightArray()`.
    #[must_use]
    pub fn block_light_array(&self) -> &NibbleArray {
        &self.block_light
    }

    /// `getSkylightArray()`.
    #[must_use]
    pub fn sky_light_array(&self) -> Option<&NibbleArray> {
        self.sky_light.as_ref()
    }

    /// Mutable light arrays for the lighting engine.
    pub fn light_arrays_mut(&mut self) -> (&mut NibbleArray, Option<&mut NibbleArray>) {
        (&mut self.block_light, self.sky_light.as_mut())
    }

    /// Rebuilds a section from saved arrays (`AnvilChunkLoader.readChunkFromNBT`).
    /// Reference counts start at zero; call [`Self::recalculate_ref_counts`].
    ///
    /// Returns `None` if a nibble array is not 2048 bytes (corrupt save data).
    #[must_use]
    pub fn from_arrays(
        y_base: i32,
        blocks_lsb: Box<[u8; SECTION_BLOCKS]>,
        blocks_msb: Option<NibbleArray>,
        metadata: NibbleArray,
        block_light: NibbleArray,
        sky_light: Option<NibbleArray>,
    ) -> Option<Self> {
        let ok = |n: &NibbleArray| n.as_bytes().len() == SECTION_NIBBLE_BYTES;
        if !ok(&metadata)
            || !ok(&block_light)
            || !blocks_msb.as_ref().is_none_or(ok)
            || !sky_light.as_ref().is_none_or(ok)
        {
            return None;
        }
        Some(Self {
            y_base,
            block_ref_count: 0,
            tick_ref_count: 0,
            blocks_lsb,
            blocks_msb,
            metadata,
            block_light,
            sky_light,
        })
    }

    /// `clearMSBArray()`.
    pub fn clear_msb(&mut self) {
        self.blocks_msb = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0 = air, 2 (grass) ticks randomly, everything else is solid.
    struct Lookup;
    impl BlockLookup for Lookup {
        fn is_air(&self, id: u16) -> bool {
            id == 0
        }
        fn ticks_randomly(&self, id: u16) -> bool {
            id == 2
        }
    }

    #[test]
    fn ref_counts_track_changes() {
        let mut s = ChunkSection::new(0, true);
        assert!(s.is_empty());
        s.set_block_id(0, 0, 0, 1, &Lookup);
        s.set_block_id(1, 0, 0, 2, &Lookup);
        assert_eq!((s.block_ref_count(), s.tick_ref_count()), (2, 1));
        s.set_block_id(1, 0, 0, 0, &Lookup);
        assert_eq!((s.block_ref_count(), s.tick_ref_count()), (1, 0));
        let mut copy = s.clone();
        copy.recalculate_ref_counts(&Lookup);
        assert_eq!(copy, s);
    }

    #[test]
    fn from_arrays_rejects_short_nibbles() {
        let short = NibbleArray::from_bytes(vec![0; 10], 4);
        let lsb = Box::new([0; SECTION_BLOCKS]);
        let bad =
            ChunkSection::from_arrays(0, lsb.clone(), None, short, NibbleArray::section(), None);
        assert!(bad.is_none());
        let good = ChunkSection::from_arrays(
            0,
            lsb,
            None,
            NibbleArray::section(),
            NibbleArray::section(),
            None,
        );
        assert!(good.is_some());
    }

    #[test]
    fn add_array_holds_high_bits() {
        let mut s = ChunkSection::new(16, false);
        assert!(s.blocks_msb().is_none());
        s.set_block_id(3, 4, 5, 0xABC, &Lookup);
        assert_eq!(s.block_id(3, 4, 5), 0xABC);
        assert_eq!(s.blocks_lsb()[(4 << 8) | (5 << 4) | 3], 0xBC);
        s.set_block_id(3, 4, 5, 7, &Lookup);
        assert_eq!(s.block_id(3, 4, 5), 7);
        assert!(
            s.blocks_msb().is_some(),
            "the Add array is kept once allocated"
        );
        assert_eq!(s.sky_light(0, 0, 0), None);
    }
}
