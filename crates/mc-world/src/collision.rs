//! Block collision geometry: `Block.addCollisionBoxesToList` /
//! `getCollisionBoundingBoxFromPool` of every vanilla block class, and the
//! block part of `World.getCollidingBoundingBoxes`.
//!
//! Java keeps a block's bounds in mutable fields of the shared block
//! instance. Shapes that set their bounds before use are ported exactly.
//! The few that read bounds some other call left behind (chests, anvils,
//! beds' neighbours of state; ladders with metadata outside 2..=5) use the
//! class's initial bounds here, which is what a fresh server has until a
//! ray trace touches the block.

use mc_core::math::{AxisAlignedBB, floor_double};

use crate::light::{ChunkMap, Lighting};

/// How a block's collision boxes are built (`BlockFastProps::shape`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CollisionShape {
    /// The block's bounds (`Block`'s default).
    #[default]
    Bounds,
    /// No collision (`getCollisionBoundingBoxFromPool` returns null).
    Empty,
    /// No collision boxes, but a collision box from the bounds
    /// (`BlockEndPortal`'s empty `addCollisionBoxesToList`).
    NoBoxes,
    /// A full cube whatever the bounds (`BlockFarmland`).
    FullCube,
    /// `BlockCactus`.
    Cactus,
    /// `BlockCake`.
    Cake,
    /// `BlockCarpet` (a flat box).
    Carpet,
    /// `BlockSnow` (layer height).
    Snow,
    /// `BlockSoulSand`.
    SoulSand,
    /// `BlockCauldron`.
    Cauldron,
    /// `BlockHopper`.
    Hopper,
    /// `BlockBrewingStand`.
    BrewingStand,
    /// `BlockEndPortalFrame`.
    EndPortalFrame,
    /// `BlockFence`.
    Fence,
    /// `BlockFenceGate`.
    FenceGate,
    /// `BlockPane` and subclasses.
    Pane,
    /// `BlockWall`.
    Wall,
    /// `BlockStairs`.
    Stairs,
    /// `BlockSlab`, single (`false`) or double.
    Slab(bool),
    /// `BlockDoor`.
    Door,
    /// `BlockLadder`.
    Ladder,
    /// `BlockTrapDoor`.
    TrapDoor,
    /// `BlockSkull`.
    Skull,
    /// `BlockCocoa`.
    Cocoa,
    /// `BlockPistonBase` (shortened on the head side while extended).
    PistonBase,
    /// `BlockPistonExtension`.
    PistonExtension,
    /// `BlockLilyPad` (none for boats).
    LilyPad,
    /// `BlockPistonMoving`: its tile entity's block, part way moved.
    Moving,
}

impl CollisionShape {
    /// The shape of a vanilla block class (`full` = `BlockSlab.isFullBlock`).
    #[must_use]
    pub fn of_class(class: &str, full_slab: bool) -> Self {
        match class {
            "BlockAir"
            | "BlockSapling"
            | "BlockDynamicLiquid"
            | "BlockStaticLiquid"
            | "BlockRailPowered"
            | "BlockRailDetector"
            | "BlockRail"
            | "BlockWeb"
            | "BlockTallGrass"
            | "BlockDeadBush"
            | "BlockFlower"
            | "BlockMushroom"
            | "BlockCrops"
            | "BlockCarrot"
            | "BlockPotato"
            | "BlockStem"
            | "BlockNetherWart"
            | "BlockDoublePlant"
            | "BlockReed"
            | "BlockTorch"
            | "BlockRedstoneTorch"
            | "BlockFire"
            | "BlockRedstoneWire"
            | "BlockSign"
            | "BlockLever"
            | "BlockPressurePlate"
            | "BlockPressurePlateWeighted"
            | "BlockButtonStone"
            | "BlockButtonWood"
            | "BlockPortal"
            | "BlockVine"
            | "BlockTripWire"
            | "BlockTripWireHook" => Self::Empty,
            "BlockEndPortal" => Self::NoBoxes,
            // A moving piston's box comes from its tile entity; tile
            // entities are not modelled, so it has none (as vanilla without
            // the tile entity).
            "BlockPistonMoving" => Self::Moving,
            "BlockFarmland" => Self::FullCube,
            "BlockCactus" => Self::Cactus,
            "BlockCake" => Self::Cake,
            "BlockCarpet" => Self::Carpet,
            "BlockSnow" => Self::Snow,
            "BlockSoulSand" => Self::SoulSand,
            "BlockCauldron" => Self::Cauldron,
            "BlockHopper" => Self::Hopper,
            "BlockBrewingStand" => Self::BrewingStand,
            "BlockEndPortalFrame" => Self::EndPortalFrame,
            "BlockFence" => Self::Fence,
            "BlockFenceGate" => Self::FenceGate,
            "BlockPane" | "BlockStainedGlassPane" => Self::Pane,
            "BlockWall" => Self::Wall,
            "BlockStairs" => Self::Stairs,
            "BlockStoneSlab" | "BlockWoodSlab" => Self::Slab(full_slab),
            "BlockDoor" => Self::Door,
            "BlockLadder" => Self::Ladder,
            "BlockTrapDoor" => Self::TrapDoor,
            "BlockSkull" => Self::Skull,
            "BlockCocoa" => Self::Cocoa,
            "BlockPistonBase" => Self::PistonBase,
            "BlockPistonExtension" => Self::PistonExtension,
            "BlockLilyPad" => Self::LilyPad,
            _ => Self::Bounds,
        }
    }
}

/// Bounds as `setBlockBounds(float...)` stores them.
pub(crate) type Bounds = [f32; 6];

fn widen(b: Bounds) -> [f64; 6] {
    b.map(f64::from)
}

/// `(double) x + minX ...`.
fn at(x: i32, y: i32, z: i32, b: [f64; 6]) -> AxisAlignedBB {
    let (fx, fy, fz) = (f64::from(x), f64::from(y), f64::from(z));
    AxisAlignedBB::new(
        fx + b[0],
        fy + b[1],
        fz + b[2],
        fx + b[3],
        fy + b[4],
        fz + b[5],
    )
}

fn push(out: &mut Vec<AxisAlignedBB>, mask: &AxisAlignedBB, bb: AxisAlignedBB) {
    if mask.intersects_with(&bb) {
        out.push(bb);
    }
}

impl<M: ChunkMap + ?Sized> Lighting<'_, M> {
    pub(crate) fn block_or_air(&self, x: i32, y: i32, z: i32) -> u16 {
        let id = self.block_id(x, y, z);
        if self.blocks.def_exact(id).is_some() {
            id
        } else {
            0
        }
    }

    pub(crate) fn is_named(&self, id: u16, name: &str) -> bool {
        self.blocks.id_from_name(name) == Some(id)
    }

    fn class_of(&self, id: u16) -> &str {
        self.blocks.def(id).map_or("BlockAir", |d| d.info.class)
    }

    /// `BlockFence.canConnectFenceTo` / `BlockWall.canConnectWallTo`.
    pub(crate) fn fence_connects(&self, own: u16, x: i32, y: i32, z: i32) -> bool {
        let id = self.block_or_air(x, y, z);
        if id == own || self.is_named(id, "fence_gate") {
            return true;
        }
        self.blocks.def(id).is_some_and(|d| {
            d.material.opaque && d.info.render_as_normal && d.material.name != "gourd"
        })
    }

    /// `BlockPane.canPaneConnectToBlock`.
    pub(crate) fn pane_connects(&self, own: u16, x: i32, y: i32, z: i32) -> bool {
        let id = self.block_or_air(x, y, z);
        let Some(def) = self.blocks.def(id) else {
            return false;
        };
        def.info.full_block
            || id == own
            || self.is_named(id, "glass")
            || self.is_named(id, "stained_glass")
            || self.is_named(id, "stained_glass_pane")
            || matches!(def.info.class, "BlockPane" | "BlockStainedGlassPane")
    }

    fn is_stairs(&self, x: i32, y: i32, z: i32) -> bool {
        self.class_of(self.block_or_air(x, y, z)) == "BlockStairs"
    }

    /// `BlockStairs.func_150146_f`: stairs there with exactly `meta`.
    fn stairs_with(&self, x: i32, y: i32, z: i32, meta: u8) -> bool {
        self.is_stairs(x, y, z) && self.block_metadata(x, y, z) == meta
    }

    /// `BlockStairs.func_150145_f`: the upper step (and whether the
    /// third box may follow).
    fn stairs_step(&self, x: i32, y: i32, z: i32) -> (Bounds, bool) {
        let meta = self.block_metadata(x, y, z);
        let dir = meta & 3;
        let (mut y0, mut y1) = (0.5_f32, 1.0_f32);
        if meta & 4 != 0 {
            (y0, y1) = (0.0, 0.5);
        }
        let (mut x0, mut x1, mut z0, mut z1) = (0.0_f32, 1.0_f32, 0.0_f32, 0.5_f32);
        let mut full = true;
        let neighbour = |nx: i32, nz: i32| {
            let m = self.block_metadata(nx, y, nz);
            (self.is_stairs(nx, y, nz) && (meta & 4) == (m & 4)).then_some(m & 3)
        };
        match dir {
            0 => {
                x0 = 0.5;
                z1 = 1.0;
                if let Some(n) = neighbour(x + 1, z) {
                    if n == 3 && !self.stairs_with(x, y, z + 1, meta) {
                        z1 = 0.5;
                        full = false;
                    } else if n == 2 && !self.stairs_with(x, y, z - 1, meta) {
                        z0 = 0.5;
                        full = false;
                    }
                }
            }
            1 => {
                x1 = 0.5;
                z1 = 1.0;
                if let Some(n) = neighbour(x - 1, z) {
                    if n == 3 && !self.stairs_with(x, y, z + 1, meta) {
                        z1 = 0.5;
                        full = false;
                    } else if n == 2 && !self.stairs_with(x, y, z - 1, meta) {
                        z0 = 0.5;
                        full = false;
                    }
                }
            }
            2 => {
                z0 = 0.5;
                z1 = 1.0;
                if let Some(n) = neighbour(x, z + 1) {
                    if n == 1 && !self.stairs_with(x + 1, y, z, meta) {
                        x1 = 0.5;
                        full = false;
                    } else if n == 0 && !self.stairs_with(x - 1, y, z, meta) {
                        x0 = 0.5;
                        full = false;
                    }
                }
            }
            _ => {
                if let Some(n) = neighbour(x, z - 1) {
                    if n == 1 && !self.stairs_with(x + 1, y, z, meta) {
                        x1 = 0.5;
                        full = false;
                    } else if n == 0 && !self.stairs_with(x - 1, y, z, meta) {
                        x0 = 0.5;
                        full = false;
                    }
                }
            }
        }
        ([x0, y0, z0, x1, y1, z1], full)
    }

    /// `BlockStairs.func_150144_g`: the inner-corner box, if any.
    fn stairs_corner(&self, x: i32, y: i32, z: i32) -> Option<Bounds> {
        let meta = self.block_metadata(x, y, z);
        let dir = meta & 3;
        let (mut y0, mut y1) = (0.5_f32, 1.0_f32);
        if meta & 4 != 0 {
            (y0, y1) = (0.0, 0.5);
        }
        let (mut x0, mut x1, mut z0, mut z1) = (0.0_f32, 0.5_f32, 0.5_f32, 1.0_f32);
        let mut corner = false;
        let neighbour = |nx: i32, nz: i32| {
            let m = self.block_metadata(nx, y, nz);
            (self.is_stairs(nx, y, nz) && (meta & 4) == (m & 4)).then_some(m & 3)
        };
        match dir {
            0 => {
                if let Some(n) = neighbour(x - 1, z) {
                    if n == 3 && !self.stairs_with(x, y, z - 1, meta) {
                        (z0, z1) = (0.0, 0.5);
                        corner = true;
                    } else if n == 2 && !self.stairs_with(x, y, z + 1, meta) {
                        (z0, z1) = (0.5, 1.0);
                        corner = true;
                    }
                }
            }
            1 => {
                if let Some(n) = neighbour(x + 1, z) {
                    (x0, x1) = (0.5, 1.0);
                    if n == 3 && !self.stairs_with(x, y, z - 1, meta) {
                        (z0, z1) = (0.0, 0.5);
                        corner = true;
                    } else if n == 2 && !self.stairs_with(x, y, z + 1, meta) {
                        (z0, z1) = (0.5, 1.0);
                        corner = true;
                    }
                }
            }
            2 => {
                if let Some(n) = neighbour(x, z - 1) {
                    (z0, z1) = (0.0, 0.5);
                    if n == 1 && !self.stairs_with(x - 1, y, z, meta) {
                        corner = true;
                    } else if n == 0 && !self.stairs_with(x + 1, y, z, meta) {
                        (x0, x1) = (0.5, 1.0);
                        corner = true;
                    }
                }
            }
            _ => {
                if let Some(n) = neighbour(x, z + 1) {
                    if n == 1 && !self.stairs_with(x - 1, y, z, meta) {
                        corner = true;
                    } else if n == 0 && !self.stairs_with(x + 1, y, z, meta) {
                        (x0, x1) = (0.5, 1.0);
                        corner = true;
                    }
                }
            }
        }
        corner.then_some([x0, y0, z0, x1, y1, z1])
    }

    /// `BlockDoor.func_150011_b(getFullMetadata(x, y, z))`.
    pub(crate) fn door_bounds(&self, x: i32, y: i32, z: i32) -> Bounds {
        let meta = i32::from(self.block_metadata(x, y, z));
        let upper = meta & 8 != 0;
        let (lower, top) = if upper {
            (i32::from(self.block_metadata(x, y - 1, z)), meta)
        } else {
            (meta, i32::from(self.block_metadata(x, y + 1, z)))
        };
        let full = (lower & 7) | if upper { 8 } else { 0 } | if top & 1 != 0 { 16 } else { 0 };
        let t = 0.1875_f32;
        let open = full & 4 != 0;
        let hinge = full & 16 != 0;
        match (full & 3, open, hinge) {
            (0, true, false) => [0.0, 0.0, 0.0, 1.0, 1.0, t],
            (0, true, true) => [0.0, 0.0, 1.0 - t, 1.0, 1.0, 1.0],
            (0, false, _) => [0.0, 0.0, 0.0, t, 1.0, 1.0],
            (1, true, false) => [1.0 - t, 0.0, 0.0, 1.0, 1.0, 1.0],
            (1, true, true) => [0.0, 0.0, 0.0, t, 1.0, 1.0],
            (1, false, _) => [0.0, 0.0, 0.0, 1.0, 1.0, t],
            (2, true, false) => [0.0, 0.0, 1.0 - t, 1.0, 1.0, 1.0],
            (2, true, true) => [0.0, 0.0, 0.0, 1.0, 1.0, t],
            (2, false, _) => [1.0 - t, 0.0, 0.0, 1.0, 1.0, 1.0],
            (_, true, false) => [0.0, 0.0, 0.0, t, 1.0, 1.0],
            (_, true, true) => [1.0 - t, 0.0, 0.0, 1.0, 1.0, 1.0],
            (_, false, _) => [0.0, 0.0, 1.0 - t, 1.0, 1.0, 1.0],
        }
    }

    /// `addCollisionBoxesToList(x, y, z, mask, list, collider)` of the block
    /// there (`boat`: the collider is an `EntityBoat`).
    #[allow(clippy::too_many_lines)]
    pub fn add_collision_boxes(
        &self,
        x: i32,
        y: i32,
        z: i32,
        mask: &AxisAlignedBB,
        boat: bool,
        out: &mut Vec<AxisAlignedBB>,
    ) {
        let id = self.block_or_air(x, y, z);
        let fast = self.blocks.fast(id);
        let table = || {
            self.blocks
                .def(id)
                .map_or([0.0, 0.0, 0.0, 1.0, 1.0, 1.0], |d| d.info.bounds)
        };
        let meta = self.block_metadata(x, y, z);
        let f = |b: Bounds| at(x, y, z, widen(b));
        match fast.shape {
            CollisionShape::Empty | CollisionShape::NoBoxes => {}
            CollisionShape::Bounds => push(out, mask, at(x, y, z, table())),
            CollisionShape::LilyPad => {
                if !boat {
                    push(out, mask, at(x, y, z, table()));
                }
            }
            CollisionShape::FullCube => push(out, mask, f([0.0, 0.0, 0.0, 1.0, 1.0, 1.0])),
            CollisionShape::Cactus => {
                let e = 0.0625_f32;
                let bb = AxisAlignedBB::new(
                    f64::from(x as f32 + e),
                    f64::from(y),
                    f64::from(z as f32 + e),
                    f64::from((x + 1) as f32 - e),
                    f64::from((y + 1) as f32 - e),
                    f64::from((z + 1) as f32 - e),
                );
                push(out, mask, bb);
            }
            CollisionShape::Cake => {
                let e = 0.0625_f32;
                let start = (1 + i32::from(meta) * 2) as f32 / 16.0;
                let bb = AxisAlignedBB::new(
                    f64::from(x as f32 + start),
                    f64::from(y),
                    f64::from(z as f32 + e),
                    f64::from((x + 1) as f32 - e),
                    f64::from(y as f32 + 0.5 - e),
                    f64::from((z + 1) as f32 - e),
                );
                push(out, mask, bb);
            }
            CollisionShape::Carpet => {
                let b = table();
                let (fx, fy, fz) = (f64::from(x), f64::from(y), f64::from(z));
                let bb = AxisAlignedBB::new(
                    fx + b[0],
                    fy + b[1],
                    fz + b[2],
                    fx + b[3],
                    f64::from(y as f32),
                    fz + b[5],
                );
                push(out, mask, bb);
            }
            CollisionShape::Snow => {
                let b = table();
                let (fx, fy, fz) = (f64::from(x), f64::from(y), f64::from(z));
                let top = f64::from(y as f32 + f32::from(meta & 7) * 0.125);
                push(
                    out,
                    mask,
                    AxisAlignedBB::new(fx + b[0], fy + b[1], fz + b[2], fx + b[3], top, fz + b[5]),
                );
            }
            CollisionShape::SoulSand => {
                let bb = AxisAlignedBB::new(
                    f64::from(x),
                    f64::from(y),
                    f64::from(z),
                    f64::from(x + 1),
                    f64::from((y + 1) as f32 - 0.125),
                    f64::from(z + 1),
                );
                push(out, mask, bb);
            }
            CollisionShape::Cauldron | CollisionShape::Hopper => {
                let floor = if fast.shape == CollisionShape::Cauldron {
                    0.3125
                } else {
                    0.625
                };
                let w = 0.125_f32;
                for b in [
                    [0.0, 0.0, 0.0, 1.0, floor, 1.0],
                    [0.0, 0.0, 0.0, w, 1.0, 1.0],
                    [0.0, 0.0, 0.0, 1.0, 1.0, w],
                    [1.0 - w, 0.0, 0.0, 1.0, 1.0, 1.0],
                    [0.0, 0.0, 1.0 - w, 1.0, 1.0, 1.0],
                ] {
                    push(out, mask, f(b));
                }
            }
            CollisionShape::BrewingStand => {
                push(out, mask, f([0.4375, 0.0, 0.4375, 0.5625, 0.875, 0.5625]));
                push(out, mask, f([0.0, 0.0, 0.0, 1.0, 0.125, 1.0]));
            }
            CollisionShape::EndPortalFrame => {
                push(out, mask, f([0.0, 0.0, 0.0, 1.0, 0.8125, 1.0]));
                if meta & 4 != 0 {
                    push(out, mask, f([0.3125, 0.8125, 0.3125, 0.6875, 1.0, 0.6875]));
                }
            }
            CollisionShape::Fence => {
                let n = self.fence_connects(id, x, y, z - 1);
                let s = self.fence_connects(id, x, y, z + 1);
                let w = self.fence_connects(id, x - 1, y, z);
                let e = self.fence_connects(id, x + 1, y, z);
                let (mut x0, mut x1) = (0.375_f32, 0.625_f32);
                let (mut z0, mut z1) = (0.375_f32, 0.625_f32);
                if n {
                    z0 = 0.0;
                }
                if s {
                    z1 = 1.0;
                }
                if n || s {
                    push(out, mask, f([x0, 0.0, z0, x1, 1.5, z1]));
                }
                (z0, z1) = (0.375, 0.625);
                if w {
                    x0 = 0.0;
                }
                if e {
                    x1 = 1.0;
                }
                if w || e || (!n && !s) {
                    push(out, mask, f([x0, 0.0, z0, x1, 1.5, z1]));
                }
            }
            CollisionShape::FenceGate => {
                if meta & 4 == 0 {
                    let bb = if meta != 2 && meta != 0 {
                        AxisAlignedBB::new(
                            f64::from(x as f32 + 0.375),
                            f64::from(y),
                            f64::from(z),
                            f64::from(x as f32 + 0.625),
                            f64::from(y as f32 + 1.5),
                            f64::from(z + 1),
                        )
                    } else {
                        AxisAlignedBB::new(
                            f64::from(x),
                            f64::from(y),
                            f64::from(z as f32 + 0.375),
                            f64::from(x + 1),
                            f64::from(y as f32 + 1.5),
                            f64::from(z as f32 + 0.625),
                        )
                    };
                    push(out, mask, bb);
                }
            }
            CollisionShape::Pane => {
                let n = self.pane_connects(id, x, y, z - 1);
                let s = self.pane_connects(id, x, y, z + 1);
                let w = self.pane_connects(id, x - 1, y, z);
                let e = self.pane_connects(id, x + 1, y, z);
                let any = w || e || n || s;
                if (!w || !e) && any {
                    if w && !e {
                        push(out, mask, f([0.0, 0.0, 0.4375, 0.5, 1.0, 0.5625]));
                    } else if !w && e {
                        push(out, mask, f([0.5, 0.0, 0.4375, 1.0, 1.0, 0.5625]));
                    }
                } else {
                    push(out, mask, f([0.0, 0.0, 0.4375, 1.0, 1.0, 0.5625]));
                }
                if (!n || !s) && any {
                    if n && !s {
                        push(out, mask, f([0.4375, 0.0, 0.0, 0.5625, 1.0, 0.5]));
                    } else if !n && s {
                        push(out, mask, f([0.4375, 0.0, 0.5, 0.5625, 1.0, 1.0]));
                    }
                } else {
                    push(out, mask, f([0.4375, 0.0, 0.0, 0.5625, 1.0, 1.0]));
                }
            }
            CollisionShape::Wall => {
                let n = self.fence_connects(id, x, y, z - 1);
                let s = self.fence_connects(id, x, y, z + 1);
                let w = self.fence_connects(id, x - 1, y, z);
                let e = self.fence_connects(id, x + 1, y, z);
                let (mut x0, mut x1, mut z0, mut z1) = (0.25_f32, 0.75_f32, 0.25_f32, 0.75_f32);
                if n {
                    z0 = 0.0;
                }
                if s {
                    z1 = 1.0;
                }
                if w {
                    x0 = 0.0;
                }
                if e {
                    x1 = 1.0;
                }
                if n && s && !w && !e {
                    (x0, x1) = (0.3125, 0.6875);
                } else if !n && !s && w && e {
                    (z0, z1) = (0.3125, 0.6875);
                }
                // getCollisionBoundingBoxFromPool raises maxY to 1.5 (a double).
                let mut b = widen([x0, 0.0, z0, x1, 0.0, z1]);
                b[4] = 1.5;
                push(out, mask, at(x, y, z, b));
            }
            CollisionShape::Stairs => {
                let base = if meta & 4 != 0 {
                    [0.0, 0.5, 0.0, 1.0, 1.0, 1.0]
                } else {
                    [0.0, 0.0, 0.0, 1.0, 0.5, 1.0]
                };
                push(out, mask, f(base));
                let (step, full) = self.stairs_step(x, y, z);
                push(out, mask, f(step));
                if full && let Some(corner) = self.stairs_corner(x, y, z) {
                    push(out, mask, f(corner));
                }
            }
            CollisionShape::Slab(full) => {
                let b = if full {
                    [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]
                } else if meta & 8 != 0 {
                    [0.0, 0.5, 0.0, 1.0, 1.0, 1.0]
                } else {
                    [0.0, 0.0, 0.0, 1.0, 0.5, 1.0]
                };
                push(out, mask, f(b));
            }
            CollisionShape::Door => push(out, mask, f(self.door_bounds(x, y, z))),
            CollisionShape::Ladder => {
                let t = 0.125_f32;
                match meta {
                    2 => push(out, mask, f([0.0, 0.0, 1.0 - t, 1.0, 1.0, 1.0])),
                    3 => push(out, mask, f([0.0, 0.0, 0.0, 1.0, 1.0, t])),
                    4 => push(out, mask, f([1.0 - t, 0.0, 0.0, 1.0, 1.0, 1.0])),
                    5 => push(out, mask, f([0.0, 0.0, 0.0, t, 1.0, 1.0])),
                    // Bounds left over from another call in vanilla.
                    _ => push(out, mask, at(x, y, z, table())),
                }
            }
            CollisionShape::TrapDoor => {
                let t = 0.1875_f32;
                let mut b = if meta & 8 != 0 {
                    [0.0, 1.0 - t, 0.0, 1.0, 1.0, 1.0]
                } else {
                    [0.0, 0.0, 0.0, 1.0, t, 1.0]
                };
                if meta & 4 != 0 {
                    b = match meta & 3 {
                        0 => [0.0, 0.0, 1.0 - t, 1.0, 1.0, 1.0],
                        1 => [0.0, 0.0, 0.0, 1.0, 1.0, t],
                        2 => [1.0 - t, 0.0, 0.0, 1.0, 1.0, 1.0],
                        _ => [0.0, 0.0, 0.0, t, 1.0, 1.0],
                    };
                }
                push(out, mask, f(b));
            }
            CollisionShape::Skull => {
                let b = match meta & 7 {
                    2 => [0.25, 0.25, 0.5, 0.75, 0.75, 1.0],
                    3 => [0.25, 0.25, 0.0, 0.75, 0.75, 0.5],
                    4 => [0.5, 0.25, 0.25, 1.0, 0.75, 0.75],
                    5 => [0.0, 0.25, 0.25, 0.5, 0.75, 0.75],
                    _ => [0.25, 0.0, 0.25, 0.75, 0.5, 0.75],
                };
                push(out, mask, f(b));
            }
            CollisionShape::Cocoa => {
                let age = i32::from((meta & 12) >> 2);
                let w = 4 + age * 2;
                let h = 5 + age * 2;
                let half = w as f32 / 2.0;
                let low = (12.0 - h as f32) / 16.0;
                let b = match meta & 3 {
                    0 => [
                        (8.0 - half) / 16.0,
                        low,
                        (15.0 - w as f32) / 16.0,
                        (8.0 + half) / 16.0,
                        0.75,
                        0.9375,
                    ],
                    1 => [
                        0.0625,
                        low,
                        (8.0 - half) / 16.0,
                        (1.0 + w as f32) / 16.0,
                        0.75,
                        (8.0 + half) / 16.0,
                    ],
                    2 => [
                        (8.0 - half) / 16.0,
                        low,
                        0.0625,
                        (8.0 + half) / 16.0,
                        0.75,
                        (1.0 + w as f32) / 16.0,
                    ],
                    _ => [
                        (15.0 - w as f32) / 16.0,
                        low,
                        (8.0 - half) / 16.0,
                        0.9375,
                        0.75,
                        (8.0 + half) / 16.0,
                    ],
                };
                push(out, mask, f(b));
            }
            CollisionShape::Moving => {
                // getCollisionBoundingBoxFromPool: from the tile entity
                // (none without one).
                if let Some(t) = self.piston_tile_at(x, y, z) {
                    let mut f = t.progress_at(0.0);
                    if t.extending {
                        f = 1.0 - f;
                    }
                    if let Some(bb) = self.moving_box(&t, x, y, z, f) {
                        push(out, mask, bb);
                    }
                }
            }
            CollisionShape::PistonBase => {
                let b: Bounds = if meta & 8 == 0 {
                    [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]
                } else {
                    match meta & 7 {
                        0 => [0.0, 0.25, 0.0, 1.0, 1.0, 1.0],
                        1 => [0.0, 0.0, 0.0, 1.0, 0.75, 1.0],
                        2 => [0.0, 0.0, 0.25, 1.0, 1.0, 1.0],
                        3 => [0.0, 0.0, 0.0, 1.0, 1.0, 0.75],
                        4 => [0.25, 0.0, 0.0, 1.0, 1.0, 1.0],
                        5 => [0.0, 0.0, 0.0, 0.75, 1.0, 1.0],
                        // No case: the full cube addCollisionBoxesToList set.
                        _ => [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                    }
                };
                push(out, mask, f(b));
            }
            CollisionShape::PistonExtension => {
                let pair: [Bounds; 2] = match (meta & 7).min(5) {
                    0 => [
                        [0.0, 0.0, 0.0, 1.0, 0.25, 1.0],
                        [0.375, 0.25, 0.375, 0.625, 1.0, 0.625],
                    ],
                    1 => [
                        [0.0, 0.75, 0.0, 1.0, 1.0, 1.0],
                        [0.375, 0.0, 0.375, 0.625, 0.75, 0.625],
                    ],
                    2 => [
                        [0.0, 0.0, 0.0, 1.0, 1.0, 0.25],
                        [0.25, 0.375, 0.25, 0.75, 0.625, 1.0],
                    ],
                    3 => [
                        [0.0, 0.0, 0.75, 1.0, 1.0, 1.0],
                        [0.25, 0.375, 0.0, 0.75, 0.625, 0.75],
                    ],
                    4 => [
                        [0.0, 0.0, 0.0, 0.25, 1.0, 1.0],
                        [0.375, 0.25, 0.25, 0.625, 0.75, 1.0],
                    ],
                    _ => [
                        [0.75, 0.0, 0.0, 1.0, 1.0, 1.0],
                        [0.0, 0.375, 0.25, 0.75, 0.625, 0.75],
                    ],
                };
                for b in pair {
                    push(out, mask, f(b));
                }
            }
        }
    }

    /// `World.isBlockFullCube(x, y, z)`: the block's
    /// `getCollisionBoundingBoxFromPool` has an average edge of at least 1.
    ///
    /// Classes that do not override it return whatever bounds the shared
    /// block instance holds; here those are the bounds its own
    /// `addCollisionBoxesToList` leaves behind (stairs, hoppers, cauldrons
    /// and piston heads end on a full cube, brewing stands and end portal
    /// frames on their item shape, fences on their own connections), which
    /// is the state after the collision checks entities run first.
    #[must_use]
    pub fn is_block_full_cube(&self, x: i32, y: i32, z: i32) -> bool {
        let id = self.block_or_air(x, y, z);
        let full = |b: Bounds| at(x, y, z, widen(b)).average_edge_length() >= 1.0;
        match self.blocks.fast(id).shape {
            CollisionShape::Empty | CollisionShape::Pane => false,
            CollisionShape::NoBoxes => {
                let table = self.blocks.def(id).map_or([0.0; 6], |d| d.info.bounds);
                at(x, y, z, table).average_edge_length() >= 1.0
            }
            CollisionShape::FullCube
            | CollisionShape::Stairs
            | CollisionShape::Hopper
            | CollisionShape::Cauldron
            | CollisionShape::PistonExtension => full([0.0, 0.0, 0.0, 1.0, 1.0, 1.0]),
            CollisionShape::BrewingStand => full([0.0, 0.0, 0.0, 1.0, 0.125, 1.0]),
            CollisionShape::EndPortalFrame => full([0.0, 0.0, 0.0, 1.0, 0.8125, 1.0]),
            CollisionShape::Fence => {
                let n = self.fence_connects(id, x, y, z - 1);
                let s = self.fence_connects(id, x, y, z + 1);
                let w = self.fence_connects(id, x - 1, y, z);
                let e = self.fence_connects(id, x + 1, y, z);
                let pick = |c: bool, v: f32, o: f32| if c { v } else { o };
                full([
                    pick(w, 0.0, 0.375),
                    0.0,
                    pick(n, 0.0, 0.375),
                    pick(e, 1.0, 0.625),
                    1.0,
                    pick(s, 1.0, 0.625),
                ])
            }
            // The rest build their one box from the collision box itself.
            _ => {
                let mask = AxisAlignedBB::new(
                    f64::from(x) - 1.0,
                    f64::from(y) - 1.0,
                    f64::from(z) - 1.0,
                    f64::from(x) + 2.0,
                    f64::from(y) + 2.0,
                    f64::from(z) + 2.0,
                );
                let mut boxes = Vec::with_capacity(1);
                self.add_collision_boxes(x, y, z, &mask, false, &mut boxes);
                boxes
                    .first()
                    .is_some_and(|b| b.average_edge_length() >= 1.0)
            }
        }
    }

    /// The block part of `World.getCollidingBoundingBoxes(entity, box)`:
    /// every block box intersecting `bb`, scanning x, then z, then y (from
    /// one below). Columns whose chunk is not loaded are skipped; outside
    /// the world border the blocks count as stone.
    #[must_use]
    pub fn block_collisions(&self, bb: &AxisAlignedBB, boat: bool) -> Vec<AxisAlignedBB> {
        let mut out = Vec::new();
        let (x0, x1) = (floor_double(bb.min_x), floor_double(bb.max_x + 1.0));
        let (y0, y1) = (floor_double(bb.min_y), floor_double(bb.max_y + 1.0));
        let (z0, z1) = (floor_double(bb.min_z), floor_double(bb.max_z + 1.0));
        for x in x0..x1 {
            for z in z0..z1 {
                // blockExists(x, 64, z)
                if self.chunks.chunk(x >> 4, z >> 4).is_none() {
                    continue;
                }
                for y in (y0 - 1)..y1 {
                    if (-30_000_000..30_000_000).contains(&x)
                        && (-30_000_000..30_000_000).contains(&z)
                    {
                        self.add_collision_boxes(x, y, z, bb, boat, &mut out);
                    } else {
                        // Blocks.stone: a full cube.
                        push(&mut out, bb, at(x, y, z, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]));
                    }
                }
            }
        }
        out
    }
}
