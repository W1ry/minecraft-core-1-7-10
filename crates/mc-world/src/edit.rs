//! Block edits: `World.setBlock` / `Chunk.setBlockIDWithMetadata`,
//! `setBlockMetadataWithNotify`, and placing blocks from items
//! (`ItemBlock.onItemUse`, `ItemSlab.onItemUse`).
//!
//! Block callbacks run through the block's [`BlockBehavior`]. An edit that
//! would call a Java hook the block's class overrides but its behaviour does
//! not port — on the placed block, the replaced or removed block, or a
//! neighbour's `onNeighborBlockChange` — is refused with [`Unsupported`]
//! before anything changes, and the caller re-sends the block to the client.
//! The world therefore never reaches a state vanilla could not produce.
//!
//! The edits live on [`Lighting`] because every change re-lights the block.
//! Positions that must be re-sent to watching players (`markBlockForUpdate`)
//! are collected in [`Lighting::marks`].

use std::sync::Arc;

use mc_core::math::AxisAlignedBB;

use crate::block::BlockRegistry;
use crate::block::behavior::{BlockBehavior, BlockWorld, Placer, default_can_place};
use crate::block::lookup::RegistryLookup;
use crate::item::vanilla::ITEM_SLABS;
use crate::item::{ItemStack, VanillaItem};
use crate::light::{ChunkMap, LightType, Lighting};
use crate::tick::{TickEntry, tick_class};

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

/// Hooks `Block.dropBlockAsItem` runs.
const DROP_HOOKS: &[&str] = &[
    "dropBlockAsItemWithChance",
    "quantityDroppedWithBonus",
    "quantityDropped",
    "getItemDropped",
    "damageDropped",
];

/// What [`Lighting::harvest_by_player`] did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerHarvest {
    /// `removeBlock` changed the world.
    pub removed: bool,
    /// `addExhaustion` from `harvestBlock`.
    pub exhaustion: f32,
    /// The held tool broke: the pitch of its `random.break` sound.
    pub broke: Option<f32>,
}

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

/// A `scheduleBlockUpdate` call recorded by an edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scheduled {
    /// Position.
    pub pos: (i32, i32, i32),
    /// Block to tick.
    pub block: u16,
    /// Delay in ticks.
    pub delay: i32,
    /// `priority`.
    pub priority: i32,
    /// Only the id an `isBlockTickScheduledThisTick` probe takes.
    pub probe: bool,
}

/// A `playSoundEffect` call recorded by an edit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldSound {
    /// Sound name.
    pub name: &'static str,
    /// Position.
    pub pos: (f64, f64, f64),
    /// Volume.
    pub volume: f32,
    /// Pitch.
    pub pitch: f32,
}

/// An experience orb a block dropped (`Block.dropXpOnBlockBreak`).
#[derive(Debug, Clone, PartialEq)]
pub struct XpDrop {
    /// Where the orb spawns.
    pub pos: (f64, f64, f64),
    /// `xpValue`.
    pub value: i32,
}

/// An item stack a block dropped at a position (`Block.dropBlockAsItem`):
/// vanilla spawns an `EntityItem` there with a 10-tick pickup delay.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockDrop {
    /// Where the item entity spawns.
    pub pos: (f64, f64, f64),
    /// Explicit motion (`None`: `EntityItem`'s default random motion).
    pub motion: Option<(f64, f64, f64)>,
    /// `delayBeforeCanPickup`.
    pub pickup_delay: i32,
    /// The stack.
    pub stack: crate::item::ItemStack,
}

/// A `playAuxSFXAtEntity(player, id, x, y, z, data)` call: `S28` to the
/// players within 64 blocks, except the acting player when `by_player`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuxEffect {
    /// Played on behalf of the acting player (who is not sent it).
    pub by_player: bool,
    /// Effect id.
    pub effect_id: i32,
    /// Position.
    pub pos: (i32, i32, i32),
    /// Effect data.
    pub data: i32,
}

/// A falling block to spawn: `new EntityFallingBlock(world, x, y, z,
/// block, metadata)` and `spawnEntityInWorld`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FallingSpawn {
    /// Position (the block's centre).
    pub pos: (f64, f64, f64),
    /// Block id.
    pub block: u16,
    /// Metadata.
    pub metadata: i32,
}

/// What running a scheduled update did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TickRun {
    /// The chunk is not loaded: vanilla re-schedules it, which fails.
    ChunkMissing,
    /// A different block (or air) is there now.
    Skipped,
    /// `updateTick` ran.
    Ran,
    /// `updateTick` or a reaction around the block needs behaviour that is
    /// not ported; nothing changed.
    Deferred(Unsupported),
}

/// Hooks of the blocks around a ticking or notified block whose reactions
/// may reach them.
const AREA_HOOKS: &[&str] = &[
    "onNeighborBlockChange",
    "breakBlock",
    "onBlockPreDestroy",
    "onBlockAdded",
];

/// The first of `hooks` the block's class overrides and its behaviour does
/// not port (tile entities are not ported at all).
fn missing_hook(blocks: &BlockRegistry, id: u16, hooks: &[&'static str]) -> Option<Unsupported> {
    let def = blocks.def(id)?;
    // Tile entities are refused unless the behaviour models them.
    if def.info.has_tile_entity
        && !blocks
            .behavior(id)
            .is_some_and(|b| b.ports("createNewTileEntity"))
    {
        return Some(Unsupported {
            block: id,
            what: "tile entity",
        });
    }
    let behavior = blocks.behavior(id);
    hooks
        .iter()
        .find(|h| def.info.overrides(h) && !behavior.is_some_and(|b| b.ports(h)))
        .map(|&what| Unsupported { block: id, what })
}

/// What `getMetadata(damage)` returns for the item classes whose placement
/// is `ItemBlock.onItemUse` (`ItemSlab` included: it falls back to it);
/// `None` for other item classes.
#[must_use]
pub fn item_block_metadata(item: &VanillaItem, damage: i32) -> Option<i32> {
    item.block?;
    match item.class {
        "ItemBlock" => Some(0),
        "ItemCloth" | "ItemMultiTexture" | "ItemDoublePlant" | "ItemColored" | "ItemSlab" => {
            Some(damage)
        }
        "ItemLeaves" => Some(damage | 4),
        // ItemPiston.getMetadata: 7 (no facing yet; onBlockPlacedBy sets it).
        "ItemPiston" => Some(7),
        _ => None,
    }
}

/// `ItemSeeds` / `ItemSeedFood`: (item, crop block, soil block).
const SEED_ITEMS: &[(&str, &str, &str)] = &[
    ("minecraft:wheat_seeds", "wheat", "farmland"),
    ("minecraft:melon_seeds", "melon_stem", "farmland"),
    ("minecraft:pumpkin_seeds", "pumpkin_stem", "farmland"),
    ("minecraft:nether_wart", "nether_wart", "soul_sand"),
    ("minecraft:carrot", "carrots", "farmland"),
    ("minecraft:potato", "potatoes", "farmland"),
];

/// `ItemReed`: (item, the block it places).
const REED_ITEMS: &[(&str, &str)] = &[
    ("minecraft:reeds", "reeds"),
    ("minecraft:cake", "cake"),
    ("minecraft:repeater", "unpowered_repeater"),
    ("minecraft:comparator", "unpowered_comparator"),
    ("minecraft:string", "tripwire"),
    ("minecraft:cauldron", "cauldron"),
    ("minecraft:brewing_stand", "brewing_stand"),
    ("minecraft:flower_pot", "flower_pot"),
];

/// Whether [`Lighting::use_item`] knows how `item` places blocks.
#[must_use]
pub fn places_blocks(item: &VanillaItem) -> bool {
    item_block_metadata(item, 0).is_some()
        || matches!(
            item.class,
            "ItemDoor"
                | "ItemBed"
                | "ItemHoe"
                | "ItemSeeds"
                | "ItemSeedFood"
                | "ItemReed"
                | "ItemFlintAndSteel"
                | "ItemFireball"
                | "ItemRedstone"
                | "ItemSign"
                | "ItemRecord"
        )
}

/// A block placed by an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placed {
    /// Position.
    pub pos: (i32, i32, i32),
    /// Block id (its place sound plays).
    pub block: u16,
}

/// Result of `Item.onItemUse` for a block-placing item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceOutcome {
    /// Vanilla returns `false`: nothing changed.
    Refused,
    /// Vanilla returns `true`; `Some` when a block was placed (the stack
    /// lost one item).
    Used(Option<Placed>),
    /// Would need block behaviour that is not ported; nothing changed.
    Unsupported(Unsupported),
}

/// The player using an item: rotation, and its box for the checks that do
/// not exclude it (`checkNoEntityCollision(box)` in `ItemSlab`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct User {
    /// Rotation, for `onBlockPlacedBy`.
    pub placer: Placer,
    /// Bounding box.
    pub bounding_box: AxisAlignedBB,
}

fn offset(x: i32, y: i32, z: i32, side: i32) -> (i32, i32, i32) {
    match side {
        0 => (x, y.wrapping_sub(1), z),
        1 => (x, y.wrapping_add(1), z),
        2 => (x, y, z.wrapping_sub(1)),
        3 => (x, y, z.wrapping_add(1)),
        4 => (x.wrapping_sub(1), y, z),
        5 => (x.wrapping_add(1), y, z),
        _ => (x, y, z),
    }
}

fn in_world(x: i32, z: i32) -> bool {
    (-30_000_000..30_000_000).contains(&x) && (-30_000_000..30_000_000).contains(&z)
}

impl<M: ChunkMap + ?Sized> BlockWorld for Lighting<'_, M> {
    fn blocks(&self) -> &BlockRegistry {
        self.blocks
    }
    fn items(&self) -> Option<&crate::item::ItemRegistry> {
        self.items
    }
    fn block(&self, x: i32, y: i32, z: i32) -> u16 {
        self.block_at(x, y, z)
    }
    fn metadata(&self, x: i32, y: i32, z: i32) -> u8 {
        self.block_metadata(x, y, z)
    }
    fn set_metadata_with_notify(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        metadata: i32,
        flags: i32,
    ) -> bool {
        Lighting::set_metadata_with_notify(self, x, y, z, metadata, flags)
    }
    fn chunks_exist(&self, x1: i32, y1: i32, z1: i32, x2: i32, y2: i32, z2: i32) -> bool {
        self.check_chunks_exist(x1, y1, z1, x2, y2, z2)
    }
    fn set_block_with_flags(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        block: u16,
        metadata: i32,
        flags: i32,
    ) -> bool {
        Lighting::set_block_with_flags(self, x, y, z, block, metadata, flags)
    }
    fn schedule_update_with_priority(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        block: u16,
        delay: i32,
        priority: i32,
    ) {
        self.schedules.push(Scheduled {
            pos: (x, y, z),
            block,
            delay,
            priority,
            probe: false,
        });
    }
    fn tick_scheduled_this_tick(&mut self, x: i32, y: i32, z: i32, block: u16) -> bool {
        self.schedules.push(Scheduled {
            pos: (x, y, z),
            block,
            delay: 0,
            priority: 0,
            probe: true,
        });
        let class = tick_class(self.blocks, block);
        self.pending_this_tick.contains(&(x, y, z, class))
    }
    fn notify_block(&mut self, x: i32, y: i32, z: i32, block: u16) {
        let id = self.block_at(x, y, z);
        if let Some(b) = self.behavior(id)
            && b.ports("onNeighborBlockChange")
        {
            b.on_neighbor_block_change(self, x, y, z, block);
        }
    }
    fn notify_neighbours_except(&mut self, x: i32, y: i32, z: i32, block: u16, side: i32) {
        // NEIGHBOURS is -x, +x, -y, +y, -z, +z: sides 4, 5, 0, 1, 2, 3.
        for ((dx, dy, dz), s) in NEIGHBOURS.into_iter().zip([4, 5, 0, 1, 2, 3]) {
            if s != side {
                self.notify_block(x + dx, y + dy, z + dz, block);
            }
        }
    }
    fn check_block_reaction(&self, x: i32, y: i32, z: i32) -> Option<&'static str> {
        self.check_neighbour(x, y, z, None).err().map(|u| u.what)
    }
    fn notify_neighbours(&mut self, x: i32, y: i32, z: i32, block: u16) {
        Lighting::notify_neighbours(self, x, y, z, block);
    }
    fn rand_snapshot(&self) -> mc_core::JavaRandom {
        self.rand
            .as_deref()
            .or(self.own_rand.as_ref())
            .cloned()
            .unwrap_or_else(mc_core::JavaRandom::new_unseeded)
    }
    fn fire_tick(&self) -> bool {
        self.fire_tick
    }
    fn total_time(&self) -> i64 {
        self.total_time
    }
    fn piston_tile(&self, x: i32, y: i32, z: i32) -> Option<crate::tile::PistonTile> {
        self.piston_tile_at(x, y, z)
    }
    fn set_piston_tile(&mut self, x: i32, y: i32, z: i32, tile: crate::tile::PistonTile) {
        if self.chunks.chunk(x >> 4, z >> 4).is_none() || !(0..256).contains(&y) {
            return;
        }
        self.store_piston_tile(x, y, z, tile);
        self.tiles_added.push(((x, y, z), tile.serial));
    }
    fn remove_piston_tile(&mut self, x: i32, y: i32, z: i32) {
        Lighting::remove_piston_tile(self, x, y, z);
    }
    fn chest_tile(&self, x: i32, y: i32, z: i32) -> Option<&crate::tile::ChestTile> {
        self.chest_tile_at(x, y, z)
    }
    fn chest_tile_mut(&mut self, x: i32, y: i32, z: i32) -> Option<&mut crate::tile::ChestTile> {
        Lighting::chest_tile_mut(self, x, y, z)
    }
    fn set_chest_tile(&mut self, x: i32, y: i32, z: i32, tile: crate::tile::ChestTile) {
        if self.chunks.chunk(x >> 4, z >> 4).is_none() || !(0..256).contains(&y) {
            return;
        }
        let serial = tile.serial;
        self.store_chest_tile(x, y, z, tile);
        self.tiles_added.push(((x, y, z), serial));
    }
    fn remove_chest_tile(&mut self, x: i32, y: i32, z: i32) -> Option<crate::tile::ChestTile> {
        Lighting::remove_chest_tile(self, x, y, z)
    }
    fn furnace_tile(&self, x: i32, y: i32, z: i32) -> Option<&crate::tile::FurnaceTile> {
        self.furnace_tile_at(x, y, z)
    }
    fn furnace_tile_mut(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<&mut crate::tile::FurnaceTile> {
        Lighting::furnace_tile_mut(self, x, y, z)
    }
    fn set_furnace_tile(&mut self, x: i32, y: i32, z: i32, tile: crate::tile::FurnaceTile) {
        if self.chunks.chunk(x >> 4, z >> 4).is_none() || !(0..256).contains(&y) {
            return;
        }
        let serial = tile.serial;
        self.store_furnace_tile(x, y, z, tile);
        self.tiles_added.push(((x, y, z), serial));
    }
    fn remove_furnace_tile(&mut self, x: i32, y: i32, z: i32) -> Option<crate::tile::FurnaceTile> {
        Lighting::remove_furnace_tile(self, x, y, z)
    }
    fn brewing_stand_tile(
        &self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<&crate::tile::BrewingStandTile> {
        self.brewing_stand_tile_at(x, y, z)
    }
    fn brewing_stand_tile_mut(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<&mut crate::tile::BrewingStandTile> {
        Lighting::brewing_stand_tile_at_mut(self, x, y, z)
    }
    fn set_brewing_stand_tile(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        tile: crate::tile::BrewingStandTile,
    ) {
        if self.chunks.chunk(x >> 4, z >> 4).is_none() || !(0..256).contains(&y) {
            return;
        }
        let serial = tile.serial;
        self.store_brewing_stand_tile(x, y, z, tile);
        self.tiles_added.push(((x, y, z), serial));
    }
    fn remove_brewing_stand_tile(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<crate::tile::BrewingStandTile> {
        Lighting::remove_brewing_stand_tile(self, x, y, z)
    }
    fn keep_furnace_inventory(&self) -> bool {
        self.keep_furnace_inventory
    }
    fn ender_chest_tile(&self, x: i32, y: i32, z: i32) -> Option<crate::tile::EnderChestTile> {
        self.ender_chest_tile_at(x, y, z).copied()
    }
    fn ender_chest_tile_mut(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<&mut crate::tile::EnderChestTile> {
        Lighting::ender_chest_tile_mut(self, x, y, z)
    }
    fn set_ender_chest_tile(&mut self, x: i32, y: i32, z: i32, tile: crate::tile::EnderChestTile) {
        if self.chunks.chunk(x >> 4, z >> 4).is_none() || !(0..256).contains(&y) {
            return;
        }
        let serial = tile.serial;
        self.store_ender_chest_tile(x, y, z, tile);
        self.tiles_added.push(((x, y, z), serial));
    }
    fn remove_ender_chest_tile(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<crate::tile::EnderChestTile> {
        Lighting::remove_ender_chest_tile(self, x, y, z)
    }
    fn comparator_tile(&self, x: i32, y: i32, z: i32) -> Option<&crate::tile::ComparatorTile> {
        self.comparator_tile_at(x, y, z)
    }
    fn comparator_tile_mut(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<&mut crate::tile::ComparatorTile> {
        Lighting::comparator_tile_mut(self, x, y, z)
    }
    fn set_comparator_tile(&mut self, x: i32, y: i32, z: i32, tile: crate::tile::ComparatorTile) {
        if self.chunks.chunk(x >> 4, z >> 4).is_none() || !(0..256).contains(&y) {
            return;
        }
        self.store_comparator_tile(x, y, z, tile);
    }
    fn remove_comparator_tile(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<crate::tile::ComparatorTile> {
        Lighting::remove_comparator_tile(self, x, y, z)
    }
    fn set_daylight_detector_tile(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        tile: crate::tile::DaylightDetectorTile,
    ) {
        if self.chunks.chunk(x >> 4, z >> 4).is_none() || !(0..256).contains(&y) {
            return;
        }
        let serial = tile.serial;
        self.store_daylight_detector_tile(x, y, z, tile);
        self.tiles_added.push(((x, y, z), serial));
    }
    fn remove_daylight_detector_tile(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<crate::tile::DaylightDetectorTile> {
        Lighting::remove_daylight_detector_tile(self, x, y, z)
    }
    fn note_tile(&self, x: i32, y: i32, z: i32) -> Option<&crate::tile::NoteTile> {
        self.note_tile_at(x, y, z)
    }
    fn note_tile_mut(&mut self, x: i32, y: i32, z: i32) -> Option<&mut crate::tile::NoteTile> {
        Lighting::note_tile_mut(self, x, y, z)
    }
    fn set_note_tile(&mut self, x: i32, y: i32, z: i32, tile: crate::tile::NoteTile) {
        if self.chunks.chunk(x >> 4, z >> 4).is_none() || !(0..256).contains(&y) {
            return;
        }
        self.store_note_tile(x, y, z, tile);
    }
    fn remove_note_tile(&mut self, x: i32, y: i32, z: i32) -> Option<crate::tile::NoteTile> {
        Lighting::remove_note_tile(self, x, y, z)
    }
    fn flower_pot_tile(&self, x: i32, y: i32, z: i32) -> Option<crate::tile::FlowerPotTile> {
        self.flower_pot_tile_at(x, y, z).copied()
    }
    fn set_flower_pot_tile(&mut self, x: i32, y: i32, z: i32, tile: crate::tile::FlowerPotTile) {
        if self.chunks.chunk(x >> 4, z >> 4).is_none() || !(0..256).contains(&y) {
            return;
        }
        self.store_flower_pot_tile(x, y, z, tile);
    }
    fn remove_flower_pot_tile(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<crate::tile::FlowerPotTile> {
        Lighting::remove_flower_pot_tile(self, x, y, z)
    }
    fn set_sign_tile(&mut self, x: i32, y: i32, z: i32, tile: crate::tile::SignTile) {
        self.store_sign_tile(x, y, z, tile);
    }
    fn remove_sign_tile(&mut self, x: i32, y: i32, z: i32) -> Option<crate::tile::SignTile> {
        Lighting::remove_sign_tile(self, x, y, z)
    }
    fn jukebox_tile(&self, x: i32, y: i32, z: i32) -> Option<crate::tile::JukeboxTile> {
        self.jukebox_tile_at(x, y, z).cloned()
    }
    fn set_jukebox_tile(&mut self, x: i32, y: i32, z: i32, tile: crate::tile::JukeboxTile) {
        if self.chunks.chunk(x >> 4, z >> 4).is_none() || !(0..256).contains(&y) {
            return;
        }
        self.store_jukebox_tile(x, y, z, tile);
    }
    fn remove_jukebox_tile(&mut self, x: i32, y: i32, z: i32) -> Option<crate::tile::JukeboxTile> {
        Lighting::remove_jukebox_tile(self, x, y, z)
    }
    fn enchant_table_tile(
        &self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<&crate::tile::EnchantTableTile> {
        self.enchant_table_tile_at(x, y, z)
    }
    fn enchant_table_tile_mut(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<&mut crate::tile::EnchantTableTile> {
        self.enchant_table_tile_at_mut(x, y, z)
    }
    fn set_enchant_table_tile(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        tile: crate::tile::EnchantTableTile,
    ) {
        if self.chunks.chunk(x >> 4, z >> 4).is_none() || !(0..256).contains(&y) {
            return;
        }
        self.store_enchant_table_tile(x, y, z, tile);
    }
    fn remove_enchant_table_tile(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<crate::tile::EnchantTableTile> {
        Lighting::remove_enchant_table_tile(self, x, y, z)
    }
    fn dispenser_tile(&self, x: i32, y: i32, z: i32) -> Option<&crate::tile::DispenserTile> {
        self.dispenser_tile_at(x, y, z)
    }
    fn dispenser_tile_mut(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<&mut crate::tile::DispenserTile> {
        Lighting::dispenser_tile_mut(self, x, y, z)
    }
    fn set_dispenser_tile(&mut self, x: i32, y: i32, z: i32, tile: crate::tile::DispenserTile) {
        self.store_dispenser_tile(x, y, z, tile);
    }
    fn remove_dispenser_tile(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<crate::tile::DispenserTile> {
        Lighting::remove_dispenser_tile(self, x, y, z)
    }
    fn open_dispenser(&mut self, x: i32, y: i32, z: i32) {
        self.open_dispenser = Some((x, y, z));
    }
    fn furnace_recipes(&self) -> Option<&crate::crafting::FurnaceRecipes> {
        self.furnace_recipes
    }
    fn mark_chunk_modified(&mut self, x: i32, y: i32, z: i32) {
        if (0..256).contains(&y)
            && let Some(c) = self.chunks.chunk_mut(x >> 4, z >> 4)
        {
            c.modified = true;
        }
    }
    fn mark_block_for_update(&mut self, x: i32, y: i32, z: i32) {
        self.marks.push((x, y, z));
    }
    fn add_block_event(&mut self, x: i32, y: i32, z: i32, block: u16, id: i32, param: i32) {
        self.block_events.push(crate::tile::BlockEvent {
            pos: (x, y, z),
            block,
            id,
            param,
        });
    }
    fn open_workbench(&mut self, x: i32, y: i32, z: i32) {
        self.open_workbench = Some((x, y, z));
    }
    fn open_chest(&mut self, upper: (i32, i32, i32), lower: Option<(i32, i32, i32)>) {
        self.open_chest = Some((upper, lower));
    }
    fn open_furnace(&mut self, x: i32, y: i32, z: i32) {
        self.open_furnace = Some((x, y, z));
    }
    fn open_brewing_stand(&mut self, x: i32, y: i32, z: i32) {
        self.open_brewing_stand = Some((x, y, z));
    }
    fn open_enchantment_table(&mut self, x: i32, y: i32, z: i32, custom_name: Option<String>) {
        self.open_enchantment_table = Some((x, y, z, custom_name));
    }
    fn open_ender_chest(&mut self, x: i32, y: i32, z: i32, serial: u64) {
        self.open_ender_chest = Some(((x, y, z), serial));
    }
    fn entities_touching(&self, bb: &AxisAlignedBB, living: bool) -> usize {
        self.entity_boxes
            .iter()
            .filter(|e| (!living || e.living) && e.bb.intersects_with(bb))
            .count()
    }
    fn torch_toggles(&mut self) -> &mut Vec<(i32, i32, i32, i64)> {
        match self.torch_toggles {
            Some(ref mut t) => t,
            None => &mut self.own_torch_toggles,
        }
    }
    fn check_notify(&self, x: i32, y: i32, z: i32) -> Option<&'static str> {
        self.check_neighbours(x, y, z).err().map(|u| u.what)
    }
    fn check_area_except(&self, x: i32, y: i32, z: i32, r: i32, skip: u16) -> Option<&'static str> {
        self.check_area_skipping(x, y, z, r, Some(skip))
            .err()
            .map(|u| u.what)
    }
    fn difficulty(&self) -> i32 {
        self.difficulty
    }
    fn high_humidity(&self, x: i32, z: i32) -> Option<bool> {
        let byte = self.chunks.chunk(x >> 4, z >> 4)?.biomes()[((z & 15) << 4 | (x & 15)) as usize];
        if byte == 255 {
            return None;
        }
        // An unregistered id reads as plains.
        let biomes = crate::biome::vanilla::BIOMES;
        let rainfall = biomes
            .iter()
            .find(|b| b.id == byte)
            .or_else(|| biomes.iter().find(|b| b.id == crate::biome::PLAINS))
            .map_or(0.0, |b| b.rainfall);
        Some(rainfall > 0.85)
    }
    fn rand(&mut self) -> &mut mc_core::JavaRandom {
        match self.rand {
            Some(ref mut r) => r,
            None => self
                .own_rand
                .get_or_insert_with(mc_core::JavaRandom::new_unseeded),
        }
    }
    fn play_sound(&mut self, name: &'static str, x: f64, y: f64, z: f64, volume: f32, pitch: f32) {
        self.sounds.push(WorldSound {
            name,
            pos: (x, y, z),
            volume,
            pitch,
        });
    }
    fn has_sky(&self) -> bool {
        self.has_sky
    }
    fn drop_item(&mut self, x: f64, y: f64, z: f64, stack: crate::item::ItemStack) {
        self.drops.push(BlockDrop {
            pos: (x, y, z),
            motion: None,
            pickup_delay: 10,
            stack,
        });
    }
    fn spawn_item(&mut self, x: f64, y: f64, z: f64, stack: crate::item::ItemStack) {
        self.drops.push(BlockDrop {
            pos: (x, y, z),
            motion: None,
            pickup_delay: 0,
            stack,
        });
    }
    fn drop_item_with_motion(
        &mut self,
        x: f64,
        y: f64,
        z: f64,
        motion: (f64, f64, f64),
        stack: crate::item::ItemStack,
    ) {
        self.drops.push(BlockDrop {
            pos: (x, y, z),
            motion: Some(motion),
            pickup_delay: 0,
            stack,
        });
    }
    fn tile_drops(&self) -> bool {
        self.tile_drops
    }
    fn drop_xp(&mut self, x: i32, y: i32, z: i32, amount: i32) {
        // Block.dropXpOnBlockBreak: orbs of getXPSplit sizes.
        let mut amount = amount;
        while amount > 0 {
            let value = crate::entity::xp::xp_split(amount);
            amount -= value;
            self.xp_orbs.push(XpDrop {
                pos: (f64::from(x) + 0.5, f64::from(y) + 0.5, f64::from(z) + 0.5),
                value,
            });
        }
    }
    fn spawn_falling_block(&mut self, x: f64, y: f64, z: f64, block: u16, metadata: i32) {
        self.falling.push(FallingSpawn {
            pos: (x, y, z),
            block,
            metadata,
        });
    }
    fn full_block_light(&self, x: i32, y: i32, z: i32) -> i32 {
        self.full_block_light_value(x, y, z)
    }
    fn block_light(&self, x: i32, y: i32, z: i32) -> i32 {
        self.block_light_value(x, y, z)
    }
    fn saved_block_light(&self, x: i32, y: i32, z: i32) -> i32 {
        self.saved_light(crate::light::LightType::Block, x, y, z)
    }
    fn saved_sky_light(&self, x: i32, y: i32, z: i32) -> i32 {
        self.saved_light(crate::light::LightType::Sky, x, y, z)
    }
    fn skylight_subtracted(&self) -> i32 {
        self.skylight_subtracted
    }
    fn celestial_angle_radians(&self) -> f32 {
        crate::light::celestial_angle_radians(self.world_time)
    }
    fn check_edit(&self, x: i32, y: i32, z: i32, block: u16) -> Option<&'static str> {
        self.check_set_block(x, y, z, block).err().map(|u| u.what)
    }
    fn check_reactions(&self, x: i32, y: i32, z: i32, skip: u16) -> Option<&'static str> {
        self.check_neighbours_except(x, y, z, Some(skip))
            .err()
            .map(|u| u.what)
    }
    fn play_aux_sfx(&mut self, by_player: bool, effect_id: i32, x: i32, y: i32, z: i32, data: i32) {
        self.effects.push(AuxEffect {
            by_player,
            effect_id,
            pos: (x, y, z),
            data,
        });
    }
}

impl<M: ChunkMap + ?Sized> Lighting<'_, M> {
    /// `getBlockMetadata(x, y, z)` (0 outside the world or when not loaded).
    #[must_use]
    pub fn block_metadata(&self, x: i32, y: i32, z: i32) -> u8 {
        if !(0..256).contains(&y) || !in_world(x, z) {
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

    fn behavior(&self, id: u16) -> Option<Arc<dyn BlockBehavior>> {
        self.blocks.behavior(id).cloned()
    }

    /// Whether `notifyBlocksOfNeighborChange(x, y, z)` would run behaviour
    /// that is not ported (or look into a chunk that is not loaded).
    fn check_neighbours(&self, x: i32, y: i32, z: i32) -> Result<(), Unsupported> {
        self.check_neighbours_except(x, y, z, None)
    }

    /// [`Self::check_neighbours`]; with `skip`, it leaves out neighbours of
    /// that block (whose reactions the caller checks itself) and only
    /// checks that the others' reactions are ported, not what those set
    /// off in turn (columns and fires checking each other would loop).
    fn check_neighbours_except(
        &self,
        x: i32,
        y: i32,
        z: i32,
        skip: Option<u16>,
    ) -> Result<(), Unsupported> {
        for (dx, dy, dz) in NEIGHBOURS {
            let (nx, ny, nz) = (x.wrapping_add(dx), y.wrapping_add(dy), z.wrapping_add(dz));
            self.check_neighbour(nx, ny, nz, skip)?;
        }
        Ok(())
    }

    /// One block's part of [`Self::check_neighbours_except`].
    fn check_neighbour(
        &self,
        nx: i32,
        ny: i32,
        nz: i32,
        skip: Option<u16>,
    ) -> Result<(), Unsupported> {
        {
            if (0..256).contains(&ny) && self.chunks.chunk(nx >> 4, nz >> 4).is_none() {
                return Err(Unsupported {
                    block: 0,
                    what: "neighbour chunk not loaded",
                });
            }
            let id = self.block_at(nx, ny, nz);
            if Some(id) == skip {
                return Ok(());
            }
            if let Some(u) = missing_hook(self.blocks, id, &["onNeighborBlockChange"]) {
                return Err(u);
            }
            if skip.is_some() {
                return Ok(());
            }
            if let Some(b) = self.blocks.behavior(id)
                && b.ports("onNeighborBlockChange")
            {
                if let Some(what) = b.refuse_reaction(self, nx, ny, nz) {
                    return Err(Unsupported { block: id, what });
                }
                if b.reach() > 0 {
                    self.check_area(nx, ny, nz, b.reach())?;
                }
            }
        }
        Ok(())
    }

    /// Every block within `reach` (cube) is loaded and has ported reactions
    /// (`AREA_HOOKS`), so a reaction spreading from the centre stays ported.
    fn check_area(&self, x: i32, y: i32, z: i32, reach: i32) -> Result<(), Unsupported> {
        self.check_area_skipping(x, y, z, reach, None)
    }

    /// [`Self::check_area`], leaving out the reactions of block `skip`.
    fn check_area_skipping(
        &self,
        x: i32,
        y: i32,
        z: i32,
        reach: i32,
        skip: Option<u16>,
    ) -> Result<(), Unsupported> {
        if !self.check_chunks_exist(
            x - reach,
            y - reach,
            z - reach,
            x + reach,
            y + reach,
            z + reach,
        ) && (0..256).contains(&y)
        {
            return Err(Unsupported {
                block: 0,
                what: "chunk near a reaction not loaded",
            });
        }
        for dx in -reach..=reach {
            for dy in -reach..=reach {
                for dz in -reach..=reach {
                    let (bx, by, bz) = (x + dx, y + dy, z + dz);
                    if (0..256).contains(&by) && self.chunks.chunk(bx >> 4, bz >> 4).is_none() {
                        return Err(Unsupported {
                            block: 0,
                            what: "chunk near a reaction not loaded",
                        });
                    }
                    let id = self.block_at(bx, by, bz);
                    if let Some(u) = missing_hook(self.blocks, id, AREA_HOOKS) {
                        return Err(u);
                    }
                    if let Some(what) = self
                        .blocks
                        .behavior(id)
                        .filter(|_| Some(id) != skip)
                        .and_then(|b| b.refuse_reaction(self, bx, by, bz))
                    {
                        return Err(Unsupported { block: id, what });
                    }
                    // A block that does not stop movement can be washed
                    // away or knocked off and drop as an item.
                    let fast = self.blocks.fast(id);
                    if !fast.is_air
                        && !fast.blocks_movement
                        && let Some(u) = missing_hook(self.blocks, id, DROP_HOOKS)
                    {
                        return Err(u);
                    }
                }
            }
        }
        Ok(())
    }

    /// `tickUpdates` for one due entry: the block must still be there (or
    /// its other redstone state), then its `updateTick` runs.
    pub fn run_tick(&mut self, entry: &TickEntry) -> TickRun {
        let (x, y, z) = (entry.x, entry.y, entry.z);
        if !self.check_chunks_exist(x, y, z, x, y, z) {
            return TickRun::ChunkMissing;
        }
        let id = self.block_at(x, y, z);
        if self.blocks.fast(id).is_air
            || tick_class(self.blocks, id) != tick_class(self.blocks, entry.block)
        {
            return TickRun::Skipped;
        }
        if let Some(u) = missing_hook(self.blocks, id, &["updateTick"]) {
            return TickRun::Deferred(u);
        }
        let Some(behavior) = self.behavior(id) else {
            // Block's own updateTick does nothing.
            return TickRun::Ran;
        };
        if let Err(u) = self.check_area(x, y, z, behavior.reach()) {
            return TickRun::Deferred(u);
        }
        if let Some(what) = behavior.refuse_tick(self, x, y, z) {
            return TickRun::Deferred(Unsupported { block: id, what });
        }
        behavior.update_tick(self, x, y, z);
        TickRun::Ran
    }

    /// A random tick (`updateTick` from `func_147456_g`) of block `id` at a
    /// position. Blocks whose `updateTick` (or a reaction it can start) is
    /// not ported skip it: vanilla would have run it.
    pub fn random_tick_block(&mut self, x: i32, y: i32, z: i32, id: u16) {
        if missing_hook(self.blocks, id, &["updateTick"]).is_some() {
            return;
        }
        let Some(behavior) = self.behavior(id) else {
            // Block's own updateTick does nothing.
            return;
        };
        if self.check_area(x, y, z, behavior.reach()).is_err()
            || behavior.refuse_tick(self, x, y, z).is_some()
        {
            return;
        }
        behavior.update_tick(self, x, y, z);
    }

    /// Whether `setBlock(x, y, z, block, _, 3)` can run with ported
    /// behaviour only: the new block's `onBlockAdded` / tile entity, the old
    /// block's destruction hooks and the neighbours' updates.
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
        if let Some(what) = self
            .behavior(block)
            .and_then(|b| b.refuse_add(self, x, y, z))
        {
            return Err(Unsupported { block, what });
        }
        if self
            .blocks
            .def(block)
            .is_some_and(|d| d.info.has_comparator_output)
            && !self
                .blocks
                .behavior(block)
                .is_some_and(|b| b.ports("getComparatorInputOverride"))
        {
            return Err(Unsupported {
                block,
                what: "hasComparatorInputOverride",
            });
        }
        let old = self.block_at(x, y, z);
        if let Some(u) = missing_hook(self.blocks, old, REPLACE_HOOKS) {
            return Err(u);
        }
        if let Some(what) = self
            .behavior(old)
            .and_then(|b| b.refuse_break(self, x, y, z))
        {
            return Err(Unsupported { block: old, what });
        }
        self.check_neighbours(x, y, z)
    }

    /// Whether a player may remove the block (`removeBlock`: harvest hooks,
    /// then `setBlockToAir`) with ported behaviour only.
    pub fn check_harvest(&self, x: i32, y: i32, z: i32) -> Result<(), Unsupported> {
        if let Some(u) = missing_hook(self.blocks, self.block_at(x, y, z), HARVEST_HOOKS) {
            return Err(u);
        }
        self.check_set_block(x, y, z, 0)
    }

    /// `Block.dropBlockAsItem(world, x, y, z, metadata, fortune)` of the
    /// block at a position (it stays in place).
    pub fn drop_block_as_item(&mut self, x: i32, y: i32, z: i32, fortune: i32) {
        let id = self.block_at(x, y, z);
        let meta = self.block_metadata(x, y, z);
        crate::block::behavior::drop_block_as_item(self, id, x, y, z, meta, fortune);
    }

    /// `ItemInWorldManager.removeBlock`: `onBlockHarvested`, `setBlockToAir`
    /// and, when that changed the world, `onBlockDestroyedByPlayer` (none of
    /// the ported blocks act in either hook). Returns whether the block was
    /// removed.
    pub fn harvest_block(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        creative: bool,
    ) -> Result<bool, Unsupported> {
        self.harvest_block_with_tool(x, y, z, creative, false)
    }

    /// `ItemInWorldManager.removeBlock` with whether the player is holding
    /// shears (`BlockTripWire.onBlockHarvested`).
    pub fn harvest_block_with_tool(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        creative: bool,
        shears: bool,
    ) -> Result<bool, Unsupported> {
        self.check_harvest(x, y, z)?;
        let id = self.block_at(x, y, z);
        let meta = self.block_metadata(x, y, z);
        let behavior = self.behavior(id);
        if let Some(b) = &behavior {
            b.on_block_harvested_with_shears(self, x, y, z, meta, creative, shears);
        }
        let removed = self.set_block(x, y, z, 0, 0);
        if removed
            && let Some(b) = &behavior
            && b.ports("onBlockDestroyedByPlayer")
        {
            b.on_block_destroyed_by_player(self, x, y, z, meta);
        }
        Ok(removed)
    }

    /// Whether a survival player holding `held` can break the block with
    /// ported behaviour only: `removeBlock`, and when the player may
    /// harvest it, `harvestBlock` with its drops (silk touch included) and
    /// whatever it leaves at the spot.
    pub fn check_player_harvest(
        &self,
        x: i32,
        y: i32,
        z: i32,
        held: Option<&ItemStack>,
        items: &crate::item::ItemRegistry,
    ) -> Result<(), Unsupported> {
        self.check_harvest(x, y, z)?;
        let id = self.block_at(x, y, z);
        if !crate::dig::can_harvest_block(items, self.blocks, held, id) {
            return Ok(());
        }
        let refused = |what| Err(Unsupported { block: id, what });
        let behavior = self.behavior(id);
        let def = self.blocks.def(id);
        if def.is_some_and(|d| d.info.overrides("harvestBlock"))
            && !behavior.as_ref().is_some_and(|b| b.ports("harvestBlock"))
        {
            return refused("harvestBlock");
        }
        let h = crate::dig::Harvest {
            held: held.cloned(),
            items,
            exhaustion: 0.0,
        };
        let silk = h.silk_touch() && crate::dig::can_silk_harvest(self.blocks, id);
        if silk && let Err(what) = crate::dig::create_stacked_block(self.blocks, items, id, 0) {
            return refused(what);
        }
        // The drops: without silk touch, or when the wear may break the
        // tool first.
        let may_break = held.is_some_and(|s| {
            let wear = crate::dig::destroy_wear(items, self.blocks, s, id);
            let max = items.get(i32::from(s.item)).map_or(0, |i| i.max_damage);
            wear > 0 && s.damage() + wear > max
        });
        if (!silk || may_break)
            && let Some(u) = missing_hook(self.blocks, id, DROP_HOOKS)
        {
            return Err(u);
        }
        if let Some(left) = behavior.and_then(|b| b.harvest_leaves(self, x, y, z, &h)) {
            self.check_set_block(x, y, z, left)?;
        }
        Ok(())
    }

    /// `ItemInWorldManager.tryHarvestBlock` for a survival player after the
    /// break effect: `removeBlock`, the held stack's `onBlockDestroyed` wear
    /// (`held` becomes `None` when it breaks), then `harvestBlock` when the
    /// block was removed and the player may harvest it. `rand` is the
    /// player's.
    pub fn harvest_by_player(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        held: &mut Option<ItemStack>,
        items: &crate::item::ItemRegistry,
        rand: &mut mc_core::JavaRandom,
    ) -> Result<PlayerHarvest, Unsupported> {
        self.check_player_harvest(x, y, z, held.as_ref(), items)?;
        let id = self.block_at(x, y, z);
        let meta = self.block_metadata(x, y, z);
        let shears = held.as_ref().is_some_and(|s| {
            items
                .get(i32::from(s.item))
                .is_some_and(|d| d.class == "ItemShears")
        });
        let removed = self.harvest_block_with_tool(x, y, z, false, shears)?;
        let can = crate::dig::can_harvest_block(items, self.blocks, held.as_ref(), id);
        let mut broke = None;
        if let Some(stack) = held.as_mut() {
            let wear = crate::dig::destroy_wear(items, self.blocks, stack, id);
            if wear > 0 {
                broke = crate::dig::damage_item(self.rand(), stack, wear, items, rand);
            }
            if stack.size == 0 {
                *held = None;
            }
        }
        let mut h = crate::dig::Harvest {
            held: held.clone(),
            items,
            exhaustion: 0.0,
        };
        if removed && can {
            match self.behavior(id) {
                Some(b) => b.harvest_block(id, self, x, y, z, meta, &mut h),
                None => crate::dig::default_harvest(self, id, x, y, z, meta, &mut h),
            }
        }
        Ok(PlayerHarvest {
            removed,
            exhaustion: h.exhaustion,
            broke,
        })
    }

    /// `World.setBlock(x, y, z, block, metadata, 3)`: the chunk edit (with
    /// `breakBlock` of the old and `onBlockAdded` of the new block), then
    /// `updateAllLightTypes`; on a change the position is marked for the
    /// clients and the neighbours are notified. Callers check
    /// [`Self::check_set_block`] first.
    pub fn set_block(&mut self, x: i32, y: i32, z: i32, block: u16, metadata: i32) -> bool {
        self.set_block_with_flags(x, y, z, block, metadata, 3)
    }

    /// `World.setBlock(x, y, z, block, metadata, flags)`: flag 2 marks the
    /// change for the clients, flag 1 notifies the neighbours (passing the
    /// block that was there).
    pub fn set_block_with_flags(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        block: u16,
        metadata: i32,
        flags: i32,
    ) -> bool {
        if !in_world(x, z) || !(0..256).contains(&y) {
            return false;
        }
        let (cx, cz) = (x >> 4, z >> 4);
        if self.chunks.chunk(cx, cz).is_none() {
            // Vanilla loads the chunk first; edits only reach loaded chunks.
            return false;
        }
        let old = self.block_at(x, y, z);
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
        if changed {
            if flags & 2 != 0 {
                self.marks.push((x, y, z));
            }
            if flags & 1 != 0 {
                self.notify_neighbours(x, y, z, old);
            }
        }
        changed
    }

    /// `notifyBlocksOfNeighborChange(x, y, z, block)`: each neighbour's
    /// `onNeighborBlockChange` (-x, +x, -y, +y, -z, +z). Neighbours whose
    /// reaction is not ported were ruled out before the edit.
    pub fn notify_neighbours(&mut self, x: i32, y: i32, z: i32, block: u16) {
        for (dx, dy, dz) in NEIGHBOURS {
            let (nx, ny, nz) = (x.wrapping_add(dx), y.wrapping_add(dy), z.wrapping_add(dz));
            let id = self.block_at(nx, ny, nz);
            if let Some(b) = self.behavior(id)
                && b.ports("onNeighborBlockChange")
            {
                b.on_neighbor_block_change(self, nx, ny, nz, block);
            }
        }
    }

    /// `World.setBlockMetadataWithNotify(x, y, z, metadata, flags)`: flag 2
    /// marks the block for the clients, flag 1 notifies the neighbours.
    pub fn set_metadata_with_notify(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        metadata: i32,
        flags: i32,
    ) -> bool {
        if !in_world(x, z) || !(0..256).contains(&y) {
            return false;
        }
        // Chunk.setBlockMetadata.
        let Some(chunk) = self.chunks.chunk_mut(x >> 4, z >> 4) else {
            return false;
        };
        let (lx, lz) = ((x & 15) as usize, (z & 15) as usize);
        let Some(section) = chunk.sections[(y >> 4) as usize].as_deref_mut() else {
            return false;
        };
        let ly = (y & 15) as usize;
        if i32::from(section.metadata(lx, ly, lz)) == metadata {
            return false;
        }
        section.set_metadata(lx, ly, lz, (metadata & 15) as u8);
        chunk.touch();
        if flags & 2 != 0 {
            self.marks.push((x, y, z));
        }
        if flags & 1 != 0 {
            let current = self.block_at(x, y, z);
            self.notify_neighbours(x, y, z, current);
        }
        true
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
        let (wx, wz) = (cx * 16 + x as i32, cz * 16 + z as i32);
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
        let old_meta = chunk.metadata(x, y, z);
        if old == resolve(block) && i32::from(old_meta) == metadata {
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
        let ly = (y & 15) as usize;
        // (the old block's onBlockPreDestroy: no ported block has one)
        if let Some(section) = chunk.sections[si].as_deref_mut() {
            section.set_block_id(x, ly, z, block, &lookup);
        }
        if let Some(b) = self.behavior(old) {
            b.break_block(self, wx, y, wz, old_meta);
        }
        let Some(chunk) = self.chunks.chunk_mut(cx, cz) else {
            return false;
        };
        let Some(section) = chunk.sections[si].as_deref_mut() else {
            return false;
        };
        if resolve(section.block_id(x, ly, z)) != resolve(block) {
            return false;
        }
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
        if let Some(chunk) = self.chunks.chunk_mut(cx, cz) {
            chunk.touch();
        }
        // (tile entities: none) onBlockAdded of the new block.
        if let Some(b) = self.behavior(block) {
            b.on_block_added(self, wx, y, wz);
        }
        true
    }

    /// `World.canPlaceEntityOnSide(block, x, y, z, false, side, placer, _)`:
    /// the block's collision box must be free of `entities` (every entity
    /// that prevents spawning, except the placer), and the block there must
    /// be replaceable and accept it (`canReplace` -> `canPlaceBlockAt`).
    #[must_use]
    pub fn can_place_on_side(
        &self,
        block: u16,
        x: i32,
        y: i32,
        z: i32,
        side: i32,
        entities: &[AxisAlignedBB],
    ) -> bool {
        let old = self.block_at(x, y, z);
        if self.collides(block, x, y, z, entities) {
            return false;
        }
        let old_material = self.blocks.def(old).map(|d| d.material.name);
        if old_material == Some("circuits") && self.blocks.name_of(block) == Some("minecraft:anvil")
        {
            return true;
        }
        if !self.blocks.fast(old).is_replaceable {
            return false;
        }
        // canReplace -> canPlaceBlockOnSide -> canPlaceBlockAt.
        match self.behavior(block) {
            Some(b) if b.ports("canPlaceBlockOnSide") => {
                b.can_place_block_on_side(self, x, y, z, side)
            }
            Some(b) if b.ports("canPlaceBlockAt") => b.can_place_block_at(self, x, y, z),
            _ => default_can_place(self, x, y, z),
        }
    }

    /// `getCollisionBoundingBoxFromPool` (the block's bounds) intersects one
    /// of `entities`.
    fn collides(&self, block: u16, x: i32, y: i32, z: i32, entities: &[AxisAlignedBB]) -> bool {
        let Some(def) = self.blocks.def(block) else {
            return false;
        };
        let [x0, y0, z0, x1, y1, z1] = def.info.bounds;
        let (fx, fy, fz) = (f64::from(x), f64::from(y), f64::from(z));
        let bb = AxisAlignedBB::new(fx + x0, fy + y0, fz + z0, fx + x1, fy + y1, fz + z1);
        entities.iter().any(|e| e.intersects_with(&bb))
    }

    /// `Item.onItemUse` for the block-placing items ([`places_blocks`]):
    /// `ItemSlab`'s merging into double slabs, else `ItemBlock`'s
    /// placement. `others` are the other players' boxes.
    #[allow(clippy::too_many_arguments)]
    pub fn use_item(
        &mut self,
        item: &VanillaItem,
        stack: &mut ItemStack,
        (x, y, z): (i32, i32, i32),
        side: i32,
        hit: (f32, f32, f32),
        user: User,
        others: &[AxisAlignedBB],
    ) -> PlaceOutcome {
        if let Some(&(_, single, double, is_double)) = ITEM_SLABS.iter().find(|s| s.0 == item.id)
            && !is_double
        {
            if stack.size == 0 {
                return PlaceOutcome::Refused;
            }
            let mut everyone = others.to_vec();
            everyone.push(user.bounding_box);
            let clicked = self.block_at(x, y, z);
            let meta = i32::from(self.block_metadata(x, y, z));
            let top = meta & 8 != 0;
            if ((side == 1 && !top) || (side == 0 && top))
                && clicked == single
                && meta & 7 == stack.damage()
            {
                return self.merge_slab(stack, (x, y, z), double, meta & 7, &everyone);
            }
            // func_150946_a: the block next to the clicked face.
            let (ax, ay, az) = offset(x, y, z, side);
            let adjacent_meta = i32::from(self.block_metadata(ax, ay, az)) & 7;
            if self.block_at(ax, ay, az) == single && adjacent_meta == stack.damage() {
                return self.merge_slab(stack, (ax, ay, az), double, adjacent_meta, &everyone);
            }
        }
        match item.class {
            "ItemDoor" => return self.use_door(item, stack, (x, y, z), side, user.placer),
            "ItemBed" => return self.use_bed(stack, (x, y, z), side, user.placer),
            "ItemHoe" => return self.use_hoe((x, y, z), side),
            "ItemRedstone" => return self.use_redstone(stack, (x, y, z), side),
            "ItemFlintAndSteel" | "ItemFireball" => {
                return self.use_igniter(item, stack, (x, y, z), side);
            }
            "ItemSeeds" | "ItemSeedFood" => return self.use_seeds(item, stack, (x, y, z), side),
            "ItemSign" => return self.use_sign(stack, (x, y, z), side, user.placer),
            "ItemRecord" => {
                return if crate::block::behavior::use_record(self, x, y, z, stack) {
                    PlaceOutcome::Used(None)
                } else {
                    PlaceOutcome::Refused
                };
            }
            // Cocoa beans; bone meal (15) is not ported.
            "ItemDye" if stack.damage() == 3 => return self.use_cocoa(stack, (x, y, z), side, hit),
            "ItemReed" => {
                let mut everyone = others.to_vec();
                everyone.push(user.bounding_box);
                return self.use_reed(item, stack, (x, y, z), side, hit, &everyone, user.placer);
            }
            _ => {}
        }
        self.use_item_block(item, stack, (x, y, z), side, hit, user.placer, others)
    }

    /// `ItemHoe.onItemUse`: grass or dirt with air above becomes farmland
    /// (not from below), with the farmland's step sound. The tool's wear
    /// goes to [`Lighting::tool_damage`] for the caller.
    fn use_hoe(&mut self, (x, y, z): (i32, i32, i32), side: i32) -> PlaceOutcome {
        let id = self.block_at(x, y, z);
        let named = |n: &str| self.blocks.id_from_name(n) == Some(id);
        let above_air = self
            .blocks
            .def(self.block_at(x, y + 1, z))
            .is_none_or(|d| d.material.name == "air");
        if side == 0 || !above_air || !(named("grass") || named("dirt")) {
            return PlaceOutcome::Refused;
        }
        let Some(farmland) = self.blocks.id_from_name("farmland") else {
            return PlaceOutcome::Refused;
        };
        if let Err(u) = self.check_set_block(x, y, z, farmland) {
            return PlaceOutcome::Unsupported(u);
        }
        if let Some(def) = self.blocks.def(farmland) {
            let sound = def.info.sound;
            self.sounds.push(WorldSound {
                name: sound.step,
                pos: (
                    f64::from(x as f32 + 0.5),
                    f64::from(y as f32 + 0.5),
                    f64::from(z as f32 + 0.5),
                ),
                volume: (sound.volume + 1.0) / 2.0,
                pitch: sound.pitch * 0.8,
            });
        }
        self.set_block(x, y, z, farmland, 0);
        self.tool_damage += 1;
        PlaceOutcome::Used(None)
    }

    /// `ItemRedstone.onItemUse`: redstone dust on the air next to the
    /// clicked face (or in place of a thin snow layer), where the wire can
    /// lie. No place sound.
    fn use_redstone(
        &mut self,
        stack: &mut ItemStack,
        (x, y, z): (i32, i32, i32),
        side: i32,
    ) -> PlaceOutcome {
        let snow = self.blocks.id_from_name("snow_layer") == Some(self.block_at(x, y, z));
        let (x, y, z) = if snow {
            (x, y, z)
        } else {
            offset(x, y, z, side)
        };
        let air = self
            .blocks
            .def(self.block_at(x, y, z))
            .is_none_or(|d| d.material.name == "air");
        if !snow && !air {
            return PlaceOutcome::Refused;
        }
        let Some(wire) = self.blocks.id_from_name("redstone_wire") else {
            return PlaceOutcome::Refused;
        };
        let Some(behavior) = self.behavior(wire) else {
            return PlaceOutcome::Refused;
        };
        if behavior.can_place_block_at(self, x, y, z) {
            if (0..256).contains(&y) {
                if let Err(u) = self.check_set_block(x, y, z, wire) {
                    return PlaceOutcome::Unsupported(u);
                }
            }
            stack.size -= 1;
            self.set_block(x, y, z, wire, 0);
        }
        PlaceOutcome::Used(None)
    }

    /// `ItemFlintAndSteel.onItemUse` / `ItemFireball.onItemUse`: fire on
    /// the air block next to the clicked face, with `fire.ignite`; the
    /// flint and steel wears even when nothing caught, a fire charge is
    /// used up.
    fn use_igniter(
        &mut self,
        item: &VanillaItem,
        stack: &mut ItemStack,
        (x, y, z): (i32, i32, i32),
        side: i32,
    ) -> PlaceOutcome {
        let (x, y, z) = offset(x, y, z, side);
        let Some(fire) = self.blocks.id_from_name("fire") else {
            return PlaceOutcome::Refused;
        };
        let air = self
            .blocks
            .def(self.block_at(x, y, z))
            .is_none_or(|d| d.material.name == "air");
        if air {
            let inside = (0..256).contains(&y);
            if inside && let Err(u) = self.check_set_block(x, y, z, fire) {
                return PlaceOutcome::Unsupported(u);
            }
            let pitch = self.item_rand().next_float() * 0.4 + 0.8;
            self.sounds.push(WorldSound {
                name: "fire.ignite",
                pos: (f64::from(x) + 0.5, f64::from(y) + 0.5, f64::from(z) + 0.5),
                volume: 1.0,
                pitch,
            });
            if inside {
                self.set_block(x, y, z, fire, 0);
            }
        }
        if item.class == "ItemFlintAndSteel" {
            self.tool_damage += 1;
        } else {
            stack.size -= 1;
        }
        PlaceOutcome::Used(None)
    }

    /// `ItemSeeds.onItemUse` / `ItemSeedFood.onItemUse`: the crop on top of
    /// its soil, when there is air above.
    fn use_seeds(
        &mut self,
        item: &VanillaItem,
        stack: &mut ItemStack,
        (x, y, z): (i32, i32, i32),
        side: i32,
    ) -> PlaceOutcome {
        let Some(&(_, crop, soil)) = SEED_ITEMS.iter().find(|s| s.0 == item.name) else {
            return PlaceOutcome::Refused;
        };
        let (Some(crop), Some(soil)) = (
            self.blocks.id_from_name(crop),
            self.blocks.id_from_name(soil),
        ) else {
            return PlaceOutcome::Refused;
        };
        let above_air = self.blocks.fast(self.block_at(x, y + 1, z)).is_air;
        if side != 1 || self.block_at(x, y, z) != soil || !above_air {
            return PlaceOutcome::Refused;
        }
        if let Err(u) = self.check_set_block(x, y + 1, z, crop) {
            return PlaceOutcome::Unsupported(u);
        }
        self.set_block(x, y + 1, z, crop, 0);
        stack.size -= 1;
        PlaceOutcome::Used(None)
    }

    /// `ItemSign.onItemUse` (the player's `canPlayerEdit` is the caller's):
    /// not from below, only on a solid material; a standing sign facing
    /// the player on a top face, a wall sign with the clicked side as
    /// metadata on the others. No place sound, and the stack loses one
    /// even when `setBlock` fails (above the world). `Placed` is the new
    /// sign when its tile entity is there, for `displayGUIEditSign`.
    fn use_sign(
        &mut self,
        stack: &mut ItemStack,
        (x, y, z): (i32, i32, i32),
        side: i32,
        placer: Placer,
    ) -> PlaceOutcome {
        if side == 0 {
            return PlaceOutcome::Refused;
        }
        let solid = self
            .blocks
            .def(self.block_at(x, y, z))
            .is_some_and(|d| d.material.solid);
        if !solid {
            return PlaceOutcome::Refused;
        }
        let (x, y, z) = offset(x, y, z, side);
        let (Some(standing), Some(wall)) = (
            self.blocks.id_from_name("standing_sign"),
            self.blocks.id_from_name("wall_sign"),
        ) else {
            return PlaceOutcome::Refused;
        };
        // Blocks.standing_sign.canPlaceBlockAt (Block's: replaceable).
        if !default_can_place(self, x, y, z) {
            return PlaceOutcome::Refused;
        }
        let (block, metadata) = if side == 1 {
            let facing =
                mc_core::math::floor_double(f64::from((placer.yaw + 180.0) * 16.0 / 360.0) + 0.5)
                    & 15;
            (standing, facing)
        } else {
            (wall, side)
        };
        if (0..256).contains(&y)
            && let Err(u) = self.check_set_block(x, y, z, block)
        {
            return PlaceOutcome::Unsupported(u);
        }
        self.set_block(x, y, z, block, metadata);
        stack.size -= 1;
        let placed = self.sign_tile_at(x, y, z).is_some().then_some(Placed {
            pos: (x, y, z),
            block,
        });
        PlaceOutcome::Used(placed)
    }

    /// `ItemDye.onItemUse` with cocoa beans: on the side of a jungle log
    /// (`Blocks.log`, `meta & 3 == 3`), a pod in the air beside it, placed
    /// with flag 2 and `onBlockPlaced`'s facing.
    fn use_cocoa(
        &mut self,
        stack: &mut ItemStack,
        (x, y, z): (i32, i32, i32),
        side: i32,
        hit: (f32, f32, f32),
    ) -> PlaceOutcome {
        let log = self.blocks.id_from_name("log");
        if log != Some(self.block_at(x, y, z)) || self.block_metadata(x, y, z) & 3 != 3 {
            return PlaceOutcome::Refused;
        }
        if side == 0 || side == 1 {
            return PlaceOutcome::Refused;
        }
        let (x, y, z) = offset(x, y, z, side);
        let Some(cocoa) = self.blocks.id_from_name("cocoa") else {
            return PlaceOutcome::Refused;
        };
        if !self.blocks.fast(self.block_at(x, y, z)).is_air {
            return PlaceOutcome::Used(None);
        }
        if let Err(u) = self.check_set_block(x, y, z, cocoa) {
            return PlaceOutcome::Unsupported(u);
        }
        let metadata = self
            .behavior(cocoa)
            .map_or(0, |b| b.on_block_placed(side, hit, 0));
        self.set_block_with_flags(x, y, z, cocoa, metadata, 2);
        stack.size -= 1;
        PlaceOutcome::Used(None)
    }

    /// `ItemReed.onItemUse`: like `ItemBlock` for the block it stands for,
    /// but without the height check, with every entity in the way (the
    /// user too), and `true` even when nothing was placed.
    #[allow(clippy::too_many_arguments)]
    fn use_reed(
        &mut self,
        item: &VanillaItem,
        stack: &mut ItemStack,
        (x, y, z): (i32, i32, i32),
        side: i32,
        hit: (f32, f32, f32),
        everyone: &[AxisAlignedBB],
        placer: Placer,
    ) -> PlaceOutcome {
        let Some(block) = REED_ITEMS
            .iter()
            .find(|r| r.0 == item.name)
            .and_then(|r| self.blocks.id_from_name(r.1))
        else {
            return PlaceOutcome::Refused;
        };
        let named = |w: &Self, n: &str, id: u16| w.blocks.id_from_name(n) == Some(id);
        let clicked = self.block_at(x, y, z);
        let mut side = side;
        let (x, y, z) =
            if named(self, "snow_layer", clicked) && self.block_metadata(x, y, z) & 7 < 1 {
                side = 1;
                (x, y, z)
            } else if !named(self, "vine", clicked)
                && !named(self, "tallgrass", clicked)
                && !named(self, "deadbush", clicked)
            {
                offset(x, y, z, side)
            } else {
                (x, y, z)
            };
        if stack.size == 0 {
            return PlaceOutcome::Refused;
        }
        if let Some(u) = missing_hook(self.blocks, block, PLACE_HOOKS) {
            return PlaceOutcome::Unsupported(u);
        }
        if !self.can_place_on_side(block, x, y, z, side, everyone) {
            return PlaceOutcome::Used(None);
        }
        if let Err(u) = self.check_set_block(x, y, z, block) {
            return PlaceOutcome::Unsupported(u);
        }
        let behavior = self.behavior(block);
        let metadata = behavior
            .as_ref()
            .map_or(0, |b| b.on_block_placed_in(self, x, y, z, side, hit, 0));
        if self.set_block(x, y, z, block, metadata) {
            if self.block_at(x, y, z) == block
                && let Some(b) = &behavior
            {
                b.on_block_placed_by_stack(self, x, y, z, placer, stack.custom_display_name());
                let placed_meta = self.block_metadata(x, y, z);
                b.on_post_block_placed(self, x, y, z, placed_meta);
            }
            self.play_place_sound(block, x, y, z);
            stack.size -= 1;
        }
        PlaceOutcome::Used(None)
    }

    /// `ItemDoor.onItemUse`: a door (wooden for the wooden door item, iron
    /// otherwise) on the top face, facing away from the player, its hinge
    /// chosen by `placeDoorBlock`. Doors ignore entities in the way and
    /// play no place sound.
    fn use_door(
        &mut self,
        item: &VanillaItem,
        stack: &mut ItemStack,
        (x, y, z): (i32, i32, i32),
        side: i32,
        placer: Placer,
    ) -> PlaceOutcome {
        if side != 1 {
            return PlaceOutcome::Refused;
        }
        let y = y + 1;
        let name = if item.name == "minecraft:wooden_door" {
            "wooden_door"
        } else {
            "iron_door"
        };
        let Some(door) = self.blocks.id_from_name(name) else {
            return PlaceOutcome::Refused;
        };
        let Some(behavior) = self.behavior(door) else {
            return PlaceOutcome::Unsupported(Unsupported {
                block: door,
                what: "door behaviour",
            });
        };
        if !behavior.can_place_block_at(self, x, y, z) {
            return PlaceOutcome::Refused;
        }
        for py in [y, y + 1] {
            if let Err(u) = self.check_set_block(x, py, z, door) {
                return PlaceOutcome::Unsupported(u);
            }
        }
        let facing =
            mc_core::math::floor_double(f64::from((placer.yaw + 180.0) * 4.0 / 360.0) - 0.5) & 3;
        // placeDoorBlock: hinge on the side with fewer normal cubes, or
        // next to a door on the other side.
        let (dx, dz) = match facing {
            0 => (0, 1),
            1 => (-1, 0),
            2 => (0, -1),
            _ => (1, 0),
        };
        let cube = |w: &Self, x: i32, y: i32, z: i32| {
            i32::from(w.blocks.fast(w.block_at(x, y, z)).is_normal_cube)
        };
        let left = cube(self, x - dx, y, z - dz) + cube(self, x - dx, y + 1, z - dz);
        let right = cube(self, x + dx, y, z + dz) + cube(self, x + dx, y + 1, z + dz);
        let left_door = self.block_at(x - dx, y, z - dz) == door
            || self.block_at(x - dx, y + 1, z - dz) == door;
        let right_door = self.block_at(x + dx, y, z + dz) == door
            || self.block_at(x + dx, y + 1, z + dz) == door;
        let flip = (left_door && !right_door) || right > left;
        self.set_block_with_flags(x, y, z, door, facing, 2);
        self.set_block_with_flags(x, y + 1, z, door, 8 | i32::from(flip), 2);
        self.notify_neighbours(x, y, z, door);
        self.notify_neighbours(x, y + 1, z, door);
        stack.size -= 1;
        PlaceOutcome::Used(None)
    }

    /// `ItemBed.onItemUse`: from the top of a block only, the foot on the
    /// air above it and the head one block along the player's facing
    /// (`BlockBed.field_149981_a`), both on air over solid tops. The foot
    /// is set first (flag 3) and the head only if the foot stayed. No place
    /// sound; the stack shrinks even when the foot could not be set.
    fn use_bed(
        &mut self,
        stack: &mut ItemStack,
        (x, y, z): (i32, i32, i32),
        side: i32,
        placer: Placer,
    ) -> PlaceOutcome {
        if side != 1 {
            return PlaceOutcome::Refused;
        }
        let y = y + 1;
        let Some(bed) = self.blocks.id_from_name("bed") else {
            return PlaceOutcome::Refused;
        };
        let facing = mc_core::math::floor_double(f64::from(placer.yaw * 4.0 / 360.0) + 0.5) & 3;
        let (dx, dz) = crate::block::behavior::bed_direction(facing);
        // canPlayerEdit: true for every vanilla item (canItemEditBlocks).
        let air = |w: &Self, x: i32, y: i32, z: i32| {
            w.blocks
                .def(w.block_at(x, y, z))
                .is_none_or(|d| d.material.name == "air")
        };
        use crate::block::behavior::has_solid_top_surface;
        if !(air(self, x, y, z)
            && air(self, x + dx, y, z + dz)
            && has_solid_top_surface(self, x, y - 1, z)
            && has_solid_top_surface(self, x + dx, y - 1, z + dz))
        {
            return PlaceOutcome::Refused;
        }
        for (px, pz) in [(x, z), (x + dx, z + dz)] {
            if let Err(u) = self.check_set_block(px, y, pz, bed) {
                return PlaceOutcome::Unsupported(u);
            }
        }
        self.set_block(x, y, z, bed, facing);
        if self.block_at(x, y, z) == bed {
            self.set_block(x + dx, y, z + dz, bed, facing + 8);
        }
        stack.size -= 1;
        PlaceOutcome::Used(None)
    }

    /// The double slab of `ItemSlab.onItemUse` / `func_150946_a`.
    fn merge_slab(
        &mut self,
        stack: &mut ItemStack,
        (x, y, z): (i32, i32, i32),
        double: u16,
        metadata: i32,
        everyone: &[AxisAlignedBB],
    ) -> PlaceOutcome {
        if self.collides(double, x, y, z, everyone) {
            return PlaceOutcome::Used(None);
        }
        if let Err(u) = self.check_set_block(x, y, z, double) {
            return PlaceOutcome::Unsupported(u);
        }
        if self.set_block(x, y, z, double, metadata) {
            self.play_place_sound(double, x, y, z);
            stack.size -= 1;
            PlaceOutcome::Used(Some(Placed {
                pos: (x, y, z),
                block: double,
            }))
        } else {
            PlaceOutcome::Used(None)
        }
    }

    /// The place sound `ItemBlock` / `ItemSlab` play for a placed block.
    fn play_place_sound(&mut self, block: u16, x: i32, y: i32, z: i32) {
        let Some(def) = self.blocks.def(block) else {
            return;
        };
        let sound = def.info.sound;
        self.sounds.push(WorldSound {
            name: sound.place,
            pos: (
                f64::from(x as f32 + 0.5),
                f64::from(y as f32 + 0.5),
                f64::from(z as f32 + 0.5),
            ),
            volume: (sound.volume + 1.0) / 2.0,
            pitch: sound.pitch * 0.8,
        });
    }

    /// `ItemBlock.onItemUse`.
    #[allow(clippy::too_many_arguments)]
    pub fn use_item_block(
        &mut self,
        item: &VanillaItem,
        stack: &mut ItemStack,
        (x, y, z): (i32, i32, i32),
        side: i32,
        hit: (f32, f32, f32),
        placer: Placer,
        others: &[AxisAlignedBB],
    ) -> PlaceOutcome {
        let (Some(block), Some(metadata)) = (item.block, item_block_metadata(item, stack.damage()))
        else {
            // Item.onItemUse does nothing unless the item overrides it.
            if !item.overrides.contains(&"onItemUse") {
                return PlaceOutcome::Refused;
            }
            return PlaceOutcome::Unsupported(Unsupported {
                block: item.block.unwrap_or(0),
                what: "onItemUse",
            });
        };
        let named = |name: &str| self.blocks.id_from_name(name);
        let clicked = self.block_at(x, y, z);
        let mut side = side;
        let (x, y, z) =
            if Some(clicked) == named("snow_layer") && self.block_metadata(x, y, z) & 7 < 1 {
                side = 1;
                (x, y, z)
            } else if Some(clicked) != named("vine")
                && Some(clicked) != named("tallgrass")
                && Some(clicked) != named("deadbush")
            {
                offset(x, y, z, side)
            } else {
                (x, y, z)
            };
        if stack.size == 0 {
            return PlaceOutcome::Refused;
        }
        // canPlayerEdit: true for every vanilla item (canItemEditBlocks).
        if y == 255 && self.blocks.fast(block).is_solid {
            return PlaceOutcome::Refused;
        }
        if let Some(u) = missing_hook(self.blocks, block, PLACE_HOOKS) {
            return PlaceOutcome::Unsupported(u);
        }
        if !self.can_place_on_side(block, x, y, z, side, others) {
            return PlaceOutcome::Refused;
        }
        if let Err(u) = self.check_set_block(x, y, z, block) {
            return PlaceOutcome::Unsupported(u);
        }
        let behavior = self.behavior(block);
        let metadata = behavior.as_ref().map_or(metadata, |b| {
            b.on_block_placed_in(self, x, y, z, side, hit, metadata)
        });
        if self.set_block(x, y, z, block, metadata) {
            if self.block_at(x, y, z) == block
                && let Some(b) = &behavior
            {
                b.on_block_placed_by_stack(self, x, y, z, placer, stack.custom_display_name());
                let placed_meta = self.block_metadata(x, y, z);
                b.on_post_block_placed(self, x, y, z, placed_meta);
            }
            self.play_place_sound(block, x, y, z);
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

/// What a player's bounding box touched during `doBlockCollisions` and
/// `moveEntity`'s `func_147470_e` fire check.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlayerCollisions {
    /// Touched a `BlockCactus`.
    pub cactus: bool,
    /// Touched a `BlockWeb`.
    pub in_web: bool,
    /// `World.func_147470_e` (fire or lava inside the contracted box).
    pub fire_or_lava: bool,
    /// Put out by a `BlockCauldron` (`extinguish`: fire 0).
    pub extinguished: bool,
}

impl<M: ChunkMap + ?Sized> Lighting<'_, M> {
    /// `Entity.doBlockCollisions` for a player's box (`burning`: whether
    /// the player is on fire): pressure plates, wooden buttons, cactus,
    /// cobweb, cauldrons, and `func_147470_e` fire/lava contact.
    pub fn player_block_collisions(
        &mut self,
        bb: &AxisAlignedBB,
        burning: bool,
    ) -> PlayerCollisions {
        use mc_core::math::floor_double;
        let mut out = PlayerCollisions {
            cactus: false,
            in_web: false,
            fire_or_lava: self.fire_in_bb(&bb.contract(0.001, 0.001, 0.001)),
            extinguished: false,
        };
        let x0 = floor_double(bb.min_x + 0.001);
        let y0 = floor_double(bb.min_y + 0.001);
        let z0 = floor_double(bb.min_z + 0.001);
        let x1 = floor_double(bb.max_x - 0.001);
        let y1 = floor_double(bb.max_y - 0.001);
        let z1 = floor_double(bb.max_z - 0.001);
        if !self.check_chunks_exist(x0, y0, z0, x1, y1, z1) {
            return out;
        }
        for x in x0..=x1 {
            for y in y0..=y1 {
                for z in z0..=z1 {
                    let id = self.block_at(x, y, z);
                    let Some(def) = self.blocks.def(id) else {
                        continue;
                    };
                    match def.info.class {
                        "BlockCactus" => out.cactus = true,
                        "BlockWeb" => out.in_web = true,
                        "BlockCauldron" => {
                            let burning = burning && !out.extinguished;
                            if crate::block::behavior::cauldron_extinguish(
                                self, x, y, z, bb.min_y, burning,
                            ) {
                                out.extinguished = true;
                            }
                        }
                        "BlockPressurePlate"
                        | "BlockPressurePlateWeighted"
                        | "BlockButtonWood"
                        | "BlockTripWire" => {
                            if let Some(b) = self.behavior(id) {
                                b.on_entity_collided(self, x, y, z);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        out
    }

    /// `Entity.moveEntity` walking hook: calls `onEntityWalking` on the block
    /// at `(x, y, z)` when `ports("onEntityWalking")`.
    pub fn entity_walk(&mut self, x: i32, y: i32, z: i32) {
        let id = self.block_at(x, y, z);
        if let Some(b) = self.behavior(id)
            && b.ports("onEntityWalking")
        {
            b.on_entity_walking(self, x, y, z);
        }
    }
}

/// What a bucket's `onItemRightClick` did to the world.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BucketUse {
    /// Nothing: the held stack stays as it is.
    Nothing,
    /// A source block was taken: the bucket becomes this filled bucket
    /// (its item name).
    Filled(&'static str),
    /// The liquid was poured out: the bucket becomes an empty one.
    Emptied,
}

impl<M: ChunkMap + ?Sized> Lighting<'_, M> {
    /// `Item.getMovingObjectPositionFromPlayer(world, player, liquids)`:
    /// the block a player standing at `feet` and looking along `(yaw,
    /// pitch)` aims at within five blocks of its eyes.
    pub fn player_look_hit(
        &self,
        feet: (f64, f64, f64),
        (yaw, pitch): (f32, f32),
        liquids: bool,
    ) -> Result<Option<crate::raytrace::RayHit>, Unsupported> {
        use mc_core::math::{cos, sin};
        // posY + 1.62 - yOffset (0 for EntityPlayerMP).
        let start = [feet.0, feet.1 + 1.62, feet.2];
        let pi = std::f32::consts::PI;
        let cy = cos(-yaw * 0.017_453_292 - pi);
        let sy = sin(-yaw * 0.017_453_292 - pi);
        let cp = -cos(-pitch * 0.017_453_292);
        let sp = sin(-pitch * 0.017_453_292);
        let reach = 5.0;
        let end = [
            start[0] + f64::from(sy * cp) * reach,
            start[1] + f64::from(sp) * reach,
            start[2] + f64::from(cy * cp) * reach,
        ];
        self.ray_trace_blocks(start, end, liquids, !liquids, false)
    }

    /// `ItemBucket.onItemRightClick` at the block `hit` (from
    /// [`Self::player_look_hit`], the spawn protection already checked): an
    /// empty bucket takes a still source of water or lava, a full one
    /// pours its liquid onto the face it looks at, washing away a block
    /// that is neither solid nor a liquid.
    /// `ItemLilyPad.onItemRightClick` at the block the player looks at
    /// (liquids included): a lily pad on still water (water material,
    /// metadata 0) with air above. Returns whether one was placed.
    pub fn use_lily_pad(&mut self, hit: crate::raytrace::RayHit) -> Result<bool, Unsupported> {
        let (x, y, z) = (hit.x, hit.y, hit.z);
        let water = self
            .blocks
            .def(self.block_at(x, y, z))
            .is_some_and(|d| d.material.name == "water");
        if !water
            || self.block_metadata(x, y, z) != 0
            || !self.blocks.fast(self.block_at(x, y + 1, z)).is_air
        {
            return Ok(false);
        }
        let Some(lily) = self.blocks.id_from_name("waterlily") else {
            return Ok(false);
        };
        self.check_set_block(x, y + 1, z, lily)?;
        self.set_block(x, y + 1, z, lily, 0);
        Ok(true)
    }

    pub fn use_bucket(
        &mut self,
        item: &VanillaItem,
        hit: crate::raytrace::RayHit,
    ) -> Result<BucketUse, Unsupported> {
        let material = |w: &Self, x: i32, y: i32, z: i32| {
            w.blocks.def(w.block_at(x, y, z)).map(|d| d.material)
        };
        let (x, y, z) = (hit.x, hit.y, hit.z);
        if item.name == "minecraft:bucket" {
            let filled = match material(self, x, y, z).map(|m| m.name) {
                Some("water") => "minecraft:water_bucket",
                Some("lava") => "minecraft:lava_bucket",
                _ => return Ok(BucketUse::Nothing),
            };
            if self.block_metadata(x, y, z) != 0 {
                return Ok(BucketUse::Nothing);
            }
            self.check_set_block(x, y, z, 0)?;
            self.set_block(x, y, z, 0, 0);
            return Ok(BucketUse::Filled(filled));
        }
        // tryPlaceContainedLiquid on the block next to the face looked at.
        let fluid_name = if item.name == "minecraft:lava_bucket" {
            "flowing_lava"
        } else {
            "flowing_water"
        };
        let Some(fluid) = self.blocks.id_from_name(fluid_name) else {
            return Ok(BucketUse::Nothing);
        };
        let (x, y, z) = offset(x, y, z, hit.side);
        let old = self.block_at(x, y, z);
        let m = material(self, x, y, z);
        let not_solid = m.is_none_or(|m| !m.solid);
        let air = m.is_none_or(|m| m.name == "air");
        if !air && !not_solid {
            return Ok(BucketUse::Nothing);
        }
        if !(0..256).contains(&y) {
            // Air outside the world: setBlock fails, the bucket empties.
            return Ok(BucketUse::Emptied);
        }
        if self.is_hell_world() && fluid_name == "flowing_water" {
            let pitch = 2.6 + (self.rand().next_float() - self.rand().next_float()) * 0.8;
            self.sounds.push(WorldSound {
                name: "random.fizz",
                pos: (
                    f64::from(x as f32 + 0.5),
                    f64::from(y as f32 + 0.5),
                    f64::from(z as f32 + 0.5),
                ),
                volume: 0.5,
                pitch,
            });
            return Ok(BucketUse::Emptied);
        }
        let washed = not_solid && !m.is_some_and(|m| m.liquid) && !air;
        if washed {
            if let Some(u) = missing_hook(self.blocks, old, DROP_HOOKS) {
                return Err(u);
            }
            self.check_set_block(x, y, z, 0)?;
        }
        self.check_set_block(x, y, z, fluid)?;
        if washed {
            crate::block::behavior::break_block_with_drops(self, x, y, z);
        }
        self.set_block(x, y, z, fluid, 0);
        Ok(BucketUse::Emptied)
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

    const NORTH: Placer = Placer {
        yaw: 180.0,
        pitch: 0.0,
        pos: (1000.0, 0.0, 1000.0),
    };
    const TOP: (f32, f32, f32) = (0.5, 1.0, 0.5);

    #[test]
    fn place_and_break_plain_blocks() {
        let blocks = BlockRegistry::vanilla();
        let items = ItemRegistry::vanilla();
        let mut grid = flat(&blocks);
        let mut queue = LightQueue::default();
        let mut world = Lighting::new(&mut grid, &blocks, true, &mut queue);

        let stone = items.get(1).unwrap();
        let mut stack = ItemStack::new(1, 3, 0);
        let out = world.use_item_block(stone, &mut stack, (5, 4, 5), 1, TOP, NORTH, &[]);
        assert_eq!(
            out,
            PlaceOutcome::Used(Some(Placed {
                pos: (5, 5, 5),
                block: 1
            }))
        );
        assert_eq!(stack.size, 2);
        assert_eq!(world.marks, vec![(5, 5, 5)]);
        assert_eq!(
            world.height_value(5, 5),
            6,
            "relit: the height map moved up"
        );
        assert_eq!(world.saved_light(LightType::Sky, 5, 5, 5), 0);

        // Another player standing there blocks the placement.
        let other = AxisAlignedBB::new(7.2, 5.0, 7.2, 7.8, 6.8, 7.8);
        let mut s = ItemStack::new(1, 1, 0);
        assert_eq!(
            world.use_item_block(stone, &mut s, (7, 4, 7), 1, TOP, NORTH, &[other]),
            PlaceOutcome::Refused
        );
        assert_eq!(
            world.use_item_block(stone, &mut s, (5, 3, 5), 1, TOP, NORTH, &[]),
            PlaceOutcome::Refused
        );

        // A rail overrides placement hooks that are not ported.
        let mut rail = ItemStack::new(66, 1, 0);
        assert!(matches!(
            world.use_item_block(
                items.get(66).unwrap(),
                &mut rail,
                (8, 4, 8),
                1,
                TOP,
                NORTH,
                &[]
            ),
            PlaceOutcome::Unsupported(_)
        ));
        assert_eq!(world.block_id(8, 5, 8), 0);

        assert_eq!(world.harvest_block(5, 5, 5, false), Ok(true));
        assert_eq!(world.height_value(5, 5), 5);
        assert_eq!(world.saved_light(LightType::Sky, 5, 5, 5), 15);
        assert!(!world.set_block(5, 256, 5, 1, 0));
    }

    #[test]
    fn behaviours_set_orientation() {
        let blocks = BlockRegistry::vanilla();
        let items = ItemRegistry::vanilla();
        let mut grid = flat(&blocks);
        let mut queue = LightQueue::default();
        let mut world = Lighting::new(&mut grid, &blocks, true, &mut queue);
        let user = User {
            placer: Placer {
                yaw: 90.0,
                pitch: 0.0,
                pos: (-20.0, 5.0, -20.0),
            },
            bounding_box: AxisAlignedBB::new(-20.3, 5.0, -20.3, -19.7, 6.8, -19.7),
        };
        let use_item = |w: &mut Lighting<'_, Grid>, id: u16, damage: i32, pos, side, hit| {
            let mut stack = ItemStack::new(id, 1, damage);
            w.use_item(
                items.get(i32::from(id)).unwrap(),
                &mut stack,
                pos,
                side,
                hit,
                user,
                &[],
            )
        };
        // A spruce log clicked on a side lies along that axis.
        use_item(&mut world, 17, 1, (2, 4, 2), 1, TOP);
        use_item(&mut world, 17, 1, (2, 5, 2), 4, (0.0, 0.5, 0.5));
        assert_eq!(world.block_metadata(1, 5, 2), 1 | 4);
        // Stairs facing the placer (yaw 90 -> 1 -> metadata 1), upside down
        // when the upper half of a side is clicked.
        use_item(&mut world, 53, 0, (6, 4, 6), 1, TOP);
        assert_eq!(world.block_metadata(6, 5, 6), 1);
        use_item(&mut world, 53, 0, (6, 5, 6), 2, (0.5, 0.75, 0.0));
        assert_eq!(
            (world.block_id(6, 5, 5), world.block_metadata(6, 5, 5)),
            (53, 1 | 4)
        );
        // A slab on the top half, then a second slab of the same kind merges.
        assert!(matches!(
            use_item(&mut world, 44, 3, (9, 5, 9), 0, (0.5, 0.0, 0.5)),
            PlaceOutcome::Refused
        ));
        use_item(&mut world, 44, 3, (9, 4, 9), 1, TOP);
        assert_eq!(
            (world.block_id(9, 5, 9), world.block_metadata(9, 5, 9)),
            (44, 3)
        );
        use_item(&mut world, 44, 3, (9, 5, 9), 1, TOP);
        assert_eq!(
            (world.block_id(9, 5, 9), world.block_metadata(9, 5, 9)),
            (43, 3),
            "double slab"
        );
        // A pumpkin faces away from the placer; not on glass.
        use_item(&mut world, 86, 0, (12, 4, 12), 1, TOP);
        assert_eq!(world.block_metadata(12, 5, 12), 3);
        use_item(&mut world, 20, 0, (13, 4, 13), 1, TOP);
        assert_eq!(
            use_item(&mut world, 86, 0, (13, 5, 13), 1, TOP),
            PlaceOutcome::Refused
        );
        // Breaking a log flags nearby leaves for a decay check.
        use_item(&mut world, 18, 0, (3, 4, 3), 1, TOP);
        assert_eq!(world.block_metadata(3, 5, 3), 4, "player-placed: no decay");
        assert_eq!(world.harvest_block(2, 5, 2, false), Ok(true));
        assert_eq!(world.block_metadata(3, 5, 3), 4 | 8);
    }

    /// Checking an edit beside a column of cactus or hanging vines walks
    /// the column once (it used to recurse between the column's blocks).
    #[test]
    fn column_checks_terminate() {
        let blocks = BlockRegistry::vanilla();
        let mut grid = flat(&blocks);
        let lookup = RegistryLookup(&blocks);
        let c = grid.chunk_mut(0, 0).unwrap();
        for y in 5..8 {
            c.set_block_raw(&lookup, true, 3, y, 3, 81, 0);
            c.set_block_raw(&lookup, true, 8, y, 8, 106, 1);
        }
        c.set_block_raw(&lookup, true, 8, 5, 9, 1, 0);
        c.set_block_raw(&lookup, true, 8, 6, 9, 1, 0);
        c.set_block_raw(&lookup, true, 8, 7, 9, 1, 0);
        let mut queue = LightQueue::default();
        let world = Lighting::new(&mut grid, &blocks, true, &mut queue);
        assert!(world.check_set_block(4, 6, 3, 1).is_ok());
        assert!(world.check_set_block(8, 7, 9, 0).is_ok());
        // A rail under the hanging vines would react to their fall.
        drop(world);
        grid.chunk_mut(0, 0)
            .unwrap()
            .set_block_raw(&lookup, true, 7, 5, 8, 66, 0);
        let world = Lighting::new(&mut grid, &blocks, true, &mut queue);
        assert_eq!(
            world.check_set_block(8, 7, 9, 0),
            Err(Unsupported {
                block: 106,
                what: "onNeighborBlockChange"
            })
        );
    }

    /// Fire next to TNT would light it (an entity that is not ported):
    /// its update waits.
    #[test]
    fn fire_beside_tnt_waits() {
        let blocks = BlockRegistry::vanilla();
        let mut grid = flat(&blocks);
        let lookup = RegistryLookup(&blocks);
        let c = grid.chunk_mut(0, 0).unwrap();
        c.set_block_raw(&lookup, true, 5, 5, 5, 51, 0);
        c.set_block_raw(&lookup, true, 9, 5, 9, 51, 0);
        c.set_block_raw(&lookup, true, 6, 5, 5, 46, 0);
        c.biomes_mut().fill(crate::biome::PLAINS);
        let mut queue = LightQueue::default();
        let world = Lighting::new(&mut grid, &blocks, true, &mut queue);
        let fire = blocks.behavior(51).unwrap();
        assert_eq!(fire.refuse_tick(&world, 5, 5, 5), Some("TNT lit by fire"));
        assert_eq!(fire.refuse_tick(&world, 9, 5, 9), None);
    }

    #[test]
    fn neighbour_behaviour_blocks_edits() {
        let blocks = BlockRegistry::vanilla();
        let mut grid = flat(&blocks);
        let lookup = RegistryLookup(&blocks);
        grid.chunk_mut(0, 0)
            .unwrap()
            .set_block_raw(&lookup, true, 3, 5, 3, 66, 0);
        let mut queue = LightQueue::default();
        let world = Lighting::new(&mut grid, &blocks, true, &mut queue);
        assert_eq!(
            world.check_set_block(4, 5, 3, 1),
            Err(Unsupported {
                block: 66,
                what: "onNeighborBlockChange"
            })
        );
        assert!(world.check_set_block(10, 5, 10, 1).is_ok());
        assert!(
            world.check_set_block(100, 5, 10, 1).is_err(),
            "chunk not loaded"
        );
        assert!(world.check_harvest(10, 0, 10).is_ok());
    }

    #[test]
    fn doors_refuse_to_react_near_unported_power() {
        let blocks = BlockRegistry::vanilla();
        let items = ItemRegistry::vanilla();
        let mut grid = flat(&blocks);
        let mut queue = LightQueue::default();
        let mut world = Lighting::new(&mut grid, &blocks, true, &mut queue);
        let mut door = ItemStack::new(324, 1, 0);
        let user = User {
            placer: NORTH,
            bounding_box: AxisAlignedBB::new(100.0, 5.0, 100.0, 100.6, 6.8, 100.6),
        };
        let placed = world.use_item(
            items.get(324).unwrap(),
            &mut door,
            (3, 4, 3),
            1,
            TOP,
            user,
            &[],
        );
        assert_eq!(placed, PlaceOutcome::Used(None));
        assert_eq!(world.block_id(3, 5, 3), 64);
        assert_eq!(world.block_id(3, 6, 3), 64);
        assert!(world.set_block(4, 5, 3, 1, 0));
        // A lever's power is ported: the door may react.
        let lever = blocks.id_from_name("lever").unwrap();
        world.set_block_with_flags(5, 5, 3, lever, 5, 2);
        assert!(world.check_set_block(4, 5, 3, 0).is_ok());
        // A detector rail two blocks away would be read: refused.
        let detector_rail = blocks.id_from_name("detector_rail").unwrap();
        world.set_block_with_flags(3, 5, 5, detector_rail, 0, 2);
        assert_eq!(
            world.check_set_block(4, 5, 3, 0),
            Err(Unsupported {
                block: 64,
                what: "redstone power not ported",
            })
        );
    }

    #[test]
    fn dispenses_with_unported_behaviours_wait() {
        let blocks = BlockRegistry::vanilla();
        let items = ItemRegistry::vanilla();
        let mut grid = flat(&blocks);
        let mut queue = LightQueue::default();
        let mut world = Lighting::new(&mut grid, &blocks, true, &mut queue);
        world.items = Some(&items);
        let (dispenser, dropper) = (23, 158);
        assert!(world.set_block(5, 5, 5, dispenser, 0));
        // Facing east (5), into air.
        world.set_metadata_with_notify(5, 5, 5, 5, 2);
        let b = blocks.behavior(dispenser).unwrap().clone();
        for (item, damage, special) in [
            (4, 0, false),      // cobblestone
            (262, 0, true),     // arrow
            (373, 1, false),    // a drinkable potion: the default behaviour
            (373, 16385, true), // a splash potion
            (351, 15, true),    // bone meal
            (351, 1, false),    // another dye: the default behaviour
            (46, 0, true),      // TNT
            (306, 0, true),     // an iron helmet (ItemArmor)
            (328, 0, true),     // a minecart (ItemMinecart)
            (325, 0, true),     // a bucket
        ] {
            // One stack, in slot 3: the slot the tile's random picks.
            world.dispenser_tile_mut(5, 5, 5).unwrap().contents[3] =
                Some(ItemStack::new(item, 1, damage));
            let got = b.refuse_tick(&world, 5, 5, 5);
            assert_eq!(got.is_some(), special, "item {item}:{damage} -> {got:?}");
        }
        // The pick is made on a copy: the tile's random is untouched.
        let before = world.dispenser_tile_at(5, 5, 5).unwrap().rand.clone();
        let _ = b.refuse_tick(&world, 5, 5, 5);
        assert_eq!(world.dispenser_tile_at(5, 5, 5).unwrap().rand, before);
        // An empty dispenser clicks (1001): nothing to refuse.
        world.dispenser_tile_mut(5, 5, 5).unwrap().contents = Default::default();
        assert_eq!(b.refuse_tick(&world, 5, 5, 5), None);

        // Droppers have no special behaviours, but a hopper in front waits.
        assert!(world.set_block(8, 5, 5, dropper, 0));
        world.set_metadata_with_notify(8, 5, 5, 5, 2);
        world.dispenser_tile_mut(8, 5, 5).unwrap().contents[0] = Some(ItemStack::new(262, 4, 0));
        let b = blocks.behavior(dropper).unwrap().clone();
        assert_eq!(b.refuse_tick(&world, 8, 5, 5), None);
        let hopper = blocks.id_from_name("hopper").unwrap();
        world.set_block_with_flags(9, 5, 5, hopper, 0, 2);
        assert_eq!(
            b.refuse_tick(&world, 8, 5, 5),
            Some("hopper or beacon inventory not ported")
        );
        // A dropper facing 6 (vanilla throws on Facing.offsetsXForSide[6]).
        world.set_metadata_with_notify(8, 5, 5, 6, 2);
        assert_eq!(
            b.refuse_tick(&world, 8, 5, 5),
            Some("dropper facing 6 or 7")
        );
    }
}
