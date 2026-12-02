//! Integer coordinate value types: `ChunkCoordinates`, `ChunkPosition`,
//! `ChunkCoordIntPair`.
//!
//! The Rust types derive `Hash` for use as fast map keys; the Java
//! `hashCode()` formulas are kept as `java_hash_code` for anything whose
//! behaviour depends on them (e.g. iteration order parity).

use super::{Vec3, floor_double};

/// `net.minecraft.util.ChunkCoordinates`: a mutable block position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ChunkCoordinates {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl ChunkCoordinates {
    #[inline]
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }

    /// `set(x, y, z)`.
    #[inline]
    pub fn set(&mut self, x: i32, y: i32, z: i32) {
        *self = Self::new(x, y, z);
    }

    /// Java `hashCode()`: `posX + posZ << 8 + posY << 16`, which by operator
    /// precedence is `((posX + posZ) << (8 + posY)) << 16` with shift counts
    /// masked to 5 bits.
    pub fn java_hash_code(&self) -> i32 {
        let shift = self.y.wrapping_add(8) as u32;
        self.x
            .wrapping_add(self.z)
            .wrapping_shl(shift)
            .wrapping_shl(16)
    }

    /// Java `compareTo(other)`: by Y, then Z, then X, using wrapping
    /// subtraction (so the sign can flip for extreme coordinates, like Java).
    pub fn compare_to(&self, other: &Self) -> i32 {
        if self.y == other.y {
            if self.z == other.z {
                self.x.wrapping_sub(other.x)
            } else {
                self.z.wrapping_sub(other.z)
            }
        } else {
            self.y.wrapping_sub(other.y)
        }
    }

    /// `getDistanceSquared(x, y, z)` computed in `f32`.
    pub fn get_distance_squared(&self, x: i32, y: i32, z: i32) -> f32 {
        let dx = self.x.wrapping_sub(x) as f32;
        let dy = self.y.wrapping_sub(y) as f32;
        let dz = self.z.wrapping_sub(z) as f32;
        dx * dx + dy * dy + dz * dz
    }

    /// `getDistanceSquaredToChunkCoordinates(other)`.
    pub fn get_distance_squared_to(&self, other: &Self) -> f32 {
        self.get_distance_squared(other.x, other.y, other.z)
    }
}

/// `net.minecraft.world.ChunkPosition`: an immutable block position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ChunkPosition {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl ChunkPosition {
    #[inline]
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }

    /// `new ChunkPosition(Vec3)`: floors each component.
    #[inline]
    pub fn from_vec3(v: Vec3) -> Self {
        Self::new(floor_double(v.x), floor_double(v.y), floor_double(v.z))
    }

    /// Java `hashCode()`: `x * 8976890 + y * 981131 + z`.
    pub fn java_hash_code(&self) -> i32 {
        self.x
            .wrapping_mul(8_976_890)
            .wrapping_add(self.y.wrapping_mul(981_131))
            .wrapping_add(self.z)
    }
}

/// `net.minecraft.world.ChunkCoordIntPair`: a chunk column position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ChunkCoordIntPair {
    pub x: i32,
    pub z: i32,
}

impl ChunkCoordIntPair {
    #[inline]
    pub const fn new(x: i32, z: i32) -> Self {
        Self { x, z }
    }

    /// `ChunkCoordIntPair.chunkXZ2Int(x, z)`: packs both coordinates into a
    /// `long` (`x` in the low 32 bits, `z` in the high 32 bits).
    ///
    /// Note: `PlayerManager` uses a *different* key,
    /// `(x + 2147483647) | ((z + 2147483647) << 32)`.
    #[inline]
    pub const fn chunk_xz_to_long(x: i32, z: i32) -> i64 {
        ((x as u32 as u64) | ((z as u32 as u64) << 32)) as i64
    }

    /// This pair packed with [`Self::chunk_xz_to_long`].
    #[inline]
    pub const fn as_long(&self) -> i64 {
        Self::chunk_xz_to_long(self.x, self.z)
    }

    /// Java `hashCode()` (two LCG steps XOR-ed).
    pub fn java_hash_code(&self) -> i32 {
        let a = 1_664_525_i32
            .wrapping_mul(self.x)
            .wrapping_add(1_013_904_223);
        let b = 1_664_525_i32
            .wrapping_mul(self.z ^ -559_038_737)
            .wrapping_add(1_013_904_223);
        a ^ b
    }

    /// `getCenterXPos()`: block X at the chunk centre.
    #[inline]
    pub const fn center_x(&self) -> i32 {
        self.x.wrapping_shl(4).wrapping_add(8)
    }

    /// `getCenterZPosition()`: block Z at the chunk centre.
    #[inline]
    pub const fn center_z(&self) -> i32 {
        self.z.wrapping_shl(4).wrapping_add(8)
    }

    /// `func_151349_a(y)`: the centre block position at height `y`.
    #[inline]
    pub const fn center_position(&self, y: i32) -> ChunkPosition {
        ChunkPosition::new(self.center_x(), y, self.center_z())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn golden_chunk_xz_to_long() {
        assert_eq!(ChunkCoordIntPair::chunk_xz_to_long(-1, -1), -1);
        assert_eq!(ChunkCoordIntPair::chunk_xz_to_long(1, 0), 1);
        assert_eq!(ChunkCoordIntPair::chunk_xz_to_long(0, 1), 1 << 32);
        assert_eq!(
            ChunkCoordIntPair::chunk_xz_to_long(-1, 0),
            0x0000_0000_FFFF_FFFF
        );
    }

    #[test]
    fn compare_orders_by_y_then_z_then_x() {
        let a = ChunkCoordinates::new(5, 1, 0);
        let b = ChunkCoordinates::new(0, 2, 0);
        assert!(a.compare_to(&b) < 0);
        assert!(ChunkCoordinates::new(1, 0, 0).compare_to(&ChunkCoordinates::new(0, 0, 0)) > 0);
        assert_eq!(a.compare_to(&a), 0);
    }

    #[test]
    fn chunk_centre() {
        let p = ChunkCoordIntPair::new(-1, 2);
        assert_eq!((p.center_x(), p.center_z()), (-8, 40));
        assert_eq!(p.center_position(64), ChunkPosition::new(-8, 64, 40));
        assert_eq!(
            ChunkPosition::from_vec3(Vec3::new(-0.5, 64.9, 3.0)),
            ChunkPosition::new(-1, 64, 3)
        );
    }
}
