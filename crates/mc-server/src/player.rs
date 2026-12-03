//! `EntityPlayerMP` + the Phase A part of `NetHandlerPlayServer` and the
//! per-player half of `PlayerManager` (watched chunks in spiral order).

use mc_core::GameProfile;
use mc_core::chat::ChatComponent;
use mc_network::{InboundEvent, PlayConnection};
use mc_protocol::packets::play::{PlayerAbilities, clientbound};
use mc_protocol::types::GameType;
use mc_world::edit::WorldSound;
use mc_world::{ItemRegistry, PlayerInventory, PlayerWindow};
use rustc_hash::FxHashSet;
use tokio::sync::mpsc;
use tracing::warn;

use crate::entity::PlayerEntity;
use crate::world::{ChunkPos, World};

/// `S26PacketMapChunkBulk.func_149258_c()`: chunks sent per player per tick.
pub const CHUNKS_PER_TICK: usize = 5;

/// `xzDirectionsConst` in `PlayerManager`.
const SPIRAL: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];

/// `(int) pos >> 4`: Java truncates toward zero before shifting.
fn chunk_coord(pos: f64) -> i32 {
    (pos as i32) >> 4
}

/// `PlayerManager.overlaps`.
fn overlaps(x: i32, z: i32, cx: i32, cz: i32, radius: i32) -> bool {
    let dx = x - cx;
    let dz = z - cz;
    (-radius..=radius).contains(&dx) && (-radius..=radius).contains(&dz)
}

/// The members of `pending` in `filterChunkLoadQueue` order: the centre,
/// then a square spiral (`+x`, `+z`, `-x`, `-z`, growing legs) and a final
/// straight leg. Chunks outside the spiral are dropped, as in vanilla.
fn spiral_order(cx: i32, cz: i32, radius: i32, pending: &FxHashSet<ChunkPos>) -> Vec<ChunkPos> {
    let mut ordered = Vec::with_capacity(pending.len());
    let mut push = |pos: ChunkPos| {
        if pending.contains(&pos) {
            ordered.push(pos);
        }
    };
    push((cx, cz));
    let (mut ox, mut oz, mut dir) = (0, 0, 0usize);
    for leg in 1..=radius * 2 {
        for _ in 0..2 {
            let (dx, dz) = SPIRAL[dir % 4];
            dir += 1;
            for _ in 0..leg {
                ox += dx;
                oz += dz;
                push((cx + ox, cz + oz));
            }
        }
    }
    let (dx, dz) = SPIRAL[dir % 4];
    for _ in 0..radius * 2 {
        ox += dx;
        oz += dz;
        push((cx + ox, cz + oz));
    }
    ordered
}

/// Keep-alive bookkeeping (`NetHandlerPlayServer`).
#[derive(Debug, Default)]
struct KeepAlive {
    network_tick_count: i64,
    last_sent_tick: i64,
    last_sent_millis: i64,
    key: i32,
}

/// Values last synchronised with the client (`EntityPlayerMP.onUpdateEntity`).
#[derive(Debug)]
struct SentStats {
    health: f32,
    food: i32,
    was_hungry: bool,
    experience_total: i32,
}

/// One connected player.
#[derive(Debug)]
pub struct Player {
    /// Resolved profile.
    pub profile: GameProfile,
    /// Entity id (`Entity.nextEntityID`).
    pub entity_id: i32,
    /// Outbound handle.
    pub connection: PlayConnection,
    /// Inbound events.
    pub inbound: mpsc::Receiver<InboundEvent>,
    /// Feet position.
    pub pos: (f64, f64, f64),
    /// Yaw / pitch.
    pub rotation: (f32, f32),
    /// `onGround`.
    pub on_ground: bool,
    /// Game mode.
    pub game_type: GameType,
    /// Smoothed round-trip time in ms (`EntityPlayerMP.ping`).
    pub ping: i32,
    /// Health, absorption, hurt timers and `FoodStats`.
    pub living: mc_world::living::PlayerHealth,
    /// `getCombatTracker()`.
    pub(crate) combat: mc_world::living::CombatTracker,
    /// `fallDistance`.
    pub(crate) fall_distance: f32,
    /// `inWater` (updated by `handleWaterMovement`).
    pub(crate) in_water: bool,
    /// `Entity.fire` (`> 0`: burning ticks left; `<= 0`: `-fireResistance` = -20).
    pub(crate) fire: i32,
    /// `Entity.getAir()` (watched object 1, 300 max, -20 drowns).
    pub(crate) air: i32,
    /// `field_147101_bU`: ticks of spawn protection left.
    pub(crate) spawn_invulnerable: i32,
    /// Dead and taken out of the world (`setDead`), waiting to respawn.
    pub removed: bool,
    /// `ticksExisted` (counted once per server tick).
    pub(crate) ticks_existed: i32,
    /// `xpCooldown`: ticks before the next orb may be taken.
    pub(crate) xp_cooldown: i32,
    /// `field_82249_h`: when the last level-up sound played.
    pub(crate) last_levelup_tick: i32,
    /// `ItemInWorldManager`'s survival digging.
    pub(crate) dig: mc_world::dig::DigState,
    pub(crate) experience_total: i32,
    pub(crate) experience_level: i32,
    pub(crate) experience_bar: f32,
    /// `PlayerCapabilities.isFlying`.
    pub(crate) flying: bool,
    /// `InventoryPlayer`.
    pub inventory: PlayerInventory,
    /// `theInventoryEnderChest` (kept across respawns, saved as `EnderItems`).
    pub ender_inventory: mc_world::inventory::EnderInventory,
    /// `inventoryContainer` as last sent to the client.
    pub(crate) window: PlayerWindow,
    /// `openContainer` when a non-0 window is open (`None` = window 0).
    pub(crate) open_container: Option<crate::inventory::OpenContainer>,
    /// `EntityPlayerMP.currentWindowId` (cycles 1..=100).
    pub(crate) current_window_id: u8,
    /// `NetHandlerPlayServer.field_147372_n`: `(window_id, action_number)`
    /// of the last rejected `C0E` awaiting `C0F`.
    pub(crate) pending_transaction: Option<(u8, i16)>,
    /// What other players see: watcher, attributes, swing, head, equipment.
    pub entity: PlayerEntity,
    /// `NetHandlerPlayServer.itemDropThreshold`: creative drop spam guard.
    pub(crate) item_drop_threshold: i32,
    /// The player file as last loaded or saved; keys this server does not
    /// model yet (effects, ender chest, attributes, ...) are written back
    /// unchanged.
    pub(crate) saved: Option<mc_core::nbt::NbtCompound>,
    sent: SentStats,
    /// `NetHandlerPlayServer.hasMoved`: false until the client confirms a teleport.
    has_moved: bool,
    last_pos: (f64, f64, f64),
    /// `managedPosX/Z`: position chunks were last recomputed at.
    managed_pos: (f64, f64),
    /// `loadedChunks`: chunks still to send, in spiral order.
    pub chunk_queue: Vec<ChunkPos>,
    /// Chunks this player watches (`PlayerInstance.playersWatchingChunk`).
    pub watching: FxHashSet<ChunkPos>,
    keep_alive: KeepAlive,
    /// `destroyedItemsNetCache`: non-player entities this player stopped
    /// seeing, sent as `S13` on its next update.
    pub destroyed: Vec<i32>,
    /// `Entity.rand`.
    pub rand: mc_core::JavaRandom,
    /// The connection reported its end; remove the player this tick.
    pub disconnected: Option<ChatComponent>,
    /// Kicked: further packets from this client are ignored (vanilla
    /// stops reading with `disableAutoRead`).
    pub kicked: bool,
}

/// Monotonic milliseconds (`System.nanoTime() / 1000000`).
pub fn nano_millis() -> i64 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static START: OnceLock<Instant> = OnceLock::new();
    let start = *START.get_or_init(Instant::now);
    // Offset so keys look like vanilla's large millisecond values.
    1_000_000 + start.elapsed().as_millis() as i64
}

impl Player {
    /// `boundingBox`: the player's box at its position.
    #[must_use]
    pub fn bounding_box(&self) -> mc_core::math::AxisAlignedBB {
        crate::server::interaction::player_box(self.pos)
    }

    /// A freshly logged-in player at `pos`.
    pub fn new(
        profile: GameProfile,
        entity_id: i32,
        connection: PlayConnection,
        inbound: mpsc::Receiver<InboundEvent>,
        pos: (f64, f64, f64),
        game_type: GameType,
    ) -> Self {
        Self {
            profile,
            entity_id,
            connection,
            inbound,
            pos,
            rotation: (0.0, 0.0),
            on_ground: false,
            game_type,
            ping: 0,
            living: mc_world::living::PlayerHealth::default(),
            combat: mc_world::living::CombatTracker::default(),
            fall_distance: 0.0,
            in_water: false,
            fire: -20,
            air: 300,
            spawn_invulnerable: 60,
            removed: false,
            ticks_existed: 0,
            xp_cooldown: 0,
            last_levelup_tick: 0,
            dig: mc_world::dig::DigState::default(),
            experience_total: 0,
            experience_level: 0,
            experience_bar: 0.0,
            flying: false,
            inventory: PlayerInventory::default(),
            ender_inventory: mc_world::inventory::EnderInventory::default(),
            window: PlayerWindow::default(),
            open_container: None,
            current_window_id: 0,
            pending_transaction: None,
            item_drop_threshold: 0,
            entity: PlayerEntity::new(0.0),
            saved: None,
            sent: SentStats {
                health: -1.0e8,
                food: -99_999_999,
                was_hungry: true,
                experience_total: -99_999_999,
            },
            has_moved: false,
            last_pos: pos,
            managed_pos: (pos.0, pos.2),
            chunk_queue: Vec::new(),
            watching: FxHashSet::default(),
            keep_alive: KeepAlive::default(),
            disconnected: None,
            kicked: false,
            destroyed: Vec::new(),
            rand: mc_core::JavaRandom::new_unseeded(),
        }
    }

    /// `EntityPlayerMP.onUpdate`: the queued entity removals, at most 127
    /// per `S13`.
    pub fn flush_destroyed(&mut self) {
        while !self.destroyed.is_empty() {
            let n = self.destroyed.len().min(127);
            let ids: Vec<i32> = self.destroyed.drain(..n).collect();
            self.connection.send(clientbound::DestroyEntities { ids });
        }
    }

    /// `NetHandlerPlayServer.hasMoved`: the client confirmed the last
    /// teleport.
    #[must_use]
    pub fn has_moved(&self) -> bool {
        self.has_moved
    }

    /// Player name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.profile.name
    }

    /// `EntityPlayer.xpBarCap`: experience from this level to the next.
    fn xp_bar_cap(&self) -> i32 {
        let level = self.experience_level;
        if level >= 30 {
            62 + (level - 30) * 7
        } else if level >= 15 {
            17 + (level - 15) * 3
        } else {
            17
        }
    }

    /// `EntityPlayer.addExperience`: the score, the bar and the levels it
    /// fills (with the level-up sound every fifth level).
    pub(crate) fn add_experience(&mut self, amount: i32, world: &mut World) {
        let score = self.entity.score().wrapping_add(amount);
        self.entity.set_score(score);
        let amount = amount.min(i32::MAX - self.experience_total);
        self.experience_bar += amount as f32 / self.xp_bar_cap() as f32;
        self.experience_total = self.experience_total.wrapping_add(amount);
        while self.experience_bar >= 1.0 {
            self.experience_bar = (self.experience_bar - 1.0) * self.xp_bar_cap() as f32;
            self.add_experience_level(1, world);
            self.experience_bar /= self.xp_bar_cap() as f32;
        }
    }

    /// `EntityPlayerMP.addExperienceLevel`.
    pub(crate) fn add_experience_level(&mut self, levels: i32, world: &mut World) {
        self.experience_level = self.experience_level.wrapping_add(levels);
        if self.experience_level < 0 {
            self.experience_level = 0;
            self.experience_bar = 0.0;
            self.experience_total = 0;
        }
        self.sent.experience_total = -1;
        if levels > 0
            && self.experience_level % 5 == 0
            && (self.last_levelup_tick as f32) < self.ticks_existed as f32 - 100.0
        {
            let level = self.experience_level;
            let volume = if level > 30 { 1.0 } else { level as f32 / 30.0 };
            world.play_sound(WorldSound {
                name: "random.levelup",
                pos: self.pos,
                volume: volume * 0.75,
                pitch: 1.0,
            });
            self.last_levelup_tick = self.ticks_existed;
        }
    }

    /// `EntityPlayer.addExhaustion` (nothing while damage is disabled).
    pub(crate) fn add_exhaustion(&mut self, amount: f32) {
        if !self.abilities().invulnerable {
            self.living.food.add_exhaustion(amount);
        }
    }

    /// `PlayerCapabilities` for the game mode (`GameType.configurePlayerCapabilities`).
    #[must_use]
    pub fn abilities(&self) -> PlayerAbilities {
        let creative = self.game_type == GameType::Creative;
        PlayerAbilities {
            invulnerable: creative,
            flying: creative && self.flying,
            allow_flying: creative,
            creative_mode: creative,
            fly_speed: 0.05,
            walk_speed: 0.1,
        }
    }

    /// `NetHandlerPlayServer.setPlayerLocation`: teleport and wait for the
    /// client to confirm before accepting movement again.
    pub fn set_location(&mut self, pos: (f64, f64, f64), rotation: (f32, f32)) {
        self.has_moved = false;
        self.last_pos = pos;
        self.pos = pos;
        self.rotation = rotation;
        self.connection.send(clientbound::PlayerPosLook {
            x: pos.0,
            y: pos.1 + 1.620_000_004_768_371_6,
            z: pos.2,
            yaw: rotation.0,
            pitch: rotation.1,
            on_ground: false,
        });
    }

    /// `kickPlayerFromServer(reason)`.
    pub fn kick(&mut self, reason: &str) {
        if !self.kicked {
            self.kicked = true;
            self.connection.disconnect(ChatComponent::text(reason));
        }
    }

    /// `onNetworkTick` keep-alive: every 41st network tick.
    pub fn network_tick(&mut self) {
        let ka = &mut self.keep_alive;
        ka.network_tick_count += 1;
        if ka.network_tick_count - ka.last_sent_tick > 40 {
            ka.last_sent_tick = ka.network_tick_count;
            ka.last_sent_millis = nano_millis();
            ka.key = ka.last_sent_millis as i32;
            self.connection.send(clientbound::KeepAlive { key: ka.key });
        }
        if self.item_drop_threshold > 0 {
            self.item_drop_threshold -= 1;
        }
    }

    /// `processKeepAlive`: `ping = (ping * 3 + rtt) / 4`.
    pub fn on_keep_alive(&mut self, key: i32) {
        if key == self.keep_alive.key {
            let rtt = (nano_millis() - self.keep_alive.last_sent_millis) as i32;
            self.ping = (self.ping * 3 + rtt) / 4;
        }
    }

    /// `EntityPlayerMP.onUpdateEntity`: push changed health/food and XP.
    pub(crate) fn sync_stats(&mut self) {
        let food = self.living.food;
        let health = self.living.health;
        let hungry = food.saturation == 0.0;
        if health != self.sent.health || food.level != self.sent.food || hungry != self.sent.was_hungry
        {
            self.connection.send(clientbound::UpdateHealth {
                health,
                food: food.level as i16,
                saturation: food.saturation,
            });
            self.sent.health = health;
            self.sent.food = food.level;
            self.sent.was_hungry = hungry;
        }
        if self.experience_total != self.sent.experience_total {
            self.sent.experience_total = self.experience_total;
            self.connection.send(clientbound::SetExperience {
                bar: self.experience_bar,
                level: self.experience_level as i16,
                total: self.experience_total as i16,
            });
        }
    }

    /// `processPlayer` for `C03`..`C06`, Phase A subset.
    ///
    /// Implements the teleport-confirmation gate (with the 20-tick `S08`
    /// resend), the `-999` stance sentinel, the stance and world-border
    /// kicks, rotation, ground state, stat sync and chunk tracking. Collision
    /// based checks (`moved wrongly`, `moved too quickly`, flying) need entity
    /// physics and arrive with `mc-world` in Phase B.
    pub fn handle_move(
        &mut self,
        world: &mut World,
        items: &ItemRegistry,
        view_radius: i32,
        position: Option<(f64, f64, f64, f64)>,
        look: Option<(f32, f32)>,
        on_ground: bool,
    ) -> Option<(f64, f64, f64)> {
        // Packets without a position carry x = y = z = 0.
        let (px, py, pz) = position.map_or((0.0, 0.0, 0.0), |(x, y, _, z)| (x, y, z));
        if !self.has_moved {
            let dy = py - self.last_pos.1;
            if px == self.last_pos.0 && dy * dy < 0.01 && pz == self.last_pos.2 {
                self.has_moved = true;
            }
        }
        if !self.has_moved {
            if self.keep_alive.network_tick_count % 20 == 0 {
                self.set_location(self.last_pos, self.rotation);
            }
            return None;
        }

        self.last_pos = self.pos;
        let mut target = self.pos;
        let mut rotation = self.rotation;
        let mut moving = position;
        if let Some((_, y, stance, _)) = moving
            && y == -999.0
            && stance == -999.0
        {
            moving = None;
        }
        if let Some((x, y, stance, z)) = moving {
            target = (x, y, z);
            let stance_diff = stance - y;
            if !(0.1..=1.65).contains(&stance_diff) {
                self.kick("Illegal stance");
                warn!("{} had an illegal stance: {stance_diff}", self.name());
                return None;
            }
            // Vanilla compares `Math.abs(x) > 3.2E7`, which lets NaN and
            // infinities through; they are rejected here as well.
            if !(x.abs() <= 3.2e7 && z.abs() <= 3.2e7 && y.is_finite()) {
                self.kick("Illegal position");
                return None;
            }
        }
        if let Some(look) = look {
            rotation = look;
        }
        // onUpdateEntity runs before the new position and rotation apply.
        let updated_at = self.pos;
        let id = self.entity_id;
        self.entity
            .update(id, self.rotation.0, &self.inventory, items);
        self.pos = target;
        self.rotation = rotation;
        self.on_ground = on_ground;
        self.update_watched_chunks(world, view_radius);
        Some(updated_at)
    }

    /// `PlayerManager.addPlayer`: watch every chunk in the view square.
    pub fn start_watching(&mut self, view_radius: i32) {
        let cx = chunk_coord(self.pos.0);
        let cz = chunk_coord(self.pos.2);
        self.managed_pos = (self.pos.0, self.pos.2);
        for x in cx - view_radius..=cx + view_radius {
            for z in cz - view_radius..=cz + view_radius {
                self.watch((x, z));
            }
        }
        self.filter_chunk_queue(view_radius);
    }

    /// `PlayerManager.removePlayer`: stop watching every chunk.
    pub fn stop_watching(&mut self) {
        let chunks: Vec<ChunkPos> = self.watching.drain().collect();
        for pos in chunks {
            if let Ok(unload) = clientbound::ChunkData::unload(pos.0, pos.1) {
                self.connection.send(unload);
            }
        }
        self.chunk_queue.clear();
    }

    /// `recreatePlayerEntity` + `EntityPlayer.clonePlayer`: reset the player
    /// for respawn at `pos`.
    pub(crate) fn reset_for_respawn(&mut self, pos: (f64, f64, f64), keep_inventory: bool) {
        self.pos = pos;
        self.last_pos = pos;
        self.rotation = (0.0, 0.0);
        self.on_ground = false;
        self.living = mc_world::living::PlayerHealth::default();
        self.combat = mc_world::living::CombatTracker::default();
        self.fall_distance = 0.0;
        self.in_water = false;
        self.fire = -20;
        self.air = 300;
        self.spawn_invulnerable = 60;
        self.removed = false;
        self.ticks_existed = 0;
        self.xp_cooldown = 0;
        self.last_levelup_tick = 0;
        self.dig = mc_world::dig::DigState::default();
        self.flying = false;
        let score = if keep_inventory {
            self.entity.score()
        } else {
            self.inventory = PlayerInventory::default();
            self.experience_total = 0;
            self.experience_level = 0;
            self.experience_bar = 0.0;
            0
        };
        self.window = PlayerWindow::default();
        self.open_container = None;
        self.pending_transaction = None;
        // The new EntityPlayerMP: full health, the kept score.
        self.entity = PlayerEntity::new(0.0);
        self.entity.set_score(score);
        self.entity.set_health(self.living.health);
        // clonePlayer: the new entity keeps theInventoryEnderChest (the
        // ender_inventory field stays); nothing else of the old file.
        self.saved = None;
        self.sent = SentStats {
            health: -1.0e8,
            food: -99_999_999,
            was_hungry: true,
            experience_total: -99_999_999,
        };
        self.has_moved = false;
    }

    fn watch(&mut self, pos: ChunkPos) {
        if self.watching.insert(pos) {
            self.chunk_queue.push(pos);
        }
    }

    fn unwatch(&mut self, pos: ChunkPos) {
        if self.watching.remove(&pos) {
            // PlayerInstance.removePlayer: tell the client to drop the chunk.
            if let Ok(unload) = clientbound::ChunkData::unload(pos.0, pos.1) {
                self.connection.send(unload);
            }
            // The queue is rebuilt by filter_chunk_queue, which drops
            // chunks that are no longer watched.
        }
    }

    /// `PlayerManager.updateMountedMovingPlayer`: recompute watched chunks
    /// after moving at least 8 blocks.
    fn update_watched_chunks(&mut self, _world: &mut World, radius: i32) {
        let dx = self.managed_pos.0 - self.pos.0;
        let dz = self.managed_pos.1 - self.pos.2;
        if dx * dx + dz * dz < 64.0 {
            return;
        }
        let cx = chunk_coord(self.pos.0);
        let cz = chunk_coord(self.pos.2);
        let old_x = chunk_coord(self.managed_pos.0);
        let old_z = chunk_coord(self.managed_pos.1);
        let (mx, mz) = (cx - old_x, cz - old_z);
        if mx != 0 || mz != 0 {
            for x in cx - radius..=cx + radius {
                for z in cz - radius..=cz + radius {
                    if !overlaps(x, z, old_x, old_z, radius) {
                        self.watch((x, z));
                    }
                    if !overlaps(x - mx, z - mz, cx, cz, radius) {
                        self.unwatch((x - mx, z - mz));
                    }
                }
            }
            self.filter_chunk_queue(radius);
            self.managed_pos = (self.pos.0, self.pos.2);
        }
    }

    /// `PlayerManager.filterChunkLoadQueue`: reorder the queue as a square
    /// spiral outward from the player's chunk.
    fn filter_chunk_queue(&mut self, radius: i32) {
        let pending: FxHashSet<ChunkPos> = self
            .chunk_queue
            .iter()
            .copied()
            .filter(|c| self.watching.contains(c))
            .collect();
        self.chunk_queue = spiral_order(
            chunk_coord(self.pos.0),
            chunk_coord(self.pos.2),
            radius,
            &pending,
        );
    }

    /// `EntityPlayerMP.onUpdate` chunk sending: up to five ready chunks per
    /// tick, in queue order; chunks still compressing stay queued.
    /// Returns the chunks sent (the entity tracker shows the players
    /// standing in them, `func_85172_a`).
    pub fn send_chunks(&mut self, world: &mut World) -> Vec<ChunkPos> {
        let mut sent = Vec::new();
        let mut i = 0;
        while i < self.chunk_queue.len() && sent.len() < CHUNKS_PER_TICK {
            let pos = self.chunk_queue[i];
            if let Some(payload) = world.payload(pos) {
                self.connection.send(payload.packet(pos));
                for d in world.chunk_tile_descriptions(pos) {
                    self.connection.send(d);
                }
                self.chunk_queue.remove(i);
                sent.push(pos);
            } else {
                i += 1;
            }
        }
        sent
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_coord_truncates_like_java() {
        assert_eq!(chunk_coord(-0.5), 0, "(int)-0.5 == 0");
        assert_eq!(chunk_coord(-16.5), -1);
        assert_eq!(chunk_coord(31.9), 1);
    }

    #[test]
    fn spiral_covers_square_from_center() {
        let radius = 3;
        let mut pending = FxHashSet::default();
        for x in 10 - radius..=10 + radius {
            for z in -radius..=radius {
                pending.insert((x, z));
            }
        }
        let ordered = spiral_order(10, 0, radius, &pending);
        assert_eq!(
            ordered.len(),
            pending.len(),
            "every watched chunk is queued once"
        );
        assert_eq!(
            &ordered[..6],
            &[(10, 0), (11, 0), (11, 1), (10, 1), (9, 1), (9, 0)]
        );
        let distinct: FxHashSet<_> = ordered.iter().collect();
        assert_eq!(distinct.len(), ordered.len());
        // Rings are emitted outward: Chebyshev distance never decreases by more than one ring.
        let ring = |p: &ChunkPos| (p.0 - 10).abs().max(p.1.abs());
        assert!(ordered.windows(2).all(|w| ring(&w[1]) + 1 >= ring(&w[0])));
        assert!(overlaps(2, -2, 0, 0, 2) && !overlaps(3, 0, 0, 0, 2));
    }
}
