//! A player's health on the server: the living part of
//! `EntityPlayerMP.onUpdateEntity` (falling out of the world, the water
//! check, the hurt and death timers, pickups, hunger), falls
//! (`handleFalling`), damage (`EntityPlayerMP.attackEntityFrom` through
//! [`mc_world::living`]), death (`onDeath`, `onDeathUpdate`) and respawn
//! (`C16` -> `recreatePlayerEntity`).
//!
//! The server does not run the player's own physics
//! (`moveEntityWithHeading`): its fall distance comes from the positions
//! the client sends, and is reset in water and on ladders and vines as
//! that physics would. Its motion is taken as zero (the `S12` of a hit).

use mc_core::chat::{ChatComponent, ChatStyle, ClickAction, TranslationArg};
use mc_core::math::{floor_double, AxisAlignedBB};
use mc_protocol::packets::play::clientbound::{self, EntityVelocity, SoundEffect};
use mc_world::living::{ArmorHit, CombatEntry, DamageSource, Hit};
use tracing::debug;

use super::Server;
use super::interaction::player_box;

impl Server {
    /// The living part of `onUpdateEntity`, run for each movement packet
    /// with the player still at `at` (before the new position applies).
    pub(super) fn update_living(&mut self, index: usize, at: (f64, f64, f64)) {
        // Entity.onEntityUpdate: handleWaterMovement, then the void.
        let in_water = self.eyes_free_water(at);
        let p = &mut self.players[index];
        if in_water {
            p.fall_distance = 0.0;
        }
        p.in_water = in_water;
        if at.1 < -64.0 {
            // kill(): attackEntityFrom(outOfWorld, 4).
            self.hurt_player(index, DamageSource::OutOfWorld, 4.0);
        }
        // EntityLivingBase.onEntityUpdate: the hurt timer, the death timer.
        let p = &mut self.players[index];
        if p.living.hurt_time > 0 {
            p.living.hurt_time -= 1;
        }
        if p.living.health <= 0.0 {
            self.death_update(index);
        }
        // EntityLivingBase.onUpdate: the fight is forgotten after a while.
        let p = &mut self.players[index];
        if p.ticks_existed % 20 == 0 {
            let alive = !p.removed && p.living.health > 0.0;
            p.combat.expire(p.ticks_existed, alive);
        }
        // onLivingUpdate: collideWithPlayer.
        self.pickup_items(index, at);
        // EntityPlayer.onUpdate: FoodStats.onUpdate.
        let (difficulty, regen) = (self.world.difficulty, self.world.natural_regeneration);
        let starving = self.players[index].living.food_tick(difficulty, regen);
        if starving {
            self.hurt_player(index, DamageSource::Starve, 1.0);
        }
        self.sync_living(index);
        self.players[index].sync_stats();
    }

    /// The watched health and absorption follow the living state.
    fn sync_living(&mut self, index: usize) {
        let p = &mut self.players[index];
        let (health, absorption) = (p.living.health, p.living.absorption);
        p.entity.set_health(health);
        p.entity.set_absorption(absorption);
    }

    /// `Entity.handleWaterMovement`'s check for a player standing at `at`.
    fn eyes_free_water(&mut self, at: (f64, f64, f64)) -> bool {
        let bb = player_box(at)
            .expand(0.0, -0.400_000_005_960_464_5, 0.0)
            .contract(0.001, 0.001, 0.001);
        self.world.view().reaches_material(&bb, "water")
    }

    /// `EntityLivingBase.isOnLadder` at `pos`: the block at the feet.
    fn ladder_at(&mut self, pos: (f64, f64, f64)) -> Option<&'static str> {
        let (x, y, z) = (floor_double(pos.0), floor_double(pos.1), floor_double(pos.2));
        let view = self.world.view();
        let id = view.block_id(x, y, z);
        match view.blocks.def(id).map(|d| d.info.name) {
            Some("minecraft:ladder") => Some("ladder"),
            Some("minecraft:vine") => Some("vines"),
            _ => None,
        }
    }

    /// `handleFalling(dy, onGround)` after a move to the player's current
    /// position: `EntityLivingBase.updateFallState` (the landing particles
    /// and the block's `onFallenUpon`), then `Entity.updateFallState` (the
    /// fall itself).
    pub(super) fn handle_falling(&mut self, index: usize, dy: f64, on_ground: bool) {
        let pos = self.players[index].pos;
        // moveEntityWithHeading: ladders and vines stop a fall.
        if self.ladder_at(pos).is_some() {
            self.players[index].fall_distance = 0.0;
        }
        // updateFallState: handleWaterMovement when not in water already.
        if !self.players[index].in_water && self.eyes_free_water(pos) {
            self.players[index].fall_distance = 0.0;
            self.players[index].in_water = true;
        }
        let fall = self.players[index].fall_distance;
        if on_ground && fall > 0.0 {
            let (x, y, z) = (
                floor_double(pos.0),
                floor_double(pos.1 - 0.200_000_002_980_232_24),
                floor_double(pos.2),
            );
            let (mut block, mut by) = (self.world.view().block_id(x, y, z), y);
            let air = |s: &Self, id: u16| s.world.blocks().def(id).is_none_or(|d| d.material.name == "air");
            if air(self, block) {
                // Fences, walls and fence gates reach into the block above.
                let below = self.world.view().block_id(x, y - 1, z);
                let render = self.world.blocks().def(below).map_or(-1, |d| d.info.render_type);
                if matches!(render, 11 | 32 | 21) {
                    block = below;
                    by = y - 1;
                }
            } else if fall > 3.0 {
                let data = mc_core::math::ceiling_float_int(fall - 3.0);
                self.play_aux_effect_all(2006, x, y, z, data);
            }
            let behavior = self.world.blocks().behavior(block).cloned();
            if let Some(b) = behavior.filter(|b| b.ports("onFallenUpon")) {
                let dirt = self.world.blocks().id_from_name("dirt").unwrap_or(3);
                match self.world.view().check_set_block(x, by, z, dirt) {
                    Ok(()) => self.world.edit(|w| b.on_fallen_upon(w, x, by, z, fall)),
                    Err(u) => debug!("not trampling ({x}, {by}, {z}): {u:?}"),
                }
            }
        }
        // Entity.updateFallState.
        if on_ground {
            if fall > 0.0 {
                self.fall(index, fall);
                self.players[index].fall_distance = 0.0;
            }
        } else if dy < 0.0 {
            let p = &mut self.players[index];
            p.fall_distance = (f64::from(p.fall_distance) - dy) as f32;
        }
    }

    /// `EntityPlayer.fall` / `EntityLivingBase.fall`.
    fn fall(&mut self, index: usize, distance: f32) {
        if self.players[index].abilities().allow_flying {
            return;
        }
        let damage = mc_core::math::ceiling_float_int(distance - 3.0);
        if damage <= 0 {
            return;
        }
        let name = if damage > 4 {
            "game.player.hurt.fall.big"
        } else {
            "game.player.hurt.fall.small"
        };
        self.player_sound(index, name, 1.0, 1.0);
        self.hurt_player(index, DamageSource::Fall, damage as f32);
        let pos = self.players[index].pos;
        let (x, y, z) = (
            floor_double(pos.0),
            floor_double(pos.1 - 0.200_000_002_980_232_24),
            floor_double(pos.2),
        );
        let id = self.world.view().block_id(x, y, z);
        if let Some(d) = self.world.blocks().def(id).filter(|d| d.material.name != "air") {
            let s = d.info.sound;
            let (step, volume, pitch) = (s.step, s.volume * 0.5, s.pitch * 0.75);
            self.player_sound(index, step, volume, pitch);
        }
    }

    /// `EntityPlayer.playSound`: `playSoundToNearExcept`, the players near
    /// this one hear it, not this one.
    fn player_sound(&self, index: usize, name: &str, volume: f32, pitch: f32) {
        let pos = self.players[index].pos;
        let packet = SoundEffect::new(name, pos.0, pos.1, pos.2, volume, pitch);
        let range = if volume > 1.0 { f64::from(16.0 * volume) } else { 16.0 };
        self.send_to_everyone_near(Some(index), pos, range, &packet);
    }

    /// `playAuxSFX(id, x, y, z, data)`: `S28` to everyone within 64.
    fn play_aux_effect_all(&self, effect_id: i32, x: i32, y: i32, z: i32, data: i32) {
        let packet = clientbound::Effect {
            effect_id,
            x,
            y: y as u8,
            z,
            data,
            broadcast: false,
        };
        let at = (f64::from(x), f64::from(y), f64::from(z));
        self.send_to_everyone_near(None, at, 64.0, &packet);
    }

    /// `EntityPlayerMP.attackEntityFrom`: whether the hit went through.
    pub(super) fn hurt_player(&mut self, index: usize, source: DamageSource, amount: f32) -> bool {
        let pvp_fall = self.props.pvp && source == DamageSource::Fall;
        let p = &mut self.players[index];
        if p.removed {
            return false;
        }
        if !pvp_fall && p.spawn_invulnerable > 0 && source != DamageSource::OutOfWorld {
            return false;
        }
        let disable_damage = p.abilities().invulnerable;
        let (world_rand, enchantment_rand) = self.world.rands();
        let mut armor = ArmorHit {
            armor: &mut p.inventory.armor,
            items: &self.items,
            rand: &mut p.rand,
            world_rand,
            enchantment_rand,
            broke: Vec::new(),
        };
        let with_armor = (!source.is_absolute()).then_some(&mut armor);
        let hit = p.living.attack(source, amount, disable_damage, with_armor);
        let broke = std::mem::take(&mut armor.broke);
        for pitch in broke {
            self.play_break_sound(index, pitch);
        }
        let Some(hit) = hit else {
            return false;
        };
        self.after_hit(index, source, hit);
        true
    }

    /// What follows a hit: the combat log, the hurt animation (`S1A` 2)
    /// and knock (`S12`), the hurt or death sound, and death.
    fn after_hit(&mut self, index: usize, source: DamageSource, hit: Hit) {
        let pos = self.players[index].pos;
        if hit.took_health {
            let location = self.ladder_at(pos).or_else(|| self.players[index].in_water.then_some("water"));
            let p = &mut self.players[index];
            let alive = p.living.health > 0.0;
            let entry = CombatEntry {
                source,
                fall_distance: p.fall_distance,
                location,
            };
            p.combat.record(entry, p.ticks_existed, alive);
        }
        self.sync_living(index);
        let id = self.players[index].entity_id;
        if hit.fresh {
            // setEntityState(2): the watchers and the player itself.
            let status: mc_protocol::packets::play::PlayClientbound =
                clientbound::EntityStatus { entity_id: id, status: 2 }.into();
            self.tracker.send_to_tracking(&self.players, id, &status);
            self.players[index].connection.send(status);
            if source != DamageSource::Drown {
                let knock: mc_protocol::packets::play::PlayClientbound =
                    EntityVelocity::new(id, [0.0; 3]).into();
                self.tracker.send_to_tracking(&self.players, id, &knock);
                self.players[index].connection.send(knock);
            }
        }
        let r = &mut self.players[index].rand;
        if hit.died {
            if hit.fresh {
                let pitch = (r.next_float() - r.next_float()) * 0.2 + 1.0;
                self.player_sound(index, "game.player.die", 1.0, pitch);
            }
            self.on_death(index);
        } else if hit.fresh {
            let pitch = (r.next_float() - r.next_float()) * 0.2 + 1.0;
            self.player_sound(index, "game.player.hurt", 1.0, pitch);
        }
    }

    /// `EntityPlayerMP.onDeath`: the death message to everyone, then the
    /// inventory falls out.
    fn on_death(&mut self, index: usize) {
        let p = &self.players[index];
        let name = p.name().to_owned();
        let formatted = ChatComponent::text(&name).with_style(
            ChatStyle::default().with_click_event(ClickAction::SuggestCommand, format!("/msg {name} ")),
        );
        let message = ChatComponent::translation(
            p.combat.death_message_key(),
            vec![TranslationArg::Component(formatted)],
        );
        self.broadcast(clientbound::Chat { message });
        if !self.world.keep_inventory {
            // InventoryPlayer.dropAllItems: the main slots, then the armour.
            for slot in 0..mc_world::inventory::MAIN_SIZE {
                let stack = self.players[index].inventory.main[slot].take();
                self.drop_item_scattered(index, stack);
            }
            for slot in 0..4 {
                let stack = self.players[index].inventory.armor[slot].take();
                self.drop_item_scattered(index, stack);
            }
        }
        let p = &mut self.players[index];
        p.combat.expire(p.ticks_existed, false);
    }

    /// `EntityPlayer.func_146097_a(stack, true, false)`: an item falling out
    /// of the player in a random direction.
    fn drop_item_scattered(&mut self, index: usize, stack: Option<mc_world::ItemStack>) {
        let Some(stack) = stack.filter(|s| s.size != 0) else {
            return;
        };
        let (x, y, z) = self.players[index].pos;
        let mut e = self.world.new_item(x, y - 0.300_000_011_920_928_96 + f64::from(1.62_f32), z, stack);
        e.pickup_delay = 40;
        let rand = &mut self.players[index].rand;
        let speed = rand.next_float() * 0.5;
        let angle = rand.next_float() * std::f32::consts::PI * 2.0;
        e.base.motion = [
            f64::from(-mc_core::math::sin(angle) * speed),
            0.200_000_002_980_232_24,
            f64::from(mc_core::math::cos(angle) * speed),
        ];
        self.world.spawn_item(e);
        self.sync_entity_events();
    }

    /// `EntityLivingBase.onDeathUpdate`: twenty ticks after death the
    /// experience falls out and the player leaves the world.
    fn death_update(&mut self, index: usize) {
        let p = &mut self.players[index];
        p.living.death_time += 1;
        if p.living.death_time != 20 {
            return;
        }
        if self.world.do_mob_loot && !p.removed {
            // getExperiencePoints: nothing with keepInventory.
            let xp = if self.world.keep_inventory {
                0
            } else {
                (p.experience_level.saturating_mul(7)).min(100)
            };
            let pos = p.pos;
            self.world.spawn_xp(pos, xp);
            self.sync_entity_events();
        }
        // setDead: the containers close and drop what they hold.
        if !self.players[index].removed {
            let dropped = self.players[index].close_on_set_dead(&mut self.world);
            for stack in dropped {
                self.drop_item(index, Some(stack), false);
            }
        }
        let p = &mut self.players[index];
        if !p.removed {
            p.removed = true;
            let id = p.entity_id;
            self.tracker.untrack_player(&self.players, id);
        }
        // The death particles draw from the player's rand.
        let r = &mut self.players[index].rand;
        for _ in 0..20 {
            for _ in 0..3 {
                r.next_gaussian();
            }
            for _ in 0..3 {
                r.next_float();
            }
        }
    }

    /// `processClientStatus(PERFORM_RESPAWN)` -> `recreatePlayerEntity`: a
    /// dead player comes back at the spawn with a fresh body.
    pub(super) fn respawn(&mut self, index: usize) {
        if self.players[index].living.health > 0.0 {
            return;
        }
        let id = self.players[index].entity_id;
        if !self.players[index].removed {
            self.tracker.untrack_player(&self.players, id);
        }
        self.players[index].stop_watching();
        // The new EntityPlayerMP: spawn fuzz, then up out of any blocks.
        let pos = self.spawn_point_for(self.players[index].game_type);
        let keep = self.world.keep_inventory;
        let p = &mut self.players[index];
        p.reset_for_respawn(pos, keep);
        let mut pos = p.pos;
        loop {
            let bb = player_box(pos);
            let blocked = !self.world.view().entity_collisions(&bb).is_empty();
            if !blocked || pos.1 > 300.0 {
                break;
            }
            pos.1 += 1.0;
        }
        let difficulty = mc_protocol::types::Difficulty::from_id(self.world.difficulty)
            .unwrap_or(mc_protocol::types::Difficulty::Normal);
        let p = &mut self.players[index];
        p.pos = pos;
        p.connection.send(clientbound::Respawn {
            dimension: 0,
            difficulty,
            game_type: p.game_type,
            level_type: "flat".into(),
        });
        p.set_location(pos, (0.0, 0.0));
        let (sx, sy, sz) = self.world.spawn;
        p.connection.send(clientbound::SpawnPosition { x: sx, y: sy, z: sz });
        p.connection.send(clientbound::SetExperience {
            bar: p.experience_bar,
            level: p.experience_level as i16,
            total: p.experience_total as i16,
        });
        p.connection.send(clientbound::TimeUpdate::new(
            self.world.total_time,
            self.world.world_time,
            self.world.do_daylight_cycle,
        ));
        p.start_watching(self.view_radius);
        p.entity.head_yaw = 0.0;
        self.tracker.track_player(
            &mut self.players,
            index,
            self.props.view_distance,
            &self.items,
            &self.world.entities,
        );
        // addSelfToInternalCraftingInventory.
        self.players[index].send_inventory_window(&self.items);
    }

    /// The `EntityPlayerMP` constructor's spawn point: the world spawn with
    /// fuzz outside adventure mode.
    pub(super) fn spawn_point_for(&mut self, game_type: mc_protocol::types::GameType) -> (f64, f64, f64) {
        let (sx, mut sy, sz) = self.world.spawn;
        let (mut x, mut z) = (sx, sz);
        if game_type != mc_protocol::types::GameType::Adventure {
            let fuzz = (self.props.spawn_protection - 6).max(5);
            let mut entity_rand = mc_core::JavaRandom::new_unseeded();
            x += entity_rand.next_int_bounded(fuzz * 2) - fuzz;
            z += entity_rand.next_int_bounded(fuzz * 2) - fuzz;
            sy = self.world.top_solid_block(x, z).unwrap_or(sy);
        }
        (f64::from(x) + 0.5, f64::from(sy), f64::from(z) + 0.5)
    }

    /// `sendToAllNearExcept` over every player.
    fn send_to_everyone_near(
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

    /// A box for tests of the blocks around a player.
    #[allow(dead_code)]
    fn feet_box(pos: (f64, f64, f64)) -> AxisAlignedBB {
        player_box(pos)
    }
}
