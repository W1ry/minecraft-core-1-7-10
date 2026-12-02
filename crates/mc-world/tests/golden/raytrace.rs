//! Ray trace parity: replays the block layout recorded by
//! `tools/golden-java/McRayTraceGolden.java` and checks every
//! `World.rayTraceBlocks` call (block, side, hit vector bits and hit kind)
//! against `Lighting::ray_trace_blocks`.

use mc_world::block::lookup::RegistryLookup;
use mc_world::raytrace::RayHit;
use mc_world::{BlockRegistry, Chunk, LightQueue, Lighting};

use super::Chunks;
use super::raytrace_vectors::{BLOCKS, RAYS};

#[test]
fn ray_traces_match_vanilla() {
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
    for (i, &(ray, liquids, ignore, last, expected)) in RAYS.iter().enumerate() {
        let [a, b, c, d, e, f] = ray.map(f64::from_bits);
        let want = expected.map(|(x, y, z, side, hit, miss)| RayHit {
            x,
            y,
            z,
            side,
            hit: hit.map(f64::from_bits),
            miss,
        });
        match view.ray_trace_blocks([a, b, c], [d, e, f], liquids, ignore, last) {
            Ok(got) if got == want => {}
            got => failures.push(format!(
                "ray {i} {:?} -> {:?} ({liquids}, {ignore}, {last}): {got:?}, want {want:?}",
                (a, b, c),
                (d, e, f)
            )),
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} rays differ:\n{}",
        failures.len(),
        RAYS.len(),
        failures[..failures.len().min(30)].join("\n")
    );
}
