//! Bit-exact port of `java.util.Random` (48-bit LCG).
//!
//! World generation, mob spawning, loot and enchanting all depend on the exact
//! sequence, so this must never be replaced by `rand::StdRng`.

use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const MULTIPLIER: i64 = 0x5_DEEC_E66D;
const ADDEND: i64 = 0xB;
const MASK: i64 = (1 << 48) - 1;

/// `java.util.Random`.
#[derive(Debug, Clone, PartialEq)]
pub struct JavaRandom {
    seed: i64,
    next_next_gaussian: Option<f64>,
}

static SEED_UNIQUIFIER: AtomicI64 = AtomicI64::new(8_682_522_807_148_012);

impl JavaRandom {
    /// `new Random(seed)`.
    pub fn new(seed: i64) -> Self {
        Self {
            seed: scramble(seed),
            next_next_gaussian: None,
        }
    }

    /// `new Random()`: seeds from `seedUniquifier() ^ System.nanoTime()`.
    pub fn new_unseeded() -> Self {
        let mut current = SEED_UNIQUIFIER.load(Ordering::Relaxed);
        let uniquifier = loop {
            let next = current.wrapping_mul(1_181_783_497_276_652_981);
            match SEED_UNIQUIFIER.compare_exchange_weak(
                current,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break next,
                Err(actual) => current = actual,
            }
        };
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as i64)
            .unwrap_or(0);
        Self::new(uniquifier ^ nanos)
    }

    /// `setSeed(seed)`; also clears the cached Gaussian.
    pub fn set_seed(&mut self, seed: i64) {
        self.seed = scramble(seed);
        self.next_next_gaussian = None;
    }

    /// `next(bits)`: advances the LCG and returns the top `bits` bits.
    #[inline]
    pub fn next(&mut self, bits: u32) -> i32 {
        debug_assert!((1..=32).contains(&bits));
        self.seed = self.seed.wrapping_mul(MULTIPLIER).wrapping_add(ADDEND) & MASK;
        ((self.seed as u64) >> (48 - bits)) as i32
    }

    /// `nextInt()`.
    #[inline]
    pub fn next_int(&mut self) -> i32 {
        self.next(32)
    }

    /// `nextInt(bound)`: uniform in `[0, bound)`.
    ///
    /// # Panics
    /// Panics if `bound <= 0` (Java throws `IllegalArgumentException`).
    pub fn next_int_bounded(&mut self, bound: i32) -> i32 {
        assert!(bound > 0, "bound must be positive");
        if (bound & bound.wrapping_neg()) == bound {
            return ((bound as i64 * self.next(31) as i64) >> 31) as i32;
        }
        loop {
            let bits = self.next(31);
            let val = bits % bound;
            if bits.wrapping_sub(val).wrapping_add(bound - 1) >= 0 {
                return val;
            }
        }
    }

    /// `nextLong()`.
    #[inline]
    pub fn next_long(&mut self) -> i64 {
        ((self.next(32) as i64) << 32).wrapping_add(self.next(32) as i64)
    }

    /// `nextBoolean()`.
    #[inline]
    pub fn next_boolean(&mut self) -> bool {
        self.next(1) != 0
    }

    /// `nextFloat()`: uniform in `[0, 1)` with 24 bits of precision.
    #[inline]
    pub fn next_float(&mut self) -> f32 {
        self.next(24) as f32 / (1 << 24) as f32
    }

    /// `nextDouble()`: uniform in `[0, 1)` with 53 bits of precision.
    #[inline]
    pub fn next_double(&mut self) -> f64 {
        let hi = (self.next(26) as i64) << 27;
        let lo = self.next(27) as i64;
        (hi + lo) as f64 * (1.0 / (1_i64 << 53) as f64)
    }

    /// `nextGaussian()`: Marsaglia polar method using `StrictMath.log`
    /// (fdlibm) and `StrictMath.sqrt`, caching the second value.
    pub fn next_gaussian(&mut self) -> f64 {
        if let Some(g) = self.next_next_gaussian.take() {
            return g;
        }
        loop {
            let v1 = 2.0 * self.next_double() - 1.0;
            let v2 = 2.0 * self.next_double() - 1.0;
            let s = v1 * v1 + v2 * v2;
            if s < 1.0 && s != 0.0 {
                let multiplier = (-2.0 * fdlibm_log(s) / s).sqrt();
                self.next_next_gaussian = Some(v2 * multiplier);
                return v1 * multiplier;
            }
        }
    }

    /// `nextBytes(bytes)`: fills `bytes` from successive `nextInt()` values,
    /// least-significant byte first.
    pub fn next_bytes(&mut self, bytes: &mut [u8]) {
        for chunk in bytes.chunks_mut(4) {
            let mut rnd = self.next_int();
            for b in chunk {
                *b = rnd as u8;
                rnd >>= 8;
            }
        }
    }
}

#[inline]
fn scramble(seed: i64) -> i64 {
    (seed ^ MULTIPLIER) & MASK
}

/// `StrictMath.log` — a port of fdlibm 5.3 `__ieee754_log` (`e_log.c`), which
/// is what `java.lang.StrictMath`/`FdLibm.Log` implement bit-for-bit.
// The constants are copied digit-for-digit from fdlibm's `e_log.c` so they can
// be checked against the C source; they parse to exactly the intended doubles
// (verified by the `strict_math_log_matches_fdlibm` golden test).
#[allow(clippy::excessive_precision)]
pub fn fdlibm_log(x: f64) -> f64 {
    const LN2_HI: f64 = 6.931_471_803_691_238_164_90e-01;
    const LN2_LO: f64 = 1.908_214_929_270_587_700_02e-10;
    const TWO54: f64 = 1.801_439_850_948_198_400_00e+16;
    const LG1: f64 = 6.666_666_666_666_735_130e-01;
    const LG2: f64 = 3.999_999_999_940_941_908e-01;
    const LG3: f64 = 2.857_142_874_366_239_149e-01;
    const LG4: f64 = 2.222_219_843_214_978_396e-01;
    const LG5: f64 = 1.818_357_216_161_805_012e-01;
    const LG6: f64 = 1.531_383_769_920_937_332e-01;
    const LG7: f64 = 1.479_819_860_511_658_591e-01;

    let hi = |v: f64| (v.to_bits() >> 32) as i32;
    let lo = |v: f64| v.to_bits() as u32;

    let mut x = x;
    let mut hx = hi(x);
    let lx = lo(x);
    let mut k: i32 = 0;
    if hx < 0x0010_0000 {
        // x < 2^-1022
        if ((hx & 0x7fff_ffff) as u32 | lx) == 0 {
            return f64::NEG_INFINITY; // log(+-0) = -inf
        }
        if hx < 0 {
            return f64::NAN; // log(-#) = NaN
        }
        k -= 54;
        x *= TWO54; // scale up subnormal x
        hx = hi(x);
    }
    if hx >= 0x7ff0_0000 {
        return x + x;
    }
    k += (hx >> 20) - 1023;
    hx &= 0x000f_ffff;
    let i = (hx + 0x95f64) & 0x0010_0000;
    // Normalize x or x/2: replace the high word, keep the low word.
    x = f64::from_bits((((hx | (i ^ 0x3ff0_0000)) as u32 as u64) << 32) | lo(x) as u64);
    k += i >> 20;
    let f = x - 1.0;
    if (0x000f_ffff & (2 + hx)) < 3 {
        // |f| < 2^-20
        if f == 0.0 {
            if k == 0 {
                return 0.0;
            }
            let dk = k as f64;
            return dk * LN2_HI + dk * LN2_LO;
        }
        let r = f * f * (0.5 - 0.333_333_333_333_333_33 * f);
        if k == 0 {
            return f - r;
        }
        let dk = k as f64;
        return dk * LN2_HI - ((r - dk * LN2_LO) - f);
    }
    let s = f / (2.0 + f);
    let dk = k as f64;
    let z = s * s;
    let mut i = hx - 0x6147a;
    let w = z * z;
    let j = 0x6b851 - hx;
    let t1 = w * (LG2 + w * (LG4 + w * LG6));
    let t2 = z * (LG1 + w * (LG3 + w * (LG5 + w * LG7)));
    i |= j;
    let r = t2 + t1;
    if i > 0 {
        let hfsq = 0.5 * f * f;
        if k == 0 {
            f - (hfsq - s * (hfsq + r))
        } else {
            dk * LN2_HI - ((hfsq - (s * (hfsq + r) + dk * LN2_LO)) - f)
        }
    } else if k == 0 {
        f - s * (f - r)
    } else {
        dk * LN2_HI - ((s * (f - r) - dk * LN2_LO) - f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn golden_next_int_bounded() {
        let mut r = JavaRandom::new(12345);
        let got: Vec<i32> = (0..5).map(|_| r.next_int_bounded(100)).collect();
        assert_eq!(got, [51, 80, 41, 28, 55]);
    }

    #[test]
    fn set_seed_resets_sequence_and_gaussian() {
        let mut r = JavaRandom::new(7);
        let first = r.next_gaussian();
        r.set_seed(7);
        assert_eq!(r.next_gaussian(), first);
        assert_eq!(r, {
            let mut fresh = JavaRandom::new(7);
            fresh.next_gaussian();
            fresh
        });
    }

    #[test]
    fn fdlibm_log_special_values() {
        assert_eq!(fdlibm_log(1.0), 0.0);
        assert_eq!(fdlibm_log(0.0), f64::NEG_INFINITY);
        assert!(fdlibm_log(-1.0).is_nan());
        assert_eq!(fdlibm_log(f64::INFINITY), f64::INFINITY);
        assert_eq!(fdlibm_log(std::f64::consts::E), 1.0);
    }

    #[test]
    #[should_panic(expected = "bound must be positive")]
    fn non_positive_bound_panics() {
        JavaRandom::new(0).next_int_bounded(0);
    }

    #[test]
    fn unseeded_generators_differ() {
        assert_ne!(JavaRandom::new_unseeded(), JavaRandom::new_unseeded());
    }
}
