//! Crafting recipes (`CraftingManager`, `ShapedRecipes`, `ShapelessRecipes`,
//! and the five vanilla special `IRecipe` classes).
//!
//! The vanilla recipe table in [`vanilla::RECIPES`] is extracted from
//! `CraftingManager.getInstance().getRecipeList()` by
//! `tools/golden-java/McWorldRecipes.java`. Mods can add recipes with
//! [`CraftingManager::add_recipe`].

pub mod furnace;
#[rustfmt::skip]
pub mod furnace_vanilla;
pub mod special;
#[rustfmt::skip]
pub mod vanilla;

pub use furnace::{FurnaceRecipes, SmeltingRecipe, VanillaSmelting};

use crate::item::{ItemRegistry, ItemStack};

/// Wildcard damage value in recipe ingredients (`Short.MAX_VALUE`).
pub const WILDCARD_DAMAGE: i32 = 32767;

/// One ingredient slot in a shaped or shapeless recipe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ingredient {
    /// Registered item id.
    pub item: u16,
    /// Required metadata/damage, or [`WILDCARD_DAMAGE`] (`32767`) for any.
    pub damage: i32,
}

impl Ingredient {
    /// Whether `stack` satisfies this ingredient.
    #[must_use]
    pub fn matches(&self, stack: &ItemStack) -> bool {
        stack.item == self.item
            && (self.damage == WILDCARD_DAMAGE || self.damage == stack.damage())
    }
}

/// Output of a static shaped or shapeless recipe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecipeOutput {
    /// Registered item id.
    pub item: u16,
    /// Stack size produced.
    pub count: i32,
    /// Metadata/damage value.
    pub damage: i32,
}

impl RecipeOutput {
    /// Converts this output into a fresh [`ItemStack`].
    #[must_use]
    pub fn to_stack(&self) -> ItemStack {
        ItemStack::new(self.item, self.count, self.damage)
    }
}

/// A static vanilla recipe entry from [`vanilla::RECIPES`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VanillaRecipe {
    /// `ShapedRecipes`.
    Shaped {
        width: usize,
        height: usize,
        ingredients: &'static [Option<Ingredient>],
        output: RecipeOutput,
        copy_tag: bool,
    },
    /// `ShapelessRecipes`.
    Shapeless {
        ingredients: &'static [Ingredient],
        output: RecipeOutput,
    },
    /// `RecipesArmorDyes`.
    ArmorDyes,
    /// `RecipeFireworks`.
    Fireworks,
    /// `RecipesMapCloning`.
    MapCloning,
    /// `RecipesMapExtending`.
    MapExtending,
    /// `RecipeBookCloning`.
    BookCloning,
}

/// `InventoryCrafting`: a `width x height` crafting matrix (2x2 in the
/// player inventory, 3x3 in a crafting table).
#[derive(Debug, Clone, PartialEq)]
pub struct CraftingGrid {
    width: usize,
    height: usize,
    slots: Vec<Option<ItemStack>>,
}

impl CraftingGrid {
    /// Creates an empty `width x height` crafting grid.
    #[must_use]
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            slots: vec![None; width * height],
        }
    }

    /// Grid width.
    #[must_use]
    pub fn width(&self) -> usize {
        self.width
    }

    /// Grid height.
    #[must_use]
    pub fn height(&self) -> usize {
        self.height
    }

    /// Number of slots (`width * height`).
    #[must_use]
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Whether the grid has no slots.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// `getStackInSlot(index)`.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<&ItemStack> {
        self.slots.get(index)?.as_ref()
    }

    /// Sets slot `index`.
    pub fn set(&mut self, index: usize, stack: Option<ItemStack>) {
        if let Some(slot) = self.slots.get_mut(index) {
            *slot = stack;
        }
    }

    /// `getStackInRowAndColumn(col, row)`: returns `None` if `col >= width`
    /// or `row >= height`.
    #[must_use]
    pub fn get_at(&self, col: usize, row: usize) -> Option<&ItemStack> {
        if col < self.width && row < self.height {
            self.get(col + row * self.width)
        } else {
            None
        }
    }

    /// `decrStackSize(index, count)`.
    pub fn decr_stack_size(&mut self, index: usize, count: i32) -> Option<ItemStack> {
        let slot = self.slots.get_mut(index)?;
        let stack = slot.as_mut()?;
        if stack.size <= count {
            return slot.take();
        }
        let mut part = stack.clone();
        part.size = count;
        stack.size -= count;
        if stack.size == 0 {
            *slot = None;
        }
        Some(part)
    }

    /// Takes the stack out of `index`, leaving `None`.
    pub fn take(&mut self, index: usize) -> Option<ItemStack> {
        self.slots.get_mut(index)?.take()
    }

    /// Iterates over all slots in row-major order.
    pub fn iter(&self) -> impl Iterator<Item = Option<&ItemStack>> {
        self.slots.iter().map(Option::as_ref)
    }
}

/// World context needed by recipes that inspect world state (currently
/// `RecipesMapExtending` checking `MapData.scale < 4`).
pub struct CraftingContext<'a> {
    /// Returns the scale (`0..=4`) of `filled_map` with the given metadata,
    /// or `None` if no map data exists.
    pub map_scale: &'a dyn Fn(i32) -> Option<u8>,
}

impl std::fmt::Debug for CraftingContext<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CraftingContext").finish_non_exhaustive()
    }
}

impl Default for CraftingContext<'_> {
    fn default() -> Self {
        Self {
            map_scale: &|_| None,
        }
    }
}

/// `IRecipe`: a crafting recipe (vanilla or mod-registered).
pub trait Recipe: Send + Sync + std::fmt::Debug {
    /// Whether `grid` matches this recipe.
    fn matches(&self, grid: &CraftingGrid, items: &ItemRegistry, ctx: &CraftingContext<'_>)
    -> bool;

    /// Computes the output stack for a matching `grid`.
    fn crafting_result(&self, grid: &CraftingGrid, items: &ItemRegistry) -> Option<ItemStack>;

    /// `getRecipeSize()`.
    fn recipe_size(&self) -> usize;

    /// `getRecipeOutput()`: static output if fixed, `None` for dynamic recipes.
    fn recipe_output(&self) -> Option<ItemStack>;
}

/// `ShapedRecipes`.
#[derive(Debug, Clone)]
pub struct ShapedRecipe {
    pub width: usize,
    pub height: usize,
    pub ingredients: Vec<Option<Ingredient>>,
    pub output: RecipeOutput,
    pub copy_tag: bool,
}

impl ShapedRecipe {
    fn check_match(&self, grid: &CraftingGrid, offset_x: usize, offset_y: usize, mirror: bool) -> bool {
        for x in 0usize..3 {
            for y in 0usize..3 {
                let rx = x.checked_sub(offset_x);
                let ry = y.checked_sub(offset_y);
                let expected = match (rx, ry) {
                    (Some(rx), Some(ry)) if rx < self.width && ry < self.height => {
                        let idx = if mirror {
                            self.width - rx - 1 + ry * self.width
                        } else {
                            rx + ry * self.width
                        };
                        self.ingredients.get(idx).copied().flatten()
                    }
                    _ => None,
                };
                let actual = grid.get_at(x, y);
                match (actual, expected) {
                    (None, None) => {}
                    (Some(a), Some(e)) if e.matches(a) => {}
                    _ => return false,
                }
            }
        }
        true
    }
}

impl Recipe for ShapedRecipe {
    fn matches(
        &self,
        grid: &CraftingGrid,
        _items: &ItemRegistry,
        _ctx: &CraftingContext<'_>,
    ) -> bool {
        if self.width > 3 || self.height > 3 {
            return false;
        }
        for ox in 0..=(3 - self.width) {
            for oy in 0..=(3 - self.height) {
                if self.check_match(grid, ox, oy, true) || self.check_match(grid, ox, oy, false) {
                    return true;
                }
            }
        }
        false
    }

    fn crafting_result(&self, grid: &CraftingGrid, _items: &ItemRegistry) -> Option<ItemStack> {
        let mut out = self.output.to_stack();
        if self.copy_tag {
            for stack in grid.iter().flatten() {
                if let Some(tag) = &stack.tag {
                    out.tag = Some(tag.clone());
                }
            }
        }
        Some(out)
    }

    fn recipe_size(&self) -> usize {
        self.width * self.height
    }

    fn recipe_output(&self) -> Option<ItemStack> {
        Some(self.output.to_stack())
    }
}

/// `ShapelessRecipes`.
#[derive(Debug, Clone)]
pub struct ShapelessRecipe {
    pub ingredients: Vec<Ingredient>,
    pub output: RecipeOutput,
}

impl Recipe for ShapelessRecipe {
    fn matches(
        &self,
        grid: &CraftingGrid,
        _items: &ItemRegistry,
        _ctx: &CraftingContext<'_>,
    ) -> bool {
        let mut remaining = self.ingredients.clone();
        for y in 0..3 {
            for x in 0..3 {
                let Some(stack) = grid.get_at(x, y) else {
                    continue;
                };
                let Some(pos) = remaining.iter().position(|ing| ing.matches(stack)) else {
                    return false;
                };
                // ArrayList.remove: the rest keep their order.
                remaining.remove(pos);
            }
        }
        remaining.is_empty()
    }

    fn crafting_result(&self, _grid: &CraftingGrid, _items: &ItemRegistry) -> Option<ItemStack> {
        Some(self.output.to_stack())
    }

    fn recipe_size(&self) -> usize {
        self.ingredients.len()
    }

    fn recipe_output(&self) -> Option<ItemStack> {
        Some(self.output.to_stack())
    }
}

/// `CraftingManager`: ordered list of recipes (vanilla + mod-registered).
#[derive(Debug, Default)]
pub struct CraftingManager {
    recipes: Vec<Box<dyn Recipe>>,
}

impl CraftingManager {
    /// An empty recipe manager.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// `CraftingManager.getInstance()`: every vanilla recipe in exact
    /// registration order.
    #[must_use]
    pub fn vanilla() -> Self {
        let mut mgr = Self::empty();
        for entry in vanilla::RECIPES {
            match *entry {
                VanillaRecipe::Shaped {
                    width,
                    height,
                    ingredients,
                    output,
                    copy_tag,
                } => mgr.add_recipe(Box::new(ShapedRecipe {
                    width,
                    height,
                    ingredients: ingredients.to_vec(),
                    output,
                    copy_tag,
                })),
                VanillaRecipe::Shapeless {
                    ingredients,
                    output,
                } => mgr.add_recipe(Box::new(ShapelessRecipe {
                    ingredients: ingredients.to_vec(),
                    output,
                })),
                VanillaRecipe::ArmorDyes => mgr.add_recipe(Box::new(special::RecipesArmorDyes)),
                VanillaRecipe::Fireworks => mgr.add_recipe(Box::new(special::RecipeFireworks)),
                VanillaRecipe::MapCloning => mgr.add_recipe(Box::new(special::RecipesMapCloning)),
                VanillaRecipe::MapExtending => {
                    mgr.add_recipe(Box::new(special::RecipesMapExtending))
                }
                VanillaRecipe::BookCloning => mgr.add_recipe(Box::new(special::RecipeBookCloning)),
            }
        }
        mgr
    }

    /// Registers a recipe at the end of the list.
    pub fn add_recipe(&mut self, recipe: Box<dyn Recipe>) {
        self.recipes.push(recipe);
    }

    /// Number of registered recipes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.recipes.len()
    }

    /// Whether no recipes are registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.recipes.is_empty()
    }

    /// `findMatchingRecipe(grid, world)`: checks the two-damaged-items
    /// repair rule first, then returns the result of the first matching
    /// recipe.
    #[must_use]
    pub fn find_matching_recipe(
        &self,
        grid: &CraftingGrid,
        items: &ItemRegistry,
        ctx: &CraftingContext<'_>,
    ) -> Option<ItemStack> {
        let mut count = 0;
        let mut first: Option<&ItemStack> = None;
        let mut second: Option<&ItemStack> = None;
        for stack in grid.iter().flatten() {
            if count == 0 {
                first = Some(stack);
            } else if count == 1 {
                second = Some(stack);
            }
            count += 1;
        }

        if count == 2
            && let (Some(a), Some(b)) = (first, second)
            && a.item == b.item
            && a.size == 1
            && b.size == 1
            && let Some(item_def) = items.get(i32::from(a.item))
            && item_def.damageable
        {
            let max_dur = item_def.max_damage;
            let rem_a = max_dur - a.damage();
            let rem_b = max_dur - b.damage();
            let repaired = rem_a + rem_b + max_dur * 5 / 100;
            let damage = (max_dur - repaired).max(0);
            return Some(ItemStack::new(a.item, 1, damage));
        }

        for recipe in &self.recipes {
            if recipe.matches(grid, items, ctx) {
                return recipe.crafting_result(grid, items);
            }
        }
        None
    }
}
