use mc_core::nbt::read as read_nbt;
use mc_world::crafting::{Ingredient, RecipeOutput, ShapelessRecipe};
use mc_world::{CraftingContext, CraftingGrid, CraftingManager, ItemRegistry, ItemStack, PlayerInventory, PlayerWindow};

use crate::crafting_vectors::{self as v, RawStack};

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn decode_stack(raw: RawStack) -> Option<ItemStack> {
    let (id, size, damage, tag_hex) = raw?;
    let mut stack = ItemStack::new(id, size, damage);
    if let Some(hex) = tag_hex {
        let bytes = unhex(hex);
        let tag = read_nbt(&mut &bytes[..]).expect("valid golden NBT");
        stack.tag = Some(tag);
    }
    Some(stack)
}

#[test]
fn recipe_matching_matches_vanilla() {
    let items = ItemRegistry::vanilla();
    let recipes = CraftingManager::vanilla();
    let ctx = CraftingContext {
        map_scale: &|meta| match meta {
            2 => Some(2),
            4 => Some(4),
            _ => None,
        },
    };

    for case in v::RECIPE_CASES {
        let mut grid = CraftingGrid::new(case.width, case.height);
        for (i, &raw) in case.grid.iter().enumerate() {
            grid.set(i, decode_stack(raw));
        }
        let actual = recipes.find_matching_recipe(&grid, &items, &ctx);
        let expected = decode_stack(case.expected);
        assert_eq!(actual, expected, "recipe case {}", case.name);
    }
}

fn replay_clicks(
    steps: &[v::ClickStep],
    inv: &mut PlayerInventory,
    window: &mut PlayerWindow,
    creative: bool,
    items: &ItemRegistry,
    recipes: &CraftingManager,
) {
    let ctx = CraftingContext::default();
    for (idx, step) in steps.iter().enumerate() {
        let res = window.slot_click(
            inv,
            step.slot,
            step.button,
            step.mode,
            creative,
            items,
            recipes,
            &ctx,
        );
        assert_eq!(
            res.clicked_item,
            decode_stack(step.ret),
            "step {idx} (slot={}, btn={}, mode={}) return value",
            step.slot,
            step.button,
            step.mode
        );
        assert_eq!(
            inv.cursor,
            decode_stack(step.cursor),
            "step {idx} (slot={}, btn={}, mode={}) cursor",
            step.slot,
            step.button,
            step.mode
        );
        let actual_slots = window.contents(inv);
        let expected_slots: Vec<_> = step.slots.iter().copied().map(decode_stack).collect();
        assert_eq!(
            actual_slots, expected_slots,
            "step {idx} (slot={}, btn={}, mode={}) slots",
            step.slot, step.button, step.mode
        );
        let actual_drops: Vec<_> = res.dropped.into_iter().map(|(s, _)| s).collect();
        let expected_drops: Vec<_> = step
            .dropped
            .iter()
            .copied()
            .filter_map(decode_stack)
            .collect();
        assert_eq!(
            actual_drops, expected_drops,
            "step {idx} (slot={}, btn={}, mode={}) dropped",
            step.slot, step.button, step.mode
        );
    }
}

#[test]
fn survival_slot_clicks_match_vanilla() {
    let items = ItemRegistry::vanilla();
    let recipes = CraftingManager::vanilla();
    let mut inv = PlayerInventory::default();
    let mut window = PlayerWindow::default();

    let id = |name: &str| items.id_of(name).unwrap();
    inv.set(0, Some(ItemStack::new(id("minecraft:log"), 4, 0)));
    inv.set(1, Some(ItemStack::new(id("minecraft:bone"), 2, 0)));
    inv.set(2, Some(ItemStack::new(id("minecraft:leather_helmet"), 1, 0)));
    inv.set(3, Some(ItemStack::new(id("minecraft:dye"), 1, 1)));
    inv.set(4, Some(ItemStack::new(id("minecraft:wooden_pickaxe"), 1, 40)));
    inv.set(5, Some(ItemStack::new(id("minecraft:wooden_pickaxe"), 1, 50)));
    inv.set(9, Some(ItemStack::new(id("minecraft:stone"), 10, 0)));
    inv.set(10, Some(ItemStack::new(id("minecraft:stone"), 64, 0)));
    inv.set(11, Some(ItemStack::new(id("minecraft:stone"), 5, 0)));
    inv.set(12, Some(ItemStack::new(id("minecraft:iron_chestplate"), 1, 0)));

    replay_clicks(v::SURVIVAL_CLICKS, &mut inv, &mut window, false, &items, &recipes);

    // ContainerPlayer.onContainerClosed: super drops the cursor, then the
    // grid is emptied.
    let ctx = CraftingContext::default();
    window.put(
        &mut inv,
        1,
        Some(ItemStack::new(id("minecraft:stick"), 3, 0)),
        &items,
        &recipes,
        &ctx,
    );
    inv.cursor = Some(ItemStack::new(id("minecraft:apple"), 2, 0));
    let closed_drops = window.on_container_closed(&mut inv);
    assert_eq!(
        closed_drops,
        vec![
            ItemStack::new(id("minecraft:apple"), 2, 0),
            ItemStack::new(id("minecraft:stick"), 3, 0),
        ]
    );
    assert!(window.craft_result.is_none());
    assert!(inv.cursor.is_none());
    assert!(window.stack(&inv, 1).is_none());
}

#[test]
fn creative_and_bucket_slot_clicks_match_vanilla() {
    let items = ItemRegistry::vanilla();
    let mut recipes = CraftingManager::vanilla();
    let water_bucket = items.id_of("minecraft:water_bucket").unwrap();
    let baked_potato = items.id_of("minecraft:baked_potato").unwrap();
    recipes.add_recipe(Box::new(ShapelessRecipe {
        ingredients: vec![Ingredient {
            item: water_bucket,
            damage: 0,
        }],
        output: RecipeOutput {
            item: baked_potato,
            count: 1,
            damage: 0,
        },
    }));

    let mut inv = PlayerInventory::default();
    let mut window = PlayerWindow::default();
    inv.set(0, Some(ItemStack::new(water_bucket, 1, 0)));
    inv.set(9, Some(ItemStack::new(items.id_of("minecraft:stone").unwrap(), 3, 0)));

    replay_clicks(
        v::CREATIVE_AND_BUCKET_CLICKS,
        &mut inv,
        &mut window,
        true,
        &items,
        &recipes,
    );
}

#[test]
fn more_slot_clicks_match_vanilla() {
    let items = ItemRegistry::vanilla();
    let recipes = CraftingManager::vanilla();
    let id = |n: &str| items.id_of(n).unwrap();
    let mut inv = PlayerInventory::default();
    let mut window = PlayerWindow::default();
    inv.set(0, Some(ItemStack::new(id("minecraft:log"), 3, 0)));
    inv.set(2, Some(ItemStack::new(id("minecraft:log"), 2, 0)));
    inv.set(9, Some(ItemStack::new(id("minecraft:stone"), 7, 0)));
    inv.set(10, Some(ItemStack::new(id("minecraft:stone"), 64, 0)));
    inv.set(20, Some(ItemStack::new(id("minecraft:pumpkin"), 5, 0)));
    replay_clicks(v::MORE_CLICKS, &mut inv, &mut window, false, &items, &recipes);
}
