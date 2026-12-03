use mc_core::nbt::read as read_nbt;
use mc_world::crafting::{Ingredient, RecipeOutput, ShapelessRecipe};
use mc_world::inventory::{Container, WorkbenchWindow};
use mc_world::{
    BlockRegistry, CraftingContext, CraftingGrid, CraftingManager, ItemRegistry, ItemStack,
    PlayerInventory, PlayerWindow,
};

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
    window: &mut dyn Container,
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
    inv.set(
        2,
        Some(ItemStack::new(id("minecraft:leather_helmet"), 1, 0)),
    );
    inv.set(3, Some(ItemStack::new(id("minecraft:dye"), 1, 1)));
    inv.set(
        4,
        Some(ItemStack::new(id("minecraft:wooden_pickaxe"), 1, 40)),
    );
    inv.set(
        5,
        Some(ItemStack::new(id("minecraft:wooden_pickaxe"), 1, 50)),
    );
    inv.set(9, Some(ItemStack::new(id("minecraft:stone"), 10, 0)));
    inv.set(10, Some(ItemStack::new(id("minecraft:stone"), 64, 0)));
    inv.set(11, Some(ItemStack::new(id("minecraft:stone"), 5, 0)));
    inv.set(
        12,
        Some(ItemStack::new(id("minecraft:iron_chestplate"), 1, 0)),
    );

    replay_clicks(
        v::SURVIVAL_CLICKS,
        &mut inv,
        &mut window,
        false,
        &items,
        &recipes,
    );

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
    inv.set(
        9,
        Some(ItemStack::new(
            items.id_of("minecraft:stone").unwrap(),
            3,
            0,
        )),
    );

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
    replay_clicks(
        v::MORE_CLICKS,
        &mut inv,
        &mut window,
        false,
        &items,
        &recipes,
    );
}

#[test]
fn workbench_slot_clicks_and_close_match_vanilla() {
    let items = ItemRegistry::vanilla();
    let recipes = CraftingManager::vanilla();
    let blocks = BlockRegistry::vanilla();
    let id = |n: &str| items.id_of(n).unwrap();
    let wb_id = blocks.id_from_name("minecraft:crafting_table").unwrap();
    let mut inv = PlayerInventory::default();
    let mut window = WorkbenchWindow::new(0, 64, 0, wb_id);
    inv.set(0, Some(ItemStack::new(id("minecraft:planks"), 20, 0)));
    inv.set(1, Some(ItemStack::new(id("minecraft:stick"), 6, 0)));
    inv.set(2, Some(ItemStack::new(id("minecraft:wheat"), 6, 0)));
    inv.set(3, Some(ItemStack::new(id("minecraft:flint"), 1, 0)));
    inv.set(4, Some(ItemStack::new(id("minecraft:iron_ingot"), 1, 0)));
    inv.set(9, Some(ItemStack::new(id("minecraft:stone"), 12, 0)));
    inv.set(10, Some(ItemStack::new(id("minecraft:planks"), 5, 0)));
    inv.set(11, Some(ItemStack::new(id("minecraft:planks"), 64, 0)));
    replay_clicks(
        v::WORKBENCH_CLICKS,
        &mut inv,
        &mut window,
        false,
        &items,
        &recipes,
    );
    let dropped = window.on_container_closed(&mut inv);
    let expected_drops: Vec<_> = v::WORKBENCH_CLOSE_DROPS
        .iter()
        .copied()
        .filter_map(decode_stack)
        .collect();
    assert_eq!(dropped, expected_drops, "workbench close drops");
    assert!(window.craft_result.is_none());
    assert!(inv.cursor.is_none());

    // canInteractWith: block must be crafting_table and distance squared <= 64.0 from (0.5, 64.5, 0.5).
    assert!(window.can_interact_with(wb_id, (8.5, 64.5, 0.5)));
    assert!(!window.can_interact_with(wb_id, (8.5001, 64.5, 0.5)));
    assert!(!window.can_interact_with(0, (0.5, 64.5, 0.5)));
    assert!(!window.can_interact_with(1, (0.5, 64.5, 0.5)));
}

#[test]
fn single_chest_slot_clicks_and_close_match_vanilla() {
    use mc_world::inventory::{ChestInv, ChestInvMut, ChestWindow};
    let items = ItemRegistry::vanilla();
    let id = |n: &str| items.id_of(n).unwrap();
    let mut chest: [Option<ItemStack>; 27] = std::array::from_fn(|_| None);
    chest[0] = Some(ItemStack::new(id("minecraft:stone"), 10, 0));
    chest[1] = Some(ItemStack::new(id("minecraft:planks"), 5, 0));
    chest[26] = Some(ItemStack::new(id("minecraft:diamond"), 3, 0));
    let mut inv = PlayerInventory::default();
    inv.set(0, Some(ItemStack::new(id("minecraft:stone"), 12, 0)));
    inv.set(1, Some(ItemStack::new(id("minecraft:dirt"), 20, 0)));
    inv.set(9, Some(ItemStack::new(id("minecraft:planks"), 7, 0)));
    inv.set(10, Some(ItemStack::new(id("minecraft:apple"), 4, 0)));
    let mut window = ChestWindow::new((0, 64, 0), None);
    for (i, step) in v::SINGLE_CHEST_CLICKS.iter().enumerate() {
        let res = window.slot_click(
            &mut inv,
            ChestInvMut::Single(&mut chest),
            step.slot,
            step.button,
            step.mode,
            false,
            &items,
        );
        assert_eq!(
            res.clicked_item,
            decode_stack(step.ret),
            "single chest step {i} ret"
        );
        let got = window.contents(&inv, ChestInv::Single(&chest));
        let exp: Vec<_> = step.slots.iter().copied().map(decode_stack).collect();
        assert_eq!(got, exp, "single chest step {i} slots");
        assert_eq!(
            inv.cursor,
            decode_stack(step.cursor),
            "single chest step {i} cursor"
        );
    }
    let dropped = window.on_container_closed(&mut inv);
    let expected_drops: Vec<_> = v::SINGLE_CHEST_CLOSE_DROPS
        .iter()
        .copied()
        .filter_map(decode_stack)
        .collect();
    assert_eq!(dropped, expected_drops, "single chest close drops");
    assert!(inv.cursor.is_none());

    assert!(window.can_interact_with(true, false, (8.5, 64.5, 0.5)));
    assert!(!window.can_interact_with(true, false, (8.5001, 64.5, 0.5)));
    assert!(!window.can_interact_with(false, false, (0.5, 64.5, 0.5)));
}

#[test]
fn double_chest_slot_clicks_match_vanilla() {
    use mc_world::inventory::{ChestInv, ChestInvMut, ChestWindow};
    let items = ItemRegistry::vanilla();
    let id = |n: &str| items.id_of(n).unwrap();
    let mut upper: [Option<ItemStack>; 27] = std::array::from_fn(|_| None);
    let mut lower: [Option<ItemStack>; 27] = std::array::from_fn(|_| None);
    upper[0] = Some(ItemStack::new(id("minecraft:cobblestone"), 16, 0));
    lower[3] = Some(ItemStack::new(id("minecraft:cobblestone"), 32, 0));
    lower[26] = Some(ItemStack::new(id("minecraft:gold_ingot"), 8, 0));
    let mut inv = PlayerInventory::default();
    inv.set(0, Some(ItemStack::new(id("minecraft:cobblestone"), 4, 0)));
    inv.set(9, Some(ItemStack::new(id("minecraft:iron_ingot"), 10, 0)));
    let mut window = ChestWindow::new((0, 64, 0), Some((1, 64, 0)));
    for (i, step) in v::DOUBLE_CHEST_CLICKS.iter().enumerate() {
        let res = window.slot_click(
            &mut inv,
            ChestInvMut::Double(&mut upper, &mut lower),
            step.slot,
            step.button,
            step.mode,
            false,
            &items,
        );
        assert_eq!(
            res.clicked_item,
            decode_stack(step.ret),
            "double chest step {i} ret"
        );
        let got = window.contents(&inv, ChestInv::Double(&upper, &lower));
        let exp: Vec<_> = step.slots.iter().copied().map(decode_stack).collect();
        assert_eq!(got, exp, "double chest step {i} slots");
        assert_eq!(
            inv.cursor,
            decode_stack(step.cursor),
            "double chest step {i} cursor"
        );
    }
    assert!(window.can_interact_with(true, true, (1.5, 64.5, 0.5)));
    assert!(!window.can_interact_with(true, false, (1.5, 64.5, 0.5)));
    assert!(!window.can_interact_with(true, true, (9.6, 64.5, 0.5)));
}

#[test]
fn furnace_slot_clicks_and_close_match_vanilla() {
    use mc_world::block::BlockRegistry;
    use mc_world::crafting::FurnaceRecipes;
    use mc_world::inventory::FurnaceWindow;
    use mc_world::tile::FurnaceTile;

    let blocks = BlockRegistry::vanilla();
    let items = ItemRegistry::vanilla();
    let furnace_recipes = FurnaceRecipes::vanilla();
    let id = |n: &str| items.id_of(n).unwrap();

    let mut furnace = FurnaceTile::new();
    furnace.contents[2] = Some(ItemStack::new(id("minecraft:gold_ingot"), 3, 0));

    let mut inv = PlayerInventory::default();
    inv.set(0, Some(ItemStack::new(id("minecraft:iron_ore"), 8, 0)));
    inv.set(1, Some(ItemStack::new(id("minecraft:coal"), 4, 0)));
    inv.set(9, Some(ItemStack::new(id("minecraft:cobblestone"), 12, 0)));
    inv.set(10, Some(ItemStack::new(id("minecraft:stick"), 6, 0)));
    inv.set(11, Some(ItemStack::new(id("minecraft:apple"), 5, 0)));

    let mut window = FurnaceWindow::new((0, 64, 0));
    let mut rand = mc_core::JavaRandom::new(12345);
    let mut total_xp = 0;

    for (i, step) in v::FURNACE_CLICKS.iter().enumerate() {
        let res = window.slot_click(
            &mut inv,
            &mut furnace,
            step.slot,
            step.button,
            step.mode,
            false,
            &items,
            &blocks,
            &furnace_recipes,
            &mut rand,
        );
        total_xp += res.xp_orbs.iter().sum::<i32>();
        assert_eq!(
            res.clicked_item,
            decode_stack(step.ret),
            "furnace step {i} ret"
        );
        let got = window.contents(&inv, &furnace);
        let exp: Vec<_> = step.slots.iter().copied().map(decode_stack).collect();
        assert_eq!(got, exp, "furnace step {i} slots");
        assert_eq!(
            inv.cursor,
            decode_stack(step.cursor),
            "furnace step {i} cursor"
        );
    }
    // Step 3 shift-clicked 3 gold_ingot (1.0 XP each) out of slot 2.
    assert_eq!(total_xp, 3);

    let dropped = window.on_container_closed(&mut inv);
    let expected_drops: Vec<_> = v::FURNACE_CLOSE_DROPS
        .iter()
        .copied()
        .filter_map(decode_stack)
        .collect();
    assert_eq!(dropped, expected_drops, "furnace close drops");
    assert!(inv.cursor.is_none());

    assert!(window.can_interact_with(true, (8.5, 64.5, 0.5)));
    assert!(!window.can_interact_with(true, (8.5001, 64.5, 0.5)));
    assert!(!window.can_interact_with(false, (0.5, 64.5, 0.5)));
}

#[test]
fn dispenser_slot_clicks_and_close_match_vanilla() {
    use mc_world::inventory::DispenserWindow;
    use mc_world::tile::DispenserTile;

    let items = ItemRegistry::vanilla();
    let id = |n: &str| items.id_of(n).unwrap();
    let mut tile = DispenserTile::new(false);
    tile.contents[0] = Some(ItemStack::new(id("minecraft:arrow"), 16, 0));
    tile.contents[4] = Some(ItemStack::new(id("minecraft:cobblestone"), 64, 0));
    tile.contents[8] = Some(ItemStack::new(id("minecraft:iron_sword"), 1, 7));
    let mut inv = PlayerInventory::default();
    inv.set(0, Some(ItemStack::new(id("minecraft:cobblestone"), 20, 0)));
    inv.set(1, Some(ItemStack::new(id("minecraft:arrow"), 60, 0)));
    inv.set(9, Some(ItemStack::new(id("minecraft:dirt"), 32, 0)));
    inv.set(35, Some(ItemStack::new(id("minecraft:snowball"), 3, 0)));
    let mut window = DispenserWindow::new((0, 64, 0), tile.serial);
    for (i, step) in v::DISPENSER_CLICKS.iter().enumerate() {
        let res = window.slot_click(
            &mut inv,
            &mut tile,
            step.slot,
            step.button,
            step.mode,
            false,
            &items,
        );
        assert_eq!(
            res.clicked_item,
            decode_stack(step.ret),
            "dispenser step {i} ret"
        );
        let got = window.contents(&inv, &tile);
        let exp: Vec<_> = step.slots.iter().copied().map(decode_stack).collect();
        assert_eq!(got, exp, "dispenser step {i} slots");
        assert_eq!(
            inv.cursor,
            decode_stack(step.cursor),
            "dispenser step {i} cursor"
        );
        let dropped: Vec<_> = res.dropped.into_iter().map(|(s, _)| s).collect();
        let exp_drops: Vec<_> = step
            .dropped
            .iter()
            .copied()
            .filter_map(decode_stack)
            .collect();
        assert_eq!(dropped, exp_drops, "dispenser step {i} drops");
    }
    let dropped = window.on_container_closed(&mut inv);
    let expected_drops: Vec<_> = v::DISPENSER_CLOSE_DROPS
        .iter()
        .copied()
        .filter_map(decode_stack)
        .collect();
    assert_eq!(dropped, expected_drops, "dispenser close drops");
    assert!(inv.cursor.is_none());

    assert!(window.can_interact_with(Some(tile.serial), (8.5, 64.5, 0.5)));
    assert!(!window.can_interact_with(Some(tile.serial), (8.5001, 64.5, 0.5)));
    assert!(!window.can_interact_with(None, (0.5, 64.5, 0.5)));
    assert!(!window.can_interact_with(Some(tile.serial + 1), (0.5, 64.5, 0.5)));

    // Swords in slots 0..=7: the shift-click lands in slot 8.
    let mut tile = DispenserTile::new(false);
    for (i, slot) in tile.contents.iter_mut().take(8).enumerate() {
        *slot = Some(ItemStack::new(id("minecraft:iron_sword"), 1, i as i32));
    }
    let mut inv = PlayerInventory::default();
    inv.set(0, Some(ItemStack::new(id("minecraft:dirt"), 32, 0)));
    let mut window = DispenserWindow::new((0, 64, 0), tile.serial);
    for (i, step) in v::DISPENSER_FULL_CLICKS.iter().enumerate() {
        let res = window.slot_click(
            &mut inv,
            &mut tile,
            step.slot,
            step.button,
            step.mode,
            false,
            &items,
        );
        assert_eq!(
            res.clicked_item,
            decode_stack(step.ret),
            "full dispenser step {i} ret"
        );
        let got = window.contents(&inv, &tile);
        let exp: Vec<_> = step.slots.iter().copied().map(decode_stack).collect();
        assert_eq!(got, exp, "full dispenser step {i} slots");
        assert_eq!(
            inv.cursor,
            decode_stack(step.cursor),
            "full dispenser step {i} cursor"
        );
    }
}

#[test]
fn furnace_burn_times_match_vanilla_table() {
    use mc_world::block::BlockRegistry;
    use mc_world::crafting::FurnaceRecipes;
    use mc_world::crafting::furnace_vanilla::VANILLA_BURN_TIMES;

    let blocks = BlockRegistry::vanilla();
    let items = ItemRegistry::vanilla();
    let recipes = FurnaceRecipes::vanilla();
    for &(item_id, expected_ticks) in VANILLA_BURN_TIMES {
        let stack = ItemStack::new(item_id, 1, 0);
        assert_eq!(
            recipes.get_item_burn_time(&stack, &items, &blocks),
            expected_ticks,
            "burn time for item {item_id}"
        );
    }
}

#[test]
fn hopper_slot_clicks_and_close_match_vanilla() {
    use mc_world::inventory::HopperWindow;
    use mc_world::tile::HopperTile;

    let items = ItemRegistry::vanilla();
    let id = |n: &str| items.id_of(n).unwrap();
    let mut tile = HopperTile::new();
    tile.contents[0] = Some(ItemStack::new(id("minecraft:arrow"), 16, 0));
    tile.contents[2] = Some(ItemStack::new(id("minecraft:cobblestone"), 64, 0));
    tile.contents[4] = Some(ItemStack::new(id("minecraft:iron_sword"), 1, 7));
    let mut inv = PlayerInventory::default();
    inv.set(0, Some(ItemStack::new(id("minecraft:cobblestone"), 20, 0)));
    inv.set(1, Some(ItemStack::new(id("minecraft:arrow"), 60, 0)));
    inv.set(9, Some(ItemStack::new(id("minecraft:dirt"), 32, 0)));
    inv.set(35, Some(ItemStack::new(id("minecraft:snowball"), 3, 0)));
    let mut window = HopperWindow::new((0, 64, 0), tile.serial);
    for (i, step) in v::HOPPER_CLICKS.iter().enumerate() {
        let res = window.slot_click(
            &mut inv,
            &mut tile,
            step.slot,
            step.button,
            step.mode,
            false,
            &items,
        );
        assert_eq!(
            res.clicked_item,
            decode_stack(step.ret),
            "hopper step {i} ret"
        );
        let got = window.contents(&inv, &tile);
        let exp: Vec<_> = step.slots.iter().copied().map(decode_stack).collect();
        assert_eq!(got, exp, "hopper step {i} slots");
        assert_eq!(
            inv.cursor,
            decode_stack(step.cursor),
            "hopper step {i} cursor"
        );
        let dropped: Vec<_> = res.dropped.into_iter().map(|(s, _)| s).collect();
        let exp_drops: Vec<_> = step
            .dropped
            .iter()
            .copied()
            .filter_map(decode_stack)
            .collect();
        assert_eq!(dropped, exp_drops, "hopper step {i} drops");
    }
    let dropped = window.on_container_closed(&mut inv);
    let expected_drops: Vec<_> = v::HOPPER_CLOSE_DROPS
        .iter()
        .copied()
        .filter_map(decode_stack)
        .collect();
    assert_eq!(dropped, expected_drops, "hopper close drops");
    assert!(inv.cursor.is_none());

    assert!(window.can_interact_with(Some(tile.serial), (8.5, 64.5, 0.5)));
    assert!(!window.can_interact_with(Some(tile.serial), (8.5001, 64.5, 0.5)));
    assert!(!window.can_interact_with(None, (0.5, 64.5, 0.5)));
    assert!(!window.can_interact_with(Some(tile.serial + 1), (0.5, 64.5, 0.5)));

    // Swords in slots 0..=3: the shift-click lands in slot 4.
    let mut tile = HopperTile::new();
    for (i, slot) in tile.contents.iter_mut().take(4).enumerate() {
        *slot = Some(ItemStack::new(id("minecraft:iron_sword"), 1, i as i32));
    }
    let mut inv = PlayerInventory::default();
    inv.set(0, Some(ItemStack::new(id("minecraft:dirt"), 32, 0)));
    let mut window = HopperWindow::new((0, 64, 0), tile.serial);
    for (i, step) in v::HOPPER_FULL_CLICKS.iter().enumerate() {
        let res = window.slot_click(
            &mut inv,
            &mut tile,
            step.slot,
            step.button,
            step.mode,
            false,
            &items,
        );
        assert_eq!(
            res.clicked_item,
            decode_stack(step.ret),
            "full hopper step {i} ret"
        );
        let got = window.contents(&inv, &tile);
        let exp: Vec<_> = step.slots.iter().copied().map(decode_stack).collect();
        assert_eq!(got, exp, "full hopper step {i} slots");
        assert_eq!(
            inv.cursor,
            decode_stack(step.cursor),
            "full hopper step {i} cursor"
        );
    }
}
