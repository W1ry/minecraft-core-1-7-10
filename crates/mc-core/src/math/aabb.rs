//! `net.minecraft.util.AxisAlignedBB` as a `Copy` value type (no `AABBPool`).

use super::Vec3;

/// Result of [`AxisAlignedBB::calculate_intercept`]: the hit point and the
/// side index Java stores in `MovingObjectPosition.sideHit`
/// (`0` = -Y, `1` = +Y, `2` = -Z, `3` = +Z, `4` = -X, `5` = +X).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Intercept {
    pub side_hit: i32,
    pub hit_vec: Vec3,
}

/// An axis-aligned bounding box.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AxisAlignedBB {
    pub min_x: f64,
    pub min_y: f64,
    pub min_z: f64,
    pub max_x: f64,
    pub max_y: f64,
    pub max_z: f64,
}

impl AxisAlignedBB {
    /// `AxisAlignedBB.getBoundingBox(x1, y1, z1, x2, y2, z2)` (no reordering).
    #[inline]
    pub const fn new(
        min_x: f64,
        min_y: f64,
        min_z: f64,
        max_x: f64,
        max_y: f64,
        max_z: f64,
    ) -> Self {
        Self {
            min_x,
            min_y,
            min_z,
            max_x,
            max_y,
            max_z,
        }
    }

    /// `setBounds(...)` in place.
    #[inline]
    pub fn set_bounds(
        &mut self,
        min_x: f64,
        min_y: f64,
        min_z: f64,
        max_x: f64,
        max_y: f64,
        max_z: f64,
    ) {
        *self = Self::new(min_x, min_y, min_z, max_x, max_y, max_z);
    }

    /// `addCoord(x, y, z)`: stretches the box in the direction of motion.
    pub fn add_coord(&self, x: f64, y: f64, z: f64) -> Self {
        let mut b = *self;
        if x < 0.0 {
            b.min_x += x;
        }
        if x > 0.0 {
            b.max_x += x;
        }
        if y < 0.0 {
            b.min_y += y;
        }
        if y > 0.0 {
            b.max_y += y;
        }
        if z < 0.0 {
            b.min_z += z;
        }
        if z > 0.0 {
            b.max_z += z;
        }
        b
    }

    /// `expand(x, y, z)`: grows the box on every side.
    #[inline]
    pub fn expand(&self, x: f64, y: f64, z: f64) -> Self {
        Self::new(
            self.min_x - x,
            self.min_y - y,
            self.min_z - z,
            self.max_x + x,
            self.max_y + y,
            self.max_z + z,
        )
    }

    /// `union(other)` (Java `Math.min`/`Math.max`, NaN-propagating).
    pub fn union(&self, other: &Self) -> Self {
        Self::new(
            java_min(self.min_x, other.min_x),
            java_min(self.min_y, other.min_y),
            java_min(self.min_z, other.min_z),
            java_max(self.max_x, other.max_x),
            java_max(self.max_y, other.max_y),
            java_max(self.max_z, other.max_z),
        )
    }

    /// `getOffsetBoundingBox(x, y, z)`: a translated copy.
    #[inline]
    pub fn get_offset_bounding_box(&self, x: f64, y: f64, z: f64) -> Self {
        Self::new(
            self.min_x + x,
            self.min_y + y,
            self.min_z + z,
            self.max_x + x,
            self.max_y + y,
            self.max_z + z,
        )
    }

    /// `calculateXOffset(other, dx)`: clips movement of `other` along X
    /// against this box.
    pub fn calculate_x_offset(&self, other: &Self, mut dx: f64) -> f64 {
        if other.max_y > self.min_y
            && other.min_y < self.max_y
            && other.max_z > self.min_z
            && other.min_z < self.max_z
        {
            if dx > 0.0 && other.max_x <= self.min_x {
                let d = self.min_x - other.max_x;
                if d < dx {
                    dx = d;
                }
            }
            if dx < 0.0 && other.min_x >= self.max_x {
                let d = self.max_x - other.min_x;
                if d > dx {
                    dx = d;
                }
            }
        }
        dx
    }

    /// `calculateYOffset(other, dy)`.
    pub fn calculate_y_offset(&self, other: &Self, mut dy: f64) -> f64 {
        if other.max_x > self.min_x
            && other.min_x < self.max_x
            && other.max_z > self.min_z
            && other.min_z < self.max_z
        {
            if dy > 0.0 && other.max_y <= self.min_y {
                let d = self.min_y - other.max_y;
                if d < dy {
                    dy = d;
                }
            }
            if dy < 0.0 && other.min_y >= self.max_y {
                let d = self.max_y - other.min_y;
                if d > dy {
                    dy = d;
                }
            }
        }
        dy
    }

    /// `calculateZOffset(other, dz)`.
    pub fn calculate_z_offset(&self, other: &Self, mut dz: f64) -> f64 {
        if other.max_x > self.min_x
            && other.min_x < self.max_x
            && other.max_y > self.min_y
            && other.min_y < self.max_y
        {
            if dz > 0.0 && other.max_z <= self.min_z {
                let d = self.min_z - other.max_z;
                if d < dz {
                    dz = d;
                }
            }
            if dz < 0.0 && other.min_z >= self.max_z {
                let d = self.max_z - other.min_z;
                if d > dz {
                    dz = d;
                }
            }
        }
        dz
    }

    /// `intersectsWith(other)`: strict overlap on all three axes.
    #[inline]
    pub fn intersects_with(&self, other: &Self) -> bool {
        other.max_x > self.min_x
            && other.min_x < self.max_x
            && other.max_y > self.min_y
            && other.min_y < self.max_y
            && other.max_z > self.min_z
            && other.min_z < self.max_z
    }

    /// `offset(x, y, z)`: translates this box in place.
    #[inline]
    pub fn offset(&mut self, x: f64, y: f64, z: f64) -> &mut Self {
        self.min_x += x;
        self.min_y += y;
        self.min_z += z;
        self.max_x += x;
        self.max_y += y;
        self.max_z += z;
        self
    }

    /// `isVecInside(vec)`: strictly inside on all axes.
    #[inline]
    pub fn is_vec_inside(&self, v: Vec3) -> bool {
        v.x > self.min_x
            && v.x < self.max_x
            && v.y > self.min_y
            && v.y < self.max_y
            && v.z > self.min_z
            && v.z < self.max_z
    }

    /// `getAverageEdgeLength()`.
    #[inline]
    pub fn average_edge_length(&self) -> f64 {
        ((self.max_x - self.min_x) + (self.max_y - self.min_y) + (self.max_z - self.min_z)) / 3.0
    }

    /// `contract(x, y, z)`: shrinks the box on every side.
    #[inline]
    pub fn contract(&self, x: f64, y: f64, z: f64) -> Self {
        Self::new(
            self.min_x + x,
            self.min_y + y,
            self.min_z + z,
            self.max_x - x,
            self.max_y - y,
            self.max_z - z,
        )
    }

    /// `calculateIntercept(start, end)`: the closest face hit by the segment
    /// `start -> end`. Faces are tested in Java's order (-X, +X, -Y, +Y, -Z,
    /// +Z) and a later candidate replaces the current one only when strictly
    /// closer.
    pub fn calculate_intercept(&self, start: Vec3, end: Vec3) -> Option<Intercept> {
        let in_yz = |v: &Vec3| {
            v.y >= self.min_y && v.y <= self.max_y && v.z >= self.min_z && v.z <= self.max_z
        };
        let in_xz = |v: &Vec3| {
            v.x >= self.min_x && v.x <= self.max_x && v.z >= self.min_z && v.z <= self.max_z
        };
        let in_xy = |v: &Vec3| {
            v.x >= self.min_x && v.x <= self.max_x && v.y >= self.min_y && v.y <= self.max_y
        };
        let candidates = [
            (
                4,
                start
                    .intermediate_with_x_value(end, self.min_x)
                    .filter(in_yz),
            ),
            (
                5,
                start
                    .intermediate_with_x_value(end, self.max_x)
                    .filter(in_yz),
            ),
            (
                0,
                start
                    .intermediate_with_y_value(end, self.min_y)
                    .filter(in_xz),
            ),
            (
                1,
                start
                    .intermediate_with_y_value(end, self.max_y)
                    .filter(in_xz),
            ),
            (
                2,
                start
                    .intermediate_with_z_value(end, self.min_z)
                    .filter(in_xy),
            ),
            (
                3,
                start
                    .intermediate_with_z_value(end, self.max_z)
                    .filter(in_xy),
            ),
        ];
        let mut best: Option<Intercept> = None;
        for (side, hit) in candidates {
            let Some(hit) = hit else { continue };
            let closer = match &best {
                None => true,
                Some(b) => start.square_distance_to(hit) < start.square_distance_to(b.hit_vec),
            };
            if closer {
                best = Some(Intercept {
                    side_hit: side,
                    hit_vec: hit,
                });
            }
        }
        best
    }
}

/// `Math.min(double, double)`: NaN wins, `-0.0 < 0.0`.
fn java_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a == 0.0 && b == 0.0 {
        if a.is_sign_negative() { a } else { b }
    } else if a <= b {
        a
    } else {
        b
    }
}

/// `Math.max(double, double)`: NaN wins, `0.0 > -0.0`.
fn java_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a == 0.0 && b == 0.0 {
        if a.is_sign_positive() { a } else { b }
    } else if a >= b {
        a
    } else {
        b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNIT: AxisAlignedBB = AxisAlignedBB::new(0.0, 0.0, 0.0, 1.0, 1.0, 1.0);

    #[test]
    fn collision_offsets_clip_motion() {
        let player = AxisAlignedBB::new(-0.3, 1.0, 0.2, 0.3, 2.8, 0.8);
        // Falling onto the block: clipped to touch its top face.
        assert_eq!(UNIT.calculate_y_offset(&player, -0.5), 0.0);
        let above = player.get_offset_bounding_box(0.0, 0.25, 0.0);
        assert_eq!(UNIT.calculate_y_offset(&above, -0.5), -0.25);
        // No overlap on X/Z projection: unchanged.
        let far = player.get_offset_bounding_box(5.0, 0.0, 0.0);
        assert_eq!(UNIT.calculate_y_offset(&far, -0.5), -0.5);
    }

    #[test]
    fn add_coord_and_intersection() {
        let moved = UNIT.add_coord(-2.0, 0.0, 3.0);
        assert_eq!(moved, AxisAlignedBB::new(-2.0, 0.0, 0.0, 1.0, 1.0, 4.0));
        assert!(UNIT.intersects_with(&UNIT.get_offset_bounding_box(0.5, 0.5, 0.5)));
        assert!(!UNIT.intersects_with(&UNIT.get_offset_bounding_box(1.0, 0.0, 0.0)));
    }

    #[test]
    fn intercept_picks_closest_face() {
        let hit = UNIT
            .calculate_intercept(Vec3::new(-1.0, 0.5, 0.5), Vec3::new(2.0, 0.5, 0.5))
            .expect("ray crosses the box");
        assert_eq!(hit.side_hit, 4);
        assert_eq!(hit.hit_vec, Vec3::new(0.0, 0.5, 0.5));
        let down = UNIT
            .calculate_intercept(Vec3::new(0.5, 3.0, 0.5), Vec3::new(0.5, -3.0, 0.5))
            .expect("ray crosses the box");
        assert_eq!(down.side_hit, 1);
        assert!(
            UNIT.calculate_intercept(Vec3::new(2.0, 2.0, 2.0), Vec3::new(3.0, 3.0, 3.0))
                .is_none()
        );
    }

    #[test]
    fn union_uses_java_min_max() {
        let a = AxisAlignedBB::new(-0.0, 0.0, 0.0, 1.0, 1.0, 1.0);
        let b = AxisAlignedBB::new(0.0, -1.0, 0.0, 0.5, 2.0, 1.0);
        let u = a.union(&b);
        assert!(u.min_x == 0.0 && u.min_x.is_sign_negative());
        assert_eq!((u.min_y, u.max_y), (-1.0, 2.0));
    }
}
