use mc_world::potion::{
    apply_ingredient, check_flag, get_potion_effects, ingredient_effect, is_flag_set,
    is_potion_ingredient,
};

use super::potion_vectors as v;

#[test]
fn potion_ingredients_match_vanilla() {
    for &(name, dmg, expected_effect) in v::INGREDIENTS {
        assert!(
            is_potion_ingredient(name, dmg),
            "expected ingredient: {name}:{dmg}"
        );
        assert_eq!(
            ingredient_effect(name, dmg),
            Some(expected_effect),
            "ingredient_effect mismatch for {name}:{dmg}"
        );
    }

    for &(name, dmg) in v::NON_INGREDIENTS {
        assert!(
            !is_potion_ingredient(name, dmg),
            "expected non-ingredient: {name}:{dmg}"
        );
        assert_eq!(ingredient_effect(name, dmg), None);
    }
}

#[test]
fn potion_check_flag_and_is_flag_set() {
    for dmg in [0, 1, 16, 8193, 8257, 16384, 32767] {
        for bit in 0..16 {
            let expected = (dmg & (1 << bit)) != 0;
            assert_eq!(check_flag(dmg, bit), expected);
            assert_eq!(is_flag_set(dmg, bit), i32::from(expected));
        }
    }
}

#[test]
fn potion_apply_ingredient_all_damages() {
    assert_eq!(v::APPLY_INGREDIENT_HEX.len(), 32768 / 64);
    for (chunk_idx, &hex) in v::APPLY_INGREDIENT_HEX.iter().enumerate() {
        let bytes = hex.as_bytes();
        let base = chunk_idx * 64;
        assert_eq!(bytes.len(), 64 * v::INGREDIENTS.len() * 4);
        for offset in 0..64 {
            let dmg = (base + offset) as i32;
            for (ing_idx, &(name, item_dmg, _)) in v::INGREDIENTS.iter().enumerate() {
                let pos = (offset * v::INGREDIENTS.len() + ing_idx) * 4;
                let expected =
                    i32::from_str_radix(std::str::from_utf8(&bytes[pos..pos + 4]).unwrap(), 16)
                        .unwrap();
                let effect = ingredient_effect(name, item_dmg).unwrap();
                let actual = apply_ingredient(dmg, effect);
                assert_eq!(
                    actual, expected,
                    "apply_ingredient({dmg}, {name}:{item_dmg} [{effect}])"
                );
            }
        }
    }
}

#[test]
fn potion_get_effects_all_damages() {
    let mut idx = 0;
    for dmg in 0u16..=32767 {
        let actual: Vec<(u8, i32, i32, bool)> = get_potion_effects(i32::from(dmg), false)
            .into_iter()
            .map(|e| (e.id, e.duration, e.amplifier, e.is_splash))
            .collect();

        if idx < v::POTION_EFFECTS.len() && v::POTION_EFFECTS[idx].0 == dmg {
            assert_eq!(
                actual.as_slice(),
                v::POTION_EFFECTS[idx].1,
                "get_potion_effects({dmg}, false)"
            );
            idx += 1;
        } else {
            assert!(
                actual.is_empty(),
                "expected empty effects for damage {dmg}, got {actual:?}"
            );
        }
    }
    assert_eq!(idx, v::POTION_EFFECTS.len());
}
