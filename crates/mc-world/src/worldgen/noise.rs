//! `NoiseGeneratorSimplex` (2D simplex noise) and `NoiseGeneratorPerlin`
//! (octaves of it), bit for bit.

use mc_core::JavaRandom;

/// The twelve gradients (only x and y are used in 2D).
const GRADIENTS: [[i32; 3]; 12] = [
    [1, 1, 0],
    [-1, 1, 0],
    [1, -1, 0],
    [-1, -1, 0],
    [1, 0, 1],
    [-1, 0, 1],
    [1, 0, -1],
    [-1, 0, -1],
    [0, 1, 1],
    [0, -1, 1],
    [0, 1, -1],
    [0, -1, -1],
];

/// `func_151607_a`: Java's floor, except that 0 (and every non-positive
/// whole number) goes one lower.
fn fast_floor(v: f64) -> i32 {
    if v > 0.0 { v as i32 } else { v as i32 - 1 }
}

fn dot(g: [i32; 3], x: f64, y: f64) -> f64 {
    f64::from(g[0]) * x + f64::from(g[1]) * y
}

/// `NoiseGeneratorSimplex`.
#[derive(Debug, Clone)]
pub struct Simplex {
    perm: [i32; 512],
    /// `field_151612_b`: x offset of the array form.
    pub x_offset: f64,
    /// `field_151613_c`: y offset of the array form.
    pub y_offset: f64,
    /// `field_151610_d` (unused in 2D).
    pub z_offset: f64,
}

impl Simplex {
    /// `new NoiseGeneratorSimplex(rand)`: three offsets, then the
    /// permutation shuffle.
    #[must_use]
    pub fn new(rand: &mut JavaRandom) -> Self {
        let x_offset = rand.next_double() * 256.0;
        let y_offset = rand.next_double() * 256.0;
        let z_offset = rand.next_double() * 256.0;
        let mut perm = [0i32; 512];
        for (i, p) in perm.iter_mut().take(256).enumerate() {
            *p = i as i32;
        }
        for i in 0..256usize {
            let j = (rand.next_int_bounded(256 - i as i32) + i as i32) as usize;
            perm.swap(i, j);
            perm[i + 256] = perm[i];
        }
        Self {
            perm,
            x_offset,
            y_offset,
            z_offset,
        }
    }

    fn skew() -> f64 {
        0.5 * (3.0_f64.sqrt() - 1.0)
    }

    fn unskew() -> f64 {
        (3.0 - 3.0_f64.sqrt()) / 6.0
    }

    /// The noise at one point, without the offsets.
    fn sample(&self, x: f64, y: f64) -> f64 {
        let g = Self::unskew();
        let s = (x + y) * Self::skew();
        let i = fast_floor(x + s);
        let j = fast_floor(y + s);
        let t = f64::from(i + j) * g;
        let x0 = x - (f64::from(i) - t);
        let y0 = y - (f64::from(j) - t);
        let (i1, j1) = if x0 > y0 { (1, 0) } else { (0, 1) };
        let x1 = x0 - f64::from(i1) + g;
        let y1 = y0 - f64::from(j1) + g;
        let x2 = x0 - 1.0 + 2.0 * g;
        let y2 = y0 - 1.0 + 2.0 * g;
        let ii = (i & 255) as usize;
        let jj = (j & 255) as usize;
        let p = |k: usize| self.perm[k] as usize;
        let gi0 = p(ii + p(jj)) % 12;
        let gi1 = p(ii + i1 as usize + p(jj + j1 as usize)) % 12;
        let gi2 = p(ii + 1 + p(jj + 1)) % 12;
        let corner = |gi: usize, x: f64, y: f64| {
            let mut t = 0.5 - x * x - y * y;
            if t < 0.0 {
                0.0
            } else {
                t *= t;
                t * t * dot(GRADIENTS[gi], x, y)
            }
        };
        70.0 * (corner(gi0, x0, y0) + corner(gi1, x1, y1) + corner(gi2, x2, y2))
    }

    /// `func_151605_a(x, y)`: the noise at a point.
    #[must_use]
    pub fn noise(&self, x: f64, y: f64) -> f64 {
        self.sample(x, y)
    }

    /// `func_151606_a(out, x, y, w, h, sx, sy, amplitude)`: adds the noise
    /// of a `w` x `h` grid (x fastest) times `amplitude` to `out`.
    #[allow(clippy::too_many_arguments)]
    pub fn add_grid(
        &self,
        out: &mut [f64],
        x: f64,
        y: f64,
        width: usize,
        height: usize,
        scale_x: f64,
        scale_y: f64,
        amplitude: f64,
    ) {
        let mut k = 0;
        for row in 0..height {
            let py = (y + row as f64) * scale_y + self.y_offset;
            for col in 0..width {
                let px = (x + col as f64) * scale_x + self.x_offset;
                out[k] += self.sample(px, py) * amplitude;
                k += 1;
            }
        }
    }
}

/// `NoiseGeneratorPerlin`: octaves of simplex noise.
#[derive(Debug, Clone)]
pub struct Perlin {
    octaves: Vec<Simplex>,
}

impl Perlin {
    /// `new NoiseGeneratorPerlin(rand, octaves)`.
    #[must_use]
    pub fn new(rand: &mut JavaRandom, octaves: usize) -> Self {
        Self {
            octaves: (0..octaves).map(|_| Simplex::new(rand)).collect(),
        }
    }

    /// `func_151601_a(x, z)`: each octave at double the frequency and half
    /// the amplitude.
    #[must_use]
    pub fn noise(&self, x: f64, z: f64) -> f64 {
        let mut sum = 0.0;
        let mut f = 1.0;
        for o in &self.octaves {
            sum += o.noise(x * f, z * f) / f;
            f /= 2.0;
        }
        sum
    }

    /// `func_151600_a(out, x, z, w, h, sx, sz, lacunarity, persistence)`.
    #[allow(clippy::too_many_arguments)]
    pub fn grid(
        &self,
        out: &mut Vec<f64>,
        x: f64,
        z: f64,
        width: usize,
        height: usize,
        scale_x: f64,
        scale_z: f64,
        lacunarity: f64,
        persistence: f64,
    ) {
        if out.len() >= width * height {
            out.iter_mut().for_each(|v| *v = 0.0);
        } else {
            *out = vec![0.0; width * height];
        }
        let mut amp = 1.0;
        let mut freq = 1.0;
        for o in &self.octaves {
            o.add_grid(
                out,
                x,
                z,
                width,
                height,
                scale_x * freq * amp,
                scale_z * freq * amp,
                0.55 / amp,
            );
            freq *= lacunarity;
            amp *= persistence;
        }
    }
}
