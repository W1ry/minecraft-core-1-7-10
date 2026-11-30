//! `net.minecraft.util.Vec3` as a `Copy` value type (no `Vec3Pool`).

use super::{cos, sin, sqrt_double};

/// Squared-length threshold below which `getIntermediateWith*Value` treats a
/// segment as degenerate (`1.0000000116860974E-7D`, i.e. `(double) 1.0E-7F`).
const INTERMEDIATE_EPSILON: f64 = 1.000_000_011_686_097_4e-7;

/// A 3-component double vector.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Vec3 {
    /// `Vec3.createVectorHelper`: negative zero components become `+0.0`.
    #[inline]
    pub fn new(x: f64, y: f64, z: f64) -> Self {
        // Java: `if (x == -0.0D) x = 0.0D;` is true for both zeros.
        let fix = |v: f64| if v == 0.0 { 0.0 } else { v };
        Self {
            x: fix(x),
            y: fix(y),
            z: fix(z),
        }
    }

    /// `subtract(vec)`: note the Java operand order, `vec - this`.
    #[inline]
    pub fn subtract(self, vec: Vec3) -> Vec3 {
        Vec3::new(vec.x - self.x, vec.y - self.y, vec.z - self.z)
    }

    /// `normalize()`: length below `1.0E-4` yields the zero vector.
    pub fn normalize(self) -> Vec3 {
        let len = sqrt_double(self.x * self.x + self.y * self.y + self.z * self.z) as f64;
        if len < 1.0e-4 {
            Vec3::new(0.0, 0.0, 0.0)
        } else {
            Vec3::new(self.x / len, self.y / len, self.z / len)
        }
    }

    /// `dotProduct(vec)`.
    #[inline]
    pub fn dot_product(self, vec: Vec3) -> f64 {
        self.x * vec.x + self.y * vec.y + self.z * vec.z
    }

    /// `crossProduct(vec)`.
    #[inline]
    pub fn cross_product(self, vec: Vec3) -> Vec3 {
        Vec3::new(
            self.y * vec.z - self.z * vec.y,
            self.z * vec.x - self.x * vec.z,
            self.x * vec.y - self.y * vec.x,
        )
    }

    /// `addVector(x, y, z)`.
    #[inline]
    pub fn add_vector(self, x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(self.x + x, self.y + y, self.z + z)
    }

    /// `distanceTo(vec)` (rounded through `f32` like `MathHelper.sqrt_double`).
    #[inline]
    pub fn distance_to(self, vec: Vec3) -> f64 {
        sqrt_double(self.square_distance_to(vec)) as f64
    }

    /// `squareDistanceTo(vec)`.
    #[inline]
    pub fn square_distance_to(self, vec: Vec3) -> f64 {
        self.square_distance_to_xyz(vec.x, vec.y, vec.z)
    }

    /// `squareDistanceTo(x, y, z)`.
    #[inline]
    pub fn square_distance_to_xyz(self, x: f64, y: f64, z: f64) -> f64 {
        let dx = x - self.x;
        let dy = y - self.y;
        let dz = z - self.z;
        dx * dx + dy * dy + dz * dz
    }

    /// `lengthVector()` (rounded through `f32`).
    #[inline]
    pub fn length_vector(self) -> f64 {
        sqrt_double(self.x * self.x + self.y * self.y + self.z * self.z) as f64
    }

    /// `getIntermediateWithXValue(vec, x)`: the point on the segment
    /// `self -> vec` whose X equals `x`, if it lies within the segment.
    pub fn intermediate_with_x_value(self, vec: Vec3, x: f64) -> Option<Vec3> {
        self.intermediate(vec, vec.x - self.x, x - self.x)
    }

    /// `getIntermediateWithYValue(vec, y)`.
    pub fn intermediate_with_y_value(self, vec: Vec3, y: f64) -> Option<Vec3> {
        self.intermediate(vec, vec.y - self.y, y - self.y)
    }

    /// `getIntermediateWithZValue(vec, z)`.
    pub fn intermediate_with_z_value(self, vec: Vec3, z: f64) -> Option<Vec3> {
        self.intermediate(vec, vec.z - self.z, z - self.z)
    }

    fn intermediate(self, vec: Vec3, axis_delta: f64, target_offset: f64) -> Option<Vec3> {
        if axis_delta * axis_delta < INTERMEDIATE_EPSILON {
            return None;
        }
        let t = target_offset / axis_delta;
        if (0.0..=1.0).contains(&t) {
            Some(Vec3::new(
                self.x + (vec.x - self.x) * t,
                self.y + (vec.y - self.y) * t,
                self.z + (vec.z - self.z) * t,
            ))
        } else {
            None
        }
    }

    /// `rotateAroundX(angle)` in place (uses the `SIN_TABLE`; no `-0.0` fix-up,
    /// matching `setComponents`).
    pub fn rotate_around_x(&mut self, angle: f32) {
        let c = cos(angle) as f64;
        let s = sin(angle) as f64;
        let (y, z) = (self.y * c + self.z * s, self.z * c - self.y * s);
        self.y = y;
        self.z = z;
    }

    /// `rotateAroundY(angle)` in place.
    pub fn rotate_around_y(&mut self, angle: f32) {
        let c = cos(angle) as f64;
        let s = sin(angle) as f64;
        let (x, z) = (self.x * c + self.z * s, self.z * c - self.x * s);
        self.x = x;
        self.z = z;
    }

    /// `rotateAroundZ(angle)` in place.
    pub fn rotate_around_z(&mut self, angle: f32) {
        let c = cos(angle) as f64;
        let s = sin(angle) as f64;
        let (x, y) = (self.x * c + self.y * s, self.y * c - self.x * s);
        self.x = x;
        self.y = y;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negative_zero_is_normalized() {
        let v = Vec3::new(-0.0, 1.0, -0.0);
        assert!(v.x.is_sign_positive() && v.z.is_sign_positive());
    }

    #[test]
    fn subtract_uses_java_operand_order() {
        let a = Vec3::new(1.0, 2.0, 3.0);
        let b = Vec3::new(4.0, 6.0, 8.0);
        assert_eq!(a.subtract(b), Vec3::new(3.0, 4.0, 5.0));
    }

    #[test]
    fn intermediate_values() {
        let a = Vec3::new(0.0, 0.0, 0.0);
        let b = Vec3::new(10.0, 20.0, 0.0);
        assert_eq!(
            a.intermediate_with_x_value(b, 5.0),
            Some(Vec3::new(5.0, 10.0, 0.0))
        );
        assert_eq!(a.intermediate_with_x_value(b, 11.0), None);
        assert_eq!(a.intermediate_with_z_value(b, 0.0), None, "degenerate axis");
    }

    #[test]
    fn length_is_rounded_through_f32() {
        let v = Vec3::new(1.0, 1.0, 0.0);
        assert_eq!(v.length_vector(), (2.0_f64.sqrt() as f32) as f64);
        assert_eq!(Vec3::new(1e-5, 0.0, 0.0).normalize(), Vec3::default());
    }
}
