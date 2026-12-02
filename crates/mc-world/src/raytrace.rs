//! `World.rayTraceBlocks` (`func_147447_a`): the block-by-block walk of a
//! ray, `canStopRayTrace` and `collisionRayTrace` with each block's
//! selection bounds (`setBlockBoundsBasedOnState`), as items such as
//! buckets use it to find the block a player looks at.
//!
//! Vanilla keeps a block's bounds in mutable fields of the block singleton.
//! The classes whose bounds depend on what an earlier call left there (a
//! brewing stand or end portal frame after any collision check, a ladder
//! or button with an impossible metadata, a nether portal, whose bounds
//! update writes metadata, a moving piston, whose bounds come from its
//! tile entity) refuse the trace with [`crate::edit::Unsupported`].

use crate::block::vanilla::STAIR_MODELS;
use crate::edit::Unsupported;
use crate::light::{ChunkMap, Lighting};

/// A block a ray hit (`MovingObjectPosition` of type `BLOCK`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayHit {
    /// The block.
    pub x: i32,
    /// The block.
    pub y: i32,
    /// The block.
    pub z: i32,
    /// `sideHit` (0 bottom, 1 top, 2 north, 3 south, 4 west, 5 east).
    pub side: i32,
    /// `hitVec`.
    pub hit: [f64; 3],
    /// The `MISS` kind `returnLastUncollidableBlock` gives (the last block
    /// the ray passed that could not stop it).
    pub miss: bool,
}

/// Bounds as `setBlockBounds(float...)` stores them.
type Bounds = [f32; 6];

/// `BlockStairs.field_150150_a`: the octants left out of a stair's shape,
/// by `direction + (upside down ? 4 : 0)`.
const STAIR_GAPS: [[usize; 2]; 8] = [
    [2, 6],
    [3, 7],
    [2, 3],
    [6, 7],
    [0, 4],
    [1, 5],
    [0, 1],
    [4, 5],
];

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// `Vec3.squareDistanceTo`: from `a` to `b`.
fn square_distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    let d = sub(b, a);
    d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
}

/// `Vec3.getIntermediateWith{X,Y,Z}Value(end, value)` along `axis`.
fn intermediate(start: [f64; 3], end: [f64; 3], axis: usize, value: f64) -> Option<[f64; 3]> {
    let d = sub(end, start);
    if d[axis] * d[axis] < 1.000_000_011_686_097_4E-7 {
        return None;
    }
    let t = (value - start[axis]) / d[axis];
    (0.0..=1.0).contains(&t).then(|| {
        [
            start[0] + d[0] * t,
            start[1] + d[1] * t,
            start[2] + d[2] * t,
        ]
    })
}

/// `Block.collisionRayTrace` with the bounds `b`, the ray already moved
/// into the block's own coordinates.
fn trace_bounds(b: [f64; 6], start: [f64; 3], end: [f64; 3]) -> Option<(i32, [f64; 3])> {
    let inside =
        |p: [f64; 3], skip: usize| (0..3).all(|a| a == skip || (p[a] >= b[a] && p[a] <= b[a + 3]));
    // minX, maxX, minY, maxY, minZ, maxZ: sides 4, 5, 0, 1, 2, 3.
    let faces = [
        (0, b[0], 4),
        (0, b[3], 5),
        (1, b[1], 0),
        (1, b[4], 1),
        (2, b[2], 2),
        (2, b[5], 3),
    ];
    let mut best: Option<([f64; 3], i32)> = None;
    for (axis, value, side) in faces {
        let Some(p) = intermediate(start, end, axis, value) else {
            continue;
        };
        if !inside(p, axis) {
            continue;
        }
        if best.is_none_or(|(q, _)| square_distance(start, p) < square_distance(start, q)) {
            best = Some((p, side));
        }
    }
    best.map(|(p, side)| (side, p))
}

impl<M: ChunkMap + ?Sized> Lighting<'_, M> {
    /// `canStopRayTrace(metadata, includeLiquid)`.
    fn stops_ray(&self, id: u16, meta: u8, liquids: bool) -> bool {
        let Some(def) = self.blocks.def(id) else {
            return false;
        };
        match def.info.class {
            "BlockAir" => false,
            "BlockDynamicLiquid" | "BlockStaticLiquid" => liquids && meta == 0,
            // The stair's model block decides.
            "BlockStairs" => STAIR_MODELS
                .iter()
                .find(|(s, _)| *s == id)
                .and_then(|(_, m)| self.blocks.def(*m))
                .is_some_and(|m| m.info.collidable),
            _ => def.info.collidable,
        }
    }

    /// `getCollisionBoundingBoxFromPool(x, y, z) != null`.
    fn has_collision_box(&self, id: u16, meta: u8) -> bool {
        use crate::collision::CollisionShape;
        let Some(def) = self.blocks.def(id) else {
            return false;
        };
        match CollisionShape::of_class(def.info.class, def.info.full_block) {
            CollisionShape::Empty => false,
            CollisionShape::FenceGate => meta & 4 == 0,
            _ => true,
        }
    }

    /// `func_150093_a` of `BlockVine`: a block a vine hangs on.
    fn vine_holds(&self, x: i32, y: i32, z: i32) -> bool {
        self.blocks
            .def(self.block_or_air(x, y, z))
            .is_some_and(|d| d.info.render_as_normal && d.material.blocks_movement)
    }

    /// The bounds `collisionRayTrace` uses for the block at a position
    /// (`setBlockBoundsBasedOnState`, or the class's own bounds).
    #[allow(clippy::too_many_lines)]
    fn selection_bounds(&self, id: u16, x: i32, y: i32, z: i32) -> Result<[f64; 6], Unsupported> {
        let refuse = |what| Err(Unsupported { block: id, what });
        let Some(def) = self.blocks.def(id) else {
            return Ok([0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        };
        let meta = self.block_metadata(x, y, z);
        let m = i32::from(meta);
        let b: Bounds = match def.info.class {
            "BlockStoneSlab" | "BlockWoodSlab" => {
                if def.info.full_block {
                    [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]
                } else if m & 8 != 0 {
                    [0.0, 0.5, 0.0, 1.0, 1.0, 1.0]
                } else {
                    [0.0, 0.0, 0.0, 1.0, 0.5, 1.0]
                }
            }
            "BlockSnow" => [0.0, 0.0, 0.0, 1.0, (2 * (1 + (m & 7))) as f32 / 16.0, 1.0],
            "BlockLadder" => {
                let t = 0.125_f32;
                match m {
                    2 => [0.0, 0.0, 1.0 - t, 1.0, 1.0, 1.0],
                    3 => [0.0, 0.0, 0.0, 1.0, 1.0, t],
                    4 => [1.0 - t, 0.0, 0.0, 1.0, 1.0, 1.0],
                    5 => [0.0, 0.0, 0.0, t, 1.0, 1.0],
                    _ => return refuse("ladder bounds left by an earlier call"),
                }
            }
            "BlockCarpet" => [0.0, 0.0, 0.0, 1.0, 1.0 / 16.0, 1.0],
            "BlockCake" => {
                let side = 0.0625_f32;
                [
                    (1 + m * 2) as f32 / 16.0,
                    0.0,
                    side,
                    1.0 - side,
                    0.5,
                    1.0 - side,
                ]
            }
            "BlockBed" => [0.0, 0.0, 0.0, 1.0, 0.5625, 1.0],
            // The raw metadata: a powered ascending rail (8 | 2..5) is flat.
            "BlockRail" | "BlockRailPowered" | "BlockRailDetector" => {
                let h = if (2..=5).contains(&m) { 0.625 } else { 0.125 };
                [0.0, 0.0, 0.0, 1.0, h, 1.0]
            }
            "BlockStem" => {
                let t = 0.125_f32;
                [
                    0.5 - t,
                    0.0,
                    0.5 - t,
                    0.5 + t,
                    (m * 2 + 2) as f32 / 16.0,
                    0.5 + t,
                ]
            }
            "BlockVine" => self.vine_bounds(x, y, z, m),
            "BlockTorch" | "BlockRedstoneTorch" => {
                let t = 0.15_f32;
                match m & 7 {
                    1 => [0.0, 0.2, 0.5 - t, t * 2.0, 0.8, 0.5 + t],
                    2 => [1.0 - t * 2.0, 0.2, 0.5 - t, 1.0, 0.8, 0.5 + t],
                    3 => [0.5 - t, 0.2, 0.0, 0.5 + t, 0.8, t * 2.0],
                    4 => [0.5 - t, 0.2, 1.0 - t * 2.0, 0.5 + t, 0.8, 1.0],
                    _ => {
                        let t = 0.1_f32;
                        [0.5 - t, 0.0, 0.5 - t, 0.5 + t, 0.6, 0.5 + t]
                    }
                }
            }
            "BlockDoor" => self.door_bounds(x, y, z),
            "BlockFence" => {
                let c = |dx: i32, dz: i32| self.fence_connects(id, x + dx, y, z + dz);
                [
                    if c(-1, 0) { 0.0 } else { 0.375 },
                    0.0,
                    if c(0, -1) { 0.0 } else { 0.375 },
                    if c(1, 0) { 1.0 } else { 0.625 },
                    1.0,
                    if c(0, 1) { 1.0 } else { 0.625 },
                ]
            }
            "BlockWall" => {
                let c = |dx: i32, dz: i32| self.fence_connects(id, x + dx, y, z + dz);
                let (n, s, w, e) = (c(0, -1), c(0, 1), c(-1, 0), c(1, 0));
                let mut b = [
                    if w { 0.0 } else { 0.25 },
                    0.0,
                    if n { 0.0 } else { 0.25 },
                    if e { 1.0 } else { 0.75 },
                    1.0,
                    if s { 1.0 } else { 0.75 },
                ];
                if n && s && !w && !e {
                    b[4] = 0.8125;
                    b[0] = 0.3125;
                    b[3] = 0.6875;
                } else if !n && !s && w && e {
                    b[4] = 0.8125;
                    b[2] = 0.3125;
                    b[5] = 0.6875;
                }
                b
            }
            "BlockPane" | "BlockStainedGlassPane" => {
                let c = |dx: i32, dz: i32| self.pane_connects(id, x + dx, y, z + dz);
                let (n, s, w, e) = (c(0, -1), c(0, 1), c(-1, 0), c(1, 0));
                let any = w || e || n || s;
                let (mut x0, mut x1, mut z0, mut z1) =
                    (0.4375_f32, 0.5625_f32, 0.4375_f32, 0.5625_f32);
                if (!w || !e) && any {
                    if w && !e {
                        x0 = 0.0;
                    } else if !w && e {
                        x1 = 1.0;
                    }
                } else {
                    (x0, x1) = (0.0, 1.0);
                }
                if (!n || !s) && any {
                    if n && !s {
                        z0 = 0.0;
                    } else if !n && s {
                        z1 = 1.0;
                    }
                } else {
                    (z0, z1) = (0.0, 1.0);
                }
                [x0, 0.0, z0, x1, 1.0, z1]
            }
            "BlockFenceGate" => {
                let dir = m & 3;
                if dir != 2 && dir != 0 {
                    [0.375, 0.0, 0.0, 0.625, 1.0, 1.0]
                } else {
                    [0.0, 0.0, 0.375, 1.0, 1.0, 0.625]
                }
            }
            "BlockChest" => {
                let same = |dx: i32, dz: i32| self.block_or_air(x + dx, y, z + dz) == id;
                if same(0, -1) {
                    [0.0625, 0.0, 0.0, 0.9375, 0.875, 0.9375]
                } else if same(0, 1) {
                    [0.0625, 0.0, 0.0625, 0.9375, 0.875, 1.0]
                } else if same(-1, 0) {
                    [0.0, 0.0, 0.0625, 0.9375, 0.875, 0.9375]
                } else if same(1, 0) {
                    [0.0625, 0.0, 0.0625, 1.0, 0.875, 0.9375]
                } else {
                    [0.0625, 0.0, 0.0625, 0.9375, 0.875, 0.9375]
                }
            }
            "BlockDoublePlant" | "BlockHopper" => [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            "BlockSign" => {
                if self.is_named(id, "standing_sign") {
                    return Ok(def.info.bounds);
                }
                let (y0, y1, t) = (0.281_25_f32, 0.781_25_f32, 0.125_f32);
                match m {
                    2 => [0.0, y0, 1.0 - t, 1.0, y1, 1.0],
                    3 => [0.0, y0, 0.0, 1.0, y1, t],
                    4 => [1.0 - t, y0, 0.0, 1.0, y1, 1.0],
                    5 => [0.0, y0, 0.0, t, y1, 1.0],
                    _ => [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                }
            }
            "BlockEndPortal" => [0.0, 0.0, 0.0, 1.0, 0.0625, 1.0],
            "BlockPistonBase" => {
                if m & 8 == 0 {
                    [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]
                } else {
                    match m & 7 {
                        0 => [0.0, 0.25, 0.0, 1.0, 1.0, 1.0],
                        1 => [0.0, 0.0, 0.0, 1.0, 0.75, 1.0],
                        2 => [0.0, 0.0, 0.25, 1.0, 1.0, 1.0],
                        3 => [0.0, 0.0, 0.0, 1.0, 1.0, 0.75],
                        4 => [0.25, 0.0, 0.0, 1.0, 1.0, 1.0],
                        5 => [0.0, 0.0, 0.0, 0.75, 1.0, 1.0],
                        _ => return refuse("piston bounds left by an earlier call"),
                    }
                }
            }
            "BlockPistonExtension" => match m & 7 {
                0 => [0.0, 0.0, 0.0, 1.0, 0.25, 1.0],
                1 => [0.0, 0.75, 0.0, 1.0, 1.0, 1.0],
                2 => [0.0, 0.0, 0.0, 1.0, 1.0, 0.25],
                3 => [0.0, 0.0, 0.75, 1.0, 1.0, 1.0],
                4 => [0.0, 0.0, 0.0, 0.25, 1.0, 1.0],
                5 => [0.75, 0.0, 0.0, 1.0, 1.0, 1.0],
                _ => return refuse("piston head bounds left by an earlier call"),
            },
            "BlockDaylightDetector" => [0.0, 0.0, 0.0, 1.0, 0.375, 1.0],
            "BlockAnvil" => {
                if m & 3 != 3 && m & 3 != 1 {
                    [0.125, 0.0, 0.0, 0.875, 1.0, 1.0]
                } else {
                    [0.0, 0.0, 0.125, 1.0, 1.0, 0.875]
                }
            }
            "BlockTrapDoor" => {
                let t = 0.1875_f32;
                let mut b = if m & 8 != 0 {
                    [0.0, 1.0 - t, 0.0, 1.0, 1.0, 1.0]
                } else {
                    [0.0, 0.0, 0.0, 1.0, t, 1.0]
                };
                if m & 4 != 0 {
                    b = match m & 3 {
                        0 => [0.0, 0.0, 1.0 - t, 1.0, 1.0, 1.0],
                        1 => [0.0, 0.0, 0.0, 1.0, 1.0, t],
                        2 => [1.0 - t, 0.0, 0.0, 1.0, 1.0, 1.0],
                        _ => [0.0, 0.0, 0.0, t, 1.0, 1.0],
                    };
                }
                b
            }
            "BlockLever" => {
                let t = 0.1875_f32;
                match m & 7 {
                    1 => [0.0, 0.2, 0.5 - t, t * 2.0, 0.8, 0.5 + t],
                    2 => [1.0 - t * 2.0, 0.2, 0.5 - t, 1.0, 0.8, 0.5 + t],
                    3 => [0.5 - t, 0.2, 0.0, 0.5 + t, 0.8, t * 2.0],
                    4 => [0.5 - t, 0.2, 1.0 - t * 2.0, 0.5 + t, 0.8, 1.0],
                    5 | 6 => {
                        let t = 0.25_f32;
                        [0.5 - t, 0.0, 0.5 - t, 0.5 + t, 0.6, 0.5 + t]
                    }
                    _ => {
                        let t = 0.25_f32;
                        [0.5 - t, 0.4, 0.5 - t, 0.5 + t, 1.0, 0.5 + t]
                    }
                }
            }
            "BlockButtonStone" | "BlockButtonWood" => {
                let (y0, y1, t) = (0.375_f32, 0.625_f32, 0.1875_f32);
                let d = if m & 8 > 0 { 0.0625_f32 } else { 0.125 };
                match m & 7 {
                    1 => [0.0, y0, 0.5 - t, d, y1, 0.5 + t],
                    2 => [1.0 - d, y0, 0.5 - t, 1.0, y1, 0.5 + t],
                    3 => [0.5 - t, y0, 0.0, 0.5 + t, y1, d],
                    4 => [0.5 - t, y0, 1.0 - d, 0.5 + t, y1, 1.0],
                    _ => return refuse("button bounds left by an earlier call"),
                }
            }
            "BlockPressurePlate" | "BlockPressurePlateWeighted" => {
                let weighted = def.info.class == "BlockPressurePlateWeighted";
                let powered = if weighted { m > 0 } else { m == 1 };
                let s = 0.0625_f32;
                let h = if powered { 0.031_25 } else { 0.0625 };
                [s, 0.0, s, 1.0 - s, h, 1.0 - s]
            }
            "BlockSkull" => match m & 7 {
                2 => [0.25, 0.25, 0.5, 0.75, 0.75, 1.0],
                3 => [0.25, 0.25, 0.0, 0.75, 0.75, 0.5],
                4 => [0.5, 0.25, 0.25, 1.0, 0.75, 0.75],
                5 => [0.0, 0.25, 0.25, 0.5, 0.75, 0.75],
                _ => [0.25, 0.0, 0.25, 0.75, 0.5, 0.75],
            },
            "BlockCocoa" => {
                let age = (m & 12) >> 2;
                let w = 4 + age * 2;
                let h = 5 + age * 2;
                let half = w as f32 / 2.0;
                let y0 = (12.0 - h as f32) / 16.0;
                match m & 3 {
                    0 => [
                        (8.0 - half) / 16.0,
                        y0,
                        (15.0 - w as f32) / 16.0,
                        (8.0 + half) / 16.0,
                        0.75,
                        0.9375,
                    ],
                    1 => [
                        0.0625,
                        y0,
                        (8.0 - half) / 16.0,
                        (1.0 + w as f32) / 16.0,
                        0.75,
                        (8.0 + half) / 16.0,
                    ],
                    2 => [
                        (8.0 - half) / 16.0,
                        y0,
                        0.0625,
                        (8.0 + half) / 16.0,
                        0.75,
                        (1.0 + w as f32) / 16.0,
                    ],
                    _ => [
                        (15.0 - w as f32) / 16.0,
                        y0,
                        (8.0 - half) / 16.0,
                        0.9375,
                        0.75,
                        (8.0 + half) / 16.0,
                    ],
                }
            }
            "BlockTripWire" => {
                if m & 2 != 2 {
                    [0.0, 0.0, 0.0, 1.0, 0.093_75, 1.0]
                } else if m & 4 != 4 {
                    [0.0, 0.0, 0.0, 1.0, 0.5, 1.0]
                } else {
                    [0.0, 0.0625, 0.0, 1.0, 0.156_25, 1.0]
                }
            }
            "BlockTripWireHook" => {
                let t = 0.1875_f32;
                match m & 3 {
                    3 => [0.0, 0.2, 0.5 - t, t * 2.0, 0.8, 0.5 + t],
                    1 => [1.0 - t * 2.0, 0.2, 0.5 - t, 1.0, 0.8, 0.5 + t],
                    0 => [0.5 - t, 0.2, 0.0, 0.5 + t, 0.8, t * 2.0],
                    _ => [0.5 - t, 0.2, 1.0 - t * 2.0, 0.5 + t, 0.8, 1.0],
                }
            }
            "BlockPortal" => return refuse("nether portal bounds (writes metadata)"),
            "BlockPistonMoving" => return refuse("moving piston bounds (tile entity)"),
            "BlockBrewingStand" | "BlockEndPortalFrame" => {
                return refuse("bounds left by an earlier collision check");
            }
            _ => return Ok(def.info.bounds),
        };
        Ok(b.map(f64::from))
    }

    /// `BlockVine.setBlockBoundsBasedOnState`.
    fn vine_bounds(&self, x: i32, y: i32, z: i32, m: i32) -> Bounds {
        let (mut x0, mut y0, mut z0) = (1.0_f32, 1.0_f32, 1.0_f32);
        let (mut x1, mut y1, mut z1) = (0.0_f32, 0.0_f32, 0.0_f32);
        let mut any = m > 0;
        if m & 2 != 0 {
            x1 = x1.max(0.0625);
            (x0, y0, y1, z0, z1) = (0.0, 0.0, 1.0, 0.0, 1.0);
            any = true;
        }
        if m & 8 != 0 {
            x0 = x0.min(0.9375);
            (x1, y0, y1, z0, z1) = (1.0, 0.0, 1.0, 0.0, 1.0);
            any = true;
        }
        if m & 4 != 0 {
            z1 = z1.max(0.0625);
            (z0, x0, x1, y0, y1) = (0.0, 0.0, 1.0, 0.0, 1.0);
            any = true;
        }
        if m & 1 != 0 {
            z0 = z0.min(0.9375);
            (z1, x0, x1, y0, y1) = (1.0, 0.0, 1.0, 0.0, 1.0);
            any = true;
        }
        if !any && self.vine_holds(x, y + 1, z) {
            y0 = y0.min(0.9375);
            (y1, x0, x1, z0, z1) = (1.0, 0.0, 1.0, 0.0, 1.0);
        }
        [x0, y0, z0, x1, y1, z1]
    }

    /// `collisionRayTrace(x, y, z, start, end)` of the block there.
    fn collision_ray_trace(
        &self,
        id: u16,
        x: i32,
        y: i32,
        z: i32,
        start: [f64; 3],
        end: [f64; 3],
    ) -> Result<Option<RayHit>, Unsupported> {
        let origin = [f64::from(x), f64::from(y), f64::from(z)];
        let local = |p: [f64; 3]| sub(p, origin);
        let hit_at = |(side, p): (i32, [f64; 3])| RayHit {
            x,
            y,
            z,
            side,
            hit: [p[0] + origin[0], p[1] + origin[1], p[2] + origin[2]],
            miss: false,
        };
        if self
            .blocks
            .def(id)
            .is_some_and(|d| d.info.class == "BlockStairs")
        {
            // BlockStairs.collisionRayTrace: the eight octants, less the
            // two the stair's shape leaves out; the hit farthest from the
            // ray's end (the first along it) wins.
            let meta = self.block_metadata(x, y, z);
            let gaps = STAIR_GAPS[usize::from(meta & 3) + if meta & 4 == 4 { 4 } else { 0 }];
            let mut best: Option<RayHit> = None;
            let mut far = 0.0;
            for o in 0..8 {
                if gaps.contains(&o) {
                    continue;
                }
                let lo = |bit: usize| 0.5 * ((o / bit) % 2) as f32;
                let b = [lo(1), lo(2), lo(4), 0.5 + lo(1), 0.5 + lo(2), 0.5 + lo(4)].map(f64::from);
                if let Some(h) = trace_bounds(b, local(start), local(end)).map(hit_at) {
                    let d = square_distance(h.hit, end);
                    if d > far {
                        best = Some(h);
                        far = d;
                    }
                }
            }
            return Ok(best);
        }
        let b = self.selection_bounds(id, x, y, z)?;
        Ok(trace_bounds(b, local(start), local(end)).map(hit_at))
    }

    /// `World.rayTraceBlocks(start, end, includeLiquids,
    /// ignoreBlockWithoutBoundingBox, returnLastUncollidableBlock)`.
    #[allow(clippy::too_many_lines)]
    pub fn ray_trace_blocks(
        &self,
        start: [f64; 3],
        end: [f64; 3],
        liquids: bool,
        ignore_no_box: bool,
        return_last: bool,
    ) -> Result<Option<RayHit>, Unsupported> {
        if start.iter().chain(end.iter()).any(|v| v.is_nan()) {
            return Ok(None);
        }
        let floor = mc_core::math::floor_double;
        let (ex, ey, ez) = (floor(end[0]), floor(end[1]), floor(end[2]));
        let (mut bx, mut by, mut bz) = (floor(start[0]), floor(start[1]), floor(start[2]));
        let mut p = start;
        let id = self.block_or_air(bx, by, bz);
        let meta = self.block_metadata(bx, by, bz);
        if (!ignore_no_box || self.has_collision_box(id, meta)) && self.stops_ray(id, meta, liquids)
        {
            if let Some(h) = self.collision_ray_trace(id, bx, by, bz, p, end)? {
                return Ok(Some(h));
            }
        }
        let mut last: Option<RayHit> = None;
        let mut steps = 200;
        while steps >= 0 {
            steps -= 1;
            if p.iter().any(|v| v.is_nan()) {
                return Ok(None);
            }
            if (bx, by, bz) == (ex, ey, ez) {
                return Ok(if return_last { last } else { None });
            }
            let edge = |e: i32, b: i32| {
                if e > b {
                    Some(f64::from(b) + 1.0)
                } else if e < b {
                    Some(f64::from(b) + 0.0)
                } else {
                    None
                }
            };
            let (nx, ny, nz) = (edge(ex, bx), edge(ey, by), edge(ez, bz));
            let d = sub(end, p);
            let tx = nx.map_or(999.0, |v| (v - p[0]) / d[0]);
            let ty = ny.map_or(999.0, |v| (v - p[1]) / d[1]);
            let tz = nz.map_or(999.0, |v| (v - p[2]) / d[2]);
            let side;
            if tx < ty && tx < tz {
                side = if ex > bx { 4 } else { 5 };
                p = [nx.unwrap_or(999.0), p[1] + d[1] * tx, p[2] + d[2] * tx];
            } else if ty < tz {
                side = if ey > by { 0 } else { 1 };
                p = [p[0] + d[0] * ty, ny.unwrap_or(999.0), p[2] + d[2] * ty];
            } else {
                side = if ez > bz { 2 } else { 3 };
                p = [p[0] + d[0] * tz, p[1] + d[1] * tz, nz.unwrap_or(999.0)];
            }
            bx = floor(p[0]);
            if side == 5 {
                bx -= 1;
            }
            by = floor(p[1]);
            if side == 1 {
                by -= 1;
            }
            bz = floor(p[2]);
            if side == 3 {
                bz -= 1;
            }
            let id = self.block_or_air(bx, by, bz);
            let meta = self.block_metadata(bx, by, bz);
            if !ignore_no_box || self.has_collision_box(id, meta) {
                if self.stops_ray(id, meta, liquids) {
                    if let Some(h) = self.collision_ray_trace(id, bx, by, bz, p, end)? {
                        return Ok(Some(h));
                    }
                } else {
                    last = Some(RayHit {
                        x: bx,
                        y: by,
                        z: bz,
                        side,
                        hit: p,
                        miss: true,
                    });
                }
            }
        }
        Ok(if return_last { last } else { None })
    }
}
