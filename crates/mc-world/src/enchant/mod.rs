//! Enchantments (`net.minecraft.enchantment.*`) and `EnchantmentHelper`.
//!
//! All 24 vanilla 1.7.10 enchantments are registered in [`EnchantmentRegistry`]
//! by numeric id and name (`minecraft:`-free vanilla registry keys, matching
//! `Enchantment.enchantmentsList`), with mod-extensible registration via
//! [`EnchantmentRegistry::register`].

use mc_core::JavaRandom;
use mc_core::registry::{NamespacedRegistry, RegistryError};

use crate::item::{ItemRegistry, ItemStack, VanillaItem};

/// Book item id (`Items.book`).
const ITEM_BOOK: u16 = 340;
/// Enchanted book item id (`Items.enchanted_book`).
const ITEM_ENCHANTED_BOOK: u16 = 403;
/// Shears item id (`Items.shears`).
const ITEM_SHEARS: u16 = 359;

/// `EnumEnchantmentType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnchantmentType {
    All,
    Armor,
    ArmorFeet,
    ArmorLegs,
    ArmorTorso,
    ArmorHead,
    Weapon,
    Digger,
    FishingRod,
    Breakable,
    Bow,
}

impl EnchantmentType {
    /// `EnumEnchantmentType.canEnchantItem(Item)`.
    #[must_use]
    pub fn can_enchant_item(self, item: &VanillaItem, items: &ItemRegistry) -> bool {
        match self {
            Self::All => true,
            Self::Breakable => item.damageable,
            Self::Armor => item.armor_type.is_some(),
            Self::ArmorHead => item.armor_type == Some(0),
            Self::ArmorTorso => item.armor_type == Some(1),
            Self::ArmorLegs => item.armor_type == Some(2),
            Self::ArmorFeet => item.armor_type == Some(3),
            Self::Weapon => item.class == "ItemSword",
            Self::Digger => items.tool(item.id).is_some(),
            Self::Bow => item.class == "ItemBow",
            Self::FishingRod => item.class == "ItemFishingRod",
        }
    }
}

/// How `getMinEnchantability(level)` and `getMaxEnchantability(level)` are
/// computed for an enchantment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnchantabilityCurve {
    /// `base + (level - 1) * step`, max = `min + span`.
    Linear { base: i32, step: i32, span: i32 },
    /// `base + (level - 1) * step`, max = `super.getMinEnchantability(level) + 50`
    /// (`1 + level * 10 + 50`), matching `EnchantmentDurability`, `Digging`,
    /// `Knockback`, `FireAspect`, `LootBonus`, `FishingSpeed`, `Thorns`.
    LinearSuperMax50 { base: i32, step: i32 },
    /// Fixed `min`, max = `super.getMinEnchantability(level) + 50`.
    FixedSuperMax50 { min: i32 },
    /// Fixed `min` and `max` (`AquaAffinity`, `Flame`, `Infinity`).
    Fixed { min: i32, max: i32 },
}

impl EnchantabilityCurve {
    #[must_use]
    pub const fn min(self, level: i32) -> i32 {
        match self {
            Self::Linear { base, step, .. } | Self::LinearSuperMax50 { base, step } => {
                base + (level - 1) * step
            }
            Self::FixedSuperMax50 { min } | Self::Fixed { min, .. } => min,
        }
    }

    #[must_use]
    pub const fn max(self, level: i32) -> i32 {
        match self {
            Self::Linear { span, .. } => self.min(level) + span,
            Self::LinearSuperMax50 { .. } | Self::FixedSuperMax50 { .. } => (1 + level * 10) + 50,
            Self::Fixed { max, .. } => max,
        }
    }
}

/// Compatibility group for `canApplyTogether`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompatGroup {
    None,
    /// `EnchantmentProtection`: mutually exclusive except with Feather Falling (`protectionType == 2`).
    Protection { protection_type: u8 },
    /// `EnchantmentDamage`: mutually exclusive with all other damage enchantments.
    Damage,
    /// `EnchantmentUntouching` (Silk Touch): incompatible with `LootBonus` (Fortune/Looting/Luck).
    SilkTouch,
    /// `EnchantmentLootBonus` (Looting, Fortune, Luck of the Sea): incompatible with Silk Touch.
    LootBonus,
}

/// Extra item-applicability override beyond `EnumEnchantmentType.canEnchantItem`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanApplyExtra {
    None,
    /// `EnchantmentDamage`: also applies to `ItemAxe`.
    Axe,
    /// `EnchantmentDigging` / `EnchantmentUntouching`: also applies to `Items.shears`.
    Shears,
    /// `EnchantmentThorns`: also applies to any `ItemArmor`.
    AnyArmor,
    /// `EnchantmentDurability`: also applies if `stack.isItemStackDamageable()`.
    StackDamageable,
}

/// One registered enchantment (`net.minecraft.enchantment.Enchantment`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VanillaEnchantment {
    /// Numeric `effectId` (0..=255 in vanilla).
    pub id: u8,
    /// Registry name (e.g. `"protection"`).
    pub registry_name: &'static str,
    /// `getName()` (`"enchantment.protect.all"`, etc.).
    pub translation_key: &'static str,
    /// `getWeight()`.
    pub weight: i32,
    /// `getMinLevel()` (always 1 in vanilla).
    pub min_level: i32,
    /// `getMaxLevel()`.
    pub max_level: i32,
    /// `type` (`EnumEnchantmentType`).
    pub enchant_type: EnchantmentType,
    /// Enchantability min/max curve.
    pub curve: EnchantabilityCurve,
    /// Mutual exclusion group.
    pub compat: CompatGroup,
    /// `canApply(ItemStack)` extra check.
    pub can_apply_extra: CanApplyExtra,
}

impl VanillaEnchantment {
    /// `getMinEnchantability(level)`.
    #[must_use]
    pub const fn min_enchantability(&self, level: i32) -> i32 {
        self.curve.min(level)
    }

    /// `getMaxEnchantability(level)`.
    #[must_use]
    pub const fn max_enchantability(&self, level: i32) -> i32 {
        self.curve.max(level)
    }

    /// `canApply(ItemStack)`.
    #[must_use]
    pub fn can_apply(&self, stack: &ItemStack, items: &ItemRegistry) -> bool {
        let Some(item) = items.get(i32::from(stack.item)) else {
            return false;
        };
        let extra = match self.can_apply_extra {
            CanApplyExtra::None => false,
            CanApplyExtra::Axe => item.class == "ItemAxe",
            CanApplyExtra::Shears => item.id == ITEM_SHEARS,
            CanApplyExtra::AnyArmor => item.armor_type.is_some(),
            CanApplyExtra::StackDamageable => stack.is_damageable(items),
        };
        extra || self.enchant_type.can_enchant_item(item, items)
    }

    /// `canApplyTogether(Enchantment)`.
    #[must_use]
    pub fn can_apply_together(&self, other: &Self) -> bool {
        if self.id == other.id {
            return false;
        }
        match (self.compat, other.compat) {
            (
                CompatGroup::Protection { protection_type: a },
                CompatGroup::Protection { protection_type: b },
            ) => a != b && (a == 2 || b == 2),
            (CompatGroup::Damage, CompatGroup::Damage)
            | (CompatGroup::LootBonus, CompatGroup::SilkTouch) => false,
            (CompatGroup::SilkTouch, _) => other.id != 35,
            _ => true,
        }
    }
}

/// All 24 vanilla 1.7.10 enchantments, in `effectId` order.
pub const VANILLA_ENCHANTMENTS: &[VanillaEnchantment] = &[
    VanillaEnchantment {
        id: 0,
        registry_name: "protection",
        translation_key: "enchantment.protect.all",
        weight: 10,
        min_level: 1,
        max_level: 4,
        enchant_type: EnchantmentType::Armor,
        curve: EnchantabilityCurve::Linear { base: 1, step: 11, span: 20 },
        compat: CompatGroup::Protection { protection_type: 0 },
        can_apply_extra: CanApplyExtra::None,
    },
    VanillaEnchantment {
        id: 1,
        registry_name: "fire_protection",
        translation_key: "enchantment.protect.fire",
        weight: 5,
        min_level: 1,
        max_level: 4,
        enchant_type: EnchantmentType::Armor,
        curve: EnchantabilityCurve::Linear { base: 10, step: 8, span: 12 },
        compat: CompatGroup::Protection { protection_type: 1 },
        can_apply_extra: CanApplyExtra::None,
    },
    VanillaEnchantment {
        id: 2,
        registry_name: "feather_falling",
        translation_key: "enchantment.protect.fall",
        weight: 5,
        min_level: 1,
        max_level: 4,
        enchant_type: EnchantmentType::ArmorFeet,
        curve: EnchantabilityCurve::Linear { base: 5, step: 6, span: 10 },
        compat: CompatGroup::Protection { protection_type: 2 },
        can_apply_extra: CanApplyExtra::None,
    },
    VanillaEnchantment {
        id: 3,
        registry_name: "blast_protection",
        translation_key: "enchantment.protect.explosion",
        weight: 2,
        min_level: 1,
        max_level: 4,
        enchant_type: EnchantmentType::Armor,
        curve: EnchantabilityCurve::Linear { base: 5, step: 8, span: 12 },
        compat: CompatGroup::Protection { protection_type: 3 },
        can_apply_extra: CanApplyExtra::None,
    },
    VanillaEnchantment {
        id: 4,
        registry_name: "projectile_protection",
        translation_key: "enchantment.protect.projectile",
        weight: 5,
        min_level: 1,
        max_level: 4,
        enchant_type: EnchantmentType::Armor,
        curve: EnchantabilityCurve::Linear { base: 3, step: 6, span: 15 },
        compat: CompatGroup::Protection { protection_type: 4 },
        can_apply_extra: CanApplyExtra::None,
    },
    VanillaEnchantment {
        id: 5,
        registry_name: "respiration",
        translation_key: "enchantment.oxygen",
        weight: 2,
        min_level: 1,
        max_level: 3,
        enchant_type: EnchantmentType::ArmorHead,
        curve: EnchantabilityCurve::Linear { base: 10, step: 10, span: 30 },
        compat: CompatGroup::None,
        can_apply_extra: CanApplyExtra::None,
    },
    VanillaEnchantment {
        id: 6,
        registry_name: "aqua_affinity",
        translation_key: "enchantment.waterWorker",
        weight: 2,
        min_level: 1,
        max_level: 1,
        enchant_type: EnchantmentType::ArmorHead,
        curve: EnchantabilityCurve::Fixed { min: 1, max: 41 },
        compat: CompatGroup::None,
        can_apply_extra: CanApplyExtra::None,
    },
    VanillaEnchantment {
        id: 7,
        registry_name: "thorns",
        translation_key: "enchantment.thorns",
        weight: 1,
        min_level: 1,
        max_level: 3,
        enchant_type: EnchantmentType::ArmorTorso,
        curve: EnchantabilityCurve::LinearSuperMax50 { base: 10, step: 20 },
        compat: CompatGroup::None,
        can_apply_extra: CanApplyExtra::AnyArmor,
    },
    VanillaEnchantment {
        id: 16,
        registry_name: "sharpness",
        translation_key: "enchantment.damage.all",
        weight: 10,
        min_level: 1,
        max_level: 5,
        enchant_type: EnchantmentType::Weapon,
        curve: EnchantabilityCurve::Linear { base: 1, step: 11, span: 20 },
        compat: CompatGroup::Damage,
        can_apply_extra: CanApplyExtra::Axe,
    },
    VanillaEnchantment {
        id: 17,
        registry_name: "smite",
        translation_key: "enchantment.damage.undead",
        weight: 5,
        min_level: 1,
        max_level: 5,
        enchant_type: EnchantmentType::Weapon,
        curve: EnchantabilityCurve::Linear { base: 5, step: 8, span: 20 },
        compat: CompatGroup::Damage,
        can_apply_extra: CanApplyExtra::Axe,
    },
    VanillaEnchantment {
        id: 18,
        registry_name: "bane_of_arthropods",
        translation_key: "enchantment.damage.arthropods",
        weight: 5,
        min_level: 1,
        max_level: 5,
        enchant_type: EnchantmentType::Weapon,
        curve: EnchantabilityCurve::Linear { base: 5, step: 8, span: 20 },
        compat: CompatGroup::Damage,
        can_apply_extra: CanApplyExtra::Axe,
    },
    VanillaEnchantment {
        id: 19,
        registry_name: "knockback",
        translation_key: "enchantment.knockback",
        weight: 5,
        min_level: 1,
        max_level: 2,
        enchant_type: EnchantmentType::Weapon,
        curve: EnchantabilityCurve::LinearSuperMax50 { base: 5, step: 20 },
        compat: CompatGroup::None,
        can_apply_extra: CanApplyExtra::None,
    },
    VanillaEnchantment {
        id: 20,
        registry_name: "fire_aspect",
        translation_key: "enchantment.fire",
        weight: 2,
        min_level: 1,
        max_level: 2,
        enchant_type: EnchantmentType::Weapon,
        curve: EnchantabilityCurve::LinearSuperMax50 { base: 10, step: 20 },
        compat: CompatGroup::None,
        can_apply_extra: CanApplyExtra::None,
    },
    VanillaEnchantment {
        id: 21,
        registry_name: "looting",
        translation_key: "enchantment.lootBonus",
        weight: 2,
        min_level: 1,
        max_level: 3,
        enchant_type: EnchantmentType::Weapon,
        curve: EnchantabilityCurve::LinearSuperMax50 { base: 15, step: 9 },
        compat: CompatGroup::LootBonus,
        can_apply_extra: CanApplyExtra::None,
    },
    VanillaEnchantment {
        id: 32,
        registry_name: "efficiency",
        translation_key: "enchantment.digging",
        weight: 10,
        min_level: 1,
        max_level: 5,
        enchant_type: EnchantmentType::Digger,
        curve: EnchantabilityCurve::LinearSuperMax50 { base: 1, step: 10 },
        compat: CompatGroup::None,
        can_apply_extra: CanApplyExtra::Shears,
    },
    VanillaEnchantment {
        id: 33,
        registry_name: "silk_touch",
        translation_key: "enchantment.untouching",
        weight: 1,
        min_level: 1,
        max_level: 1,
        enchant_type: EnchantmentType::Digger,
        curve: EnchantabilityCurve::FixedSuperMax50 { min: 15 },
        compat: CompatGroup::SilkTouch,
        can_apply_extra: CanApplyExtra::Shears,
    },
    VanillaEnchantment {
        id: 34,
        registry_name: "unbreaking",
        translation_key: "enchantment.durability",
        weight: 5,
        min_level: 1,
        max_level: 3,
        enchant_type: EnchantmentType::Breakable,
        curve: EnchantabilityCurve::LinearSuperMax50 { base: 5, step: 8 },
        compat: CompatGroup::None,
        can_apply_extra: CanApplyExtra::StackDamageable,
    },
    VanillaEnchantment {
        id: 35,
        registry_name: "fortune",
        translation_key: "enchantment.lootBonusDigger",
        weight: 2,
        min_level: 1,
        max_level: 3,
        enchant_type: EnchantmentType::Digger,
        curve: EnchantabilityCurve::LinearSuperMax50 { base: 15, step: 9 },
        compat: CompatGroup::LootBonus,
        can_apply_extra: CanApplyExtra::None,
    },
    VanillaEnchantment {
        id: 48,
        registry_name: "power",
        translation_key: "enchantment.arrowDamage",
        weight: 10,
        min_level: 1,
        max_level: 5,
        enchant_type: EnchantmentType::Bow,
        curve: EnchantabilityCurve::Linear { base: 1, step: 10, span: 15 },
        compat: CompatGroup::None,
        can_apply_extra: CanApplyExtra::None,
    },
    VanillaEnchantment {
        id: 49,
        registry_name: "punch",
        translation_key: "enchantment.arrowKnockback",
        weight: 2,
        min_level: 1,
        max_level: 2,
        enchant_type: EnchantmentType::Bow,
        curve: EnchantabilityCurve::Linear { base: 12, step: 20, span: 25 },
        compat: CompatGroup::None,
        can_apply_extra: CanApplyExtra::None,
    },
    VanillaEnchantment {
        id: 50,
        registry_name: "flame",
        translation_key: "enchantment.arrowFire",
        weight: 2,
        min_level: 1,
        max_level: 1,
        enchant_type: EnchantmentType::Bow,
        curve: EnchantabilityCurve::Fixed { min: 20, max: 50 },
        compat: CompatGroup::None,
        can_apply_extra: CanApplyExtra::None,
    },
    VanillaEnchantment {
        id: 51,
        registry_name: "infinity",
        translation_key: "enchantment.arrowInfinite",
        weight: 1,
        min_level: 1,
        max_level: 1,
        enchant_type: EnchantmentType::Bow,
        curve: EnchantabilityCurve::Fixed { min: 20, max: 50 },
        compat: CompatGroup::None,
        can_apply_extra: CanApplyExtra::None,
    },
    VanillaEnchantment {
        id: 61,
        registry_name: "luck_of_the_sea",
        translation_key: "enchantment.lootBonusFishing",
        weight: 2,
        min_level: 1,
        max_level: 3,
        enchant_type: EnchantmentType::FishingRod,
        curve: EnchantabilityCurve::LinearSuperMax50 { base: 15, step: 9 },
        compat: CompatGroup::LootBonus,
        can_apply_extra: CanApplyExtra::None,
    },
    VanillaEnchantment {
        id: 62,
        registry_name: "lure",
        translation_key: "enchantment.fishingSpeed",
        weight: 2,
        min_level: 1,
        max_level: 3,
        enchant_type: EnchantmentType::FishingRod,
        curve: EnchantabilityCurve::LinearSuperMax50 { base: 15, step: 9 },
        compat: CompatGroup::None,
        can_apply_extra: CanApplyExtra::None,
    },
];

/// Dynamic registry of enchantments (`Enchantment.enchantmentsList`).
#[derive(Debug, Clone, Default)]
pub struct EnchantmentRegistry {
    registry: NamespacedRegistry<VanillaEnchantment>,
}

impl EnchantmentRegistry {
    /// An empty registry.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// All 24 vanilla 1.7.10 enchantments.
    #[must_use]
    pub fn vanilla() -> Self {
        let mut reg = Self::empty();
        for ench in VANILLA_ENCHANTMENTS {
            reg.register(ench.clone())
                .expect("vanilla enchantment table is consistent");
        }
        reg
    }

    /// Registers an enchantment at `ench.id`.
    pub fn register(&mut self, ench: VanillaEnchantment) -> Result<(), RegistryError> {
        let name = ench.registry_name;
        self.registry.register(u32::from(ench.id), name, ench)
    }

    /// `Enchantment.enchantmentsList[id]`.
    #[must_use]
    pub fn get(&self, id: u8) -> Option<&VanillaEnchantment> {
        self.registry.get_exact(u32::from(id))
    }

    /// Every registered enchantment in id order (`0..=255`).
    pub fn iter(&self) -> impl Iterator<Item = &VanillaEnchantment> {
        (0..=255u8).filter_map(|id| self.get(id))
    }
}

/// One chosen enchantment + level (`net.minecraft.enchantment.EnchantmentData`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnchantmentData {
    pub id: u8,
    pub level: i32,
    pub weight: i32,
}

/// Minimal `java.util.HashMap<Integer, V>` replica preserving exact bucket
/// iteration order for `WeightedRandom.getRandomItem(rand, map.values())`.
struct JavaIntHashMap<V> {
    buckets: Vec<Vec<(i32, V)>>,
    len: usize,
    threshold: usize,
}

impl<V> JavaIntHashMap<V> {
    fn new() -> Self {
        Self {
            buckets: (0..16).map(|_| Vec::new()).collect(),
            len: 0,
            threshold: 12,
        }
    }

    fn hash_key(k: i32) -> usize {
        let h = k as u32;
        (h ^ (h >> 16)) as usize
    }

    fn put(&mut self, key: i32, value: V) {
        let idx = Self::hash_key(key) & (self.buckets.len() - 1);
        for (k, v) in &mut self.buckets[idx] {
            if *k == key {
                *v = value;
                return;
            }
        }
        self.buckets[idx].push((key, value));
        self.len += 1;
        if self.len > self.threshold {
            self.resize();
        }
    }

    fn resize(&mut self) {
        let old_cap = self.buckets.len();
        let new_cap = old_cap * 2;
        let mut new_buckets: Vec<Vec<(i32, V)>> = (0..new_cap).map(|_| Vec::new()).collect();
        for bucket in self.buckets.drain(..) {
            for (k, v) in bucket {
                let idx = Self::hash_key(k) & (new_cap - 1);
                new_buckets[idx].push((k, v));
            }
        }
        self.buckets = new_buckets;
        self.threshold = (new_cap * 3) / 4;
    }

    fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn values_vec(&self) -> Vec<V>
    where
        V: Copy,
    {
        self.buckets
            .iter()
            .flat_map(|b| b.iter().map(|(_, v)| *v))
            .collect()
    }

    fn retain(&mut self, mut pred: impl FnMut(i32, &V) -> bool) {
        for bucket in &mut self.buckets {
            let before = bucket.len();
            bucket.retain(|(k, v)| pred(*k, v));
            self.len -= before - bucket.len();
        }
    }
}

/// `WeightedRandom.getRandomItem(rand, collection)`.
#[must_use]
pub fn weighted_random_item(
    rand: &mut JavaRandom,
    items: &[EnchantmentData],
) -> Option<EnchantmentData> {
    let total: i32 = items.iter().map(|e| e.weight).sum();
    if total <= 0 {
        return None;
    }
    let mut r = rand.next_int_bounded(total);
    for &item in items {
        r -= item.weight;
        if r < 0 {
            return Some(item);
        }
    }
    None
}

/// `EnchantmentHelper.calcItemStackEnchantability(rand, slot, bookshelves, stack)`.
#[must_use]
pub fn calc_item_stack_enchantability(
    rand: &mut JavaRandom,
    slot: usize,
    bookshelves: i32,
    stack: &ItemStack,
    items: &ItemRegistry,
) -> i32 {
    let enchantability = items
        .get(i32::from(stack.item))
        .map_or(0, |i| i.enchantability);
    if enchantability <= 0 {
        return 0;
    }
    let shelves = bookshelves.min(15);
    let base = rand.next_int_bounded(8)
        + 1
        + (shelves >> 1)
        + rand.next_int_bounded(shelves + 1);
    match slot {
        0 => (base / 3).max(1),
        1 => base * 2 / 3 + 1,
        _ => base.max(shelves * 2),
    }
}

/// `EnchantmentHelper.mapEnchantmentData(level, stack)`.
fn map_enchantment_data(
    level: i32,
    stack: &ItemStack,
    items: &ItemRegistry,
    enchants: &EnchantmentRegistry,
) -> JavaIntHashMap<EnchantmentData> {
    let mut map = JavaIntHashMap::new();
    let Some(item) = items.get(i32::from(stack.item)) else {
        return map;
    };
    let is_book = item.id == ITEM_BOOK;
    for ench in enchants.iter() {
        if ench.enchant_type.can_enchant_item(item, items) || is_book {
            for lvl in ench.min_level..=ench.max_level {
                if level >= ench.min_enchantability(lvl) && level <= ench.max_enchantability(lvl) {
                    map.put(
                        i32::from(ench.id),
                        EnchantmentData {
                            id: ench.id,
                            level: lvl,
                            weight: ench.weight,
                        },
                    );
                }
            }
        }
    }
    map
}

/// `EnchantmentHelper.buildEnchantmentList(rand, stack, level)`.
#[must_use]
pub fn build_enchantment_list(
    rand: &mut JavaRandom,
    stack: &ItemStack,
    level: i32,
    items: &ItemRegistry,
    enchants: &EnchantmentRegistry,
) -> Option<Vec<EnchantmentData>> {
    let enchantability = items
        .get(i32::from(stack.item))
        .map_or(0, |i| i.enchantability);
    if enchantability <= 0 {
        return None;
    }
    let mut e = enchantability / 2;
    e = 1 + rand.next_int_bounded((e >> 1) + 1) + rand.next_int_bounded((e >> 1) + 1);
    let k = e + level;
    let f = (rand.next_float() + rand.next_float() - 1.0_f32) * 0.15_f32;
    let modified = ((k as f32 * (1.0_f32 + f) + 0.5_f32) as i32).max(1);

    let mut map = map_enchantment_data(modified, stack, items, enchants);
    if map.is_empty() {
        return None;
    }
    let first = weighted_random_item(rand, &map.values_vec())?;
    let mut list = vec![first];

    let mut prob = modified;
    while rand.next_int_bounded(50) <= prob {
        map.retain(|cand_id, _| {
            let Some(cand) = enchants.get(cand_id as u8) else {
                return false;
            };
            list.iter().all(|chosen| {
                enchants
                    .get(chosen.id)
                    .is_some_and(|c| c.can_apply_together(cand))
            })
        });
        if !map.is_empty() {
            if let Some(next) = weighted_random_item(rand, &map.values_vec()) {
                list.push(next);
            }
        }
        prob >>= 1;
    }

    Some(list)
}

/// `EnchantmentHelper.addRandomEnchantment(rand, stack, level)`.
pub fn add_random_enchantment(
    rand: &mut JavaRandom,
    stack: &mut ItemStack,
    level: i32,
    items: &ItemRegistry,
    enchants: &EnchantmentRegistry,
) {
    let list = build_enchantment_list(rand, stack, level, items, enchants);
    let is_book = stack.item == ITEM_BOOK;
    if is_book {
        stack.item = ITEM_ENCHANTED_BOOK;
    }
    if let Some(list) = list {
        for data in list {
            if is_book {
                stack.add_stored_enchantment(i16::from(data.id), data.level);
            } else {
                stack.add_enchantment(i16::from(data.id), data.level);
            }
        }
    }
}
