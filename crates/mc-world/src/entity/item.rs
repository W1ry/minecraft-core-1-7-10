//! `EntityItem`: a dropped item stack.
//!
//! The stack is watched object 10. Vanilla's `getEntityItem()` never
//! returns null: an item entity without a stack (an unknown item loaded
//! from a save) acts as one stone, and nothing ever kills it for that.

use mc_core::JavaRandom;
use mc_core::data_watcher::{WatchedItem, WatchedValue};
use mc_core::math::floor_double;
use mc_core::nbt::NbtCompound;

use super::{DamageSource, Entity};
use crate::item::{ItemRegistry, ItemStack};
use crate::light::{ChunkMap, Lighting};

/// Entity id string (`EntityList`) and save id.
pub const SAVE_ID: &str = "Item";

/// `age` at which an item entity despawns.
pub const LIFESPAN: i32 = 6000;

/// An `EntityItem`.
#[derive(Debug, Clone)]
pub struct EntityItem {
    /// The `Entity` part.
    pub base: Entity,
    /// `age` (ticks lived; despawns at [`LIFESPAN`]).
    pub age: i32,
    /// `delayBeforeCanPickup`.
    pub pickup_delay: i32,
    /// `health` (5; fire, lava and cactus take it).
    pub health: i32,
    /// `field_145801_f`: the player who threw it.
    pub thrower: Option<String>,
    /// `field_145802_g`: the only player who may pick it up early.
    pub owner: Option<String>,
    /// The watched stack (`None`: vanilla's null).
    stack: Option<ItemStack>,
}

fn wire(stack: Option<&ItemStack>, items: &ItemRegistry) -> WatchedValue {
    WatchedValue::Item(stack.map(|s| {
        let w = s.to_wire(items);
        WatchedItem {
            id: w.item_id,
            count: w.count,
            damage: w.damage,
            tag: w.tag,
        }
    }))
}

impl EntityItem {
    /// `new EntityItem(world)`: the 0.25 box centred on the position, no
    /// stack yet (used for loading).
    #[must_use]
    pub fn empty(base: Entity) -> Self {
        let mut base = base;
        base.watcher
            .add(10, WatchedValue::Item(None))
            .expect("Entity uses objects 0 and 1 only");
        base.set_size(0.25, 0.25);
        base.y_offset = base.height / 2.0;
        Self {
            base,
            age: 0,
            pickup_delay: 0,
            health: 5,
            thrower: None,
            owner: None,
            stack: None,
        }
    }

    /// `new EntityItem(world, x, y, z, stack)`: the yaw and a small random
    /// sideways motion come from `Math.random()` (`math_random`).
    #[must_use]
    pub fn new(
        base: Entity,
        x: f64,
        y: f64,
        z: f64,
        stack: ItemStack,
        math_random: &mut JavaRandom,
        items: &ItemRegistry,
    ) -> Self {
        let mut e = Self::empty(base);
        // hoverStart (rendering only) also draws from Math.random().
        math_random.next_double();
        e.base.set_position(x, y, z);
        e.base.yaw = (math_random.next_double() * 360.0) as f32;
        e.base.motion = [
            f64::from(
                (math_random.next_double() * 0.200_000_002_980_232_24 - 0.100_000_001_490_116_12)
                    as f32,
            ),
            0.200_000_002_980_232_24,
            f64::from(
                (math_random.next_double() * 0.200_000_002_980_232_24 - 0.100_000_001_490_116_12)
                    as f32,
            ),
        ];
        e.set_stack(Some(stack), items);
        e
    }

    /// `getEntityItem()`: the stack, or a new stone when there is none.
    #[must_use]
    pub fn stack(&self) -> ItemStack {
        self.stack
            .clone()
            .unwrap_or_else(|| ItemStack::new(1, 1, 0))
    }

    /// The watched stack itself (`None`: vanilla's null).
    #[must_use]
    pub fn watched_stack(&self) -> Option<&ItemStack> {
        self.stack.as_ref()
    }

    /// `setEntityItemStack(stack)`: sent with the next metadata update.
    pub fn set_stack(&mut self, stack: Option<ItemStack>, items: &ItemRegistry) {
        self.stack = stack;
        self.base
            .watcher
            .update(10, wire(self.stack.as_ref(), items));
        self.base.watcher.set_watched(10);
    }

    /// Changes the stack in place, as Java code holding the watched
    /// `ItemStack` does: the watcher shows the new value to whoever reads
    /// it next, without an update of its own.
    pub fn change_stack_in_place(&mut self, stack: ItemStack, items: &ItemRegistry) {
        if self.stack.is_some() {
            self.stack = Some(stack);
            self.base
                .watcher
                .set_silently(10, wire(self.stack.as_ref(), items));
        }
    }

    /// `attackEntityFrom(source, amount)` (always returns false in
    /// vanilla). The nether star's explosion immunity needs explosions.
    fn attack(e: &mut Entity, health: &mut i32, _source: DamageSource, amount: f32) {
        if e.invulnerable {
            return;
        }
        // setBeenAttacked.
        e.velocity_changed = true;
        *health = (*health as f32 - amount) as i32;
        if *health <= 0 {
            e.set_dead();
        }
    }

    /// `onUpdate` up to `searchForOtherItemsNearby`: the base entity tick,
    /// gravity, the push out of blocks, the move and the lava bounce.
    /// Returns whether to look for stacks to merge with.
    pub fn update_before_merge<M: ChunkMap + ?Sized>(&mut self, w: &mut Lighting<'_, M>) -> bool {
        {
            let Self {
                base: e, health, ..
            } = &mut *self;
            let mut damage =
                |e: &mut Entity, s: DamageSource, a: f32| Self::attack(e, health, s, a);

            // Entity.onEntityUpdate (an item never rides, sprints or reaches
            // a portal: portals are not ported).
            e.prev_pos = e.pos;
            e.prev_pitch = e.pitch;
            e.prev_yaw = e.yaw;
            if e.portal_counter > 0 {
                e.portal_counter -= 4;
            }
            if e.portal_counter < 0 {
                e.portal_counter = 0;
            }
            if e.time_until_portal > 0 {
                e.time_until_portal -= 1;
            }
            // EntityItem.handleWaterMovement: the current only, inWater stays
            // false.
            let bb = e.bb;
            w.handle_material_acceleration(&bb, "water", e);
            if e.fire > 0 {
                if e.immune_to_fire {
                    e.fire = (e.fire - 4).max(0);
                } else {
                    if e.fire % 20 == 0 {
                        damage(e, DamageSource::OnFire, 1.0);
                    }
                    e.fire -= 1;
                }
            }
            if w.handle_lava_movement(e) {
                // setOnFireFromLava.
                if !e.immune_to_fire {
                    damage(e, DamageSource::Lava, 4.0);
                    e.set_fire(15);
                }
                e.fall_distance *= 0.5;
            }
            if e.pos[1] < -64.0 {
                e.set_dead();
            }
            let burning = e.fire > 0;
            e.set_flag(0, burning);
            e.first_update = false;
        }

        // EntityItem.onUpdate.
        if self.pickup_delay > 0 {
            self.pickup_delay -= 1;
        }
        let e = &mut self.base;
        let health = &mut self.health;
        let mut damage = |e: &mut Entity, s: DamageSource, a: f32| Self::attack(e, health, s, a);
        e.prev_pos = e.pos;
        e.motion[1] -= 0.039_999_999_105_930_33;
        let middle = (e.bb.min_y + e.bb.max_y) / 2.0;
        let (px, pz) = (e.pos[0], e.pos[2]);
        e.no_clip = w.push_out_of_blocks(e, px, middle, pz);
        let [mx, my, mz] = e.motion;
        w.move_entity(e, mx, my, mz, false, &mut damage);
        let moved = e.prev_pos[0] as i32 != e.pos[0] as i32
            || e.prev_pos[1] as i32 != e.pos[1] as i32
            || e.prev_pos[2] as i32 != e.pos[2] as i32;
        if moved || e.ticks_existed % 25 == 0 {
            let (bx, by, bz) = (
                floor_double(e.pos[0]),
                floor_double(e.pos[1]),
                floor_double(e.pos[2]),
            );
            let id = w.block_id(bx, by, bz);
            if w.blocks.def(id).is_some_and(|d| d.material.name == "lava") {
                e.motion[1] = 0.200_000_002_980_232_24;
                e.motion[0] = f64::from((e.rand.next_float() - e.rand.next_float()) * 0.2);
                e.motion[2] = f64::from((e.rand.next_float() - e.rand.next_float()) * 0.2);
                let pitch = 2.0 + e.rand.next_float() * 0.4;
                w.play_sound_at_entity(e, "random.fizz", 0.4, pitch);
            }
            return true;
        }
        false
    }

    /// The rest of `onUpdate`: friction, the bounce, ageing and despawn.
    /// `moveEntity(d)` from outside its own update (a piston pushing it).
    pub fn move_by<M: ChunkMap + ?Sized>(&mut self, w: &mut Lighting<'_, M>, d: (f64, f64, f64)) {
        let health = &mut self.health;
        let mut damage = |e: &mut Entity, s: DamageSource, a: f32| Self::attack(e, health, s, a);
        w.move_entity(&mut self.base, d.0, d.1, d.2, false, &mut damage);
    }

    pub fn update_after_merge<M: ChunkMap + ?Sized>(&mut self, w: &Lighting<'_, M>) {
        let e = &mut self.base;
        let mut friction = 0.98_f32;
        if e.on_ground {
            let id = w.block_id(
                floor_double(e.pos[0]),
                floor_double(e.bb.min_y) - 1,
                floor_double(e.pos[2]),
            );
            let slip = w.blocks.def(id).map_or(0.6, |d| d.info.slipperiness);
            friction = slip * 0.98;
        }
        e.motion[0] *= f64::from(friction);
        e.motion[1] *= 0.980_000_019_073_486_3;
        e.motion[2] *= f64::from(friction);
        if e.on_ground {
            e.motion[1] *= -0.5;
        }
        self.age += 1;
        if self.age >= LIFESPAN {
            e.set_dead();
        }
    }

    /// `combineItems(other)`: merges the smaller of two matching stacks
    /// into the larger; true if `self` was merged into `other`.
    pub fn combine(&mut self, other: &mut EntityItem, items: &ItemRegistry) -> bool {
        if !(other.base.is_alive() && self.base.is_alive()) {
            return false;
        }
        let mine = self.stack();
        let mut theirs = other.stack();
        if theirs.item != mine.item
            || theirs.tag.is_some() != mine.tag.is_some()
            || (theirs.tag.is_some() && theirs.tag != mine.tag)
        {
            return false;
        }
        let Some(item) = items.get(i32::from(theirs.item)) else {
            return false;
        };
        if item.has_subtypes && theirs.damage() != mine.damage() {
            return false;
        }
        if theirs.size < mine.size {
            return other.combine(self, items);
        }
        if theirs.size + mine.size > item.max_stack_size {
            return false;
        }
        theirs.size += mine.size;
        other.pickup_delay = other.pickup_delay.max(self.pickup_delay);
        other.age = other.age.min(self.age);
        other.set_stack(Some(theirs), items);
        self.base.set_dead();
        true
    }

    /// `writeToNBTOptional` + `writeToNBT`: `None` for a dead entity.
    #[must_use]
    pub fn to_nbt(&self) -> Option<NbtCompound> {
        if self.base.dead {
            return None;
        }
        let mut nbt = NbtCompound::default();
        nbt.set_string("id", SAVE_ID);
        self.base.write_nbt(&mut nbt);
        nbt.set_short("Health", i16::from(self.health as i8));
        nbt.set_short("Age", self.age as i16);
        if let Some(t) = &self.thrower {
            nbt.set_string("Thrower", t.clone());
        }
        if let Some(o) = &self.owner {
            nbt.set_string("Owner", o.clone());
        }
        let mut item = NbtCompound::default();
        self.stack().write_nbt(&mut item);
        nbt.set_compound("Item", item);
        Some(nbt)
    }

    /// `readFromNBT` into a fresh entity.
    #[must_use]
    pub fn from_nbt(base: Entity, nbt: &NbtCompound, items: &ItemRegistry) -> Self {
        let mut e = Self::empty(base);
        e.base.read_nbt(nbt);
        e.health = i32::from(nbt.get_short("Health")) & 255;
        e.age = i32::from(nbt.get_short("Age"));
        if nbt.contains_key("Owner") {
            e.owner = Some(nbt.get_string("Owner"));
        }
        if nbt.contains_key("Thrower") {
            e.thrower = Some(nbt.get_string("Thrower"));
        }
        let stack = nbt
            .get_compound("Item")
            .ok()
            .and_then(|c| ItemStack::read_nbt(c, items));
        e.set_stack(stack, items);
        e.base.finish_read_nbt();
        e
    }
}
