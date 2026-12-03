//! Lighting parity against vanilla 1.7.10: replays the script recorded by
//! `tools/golden-java/McWorldLightGolden.java` on a 5x5 grid of chunks and
//! compares every chunk's height map, light arrays and lighting flags with
//! the hashes the vanilla `World`/`Chunk` code produced.

#[rustfmt::skip]
mod vectors;
#[rustfmt::skip]
mod collision_vectors;
mod collision;
#[rustfmt::skip]
#[allow(clippy::type_complexity)]
mod raytrace_vectors;
mod raytrace;
#[rustfmt::skip]
#[allow(clippy::type_complexity)]
mod entity_item_vectors;
mod entity_item;
#[rustfmt::skip]
mod crafting_vectors;
mod crafting;
#[rustfmt::skip]
mod enchant_vectors;
mod enchant;

use std::collections::HashMap;

use mc_core::JavaRandom;
use mc_core::math::AxisAlignedBB;
use mc_world::block::behavior::{ActingPlayer, Placer};
use mc_world::block::lookup::RegistryLookup;
use mc_world::edit::{AuxEffect, FallingSpawn, Scheduled, TickRun};
use mc_world::edit::{PlaceOutcome, User};
use mc_world::entity::falling::EntityFallingBlock;
use mc_world::entity::list::EntityList;
use mc_world::entity::{Entity, WorldEntity};
use mc_world::random_tick::RandomTicks;
use mc_world::tick::TickList;
use mc_world::{BlockRegistry, Chunk, ChunkMap, LightQueue, LightType, Lighting};
use mc_world::{ItemRegistry, ItemStack};

#[derive(Default)]
struct Chunks(HashMap<(i32, i32), Chunk>);

impl ChunkMap for Chunks {
    fn chunk(&self, x: i32, z: i32) -> Option<&Chunk> {
        self.0.get(&(x, z))
    }
    fn chunk_mut(&mut self, x: i32, z: i32) -> Option<&mut Chunk> {
        self.0.get_mut(&(x, z))
    }
}

struct Fnv(u64);

impl Fnv {
    fn byte(&mut self, b: u8) {
        self.0 ^= u64::from(b);
        self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
    }
    fn int(&mut self, v: i32) {
        for b in v.to_be_bytes() {
            self.byte(b);
        }
    }
    fn bytes(&mut self, b: &[u8]) {
        for &x in b {
            self.byte(x);
        }
    }
}

/// Mirrors `chunkHash` in the generator.
fn chunk_hash(c: &Chunk) -> u64 {
    let mut h = Fnv(0xcbf2_9ce4_8422_2325);
    for &v in c.height_map() {
        h.int(v);
    }
    h.int(c.height_map_minimum());
    for s in c.sections() {
        match s {
            None => h.byte(0),
            Some(s) => {
                h.byte(1);
                h.bytes(s.blocks_lsb());
                h.bytes(s.metadata_array().as_bytes());
                h.bytes(s.block_light_array().as_bytes());
                h.bytes(s.sky_light_array().expect("overworld section").as_bytes());
            }
        }
    }
    h.byte(u8::from(c.terrain_populated));
    h.byte(u8::from(c.light_populated));
    h.byte(u8::from(c.gap_lighting_updated()));
    h.byte(u8::from(c.ticked));
    h.int(c.queued_light_checks());
    for &b in c.update_skylight_columns() {
        h.byte(u8::from(b));
    }
    h.0
}

/// `ItemStack.addEnchantment(enchantment, level)`.
fn add_enchantment(stack: &mut ItemStack, id: i32, level: i32) {
    let tag = stack.tag.get_or_insert_with(mc_core::nbt::NbtCompound::new);
    let mut list = tag.get_list("ench", mc_core::nbt::tag_id::COMPOUND).clone();
    let mut e = mc_core::nbt::NbtCompound::new();
    e.set_short("id", id as i16);
    e.set_short("lvl", i16::from(level as i8));
    list.push(mc_core::nbt::Tag::Compound(e));
    tag.insert("ench", mc_core::nbt::Tag::List(list));
}

#[test]
fn lighting_matches_vanilla() {
    let blocks = BlockRegistry::vanilla();
    let items = ItemRegistry::vanilla();
    let lookup = RegistryLookup(&blocks);
    let mut chunks = Chunks::default();
    for cx in -2..=2 {
        for cz in -2..=2 {
            chunks.0.insert((cx, cz), Chunk::new(cx, cz));
        }
    }
    let mut queue = LightQueue::default();
    let mut ticks = TickList::new();
    let mut rand = JavaRandom::new(0);
    let mut now = 0i64;
    let mut snapshots = 0;
    // Block drops: what vanilla spawned (recorded before the op that
    // dropped them) and what the port dropped, compared at the end.
    let mut expected_drops = Vec::new();
    let mut expected_drop_motions = Vec::new();
    // Experience orbs: as recorded and as dropped.
    let mut expected_xp = Vec::new();
    let mut xp = Vec::new();
    let mut drops = Vec::new();
    // playAuxSFX calls, the same way.
    let mut expected_effects = Vec::new();
    let mut effects = Vec::new();
    // Falling blocks: the spawns vanilla made, the port's, and the entities.
    let mut expected_falling = Vec::new();
    let mut falling = Vec::new();
    let mut entities = EntityList::new();
    let mut next_id = 0;
    // Random ticks and every sound played.
    let mut random = RandomTicks::new(0, &mut JavaRandom::new(0));
    let mut expected_sounds = Vec::new();
    let mut sounds = Vec::new();
    // World.skylightSubtracted, as the generator sets it.
    let mut skylight = 0;
    let mut world_time = 0i64;
    // World.difficultySetting and Item.itemRand, as the generator sets them.
    let mut difficulty = 2;
    let mut item_rand = JavaRandom::new(0);
    // BlockRedstoneTorch's toggle list for the world.
    let mut toggles = Vec::new();
    // The digging player: feet, on the ground, held stack, armour, rand.
    let mut miner_pos = (0.0, 0.0, 0.0);
    let mut miner_ground = true;
    let mut miner_held: Option<ItemStack> = None;
    let mut miner_armor: [Option<ItemStack>; 4] = Default::default();
    let mut miner_rand = JavaRandom::new(0);
    let mut miner_health = mc_world::living::PlayerHealth::default();
    let mut miner_combat = mc_world::living::CombatTracker::default();
    let mut miner_fire: i32 = -20;
    let mut miner_air: i32 = 300;
    let mut miner_fall: f32 = 0.0;
    let mut miner_in_water = false;
    let mut miner_in_world = false;
    let mut miner_ticks = 0_i32;
    let mut attacker_pos = (0.0_f64, 0.0_f64, 0.0_f64);
    let mut attacker_yaw = 0.0_f32;
    let mut attacker_ground = true;
    let mut attacker_fall = 0.0_f32;
    let mut attacker_sprinting = false;
    let mut attacker_held: Option<ItemStack> = None;
    let mut attacker_rand = JavaRandom::new(0);
    let mut pending_env: Option<[i32; 12]> = None;
    let mut pending_pvp: Option<[i32; 12]> = None;
    let mut pending_pvp_motion: Option<[i32; 12]> = None;
    let mut pending_pvp_death: Option<[i32; 12]> = None;
    let mut enchantment_rand = JavaRandom::new(0);
    let mut pending_health: Option<[i32; 12]> = None;
    // Block events (WorldServer's queue), the piston tile entities in
    // ticking order, and the block events sent (S24), as the generator
    // recorded them and as the port ran them.
    let mut block_events = mc_world::tile::BlockEventQueue::default();
    let mut tiles: mc_world::tile::TileList = Vec::new();
    let mut expected_actions = Vec::new();
    let mut item_positions: Vec<[f64; 3]> = Vec::new();
    let mut actions = Vec::new();
    // The generator's player's rotation (activate uses it).
    // The generator's player's food (EntityPlayer.getFoodStats()).
    let mut food = mc_world::living::FoodStats::default();
    // The generator's player's inventory (slot 0 holds activate_holding's
    // stack) and the stack left after the last activate_holding.
    let mut inventory = mc_world::inventory::PlayerInventory::default();
    let mut last_held: Option<ItemStack> = None;
    // InventoryEnderChest.associatedChest of the generator's player.
    let mut ender_assoc: Option<((i32, i32, i32), u64)> = None;
    let mut player_look = Placer {
        yaw: 0.0,
        pitch: 0.0,
        pos: (0.5, 0.0, 0.5),
    };

    for (step, &(name, a)) in vectors::OPS.iter().enumerate() {
        if name == "seed" {
            rand.set_seed(i64::from(a[0]));
            continue;
        }
        if name == "items" {
            // The item entities' positions, in loaded order, follow.
            item_positions = entities
                .ids()
                .iter()
                .filter_map(|&id| entities.get_item(id).map(|e| e.base.pos))
                .collect();
            item_positions.reverse();
            continue;
        }
        if name == "item_pos" {
            let bits = |hi: i32, lo: i32| (u64::from(hi as u32) << 32) | u64::from(lo as u32);
            let want = [bits(a[0], a[1]), bits(a[2], a[3]), bits(a[4], a[5])];
            let got = item_positions.pop().map(|p| p.map(f64::to_bits));
            assert_eq!(got, Some(want), "step {step}: item position");
            continue;
        }
        if name == "block_action" {
            expected_actions.push((a[0], a[1], a[2], a[3], a[4], a[5]));
            continue;
        }
        if name == "item_rand" {
            item_rand.set_seed(i64::from(a[0]));
            continue;
        }
        if name == "difficulty" {
            difficulty = a[0];
            continue;
        }
        if name == "aux" {
            expected_effects.push(AuxEffect {
                by_player: a[5] == 1,
                effect_id: a[0],
                pos: (a[1], a[2], a[3]),
                data: a[4],
            });
            continue;
        }
        if name == "falling" {
            let bits = |hi: i32, lo: i32| {
                f64::from_bits((u64::from(hi as u32) << 32) | u64::from(lo as u32))
            };
            expected_falling.push(FallingSpawn {
                pos: (bits(a[0], a[1]), bits(a[2], a[3]), bits(a[4], a[5])),
                block: a[6] as u16,
                metadata: a[7],
                hurt_entities: a[8] == 1,
            });
            continue;
        }
        if let Some(sound) = name.strip_prefix("sound_") {
            let bits = |hi: i32, lo: i32| {
                f64::from_bits((u64::from(hi as u32) << 32) | u64::from(lo as u32))
            };
            let sound_name = if sound == "random_anvil_land" {
                "random.anvil_land".to_owned()
            } else {
                sound.replace('_', ".")
            };
            expected_sounds.push((
                sound_name,
                [bits(a[0], a[1]), bits(a[2], a[3]), bits(a[4], a[5])].map(f64::to_bits),
                a[6] as u32,
                a[7] as u32,
            ));
            continue;
        }
        if name == "skylight_check" {
            assert_eq!(
                mc_world::light::skylight_subtracted(i64::from(a[0])),
                a[1],
                "skylight at time {}",
                a[0]
            );
            continue;
        }
        if name == "skylight" {
            assert_eq!(
                mc_world::light::skylight_subtracted(i64::from(a[0])),
                a[1],
                "skylight at time {}",
                a[0]
            );
            skylight = a[1];
            world_time = i64::from(a[0]);
            continue;
        }
        if name == "seed_world" {
            random.update_lcg = a[0];
            random.ambient_countdown = a[1];
            continue;
        }
        if name == "armor" {
            miner_armor[a[0] as usize] = (a[1] != 0).then(|| {
                let mut s = ItemStack::new(a[1] as u16, 1, a[2]);
                if a[3] >= 0 {
                    add_enchantment(&mut s, a[3], a[4]);
                }
                s
            });
            continue;
        }
        if name == "health" {
            let h = &mut miner_health;
            h.set_health(f32::from_bits(a[0] as u32));
            h.absorption = f32::from_bits(a[1] as u32).max(0.0);
            h.food.level = a[2];
            h.food.saturation = f32::from_bits(a[3] as u32);
            h.food.exhaustion = f32::from_bits(a[4] as u32);
            h.food.timer = a[5];
            h.hurt_resistant_time = 0;
            h.last_damage = 0.0;
            miner_combat = mc_world::living::CombatTracker::default();
            miner_rand = JavaRandom::new(i64::from(a[6]));
            enchantment_rand = JavaRandom::new(i64::from(a[6]) + 1);
            rand = JavaRandom::new(i64::from(a[6]) + 2);
            continue;
        }
        if name == "env_reset" {
            miner_fire = a[0];
            miner_air = a[1];
            miner_fall = f32::from_bits(a[2] as u32);
            miner_rand = JavaRandom::new(i64::from(a[3]));
            continue;
        }
        if name == "env_ticks" {
            for _ in 0..a[0] {
                miner_ticks += 1;
                let bb = mc_core::math::AxisAlignedBB::new(
                    miner_pos.0 - 0.3,
                    miner_pos.1,
                    miner_pos.2 - 0.3,
                    miner_pos.0 + 0.3,
                    miner_pos.1 + 1.8,
                    miner_pos.2 + 0.3,
                );
                let col = {
                    let mut l = Lighting::new(&mut chunks, &blocks, true, &mut queue)
                        .with_rand(&mut rand)
                        .with_item_rand(&mut item_rand)
                        .with_torch_toggles(&mut toggles);
                    l.total_time = now;
                    l.items = Some(&items);
                    let col = l.player_block_collisions(&bb, miner_fire > 0);
                    let schedules = std::mem::take(&mut l.schedules);
                    drop(l);
                    apply(&mut ticks, &chunks, &blocks, schedules, now);
                    col
                };
                if col.extinguished {
                    miner_fire = 0;
                }
                let hurt = |src: mc_world::living::DamageSource, amt: f32,
                            fall: f32,
                            armor: &mut [Option<ItemStack>; 4],
                            h: &mut mc_world::living::PlayerHealth,
                            mr: &mut JavaRandom,
                            wr: &mut JavaRandom,
                            er: &mut JavaRandom,
                            c: &mut mc_world::living::CombatTracker| {
                    let mut ah = mc_world::living::ArmorHit {
                        armor,
                        items: &items,
                        rand: mr,
                        world_rand: wr,
                        enchantment_rand: er,
                        broke: Vec::new(),
                    };
                    let with_armor = (!src.is_absolute()).then_some(&mut ah);
                    if let Some(hit) = h.attack(src, amt, false, with_armor)
                        && hit.took_health
                    {
                        c.record(
                            mc_world::living::CombatEntry {
                                source: src,
                                amount: hit.damage_taken,
                                fall_distance: fall,
                                location: None,
                                attacker: None,
                            },
                            miner_ticks,
                            h.health > 0.0,
                        );
                    }
                };
                if col.cactus {
                    hurt(
                        mc_world::living::DamageSource::Cactus,
                        1.0,
                        miner_fall,
                        &mut miner_armor,
                        &mut miner_health,
                        &mut miner_rand,
                        &mut rand,
                        &mut enchantment_rand,
                        &mut miner_combat,
                    );
                }
                if col.fire_or_lava {
                    hurt(
                        mc_world::living::DamageSource::InFire,
                        1.0,
                        miner_fall,
                        &mut miner_armor,
                        &mut miner_health,
                        &mut miner_rand,
                        &mut rand,
                        &mut enchantment_rand,
                        &mut miner_combat,
                    );
                    if !miner_in_water {
                        miner_fire += 1;
                        if miner_fire == 0 {
                            let ticks =
                                mc_world::living::fire_time_for_entity(&miner_armor, 8 * 20);
                            if miner_fire < ticks {
                                miner_fire = ticks;
                            }
                        }
                    }
                } else if miner_fire <= 0 {
                    miner_fire = -20;
                }
                if miner_in_water && miner_fire > 0 {
                    let _ = miner_rand.next_float();
                    let _ = miner_rand.next_float();
                    miner_fire = -20;
                }
                // Entity.onEntityUpdate
                let water_bb = bb
                    .expand(0.0, -0.400_000_005_960_464_5, 0.0)
                    .contract(0.001, 0.001, 0.001);
                let in_water = Lighting::new(&mut chunks, &blocks, true, &mut queue)
                    .reaches_material(&water_bb, "water");
                if in_water {
                    miner_fall = 0.0;
                    miner_fire = 0;
                }
                miner_in_water = in_water;
                if miner_fire > 0 {
                    if miner_fire % 20 == 0 {
                        hurt(
                            mc_world::living::DamageSource::OnFire,
                            1.0,
                            miner_fall,
                            &mut miner_armor,
                            &mut miner_health,
                            &mut miner_rand,
                            &mut rand,
                            &mut enchantment_rand,
                            &mut miner_combat,
                        );
                    }
                    miner_fire -= 1;
                }
                let lava_bb = bb.expand(
                    -0.100_000_001_490_116_12,
                    -0.400_000_005_960_464_5,
                    -0.100_000_001_490_116_12,
                );
                if Lighting::new(&mut chunks, &blocks, true, &mut queue)
                    .is_material_in_bb(&lava_bb, "lava")
                {
                    hurt(
                        mc_world::living::DamageSource::Lava,
                        4.0,
                        miner_fall,
                        &mut miner_armor,
                        &mut miner_health,
                        &mut miner_rand,
                        &mut rand,
                        &mut enchantment_rand,
                        &mut miner_combat,
                    );
                    let ticks = mc_world::living::fire_time_for_entity(&miner_armor, 15 * 20);
                    if miner_fire < ticks {
                        miner_fire = ticks;
                    }
                    miner_fall *= 0.5;
                }
                if miner_pos.1 < -64.0 {
                    hurt(
                        mc_world::living::DamageSource::OutOfWorld,
                        4.0,
                        miner_fall,
                        &mut miner_armor,
                        &mut miner_health,
                        &mut miner_rand,
                        &mut rand,
                        &mut enchantment_rand,
                        &mut miner_combat,
                    );
                }
                // EntityLivingBase.onEntityUpdate
                if miner_health.health > 0.0 {
                    let mut in_wall = false;
                    let l = Lighting::new(&mut chunks, &blocks, true, &mut queue);
                    for i in 0..8 {
                        let dx = ((i % 2) as f32 - 0.5) * 0.6 * 0.8;
                        let dy = (((i >> 1) % 2) as f32 - 0.5) * 0.1;
                        let dz = (((i >> 2) % 2) as f32 - 0.5) * 0.6 * 0.8;
                        let bx = mc_core::math::floor_double(miner_pos.0 + f64::from(dx));
                        let by = mc_core::math::floor_double(
                            miner_pos.1 + f64::from(1.62_f32) + f64::from(dy),
                        );
                        let bz = mc_core::math::floor_double(miner_pos.2 + f64::from(dz));
                        let id = l.block_id(bx, by, bz);
                        if l.blocks.fast(id).is_normal_cube {
                            in_wall = true;
                            break;
                        }
                    }
                    if in_wall {
                        hurt(
                            mc_world::living::DamageSource::InWall,
                            1.0,
                            miner_fall,
                            &mut miner_armor,
                            &mut miner_health,
                            &mut miner_rand,
                            &mut rand,
                            &mut enchantment_rand,
                            &mut miner_combat,
                        );
                    }
                }
                let underwater = miner_health.health > 0.0 && {
                    let eye_y = miner_pos.1 + f64::from(1.62_f32);
                    let bx = mc_core::math::floor_double(miner_pos.0);
                    let by = mc_core::math::floor_double(eye_y);
                    let bz = mc_core::math::floor_double(miner_pos.2);
                    let l = Lighting::new(&mut chunks, &blocks, true, &mut queue);
                    let id = l.block_id(bx, by, bz);
                    if l.blocks.def(id).is_some_and(|d| d.material.name == "water") {
                        let meta = i32::from(l.block_metadata(bx, by, bz));
                        let h =
                            mc_world::entity::physics::liquid_height_percent(meta) - 0.111_111_11;
                        let surface = (by + 1) as f32 - h;
                        eye_y < f64::from(surface)
                    } else {
                        false
                    }
                };
                if underwater {
                    miner_air = mc_world::living::decrease_air_supply(
                        &miner_armor,
                        miner_air,
                        &mut miner_rand,
                    );
                    if miner_air == -20 {
                        miner_air = 0;
                        for _ in 0..24 {
                            let _ = miner_rand.next_float();
                        }
                        hurt(
                            mc_world::living::DamageSource::Drown,
                            2.0,
                            miner_fall,
                            &mut miner_armor,
                            &mut miner_health,
                            &mut miner_rand,
                            &mut rand,
                            &mut enchantment_rand,
                            &mut miner_combat,
                        );
                    }
                } else {
                    miner_air = 300;
                }
                if miner_health.health > 0.0 && miner_in_water {
                    miner_fire = 0;
                }
                if miner_health.hurt_resistant_time > 0 {
                    miner_health.hurt_resistant_time -= 1;
                }
            }
            pending_env = Some([
                miner_health.health.to_bits() as i32,
                miner_health.hurt_resistant_time,
                miner_fire,
                miner_air,
                i32::from(miner_fire > 0),
                i32::from(miner_in_water),
                miner_fall.to_bits() as i32,
                0,
                0,
                0,
                0,
                0,
            ]);
            continue;
        }
        if name == "env_state" {
            assert_eq!(pending_env.take(), Some(a), "step {step}: env_state");
            continue;
        }
        if name == "attacker" {
            attacker_pos = (
                f64::from(a[0]) / 16.0,
                f64::from(a[1]) / 16.0,
                f64::from(a[2]) / 16.0,
            );
            attacker_yaw = f32::from_bits(a[3] as u32);
            attacker_ground = a[4] == 1;
            attacker_fall = f32::from_bits(a[5] as u32);
            attacker_sprinting = a[6] == 1;
            continue;
        }
        if name == "attacker_hold" {
            attacker_held = (a[0] != 0).then(|| {
                let mut s = ItemStack::new(a[0] as u16, 1, a[1]);
                if a[2] != 0 {
                    add_enchantment(&mut s, a[2], a[3]);
                }
                if a[4] != 0 {
                    add_enchantment(&mut s, a[4], a[5]);
                }
                if a[6] != 0 {
                    let mut display = mc_core::nbt::NbtCompound::new();
                    display.set_string("Name", "Excalibur");
                    s.tag
                        .get_or_insert_with(mc_core::nbt::NbtCompound::new)
                        .set_compound("display", display);
                }
                s
            });
            continue;
        }
        if name == "pvp_hit" {
            let disable_damage = a[0] == 1;
            let mut exhaustion = 0.0_f32;
            let mut motion = [0.0_f64; 3];
            let mut base = mc_world::living::attack_damage(attacker_held.as_ref(), &items);
            let sharp = mc_world::living::sharpness_bonus(attacker_held.as_ref());
            let kb = mc_world::living::knockback_level(attacker_held.as_ref(), attacker_sprinting);
            if base > 0.0 || sharp > 0.0 {
                let crit = attacker_fall > 0.0 && !attacker_ground;
                if crit && base > 0.0 {
                    base *= 1.5;
                }
                let dmg = base + sharp;
                let fa = mc_world::living::fire_aspect_level(attacker_held.as_ref());
                let mut set_temp_fire = false;
                if fa > 0 && miner_fire <= 0 {
                    set_temp_fire = true;
                    let ticks = mc_world::living::fire_time_for_entity(&miner_armor, 20);
                    if miner_fire < ticks {
                        miner_fire = ticks;
                    }
                }
                let mut ah = mc_world::living::ArmorHit {
                    armor: &mut miner_armor,
                    items: &items,
                    rand: &mut miner_rand,
                    world_rand: &mut rand,
                    enchantment_rand: &mut enchantment_rand,
                    broke: Vec::new(),
                };
                if let Some(hit) = miner_health.attack(
                    mc_world::living::DamageSource::Player,
                    dmg,
                    disable_damage,
                    Some(&mut ah),
                ) {
                    if hit.took_health {
                        miner_combat.record(
                            mc_world::living::CombatEntry {
                                source: mc_world::living::DamageSource::Player,
                                amount: hit.damage_taken,
                                fall_distance: miner_fall,
                                location: None,
                                attacker: Some(mc_world::living::CombatAttacker {
                                    name: "Steve".to_owned(),
                                    held_item_name: attacker_held
                                        .as_ref()
                                        .and_then(|s| s.custom_display_name().map(str::to_owned)),
                                    is_player: true,
                                }),
                            },
                            miner_ticks,
                            miner_health.health > 0.0,
                        );
                    }
                    motion = mc_world::living::pvp_knockback(
                        motion,
                        hit.fresh,
                        attacker_pos,
                        miner_pos,
                        attacker_yaw,
                        kb,
                        &mut miner_rand,
                    );
                    if kb > 0 {
                        attacker_sprinting = false;
                    }
                    if let Some(s) = attacker_held.as_mut() {
                        let wear = mc_world::living::hit_entity_wear(s, &items);
                        if wear > 0 {
                            mc_world::dig::damage_item(
                                &mut rand,
                                s,
                                wear,
                                &items,
                                &mut attacker_rand,
                            );
                            if s.size == 0 {
                                attacker_held = None;
                            }
                        }
                    }
                    if fa > 0 {
                        let ticks =
                            mc_world::living::fire_time_for_entity(&miner_armor, fa * 4 * 20);
                        if miner_fire < ticks {
                            miner_fire = ticks;
                        }
                    }
                    exhaustion = (exhaustion + 0.3).min(40.0);
                } else if set_temp_fire {
                    miner_fire = 0;
                }
            }
            pending_pvp = Some([
                miner_health.health.to_bits() as i32,
                miner_health.hurt_resistant_time,
                miner_fire,
                exhaustion.to_bits() as i32,
                attacker_held.as_ref().map_or(-1, ItemStack::damage),
                i32::from(attacker_sprinting),
                0,
                0,
                0,
                0,
                0,
                0,
            ]);
            let [mx, my, mz] = motion.map(f64::to_bits);
            pending_pvp_motion = Some([
                mx as i32,
                (mx >> 32) as i32,
                my as i32,
                (my >> 32) as i32,
                mz as i32,
                (mz >> 32) as i32,
                0,
                0,
                0,
                0,
                0,
                0,
            ]);
            continue;
        }
        if name == "pvp_state" {
            assert_eq!(pending_pvp.take(), Some(a), "step {step}: pvp_state");
            continue;
        }
        if name == "pvp_motion" {
            assert_eq!(
                pending_pvp_motion.take(),
                Some(a),
                "step {step}: pvp_motion"
            );
            continue;
        }
        if name == "pvp_death" {
            let d = miner_combat.death_message();
            let mut sig = format!("{}|jeb_", d.key);
            if let Some(att) = d.attacker {
                sig.push('|');
                sig.push_str(&att);
            }
            if let Some(item) = d.item {
                sig.push_str("|[");
                sig.push_str(&item);
                sig.push(']');
            }
            let mut h: u64 = 0xcbf2_9ce4_8422_2325;
            for b in sig.bytes() {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
            let _ = &mut pending_pvp_death;
            assert_eq!(
                [h as i32, (h >> 32) as i32],
                [a[0], a[1]],
                "step {step}: pvp_death ({sig})"
            );
            continue;
        }
        if name == "resist" {
            for _ in 0..a[0] {
                if miner_health.hurt_resistant_time > 0 {
                    miner_health.hurt_resistant_time -= 1;
                }
            }
            continue;
        }
        if name == "hurt" || name == "food_ticks" {
            let result = if name == "hurt" {
                let source = [
                    mc_world::living::DamageSource::InFire,
                    mc_world::living::DamageSource::OnFire,
                    mc_world::living::DamageSource::Lava,
                    mc_world::living::DamageSource::InWall,
                    mc_world::living::DamageSource::Drown,
                    mc_world::living::DamageSource::Starve,
                    mc_world::living::DamageSource::Cactus,
                    mc_world::living::DamageSource::Fall,
                    mc_world::living::DamageSource::OutOfWorld,
                    mc_world::living::DamageSource::Generic,
                ][a[0] as usize];
                let mut hit = mc_world::living::ArmorHit {
                    armor: &mut miner_armor,
                    items: &items,
                    rand: &mut miner_rand,
                    world_rand: &mut rand,
                    enchantment_rand: &mut enchantment_rand,
                    broke: Vec::new(),
                };
                let armor = (!source.is_absolute()).then_some(&mut hit);
                let res = miner_health.attack(source, f32::from_bits(a[1] as u32), false, armor);
                if let Some(h) = res
                    && h.took_health
                {
                    miner_combat.record(
                        mc_world::living::CombatEntry {
                            source,
                            amount: h.damage_taken,
                            fall_distance: miner_fall,
                            location: None,
                            attacker: None,
                        },
                        miner_ticks,
                        miner_health.health > 0.0,
                    );
                }
                i32::from(res.is_some())
            } else {
                for _ in 0..a[0] {
                    if miner_health.food_tick(difficulty, true) {
                        miner_health.attack(
                            mc_world::living::DamageSource::Starve,
                            1.0,
                            false,
                            None,
                        );
                    }
                }
                0
            };
            let h = &miner_health;
            let dmg = |i: usize| miner_armor[i].as_ref().map_or(-1, ItemStack::damage);
            pending_health = Some([
                result,
                h.health.to_bits() as i32,
                h.absorption.to_bits() as i32,
                h.hurt_resistant_time,
                h.food.level,
                h.food.saturation.to_bits() as i32,
                h.food.exhaustion.to_bits() as i32,
                h.food.timer,
                dmg(0),
                dmg(1),
                dmg(2),
                dmg(3),
            ]);
            continue;
        }
        if name == "miner_in_chunk" {
            miner_in_world = a[2] == 1;
            continue;
        }
        if name == "miner_health" {
            let h = &miner_health;
            let dmg = |i: usize| miner_armor[i].as_ref().map_or(-1, ItemStack::damage);
            pending_health = Some([
                0,
                h.health.to_bits() as i32,
                h.absorption.to_bits() as i32,
                h.hurt_resistant_time,
                h.food.level,
                h.food.saturation.to_bits() as i32,
                h.food.exhaustion.to_bits() as i32,
                h.food.timer,
                dmg(0),
                dmg(1),
                dmg(2),
                dmg(3),
            ]);
            continue;
        }
        if name == "hurt_state" || name == "food_state" {
            assert_eq!(pending_health.take(), Some(a), "step {step}: {name}");
            continue;
        }
        if name == "miner" {
            miner_pos = (
                f64::from(a[0]) / 16.0,
                f64::from(a[1]) / 16.0,
                f64::from(a[2]) / 16.0,
            );
            miner_ground = a[3] == 1;
            continue;
        }
        if name == "hold" {
            miner_held = (a[0] != 0).then(|| {
                let mut s = ItemStack::new(a[0] as u16, 1, a[1]);
                for (id, lvl) in [(a[2], a[3]), (a[4], a[5])] {
                    if id != 0 {
                        add_enchantment(&mut s, id, lvl);
                    }
                }
                s
            });
            miner_armor[3] = (a[6] != 0).then(|| {
                let mut s = ItemStack::new(310, 1, 0);
                add_enchantment(&mut s, i32::from(mc_world::dig::AQUA_AFFINITY), a[6]);
                s
            });
            miner_rand = JavaRandom::new(i64::from(a[7]));
            continue;
        }
        if name == "xp" {
            let bits = |hi: i32, lo: i32| {
                f64::from_bits((u64::from(hi as u32) << 32) | u64::from(lo as u32))
            };
            expected_xp.push(((bits(a[0], a[1]), bits(a[2], a[3]), bits(a[4], a[5])), a[6]));
            continue;
        }
        if name == "drop_motion" {
            let bits = |hi: i32, lo: i32| {
                f64::from_bits((u64::from(hi as u32) << 32) | u64::from(lo as u32))
            };
            expected_drop_motions.push((
                bits(a[0], a[1]).to_bits(),
                bits(a[2], a[3]).to_bits(),
                bits(a[4], a[5]).to_bits(),
            ));
            continue;
        }
        if name == "drop" {
            let bits = |hi: i32, lo: i32| {
                f64::from_bits((u64::from(hi as u32) << 32) | u64::from(lo as u32))
            };
            expected_drops.push((
                (bits(a[0], a[1]), bits(a[2], a[3]), bits(a[4], a[5])),
                ItemStack::new(a[6] as u16, a[7], a[8]),
                a[9],
            ));
            continue;
        }
        let mut light = Lighting::new(&mut chunks, &blocks, true, &mut queue)
            .with_rand(&mut rand)
            .with_item_rand(&mut item_rand)
            .with_torch_toggles(&mut toggles);
        light.skylight_subtracted = skylight;
        light.world_time = world_time;
        light.items = Some(&items);
        light.difficulty = difficulty;
        light.total_time = now;
        match name {
            "fill" => {
                for x in a[0]..=a[3] {
                    for y in a[1]..=a[4] {
                        for z in a[2]..=a[5] {
                            light
                                .chunks
                                .0
                                .get_mut(&(x >> 4, z >> 4))
                                .unwrap()
                                .set_block_raw(
                                    &lookup,
                                    true,
                                    (x & 15) as usize,
                                    y,
                                    (z & 15) as usize,
                                    a[6] as u16,
                                    a[7] as u8,
                                );
                            // No tile entity is left behind
                            // (Chunk.removeTileEntity).
                            let key = mc_world::tile::local_key(x, y, z);
                            let c = light.chunks.0.get_mut(&(x >> 4, z >> 4)).unwrap();
                            c.pistons.remove(&key);
                            c.chests.remove(&key);
                            c.furnaces.remove(&key);
                            c.comparators.remove(&key);
                            c.daylight_detectors.remove(&key);
                            c.notes.remove(&key);
                            c.flower_pots.remove(&key);
                            c.jukeboxes.remove(&key);
                            c.ender_chests.remove(&key);
                            c.signs.remove(&key);
                            c.dispensers.remove(&key);
                            c.enchant_tables.remove(&key);
                        }
                    }
                }
            }
            "gen_sky" => light
                .chunks
                .0
                .get_mut(&(a[0], a[1]))
                .unwrap()
                .generate_skylight_map(&blocks, true),
            "update_all" => assert_eq!(
                light.update_all_light_types(a[0], a[1], a[2]),
                a[3] == 1,
                "step {step}: {name} {a:?}"
            ),
            "update_sky" | "update_block" => {
                let ty = if name == "update_sky" {
                    LightType::Sky
                } else {
                    LightType::Block
                };
                assert_eq!(
                    light.update_light_by_type(ty, a[0], a[1], a[2]),
                    a[3] == 1,
                    "step {step}: {name} {a:?}"
                );
            }
            "set_block" => assert_eq!(
                light.set_block(a[0], a[1], a[2], a[3] as u16, a[4]),
                a[5] == 1,
                "step {step}: {name} {a:?}"
            ),
            "use" => {
                let item = items.get(a[0]).unwrap();
                let mut stack = ItemStack::new(a[0] as u16, 64, a[1]);
                // The generator's player keeps the last yaw it was given.
                player_look = Placer {
                    yaw: f32::from_bits(a[9] as u32),
                    pitch: 0.0,
                    pos: player_look.pos,
                };
                let user = User {
                    placer: player_look,
                    bounding_box: AxisAlignedBB::new(1000.2, 100.0, 1000.2, 1000.8, 101.8, 1000.8),
                };
                let hit = (a[6] as f32 / 16.0, a[7] as f32 / 16.0, a[8] as f32 / 16.0);
                let out =
                    light.use_item(item, &mut stack, (a[2], a[3], a[4]), a[5], hit, user, &[]);
                let used = match out {
                    PlaceOutcome::Refused => false,
                    PlaceOutcome::Used(_) => true,
                    PlaceOutcome::Unsupported(u) => panic!("step {step}: {a:?} unsupported: {u:?}"),
                };
                assert_eq!(
                    (used, stack.size),
                    (a[10] == 1, a[11]),
                    "step {step}: {name} {a:?}"
                );
            }
            "biome" => {
                light
                    .chunks
                    .0
                    .get_mut(&(a[0], a[1]))
                    .unwrap()
                    .biomes_mut()
                    .fill(a[2] as u8);
            }
            "random_ticks" => {
                let player = [(
                    f64::from(a[0]) + 0.5,
                    f64::from(a[1]),
                    f64::from(a[2]) + 0.5,
                )];
                for _ in 0..a[3] {
                    random.tick(&mut light, &player, 1);
                }
            }
            "update_tick" => {
                let id = light.block_id(a[0], a[1], a[2]);
                // Block's own updateTick does nothing (pumpkins tick randomly).
                if !blocks.fast(id).tick_randomly
                    || !blocks
                        .def(id)
                        .is_some_and(|d| d.info.overrides("updateTick"))
                {
                    continue;
                }
                let b = blocks.behavior(id).cloned().expect("a ported block");
                assert!(b.ports("updateTick"), "step {step}: updateTick of {id}");
                for _ in 0..a[3] {
                    b.update_tick(&mut light, a[0], a[1], a[2]);
                }
            }
            "activate" => {
                let id = light.block_id(a[0], a[1], a[2]);
                let used = blocks.behavior(id).cloned().is_some_and(|b| {
                    b.on_block_activated_by(&mut light, a[0], a[1], a[2], player_look)
                });
                assert_eq!(used, a[3] == 1, "step {step}: {name} {a:?}");
            }
            "activate_holding" => {
                let id = light.block_id(a[0], a[1], a[2]);
                let mut stack = ItemStack::new(a[3] as u16, a[5], a[4]);
                if a[10] == 1 {
                    let mut display = mc_core::nbt::NbtCompound::new();
                    display.set_int("color", a[11]);
                    let mut tag = mc_core::nbt::NbtCompound::new();
                    tag.set_compound("display", display);
                    stack.tag = Some(tag);
                }
                let mut held = Some(stack);
                inventory.main[0].clone_from(&held);
                let mut acting = ActingPlayer {
                    look: player_look,
                    held: &mut held,
                    creative: a[6] == 1,
                    invulnerable: a[6] == 1,
                    food: &mut food,
                    inventory: &mut inventory,
                };
                let used = blocks.behavior(id).cloned().is_some_and(|b| {
                    b.on_block_activated_holding(&mut light, a[0], a[1], a[2], &mut acting)
                });
                inventory.main[0] = None;
                last_held.clone_from(&held);
                let after = held.map_or((-1, 0), |s| (i32::from(s.item), s.size));
                assert_eq!(
                    (used, after),
                    (a[7] == 1, (a[8], a[9])),
                    "step {step}: {name} {a:?}"
                );
            }
            "held_tag" => {
                let got = match &last_held {
                    None => vec![-1],
                    Some(s) => match &s.tag {
                        None => vec![0],
                        Some(t) => {
                            let display = match t.get("display") {
                                Some(mc_core::nbt::Tag::Compound(d)) => Some(d),
                                _ => None,
                            };
                            let color = display
                                .filter(|d| d.has_key_of_type("color", mc_core::nbt::tag_id::INT))
                                .map(|d| d.get_int("color"));
                            vec![
                                1,
                                i32::from(display.is_some()),
                                i32::from(color.is_some()),
                                color.unwrap_or(0),
                                display.map_or(0, |d| d.len() as i32),
                            ]
                        }
                    },
                };
                assert_eq!(got[..], a[..got.len()], "step {step}: {name} {a:?}");
            }
            "inv_fill" => {
                for slot in &mut inventory.main[1..] {
                    *slot = (a[0] != 0).then(|| ItemStack::new(a[0] as u16, a[1], 0));
                }
            }
            "inv_is" => {
                let got = inventory.main[a[0] as usize]
                    .as_ref()
                    .map_or((-1, 0, 0), |s| (i32::from(s.item), s.damage(), s.size));
                assert_eq!(got, (a[1], a[2], a[3]), "step {step}: {name} {a:?}");
            }
            "food_set" => {
                food.level = a[0];
                food.saturation = f32::from_bits(a[1] as u32);
            }
            "food_is" => {
                let got = (food.level, food.saturation.to_bits() as i32);
                assert_eq!(got, (a[0], a[1]), "step {step}: {name} {a:?}");
            }
            "pot" => {
                let tile = light.flower_pot_tile_at(a[0], a[1], a[2]);
                let got = tile.map_or((-2, 0), |t| (t.item.map_or(-1, i32::from), t.data));
                assert_eq!(got, (a[3], a[4]), "step {step}: {name} {a:?}");
            }
            "block_is" => {
                let got = (light.block_id(a[0], a[1], a[2]), light.block_metadata(a[0], a[1], a[2]));
                assert_eq!(got, (a[3] as u16, a[4] as u8), "step {step}: {name} {a:?}");
            }
            "sign" => {
                let got = light
                    .sign_tile_at(a[0], a[1], a[2])
                    .map_or(-2, |t| i32::from(t.editable));
                assert_eq!(got, a[3], "step {step}: {name} {a:?}");
            }
            "click_block" => {
                let id = light.block_id(a[0], a[1], a[2]);
                if let Some(b) = blocks.behavior(id).cloned() {
                    let mut held = None;
                    let mut acting = ActingPlayer {
                        look: player_look,
                        held: &mut held,
                        creative: false,
                        invulnerable: false,
                        food: &mut food,
                        inventory: &mut inventory,
                    };
                    b.on_block_clicked_by(&mut light, a[0], a[1], a[2], &mut acting);
                }
            }
            "walk_block" => {
                light.entity_walk(a[0], a[1], a[2]);
            }
            "drop_block" => light.drop_block_as_item(a[0], a[1], a[2], a[3]),
            "stand" => {
                // The generator's player stands there (yOffset 0).
                player_look.pos = (
                    f64::from(a[0]) / 16.0,
                    f64::from(a[1]) / 16.0,
                    f64::from(a[2]) / 16.0,
                );
            }
            "spawn_item" => {
                // A resting item entity: rand seeded 7000 + n, yaw 0.
                let seed = 7000 + i64::from(a[6]);
                let base = Entity::new(next_id, JavaRandom::new(seed), (seed, -seed), 0);
                next_id += 1;
                let mut e = mc_world::entity::item::EntityItem::empty(base);
                e.base.set_position(
                    f64::from(a[0]) / 16.0,
                    f64::from(a[1]) / 16.0,
                    f64::from(a[2]) / 16.0,
                );
                e.base.yaw = 0.0;
                e.base.motion = [0.0; 3];
                e.age = a[5];
                e.pickup_delay = 0;
                e.set_stack(Some(ItemStack::new(a[3] as u16, a[4], 0)), &items);
                assert!(
                    entities.spawn(&light, WorldEntity::Item(e)),
                    "step {step}: {name}"
                );
            }
            "bucket" => {
                // ItemBucket.onItemRightClick, and the stack it gives back.
                let item = items.get(a[0]).expect("a bucket");
                let feet = (
                    f64::from(a[2]) / 16.0,
                    f64::from(a[3]) / 16.0,
                    f64::from(a[4]) / 16.0,
                );
                let look = (f32::from_bits(a[5] as u32), f32::from_bits(a[6] as u32));
                player_look = Placer {
                    yaw: look.0,
                    pitch: look.1,
                    pos: feet,
                };
                if item.class == "ItemLilyPad" {
                    // ItemLilyPad.onItemRightClick (liquids included).
                    let hit = light.player_look_hit(feet, look, true).expect("ported");
                    let placed = match hit {
                        Some(hit) if !hit.miss => light.use_lily_pad(hit).expect("ported"),
                        _ => false,
                    };
                    let back = (a[0], if placed { a[1] - 1 } else { a[1] });
                    assert_eq!(back, (a[7], a[8]), "step {step}: {name} {a:?} hit {hit:?}");
                    continue;
                }
                let liquids = item.name == "minecraft:bucket";
                let hit = light.player_look_hit(feet, look, liquids).expect("ported");
                let used = match hit {
                    Some(hit) if !hit.miss => light.use_bucket(item, hit).expect("ported"),
                    _ => mc_world::edit::BucketUse::Nothing,
                };
                let back = match used {
                    mc_world::edit::BucketUse::Nothing => (a[0], a[1]),
                    mc_world::edit::BucketUse::Emptied => (325, 1),
                    mc_world::edit::BucketUse::Filled(name) if a[1] == 1 => {
                        (i32::from(items.id_of(name).expect("a bucket")), 1)
                    }
                    mc_world::edit::BucketUse::Filled(_) => (a[0], a[1] - 1),
                };
                assert_eq!(back, (a[7], a[8]), "step {step}: {name} {a:?} hit {hit:?}");
            }
            "portal" => {
                let fire = blocks.id_from_name("fire").expect("fire");
                let lit = matches!(
                    light.check_set_block(a[0], a[1], a[2], fire),
                    Err(mc_world::edit::Unsupported {
                        what: "nether portal",
                        ..
                    })
                );
                assert_eq!(lit, a[3] == 1, "step {step}: {name} {a:?}");
            }
            "dig_speed" => {
                let block = mc_world::block::behavior::BlockWorld::block(&light, a[0], a[1], a[2]);
                let miner = mc_world::dig::Miner {
                    held: miner_held.as_ref(),
                    aqua_affinity: mc_world::dig::aqua_affinity(&miner_armor),
                    in_water: mc_world::dig::eyes_in_water(&light, miner_pos),
                    on_ground: miner_ground,
                };
                let speed = mc_world::dig::relative_hardness(&items, &blocks, &miner, block);
                let can = mc_world::dig::can_harvest_block(&items, &blocks, miner.held, block);
                assert_eq!(
                    (speed.to_bits() as i32, i32::from(can)),
                    (a[3], a[4]),
                    "step {step}: {name} {a:?} holding {miner_held:?} ({speed})"
                );
            }
            "player_harvest" => {
                let h = light
                    .harvest_by_player(a[0], a[1], a[2], &mut miner_held, &items, &mut miner_rand)
                    .expect("ported");
                let damage = miner_held.as_ref().map_or(-1, ItemStack::damage);
                assert_eq!(
                    (i32::from(h.removed), damage, h.exhaustion.to_bits() as i32),
                    (a[3], a[4], a[5]),
                    "step {step}: {name} {a:?}"
                );
            }
            "harvest" => assert_eq!(
                light.harvest_block(a[0], a[1], a[2], a[4] == 1),
                Ok(a[3] == 1),
                "step {step}: {name} {a:?}"
            ),
            "ticks" => {
                drop(light);
                for _ in 0..a[0] {
                    now += 1;
                    let due = ticks.take_due(&blocks, now);
                    for (i, entry) in due.iter().copied().enumerate() {
                        let rest = TickList::this_tick_keys(&blocks, &due[i + 1..]);
                        let mut view = Lighting::new(&mut chunks, &blocks, true, &mut queue)
                            .with_rand(&mut rand)
                            .with_item_rand(&mut item_rand)
                            .with_torch_toggles(&mut toggles);
                        view.skylight_subtracted = skylight;
                        view.world_time = world_time;
                        view.items = Some(&items);
                        view.difficulty = difficulty;
                        view.total_time = now;
                        view.pending_this_tick = rest;
                        view.entity_boxes = entities.boxes();
                        match view.run_tick(&entry) {
                            TickRun::Ran | TickRun::Skipped => {}
                            TickRun::ChunkMissing => ticks.consume_probe_id(),
                            TickRun::Deferred(u) => {
                                panic!("step {step}: tick {entry:?} deferred: {u:?}")
                            }
                        }
                        let schedules = std::mem::take(&mut view.schedules);
                        drops.append(&mut view.drops);
                        xp.append(&mut view.xp_orbs);
                        effects.append(&mut view.effects);
                        sounds.append(&mut view.sounds);
                        for e in view.block_events.drain(..) {
                            block_events.add(e);
                        }
                        tiles.append(&mut view.tiles_added);
                        for f in std::mem::take(&mut view.falling) {
                            let base = Entity::new(next_id, JavaRandom::new(0), (0, 0), 0);
                            next_id += 1;
                            let mut e = EntityFallingBlock::new(
                                base, f.pos.0, f.pos.1, f.pos.2, f.block, f.metadata,
                            );
                            e.hurt_entities = f.hurt_entities;
                            assert!(entities.spawn(&view, WorldEntity::FallingBlock(e)));
                            falling.push(f);
                        }
                        drop(view);
                        apply(&mut ticks, &chunks, &blocks, schedules, now);
                    }
                    // func_147488_Z: the block events.
                    let mut pending = Vec::new();
                    let sent = block_events.run(|e| {
                        let mut view = Lighting::new(&mut chunks, &blocks, true, &mut queue)
                            .with_rand(&mut rand)
                            .with_item_rand(&mut item_rand)
                            .with_torch_toggles(&mut toggles);
                        view.skylight_subtracted = skylight;
                        view.world_time = world_time;
                        view.items = Some(&items);
                        view.difficulty = difficulty;
                        view.total_time = now;
                        view.entity_boxes = entities.boxes();
                        let outcome = view.run_block_event(e);
                        assert!(
                            outcome.is_some(),
                            "step {step}: block event {e:?} not ported"
                        );
                        let queued = std::mem::take(&mut view.block_events);
                        pending.push(std::mem::take(&mut view.schedules));
                        drops.append(&mut view.drops);
                        xp.append(&mut view.xp_orbs);
                        effects.append(&mut view.effects);
                        sounds.append(&mut view.sounds);
                        tiles.append(&mut view.tiles_added);
                        drop(view);
                        for s in pending.drain(..) {
                            apply(&mut ticks, &chunks, &blocks, s, now);
                        }
                        (outcome, queued)
                    });
                    actions.extend(
                        sent.iter().map(|e| {
                            (e.pos.0, e.pos.1, e.pos.2, i32::from(e.block), e.id, e.param)
                        }),
                    );
                    // updateEntities: the entities, then the tile entities.
                    let mut view = Lighting::new(&mut chunks, &blocks, true, &mut queue)
                        .with_rand(&mut rand)
                        .with_item_rand(&mut item_rand)
                        .with_torch_toggles(&mut toggles);
                    view.total_time = now;
                    view.skylight_subtracted = skylight;
                    view.world_time = world_time;
                    view.items = Some(&items);
                    if miner_in_world {
                        view.entity_boxes.push(mc_world::entity::EntityBox {
                            id: -100,
                            bb: mc_core::math::AxisAlignedBB::new(
                                miner_pos.0 - 0.3,
                                miner_pos.1,
                                miner_pos.2 - 0.3,
                                miner_pos.0 + 0.3,
                                miner_pos.1 + 1.8,
                                miner_pos.2 + 0.3,
                            ),
                            living: true,
                        });
                    }
                    entities.update(&mut view, &items);
                    let falling_hits = std::mem::take(&mut view.falling_hits);
                    view.entity_boxes = entities.boxes();
                    let furnace_recipes = mc_world::crafting::FurnaceRecipes::vanilla();
                    view.tick_tiles(&mut entities, &items, &furnace_recipes, &mut tiles, &[]);
                    for e in view.block_events.drain(..) {
                        block_events.add(e);
                    }
                    let schedules = std::mem::take(&mut view.schedules);
                    sounds.append(&mut view.sounds);
                    drops.append(&mut view.drops);
                    xp.append(&mut view.xp_orbs);
                    effects.append(&mut view.effects);
                    drop(view);
                    for hit in falling_hits {
                        if hit.entity_id == -100 {
                            let mut armor_hit = mc_world::living::ArmorHit {
                                armor: &mut miner_armor,
                                items: &items,
                                rand: &mut miner_rand,
                                world_rand: &mut rand,
                                enchantment_rand: &mut enchantment_rand,
                                broke: Vec::new(),
                            };
                            let res = miner_health.attack(
                                hit.source,
                                hit.amount,
                                false,
                                Some(&mut armor_hit),
                            );
                            if let Some(h) = res
                                && h.took_health
                            {
                                miner_combat.record(
                                    mc_world::living::CombatEntry {
                                        source: hit.source,
                                        amount: h.damage_taken,
                                        fall_distance: 0.0,
                                        location: None,
                                        attacker: None,
                                    },
                                    miner_ticks,
                                    miner_health.health > 0.0,
                                );
                            }
                        }
                    }
                    apply(&mut ticks, &chunks, &blocks, schedules, now);
                }
                continue;
            }
            "populate" => light.populate_light(a[0], a[1]),
            "relight" => light.relight_block(a[0], a[1], a[2] as usize, a[3], a[4] as usize),
            "occlude" => light
                .chunks
                .0
                .get_mut(&(a[0], a[1]))
                .unwrap()
                .propagate_skylight_occlusion(a[2] as usize, a[3] as usize),
            "tick" => light.tick_chunk(a[0], a[1]),
            "enqueue" => {
                for _ in 0..a[2] {
                    light.enqueue_relight_checks(a[0], a[1]);
                }
            }
            "reset_relight" => light
                .chunks
                .0
                .get_mut(&(a[0], a[1]))
                .unwrap()
                .reset_relight_checks(),
            "set_populated" => {
                light
                    .chunks
                    .0
                    .get_mut(&(a[0], a[1]))
                    .unwrap()
                    .terrain_populated = true;
            }
            "seed_dispenser_block" => {
                let b = blocks.behavior(a[0] as u16).cloned().expect("a dispenser");
                b.own_random()
                    .expect("the block's own random")
                    .set_seed(i64::from(a[1]));
            }
            "seed_dispenser" => {
                let tile = light
                    .dispenser_tile_mut(a[0], a[1], a[2])
                    .expect("dispenser tile");
                tile.rand.set_seed(i64::from(a[3]));
            }
            "dispenser_put" => {
                let tile = light
                    .dispenser_tile_mut(a[0], a[1], a[2])
                    .expect("dispenser tile");
                tile.set_slot(a[3] as usize, Some(ItemStack::new(a[4] as u16, a[5], a[6])));
                let block = light.block_id(a[0], a[1], a[2]);
                mc_world::block::behavior::tile_mark_dirty(&mut light, a[0], a[1], a[2], block);
            }
            "inv_hash" => {
                let got = inventory_hash(&light, a[0], a[1], a[2]);
                assert_eq!(
                    got,
                    (u64::from(a[4] as u32) << 32) | u64::from(a[3] as u32),
                    "step {step}: {name} {a:?}"
                );
            }
            "use_named" => {
                let item = items.get(a[0]).unwrap();
                let mut stack = ItemStack::new(a[0] as u16, 64, a[1]);
                let mut display = mc_core::nbt::NbtCompound::new();
                display.set_string("Name", "Trap Box");
                stack
                    .tag
                    .get_or_insert_with(mc_core::nbt::NbtCompound::new)
                    .set_compound("display", display);
                player_look = Placer {
                    yaw: f32::from_bits(a[9] as u32),
                    pitch: 0.0,
                    pos: player_look.pos,
                };
                let user = User {
                    placer: player_look,
                    bounding_box: AxisAlignedBB::new(1000.2, 100.0, 1000.2, 1000.8, 101.8, 1000.8),
                };
                let hit = (a[6] as f32 / 16.0, a[7] as f32 / 16.0, a[8] as f32 / 16.0);
                let out =
                    light.use_item(item, &mut stack, (a[2], a[3], a[4]), a[5], hit, user, &[]);
                let used = match out {
                    PlaceOutcome::Refused => false,
                    PlaceOutcome::Used(_) => true,
                    PlaceOutcome::Unsupported(u) => panic!("step {step}: {a:?} unsupported: {u:?}"),
                };
                assert_eq!(
                    (used, stack.size),
                    (a[10] == 1, a[11]),
                    "step {step}: {name} {a:?}"
                );
            }
            "chest_put" => {
                let tile = light.chest_tile_mut(a[0], a[1], a[2]).expect("chest tile");
                tile.contents[a[3] as usize] = Some(ItemStack::new(a[4] as u16, a[5], a[6]));
                let block = light.block_id(a[0], a[1], a[2]);
                mc_world::block::behavior::notify_comparators(&mut light, a[0], a[1], a[2], block);
            }
            "comparator_out" => assert_eq!(
                light
                    .comparator_tile_at(a[0], a[1], a[2])
                    .map(|t| t.output_signal),
                Some(a[3]),
                "step {step}: {name} {a:?}"
            ),
            "chest_open" => {
                light.open_chest_tile(a[0], a[1], a[2]);
            }
            "chest_close" => {
                light.close_chest_tile(a[0], a[1], a[2]);
            }
            "ender_activate" => {
                let id = light.block_id(a[0], a[1], a[2]);
                let used = blocks.behavior(id).cloned().is_some_and(|b| {
                    b.on_block_activated_by(&mut light, a[0], a[1], a[2], player_look)
                });
                let request = light.open_ender_chest.take();
                // displayGUIChest gets the player's own 27-slot
                // "container.enderchest" (not custom).
                let own = request.is_some()
                    && mc_world::inventory::EnderInventory::NAME == "container.enderchest"
                    && mc_world::inventory::ENDER_CHEST_SLOTS == 27;
                assert_eq!(
                    (used, request.is_some(), own),
                    (a[3] == 1, a[4] == 1, a[5] == 1),
                    "step {step}: {name} {a:?}"
                );
                if let Some((pos, serial)) = request {
                    // setChestTileEntity, then new ContainerChest: openChest.
                    ender_assoc = Some((pos, serial));
                    light.open_ender_chest_tile(pos, serial);
                }
            }
            "ender_gui_close" => {
                // onContainerClosed: closeChest.
                if let Some((pos, serial)) = ender_assoc.take() {
                    light.close_ender_chest_tile(pos, serial);
                }
            }
            "ender_open" | "ender_close" => {
                let serial = light
                    .ender_chest_tile_at(a[0], a[1], a[2])
                    .expect("ender chest tile")
                    .serial;
                if name == "ender_open" {
                    light.open_ender_chest_tile((a[0], a[1], a[2]), serial);
                } else {
                    light.close_ender_chest_tile((a[0], a[1], a[2]), serial);
                }
            }
            "ender_associate" => {
                ender_assoc = (a[3] == 1).then(|| {
                    let t = light.ender_chest_tile_at(a[0], a[1], a[2]).expect("ender chest tile");
                    ((a[0], a[1], a[2]), t.serial)
                });
            }
            "ender_usable" => {
                let feet = (
                    f64::from(a[0]) / 16.0,
                    f64::from(a[1]) / 16.0,
                    f64::from(a[2]) / 16.0,
                );
                let got = ender_assoc.is_none_or(|(pos, serial)| {
                    let still = light
                        .ender_chest_tile_at(pos.0, pos.1, pos.2)
                        .is_some_and(|t| t.serial == serial);
                    mc_world::tile::EnderChestTile::usable_by(still, pos, feet)
                });
                assert_eq!(got, a[3] == 1, "step {step}: {name} {a:?}");
            }
            "furnace_put" => {
                let tile = light
                    .furnace_tile_mut(a[0], a[1], a[2])
                    .expect("furnace tile");
                tile.contents[a[3] as usize] = Some(ItemStack::new(a[4] as u16, a[5], a[6]));
            }
            "snapshot" => {
                let expected = &vectors::SNAPSHOTS[a[0] as usize];
                let mut i = 0;
                for cx in -2..=2 {
                    for cz in -2..=2 {
                        let got = chunk_hash(&light.chunks.0[&(cx, cz)]);
                        assert_eq!(
                            got, expected[i],
                            "snapshot {} (step {step}): chunk ({cx}, {cz}) differs from vanilla",
                            a[0]
                        );
                        i += 1;
                    }
                }
                snapshots += 1;
            }
            other => panic!("unknown op {other}"),
        }
        let schedules = std::mem::take(&mut light.schedules);
        drops.append(&mut light.drops);
        xp.append(&mut light.xp_orbs);
        effects.append(&mut light.effects);
        sounds.append(&mut light.sounds);
        for e in light.block_events.drain(..) {
            block_events.add(e);
        }
        tiles.append(&mut light.tiles_added);
        drop(light);
        apply(&mut ticks, &chunks, &blocks, schedules, now);
    }
    assert_eq!(snapshots, vectors::SNAPSHOTS.len());
    let got_motions: Vec<_> = drops
        .iter()
        .filter_map(|d| {
            d.motion
                .map(|(x, y, z)| (x.to_bits(), y.to_bits(), z.to_bits()))
        })
        .collect();
    assert_eq!(got_motions, expected_drop_motions, "chest drop motions");
    let got: Vec<_> = drops
        .into_iter()
        .map(|d| {
            (d.pos, d.stack, d.pickup_delay)
        })
        .collect();
    assert_eq!(got, expected_drops, "block drops");
    let got: Vec<_> = xp.into_iter().map(|d| (d.pos, d.value)).collect();
    assert_eq!(got, expected_xp, "experience orbs");
    assert_eq!(effects, expected_effects, "aux effects");
    assert_eq!(falling, expected_falling, "falling blocks");
    let got: Vec<_> = sounds
        .iter()
        .map(|s| {
            (
                s.name.to_owned(),
                [s.pos.0, s.pos.1, s.pos.2].map(f64::to_bits),
                s.volume.to_bits(),
                s.pitch.to_bits(),
            )
        })
        .collect();
    assert_eq!(got, expected_sounds, "sounds");
    assert_eq!(actions, expected_actions, "block events sent (S24)");
}

/// Mirrors `invHash` in the generator: the size, every slot (id, count,
/// damage; -1 for none) and the custom name (-2 for none) of the dispenser,
/// chest or furnace tile entity at a position.
fn inventory_hash(light: &Lighting<'_, Chunks>, x: i32, y: i32, z: i32) -> u64 {
    fn int(h: u64, v: i32) -> u64 {
        let mut f = Fnv(h);
        f.int(v);
        f.0
    }
    let (slots, name): (Vec<Option<ItemStack>>, Option<String>) =
        if let Some(t) = light.dispenser_tile_at(x, y, z) {
            (t.contents.to_vec(), t.custom_name.clone())
        } else if let Some(t) = light.chest_tile_at(x, y, z) {
            let name = t.is_custom_name().then(|| t.inventory_name().to_owned());
            (t.contents.to_vec(), name)
        } else if let Some(t) = light.furnace_tile_at(x, y, z) {
            let name = t.is_custom_name().then(|| t.inventory_name().to_owned());
            (t.contents.to_vec(), name)
        } else {
            panic!("no inventory at ({x}, {y}, {z})");
        };
    let mut h = int(0xcbf2_9ce4_8422_2325, slots.len() as i32);
    for (i, s) in slots.iter().enumerate() {
        h = int(h, i as i32);
        match s {
            None => h = int(h, -1),
            Some(s) => {
                h = int(h, i32::from(s.item));
                h = int(h, s.size);
                h = int(h, s.damage());
            }
        }
    }
    match name {
        Some(n) => {
            for c in n.encode_utf16() {
                h = int(h, i32::from(c));
            }
        }
        None => h = int(h, -2),
    }
    h
}

/// Adds the recorded `scheduleBlockUpdate` calls to the tick list (the
/// chunk at the position must be loaded, as `checkChunksExist` requires).
fn apply(
    ticks: &mut TickList,
    chunks: &Chunks,
    blocks: &BlockRegistry,
    schedules: Vec<Scheduled>,
    now: i64,
) {
    for s in schedules {
        let (x, y, z) = s.pos;
        let loaded = (0..256).contains(&y) && chunks.0.contains_key(&(x >> 4, z >> 4));
        if s.probe {
            ticks.consume_probe_id();
            continue;
        }
        ticks.schedule(blocks, s.pos, s.block, s.delay, s.priority, now, loaded);
    }
}

#[rustfmt::skip]
mod biome_vectors;

#[test]
fn biome_temperatures_match_vanilla() {
    let biomes = mc_world::biome::Biomes::vanilla();
    for &(id, x, y, z, want) in biome_vectors::TEMPERATURES {
        let b = biomes.get(id).expect("registered biome");
        assert_eq!(
            biomes.temperature(b, x, y, z).to_bits(),
            want,
            "biome {id} at ({x}, {y}, {z})"
        );
    }
}

#[test]
fn chest_nbt_round_trip_matches_vanilla() {
    let items = ItemRegistry::vanilla();
    let hex = vectors::CHEST_NBT_HEX;
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let vanilla_tag = mc_core::nbt::read(bytes.as_slice()).unwrap();
    let ((x, y, z), tile) =
        mc_world::tile::ChestTile::from_nbt(&vanilla_tag, &items).expect("chest nbt");
    assert_eq!((x, y, z), (12, 64, -5));
    assert_eq!(tile.custom_name.as_deref(), Some("Vault"));
    assert_eq!(tile.contents[0], Some(ItemStack::new(4, 64, 0)));
    assert_eq!(tile.contents[13], Some(ItemStack::new(264, 3, 0)));
    assert_eq!(tile.contents[26], Some(ItemStack::new(267, 1, 15)));
    let round_tripped = tile.to_nbt(x, y, z);
    assert_eq!(round_tripped, vanilla_tag);
}

#[test]
fn ender_chest_nbt_round_trip_matches_vanilla() {
    let hex = vectors::ENDER_CHEST_NBT_HEX;
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let vanilla_tag = mc_core::nbt::read(bytes.as_slice()).unwrap();
    let ((x, y, z), tile) =
        mc_world::tile::EnderChestTile::from_nbt(&vanilla_tag).expect("ender chest nbt");
    assert_eq!((x, y, z), (-7, 70, 9));
    assert_eq!(tile.to_nbt(x, y, z), vanilla_tag);
}

#[test]
fn furnace_nbt_round_trip_matches_vanilla() {
    let blocks = BlockRegistry::vanilla();
    let items = ItemRegistry::vanilla();
    let recipes = mc_world::crafting::FurnaceRecipes::vanilla();
    let hex = vectors::FURNACE_NBT_HEX;
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let vanilla_tag = mc_core::nbt::read(bytes.as_slice()).unwrap();
    let ((x, y, z), tile) =
        mc_world::tile::FurnaceTile::from_nbt(&vanilla_tag, &items, &blocks, &recipes)
            .expect("furnace nbt");
    assert_eq!((x, y, z), (5, 65, -3));
    assert_eq!(tile.custom_name.as_deref(), Some("Forge"));
    assert_eq!(tile.burn_time, 1200);
    assert_eq!(tile.cook_time, 75);
    assert_eq!(tile.current_item_burn_time, 1600);
    assert_eq!(tile.contents[0], Some(ItemStack::new(15, 12, 0)));
    assert_eq!(tile.contents[1], Some(ItemStack::new(263, 4, 0)));
    assert_eq!(tile.contents[2], Some(ItemStack::new(265, 3, 0)));
    let round_tripped = tile.to_nbt(x, y, z);
    assert_eq!(round_tripped, vanilla_tag);
}

#[test]
fn comparator_nbt_round_trip_matches_vanilla() {
    let hex = vectors::COMPARATOR_NBT_HEX;
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let vanilla_tag = mc_core::nbt::read(bytes.as_slice()).unwrap();
    let ((x, y, z), tile) =
        mc_world::tile::ComparatorTile::from_nbt(&vanilla_tag).expect("comparator nbt");
    assert_eq!((x, y, z), (3, 64, -2));
    assert_eq!(tile.output_signal, 9);
    assert_eq!(tile.to_nbt(x, y, z), vanilla_tag);
}

#[test]
fn daylight_detector_nbt_round_trip_matches_vanilla() {
    let hex = vectors::DAYLIGHT_NBT_HEX;
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let vanilla_tag = mc_core::nbt::read(bytes.as_slice()).unwrap();
    let ((x, y, z), tile) =
        mc_world::tile::DaylightDetectorTile::from_nbt(&vanilla_tag).expect("dl nbt");
    assert_eq!((x, y, z), (7, 70, 11));
    assert_eq!(tile.to_nbt(x, y, z), vanilla_tag);
}

#[test]
fn flower_pot_nbt_round_trip_matches_vanilla() {
    let items = mc_world::item::ItemRegistry::vanilla();
    for (hex, want) in vectors::FLOWER_POT_NBT_HEX
        .iter()
        .zip([(Some(38), 5), (None, 0)])
    {
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let vanilla_tag = mc_core::nbt::read(bytes.as_slice()).unwrap();
        let ((x, y, z), tile) =
            mc_world::tile::FlowerPotTile::from_nbt(&vanilla_tag, &items).expect("pot nbt");
        assert_eq!((x, y, z), (-9, 66, 30));
        assert_eq!((tile.item, tile.data), want);
        assert_eq!(tile.to_nbt(x, y, z), vanilla_tag);
    }
}

fn nbt_from_hex(hex: &str) -> mc_core::nbt::NbtCompound {
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    mc_core::nbt::read(bytes.as_slice()).unwrap()
}

#[test]
fn sign_nbt_round_trip_matches_vanilla() {
    use mc_world::tile::SignTile;
    // A sign's own NBT (unicode and section signs) reads back and is
    // written the same.
    let written = nbt_from_hex(vectors::SIGN_NBT_HEX[0]);
    let ((x, y, z), tile) = SignTile::from_nbt(&written).expect("sign nbt");
    assert_eq!((x, y, z), (-9, 66, 30));
    assert_eq!(tile.text[1], "\u{a7}cRed \u{a7}lbold");
    assert_eq!(tile.to_nbt(x, y, z), written);
    // readFromNBT cuts long lines to 15 characters, reads a missing line
    // as empty and an int line as its text, and leaves the sign not
    // editable; writeToNBT then gives vanilla's tag.
    let input = nbt_from_hex(vectors::SIGN_NBT_HEX[1]);
    let ((x, y, z), tile) = SignTile::from_nbt(&input).expect("sign nbt");
    assert_eq!(tile.editable, vectors::SIGN_READ_EDITABLE);
    assert_eq!(tile.to_nbt(x, y, z), nbt_from_hex(vectors::SIGN_NBT_HEX[2]));
    // Not a sign.
    let mut other = input.clone();
    other.set_string("id", "Chest");
    assert!(SignTile::from_nbt(&other).is_none());
}

#[test]
fn sign_lines_are_checked_like_vanilla() {
    for (line, want) in vectors::SIGN_LINES {
        assert_eq!(mc_world::tile::filter_sign_line(line), *want, "{line:?}");
    }
    // ChatAllowedCharacters.isAllowedCharacter over every char, one at a
    // time (a lone surrogate cannot be in a Rust string: it is checked
    // through the line of its pair above).
    for c in 0..=u16::MAX {
        let Some(ch) = char::from_u32(u32::from(c)) else {
            continue;
        };
        let refused = mc_world::tile::filter_sign_line(&ch.to_string()) == "!?";
        assert_eq!(refused, vectors::CHAT_REFUSED_CHARS.contains(&c), "{c}");
    }
}

#[test]
fn jukebox_nbt_round_trip_matches_vanilla() {
    let items = ItemRegistry::vanilla();
    let tag = |hex: &str| {
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        mc_core::nbt::read(bytes.as_slice()).unwrap()
    };
    let [full, legacy, rewritten] = vectors::JUKEBOX_NBT_HEX.map(tag);
    let ((x, y, z), tile) =
        mc_world::tile::JukeboxTile::from_nbt(&full, &items).expect("jukebox nbt");
    assert_eq!((x, y, z), (12, 70, -3));
    assert_eq!(
        tile.record.as_ref().map(|r| (r.item, r.size)),
        Some((2262, 1))
    );
    assert_eq!(tile.to_nbt(x, y, z), full);
    // A tag with only `Record` reads as that record, written in full.
    let (_, old) = mc_world::tile::JukeboxTile::from_nbt(&legacy, &items).expect("legacy nbt");
    assert_eq!(old.to_nbt(x, y, z), rewritten);
}

#[test]
fn note_nbt_round_trip_matches_vanilla() {
    let hex = vectors::NOTE_NBT_HEX;
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let vanilla_tag = mc_core::nbt::read(bytes.as_slice()).unwrap();
    let ((x, y, z), tile) = mc_world::tile::NoteTile::from_nbt(&vanilla_tag).expect("note nbt");
    assert_eq!((x, y, z), (-4, 65, 8));
    assert_eq!(tile.note, 17);
    assert_eq!(tile.to_nbt(x, y, z), vanilla_tag);
}

#[test]
fn dispenser_nbt_round_trip_matches_vanilla() {
    use mc_world::tile::DispenserTile;
    let items = ItemRegistry::vanilla();
    let [named, dropper, empty_name, rewritten] = vectors::DISPENSER_NBT_HEX.map(nbt_from_hex);
    let ((x, y, z), tile) = DispenserTile::from_nbt(&named, &items).expect("dispenser nbt");
    assert_eq!((x, y, z), (4, 80, -7));
    assert!(!tile.dropper);
    assert_eq!(tile.inventory_name(), "Trap Box");
    assert_eq!(tile.contents[0], Some(ItemStack::new(4, 64, 0)));
    assert_eq!(tile.contents[4], Some(ItemStack::new(262, 16, 0)));
    assert_eq!(tile.contents[8], Some(ItemStack::new(373, 1, 16385)));
    assert_eq!(tile.to_nbt(x, y, z), named);
    let ((x, y, z), tile) = DispenserTile::from_nbt(&dropper, &items).expect("dropper nbt");
    assert!(tile.dropper);
    assert!(!tile.is_custom_name());
    assert_eq!(tile.inventory_name(), "container.dropper");
    assert_eq!(tile.to_nbt(x, y, z), dropper);
    // An empty CustomName is still a custom name, and is written back.
    let ((x, y, z), tile) = DispenserTile::from_nbt(&empty_name, &items).expect("dropper nbt");
    assert_eq!(tile.is_custom_name(), vectors::DISPENSER_EMPTY_NAME_CUSTOM);
    assert_eq!(tile.to_nbt(x, y, z), rewritten);
    // Not a dispenser.
    let mut other = named.clone();
    other.set_string("id", "Chest");
    assert!(DispenserTile::from_nbt(&other, &items).is_none());
}
