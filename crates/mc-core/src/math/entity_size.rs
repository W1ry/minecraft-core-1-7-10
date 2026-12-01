//! `Entity.EnumEntitySize`: how an entity's position is rounded to the
//! 1/32-block units of entity packets (`multiplyBy32AndRound`).

use super::{ceiling_double_int, floor_double};

/// `EnumEntitySize` (`SIZE_1`..`SIZE_6`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EntitySize {
    /// Width (mod 2) below 0.375 — also the default before `setSize`.
    #[default]
    Size1,
    /// Below 0.75 (players: 0.6).
    Size2,
    /// Below 1.0.
    Size3,
    /// Below 1.375.
    Size4,
    /// Below 1.75.
    Size5,
    /// The rest.
    Size6,
}

impl EntitySize {
    /// `Entity.setSize`: the size class of `width`.
    #[must_use]
    pub fn from_width(width: f32) -> Self {
        let w = f64::from(width % 2.0);
        if w < 0.375 {
            Self::Size1
        } else if w < 0.75 {
            Self::Size2
        } else if w < 1.0 {
            Self::Size3
        } else if w < 1.375 {
            Self::Size4
        } else if w < 1.75 {
            Self::Size5
        } else {
            Self::Size6
        }
    }

    /// `multiplyBy32AndRound(x)`.
    #[must_use]
    pub fn multiply_by_32_and_round(self, x: f64) -> i32 {
        let d = x - (f64::from(floor_double(x)) + 0.5);
        let (floor, ceil) = (floor_double(x * 32.0), ceiling_double_int(x * 32.0));
        match self {
            Self::Size1 => {
                if d < -0.3125 || (0.0..0.3125).contains(&d) {
                    ceil
                } else {
                    floor
                }
            }
            Self::Size2 => {
                if d < -0.3125 || (0.0..0.3125).contains(&d) {
                    floor
                } else {
                    ceil
                }
            }
            Self::Size3 => {
                if d > 0.0 {
                    floor
                } else {
                    ceil
                }
            }
            Self::Size4 => {
                if d < -0.1875 || (0.0..0.1875).contains(&d) {
                    ceil
                } else {
                    floor
                }
            }
            Self::Size5 => {
                if d < -0.1875 || (0.0..0.1875).contains(&d) {
                    floor
                } else {
                    ceil
                }
            }
            Self::Size6 => {
                if d > 0.0 {
                    ceil
                } else {
                    floor
                }
            }
        }
    }
}
