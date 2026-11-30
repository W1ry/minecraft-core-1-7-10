//! Block edits: `World.setBlock` / `Chunk.setBlockIDWithMetadata`, and the
//! `ItemBlock.onItemUse` placement rules.
//!
//! Block behaviours (`dyn BlockBehavior`) are not ported yet. An edit is
//! only made when no Java callback it would trigger has a non-default
//! implementation: the placed block's placement hooks, the replaced or
//! removed block's destruction hooks, and the neighbours'
//! `onNeighborBlockChange`. Otherwise the caller gets an [`Unsupported`] and
//! must leave the world unchanged (re-sending the block to the client), so
//! the world never reaches a state vanilla could not produce.
//!
//! The edits live on [`Lighting`] because every change re-lights the block.

use mc_core::math::AxisAlignedBB;

use crate::block::BlockRegistry;
use crate::block::lookup::RegistryLookup;
use crate::item::{ItemStack, VanillaItem};
use crate::light::{ChunkMap, LightType, Lighting};

/// Hooks `ItemBlock.onItemUse` runs on the block it places.
const PLACE_HOOKS: &[&str] = &[
    "getCollisionBoundingBoxFromPool",
    "setBlockBoundsBasedOnState",
    "canReplace",
    "canPlaceBlockOnSide",
    "canPlaceBlockAt",
    "onBlockPlaced",
    "onBlockPlacedBy",
    "onPostBlockPlaced",
];

/// Hooks `Chunk.setBlockIDWithMetadata` runs on the new block.
const ADD_HOOKS: &[&str] = &["onBlockAdded", "createNewTileEntity"];

/// Hooks `Chunk.setBlockIDWithMetadata` runs on the block it replaces.
const REPLACE_HOOKS: &[&str] = &["onBlockPreDestroy", "breakBlock", "createNewTileEntity"];

/// Hooks `ItemInWorldManager.removeBlock` runs on a harvested block.
const HARVEST_HOOKS: &[&str] = &["onBlockHarvested", "onBlockDestroyedByPlayer"];

/// `Facing` order used by `notifyBlocksOfNeighborChange`: -x, +x, -y, +y, -z, +z.
const NEIGHBOURS: [(i32, i32, i32); 6] = [
    (-1, 0, 0),
    (1, 0, 0),
    (0, -1, 0),
    (0, 1, 0),
    (0, 0, -1),
    (0, 0, 1),
];

/// An edit that would run block behaviour that is not ported yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unsupported {
    /// The block whose behaviour is missing (0 when a chunk is missing).
    pub block: u16,
    /// What is missing: a Java hook name, or why else the edit was refused.
    pub what: &'static str,
}

fn missing_hook(blocks: &BlockRegistry, id: u16, hooks: &[&'static str]) -> Option<Unsupported> {
    let def = blocks.def(id)?;
    if def.info.has_tile_entity {
        return Some(Unsupported {
            block: id,
            what: "tile entity",
        });
    }
    hooks
        .iter()
        .find(|h| def.info.overrides(h))
        .map(|&what| Unsupported { block: id, what })
}

/// What `ItemBlock.getMetadata(damage)` returns for the item classes whose
/// `onItemUse` is `ItemBlock`'s own; `None` for other item classes.
#[must_use]
pub fn item_block_metadata(item: &VanillaItem, damage: i32) -> Option<i32> {
    item.block?;
    match item.class {
        "ItemBlock" => Some(0),
        "ItemCloth" | "ItemMultiTexture" | "ItemColored" => Some(damage),
        "ItemLeaves" => Some(damage | 4),
        _ => None,
    }
}

/// A block placed by [`Lighting::use_item_block`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placed {
    /// Position.
    pub pos: (i32, i32, i32),
    /// Block id.
    pub block: u16,
}

/// Result of `ItemBlock.onItemUse`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceOutcome {
    /// Vanilla returns `false`: nothing changed.
    Refused,
    /// Vanilla returns `true`; `Some` when `setBlock` changed the world
    /// (the stack lost one item).
    Used(Option<Placed>),
    /// Would need block behaviour that is not ported; nothing changed.
    Unsupported(Unsupported),
}

impl<M: ChunkMap + ?Sized> Lighting<'_, M> {
    /// `getBlockMetadata(x, y, z)` (0 outside the world or when not loaded).
    #[must_use]
    pub fn block_metadata(&self, x: i32, y: i32, z: i32) -> u8 {
        if !(0..256).contains(&y)
            || !(-30_000_000..30_000_000).contains(&x)
            || !(-30_000_000..30_000_000).contains(&z)
        {
            return 0;
        }
        self.chunks
            .chunk(x >> 4, z >> 4)
            .map_or(0, |c| c.metadata((x & 15) as usize, y, (z & 15) as usize))
    }

    /// The registered block at a position (unregistered ids read as air).
    fn block_at(&self, x: i32, y: i32, z: i32) -> u16 {
        let id = self.block_id(x, y, z);
        if self.blocks.def_exact(id).is_some() {
            id
        } else {
            0
        }
    }

    /// Whether `notifyBlocksOfNeighborChange(x, y, z)` would run behaviour
    /// that is not ported (or look into a chunk that is not loaded).
    fn check_neighbours(&self, x: i32, y: i32, z: i32) -> Result<(), Unsupported> {
        for (dx, dy, dz) in NEIGHBOURS {
            let (nx, ny, nz) = (x.wrapping_add(dx), y.wrapping_add(dy), z.wrapping_add(dz));
            if (0..256).contains(&ny) && self.chunks.chunk(nx >> 4, nz >> 4).is_none() {
                return Err(Unsupported {
                    block: 0,
                    what: "neighbour chunk not loaded",
                });
            }
            let id = self.block_at(nx, ny, nz);
            if let Some(def) = self.blocks.def(id)
                && def.info.overrides("onNeighborBlockChange")
            {
                return Err(Unsupported {
                    block: id,
                    what: "onNeighborBlockChange",
                });
            }
        }
        Ok(())
    }

    /// Whether `setBlock(x, y, z, block, _, 3)` can run without ported
    /// behaviour: the new block's `onBlockAdded` / tile entity, the old block's
    /// destruction hooks and the neighbours' updates.
    pub fn check_set_block(&self, x: i32, y: i32, z: i32, block: u16) -> Result<(), Unsupported> {
        if self.chunks.chunk(x >> 4, z >> 4).is_none() {
            return Err(Unsupported {
                block: 0,
                what: "chunk not loaded",
            });
        }
        if let Some(u) = missing_hook(self.blocks, block, ADD_HOOKS) {
            return Err(u);
        }
        if self
            .blocks
            .def(block)
            .is_some_and(|d| d.info.has_comparator_output)
        {
            return Err(Unsupported {
                block,
                what: "hasComparatorInputOverride",
            });
        }
        if let Some(u) = missing_hook(self.blocks, self.block_at(x, y, z), REPLACE_HOOKS) {
            return Err(u);
        }
        self.check_neighbours(x, y, z)
    }

    /// Whether a player may remove the block (`removeBlock`: harvest hooks,
    /// then `setBlockToAir`) without ported behaviour.
    pub fn check_harvest(&self, x: i32, y: i32, z: i32) -> Result<(), Unsupported> {
        if let Some(u) = missing_hook(self.blocks, self.block_at(x, y, z), HARVEST_HOOKS) {
            return Err(u);
        }
        self.check_set_block(x, y, z, 0)
    }

    /// `World.setBlock(x, y, z, block, metadata, 3)` minus the behaviour
    /// callbacks (see [`Self::check_set_block`]): the chunk edit, then
    /// `updateAllLightTypes`. Returns whether the block changed; the caller
    /// sends the update to watching players (`markBlockForUpdate`).
    pub fn set_block(&mut self, x: i32, y: i32, z: i32, block: u16, metadata: i32) -> bool {
        if !(-30_000_000..30_000_000).contains(&x)
            || !(-30_000_000..30_000_000).contains(&z)
            || !(0..256).contains(&y)
        {
            return false;
        }
        let (cx, cz) = (x >> 4, z >> 4);
        if self.chunks.chunk(cx, cz).is_none() {
            // Vanilla loads the chunk first; edits only reach loaded chunks.
            return false;
        }
        let changed = self.set_block_in_chunk(
            cx,
            cz,
            (x & 15) as usize,
            y,
            (z & 15) as usize,
            block,
            metadata,
        );
        self.update_all_light_types(x, y, z);
        changed
    }

    /// `Chunk.setBlockIDWithMetadata(x, y, z, block, metadata)`.
    #[allow(clippy::too_many_arguments)]
    fn set_block_in_chunk(
        &mut self,
        cx: i32,
        cz: i32,
        x: usize,
        y: i32,
        z: usize,
        block: u16,
        metadata: i32,
    ) -> bool {
        let (blocks, has_sky) = (self.blocks, self.has_sky);
        let lookup = RegistryLookup(blocks);
        let Some(chunk) = self.chunks.chunk_mut(cx, cz) else {
            return false;
        };
        let index = (z << 4) | x;
        if y >= chunk.precipitation_height[index] - 1 {
            chunk.precipitation_height[index] = -999;
        }
        let height = chunk.height_map[index];
        let resolve = |id: u16| {
            if blocks.def_exact(id).is_some() {
                id
            } else {
                0
            }
        };
        let old = resolve(chunk.block_id(x, y, z));
        let old_meta = i32::from(chunk.metadata(x, y, z));
        if old == resolve(block) && old_meta == metadata {
            return false;
        }
        let si = (y >> 4) as usize;
        let mut above_height = false;
        if chunk.sections[si].is_none() {
            if blocks.fast(block).is_air {
                return false;
            }
            chunk.sections[si] = Some(Box::new(mc_core::chunk::ChunkSection::new(
                (y >> 4) << 4,
                has_sky,
            )));
            above_height = y >= height;
        }
        let Some(section) = chunk.sections[si].as_deref_mut() else {
            return false;
        };
        let ly = (y & 15) as usize;
        section.set_block_id(x, ly, z, block, &lookup);
        // (old block's onBlockPreDestroy / breakBlock: none, see check_set_block)
        section.set_metadata(x, ly, z, (metadata & 15) as u8);
        if above_height {
            chunk.generate_skylight_map(blocks, has_sky);
        } else {
            let new_opacity = i32::from(blocks.fast(block).light_opacity);
            let old_opacity = i32::from(blocks.fast(old).light_opacity);
            let relight = if new_opacity > 0 {
                (y >= height).then_some(y + 1)
            } else {
                (y == height - 1).then_some(y)
            };
            if let Some(ry) = relight {
                self.relight_block(cx, cz, x, ry, z);
            }
            let Some(chunk) = self.chunks.chunk_mut(cx, cz) else {
                return false;
            };
            if new_opacity != old_opacity
                && (new_opacity < old_opacity
                    || chunk.saved_light(LightType::Sky, has_sky, x, y, z) > 0
                    || chunk.saved_light(LightType::Block, has_sky, x, y, z) > 0)
            {
                chunk.propagate_skylight_occlusion(x, z);
            }
        }
        // (tile entities and the new block's onBlockAdded: none)
        if let Some(chunk) = self.chunks.chunk_mut(cx, cz) {
            chunk.touch();
        }
        true
    }

    /// `World.canPlaceEntityOnSide(block, x, y, z, false, side, placer, _)`:
    /// the block's collision box must be free of `entities` (every entity
    /// that prevents spawning, except the placer), and the block there must
    /// be replaceable (the default `canReplace` chain).
    #[must_use]
    pub fn can_place_on_side(
        &self,
        block: u16,
        x: i32,
        y: i32,
        z: i32,
        entities: &[AxisAlignedBB],
    ) -> bool {
        let old = self.block_at(x, y, z);
        if let Some(def) = self.blocks.def(block) {
            let [x0, y0, z0, x1, y1, z1] = def.info.bounds;
            let (fx, fy, fz) = (f64::from(x), f64::from(y), f64::from(z));
            let bb = AxisAlignedBB::new(fx + x0, fy + y0, fz + z0, fx + x1, fy + y1, fz + z1);
            if entities.iter().any(|e| e.intersects_with(&bb)) {
                return false;
            }
        }
        let old_material = self.blocks.def(old).map(|d| d.material.name);
        if old_material == Some("circuits") && self.blocks.name_of(block) == Some("minecraft:anvil")
        {
            return true;
        }
        self.blocks.fast(old).is_replaceable
    }

    /// `ItemBlock.onItemUse` for an item whose placement needs no ported
    /// behaviour (see [`item_block_metadata`]). `side` is the clicked face;
    /// `entities` are the bounding boxes of the other players.
    #[allow(clippy::too_many_arguments)]
    pub fn use_item_block(
        &mut self,
        item: &VanillaItem,
        stack: &mut ItemStack,
        x: i32,
        y: i32,
        z: i32,
        side: i32,
        entities: &[AxisAlignedBB],
    ) -> PlaceOutcome {
        let (Some(block), Some(metadata)) = (item.block, item_block_metadata(item, stack.damage()))
        else {
            return PlaceOutcome::Unsupported(Unsupported {
                block: item.block.unwrap_or(0),
                what: "onItemUse",
            });
        };
        let named = |name: &str| self.blocks.id_from_name(name);
        let clicked = self.block_at(x, y, z);
        let (mut x, mut y, mut z) = (x, y, z);
        if Some(clicked) == named("snow_layer") && self.block_metadata(x, y, z) & 7 < 1 {
            // Replaces the thin snow layer itself (vanilla also sets side = 1).
        } else if Some(clicked) != named("vine")
            && Some(clicked) != named("tallgrass")
            && Some(clicked) != named("deadbush")
        {
            match side {
                0 => y = y.wrapping_sub(1),
                1 => y = y.wrapping_add(1),
                2 => z = z.wrapping_sub(1),
                3 => z = z.wrapping_add(1),
                4 => x = x.wrapping_sub(1),
                5 => x = x.wrapping_add(1),
                _ => {}
            }
        }
        if stack.size == 0 {
            return PlaceOutcome::Refused;
        }
        // canPlayerEdit: true for every vanilla item (canItemEditBlocks).
        if y == 255 && self.blocks.fast(block).is_solid {
            return PlaceOutcome::Refused;
        }
        if !self.can_place_on_side(block, x, y, z, entities) {
            return PlaceOutcome::Refused;
        }
        if let Some(u) = missing_hook(self.blocks, block, PLACE_HOOKS) {
            return PlaceOutcome::Unsupported(u);
        }
        if let Err(u) = self.check_set_block(x, y, z, block) {
            return PlaceOutcome::Unsupported(u);
        }
        // onBlockPlaced keeps the item metadata for blocks without the hook.
        if self.set_block(x, y, z, block, metadata) {
            stack.size -= 1;
            PlaceOutcome::Used(Some(Placed {
                pos: (x, y, z),
                block,
            }))
        } else {
            PlaceOutcome::Used(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::ItemRegistry;
    use crate::{Chunk, LightQueue};

    struct Grid(Vec<Chunk>);

    impl ChunkMap for Grid {
        fn chunk(&self, x: i32, z: i32) -> Option<&Chunk> {
            self.0.iter().find(|c| c.x == x && c.z == z)
        }
        fn chunk_mut(&mut self, x: i32, z: i32) -> Option<&mut Chunk> {
            self.0.iter_mut().find(|c| c.x == x && c.z == z)
        }
    }

    fn flat(blocks: &BlockRegistry) -> Grid {
        let lookup = RegistryLookup(blocks);
        let mut chunks = Vec::new();
        for cx in -2..=2 {
            for cz in -2..=2 {
                let mut c = Chunk::new(cx, cz);
                for x in 0..16 {
                    for z in 0..16 {
                        c.set_block_raw(&lookup, true, x, 0, z, 7, 0);
                        for y in 1..4 {
                            c.set_block_raw(&lookup, true, x, y, z, 3, 0);
                        }
                        c.set_block_raw(&lookup, true, x, 4, z, 2, 0);
                    }
                }
                c.generate_skylight_map(blocks, true);
                chunks.push(c);
            }
        }
        Grid(chunks)
    }

    #[test]
    fn place_and_break_plain_blocks() {
        let blocks = BlockRegistry::vanilla();
        let items = ItemRegistry::vanilla();
        let mut grid = flat(&blocks);
        let mut queue = LightQueue::default();
        let mut world = Lighting::new(&mut grid, &blocks, true, &mut queue);

        // Stone on top of the grass, clicked on the grass' top face.
        let stone = items.get(1).unwrap();
        let mut stack = ItemStack::new(1, 3, 0);
        let out = world.use_item_block(stone, &mut stack, 5, 4, 5, 1, &[]);
        assert_eq!(
            out,
            PlaceOutcome::Used(Some(Placed {
                pos: (5, 5, 5),
                block: 1
            }))
        );
        assert_eq!(stack.size, 2);
        assert_eq!(world.block_id(5, 5, 5), 1);
        assert_eq!(
            world.height_value(5, 5),
            6,
            "relit: the height map moved up"
        );
        assert_eq!(world.saved_light(LightType::Sky, 5, 5, 5), 0);

        // Wool keeps the damage as metadata; leaves add the no-decay bit.
        let mut wool = ItemStack::new(35, 1, 14);
        world.use_item_block(items.get(35).unwrap(), &mut wool, 6, 4, 6, 1, &[]);
        assert_eq!(
            (world.block_id(6, 5, 6), world.block_metadata(6, 5, 6)),
            (35, 14)
        );

        // Another player standing there blocks the placement.
        let other = AxisAlignedBB::new(7.2, 5.0, 7.2, 7.8, 6.8, 7.8);
        let mut s = ItemStack::new(1, 1, 0);
        assert_eq!(
            world.use_item_block(stone, &mut s, 7, 4, 7, 1, &[other]),
            PlaceOutcome::Refused
        );
        // Placing into an occupied, non-replaceable block fails.
        assert_eq!(
            world.use_item_block(stone, &mut s, 5, 3, 5, 1, &[]),
            PlaceOutcome::Refused
        );

        // A torch overrides placement hooks: unsupported, nothing changes.
        let mut torch = ItemStack::new(50, 1, 0);
        assert!(matches!(
            world.use_item_block(items.get(50).unwrap(), &mut torch, 8, 4, 8, 1, &[]),
            PlaceOutcome::Unsupported(_)
        ));
        assert_eq!(world.block_id(8, 5, 8), 0);

        // Breaking the stone restores the column.
        assert!(world.check_harvest(5, 5, 5).is_ok());
        assert!(world.set_block(5, 5, 5, 0, 0));
        assert_eq!(world.height_value(5, 5), 5);
        assert_eq!(world.saved_light(LightType::Sky, 5, 5, 5), 15);
        assert!(!world.set_block(5, 5, 5, 0, 0), "already air");
        assert!(!world.set_block(5, 256, 5, 1, 0));
    }

    #[test]
    fn neighbour_behaviour_blocks_edits() {
        let blocks = BlockRegistry::vanilla();
        let mut grid = flat(&blocks);
        let lookup = RegistryLookup(&blocks);
        // Sand (falls when a neighbour changes) next to the target.
        grid.chunk_mut(0, 0)
            .unwrap()
            .set_block_raw(&lookup, true, 3, 5, 3, 12, 0);
        let mut queue = LightQueue::default();
        let world = Lighting::new(&mut grid, &blocks, true, &mut queue);
        assert_eq!(
            world.check_set_block(4, 5, 3, 1),
            Err(Unsupported {
                block: 12,
                what: "onNeighborBlockChange"
            })
        );
        assert!(world.check_set_block(10, 5, 10, 1).is_ok());
        assert!(
            world.check_set_block(100, 5, 10, 1).is_err(),
            "chunk not loaded"
        );
        // Bedrock itself is plain to harvest in creative.
        assert!(world.check_harvest(10, 0, 10).is_ok());
    }
}
