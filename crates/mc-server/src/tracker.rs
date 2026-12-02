//! `EntityTracker` / `EntityTrackerEntry` for players: who sees whom, and
//! the spawn, movement, look, head, metadata and attribute packets.
//!
//! A player entry tracks with range `min(512, viewDistance * 16 - 16)` and
//! update frequency 2, without velocity updates. A watcher starts seeing a
//! player when it is within range (by the last encoded position) and has
//! already received the chunk the player stands in; it stops when out of
//! range or either leaves.

use mc_core::math::{EntitySize, floor_double, floor_float};
use mc_protocol::packets::play::PlayClientbound;
use mc_protocol::packets::play::clientbound::{
    DestroyEntities, EntityEquipment, EntityHeadLook, EntityLook, EntityLookMove, EntityMetadata,
    EntityProperties, EntityRelMove, EntityTeleport, EntityVelocity, ProfilePropertyWire,
    SpawnExperienceOrb, SpawnObject, SpawnPlayer,
};
use mc_world::ItemRegistry;
use mc_world::entity::WorldEntity;
use mc_world::entity::list::EntityList;
use rustc_hash::FxHashSet;

use crate::entity::equipment;
use crate::inventory::wire_stack;
use crate::player::Player;
use crate::world::ChunkPos;

/// `trackEntity(player, 512, 2)`.
const PLAYER_RANGE: i32 = 512;
const PLAYER_FREQUENCY: i32 = 2;
/// Players are 0.6 wide.
const PLAYER_SIZE: EntitySize = EntitySize::Size2;

/// `rotation * 256 / 360` in `float`, floored (tracker encoding).
fn angle(degrees: f32) -> i32 {
    floor_float(degrees * 256.0 / 360.0)
}

/// `EntityTrackerEntry` of one player.
#[derive(Debug, Clone)]
struct Entry {
    entity_id: i32,
    range: i32,
    encoded: (i32, i32, i32),
    yaw: i32,
    pitch: i32,
    head: i32,
    update_counter: i32,
    last_pos: (f64, f64, f64),
    first_update_done: bool,
    ticks_since_teleport: i32,
    players_updated: bool,
    /// Entity ids of the players that see this one.
    tracking: FxHashSet<i32>,
}

/// The tracker of the overworld's players and item entities.
#[derive(Debug, Default)]
pub struct EntityTracker {
    entries: Vec<Entry>,
    objects: Vec<ObjectEntry>,
}

fn find(players: &[Player], entity_id: i32) -> Option<usize> {
    players.iter().position(|p| p.entity_id == entity_id)
}

/// `S0CPacketSpawnPlayer(player)`.
fn spawn_packet(p: &Player, items: &ItemRegistry) -> SpawnPlayer {
    let held = p
        .inventory
        .current_stack()
        .and_then(|s| items.get(i32::from(s.item)))
        .map_or(0, |i| i.id as i16);
    spawn_player_packet(p.entity_id, &p.profile, p.pos, p.rotation, held, &p.entity)
}

/// `S0CPacketSpawnPlayer` from the player's parts: position floored to
/// 1/32 blocks, rotation truncated (not floored) to 1/256 turns, the held
/// item id (0 for none) and every watched value.
#[must_use]
pub fn spawn_player_packet(
    entity_id: i32,
    profile: &mc_core::GameProfile,
    pos: (f64, f64, f64),
    rotation: (f32, f32),
    held_item: i16,
    entity: &crate::entity::PlayerEntity,
) -> SpawnPlayer {
    SpawnPlayer {
        entity_id,
        uuid: profile
            .id
            .map(|id| id.hyphenated().to_string())
            .unwrap_or_default(),
        name: profile.name.clone(),
        properties: profile
            .properties
            .iter()
            .map(|prop| ProfilePropertyWire {
                name: prop.name.clone(),
                value: prop.value.clone(),
                signature: prop.signature.clone().unwrap_or_default(),
            })
            .collect(),
        x: floor_double(pos.0 * 32.0),
        y: floor_double(pos.1 * 32.0),
        z: floor_double(pos.2 * 32.0),
        yaw: (rotation.0 * 256.0 / 360.0) as i32 as i8,
        pitch: (rotation.1 * 256.0 / 360.0) as i32 as i8,
        current_item: held_item,
        metadata: entity.watcher.all(),
    }
}

/// `chunkCoordX/Z`.
fn chunk_of(p: &Player) -> ChunkPos {
    (floor_double(p.pos.0 / 16.0), floor_double(p.pos.2 / 16.0))
}

/// `isPlayerWatchingChunk`: the watcher's chunk at `pos` was sent.
fn has_chunk(watcher: &Player, pos: ChunkPos) -> bool {
    watcher.watching.contains(&pos) && !watcher.chunk_queue.contains(&pos)
}

impl Entry {
    fn new(p: &Player, range: i32) -> Self {
        Self {
            entity_id: p.entity_id,
            range,
            encoded: (
                floor_double(p.pos.0 * 32.0),
                floor_double(p.pos.1 * 32.0),
                floor_double(p.pos.2 * 32.0),
            ),
            yaw: angle(p.rotation.0),
            pitch: angle(p.rotation.1),
            head: angle(p.entity.head_yaw),
            update_counter: 0,
            last_pos: (0.0, 0.0, 0.0),
            first_update_done: false,
            ticks_since_teleport: 0,
            players_updated: false,
            tracking: FxHashSet::default(),
        }
    }

    fn send(&self, players: &[Player], packet: &PlayClientbound) {
        for p in players {
            if self.tracking.contains(&p.entity_id) {
                p.connection.send(packet.clone());
            }
        }
    }

    /// `func_151261_b`: the trackers and the player itself.
    fn send_with_self(&self, players: &[Player], packet: &PlayClientbound) {
        self.send(players, packet);
        if let Some(i) = find(players, self.entity_id) {
            players[i].connection.send(packet.clone());
        }
    }

    /// `updatePlayerEntity(watcher)`.
    fn update_player_entity(&mut self, players: &[Player], watcher: usize, items: &ItemRegistry) {
        let w = &players[watcher];
        if w.removed || w.entity_id == self.entity_id {
            return;
        }
        let Some(me) = find(players, self.entity_id) else {
            return;
        };
        let tracked = &players[me];
        if tracked.removed {
            return;
        }
        // (double) (encodedPosX / 32): integer division first.
        let dx = w.pos.0 - f64::from(self.encoded.0 / 32);
        let dz = w.pos.2 - f64::from(self.encoded.2 / 32);
        let r = f64::from(self.range);
        if dx >= -r && dx <= r && dz >= -r && dz <= r {
            if !self.tracking.contains(&w.entity_id) && has_chunk(w, chunk_of(tracked)) {
                self.tracking.insert(w.entity_id);
                w.connection.send(spawn_packet(tracked, items));
                w.connection.send(EntityMetadata {
                    entity_id: tracked.entity_id,
                    metadata: tracked.entity.watcher.all(),
                });
                w.connection.send(EntityProperties {
                    entity_id: tracked.entity_id,
                    attributes: tracked.entity.watched_attributes(),
                });
                for slot in 0..5 {
                    if let Some(stack) = equipment(&tracked.inventory, slot) {
                        w.connection.send(EntityEquipment {
                            entity_id: tracked.entity_id,
                            slot: slot as i16,
                            stack: wire_stack(Some(&stack), items),
                        });
                    }
                }
            }
        } else if self.tracking.remove(&w.entity_id) {
            // func_152339_d: players are destroyed at once.
            w.connection.send(DestroyEntities {
                ids: vec![self.entity_id],
            });
        }
    }

    /// `updatePlayerList(players)`.
    fn update_player_list(&mut self, players: &mut [Player], items: &ItemRegistry) {
        self.players_updated = false;
        let Some(me) = find(players, self.entity_id) else {
            return;
        };
        let pos = players[me].pos;
        let (lx, ly, lz) = self.last_pos;
        let moved = (pos.0 - lx).powi(2) + (pos.1 - ly).powi(2) + (pos.2 - lz).powi(2);
        if !self.first_update_done || moved > 16.0 {
            self.last_pos = pos;
            self.first_update_done = true;
            self.players_updated = true;
            for i in 0..players.len() {
                self.update_player_entity(players, i, items);
            }
        }
        if self.update_counter % PLAYER_FREQUENCY == 0 || players[me].entity.watcher.has_changed() {
            self.ticks_since_teleport += 1;
            let p = &players[me];
            let x = PLAYER_SIZE.multiply_by_32_and_round(p.pos.0);
            let y = floor_double(p.pos.1 * 32.0);
            let z = PLAYER_SIZE.multiply_by_32_and_round(p.pos.2);
            let yaw = angle(p.rotation.0);
            let pitch = angle(p.rotation.1);
            // Java int arithmetic: wraps, and Math.abs(MIN_VALUE) stays negative
            // (client-sent rotations may be infinite).
            let (dx, dy, dz) = (
                x.wrapping_sub(self.encoded.0),
                y.wrapping_sub(self.encoded.1),
                z.wrapping_sub(self.encoded.2),
            );
            let moved = dx.wrapping_abs() >= 4
                || dy.wrapping_abs() >= 4
                || dz.wrapping_abs() >= 4
                || self.update_counter % 60 == 0;
            let looked = yaw.wrapping_sub(self.yaw).wrapping_abs() >= 4
                || pitch.wrapping_sub(self.pitch).wrapping_abs() >= 4;
            let mut packet: Option<PlayClientbound> = None;
            if self.update_counter > 0 {
                let small = (-128..128).contains(&dx)
                    && (-128..128).contains(&dy)
                    && (-128..128).contains(&dz);
                if small && self.ticks_since_teleport <= 400 {
                    let id = self.entity_id;
                    packet = match (moved, looked) {
                        (true, true) => Some(
                            EntityLookMove {
                                entity_id: id,
                                dx: dx as i8,
                                dy: dy as i8,
                                dz: dz as i8,
                                yaw: yaw as i8,
                                pitch: pitch as i8,
                            }
                            .into(),
                        ),
                        (true, false) => Some(
                            EntityRelMove {
                                entity_id: id,
                                dx: dx as i8,
                                dy: dy as i8,
                                dz: dz as i8,
                            }
                            .into(),
                        ),
                        (false, true) => Some(
                            EntityLook {
                                entity_id: id,
                                yaw: yaw as i8,
                                pitch: pitch as i8,
                            }
                            .into(),
                        ),
                        (false, false) => None,
                    };
                } else {
                    self.ticks_since_teleport = 0;
                    packet = Some(
                        EntityTeleport {
                            entity_id: self.entity_id,
                            x,
                            y,
                            z,
                            yaw: yaw as i8,
                            pitch: pitch as i8,
                        }
                        .into(),
                    );
                }
            }
            if let Some(packet) = packet {
                self.send(players, &packet);
            }
            // sendMetadataToAllAssociatedPlayers
            if let Some(changed) = players[me].entity.watcher.take_changed() {
                let packet = EntityMetadata {
                    entity_id: self.entity_id,
                    metadata: changed,
                }
                .into();
                self.send_with_self(players, &packet);
            }
            let dirty = players[me].entity.take_dirty_attributes();
            if !dirty.is_empty() {
                let packet = EntityProperties {
                    entity_id: self.entity_id,
                    attributes: dirty,
                }
                .into();
                self.send_with_self(players, &packet);
            }
            if moved {
                self.encoded = (x, y, z);
            }
            if looked {
                self.yaw = yaw;
                self.pitch = pitch;
            }
            let head = angle(players[me].entity.head_yaw);
            if head.wrapping_sub(self.head).wrapping_abs() >= 4 {
                self.send(
                    players,
                    &EntityHeadLook {
                        entity_id: self.entity_id,
                        head_yaw: head as i8,
                    }
                    .into(),
                );
                self.head = head;
            }
        }
        self.update_counter = self.update_counter.wrapping_add(1);
    }
}

/// `trackEntity`: `addEntityToTracker(item, 64, 20, true)`,
/// `addEntityToTracker(fallingBlock, 160, 20, true)` and
/// `addEntityToTracker(xpOrb, 160, 20, true)`.
const ITEM_RANGE: i32 = 64;
const FALLING_RANGE: i32 = 160;
const OBJECT_FREQUENCY: i32 = 20;

/// `EntityTrackerEntry` of a non-player entity (an item entity).
#[derive(Debug, Clone)]
struct ObjectEntry {
    entity_id: i32,
    range: i32,
    frequency: i32,
    send_velocity: bool,
    encoded: (i32, i32, i32),
    yaw: i32,
    pitch: i32,
    last_motion: [f64; 3],
    update_counter: i32,
    last_pos: [f64; 3],
    first_update_done: bool,
    ticks_since_teleport: i32,
    tracking: FxHashSet<i32>,
}

/// `EntityTrackerEntry.func_151260_c`: `S0E` of an item (type 2, data 1)
/// or a falling block (type 70, data `block | metadata << 16`), `S11` of an
/// experience orb.
fn spawn_object_packet(e: &WorldEntity) -> PlayClientbound {
    let b = e.base();
    let (kind, data) = match e {
        WorldEntity::Item(_) => (2, 1),
        WorldEntity::FallingBlock(f) => (70, i32::from(f.block) | f.metadata << 16),
        WorldEntity::XpOrb(o) => {
            return SpawnExperienceOrb::new(b.id, b.pos, o.value).into();
        }
    };
    SpawnObject::new(b.id, kind, data, b.pos, b.yaw, b.pitch, b.motion).into()
}

impl ObjectEntry {
    fn new(e: &WorldEntity, range: i32, frequency: i32, send_velocity: bool) -> Self {
        let b = e.base();
        Self {
            entity_id: b.id,
            range,
            frequency,
            send_velocity,
            encoded: (
                floor_double(b.pos[0] * 32.0),
                floor_double(b.pos[1] * 32.0),
                floor_double(b.pos[2] * 32.0),
            ),
            yaw: angle(b.yaw),
            pitch: angle(b.pitch),
            last_motion: [0.0; 3],
            update_counter: 0,
            last_pos: [0.0; 3],
            first_update_done: false,
            ticks_since_teleport: 0,
            tracking: FxHashSet::default(),
        }
    }

    fn send(&self, players: &[Player], packet: &PlayClientbound) {
        for p in players {
            if self.tracking.contains(&p.entity_id) {
                p.connection.send(packet.clone());
            }
        }
    }

    /// `updatePlayerEntity(watcher)`.
    fn update_player_entity(&mut self, players: &mut [Player], watcher: usize, e: &WorldEntity) {
        let w = &mut players[watcher];
        if w.removed {
            return;
        }
        let dx = w.pos.0 - f64::from(self.encoded.0 / 32);
        let dz = w.pos.2 - f64::from(self.encoded.2 / 32);
        let r = f64::from(self.range);
        if dx >= -r && dx <= r && dz >= -r && dz <= r {
            let (cx, _, cz) = e.base().chunk_coord;
            if !self.tracking.contains(&w.entity_id) && has_chunk(w, (cx, cz)) {
                self.tracking.insert(w.entity_id);
                w.connection.send(spawn_object_packet(e));
                w.connection.send(EntityMetadata {
                    entity_id: e.base().id,
                    metadata: e.base().watcher.all(),
                });
                self.last_motion = e.base().motion;
                if self.send_velocity {
                    w.connection
                        .send(EntityVelocity::new(e.base().id, e.base().motion));
                }
            }
        } else if self.tracking.remove(&w.entity_id) {
            // func_152339_d: queued for the next player update.
            w.destroyed.push(self.entity_id);
        }
    }

    /// `updatePlayerList(players)` for an entity that rides nothing.
    fn update_player_list(&mut self, players: &mut [Player], e: &mut WorldEntity) {
        let pos = e.base().pos;
        let [lx, ly, lz] = self.last_pos;
        let moved = (pos[0] - lx).powi(2) + (pos[1] - ly).powi(2) + (pos[2] - lz).powi(2);
        if !self.first_update_done || moved > 16.0 {
            self.last_pos = pos;
            self.first_update_done = true;
            for i in 0..players.len() {
                self.update_player_entity(players, i, e);
            }
        }
        if self.update_counter % self.frequency == 0 || e.base().watcher.has_changed() {
            self.ticks_since_teleport += 1;
            let b = e.base();
            let x = b.size.multiply_by_32_and_round(pos[0]);
            let y = floor_double(pos[1] * 32.0);
            let z = b.size.multiply_by_32_and_round(pos[2]);
            let yaw = angle(b.yaw);
            let pitch = angle(b.pitch);
            let (dx, dy, dz) = (
                x.wrapping_sub(self.encoded.0),
                y.wrapping_sub(self.encoded.1),
                z.wrapping_sub(self.encoded.2),
            );
            let moved = dx.wrapping_abs() >= 4
                || dy.wrapping_abs() >= 4
                || dz.wrapping_abs() >= 4
                || self.update_counter % 60 == 0;
            let looked = yaw.wrapping_sub(self.yaw).wrapping_abs() >= 4
                || pitch.wrapping_sub(self.pitch).wrapping_abs() >= 4;
            let id = self.entity_id;
            let mut packet: Option<PlayClientbound> = None;
            if self.update_counter > 0 {
                let small = (-128..128).contains(&dx)
                    && (-128..128).contains(&dy)
                    && (-128..128).contains(&dz);
                if small && self.ticks_since_teleport <= 400 {
                    packet = match (moved, looked) {
                        (true, true) => Some(
                            EntityLookMove {
                                entity_id: id,
                                dx: dx as i8,
                                dy: dy as i8,
                                dz: dz as i8,
                                yaw: yaw as i8,
                                pitch: pitch as i8,
                            }
                            .into(),
                        ),
                        (true, false) => Some(
                            EntityRelMove {
                                entity_id: id,
                                dx: dx as i8,
                                dy: dy as i8,
                                dz: dz as i8,
                            }
                            .into(),
                        ),
                        (false, true) => Some(
                            EntityLook {
                                entity_id: id,
                                yaw: yaw as i8,
                                pitch: pitch as i8,
                            }
                            .into(),
                        ),
                        (false, false) => None,
                    };
                } else {
                    self.ticks_since_teleport = 0;
                    packet = Some(
                        EntityTeleport {
                            entity_id: id,
                            x,
                            y,
                            z,
                            yaw: yaw as i8,
                            pitch: pitch as i8,
                        }
                        .into(),
                    );
                }
            }
            if self.send_velocity {
                let m = b.motion;
                let d = [
                    m[0] - self.last_motion[0],
                    m[1] - self.last_motion[1],
                    m[2] - self.last_motion[2],
                ];
                let change = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
                if change > 0.02 * 0.02
                    || (change > 0.0 && m[0] == 0.0 && m[1] == 0.0 && m[2] == 0.0)
                {
                    self.last_motion = m;
                    self.send(players, &EntityVelocity::new(id, m).into());
                }
            }
            if let Some(packet) = packet {
                self.send(players, &packet);
            }
            // sendMetadataToAllAssociatedPlayers (an item is no player, so
            // only the trackers get it).
            if let Some(changed) = e.base_mut().watcher.take_changed() {
                self.send(
                    players,
                    &EntityMetadata {
                        entity_id: id,
                        metadata: changed,
                    }
                    .into(),
                );
            }
            if moved {
                self.encoded = (x, y, z);
            }
            if looked {
                self.yaw = yaw;
                self.pitch = pitch;
            }
            // An item's head yaw is always 0: no S19.
        }
        self.update_counter = self.update_counter.wrapping_add(1);
        if e.base().velocity_changed {
            self.send(
                players,
                &EntityVelocity::new(self.entity_id, e.base().motion).into(),
            );
            e.base_mut().velocity_changed = false;
        }
    }
}

impl EntityTracker {
    /// `trackEntity(entity)` for an item or falling block joining the
    /// world: an entry, offered to every player.
    pub fn track_object(
        &mut self,
        players: &mut [Player],
        entities: &EntityList,
        entity_id: i32,
        view_distance: i32,
    ) {
        let Some(e) = entities.get(entity_id) else {
            return;
        };
        if self.objects.iter().any(|o| o.entity_id == entity_id) {
            return;
        }
        let range = match e {
            WorldEntity::Item(_) => ITEM_RANGE,
            WorldEntity::FallingBlock(_) | WorldEntity::XpOrb(_) => FALLING_RANGE,
        };
        // maxTrackingDistanceThreshold: the view distance.
        let range = range.min(view_distance * 16 - 16);
        let mut entry = ObjectEntry::new(e, range, OBJECT_FREQUENCY, true);
        for i in 0..players.len() {
            entry.update_player_entity(players, i, e);
        }
        self.objects.push(entry);
    }

    /// `removeEntityFromAllTrackingPlayers(entity)` when it leaves the
    /// world: its watchers queue its destruction.
    pub fn untrack_object(&mut self, players: &mut [Player], entity_id: i32) {
        if let Some(pos) = self.objects.iter().position(|o| o.entity_id == entity_id) {
            let entry = self.objects.remove(pos);
            for p in players.iter_mut() {
                if entry.tracking.contains(&p.entity_id) {
                    p.destroyed.push(entity_id);
                }
            }
        }
    }

    /// `trackEntity(player)` when `players[index]` joins the world: its own
    /// entry, then the newcomer is offered to every other entry.
    pub fn track_player(
        &mut self,
        players: &mut [Player],
        index: usize,
        view_distance: i32,
        items: &ItemRegistry,
        entities: &EntityList,
    ) {
        let range = PLAYER_RANGE.min(view_distance * 16 - 16);
        let mut entry = Entry::new(&players[index], range);
        for i in 0..players.len() {
            entry.update_player_entity(players, i, items);
        }
        self.entries.push(entry);
        let newcomer = players[index].entity_id;
        for e in &mut self.entries {
            if e.entity_id != newcomer {
                e.update_player_entity(players, index, items);
            }
        }
        for o in &mut self.objects {
            if let Some(e) = entities.get(o.entity_id) {
                o.update_player_entity(players, index, e);
            }
        }
    }

    /// `untrackEntity(player)` when it leaves: it stops seeing the others,
    /// and the players seeing it get `S13`. `players` still contains it.
    pub fn untrack_player(&mut self, players: &[Player], entity_id: i32) {
        let leaving = find(players, entity_id);
        for e in &mut self.entries {
            if e.tracking.remove(&entity_id)
                && let Some(i) = leaving
            {
                players[i].connection.send(DestroyEntities {
                    ids: vec![e.entity_id],
                });
            }
        }
        for o in &mut self.objects {
            o.tracking.remove(&entity_id);
        }
        if let Some(pos) = self.entries.iter().position(|e| e.entity_id == entity_id) {
            let entry = self.entries.remove(pos);
            for p in players {
                if entry.tracking.contains(&p.entity_id) {
                    p.connection.send(DestroyEntities {
                        ids: vec![entity_id],
                    });
                }
            }
        }
    }

    /// `updateTrackedEntities()`: every entry, then players whose entry
    /// re-checked its watchers are offered to the other entries.
    pub fn update(
        &mut self,
        players: &mut [Player],
        items: &ItemRegistry,
        entities: &mut EntityList,
    ) {
        let mut moved = Vec::new();
        for e in &mut self.entries {
            e.update_player_list(players, items);
            if e.players_updated {
                moved.push(e.entity_id);
            }
        }
        for o in &mut self.objects {
            if let Some(e) = entities.get_mut(o.entity_id) {
                o.update_player_list(players, e);
            }
        }
        for id in moved {
            let Some(index) = find(players, id) else {
                continue;
            };
            if players[index].removed {
                continue;
            }
            for e in &mut self.entries {
                if e.entity_id != id {
                    e.update_player_entity(players, index, items);
                }
            }
            for o in &mut self.objects {
                if let Some(e) = entities.get(o.entity_id) {
                    o.update_player_entity(players, index, e);
                }
            }
        }
    }

    /// `func_85172_a(player, chunk)` after chunks were sent to `players[index]`:
    /// the players standing in them become visible.
    pub fn chunks_sent(
        &mut self,
        players: &mut [Player],
        index: usize,
        chunks: &[ChunkPos],
        items: &ItemRegistry,
        entities: &EntityList,
    ) {
        for &pos in chunks {
            for o in &mut self.objects {
                if let Some(e) = entities.get(o.entity_id) {
                    let (cx, _, cz) = e.base().chunk_coord;
                    if (cx, cz) == pos {
                        o.update_player_entity(players, index, e);
                    }
                }
            }
            for e in &mut self.entries {
                if e.entity_id == players[index].entity_id {
                    continue;
                }
                let in_chunk =
                    find(players, e.entity_id).is_some_and(|i| chunk_of(&players[i]) == pos);
                if in_chunk {
                    e.update_player_entity(players, index, items);
                }
            }
        }
    }

    /// `sendToAllTrackingEntity(entity, packet)`: the players seeing it.
    pub fn send_to_tracking(&self, players: &[Player], entity_id: i32, packet: &PlayClientbound) {
        if let Some(e) = self.entries.iter().find(|e| e.entity_id == entity_id) {
            e.send(players, packet);
        } else if let Some(o) = self.objects.iter().find(|o| o.entity_id == entity_id) {
            o.send(players, packet);
        }
    }

    /// Whether `watcher` currently sees `entity_id`.
    #[must_use]
    pub fn is_tracking(&self, entity_id: i32, watcher: i32) -> bool {
        self.entries
            .iter()
            .any(|e| e.entity_id == entity_id && e.tracking.contains(&watcher))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn infinite_rotations_wrap_like_java() {
        // floor_float(-inf): (int) gives MIN_VALUE, then MIN_VALUE - 1 wraps.
        assert_eq!(angle(f32::INFINITY), i32::MAX);
        assert_eq!(angle(f32::NEG_INFINITY), i32::MAX);
        assert_eq!(angle(f32::NAN), 0);
        // Math.abs(Integer.MIN_VALUE) stays negative: no update.
        assert!(i32::MAX.wrapping_sub(-1).wrapping_abs() < 4);
        assert!(i32::MAX.wrapping_sub(0).wrapping_abs() >= 4);
    }
}
