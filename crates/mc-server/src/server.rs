//! `MinecraftServer` + `ServerConfigurationManager` (Phase A): the 20 TPS
//! loop, player join/leave, packet dispatch and status refresh.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use mc_core::chat::{ChatComponent, ChatFormatting, ChatStyle, ClickAction, TranslationArg};
use mc_core::java_fmt::double_to_string;
use mc_core::{GameProfile, JavaRandom};
use mc_network::{AdmissionGuard, InboundEvent, LegacyStatus, NewPlayerSession, StatusProvider};
use mc_protocol::packets::play::{PlayServerbound, clientbound};
use mc_protocol::status_response::{
    PlayerCountData, SamplePlayer, ServerStatusResponse, VersionInfo,
};
use mc_protocol::types::{Difficulty, GameType};
use tokio::sync::mpsc;
use tracing::{info, warn};

use crate::lists::ServerLists;

pub(crate) mod health;
pub(crate) mod interaction;
use crate::persistence::SaveWorker;
use crate::player::Player;
use crate::properties::ServerProperties;
use crate::tracker::EntityTracker;
use crate::world::World;
use interaction::player_box;
use mc_storage::{ProfileCache, WorldInfo};
use mc_world::entity::list::EntityEvent;
use mc_world::{CraftingManager, ItemRegistry};

/// Tick period.
pub const TICK_MILLIS: u64 = 50;
/// `NetworkManager.processReceivedPackets` drains at most 1001 packets per tick.
const MAX_PACKETS_PER_TICK: usize = 1001;
/// Status refresh period (`5_000_000_000 ns`).
const STATUS_REFRESH: Duration = Duration::from_secs(5);

/// Server-list data shared with the network tasks; also the admission
/// guard (bans, whitelist, IP bans, player limit).
#[derive(Debug)]
pub struct SharedStatus {
    response: Mutex<ServerStatusResponse>,
    motd: String,
    max_players: i32,
    online: AtomicUsize,
    lists: Mutex<ServerLists>,
}

impl SharedStatus {
    /// Status for `motd` and `max_players`, with an optional favicon.
    #[must_use]
    pub fn new(
        motd: String,
        max_players: i32,
        favicon: Option<String>,
        lists: ServerLists,
    ) -> Self {
        Self {
            response: Mutex::new(ServerStatusResponse {
                description: Some(ChatComponent::text(motd.clone())),
                players: None,
                version: Some(VersionInfo {
                    name: mc_core::MINECRAFT_VERSION.into(),
                    protocol: mc_core::PROTOCOL_VERSION,
                }),
                favicon,
            }),
            motd,
            max_players,
            online: AtomicUsize::new(0),
            lists: Mutex::new(lists),
        }
    }

    fn set_players(&self, data: PlayerCountData) {
        self.response
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .players = Some(data);
    }
}

impl StatusProvider for SharedStatus {
    fn status_response(&self) -> ServerStatusResponse {
        self.response
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn legacy_status(&self) -> LegacyStatus {
        LegacyStatus {
            motd: self.motd.clone(),
            online: self.online.load(Ordering::Relaxed) as i32,
            max: self.max_players,
        }
    }
}

impl SharedStatus {
    /// The ban/op/whitelist lists (locked).
    pub fn lists(&self) -> std::sync::MutexGuard<'_, ServerLists> {
        self.lists.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl AdmissionGuard for SharedStatus {
    fn allow_user_to_connect(&self, address: SocketAddr, profile: &GameProfile) -> Option<String> {
        let refusal = self
            .lists
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .check(address, profile, mc_core::java_date::now_millis());
        if refusal.is_some() {
            return refusal;
        }
        let online = self.online.load(Ordering::Relaxed);
        (online >= usize::try_from(self.max_players).unwrap_or(0))
            .then(|| "The server is full!".to_owned())
    }
}

/// Mutable server state, owned by the tick thread.
pub struct Server {
    props: ServerProperties,
    view_radius: i32,
    game_type: GameType,
    difficulty: Difficulty,
    world: World,
    players: Vec<Player>,
    new_players: mpsc::Receiver<NewPlayerSession>,
    status: Arc<SharedStatus>,
    tick_counter: u64,
    player_ping_index: usize,
    last_status_refresh: Option<Instant>,
    rand: JavaRandom,
    /// `Item.itemRegistry`.
    items: ItemRegistry,
    /// `CraftingManager.getInstance()`.
    recipes: CraftingManager,
    /// `EntityTracker` (players only so far).
    tracker: EntityTracker,
    /// Player positions handed to the world tick, reused between ticks.
    positions: Vec<(f64, f64, f64)>,
    storage: Storage,
}

/// The world save: background writer plus the in-memory `level.dat`.
#[derive(Debug)]
pub struct Storage {
    /// Background writer for player data and `level.dat`.
    pub worker: SaveWorker,
    /// `WorldInfo` of the overworld.
    pub info: WorldInfo,
    /// `usercache.json`.
    pub profile_cache: ProfileCache,
}

impl std::fmt::Debug for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Server")
            .field("players", &self.players.len())
            .field("tick_counter", &self.tick_counter)
            .finish_non_exhaustive()
    }
}

/// Yellow `multiplayer.player.joined.renamed` (`<name> (formerly known as <old>)`).
fn renamed_message(name: &str, old: &str) -> ChatComponent {
    let formatted = ChatComponent::text(name).with_style(
        ChatStyle::default().with_click_event(ClickAction::SuggestCommand, format!("/msg {name} ")),
    );
    ChatComponent::translation(
        "multiplayer.player.joined.renamed",
        vec![
            TranslationArg::Component(formatted),
            TranslationArg::Text(old.to_owned()),
        ],
    )
    .with_color(ChatFormatting::Yellow)
}

/// Yellow `multiplayer.player.joined/left` message with the clickable name.
fn player_message(key: &str, name: &str) -> ChatComponent {
    let formatted = ChatComponent::text(name).with_style(
        ChatStyle::default().with_click_event(ClickAction::SuggestCommand, format!("/msg {name} ")),
    );
    ChatComponent::translation(key, vec![TranslationArg::Component(formatted)])
        .with_color(ChatFormatting::Yellow)
}

impl Server {
    /// Builds the server state.
    pub fn new(
        props: ServerProperties,
        new_players: mpsc::Receiver<NewPlayerSession>,
        status: Arc<SharedStatus>,
        storage: Storage,
        mut world: World,
    ) -> Self {
        let info = &storage.info;
        world.spawn = (info.spawn_x, info.spawn_y, info.spawn_z);
        world.total_time = info.total_time;
        world.world_time = info.world_time;
        world.do_daylight_cycle = info.game_rules.get_bool("doDaylightCycle");
        world.tile_drops = info.game_rules.get_bool("doTileDrops");
        world.keep_inventory = info.game_rules.get_bool("keepInventory");
        world.natural_regeneration = info.game_rules.get_bool("naturalRegeneration");
        world.do_mob_loot = info.game_rules.get_bool("doMobLoot");
        world.fire_tick = info.game_rules.get_bool("doFireTick");
        // MinecraftServer: hardcore worlds are always hard.
        world.difficulty = if props.hardcore {
            3
        } else {
            props.difficulty.clamp(0, 3)
        };
        Self {
            view_radius: props.view_distance.clamp(3, 20),
            game_type: GameType::from_id(props.gamemode),
            difficulty: Difficulty::from_id(props.difficulty.clamp(0, 3))
                .unwrap_or(Difficulty::Easy),
            props,
            world,
            players: Vec::new(),
            new_players,
            status,
            tick_counter: 0,
            player_ping_index: 0,
            last_status_refresh: None,
            rand: JavaRandom::new_unseeded(),
            items: ItemRegistry::vanilla(),
            recipes: CraftingManager::vanilla(),
            tracker: EntityTracker::default(),
            positions: Vec::new(),
            storage,
        }
    }

    /// `ServerConfigurationManager.saveAllPlayerData`.
    pub fn save_all_players(&self) {
        for p in &self.players {
            self.save_player(p);
        }
    }

    fn save_player(&self, player: &Player) {
        if let Some(id) = player.profile.id {
            self.storage.worker.save_player(id, player.to_nbt());
        }
    }

    /// `saveAllWorlds`: `level.dat` with the current time and spawn.
    pub fn save_level(&mut self) {
        let info = &mut self.storage.info;
        info.total_time = self.world.total_time;
        info.world_time = self.world.world_time;
        (info.spawn_x, info.spawn_y, info.spawn_z) = self.world.spawn;
        info.game_rules.set(
            "doDaylightCycle",
            if self.world.do_daylight_cycle {
                "true"
            } else {
                "false"
            },
        );
        self.storage.worker.save_level(info.clone());
    }

    /// `initialWorldChunkLoad`: generate and compress the spawn area up
    /// front so the first players get their chunks immediately.
    pub fn prepare_spawn_area(&mut self) {
        info!("Preparing start region for level 0");
        let (sx, _, sz) = self.world.spawn;
        let (cx, cz) = (sx >> 4, sz >> 4);
        let r = self.view_radius + 1;
        for x in cx - r..=cx + r {
            for z in cz - r..=cz + r {
                let _ = self.world.payload((x, z));
            }
        }
        let total = ((2 * r + 1) * (2 * r + 1)) as usize;
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            self.world.poll_compressed();
            let ready = (cx - r..=cx + r)
                .flat_map(|x| (cz - r..=cz + r).map(move |z| (x, z)))
                .filter(|&p| self.world.payload(p).is_some())
                .count();
            if ready == total || Instant::now() > deadline {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Players currently online.
    #[must_use]
    pub fn player_count(&self) -> usize {
        self.players.len()
    }

    fn broadcast(&self, packet: impl Into<mc_protocol::packets::play::PlayClientbound> + Clone) {
        for p in &self.players {
            p.connection.send(packet.clone());
        }
    }

    fn broadcast_chat(&self, message: ChatComponent) {
        self.broadcast(clientbound::Chat { message });
    }

    /// The players' boxes for the world's entity queries.
    fn refresh_player_boxes(&mut self) {
        self.world.player_boxes = self
            .players
            .iter()
            .map(|p| mc_world::entity::EntityBox {
                id: p.entity_id,
                bb: p.bounding_box(),
                living: true,
            })
            .collect();
        self.world.player_positions = self
            .players
            .iter()
            .map(|p| (p.entity_id, [p.pos.0, p.pos.1, p.pos.2]))
            .collect();
    }

    /// `MinecraftServer.tick`.
    pub fn tick(&mut self) {
        self.tick_counter += 1;
        // updateTimeLightAndEntities: time packets, world tick, entities.
        if self.tick_counter % 20 == 0 {
            let time = clientbound::TimeUpdate::new(
                self.world.total_time,
                self.world.world_time,
                self.world.do_daylight_cycle,
            );
            self.broadcast(time);
        }
        self.world.tick_time();
        self.refresh_player_boxes();
        self.world.open_chests.clear();
        for p in &self.players {
            if let Some(open) = &p.open_container
                && let crate::inventory::OpenKind::Chest(ch) = &open.kind
            {
                self.world
                    .open_chests
                    .push(mc_world::tile::OpenChestViewer {
                        box_bb: player_box(p.pos),
                        upper: ch.upper,
                        lower: ch.lower,
                    });
            }
        }
        // tickUpdates(false): scheduled block updates.
        self.world.tick_updates();
        let mut positions = std::mem::take(&mut self.positions);
        positions.clear();
        positions.extend(self.players.iter().map(|p| p.pos));
        // getRenderDistanceChunks: the configured view distance, unclamped.
        self.world.tick_chunks(&positions, self.props.view_distance);
        self.positions = positions;
        // updatePlayerInstances: block changes flagged since the last tick.
        self.send_block_updates();
        // func_147488_Z: block events, sent to the players within 64.
        self.world.run_block_events();
        self.send_block_events();
        // updateEntities: the item entities.
        self.world.update_entities();
        for hit in self.world.take_falling_hits() {
            if let Some(idx) = self.players.iter().position(|p| p.entity_id == hit.entity_id) {
                self.hurt_player(idx, hit.source, hit.amount);
            }
        }
        self.sync_entity_events();
        self.send_block_updates();
        self.send_world_sounds();
        self.send_world_effects(None);
        self.world.poll_compressed();
        self.sync_entity_events();
        // EntityPlayerMP.onUpdate: inventory changes, removed entities,
        // then chunks.
        for i in 0..self.players.len() {
            // updateEntityWithOptionalForce: ticksExisted, then onUpdate.
            let player = &mut self.players[i];
            player.ticks_existed = player.ticks_existed.wrapping_add(1);
            if player.spawn_invulnerable > 0 {
                player.spawn_invulnerable -= 1;
            }
            if player.living.hurt_resistant_time > 0 {
                player.living.hurt_resistant_time -= 1;
            }
            self.update_block_removing(i);
            let player = &mut self.players[i];
            player.sync_inventory_window(&self.world, &self.items);
            let can_interact = match player.open_container.as_ref().map(|o| &o.kind) {
                Some(crate::inventory::OpenKind::Workbench(wb)) => {
                    let (wx, wy, wz) = wb.pos;
                    let block = self.world.view().block_id(wx, wy, wz);
                    wb.can_interact_with(block, player.pos)
                }
                Some(crate::inventory::OpenKind::Chest(ch)) => {
                    let upper_ok = self.world.chest_exists(ch.upper);
                    let lower_ok = ch.lower.is_some_and(|l| self.world.chest_exists(l));
                    ch.can_interact_with(upper_ok, lower_ok, player.pos)
                }
                Some(crate::inventory::OpenKind::Furnace(fu)) => {
                    let exists = self.world.furnace_exists(fu.pos);
                    fu.can_interact_with(exists, player.pos)
                }                Some(crate::inventory::OpenKind::EnderChest(_)) => {
                    player.can_use_ender_inventory(&self.world)
                }
                Some(crate::inventory::OpenKind::Dispenser(d)) => {
                    let serial = self.world.dispenser_tile(d.pos).map(|t| t.serial);
                    d.can_interact_with(serial, player.pos)
                }
                Some(crate::inventory::OpenKind::Enchantment(en)) => {
                    let (ex, ey, ez) = en.pos;
                    let block = self.world.view().block_id(ex, ey, ez);
                    en.can_interact_with(block, player.pos)
                }
                Some(crate::inventory::OpenKind::Repair(rep)) => {
                    let (ax, ay, az) = rep.pos;
                    let block = self.world.view().block_id(ax, ay, az);
                    rep.can_interact_with(block, player.pos)
                }
                None => true,
            };
            if !can_interact {
                let dropped = player.close_screen(&mut self.world);
                for stack in dropped {
                    self.drop_item(i, Some(stack), false);
                }
            }
            let player = &mut self.players[i];
            player.flush_destroyed();
            let sent = player.send_chunks(&mut self.world);
            if !sent.is_empty() {
                self.tracker.chunks_sent(
                    &mut self.players,
                    i,
                    &sent,
                    &self.items,
                    &self.world.entities,
                );
            }
        }
        // updateTrackedEntities.
        self.tracker
            .update(&mut self.players, &self.items, &mut self.world.entities);
        // NetworkSystem.networkTick: logins, queued packets, keep-alives.
        self.network_tick();
        // ServerConfigurationManager.onTick: rolling ping broadcast.
        self.player_ping_index += 1;
        if self.player_ping_index > 600 {
            self.player_ping_index = 0;
        }
        if let Some(p) = self.players.get(self.player_ping_index) {
            let packet = clientbound::PlayerListItem {
                name: p.name().to_owned(),
                online: true,
                ping: p.ping as i16,
            };
            self.broadcast(packet);
        }
        self.refresh_status();
        if self.tick_counter % 20 == 0 {
            self.unload_unwatched_chunks();
        }
        // Auto-save every 45 s.
        if self.tick_counter % 900 == 0 {
            self.save_all_players();
            self.save_level();
            self.world.save_chunks();
        }
    }

    /// `ChunkProviderServer.unloadQueuedChunks`: drop up to 100 columns per
    /// pass that no player watches, keeping the spawn area loaded.
    fn unload_unwatched_chunks(&mut self) {
        let (sx, _, sz) = self.world.spawn;
        let watched: rustc_hash::FxHashSet<_> = self
            .players
            .iter()
            .flat_map(|p| p.watching.iter().copied())
            .collect();
        // dropChunk: the overworld keeps chunks whose centre is within 128
        // blocks of the spawn point.
        let near_spawn = |x: i32, z: i32| {
            let dx = x * 16 + 8 - sx;
            let dz = z * 16 + 8 - sz;
            (-128..=128).contains(&dx) && (-128..=128).contains(&dz)
        };
        self.world.unload_where(100, |(x, z)| {
            !watched.contains(&(x, z)) && !near_spawn(x, z)
        });
        self.sync_entity_events();
    }

    /// `onEntityAdded` / `onEntityRemoved` -> `EntityTracker.trackEntity` /
    /// `removeEntityFromAllTrackingPlayers` for the item entities.
    pub(crate) fn sync_entity_events(&mut self) {
        for event in self.world.entities.take_events() {
            match event {
                EntityEvent::Added(id) => self.tracker.track_object(
                    &mut self.players,
                    &self.world.entities,
                    id,
                    self.props.view_distance,
                ),
                EntityEvent::Removed(id) => self.tracker.untrack_object(&mut self.players, id),
            }
        }
    }

    fn network_tick(&mut self) {
        while let Ok(session) = self.new_players.try_recv() {
            self.join(session);
        }
        let mut i = 0;
        while i < self.players.len() {
            for _ in 0..MAX_PACKETS_PER_TICK {
                let event = match self.players[i].inbound.try_recv() {
                    Ok(e) => e,
                    Err(mpsc::error::TryRecvError::Empty) => break,
                    Err(mpsc::error::TryRecvError::Disconnected) => {
                        InboundEvent::Disconnected(ChatComponent::text("Disconnected"))
                    }
                };
                match event {
                    InboundEvent::Packet(_) if self.players[i].kicked => {}
                    InboundEvent::Packet(packet) => {
                        self.handle_packet(i, packet);
                        self.flush_entity_outbox(i);
                        self.sync_entity_events();
                        self.send_world_effects(Some(i));
                        self.send_world_sounds();
                    }
                    InboundEvent::Disconnected(reason) => {
                        self.players[i].disconnected = Some(reason);
                        break;
                    }
                }
            }
            if let Some(reason) = self.players[i].disconnected.take() {
                self.leave(i, &reason);
                continue;
            }
            self.players[i].network_tick();
            i += 1;
        }
    }

    /// Sends a player's `S04`/`S0B` to the players tracking it.
    fn flush_entity_outbox(&mut self, index: usize) {
        let outbox = std::mem::take(&mut self.players[index].entity.outbox);
        let id = self.players[index].entity_id;
        for packet in &outbox {
            self.tracker.send_to_tracking(&self.players, id, packet);
        }
    }

    fn handle_packet(&mut self, index: usize, packet: PlayServerbound) {
        match &packet {
            PlayServerbound::PlayerDigging(p) => return self.handle_digging(index, p),
            PlayServerbound::PlayerBlockPlacement(p) => return self.handle_placement(index, p),
            PlayServerbound::EntityAction(p) => return self.handle_entity_action(index, p.action),
            PlayServerbound::UseEntity(p) => return self.handle_use_entity(index, *p),
            PlayServerbound::UpdateSign(p) => return self.handle_update_sign(index, p),
            PlayServerbound::ClientStatus(p) => {
                if p.status == mc_protocol::types::ClientStatusAction::PerformRespawn {
                    self.respawn(index);
                }
                return;
            }
            // processAnimation: type 1 swings the arm.
            PlayServerbound::Animation(p) => {
                if p.animation == 1 {
                    let id = self.players[index].entity_id;
                    self.players[index].entity.swing_item(id);
                }
                return;
            }
            _ => {}
        }
        let radius = self.view_radius;
        let moving = matches!(
            packet,
            PlayServerbound::Player(_)
                | PlayServerbound::PlayerPosition(_)
                | PlayServerbound::PlayerLook(_)
                | PlayServerbound::PlayerPosLook(_)
        );
        let player = &mut self.players[index];
        let mut picked_at = None;
        let mut creative_drop = None;
        match packet {
            PlayServerbound::KeepAlive(k) => player.on_keep_alive(k.key),
            PlayServerbound::Player(p) => {
                picked_at = player.handle_move(
                    &mut self.world,
                    &self.items,
                    radius,
                    None,
                    None,
                    p.on_ground,
                )
            }
            PlayServerbound::PlayerPosition(p) => {
                picked_at = player.handle_move(
                    &mut self.world,
                    &self.items,
                    radius,
                    Some((p.x, p.y, p.stance, p.z)),
                    None,
                    p.on_ground,
                )
            }
            PlayServerbound::PlayerLook(p) => {
                picked_at = player.handle_move(
                    &mut self.world,
                    &self.items,
                    radius,
                    None,
                    Some((p.yaw, p.pitch)),
                    p.on_ground,
                );
            }
            PlayServerbound::PlayerPosLook(p) => {
                picked_at = player.handle_move(
                    &mut self.world,
                    &self.items,
                    radius,
                    Some((p.x, p.y, p.stance, p.z)),
                    Some((p.yaw, p.pitch)),
                    p.on_ground,
                )
            }
            PlayServerbound::HeldItemChange(p) => player.handle_held_item_change(p.slot),
            PlayServerbound::ClickWindow(p) => {
                let dropped =
                    player.handle_click_window(&mut self.world, &p, &self.items, &self.recipes);
                if !dropped.is_empty() {
                    for (stack, thrower) in dropped {
                        self.drop_item(index, Some(stack), thrower);
                    }
                }
            }
            PlayServerbound::CloseWindow(p) => {
                let dropped = player.handle_close_window(&mut self.world, &p);
                for stack in dropped {
                    self.drop_item(index, Some(stack), false);
                }
            }
            PlayServerbound::ConfirmTransaction(p) => {
                player.handle_confirm_transaction(&p);
            }
            PlayServerbound::EnchantItem(p) => {
                player.handle_enchant_item(&mut self.world, &p, &self.items);
            }
            PlayServerbound::CustomPayload(p) => {
                if p.channel == "MC|ItemName" {
                    player.handle_item_name(&self.world, &p.data, &self.items);
                }
            }
            PlayServerbound::CreativeInventoryAction(p) => {
                if let crate::inventory::CreativeOutcome::Dropped(stack) =
                    player.handle_creative_action(&p, &self.items, &self.recipes)
                {
                    creative_drop = Some(stack);
                }
            }
            // The remaining play handlers (chat, digging, placement,
            // window clicks, settings, plugin channels, ...) are later
            // items; they are accepted and dropped.
            _ => {}
        }
        if moving {
            // moveEntity's doBlockCollisions: plates, wooden buttons, tripwires, cactus, web, fire/lava.
            self.refresh_player_boxes();
            let bb = self.players[index].bounding_box();
            let burning = self.players[index].fire > 0;
            let (px, py, pz) = self.players[index].pos;
            let walk_pos =
                if self.players[index].on_ground && !self.players[index].entity.sneaking() {
                    Some((
                        mc_core::math::floor_double(px),
                        mc_core::math::floor_double(py - 0.2),
                        mc_core::math::floor_double(pz),
                    ))
                } else {
                    None
                };
            let hit = self.world.edit(|w| {
                if let Some((wx, wy, wz)) = walk_pos {
                    w.entity_walk(wx, wy, wz);
                }
                w.player_block_collisions(&bb, burning)
            });
            self.handle_player_collisions(index, hit);
        }
        if let Some(at) = picked_at {
            self.update_living(index, at);
            let (new_y, on_ground) = (self.players[index].pos.1, self.players[index].on_ground);
            // handleFalling comes after onUpdateEntity: its S06 waits for
            // the next movement packet, as in vanilla.
            self.handle_falling(index, new_y - at.1, on_ground);
        }
        // dropPlayerItemWithRandomChoice(stack, true), then
        // setAgeToCreativeDespawnTime.
        if let Some(stack) = creative_drop
            && let Some(id) = self.drop_item(index, stack, false)
            && let Some(e) = self.world.entities.get_item_mut(id)
        {
            e.age = 4800;
        }
    }

    /// `EntityPlayerMP` construction + `initializeConnectionToPlayer` +
    /// `playerLoggedIn` (no statistics, scoreboard or entity tracking yet).
    fn join(&mut self, session: NewPlayerSession) {
        // createPlayerForUser: a second login with the same id kicks the
        // first. The old session is saved and removed right away so the new
        // one reads its latest state and a late disconnect cannot overwrite
        // the new session's saves.
        while let Some(i) = self
            .players
            .iter()
            .position(|p| p.profile.id.is_some() && p.profile.id == session.profile.id)
        {
            self.players[i].kick("You logged in from another location");
            self.leave(
                i,
                &ChatComponent::text("You logged in from another location"),
            );
        }
        // allowUserToConnect runs on the tick thread in vanilla; logins
        // admitted concurrently by the network tasks are re-checked here.
        let online = self.players.iter().filter(|p| !p.kicked).count();
        if online >= usize::try_from(self.props.max_players).unwrap_or(0) {
            info!(
                "Disconnecting {}: The server is full!",
                session.profile.name
            );
            session
                .connection
                .disconnect(ChatComponent::text("The server is full!"));
            return;
        }

        // EntityPlayerMP constructor: spawn fuzz outside adventure mode.
        let (sx, mut sy, sz) = self.world.spawn;
        let (mut x, mut z) = (sx, sz);
        if self.game_type != GameType::Adventure {
            let fuzz = (self.props.spawn_protection - 6).max(5);
            let mut entity_rand = JavaRandom::new_unseeded();
            x += entity_rand.next_int_bounded(fuzz * 2) - fuzz;
            z += entity_rand.next_int_bounded(fuzz * 2) - fuzz;
            // The spawn area is loaded; fall back to the spawn height otherwise.
            sy = self.world.top_solid_block(x, z).unwrap_or(sy);
        }
        let pos = (f64::from(x) + 0.5, f64::from(sy), f64::from(z) + 0.5);

        let entity_id = self.world.next_entity_id();
        let mut player = Player::new(
            session.profile,
            entity_id,
            session.connection,
            session.inbound,
            pos,
            self.game_type,
        );
        // readPlayerDataFromFile: a saved position replaces the spawn point.
        if let Some(saved) = player
            .profile
            .id
            .and_then(|id| self.storage.worker.read_player(id))
        {
            player.load_nbt(&saved, self.game_type, &self.items);
        }
        let pos = player.pos;
        // PlayerProfileCache: remember the profile, detect a name change.
        let previous_name = player.profile.id.and_then(|id| {
            let cache = &mut self.storage.profile_cache;
            let old = cache.name_of(id).map(str::to_owned);
            cache.add(id, player.name(), mc_core::java_date::now_millis());
            old
        });
        info!(
            "{}[/{}] logged in with entity id {} at ({}, {}, {})",
            player.name(),
            session.remote_addr,
            entity_id,
            double_to_string(pos.0),
            double_to_string(pos.1),
            double_to_string(pos.2)
        );

        let c = &player.connection;
        c.send(clientbound::JoinGame {
            entity_id,
            game_type: player.game_type,
            hardcore: self.props.hardcore,
            dimension: 0,
            difficulty: self.difficulty,
            max_players: self.props.max_players as u8,
            // The Phase A world is always superflat.
            level_type: "flat".into(),
        });
        c.send(clientbound::CustomPayload {
            channel: "MC|Brand".into(),
            data: bytes::Bytes::from_static(b"vanilla"),
        });
        let (sx, sy, sz) = self.world.spawn;
        c.send(clientbound::SpawnPosition {
            x: sx,
            y: sy,
            z: sz,
        });
        c.send(player.abilities());
        c.send(clientbound::HeldItemChange {
            slot: player.inventory.current_item as i8,
        });
        self.last_status_refresh = None;

        // sendChatMsg runs before playerLoggedIn adds the newcomer to the list,
        // so only the players already online see the join message.
        let joined = match previous_name {
            Some(old) if !old.eq_ignore_ascii_case(player.name()) => {
                renamed_message(player.name(), &old)
            }
            _ => player_message("multiplayer.player.joined", player.name()),
        };
        self.broadcast_chat(joined);
        // playerLoggedIn: announce, add, start watching chunks, list everyone.
        self.broadcast(clientbound::PlayerListItem {
            name: player.name().to_owned(),
            online: true,
            ping: 1000,
        });
        player.start_watching(self.view_radius);
        // The head faces where the body does until the first update.
        player.entity.head_yaw = player.rotation.0;
        self.players.push(player);
        // spawnEntityInWorld -> EntityTracker.trackEntity.
        let index = self.players.len() - 1;
        self.tracker.track_player(
            &mut self.players,
            index,
            self.props.view_distance,
            &self.items,
            &self.world.entities,
        );
        self.status
            .online
            .store(self.players.len(), Ordering::Relaxed);
        let newcomer = self.players.len() - 1;
        for i in 0..self.players.len() {
            let entry = clientbound::PlayerListItem {
                name: self.players[i].name().to_owned(),
                online: true,
                ping: self.players[i].ping as i16,
            };
            self.players[newcomer].connection.send(entry);
        }
        let player = &mut self.players[newcomer];
        player.set_location(pos, player.rotation);
        player.connection.send(clientbound::TimeUpdate::new(
            self.world.total_time,
            self.world.world_time,
            self.world.do_daylight_cycle,
        ));
        // addSelfToInternalCraftingInventory.
        player.send_inventory_window(&self.items);
    }

    /// `NetHandlerPlayServer.onDisconnect` + `playerLoggedOut`.
    fn leave(&mut self, index: usize, reason: &ChatComponent) {
        // removeEntity -> setDead: what the containers hold falls out.
        let dropped = self.players[index].close_on_set_dead(&mut self.world);
        for stack in dropped {
            self.drop_item(index, Some(stack), false);
        }
        // removePlayerEntityDangerously -> untrackEntity.
        let id = self.players[index].entity_id;
        self.tracker.untrack_player(&self.players, id);
        let player = self.players.remove(index);
        self.save_player(&player);
        let text = reason
            .unformatted_text(&mc_core::chat::UntranslatedKeys)
            .unwrap_or_else(|_| format!("{reason:?}"));
        info!("{} lost connection: {text}", player.name());
        self.last_status_refresh = None;
        self.status
            .online
            .store(self.players.len(), Ordering::Relaxed);
        self.broadcast_chat(player_message("multiplayer.player.left", player.name()));
        self.broadcast(clientbound::PlayerListItem {
            name: player.name().to_owned(),
            online: false,
            ping: 9999,
        });
    }

    /// Every 5 s (or right after a join/leave): player counts and a random
    /// sample of up to 12 online players.
    fn refresh_status(&mut self) {
        let now = Instant::now();
        if self
            .last_status_refresh
            .is_some_and(|t| now.duration_since(t) < STATUS_REFRESH)
        {
            return;
        }
        self.last_status_refresh = Some(now);
        let count = self.players.len() as i32;
        let n = count.min(12);
        // MathHelper.getRandomIntegerInRange(random, 0, count - n).
        let start = if count - n <= 0 {
            0
        } else {
            self.rand.next_int_bounded(count - n + 1)
        };
        let mut sample: Vec<SamplePlayer> = (start..start + n)
            .map(|i| {
                let p = &self.players[i as usize].profile;
                SamplePlayer {
                    id: p.id,
                    name: p.name.clone(),
                }
            })
            .collect();
        // Collections.shuffle.
        for i in (1..sample.len()).rev() {
            let j = self.rand.next_int_bounded(i as i32 + 1) as usize;
            sample.swap(i, j);
        }
        self.status.set_players(PlayerCountData {
            max: self.props.max_players,
            online: count,
            sample,
        });
    }

    /// `stopServer`: kick everyone with "Server closed" and hand back the
    /// connections so the caller can wait for the kick to be flushed.
    pub fn stop(&mut self) -> Vec<mc_network::PlayConnection> {
        info!("Saving players");
        self.save_all_players();
        let connections = self
            .players
            .drain(..)
            .map(|mut p| {
                p.kick("Server closed");
                p.connection
            })
            .collect();
        info!("Saving worlds");
        self.save_level();
        self.world.flush();
        if let Err(e) = self.storage.profile_cache.save() {
            warn!("Failed to save usercache.json: {e}");
        }
        self.storage.worker.flush();
        connections
    }
}

/// `MinecraftServer.run` pacing state.
#[derive(Debug)]
pub struct TickClock {
    last: Instant,
    accumulated: u64,
    last_warning: Option<Instant>,
}

impl Default for TickClock {
    fn default() -> Self {
        Self::new()
    }
}

impl TickClock {
    /// Starts the clock now.
    #[must_use]
    pub fn new() -> Self {
        Self {
            last: Instant::now(),
            accumulated: 0,
            last_warning: None,
        }
    }

    /// Advances to `now` and returns how many ticks to run, then the
    /// sleep before the next iteration.
    ///
    /// Vanilla quirk kept: the 2000 ms catch-up clamp only applies when the
    /// "Can't keep up!" warning fires, which is at most once per 15 s
    /// (measured from the previous iteration's timestamp).
    pub fn advance(&mut self, now: Instant) -> (u32, Duration) {
        let mut delta = now.saturating_duration_since(self.last).as_millis() as u64;
        let prev = self.last;
        if delta > 2000
            && self
                .last_warning
                .is_none_or(|w| prev.saturating_duration_since(w) >= Duration::from_secs(15))
        {
            warn!(
                "Can't keep up! Did the system time change, or is the server overloaded? Running {delta}ms behind, skipping {} tick(s)",
                delta / TICK_MILLIS
            );
            delta = 2000;
            self.last_warning = Some(prev);
        }
        self.accumulated += delta;
        self.last = now;
        let mut ticks = 0;
        while self.accumulated > TICK_MILLIS {
            self.accumulated -= TICK_MILLIS;
            ticks += 1;
        }
        let sleep = TICK_MILLIS.saturating_sub(self.accumulated).max(1);
        (ticks, Duration::from_millis(sleep))
    }
}

/// Runs the tick loop on the current thread until `running` turns false,
/// then kicks everyone and returns their connections.
pub fn run_loop(server: &mut Server, running: &AtomicBool) -> Vec<mc_network::PlayConnection> {
    let mut clock = TickClock::new();
    while running.load(Ordering::Acquire) {
        let (ticks, sleep) = clock.advance(Instant::now());
        for _ in 0..ticks {
            server.tick();
        }
        thread::sleep(sleep);
    }
    server.stop()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tick_clock_paces_and_clamps() {
        let start = Instant::now();
        let mut clock = TickClock {
            last: start,
            accumulated: 0,
            last_warning: None,
        };
        // 50 ms is not enough: strict `> 50`.
        assert_eq!(clock.advance(start + Duration::from_millis(50)).0, 0);
        assert_eq!(clock.advance(start + Duration::from_millis(51)).0, 1);
        // A 10 s stall is clamped to 2000 ms -> 40 ticks (accumulator 1 + 2000).
        let (ticks, _) = clock.advance(start + Duration::from_millis(10_051));
        assert_eq!(ticks, 40);
        // A second stall within 15 s is *not* clamped (vanilla quirk).
        let (ticks, _) = clock.advance(start + Duration::from_millis(13_051));
        assert_eq!(ticks, 60);
    }

    #[test]
    fn admission_enforces_player_limit() {
        let dir = std::env::temp_dir().join(format!("mc-admission-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let lists = ServerLists::load(&dir, false).unwrap();
        let status = SharedStatus::new("motd".into(), 1, None, lists);
        let addr: SocketAddr = "127.0.0.1:1".parse().unwrap();
        let p = GameProfile::offline("A");
        assert_eq!(status.allow_user_to_connect(addr, &p), None);
        status.online.store(1, Ordering::Relaxed);
        assert_eq!(
            status.allow_user_to_connect(addr, &p).as_deref(),
            Some("The server is full!")
        );
    }
}
