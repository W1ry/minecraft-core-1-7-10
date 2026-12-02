//! Furnace smelting recipes (`FurnaceRecipes`) and fuel burn times
//! (`TileEntityFurnace.getItemBurnTime`).
//!
//! The vanilla smelting table and fuel burn times in
//! [`super::furnace_vanilla`] are extracted from the real Java classes by
//! `tools/golden-java/McWorldFurnaceRecipes.java`. Mods can add recipes with
//! [`FurnaceRecipes::add_recipe`] and fuels with [`FurnaceRecipes::add_fuel`].

use crate::block::BlockRegistry;
use crate::item::{ItemRegistry, ItemStack};

use super::furnace_vanilla::{SMELTING_RECIPES, VANILLA_BURN_TIMES};
use super::{Ingredient, RecipeOutput};

/// One static vanilla smelting entry from `FurnaceRecipes`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VanillaSmelting {
    /// Input ingredient (usually with `WILDCARD_DAMAGE` `32767`).
    pub input: Ingredient,
    /// Output stack.
    pub output: RecipeOutput,
    /// Experience awarded per smelted item.
    pub experience: f32,
}

/// A registered smelting recipe (vanilla or mod-added).
#[derive(Debug, Clone, PartialEq)]
pub struct SmeltingRecipe {
    /// Input ingredient.
    pub input: Ingredient,
    /// Output stack.
    pub output: ItemStack,
}

/// `FurnaceRecipes` plus mod-extensible fuel burn times.
#[derive(Debug, Clone)]
pub struct FurnaceRecipes {
    smelting: Vec<SmeltingRecipe>,
    experience: Vec<(Ingredient, f32)>,
    fuels: Vec<(u16, i32)>,
}

impl Default for FurnaceRecipes {
    fn default() -> Self {
        Self::vanilla()
    }
}

impl FurnaceRecipes {
    /// Empty smelting and fuel registry.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            smelting: Vec::new(),
            experience: Vec::new(),
            fuels: Vec::new(),
        }
    }

    /// All vanilla 1.7.10 smelting recipes and fuel burn times.
    #[must_use]
    pub fn vanilla() -> Self {
        let mut r = Self::empty();
        for entry in SMELTING_RECIPES {
            r.add_recipe(entry.input, entry.output.to_stack(), entry.experience);
        }
        r.fuels.extend_from_slice(VANILLA_BURN_TIMES);
        r
    }

    /// `FurnaceRecipes.addSmeltingRecipe`: registers a smelting recipe and
    /// associates `experience` with `output` (`item` + exact `damage`).
    pub fn add_recipe(&mut self, input: Ingredient, output: ItemStack, experience: f32) {
        let exp_key = Ingredient {
            item: output.item,
            damage: output.damage(),
        };
        self.smelting.push(SmeltingRecipe { input, output });
        self.experience.push((exp_key, experience));
    }

    /// Registers a fuel item burn duration in ticks.
    pub fn add_fuel(&mut self, item_id: u16, burn_ticks: i32) {
        if let Some(existing) = self.fuels.iter_mut().find(|(id, _)| *id == item_id) {
            existing.1 = burn_ticks;
        } else {
            self.fuels.push((item_id, burn_ticks));
        }
    }

    /// `FurnaceRecipes.getSmeltingResult(ItemStack)`.
    #[must_use]
    pub fn get_smelting_result(&self, input: &ItemStack) -> Option<ItemStack> {
        self.smelting
            .iter()
            .find(|r| r.input.matches(input))
            .map(|r| r.output.clone())
    }

    /// `FurnaceRecipes.getSmeltingExperience(ItemStack)`.
    #[must_use]
    pub fn get_smelting_experience(&self, output: &ItemStack) -> f32 {
        self.experience
            .iter()
            .find(|(key, _)| key.matches(output))
            .map_or(0.0, |(_, xp)| *xp)
    }

    /// `TileEntityFurnace.getItemBurnTime(ItemStack)`.
    ///
    /// Checks `ItemBlock` material/block rules dynamically against `blocks`
    /// (so mod blocks with `Material.wood` burn for 300 ticks), then falls
    /// back to the registered fuel table (`VANILLA_BURN_TIMES` + mod fuels).
    #[must_use]
    pub fn get_item_burn_time(
        &self,
        stack: &ItemStack,
        items: &ItemRegistry,
        blocks: &BlockRegistry,
    ) -> i32 {
        if let Some(item_def) = items.get(i32::from(stack.item))
            && let Some(block_id) = item_def.block
            && block_id != 0
            && let Some(block_def) = blocks.def(block_id)
        {
            if block_def.info.name == "minecraft:wooden_slab" {
                return 150;
            }
            if block_def.material.name == "wood" {
                return 300;
            }
            if block_def.info.name == "minecraft:coal_block" {
                return 16000;
            }
        }
        self.fuels
            .iter()
            .find(|(id, _)| *id == stack.item)
            .map_or(0, |(_, ticks)| *ticks)
    }

    /// `TileEntityFurnace.isItemFuel(ItemStack)`.
    #[must_use]
    pub fn is_item_fuel(
        &self,
        stack: &ItemStack,
        items: &ItemRegistry,
        blocks: &BlockRegistry,
    ) -> bool {
        self.get_item_burn_time(stack, items, blocks) > 0
    }
}
