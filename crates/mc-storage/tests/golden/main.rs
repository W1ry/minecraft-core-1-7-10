//! Parity against vectors produced by the vanilla 1.7.10 classes
//! (`tools/golden-java/McStorageGolden.java`).

#[rustfmt::skip]
mod vectors;

use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

use mc_core::JavaRandom;
use mc_core::nbt;
use mc_storage::region::{RegionFile, SECTOR_BYTES};
use mc_storage::{BlockLookup, ChunkSection, NibbleArray, WorldInfo};
use vectors::*;

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn temp_file(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "mc-storage-golden-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

/// Block properties exactly as the vanilla registry reports them.
struct VanillaBlocks;

impl BlockLookup for VanillaBlocks {
    fn is_air(&self, id: u16) -> bool {
        BLOCK_IS_AIR.as_bytes()[usize::from(id)] == b'1'
    }

    fn ticks_randomly(&self, id: u16) -> bool {
        BLOCK_TICKS.as_bytes()[usize::from(id)] == b'1'
    }
}

#[test]
fn nibble_array_matches_vanilla() {
    let mut n = NibbleArray::section();
    let mut r = JavaRandom::new(1234);
    for _ in 0..5000 {
        let x = r.next_int_bounded(16) as usize;
        let y = r.next_int_bounded(16) as usize;
        let z = r.next_int_bounded(16) as usize;
        let v = r.next_int_bounded(40) as u8;
        n.set(x, y, z, v);
    }
    let mut gets = vec![0u8; 4096];
    for y in 0..16 {
        for z in 0..16 {
            for x in 0..16 {
                gets[(y << 8) | (z << 4) | x] = n.get(x, y, z);
            }
        }
    }
    assert_eq!((fnv(n.as_bytes()), fnv(&gets)), NIBBLE_SETS);
}

#[test]
fn section_matches_vanilla() {
    let mut s = ChunkSection::new(32, true);
    let mut r = JavaRandom::new(99);
    let mut counts = Vec::new();
    for i in 0..3000 {
        let x = r.next_int_bounded(16) as usize;
        let y = r.next_int_bounded(16) as usize;
        let z = r.next_int_bounded(16) as usize;
        let id = SECTION_IDS[r.next_int_bounded(SECTION_IDS.len() as i32) as usize];
        s.set_block_id(x, y, z, id, &VanillaBlocks);
        s.set_metadata(x, y, z, r.next_int_bounded(16) as u8);
        s.set_block_light(x, y, z, r.next_int_bounded(16) as u8);
        s.set_sky_light(x, y, z, r.next_int_bounded(16) as u8);
        if i % 500 == 499 {
            counts.push((s.block_ref_count(), s.tick_ref_count()));
        }
    }
    assert_eq!(counts, SECTION_COUNTS);
    let arrays = [
        fnv(s.blocks_lsb()),
        fnv(s.metadata_array().as_bytes()),
        fnv(s.block_light_array().as_bytes()),
        fnv(s.sky_light_array().unwrap().as_bytes()),
    ];
    assert_eq!(arrays, SECTION_ARRAYS);

    // Recount over raw ids, including unregistered ids that resolve to air.
    let raw: Box<[u8; 4096]> = Box::new(std::array::from_fn(|i| (i * 7 + 3) as u8));
    let mut t = ChunkSection::from_arrays(
        0,
        raw,
        None,
        NibbleArray::section(),
        NibbleArray::section(),
        None,
    )
    .unwrap();
    t.recalculate_ref_counts(&VanillaBlocks);
    assert_eq!((t.block_ref_count(), t.tick_ref_count()), RAW_RECOUNT);
}

#[test]
fn region_allocator_matches_vanilla() {
    let path = temp_file("r.0.0.mca");
    let mut region = RegionFile::open(&path).unwrap();
    for (i, &(x, z, len)) in REGION_SCRIPT.iter().enumerate() {
        let payload: Vec<u8> = (0..len).map(|k| (k * 31 + i) as u8).collect();
        region.write_raw_at(x, z, &payload, 0).unwrap();
    }
    let offsets: Vec<i32> = (0..96).map(|i| region.offset(i % 32, i / 32)).collect();
    assert_eq!(offsets, REGION_OFFSETS);
    drop(region);
    let mut file = fs::read(&path).unwrap();
    file[SECTOR_BYTES..2 * SECTOR_BYTES].fill(0);
    assert_eq!((file.len(), fnv(&file)), REGION_FILE);
}

#[test]
fn world_info_matches_vanilla() {
    for (input, expected) in WORLD_INFOS {
        let input = nbt::read(&unhex(input)[..]).unwrap();
        let expected = nbt::read(&unhex(expected)[..]).unwrap();
        let info = WorldInfo::from_nbt(&input).unwrap();
        assert_eq!(info.to_nbt_at(0), expected, "input {input:?}");
    }
}

#[test]
fn reads_chunk_written_by_vanilla() {
    let path = temp_file("r.0.0.mca");
    fs::write(&path, unhex(NBT_REGION_FILE)).unwrap();
    let mut region = RegionFile::open(&path).unwrap();
    let expected = nbt::read(&unhex(NBT_CHUNK)[..]).unwrap();
    assert_eq!(
        region.read_chunk_nbt(7, 29).unwrap(),
        Some(expected.clone())
    );

    // Rewriting with the Rust encoder keeps it readable and in place.
    let before = region.offset(7, 29);
    region.write_chunk_nbt(7, 29, &expected).unwrap();
    assert_eq!(region.offset(7, 29), before);
    assert_eq!(region.read_chunk_nbt(7, 29).unwrap(), Some(expected));
}
