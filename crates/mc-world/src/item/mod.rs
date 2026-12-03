//! Items: the item registry (`Item.itemRegistry`, item forms of blocks
//! included) and [`ItemStack`].
//!
//! The vanilla table is extracted from the Java objects by
//! `tools/golden-java/McWorldItems.java`. Mods add items with
//! [`ItemRegistry::register`]; nothing matches on closed item enums.

pub mod stack;
#[rustfmt::skip]
pub mod vanilla;

use mc_core::registry::{NamespacedRegistry, RegistryError};

pub use stack::ItemStack;

/// One registered item as extracted from the Java objects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VanillaItem {
    /// Numeric id.
    pub id: u16,
    /// Registry name (`minecraft:stone`).
    pub name: &'static str,
    /// `getUnlocalizedName()`.
    pub unlocalized: &'static str,
    /// `getItemStackDisplayName(new ItemStack(item))` (`en_US`).
    pub display_name: &'static str,
    /// Java class (`ItemSword`): which behaviour implementation applies.
    pub class: &'static str,
    /// `getItemStackLimit()`.
    pub max_stack_size: i32,
    /// `getMaxDurability()` (`maxDamage`).
    pub max_damage: i32,
    /// `getHasSubtypes()`.
    pub has_subtypes: bool,
    /// `isDamageable()`: `maxDamage > 0 && !hasSubtypes`.
    pub damageable: bool,
    /// `getShareTag()`: the stack's tag is sent to clients.
    pub share_tag: bool,
    /// `getMaxItemUseDuration(stack)` for a plain stack (32 for food,
    /// 72000 for bows and swords, 0 for most items).
    pub max_use_duration: i32,
    /// For an `ItemBlock`, the block it places.
    pub block: Option<u16>,
    /// For an `ItemArmor`, `armorType` (0 = helmet .. 3 = boots).
    pub armor_type: Option<u8>,
    /// `getContainerItem()` (what stays in the crafting grid).
    pub container_item: Option<u16>,
    /// `getItemEnchantability()` (0 when not enchantable).
    pub enchantability: i32,
    /// Behaviour hooks the Java class overrides (`onItemUse`, ...).
    pub overrides: &'static [&'static str],
}

impl VanillaItem {
    /// Whether the Java class overrides `hook`.
    #[must_use]
    pub fn overrides(&self, hook: &str) -> bool {
        self.overrides.contains(&hook)
    }
}

/// `Item.ToolMaterial` of an `ItemTool` (pickaxes, axes, shovels).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToolMaterial {
    /// `getHarvestLevel()` (0 wood and gold .. 3 diamond).
    pub harvest_level: i32,
    /// `efficiencyOnProperMaterial`.
    pub efficiency: f32,
}

/// The item registry (`RegistryNamespaced`: unknown ids resolve to nothing).
#[derive(Debug, Clone, Default)]
pub struct ItemRegistry {
    registry: NamespacedRegistry<VanillaItem>,
    tools: rustc_hash::FxHashMap<u16, ToolMaterial>,
    armor: rustc_hash::FxHashMap<u16, i32>,
    dyeable_armor: rustc_hash::FxHashSet<u16>,
    attack_damage: rustc_hash::FxHashMap<u16, f64>,
}

impl ItemRegistry {
    /// An empty registry.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// `Item.registerItems()`: every vanilla item.
    #[must_use]
    pub fn vanilla() -> Self {
        let mut reg = Self::empty();
        for item in vanilla::ITEMS {
            reg.register(item.clone())
                .expect("the extracted vanilla table is consistent");
        }
        for &(id, harvest_level, efficiency) in vanilla::ITEM_TOOLS {
            reg.register_tool(id, ToolMaterial { harvest_level, efficiency });
        }
        for &(id, points) in vanilla::ITEM_ARMOR {
            reg.register_armor(id, points);
        }
        for &id in vanilla::DYEABLE_ARMOR {
            reg.register_dyeable_armor(id);
        }
        for &(id, dmg) in vanilla::ITEM_ATTACK_DAMAGE {
            reg.register_attack_damage(id, dmg);
        }
        reg
    }

    /// Registers an item at `item.id` (vanilla or mod).
    pub fn register(&mut self, item: VanillaItem) -> Result<(), RegistryError> {
        let name = item.name;
        self.registry.register(u32::from(item.id), name, item)
    }

    /// Gives item `id` (an `ItemTool`) its tool material.
    pub fn register_tool(&mut self, id: u16, material: ToolMaterial) {
        self.tools.insert(id, material);
    }

    /// Gives item `id` (an `ItemArmor`) its `damageReduceAmount`.
    pub fn register_armor(&mut self, id: u16, points: i32) {
        self.armor.insert(id, points);
    }

    /// Marks `id` as dyeable cloth/leather armor (`ArmorMaterial.CLOTH`).
    pub fn register_dyeable_armor(&mut self, id: u16) {
        self.dyeable_armor.insert(id);
    }

    /// Whether `id` is dyeable leather armor (`ArmorMaterial.CLOTH`).
    #[must_use]
    pub fn is_dyeable_armor(&self, id: u16) -> bool {
        self.dyeable_armor.contains(&id)
    }

    /// Gives item `id` its `SharedMonsterAttributes.attackDamage` modifier.
    pub fn register_attack_damage(&mut self, id: u16, damage: f64) {
        self.attack_damage.insert(id, damage);
    }

    /// `SharedMonsterAttributes.attackDamage` modifier of `id` (0 if none).
    #[must_use]
    pub fn attack_damage(&self, id: u16) -> f64 {
        self.attack_damage.get(&id).copied().unwrap_or(0.0)
    }

    /// `ItemArmor.damageReduceAmount` (`None` for other items).
    #[must_use]
    pub fn armor_points(&self, id: u16) -> Option<i32> {
        self.armor.get(&id).copied()
    }

    /// The tool material of an `ItemTool`.
    #[must_use]
    pub fn tool(&self, id: u16) -> Option<ToolMaterial> {
        self.tools.get(&id).copied()
    }

    /// `Item.getItemById(id)`; `None` for an unregistered (or negative) id.
    #[must_use]
    pub fn get(&self, id: i32) -> Option<&VanillaItem> {
        u32::try_from(id)
            .ok()
            .and_then(|id| self.registry.get_exact(id))
    }

    /// The id registered under `name` (`minecraft:` is implied).
    #[must_use]
    pub fn id_of(&self, name: &str) -> Option<u16> {
        self.registry
            .id_of(name)
            .and_then(|id| u16::try_from(id).ok())
    }

    /// Every registered item, by id.
    pub fn iter(&self) -> impl Iterator<Item = &VanillaItem> {
        self.registry.iter().map(|(_, _, item)| item)
    }

    /// Number of registered items.
    #[must_use]
    pub fn len(&self) -> usize {
        self.registry.len()
    }

    /// No items registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.registry.is_empty()
    }

    /// `Item.getIsRepairable(toRepair, repair)`: whether `material` can repair
    /// `target` in an anvil.
    #[must_use]
    pub fn is_repairable(&self, target: u16, material: u16) -> bool {
        let Some(item) = self.get(i32::from(target)) else {
            return false;
        };
        let expected = match item.class {
            "ItemSword" | "ItemPickaxe" | "ItemAxe" | "ItemSpade" => {
                if item.name.starts_with("minecraft:wooden_") {
                    Some(5) // minecraft:planks
                } else if item.name.starts_with("minecraft:stone_") {
                    Some(4) // minecraft:cobblestone
                } else if item.name.starts_with("minecraft:iron_") {
                    Some(265) // minecraft:iron_ingot
                } else if item.name.starts_with("minecraft:golden_") {
                    Some(266) // minecraft:gold_ingot
                } else if item.name.starts_with("minecraft:diamond_") {
                    Some(264) // minecraft:diamond
                } else {
                    None
                }
            }
            "ItemArmor" => {
                if item.name.starts_with("minecraft:leather_") {
                    Some(334) // minecraft:leather
                } else if item.name.starts_with("minecraft:chainmail_")
                    || item.name.starts_with("minecraft:iron_")
                {
                    Some(265) // minecraft:iron_ingot
                } else if item.name.starts_with("minecraft:golden_") {
                    Some(266) // minecraft:gold_ingot
                } else if item.name.starts_with("minecraft:diamond_") {
                    Some(264) // minecraft:diamond
                } else {
                    None
                }
            }
            _ => None,
        };
        expected == Some(material)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vanilla_table() {
        let items = ItemRegistry::vanilla();
        assert_eq!(items.len(), 315);
        let stone = items.get(1).unwrap();
        assert_eq!((stone.name, stone.block), ("minecraft:stone", Some(1)));
        assert!(items.get(26).is_none(), "the bed block has no item form");
        assert!(items.get(0).is_none(), "air has no item");
        assert!(items.get(-1).is_none());
        let sword = items.get(276).unwrap();
        assert_eq!(
            (sword.max_stack_size, sword.max_damage, sword.damageable),
            (1, 1561, true)
        );
        assert_eq!(items.get(298).unwrap().armor_type, Some(0));
        assert_eq!(items.id_of("diamond_sword"), Some(276));
        assert_eq!(
            items.get(326).unwrap().container_item,
            Some(325),
            "water bucket leaves a bucket"
        );
    }
}
