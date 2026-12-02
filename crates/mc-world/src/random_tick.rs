//! `WorldServer.func_147456_g`: the per-tick pass over the chunks around
//! players — the active chunk set, the light check near a random player,
//! and for each chunk the cave ambience, its light tick, the (rain-only)
//! lightning roll, water freezing, and three random block ticks per
//! section that has randomly ticking blocks.
//!
//! The chunks are visited in the iteration order of vanilla's
//! `HashSet<ChunkCoordIntPair>` (Java 8 `HashMap`: by bucket of the
//! spread hash, then insertion order; the table keeps its size across
//! ticks), so `World.rand` and `updateLCG` advance as in vanilla.
//!
//! Not ported yet: weather (it never rains, so no lightning, snow layers
//! or cauldrons filling), random ticks of blocks whose `updateTick` is
//! not ported (they are skipped), and freezing where the biome is not
//! generated yet (biome byte 255).

use mc_core::JavaRandom;
use mc_core::math::{ChunkCoordIntPair, floor_double};

use crate::biome::Biomes;
use crate::edit::WorldSound;
use crate::light::{ChunkMap, LightType, Lighting};

/// The state `World` keeps for this pass.
#[derive(Debug, Clone)]
pub struct RandomTicks {
    /// `updateLCG`.
    pub update_lcg: i32,
    /// `ambientTickCountdown`.
    pub ambient_countdown: i32,
    /// The capacity of `activeChunkSet`'s table (it only grows).
    set_capacity: usize,
    /// `activeChunkSet`, in iteration order.
    active: Vec<(i32, i32)>,
    biomes: Biomes,
}

/// `HashMap.hash(key)`: the hash code with its high half folded in.
fn spread(h: i32) -> u32 {
    let h = h as u32;
    h ^ (h >> 16)
}

impl RandomTicks {
    /// A world's: `updateLCG = new Random().nextInt()` and, from the
    /// world's own `rand`, `ambientTickCountdown = rand.nextInt(12000)`.
    #[must_use]
    pub fn new(update_lcg: i32, world_rand: &mut JavaRandom) -> Self {
        Self {
            update_lcg,
            ambient_countdown: world_rand.next_int_bounded(12000),
            set_capacity: 16,
            active: Vec::new(),
            biomes: Biomes::vanilla(),
        }
    }

    /// The biome table.
    #[must_use]
    pub fn biomes(&self) -> &Biomes {
        &self.biomes
    }

    /// The active chunks of the last pass, in visiting order.
    #[must_use]
    pub fn active(&self) -> &[(i32, i32)] {
        &self.active
    }

    fn next_lcg(&mut self) -> i32 {
        self.update_lcg = self.update_lcg.wrapping_mul(3).wrapping_add(1_013_904_223);
        self.update_lcg >> 2
    }

    /// `setActivePlayerChunksAndCheckLight`'s set: the square of `radius`
    /// chunks around each player, in vanilla's iteration order.
    fn build_active(&mut self, players: &[(f64, f64, f64)], radius: i32) {
        let mut inserted: Vec<(i32, i32)> = Vec::new();
        let mut seen = rustc_hash::FxHashSet::default();
        for &(x, _, z) in players {
            let (cx, cz) = (floor_double(x / 16.0), floor_double(z / 16.0));
            for dx in -radius..=radius {
                for dz in -radius..=radius {
                    let key = (cx + dx, cz + dz);
                    if seen.insert(key) {
                        inserted.push(key);
                        // HashMap.putVal: resize once the size passes 75%.
                        if inserted.len() > self.set_capacity * 3 / 4 {
                            self.set_capacity *= 2;
                        }
                    }
                }
            }
        }
        let mask = (self.set_capacity - 1) as u32;
        // Stable: insertion order within a bucket.
        inserted
            .sort_by_key(|&(x, z)| spread(ChunkCoordIntPair::new(x, z).java_hash_code()) & mask);
        self.active = inserted;
    }

    /// One pass (`World.func_147456_g` + `WorldServer.func_147456_g`).
    /// `players` are the players' positions in `playerEntities` order.
    pub fn tick<M: ChunkMap + ?Sized>(
        &mut self,
        w: &mut Lighting<'_, M>,
        players: &[(f64, f64, f64)],
        radius: i32,
    ) {
        use crate::block::behavior::BlockWorld;

        self.build_active(players, radius);
        if self.ambient_countdown > 0 {
            self.ambient_countdown -= 1;
        }
        // playerCheckLight.
        if !players.is_empty() {
            let len = i32::try_from(players.len()).unwrap_or(i32::MAX);
            let (px, py, pz) = players[w.rand().next_int_bounded(len) as usize];
            let x = floor_double(px) + w.rand().next_int_bounded(11) - 5;
            let y = floor_double(py) + w.rand().next_int_bounded(11) - 5;
            let z = floor_double(pz) + w.rand().next_int_bounded(11) - 5;
            w.update_all_light_types(x, y, z);
        }
        let active = std::mem::take(&mut self.active);
        for &(cx, cz) in &active {
            if w.chunks.chunk(cx, cz).is_none() {
                // Vanilla loads it; the chunks around players are loaded
                // by the player manager anyway.
                continue;
            }
            let (bx, bz) = (cx * 16, cz * 16);
            self.mood_sound(w, players, cx, cz);
            w.enqueue_relight_checks(cx, cz);
            w.tick_chunk(cx, cz);
            // Lightning: only while it rains and thunders.
            let _ = w.rand().next_int_bounded(100_000);
            if w.rand().next_int_bounded(16) == 0 {
                let r = self.next_lcg();
                let (x, z) = (bx + (r & 15), bz + (r >> 8 & 15));
                let top = w.precipitation_height(x, z);
                if self.freezes(w, x, top - 1, z) {
                    let ice = w.blocks.id_from_name("ice").unwrap_or(79);
                    if w.check_set_block(x, top - 1, z, ice).is_ok() {
                        w.set_block(x, top - 1, z, ice, 0);
                    }
                }
                // Snow layers and cauldrons need rain.
            }
            for section in 0..16usize {
                let needs = w.chunks.chunk(cx, cz).is_some_and(|c| {
                    c.sections()[section]
                        .as_deref()
                        .is_some_and(mc_core::chunk::ChunkSection::needs_random_tick)
                });
                if !needs {
                    continue;
                }
                for _ in 0..3 {
                    let r = self.next_lcg();
                    let (lx, lz, ly) = (r & 15, r >> 8 & 15, r >> 16 & 15);
                    let (x, y, z) = (bx + lx, section as i32 * 16 + ly, bz + lz);
                    let id = w.block_id(x, y, z);
                    if w.blocks.fast(id).tick_randomly {
                        w.random_tick_block(x, y, z, id);
                    }
                }
            }
        }
        self.active = active;
    }

    /// `func_147467_a`'s ambience: a cave sound in a dark empty spot near
    /// a player, now and then.
    fn mood_sound<M: ChunkMap + ?Sized>(
        &mut self,
        w: &mut Lighting<'_, M>,
        players: &[(f64, f64, f64)],
        cx: i32,
        cz: i32,
    ) {
        use crate::block::behavior::BlockWorld;

        if self.ambient_countdown != 0 {
            return;
        }
        let r = self.next_lcg();
        let (x, y, z) = (cx * 16 + (r & 15), r >> 16 & 255, cz * 16 + (r >> 8 & 15));
        let id = w.block_id(x, y, z);
        let air = w.blocks.def(id).is_none_or(|d| d.material.name == "air");
        if !(air
            && w.full_block_light_value(x, y, z) <= w.rand().next_int_bounded(8)
            && w.saved_light(LightType::Sky, x, y, z) <= 0)
        {
            return;
        }
        let (sx, sy, sz) = (f64::from(x) + 0.5, f64::from(y) + 0.5, f64::from(z) + 0.5);
        // getClosestPlayer(x, y, z, 8).
        let mut best: Option<f64> = None;
        for &(px, py, pz) in players {
            let d = (px - sx).powi(2) + (py - sy).powi(2) + (pz - sz).powi(2);
            if d < 64.0 && best.is_none_or(|b| d < b) {
                best = Some(d);
            }
        }
        if best.is_some_and(|d| d > 4.0) {
            let pitch = 0.8 + w.rand().next_float() * 0.2;
            w.sounds.push(WorldSound {
                name: "ambient.cave.cave",
                pos: (sx, sy, sz),
                volume: 0.7,
                pitch,
            });
            self.ambient_countdown = w.rand().next_int_bounded(12000) + 6000;
        }
    }

    /// `isBlockFreezableNaturally(x, y, z)`: still water in a cold spot,
    /// dark enough, with something other than water beside it.
    fn freezes<M: ChunkMap + ?Sized>(&self, w: &Lighting<'_, M>, x: i32, y: i32, z: i32) -> bool {
        let Some(byte) = w
            .chunks
            .chunk(x >> 4, z >> 4)
            .map(|c| c.biomes()[((z & 15) << 4 | (x & 15)) as usize])
        else {
            return false;
        };
        // Biome 255 needs the biome generator (not ported): no freezing.
        let Some(biome) = self.biomes.of_chunk_byte(byte) else {
            return false;
        };
        if self.biomes.temperature(biome, x, y, z) > 0.15 {
            return false;
        }
        if !(0..256).contains(&y) || w.saved_light(LightType::Block, x, y, z) >= 10 {
            return false;
        }
        let water = |id: u16| {
            w.blocks.id_from_name("water") == Some(id)
                || w.blocks.id_from_name("flowing_water") == Some(id)
        };
        if !(water(w.block_id(x, y, z)) && w.block_metadata(x, y, z) == 0) {
            return false;
        }
        let material = |x: i32, z: i32| {
            w.blocks
                .def(w.block_id(x, y, z))
                .map_or("air", |d| d.material.name)
        };
        let surrounded = [(x - 1, z), (x + 1, z), (x, z - 1), (x, z + 1)]
            .iter()
            .all(|&(nx, nz)| material(nx, nz) == "water");
        !surrounded
    }
}
