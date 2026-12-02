//! Biomes: the vanilla `BiomeGenBase` table (extracted by
//! `tools/golden-java/McWorldBiomes.java`) and `getFloatTemperature` with
//! its temperature noise. World generation by biome is not ported yet.

pub mod vanilla;

use mc_core::JavaRandom;

use crate::worldgen::noise::Perlin;

/// One `BiomeGenBase`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VanillaBiome {
    /// `biomeID`.
    pub id: u8,
    /// `biomeName`.
    pub name: &'static str,
    /// `temperature`.
    pub temperature: f32,
    /// `rainfall`.
    pub rainfall: f32,
    /// `getEnableSnow()`.
    pub enable_snow: bool,
    /// `canSpawnLightningBolt()`: it rains (not snows) here.
    pub can_rain: bool,
}

/// `BiomeGenBase.plains.biomeID`.
pub const PLAINS: u8 = 1;

/// The biome table with `BiomeGenBase.temperatureNoise`.
#[derive(Debug, Clone)]
pub struct Biomes {
    by_id: Vec<Option<VanillaBiome>>,
    temperature_noise: Perlin,
}

impl Default for Biomes {
    fn default() -> Self {
        Self::vanilla()
    }
}

impl Biomes {
    /// The vanilla table; the noise is `new NoiseGeneratorPerlin(new
    /// Random(1234), 1)`.
    #[must_use]
    pub fn vanilla() -> Self {
        let mut by_id = vec![None; 256];
        for b in vanilla::BIOMES {
            by_id[usize::from(b.id)] = Some(*b);
        }
        Self {
            by_id,
            temperature_noise: Perlin::new(&mut JavaRandom::new(1234), 1),
        }
    }

    /// `BiomeGenBase.getBiome(id)` (`None` for an unregistered id).
    #[must_use]
    pub fn get(&self, id: u8) -> Option<&VanillaBiome> {
        self.by_id[usize::from(id)].as_ref()
    }

    /// `Chunk.getBiomeGenForWorldCoords` for a stored biome byte: an
    /// unregistered id reads as plains; 255 (not generated yet) needs the
    /// world's biome generator, so it gives `None`.
    #[must_use]
    pub fn of_chunk_byte(&self, id: u8) -> Option<&VanillaBiome> {
        if id == 255 {
            return None;
        }
        self.get(id).or_else(|| self.get(PLAINS))
    }

    /// `getFloatTemperature(x, y, z)`: above y = 64 it gets colder with
    /// height and noise.
    #[must_use]
    pub fn temperature(&self, biome: &VanillaBiome, x: i32, y: i32, z: i32) -> f32 {
        if y > 64 {
            let noise = (self
                .temperature_noise
                .noise(f64::from(x) / 8.0, f64::from(z) / 8.0) as f32)
                * 4.0;
            biome.temperature - (noise + y as f32 - 64.0) * 0.05 / 30.0
        } else {
            biome.temperature
        }
    }
}
