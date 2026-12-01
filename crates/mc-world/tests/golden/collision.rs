//! Collision parity: replays the block layout recorded by
//! `tools/golden-java/McCollisionGolden.java` and checks every
//! `getCollidingBoundingBoxes` query (box count and the hash of the boxes'
//! bits, in vanilla order) against `Lighting::block_collisions`.

use mc_core::math::AxisAlignedBB;
use mc_world::block::lookup::RegistryLookup;
use mc_world::{BlockRegistry, Chunk, LightQueue, Lighting};

use super::Chunks;
use super::collision_vectors::{BLOCKS, FULL_CUBES, QUERIES};

fn hash(boxes: &[AxisAlignedBB]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in boxes {
        for d in [b.min_x, b.min_y, b.min_z, b.max_x, b.max_y, b.max_z] {
            for byte in d.to_bits().to_be_bytes() {
                h ^= u64::from(byte);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        }
    }
    h
}

#[test]
fn colliding_bounding_boxes_match_vanilla() {
    let blocks = BlockRegistry::vanilla();
    let lookup = RegistryLookup(&blocks);
    let mut chunks = Chunks::default();
    for &(x, y, z, id, meta) in BLOCKS {
        let c = chunks
            .0
            .entry((x >> 4, z >> 4))
            .or_insert_with(|| Chunk::new(x >> 4, z >> 4));
        c.set_block_raw(
            &lookup,
            true,
            (x & 15) as usize,
            y,
            (z & 15) as usize,
            id,
            meta,
        );
    }
    let mut queue = LightQueue::default();
    let view = Lighting::new(&mut chunks, &blocks, true, &mut queue);
    let mut failures = Vec::new();
    for (i, &(q, count, expected)) in QUERIES.iter().enumerate() {
        let [a, b, c, d, e, f] = q.map(f64::from_bits);
        let bb = AxisAlignedBB {
            min_x: a,
            min_y: b,
            min_z: c,
            max_x: d,
            max_y: e,
            max_z: f,
        };
        let found = view.block_collisions(&bb, false);
        if found.len() != count || hash(&found) != expected {
            failures.push(format!(
                "query {i} {:?}: {} boxes (want {count}) {found:?}",
                (a, b, c, d, e, f),
                found.len()
            ));
        }
    }
    let wrong: Vec<_> = FULL_CUBES
        .iter()
        .filter(|&&(x, y, z, full)| view.is_block_full_cube(x, y, z) != full)
        .collect();
    assert!(wrong.is_empty(), "isBlockFullCube differs at {wrong:?}");
    assert!(
        failures.is_empty(),
        "{} of {} queries differ:\n{}",
        failures.len(),
        QUERIES.len(),
        failures[..failures.len().min(30)].join("\n")
    );
}
