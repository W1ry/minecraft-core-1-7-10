//! Block behaviour: the Java callbacks a block class overrides, ported per
//! class as a [`BlockBehavior`] (cold path; hot properties stay in
//! `BlockFastProps`).
//!
//! A block whose Java class overrides a hook that its behaviour does not
//! [`BlockBehavior::ports`] makes every edit that would call that hook
//! [`crate::edit::Unsupported`]. Behaviours are registered per block id
//! ([`super::BlockRegistry::set_behavior`]), so mods can add or replace
//! them.

use std::fmt::Debug;
use std::sync::Arc;

use super::BlockRegistry;
use super::vanilla::{SLABS, STAIR_MODELS};

/// The world as a behaviour sees it (`World` calls a block class makes).
pub trait BlockWorld {
    /// Block properties.
    fn blocks(&self) -> &BlockRegistry;
    /// `getBlock(x, y, z)` as a registered id (air outside the world).
    fn block(&self, x: i32, y: i32, z: i32) -> u16;
    /// `getBlockMetadata(x, y, z)`.
    fn metadata(&self, x: i32, y: i32, z: i32) -> u8;
    /// `setBlockMetadataWithNotify(x, y, z, metadata, flags)`.
    fn set_metadata_with_notify(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        metadata: i32,
        flags: i32,
    ) -> bool;
    /// `setBlock(x, y, z, block, metadata, flags)` (flag 1 notifies the
    /// neighbours, flag 2 sends the change to clients).
    fn set_block_with_flags(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        block: u16,
        metadata: i32,
        flags: i32,
    ) -> bool;
    /// `scheduleBlockUpdate(x, y, z, block, delay)`.
    fn schedule_update(&mut self, x: i32, y: i32, z: i32, block: u16, delay: i32);
    /// `notifyBlocksOfNeighborChange(x, y, z, block)`.
    fn notify_neighbours(&mut self, x: i32, y: i32, z: i32, block: u16);
    /// `World.rand`.
    fn rand(&mut self) -> &mut mc_core::JavaRandom;
    /// `playSoundEffect(x, y, z, name, volume, pitch)`.
    fn play_sound(&mut self, name: &'static str, x: f64, y: f64, z: f64, volume: f32, pitch: f32);
    /// `!provider.hasNoSky`.
    fn has_sky(&self) -> bool;
    /// `provider.isHellWorld` (only the overworld exists: `false`).
    fn is_hell_world(&self) -> bool {
        false
    }
    /// `checkChunksExist(x1, y1, z1, x2, y2, z2)`.
    fn chunks_exist(&self, x1: i32, y1: i32, z1: i32, x2: i32, y2: i32, z2: i32) -> bool;
}

/// The entity placing a block (`EntityLivingBase` in `onBlockPlacedBy`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placer {
    /// `rotationYaw`.
    pub yaw: f32,
    /// `rotationPitch`.
    pub pitch: f32,
}

/// `Block`'s default `canPlaceBlockAt`: the block there is replaceable.
pub fn default_can_place(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
    w.blocks().fast(w.block(x, y, z)).is_replaceable
}

/// `World.doesBlockHaveSolidTopSurface(x, y, z)`.
pub fn has_solid_top_surface(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
    let id = w.block(x, y, z);
    let meta = w.metadata(x, y, z);
    let Some(def) = w.blocks().def(id) else {
        return false;
    };
    if def.material.opaque && def.info.render_as_normal {
        return true;
    }
    match def.info.class {
        "BlockStairs" => meta & 4 == 4,
        "BlockStoneSlab" | "BlockWoodSlab" => meta & 8 == 8,
        "BlockHopper" => true,
        "BlockSnow" => meta & 7 == 7,
        _ => false,
    }
}

/// A block class's server-side behaviour. Every method defaults to
/// `Block`'s own implementation.
pub trait BlockBehavior: Send + Sync + Debug {
    /// Whether this implementation ports the Java hook `hook`.
    fn ports(&self, hook: &str) -> bool;

    /// `canPlaceBlockAt`.
    fn can_place_block_at(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        default_can_place(w, x, y, z)
    }

    /// `onBlockPlaced(side, hitX, hitY, hitZ, metadata)`: the metadata to
    /// place with.
    fn on_block_placed(&self, side: i32, hit: (f32, f32, f32), metadata: i32) -> i32 {
        let _ = (side, hit);
        metadata
    }

    /// `onBlockPlacedBy(placer)`, after the block was set.
    fn on_block_placed_by(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, placer: Placer) {
        let _ = (w, x, y, z, placer);
    }

    /// Why `onBlockAdded` cannot run here yet (`None` = it can).
    fn refuse_add(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        let _ = (w, x, y, z);
        None
    }

    /// `onBlockActivated` (right click): whether it consumed the click.
    fn on_block_activated(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        let _ = (w, x, y, z);
        false
    }

    /// `onBlockAdded`, after the block was set.
    fn on_block_added(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let _ = (w, x, y, z);
    }

    /// `onNeighborBlockChange(neighbour block)`.
    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        neighbor: u16,
    ) {
        let _ = (w, x, y, z, neighbor);
    }

    /// `updateTick` (scheduled update).
    fn update_tick(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let _ = (w, x, y, z);
    }

    /// `tickRate(world)`.
    fn tick_rate(&self, w: &dyn BlockWorld) -> i32 {
        let _ = w;
        10
    }

    /// How far (cube radius) this block's reactions to a neighbour change
    /// or scheduled update can reach; edits are checked that far for
    /// behaviour that is not ported.
    fn reach(&self) -> i32 {
        0
    }

    /// `breakBlock(old block, old metadata)`, after the block was replaced.
    fn break_block(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, metadata: u8) {
        let _ = (w, x, y, z, metadata);
    }
}

/// `BlockRotatedPillar.onBlockPlaced`: logs and hay face the clicked axis.
fn pillar_metadata(side: i32, metadata: i32) -> i32 {
    let axis = match side {
        2 | 3 => 8,
        4 | 5 => 4,
        _ => 0,
    };
    (metadata & 3) | axis
}

/// Marks the leaves within `radius` as needing a decay check (`meta | 8`,
/// flag 4: no client update): `BlockLog.breakBlock` (radius 4, only leaves
/// without the flag) and `BlockLeaves.breakBlock` (radius 1, always).
fn flag_leaves(w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, radius: i32, only_unflagged: bool) {
    let r = radius + 1;
    if !w.chunks_exist(x - r, y - r, z - r, x + r, y + r, z + r) {
        return;
    }
    for dx in -radius..=radius {
        for dy in -radius..=radius {
            for dz in -radius..=radius {
                let (bx, by, bz) = (x + dx, y + dy, z + dz);
                let leaves = w
                    .blocks()
                    .def(w.block(bx, by, bz))
                    .is_some_and(|d| d.material.name == "leaves");
                if leaves {
                    let meta = i32::from(w.metadata(bx, by, bz));
                    if !only_unflagged || meta & 8 == 0 {
                        w.set_metadata_with_notify(bx, by, bz, meta | 8, 4);
                    }
                }
            }
        }
    }
}

/// `BlockOldLog` / `BlockNewLog`.
#[derive(Debug)]
struct Log;

impl BlockBehavior for Log {
    fn ports(&self, hook: &str) -> bool {
        matches!(hook, "onBlockPlaced" | "breakBlock")
    }
    fn on_block_placed(&self, side: i32, _hit: (f32, f32, f32), metadata: i32) -> i32 {
        pillar_metadata(side, metadata)
    }
    fn break_block(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, _metadata: u8) {
        flag_leaves(w, x, y, z, 4, true);
    }
}

/// `BlockHay` (a `BlockRotatedPillar`).
#[derive(Debug)]
struct Pillar;

impl BlockBehavior for Pillar {
    fn ports(&self, hook: &str) -> bool {
        hook == "onBlockPlaced"
    }
    fn on_block_placed(&self, side: i32, _hit: (f32, f32, f32), metadata: i32) -> i32 {
        pillar_metadata(side, metadata)
    }
}

/// `BlockQuartz`: the pillar variant (2) faces the clicked axis.
#[derive(Debug)]
struct Quartz;

impl BlockBehavior for Quartz {
    fn ports(&self, hook: &str) -> bool {
        hook == "onBlockPlaced"
    }
    fn on_block_placed(&self, side: i32, _hit: (f32, f32, f32), metadata: i32) -> i32 {
        if metadata != 2 {
            return metadata;
        }
        match side {
            2 | 3 => 4,
            4 | 5 => 3,
            _ => 2,
        }
    }
}

/// `BlockOldLeaf` / `BlockNewLeaf`.
#[derive(Debug)]
struct Leaves;

impl BlockBehavior for Leaves {
    fn ports(&self, hook: &str) -> bool {
        hook == "breakBlock"
    }
    fn break_block(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, _metadata: u8) {
        flag_leaves(w, x, y, z, 1, false);
    }
}

/// `BlockStairs`: upside-down from the click, facing from the placer, and
/// the other hooks delegated to the model block, which (for every vanilla
/// stairs) keeps `Block`'s defaults.
#[derive(Debug)]
struct Stairs {
    /// The model block implements none of the delegated hooks.
    model_plain: bool,
}

/// Hooks `BlockStairs` forwards to its model block.
const STAIRS_DELEGATED: &[&str] = &[
    "onBlockAdded",
    "breakBlock",
    "canPlaceBlockAt",
    "onBlockActivated",
    "onBlockDestroyedByPlayer",
    "onBlockClicked",
    "onEntityWalking",
    "updateTick",
    "tickRate",
    "getExplosionResistance",
];

impl BlockBehavior for Stairs {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "onBlockPlaced"
                | "onBlockPlacedBy"
                | "addCollisionBoxesToList"
                | "setBlockBoundsBasedOnState"
                | "collisionRayTrace"
        ) || (self.model_plain && STAIRS_DELEGATED.contains(&hook))
    }
    fn on_block_placed(&self, side: i32, hit: (f32, f32, f32), metadata: i32) -> i32 {
        if side != 0 && (side == 1 || f64::from(hit.1) <= 0.5) {
            metadata
        } else {
            metadata | 4
        }
    }
    fn on_block_placed_by(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, placer: Placer) {
        let facing = mc_core::math::floor_double(f64::from(placer.yaw * 4.0 / 360.0) + 0.5) & 3;
        let top = i32::from(w.metadata(x, y, z)) & 4;
        let meta = match facing {
            0 => 2,
            1 => 1,
            2 => 3,
            _ => 0,
        };
        w.set_metadata_with_notify(x, y, z, meta | top, 2);
    }
}

/// `BlockStoneSlab` / `BlockWoodSlab`: a single slab goes to the top half
/// when clicked from below or on the upper half of a side.
#[derive(Debug)]
struct Slab {
    full: bool,
}

impl BlockBehavior for Slab {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "onBlockPlaced" | "addCollisionBoxesToList" | "setBlockBoundsBasedOnState"
        )
    }
    fn on_block_placed(&self, side: i32, hit: (f32, f32, f32), metadata: i32) -> i32 {
        if self.full || (side != 0 && (side == 1 || f64::from(hit.1) <= 0.5)) {
            metadata
        } else {
            metadata | 8
        }
    }
}

/// `BlockPumpkin` (pumpkin and jack-o'-lantern).
#[derive(Debug)]
struct Pumpkin;

impl BlockBehavior for Pumpkin {
    fn ports(&self, hook: &str) -> bool {
        matches!(hook, "onBlockAdded" | "canPlaceBlockAt" | "onBlockPlacedBy")
    }
    fn can_place_block_at(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        default_can_place(w, x, y, z) && has_solid_top_surface(w, x, y - 1, z)
    }
    fn on_block_placed_by(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, placer: Placer) {
        let facing = mc_core::math::floor_double(f64::from(placer.yaw * 4.0 / 360.0) + 2.5) & 3;
        w.set_metadata_with_notify(x, y, z, facing, 2);
    }
    /// A snow or iron golem would form: golems are not ported.
    fn refuse_add(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        let id = |name: &str| w.blocks().id_from_name(name);
        let is = |bx, by, bz, name: &str| Some(w.block(bx, by, bz)) == id(name);
        if is(x, y - 1, z, "snow") && is(x, y - 2, z, "snow") {
            return Some("snow golem");
        }
        if is(x, y - 1, z, "iron_block") && is(x, y - 2, z, "iron_block") {
            let arms_x = is(x - 1, y - 1, z, "iron_block") && is(x + 1, y - 1, z, "iron_block");
            let arms_z = is(x, y - 1, z - 1, "iron_block") && is(x, y - 1, z + 1, "iron_block");
            if arms_x || arms_z {
                return Some("iron golem");
            }
        }
        None
    }
}

/// `BlockFence`: right-clicking ties leashed mobs, and there are no mobs
/// yet (`ItemLead.func_150909_a` finds none and returns `false`).
#[derive(Debug)]
struct Fence;

impl BlockBehavior for Fence {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "onBlockActivated" | "addCollisionBoxesToList" | "setBlockBoundsBasedOnState"
        )
    }
}

/// `BlockPane` / `BlockStainedGlassPane`: connections only change the
/// collision boxes.
#[derive(Debug)]
struct Pane;

impl BlockBehavior for Pane {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "addCollisionBoxesToList" | "setBlockBoundsBasedOnState"
        )
    }
}

/// The vanilla behaviour of the block `id` of Java class `class`.
pub(crate) fn vanilla_behavior(
    id: u16,
    class: &str,
    blocks: &BlockRegistry,
) -> Option<Arc<dyn BlockBehavior>> {
    Some(match class {
        "BlockOldLog" | "BlockNewLog" => Arc::new(Log),
        "BlockHay" => Arc::new(Pillar),
        "BlockQuartz" => Arc::new(Quartz),
        "BlockOldLeaf" | "BlockNewLeaf" => Arc::new(Leaves),
        "BlockStairs" => {
            let model = STAIR_MODELS.iter().find(|(s, _)| *s == id)?.1;
            let model_plain = blocks.def(model).is_some_and(|d| {
                !d.info.has_tile_entity && !STAIRS_DELEGATED.iter().any(|h| d.info.overrides(h))
            });
            Arc::new(Stairs { model_plain })
        }
        "BlockStoneSlab" | "BlockWoodSlab" => Arc::new(Slab {
            full: SLABS.iter().find(|(s, _)| *s == id)?.1,
        }),
        "BlockPumpkin" => Arc::new(Pumpkin),
        "BlockFence" => Arc::new(Fence),
        "BlockPane" | "BlockStainedGlassPane" => Arc::new(Pane),
        "BlockDynamicLiquid" | "BlockStaticLiquid" => {
            Arc::new(super::liquid::Liquid::new(id, class, blocks)?)
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement_metadata() {
        assert_eq!(pillar_metadata(1, 2), 2);
        assert_eq!(pillar_metadata(3, 1), 9);
        assert_eq!(pillar_metadata(4, 3), 7);
        let stairs = Stairs { model_plain: true };
        assert_eq!(stairs.on_block_placed(1, (0.5, 0.9, 0.5), 0), 0);
        assert_eq!(stairs.on_block_placed(0, (0.5, 0.1, 0.5), 0), 4);
        assert_eq!(stairs.on_block_placed(2, (0.5, 0.6, 0.0), 0), 4);
        assert_eq!(
            Slab { full: true }.on_block_placed(0, (0.5, 0.0, 0.5), 3),
            3
        );
        assert_eq!(
            Slab { full: false }.on_block_placed(0, (0.5, 0.0, 0.5), 3),
            11
        );
        assert_eq!(Quartz.on_block_placed(5, (1.0, 0.5, 0.5), 2), 3);
    }
}
