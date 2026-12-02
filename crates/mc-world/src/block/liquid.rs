//! Water and lava: `BlockLiquid`, `BlockDynamicLiquid` (flowing, ids 8 and
//! 10) and `BlockStaticLiquid` (still, ids 9 and 11).
//!
//! Metadata is the flow level: 0 a source, 1..7 thinner, `+8` falling.
//! A still liquid that is disturbed becomes flowing (`setNotStationary`);
//! a flowing one that stops changing turns still again (`func_149811_n`).
//! Lava touching water becomes obsidian, cobblestone or stone with a fizz.
//!
//! Not ported: still lava's fire spreading runs from random ticks, which are
//! not ported; and the items of blocks washed away (`dropBlockAsItem`) are
//! not spawned because item entities are not ported.

use super::BlockRegistry;
use super::behavior::{BlockBehavior, BlockWorld};

/// A liquid block class.
#[derive(Debug)]
pub struct Liquid {
    /// `BlockDynamicLiquid` (else `BlockStaticLiquid`).
    dynamic: bool,
    /// Lava (else water).
    lava: bool,
    /// The flowing block id.
    flowing: u16,
    /// The still block id.
    still: u16,
    /// Ids the flow treats as solid whatever their material.
    blockers: [Option<u16>; 5],
    obsidian: u16,
    cobblestone: u16,
    stone: u16,
}

impl Liquid {
    /// The liquid block `id` of class `class`.
    pub(crate) fn new(id: u16, class: &str, blocks: &BlockRegistry) -> Option<Self> {
        let dynamic = class == "BlockDynamicLiquid";
        let lava = blocks.def(id)?.material.name == "lava";
        let (flowing, still) = if dynamic { (id, id + 1) } else { (id - 1, id) };
        let named = |n: &str| blocks.id_from_name(n);
        Some(Self {
            dynamic,
            lava,
            flowing,
            still,
            blockers: [
                named("wooden_door"),
                named("iron_door"),
                named("standing_sign"),
                named("ladder"),
                named("reeds"),
            ],
            obsidian: named("obsidian")?,
            cobblestone: named("cobblestone")?,
            stone: named("stone")?,
        })
    }

    fn this(&self) -> u16 {
        if self.dynamic {
            self.flowing
        } else {
            self.still
        }
    }

    fn material(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> &str {
        w.blocks()
            .def(w.block(x, y, z))
            .map_or("air", |d| d.material.name)
    }

    fn own_material(&self) -> &'static str {
        if self.lava { "lava" } else { "water" }
    }

    /// `func_149804_e`: the level when the block is this liquid, else -1.
    fn level(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> i32 {
        if Self::material(w, x, y, z) == self.own_material() {
            i32::from(w.metadata(x, y, z))
        } else {
            -1
        }
    }

    /// `func_149807_p`: blocks the flow.
    fn blocks_flow(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        let id = w.block(x, y, z);
        if self.blockers.contains(&Some(id)) {
            return true;
        }
        let Some(def) = w.blocks().def(id) else {
            return false;
        };
        def.material.name == "portal" || def.material.blocks_movement
    }

    /// `func_149809_q`: the liquid can flow into this position.
    fn can_flow_into(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        let m = Self::material(w, x, y, z);
        if m == self.own_material() || m == "lava" {
            return false;
        }
        !self.blocks_flow(w, x, y, z)
    }

    /// `func_149799_m`: the fizz of lava meeting water.
    fn fizz(w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let a = w.rand().next_float();
        let b = w.rand().next_float();
        w.play_sound(
            "random.fizz",
            f64::from(x as f32 + 0.5),
            f64::from(y as f32 + 0.5),
            f64::from(z as f32 + 0.5),
            0.5,
            2.6 + (a - b) * 0.8,
        );
    }

    /// `func_149805_n`: lava next to water (not below) hardens.
    fn harden(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        if w.block(x, y, z) != self.this() || !self.lava {
            return;
        }
        let touches_water = [(0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0), (0, 1, 0)]
            .iter()
            .any(|&(dx, dy, dz)| Self::material(w, x + dx, y + dy, z + dz) == "water");
        if touches_water {
            let meta = w.metadata(x, y, z);
            if meta == 0 {
                w.set_block_with_flags(x, y, z, self.obsidian, 0, 3);
            } else if meta <= 4 {
                w.set_block_with_flags(x, y, z, self.cobblestone, 0, 3);
            }
            Self::fizz(w, x, y, z);
        }
    }

    /// `func_149813_h`: flows into a position at `level`.
    fn flow_into(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, level: i32) {
        if self.can_flow_into(w, x, y, z) {
            if self.lava {
                Self::fizz(w, x, y, z);
            } else {
                let washed = w.block(x, y, z);
                let meta = w.metadata(x, y, z);
                super::behavior::drop_block_as_item(w, washed, x, y, z, meta, 0);
            }
            w.set_block_with_flags(x, y, z, self.this(), level, 3);
        }
    }

    /// `func_149812_c`: the shortest path (in steps, up to 4) to a drop.
    fn path_to_drop(
        &self,
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        steps: i32,
        from: usize,
    ) -> i32 {
        let mut best = 1000;
        for dir in 0..4usize {
            // Not back the way it came.
            if matches!((dir, from), (0, 1) | (1, 0) | (2, 3) | (3, 2)) {
                continue;
            }
            let (nx, nz) = match dir {
                0 => (x - 1, z),
                1 => (x + 1, z),
                2 => (x, z - 1),
                _ => (x, z + 1),
            };
            if !self.blocks_flow(w, nx, y, nz)
                && (Self::material(w, nx, y, nz) != self.own_material()
                    || w.metadata(nx, y, nz) != 0)
            {
                if !self.blocks_flow(w, nx, y - 1, nz) {
                    return steps;
                }
                if steps < 4 {
                    let d = self.path_to_drop(w, nx, y, nz, steps + 1, dir);
                    if d < best {
                        best = d;
                    }
                }
            }
        }
        best
    }

    /// `func_149808_o`: the horizontal directions with the shortest way down.
    fn flow_directions(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> [bool; 4] {
        let mut cost = [1000; 4];
        for (dir, c) in cost.iter_mut().enumerate() {
            let (nx, nz) = match dir {
                0 => (x - 1, z),
                1 => (x + 1, z),
                2 => (x, z - 1),
                _ => (x, z + 1),
            };
            if !self.blocks_flow(w, nx, y, nz)
                && (Self::material(w, nx, y, nz) != self.own_material()
                    || w.metadata(nx, y, nz) != 0)
            {
                *c = if self.blocks_flow(w, nx, y - 1, nz) {
                    self.path_to_drop(w, nx, y, nz, 1, dir)
                } else {
                    0
                };
            }
        }
        let min = *cost.iter().min().unwrap_or(&1000);
        cost.map(|c| c == min)
    }

    /// `func_149810_a`: folds a neighbour's level into the minimum, counting
    /// sources.
    fn min_level(
        &self,
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        current: i32,
        sources: &mut i32,
    ) -> i32 {
        let mut level = self.level(w, x, y, z);
        if level < 0 {
            return current;
        }
        if level == 0 {
            *sources += 1;
        }
        if level >= 8 {
            level = 0;
        }
        if current >= 0 && level >= current {
            current
        } else {
            level
        }
    }

    /// `BlockDynamicLiquid.updateTick`.
    fn flow(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let mut level = self.level(w, x, y, z);
        let spread = if self.lava && !w.is_hell_world() {
            2
        } else {
            1
        };
        let mut rate = self.tick_rate(w);
        if level > 0 {
            let mut sources = 0;
            let mut min = -100;
            min = self.min_level(w, x - 1, y, z, min, &mut sources);
            min = self.min_level(w, x + 1, y, z, min, &mut sources);
            min = self.min_level(w, x, y, z - 1, min, &mut sources);
            min = self.min_level(w, x, y, z + 1, min, &mut sources);
            let mut next = min + spread;
            if next >= 8 || min < 0 {
                next = -1;
            }
            let above = self.level(w, x, y + 1, z);
            if above >= 0 {
                next = if above >= 8 { above } else { above + 8 };
            }
            if sources >= 2 && !self.lava {
                let below = w.blocks().def(w.block(x, y - 1, z));
                let solid = below.is_some_and(|d| d.material.solid);
                let source_below = below.is_some_and(|d| d.material.name == self.own_material())
                    && w.metadata(x, y - 1, z) == 0;
                if solid || source_below {
                    next = 0;
                }
            }
            if self.lava
                && level < 8
                && next < 8
                && next > level
                && w.rand().next_int_bounded(4) != 0
            {
                rate *= 4;
            }
            if next == level {
                self.settle(w, x, y, z);
            } else {
                level = next;
                if next < 0 {
                    w.set_block_with_flags(x, y, z, 0, 0, 3);
                } else {
                    w.set_metadata_with_notify(x, y, z, next, 2);
                    w.schedule_update(x, y, z, self.this(), rate);
                    w.notify_neighbours(x, y, z, self.this());
                }
            }
        } else {
            self.settle(w, x, y, z);
        }

        if self.can_flow_into(w, x, y - 1, z) {
            if self.lava && Self::material(w, x, y - 1, z) == "water" {
                w.set_block_with_flags(x, y - 1, z, self.stone, 0, 3);
                Self::fizz(w, x, y - 1, z);
                return;
            }
            let down = if level >= 8 { level } else { level + 8 };
            self.flow_into(w, x, y - 1, z, down);
        } else if level >= 0 && (level == 0 || self.blocks_flow(w, x, y - 1, z)) {
            let dirs = self.flow_directions(w, x, y, z);
            let mut side = level + spread;
            if level >= 8 {
                side = 1;
            }
            if side >= 8 {
                return;
            }
            for (dir, &go) in dirs.iter().enumerate() {
                if go {
                    let (nx, nz) = match dir {
                        0 => (x - 1, z),
                        1 => (x + 1, z),
                        2 => (x, z - 1),
                        _ => (x, z + 1),
                    };
                    self.flow_into(w, nx, y, nz, side);
                }
            }
        }
    }

    /// `func_149811_n`: back to the still block.
    fn settle(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let meta = i32::from(w.metadata(x, y, z));
        w.set_block_with_flags(x, y, z, self.still, meta, 2);
    }
}

/// `isFlammable`: the block's material burns.
fn flammable(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
    w.blocks()
        .def(w.block(x, y, z))
        .is_some_and(|d| d.material.can_burn)
}

fn burns_around(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
    [
        (-1, 0, 0),
        (1, 0, 0),
        (0, 0, -1),
        (0, 0, 1),
        (0, -1, 0),
        (0, 1, 0),
    ]
    .iter()
    .any(|&(dx, dy, dz)| flammable(w, x + dx, y + dy, z + dz))
}

/// `BlockStaticLiquid.updateTick` for lava: a random walk up to two
/// blocks up looking for air beside something flammable, or (no walk)
/// three tries at the air above a flammable block beside it.
fn lava_sets_fire(w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
    let Some(fire) = w.blocks().id_from_name("fire") else {
        return;
    };
    let steps = w.rand().next_int_bounded(3);
    let (mut x, mut y, mut z) = (x, y, z);
    for _ in 0..steps {
        x += w.rand().next_int_bounded(3) - 1;
        y += 1;
        z += w.rand().next_int_bounded(3) - 1;
        let b = w.block(x, y, z);
        if w.blocks().fast(b).is_air {
            if burns_around(w, x, y, z) {
                w.set_block_with_flags(x, y, z, fire, 0, 3);
                return;
            }
        } else if w.blocks().fast(b).blocks_movement {
            return;
        }
    }
    if steps == 0 {
        let (ox, oz) = (x, z);
        for _ in 0..3 {
            let tx = ox + w.rand().next_int_bounded(3) - 1;
            let tz = oz + w.rand().next_int_bounded(3) - 1;
            if w.blocks().fast(w.block(tx, y + 1, tz)).is_air && flammable(w, tx, y, tz) {
                w.set_block_with_flags(tx, y + 1, tz, fire, 0, 3);
            }
        }
    }
}

/// [`lava_sets_fire`] read-only on a copy of the random: where fire would
/// go (each new fire's `onBlockAdded` draws its tick delay).
fn lava_fire_targets(
    w: &dyn BlockWorld,
    rand: &mut mc_core::JavaRandom,
    x: i32,
    y: i32,
    z: i32,
) -> Vec<(i32, i32, i32)> {
    let mut out = Vec::new();
    let steps = rand.next_int_bounded(3);
    let (mut x, mut y, mut z) = (x, y, z);
    for _ in 0..steps {
        x += rand.next_int_bounded(3) - 1;
        y += 1;
        z += rand.next_int_bounded(3) - 1;
        let b = w.block(x, y, z);
        if w.blocks().fast(b).is_air {
            if burns_around(w, x, y, z) {
                out.push((x, y, z));
                return out;
            }
        } else if w.blocks().fast(b).blocks_movement {
            return out;
        }
    }
    if steps == 0 {
        let (ox, oz) = (x, z);
        for _ in 0..3 {
            let tx = ox + rand.next_int_bounded(3) - 1;
            let tz = oz + rand.next_int_bounded(3) - 1;
            if w.blocks().fast(w.block(tx, y + 1, tz)).is_air
                && !out.contains(&(tx, y + 1, tz))
                && flammable(w, tx, y, tz)
            {
                out.push((tx, y + 1, tz));
                // BlockFire.onBlockAdded: the first update's delay.
                rand.next_int_bounded(10);
            }
        }
    }
    out
}

impl BlockBehavior for Liquid {
    fn ports(&self, hook: &str) -> bool {
        // Still lava's update sets fire around it; still water's does
        // nothing.
        matches!(
            hook,
            "updateTick"
                | "onNeighborBlockChange"
                | "onBlockAdded"
                | "quantityDropped"
                | "getItemDropped"
                | "getCollisionBoundingBoxFromPool"
                | "tickRate"
        )
    }

    fn tick_rate(&self, w: &dyn BlockWorld) -> i32 {
        if !self.lava {
            5
        } else if w.has_sky() {
            30
        } else {
            10
        }
    }

    fn reach(&self) -> i32 {
        2
    }

    fn quantity_dropped(&self, _w: &mut dyn BlockWorld, _metadata: u8, _fortune: i32) -> i32 {
        0
    }

    fn item_dropped(
        &self,
        _own: u16,
        _w: &mut dyn BlockWorld,
        _metadata: u8,
        _fortune: i32,
    ) -> Option<u16> {
        None
    }

    fn on_block_added(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        self.harden(w, x, y, z);
        if self.dynamic && w.block(x, y, z) == self.this() {
            let rate = self.tick_rate(w);
            w.schedule_update(x, y, z, self.this(), rate);
        }
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        self.harden(w, x, y, z);
        if !self.dynamic && w.block(x, y, z) == self.this() {
            // setNotStationary
            let meta = i32::from(w.metadata(x, y, z));
            w.set_block_with_flags(x, y, z, self.flowing, meta, 2);
            let rate = self.tick_rate(w);
            w.schedule_update(x, y, z, self.flowing, rate);
        }
    }

    fn update_tick(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        if self.dynamic {
            self.flow(w, x, y, z);
        } else if self.lava {
            lava_sets_fire(w, x, y, z);
        }
    }

    fn refuse_tick(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        if self.dynamic || !self.lava {
            return None;
        }
        // Where this update would set fire (a copy of World.rand).
        let fire = w.blocks().id_from_name("fire")?;
        let mut rand = w.rand_snapshot();
        lava_fire_targets(w, &mut rand, x, y, z)
            .into_iter()
            .find_map(|(fx, fy, fz)| w.check_edit(fx, fy, fz, fire))
    }
}
