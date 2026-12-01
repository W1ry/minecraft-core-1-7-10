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
    EntityProperties, EntityRelMove, EntityTeleport, ProfilePropertyWire, SpawnPlayer,
};
use mc_world::ItemRegistry;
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

/// The tracker of the overworld's players.
#[derive(Debug, Default)]
pub struct EntityTracker {
    entries: Vec<Entry>,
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
        if w.entity_id == self.entity_id {
            return;
        }
        let Some(me) = find(players, self.entity_id) else {
            return;
        };
        let tracked = &players[me];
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

impl EntityTracker {
    /// `trackEntity(player)` when `players[index]` joins the world: its own
    /// entry, then the newcomer is offered to every other entry.
    pub fn track_player(
        &mut self,
        players: &[Player],
        index: usize,
        view_distance: i32,
        items: &ItemRegistry,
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
    pub fn update(&mut self, players: &mut [Player], items: &ItemRegistry) {
        let mut moved = Vec::new();
        for e in &mut self.entries {
            e.update_player_list(players, items);
            if e.players_updated {
                moved.push(e.entity_id);
            }
        }
        for id in moved {
            let Some(index) = find(players, id) else {
                continue;
            };
            for e in &mut self.entries {
                if e.entity_id != id {
                    e.update_player_entity(players, index, items);
                }
            }
        }
    }

    /// `func_85172_a(player, chunk)` after chunks were sent to `players[index]`:
    /// the players standing in them become visible.
    pub fn chunks_sent(
        &mut self,
        players: &[Player],
        index: usize,
        chunks: &[ChunkPos],
        items: &ItemRegistry,
    ) {
        for &pos in chunks {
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
