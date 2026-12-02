//! A player's health and hunger: `FoodStats`, `DamageSource`, and the
//! damage pipeline of `EntityLivingBase` / `EntityPlayer`
//! (`attackEntityFrom`, `damageEntity`, armour, protection enchantments,
//! absorption).
//!
//! The server decides what hurts a player and what follows (the hurt
//! animation and sound, death); this module keeps the numbers.
//! Not ported: potion effects (resistance, fire resistance, regeneration),
//! sword blocking, mob and player attackers (knockback), statistics.

use mc_core::JavaRandom;

use crate::item::{ItemRegistry, ItemStack};

/// The `DamageSource`s the world deals to a player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DamageSource {
    /// `inFire`: standing in fire.
    InFire,
    /// `onFire`: burning.
    OnFire,
    /// `lava`.
    Lava,
    /// `inWall`: the head inside a block.
    InWall,
    /// `drown`.
    Drown,
    /// `starve`.
    Starve,
    /// `cactus`.
    Cactus,
    /// `fall`.
    Fall,
    /// `outOfWorld`: below the world.
    OutOfWorld,
    /// `generic`.
    Generic,
}

impl DamageSource {
    /// `damageType` (the `death.attack.*` key).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::InFire => "inFire",
            Self::OnFire => "onFire",
            Self::Lava => "lava",
            Self::InWall => "inWall",
            Self::Drown => "drown",
            Self::Starve => "starve",
            Self::Cactus => "cactus",
            Self::Fall => "fall",
            Self::OutOfWorld => "outOfWorld",
            Self::Generic => "generic",
        }
    }

    /// `isUnblockable` (`setDamageBypassesArmor`).
    #[must_use]
    pub fn is_unblockable(self) -> bool {
        !matches!(self, Self::InFire | Self::Lava | Self::Cactus)
    }

    /// `isDamageAbsolute`.
    #[must_use]
    pub fn is_absolute(self) -> bool {
        self == Self::Starve
    }

    /// `canHarmInCreative`.
    #[must_use]
    pub fn harms_in_creative(self) -> bool {
        self == Self::OutOfWorld
    }

    /// `isFireDamage`.
    #[must_use]
    pub fn is_fire(self) -> bool {
        matches!(self, Self::InFire | Self::OnFire | Self::Lava)
    }

    /// `getHungerDamage`: 0.3, none for armour-bypassing sources.
    #[must_use]
    pub fn hunger(self) -> f32 {
        if self.is_unblockable() || self.is_absolute() {
            0.0
        } else {
            0.3
        }
    }
}

/// `FoodStats`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FoodStats {
    /// `foodLevel`.
    pub level: i32,
    /// `foodSaturationLevel`.
    pub saturation: f32,
    /// `foodExhaustionLevel`.
    pub exhaustion: f32,
    /// `foodTimer` (`foodTickTimer` in NBT).
    pub timer: i32,
    /// `prevFoodLevel`.
    pub prev_level: i32,
}

impl Default for FoodStats {
    fn default() -> Self {
        Self {
            level: 20,
            saturation: 5.0,
            exhaustion: 0.0,
            timer: 0,
            prev_level: 20,
        }
    }
}

impl FoodStats {
    /// `addExhaustion` (at most 40).
    pub fn add_exhaustion(&mut self, amount: f32) {
        self.exhaustion = (self.exhaustion + amount).min(40.0);
    }

    /// `addStats(food, saturationModifier)`.
    pub fn add_stats(&mut self, food: i32, saturation: f32) {
        self.level = food.wrapping_add(self.level).min(20);
        self.saturation =
            (self.saturation + food as f32 * saturation * 2.0).min(self.level as f32);
    }
}

/// Armour, the rands it wears with, and what broke.
#[derive(Debug)]
pub struct ArmorHit<'a> {
    /// `armorInventory` (feet first).
    pub armor: &'a mut [Option<ItemStack>; 4],
    /// The item registry.
    pub items: &'a ItemRegistry,
    /// The player's rand (unbreaking).
    pub rand: &'a mut JavaRandom,
    /// `World.rand` (the break sound's pitch).
    pub world_rand: &'a mut JavaRandom,
    /// `EnchantmentHelper.enchantmentRand`.
    pub enchantment_rand: &'a mut JavaRandom,
    /// The pitches of the armour pieces that broke.
    pub broke: Vec<f32>,
}

/// What a hit that went through did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hit {
    /// A fresh hit (not one inside the hurt-resistant time):
    /// `setEntityState(2)`, `setBeenAttacked` (not for drowning) and the
    /// hurt sound.
    pub fresh: bool,
    /// The health reached 0: `onDeath`.
    pub died: bool,
    /// Health was taken (`CombatTracker.func_94547_a`).
    pub took_health: bool,
}

/// A player's `EntityLivingBase` health state and `FoodStats`.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerHealth {
    /// `getHealth()` (watched object 6).
    pub health: f32,
    /// `getMaxHealth()` (the attribute, 20).
    pub max_health: f32,
    /// `getAbsorptionAmount()`.
    pub absorption: f32,
    /// `hurtResistantTime`.
    pub hurt_resistant_time: i32,
    /// `lastDamage`.
    pub last_damage: f32,
    /// `hurtTime`.
    pub hurt_time: i32,
    /// `prevHealth`.
    pub prev_health: f32,
    /// `deathTime`.
    pub death_time: i32,
    /// `FoodStats`.
    pub food: FoodStats,
}

/// `maxHurtResistantTime`.
pub const MAX_HURT_RESISTANT_TIME: i32 = 20;

impl Default for PlayerHealth {
    fn default() -> Self {
        Self {
            health: 20.0,
            max_health: 20.0,
            absorption: 0.0,
            hurt_resistant_time: 0,
            last_damage: 0.0,
            hurt_time: 0,
            prev_health: 20.0,
            death_time: 0,
            food: FoodStats::default(),
        }
    }
}

/// `InventoryPlayer.getTotalArmorValue`.
#[must_use]
pub fn armor_value(items: &ItemRegistry, armor: &[Option<ItemStack>; 4]) -> i32 {
    armor
        .iter()
        .flatten()
        .filter_map(|s| items.armor_points(s.item))
        .sum()
}

/// `EnchantmentHelper.getEnchantmentModifierDamage(armor, source)`: the
/// protection enchantments' share, with `enchantmentRand`'s spread.
fn protection_modifier(
    armor: &[Option<ItemStack>; 4],
    source: DamageSource,
    rand: &mut JavaRandom,
) -> i32 {
    let mut modifier = 0_i32;
    for stack in armor.iter().flatten() {
        let Some(tag) = &stack.tag else { continue };
        let list = tag.get_list("ench", mc_core::nbt::tag_id::COMPOUND);
        for i in 0..list.len() {
            let e = list.get_compound_at(i);
            let (id, level) = (e.get_short("id"), i32::from(e.get_short("lvl")));
            // EnchantmentProtection.calcModifierDamage (types 0..4 are ids
            // 0..4; explosions and projectiles never reach a player here).
            if source.harms_in_creative() || !(0..=4).contains(&id) {
                continue;
            }
            let base = (6_i32.wrapping_add(level.wrapping_mul(level))) as f32 / 3.0;
            let add = match id {
                0 => mc_core::math::floor_float(base * 0.75),
                1 if source.is_fire() => mc_core::math::floor_float(base * 1.25),
                2 if source == DamageSource::Fall => mc_core::math::floor_float(base * 2.5),
                _ => 0,
            };
            modifier = modifier.wrapping_add(add);
        }
    }
    let modifier = modifier.min(25);
    (modifier.wrapping_add(1) >> 1) + rand.next_int_bounded((modifier >> 1).wrapping_add(1).max(1))
}

impl PlayerHealth {
    /// `setHealth`: clamped to `0..=max`.
    pub fn set_health(&mut self, health: f32) {
        self.health = health.clamp(0.0, self.max_health);
    }

    /// `heal`: nothing for the dead.
    pub fn heal(&mut self, amount: f32) {
        if self.health > 0.0 {
            self.set_health(self.health + amount);
        }
    }

    /// `shouldHeal`.
    #[must_use]
    pub fn should_heal(&self) -> bool {
        self.health > 0.0 && self.health < self.max_health
    }

    /// `EntityPlayer.attackEntityFrom` and `EntityLivingBase`'s: `None`
    /// when the hit is ignored. `disable_damage` is
    /// `capabilities.disableDamage`; `armor` is needed for sources armour
    /// takes (`None` for the others).
    pub fn attack(
        &mut self,
        source: DamageSource,
        amount: f32,
        disable_damage: bool,
        armor: Option<&mut ArmorHit<'_>>,
    ) -> Option<Hit> {
        if disable_damage && !source.harms_in_creative() {
            return None;
        }
        if self.health <= 0.0 || amount == 0.0 {
            return None;
        }
        let (fresh, took_health) =
            if self.hurt_resistant_time as f32 > MAX_HURT_RESISTANT_TIME as f32 / 2.0 {
                if amount <= self.last_damage {
                    return None;
                }
                let took = self.damage_entity(source, amount - self.last_damage, disable_damage, armor);
                self.last_damage = amount;
                (false, took)
            } else {
                self.last_damage = amount;
                self.prev_health = self.health;
                self.hurt_resistant_time = MAX_HURT_RESISTANT_TIME;
                let took = self.damage_entity(source, amount, disable_damage, armor);
                self.hurt_time = 10;
                (true, took)
            };
        Some(Hit {
            fresh,
            died: self.health <= 0.0,
            took_health,
        })
    }

    /// `EntityPlayer.damageEntity`: armour, protection, absorption, then
    /// the exhaustion and the health. Returns whether health was taken.
    fn damage_entity(
        &mut self,
        source: DamageSource,
        amount: f32,
        disable_damage: bool,
        armor: Option<&mut ArmorHit<'_>>,
    ) -> bool {
        let mut amount = amount;
        let mut armor = armor;
        // applyArmorCalculations.
        if !source.is_unblockable() {
            if let Some(a) = armor.as_deref_mut() {
                let reduced = amount * (25 - armor_value(a.items, a.armor)) as f32;
                damage_armor(a, amount);
                amount = reduced / 25.0;
            }
        }
        // applyPotionDamageCalculations.
        if !source.is_absolute() {
            if amount <= 0.0 {
                amount = 0.0;
            } else if let Some(a) = armor {
                let m = protection_modifier(a.armor, source, a.enchantment_rand).min(20);
                if m > 0 {
                    amount = amount * (25 - m) as f32 / 25.0;
                }
            }
        }
        let before = amount;
        amount = (amount - self.absorption).max(0.0);
        self.absorption = (self.absorption - (before - amount)).max(0.0);
        if amount == 0.0 {
            return false;
        }
        if !disable_damage {
            self.food.add_exhaustion(source.hunger());
        }
        self.set_health(self.health - amount);
        true
    }

    /// `FoodStats.onUpdate`: hunger from exhaustion, natural regeneration,
    /// starvation. Returns true when the player starves: the caller deals
    /// `attackEntityFrom(starve, 1)`.
    #[must_use]
    pub fn food_tick(&mut self, difficulty: i32, natural_regeneration: bool) -> bool {
        let f = &mut self.food;
        f.prev_level = f.level;
        if f.exhaustion > 4.0 {
            f.exhaustion -= 4.0;
            if f.saturation > 0.0 {
                f.saturation = (f.saturation - 1.0).max(0.0);
            } else if difficulty != 0 {
                f.level = (f.level - 1).max(0);
            }
        }
        if natural_regeneration && self.food.level >= 18 && self.should_heal() {
            self.food.timer += 1;
            if self.food.timer >= 80 {
                self.heal(1.0);
                self.food.add_exhaustion(3.0);
                self.food.timer = 0;
            }
        } else if self.food.level <= 0 {
            self.food.timer += 1;
            if self.food.timer >= 80 {
                self.food.timer = 0;
                let hurt = self.health > 10.0
                    || difficulty == 3
                    || (self.health > 1.0 && difficulty == 2);
                return hurt;
            }
        } else {
            self.food.timer = 0;
        }
        false
    }
}

/// `InventoryPlayer.damageArmor(amount)`: each armour piece wears by a
/// quarter of the damage (at least 1); broken pieces are removed.
fn damage_armor(a: &mut ArmorHit<'_>, amount: f32) {
    let wear = (amount / 4.0).max(1.0) as i32;
    for slot in a.armor.iter_mut() {
        let Some(stack) = slot.as_mut() else { continue };
        if a.items.armor_points(stack.item).is_none() {
            continue;
        }
        if let Some(pitch) = crate::dig::damage_item(a.world_rand, stack, wear, a.items, a.rand) {
            a.broke.push(pitch);
        }
        if stack.size == 0 {
            *slot = None;
        }
    }
}

/// One `CombatEntry`: a hit that took health.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CombatEntry {
    /// `damageSrc`.
    pub source: DamageSource,
    /// `field_94564_f`: the fall distance at the hit.
    pub fall_distance: f32,
    /// `field_94566_e`: `"ladder"`, `"vines"` or `"water"`.
    pub location: Option<&'static str>,
}

/// `CombatTracker` for the world's damage sources (no attackers): what
/// the death message says.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CombatTracker {
    entries: Vec<CombatEntry>,
    /// `field_94555_c`: `ticksExisted` at the last hit.
    last_hit: i32,
    /// `field_94553_e`: there are entries to expire.
    active: bool,
}

impl CombatTracker {
    /// `func_94547_a`: a hit that took health. `location` is
    /// `func_94545_a`'s ladder / vines / water.
    pub fn record(&mut self, hit: CombatEntry, ticks_existed: i32, alive: bool) {
        self.expire(ticks_existed, alive);
        self.entries.push(hit);
        self.last_hit = ticks_existed;
        self.active = true;
    }

    /// `func_94549_h`: forgets the fight 100 ticks after the last hit, or
    /// once the fighter is dead.
    pub fn expire(&mut self, ticks_existed: i32, alive: bool) {
        if self.active && (!alive || ticks_existed.wrapping_sub(self.last_hit) > 100) {
            self.active = false;
            self.entries.clear();
        }
    }

    /// `func_94544_f`: the hit before the longest fall over five blocks
    /// (a fall out of the world counts as endless).
    fn fall_cause(&self) -> Option<&CombatEntry> {
        let mut best: Option<(&CombatEntry, f32)> = None;
        for (i, e) in self.entries.iter().enumerate() {
            let dist = match e.source {
                DamageSource::OutOfWorld => f32::MAX,
                DamageSource::Fall => e.fall_distance,
                _ => continue,
            };
            if dist > 0.0 && best.is_none_or(|(_, d)| dist > d) {
                let cause = if i > 0 { &self.entries[i - 1] } else { e };
                best = Some((cause, dist));
            }
        }
        best.filter(|&(_, d)| d > 5.0).map(|(e, _)| e)
    }

    /// `func_151521_b`'s translation key (its one argument is the player's
    /// name).
    #[must_use]
    pub fn death_message_key(&self) -> String {
        let Some(last) = self.entries.last() else {
            return "death.attack.generic".to_owned();
        };
        match self.fall_cause() {
            Some(cause) if last.source == DamageSource::Fall => {
                if matches!(cause.source, DamageSource::Fall | DamageSource::OutOfWorld) {
                    format!("death.fell.accident.{}", cause.location.unwrap_or("generic"))
                } else {
                    // Without an attacker on either hit.
                    "death.fell.killer".to_owned()
                }
            }
            _ => format!("death.attack.{}", last.source.name()),
        }
    }
}
