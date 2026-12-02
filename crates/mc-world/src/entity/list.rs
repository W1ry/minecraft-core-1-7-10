//! The world's entities: `World.loadedEntityList` (tick order) and each
//! chunk's sixteen `entityLists` (query order), with
//! `World.updateEntities` / `updateEntityWithOptionalForce`,
//! `spawnEntityInWorld` and `selectEntitiesWithinAABB`.

use mc_core::math::{AxisAlignedBB, floor_double};
use rustc_hash::FxHashMap;

use super::WorldEntity;
use super::item::EntityItem;
use crate::item::ItemRegistry;
use crate::light::{ChunkMap, Lighting};

/// Something the tracker has to know about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityEvent {
    /// `onEntityAdded`.
    Added(i32),
    /// `onEntityRemoved`.
    Removed(i32),
}

/// The entities of one world.
#[derive(Debug, Default)]
pub struct EntityList {
    /// `loadedEntityList`, in tick order.
    loaded: Vec<i32>,
    items: FxHashMap<i32, WorldEntity>,
    /// Each loaded chunk's `entityLists`.
    chunks: FxHashMap<(i32, i32), [Vec<i32>; 16]>,
    events: Vec<EntityEvent>,
    /// `Chunk.hasEntities`: chunks that have held an entity since they
    /// were loaded (they are saved whenever the world is).
    had_entities: rustc_hash::FxHashSet<(i32, i32)>,
}

fn list_index(y: f64) -> i32 {
    floor_double(y / 16.0).clamp(0, 15)
}

impl EntityList {
    /// The loaded entities' boxes, in tick order.
    #[must_use]
    pub fn boxes(&self) -> Vec<super::EntityBox> {
        self.loaded
            .iter()
            .filter_map(|id| self.items.get(id))
            .map(|e| super::EntityBox {
                id: e.base().id,
                bb: e.base().bb,
                living: false,
            })
            .collect()
    }

    /// An empty list.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The entity `id`.
    #[must_use]
    pub fn get(&self, id: i32) -> Option<&WorldEntity> {
        self.items.get(&id)
    }

    /// The entity `id`, mutably.
    pub fn get_mut(&mut self, id: i32) -> Option<&mut WorldEntity> {
        self.items.get_mut(&id)
    }

    /// The item entity `id`.
    #[must_use]
    pub fn get_item(&self, id: i32) -> Option<&EntityItem> {
        match self.items.get(&id) {
            Some(WorldEntity::Item(e)) => Some(e),
            _ => None,
        }
    }

    /// The item entity `id`, mutably.
    pub fn get_item_mut(&mut self, id: i32) -> Option<&mut EntityItem> {
        match self.items.get_mut(&id) {
            Some(WorldEntity::Item(e)) => Some(e),
            _ => None,
        }
    }

    /// Ids in `loadedEntityList` order.
    #[must_use]
    pub fn ids(&self) -> &[i32] {
        &self.loaded
    }

    /// Number of loaded entities.
    #[must_use]
    pub fn len(&self) -> usize {
        self.loaded.len()
    }

    /// No entity is loaded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.loaded.is_empty()
    }

    /// `Chunk.hasEntities` of chunk `(cx, cz)`.
    #[must_use]
    pub fn has_had_entities(&self, cx: i32, cz: i32) -> bool {
        self.had_entities.contains(&(cx, cz))
    }

    /// The additions and removals since the last call.
    pub fn take_events(&mut self) -> Vec<EntityEvent> {
        std::mem::take(&mut self.events)
    }

    /// `Chunk.addEntity`: into the chunk's list for the entity's height.
    fn add_to_chunk(&mut self, cx: i32, cz: i32, e: &mut super::Entity) {
        let i = list_index(e.pos[1]);
        e.added_to_chunk = true;
        e.chunk_coord = (cx, i, cz);
        self.had_entities.insert((cx, cz));
        self.chunks.entry((cx, cz)).or_default()[i as usize].push(e.id);
    }

    /// `Chunk.removeEntityAtIndex`.
    fn remove_from_chunk(&mut self, cx: i32, cz: i32, index: i32, id: i32) {
        if let Some(lists) = self.chunks.get_mut(&(cx, cz)) {
            let list = &mut lists[index.clamp(0, 15) as usize];
            if let Some(p) = list.iter().position(|&x| x == id) {
                list.remove(p);
            }
        }
    }

    /// `World.spawnEntityInWorld` for a non-player entity: refused when its
    /// chunk is not loaded.
    pub fn spawn<M: ChunkMap + ?Sized>(&mut self, w: &Lighting<'_, M>, mut e: WorldEntity) -> bool {
        let cx = floor_double(e.base().pos[0] / 16.0);
        let cz = floor_double(e.base().pos[2] / 16.0);
        if w.chunks.chunk(cx, cz).is_none() {
            return false;
        }
        self.add_to_chunk(cx, cz, e.base_mut());
        let id = e.base().id;
        self.loaded.push(id);
        self.items.insert(id, e);
        self.events.push(EntityEvent::Added(id));
        true
    }

    /// `Chunk.onChunkLoad` / `World.addLoadedEntities`: the entities read
    /// with chunk `(cx, cz)` join it (whatever their position) and the
    /// world.
    pub fn load_chunk(&mut self, cx: i32, cz: i32, entities: Vec<WorldEntity>) {
        self.chunks.entry((cx, cz)).or_default();
        for mut e in entities {
            self.add_to_chunk(cx, cz, e.base_mut());
            let id = e.base().id;
            self.loaded.push(id);
            self.items.insert(id, e);
            self.events.push(EntityEvent::Added(id));
        }
    }

    /// The entities chunk `(cx, cz)` saves (`Chunk.entityLists` order).
    #[must_use]
    pub fn chunk_entities(&self, cx: i32, cz: i32) -> Vec<&WorldEntity> {
        self.chunks.get(&(cx, cz)).map_or_else(Vec::new, |lists| {
            lists
                .iter()
                .flatten()
                .filter_map(|id| self.items.get(id))
                .collect()
        })
    }

    /// `Chunk.onChunkUnload` / `World.unloadEntities`: the chunk's
    /// entities leave the world (the caller saved them first).
    pub fn unload_chunk(&mut self, cx: i32, cz: i32) {
        self.had_entities.remove(&(cx, cz));
        let Some(lists) = self.chunks.remove(&(cx, cz)) else {
            return;
        };
        for id in lists.into_iter().flatten() {
            if self.items.remove(&id).is_some() {
                self.loaded.retain(|&x| x != id);
                self.events.push(EntityEvent::Removed(id));
            }
        }
    }

    /// `selectEntitiesWithinAABB(EntityItem.class, bb)`: chunk by chunk
    /// (x, then z) within two blocks, then list by list, in insertion
    /// order.
    #[must_use]
    pub fn items_within(&self, bb: &AxisAlignedBB) -> Vec<i32> {
        let mut out = Vec::new();
        let (x0, x1) = (
            floor_double((bb.min_x - 2.0) / 16.0),
            floor_double((bb.max_x + 2.0) / 16.0),
        );
        let (z0, z1) = (
            floor_double((bb.min_z - 2.0) / 16.0),
            floor_double((bb.max_z + 2.0) / 16.0),
        );
        let y0 = floor_double((bb.min_y - 2.0) / 16.0).clamp(0, 15) as usize;
        let y1 = floor_double((bb.max_y + 2.0) / 16.0).clamp(0, 15) as usize;
        for cx in x0..=x1 {
            for cz in z0..=z1 {
                let Some(lists) = self.chunks.get(&(cx, cz)) else {
                    continue;
                };
                for list in &lists[y0..=y1] {
                    for &id in list {
                        if self
                            .get_item(id)
                            .is_some_and(|e| e.base.bb.intersects_with(bb))
                        {
                            out.push(id);
                        }
                    }
                }
            }
        }
        out
    }

    /// `getEntitiesWithinAABBExcludingEntity(null, bb)`: every entity whose
    /// box meets `bb`, chunk by chunk and list by list.
    #[must_use]
    pub fn entities_within(&self, bb: &AxisAlignedBB) -> Vec<i32> {
        let mut out = Vec::new();
        let (x0, x1) = (
            floor_double((bb.min_x - 2.0) / 16.0),
            floor_double((bb.max_x + 2.0) / 16.0),
        );
        let (z0, z1) = (
            floor_double((bb.min_z - 2.0) / 16.0),
            floor_double((bb.max_z + 2.0) / 16.0),
        );
        let y0 = floor_double((bb.min_y - 2.0) / 16.0).clamp(0, 15) as usize;
        let y1 = floor_double((bb.max_y + 2.0) / 16.0).clamp(0, 15) as usize;
        for cx in x0..=x1 {
            for cz in z0..=z1 {
                let Some(lists) = self.chunks.get(&(cx, cz)) else {
                    continue;
                };
                for list in &lists[y0..=y1] {
                    for &id in list {
                        if self
                            .items
                            .get(&id)
                            .is_some_and(|e| e.base().bb.intersects_with(bb))
                        {
                            out.push(id);
                        }
                    }
                }
            }
        }
        out
    }

    /// `TileEntityPiston.func_145863_a`: the entities in `bb` are moved by
    /// `d` (`moveEntity`).
    pub fn push_within<M: ChunkMap + ?Sized>(
        &mut self,
        w: &mut Lighting<'_, M>,
        _items: &ItemRegistry,
        bb: &AxisAlignedBB,
        d: (f64, f64, f64),
    ) {
        for id in self.entities_within(bb) {
            let Some(mut e) = self.items.remove(&id) else {
                continue;
            };
            match &mut e {
                WorldEntity::Item(item) => item.move_by(w, d),
                WorldEntity::FallingBlock(f) => f.move_by(w, d),
                WorldEntity::XpOrb(o) => o.move_by(w, d),
            }
            if let Some(b) = w.entity_boxes.iter_mut().find(|b| b.id == id) {
                b.bb = e.base().bb;
            }
            self.items.insert(id, e);
        }
    }

    /// `World.updateEntities` (the regular entities): ticks each loaded
    /// entity in order, moves it between chunk lists, and drops the dead.
    pub fn update<M: ChunkMap + ?Sized>(&mut self, w: &mut Lighting<'_, M>, items: &ItemRegistry) {
        // getEntitiesWithinAABB sees every loaded entity (players come from
        // the caller), each as far as it has moved this tick.
        w.entity_boxes.retain(|b| b.living);
        let own: Vec<_> = self.boxes();
        w.entity_boxes.extend(own);
        let mut i = 0;
        while i < self.loaded.len() {
            let id = self.loaded[i];
            let Some(mut e) = self.items.remove(&id) else {
                self.loaded.remove(i);
                continue;
            };
            if !e.base().dead {
                self.update_entity(w, items, &mut e);
            }
            if let Some(b) = w.entity_boxes.iter_mut().find(|b| b.id == id) {
                b.bb = e.base().bb;
            }
            if e.base().dead {
                w.entity_boxes.retain(|b| b.id != id);
                let (cx, cy, cz) = e.base().chunk_coord;
                if e.base().added_to_chunk && w.chunks.chunk(cx, cz).is_some() {
                    self.remove_from_chunk(cx, cz, cy, id);
                }
                self.loaded.remove(i);
                self.events.push(EntityEvent::Removed(id));
                continue;
            }
            self.items.insert(id, e);
            i += 1;
        }
    }

    /// `updateEntityWithOptionalForce(entity, true)`.
    fn update_entity<M: ChunkMap + ?Sized>(
        &mut self,
        w: &mut Lighting<'_, M>,
        items: &ItemRegistry,
        entity: &mut WorldEntity,
    ) {
        let b = entity.base();
        let bx = floor_double(b.pos[0]);
        let bz = floor_double(b.pos[2]);
        if !w.check_chunks_exist(bx - 32, 0, bz - 32, bx + 32, 0, bz + 32) {
            return;
        }
        let b = entity.base_mut();
        b.last_tick_pos = b.pos;
        b.prev_yaw = b.yaw;
        b.prev_pitch = b.pitch;
        if b.added_to_chunk {
            b.ticks_existed += 1;
            match entity {
                WorldEntity::Item(e) => {
                    if e.update_before_merge(w) {
                        // searchForOtherItemsNearby.
                        let near = self.items_within(&e.base.bb.expand(0.5, 0.0, 0.5));
                        for other in near {
                            if let Some(o) = self.get_item_mut(other) {
                                e.combine(o, items);
                            }
                        }
                    }
                    e.update_after_merge(w);
                }
                WorldEntity::FallingBlock(e) => e.update(w, items),
                WorldEntity::XpOrb(e) => e.update(w),
            }
        }
        let e = entity.base_mut();
        for k in 0..3 {
            if !e.pos[k].is_finite() {
                e.pos[k] = e.last_tick_pos[k];
            }
        }
        if !e.pitch.is_finite() {
            e.pitch = e.prev_pitch;
        }
        if !e.yaw.is_finite() {
            e.yaw = e.prev_yaw;
        }
        let cx = floor_double(e.pos[0] / 16.0);
        let cy = floor_double(e.pos[1] / 16.0);
        let cz = floor_double(e.pos[2] / 16.0);
        let (ox, oy, oz) = e.chunk_coord;
        if !e.added_to_chunk || ox != cx || oy != cy || oz != cz {
            if e.added_to_chunk && w.chunks.chunk(ox, oz).is_some() {
                self.remove_from_chunk(ox, oz, oy, e.id);
            }
            if w.chunks.chunk(cx, cz).is_some() {
                self.add_to_chunk(cx, cz, e);
            } else {
                e.added_to_chunk = false;
            }
        }
    }
}
