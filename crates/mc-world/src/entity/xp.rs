//! `EntityXPOrb`: an experience orb, flying to the nearest player within
//! eight blocks.

use mc_core::math::floor_double;
use mc_core::nbt::NbtCompound;

use super::{DamageSource, Entity};
use crate::light::{ChunkMap, Lighting};

/// Entity id string (`EntityList`) and save id.
pub const SAVE_ID: &str = "XPOrb";

/// `xpOrbAge` at which an orb despawns.
pub const LIFESPAN: i32 = 6000;

/// An `EntityXPOrb`.
#[derive(Debug, Clone)]
pub struct EntityXpOrb {
    /// The `Entity` part.
    pub base: Entity,
    /// `xpColor` (counts up every tick).
    pub color: i32,
    /// `xpOrbAge`.
    pub age: i32,
    /// `field_70532_c`: ticks before a player may take it.
    pub pickup_delay: i32,
    /// `xpOrbHealth`.
    pub health: i32,
    /// `xpValue`.
    pub value: i32,
    /// `closestPlayer` (its entity id).
    pub closest_player: Option<i32>,
    /// `xpTargetColor`: when the closest player was last looked up.
    pub target_color: i32,
}

/// `EntityXPOrb.getXPSplit(amount)`: the largest orb size not above it.
#[must_use]
pub fn xp_split(amount: i32) -> i32 {
    const SIZES: [i32; 10] = [2477, 1237, 617, 307, 149, 73, 37, 17, 7, 3];
    SIZES.into_iter().find(|&s| amount >= s).unwrap_or(1)
}

impl EntityXpOrb {
    fn with_base(base: Entity, value: i32) -> Self {
        Self {
            base,
            color: 0,
            age: 0,
            pickup_delay: 0,
            health: 5,
            value,
            closest_player: None,
            target_color: 0,
        }
    }

    /// `new EntityXPOrb(world)` (loading): a 0.25 box.
    #[must_use]
    pub fn empty(base: Entity) -> Self {
        let mut e = Self::with_base(base, 0);
        e.base.set_size(0.25, 0.25);
        e.base.y_offset = e.base.height / 2.0;
        e
    }

    /// `new EntityXPOrb(world, x, y, z, value)`: a 0.5 box with a random
    /// yaw and motion. Vanilla draws them from `Math.random`, which no
    /// other game state shares; `math_random` stands in for it.
    #[must_use]
    pub fn new(
        base: Entity,
        x: f64,
        y: f64,
        z: f64,
        value: i32,
        math_random: &mut mc_core::JavaRandom,
    ) -> Self {
        let mut e = Self::with_base(base, value);
        e.base.set_size(0.5, 0.5);
        e.base.y_offset = e.base.height / 2.0;
        e.base.set_position(x, y, z);
        let r = math_random;
        e.base.yaw = (r.next_double() * 360.0) as f32;
        let mx = ((r.next_double() * 0.200_000_002_980_232_24 - 0.100_000_001_490_116_12) as f32) * 2.0;
        let my = ((r.next_double() * 0.2) as f32) * 2.0;
        let mz = ((r.next_double() * 0.200_000_002_980_232_24 - 0.100_000_001_490_116_12) as f32) * 2.0;
        e.base.motion = [f64::from(mx), f64::from(my), f64::from(mz)];
        e
    }

    /// `attackEntityFrom`: knocked (`setBeenAttacked`), dead at no health.
    fn attack(e: &mut Entity, health: &mut i32, _source: DamageSource, amount: f32) {
        if e.invulnerable {
            return;
        }
        e.velocity_changed = true;
        *health = (*health as f32 - amount) as i32;
        if *health <= 0 {
            e.set_dead();
        }
    }

    /// `moveEntity(d)` from outside its own update (a piston pushing it).
    pub fn move_by<M: ChunkMap + ?Sized>(&mut self, w: &mut Lighting<'_, M>, d: (f64, f64, f64)) {
        let health = &mut self.health;
        let mut damage = |e: &mut Entity, s: DamageSource, a: f32| Self::attack(e, health, s, a);
        w.move_entity(&mut self.base, d.0, d.1, d.2, false, &mut damage);
    }

    /// `onUpdate`. `w.players` are the players it may fly to (in
    /// `playerEntities` order).
    pub fn update<M: ChunkMap + ?Sized>(&mut self, w: &mut Lighting<'_, M>) {
        {
            let Self {
                base: e, health, ..
            } = &mut *self;
            let mut damage =
                |e: &mut Entity, s: DamageSource, a: f32| Self::attack(e, health, s, a);
            super::item::entity_update(w, e, &mut damage);
        }
        if self.pickup_delay > 0 {
            self.pickup_delay -= 1;
        }
        let health = &mut self.health;
        let mut damage = |e: &mut Entity, s: DamageSource, a: f32| Self::attack(e, health, s, a);
        let e = &mut self.base;
        e.prev_pos = e.pos;
        e.motion[1] -= 0.029_999_999_329_447_746;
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
        let middle = (e.bb.min_y + e.bb.max_y) / 2.0;
        let (px, pz) = (e.pos[0], e.pos[2]);
        w.push_out_of_blocks(e, px, middle, pz);
        let range = 8.0;
        let player_at = |id: i32| w.players.iter().find(|p| p.0 == id).map(|p| p.1);
        if self.target_color < self.color - 20 + e.id % 100 {
            let stale = self.closest_player.and_then(player_at).is_none_or(|p| {
                let d = (p[0] - e.pos[0]).powi(2) + (p[1] - e.pos[1]).powi(2) + (p[2] - e.pos[2]).powi(2);
                d > range * range
            });
            if stale {
                self.closest_player = closest_player(&w.players, e.pos, range);
            }
            self.target_color = self.color;
        }
        if let Some(p) = self.closest_player.and_then(player_at) {
            let dx = (p[0] - e.pos[0]) / range;
            let dy = (p[1] + f64::from(1.62_f32) - e.pos[1]) / range;
            let dz = (p[2] - e.pos[2]) / range;
            let dist = (dx * dx + dy * dy + dz * dz).sqrt();
            let mut pull = 1.0 - dist;
            if pull > 0.0 {
                pull *= pull;
                e.motion[0] += dx / dist * pull * 0.1;
                e.motion[1] += dy / dist * pull * 0.1;
                e.motion[2] += dz / dist * pull * 0.1;
            }
        }
        let [mx, my, mz] = e.motion;
        w.move_entity(e, mx, my, mz, false, &mut damage);
        let mut friction = 0.98_f32;
        if e.on_ground {
            let id = w.block_id(
                floor_double(e.pos[0]),
                floor_double(e.bb.min_y) - 1,
                floor_double(e.pos[2]),
            );
            friction = w.blocks.def(id).map_or(0.6, |d| d.info.slipperiness) * 0.98;
        }
        e.motion[0] *= f64::from(friction);
        e.motion[1] *= 0.980_000_019_073_486_3;
        e.motion[2] *= f64::from(friction);
        if e.on_ground {
            e.motion[1] *= -0.899_999_976_158_142_1;
        }
        self.color = self.color.wrapping_add(1);
        self.age += 1;
        if self.age >= LIFESPAN {
            self.base.set_dead();
        }
    }

    /// `writeToNBTOptional`: `None` for a dead orb.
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
        nbt.set_short("Value", self.value as i16);
        Some(nbt)
    }

    /// `readFromNBT` into a fresh orb.
    #[must_use]
    pub fn from_nbt(base: Entity, nbt: &NbtCompound) -> Self {
        let mut e = Self::empty(base);
        e.base.read_nbt(nbt);
        e.health = i32::from(nbt.get_short("Health")) & 255;
        e.age = i32::from(nbt.get_short("Age"));
        e.value = i32::from(nbt.get_short("Value"));
        e.base.finish_read_nbt();
        e
    }
}

/// `World.getClosestPlayer(x, y, z, range)`: the first nearest player
/// strictly within `range`.
fn closest_player(players: &[(i32, [f64; 3])], pos: [f64; 3], range: f64) -> Option<i32> {
    let mut best: Option<(f64, i32)> = None;
    for &(id, p) in players {
        let d = (p[0] - pos[0]).powi(2) + (p[1] - pos[1]).powi(2) + (p[2] - pos[2]).powi(2);
        if d < range * range && best.is_none_or(|(b, _)| d < b) {
            best = Some((d, id));
        }
    }
    best.map(|(_, id)| id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orb_sizes() {
        assert_eq!(xp_split(1), 1);
        assert_eq!(xp_split(2), 1);
        assert_eq!(xp_split(6), 3);
        assert_eq!(xp_split(7), 7);
        assert_eq!(xp_split(2476), 1237);
        assert_eq!(xp_split(100_000), 2477);
    }
}
