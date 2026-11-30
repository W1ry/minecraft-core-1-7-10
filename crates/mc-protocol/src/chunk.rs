//! Chunk payload layout and zlib compression for `S21PacketChunkData` and
//! `S26PacketMapChunkBulk` (`S21PacketChunkData.func_149269_a`).
//!
//! Uncompressed layout, for every included section in ascending `y` order:
//! all block-id LSB arrays (4096 B each), then all metadata nibbles, then all
//! block-light nibbles, then (only when the dimension has sky) all sky-light
//! nibbles, then the `Add` MSB nibbles of the sections that have one, then the
//! 256 biome bytes when the packet is ground-up continuous. Callers own the
//! chunk storage and decide which sections are included (vanilla skips `null`
//! sections, sections outside the requested mask and, for full chunks, empty
//! sections); this module only serialises what it is given.

use std::io::{Read, Write};

use bytes::Bytes;
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;

use crate::error::ProtocolError;

/// Number of vertical sections in a chunk column.
pub const SECTIONS: usize = 16;
/// Block-id LSB bytes per section.
pub const BLOCKS_LEN: usize = 4096;
/// Nibble-array bytes per section.
pub const NIBBLE_LEN: usize = 2048;
/// Biome bytes per column.
pub const BIOMES_LEN: usize = 256;
/// `S21PacketChunkData.func_149275_c()`: per-chunk inflate buffer size.
pub const MAX_CHUNK_PAYLOAD: usize = 196_864;

/// Borrowed view of one section's arrays.
#[derive(Debug, Clone, Copy)]
pub struct SectionView<'a> {
    /// `getBlockLSBArray()`.
    pub blocks: &'a [u8; BLOCKS_LEN],
    /// `getMetadataArray().data`.
    pub metadata: &'a [u8; NIBBLE_LEN],
    /// `getBlocklightArray().data`.
    pub block_light: &'a [u8; NIBBLE_LEN],
    /// `getSkylightArray().data` (ignored when sky light is not sent).
    pub sky_light: &'a [u8; NIBBLE_LEN],
    /// `getBlockMSBArray().data`, present only for sections with block ids > 255.
    pub add: Option<&'a [u8; NIBBLE_LEN]>,
}

/// `S21PacketChunkData.Extracted`: the uncompressed payload and its masks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedChunk {
    /// Uncompressed payload.
    pub data: Vec<u8>,
    /// `primaryBitMask`: sections included.
    pub primary_bit_mask: u16,
    /// `addBitMask`: included sections that carry an `Add` array.
    pub add_bit_mask: u16,
}

/// Serialises the included sections (`sections[y]`, `None` = not sent).
///
/// `sky_light` is `!provider.hasNoSky`; `biomes` is `Some` exactly when the
/// packet is ground-up continuous.
#[must_use]
pub fn extract_chunk(
    sections: &[Option<SectionView<'_>>; SECTIONS],
    sky_light: bool,
    biomes: Option<&[u8; BIOMES_LEN]>,
) -> ExtractedChunk {
    let mut primary_bit_mask = 0u16;
    let mut add_bit_mask = 0u16;
    let mut included = 0usize;
    let mut adds = 0usize;
    for (y, section) in sections.iter().enumerate() {
        if let Some(s) = section {
            primary_bit_mask |= 1 << y;
            included += 1;
            if s.add.is_some() {
                add_bit_mask |= 1 << y;
                adds += 1;
            }
        }
    }

    let per_section = BLOCKS_LEN + NIBBLE_LEN * if sky_light { 3 } else { 2 };
    let capacity =
        included * per_section + adds * NIBBLE_LEN + if biomes.is_some() { BIOMES_LEN } else { 0 };
    let mut data = Vec::with_capacity(capacity);

    let present = || sections.iter().flatten();
    present().for_each(|s| data.extend_from_slice(s.blocks));
    present().for_each(|s| data.extend_from_slice(s.metadata));
    present().for_each(|s| data.extend_from_slice(s.block_light));
    if sky_light {
        present().for_each(|s| data.extend_from_slice(s.sky_light));
    }
    present()
        .filter_map(|s| s.add)
        .for_each(|add| data.extend_from_slice(add));
    if let Some(biomes) = biomes {
        data.extend_from_slice(biomes);
    }
    debug_assert_eq!(data.len(), capacity);

    ExtractedChunk {
        data,
        primary_bit_mask,
        add_bit_mask,
    }
}

/// zlib-compresses a chunk payload at the `Deflater(-1)` default level.
///
/// Run this off the tick thread and cache the result on the chunk; the
/// returned [`Bytes`] is cheap to clone into every player's packet.
pub fn compress(data: &[u8]) -> Result<Bytes, ProtocolError> {
    let mut encoder = ZlibEncoder::new(
        Vec::with_capacity(data.len() / 4 + 64),
        Compression::default(),
    );
    encoder
        .write_all(data)
        .map_err(ProtocolError::Compression)?;
    let out = encoder.finish().map_err(ProtocolError::Compression)?;
    Ok(Bytes::from(out))
}

/// `Inflater.inflate(buffer)` into a buffer of exactly `expected_len` bytes.
///
/// Like vanilla, extra decompressed data beyond the buffer is ignored and a
/// short stream leaves the rest zero-filled; a corrupt stream is
/// `"Bad compressed data format"`.
pub fn inflate(compressed: &[u8], expected_len: usize) -> Result<Vec<u8>, ProtocolError> {
    let mut out = vec![0u8; expected_len];
    let mut decoder = ZlibDecoder::new(compressed);
    let mut filled = 0;
    while filled < expected_len {
        match decoder.read(&mut out[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(_) => return Err(ProtocolError::BadCompressedData),
        }
    }
    // The inflater may use the unreported tail of the buffer as scratch
    // space; vanilla's buffer is zero beyond the inflated length.
    out[filled..].fill(0);
    Ok(out)
}

/// Client-side `S21` inflate size: `12288 * sections (+ 256 if continuous)`.
///
/// Vanilla sizes this buffer for block + metadata + both light arrays + add
/// for every section, regardless of the add mask or sky light.
#[must_use]
pub fn s21_inflate_len(primary_bit_mask: u16, ground_up_continuous: bool) -> usize {
    12_288 * primary_bit_mask.count_ones() as usize
        + if ground_up_continuous { BIOMES_LEN } else { 0 }
}

/// Client-side `S26` per-chunk slice length.
#[must_use]
pub fn s26_chunk_len(primary_bit_mask: u16, add_bit_mask: u16, sky_light: bool) -> usize {
    let sections = primary_bit_mask.count_ones() as usize;
    let adds = add_bit_mask.count_ones() as usize;
    NIBBLE_LEN * 4 * sections
        + BIOMES_LEN
        + NIBBLE_LEN * adds
        + if sky_light { NIBBLE_LEN * sections } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Section {
        blocks: [u8; BLOCKS_LEN],
        metadata: [u8; NIBBLE_LEN],
        block_light: [u8; NIBBLE_LEN],
        sky_light: [u8; NIBBLE_LEN],
        add: [u8; NIBBLE_LEN],
    }

    fn section(tag: u8) -> Box<Section> {
        Box::new(Section {
            blocks: [tag; BLOCKS_LEN],
            metadata: [tag | 0x10; NIBBLE_LEN],
            block_light: [tag | 0x20; NIBBLE_LEN],
            sky_light: [tag | 0x30; NIBBLE_LEN],
            add: [tag | 0x40; NIBBLE_LEN],
        })
    }

    fn view(s: &Section, with_add: bool) -> SectionView<'_> {
        SectionView {
            blocks: &s.blocks,
            metadata: &s.metadata,
            block_light: &s.block_light,
            sky_light: &s.sky_light,
            add: with_add.then_some(&s.add),
        }
    }

    #[test]
    fn layout_groups_arrays_by_kind() {
        let s0 = section(1);
        let s3 = section(2);
        let mut sections = [None; SECTIONS];
        sections[0] = Some(view(&s0, false));
        sections[3] = Some(view(&s3, true));
        let biomes = [7u8; BIOMES_LEN];
        let e = extract_chunk(&sections, true, Some(&biomes));
        assert_eq!(e.primary_bit_mask, 0b1001);
        assert_eq!(e.add_bit_mask, 0b1000);

        let mut expected = Vec::new();
        for (len, fill) in [
            (BLOCKS_LEN, [1u8, 2]),
            (NIBBLE_LEN, [0x11, 0x12]),
            (NIBBLE_LEN, [0x21, 0x22]),
            (NIBBLE_LEN, [0x31, 0x32]),
        ] {
            expected.extend(std::iter::repeat_n(fill[0], len));
            expected.extend(std::iter::repeat_n(fill[1], len));
        }
        expected.extend(std::iter::repeat_n(0x42, NIBBLE_LEN));
        expected.extend_from_slice(&biomes);
        assert_eq!(e.data, expected);
        assert_eq!(
            e.data.len(),
            s26_chunk_len(e.primary_bit_mask, e.add_bit_mask, true)
        );
    }

    #[test]
    fn no_sky_no_biomes() {
        let s = section(5);
        let mut sections = [None; SECTIONS];
        sections[15] = Some(view(&s, false));
        let e = extract_chunk(&sections, false, None);
        assert_eq!(e.primary_bit_mask, 0x8000);
        assert_eq!(e.data.len(), BLOCKS_LEN + 2 * NIBBLE_LEN);
    }

    #[test]
    fn empty_continuous_chunk_is_biomes_only() {
        let e = extract_chunk(&[None; SECTIONS], true, Some(&[0; BIOMES_LEN]));
        assert_eq!((e.primary_bit_mask, e.data.len()), (0, BIOMES_LEN));
    }

    #[test]
    fn compress_inflate_round_trip() {
        let data: Vec<u8> = (0..20_000u32).map(|i| (i % 251) as u8).collect();
        let z = compress(&data).unwrap();
        assert_eq!(z[0], 0x78, "zlib header");
        assert_eq!(inflate(&z, data.len()).unwrap(), data);
        let mut padded = inflate(&z, data.len() + 10).unwrap();
        assert_eq!(padded.split_off(data.len()), vec![0; 10]);
        assert_eq!(inflate(&z, 100).unwrap(), data[..100]);
        assert!(matches!(
            inflate(b"not zlib", 10),
            Err(ProtocolError::BadCompressedData)
        ));
    }

    #[test]
    fn client_buffer_sizes() {
        assert_eq!(s21_inflate_len(0xFFFF, true), MAX_CHUNK_PAYLOAD);
        assert_eq!(s21_inflate_len(0b11, false), 24_576);
        assert_eq!(s26_chunk_len(0b1, 0, true), 4096 + 2048 * 3 + 256);
        assert_eq!(s26_chunk_len(0b1, 0b1, false), 4096 + 2048 * 3 + 256);
    }
}
