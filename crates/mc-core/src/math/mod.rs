//! `net.minecraft.util.MathHelper` and stack-allocated geometry.
//!
//! Every function reproduces the Java integer/float semantics exactly:
//! float-to-int casts saturate (NaN becomes 0, as in Java), and integer
//! arithmetic that can overflow in Java wraps here too.

mod aabb;
mod coords;
mod entity_size;
mod vec3;

pub use aabb::{AxisAlignedBB, Intercept};
pub use coords::{ChunkCoordIntPair, ChunkCoordinates, ChunkPosition};
pub use entity_size::EntitySize;
pub use vec3::Vec3;

use std::sync::LazyLock;

use crate::random::JavaRandom;

/// Number of entries in [`SIN_TABLE`].
pub const SIN_TABLE_SIZE: usize = 65536;

/// `MathHelper.SIN_TABLE`: `(float) Math.sin(i * PI * 2 / 65536)`.
pub static SIN_TABLE: LazyLock<Box<[f32; SIN_TABLE_SIZE]>> = LazyLock::new(|| {
    let mut table = Box::new([0.0_f32; SIN_TABLE_SIZE]);
    for (i, slot) in table.iter_mut().enumerate() {
        *slot = ((i as f64) * std::f64::consts::PI * 2.0 / 65536.0).sin() as f32;
    }
    table
});

/// `MathHelper.sin`: table lookup, `SIN_TABLE[(int)(x * 10430.378F) & 65535]`.
#[inline]
pub fn sin(x: f32) -> f32 {
    SIN_TABLE[((x * 10430.378_f32) as i32 & 65535) as usize]
}

/// `MathHelper.cos`: `SIN_TABLE[(int)(x * 10430.378F + 16384.0F) & 65535]`.
#[inline]
pub fn cos(x: f32) -> f32 {
    SIN_TABLE[((x * 10430.378_f32 + 16384.0_f32) as i32 & 65535) as usize]
}

/// `MathHelper.sqrt_float`: square root computed in `f64`, rounded to `f32`.
#[inline]
pub fn sqrt_float(x: f32) -> f32 {
    (x as f64).sqrt() as f32
}

/// `MathHelper.sqrt_double`: square root rounded to `f32`.
#[inline]
pub fn sqrt_double(x: f64) -> f32 {
    x.sqrt() as f32
}

/// `MathHelper.floor_float`.
#[inline]
pub fn floor_float(x: f32) -> i32 {
    let i = x as i32;
    if x < i as f32 { i.wrapping_sub(1) } else { i }
}

/// `MathHelper.truncateDoubleToInt`: `(int)(x + 1024.0) - 1024`.
#[inline]
pub fn truncate_double_to_int(x: f64) -> i32 {
    ((x + 1024.0) as i32).wrapping_sub(1024)
}

/// `MathHelper.floor_double`.
#[inline]
pub fn floor_double(x: f64) -> i32 {
    let i = x as i32;
    if x < i as f64 { i.wrapping_sub(1) } else { i }
}

/// `MathHelper.floor_double_long`.
#[inline]
pub fn floor_double_long(x: f64) -> i64 {
    let i = x as i64;
    if x < i as f64 { i.wrapping_sub(1) } else { i }
}

/// `MathHelper.func_154353_e` (later mappings: `absFloor`):
/// `(int)(x >= 0 ? x : -x + 1)`.
#[inline]
pub fn abs_floor(x: f64) -> i32 {
    (if x >= 0.0 { x } else { -x + 1.0 }) as i32
}

/// `MathHelper.abs` (returns `-0.0` unchanged, like Java).
#[inline]
pub fn abs(x: f32) -> f32 {
    if x >= 0.0 { x } else { -x }
}

/// `MathHelper.abs_int` (`abs(i32::MIN)` stays `i32::MIN`).
#[inline]
pub fn abs_int(x: i32) -> i32 {
    if x >= 0 { x } else { x.wrapping_neg() }
}

/// `MathHelper.ceiling_float_int`.
#[inline]
pub fn ceiling_float_int(x: f32) -> i32 {
    let i = x as i32;
    if x > i as f32 { i.wrapping_add(1) } else { i }
}

/// `MathHelper.ceiling_double_int`.
#[inline]
pub fn ceiling_double_int(x: f64) -> i32 {
    let i = x as i32;
    if x > i as f64 { i.wrapping_add(1) } else { i }
}

/// `MathHelper.clamp_int`.
#[inline]
pub fn clamp_int(x: i32, min: i32, max: i32) -> i32 {
    if x < min {
        min
    } else if x > max {
        max
    } else {
        x
    }
}

/// `MathHelper.clamp_float` (NaN passes through, like Java).
#[inline]
pub fn clamp_float(x: f32, min: f32, max: f32) -> f32 {
    if x < min {
        min
    } else if x > max {
        max
    } else {
        x
    }
}

/// `MathHelper.clamp_double` (NaN passes through, like Java).
#[inline]
pub fn clamp_double(x: f64, min: f64, max: f64) -> f64 {
    if x < min {
        min
    } else if x > max {
        max
    } else {
        x
    }
}

/// `MathHelper.denormalizeClamp`: linear interpolation clamped to `[a, b]`.
#[inline]
pub fn denormalize_clamp(a: f64, b: f64, t: f64) -> f64 {
    if t < 0.0 {
        a
    } else if t > 1.0 {
        b
    } else {
        a + (b - a) * t
    }
}

/// `MathHelper.abs_max`: the larger of the two absolute values.
#[inline]
pub fn abs_max(a: f64, b: f64) -> f64 {
    let a = if a < 0.0 { -a } else { a };
    let b = if b < 0.0 { -b } else { b };
    if a > b { a } else { b }
}

/// `MathHelper.bucketInt`: floor division for the given bucket size.
///
/// # Panics
/// Panics when `bucket == 0`, where Java throws `ArithmeticException`.
#[inline]
pub fn bucket_int(value: i32, bucket: i32) -> i32 {
    if value < 0 {
        value
            .wrapping_neg()
            .wrapping_sub(1)
            .wrapping_div(bucket)
            .wrapping_neg()
            .wrapping_sub(1)
    } else {
        value.wrapping_div(bucket)
    }
}

/// `MathHelper.stringNullOrLengthZero`.
#[inline]
pub fn string_null_or_length_zero(s: Option<&str>) -> bool {
    s.is_none_or(str::is_empty)
}

/// `MathHelper.getRandomIntegerInRange`: uniform in `[min, max]`.
pub fn get_random_integer_in_range(rand: &mut JavaRandom, min: i32, max: i32) -> i32 {
    if min >= max {
        min
    } else {
        rand.next_int_bounded(max.wrapping_sub(min).wrapping_add(1))
            .wrapping_add(min)
    }
}

/// `MathHelper.randomFloatClamp`: uniform in `[min, max)`.
pub fn random_float_clamp(rand: &mut JavaRandom, min: f32, max: f32) -> f32 {
    if min >= max {
        min
    } else {
        rand.next_float() * (max - min) + min
    }
}

/// `MathHelper.getRandomDoubleInRange`: uniform in `[min, max)`.
pub fn get_random_double_in_range(rand: &mut JavaRandom, min: f64, max: f64) -> f64 {
    if min >= max {
        min
    } else {
        rand.next_double() * (max - min) + min
    }
}

/// `MathHelper.average` (the sum wraps like a Java `long`; empty input gives NaN).
pub fn average(values: &[i64]) -> f64 {
    let sum = values.iter().fold(0_i64, |acc, v| acc.wrapping_add(*v));
    sum as f64 / values.len() as f64
}

/// `MathHelper.wrapAngleTo180_float`: wraps degrees into `[-180, 180)`.
#[inline]
pub fn wrap_angle_to_180_float(angle: f32) -> f32 {
    let mut a = angle % 360.0;
    if a >= 180.0 {
        a -= 360.0;
    }
    if a < -180.0 {
        a += 360.0;
    }
    a
}

/// `MathHelper.wrapAngleTo180_double`: wraps degrees into `[-180, 180)`.
#[inline]
pub fn wrap_angle_to_180_double(angle: f64) -> f64 {
    let mut a = angle % 360.0;
    if a >= 180.0 {
        a -= 360.0;
    }
    if a < -180.0 {
        a += 360.0;
    }
    a
}

/// `MathHelper.roundUpToPowerOfTwo` (`0` maps to `0`, overflow wraps).
#[inline]
pub fn round_up_to_power_of_two(value: i32) -> i32 {
    let mut v = value.wrapping_sub(1);
    v |= v >> 1;
    v |= v >> 2;
    v |= v >> 4;
    v |= v >> 8;
    v |= v >> 16;
    v.wrapping_add(1)
}

#[inline]
fn is_power_of_two(value: i32) -> bool {
    value != 0 && (value & value.wrapping_sub(1)) == 0
}

const MULTIPLY_DE_BRUIJN_BIT_POSITION: [i32; 32] = [
    0, 1, 28, 2, 29, 14, 24, 3, 30, 22, 20, 15, 25, 17, 4, 8, 31, 27, 13, 23, 21, 19, 16, 7, 26,
    12, 18, 6, 11, 5, 10, 9,
];

fn calculate_log_base_two_de_bruijn(value: i32) -> i32 {
    let v = if is_power_of_two(value) {
        value
    } else {
        round_up_to_power_of_two(value)
    };
    let index = (((v as i64).wrapping_mul(125_613_361) >> 27) as i32) & 31;
    MULTIPLY_DE_BRUIJN_BIT_POSITION[index as usize]
}

/// `MathHelper.calculateLogBaseTwo`: `floor(log2(value))` for positive values.
pub fn calculate_log_base_two(value: i32) -> i32 {
    calculate_log_base_two_de_bruijn(value) - if is_power_of_two(value) { 0 } else { 1 }
}

/// `MathHelper.func_154354_b` (later mappings: `roundUp`): rounds `value` up
/// to a multiple of `interval` (away from zero for negative values).
pub fn round_up(value: i32, interval: i32) -> i32 {
    if interval == 0 {
        return 0;
    }
    let interval = if value < 0 {
        interval.wrapping_neg()
    } else {
        interval
    };
    let rem = value.wrapping_rem(interval);
    if rem == 0 {
        value
    } else {
        value.wrapping_add(interval).wrapping_sub(rem)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn golden_floor_double() {
        assert_eq!(floor_double(-0.1), -1);
        assert_eq!(floor_double(-1.0), -1);
        assert_eq!(floor_double(1.9), 1);
        assert_eq!(floor_double(f64::NAN), 0);
        assert_eq!(floor_double(1e20), i32::MAX);
        assert_eq!(floor_double(-1e20), i32::MAX, "Java: MIN_VALUE - 1 wraps");
    }

    #[test]
    fn golden_bucket_int() {
        assert_eq!(bucket_int(-1, 16), -1);
        assert_eq!(bucket_int(-16, 16), -1);
        assert_eq!(bucket_int(-17, 16), -2);
        assert_eq!(bucket_int(16, 16), 1);
    }

    #[test]
    fn sin_cos_use_the_table() {
        assert_eq!(sin(0.0), 0.0);
        assert_eq!(cos(0.0), 1.0);
        assert_eq!(SIN_TABLE[16384], 1.0);
        assert_eq!(sin(f32::NAN), 0.0);
    }

    #[test]
    fn power_of_two_helpers() {
        assert_eq!(round_up_to_power_of_two(0), 0);
        assert_eq!(round_up_to_power_of_two(1), 1);
        assert_eq!(round_up_to_power_of_two(17), 32);
        assert_eq!(calculate_log_base_two(1), 0);
        assert_eq!(calculate_log_base_two(16), 4);
        assert_eq!(calculate_log_base_two(17), 4);
        assert_eq!(round_up(5, 4), 8);
        assert_eq!(round_up(-5, 4), -8);
        assert_eq!(round_up(8, 4), 8);
        assert_eq!(round_up(3, 0), 0);
    }

    #[test]
    fn wrap_angles() {
        assert_eq!(wrap_angle_to_180_float(190.0), -170.0);
        assert_eq!(wrap_angle_to_180_float(-190.0), 170.0);
        assert_eq!(wrap_angle_to_180_float(180.0), -180.0);
        assert_eq!(wrap_angle_to_180_double(540.0), -180.0);
    }
}
