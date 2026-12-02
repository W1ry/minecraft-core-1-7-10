//! The five vanilla dynamic `IRecipe` implementations:
//! `RecipesArmorDyes`, `RecipeFireworks`, `RecipesMapCloning`,
//! `RecipesMapExtending`, and `RecipeBookCloning`.

use mc_core::nbt::{NbtCompound, NbtList, Tag, tag_id};

use super::{CraftingContext, CraftingGrid, Ingredient, Recipe, RecipeOutput, ShapedRecipe, WILDCARD_DAMAGE};
use crate::item::{ItemRegistry, ItemStack};

/// `EntitySheep.fleeceColorTable`.
const FLEECE_COLOR_TABLE: [[f32; 3]; 16] = [
    [1.0, 1.0, 1.0],
    [0.85, 0.5, 0.2],
    [0.7, 0.3, 0.85],
    [0.4, 0.6, 0.85],
    [0.9, 0.9, 0.2],
    [0.5, 0.8, 0.1],
    [0.95, 0.5, 0.65],
    [0.3, 0.3, 0.3],
    [0.6, 0.6, 0.6],
    [0.3, 0.5, 0.6],
    [0.5, 0.25, 0.7],
    [0.2, 0.3, 0.7],
    [0.4, 0.3, 0.2],
    [0.4, 0.5, 0.2],
    [0.6, 0.2, 0.2],
    [0.1, 0.1, 0.1],
];

/// `ItemDye.dyeColors`.
const DYE_COLORS: [i32; 16] = [
    1_973_019,
    11_743_532,
    3_887_386,
    5_320_730,
    2_437_522,
    8_073_150,
    2_651_799,
    11_250_603,
    4_408_131,
    14_188_952,
    4_312_372,
    14_602_026,
    6_719_955,
    12_801_229,
    15_435_844,
    15_790_320,
];

fn armor_has_color(stack: &ItemStack) -> bool {
    stack
        .tag
        .as_ref()
        .and_then(|t| t.get_compound("display").ok())
        .is_some_and(|d| d.has_key_of_type("color", tag_id::INT))
}

fn armor_get_color(stack: &ItemStack) -> i32 {
    stack
        .tag
        .as_ref()
        .and_then(|t| t.get_compound("display").ok())
        .and_then(|d| {
            if d.has_key_of_type("color", tag_id::INT) {
                Some(d.get_int("color"))
            } else {
                None
            }
        })
        .unwrap_or(10_511_680)
}

fn armor_set_color(stack: &mut ItemStack, color: i32) {
    let root = stack.tag.get_or_insert_with(NbtCompound::new);
    let mut display = root
        .get_compound("display")
        .map_or_else(|_| NbtCompound::new(), Clone::clone);
    display.set_int("color", color);
    root.insert("display", Tag::Compound(display));
}

/// `RecipesArmorDyes`: dyes leather (`ArmorMaterial.CLOTH`) armor.
#[derive(Debug, Clone, Copy)]
pub struct RecipesArmorDyes;

impl Recipe for RecipesArmorDyes {
    fn matches(
        &self,
        grid: &CraftingGrid,
        items: &ItemRegistry,
        _ctx: &CraftingContext<'_>,
    ) -> bool {
        let Some(dye_id) = items.id_of("minecraft:dye") else {
            return false;
        };
        let mut has_armor = false;
        let mut has_dye = false;
        for stack in grid.iter().flatten() {
            if items.is_dyeable_armor(stack.item) {
                if has_armor {
                    return false;
                }
                has_armor = true;
            } else if stack.item == dye_id {
                has_dye = true;
            } else {
                return false;
            }
        }
        has_armor && has_dye
    }

    fn crafting_result(&self, grid: &CraftingGrid, items: &ItemRegistry) -> Option<ItemStack> {
        let dye_id = items.id_of("minecraft:dye")?;
        let mut out: Option<ItemStack> = None;
        let mut rgb = [0_i32; 3];
        let mut total_max = 0_i32;
        let mut count = 0_i32;

        for stack in grid.iter().flatten() {
            if items.is_dyeable_armor(stack.item) {
                if out.is_some() {
                    return None;
                }
                let mut copy = stack.clone();
                copy.size = 1;
                if armor_has_color(stack) {
                    let c = armor_get_color(&copy);
                    let r = ((c >> 16) & 255) as f32 / 255.0;
                    let g = ((c >> 8) & 255) as f32 / 255.0;
                    let b = (c & 255) as f32 / 255.0;
                    total_max += (r.max(g.max(b)) * 255.0) as i32;
                    rgb[0] += (r * 255.0) as i32;
                    rgb[1] += (g * 255.0) as i32;
                    rgb[2] += (b * 255.0) as i32;
                    count += 1;
                }
                out = Some(copy);
            } else if stack.item == dye_id {
                let idx = ((!stack.damage()) & 15) as usize;
                let fleece = FLEECE_COLOR_TABLE[idx];
                let r = (fleece[0] * 255.0) as i32;
                let g = (fleece[1] * 255.0) as i32;
                let b = (fleece[2] * 255.0) as i32;
                total_max += r.max(g.max(b));
                rgb[0] += r;
                rgb[1] += g;
                rgb[2] += b;
                count += 1;
            } else {
                return None;
            }
        }

        let mut armor = out?;
        if count == 0 {
            return None;
        }
        let mut r = rgb[0] / count;
        let mut g = rgb[1] / count;
        let mut b = rgb[2] / count;
        let avg_max = total_max as f32 / count as f32;
        let cur_max = r.max(g.max(b)) as f32;
        if cur_max > 0.0 {
            r = (r as f32 * avg_max / cur_max) as i32;
            g = (g as f32 * avg_max / cur_max) as i32;
            b = (b as f32 * avg_max / cur_max) as i32;
        }
        let color = (((r << 8) + g) << 8) + b;
        armor_set_color(&mut armor, color);
        Some(armor)
    }

    fn recipe_size(&self) -> usize {
        10
    }

    fn recipe_output(&self) -> Option<ItemStack> {
        None
    }
}

/// `RecipeFireworks`: firework rockets, firework stars, and fade colors.
#[derive(Debug, Clone, Copy)]
pub struct RecipeFireworks;

impl RecipeFireworks {
    fn compute_result(&self, grid: &CraftingGrid, items: &ItemRegistry) -> Option<ItemStack> {
        let gunpowder_id = items.id_of("minecraft:gunpowder")?;
        let charge_id = items.id_of("minecraft:firework_charge")?;
        let dye_id = items.id_of("minecraft:dye")?;
        let paper_id = items.id_of("minecraft:paper")?;
        let glowstone_id = items.id_of("minecraft:glowstone_dust")?;
        let diamond_id = items.id_of("minecraft:diamond")?;
        let fire_charge_id = items.id_of("minecraft:fire_charge")?;
        let feather_id = items.id_of("minecraft:feather")?;
        let gold_nugget_id = items.id_of("minecraft:gold_nugget")?;
        let skull_id = items.id_of("minecraft:skull")?;
        let fireworks_id = items.id_of("minecraft:fireworks")?;

        let mut paper = 0_i32;
        let mut gunpowder = 0_i32;
        let mut dye = 0_i32;
        let mut charge = 0_i32;
        let mut extra = 0_i32;
        let mut shape = 0_i32;

        for stack in grid.iter().flatten() {
            let id = stack.item;
            if id == gunpowder_id {
                gunpowder += 1;
            } else if id == charge_id {
                charge += 1;
            } else if id == dye_id {
                dye += 1;
            } else if id == paper_id {
                paper += 1;
            } else if id == glowstone_id || id == diamond_id {
                extra += 1;
            } else if id == fire_charge_id || id == feather_id || id == gold_nugget_id || id == skull_id {
                shape += 1;
            } else {
                return None;
            }
        }

        let modifiers = extra + dye + shape;
        if gunpowder > 3 || paper > 1 {
            return None;
        }

        if gunpowder >= 1 && paper == 1 && modifiers == 0 {
            let mut result = ItemStack::new(fireworks_id, 1, 0);
            if charge > 0 {
                let mut root = NbtCompound::new();
                let mut fw = NbtCompound::new();
                let mut explosions = NbtList::new();
                for stack in grid.iter().flatten() {
                    if stack.item == charge_id
                        && let Some(tag) = &stack.tag
                        && let Ok(exp) = tag.get_compound("Explosion")
                    {
                        explosions.push(Tag::Compound(exp.clone()));
                    }
                }
                fw.insert("Explosions", Tag::List(explosions));
                fw.set_byte("Flight", gunpowder as i8);
                root.insert("Fireworks", Tag::Compound(fw));
                result.tag = Some(root);
            }
            return Some(result);
        }

        if gunpowder == 1 && paper == 0 && charge == 0 && dye > 0 && shape <= 1 {
            let mut result = ItemStack::new(charge_id, 1, 0);
            let mut root = NbtCompound::new();
            let mut explosion = NbtCompound::new();
            let mut star_type: i8 = 0;
            let mut colors = Vec::new();

            for stack in grid.iter().flatten() {
                let id = stack.item;
                if id == dye_id {
                    let meta = usize::try_from(stack.damage()).ok()?;
                    let color = *DYE_COLORS.get(meta)?;
                    colors.push(color);
                } else if id == glowstone_id {
                    explosion.set_bool("Flicker", true);
                } else if id == diamond_id {
                    explosion.set_bool("Trail", true);
                } else if id == fire_charge_id {
                    star_type = 1;
                } else if id == feather_id {
                    star_type = 4;
                } else if id == gold_nugget_id {
                    star_type = 2;
                } else if id == skull_id {
                    star_type = 3;
                }
            }

            explosion.insert("Colors", Tag::IntArray(colors));
            explosion.set_byte("Type", star_type);
            root.insert("Explosion", Tag::Compound(explosion));
            result.tag = Some(root);
            return Some(result);
        }

        if gunpowder == 0 && paper == 0 && charge == 1 && dye > 0 && dye == modifiers {
            let mut fade_colors = Vec::new();
            let mut result: Option<ItemStack> = None;

            for stack in grid.iter().flatten() {
                if stack.item == dye_id {
                    let meta = usize::try_from(stack.damage()).ok()?;
                    let color = *DYE_COLORS.get(meta)?;
                    fade_colors.push(color);
                } else if stack.item == charge_id {
                    let mut copy = stack.clone();
                    copy.size = 1;
                    result = Some(copy);
                }
            }

            let mut out = result?;
            let root = out.tag.as_mut()?;
            let mut explosion = root.get_compound("Explosion").ok()?.clone();
            explosion.insert("FadeColors", Tag::IntArray(fade_colors));
            root.insert("Explosion", Tag::Compound(explosion));
            return Some(out);
        }

        None
    }
}

impl Recipe for RecipeFireworks {
    fn matches(
        &self,
        grid: &CraftingGrid,
        items: &ItemRegistry,
        _ctx: &CraftingContext<'_>,
    ) -> bool {
        self.compute_result(grid, items).is_some()
    }

    fn crafting_result(&self, grid: &CraftingGrid, items: &ItemRegistry) -> Option<ItemStack> {
        self.compute_result(grid, items)
    }

    fn recipe_size(&self) -> usize {
        10
    }

    fn recipe_output(&self) -> Option<ItemStack> {
        None
    }
}

/// `RecipesMapCloning`: clones a `filled_map` with empty `map`s.
#[derive(Debug, Clone, Copy)]
pub struct RecipesMapCloning;

impl Recipe for RecipesMapCloning {
    fn matches(
        &self,
        grid: &CraftingGrid,
        items: &ItemRegistry,
        _ctx: &CraftingContext<'_>,
    ) -> bool {
        let (Some(filled_id), Some(map_id)) = (
            items.id_of("minecraft:filled_map"),
            items.id_of("minecraft:map"),
        ) else {
            return false;
        };
        let mut empty_maps = 0_i32;
        let mut filled: Option<&ItemStack> = None;
        for stack in grid.iter().flatten() {
            if stack.item == filled_id {
                if filled.is_some() {
                    return false;
                }
                filled = Some(stack);
            } else if stack.item == map_id {
                empty_maps += 1;
            } else {
                return false;
            }
        }
        filled.is_some() && empty_maps > 0
    }

    fn crafting_result(&self, grid: &CraftingGrid, items: &ItemRegistry) -> Option<ItemStack> {
        let filled_id = items.id_of("minecraft:filled_map")?;
        let map_id = items.id_of("minecraft:map")?;
        let mut empty_maps = 0_i32;
        let mut filled: Option<&ItemStack> = None;
        for stack in grid.iter().flatten() {
            if stack.item == filled_id {
                if filled.is_some() {
                    return None;
                }
                filled = Some(stack);
            } else if stack.item == map_id {
                empty_maps += 1;
            } else {
                return None;
            }
        }
        let filled = filled?;
        if empty_maps < 1 {
            return None;
        }
        let mut out = ItemStack::new(filled_id, empty_maps + 1, filled.damage());
        copy_display_name(filled, &mut out);
        Some(out)
    }

    fn recipe_size(&self) -> usize {
        9
    }

    fn recipe_output(&self) -> Option<ItemStack> {
        None
    }
}

/// `RecipesMapExtending`: 8 paper around a `filled_map` with `scale < 4`.
#[derive(Debug, Clone, Copy)]
pub struct RecipesMapExtending;

impl RecipesMapExtending {
    fn shaped_delegate(items: &ItemRegistry) -> Option<ShapedRecipe> {
        let paper = Some(Ingredient {
            item: items.id_of("minecraft:paper")?,
            damage: 0,
        });
        let filled = Some(Ingredient {
            item: items.id_of("minecraft:filled_map")?,
            damage: WILDCARD_DAMAGE,
        });
        let map_id = items.id_of("minecraft:map")?;
        Some(ShapedRecipe {
            width: 3,
            height: 3,
            ingredients: vec![
                paper, paper, paper,
                paper, filled, paper,
                paper, paper, paper,
            ],
            output: RecipeOutput {
                item: map_id,
                count: 0,
                damage: 0,
            },
            copy_tag: false,
        })
    }
}

impl Recipe for RecipesMapExtending {
    fn matches(
        &self,
        grid: &CraftingGrid,
        items: &ItemRegistry,
        ctx: &CraftingContext<'_>,
    ) -> bool {
        let Some(shaped) = Self::shaped_delegate(items) else {
            return false;
        };
        if !shaped.matches(grid, items, ctx) {
            return false;
        }
        let Some(filled_id) = items.id_of("minecraft:filled_map") else {
            return false;
        };
        let Some(map_stack) = grid.iter().flatten().find(|s| s.item == filled_id) else {
            return false;
        };
        (ctx.map_scale)(map_stack.damage()).is_some_and(|scale| scale < 4)
    }

    fn crafting_result(&self, grid: &CraftingGrid, items: &ItemRegistry) -> Option<ItemStack> {
        let filled_id = items.id_of("minecraft:filled_map")?;
        let map_stack = grid.iter().flatten().find(|s| s.item == filled_id)?;
        let mut out = map_stack.clone();
        out.size = 1;
        let tag = out.tag.get_or_insert_with(NbtCompound::new);
        tag.set_bool("map_is_scaling", true);
        Some(out)
    }

    fn recipe_size(&self) -> usize {
        9
    }

    fn recipe_output(&self) -> Option<ItemStack> {
        None
    }
}

/// `RecipeBookCloning`: clones a `written_book` with `writable_book`s.
#[derive(Debug, Clone, Copy)]
pub struct RecipeBookCloning;

impl Recipe for RecipeBookCloning {
    fn matches(
        &self,
        grid: &CraftingGrid,
        items: &ItemRegistry,
        _ctx: &CraftingContext<'_>,
    ) -> bool {
        let (Some(written_id), Some(writable_id)) = (
            items.id_of("minecraft:written_book"),
            items.id_of("minecraft:writable_book"),
        ) else {
            return false;
        };
        let mut writable = 0_i32;
        let mut written: Option<&ItemStack> = None;
        for stack in grid.iter().flatten() {
            if stack.item == written_id {
                if written.is_some() {
                    return false;
                }
                written = Some(stack);
            } else if stack.item == writable_id {
                writable += 1;
            } else {
                return false;
            }
        }
        written.is_some() && writable > 0
    }

    fn crafting_result(&self, grid: &CraftingGrid, items: &ItemRegistry) -> Option<ItemStack> {
        let written_id = items.id_of("minecraft:written_book")?;
        let writable_id = items.id_of("minecraft:writable_book")?;
        let mut writable = 0_i32;
        let mut written: Option<&ItemStack> = None;
        for stack in grid.iter().flatten() {
            if stack.item == written_id {
                if written.is_some() {
                    return None;
                }
                written = Some(stack);
            } else if stack.item == writable_id {
                writable += 1;
            } else {
                return None;
            }
        }
        let written = written?;
        if writable < 1 {
            return None;
        }
        let mut out = ItemStack::new(written_id, writable + 1, 0);
        out.tag.clone_from(&written.tag);
        copy_display_name(written, &mut out);
        Some(out)
    }

    fn recipe_size(&self) -> usize {
        9
    }

    fn recipe_output(&self) -> Option<ItemStack> {
        None
    }
}

fn copy_display_name(src: &ItemStack, dst: &mut ItemStack) {
    let Some(name) = src
        .tag
        .as_ref()
        .and_then(|t| t.get_compound("display").ok())
        .and_then(|d| {
            if d.has_key_of_type("Name", tag_id::STRING) {
                Some(d.get_string("Name").to_owned())
            } else {
                None
            }
        })
    else {
        return;
    };
    let root = dst.tag.get_or_insert_with(NbtCompound::new);
    let mut display = root
        .get_compound("display")
        .map_or_else(|_| NbtCompound::new(), Clone::clone);
    display.set_string("Name", &name);
    root.insert("display", Tag::Compound(display));
}
