//! Enchantment registry & `EnchantmentHelper` parity tests against
//! `tools/golden-java/McEnchantGolden.java`.

use std::collections::HashMap;

use mc_core::JavaRandom;
use mc_core::nbt::read as read_nbt;
use mc_world::block::lookup::RegistryLookup;
use mc_world::enchant::{
    EnchantmentRegistry, build_enchantment_list, calc_item_stack_enchantability,
};
use mc_world::inventory::{EnchantmentWindow, RepairWindow};
use mc_world::tile::EnchantTableTile;
use mc_world::{
    BlockRegistry, Chunk, ChunkMap, CraftingContext, CraftingManager, ItemRegistry, ItemStack,
    PlayerInventory,
};

use super::enchant_vectors::{
    ALL_ITEM_IDS, CAN_APPLY, CAN_APPLY_TOGETHER, ENCHANT_BOUNDS, ENCHANT_CASES,
    SCENE_BOOK_ENCHANTED, SCENE_BOOKS_LEFT, SCENE_CHEST_ENCHANTED, SCENE_DROPPED_BOOK,
    SCENE_BOOK2, SCENE_BOOK_SEED, SCENE_LVLS_BOOK2, SCENE_LVLS_RE, SCENE_OK_BOOK2, SCENE_OK_RE,
    SCENE_PICK_RE, SCENE_PICK_SLOT, SCENE_XP_RE,
    SCENE_LVLS_AFTER_PICK, SCENE_LVLS_BOOK, SCENE_LVLS_CHEST, SCENE_LVLS_PICK, SCENE_OK_BOOK,
    SCENE_OK_CHEST, SCENE_OK_PICK, SCENE_PICK_AFTER_REF, SCENE_PICK_ENCHANTED, SCENE_REFUSED,
    SCENE_XP_AFTER_CHEST, SCENE_XP_AFTER_PICK, SCENE_XP_AFTER_REF, SHELF_LAYOUTS, TILE_NAMED_NBT,
    TILE_PLAIN_NBT,
};

struct TestChunks(HashMap<(i32, i32), Chunk>);

impl ChunkMap for TestChunks {
    fn chunk(&self, x: i32, z: i32) -> Option<&Chunk> {
        self.0.get(&(x, z))
    }
    fn chunk_mut(&mut self, x: i32, z: i32) -> Option<&mut Chunk> {
        self.0.get_mut(&(x, z))
    }
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn decode_stack(raw: Option<(u16, i32, i32, Option<&str>)>) -> Option<ItemStack> {
    let (id, size, damage, tag_hex) = raw?;
    let mut stack = ItemStack::new(id, size, damage);
    if let Some(hex) = tag_hex {
        let bytes = unhex(hex);
        stack.tag = Some(read_nbt(&mut &bytes[..]).expect("valid golden NBT"));
    }
    Some(stack)
}

#[test]
fn enchantment_bounds_match_vanilla() {
    let enchs = EnchantmentRegistry::vanilla();
    for &(id, weight, max_level, lvl, min_e, max_e) in ENCHANT_BOUNDS {
        let e = enchs.get(id).expect("vanilla enchantment");
        assert_eq!(e.weight, weight, "weight({id})");
        assert_eq!(e.max_level, max_level, "max_level({id})");
        assert_eq!(e.min_enchantability(lvl), min_e, "min({id}, {lvl})");
        assert_eq!(e.max_enchantability(lvl), max_e, "max({id}, {lvl})");
    }
}

#[test]
fn can_apply_together_matches_vanilla() {
    let enchs = EnchantmentRegistry::vanilla();
    for &(a, b, expected) in CAN_APPLY_TOGETHER {
        let ea = enchs.get(a).expect("vanilla enchantment a");
        let eb = enchs.get(b).expect("vanilla enchantment b");
        assert_eq!(
            ea.can_apply_together(eb),
            expected,
            "canApplyTogether({a}, {b})"
        );
    }
}

#[test]
fn can_apply_matches_vanilla() {
    let items = ItemRegistry::vanilla();
    let enchs = EnchantmentRegistry::vanilla();
    for &(ench_id, allowed) in CAN_APPLY {
        let ench = enchs.get(ench_id).expect("vanilla enchantment");
        for &item_id in ALL_ITEM_IDS {
            let stack = ItemStack::new(item_id, 1, 0);
            let expected = allowed.contains(&item_id);
            assert_eq!(
                ench.can_apply(&stack, &items),
                expected,
                "canApply(ench={ench_id}, item={item_id})"
            );
        }
    }
}

#[test]
fn calc_enchantability_and_build_list_match_vanilla() {
    let items = ItemRegistry::vanilla();
    let enchs = EnchantmentRegistry::vanilla();
    for &(item_id, seed, shelves, expected_levels, expected_lists) in ENCHANT_CASES {
        let stack = ItemStack::new(item_id, 1, 0);
        let mut rand = JavaRandom::new(seed);
        let mut levels = [0; 3];
        for (slot, level) in levels.iter_mut().enumerate() {
            *level =
                calc_item_stack_enchantability(&mut rand, slot, shelves, &stack, &items);
        }
        assert_eq!(
            levels, expected_levels,
            "calcItemStackEnchantability(item={item_id}, seed={seed}, shelves={shelves})"
        );
        for slot in 0..3 {
            let list = build_enchantment_list(&mut rand, &stack, levels[slot], &items, &enchs)
                .unwrap_or_default();
            let got: Vec<(u8, i32)> = list.iter().map(|d| (d.id, d.level)).collect();
            assert_eq!(
                got.as_slice(),
                expected_lists[slot],
                "buildEnchantmentList(item={item_id}, seed={seed}, shelves={shelves}, slot={slot}, lvl={})",
                levels[slot]
            );
        }
    }
}

#[test]
fn tile_nbt_matches_vanilla() {
    let plain_nbt = read_nbt(&mut &unhex(TILE_PLAIN_NBT)[..]).expect("plain tile NBT");
    let ((px, py, pz), plain) = EnchantTableTile::from_nbt(&plain_nbt).expect("from_nbt plain");
    assert_eq!((px, py, pz), (8, 64, 8));
    assert!(!plain.has_custom_name());
    assert_eq!(plain.to_nbt(8, 64, 8), plain_nbt);

    let named_nbt = read_nbt(&mut &unhex(TILE_NAMED_NBT)[..]).expect("named tile NBT");
    let ((nx, ny, nz), named) = EnchantTableTile::from_nbt(&named_nbt).expect("from_nbt named");
    assert_eq!((nx, ny, nz), (8, 64, 8));
    assert!(named.has_custom_name());
    assert_eq!(named.gui_name(), Some("Arcane Table"));
    assert_eq!(named.to_nbt(8, 64, 8), named_nbt);
}

#[test]
fn shelf_layouts_match_vanilla() {
    let items = ItemRegistry::vanilla();
    let blocks_reg = BlockRegistry::vanilla();
    let lookup = RegistryLookup(&blocks_reg);
    for &(name, blocks, expected_levels) in SHELF_LAYOUTS {
        let mut chunks = TestChunks(HashMap::new());
        let mut chunk = Chunk::new(0, 0);
        chunk.set_block_raw(&lookup, true, 8, 64, 8, 116, 0);
        for &(bx, by, bz, bid) in blocks {
            chunk.set_block_raw(&lookup, true, (bx & 15) as usize, by, (bz & 15) as usize, bid, 0);
        }
        chunks.0.insert((0, 0), chunk);

        let mut win = EnchantmentWindow::with_rand((8, 64, 8), 116, 47, JavaRandom::new(12345));
        win.table_slot = Some(ItemStack::new(278, 1, 0));
        win.on_craft_matrix_changed(&chunks, &items);
        assert_eq!(win.enchant_levels, expected_levels, "layout {name}");
    }
}

#[test]
fn container_enchantment_scene_matches_vanilla() {
    let items = ItemRegistry::vanilla();
    let blocks_reg = BlockRegistry::vanilla();
    let lookup = RegistryLookup(&blocks_reg);
    let recipes = CraftingManager::vanilla();
    let enchs = EnchantmentRegistry::vanilla();
    let ctx = CraftingContext::default();

    let mut chunks = TestChunks(HashMap::new());
    let mut chunk = Chunk::new(0, 0);
    chunk.set_block_raw(&lookup, true, 8, 64, 8, 116, 0);
    for dx in -2_i32..=2 {
        for dz in -2_i32..=2 {
            if dx.abs() == 2 || dz.abs() == 2 {
                chunk.set_block_raw(
                    &lookup,
                    true,
                    ((8 + dx) & 15) as usize,
                    64,
                    ((8 + dz) & 15) as usize,
                    47,
                    0,
                );
                chunk.set_block_raw(
                    &lookup,
                    true,
                    ((8 + dx) & 15) as usize,
                    65,
                    ((8 + dz) & 15) as usize,
                    47,
                    0,
                );
            }
        }
    }
    chunks.0.insert((0, 0), chunk);

    let mut inv = PlayerInventory::default();
    inv.main[9] = Some(ItemStack::new(278, 1, 0));
    inv.main[10] = Some(ItemStack::new(307, 1, 0));
    inv.main[11] = Some(ItemStack::new(340, 3, 0));
    let mut xp_level = 5;

    let mut win = EnchantmentWindow::with_rand((8, 64, 8), 116, 47, JavaRandom::new(9999));

    // Step 1: shift-click diamond pickaxe from slot 1 into slot 0
    win.slot_click(&mut inv, &chunks, 1, 0, 1, false, &items, &recipes, &ctx);
    assert_eq!(win.enchant_levels, SCENE_LVLS_PICK);

    // Step 2: try enchant with only 5 levels -> refused
    let out1 = win.enchant_item(2, xp_level, false, &chunks, &items, &enchs);
    assert_eq!(out1.accepted, SCENE_REFUSED);
    xp_level += out1.xp_level_delta;
    assert_eq!(xp_level, SCENE_XP_AFTER_REF);
    assert_eq!(win.table_slot, decode_stack(SCENE_PICK_AFTER_REF));

    // Step 3: give 30 levels, enchant slot 2 -> accepted
    xp_level = 30;
    let out2 = win.enchant_item(2, xp_level, false, &chunks, &items, &enchs);
    assert_eq!(out2.accepted, SCENE_OK_PICK);
    xp_level += out2.xp_level_delta;
    assert_eq!(xp_level, SCENE_XP_AFTER_PICK);
    assert_eq!(win.table_slot, decode_stack(SCENE_PICK_ENCHANTED));
    assert_eq!(win.enchant_levels, SCENE_LVLS_AFTER_PICK);

    // Step 4: shift-click enchanted pickaxe back to inventory
    win.slot_click(&mut inv, &chunks, 0, 0, 1, false, &items, &recipes, &ctx);

    // Step 5: shift-click iron chestplate (slot 2) into slot 0, enchant slot 1
    win.slot_click(&mut inv, &chunks, 2, 0, 1, false, &items, &recipes, &ctx);
    assert_eq!(win.enchant_levels, SCENE_LVLS_CHEST);
    let out3 = win.enchant_item(1, xp_level, false, &chunks, &items, &enchs);
    assert_eq!(out3.accepted, SCENE_OK_CHEST);
    xp_level += out3.xp_level_delta;
    assert_eq!(xp_level, SCENE_XP_AFTER_CHEST);
    assert_eq!(win.table_slot, decode_stack(SCENE_CHEST_ENCHANTED));
    win.slot_click(&mut inv, &chunks, 0, 0, 1, false, &items, &recipes, &ctx);

    // Step 6: shift-click stack of 3 books (slot 3) -> 1 in slot 0, 2 left in slot 3
    win.slot_click(&mut inv, &chunks, 3, 0, 1, false, &items, &recipes, &ctx);
    assert_eq!(inv.main[11], decode_stack(SCENE_BOOKS_LEFT));
    assert_eq!(win.enchant_levels, SCENE_LVLS_BOOK);

    // Step 7: creative mode with 0 levels enchants the book
    let out4 = win.enchant_item(2, 0, true, &chunks, &items, &enchs);
    assert_eq!(out4.accepted, SCENE_OK_BOOK);
    assert_eq!(win.table_slot, decode_stack(SCENE_BOOK_ENCHANTED));

    // Step 7b: a second book with a rand drawing exactly two enchantments:
    // one of them is left out.
    win.slot_click(&mut inv, &chunks, 0, 0, 1, false, &items, &recipes, &ctx);
    win.slot_click(&mut inv, &chunks, 3, 0, 1, false, &items, &recipes, &ctx);
    assert_eq!(win.enchant_levels, SCENE_LVLS_BOOK2);
    win.rand = JavaRandom::new(SCENE_BOOK_SEED);
    let out5 = win.enchant_item(2, 0, true, &chunks, &items, &enchs);
    assert_eq!(out5.accepted, SCENE_OK_BOOK2);
    assert_eq!(win.table_slot, decode_stack(SCENE_BOOK2));

    // Step 7c: the enchanted pickaxe back on the table: levels 0, refused.
    win.slot_click(&mut inv, &chunks, 0, 0, 1, false, &items, &recipes, &ctx);
    win.slot_click(&mut inv, &chunks, SCENE_PICK_SLOT, 0, 1, false, &items, &recipes, &ctx);
    assert_eq!(win.enchant_levels, SCENE_LVLS_RE);
    let out6 = win.enchant_item(2, 30, false, &chunks, &items, &enchs);
    assert_eq!(out6.accepted, SCENE_OK_RE);
    assert_eq!(30 + out6.xp_level_delta, SCENE_XP_RE);
    assert_eq!(win.table_slot, decode_stack(SCENE_PICK_RE));

    // Step 8: close container -> drops what is on the table
    let dropped = win.on_container_closed(&mut inv);
    assert_eq!(dropped.len(), 1);
    assert_eq!(Some(dropped[0].clone()), decode_stack(SCENE_DROPPED_BOOK));
}

#[test]
fn container_repair_matches_vanilla() {
    use super::enchant_vectors::*;
    let items = ItemRegistry::vanilla();
    let enchs = EnchantmentRegistry::vanilla();
    let recipes = CraftingManager::vanilla();
    let ctx = CraftingContext::default();
    let mut inv = PlayerInventory::default();

    let mut anvil_meta: i32 = 1;
    let mut anvil_present = true;

    let mut win = RepairWindow::new((8, 64, 8), 145, 30);

    // Helper to apply slot 0/1 directly like Container.putStackInSlot
    let put = |win: &mut RepairWindow, slot: usize, stack: Option<ItemStack>, creative: bool| {
        win.input_slots[slot] = stack;
        win.update_repair_output(creative, &items, &enchs);
    };

    // Case A: Repair damaged diamond pickaxe (dmg 1000) with 5 diamonds
    put(&mut win, 0, Some(ItemStack::new(278, 1, 1000)), false);
    put(&mut win, 1, Some(ItemStack::new(264, 5, 0)), false);
    assert_eq!(win.maximum_cost, REPAIR_COST_A);
    assert_eq!(win.output_slot, decode_stack(REPAIR_OUT_A));

    // Too few levels -> cannot take
    win.experience_level = 1;
    win.slot_click(&mut inv, 2, 0, 0, false, &items, &recipes, &ctx, &enchs);
    assert_eq!(inv.cursor, decode_stack(REPAIR_CURSOR_TOO_FEW));
    assert_eq!(win.pending_uses, 0);

    // Enough levels + missSeed -> takes output, levels reduced, 3 diamonds used
    win.experience_level = 30;
    win.slot_click(&mut inv, 2, 0, 0, false, &items, &recipes, &ctx, &enchs);
    assert_eq!(inv.cursor.take(), decode_stack(REPAIR_TOOK_A));
    assert_eq!(win.input_slots[1], decode_stack(REPAIR_LEFT_IN_1_A));
    let xp_after_a = 30 + std::mem::take(&mut win.level_delta);
    assert_eq!(xp_after_a, REPAIR_XP_AFTER_A);
    let mut player_rand = JavaRandom::new(REPAIR_MISS_SEED);
    for _ in 0..std::mem::take(&mut win.pending_uses) {
        let aux = if anvil_present && player_rand.next_float() < 0.12 {
            let dmg = (anvil_meta >> 2) + 1;
            if dmg > 2 {
                anvil_present = false;
                1020
            } else {
                anvil_meta = (anvil_meta & 3) | (dmg << 2);
                1021
            }
        } else {
            1021
        };
        assert_eq!(aux, REPAIR_AUX_AFTER_A);
    }
    assert_eq!(anvil_meta, REPAIR_META_AFTER_A);

    // Case B: Combine two damaged iron swords with Sharpness 2 + Sharpness 2 + Unbreaking 1
    let mut sw1 = ItemStack::new(267, 1, 200);
    sw1.add_enchantment(16, 2);
    let mut sw2 = ItemStack::new(267, 1, 180);
    sw2.add_enchantment(16, 2);
    sw2.add_enchantment(34, 1);
    put(&mut win, 0, Some(sw1), false);
    put(&mut win, 1, Some(sw2), false);
    assert_eq!(win.maximum_cost, REPAIR_COST_B);
    assert_eq!(win.output_slot, decode_stack(REPAIR_OUT_B));

    // Case C: Enchanted tool + Enchanted Book
    let mut pick_c = ItemStack::new(278, 1, 0);
    pick_c.add_enchantment(32, 5);
    pick_c.add_enchantment(35, 3);
    let mut book_c = ItemStack::new(403, 1, 0);
    book_c.add_stored_enchantment(32, 5);
    book_c.add_stored_enchantment(33, 1);
    book_c.add_stored_enchantment(34, 2);
    book_c.add_stored_enchantment(16, 3);
    put(&mut win, 0, Some(pick_c), false);
    put(&mut win, 1, Some(book_c), false);
    assert_eq!(win.maximum_cost, REPAIR_COST_C);
    assert_eq!(win.output_slot, decode_stack(REPAIR_OUT_C));

    win.update_repair_output(true, &items, &enchs);
    assert_eq!(win.maximum_cost, REPAIR_COST_C_CREATIVE);
    assert_eq!(win.output_slot, decode_stack(REPAIR_OUT_C_CREATIVE));

    // Case D: Book + Book
    let mut b1 = ItemStack::new(403, 1, 0);
    b1.add_stored_enchantment(16, 3);
    let mut b2 = ItemStack::new(403, 1, 0);
    b2.add_stored_enchantment(16, 3);
    b2.add_stored_enchantment(20, 1);
    put(&mut win, 0, Some(b1), false);
    put(&mut win, 1, Some(b2), false);
    assert_eq!(win.maximum_cost, REPAIR_COST_D);
    assert_eq!(win.output_slot, decode_stack(REPAIR_OUT_D));

    // Case E: Renaming
    put(&mut win, 1, None, false);
    put(&mut win, 0, Some(ItemStack::new(276, 1, 0)), false);
    win.update_item_name("Diamond Sword", false, &items, &enchs);
    assert_eq!(win.maximum_cost, REPAIR_COST_E_SAME);
    assert_eq!(win.output_slot, decode_stack(REPAIR_OUT_E_SAME));
    win.update_item_name("Excalibur", false, &items, &enchs);
    assert_eq!(win.maximum_cost, REPAIR_COST_E_RENAME);
    assert_eq!(win.output_slot, decode_stack(REPAIR_OUT_E_RENAME));
    put(&mut win, 0, Some(ItemStack::new(260, 3, 0)), false);
    win.update_item_name("Snack", false, &items, &enchs);
    assert_eq!(win.maximum_cost, REPAIR_COST_E_STACK);
    assert_eq!(win.output_slot, decode_stack(REPAIR_OUT_E_STACK));
    let mut high_penalty = ItemStack::new(276, 1, 0);
    high_penalty.set_repair_cost(35);
    put(&mut win, 0, Some(high_penalty), false);
    win.update_item_name("Capped", false, &items, &enchs);
    assert_eq!(win.maximum_cost, REPAIR_COST_E_CAP39);
    assert_eq!(win.output_slot, decode_stack(REPAIR_OUT_E_CAP39));
    let mut named_sword = ItemStack::new(276, 1, 0);
    named_sword.set_stack_display_name("Old");
    put(&mut win, 0, Some(named_sword), false);
    win.update_item_name("", false, &items, &enchs);
    assert_eq!(win.maximum_cost, REPAIR_COST_E_CLEAR);
    assert_eq!(win.output_slot, decode_stack(REPAIR_OUT_E_CLEAR));

    // Case F: 40-level limit in survival vs creative
    let mut exp_sword = ItemStack::new(276, 1, 500);
    exp_sword.set_repair_cost(39);
    put(&mut win, 0, Some(exp_sword), false);
    put(&mut win, 1, Some(ItemStack::new(264, 1, 0)), false);
    assert_eq!(win.maximum_cost, REPAIR_COST_F);
    assert_eq!(win.output_slot, decode_stack(REPAIR_OUT_F));
    win.update_repair_output(true, &items, &enchs);
    assert_eq!(win.maximum_cost, REPAIR_COST_F_CREATIVE);
    assert_eq!(win.output_slot, decode_stack(REPAIR_OUT_F_CREATIVE));

    // Case G: Anvil damage (0 -> 1) and shatter (2 -> air, aux 1020)
    win.update_item_name("", false, &items, &enchs);
    put(&mut win, 0, Some(ItemStack::new(278, 1, 100)), false);
    put(&mut win, 1, Some(ItemStack::new(264, 1, 0)), false);
    win.experience_level = 30;
    win.slot_click(&mut inv, 2, 0, 0, false, &items, &recipes, &ctx, &enchs);
    inv.cursor = None;
    let _ = std::mem::take(&mut win.level_delta);
    let mut player_rand = JavaRandom::new(REPAIR_HIT_SEED);
    for _ in 0..std::mem::take(&mut win.pending_uses) {
        let aux = if anvil_present && player_rand.next_float() < 0.12 {
            let dmg = (anvil_meta >> 2) + 1;
            if dmg > 2 {
                anvil_present = false;
                1020
            } else {
                anvil_meta = (anvil_meta & 3) | (dmg << 2);
                1021
            }
        } else {
            1021
        };
        assert_eq!(aux, REPAIR_AUX_DAMAGED);
    }
    assert_eq!(anvil_meta, REPAIR_META_DAMAGED);

    anvil_meta = 1 | (2 << 2);
    anvil_present = true;
    put(&mut win, 0, Some(ItemStack::new(278, 1, 100)), false);
    put(&mut win, 1, Some(ItemStack::new(264, 1, 0)), false);
    win.slot_click(&mut inv, 2, 0, 0, false, &items, &recipes, &ctx, &enchs);
    inv.cursor = None;
    let mut player_rand = JavaRandom::new(REPAIR_HIT_SEED);
    for _ in 0..std::mem::take(&mut win.pending_uses) {
        let aux = if anvil_present && player_rand.next_float() < 0.12 {
            let dmg = (anvil_meta >> 2) + 1;
            if dmg > 2 {
                anvil_present = false;
                1020
            } else {
                anvil_meta = (anvil_meta & 3) | (dmg << 2);
                1021
            }
        } else {
            1021
        };
        assert_eq!(aux, REPAIR_AUX_BROKEN);
    }
    assert_eq!(if anvil_present { 145 } else { 0 }, REPAIR_BLOCK_BROKEN);
}
