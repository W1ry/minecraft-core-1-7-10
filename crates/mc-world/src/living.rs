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
    /// `anvil`: a falling anvil.
    Anvil,
    /// `fallingBlock`: a non-anvil falling block with `HurtEntities`.
    FallingBlock,
    /// `outOfWorld`: below the world.
    OutOfWorld,
    /// `player`: attacked by another player.
    Player,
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
            Self::Anvil => "anvil",
            Self::FallingBlock => "fallingBlock",
            Self::OutOfWorld => "outOfWorld",
            Self::Player => "player",
            Self::Generic => "generic",
        }
    }

    /// `isUnblockable` (`setDamageBypassesArmor`).
    #[must_use]
    pub fn is_unblockable(self) -> bool {
        !matches!(
            self,
            Self::InFire
                | Self::Lava
                | Self::Cactus
                | Self::Player
                | Self::Anvil
                | Self::FallingBlock
        )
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

    /// Whether `death.attack.<type>.player` exists in vanilla's `en_US.lang`.
    #[must_use]
    pub fn has_player_death_translation(self) -> bool {
        matches!(
            self,
            Self::InFire | Self::OnFire | Self::Lava | Self::Drown | Self::Cactus
        )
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
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    /// A fresh hit (not one inside the hurt-resistant time):
    /// `setEntityState(2)`, `setBeenAttacked` (not for drowning) and the
    /// hurt sound.
    pub fresh: bool,
    /// The health reached 0: `onDeath`.
    pub died: bool,
    /// Health was taken (`CombatTracker.func_94547_a`).
    pub took_health: bool,
    /// The damage that reached health (`CombatEntry.field_94563_c`).
    pub damage_taken: f32,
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
        let mut amount = amount;
        let mut armor = armor;
        if matches!(source, DamageSource::Anvil | DamageSource::FallingBlock)
            && let Some(a) = armor.as_deref_mut()
            && let Some(helmet) = a.armor[3].as_mut()
        {
            let wear = (amount * 4.0 + a.rand.next_float() * amount * 2.0) as i32;
            if let Some(pitch) =
                crate::dig::damage_item(a.world_rand, helmet, wear, a.items, a.rand)
            {
                a.broke.push(pitch);
            }
            if helmet.size == 0 {
                a.armor[3] = None;
            }
            amount *= 0.75;
        }
        let before_health = self.health;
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
            damage_taken: (before_health - self.health).max(0.0),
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

/// Maximum level of enchantment `ench_id` across `armor` (`EnchantmentHelper.getMaxEnchantmentLevel`).
#[must_use]
pub fn max_armor_enchantment(armor: &[Option<ItemStack>; 4], ench_id: i16) -> i32 {
    armor
        .iter()
        .flatten()
        .map(|s| s.enchantment_level(ench_id))
        .max()
        .unwrap_or(0)
}

/// `EnchantmentProtection.getFireTimeForEntity`: reduces fire ticks by 15% per
/// Fire Protection level (enchantment id 1).
#[must_use]
pub fn fire_time_for_entity(armor: &[Option<ItemStack>; 4], ticks: i32) -> i32 {
    let level = max_armor_enchantment(armor, 1);
    if level > 0 {
        ticks - mc_core::math::floor_float(ticks as f32 * level as f32 * 0.15)
    } else {
        ticks
    }
}

/// `EntityLivingBase.decreaseAirSupply`: Respiration (enchantment id 5)
/// gives a `level / (level + 1)` chance per tick to keep air unchanged.
pub fn decrease_air_supply(
    armor: &[Option<ItemStack>; 4],
    air: i32,
    rand: &mut JavaRandom,
) -> i32 {
    let level = max_armor_enchantment(armor, 5);
    if level > 0 && rand.next_int_bounded(level + 1) > 0 {
        air
    } else {
        air - 1
    }
}

/// `SharedMonsterAttributes.attackDamage` for a player holding `held` (base 1.0
/// plus the held item's weapon/tool modifier).
#[must_use]
pub fn attack_damage(held: Option<&ItemStack>, items: &ItemRegistry) -> f32 {
    1.0 + held.map_or(0.0, |s| items.attack_damage(s.item) as f32)
}

/// `EnchantmentHelper.getEnchantmentModifierLiving` against a player (only
/// Sharpness, id 16, applies: `level * 1.25`).
#[must_use]
pub fn sharpness_bonus(held: Option<&ItemStack>) -> f32 {
    let level = held.map_or(0, |s| s.enchantment_level(16));
    level as f32 * 1.25
}

/// `EnchantmentHelper.getKnockbackModifier` + sprinting bonus.
#[must_use]
pub fn knockback_level(held: Option<&ItemStack>, sprinting: bool) -> i32 {
    let ench = held.map_or(0, |s| s.enchantment_level(19));
    ench + i32::from(sprinting)
}

/// `EnchantmentHelper.getFireAspectModifier` (enchantment id 20).
#[must_use]
pub fn fire_aspect_level(held: Option<&ItemStack>) -> i32 {
    held.map_or(0, |s| s.enchantment_level(20))
}

/// `Item.hitEntity` durability wear (1 for `ItemSword`, 2 for `ItemTool` and
/// other `hitEntity` overrides, 0 otherwise).
#[must_use]
pub fn hit_entity_wear(stack: &ItemStack, items: &ItemRegistry) -> i32 {
    let Some(def) = items.get(i32::from(stack.item)) else {
        return 0;
    };
    if def.class == "ItemSword" {
        1
    } else if def.overrides("hitEntity") {
        2
    } else {
        0
    }
}

/// `EntityLivingBase.knockBack` (when `fresh` is true) followed by
/// `EntityPlayer.attackTargetEntityWithCurrentItem`'s extra knockback
/// (`knockback_level > 0`).
pub fn pvp_knockback(
    mut motion: [f64; 3],
    fresh: bool,
    attacker_pos: (f64, f64, f64),
    target_pos: (f64, f64, f64),
    attacker_yaw: f32,
    knockback: i32,
    target_rand: &mut JavaRandom,
) -> [f64; 3] {
    if fresh {
        // knockbackResistance is 0.0 for players, so nextDouble() >= 0.0 is always true.
        let _ = target_rand.next_double();
        let mut dx = attacker_pos.0 - target_pos.0;
        let mut dz = attacker_pos.2 - target_pos.2;
        if dx * dx + dz * dz < 1.0e-4 {
            dx = 0.005;
            dz = 0.005;
        }
        let dist = f64::from(mc_core::math::sqrt_double(dx * dx + dz * dz));
        let scale = f64::from(0.4_f32);
        motion[0] = motion[0] / 2.0 - dx / dist * scale;
        motion[1] = (motion[1] / 2.0 + scale).min(0.400_000_005_960_464_5);
        motion[2] = motion[2] / 2.0 - dz / dist * scale;
    }
    if knockback > 0 {
        let yaw_rad = attacker_yaw * std::f32::consts::PI / 180.0;
        motion[0] += f64::from(-mc_core::math::sin(yaw_rad) * knockback as f32 * 0.5);
        motion[1] += 0.1;
        motion[2] += f64::from(mc_core::math::cos(yaw_rad) * knockback as f32 * 0.5);
    }
    motion
}

/// Attacker details recorded on a [`CombatEntry`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CombatAttacker {
    /// Attacker's display name.
    pub name: String,
    /// Custom display name (`tag.display.Name`) of the attacker's held item.
    pub held_item_name: Option<String>,
    /// Whether the attacker is an `EntityPlayer`.
    pub is_player: bool,
}

/// One `CombatEntry`: a hit that took health.
#[derive(Debug, Clone, PartialEq)]
pub struct CombatEntry {
    /// `damageSrc`.
    pub source: DamageSource,
    /// `field_94563_c`: damage taken.
    pub amount: f32,
    /// `field_94564_f`: the fall distance at the hit.
    pub fall_distance: f32,
    /// `field_94566_e`: `"ladder"`, `"vines"` or `"water"`.
    pub location: Option<&'static str>,
    /// `damageSrc.getEntity()` when an entity caused the hit.
    pub attacker: Option<CombatAttacker>,
}

/// Resolved death message (`CombatTracker.func_151521_b`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeathMessage {
    /// Translation key (e.g. `"death.attack.player"`).
    pub key: String,
    /// Second argument (`%2$s`), when an attacker is named.
    pub attacker: Option<String>,
    /// Third argument (`%3$s`), when the attacker's held item has a custom name.
    pub item: Option<String>,
}

/// `CombatTracker`: tracks recent hits and builds the death message.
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

    /// `func_94550_c`: the best attacker in the combat log (a player wins if
    /// their largest hit is at least a third of the largest overall hit).
    fn best_attacker(&self) -> Option<&CombatAttacker> {
        let mut best_living: Option<(&CombatAttacker, f32)> = None;
        let mut best_player: Option<(&CombatAttacker, f32)> = None;
        for e in &self.entries {
            let Some(a) = e.attacker.as_ref() else {
                continue;
            };
            if a.is_player && best_player.is_none_or(|(_, d)| e.amount > d) {
                best_player = Some((a, e.amount));
            }
            if best_living.is_none_or(|(_, d)| e.amount > d) {
                best_living = Some((a, e.amount));
            }
        }
        if let (Some((p, pd)), Some((_, ld))) = (best_player, best_living)
            && pd >= ld / 3.0
        {
            return Some(p);
        }
        best_living.map(|(a, _)| a)
    }

    /// `func_151521_b`: full death message key and optional attacker/item args.
    #[must_use]
    pub fn death_message(&self) -> DeathMessage {
        let Some(last) = self.entries.last() else {
            return DeathMessage {
                key: "death.attack.generic".to_owned(),
                attacker: None,
                item: None,
            };
        };
        if let Some(cause) = self.fall_cause()
            && last.source == DamageSource::Fall
        {
            if matches!(cause.source, DamageSource::Fall | DamageSource::OutOfWorld) {
                return DeathMessage {
                    key: format!("death.fell.accident.{}", cause.location.unwrap_or("generic")),
                    attacker: None,
                    item: None,
                };
            }
            let last_name = last.attacker.as_ref().map(|a| a.name.as_str());
            if let Some(a) = cause.attacker.as_ref()
                && last_name != Some(a.name.as_str())
            {
                return if let Some(item) = a.held_item_name.clone() {
                    DeathMessage {
                        key: "death.fell.assist.item".to_owned(),
                        attacker: Some(a.name.clone()),
                        item: Some(item),
                    }
                } else {
                    DeathMessage {
                        key: "death.fell.assist".to_owned(),
                        attacker: Some(a.name.clone()),
                        item: None,
                    }
                };
            }
            if let Some(a) = last.attacker.as_ref() {
                return if let Some(item) = a.held_item_name.clone() {
                    DeathMessage {
                        key: "death.fell.finish.item".to_owned(),
                        attacker: Some(a.name.clone()),
                        item: Some(item),
                    }
                } else {
                    DeathMessage {
                        key: "death.fell.finish".to_owned(),
                        attacker: Some(a.name.clone()),
                        item: None,
                    }
                };
            }
            return DeathMessage {
                key: "death.fell.killer".to_owned(),
                attacker: None,
                item: None,
            };
        }
        if last.source == DamageSource::Player
            && let Some(a) = last.attacker.as_ref()
        {
            return if let Some(item) = a.held_item_name.clone() {
                DeathMessage {
                    key: "death.attack.player.item".to_owned(),
                    attacker: Some(a.name.clone()),
                    item: Some(item),
                }
            } else {
                DeathMessage {
                    key: "death.attack.player".to_owned(),
                    attacker: Some(a.name.clone()),
                    item: None,
                }
            };
        }
        if last.source.has_player_death_translation()
            && let Some(a) = self.best_attacker()
        {
            return DeathMessage {
                key: format!("death.attack.{}.player", last.source.name()),
                attacker: Some(a.name.clone()),
                item: None,
            };
        }
        DeathMessage {
            key: format!("death.attack.{}", last.source.name()),
            attacker: None,
            item: None,
        }
    }

    /// `func_151521_b`'s translation key.
    #[must_use]
    pub fn death_message_key(&self) -> String {
        self.death_message().key
    }
}
