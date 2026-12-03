//! Breaking and placing blocks: `NetHandlerPlayServer.processPlayerDigging`
//! (`C07`), `processPlayerBlockPlacement` (`C08`) and `processEntityAction`
//! (`C0B`, sneaking), with the `ItemInWorldManager` parts they reach and the
//! effects/sounds `WorldManager` sends to nearby players.
//!
//! What is ported:
//! - creative breaking (`onBlockClicked` -> `extinguishFire` /
//!   `tryHarvestBlock`), with the `2001` break effect for other players;
//! - survival and adventure digging: the dig progress
//!   ([`mc_world::dig::DigState`], `S25` cracks for the others), tool
//!   speed and harvest rules, tool wear and `harvestBlock` drops;
//! - placing blocks from `ItemBlock`-family items in every game mode, with
//!   the place sound and the stack bookkeeping;
//! - reach, build-height and spawn-protection checks, and every resync
//!   `S23`/`S2F` vanilla sends.
//!
//! What is not (each leaves the world unchanged and lets the resync packets
//! restore the client): blocks or neighbours whose Java callbacks are not
//! ported
//! ([`mc_world::edit::Unsupported`]), activating blocks
//! (`onBlockActivated`), items with their own `onItemUse` /
//! `onItemRightClick`, and dropped item entities.

use mc_core::chat::{ChatComponent, ChatFormatting, TranslationArg};
use mc_core::math::{self, AxisAlignedBB};
use mc_protocol::packets::play::clientbound::{
    self, BlockChange, CollectItem, Effect, SoundEffect,
};
use mc_protocol::packets::play::serverbound::{PlayerBlockPlacement, PlayerDigging, UpdateSign};
use mc_protocol::types::GameType;
use mc_world::ItemStack;
use mc_world::block::behavior::{ActingPlayer, Placer};
use mc_world::edit::{BucketUse, PlaceOutcome, User, WorldSound, places_blocks};
use mc_world::entity::WorldEntity;
use mc_world::entity::item as entity_item;
use mc_world::inventory::{HOTBAR_SIZE, MAIN_SIZE, PLAYER_WINDOW_SLOTS};
use tracing::{debug, warn};

use super::Server;
use crate::inventory::wire_stack;

/// `EntityPlayer` size (`setSize(0.6F, 1.8F)`).
const PLAYER_WIDTH: f32 = 0.6;
const PLAYER_HEIGHT: f32 = 1.8;

/// The face offset vanilla applies for `side` (none for other values).
/// Java `int` arithmetic wraps; coordinates here come straight from the
/// client, before any reach check.
fn offset(x: i32, y: i32, z: i32, side: i32) -> (i32, i32, i32) {
    match side {
        0 => (x, y.wrapping_sub(1), z),
        1 => (x, y.wrapping_add(1), z),
        2 => (x, y, z.wrapping_sub(1)),
        3 => (x, y, z.wrapping_add(1)),
        4 => (x.wrapping_sub(1), y, z),
        5 => (x.wrapping_add(1), y, z),
        _ => (x, y, z),
    }
}

/// `Entity.setPosition` bounding box of a player (`yOffset` 0 on the server).
pub(crate) fn player_box(pos: (f64, f64, f64)) -> AxisAlignedBB {
    let half = f64::from(PLAYER_WIDTH / 2.0);
    let height = f64::from(PLAYER_HEIGHT);
    AxisAlignedBB::new(
        pos.0 - half,
        pos.1,
        pos.2 - half,
        pos.0 + half,
        pos.1 + height,
        pos.2 + half,
    )
}

/// `Container.getSlotFromInventory(inventory, index).slotNumber` for the
/// player window.
fn window_slot_of_inventory(index: usize) -> Option<i16> {
    let slot = match index {
        0..HOTBAR_SIZE => index + 36,
        HOTBAR_SIZE..MAIN_SIZE => index,
        MAIN_SIZE..40 => 44 - index,
        _ => return None,
    };
    (slot < PLAYER_WINDOW_SLOTS).then_some(slot as i16)
}

impl Server {
    /// `DedicatedServer.getBuildLimit()`: `max-build-height` rounded to a
    /// multiple of 16 and clamped to `64..=256`.
    fn build_limit(&self) -> i32 {
        ((self.props.max_build_height + 8) / 16 * 16).clamp(64, 256)
    }

    /// `DedicatedServer.isBlockProtected`: the spawn square, unless no one
    /// is an operator, the player is one, or protection is off.
    fn is_block_protected(&self, index: usize, x: i32, z: i32) -> bool {
        let lists = self.status.lists();
        if lists.ops.is_empty() {
            return false;
        }
        if self.players[index]
            .profile
            .id
            .is_some_and(|id| lists.ops.contains_id(id))
        {
            return false;
        }
        let size = self.props.spawn_protection;
        if size <= 0 {
            return false;
        }
        let (sx, _, sz) = self.world.spawn;
        (x - sx).abs().max((z - sz).abs()) <= size
    }

    /// `sendToAllNearExcept(except, x, y, z, range, packet)`.
    fn send_to_all_near(
        &self,
        except: Option<usize>,
        (x, y, z): (f64, f64, f64),
        range: f64,
        packet: &(impl Into<mc_protocol::packets::play::PlayClientbound> + Clone),
    ) {
        for (i, p) in self.players.iter().enumerate() {
            if Some(i) == except {
                continue;
            }
            let (dx, dy, dz) = (x - p.pos.0, y - p.pos.1, z - p.pos.2);
            if dx * dx + dy * dy + dz * dz < range * range {
                p.connection.send(packet.clone());
            }
        }
    }

    /// `WorldManager.playAuxSFX` (`playAuxSFXAtEntity`): an `S28` within 64
    /// blocks, except to `except`.
    fn play_aux_sfx(
        &self,
        except: Option<usize>,
        effect_id: i32,
        x: i32,
        y: i32,
        z: i32,
        data: i32,
    ) {
        let packet = Effect {
            effect_id,
            x,
            y: y as u8,
            z,
            data,
            broadcast: false,
        };
        let at = (f64::from(x), f64::from(y), f64::from(z));
        self.send_to_all_near(except, at, 64.0, &packet);
    }

    /// The current state of a block for one player.
    fn send_block(&mut self, index: usize, x: i32, y: i32, z: i32) {
        let change: BlockChange = self.world.block_change(x, y, z);
        self.players[index].connection.send(change);
    }

    /// `processEntityAction`: sneaking and sprinting (watched flags, and
    /// the sprint speed modifier).
    pub(super) fn handle_entity_action(&mut self, index: usize, action: i8) {
        let entity = &mut self.players[index].entity;
        match action {
            1 => entity.set_sneaking(true),
            2 => entity.set_sneaking(false),
            4 => entity.set_sprinting(true),
            5 => entity.set_sprinting(false),
            // Leaving a bed and horse jumps need beds and horses.
            _ => {}
        }
    }

    /// `processPlayerDigging`.
    pub(super) fn handle_digging(&mut self, index: usize, p: &PlayerDigging) {
        if self.players[index].living.health <= 0.0 {
            return;
        }
        match p.status {
            4 => self.drop_held_item(index, false),
            3 => self.drop_held_item(index, true),
            // stopUsingItem: no item is ever in use (right-click use is not
            // ported), so there is nothing to stop.
            5 => {}
            status @ 0..=2 => {
                let (x, y, z) = (p.x, i32::from(p.y), p.z);
                let pos = self.players[index].pos;
                let dx = pos.0 - (f64::from(x) + 0.5);
                let dy = pos.1 - (f64::from(y) + 0.5) + 1.5;
                let dz = pos.2 - (f64::from(z) + 0.5);
                if dx * dx + dy * dy + dz * dz > 36.0 || y >= self.build_limit() {
                    return;
                }
                if status == 0 {
                    if self.is_block_protected(index, x, z) {
                        self.send_block(index, x, y, z);
                    } else {
                        self.on_block_clicked(index, x, y, z, i32::from(p.face));
                    }
                } else {
                    if status == 2 {
                        // blockRemoving.
                        let hardness = self.dig_hardness(index, x, y, z);
                        let actions = self.players[index].dig.finish((x, y, z), hardness);
                        self.run_dig_actions(index, actions);
                    } else {
                        // cancelDestroyingBlock.
                        let action = self.players[index].dig.cancel();
                        self.run_dig_actions(index, vec![action]);
                    }
                    if self.dig_hardness(index, x, y, z).is_some() {
                        self.send_block(index, x, y, z);
                    }
                }
            }
            _ => {}
        }
    }

    /// `ItemStack.damageItem(amount, player)` for a survival player
    /// ([`mc_world::dig::damage_item`]), with the break sound.
    pub(super) fn damage_item(&mut self, index: usize, stack: &mut ItemStack, amount: i32) {
        let rand = &mut self.players[index].rand;
        let broke = mc_world::dig::damage_item(self.world.rand(), stack, amount, &self.items, rand);
        if let Some(pitch) = broke {
            self.play_break_sound(index, pitch);
        }
    }

    /// `renderBrokenItemStack`'s `EntityPlayer.playSound("random.break")`:
    /// `playSoundToNearExcept`, so the player's own client plays it alone.
    pub(super) fn play_break_sound(&self, index: usize, pitch: f32) {
        let pos = self.players[index].pos;
        let packet = SoundEffect::new("random.break", pos.0, pos.1, pos.2, 0.8, pitch);
        self.send_to_all_near(Some(index), pos, 16.0, &packet);
    }

    /// `getPlayerRelativeBlockHardness` of the block at a position for the
    /// player as it stands now; `None` when its material is air.
    fn dig_hardness(&mut self, index: usize, x: i32, y: i32, z: i32) -> Option<f32> {
        let view = self.world.view();
        let id = view.block_id(x, y, z);
        if view.blocks.def(id).is_none_or(|d| d.material.name == "air") {
            return None;
        }
        let p = &self.players[index];
        let miner = mc_world::dig::Miner {
            held: p.inventory.current_stack(),
            aqua_affinity: mc_world::dig::aqua_affinity(&p.inventory.armor),
            in_water: mc_world::dig::eyes_in_water(&view, p.pos),
            on_ground: p.on_ground,
        };
        Some(mc_world::dig::relative_hardness(
            &self.items,
            view.blocks,
            &miner,
            id,
        ))
    }

    /// Carries out what the player's dig state asks for.
    fn run_dig_actions(&mut self, index: usize, actions: Vec<mc_world::dig::DigAction>) {
        for a in actions {
            match a {
                mc_world::dig::DigAction::Progress(pos, progress) => {
                    self.destroy_block_partially(index, pos, progress);
                }
                mc_world::dig::DigAction::Harvest((x, y, z)) => {
                    self.try_harvest_block(index, x, y, z);
                }
            }
        }
    }

    /// `WorldManager.destroyBlockPartially`: `S25` to the other players
    /// within 32 blocks.
    fn destroy_block_partially(&self, index: usize, (x, y, z): (i32, i32, i32), progress: i32) {
        let packet = clientbound::BlockBreakAnim {
            entity_id: self.players[index].entity_id,
            x,
            y,
            z,
            progress: progress as u8,
        };
        for (i, p) in self.players.iter().enumerate() {
            if i == index {
                continue;
            }
            let (dx, dy, dz) = (
                f64::from(x) - p.pos.0,
                f64::from(y) - p.pos.1,
                f64::from(z) - p.pos.2,
            );
            if dx * dx + dy * dy + dz * dz < 1024.0 {
                p.connection.send(packet);
            }
        }
    }

    /// `EntityPlayerMP.onUpdate`'s `updateBlockRemoving`.
    pub(super) fn update_block_removing(&mut self, index: usize) {
        let mut dig = std::mem::take(&mut self.players[index].dig);
        let actions = dig.update(|(x, y, z)| self.dig_hardness(index, x, y, z));
        self.players[index].dig = dig;
        if actions.is_empty() {
            return;
        }
        self.run_dig_actions(index, actions);
        self.sync_entity_events();
        self.send_world_sounds();
        self.send_world_effects(Some(index));
    }

    /// `EntityPlayer.dropOneItem(all)`: throws one item (or the stack)
    /// from the selected slot.
    fn drop_held_item(&mut self, index: usize, all: bool) {
        let player = &mut self.players[index];
        // decrStackSize(currentItem, ...): vanilla fails on a selection
        // outside the inventory.
        let Ok(slot) = usize::try_from(player.inventory.current_item) else {
            return;
        };
        if slot >= 40 {
            return;
        }
        let count = match player.inventory.current_stack() {
            Some(s) if all => s.size,
            _ => 1,
        };
        let stack = player.inventory.decr_stack_size(slot, count);
        self.drop_item(index, stack, true);
    }

    /// `EntityPlayer.func_146097_a(stack, false, thrower)`: an item entity
    /// thrown from the player's eyes along its look, with a little random
    /// spread from the player's `rand`. Returns its id when it spawned.
    pub(super) fn drop_item(
        &mut self,
        index: usize,
        stack: Option<ItemStack>,
        thrower: bool,
    ) -> Option<i32> {
        let stack = stack.filter(|s| s.size != 0)?;
        let p = &self.players[index];
        let (x, y, z) = p.pos;
        let (yaw, pitch) = p.rotation;
        let name = p.name().to_owned();
        // posY - 0.3 + getEyeHeight() (1.62 for EntityPlayerMP).
        let mut e = self.world.new_item(
            x,
            y - 0.300_000_011_920_928_96 + f64::from(1.62_f32),
            z,
            stack,
        );
        e.pickup_delay = 40;
        if thrower {
            e.thrower = Some(name);
        }
        let pi = std::f32::consts::PI;
        let (ry, rp) = (yaw / 180.0 * pi, pitch / 180.0 * pi);
        let v = 0.3_f32;
        let m = &mut e.base.motion;
        m[0] = f64::from(-math::sin(ry) * math::cos(rp) * v);
        m[2] = f64::from(math::cos(ry) * math::cos(rp) * v);
        m[1] = f64::from(-math::sin(rp) * v + 0.1);
        let rand = &mut self.players[index].rand;
        let angle = rand.next_float() * pi * 2.0;
        let spread = 0.02_f32 * rand.next_float();
        m[0] += f64::from(angle).cos() * f64::from(spread);
        m[1] += f64::from((rand.next_float() - rand.next_float()) * 0.1);
        m[2] += f64::from(angle).sin() * f64::from(spread);
        let id = e.base.id;
        let spawned = self.world.spawn_item(e);
        self.sync_entity_events();
        spawned.then_some(id)
    }

    /// `EntityPlayer.onUpdate`'s `xpCooldown` countdown, then
    /// `onLivingUpdate`'s `collideWithPlayer` with the entities near the
    /// box the player had at `pos` (`EntityItem.onCollideWithPlayer`,
    /// `EntityXPOrb.onCollideWithPlayer`). Achievements are not ported.
    pub(super) fn pickup_items(&mut self, index: usize, pos: (f64, f64, f64)) {
        let p = &mut self.players[index];
        if p.xp_cooldown > 0 {
            p.xp_cooldown -= 1;
        }
        if p.living.health <= 0.0 {
            return;
        }
        let half = f64::from(0.6_f32 / 2.0);
        let bb = AxisAlignedBB::new(
            pos.0 - half,
            pos.1,
            pos.2 - half,
            pos.0 + half,
            pos.1 + f64::from(1.8_f32),
            pos.2 + half,
        )
        .expand(1.0, 0.5, 1.0);
        let creative = p.game_type == GameType::Creative;
        let name = p.name().to_owned();
        let collector = p.entity_id;
        let mut sounds = Vec::new();
        for id in self.world.entities.entities_within(&bb) {
            if let Some(WorldEntity::XpOrb(o)) = self.world.entities.get_mut(id) {
                if o.base.dead || o.pickup_delay != 0 || self.players[index].xp_cooldown != 0 {
                    continue;
                }
                self.players[index].xp_cooldown = 2;
                let r = &mut o.base.rand;
                let pitch = 0.5 * ((r.next_float() - r.next_float()) * 0.7 + 1.8);
                let value = o.value;
                o.base.set_dead();
                sounds.push(WorldSound {
                    name: "random.orb",
                    pos,
                    volume: 0.1,
                    pitch,
                });
                self.tracker.send_to_tracking(
                    &self.players,
                    id,
                    &CollectItem {
                        collected_id: id,
                        collector_id: collector,
                    }
                    .into(),
                );
                self.players[index].sync_inventory_window(&self.world, &self.items);
                self.players[index].add_experience(value, &mut self.world);
                continue;
            }
            let Some(e) = self.world.entities.get_item_mut(id) else {
                continue;
            };
            if e.base.dead {
                continue;
            }
            let mut stack = e.stack();
            let owner_ok = e
                .owner
                .as_deref()
                .is_none_or(|o| entity_item::LIFESPAN - e.age <= 200 || o == name);
            let taken = e.pickup_delay == 0
                && owner_ok
                && self.players[index]
                    .inventory
                    .add_item_stack(&mut stack, &self.items, creative);
            // The watched stack itself changed size.
            e.change_stack_in_place(stack.clone(), &self.items);
            if !taken {
                continue;
            }
            let r = &mut e.base.rand;
            let pitch = ((r.next_float() - r.next_float()) * 0.7 + 1.0) * 2.0;
            sounds.push(WorldSound {
                name: "random.pop",
                pos,
                volume: 0.2,
                pitch,
            });
            // onItemPickup: S0D to the item's watchers, then
            // detectAndSendChanges.
            self.tracker.send_to_tracking(
                &self.players,
                id,
                &CollectItem {
                    collected_id: id,
                    collector_id: collector,
                }
                .into(),
            );
            if stack.size <= 0 {
                e.base.set_dead();
            }
            self.players[index].sync_inventory_window(&self.world, &self.items);
        }
        for s in sounds {
            self.world.play_sound(s);
        }
    }

    /// Runs a block's reaction to player `index` (looking along `look`,
    /// holding `in_hand`) in a world edit; the player's food comes back.
    fn with_acting_player<R>(
        &mut self,
        index: usize,
        look: Placer,
        in_hand: &mut Option<ItemStack>,
        f: impl FnOnce(&mut mc_world::Lighting<'_, crate::world::Columns>, &mut ActingPlayer<'_>) -> R,
    ) -> R {
        let p = &mut self.players[index];
        let creative = p.game_type == GameType::Creative;
        let invulnerable = p.abilities().invulnerable;
        let food = &mut p.living.food;
        let inventory = &mut p.inventory;
        self.world.edit(|w| {
            let mut acting = ActingPlayer {
                look,
                held: in_hand,
                creative,
                invulnerable,
                food,
                inventory,
            };
            f(w, &mut acting)
        })
    }

    /// `ItemInWorldManager.onBlockClicked`.
    fn on_block_clicked(&mut self, index: usize, x: i32, y: i32, z: i32, face: i32) {
        let game_type = self.players[index].game_type;
        if game_type == GameType::Adventure && !self.adventure_exempt(index, x, y, z) {
            return;
        }
        if game_type == GameType::Creative {
            if !self.extinguish_fire(index, x, y, z, face) {
                self.try_harvest_block(index, x, y, z);
            }
            return;
        }
        self.extinguish_fire(index, x, y, z, face);
        // The block's own onBlockClicked, then the dig with the hardness of
        // the block that was clicked (it may be gone now: a dragon egg).
        let block = self.world.view().block_id(x, y, z);
        let hardness = self.dig_hardness(index, x, y, z);
        if hardness.is_some() {
            let def = self.world.blocks().def(block);
            let behavior = self.world.blocks().behavior(block).cloned();
            if def.is_some_and(|d| d.info.overrides("onBlockClicked"))
                && !behavior.as_ref().is_some_and(|b| b.ports("onBlockClicked"))
            {
                debug!(
                    "not digging the block at ({x}, {y}, {z}): onBlockClicked of {block} is not ported"
                );
                self.send_block(index, x, y, z);
                return;
            }
            if let Some(b) = behavior {
                // Refusals see World.rand as it is.
                let mut rand = self.world.rand().clone();
                let refused = b.refuse_click(&self.world.view().with_rand(&mut rand), x, y, z);
                if let Some(what) = refused {
                    debug!("not clicking the block at ({x}, {y}, {z}): {what}");
                    self.send_block(index, x, y, z);
                    return;
                }
                let p = &self.players[index];
                let look = Placer {
                    yaw: p.rotation.0,
                    pitch: p.rotation.1,
                    pos: p.pos,
                };
                let mut in_hand = p.inventory.current_stack().cloned();
                self.with_acting_player(index, look, &mut in_hand, |w, p| {
                    b.on_block_clicked_by(w, x, y, z, p);
                });
            }
        }
        let action = self.players[index].dig.click((x, y, z), hardness);
        self.run_dig_actions(index, vec![action]);
    }

    /// `EntityPlayer.isCurrentToolAdventureModeExempt` for an adventure
    /// player: the block's material is exempt, or the held item can harvest
    /// it or digs it faster than a hand.
    fn adventure_exempt(&mut self, index: usize, x: i32, y: i32, z: i32) -> bool {
        let block = self.world.view().block_id(x, y, z);
        let blocks = self.world.blocks();
        let Some(def) = blocks.def(block).filter(|d| d.material.name != "air") else {
            return false;
        };
        if def.material.adventure_exempt {
            return true;
        }
        self.players[index]
            .inventory
            .current_stack()
            .is_some_and(|s| {
                mc_world::dig::can_item_harvest(&self.items, blocks, s, block)
                    || mc_world::dig::str_vs_block(&self.items, blocks, s, block) > 1.0
            })
    }

    /// `World.extinguishFire(null, x, y, z, side)`.
    fn extinguish_fire(&mut self, index: usize, x: i32, y: i32, z: i32, side: i32) -> bool {
        let (x, y, z) = offset(x, y, z, side);
        let fire = self.world.blocks().id_from_name("fire");
        if Some(self.world.view().block_id(x, y, z)) != fire {
            return false;
        }
        if let Err(u) = self.world.view().check_set_block(x, y, z, 0) {
            debug!("not extinguishing fire at ({x}, {y}, {z}): {u:?}");
            self.send_block(index, x, y, z);
            return true;
        }
        self.play_aux_sfx(None, 1004, x, y, z, 0);
        self.world.edit(|w| w.set_block(x, y, z, 0, 0));
        true
    }

    /// `ItemInWorldManager.tryHarvestBlock`.
    fn try_harvest_block(&mut self, index: usize, x: i32, y: i32, z: i32) {
        let player = &self.players[index];
        let game_type = player.game_type;
        if game_type == GameType::Adventure && !self.adventure_exempt(index, x, y, z) {
            return;
        }
        if game_type != GameType::Creative {
            self.try_harvest_survival(index, x, y, z);
            return;
        }
        let player = &self.players[index];
        let sword = player
            .inventory
            .current_stack()
            .and_then(|s| self.items.get(i32::from(s.item)))
            .is_some_and(|i| i.class == "ItemSword");
        if sword {
            return;
        }
        if let Err(u) = self.world.view().check_harvest(x, y, z) {
            debug!("not breaking the block at ({x}, {y}, {z}): {u:?}");
            self.send_block(index, x, y, z);
            return;
        }
        let change = self.world.block_change(x, y, z);
        let data = change.block_id + (i32::from(change.metadata) << 12);
        self.play_aux_sfx(Some(index), 2001, x, y, z, data);
        let shears = self.players[index]
            .inventory
            .current_stack()
            .and_then(|s| self.world.items().get(i32::from(s.item)))
            .is_some_and(|d| d.class == "ItemShears");
        // check_harvest passed above, so this cannot be refused.
        let _ = self
            .world
            .edit(|w| w.harvest_block_with_tool(x, y, z, true, shears));
        self.send_block(index, x, y, z);
    }

    /// `tryHarvestBlock` for a survival or adventure player: the break
    /// effect for the others, then [`mc_world::Lighting::harvest_by_player`];
    /// the held stack takes its wear (and may break), the player its
    /// exhaustion.
    fn try_harvest_survival(&mut self, index: usize, x: i32, y: i32, z: i32) {
        let mut held = self.players[index].inventory.current_stack().cloned();
        if let Err(u) = self
            .world
            .view()
            .check_player_harvest(x, y, z, held.as_ref(), &self.items)
        {
            debug!("not breaking the block at ({x}, {y}, {z}): {u:?}");
            self.send_block(index, x, y, z);
            return;
        }
        let change = self.world.block_change(x, y, z);
        let data = change.block_id + (i32::from(change.metadata) << 12);
        self.play_aux_sfx(Some(index), 2001, x, y, z, data);
        let items = &self.items;
        let rand = &mut self.players[index].rand;
        let outcome = self
            .world
            .edit(|w| w.harvest_by_player(x, y, z, &mut held, items, rand));
        // check_player_harvest passed above, so this cannot be refused.
        let Ok(h) = outcome else { return };
        let player = &mut self.players[index];
        let changed = player.inventory.current_stack() != held.as_ref();
        if changed && let Ok(slot) = usize::try_from(player.inventory.current_item) {
            player.inventory.set(slot, held);
        }
        player.add_exhaustion(h.exhaustion);
        if let Some(pitch) = h.broke {
            self.play_break_sound(index, pitch);
        }
    }

    /// `processPlayerBlockPlacement`.
    pub(super) fn handle_placement(&mut self, index: usize, p: &PlayerBlockPlacement) {
        if self.players[index].living.health <= 0.0 {
            return;
        }
        let (x, y, z) = (p.x, i32::from(p.y), p.z);
        let side = i32::from(p.direction);
        let held = self.players[index].inventory.current_stack().cloned();
        let build_limit = self.build_limit();
        let mut resync = false;
        if p.direction == 255 {
            let Some(stack) = held else {
                return;
            };
            self.try_use_item(index, stack);
        } else if y >= build_limit - 1 && (side == 1 || y >= build_limit) {
            let message = ChatComponent::translation(
                "build.tooHigh",
                vec![TranslationArg::Text(build_limit.to_string())],
            )
            .with_color(ChatFormatting::Red);
            self.players[index]
                .connection
                .send(clientbound::Chat { message });
            resync = true;
        } else {
            let player = &self.players[index];
            let (dx, dy, dz) = (
                player.pos.0 - (f64::from(x) + 0.5),
                player.pos.1 - (f64::from(y) + 0.5),
                player.pos.2 - (f64::from(z) + 0.5),
            );
            if player.has_moved()
                && dx * dx + dy * dy + dz * dz < 64.0
                && !self.is_block_protected(index, x, z)
            {
                self.activate_block_or_use_item(
                    index,
                    held,
                    x,
                    y,
                    z,
                    side,
                    (p.facing_x, p.facing_y, p.facing_z),
                );
            }
            resync = true;
        }
        if resync {
            self.send_block(index, x, y, z);
            let (ox, oy, oz) = offset(x, y, z, side);
            self.send_block(index, ox, oy, oz);
        }

        // Stack bookkeeping after the use.
        let player = &mut self.players[index];
        let slot = usize::try_from(player.inventory.current_item).ok();
        let mut current = player.inventory.current_stack().cloned();
        if let (Some(s), Some(slot)) = (&current, slot)
            && s.size == 0
        {
            player.inventory.set(slot, None);
            current = None;
        }
        let use_duration = current
            .as_ref()
            .and_then(|s| self.items.get(i32::from(s.item)))
            .map_or(0, |i| i.max_use_duration);
        if current.is_none() || use_duration == 0 {
            // isChangingQuantityOnly: the changes are remembered, not sent.
            player.window.detect_changes(&player.inventory);
            let echoed = match (&current, &p.stack) {
                (None, None) => true,
                (Some(c), Some(w)) => {
                    ItemStack::from_wire(w.item_id, w.count, w.damage, w.tag.clone(), &self.items)
                        .is_some_and(|s| &s == c)
                }
                _ => false,
            };
            if !echoed && let Some(window_slot) = slot.and_then(window_slot_of_inventory) {
                player.connection.send(clientbound::SetSlot {
                    window_id: 0,
                    slot: window_slot,
                    stack: wire_stack(current.as_ref(), &self.items),
                });
            }
        }
    }

    /// `ItemInWorldManager.tryUseItem`: the held item's `onItemRightClick`
    /// (buckets; the other items' are not ported). When the stack changed,
    /// it goes into the selected slot and the inventory is sent again.
    fn try_use_item(&mut self, index: usize, mut stack: ItemStack) {
        let Some(item) = self.items.get(i32::from(stack.item)) else {
            return;
        };
        if item.class == "ItemLilyPad" {
            self.use_lily_pad(index, stack);
            return;
        }
        if item.class != "ItemBucket" {
            if item.overrides.contains(&"onItemRightClick") {
                debug!("onItemRightClick of {} is not ported", item.name);
            }
            return;
        }
        let player = &self.players[index];
        let creative = player.game_type == GameType::Creative;
        let liquids = item.name == "minecraft:bucket";
        let hit = match self
            .world
            .view()
            .player_look_hit(player.pos, player.rotation, liquids)
        {
            Ok(Some(hit)) if !hit.miss => hit,
            Ok(_) => return,
            Err(u) => {
                debug!("not using {}: {u:?}", item.name);
                return;
            }
        };
        // World.canMineBlock: the spawn protection.
        if self.is_block_protected(index, hit.x, hit.z) {
            return;
        }
        let used = match self.world.edit(|w| w.use_bucket(item, hit)) {
            Ok(used) => used,
            Err(u) => {
                debug!("not using {} at {hit:?}: {u:?}", item.name);
                return;
            }
        };
        // Creative players keep the stack they had (the same stack back:
        // tryUseItem changes nothing).
        if creative || used == BucketUse::Nothing {
            return;
        }
        match used {
            BucketUse::Filled(name) => {
                let Some(filled) = self.items.id_of(name) else {
                    return;
                };
                let mut filled = ItemStack::new(filled, 1, 0);
                // func_150910_a: one bucket of the stack is filled.
                stack.size -= 1;
                if stack.size <= 0 {
                    stack = filled;
                } else if !self.players[index].inventory.add_item_stack(
                    &mut filled,
                    &self.items,
                    false,
                ) {
                    self.drop_item(index, Some(filled), false);
                }
            }
            BucketUse::Emptied => {
                let Some(bucket) = self.items.id_of("minecraft:bucket") else {
                    return;
                };
                stack = ItemStack::new(bucket, 1, 0);
            }
            BucketUse::Nothing => return,
        }
        let player = &mut self.players[index];
        if let Ok(slot) = usize::try_from(player.inventory.current_item) {
            let stack = (stack.size != 0).then_some(stack);
            player.inventory.set(slot, stack);
        }
        // sendContainerToPlayer(inventoryContainer).
        player.send_inventory_window(&self.items);
    }

    /// `ItemLilyPad.onItemRightClick` through `tryUseItem`: a pad on the
    /// still water the player looks at; a survival player's stack shrinks
    /// and the inventory is sent again.
    fn use_lily_pad(&mut self, index: usize, mut stack: ItemStack) {
        let player = &self.players[index];
        let game_type = player.game_type;
        let hit = match self
            .world
            .view()
            .player_look_hit(player.pos, player.rotation, true)
        {
            Ok(Some(hit)) if !hit.miss => hit,
            Ok(_) => return,
            Err(u) => {
                debug!("not using a lily pad: {u:?}");
                return;
            }
        };
        // World.canMineBlock (spawn protection), canPlayerEdit (not in
        // adventure mode).
        if self.is_block_protected(index, hit.x, hit.z) || game_type == GameType::Adventure {
            return;
        }
        let placed = match self.world.edit(|w| w.use_lily_pad(hit)) {
            Ok(placed) => placed,
            Err(u) => {
                debug!("not placing a lily pad at {hit:?}: {u:?}");
                return;
            }
        };
        // Creative: the same stack back, so tryUseItem changes nothing.
        if !placed || game_type == GameType::Creative {
            return;
        }
        stack.size -= 1;
        let player = &mut self.players[index];
        if let Ok(slot) = usize::try_from(player.inventory.current_item) {
            player
                .inventory
                .set(slot, (stack.size != 0).then_some(stack));
        }
        player.send_inventory_window(&self.items);
    }

    /// `ItemInWorldManager.activateBlockOrUseItem`.
    #[allow(clippy::too_many_arguments)]
    fn activate_block_or_use_item(
        &mut self,
        index: usize,
        held: Option<ItemStack>,
        x: i32,
        y: i32,
        z: i32,
        side: i32,
        hit: (f32, f32, f32),
    ) {
        let player = &self.players[index];
        let clicked = self.world.view().block_id(x, y, z);
        if !player.entity.sneaking() || held.is_none() {
            let blocks = self.world.blocks();
            let overrides = blocks
                .def(clicked)
                .is_some_and(|d| d.info.overrides("onBlockActivated"));
            match blocks.behavior(clicked).cloned() {
                Some(b) if b.ports("onBlockActivated") => {
                    // Refusals see World.rand as it is.
                    let mut rand = self.world.rand().clone();
                    let refused =
                        b.refuse_activate(&self.world.view().with_rand(&mut rand), x, y, z);
                    if let Some(what) = refused {
                        debug!("not activating the block at ({x}, {y}, {z}): {what}");
                        return;
                    }
                    // Its effects go out after the packet, without this player.
                    let player = Placer {
                        yaw: player.rotation.0,
                        pitch: player.rotation.1,
                        pos: player.pos,
                    };
                    let mut in_hand = held.clone();
                    let before = self.players[index].inventory.main.clone();
                    let used = self.with_acting_player(index, player, &mut in_hand, |w, p| {
                        b.on_block_activated_holding(w, x, y, z, p)
                    });
                    let given = self.players[index].inventory.main != before;
                    if in_hand != held || given {
                        // The block used up or changed the held stack, or
                        // gave the player something (sendContainerToPlayer).
                        let p = &mut self.players[index];
                        if let Ok(slot) = usize::try_from(p.inventory.current_item) {
                            p.inventory.set(slot, in_hand);
                        }
                        p.send_inventory_window(&self.items);
                        return;
                    }
                    if let Some((wx, wy, wz)) = self.world.take_open_workbench() {
                        self.players[index].display_gui_workbench(wx, wy, wz, clicked, &self.items);
                    }
                    if let Some((upper, lower)) = self.world.take_open_chest() {
                        let dropped = self.players[index].display_gui_chest(
                            &mut self.world,
                            upper,
                            lower,
                            &self.items,
                        );
                        for stack in dropped {
                            self.drop_item(index, Some(stack), false);
                        }
                    }
                    if let Some(pos) = self.world.take_open_dispenser() {
                        self.players[index].display_gui_dispenser(
                            &mut self.world,
                            pos,
                            &self.items,
                        );
                    }
                    if let Some((pos, serial)) = self.world.take_open_ender_chest() {
                        let dropped = self.players[index].display_gui_ender_chest(
                            &mut self.world,
                            pos,
                            serial,
                            &self.items,
                        );
                        for stack in dropped {
                            self.drop_item(index, Some(stack), false);
                        }
                    }
                    if let Some(pos) = self.world.take_open_furnace() {
                        let dropped = self.players[index].display_gui_furnace(
                            &mut self.world,
                            pos,
                            &self.items,
                        );
                        for stack in dropped {
                            self.drop_item(index, Some(stack), false);
                        }
                    }
                    if let Some((ex, ey, ez, name)) = self.world.take_open_enchantment_table() {
                        self.players[index].display_gui_enchantment(
                            &self.world,
                            (ex, ey, ez),
                            name,
                            &self.items,
                        );
                    }
                    if let Some((ax, ay, az)) = self.world.take_open_anvil() {
                        self.players[index].display_gui_anvil(
                            &self.world,
                            (ax, ay, az),
                            &self.items,
                        );
                    }
                    if used {
                        return;
                    }
                }
                _ if overrides => {
                    debug!("onBlockActivated of block {clicked} is not ported");
                    return;
                }
                _ => {}
            }
        }
        let player = &self.players[index];
        let Some(mut stack) = held else { return };
        let Some(item) = self.items.get(i32::from(stack.item)) else {
            return;
        };
        if !places_blocks(item) {
            // Item.onItemUse is a no-op unless the item overrides it; those
            // overrides are not ported.
            return;
        }
        let creative = player.game_type == GameType::Creative;
        let entities: Vec<AxisAlignedBB> = self
            .players
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != index)
            .map(|(_, p)| player_box(p.pos))
            .collect();
        let (damage, size) = (stack.damage(), stack.size);
        let user = User {
            placer: Placer {
                yaw: player.rotation.0,
                pitch: player.rotation.1,
                pos: player.pos,
            },
            bounding_box: player_box(player.pos),
        };
        // EntityPlayer.canPlayerEdit: an adventure player cannot place a
        // sign (ItemSign.canItemEditBlocks is false).
        let sign = item.class == "ItemSign";
        if sign && player.game_type == GameType::Adventure {
            return;
        }
        let entity_id = player.entity_id;
        let (outcome, wear) = self.world.edit(|w| {
            let o = w.use_item(item, &mut stack, (x, y, z), side, hit, user, &entities);
            // displayGUIEditSign: the sign remembers who may edit it.
            if sign
                && let PlaceOutcome::Used(Some(p)) = o
                && let Some(tile) = w.sign_tile_at_mut(p.pos.0, p.pos.1, p.pos.2)
            {
                tile.player = Some(entity_id);
            }
            (o, std::mem::take(&mut w.tool_damage))
        });
        if sign && let PlaceOutcome::Used(Some(p)) = outcome {
            self.players[index]
                .connection
                .send(clientbound::SignEditorOpen {
                    x: p.pos.0,
                    y: p.pos.1,
                    z: p.pos.2,
                });
        }
        if creative {
            // Creative placement keeps the stack as it was.
            stack.set_damage(damage);
            stack.size = size;
        } else if wear > 0 {
            self.damage_item(index, &mut stack, wear);
        }
        match outcome {
            PlaceOutcome::Unsupported(u) => debug!("not placing at ({x}, {y}, {z}): {u:?}"),
            // The place sound is a world sound of the edit.
            PlaceOutcome::Used(_) | PlaceOutcome::Refused => {}
        }
        if !creative && let Ok(slot) = usize::try_from(self.players[index].inventory.current_item) {
            self.players[index].inventory.set(slot, Some(stack));
        }
    }

    /// `processUpdateSign` (`C12`): in a loaded chunk, a sign the editor
    /// was opened for this player takes the four lines (each over 15
    /// characters or with a character `ChatAllowedCharacters` refuses
    /// becomes `"!?"`) and goes to the players again (`S33`). The sign
    /// stays editable by that player (vanilla never clears it on the
    /// server).
    pub(super) fn handle_update_sign(&mut self, index: usize, p: &UpdateSign) {
        let (x, y, z) = (p.x, i32::from(p.y), p.z);
        let entity_id = self.players[index].entity_id;
        let lines = p
            .lines
            .clone()
            .map(|l| mc_world::tile::filter_sign_line(&l));
        let refused = self.world.edit(|w| {
            // World.blockExists.
            if !w.check_chunks_exist(x, y, z, x, y, z) {
                return false;
            }
            // getTileEntity creates the missing tile entity of a sign block.
            let id = w.block_id(x, y, z);
            if w.sign_tile_at(x, y, z).is_none()
                && w.blocks
                    .def(id)
                    .is_some_and(|d| d.info.class == "BlockSign")
            {
                w.store_sign_tile(x, y, z, mc_world::tile::SignTile::new());
            }
            let Some(tile) = w.sign_tile_at_mut(x, y, z) else {
                // Not a sign: the lines are checked, and nothing changes.
                return false;
            };
            if !tile.editable || tile.player != Some(entity_id) {
                return true;
            }
            tile.text = lines;
            mc_world::block::behavior::BlockWorld::mark_block_for_update(w, x, y, z);
            false
        });
        if refused {
            warn!(
                "Player {} just tried to change non-editable sign",
                self.players[index].name()
            );
        }
    }

    /// `WorldManager.playAuxSFX`: the effects edits played, to the players
    /// within 64 blocks; `actor` (the player the edit ran for) is left out
    /// of the effects played on its behalf.
    pub(super) fn send_world_effects(&mut self, actor: Option<usize>) {
        for e in self.world.take_effects() {
            let except = if e.by_player { actor } else { None };
            let (x, y, z) = e.pos;
            self.play_aux_sfx(except, e.effect_id, x, y, z, e.data);
        }
    }

    /// `S24PacketBlockAction` for the block events that ran, to the players
    /// within 64 blocks.
    pub(super) fn send_block_events(&mut self) {
        for e in std::mem::take(&mut self.world.sent_block_events) {
            let (x, y, z) = e.pos;
            let packet = clientbound::BlockAction {
                x,
                y: y as i16,
                z,
                event_id: (e.id & 255) as u8,
                param: (e.param & 255) as u8,
                block_id: i32::from(e.block),
            };
            let at = (f64::from(x), f64::from(y), f64::from(z));
            self.send_to_all_near(None, at, 64.0, &packet);
        }
    }

    /// `WorldManager.playSound`: the sounds block edits played, to the
    /// players within `16` blocks (`16 * volume` for loud sounds).
    pub(super) fn send_world_sounds(&mut self) {
        for s in self.world.take_sounds() {
            let packet = SoundEffect::new(s.name, s.pos.0, s.pos.1, s.pos.2, s.volume, s.pitch);
            let range = if s.volume > 1.0 {
                f64::from(16.0 * s.volume)
            } else {
                16.0
            };
            self.send_to_all_near(None, s.pos, range, &packet);
        }
    }

    /// `PlayerManager.updatePlayerInstances`: each flagged chunk's packet to
    /// the players that already have the chunk.
    pub(super) fn send_block_updates(&mut self) {
        for (pos, update, descriptions) in self.world.take_block_updates() {
            for p in &self.players {
                if !p.watching.contains(&pos) || p.chunk_queue.contains(&pos) {
                    continue;
                }
                match &update {
                    crate::world::BlockUpdate::Single(c) => p.connection.send(*c),
                    crate::world::BlockUpdate::Multi(m) => p.connection.send(m.clone()),
                    crate::world::BlockUpdate::Sections(s) => p.connection.send(s.clone()),
                };
                for d in &descriptions {
                    p.connection.send(d.clone());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_slots_follow_container_player() {
        assert_eq!(window_slot_of_inventory(0), Some(36));
        assert_eq!(window_slot_of_inventory(8), Some(44));
        assert_eq!(window_slot_of_inventory(9), Some(9));
        assert_eq!(window_slot_of_inventory(36), Some(8));
        assert_eq!(window_slot_of_inventory(39), Some(5));
        assert_eq!(window_slot_of_inventory(40), None);
    }

    #[test]
    fn offsets_wrap_like_java() {
        assert_eq!(offset(i32::MAX, 0, 0, 5), (i32::MIN, 0, 0));
        assert_eq!(offset(0, 0, i32::MIN, 2), (0, 0, i32::MAX));
        assert_eq!(offset(1, 2, 3, 255), (1, 2, 3));
    }

    #[test]
    fn player_box_matches_set_position() {
        let b = player_box((0.5, 4.0, 0.5));
        assert_eq!(b.min_x, 0.5 - f64::from(0.3_f32));
        assert_eq!(b.max_y, 4.0 + f64::from(1.8_f32));
    }
}
