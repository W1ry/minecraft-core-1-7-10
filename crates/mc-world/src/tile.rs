//! Tile entities the simulation models: `TileEntityPiston` (a block in
//! motion), block events (`addBlockEvent`, sent as `S24`) and the world's
//! ticking list of tile entities (`loadedTileEntityList`).
//!
//! A piston tile entity lives in its chunk ([`crate::Chunk::pistons`]); the
//! world keeps the order they tick in. Other tile entities (chests,
//! furnaces...) are still kept as raw NBT and do not tick.

use std::sync::atomic::{AtomicU64, Ordering};

use mc_core::math::AxisAlignedBB;
use mc_core::nbt::NbtCompound;

use crate::entity::list::EntityList;
use crate::item::ItemRegistry;
use crate::light::{ChunkMap, Lighting};

static NEXT_SERIAL: AtomicU64 = AtomicU64::new(1);

/// `Facing.offsets{X,Y,Z}ForSide`.
pub const FACING_OFFSETS: [(i32, i32, i32); 6] = [
    (0, -1, 0),
    (0, 1, 0),
    (0, 0, -1),
    (0, 0, 1),
    (-1, 0, 0),
    (1, 0, 0),
];

/// `TileEntityPiston`: a block moving one step, carried by a
/// `piston_extension` block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PistonTile {
    /// Identity in the ticking list (a replaced tile entity at the same
    /// spot is a different one).
    pub serial: u64,
    /// `storedBlock`.
    pub block: u16,
    /// `storedMetadata`.
    pub meta: u8,
    /// `storedOrientation`.
    pub facing: u8,
    /// `extending`.
    pub extending: bool,
    /// `shouldHeadBeRendered` (client only, not saved).
    pub head: bool,
    /// `progress`.
    pub progress: f32,
    /// `lastProgress`.
    pub last_progress: f32,
}

impl PistonTile {
    /// `new TileEntityPiston(block, meta, facing, extending, head)`.
    #[must_use]
    pub fn new(block: u16, meta: i32, facing: i32, extending: bool, head: bool) -> Self {
        Self {
            serial: NEXT_SERIAL.fetch_add(1, Ordering::Relaxed),
            block,
            meta: (meta & 255) as u8,
            facing: (facing & 255) as u8,
            extending,
            head,
            progress: 0.0,
            last_progress: 0.0,
        }
    }

    /// `func_145860_a(partial)`: the progress between the last two ticks.
    #[must_use]
    pub fn progress_at(&self, partial: f32) -> f32 {
        let p = partial.min(1.0);
        self.last_progress + (self.progress - self.last_progress) * p
    }

    /// `writeToNBT`: `id`, `x`, `y`, `z`, then the piston's fields.
    #[must_use]
    pub fn to_nbt(&self, x: i32, y: i32, z: i32) -> NbtCompound {
        let mut c = NbtCompound::default();
        c.set_string("id", "Piston");
        c.set_int("x", x);
        c.set_int("y", y);
        c.set_int("z", z);
        c.set_int("blockId", i32::from(self.block));
        c.set_int("blockData", i32::from(self.meta));
        c.set_int("facing", i32::from(self.facing));
        c.set_float("progress", self.last_progress);
        c.set_bool("extending", self.extending);
        c
    }

    /// `readFromNBT` of a `Piston` tile entity: its position and itself.
    #[must_use]
    pub fn from_nbt(c: &NbtCompound) -> Option<((i32, i32, i32), Self)> {
        if c.get_string("id") != "Piston" {
            return None;
        }
        let mut t = Self::new(
            (c.get_int("blockId") & 4095) as u16,
            c.get_int("blockData"),
            c.get_int("facing"),
            c.get_bool("extending"),
            false,
        );
        t.progress = c.get_float("progress");
        t.last_progress = t.progress;
        Some(((c.get_int("x"), c.get_int("y"), c.get_int("z")), t))
    }
}

/// The key of a block inside its chunk.
#[must_use]
pub fn local_key(x: i32, y: i32, z: i32) -> u16 {
    ((y & 255) as u16) << 8 | ((z & 15) as u16) << 4 | (x & 15) as u16
}

/// A block event (`BlockEventData`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockEvent {
    /// Position.
    pub pos: (i32, i32, i32),
    /// The block it is for.
    pub block: u16,
    /// Event id.
    pub id: i32,
    /// Event parameter.
    pub param: i32,
}

/// `WorldServer.field_147490_S`: the two block event lists, filled by
/// `addBlockEvent` and run at the end of the world tick.
#[derive(Debug, Default, Clone)]
pub struct BlockEventQueue {
    lists: [Vec<BlockEvent>; 2],
    index: usize,
    /// Events whose behaviour is not ported here yet: tried again on the
    /// next run.
    deferred: Vec<BlockEvent>,
}

impl BlockEventQueue {
    /// The events queued and not run yet (both lists), emptied.
    #[must_use]
    pub fn clone_pending(&mut self) -> Vec<BlockEvent> {
        let mut out = std::mem::take(&mut self.lists[self.index]);
        out.extend(std::mem::take(&mut self.lists[self.index ^ 1]));
        out
    }

    /// `addBlockEvent`: queued unless an equal event already is.
    pub fn add(&mut self, e: BlockEvent) {
        let list = &mut self.lists[self.index];
        if !list.contains(&e) {
            list.push(e);
        }
    }

    /// `func_147488_Z`: runs the queued events (and those they queue) with
    /// `run`, which says whether the event happened (it is then sent to
    /// clients) or `None` when it cannot run here yet. Returns the events
    /// to send, in order.
    pub fn run(
        &mut self,
        mut run: impl FnMut(&BlockEvent) -> (Option<bool>, Vec<BlockEvent>),
    ) -> Vec<BlockEvent> {
        for e in std::mem::take(&mut self.deferred) {
            self.add(e);
        }
        let mut sent = Vec::new();
        while !self.lists[self.index].is_empty() {
            let current = self.index;
            self.index ^= 1;
            let list = std::mem::take(&mut self.lists[current]);
            for e in &list {
                let (outcome, queued) = run(e);
                for q in queued {
                    self.add(q);
                }
                match outcome {
                    Some(true) => sent.push(*e),
                    Some(false) => {}
                    None => self.deferred.push(*e),
                }
            }
        }
        sent
    }
}

/// `loadedTileEntityList`: the tile entities that tick, in order, by
/// position and serial.
pub type TileList = Vec<((i32, i32, i32), u64)>;

impl<M: ChunkMap + ?Sized> Lighting<'_, M> {
    /// `func_147485_a`: runs a block event if the block is still there
    /// (`Some(true)`: clients are sent it), `None` when its behaviour cannot
    /// run here yet. The events it queues are in [`Self::block_events`].
    pub fn run_block_event(&mut self, e: &BlockEvent) -> Option<bool> {
        let (x, y, z) = e.pos;
        if self.block_id(x, y, z) != e.block {
            return Some(false);
        }
        let Some(b) = self.blocks.behavior(e.block).cloned() else {
            // Block.onBlockEventReceived: false.
            return Some(false);
        };
        if !b.ports("onBlockEventReceived") {
            if self
                .blocks
                .def(e.block)
                .is_some_and(|d| d.info.overrides("onBlockEventReceived"))
            {
                return None;
            }
            return Some(false);
        }
        if b.refuse_block_event(self, x, y, z, e.id, e.param).is_some() {
            return None;
        }
        Some(b.on_block_event(self, x, y, z, e.id, e.param))
    }

    /// The piston tile entity at a position.
    #[must_use]
    pub fn piston_tile_at(&self, x: i32, y: i32, z: i32) -> Option<PistonTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        self.chunks
            .chunk(x >> 4, z >> 4)?
            .pistons
            .get(&local_key(x, y, z))
            .copied()
    }

    /// `World.updateEntities`' tile entity part for the piston tile
    /// entities: each ticks in list order; removed ones leave the list and
    /// new ones join at its end.
    pub fn tick_tiles(
        &mut self,
        entities: &mut EntityList,
        items: &ItemRegistry,
        list: &mut TileList,
    ) {
        let mut i = 0;
        while i < list.len() {
            let (pos, serial) = list[i];
            let live = self
                .piston_tile_at(pos.0, pos.1, pos.2)
                .filter(|t| t.serial == serial);
            if let Some(t) = live
                && self.piston_tile_ready(&t, pos)
            {
                self.update_piston_tile(entities, items, pos);
            }
            let still = self
                .piston_tile_at(pos.0, pos.1, pos.2)
                .is_some_and(|t| t.serial == serial);
            if still {
                i += 1;
            } else {
                list.remove(i);
            }
        }
        list.append(&mut self.tiles_added);
    }

    /// Whether the tile entity's update can run here: when its block lands
    /// (the second update after it reached the end), that edit must be
    /// ported; until then it waits.
    fn piston_tile_ready(&self, t: &PistonTile, (x, y, z): (i32, i32, i32)) -> bool {
        use crate::block::behavior::BlockWorld;
        if t.progress < 1.0 {
            return true;
        }
        self.check_edit(x, y, z, t.block).is_none() && self.check_block_reaction(x, y, z).is_none()
    }

    /// `TileEntityPiston.updateEntity`.
    fn update_piston_tile(
        &mut self,
        entities: &mut EntityList,
        items: &ItemRegistry,
        (x, y, z): (i32, i32, i32),
    ) {
        use crate::block::behavior::BlockWorld;
        let Some(mut t) = self.piston_tile_at(x, y, z) else {
            return;
        };
        t.last_progress = t.progress;
        if t.last_progress >= 1.0 {
            self.push_entities(entities, items, &t, (x, y, z), 1.0, 0.25);
            self.remove_piston_tile(x, y, z);
            let moving = self.blocks.id_from_name("piston_extension");
            if Some(self.block(x, y, z)) == moving {
                self.set_block_with_flags(x, y, z, t.block, i32::from(t.meta), 3);
                BlockWorld::notify_block(self, x, y, z, t.block);
            }
            return;
        }
        t.progress = (t.progress + 0.5).min(1.0);
        self.store_piston_tile(x, y, z, t);
        if t.extending {
            self.push_entities(
                entities,
                items,
                &t,
                (x, y, z),
                t.progress,
                t.progress - t.last_progress + 0.0625,
            );
        }
    }

    /// `func_145863_a(progress, distance)`: entities in the moving block's
    /// box are moved along with it (players are not: their position is the
    /// client's).
    #[allow(clippy::too_many_arguments)]
    fn push_entities(
        &mut self,
        entities: &mut EntityList,
        items: &ItemRegistry,
        t: &PistonTile,
        (x, y, z): (i32, i32, i32),
        progress: f32,
        distance: f32,
    ) {
        let f = if t.extending {
            1.0 - progress
        } else {
            progress - 1.0
        };
        let Some(bb) = self.moving_box(t, x, y, z, f) else {
            return;
        };
        let (dx, dy, dz) = FACING_OFFSETS[usize::from(t.facing).min(5)];
        let d = (
            f64::from(distance * dx as f32),
            f64::from(distance * dy as f32),
            f64::from(distance * dz as f32),
        );
        entities.push_within(self, items, &bb, d);
    }

    /// `BlockPistonMoving.func_149964_a`: the stored block's box at the
    /// spot, pulled back along the facing by `f`.
    #[must_use]
    pub fn moving_box(
        &self,
        t: &PistonTile,
        x: i32,
        y: i32,
        z: i32,
        f: f32,
    ) -> Option<AxisAlignedBB> {
        let moving = self.blocks.id_from_name("piston_extension");
        if Some(t.block) == moving || self.blocks.fast(t.block).is_air {
            return None;
        }
        let mut bb = self.stored_collision_box(t, x, y, z)?;
        let (dx, dy, dz) = FACING_OFFSETS[usize::from(t.facing).min(5)];
        let shift = |o: i32| f64::from(o as f32 * f);
        if dx < 0 {
            bb.min_x -= shift(dx);
        } else {
            bb.max_x -= shift(dx);
        }
        if dy < 0 {
            bb.min_y -= shift(dy);
        } else {
            bb.max_y -= shift(dy);
        }
        if dz < 0 {
            bb.min_z -= shift(dz);
        } else {
            bb.max_z -= shift(dz);
        }
        Some(bb)
    }

    /// The stored block's `getCollisionBoundingBoxFromPool` at the spot:
    /// its fixed bounds, a piston base's by its metadata, a piston head's
    /// full cube (the bounds its collision boxes leave behind), or none.
    /// Blocks whose box depends on more are not pushed
    /// ([`stored_box_ported`]).
    fn stored_collision_box(
        &self,
        t: &PistonTile,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<AxisAlignedBB> {
        use crate::collision::CollisionShape;
        let def = self.blocks.def(t.block)?;
        let b: [f64; 6] = match CollisionShape::of_class(def.info.class, def.info.full_block) {
            CollisionShape::Empty | CollisionShape::NoBoxes => return None,
            CollisionShape::PistonBase => {
                let m = t.meta;
                let f: [f32; 6] = if m & 8 == 0 {
                    [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]
                } else {
                    match m & 7 {
                        0 => [0.0, 0.25, 0.0, 1.0, 1.0, 1.0],
                        1 => [0.0, 0.0, 0.0, 1.0, 0.75, 1.0],
                        2 => [0.0, 0.0, 0.25, 1.0, 1.0, 1.0],
                        3 => [0.0, 0.0, 0.0, 1.0, 1.0, 0.75],
                        4 => [0.25, 0.0, 0.0, 1.0, 1.0, 1.0],
                        5 => [0.0, 0.0, 0.0, 0.75, 1.0, 1.0],
                        _ => [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                    }
                };
                f.map(f64::from)
            }
            CollisionShape::PistonExtension | CollisionShape::FullCube => {
                [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]
            }
            _ => def.info.bounds,
        };
        let (fx, fy, fz) = (f64::from(x), f64::from(y), f64::from(z));
        Some(AxisAlignedBB::new(
            fx + b[0],
            fy + b[1],
            fz + b[2],
            fx + b[3],
            fy + b[4],
            fz + b[5],
        ))
    }

    pub(crate) fn store_piston_tile(&mut self, x: i32, y: i32, z: i32, t: PistonTile) {
        if let Some(c) = self.chunks.chunk_mut(x >> 4, z >> 4) {
            c.pistons.insert(local_key(x, y, z), t);
            c.modified = true;
        }
    }

    pub(crate) fn remove_piston_tile(&mut self, x: i32, y: i32, z: i32) -> Option<PistonTile> {
        let c = self.chunks.chunk_mut(x >> 4, z >> 4)?;
        c.modified = true;
        c.pistons.remove(&local_key(x, y, z))
    }
}

/// Whether a block's collision box while it moves is ported: blocks with
/// fixed bounds, pistons and air.
#[must_use]
pub fn stored_box_ported(def: &crate::block::BlockDef) -> bool {
    use crate::collision::CollisionShape;
    match CollisionShape::of_class(def.info.class, def.info.full_block) {
        CollisionShape::Empty
        | CollisionShape::NoBoxes
        | CollisionShape::FullCube
        | CollisionShape::PistonBase
        | CollisionShape::PistonExtension => true,
        CollisionShape::Bounds => {
            !def.info.overrides("setBlockBoundsBasedOnState")
                && !def.info.overrides("getCollisionBoundingBoxFromPool")
        }
        _ => false,
    }
}
