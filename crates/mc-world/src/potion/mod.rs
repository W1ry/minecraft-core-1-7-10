//! Potion damage bit logic (`PotionHelper`) and vanilla potion definitions.
//!
//! Client-only rendering/localization helpers (`calcPotionLiquidColor`,
//! `func_77915_a`, `func_77909_a`, `func_77905_c`, `func_82817_b`) are omitted
//! because the headless server does not render potion liquids or tooltips.

/// `PotionHelper.sugarEffect`
pub const SUGAR_EFFECT: &str = "-0+1-2-3&4-4+13";
/// `PotionHelper.ghastTearEffect`
pub const GHAST_TEAR_EFFECT: &str = "+0-1-2-3&4-4+13";
/// `PotionHelper.spiderEyeEffect`
pub const SPIDER_EYE_EFFECT: &str = "-0-1+2-3&4-4+13";
/// `PotionHelper.fermentedSpiderEyeEffect`
pub const FERMENTED_SPIDER_EYE_EFFECT: &str = "-0+3-4+13";
/// `PotionHelper.speckledMelonEffect`
pub const SPECKLED_MELON_EFFECT: &str = "+0-1+2-3&4-4+13";
/// `PotionHelper.blazePowderEffect`
pub const BLAZE_POWDER_EFFECT: &str = "+0-1-2+3&4-4+13";
/// `PotionHelper.magmaCreamEffect`
pub const MAGMA_CREAM_EFFECT: &str = "+0+1-2-3&4-4+13";
/// `PotionHelper.redstoneEffect`
pub const REDSTONE_EFFECT: &str = "-5+6-7";
/// `PotionHelper.glowstoneEffect`
pub const GLOWSTONE_EFFECT: &str = "+5-6-7";
/// `PotionHelper.gunpowderEffect`
pub const GUNPOWDER_EFFECT: &str = "+14&13-13";
/// `PotionHelper.goldenCarrotEffect`
pub const GOLDEN_CARROT_EFFECT: &str = "-0+1+2-3+13&4-4";
/// `PotionHelper.field_151423_m` (pufferfish)
pub const PUFFERFISH_EFFECT: &str = "+0-1+2+3+13&4-4";
/// `Items.nether_wart` potion effect string.
pub const NETHER_WART_EFFECT: &str = "+4";

/// One decoded potion effect from `PotionHelper.getPotionEffects`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PotionEffect {
    pub id: u8,
    pub duration: i32,
    pub amplifier: i32,
    pub is_splash: bool,
}

#[derive(Debug, Clone, Copy)]
struct PotionDef {
    id: u8,
    effectiveness: f64,
    instant: bool,
    usable: bool,
    requirement: Option<&'static str>,
    amplifier: Option<&'static str>,
}

/// Vanilla `Potion.potionTypes` entries that participate in `PotionHelper`.
const POTIONS: &[PotionDef] = &[
    PotionDef {
        id: 1, // moveSpeed
        effectiveness: 1.0,
        instant: false,
        usable: false,
        requirement: Some("!0 & 1 & !2 & !3 & 1+6"),
        amplifier: Some("5"),
    },
    PotionDef {
        id: 2, // moveSlowdown
        effectiveness: 0.5,
        instant: false,
        usable: false,
        requirement: Some("!0 & 1 & !2 & 3 & 3+6"),
        amplifier: None,
    },
    PotionDef {
        id: 3, // digSpeed
        effectiveness: 1.5,
        instant: false,
        usable: false,
        requirement: None,
        amplifier: Some("5"),
    },
    PotionDef {
        id: 5, // damageBoost
        effectiveness: 1.0,
        instant: false,
        usable: false,
        requirement: Some("0 & !1 & !2 & 3 & 3+6"),
        amplifier: Some("5"),
    },
    PotionDef {
        id: 6, // heal
        effectiveness: 1.0,
        instant: true,
        usable: false,
        requirement: Some("0 & !1 & 2 & !3"),
        amplifier: Some("5"),
    },
    PotionDef {
        id: 7, // harm
        effectiveness: 0.5,
        instant: true,
        usable: false,
        requirement: Some("!0 & !1 & 2 & 3"),
        amplifier: Some("5"),
    },
    PotionDef {
        id: 10, // regeneration
        effectiveness: 0.25,
        instant: false,
        usable: false,
        requirement: Some("0 & !1 & !2 & !3 & 0+6"),
        amplifier: Some("5"),
    },
    PotionDef {
        id: 11, // resistance
        effectiveness: 1.0,
        instant: false,
        usable: false,
        requirement: None,
        amplifier: Some("5"),
    },
    PotionDef {
        id: 12, // fireResistance
        effectiveness: 1.0,
        instant: false,
        usable: false,
        requirement: Some("0 & 1 & !2 & !3 & 0+6"),
        amplifier: None,
    },
    PotionDef {
        id: 13, // waterBreathing
        effectiveness: 1.0,
        instant: false,
        usable: false,
        requirement: Some("0 & !1 & 2 & 3 & 2+6"),
        amplifier: None,
    },
    PotionDef {
        id: 14, // invisibility
        effectiveness: 1.0,
        instant: false,
        usable: false,
        requirement: Some("!0 & 1 & 2 & 3 & 2+6"),
        amplifier: None,
    },
    PotionDef {
        id: 16, // nightVision
        effectiveness: 1.0,
        instant: false,
        usable: false,
        requirement: Some("!0 & 1 & 2 & !3 & 2+6"),
        amplifier: None,
    },
    PotionDef {
        id: 18, // weakness
        effectiveness: 0.5,
        instant: false,
        usable: false,
        requirement: Some("!0 & !1 & !2 & 3 & 3+6"),
        amplifier: None,
    },
    PotionDef {
        id: 19, // poison
        effectiveness: 0.25,
        instant: false,
        usable: false,
        requirement: Some("!0 & !1 & 2 & !3 & 2+6"),
        amplifier: Some("5"),
    },
];

/// `ItemPotion.isSplash(damage)`
#[must_use]
pub const fn is_splash(damage: i32) -> bool {
    (damage & 16384) != 0
}

/// `Item.getPotionEffect(stack)` / `ItemFishFood.getPotionEffect(stack)`.
#[must_use]
pub fn ingredient_effect(item_name: &str, damage: i32) -> Option<&'static str> {
    match item_name {
        "minecraft:gunpowder" => Some(GUNPOWDER_EFFECT),
        "minecraft:redstone" => Some(REDSTONE_EFFECT),
        "minecraft:glowstone_dust" => Some(GLOWSTONE_EFFECT),
        "minecraft:sugar" => Some(SUGAR_EFFECT),
        "minecraft:ghast_tear" => Some(GHAST_TEAR_EFFECT),
        "minecraft:nether_wart" => Some(NETHER_WART_EFFECT),
        "minecraft:spider_eye" => Some(SPIDER_EYE_EFFECT),
        "minecraft:fermented_spider_eye" => Some(FERMENTED_SPIDER_EYE_EFFECT),
        "minecraft:blaze_powder" => Some(BLAZE_POWDER_EFFECT),
        "minecraft:magma_cream" => Some(MAGMA_CREAM_EFFECT),
        "minecraft:speckled_melon" => Some(SPECKLED_MELON_EFFECT),
        "minecraft:golden_carrot" => Some(GOLDEN_CARROT_EFFECT),
        "minecraft:fish" | "minecraft:cooked_fished" if damage == 3 => Some(PUFFERFISH_EFFECT),
        _ => None,
    }
}

/// `Item.isPotionIngredient(stack)`
#[must_use]
pub fn is_potion_ingredient(item_name: &str, damage: i32) -> bool {
    ingredient_effect(item_name, damage).is_some()
}

/// `PotionHelper.checkFlag(damage, bit)`
#[must_use]
pub const fn check_flag(damage: i32, bit: i32) -> bool {
    (damage & 1i32.wrapping_shl(bit as u32)) != 0
}

/// `PotionHelper.isFlagSet(damage, bit)`
#[must_use]
pub const fn is_flag_set(damage: i32, bit: i32) -> i32 {
    if check_flag(damage, bit) { 1 } else { 0 }
}

/// `PotionHelper.isFlagUnset(damage, bit)`
#[must_use]
const fn is_flag_unset(damage: i32, bit: i32) -> i32 {
    if check_flag(damage, bit) { 0 } else { 1 }
}

/// `PotionHelper.countSetFlags(damage)`
#[must_use]
const fn count_set_flags(mut damage: i32) -> i32 {
    let mut count = 0;
    while damage > 0 {
        damage &= damage - 1;
        count += 1;
    }
    count
}

/// `PotionHelper.func_77904_a`
#[allow(clippy::too_many_arguments)]
const fn eval_term(
    is_unset: bool,
    is_mult: bool,
    is_neg: bool,
    cmp_op: i32,
    bit_or_count: i32,
    mult: i32,
    damage: i32,
) -> i32 {
    let mut val = 0;
    if is_unset {
        val = is_flag_unset(damage, bit_or_count);
    } else if cmp_op != -1 {
        let count = count_set_flags(damage);
        let matched = match cmp_op {
            0 => count == bit_or_count,
            1 => count > bit_or_count,
            2 => count < bit_or_count,
            _ => false,
        };
        if matched {
            val = 1;
        }
    } else {
        val = is_flag_set(damage, bit_or_count);
    }

    if is_mult {
        val *= mult;
    }
    if is_neg {
        val *= -1;
    }
    val
}

/// `PotionHelper.parsePotionEffects`
fn parse_potion_effects(expr: &str, start: usize, end: usize, damage: i32) -> i32 {
    if start >= expr.len() || start >= end {
        return 0;
    }

    let bytes = expr.as_bytes();
    if let Some(rel) = bytes[start..].iter().position(|&b| b == b'|') {
        let idx = start + rel;
        if idx < end {
            let lhs = if idx > start {
                parse_potion_effects(expr, start, idx - 1, damage)
            } else {
                0
            };
            if lhs > 0 {
                return lhs;
            }
            let rhs = parse_potion_effects(expr, idx + 1, end, damage);
            return if rhs > 0 { rhs } else { 0 };
        }
    }

    if let Some(rel) = bytes[start..].iter().position(|&b| b == b'&') {
        let idx = start + rel;
        if idx < end {
            let lhs = if idx > start {
                parse_potion_effects(expr, start, idx - 1, damage)
            } else {
                0
            };
            if lhs <= 0 {
                return 0;
            }
            let rhs = parse_potion_effects(expr, idx + 1, end, damage);
            return if rhs <= 0 { 0 } else { lhs.max(rhs) };
        }
    }

    let mut is_mult_mode = false;
    let mut has_mult = false;
    let mut has_num = false;
    let mut is_unset = false;
    let mut is_neg = false;
    let mut cmp_op = -1;
    let mut num = 0;
    let mut mult = 0;
    let mut total = 0;

    for &b in &bytes[start..end] {
        if b.is_ascii_digit() {
            if is_mult_mode {
                mult = i32::from(b - b'0');
                has_mult = true;
            } else {
                num = num * 10 + i32::from(b - b'0');
                has_num = true;
            }
        } else if b == b'*' {
            is_mult_mode = true;
        } else if b == b'!' {
            if has_num {
                total += eval_term(is_unset, has_mult, is_neg, cmp_op, num, mult, damage);
                is_neg = false;
                is_mult_mode = false;
                has_mult = false;
                has_num = false;
                mult = 0;
                num = 0;
                cmp_op = -1;
            }
            is_unset = true;
        } else if b == b'-' {
            if has_num {
                total += eval_term(is_unset, has_mult, is_neg, cmp_op, num, mult, damage);
                is_unset = false;
                is_mult_mode = false;
                has_mult = false;
                has_num = false;
                mult = 0;
                num = 0;
                cmp_op = -1;
            }
            is_neg = true;
        } else if b != b'=' && b != b'<' && b != b'>' {
            if b == b'+' && has_num {
                total += eval_term(is_unset, has_mult, is_neg, cmp_op, num, mult, damage);
                is_unset = false;
                is_neg = false;
                is_mult_mode = false;
                has_mult = false;
                has_num = false;
                mult = 0;
                num = 0;
                cmp_op = -1;
            }
        } else {
            if has_num {
                total += eval_term(is_unset, has_mult, is_neg, cmp_op, num, mult, damage);
                is_unset = false;
                is_neg = false;
                is_mult_mode = false;
                has_mult = false;
                has_num = false;
                mult = 0;
                num = 0;
                cmp_op = -1;
            }

            if b == b'=' {
                cmp_op = 0;
            } else if b == b'<' {
                cmp_op = 2;
            } else if b == b'>' {
                cmp_op = 1;
            }
        }
    }

    if has_num {
        total += eval_term(is_unset, has_mult, is_neg, cmp_op, num, mult, damage);
    }

    total
}

/// `PotionHelper.getPotionEffects(damage, includeUnusable)`
#[must_use]
pub fn get_potion_effects(damage: i32, include_unusable: bool) -> Vec<PotionEffect> {
    let mut effects = Vec::new();
    let splash = is_splash(damage);

    for potion in POTIONS {
        if !potion.usable || include_unusable {
            if let Some(req) = potion.requirement {
                let mut duration = parse_potion_effects(req, 0, req.len(), damage);
                if duration > 0 {
                    let mut amplifier = 0;
                    if let Some(amp_expr) = potion.amplifier {
                        amplifier = parse_potion_effects(amp_expr, 0, amp_expr.len(), damage);
                        if amplifier < 0 {
                            amplifier = 0;
                        }
                    }

                    if potion.instant {
                        duration = 1;
                    } else {
                        duration = 1200 * (duration * 3 + (duration - 1) * 2);
                        duration >>= amplifier;
                        duration =
                            (f64::from(duration) * potion.effectiveness + 0.5).floor() as i32;

                        if splash {
                            duration = (f64::from(duration) * 0.75 + 0.5 + 0.5).floor() as i32;
                        }
                    }

                    effects.push(PotionEffect {
                        id: potion.id,
                        duration,
                        amplifier,
                        is_splash: splash,
                    });
                }
            }
        }
    }

    effects
}

/// `PotionHelper.brewBitOperations`
const fn brew_bit_operations(
    mut damage: i32,
    bit: i32,
    is_clear: bool,
    is_toggle: bool,
    is_require: bool,
) -> i32 {
    let mask = 1i32.wrapping_shl(bit as u32);
    if is_require {
        if !check_flag(damage, bit) {
            return 0;
        }
    } else if is_clear {
        damage &= !mask;
    } else if is_toggle {
        if (damage & mask) == 0 {
            damage |= mask;
        } else {
            damage &= !mask;
        }
    } else {
        damage |= mask;
    }
    damage
}

/// `PotionHelper.applyIngredient(damage, ingredient)`
#[must_use]
pub fn apply_ingredient(mut damage: i32, ingredient: &str) -> i32 {
    let mut has_num = false;
    let mut is_toggle = false;
    let mut is_clear = false;
    let mut is_require = false;
    let mut num = 0;

    for &b in ingredient.as_bytes() {
        if b.is_ascii_digit() {
            num = num * 10 + i32::from(b - b'0');
            has_num = true;
        } else if b == b'!' {
            if has_num {
                damage = brew_bit_operations(damage, num, is_clear, is_toggle, is_require);
                is_require = false;
                is_clear = false;
                has_num = false;
                num = 0;
            }
            is_toggle = true;
        } else if b == b'-' {
            if has_num {
                damage = brew_bit_operations(damage, num, is_clear, is_toggle, is_require);
                is_require = false;
                is_toggle = false;
                has_num = false;
                num = 0;
            }
            is_clear = true;
        } else if b == b'+' {
            if has_num {
                damage = brew_bit_operations(damage, num, is_clear, is_toggle, is_require);
                is_require = false;
                is_toggle = false;
                is_clear = false;
                has_num = false;
                num = 0;
            }
        } else if b == b'&' {
            if has_num {
                damage = brew_bit_operations(damage, num, is_clear, is_toggle, is_require);
                is_toggle = false;
                is_clear = false;
                has_num = false;
                num = 0;
            }
            is_require = true;
        }
    }

    if has_num {
        damage = brew_bit_operations(damage, num, is_clear, is_toggle, is_require);
    }

    damage & 32767
}
