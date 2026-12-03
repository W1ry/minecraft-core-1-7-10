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
    /// Item properties, if provided.
    fn items(&self) -> Option<&crate::item::ItemRegistry> {
        None
    }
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
    fn schedule_update(&mut self, x: i32, y: i32, z: i32, block: u16, delay: i32) {
        self.schedule_update_with_priority(x, y, z, block, delay, 0);
    }
    /// `scheduleBlockUpdateWithPriority(x, y, z, block, delay, priority)`.
    fn schedule_update_with_priority(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        block: u16,
        delay: i32,
        priority: i32,
    );
    /// `isBlockTickScheduledThisTick(x, y, z, block)`: an update of the
    /// block (or its powered/unpowered twin) still to run this tick. The
    /// probe takes an entry id, as vanilla's `new NextTickListEntry` does.
    fn tick_scheduled_this_tick(&mut self, x: i32, y: i32, z: i32, block: u16) -> bool;
    /// `notifyBlockOfNeighborChange(x, y, z, block)`: that block only.
    fn notify_block(&mut self, x: i32, y: i32, z: i32, block: u16);
    /// `notifyBlocksOfNeighborChange(x, y, z, block, side)`: all neighbours
    /// but the one on `side`.
    fn notify_neighbours_except(&mut self, x: i32, y: i32, z: i32, block: u16, side: i32);
    /// `notifyBlocksOfNeighborChange(x, y, z, block)`.
    fn notify_neighbours(&mut self, x: i32, y: i32, z: i32, block: u16);
    /// Why the block at a position reacting to a neighbour change would
    /// need behaviour that is not ported.
    fn check_block_reaction(&self, x: i32, y: i32, z: i32) -> Option<&'static str>;
    /// `World.rand`.
    fn rand(&mut self) -> &mut mc_core::JavaRandom;
    /// A copy of `World.rand` as it is now (to see what an update would do).
    fn rand_snapshot(&self) -> mc_core::JavaRandom;
    /// The `doFireTick` game rule.
    fn fire_tick(&self) -> bool;
    /// `getTotalWorldTime()`.
    fn total_time(&self) -> i64;
    /// The `TileEntityPiston` at a position.
    fn piston_tile(&self, x: i32, y: i32, z: i32) -> Option<crate::tile::PistonTile>;
    /// `setTileEntity` of a piston tile entity (it starts ticking).
    fn set_piston_tile(&mut self, x: i32, y: i32, z: i32, tile: crate::tile::PistonTile);
    /// `removeTileEntity`.
    fn remove_piston_tile(&mut self, x: i32, y: i32, z: i32);
    /// The `TileEntityChest` at a position.
    fn chest_tile(&self, x: i32, y: i32, z: i32) -> Option<&crate::tile::ChestTile>;
    /// Mutable access to the `TileEntityChest` at a position.
    fn chest_tile_mut(&mut self, x: i32, y: i32, z: i32) -> Option<&mut crate::tile::ChestTile>;
    /// `setTileEntity` of a chest tile entity (it starts ticking).
    fn set_chest_tile(&mut self, x: i32, y: i32, z: i32, tile: crate::tile::ChestTile);
    /// `removeTileEntity` of a chest tile entity.
    fn remove_chest_tile(&mut self, x: i32, y: i32, z: i32) -> Option<crate::tile::ChestTile>;
    /// The `TileEntityFurnace` at a position.
    fn furnace_tile(&self, x: i32, y: i32, z: i32) -> Option<&crate::tile::FurnaceTile> {
        let _ = (x, y, z);
        None
    }
    /// Mutable access to the `TileEntityFurnace` at a position.
    fn furnace_tile_mut(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<&mut crate::tile::FurnaceTile> {
        let _ = (x, y, z);
        None
    }
    /// `setTileEntity` of a furnace tile entity (it starts ticking).
    fn set_furnace_tile(&mut self, x: i32, y: i32, z: i32, tile: crate::tile::FurnaceTile) {
        let _ = (x, y, z, tile);
    }
    /// `removeTileEntity` of a furnace tile entity.
    fn remove_furnace_tile(&mut self, x: i32, y: i32, z: i32) -> Option<crate::tile::FurnaceTile> {
        let _ = (x, y, z);
        None
    }
    /// `BlockFurnace.field_149934_M`: whether `breakBlock` should keep the
    /// furnace's contents (true during `updateFurnaceBlockState`).
    fn keep_furnace_inventory(&self) -> bool {
        false
    }
    /// The `TileEntityComparator` at a position.
    fn comparator_tile(&self, x: i32, y: i32, z: i32) -> Option<&crate::tile::ComparatorTile> {
        let _ = (x, y, z);
        None
    }
    /// Mutable access to the `TileEntityComparator` at a position.
    fn comparator_tile_mut(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<&mut crate::tile::ComparatorTile> {
        let _ = (x, y, z);
        None
    }
    /// `setTileEntity` of a comparator tile entity.
    fn set_comparator_tile(&mut self, x: i32, y: i32, z: i32, tile: crate::tile::ComparatorTile) {
        let _ = (x, y, z, tile);
    }
    /// `removeTileEntity` of a comparator tile entity.
    fn remove_comparator_tile(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<crate::tile::ComparatorTile> {
        let _ = (x, y, z);
        None
    }
    /// `setTileEntity` of a daylight detector tile entity (it starts ticking).
    fn set_daylight_detector_tile(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        tile: crate::tile::DaylightDetectorTile,
    ) {
        let _ = (x, y, z, tile);
    }
    /// `removeTileEntity` of a daylight detector tile entity.
    fn remove_daylight_detector_tile(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<crate::tile::DaylightDetectorTile> {
        let _ = (x, y, z);
        None
    }
    /// The `TileEntityNote` at a position.
    fn note_tile(&self, x: i32, y: i32, z: i32) -> Option<&crate::tile::NoteTile> {
        let _ = (x, y, z);
        None
    }
    /// Mutable access to the `TileEntityNote` at a position.
    fn note_tile_mut(&mut self, x: i32, y: i32, z: i32) -> Option<&mut crate::tile::NoteTile> {
        let _ = (x, y, z);
        None
    }
    /// `setTileEntity` of a note tile entity.
    fn set_note_tile(&mut self, x: i32, y: i32, z: i32, tile: crate::tile::NoteTile) {
        let _ = (x, y, z, tile);
    }
    /// `removeTileEntity` of a note tile entity.
    fn remove_note_tile(&mut self, x: i32, y: i32, z: i32) -> Option<crate::tile::NoteTile> {
        let _ = (x, y, z);
        None
    }
    /// The `TileEntityFlowerPot` at a position.
    fn flower_pot_tile(&self, x: i32, y: i32, z: i32) -> Option<crate::tile::FlowerPotTile> {
        let _ = (x, y, z);
        None
    }
    /// `setTileEntity` of a flower pot tile entity (also replaces the one
    /// there).
    fn set_flower_pot_tile(&mut self, x: i32, y: i32, z: i32, tile: crate::tile::FlowerPotTile) {
        let _ = (x, y, z, tile);
    }
    /// `removeTileEntity` of a flower pot tile entity.
    fn remove_flower_pot_tile(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<crate::tile::FlowerPotTile> {
        let _ = (x, y, z);
        None
    }
    /// `setTileEntity` of a sign tile entity (also replaces the one there).
    fn set_sign_tile(&mut self, x: i32, y: i32, z: i32, tile: crate::tile::SignTile) {
        let _ = (x, y, z, tile);
    }
    /// `removeTileEntity` of a sign tile entity.
    fn remove_sign_tile(&mut self, x: i32, y: i32, z: i32) -> Option<crate::tile::SignTile> {
        let _ = (x, y, z);
        None
    }
    /// The `TileEntityJukebox` at a position.
    fn jukebox_tile(&self, x: i32, y: i32, z: i32) -> Option<crate::tile::JukeboxTile> {
        let _ = (x, y, z);
        None
    }
    /// `setTileEntity` of a jukebox tile entity (also replaces the one
    /// there).
    fn set_jukebox_tile(&mut self, x: i32, y: i32, z: i32, tile: crate::tile::JukeboxTile) {
        let _ = (x, y, z, tile);
    }
    /// `removeTileEntity` of a jukebox tile entity.
    fn remove_jukebox_tile(&mut self, x: i32, y: i32, z: i32) -> Option<crate::tile::JukeboxTile> {
        let _ = (x, y, z);
        None
    }
    /// The `TileEntityDispenser` (or `TileEntityDropper`) at a position.
    fn dispenser_tile(&self, x: i32, y: i32, z: i32) -> Option<&crate::tile::DispenserTile> {
        let _ = (x, y, z);
        None
    }
    /// Mutable access to the `TileEntityDispenser` at a position.
    fn dispenser_tile_mut(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<&mut crate::tile::DispenserTile> {
        let _ = (x, y, z);
        None
    }
    /// `setTileEntity` of a dispenser tile entity (also replaces the one
    /// there).
    fn set_dispenser_tile(&mut self, x: i32, y: i32, z: i32, tile: crate::tile::DispenserTile) {
        let _ = (x, y, z, tile);
    }
    /// `removeTileEntity` of a dispenser tile entity.
    fn remove_dispenser_tile(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<crate::tile::DispenserTile> {
        let _ = (x, y, z);
        None
    }
    /// `EntityPlayer.func_146102_a(TileEntityDispenser)`: opens the
    /// dispenser (or dropper) GUI.
    fn open_dispenser(&mut self, x: i32, y: i32, z: i32) {
        let _ = (x, y, z);
    }
    /// The `TileEntityHopper` at a position.
    fn hopper_tile(&self, x: i32, y: i32, z: i32) -> Option<&crate::tile::HopperTile> {
        let _ = (x, y, z);
        None
    }
    /// Mutable access to the `TileEntityHopper` at a position.
    fn hopper_tile_mut(&mut self, x: i32, y: i32, z: i32) -> Option<&mut crate::tile::HopperTile> {
        let _ = (x, y, z);
        None
    }
    /// `setTileEntity` of a hopper tile entity (also replaces the one
    /// there); it joins the ticking list.
    fn set_hopper_tile(&mut self, x: i32, y: i32, z: i32, tile: crate::tile::HopperTile) {
        let _ = (x, y, z, tile);
    }
    /// `removeTileEntity` of a hopper tile entity.
    fn remove_hopper_tile(&mut self, x: i32, y: i32, z: i32) -> Option<crate::tile::HopperTile> {
        let _ = (x, y, z);
        None
    }
    /// `EntityPlayer.func_146093_a(TileEntityHopper)`: opens the hopper GUI.
    fn open_hopper(&mut self, x: i32, y: i32, z: i32) {
        let _ = (x, y, z);
    }
    /// The furnace recipes and fuels (`TileEntityFurnace.isItemFuel`), if
    /// provided (vanilla's otherwise).
    fn furnace_recipes(&self) -> Option<&crate::crafting::FurnaceRecipes> {
        None
    }
    /// `markTileEntityChunkModified(x, y, z)`: the chunk holding a tile
    /// entity whose contents changed needs saving.
    fn mark_chunk_modified(&mut self, x: i32, y: i32, z: i32) {
        let _ = (x, y, z);
    }
    /// `markBlockForUpdate(x, y, z)`: the block (and its tile entity's
    /// description) goes to the players again.
    fn mark_block_for_update(&mut self, x: i32, y: i32, z: i32) {
        let _ = (x, y, z);
    }
    /// `addBlockEvent(x, y, z, block, id, param)`.
    fn add_block_event(&mut self, x: i32, y: i32, z: i32, block: u16, id: i32, param: i32);
    /// `EntityPlayer.displayGUIWorkbench(x, y, z)`.
    fn open_workbench(&mut self, x: i32, y: i32, z: i32) {
        let _ = (x, y, z);
    }
    /// `EntityPlayer.displayGUIChest(inv)`: `(upper, lower)`.
    fn open_chest(&mut self, upper: (i32, i32, i32), lower: Option<(i32, i32, i32)>) {
        let _ = (upper, lower);
    }
    /// `EntityPlayer.func_146101_a(TileEntityFurnace)`: opens the furnace GUI.
    fn open_furnace(&mut self, x: i32, y: i32, z: i32) {
        let _ = (x, y, z);
    }
    /// How many entities' boxes intersect `bb` (`getEntitiesWithinAABB`;
    /// `living`: only `EntityLivingBase`).
    fn entities_touching(&self, bb: &mc_core::math::AxisAlignedBB, living: bool) -> usize;
    /// `BlockRedstoneTorch.field_150112_b` for this world: recent torch
    /// toggles (x, y, z, total time), oldest first.
    fn torch_toggles(&mut self) -> &mut Vec<(i32, i32, i32, i64)>;
    /// Why `notifyBlocksOfNeighborChange(x, y, z)` would need behaviour
    /// that is not ported (`None`: it would not).
    fn check_notify(&self, x: i32, y: i32, z: i32) -> Option<&'static str>;
    /// Why a reaction spreading within `r` of a position would need
    /// behaviour that is not ported, leaving out the reactions of block
    /// `skip` (which the caller checks itself).
    fn check_area_except(&self, x: i32, y: i32, z: i32, r: i32, skip: u16) -> Option<&'static str>;
    /// `difficultySetting.getDifficultyId()`.
    fn difficulty(&self) -> i32;
    /// `isBlockHighHumidity(x, y, z)`: the biome's rainfall is above 0.85
    /// (`None` where the biome is not generated yet or not loaded).
    fn high_humidity(&self, x: i32, z: i32) -> Option<bool>;
    /// `playSoundEffect(x, y, z, name, volume, pitch)`.
    fn play_sound(&mut self, name: &'static str, x: f64, y: f64, z: f64, volume: f32, pitch: f32);
    /// `!provider.hasNoSky`.
    fn has_sky(&self) -> bool;
    /// `provider.isHellWorld` (only the overworld exists: `false`).
    fn is_hell_world(&self) -> bool {
        false
    }
    /// `provider instanceof WorldProviderEnd` (no sky and not the Nether).
    fn is_end(&self) -> bool {
        !self.has_sky() && !self.is_hell_world()
    }
    /// `checkChunksExist(x1, y1, z1, x2, y2, z2)`.
    fn chunks_exist(&self, x1: i32, y1: i32, z1: i32, x2: i32, y2: i32, z2: i32) -> bool;
    /// Spawns `stack` as an item entity at a position (`new EntityItem`,
    /// pickup delay 10, `spawnEntityInWorld`).
    fn drop_item(&mut self, x: f64, y: f64, z: f64, stack: crate::item::ItemStack);
    /// `spawnEntityInWorld(new EntityItem(world, x, y, z, stack))`: its
    /// default random motion and no pickup delay.
    fn spawn_item(&mut self, x: f64, y: f64, z: f64, stack: crate::item::ItemStack);
    /// Spawns `stack` as an item entity with explicit `motion` and
    /// `delayBeforeCanPickup = 0` (`BlockChest.breakBlock`).
    fn drop_item_with_motion(
        &mut self,
        x: f64,
        y: f64,
        z: f64,
        motion: (f64, f64, f64),
        stack: crate::item::ItemStack,
    ) {
        let _ = motion;
        self.drop_item(x, y, z, stack);
    }
    /// The `doTileDrops` game rule.
    fn tile_drops(&self) -> bool;
    /// `playAuxSFXAtEntity(player, id, x, y, z, data)` (`by_player`: the
    /// acting player, who is not sent it; otherwise `null`).
    fn play_aux_sfx(&mut self, by_player: bool, effect_id: i32, x: i32, y: i32, z: i32, data: i32);
    /// `spawnEntityInWorld(new EntityFallingBlock(world, x, y, z, block,
    /// metadata))`.
    fn spawn_falling_block(&mut self, x: f64, y: f64, z: f64, block: u16, metadata: i32);

    /// `Block.dropXpOnBlockBreak(x, y, z, amount)`: experience orbs in the
    /// middle of the block (whatever `doTileDrops` says).
    fn drop_xp(&mut self, x: i32, y: i32, z: i32, amount: i32);
    /// Why `setBlock(x, y, z, block, 3)` would need behaviour that is not
    /// ported (`None`: it would not).
    fn check_edit(&self, x: i32, y: i32, z: i32, block: u16) -> Option<&'static str>;
    /// Why `notifyBlocksOfNeighborChange(x, y, z)` would need behaviour
    /// that is not ported, leaving out neighbours of block `skip` (`None`:
    /// it would not).
    fn check_reactions(&self, x: i32, y: i32, z: i32, skip: u16) -> Option<&'static str>;
    /// `getFullBlockLightValue(x, y, z)`.
    fn full_block_light(&self, x: i32, y: i32, z: i32) -> i32;
    /// `getBlockLightValue(x, y, z)` (with the time of day).
    fn block_light(&self, x: i32, y: i32, z: i32) -> i32;
    /// `getSavedLightValue(Block, x, y, z)`.
    fn saved_block_light(&self, x: i32, y: i32, z: i32) -> i32;
    /// `getSavedLightValue(Sky, x, y, z)`.
    fn saved_sky_light(&self, x: i32, y: i32, z: i32) -> i32 {
        let _ = (x, y, z);
        0
    }
    /// `World.skylightSubtracted`.
    fn skylight_subtracted(&self) -> i32 {
        0
    }
    /// `World.getCelestialAngleRadians(1.0)`.
    fn celestial_angle_radians(&self) -> f32 {
        0.0
    }
}

/// The entity placing a block (`EntityLivingBase` in `onBlockPlacedBy`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placer {
    /// `rotationYaw`.
    pub yaw: f32,
    /// `rotationPitch`.
    pub pitch: f32,
    /// `posX`, `posY`, `posZ` (feet; `yOffset` is 0 for players).
    pub pos: (f64, f64, f64),
}

/// The player that right-clicks or hits a block: where it looks, its
/// current stack (which the block may use up: `None` once gone), its mode
/// and its food.
#[derive(Debug)]
pub struct ActingPlayer<'a> {
    /// Where the player stands and looks.
    pub look: Placer,
    /// `inventory.getCurrentItem()`.
    pub held: &'a mut Option<crate::item::ItemStack>,
    /// `capabilities.isCreativeMode`.
    pub creative: bool,
    /// `capabilities.disableDamage`.
    pub invulnerable: bool,
    /// `getFoodStats()`.
    pub food: &'a mut crate::living::FoodStats,
    /// `inventory`, for what the block gives the player
    /// (`addItemStackToInventory`). Its current slot still holds the stack
    /// as it was before the click: [`Self::held`] is what goes back there.
    pub inventory: &'a mut crate::inventory::PlayerInventory,
}

impl ActingPlayer<'_> {
    /// `EntityPlayer.canEat(false)`: hungry and not invulnerable.
    #[must_use]
    pub fn can_eat(&self) -> bool {
        self.food.level < 20 && !self.invulnerable
    }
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

/// `World.isBlockNormalCubeDefault(x, y, z, default)`: an opaque full
/// cube, or `default` where no chunk is loaded.
pub fn normal_cube_default(w: &dyn BlockWorld, x: i32, y: i32, z: i32, default: bool) -> bool {
    if !(-30_000_000..30_000_000).contains(&x) || !(-30_000_000..30_000_000).contains(&z) {
        return default;
    }
    if !w.chunks_exist(x, 0, z, x, 0, z) {
        return default;
    }
    w.blocks()
        .def(w.block(x, y, z))
        .is_some_and(|d| d.material.opaque && d.info.render_as_normal)
}

/// `Block.isNormalCube()` of the block at a position.
fn is_normal_cube(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
    w.blocks().fast(w.block(x, y, z)).is_normal_cube
}

/// `Item.getItemFromBlock(block)`: the block's own item form, if any.
#[must_use]
pub fn item_from_block(blocks: &BlockRegistry, id: u16) -> Option<u16> {
    blocks
        .def(id)
        .filter(|d| d.info.item_class.is_some())
        .map(|_| id)
}

/// `Block.dropBlockAsItem(world, x, y, z, metadata, fortune)` of block
/// `id` (`dropBlockAsItemWithChance` with chance 1): `quantityDropped`
/// stacks of `getItemDropped` with `damageDropped`. Air drops nothing.
pub fn drop_block_as_item(
    w: &mut dyn BlockWorld,
    id: u16,
    x: i32,
    y: i32,
    z: i32,
    metadata: u8,
    fortune: i32,
) {
    if w.blocks().fast(id).is_air {
        return;
    }
    let behavior = w.blocks().behavior(id).cloned();
    if behavior
        .as_ref()
        .is_some_and(|b| b.drop_as_item(id, w, x, y, z, metadata, fortune))
    {
        return;
    }
    drop_items_default(w, id, behavior.as_deref(), x, y, z, metadata, fortune);
}

/// `Block.dropBlockAsItemWithChance` with chance 1: `quantityDropped`
/// stacks of `getItemDropped` with `damageDropped`, through the block's
/// own hooks.
#[allow(clippy::too_many_arguments)]
fn drop_items_default(
    w: &mut dyn BlockWorld,
    id: u16,
    behavior: Option<&dyn BlockBehavior>,
    x: i32,
    y: i32,
    z: i32,
    metadata: u8,
    fortune: i32,
) {
    let count = behavior
        .as_ref()
        .map_or(1, |b| b.quantity_dropped(w, metadata, fortune));
    for _ in 0..count {
        // rand.nextFloat() <= chance, always true for chance 1.
        let _ = w.rand().next_float();
        let item = match behavior {
            Some(b) => b.item_dropped(id, w, metadata, fortune),
            None => item_from_block(w.blocks(), id),
        };
        if let Some(item) = item {
            let damage = behavior.map_or(0, |b| b.damage_dropped(metadata));
            drop_stack(w, x, y, z, crate::item::ItemStack::new(item, 1, damage));
        }
    }
}

/// `Block.dropBlockAsItem(world, x, y, z, stack)`: a random spot in the
/// middle 0.7 of the block, when `doTileDrops` is on.
pub fn drop_stack(w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, stack: crate::item::ItemStack) {
    if !w.tile_drops() {
        return;
    }
    let f = 0.7_f32;
    let margin = f64::from(1.0 - f) * 0.5;
    let dx = f64::from(w.rand().next_float() * f) + margin;
    let dy = f64::from(w.rand().next_float() * f) + margin;
    let dz = f64::from(w.rand().next_float() * f) + margin;
    w.drop_item(
        f64::from(x) + dx,
        f64::from(y) + dy,
        f64::from(z) + dz,
        stack,
    );
}

/// The `harvestBlock` of leaves, tall grass, dead bushes and vines: with
/// shears the player gets `stack` (no exhaustion), else the plain harvest.
#[allow(clippy::too_many_arguments)]
fn harvest_with_shears(
    w: &mut dyn BlockWorld,
    own: u16,
    x: i32,
    y: i32,
    z: i32,
    metadata: u8,
    h: &mut crate::dig::Harvest<'_>,
    stack: Option<crate::item::ItemStack>,
) {
    if h.holding("shears") {
        if let Some(stack) = stack {
            drop_stack(w, x, y, z, stack);
        }
    } else {
        crate::dig::default_harvest(w, own, x, y, z, metadata, h);
    }
}

/// `setBlockToAir(x, y, z)`.
fn set_block_to_air(w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
    w.set_block_with_flags(x, y, z, 0, 0, 3);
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

    /// `canPlaceBlockOnSide(side)` (by default `canPlaceBlockAt`).
    fn can_place_block_on_side(
        &self,
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        side: i32,
    ) -> bool {
        let _ = side;
        self.can_place_block_at(w, x, y, z)
    }

    /// `onBlockPlaced(side, hitX, hitY, hitZ, metadata)`: the metadata to
    /// place with.
    fn on_block_placed(&self, side: i32, hit: (f32, f32, f32), metadata: i32) -> i32 {
        let _ = (side, hit);
        metadata
    }

    /// `onBlockPlaced` for classes that look at the world around the spot
    /// (by default [`Self::on_block_placed`]).
    #[allow(clippy::too_many_arguments)]
    fn on_block_placed_in(
        &self,
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        side: i32,
        hit: (f32, f32, f32),
        metadata: i32,
    ) -> i32 {
        let _ = (w, x, y, z);
        self.on_block_placed(side, hit, metadata)
    }

    /// `quantityDroppedWithBonus(fortune, rand)` (`quantityDropped`).
    fn quantity_dropped(&self, w: &mut dyn BlockWorld, metadata: u8, fortune: i32) -> i32 {
        let _ = (w, metadata, fortune);
        1
    }

    /// `getItemDropped(metadata, rand, fortune)` of block `own`.
    fn item_dropped(
        &self,
        own: u16,
        w: &mut dyn BlockWorld,
        metadata: u8,
        fortune: i32,
    ) -> Option<u16> {
        let _ = (metadata, fortune);
        item_from_block(w.blocks(), own)
    }

    /// `dropBlockAsItemWithChance` for classes that replace it: whether this
    /// did the dropping (otherwise the quantity / item / damage hooks do).
    #[allow(clippy::too_many_arguments)]
    fn drop_as_item(
        &self,
        own: u16,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        metadata: u8,
        fortune: i32,
    ) -> bool {
        let _ = (own, w, x, y, z, metadata, fortune);
        false
    }

    /// `damageDropped(metadata)`.
    fn damage_dropped(&self, metadata: u8) -> i32 {
        let _ = metadata;
        0
    }

    /// `onBlockPlacedBy(placer)`, after the block was set.
    fn on_block_placed_by(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, placer: Placer) {
        let _ = (w, x, y, z, placer);
    }

    /// `onBlockPlacedBy` with the item stack's custom display name, if any.
    fn on_block_placed_by_stack(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        placer: Placer,
        display_name: Option<&str>,
    ) {
        let _ = display_name;
        self.on_block_placed_by(w, x, y, z, placer);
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

    /// `onBlockActivated` by a player looking along `player` (by default
    /// [`Self::on_block_activated`]).
    fn on_block_activated_by(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        player: Placer,
    ) -> bool {
        let _ = player;
        self.on_block_activated(w, x, y, z)
    }

    /// `onBlockActivated` by a player with its stack, mode and food. By
    /// default [`Self::on_block_activated_by`].
    fn on_block_activated_holding(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        player: &mut ActingPlayer<'_>,
    ) -> bool {
        self.on_block_activated_by(w, x, y, z, player.look)
    }

    /// `onBlockClicked` by a player with its stack, mode and food. By
    /// default [`Self::on_block_clicked`].
    fn on_block_clicked_by(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        player: &mut ActingPlayer<'_>,
    ) {
        let _ = player;
        self.on_block_clicked(w, x, y, z);
    }

    /// `onBlockHarvested(metadata, player)` before a player removes it.
    fn on_block_harvested(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        metadata: u8,
        creative: bool,
    ) {
        let _ = (w, x, y, z, metadata, creative);
    }

    /// `onBlockHarvested(metadata, player)` with tool information (`shears`).
    #[allow(clippy::too_many_arguments)]
    fn on_block_harvested_with_shears(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        metadata: u8,
        creative: bool,
        shears: bool,
    ) {
        let _ = shears;
        self.on_block_harvested(w, x, y, z, metadata, creative);
    }

    /// `onPostBlockPlaced(x, y, z, metadata)`, after `onBlockPlacedBy`.
    fn on_post_block_placed(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, metadata: u8) {
        let _ = (w, x, y, z, metadata);
    }

    /// `onEntityWalking(x, y, z, entity)`.
    fn on_entity_walking(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let _ = (w, x, y, z);
    }

    /// `getComparatorInputOverride(x, y, z, side)`.
    fn comparator_input_override(
        &self,
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        side: i32,
    ) -> i32 {
        let _ = (w, x, y, z, side);
        0
    }

    /// Why this block's scheduled update cannot run here yet (`None` = it
    /// can), checked before [`Self::update_tick`].
    fn refuse_tick(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        let _ = (w, x, y, z);
        None
    }

    /// Why this block's reaction to a neighbour change cannot run here yet
    /// (`None` = it can), for reactions that depend on parts of the world
    /// that are not ported (redstone power).
    fn refuse_reaction(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        let _ = (w, x, y, z);
        None
    }

    /// Why this block's `breakBlock` (it is being replaced) cannot run
    /// here yet (`None` = it can).
    fn refuse_break(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        let _ = (w, x, y, z);
        None
    }

    /// Why this block's `onBlockActivated` cannot run here yet.
    fn refuse_activate(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        let _ = (w, x, y, z);
        None
    }

    /// Why this block's `onBlockClicked` cannot run here yet.
    fn refuse_click(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        let _ = (w, x, y, z);
        None
    }

    /// `onBlockDestroyedByPlayer(metadata)`, after a player removed it.
    fn on_block_destroyed_by_player(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        metadata: u8,
    ) {
        let _ = (w, x, y, z, metadata);
    }

    /// `harvestBlock(player, x, y, z, metadata)`: what a survival player who
    /// may harvest the block gets once it is gone (`Block.harvestBlock`:
    /// exhaustion, then silk touch or the fortune drops).
    #[allow(clippy::too_many_arguments)]
    fn harvest_block(
        &self,
        own: u16,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        metadata: u8,
        h: &mut crate::dig::Harvest<'_>,
    ) {
        crate::dig::default_harvest(w, own, x, y, z, metadata, h);
    }

    /// The block [`Self::harvest_block`] puts at the spot, for the checks
    /// made before a harvest (`None`: it stays air).
    fn harvest_leaves(
        &self,
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        h: &crate::dig::Harvest<'_>,
    ) -> Option<u16> {
        let _ = (w, x, y, z, h);
        None
    }

    /// `onFallenUpon` by a player landing on the block.
    fn on_fallen_upon(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, fall_distance: f32) {
        let _ = (w, x, y, z, fall_distance);
    }

    /// `onBlockClicked`: a player started hitting the block.
    fn on_block_clicked(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let _ = (w, x, y, z);
    }

    /// `onEntityCollidedWithBlock` for an entity that is not an arrow.
    fn on_entity_collided(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let _ = (w, x, y, z);
    }

    /// `onBlockEventReceived(id, param)`: whether clients are sent it.
    fn on_block_event(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        id: i32,
        param: i32,
    ) -> bool {
        let _ = (w, x, y, z, id, param);
        false
    }

    /// Why this block's event cannot run here yet (`None` = it can).
    fn refuse_block_event(
        &self,
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        id: i32,
        param: i32,
    ) -> Option<&'static str> {
        let _ = (w, x, y, z, id, param);
        None
    }

    /// `isProvidingWeakPower(x, y, z, side)`.
    fn weak_power(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32, side: i32) -> i32 {
        let _ = (w, x, y, z, side);
        0
    }

    /// `isProvidingStrongPower(x, y, z, side)`.
    fn strong_power(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32, side: i32) -> i32 {
        let _ = (w, x, y, z, side);
        0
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

    /// The block's own `Random` (a field of the Java block instance, such as
    /// `BlockDispenser.field_149942_b`), for the classes that have one.
    fn own_random(&self) -> Option<std::sync::MutexGuard<'_, mc_core::JavaRandom>> {
        None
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

/// `BlockPistonBase.determineOrientation`: up or down when the placer is
/// within two blocks horizontally (by its eye height `1.82` above its feet,
/// `yOffset` 0), otherwise the horizontal facing towards it.
fn determine_orientation(x: i32, y: i32, z: i32, placer: Placer) -> i32 {
    let (px, py, pz) = placer.pos;
    if (px as f32 - x as f32).abs() < 2.0 && (pz as f32 - z as f32).abs() < 2.0 {
        let eye = py + 1.82;
        if eye - f64::from(y) > 2.0 {
            return 1;
        }
        if f64::from(y) - eye > 0.0 {
            return 0;
        }
    }
    match mc_core::math::floor_double(f64::from(placer.yaw * 4.0 / 360.0) + 0.5) & 3 {
        0 => 2,
        1 => 5,
        2 => 3,
        _ => 4,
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

/// `BlockOldLeaf` / `BlockNewLeaf`: flagged leaves (bit 8, not placed by a
/// player: bit 4) decay when no log is within four steps through leaves,
/// dropping a sapling now and then (and an apple from oak and dark oak).
#[derive(Debug)]
struct Leaves {
    /// `BlockNewLeaf` (acacia, dark oak).
    new: bool,
    /// `field_150128_a`: the distance grid, shared by every decay check of
    /// this block (a check near unloaded chunks reads what the last one
    /// left).
    grid: std::sync::Mutex<Vec<i32>>,
}

impl Leaves {
    fn new(new: bool) -> Self {
        Self {
            new,
            grid: std::sync::Mutex::new(vec![0; 32 * 32 * 32]),
        }
    }

    /// `func_150123_b`: one in this many leaves drops a sapling.
    fn sapling_chance(&self, meta: u8) -> i32 {
        if !self.new && meta & 3 == 3 { 40 } else { 20 }
    }
}

impl BlockBehavior for Leaves {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "breakBlock"
                | "updateTick"
                | "quantityDropped"
                | "getItemDropped"
                | "dropBlockAsItemWithChance"
                | "damageDropped"
                | "harvestBlock"
        )
    }

    fn harvest_block(
        &self,
        own: u16,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        metadata: u8,
        h: &mut crate::dig::Harvest<'_>,
    ) {
        let stack = item_from_block(w.blocks(), own)
            .map(|i| crate::item::ItemStack::new(i, 1, i32::from(metadata & 3)));
        harvest_with_shears(w, own, x, y, z, metadata, h, stack);
    }

    fn reach(&self) -> i32 {
        1
    }

    fn break_block(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, _metadata: u8) {
        flag_leaves(w, x, y, z, 1, false);
    }

    fn update_tick(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let meta = w.metadata(x, y, z);
        if meta & 8 == 0 || meta & 4 != 0 {
            return;
        }
        const R: i32 = 4;
        const SIZE: i32 = 32;
        const HALF: i32 = 16;
        let idx = |dx: i32, dy: i32, dz: i32| {
            ((dx + HALF) * SIZE * SIZE + (dy + HALF) * SIZE + dz + HALF) as usize
        };
        let mut grid = self
            .grid
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if w.chunks_exist(
            x - R - 1,
            y - R - 1,
            z - R - 1,
            x + R + 1,
            y + R + 1,
            z + R + 1,
        ) {
            let log = w.blocks().id_from_name("log");
            let log2 = w.blocks().id_from_name("log2");
            for dx in -R..=R {
                for dy in -R..=R {
                    for dz in -R..=R {
                        let id = w.block(x + dx, y + dy, z + dz);
                        grid[idx(dx, dy, dz)] = if Some(id) == log || Some(id) == log2 {
                            0
                        } else if w
                            .blocks()
                            .def(id)
                            .is_some_and(|d| d.material.name == "leaves")
                        {
                            -2
                        } else {
                            -1
                        };
                    }
                }
            }
            for step in 1..=4 {
                for dx in -R..=R {
                    for dy in -R..=R {
                        for dz in -R..=R {
                            if grid[idx(dx, dy, dz)] != step - 1 {
                                continue;
                            }
                            for (ax, ay, az) in [
                                (-1, 0, 0),
                                (1, 0, 0),
                                (0, -1, 0),
                                (0, 1, 0),
                                (0, 0, -1),
                                (0, 0, 1),
                            ] {
                                let i = idx(dx + ax, dy + ay, dz + az);
                                if grid[i] == -2 {
                                    grid[i] = step;
                                }
                            }
                        }
                    }
                }
            }
        }
        let centre = grid[idx(0, 0, 0)];
        drop(grid);
        if centre >= 0 {
            w.set_metadata_with_notify(x, y, z, i32::from(meta & !8), 4);
        } else {
            // removeLeaves.
            let (id, meta) = (w.block(x, y, z), w.metadata(x, y, z));
            drop_block_as_item(w, id, x, y, z, meta, 0);
            set_block_to_air(w, x, y, z);
        }
    }

    fn drop_as_item(
        &self,
        own: u16,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        meta: u8,
        fortune: i32,
    ) -> bool {
        let mut chance = self.sapling_chance(meta);
        if fortune > 0 {
            chance = (chance - (2 << fortune)).max(10);
        }
        if w.rand().next_int_bounded(chance) == 0
            && let Some(sapling) = self.item_dropped(own, w, meta, fortune)
        {
            let damage = self.damage_dropped(meta);
            drop_stack(w, x, y, z, crate::item::ItemStack::new(sapling, 1, damage));
        }
        let mut apple = 200;
        if fortune > 0 {
            apple = (apple - (10 << fortune)).max(40);
        }
        // func_150124_c: oak (old 0) and dark oak (new 1) leaves.
        let apple_kind = if self.new { 1 } else { 0 };
        if meta & 3 == apple_kind && w.rand().next_int_bounded(apple) == 0 {
            drop_stack(w, x, y, z, crate::item::ItemStack::new(260, 1, 0));
        }
        true
    }

    fn quantity_dropped(&self, w: &mut dyn BlockWorld, _metadata: u8, _fortune: i32) -> i32 {
        i32::from(w.rand().next_int_bounded(20) == 0)
    }

    fn item_dropped(
        &self,
        _own: u16,
        w: &mut dyn BlockWorld,
        _metadata: u8,
        _fortune: i32,
    ) -> Option<u16> {
        w.blocks().id_from_name("sapling")
    }

    fn damage_dropped(&self, metadata: u8) -> i32 {
        i32::from(metadata & 3) + if self.new { 4 } else { 0 }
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
/// `BlockTorch` (the plain torch): stands on a solid top, a fence, glass or
/// a wall, or hangs on the side of a normal cube; drops when that support
/// goes.
#[derive(Debug)]
struct Torch {
    id: u16,
}

impl Torch {
    /// `canPlaceTorchOn`.
    fn can_place_on(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        if has_solid_top_surface(w, x, y, z) {
            return true;
        }
        let id = Some(w.block(x, y, z));
        ["fence", "nether_brick_fence", "glass", "cobblestone_wall"]
            .iter()
            .any(|n| w.blocks().id_from_name(n) == id)
    }

    /// `dropTorchIfCantStay`: false (and the torch dropped) without support.
    fn drop_if_cant_stay(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        if self.can_place_block_at(w, x, y, z) {
            return true;
        }
        if w.block(x, y, z) == self.id {
            let meta = w.metadata(x, y, z);
            drop_block_as_item(w, self.id, x, y, z, meta, 0);
            set_block_to_air(w, x, y, z);
        }
        false
    }
}

impl BlockBehavior for Torch {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "updateTick"
                | "onNeighborBlockChange"
                | "onBlockAdded"
                | "canPlaceBlockAt"
                | "onBlockPlaced"
                | "getCollisionBoundingBoxFromPool"
        )
    }

    fn reach(&self) -> i32 {
        1
    }

    fn can_place_block_at(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        normal_cube_default(w, x - 1, y, z, true)
            || normal_cube_default(w, x + 1, y, z, true)
            || normal_cube_default(w, x, y, z - 1, true)
            || normal_cube_default(w, x, y, z + 1, true)
            || Self::can_place_on(w, x, y - 1, z)
    }

    fn on_block_placed_in(
        &self,
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        side: i32,
        _hit: (f32, f32, f32),
        metadata: i32,
    ) -> i32 {
        let mut meta = metadata;
        if side == 1 && Self::can_place_on(w, x, y - 1, z) {
            meta = 5;
        }
        if side == 2 && normal_cube_default(w, x, y, z + 1, true) {
            meta = 4;
        }
        if side == 3 && normal_cube_default(w, x, y, z - 1, true) {
            meta = 3;
        }
        if side == 4 && normal_cube_default(w, x + 1, y, z, true) {
            meta = 2;
        }
        if side == 5 && normal_cube_default(w, x - 1, y, z, true) {
            meta = 1;
        }
        meta
    }

    fn update_tick(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        if w.metadata(x, y, z) == 0 {
            self.on_block_added(w, x, y, z);
        }
    }

    fn on_block_added(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        if w.metadata(x, y, z) == 0 {
            let meta = if normal_cube_default(w, x - 1, y, z, true) {
                1
            } else if normal_cube_default(w, x + 1, y, z, true) {
                2
            } else if normal_cube_default(w, x, y, z - 1, true) {
                3
            } else if normal_cube_default(w, x, y, z + 1, true) {
                4
            } else if Self::can_place_on(w, x, y - 1, z) {
                5
            } else {
                0
            };
            if meta != 0 {
                w.set_metadata_with_notify(x, y, z, meta, 2);
            }
        }
        self.drop_if_cant_stay(w, x, y, z);
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        self.neighbour_check(w, x, y, z);
    }
}

impl Torch {
    /// `func_150108_b`: drops the torch whose block went; whether it did.
    fn neighbour_check(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        if !self.drop_if_cant_stay(w, x, y, z) {
            return true;
        }
        let meta = w.metadata(x, y, z);
        let lost = (meta == 1 && !normal_cube_default(w, x - 1, y, z, true))
            || (meta == 2 && !normal_cube_default(w, x + 1, y, z, true))
            || (meta == 3 && !normal_cube_default(w, x, y, z - 1, true))
            || (meta == 4 && !normal_cube_default(w, x, y, z + 1, true))
            || (meta == 5 && !Self::can_place_on(w, x, y - 1, z));
        if lost {
            drop_block_as_item(w, self.id, x, y, z, meta, 0);
            set_block_to_air(w, x, y, z);
        }
        lost
    }
}

/// `BlockLadder`: hangs on the side of a normal cube.
#[derive(Debug)]
struct Ladder {
    id: u16,
}

impl BlockBehavior for Ladder {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "onNeighborBlockChange"
                | "quantityDropped"
                | "canPlaceBlockAt"
                | "onBlockPlaced"
                | "getCollisionBoundingBoxFromPool"
                | "setBlockBoundsBasedOnState"
        )
    }

    fn reach(&self) -> i32 {
        1
    }

    fn can_place_block_at(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        is_normal_cube(w, x - 1, y, z)
            || is_normal_cube(w, x + 1, y, z)
            || is_normal_cube(w, x, y, z - 1)
            || is_normal_cube(w, x, y, z + 1)
    }

    fn on_block_placed_in(
        &self,
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        side: i32,
        _hit: (f32, f32, f32),
        metadata: i32,
    ) -> i32 {
        let mut meta = metadata;
        if (metadata == 0 || side == 2) && is_normal_cube(w, x, y, z + 1) {
            meta = 2;
        }
        if (meta == 0 || side == 3) && is_normal_cube(w, x, y, z - 1) {
            meta = 3;
        }
        if (meta == 0 || side == 4) && is_normal_cube(w, x + 1, y, z) {
            meta = 4;
        }
        if (meta == 0 || side == 5) && is_normal_cube(w, x - 1, y, z) {
            meta = 5;
        }
        meta
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        let meta = w.metadata(x, y, z);
        let held = (meta == 2 && is_normal_cube(w, x, y, z + 1))
            || (meta == 3 && is_normal_cube(w, x, y, z - 1))
            || (meta == 4 && is_normal_cube(w, x + 1, y, z))
            || (meta == 5 && is_normal_cube(w, x - 1, y, z));
        if !held {
            drop_block_as_item(w, self.id, x, y, z, meta, 0);
            set_block_to_air(w, x, y, z);
        }
    }

    fn quantity_dropped(&self, _w: &mut dyn BlockWorld, _metadata: u8, _fortune: i32) -> i32 {
        1
    }
}

/// `BlockDoor`: two halves (bit 8 marks the upper one; the lower one holds
/// the facing (0..3) and open (4) bits, the upper one the hinge bit 1).
///
/// A door also opens and closes with redstone power
/// (`isBlockIndirectlyGettingPowered`). Redstone is not ported, so a door
/// with a power source within three blocks refuses to react
/// ([`BlockBehavior::refuse_reaction`]); without one it is unpowered.
#[derive(Debug)]
struct Door {
    id: u16,
    iron: bool,
    item: Option<u16>,
}

impl Door {
    /// `func_150014_a(world, x, y, z, open)`: opens or closes (the lower
    /// half stores it) with the door sound for everyone.
    fn set_open(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, open: bool) {
        let full = full_door_metadata(w, x, y, z);
        if (full & 4 != 0) == open {
            return;
        }
        let meta = (full & 7) ^ 4;
        if full & 8 == 0 {
            w.set_metadata_with_notify(x, y, z, meta, 2);
        } else {
            w.set_metadata_with_notify(x, y - 1, z, meta, 2);
        }
        w.play_aux_sfx(false, 1003, x, y, z, 0);
    }
}

/// `BlockDoor.getFullMetadata`: the lower half's bits, 8 for the upper
/// half, 16 for the hinge.
fn full_door_metadata(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> i32 {
    let meta = i32::from(w.metadata(x, y, z));
    let upper = meta & 8 != 0;
    let (lower, top) = if upper {
        (i32::from(w.metadata(x, y - 1, z)), meta)
    } else {
        (meta, i32::from(w.metadata(x, y + 1, z)))
    };
    (lower & 7) | if upper { 8 } else { 0 } | if top & 1 != 0 { 16 } else { 0 }
}

impl BlockBehavior for Door {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "onNeighborBlockChange"
                | "getItemDropped"
                | "canPlaceBlockAt"
                | "onBlockActivated"
                | "onBlockClicked"
                | "getCollisionBoundingBoxFromPool"
                | "setBlockBoundsBasedOnState"
                | "onBlockHarvested"
        )
    }

    fn reach(&self) -> i32 {
        2
    }

    /// The door reads the power around both halves.
    fn refuse_reaction(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        let lower = if w.metadata(x, y, z) & 8 != 0 {
            y - 1
        } else {
            y
        };
        unported_power_near(w, x, lower, z, 2)
            .or_else(|| unported_power_near(w, x, lower + 1, z, 2))
    }

    fn can_place_block_at(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        y < 255
            && has_solid_top_surface(w, x, y - 1, z)
            && default_can_place(w, x, y, z)
            && default_can_place(w, x, y + 1, z)
    }

    fn on_block_activated(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        if self.iron {
            return true;
        }
        let full = full_door_metadata(w, x, y, z);
        let meta = (full & 7) ^ 4;
        if full & 8 == 0 {
            w.set_metadata_with_notify(x, y, z, meta, 2);
        } else {
            w.set_metadata_with_notify(x, y - 1, z, meta, 2);
        }
        w.play_aux_sfx(true, 1003, x, y, z, 0);
        true
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        neighbor: u16,
    ) {
        let meta = w.metadata(x, y, z);
        if meta & 8 == 0 {
            let mut broken = false;
            if w.block(x, y + 1, z) != self.id {
                set_block_to_air(w, x, y, z);
                broken = true;
            }
            if !has_solid_top_surface(w, x, y - 1, z) {
                set_block_to_air(w, x, y, z);
                broken = true;
                if w.block(x, y + 1, z) == self.id {
                    set_block_to_air(w, x, y + 1, z);
                }
            }
            if broken {
                drop_block_as_item(w, self.id, x, y, z, meta, 0);
            } else {
                let powered = indirectly_powered(w, x, y, z) || indirectly_powered(w, x, y + 1, z);
                let neighbor_powers = w
                    .blocks()
                    .def(neighbor)
                    .is_some_and(|d| d.info.can_provide_power);
                if (powered || neighbor_powers) && neighbor != self.id {
                    self.set_open(w, x, y, z, powered);
                }
            }
        } else {
            if w.block(x, y - 1, z) != self.id {
                set_block_to_air(w, x, y, z);
            }
            if neighbor != self.id {
                self.on_neighbor_block_change(w, x, y - 1, z, neighbor);
            }
        }
    }

    fn item_dropped(
        &self,
        _own: u16,
        _w: &mut dyn BlockWorld,
        metadata: u8,
        _fortune: i32,
    ) -> Option<u16> {
        if metadata & 8 != 0 { None } else { self.item }
    }

    fn on_block_harvested(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        metadata: u8,
        creative: bool,
    ) {
        if creative && metadata & 8 != 0 && w.block(x, y - 1, z) == self.id {
            set_block_to_air(w, x, y - 1, z);
        }
    }
}

/// `BlockFalling.canFallBelow`: air, fire, water or lava.
pub fn can_fall_below(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
    let id = w.block(x, y, z);
    if w.blocks().id_from_name("fire") == Some(id) {
        return true;
    }
    w.blocks()
        .def(id)
        .is_none_or(|d| matches!(d.material.name, "air" | "water" | "lava"))
}

/// `BlockFalling` (`BlockSand`, `BlockGravel`): falls as an entity when
/// nothing holds it.
#[derive(Debug)]
struct Falling {
    id: u16,
    /// `BlockSand.damageDropped`: the variant.
    sand: bool,
    /// `BlockGravel.getItemDropped`: sometimes flint.
    gravel: bool,
}

impl Falling {
    /// Where the block comes to rest: the lowest spot it can fall into.
    fn landing(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> i32 {
        let mut y = y;
        while can_fall_below(w, x, y - 1, z) && y > 0 {
            y -= 1;
        }
        y
    }
}

impl BlockBehavior for Falling {
    fn ports(&self, hook: &str) -> bool {
        match hook {
            "updateTick" | "onNeighborBlockChange" | "onBlockAdded" | "tickRate" => true,
            "damageDropped" => self.sand,
            "getItemDropped" => self.gravel,
            _ => false,
        }
    }

    fn tick_rate(&self, _w: &dyn BlockWorld) -> i32 {
        2
    }

    fn on_block_added(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        w.schedule_update(x, y, z, self.id, 2);
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        w.schedule_update(x, y, z, self.id, 2);
    }

    /// The fall removes the block and places it lower down: both edits must
    /// be ported.
    fn refuse_tick(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        if !(can_fall_below(w, x, y - 1, z) && y >= 0) {
            return None;
        }
        if let Some(what) = w.check_edit(x, y, z, 0) {
            return Some(what);
        }
        let land = Self::landing(w, x, y - 1, z);
        if land > 0 {
            return w.check_edit(x, land, z, self.id);
        }
        None
    }

    fn update_tick(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        // func_149830_m (fallInstantly is only set by world generation).
        if !(can_fall_below(w, x, y - 1, z) && y >= 0) {
            return;
        }
        if w.chunks_exist(x - 32, y - 32, z - 32, x + 32, y + 32, z + 32) {
            let meta = i32::from(w.metadata(x, y, z));
            w.spawn_falling_block(
                f64::from(x as f32 + 0.5),
                f64::from(y as f32 + 0.5),
                f64::from(z as f32 + 0.5),
                self.id,
                meta,
            );
        } else {
            set_block_to_air(w, x, y, z);
            let land = Self::landing(w, x, y, z);
            if land > 0 {
                w.set_block_with_flags(x, land, z, self.id, 0, 3);
            }
        }
    }

    fn item_dropped(
        &self,
        own: u16,
        w: &mut dyn BlockWorld,
        _metadata: u8,
        fortune: i32,
    ) -> Option<u16> {
        if self.gravel {
            let fortune = fortune.min(3);
            if w.rand().next_int_bounded(10 - fortune * 3) == 0 {
                return Some(318);
            }
        }
        item_from_block(w.blocks(), own)
    }

    fn damage_dropped(&self, metadata: u8) -> i32 {
        if self.sand { i32::from(metadata) } else { 0 }
    }
}

/// `BlockDragonEgg`: falls like sand (`func_150018_e`) and teleports when
/// a player hits or right-clicks it (`func_150019_m`).
#[derive(Debug)]
struct DragonEgg {
    id: u16,
}

impl DragonEgg {
    /// `func_150019_m`'s search, drawing from `rand` as `World.rand`: the
    /// first of up to 1000 random spots nearby whose block is air (`None`:
    /// the egg stays). Outside the world `getBlock` is air too.
    fn teleport_target(
        &self,
        w: &dyn BlockWorld,
        rand: &mut mc_core::JavaRandom,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<(i32, i32, i32)> {
        if w.block(x, y, z) != self.id {
            return None;
        }
        for _ in 0..1000 {
            let tx = x + rand.next_int_bounded(16) - rand.next_int_bounded(16);
            let ty = y + rand.next_int_bounded(8) - rand.next_int_bounded(8);
            let tz = z + rand.next_int_bounded(16) - rand.next_int_bounded(16);
            let id = w.block(tx, ty, tz);
            if w.blocks().def(id).is_none_or(|d| d.material.name == "air") {
                return Some((tx, ty, tz));
            }
        }
        None
    }

    /// Whether `setBlock` can put a block at a position at all (`World`
    /// refuses outside the world).
    fn in_world(x: i32, y: i32, z: i32) -> bool {
        (-30_000_000..30_000_000).contains(&x)
            && (-30_000_000..30_000_000).contains(&z)
            && (0..256).contains(&y)
    }

    /// Why the teleport would need behaviour that is not ported: the egg
    /// set at its target (a target in a chunk that is not loaded, which
    /// vanilla would load or generate, is refused here) and the old spot
    /// set to air.
    fn refuse_teleport(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        let mut rand = w.rand_snapshot();
        let (tx, ty, tz) = self.teleport_target(w, &mut rand, x, y, z)?;
        if Self::in_world(tx, ty, tz)
            && let Some(what) = w.check_edit(tx, ty, tz, self.id)
        {
            return Some(what);
        }
        w.check_edit(x, y, z, 0)
    }

    /// `func_150019_m` on the server: the egg moves to the target with its
    /// metadata (flag 2) and its old spot becomes air. A target outside the
    /// world takes no block, so the egg is lost. (The client's particle
    /// loop does not run on the server and draws nothing from its random.)
    fn teleport(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let mut rand = w.rand_snapshot();
        let target = self.teleport_target(&*w, &mut rand, x, y, z);
        *w.rand() = rand;
        if let Some((tx, ty, tz)) = target {
            let meta = i32::from(w.metadata(x, y, z));
            w.set_block_with_flags(tx, ty, tz, self.id, meta, 2);
            set_block_to_air(w, x, y, z);
        }
    }
}

impl BlockBehavior for DragonEgg {
    fn ports(&self, hook: &str) -> bool {
        // (getItem is the client's pick-block.)
        matches!(
            hook,
            "updateTick"
                | "onNeighborBlockChange"
                | "onBlockAdded"
                | "onBlockActivated"
                | "onBlockClicked"
                | "tickRate"
                | "getItem"
        )
    }

    fn tick_rate(&self, _w: &dyn BlockWorld) -> i32 {
        5
    }

    fn on_block_added(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let delay = self.tick_rate(&*w);
        w.schedule_update(x, y, z, self.id, delay);
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        let delay = self.tick_rate(&*w);
        w.schedule_update(x, y, z, self.id, delay);
    }

    /// The fall removes the egg and places it lower down: both edits must
    /// be ported (as for [`Falling`]).
    fn refuse_tick(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        if !(can_fall_below(w, x, y - 1, z) && y >= 0) {
            return None;
        }
        if let Some(what) = w.check_edit(x, y, z, 0) {
            return Some(what);
        }
        let land = Falling::landing(w, x, y - 1, z);
        if land > 0 {
            return w.check_edit(x, land, z, self.id);
        }
        None
    }

    /// `func_150018_e`.
    fn update_tick(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        if !(can_fall_below(w, x, y - 1, z) && y >= 0) {
            return;
        }
        // fallInstantly is only set by world generation.
        if w.chunks_exist(x - 32, y - 32, z - 32, x + 32, y + 32, z + 32) {
            // new EntityFallingBlock(world, x, y, z, this): metadata 0.
            w.spawn_falling_block(
                f64::from(x as f32 + 0.5),
                f64::from(y as f32 + 0.5),
                f64::from(z as f32 + 0.5),
                self.id,
                0,
            );
        } else {
            set_block_to_air(w, x, y, z);
            let land = Falling::landing(w, x, y, z);
            if land > 0 {
                w.set_block_with_flags(x, land, z, self.id, 0, 2);
            }
        }
    }

    fn refuse_activate(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        self.refuse_teleport(w, x, y, z)
    }

    fn refuse_click(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        self.refuse_teleport(w, x, y, z)
    }

    fn on_block_activated(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        self.teleport(w, x, y, z);
        true
    }

    fn on_block_clicked(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        self.teleport(w, x, y, z);
    }
}

/// What a `BlockBush` subclass grows on and drops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlantKind {
    /// `BlockFlower`: drops itself with its variant.
    Flower,
    /// `BlockSapling`: drops itself with its type (`meta & 7`, at most 5).
    Sapling,
    /// `BlockTallGrass`: sometimes seeds.
    TallGrass,
    /// `BlockDeadBush`: on sand, clay or dirt; drops nothing.
    DeadBush,
    /// `BlockMushroom`: on mycelium, podzol, or a full block in the dark.
    Mushroom,
    /// `BlockCrops` and its carrot and potato: on farmland, growing in the
    /// light; drop seeds (or the crop when grown).
    Crop {
        /// `getSeed()`.
        seed: u16,
        /// `getCrop()`.
        crop: u16,
        /// `BlockPotato`: sometimes a poisonous potato too.
        potato: bool,
    },
    /// `BlockLilyPad`: placed on still water, stays on any water block
    /// with metadata 0.
    LilyPad,
    /// `BlockNetherWart`: on soul sand, growing at random in any light;
    /// drops two to four warts when grown.
    NetherWart,
    /// `BlockStem` (pumpkin and melon stems): on farmland, growing like
    /// crops, then growing their fruit beside them; drop seeds.
    Stem {
        /// The fruit block's name.
        fruit: &'static str,
        /// The seeds item.
        seed: u16,
    },
}

/// `BlockBush` and the plants built on it: they need the right ground
/// below and drop (removed with flag 2, so without telling the
/// neighbours) when it goes.
#[derive(Debug)]
struct Plant {
    id: u16,
    kind: PlantKind,
}

impl Plant {
    fn named(w: &dyn BlockWorld, id: u16, name: &str) -> bool {
        w.blocks().id_from_name(name) == Some(id)
    }

    /// `canPlaceBlockOn(ground)`.
    fn can_place_on(&self, w: &dyn BlockWorld, ground: u16) -> bool {
        match self.kind {
            PlantKind::DeadBush => ["sand", "hardened_clay", "stained_hardened_clay", "dirt"]
                .iter()
                .any(|n| Self::named(w, ground, n)),
            PlantKind::Mushroom => w.blocks().def(ground).is_some_and(|d| d.info.full_block),
            PlantKind::Crop { .. } | PlantKind::Stem { .. } => Self::named(w, ground, "farmland"),
            PlantKind::NetherWart => Self::named(w, ground, "soul_sand"),
            // canPlaceBlockOn: Blocks.water itself (still water).
            PlantKind::LilyPad => Self::named(w, ground, "water"),
            _ => ["grass", "dirt", "farmland"]
                .iter()
                .any(|n| Self::named(w, ground, n)),
        }
    }

    /// `canBlockStay`.
    fn can_stay(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        let ground = w.block(x, y - 1, z);
        if self.kind == PlantKind::LilyPad {
            // canBlockStay: water material with metadata 0, in the world.
            return (0..256).contains(&y)
                && w.blocks()
                    .def(ground)
                    .is_some_and(|d| d.material.name == "water")
                && w.metadata(x, y - 1, z) == 0;
        }
        if self.kind == PlantKind::Mushroom {
            if !(0..256).contains(&y) {
                return false;
            }
            return Self::named(w, ground, "mycelium")
                || (Self::named(w, ground, "dirt") && w.metadata(x, y - 1, z) == 2)
                || (w.full_block_light(x, y, z) < 13 && self.can_place_on(w, ground));
        }
        self.can_place_on(w, ground)
    }

    /// `checkAndDropBlock`.
    fn check_and_drop(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        if !self.can_stay(w, x, y, z) {
            let meta = w.metadata(x, y, z);
            drop_block_as_item(w, self.id, x, y, z, meta, 0);
            w.set_block_with_flags(x, y, z, 0, 0, 2);
        }
    }

    /// `BlockCrops.func_149864_n`: the growth rate from the farmland
    /// around (wet counts more) and how the crops are planted.
    fn crop_growth_rate(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> f32 {
        let me = |x: i32, z: i32| w.block(x, y, z) == self.id;
        let farmland = w.blocks().id_from_name("farmland");
        let mut rate = 1.0_f32;
        let rows = me(x - 1, z) || me(x + 1, z);
        let cols = me(x, z - 1) || me(x, z + 1);
        let diagonal = me(x - 1, z - 1) || me(x + 1, z - 1) || me(x + 1, z + 1) || me(x - 1, z + 1);
        for bx in x - 1..=x + 1 {
            for bz in z - 1..=z + 1 {
                let mut v = 0.0_f32;
                if Some(w.block(bx, y - 1, bz)) == farmland {
                    v = 1.0;
                    if w.metadata(bx, y - 1, bz) > 0 {
                        v = 3.0;
                    }
                }
                if bx != x || bz != z {
                    v /= 4.0;
                }
                rate += v;
            }
        }
        if diagonal || (rows && cols) {
            rate /= 2.0;
        }
        rate
    }

    /// `BlockStem.updateTick`: a fruit goes on an air block over farmland,
    /// dirt or grass.
    fn fruit_fits(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        let ground = w.block(x, y - 1, z);
        w.blocks().fast(w.block(x, y, z)).is_air
            && ["farmland", "dirt", "grass"]
                .iter()
                .any(|n| Self::named(w, ground, n))
    }

    /// `BlockMushroom.updateTick`: now and then a mushroom spreads to a
    /// dark spot nearby, unless five already grow around it.
    fn spread(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        if w.rand().next_int_bounded(25) != 0 {
            return;
        }
        let mut left = 5;
        for bx in x - 4..=x + 4 {
            for bz in z - 4..=z + 4 {
                for by in y - 1..=y + 1 {
                    if w.block(bx, by, bz) == self.id {
                        left -= 1;
                        if left <= 0 {
                            return;
                        }
                    }
                }
            }
        }
        let (mut x, mut y, mut z) = (x, y, z);
        let step = |w: &mut dyn BlockWorld, x: i32, y: i32, z: i32| {
            let nx = x + w.rand().next_int_bounded(3) - 1;
            let a = w.rand().next_int_bounded(2);
            let ny = y + a - w.rand().next_int_bounded(2);
            let nz = z + w.rand().next_int_bounded(3) - 1;
            (nx, ny, nz)
        };
        let (mut nx, mut ny, mut nz) = step(w, x, y, z);
        for _ in 0..4 {
            if w.blocks().fast(w.block(nx, ny, nz)).is_air && self.can_stay(w, nx, ny, nz) {
                (x, y, z) = (nx, ny, nz);
            }
            (nx, ny, nz) = step(w, x, y, z);
        }
        if w.blocks().fast(w.block(nx, ny, nz)).is_air && self.can_stay(w, nx, ny, nz) {
            w.set_block_with_flags(nx, ny, nz, self.id, 0, 2);
        }
    }
}

impl BlockBehavior for Plant {
    fn ports(&self, hook: &str) -> bool {
        if self.kind == PlantKind::NetherWart {
            return matches!(
                hook,
                "updateTick"
                    | "onNeighborBlockChange"
                    | "quantityDropped"
                    | "getItemDropped"
                    | "dropBlockAsItemWithChance"
                    | "canPlaceBlockAt"
                    | "canBlockStay"
                    | "getCollisionBoundingBoxFromPool"
                    | "getItem"
            );
        }
        if matches!(self.kind, PlantKind::Crop { .. } | PlantKind::Stem { .. }) {
            // (setBlockBoundsBasedOnState only shapes the stem's outline.)
            return matches!(
                hook,
                "updateTick"
                    | "onNeighborBlockChange"
                    | "quantityDropped"
                    | "getItemDropped"
                    | "dropBlockAsItemWithChance"
                    | "canPlaceBlockAt"
                    | "canBlockStay"
                    | "getCollisionBoundingBoxFromPool"
                    | "setBlockBoundsBasedOnState"
                    | "getItem"
            );
        }
        match hook {
            "onNeighborBlockChange"
            | "canPlaceBlockAt"
            | "canBlockStay"
            | "getCollisionBoundingBoxFromPool" => true,
            // A sapling's update grows trees (world generation).
            "updateTick" => self.kind != PlantKind::Sapling,
            "damageDropped" => matches!(self.kind, PlantKind::Flower | PlantKind::Sapling),
            "getItemDropped" | "harvestBlock" => {
                matches!(self.kind, PlantKind::TallGrass | PlantKind::DeadBush)
            }
            "quantityDroppedWithBonus" => self.kind == PlantKind::TallGrass,
            _ => false,
        }
    }

    fn harvest_block(
        &self,
        own: u16,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        metadata: u8,
        h: &mut crate::dig::Harvest<'_>,
    ) {
        if matches!(self.kind, PlantKind::TallGrass | PlantKind::DeadBush) {
            // new ItemStack(Blocks.tallgrass / Blocks.deadbush, 1, meta).
            let stack = item_from_block(w.blocks(), own)
                .map(|i| crate::item::ItemStack::new(i, 1, i32::from(metadata)));
            harvest_with_shears(w, own, x, y, z, metadata, h, stack);
        } else {
            crate::dig::default_harvest(w, own, x, y, z, metadata, h);
        }
    }

    fn can_place_block_at(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        let base = default_can_place(w, x, y, z) && self.can_place_on(w, w.block(x, y - 1, z));
        if self.kind == PlantKind::Mushroom {
            base && self.can_stay(w, x, y, z)
        } else {
            base
        }
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        self.check_and_drop(w, x, y, z);
    }

    fn update_tick(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        if self.kind == PlantKind::Mushroom {
            self.spread(w, x, y, z);
            return;
        }
        if self.kind == PlantKind::NetherWart {
            // BlockNetherWart.updateTick: growth first, then BlockBush's
            // check of the ground.
            let meta = i32::from(w.metadata(x, y, z));
            if meta < 3 && w.rand().next_int_bounded(10) == 0 {
                w.set_metadata_with_notify(x, y, z, meta + 1, 2);
            }
            self.check_and_drop(w, x, y, z);
            return;
        }
        self.check_and_drop(w, x, y, z);
        if matches!(self.kind, PlantKind::Crop { .. }) && w.block_light(x, y + 1, z) >= 9 {
            // Runs on even if the crop just dropped (vanilla does too).
            let meta = i32::from(w.metadata(x, y, z));
            if meta < 7 {
                let rate = self.crop_growth_rate(w, x, y, z);
                if w.rand().next_int_bounded((25.0 / rate) as i32 + 1) == 0 {
                    w.set_metadata_with_notify(x, y, z, meta + 1, 2);
                }
            }
        }
        if let PlantKind::Stem { fruit, .. } = self.kind
            && w.block_light(x, y + 1, z) >= 9
        {
            let rate = self.crop_growth_rate(w, x, y, z);
            if w.rand().next_int_bounded((25.0 / rate) as i32 + 1) != 0 {
                return;
            }
            let meta = i32::from(w.metadata(x, y, z));
            if meta < 7 {
                w.set_metadata_with_notify(x, y, z, meta + 1, 2);
                return;
            }
            let Some(fruit) = w.blocks().id_from_name(fruit) else {
                return;
            };
            if STEM_SIDES
                .iter()
                .any(|&(dx, dz)| w.block(x + dx, y, z + dz) == fruit)
            {
                return;
            }
            let (dx, dz) = STEM_SIDES[w.rand().next_int_bounded(4) as usize];
            if Self::fruit_fits(w, x + dx, y, z + dz) {
                w.set_block_with_flags(x + dx, y, z + dz, fruit, 0, 3);
            }
        }
    }

    fn refuse_tick(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        // A grown stem may set its fruit on any free side.
        let PlantKind::Stem { fruit, .. } = self.kind else {
            return None;
        };
        let fruit = w.blocks().id_from_name(fruit)?;
        if w.metadata(x, y, z) < 7 {
            return None;
        }
        STEM_SIDES.iter().find_map(|&(dx, dz)| {
            if Self::fruit_fits(w, x + dx, y, z + dz) {
                w.check_edit(x + dx, y, z + dz, fruit)
            } else {
                None
            }
        })
    }

    fn drop_as_item(
        &self,
        own: u16,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        meta: u8,
        fortune: i32,
    ) -> bool {
        if let PlantKind::Stem { seed, .. } = self.kind {
            // Block.dropBlockAsItemWithChance: one roll, no item; then
            // three chances at a seed (fortune does not help).
            let _ = w.rand().next_float();
            for _ in 0..3 {
                if w.rand().next_int_bounded(15) <= i32::from(meta) {
                    drop_stack(w, x, y, z, crate::item::ItemStack::new(seed, 1, 0));
                }
            }
            return true;
        }
        if self.kind == PlantKind::NetherWart {
            // No chance roll: one wart, or two to four (more with fortune)
            // when grown.
            let mut count = 1;
            if meta >= 3 {
                count = 2 + w.rand().next_int_bounded(3);
                if fortune > 0 {
                    count += w.rand().next_int_bounded(fortune.saturating_add(1));
                }
            }
            for _ in 0..count {
                drop_stack(w, x, y, z, crate::item::ItemStack::new(372, 1, 0));
            }
            return true;
        }
        let PlantKind::Crop { seed, potato, .. } = self.kind else {
            return false;
        };
        // Block.dropBlockAsItemWithChance(meta, chance, 0): one item.
        let _ = w.rand().next_float();
        if let Some(item) = self.item_dropped(own, w, meta, 0) {
            drop_stack(w, x, y, z, crate::item::ItemStack::new(item, 1, 0));
        }
        if meta >= 7 {
            for _ in 0..3 + fortune {
                if w.rand().next_int_bounded(15) <= i32::from(meta) {
                    drop_stack(w, x, y, z, crate::item::ItemStack::new(seed, 1, 0));
                }
            }
        }
        if potato && meta >= 7 && w.rand().next_int_bounded(50) == 0 {
            drop_stack(w, x, y, z, crate::item::ItemStack::new(394, 1, 0));
        }
        true
    }

    fn quantity_dropped(&self, w: &mut dyn BlockWorld, _metadata: u8, fortune: i32) -> i32 {
        if self.kind == PlantKind::TallGrass {
            1 + w.rand().next_int_bounded(fortune * 2 + 1)
        } else {
            1
        }
    }

    fn item_dropped(
        &self,
        own: u16,
        w: &mut dyn BlockWorld,
        _metadata: u8,
        _fortune: i32,
    ) -> Option<u16> {
        match self.kind {
            PlantKind::Crop { seed, crop, .. } => Some(if _metadata == 7 { crop } else { seed }),
            PlantKind::TallGrass => (w.rand().next_int_bounded(8) == 0).then_some(295),
            PlantKind::DeadBush | PlantKind::Stem { .. } | PlantKind::NetherWart => None,
            _ => item_from_block(w.blocks(), own),
        }
    }

    fn damage_dropped(&self, metadata: u8) -> i32 {
        match self.kind {
            PlantKind::Flower => i32::from(metadata),
            PlantKind::Sapling => i32::from(metadata & 7).clamp(0, 5),
            _ => 0,
        }
    }
}

/// `BlockGrass` / `BlockMycelium`: dies to dirt under an opaque block in
/// the dark, and spreads onto plain dirt nearby in the light.
#[derive(Debug)]
struct Turf {
    id: u16,
}

impl BlockBehavior for Turf {
    fn ports(&self, hook: &str) -> bool {
        matches!(hook, "updateTick" | "getItemDropped")
    }

    fn reach(&self) -> i32 {
        // Spreads up to one block sideways, three down and one up; the
        // changed blocks tell their neighbours.
        4
    }

    fn update_tick(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let dirt = w.blocks().id_from_name("dirt").unwrap_or(3);
        let opacity = |w: &dyn BlockWorld, x: i32, y: i32, z: i32| {
            i32::from(w.blocks().fast(w.block(x, y, z)).light_opacity)
        };
        if w.block_light(x, y + 1, z) < 4 && opacity(w, x, y + 1, z) > 2 {
            w.set_block_with_flags(x, y, z, dirt, 0, 3);
        } else if w.block_light(x, y + 1, z) >= 9 {
            for _ in 0..4 {
                let tx = x + w.rand().next_int_bounded(3) - 1;
                let ty = y + w.rand().next_int_bounded(5) - 3;
                let tz = z + w.rand().next_int_bounded(3) - 1;
                if w.block(tx, ty, tz) == dirt
                    && w.metadata(tx, ty, tz) == 0
                    && w.block_light(tx, ty + 1, tz) >= 4
                    && opacity(w, tx, ty + 1, tz) <= 2
                {
                    w.set_block_with_flags(tx, ty, tz, self.id, 0, 3);
                }
            }
        }
    }

    fn item_dropped(
        &self,
        _own: u16,
        w: &mut dyn BlockWorld,
        _metadata: u8,
        _fortune: i32,
    ) -> Option<u16> {
        // Blocks.dirt.getItemDropped: dirt.
        w.blocks().id_from_name("dirt")
    }
}

/// `BlockIce`: melts into water by bright block light.
#[derive(Debug)]
struct Ice;

impl Ice {
    /// A survival break leaves water when the block below blocks movement
    /// or is a liquid.
    fn water_left(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        w.blocks()
            .def(w.block(x, y - 1, z))
            .is_some_and(|d| d.material.blocks_movement || d.material.liquid)
    }
}

impl BlockBehavior for Ice {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "updateTick" | "quantityDropped" | "getMobilityFlag" | "harvestBlock"
        )
    }

    fn harvest_block(
        &self,
        own: u16,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        metadata: u8,
        h: &mut crate::dig::Harvest<'_>,
    ) {
        h.exhaustion += 0.025;
        let dropped = crate::dig::silk_or_fortune(w, own, x, y, z, metadata, h, |w| {
            if w.is_hell_world() {
                set_block_to_air(w, x, y, z);
                false
            } else {
                true
            }
        });
        if dropped && Self::water_left(w, x, y, z) {
            let water = w.blocks().id_from_name("flowing_water").unwrap_or(8);
            w.set_block_with_flags(x, y, z, water, 0, 3);
        }
    }

    fn harvest_leaves(
        &self,
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        h: &crate::dig::Harvest<'_>,
    ) -> Option<u16> {
        let silk = crate::dig::can_silk_harvest(w.blocks(), w.block(x, y, z)) && h.silk_touch();
        if silk || w.is_hell_world() || !Self::water_left(w, x, y, z) {
            return None;
        }
        Some(w.blocks().id_from_name("flowing_water").unwrap_or(8))
    }

    fn reach(&self) -> i32 {
        1
    }

    fn update_tick(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let opacity = i32::from(w.blocks().fast(w.block(x, y, z)).light_opacity);
        if w.saved_block_light(x, y, z) > 11 - opacity {
            if w.is_hell_world() {
                w.set_block_with_flags(x, y, z, 0, 0, 3);
                return;
            }
            let (id, meta) = (w.block(x, y, z), w.metadata(x, y, z));
            drop_block_as_item(w, id, x, y, z, meta, 0);
            let water = w.blocks().id_from_name("water").unwrap_or(9);
            w.set_block_with_flags(x, y, z, water, 0, 3);
        }
    }

    fn quantity_dropped(&self, _w: &mut dyn BlockWorld, _metadata: u8, _fortune: i32) -> i32 {
        0
    }
}

/// `BlockSnowBlock` and `BlockSnow` (layers): melt in bright block light
/// into snowballs (a block) or nothing (a layer); a layer also needs
/// something to lie on.
#[derive(Debug)]
struct Snow {
    id: u16,
    layer: bool,
}

impl Snow {
    /// `BlockSnow.canPlaceBlockAt`: not on ice; on leaves, a full layer, or
    /// an opaque cube that blocks movement.
    fn layer_can_stay(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        let below = w.block(x, y - 1, z);
        let named = |n: &str| w.blocks().id_from_name(n) == Some(below);
        if named("ice") || named("packed_ice") {
            return false;
        }
        let Some(def) = w.blocks().def(below) else {
            return false;
        };
        def.material.name == "leaves"
            || (below == self.id && w.metadata(x, y - 1, z) & 7 == 7)
            || (def.info.opaque_cube && def.material.blocks_movement)
    }

    fn melt(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let meta = w.metadata(x, y, z);
        drop_block_as_item(w, self.id, x, y, z, meta, 0);
        set_block_to_air(w, x, y, z);
    }
}

impl BlockBehavior for Snow {
    fn ports(&self, hook: &str) -> bool {
        match hook {
            "updateTick" | "quantityDropped" | "getItemDropped" => true,
            "onNeighborBlockChange"
            | "canPlaceBlockAt"
            | "getCollisionBoundingBoxFromPool"
            | "setBlockBoundsBasedOnState"
            | "harvestBlock" => self.layer,
            _ => false,
        }
    }

    fn harvest_block(
        &self,
        own: u16,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        metadata: u8,
        h: &mut crate::dig::Harvest<'_>,
    ) {
        if !self.layer {
            crate::dig::default_harvest(w, own, x, y, z, metadata, h);
            return;
        }
        // BlockSnow: (meta & 7) + 1 snowballs, no exhaustion.
        if let Some(ball) = h.items.id_of("snowball") {
            let count = i32::from(metadata & 7) + 1;
            drop_stack(w, x, y, z, crate::item::ItemStack::new(ball, count, 0));
        }
        set_block_to_air(w, x, y, z);
    }

    fn reach(&self) -> i32 {
        1
    }

    fn can_place_block_at(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        if self.layer {
            self.layer_can_stay(w, x, y, z)
        } else {
            default_can_place(w, x, y, z)
        }
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        // func_150155_m.
        if self.layer && !self.layer_can_stay(w, x, y, z) {
            self.melt(w, x, y, z);
        }
    }

    fn update_tick(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        if w.saved_block_light(x, y, z) > 11 {
            self.melt(w, x, y, z);
        }
    }

    fn quantity_dropped(&self, _w: &mut dyn BlockWorld, _metadata: u8, _fortune: i32) -> i32 {
        if self.layer { 0 } else { 4 }
    }

    fn item_dropped(
        &self,
        _own: u16,
        _w: &mut dyn BlockWorld,
        _metadata: u8,
        _fortune: i32,
    ) -> Option<u16> {
        // Items.snowball.
        Some(332)
    }
}

/// `BlockFarmland`: kept wet (7) by water within four blocks, drying out
/// step by step and back to dirt when dry with nothing planted; turns to
/// dirt under a solid block.
#[derive(Debug)]
struct Farmland;

impl Farmland {
    /// `func_149821_m`: water within 4 blocks sideways, level or one up.
    fn water_near(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        for bx in x - 4..=x + 4 {
            for by in y..=y + 1 {
                for bz in z - 4..=z + 4 {
                    if w.blocks()
                        .def(w.block(bx, by, bz))
                        .is_some_and(|d| d.material.name == "water")
                    {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// `func_149822_e`: a crop or stem on top.
    fn planted(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        let id = Some(w.block(x, y + 1, z));
        ["wheat", "melon_stem", "pumpkin_stem", "potatoes", "carrots"]
            .iter()
            .any(|n| w.blocks().id_from_name(n) == id)
    }
}

impl BlockBehavior for Farmland {
    fn ports(&self, hook: &str) -> bool {
        // onFallenUpon: players only (mobs are not ported).
        matches!(
            hook,
            "updateTick"
                | "onNeighborBlockChange"
                | "getItemDropped"
                | "getCollisionBoundingBoxFromPool"
                | "getItem"
                | "onFallenUpon"
        )
    }

    fn on_fallen_upon(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, fall_distance: f32) {
        // A player tramples it whatever mobGriefing says.
        if w.rand().next_float() < fall_distance - 0.5 {
            let dirt = w.blocks().id_from_name("dirt").unwrap_or(3);
            w.set_block_with_flags(x, y, z, dirt, 0, 3);
        }
    }

    fn reach(&self) -> i32 {
        2
    }

    fn update_tick(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        // isRainingAt: no weather, never.
        if Self::water_near(w, x, y, z) {
            w.set_metadata_with_notify(x, y, z, 7, 2);
            return;
        }
        let meta = i32::from(w.metadata(x, y, z));
        if meta > 0 {
            w.set_metadata_with_notify(x, y, z, meta - 1, 2);
        } else if !Self::planted(w, x, y, z) {
            let dirt = w.blocks().id_from_name("dirt").unwrap_or(3);
            w.set_block_with_flags(x, y, z, dirt, 0, 3);
        }
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        if w.blocks().fast(w.block(x, y + 1, z)).is_solid {
            let dirt = w.blocks().id_from_name("dirt").unwrap_or(3);
            w.set_block_with_flags(x, y, z, dirt, 0, 3);
        }
    }

    fn item_dropped(
        &self,
        _own: u16,
        w: &mut dyn BlockWorld,
        _metadata: u8,
        _fortune: i32,
    ) -> Option<u16> {
        w.blocks().id_from_name("dirt")
    }
}

/// `World.breakBlock(x, y, z, true)`: the break effect, the drops, then air.
pub(crate) fn break_block_with_drops(w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
    let id = w.block(x, y, z);
    if w.blocks().fast(id).is_air {
        return;
    }
    let meta = w.metadata(x, y, z);
    w.play_aux_sfx(
        false,
        2001,
        x,
        y,
        z,
        i32::from(id) + (i32::from(meta) << 12),
    );
    drop_block_as_item(w, id, x, y, z, meta, 0);
    w.set_block_with_flags(x, y, z, 0, 0, 3);
}

/// The column of `id` from `y` on in steps of `dy` (a cactus or sugar
/// cane breaking takes the ones on top with it, a vine the ones hanging
/// below): each removal must be ported. The column's own reactions are
/// this check, so they are left out (checking them would recurse).
fn refuse_column(
    w: &dyn BlockWorld,
    id: u16,
    x: i32,
    y: i32,
    z: i32,
    dy: i32,
) -> Option<&'static str> {
    let mut cy = y;
    while (0..256).contains(&cy) && w.block(x, cy, z) == id {
        if let Some(what) = w.check_reactions(x, cy, z, id) {
            return Some(what);
        }
        cy += dy;
    }
    None
}

/// `BlockCactus` and `BlockReed` (sugar cane): stacks up to three high,
/// growing one step per random tick (16 steps per block).
#[derive(Debug)]
struct Stalk {
    id: u16,
    cactus: bool,
}

impl Stalk {
    fn can_stay(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        if self.cactus {
            // BlockCactus.canBlockStay: nothing solid beside it, on cactus or
            // sand.
            let solid = |x: i32, z: i32| w.blocks().fast(w.block(x, y, z)).is_solid;
            if solid(x - 1, z) || solid(x + 1, z) || solid(x, z - 1) || solid(x, z + 1) {
                return false;
            }
            let below = Some(w.block(x, y - 1, z));
            below == Some(self.id) || below == w.blocks().id_from_name("sand")
        } else {
            // BlockReed.canPlaceBlockAt: on sugar cane, or on grass, dirt or
            // sand next to water.
            let below = w.block(x, y - 1, z);
            if below == self.id {
                return true;
            }
            let named = |n: &str| w.blocks().id_from_name(n) == Some(below);
            if !(named("grass") || named("dirt") || named("sand")) {
                return false;
            }
            [(x - 1, z), (x + 1, z), (x, z - 1), (x, z + 1)]
                .iter()
                .any(|&(nx, nz)| {
                    w.blocks()
                        .def(w.block(nx, y - 1, nz))
                        .is_some_and(|d| d.material.name == "water")
                })
        }
    }
}

impl BlockBehavior for Stalk {
    fn ports(&self, hook: &str) -> bool {
        match hook {
            "updateTick"
            | "onNeighborBlockChange"
            | "canPlaceBlockAt"
            | "canBlockStay"
            | "getCollisionBoundingBoxFromPool" => true,
            // Cactus damage is in the entity physics.
            "onEntityCollidedWithBlock" => self.cactus,
            "getItemDropped" | "getItem" => !self.cactus,
            _ => false,
        }
    }

    fn reach(&self) -> i32 {
        1
    }

    fn refuse_reaction(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        refuse_column(w, self.id, x, y, z, 1)
    }

    fn refuse_tick(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        if !self.cactus && !self.can_stay(w, x, y, z) {
            return refuse_column(w, self.id, x, y, z, 1);
        }
        if w.blocks().fast(w.block(x, y + 1, z)).is_air {
            if let Some(what) = w.check_edit(x, y + 1, z, self.id) {
                return Some(what);
            }
        }
        None
    }

    fn can_place_block_at(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        if self.cactus {
            default_can_place(w, x, y, z) && self.can_stay(w, x, y, z)
        } else {
            self.can_stay(w, x, y, z)
        }
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        if self.can_stay(w, x, y, z) {
            return;
        }
        if self.cactus {
            break_block_with_drops(w, x, y, z);
        } else {
            // func_150170_e.
            let meta = w.metadata(x, y, z);
            drop_block_as_item(w, self.id, x, y, z, meta, 0);
            set_block_to_air(w, x, y, z);
        }
    }

    fn update_tick(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        if !self.cactus
            && !(w.block(x, y - 1, z) == self.id || {
                // func_150170_e: drops when it cannot stay.
                if self.can_stay(w, x, y, z) {
                    true
                } else {
                    self.on_neighbor_block_change(w, x, y, z, 0);
                    false
                }
            })
        {
            return;
        }
        if !w.blocks().fast(w.block(x, y + 1, z)).is_air {
            return;
        }
        let mut height = 1;
        while w.block(x, y - height, z) == self.id {
            height += 1;
        }
        if height >= 3 {
            return;
        }
        let meta = i32::from(w.metadata(x, y, z));
        if meta == 15 {
            w.set_block_with_flags(x, y + 1, z, self.id, 0, 3);
            w.set_metadata_with_notify(x, y, z, 0, 4);
            if self.cactus {
                self.on_neighbor_block_change(w, x, y + 1, z, self.id);
            }
        } else {
            w.set_metadata_with_notify(x, y, z, meta + 1, 4);
        }
    }

    fn item_dropped(
        &self,
        own: u16,
        w: &mut dyn BlockWorld,
        _metadata: u8,
        _fortune: i32,
    ) -> Option<u16> {
        if self.cactus {
            item_from_block(w.blocks(), own)
        } else {
            // Items.reeds.
            Some(338)
        }
    }
}

/// `BlockStem`'s sides in the order of its `nextInt(4)`: -x, +x, -z, +z.
const STEM_SIDES: [(i32, i32); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];

/// `BlockMelon`: drops three to seven slices (nine at most with fortune).
#[derive(Debug)]
struct Melon;

impl BlockBehavior for Melon {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "quantityDropped" | "getItemDropped" | "quantityDroppedWithBonus"
        )
    }

    fn quantity_dropped(&self, w: &mut dyn BlockWorld, _metadata: u8, fortune: i32) -> i32 {
        let base = 3 + w.rand().next_int_bounded(5);
        (base + w.rand().next_int_bounded(1 + fortune)).min(9)
    }

    fn item_dropped(
        &self,
        _own: u16,
        _w: &mut dyn BlockWorld,
        _metadata: u8,
        _fortune: i32,
    ) -> Option<u16> {
        // Items.melon.
        Some(360)
    }
}

/// `Direction.offsetX` / `offsetZ`: a vine's metadata bit `1 << d` is the
/// face it hangs on (0 south, 1 west, 2 north, 3 east).
const VINE_DX: [i32; 4] = [0, -1, 0, 1];
const VINE_DZ: [i32; 4] = [1, 0, -1, 0];

/// `BlockVine`: hangs on the faces of solid blocks (or under one), spreads
/// sideways, up and down on random ticks.
#[derive(Debug)]
struct Vine {
    id: u16,
}

impl Vine {
    /// `func_150093_a`: a block a vine can hang on.
    fn holds(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        w.blocks()
            .def(w.block(x, y, z))
            .is_some_and(|d| d.info.render_as_normal && d.material.blocks_movement)
    }

    fn is_air(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        w.blocks().fast(w.block(x, y, z)).is_air
    }

    /// `func_150094_e`: drops the faces that lost their block (unless the
    /// vine above hangs on the same face); whether anything still holds it.
    fn recheck(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        let meta = i32::from(w.metadata(x, y, z));
        let mut kept = meta;
        if meta > 0 {
            for d in 0..4 {
                let bit = 1 << d;
                if meta & bit != 0
                    && !Self::holds(w, x + VINE_DX[d], y, z + VINE_DZ[d])
                    && (w.block(x, y + 1, z) != self.id
                        || i32::from(w.metadata(x, y + 1, z)) & bit == 0)
                {
                    kept &= !bit;
                }
            }
        }
        if kept == 0 && !Self::holds(w, x, y + 1, z) {
            return false;
        }
        if kept != meta {
            w.set_metadata_with_notify(x, y, z, kept, 2);
        }
        true
    }

    fn set(w: &mut dyn BlockWorld, id: u16, x: i32, y: i32, z: i32, meta: i32) {
        w.set_block_with_flags(x, y, z, id, meta, 2);
    }

    /// The sideways spread of `updateTick` towards face `d`.
    fn spread_side(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, meta: i32, d: usize) {
        let (ax, az) = (x + VINE_DX[d], z + VINE_DZ[d]);
        let id = w.block(ax, y, az);
        if w.blocks().fast(id).is_air {
            let l = (d + 1) & 3;
            let r = (d + 3) & 3;
            let has = |f: usize| meta & (1 << f) != 0;
            let back = 1 << ((d + 2) & 3);
            if has(l) && Self::holds(w, ax + VINE_DX[l], y, az + VINE_DZ[l]) {
                Self::set(w, self.id, ax, y, az, 1 << l);
            } else if has(r) && Self::holds(w, ax + VINE_DX[r], y, az + VINE_DZ[r]) {
                Self::set(w, self.id, ax, y, az, 1 << r);
            } else if has(l)
                && Self::is_air(w, ax + VINE_DX[l], y, az + VINE_DZ[l])
                && Self::holds(w, x + VINE_DX[l], y, z + VINE_DZ[l])
            {
                Self::set(w, self.id, ax + VINE_DX[l], y, az + VINE_DZ[l], back);
            } else if has(r)
                && Self::is_air(w, ax + VINE_DX[r], y, az + VINE_DZ[r])
                && Self::holds(w, x + VINE_DX[r], y, z + VINE_DZ[r])
            {
                Self::set(w, self.id, ax + VINE_DX[r], y, az + VINE_DZ[r], back);
            } else if Self::holds(w, ax, y + 1, az) {
                Self::set(w, self.id, ax, y, az, 0);
            }
        } else if w
            .blocks()
            .def(id)
            .is_some_and(|def| def.material.opaque && def.info.render_as_normal)
        {
            w.set_metadata_with_notify(x, y, z, meta | (1 << d), 2);
        }
    }
}

impl BlockBehavior for Vine {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "updateTick"
                | "onNeighborBlockChange"
                | "quantityDropped"
                | "getItemDropped"
                | "canPlaceBlockOnSide"
                | "onBlockPlaced"
                | "getCollisionBoundingBoxFromPool"
                | "setBlockBoundsBasedOnState"
                | "harvestBlock"
        )
    }

    fn harvest_block(
        &self,
        own: u16,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        metadata: u8,
        h: &mut crate::dig::Harvest<'_>,
    ) {
        let stack = item_from_block(w.blocks(), own).map(|i| crate::item::ItemStack::new(i, 1, 0));
        harvest_with_shears(w, own, x, y, z, metadata, h, stack);
    }

    fn can_place_block_on_side(
        &self,
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        side: i32,
    ) -> bool {
        match side {
            1 => Self::holds(w, x, y + 1, z),
            2 => Self::holds(w, x, y, z + 1),
            3 => Self::holds(w, x, y, z - 1),
            4 => Self::holds(w, x + 1, y, z),
            5 => Self::holds(w, x - 1, y, z),
            _ => false,
        }
    }

    fn on_block_placed(&self, side: i32, _hit: (f32, f32, f32), metadata: i32) -> i32 {
        match side {
            2 => 1,
            3 => 4,
            4 => 8,
            5 => 2,
            _ => metadata,
        }
    }

    /// Losing its hold, a vine (and the ones hanging below on it) drops.
    fn refuse_reaction(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        refuse_column(w, self.id, x, y, z, -1)
    }

    /// The spread looks four blocks around for other vines.
    fn refuse_tick(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        if w.chunks_exist(x - 5, y - 1, z - 5, x + 5, y + 1, z + 5) {
            None
        } else {
            Some("chunk near a vine not loaded")
        }
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        if !self.recheck(w, x, y, z) {
            let meta = w.metadata(x, y, z);
            drop_block_as_item(w, self.id, x, y, z, meta, 0);
            set_block_to_air(w, x, y, z);
        }
    }

    fn update_tick(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        if w.rand().next_int_bounded(4) != 0 {
            return;
        }
        let mut left = 5;
        let mut crowded = false;
        'count: for bx in x - 4..=x + 4 {
            for bz in z - 4..=z + 4 {
                for by in y - 1..=y + 1 {
                    if w.block(bx, by, bz) == self.id {
                        left -= 1;
                        if left <= 0 {
                            crowded = true;
                            break 'count;
                        }
                    }
                }
            }
        }
        let meta = i32::from(w.metadata(x, y, z));
        let roll = w.rand().next_int_bounded(6);
        // Direction.facingToDirection.
        let d = [-1, -1, 2, 0, 1, 3][roll as usize];
        if roll == 1 && y < 255 && Self::is_air(w, x, y + 1, z) {
            if crowded {
                return;
            }
            let mut up = w.rand().next_int_bounded(16) & meta;
            if up > 0 {
                for f in 0..4 {
                    if !Self::holds(w, x + VINE_DX[f], y + 1, z + VINE_DZ[f]) {
                        up &= !(1 << f);
                    }
                }
                if up > 0 {
                    Self::set(w, self.id, x, y + 1, z, up);
                }
            }
        } else if (2..=5).contains(&roll) && meta & (1 << d) == 0 {
            if crowded {
                return;
            }
            self.spread_side(w, x, y, z, meta, d as usize);
        } else if y > 1 {
            let below = w.block(x, y - 1, z);
            if w.blocks().fast(below).is_air {
                let down = w.rand().next_int_bounded(16) & meta;
                if down > 0 {
                    Self::set(w, self.id, x, y - 1, z, down);
                }
            } else if below == self.id {
                let add = w.rand().next_int_bounded(16) & meta;
                let old = i32::from(w.metadata(x, y - 1, z));
                if old != old | add {
                    w.set_metadata_with_notify(x, y - 1, z, old | add, 2);
                }
            }
        }
    }

    fn quantity_dropped(&self, _w: &mut dyn BlockWorld, _metadata: u8, _fortune: i32) -> i32 {
        0
    }

    fn item_dropped(
        &self,
        _own: u16,
        _w: &mut dyn BlockWorld,
        _metadata: u8,
        _fortune: i32,
    ) -> Option<u16> {
        None
    }
}

/// `BlockFire.func_149843_e`: (block, encouragement, flammability). The
/// acacia and dark oak stairs are missing in vanilla too.
const FIRE_TABLE: &[(&str, i32, i32)] = &[
    ("planks", 5, 20),
    ("double_wooden_slab", 5, 20),
    ("wooden_slab", 5, 20),
    ("fence", 5, 20),
    ("oak_stairs", 5, 20),
    ("birch_stairs", 5, 20),
    ("spruce_stairs", 5, 20),
    ("jungle_stairs", 5, 20),
    ("log", 5, 5),
    ("log2", 5, 5),
    ("leaves", 30, 60),
    ("leaves2", 30, 60),
    ("bookshelf", 30, 20),
    ("tnt", 15, 100),
    ("tallgrass", 60, 100),
    ("double_plant", 60, 100),
    ("yellow_flower", 60, 100),
    ("red_flower", 60, 100),
    ("wool", 30, 60),
    ("vine", 15, 100),
    ("coal_block", 5, 5),
    ("hay_block", 60, 20),
    ("carpet", 60, 20),
];

/// The six neighbours in `tryCatchFire`'s order, with their odds.
const FIRE_CATCH: [(i32, i32, i32, i32); 6] = [
    (1, 0, 0, 300),
    (-1, 0, 0, 300),
    (0, -1, 0, 250),
    (0, 1, 0, 250),
    (0, 0, -1, 300),
    (0, 0, 1, 300),
];

/// `BlockFire`: burns out, spreads to flammable blocks around it and
/// burns them away; forever on netherrack.
#[derive(Debug)]
struct Fire {
    id: u16,
    /// (encouragement, flammability) by block id.
    table: std::sync::OnceLock<Vec<(i32, i32)>>,
}

impl Fire {
    fn table(&self, w: &dyn BlockWorld) -> &[(i32, i32)] {
        self.table.get_or_init(|| {
            let mut t = vec![(0, 0); 4096];
            for &(name, e, f) in FIRE_TABLE {
                if let Some(id) = w.blocks().id_from_name(name) {
                    t[usize::from(id)] = (e, f);
                }
            }
            t
        })
    }

    fn entry(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> (i32, i32) {
        self.table(w)
            .get(usize::from(w.block(x, y, z)))
            .copied()
            .unwrap_or((0, 0))
    }

    /// `canBlockCatchFire`.
    fn can_catch(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        self.entry(w, x, y, z).0 > 0
    }

    /// `canNeighborBurn`.
    fn neighbour_burns(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        FIRE_CATCH
            .iter()
            .any(|&(dx, dy, dz, _)| self.can_catch(w, x + dx, y + dy, z + dz))
    }

    /// `canPlaceBlockAt`: on a solid top or next to something that burns.
    fn supported(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        has_solid_top_surface(w, x, y - 1, z) || self.neighbour_burns(w, x, y, z)
    }

    /// `getChanceOfNeighborsEncouragingFire`: the best encouragement around
    /// an air block.
    fn encouragement(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> i32 {
        if !w.blocks().fast(w.block(x, y, z)).is_air {
            return 0;
        }
        [
            (1, 0, 0),
            (-1, 0, 0),
            (0, -1, 0),
            (0, 1, 0),
            (0, 0, -1),
            (0, 0, 1),
        ]
        .iter()
        .fold(0, |best, &(dx, dy, dz)| {
            best.max(self.entry(w, x + dx, y + dy, z + dz).0)
        })
    }

    /// `tryCatchFire`: a flammable block burns away or catches fire.
    #[allow(clippy::too_many_arguments)]
    fn try_catch(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, odds: i32, age: i32) {
        let flammability = self.entry(w, x, y, z).1;
        if w.rand().next_int_bounded(odds) < flammability {
            // (TNT here would be lit: refused in `refuse_tick`.)
            if w.rand().next_int_bounded(age + 10) < 5 {
                let meta = (age + w.rand().next_int_bounded(5) / 4).min(15);
                w.set_block_with_flags(x, y, z, self.id, meta, 3);
            } else {
                set_block_to_air(w, x, y, z);
            }
        }
    }

    /// The blocks a fire update could set fire to: air with encouragement,
    /// and the flammable neighbours (which can burn away first).
    fn spread_targets(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Vec<(i32, i32, i32)> {
        let mut out = Vec::new();
        for bx in x - 1..=x + 1 {
            for bz in z - 1..=z + 1 {
                for by in y - 1..=y + 4 {
                    if (bx, by, bz) == (x, y, z) {
                        continue;
                    }
                    let near = (bx - x).abs() + (by - y).abs() + (bz - z).abs() == 1;
                    if self.encouragement(w, bx, by, bz) > 0
                        || (near && self.entry(w, bx, by, bz).1 > 0)
                    {
                        out.push((bx, by, bz));
                    }
                }
            }
        }
        out
    }
}

impl BlockBehavior for Fire {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "updateTick"
                | "onNeighborBlockChange"
                | "onBlockAdded"
                | "quantityDropped"
                | "canPlaceBlockAt"
                | "getCollisionBoundingBoxFromPool"
                | "tickRate"
        )
    }

    fn tick_rate(&self, _w: &dyn BlockWorld) -> i32 {
        30
    }

    fn quantity_dropped(&self, _w: &mut dyn BlockWorld, _metadata: u8, _fortune: i32) -> i32 {
        0
    }

    fn can_place_block_at(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        self.supported(w, x, y, z)
    }

    /// Fire in an empty obsidian frame lights a nether portal.
    fn refuse_add(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        if !w.is_end() && (portal_frame(w, x, y, z, 1) || portal_frame(w, x, y, z, 2)) {
            Some("nether portal")
        } else {
            None
        }
    }

    /// Going out, a fire tells its neighbours.
    fn refuse_reaction(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        w.check_reactions(x, y, z, self.id)
    }

    fn refuse_tick(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        if !w.fire_tick() {
            return None;
        }
        if !w.chunks_exist(x - 2, y - 2, z - 2, x + 2, y + 6, z + 2) {
            return Some("chunk near a fire not loaded");
        }
        if w.high_humidity(x, z).is_none() {
            return Some("biome not generated");
        }
        let tnt = w.blocks().id_from_name("tnt");
        if FIRE_CATCH
            .iter()
            .any(|&(dx, dy, dz, _)| Some(w.block(x + dx, y + dy, z + dz)) == tnt)
        {
            return Some("TNT lit by fire");
        }
        if let Some(what) = w.check_edit(x, y, z, 0) {
            return Some(what);
        }
        for &(dx, dy, dz, _) in &FIRE_CATCH {
            let (nx, ny, nz) = (x + dx, y + dy, z + dz);
            if self.entry(w, nx, ny, nz).1 > 0 {
                if let Some(what) = w.check_edit(nx, ny, nz, 0) {
                    return Some(what);
                }
            }
        }
        self.spread_targets(w, x, y, z)
            .into_iter()
            .find_map(|(bx, by, bz)| w.check_edit(bx, by, bz, self.id))
    }

    fn on_block_added(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        // (Blocks.portal.tryToCreatePortal found no frame: `refuse_add`.)
        if self.supported(w, x, y, z) {
            let delay = self.tick_rate(w) + w.rand().next_int_bounded(10);
            w.schedule_update(x, y, z, self.id, delay);
        } else {
            set_block_to_air(w, x, y, z);
        }
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        if !self.supported(w, x, y, z) {
            set_block_to_air(w, x, y, z);
        }
    }

    fn update_tick(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        if !w.fire_tick() {
            return;
        }
        let below = w.block(x, y - 1, z);
        let named = |w: &dyn BlockWorld, n: &str| w.blocks().id_from_name(n) == Some(below);
        let forever = named(w, "netherrack") || (w.is_end() && named(w, "bedrock"));
        if !self.supported(w, x, y, z) {
            // Vanilla carries on with the update after this (no weather
            // here, so rain never puts it out).
            set_block_to_air(w, x, y, z);
        }
        let age = i32::from(w.metadata(x, y, z));
        if age < 15 {
            let next = age + w.rand().next_int_bounded(3) / 2;
            w.set_metadata_with_notify(x, y, z, next, 4);
        }
        let delay = self.tick_rate(w) + w.rand().next_int_bounded(10);
        w.schedule_update(x, y, z, self.id, delay);
        if !forever && !self.neighbour_burns(w, x, y, z) {
            if !has_solid_top_surface(w, x, y - 1, z) || age > 3 {
                set_block_to_air(w, x, y, z);
            }
            return;
        }
        if !forever
            && !self.can_catch(w, x, y - 1, z)
            && age == 15
            && w.rand().next_int_bounded(4) == 0
        {
            set_block_to_air(w, x, y, z);
            return;
        }
        let humid = w.high_humidity(x, z).unwrap_or(false);
        let damp = if humid { -50 } else { 0 };
        for (dx, dy, dz, odds) in FIRE_CATCH {
            self.try_catch(w, x + dx, y + dy, z + dz, odds + damp, age);
        }
        for bx in x - 1..=x + 1 {
            for bz in z - 1..=z + 1 {
                for by in y - 1..=y + 4 {
                    if (bx, by, bz) == (x, y, z) {
                        continue;
                    }
                    let mut odds = 100;
                    if by > y + 1 {
                        odds += (by - (y + 1)) * 100;
                    }
                    let encouragement = self.encouragement(w, bx, by, bz);
                    if encouragement <= 0 {
                        continue;
                    }
                    let mut chance = (encouragement + 40 + w.difficulty() * 7) / (age + 30);
                    if humid {
                        chance /= 2;
                    }
                    if chance > 0 && w.rand().next_int_bounded(odds) <= chance {
                        let meta = (age + w.rand().next_int_bounded(5) / 4).min(15);
                        w.set_block_with_flags(bx, by, bz, self.id, meta, 3);
                    }
                }
            }
        }
    }
}

/// `BlockPortal.Size(world, x, y, z, axis).func_150860_b()` with no
/// portal blocks inside yet: fire here would light a nether portal
/// (axis 1 along x, 2 along z).
fn portal_frame(w: &dyn BlockWorld, x: i32, y: i32, z: i32, axis: i32) -> bool {
    // BlockPortal.field_150001_a.
    let (left, right) = if axis == 1 { (3, 1) } else { (2, 0) };
    let id = |n: &str| w.blocks().id_from_name(n);
    let (obsidian, fire, portal) = (id("obsidian"), id("fire"), id("portal"));
    let is = |x: i32, y: i32, z: i32, b: Option<u16>| Some(w.block(x, y, z)) == b;
    let fill = |x: i32, y: i32, z: i32| {
        let b = w.block(x, y, z);
        w.blocks().fast(b).is_air || Some(b) == fire || Some(b) == portal
    };
    let start = y;
    let mut y = y;
    while y > start - 21 && y > 0 && fill(x, y - 1, z) {
        y -= 1;
    }
    // func_150853_a: the run of fillable blocks on obsidian up to an
    // obsidian wall.
    let run = |x: i32, y: i32, z: i32, d: usize| {
        let (ox, oz) = (VINE_DX[d], VINE_DZ[d]);
        let mut i = 0;
        while i < 22 {
            if !fill(x + ox * i, y, z + oz * i) || !is(x + ox * i, y - 1, z + oz * i, obsidian) {
                break;
            }
            i += 1;
        }
        if is(x + ox * i, y, z + oz * i, obsidian) {
            i
        } else {
            0
        }
    };
    let back = run(x, y, z, left) - 1;
    if back < 0 {
        return false;
    }
    let (bx, bz) = (x + back * VINE_DX[left], z + back * VINE_DZ[left]);
    let width = run(bx, y, bz, right);
    if !(2..=21).contains(&width) {
        return false;
    }
    let (rx, rz) = (VINE_DX[right], VINE_DZ[right]);
    let mut portals = 0;
    let mut height = 0;
    'rows: while height < 21 {
        let py = y + height;
        for i in 0..width {
            let (px, pz) = (bx + i * rx, bz + i * rz);
            if !fill(px, py, pz) {
                break 'rows;
            }
            if is(px, py, pz, portal) {
                portals += 1;
            }
            let wall = if i == 0 {
                Some((px + VINE_DX[left], pz + VINE_DZ[left]))
            } else if i == width - 1 {
                Some((px + rx, pz + rz))
            } else {
                None
            };
            if let Some((wx, wz)) = wall
                && !is(wx, py, wz, obsidian)
            {
                break 'rows;
            }
        }
        height += 1;
    }
    if (0..width).any(|i| !is(bx + i * rx, y + height, bz + i * rz, obsidian)) {
        height = 0;
    }
    (3..=21).contains(&height) && portals == 0
}

/// `Block.isNormalCube()` of the block at a position.
fn normal_cube(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
    w.blocks().fast(w.block(x, y, z)).is_normal_cube
}

/// `isProvidingStrongPower(x, y, z, side)` of the block there.
pub fn strong_power(w: &dyn BlockWorld, x: i32, y: i32, z: i32, side: i32) -> i32 {
    let id = w.block(x, y, z);
    w.blocks()
        .behavior(id)
        .filter(|b| b.ports("isProvidingStrongPower"))
        .map_or(0, |b| b.strong_power(w, x, y, z, side))
}

/// `isProvidingWeakPower(x, y, z, side)` of the block there.
pub fn weak_power(w: &dyn BlockWorld, x: i32, y: i32, z: i32, side: i32) -> i32 {
    let id = w.block(x, y, z);
    w.blocks()
        .behavior(id)
        .filter(|b| b.ports("isProvidingWeakPower"))
        .map_or(0, |b| b.weak_power(w, x, y, z, side))
}

/// `Facing`: the six sides in vanilla's order, as offsets.
const FACING: [(i32, i32, i32); 6] = [
    (0, -1, 0),
    (0, 1, 0),
    (0, 0, -1),
    (0, 0, 1),
    (-1, 0, 0),
    (1, 0, 0),
];

/// `World.getBlockPowerInput`: the strongest strong power into a block.
pub fn block_power_input(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> i32 {
    let mut best = 0;
    for (side, (dx, dy, dz)) in FACING.iter().enumerate() {
        best = best.max(strong_power(w, x + dx, y + dy, z + dz, side as i32));
        if best >= 15 {
            return best;
        }
    }
    best
}

/// `World.getIndirectPowerLevelTo(x, y, z, side)`: a normal cube passes on
/// the strong power it gets, anything else gives its weak power.
pub fn indirect_power_to(w: &dyn BlockWorld, x: i32, y: i32, z: i32, side: i32) -> i32 {
    if normal_cube(w, x, y, z) {
        block_power_input(w, x, y, z)
    } else {
        weak_power(w, x, y, z, side)
    }
}

/// `World.isBlockIndirectlyGettingPowered`.
pub fn indirectly_powered(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
    FACING
        .iter()
        .enumerate()
        .any(|(side, (dx, dy, dz))| indirect_power_to(w, x + dx, y + dy, z + dz, side as i32) > 0)
}

/// A block within `r` (cube) whose power output is not ported: power read
/// there would be wrong.
pub fn unported_power_near(
    w: &dyn BlockWorld,
    x: i32,
    y: i32,
    z: i32,
    r: i32,
) -> Option<&'static str> {
    for bx in x - r..=x + r {
        for by in y - r..=y + r {
            for bz in z - r..=z + r {
                let id = w.block(bx, by, bz);
                let Some(def) = w.blocks().def(id) else {
                    continue;
                };
                let behavior = w.blocks().behavior(id);
                for hook in ["isProvidingWeakPower", "isProvidingStrongPower"] {
                    if def.info.overrides(hook) && !behavior.is_some_and(|b| b.ports(hook)) {
                        return Some("redstone power not ported");
                    }
                }
            }
        }
    }
    None
}

/// The block a lever or button (`facing` = metadata & 7) is attached to.
fn attached_to(facing: i32, x: i32, y: i32, z: i32, button: bool) -> (i32, i32, i32) {
    match facing {
        1 => (x - 1, y, z),
        2 => (x + 1, y, z),
        3 => (x, y, z - 1),
        4 => (x, y, z + 1),
        5 | 6 if !button => (x, y - 1, z),
        0 | 7 if !button => (x, y + 1, z),
        // BlockButton.updateNeighbor: anything else notifies below.
        _ => (x, y - 1, z),
    }
}

/// Whether notifying around the switch and the block it is attached to
/// stays within ported behaviour.
fn refuse_switch_notify(
    w: &dyn BlockWorld,
    x: i32,
    y: i32,
    z: i32,
    button: bool,
) -> Option<&'static str> {
    let (ax, ay, az) = attached_to(i32::from(w.metadata(x, y, z) & 7), x, y, z, button);
    w.check_notify(x, y, z)
        .or_else(|| w.check_notify(ax, ay, az))
}

/// `BlockLever` and `BlockButton` (stone and wood): switches on the side
/// of a normal cube (levers also on top and underneath) that power the
/// block they hang on.
#[derive(Debug)]
struct Switch {
    id: u16,
    /// `BlockButton` (wooden: pressed by arrows, held longer).
    button: Option<bool>,
}

impl Switch {
    fn can_place_at(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        let sides = normal_cube(w, x - 1, y, z)
            || normal_cube(w, x + 1, y, z)
            || normal_cube(w, x, y, z - 1)
            || normal_cube(w, x, y, z + 1);
        if self.button.is_some() {
            sides
        } else {
            sides || has_solid_top_surface(w, x, y - 1, z) || normal_cube(w, x, y + 1, z)
        }
    }

    /// `updateNeighbor` / the lever's notifications: around the switch and
    /// around the block it hangs on.
    fn notify(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, facing: i32) {
        w.notify_neighbours(x, y, z, self.id);
        let button = self.button.is_some();
        if !button && !(0..=7).contains(&facing) {
            return;
        }
        let (ax, ay, az) = attached_to(facing, x, y, z, button);
        w.notify_neighbours(ax, ay, az, self.id);
    }

    fn click(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, pitch: f32) {
        w.play_sound(
            "random.click",
            f64::from(x) + 0.5,
            f64::from(y) + 0.5,
            f64::from(z) + 0.5,
            0.3,
            pitch,
        );
    }

    fn tick_rate_of(&self) -> i32 {
        if self.button == Some(true) { 30 } else { 20 }
    }

    /// `BlockButton.activateButton` with no arrow in the button (arrows
    /// are not ported): a pressed wooden button comes out.
    pub(crate) fn release_wooden(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let meta = i32::from(w.metadata(x, y, z));
        if meta & 8 == 0 {
            return;
        }
        let facing = meta & 7;
        w.set_metadata_with_notify(x, y, z, facing, 3);
        self.notify(w, x, y, z, facing);
        self.click(w, x, y, z, 0.5);
    }
}

impl BlockBehavior for Switch {
    fn ports(&self, hook: &str) -> bool {
        match hook {
            "onNeighborBlockChange"
            | "breakBlock"
            | "canPlaceBlockOnSide"
            | "canPlaceBlockAt"
            | "onBlockActivated"
            | "onBlockPlaced"
            | "getCollisionBoundingBoxFromPool"
            | "setBlockBoundsBasedOnState"
            | "isProvidingWeakPower"
            | "isProvidingStrongPower" => true,
            "onBlockPlacedBy" => self.button.is_none(),
            "updateTick" | "onBlockClicked" | "tickRate" => self.button.is_some(),
            // Only arrows press a wooden button; other entities can only
            // let a pressed one out, which the entity physics does.
            "onEntityCollidedWithBlock" => self.button == Some(true),
            _ => false,
        }
    }

    fn tick_rate(&self, _w: &dyn BlockWorld) -> i32 {
        self.tick_rate_of()
    }

    fn can_place_block_at(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        self.can_place_at(w, x, y, z)
    }

    fn can_place_block_on_side(
        &self,
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        side: i32,
    ) -> bool {
        match side {
            0 if self.button.is_none() => normal_cube(w, x, y + 1, z),
            1 if self.button.is_none() => has_solid_top_surface(w, x, y - 1, z),
            2 => normal_cube(w, x, y, z + 1),
            3 => normal_cube(w, x, y, z - 1),
            4 => normal_cube(w, x + 1, y, z),
            5 => normal_cube(w, x - 1, y, z),
            _ => false,
        }
    }

    fn on_block_placed_in(
        &self,
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        side: i32,
        _hit: (f32, f32, f32),
        metadata: i32,
    ) -> i32 {
        if self.button.is_some() {
            // BlockButton.onBlockPlaced reads the metadata already there.
            let here = i32::from(w.metadata(x, y, z));
            let facing = if side == 2 && normal_cube(w, x, y, z + 1) {
                4
            } else if side == 3 && normal_cube(w, x, y, z - 1) {
                3
            } else if side == 4 && normal_cube(w, x + 1, y, z) {
                2
            } else if normal_cube(w, x - 1, y, z) {
                // side 5 against it, or findSolidSide's first choice.
                1
            } else if normal_cube(w, x + 1, y, z) {
                2
            } else if normal_cube(w, x, y, z - 1) {
                3
            } else if normal_cube(w, x, y, z + 1) {
                4
            } else {
                1
            };
            return facing + (here & 8);
        }
        let mut facing = -1;
        if side == 0 && normal_cube(w, x, y + 1, z) {
            facing = 0;
        }
        if side == 1 && has_solid_top_surface(w, x, y - 1, z) {
            facing = 5;
        }
        if side == 2 && normal_cube(w, x, y, z + 1) {
            facing = 4;
        }
        if side == 3 && normal_cube(w, x, y, z - 1) {
            facing = 3;
        }
        if side == 4 && normal_cube(w, x + 1, y, z) {
            facing = 2;
        }
        if side == 5 && normal_cube(w, x - 1, y, z) {
            facing = 1;
        }
        facing + (metadata & 8)
    }

    fn on_block_placed_by(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, placer: Placer) {
        if self.button.is_some() {
            return;
        }
        let meta = i32::from(w.metadata(x, y, z));
        let (facing, powered) = (meta & 7, meta & 8);
        let turned =
            mc_core::math::floor_double(f64::from(placer.yaw * 4.0 / 360.0) + 0.5) & 1 == 0;
        // invertMetadata(1) = 5 (floor), invertMetadata(0) = 0 (ceiling).
        if facing == 5 {
            w.set_metadata_with_notify(x, y, z, if turned { 5 } else { 6 } | powered, 2);
        } else if facing == 0 {
            w.set_metadata_with_notify(x, y, z, if turned { 7 } else { 0 } | powered, 2);
        }
    }

    fn refuse_reaction(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        // Losing its block it drops: its own and (powered) its block's
        // neighbours are told.
        let (ax, ay, az) = attached_to(
            i32::from(w.metadata(x, y, z) & 7),
            x,
            y,
            z,
            self.button.is_some(),
        );
        w.check_reactions(x, y, z, self.id)
            .or_else(|| w.check_reactions(ax, ay, az, self.id))
    }

    fn refuse_break(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        if w.metadata(x, y, z) & 8 == 0 {
            return None;
        }
        refuse_switch_notify(w, x, y, z, self.button.is_some())
    }

    fn refuse_activate(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        if self.button.is_some() && w.metadata(x, y, z) & 8 != 0 {
            return None;
        }
        refuse_switch_notify(w, x, y, z, self.button.is_some())
    }

    fn refuse_tick(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        if w.metadata(x, y, z) & 8 == 0 {
            return None;
        }
        refuse_switch_notify(w, x, y, z, true)
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        if !self.can_place_at(w, x, y, z) {
            let meta = w.metadata(x, y, z);
            drop_block_as_item(w, self.id, x, y, z, meta, 0);
            set_block_to_air(w, x, y, z);
            return;
        }
        let facing = i32::from(w.metadata(x, y, z) & 7);
        let top = has_solid_top_surface(w, x, y - 1, z);
        let lost = match facing {
            1 => !normal_cube(w, x - 1, y, z),
            2 => !normal_cube(w, x + 1, y, z),
            3 => !normal_cube(w, x, y, z - 1),
            4 => !normal_cube(w, x, y, z + 1),
            5 | 6 if self.button.is_none() => !top,
            0 | 7 if self.button.is_none() => !normal_cube(w, x, y + 1, z),
            _ => false,
        };
        if lost {
            let meta = w.metadata(x, y, z);
            drop_block_as_item(w, self.id, x, y, z, meta, 0);
            set_block_to_air(w, x, y, z);
        }
    }

    fn on_block_activated(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        let meta = i32::from(w.metadata(x, y, z));
        let facing = meta & 7;
        let on = 8 - (meta & 8);
        if self.button.is_some() {
            if on == 0 {
                return true;
            }
            w.set_metadata_with_notify(x, y, z, facing + on, 3);
            self.click(w, x, y, z, 0.6);
            self.notify(w, x, y, z, facing);
            w.schedule_update(x, y, z, self.id, self.tick_rate_of());
            return true;
        }
        w.set_metadata_with_notify(x, y, z, facing + on, 3);
        self.click(w, x, y, z, if on > 0 { 0.6 } else { 0.5 });
        self.notify(w, x, y, z, facing);
        true
    }

    fn break_block(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, metadata: u8) {
        if metadata & 8 != 0 {
            self.notify(w, x, y, z, i32::from(metadata & 7));
        }
    }

    fn update_tick(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let meta = i32::from(w.metadata(x, y, z));
        if meta & 8 == 0 {
            return;
        }
        if self.button == Some(true) {
            // activateButton: no arrow holds it in.
            self.release_wooden(w, x, y, z);
        } else {
            let facing = meta & 7;
            w.set_metadata_with_notify(x, y, z, facing, 3);
            self.notify(w, x, y, z, facing);
            self.click(w, x, y, z, 0.5);
        }
    }

    fn on_entity_collided(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        // activateButton without an arrow inside: a pressed wooden button
        // comes out (when that is ported here; otherwise it stays in).
        if self.button == Some(true)
            && w.metadata(x, y, z) & 8 != 0
            && refuse_switch_notify(w, x, y, z, true).is_none()
        {
            self.release_wooden(w, x, y, z);
        }
    }

    fn weak_power(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32, _side: i32) -> i32 {
        if w.metadata(x, y, z) & 8 != 0 { 15 } else { 0 }
    }

    fn strong_power(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32, side: i32) -> i32 {
        let meta = i32::from(w.metadata(x, y, z));
        if meta & 8 == 0 {
            return 0;
        }
        let toward = match meta & 7 {
            0 | 7 if self.button.is_none() => 0,
            5 => 1,
            6 if self.button.is_none() => 1,
            4 => 2,
            3 => 3,
            2 => 4,
            1 => 5,
            _ => return 0,
        };
        if side == toward { 15 } else { 0 }
    }
}

/// `BlockCompressedPowered` (the block of redstone): always gives weak
/// power 15.
#[derive(Debug)]
struct RedstoneBlock;

impl BlockBehavior for RedstoneBlock {
    fn ports(&self, hook: &str) -> bool {
        hook == "isProvidingWeakPower"
    }

    fn weak_power(&self, _w: &dyn BlockWorld, _x: i32, _y: i32, _z: i32, _side: i32) -> i32 {
        15
    }
}

/// `BlockRedstoneTorch`: a torch that is lit unless the block it stands
/// on or hangs from is powered; it powers the block above it. Toggled
/// eight times within 60 ticks, it burns out for a while.
#[derive(Debug)]
struct RedstoneTorch {
    torch: Torch,
    lit: bool,
}

impl RedstoneTorch {
    fn other(&self, w: &dyn BlockWorld) -> Option<u16> {
        w.blocks().id_from_name(if self.lit {
            "unlit_redstone_torch"
        } else {
            "redstone_torch"
        })
    }

    /// `func_150110_m`: the block it is on is powered (from any side but
    /// the torch's).
    fn attached_powered(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        match w.metadata(x, y, z) {
            5 => indirect_power_to(w, x, y - 1, z, 0) > 0,
            3 => indirect_power_to(w, x, y, z - 1, 2) > 0,
            4 => indirect_power_to(w, x, y, z + 1, 3) > 0,
            1 => indirect_power_to(w, x - 1, y, z, 4) > 0,
            2 => indirect_power_to(w, x + 1, y, z, 5) > 0,
            _ => false,
        }
    }

    /// `func_150111_a`: records a toggle (when `add`) and tells whether
    /// this torch has toggled eight times in the list.
    fn burnt_out(w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, add: bool) -> bool {
        let now = w.total_time();
        let toggles = w.torch_toggles();
        if add {
            toggles.push((x, y, z, now));
        }
        toggles
            .iter()
            .filter(|t| (t.0, t.1, t.2) == (x, y, z))
            .take(8)
            .count()
            >= 8
    }

    fn notify_around(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, id: u16) {
        for (dx, dy, dz) in [
            (0, -1, 0),
            (0, 1, 0),
            (-1, 0, 0),
            (1, 0, 0),
            (0, 0, -1),
            (0, 0, 1),
        ] {
            w.notify_neighbours(x + dx, y + dy, z + dz, id);
        }
    }

    /// The notifications a lit torch sends when it appears or goes.
    fn refuse_notify_around(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        [
            (0, -1, 0),
            (0, 1, 0),
            (-1, 0, 0),
            (1, 0, 0),
            (0, 0, -1),
            (0, 0, 1),
        ]
        .iter()
        .find_map(|&(dx, dy, dz)| w.check_notify(x + dx, y + dy, z + dz))
    }
}

impl BlockBehavior for RedstoneTorch {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "updateTick"
                | "onNeighborBlockChange"
                | "onBlockAdded"
                | "breakBlock"
                | "getItemDropped"
                | "canPlaceBlockAt"
                | "onBlockPlaced"
                | "getCollisionBoundingBoxFromPool"
                | "isProvidingWeakPower"
                | "isProvidingStrongPower"
                | "tickRate"
                | "collisionRayTrace"
                | "getItem"
        )
    }

    fn tick_rate(&self, _w: &dyn BlockWorld) -> i32 {
        2
    }

    fn reach(&self) -> i32 {
        1
    }

    fn can_place_block_at(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        self.torch.can_place_block_at(w, x, y, z)
    }

    fn on_block_placed_in(
        &self,
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        side: i32,
        hit: (f32, f32, f32),
        metadata: i32,
    ) -> i32 {
        self.torch
            .on_block_placed_in(w, x, y, z, side, hit, metadata)
    }

    fn refuse_add(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        if self.lit {
            Self::refuse_notify_around(w, x, y, z)
        } else {
            None
        }
    }

    fn refuse_break(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        self.refuse_add(w, x, y, z)
    }

    fn refuse_reaction(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        // It may drop (a lit one tells the blocks around), and it reads
        // the power of the block it is on.
        unported_power_near(w, x, y, z, 2).or_else(|| {
            if self.lit {
                [
                    (0, -1, 0),
                    (0, 1, 0),
                    (-1, 0, 0),
                    (1, 0, 0),
                    (0, 0, -1),
                    (0, 0, 1),
                ]
                .iter()
                .find_map(|&(dx, dy, dz)| w.check_reactions(x + dx, y + dy, z + dz, self.torch.id))
            } else {
                None
            }
        })
    }

    fn refuse_tick(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        if let Some(what) = unported_power_near(w, x, y, z, 2) {
            return Some(what);
        }
        let powered = Self::attached_powered(w, x, y, z);
        if powered != self.lit {
            return None;
        }
        // It turns into the other torch.
        let other = self.other(w)?;
        w.check_edit(x, y, z, other)
            .or_else(|| Self::refuse_notify_around(w, x, y, z))
    }

    fn on_block_added(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        if w.metadata(x, y, z) == 0 {
            self.torch.on_block_added(w, x, y, z);
        }
        if self.lit {
            self.notify_around(w, x, y, z, self.torch.id);
        }
    }

    fn break_block(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, _metadata: u8) {
        if self.lit {
            self.notify_around(w, x, y, z, self.torch.id);
        }
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        if self.torch.neighbour_check(w, x, y, z) {
            return;
        }
        let powered = Self::attached_powered(w, x, y, z);
        if self.lit == powered {
            w.schedule_update(x, y, z, self.torch.id, 2);
        }
    }

    fn update_tick(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let powered = Self::attached_powered(w, x, y, z);
        let now = w.total_time();
        let toggles = w.torch_toggles();
        while toggles.first().is_some_and(|t| now - t.3 > 60) {
            toggles.remove(0);
        }
        let Some(other) = self.other(w) else {
            return;
        };
        if self.lit {
            if powered {
                let meta = i32::from(w.metadata(x, y, z));
                w.set_block_with_flags(x, y, z, other, meta, 3);
                if Self::burnt_out(w, x, y, z, true) {
                    let pitch = 2.6 + (w.rand().next_float() - w.rand().next_float()) * 0.8;
                    w.play_sound(
                        "random.fizz",
                        f64::from(x as f32 + 0.5),
                        f64::from(y as f32 + 0.5),
                        f64::from(z as f32 + 0.5),
                        0.5,
                        pitch,
                    );
                    // Five smoke particles, each from three doubles.
                    for _ in 0..15 {
                        w.rand().next_double();
                    }
                }
            }
        } else if !powered && !Self::burnt_out(w, x, y, z, false) {
            let meta = i32::from(w.metadata(x, y, z));
            w.set_block_with_flags(x, y, z, other, meta, 3);
        }
    }

    fn item_dropped(
        &self,
        _own: u16,
        w: &mut dyn BlockWorld,
        _metadata: u8,
        _fortune: i32,
    ) -> Option<u16> {
        item_from_block(w.blocks(), w.blocks().id_from_name("redstone_torch")?)
    }

    fn weak_power(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32, side: i32) -> i32 {
        if !self.lit {
            return 0;
        }
        let toward = match w.metadata(x, y, z) {
            5 => 1,
            3 => 3,
            4 => 2,
            1 => 5,
            2 => 4,
            _ => -1,
        };
        if side == toward { 0 } else { 15 }
    }

    fn strong_power(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32, side: i32) -> i32 {
        if side == 0 {
            self.weak_power(w, x, y, z, side)
        } else {
            0
        }
    }
}

/// `BlockRedstoneWire.field_150179_b`: the positions to notify after a
/// power update, iterated like vanilla's `HashSet<ChunkPosition>` (Java 8
/// `HashMap`: by bucket of the spread hash, then insertion order; the table
/// only grows, and it belongs to the block, shared by every world).
#[derive(Debug)]
struct WireUpdates {
    capacity: usize,
    items: Vec<(i32, i32, i32)>,
    seen: rustc_hash::FxHashSet<(i32, i32, i32)>,
}

impl WireUpdates {
    fn add(&mut self, p: (i32, i32, i32)) {
        if self.seen.insert(p) {
            self.items.push(p);
            // HashMap.putVal: the table doubles past 75%.
            if self.items.len() > self.capacity * 3 / 4 {
                self.capacity *= 2;
            }
        }
    }

    /// `new ArrayList(set)` then `set.clear()`.
    fn drain(&mut self) -> Vec<(i32, i32, i32)> {
        let mask = (self.capacity - 1) as u32;
        let mut out = std::mem::take(&mut self.items);
        self.seen.clear();
        out.sort_by_key(|&(x, y, z)| {
            // ChunkPosition.hashCode, then HashMap.hash.
            let h = x
                .wrapping_mul(8_976_890)
                .wrapping_add(y.wrapping_mul(981_131))
                .wrapping_add(z) as u32;
            (h ^ (h >> 16)) & mask
        });
        out
    }
}

/// `BlockRedstoneWire`: carries power from 15 down by one per block,
/// along the ground and up and down steps, and powers what it points into
/// and the block under it.
#[derive(Debug)]
struct Wire {
    id: u16,
    /// `canProvidePower`: off while a wire reads the power around it.
    provides: std::sync::atomic::AtomicBool,
    updates: std::sync::Mutex<WireUpdates>,
}

/// The four horizontal neighbours in `func_150175_a`'s order.
const WIRE_SIDES: [(i32, i32); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];

impl Wire {
    fn new(id: u16) -> Self {
        Self {
            id,
            provides: std::sync::atomic::AtomicBool::new(true),
            updates: std::sync::Mutex::new(WireUpdates {
                capacity: 16,
                items: Vec::new(),
                seen: rustc_hash::FxHashSet::default(),
            }),
        }
    }

    fn provides(&self) -> bool {
        self.provides.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// `func_150178_a`: the stronger of `level` and the wire there.
    fn level_at(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32, level: i32) -> i32 {
        if w.block(x, y, z) == self.id {
            level.max(i32::from(w.metadata(x, y, z)))
        } else {
            level
        }
    }

    /// `World.getStrongestIndirectPower`.
    fn strongest_indirect(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> i32 {
        let mut best = 0;
        for (side, (dx, dy, dz)) in FACING.iter().enumerate() {
            let p = indirect_power_to(w, x + dx, y + dy, z + dz, side as i32);
            if p >= 15 {
                return 15;
            }
            best = best.max(p);
        }
        best
    }

    /// `func_150175_a`: the wire's power from what powers it and from the
    /// wires around it (not the one at `from`).
    fn update_power(
        &self,
        w: &mut dyn BlockWorld,
        (x, y, z): (i32, i32, i32),
        from: (i32, i32, i32),
    ) {
        let meta = i32::from(w.metadata(x, y, z));
        let (fx, fy, fz) = from;
        let mut level = self.level_at(w, fx, fy, fz, 0);
        self.provides
            .store(false, std::sync::atomic::Ordering::Relaxed);
        let strongest = Self::strongest_indirect(w, x, y, z);
        self.provides
            .store(true, std::sync::atomic::Ordering::Relaxed);
        if strongest > 0 && strongest > level - 1 {
            level = strongest;
        }
        let mut around = 0;
        for (dx, dz) in WIRE_SIDES {
            let (nx, nz) = (x + dx, z + dz);
            let other = (nx, nz) != (fx, fz);
            if other {
                around = self.level_at(w, nx, y, nz, around);
            }
            if normal_cube(w, nx, y, nz) && !normal_cube(w, x, y + 1, z) {
                if other && y >= fy {
                    around = self.level_at(w, nx, y + 1, nz, around);
                }
            } else if !normal_cube(w, nx, y, nz) && other && y <= fy {
                around = self.level_at(w, nx, y - 1, nz, around);
            }
        }
        if around > level {
            level = around - 1;
        } else if level > 0 {
            level -= 1;
        } else {
            level = 0;
        }
        if strongest > level - 1 {
            level = strongest;
        }
        if meta != level {
            w.set_metadata_with_notify(x, y, z, level, 2);
            let mut set = self
                .updates
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for (dx, dy, dz) in [
                (0, 0, 0),
                (-1, 0, 0),
                (1, 0, 0),
                (0, -1, 0),
                (0, 1, 0),
                (0, 0, -1),
                (0, 0, 1),
            ] {
                set.add((x + dx, y + dy, z + dz));
            }
        }
    }

    /// `func_150177_e`: the power update, then the neighbours of every
    /// changed wire are told.
    fn update(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        self.update_power(w, (x, y, z), (x, y, z));
        let list = self
            .updates
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .drain();
        for (px, py, pz) in list {
            w.notify_neighbours(px, py, pz, self.id);
        }
    }

    /// `func_150172_m`: a wire there tells its neighbours and theirs.
    fn notify_wire(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        if w.block(x, y, z) != self.id {
            return;
        }
        for (dx, dy, dz) in [
            (0, 0, 0),
            (-1, 0, 0),
            (1, 0, 0),
            (0, 0, -1),
            (0, 0, 1),
            (0, -1, 0),
            (0, 1, 0),
        ] {
            w.notify_neighbours(x + dx, y + dy, z + dz, self.id);
        }
    }

    /// The wires beside and diagonally above or below (`onBlockAdded` and
    /// `breakBlock`).
    fn notify_wires_around(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        for (dx, dz) in WIRE_SIDES {
            self.notify_wire(w, x + dx, y, z + dz);
        }
        for (dx, dz) in WIRE_SIDES {
            let dy = if normal_cube(w, x + dx, y, z + dz) {
                1
            } else {
                -1
            };
            self.notify_wire(w, x + dx, y + dy, z + dz);
        }
    }

    /// `func_150176_g`: a wire, power source or repeater facing `dir`
    /// (-1: any wire only) there.
    fn connects(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32, dir: i32) -> bool {
        let id = w.block(x, y, z);
        if id == self.id {
            return true;
        }
        let named = |n: &str| w.blocks().id_from_name(n) == Some(id);
        let meta = i32::from(w.metadata(x, y, z)) & 3;
        if named("unpowered_repeater") || named("powered_repeater") {
            // Direction.rotateOpposite.
            let opposite = [2, 3, 0, 1][meta as usize];
            if dir == meta || dir == opposite {
                return true;
            }
            return named("powered_repeater") && dir == meta;
        }
        w.blocks().def(id).is_some_and(|d| d.info.can_provide_power) && dir != -1
    }

    /// The wires in the network a change at `(x, y, z)` can reach, and
    /// what each one's update reads and tells: every block within two of
    /// them must react with ported behaviour.
    fn refuse_network(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        let mut seen = rustc_hash::FxHashSet::default();
        let mut queue = std::collections::VecDeque::new();
        seen.insert((x, y, z));
        queue.push_back((x, y, z));
        while let Some((px, py, pz)) = queue.pop_front() {
            if seen.len() > 1024 {
                return Some("redstone wire network too large");
            }
            if let Some(what) = w
                .check_area_except(px, py, pz, 2, self.id)
                .or_else(|| unported_power_near(w, px, py, pz, 2))
            {
                return Some(what);
            }
            for (dx, dz) in WIRE_SIDES {
                for dy in -1..=1 {
                    let n = (px + dx, py + dy, pz + dz);
                    if w.block(n.0, n.1, n.2) == self.id && seen.insert(n) {
                        queue.push_back(n);
                    }
                }
            }
        }
        None
    }
}

impl BlockBehavior for Wire {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "onNeighborBlockChange"
                | "onBlockAdded"
                | "breakBlock"
                | "getItemDropped"
                | "canPlaceBlockAt"
                | "getCollisionBoundingBoxFromPool"
                | "isProvidingWeakPower"
                | "isProvidingStrongPower"
                | "getItem"
        )
    }

    fn can_place_block_at(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        has_solid_top_surface(w, x, y - 1, z)
            || w.blocks().id_from_name("glowstone") == Some(w.block(x, y - 1, z))
    }

    fn refuse_reaction(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        self.refuse_network(w, x, y, z)
    }

    fn refuse_add(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        self.refuse_network(w, x, y, z)
    }

    fn refuse_break(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        self.refuse_network(w, x, y, z)
    }

    fn on_block_added(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        self.update(w, x, y, z);
        w.notify_neighbours(x, y + 1, z, self.id);
        w.notify_neighbours(x, y - 1, z, self.id);
        self.notify_wires_around(w, x, y, z);
    }

    fn break_block(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, _metadata: u8) {
        for (dx, dy, dz) in [
            (0, 1, 0),
            (0, -1, 0),
            (1, 0, 0),
            (-1, 0, 0),
            (0, 0, 1),
            (0, 0, -1),
        ] {
            w.notify_neighbours(x + dx, y + dy, z + dz, self.id);
        }
        // Vanilla updates the power of the spot the wire left, too.
        self.update(w, x, y, z);
        self.notify_wires_around(w, x, y, z);
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        if self.can_place_block_at(w, x, y, z) {
            self.update(w, x, y, z);
        } else {
            drop_block_as_item(w, self.id, x, y, z, 0, 0);
            set_block_to_air(w, x, y, z);
        }
    }

    fn item_dropped(
        &self,
        _own: u16,
        _w: &mut dyn BlockWorld,
        _metadata: u8,
        _fortune: i32,
    ) -> Option<u16> {
        // Items.redstone.
        Some(331)
    }

    fn weak_power(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32, side: i32) -> i32 {
        if !self.provides() {
            return 0;
        }
        let meta = i32::from(w.metadata(x, y, z));
        if meta == 0 {
            return 0;
        }
        if side == 1 {
            return meta;
        }
        let side_link = |dx: i32, dz: i32, dir: i32| {
            self.connects(w, x + dx, y, z + dz, dir)
                || (!normal_cube(w, x + dx, y, z + dz)
                    && self.connects(w, x + dx, y - 1, z + dz, -1))
        };
        let mut west = side_link(-1, 0, 1);
        let mut east = side_link(1, 0, 3);
        let mut north = side_link(0, -1, 2);
        let mut south = side_link(0, 1, 0);
        if !normal_cube(w, x, y + 1, z) {
            let up = |dx: i32, dz: i32| {
                normal_cube(w, x + dx, y, z + dz) && self.connects(w, x + dx, y + 1, z + dz, -1)
            };
            west |= up(-1, 0);
            east |= up(1, 0);
            north |= up(0, -1);
            south |= up(0, 1);
        }
        // Unconnected it points every way; otherwise along its line.
        if (!north && !east && !west && !south && (2..=5).contains(&side))
            || (side == 2 && north && !west && !east)
            || (side == 3 && south && !west && !east)
            || (side == 4 && west && !north && !south)
            || (side == 5 && east && !north && !south)
        {
            meta
        } else {
            0
        }
    }

    fn strong_power(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32, side: i32) -> i32 {
        if self.provides() {
            self.weak_power(w, x, y, z, side)
        } else {
            0
        }
    }
}

/// `Direction.offsetX` / `offsetZ` by a diode's direction (`meta & 3`):
/// the side its input comes from.
const DIODE_DX: [i32; 4] = [0, -1, 0, 1];
const DIODE_DZ: [i32; 4] = [1, 0, -1, 0];
/// `Direction.directionToFacing`.
const DIODE_FACING: [i32; 4] = [3, 4, 2, 5];

/// `BlockRedstoneDiode.isRedstoneRepeaterBlockID`: a repeater or
/// comparator, powered or not.
fn is_diode(w: &dyn BlockWorld, id: u16) -> bool {
    [
        "unpowered_repeater",
        "powered_repeater",
        "unpowered_comparator",
        "powered_comparator",
    ]
    .iter()
    .any(|n| w.blocks().id_from_name(n) == Some(id))
}

/// `BlockRedstoneRepeater`: passes the power behind it on to the block in
/// front after its delay (1 to 4 redstone ticks), unless a powered
/// repeater or comparator beside it locks it.
#[derive(Debug)]
struct Repeater {
    id: u16,
    powered: bool,
}

impl Repeater {
    fn dir(meta: i32) -> usize {
        (meta & 3) as usize
    }

    /// `func_149901_b`: the delay of the setting.
    fn delay(meta: i32) -> i32 {
        [1, 2, 3, 4][((meta & 12) >> 2) as usize] * 2
    }

    fn other(&self, w: &dyn BlockWorld) -> Option<u16> {
        w.blocks().id_from_name(if self.powered {
            "unpowered_repeater"
        } else {
            "powered_repeater"
        })
    }

    fn powered_id(&self, w: &dyn BlockWorld) -> u16 {
        if self.powered {
            self.id
        } else {
            self.other(w).unwrap_or(self.id)
        }
    }

    /// `getInputStrength`: the power from behind (dust gives its level).
    fn input(w: &dyn BlockWorld, x: i32, y: i32, z: i32, meta: i32) -> i32 {
        let d = Self::dir(meta);
        let (bx, bz) = (x + DIODE_DX[d], z + DIODE_DZ[d]);
        let p = indirect_power_to(w, bx, y, bz, DIODE_FACING[d]);
        if p >= 15 {
            return p;
        }
        let wire = w.blocks().id_from_name("redstone_wire") == Some(w.block(bx, y, bz));
        p.max(if wire {
            i32::from(w.metadata(bx, y, bz))
        } else {
            0
        })
    }

    /// `func_149910_g`: a powered repeater or comparator beside it.
    fn locked(w: &dyn BlockWorld, x: i32, y: i32, z: i32, meta: i32) -> bool {
        let side = |bx: i32, bz: i32, s: i32| {
            if is_diode(w, w.block(bx, y, bz)) {
                strong_power(w, bx, y, bz, s)
            } else {
                0
            }
        };
        let power = match Self::dir(meta) {
            0 | 2 => side(x - 1, z, 4).max(side(x + 1, z, 5)),
            _ => side(x, z + 1, 3).max(side(x, z - 1, 2)),
        };
        power > 0
    }

    /// The block in front and the side of it facing the repeater.
    fn front(x: i32, y: i32, z: i32, meta: i32) -> ((i32, i32, i32), i32) {
        match Self::dir(meta) {
            1 => ((x + 1, y, z), 4),
            3 => ((x - 1, y, z), 5),
            2 => ((x, y, z + 1), 2),
            _ => ((x, y, z - 1), 3),
        }
    }

    /// `func_149911_e`: the block in front and its other neighbours.
    fn notify_front(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let ((fx, fy, fz), side) = Self::front(x, y, z, i32::from(w.metadata(x, y, z)));
        w.notify_block(fx, fy, fz, self.id);
        w.notify_neighbours_except(fx, fy, fz, self.id, side);
    }

    fn refuse_front(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        let ((fx, fy, fz), _) = Self::front(x, y, z, i32::from(w.metadata(x, y, z)));
        w.check_block_reaction(fx, fy, fz)
            .or_else(|| w.check_notify(fx, fy, fz))
    }

    fn notify_all(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        for (dx, dy, dz) in [
            (1, 0, 0),
            (-1, 0, 0),
            (0, 0, 1),
            (0, 0, -1),
            (0, -1, 0),
            (0, 1, 0),
        ] {
            w.notify_neighbours(x + dx, y + dy, z + dz, self.id);
        }
    }

    fn can_stay(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        has_solid_top_surface(w, x, y - 1, z)
    }
}

impl BlockBehavior for Repeater {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "updateTick"
                | "onNeighborBlockChange"
                | "onBlockAdded"
                | "breakBlock"
                | "getItemDropped"
                | "canPlaceBlockAt"
                | "onBlockActivated"
                | "onBlockPlacedBy"
                | "canBlockStay"
                | "isProvidingWeakPower"
                | "isProvidingStrongPower"
                | "onBlockDestroyedByPlayer"
                | "getItem"
        )
    }

    fn can_place_block_at(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        Self::can_stay(w, x, y, z) && default_can_place(w, x, y, z)
    }

    fn refuse_reaction(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        unported_power_near(w, x, y, z, 2).or_else(|| {
            if Self::can_stay(w, x, y, z) {
                None
            } else {
                w.check_reactions(x, y, z, self.id)
            }
        })
    }

    fn refuse_tick(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        unported_power_near(w, x, y, z, 2).or_else(|| Self::refuse_front(w, x, y, z))
    }

    fn refuse_add(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        unported_power_near(w, x, y, z, 2).or_else(|| Self::refuse_front(w, x, y, z))
    }

    fn refuse_break(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        Self::refuse_front(w, x, y, z)
    }

    fn refuse_activate(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        w.check_notify(x, y, z)
    }

    fn on_block_placed_by(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, placer: Placer) {
        let facing = mc_core::math::floor_double(f64::from(placer.yaw * 4.0 / 360.0) + 0.5) & 3;
        let meta = (facing + 2) % 4;
        w.set_metadata_with_notify(x, y, z, meta, 3);
        if Self::input(w, x, y, z, meta) > 0 {
            w.schedule_update(x, y, z, self.id, 1);
        }
    }

    fn on_block_added(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        self.notify_front(w, x, y, z);
    }

    fn break_block(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, _metadata: u8) {
        // The old metadata is still in place while the block goes.
        self.notify_front(w, x, y, z);
    }

    fn on_block_destroyed_by_player(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _metadata: u8,
    ) {
        if self.powered {
            self.notify_all(w, x, y, z);
        }
    }

    fn on_block_activated(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        let meta = i32::from(w.metadata(x, y, z));
        let setting = ((((meta & 12) >> 2) + 1) << 2) & 12;
        w.set_metadata_with_notify(x, y, z, setting | (meta & 3), 3);
        true
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        if !Self::can_stay(w, x, y, z) {
            let meta = w.metadata(x, y, z);
            drop_block_as_item(w, self.id, x, y, z, meta, 0);
            set_block_to_air(w, x, y, z);
            self.notify_all(w, x, y, z);
            return;
        }
        let meta = i32::from(w.metadata(x, y, z));
        if Self::locked(w, x, y, z, meta) {
            return;
        }
        let input = Self::input(w, x, y, z, meta) > 0;
        // Only a change of input (and not one due to run this tick).
        if self.powered == input || w.tick_scheduled_this_tick(x, y, z, self.id) {
            return;
        }
        // func_149912_i: a repeater or comparator in front facing another
        // way goes first.
        let d = Self::dir(meta);
        let (ox, oz) = (x - DIODE_DX[d], z - DIODE_DZ[d]);
        let ahead =
            is_diode(w, w.block(ox, y, oz)) && Self::dir(i32::from(w.metadata(ox, y, oz))) != d;
        let priority = if ahead {
            -3
        } else if self.powered {
            -2
        } else {
            -1
        };
        w.schedule_update_with_priority(x, y, z, self.id, Self::delay(meta), priority);
    }

    fn update_tick(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let meta = i32::from(w.metadata(x, y, z));
        if Self::locked(w, x, y, z, meta) {
            return;
        }
        let input = Self::input(w, x, y, z, meta) > 0;
        let Some(other) = self.other(w) else {
            return;
        };
        if self.powered && !input {
            w.set_block_with_flags(x, y, z, other, meta, 2);
        } else if !self.powered {
            w.set_block_with_flags(x, y, z, other, meta, 2);
            if !input {
                let powered = self.powered_id(w);
                w.schedule_update_with_priority(x, y, z, powered, Self::delay(meta), -1);
            }
        }
    }

    fn item_dropped(
        &self,
        _own: u16,
        _w: &mut dyn BlockWorld,
        _metadata: u8,
        _fortune: i32,
    ) -> Option<u16> {
        // Items.repeater.
        Some(356)
    }

    fn weak_power(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32, side: i32) -> i32 {
        if !self.powered {
            return 0;
        }
        let toward = [3, 4, 2, 5][Self::dir(i32::from(w.metadata(x, y, z)))];
        if side == toward { 15 } else { 0 }
    }

    fn strong_power(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32, side: i32) -> i32 {
        self.weak_power(w, x, y, z, side)
    }
}

/// `BlockTrapDoor.isValidSupportBlock`: an opaque full block, glowstone,
/// a slab or stairs.
fn trapdoor_support(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
    let id = w.block(x, y, z);
    let Some(def) = w.blocks().def(id) else {
        return false;
    };
    (def.material.opaque && def.info.render_as_normal)
        || def.info.name == "minecraft:glowstone"
        || matches!(
            def.info.class,
            "BlockStoneSlab" | "BlockWoodSlab" | "BlockStairs"
        )
}

/// `BlockTrapDoor`: hangs on the side of a block, opened by hand or by
/// power, dropping when its block goes.
#[derive(Debug)]
struct TrapDoor {
    id: u16,
    iron: bool,
}

impl TrapDoor {
    /// The block it hangs on.
    fn support(meta: i32, x: i32, z: i32) -> (i32, i32) {
        match meta & 3 {
            0 => (x, z + 1),
            1 => (x, z - 1),
            2 => (x + 1, z),
            _ => (x - 1, z),
        }
    }

    /// `func_150120_a`: opens or closes for power, with the door sound.
    fn set_open(w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, open: bool) {
        let meta = i32::from(w.metadata(x, y, z));
        if (meta & 4 > 0) != open {
            w.set_metadata_with_notify(x, y, z, meta ^ 4, 2);
            w.play_aux_sfx(false, 1003, x, y, z, 0);
        }
    }
}

impl BlockBehavior for TrapDoor {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "onNeighborBlockChange"
                | "canPlaceBlockOnSide"
                | "onBlockActivated"
                | "onBlockPlaced"
                // An empty override.
                | "onBlockClicked"
                | "getCollisionBoundingBoxFromPool"
                | "setBlockBoundsBasedOnState"
                | "collisionRayTrace"
        )
    }

    fn can_place_block_on_side(
        &self,
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        side: i32,
    ) -> bool {
        let (sx, sz) = match side {
            2 => (x, z + 1),
            3 => (x, z - 1),
            4 => (x + 1, z),
            5 => (x - 1, z),
            _ => return false,
        };
        trapdoor_support(w, sx, y, sz)
    }

    fn on_block_placed(&self, side: i32, hit: (f32, f32, f32), _metadata: i32) -> i32 {
        let mut meta = match side {
            3 => 1,
            4 => 2,
            5 => 3,
            _ => 0,
        };
        if side != 1 && side != 0 && hit.1 > 0.5 {
            meta |= 8;
        }
        meta
    }

    fn refuse_reaction(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        unported_power_near(w, x, y, z, 2).or_else(|| w.check_reactions(x, y, z, self.id))
    }

    fn on_block_activated_by(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _player: Placer,
    ) -> bool {
        if self.iron {
            return true;
        }
        let meta = i32::from(w.metadata(x, y, z));
        w.set_metadata_with_notify(x, y, z, meta ^ 4, 2);
        w.play_aux_sfx(true, 1003, x, y, z, 0);
        true
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        neighbor: u16,
    ) {
        let meta = i32::from(w.metadata(x, y, z));
        let (sx, sz) = Self::support(meta, x, z);
        if !trapdoor_support(w, sx, y, sz) {
            set_block_to_air(w, x, y, z);
            drop_block_as_item(w, self.id, x, y, z, meta as u8, 0);
        }
        // Vanilla goes on, even where the trap door just went.
        let powered = indirectly_powered(w, x, y, z);
        let neighbour_powers = w
            .blocks()
            .def(neighbor)
            .is_some_and(|d| d.info.can_provide_power);
        if powered || neighbour_powers {
            Self::set_open(w, x, y, z, powered);
        }
    }
}

/// `BlockFenceGate`: swings open away from the player who opens it, or by
/// power.
#[derive(Debug)]
struct FenceGate;

impl FenceGate {
    fn facing(yaw: f32) -> i32 {
        (mc_core::math::floor_double(f64::from(yaw * 4.0 / 360.0) + 0.5) & 3) % 4
    }
}

impl BlockBehavior for FenceGate {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "canPlaceBlockAt"
                | "getCollisionBoundingBoxFromPool"
                | "setBlockBoundsBasedOnState"
                | "onBlockPlacedBy"
                | "onBlockActivated"
                | "onNeighborBlockChange"
        )
    }

    fn can_place_block_at(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        w.blocks()
            .def(w.block(x, y - 1, z))
            .is_some_and(|d| d.material.solid)
            && default_can_place(w, x, y, z)
    }

    fn on_block_placed_by(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, placer: Placer) {
        w.set_metadata_with_notify(x, y, z, Self::facing(placer.yaw), 2);
    }

    fn refuse_reaction(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        unported_power_near(w, x, y, z, 2)
    }

    fn on_block_activated_by(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        player: Placer,
    ) -> bool {
        let mut meta = i32::from(w.metadata(x, y, z));
        if meta & 4 != 0 {
            w.set_metadata_with_notify(x, y, z, meta & !4, 2);
        } else {
            // It opens away from the player.
            let facing = Self::facing(player.yaw);
            if meta & 3 == (facing + 2) % 4 {
                meta = facing;
            }
            w.set_metadata_with_notify(x, y, z, meta | 4, 2);
        }
        w.play_aux_sfx(true, 1003, x, y, z, 0);
        true
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        neighbor: u16,
    ) {
        let meta = i32::from(w.metadata(x, y, z));
        let powered = indirectly_powered(w, x, y, z);
        let neighbour_powers = w
            .blocks()
            .def(neighbor)
            .is_some_and(|d| d.info.can_provide_power);
        if !(powered || neighbour_powers) {
            return;
        }
        let open = meta & 4 != 0;
        if powered && !open {
            w.set_metadata_with_notify(x, y, z, meta | 4, 2);
            w.play_aux_sfx(false, 1003, x, y, z, 0);
        } else if !powered && open {
            w.set_metadata_with_notify(x, y, z, meta & !4, 2);
            w.play_aux_sfx(false, 1003, x, y, z, 0);
        }
    }
}

/// Which entities a pressure plate feels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlateKind {
    /// `Sensitivity.everything` (wooden): any entity.
    Everything,
    /// `Sensitivity.mobs` (stone): living entities (players; mobs are not
    /// ported).
    Mobs,
    /// `BlockPressurePlateWeighted` with its maximum count (gold 15, iron
    /// 150).
    Weighted(i32),
}

/// `BlockBasePressurePlate` and its subclasses: pressed while entities
/// stand on it, checked again every second (half a second when weighted).
#[derive(Debug)]
struct Plate {
    id: u16,
    kind: PlateKind,
}

impl Plate {
    fn power_from_meta(&self, meta: i32) -> i32 {
        match self.kind {
            PlateKind::Weighted(_) => meta,
            _ => {
                if meta == 1 {
                    15
                } else {
                    0
                }
            }
        }
    }

    fn meta_from_power(&self, power: i32) -> i32 {
        match self.kind {
            PlateKind::Weighted(_) => power,
            _ => i32::from(power > 0),
        }
    }

    fn tick_rate_of(&self) -> i32 {
        match self.kind {
            PlateKind::Weighted(_) => 10,
            _ => 20,
        }
    }

    /// `getSensitiveAABB`.
    fn sensitive_box(x: i32, y: i32, z: i32) -> mc_core::math::AxisAlignedBB {
        let e = 0.125_f32;
        mc_core::math::AxisAlignedBB::new(
            f64::from(x as f32 + e),
            f64::from(y),
            f64::from(z as f32 + e),
            f64::from((x + 1) as f32 - e),
            f64::from(y) + 0.25,
            f64::from((z + 1) as f32 - e),
        )
    }

    /// `getPlateState`.
    fn state(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> i32 {
        let bb = Self::sensitive_box(x, y, z);
        match self.kind {
            PlateKind::Everything => {
                if w.entities_touching(&bb, false) > 0 {
                    15
                } else {
                    0
                }
            }
            PlateKind::Mobs => {
                if w.entities_touching(&bb, true) > 0 {
                    15
                } else {
                    0
                }
            }
            PlateKind::Weighted(max) => {
                let count = i32::try_from(w.entities_touching(&bb, false))
                    .unwrap_or(i32::MAX)
                    .min(max);
                if count <= 0 {
                    0
                } else {
                    let share = count.min(max) as f32 / max as f32;
                    mc_core::math::ceiling_float_int(share * 15.0)
                }
            }
        }
    }

    /// `updateNeighbors`: around the plate and the block it is on.
    fn notify(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        w.notify_neighbours(x, y, z, self.id);
        w.notify_neighbours(x, y - 1, z, self.id);
    }

    fn refuse_notify(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        w.check_notify(x, y, z)
            .or_else(|| w.check_notify(x, y - 1, z))
    }

    /// `setStateIfMobInteractsWithPlate(power)`.
    fn update_state(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, power: i32) {
        let now = self.state(w, x, y, z);
        let (was_on, is_on) = (power > 0, now > 0);
        if power != now {
            w.set_metadata_with_notify(x, y, z, self.meta_from_power(now), 2);
            self.notify(w, x, y, z);
        }
        let pitch = if !is_on && was_on {
            Some(0.5)
        } else if is_on && !was_on {
            Some(0.6)
        } else {
            None
        };
        if let Some(pitch) = pitch {
            w.play_sound(
                "random.click",
                f64::from(x) + 0.5,
                f64::from(y) + 0.1,
                f64::from(z) + 0.5,
                0.3,
                pitch,
            );
        }
        if is_on {
            w.schedule_update(x, y, z, self.id, self.tick_rate_of());
        }
    }

    fn can_stay(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        let below = w.block(x, y - 1, z);
        // BlockFence.isFence: fences and nether brick fences.
        has_solid_top_surface(w, x, y - 1, z)
            || ["fence", "nether_brick_fence"]
                .iter()
                .any(|n| w.blocks().id_from_name(n) == Some(below))
    }
}

impl BlockBehavior for Plate {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "updateTick"
                | "onNeighborBlockChange"
                | "breakBlock"
                | "canPlaceBlockAt"
                | "getCollisionBoundingBoxFromPool"
                | "setBlockBoundsBasedOnState"
                | "onEntityCollidedWithBlock"
                | "isProvidingWeakPower"
                | "isProvidingStrongPower"
                // Pistons are not ported.
                | "getMobilityFlag"
                | "tickRate"
        )
    }

    fn tick_rate(&self, _w: &dyn BlockWorld) -> i32 {
        self.tick_rate_of()
    }

    fn can_place_block_at(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        Self::can_stay(w, x, y, z) && default_can_place(w, x, y, z)
    }

    fn refuse_reaction(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        if Self::can_stay(w, x, y, z) {
            None
        } else {
            // It drops (and, when on, tells its block's neighbours).
            w.check_reactions(x, y, z, self.id)
                .or_else(|| w.check_reactions(x, y - 1, z, self.id))
        }
    }

    fn refuse_break(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        if self.power_from_meta(i32::from(w.metadata(x, y, z))) > 0 {
            Self::refuse_notify(w, x, y, z)
        } else {
            None
        }
    }

    fn refuse_tick(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        Self::refuse_notify(w, x, y, z)
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        if !Self::can_stay(w, x, y, z) {
            let meta = w.metadata(x, y, z);
            drop_block_as_item(w, self.id, x, y, z, meta, 0);
            set_block_to_air(w, x, y, z);
        }
    }

    fn update_tick(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let power = self.power_from_meta(i32::from(w.metadata(x, y, z)));
        if power > 0 {
            self.update_state(w, x, y, z, power);
        }
    }

    fn on_entity_collided(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let power = self.power_from_meta(i32::from(w.metadata(x, y, z)));
        if power == 0 && Self::refuse_notify(w, x, y, z).is_none() {
            self.update_state(w, x, y, z, power);
        }
    }

    fn break_block(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, metadata: u8) {
        if self.power_from_meta(i32::from(metadata)) > 0 {
            self.notify(w, x, y, z);
        }
    }

    fn weak_power(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32, _side: i32) -> i32 {
        self.power_from_meta(i32::from(w.metadata(x, y, z)))
    }

    fn strong_power(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32, side: i32) -> i32 {
        if side == 1 {
            self.power_from_meta(i32::from(w.metadata(x, y, z)))
        } else {
            0
        }
    }
}

/// `Facing.offsetsXForSide` etc. by a piston facing (clamped to 0..5).
fn facing_offset(facing: i32) -> (i32, i32, i32) {
    crate::tile::FACING_OFFSETS[facing.clamp(0, 5) as usize]
}

fn is_piston(w: &dyn BlockWorld, id: u16) -> bool {
    ["piston", "sticky_piston"]
        .iter()
        .any(|n| w.blocks().id_from_name(n) == Some(id))
}

fn moving_id(w: &dyn BlockWorld) -> u16 {
    w.blocks().id_from_name("piston_extension").unwrap_or(36)
}

/// `TileEntityPiston.clearPistonTileEntity`: a block still moving there
/// lands at once.
fn clear_piston(w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
    let Some(t) = w.piston_tile(x, y, z) else {
        return;
    };
    if t.last_progress >= 1.0 {
        return;
    }
    w.remove_piston_tile(x, y, z);
    if w.block(x, y, z) == moving_id(w) {
        w.set_block_with_flags(x, y, z, t.block, i32::from(t.meta), 3);
        w.notify_block(x, y, z, t.block);
    }
}

/// `BlockPistonBase` (normal and sticky): pushes up to twelve blocks one
/// step when powered (through block events), pulls one back when sticky.
#[derive(Debug)]
struct PistonBase {
    id: u16,
    sticky: bool,
}

impl PistonBase {
    /// `isIndirectlyPowered`: power from any side but its front, or from
    /// around the block above it.
    fn powered(w: &dyn BlockWorld, x: i32, y: i32, z: i32, facing: i32) -> bool {
        let p = |x: i32, y: i32, z: i32, side: i32| indirect_power_to(w, x, y, z, side) > 0;
        (facing != 0 && p(x, y - 1, z, 0))
            || (facing != 1 && p(x, y + 1, z, 1))
            || (facing != 2 && p(x, y, z - 1, 2))
            || (facing != 3 && p(x, y, z + 1, 3))
            || (facing != 5 && p(x + 1, y, z, 5))
            || (facing != 4 && p(x - 1, y, z, 4))
            || p(x, y, z, 0)
            || p(x, y + 2, z, 1)
            || p(x, y + 1, z - 1, 2)
            || p(x, y + 1, z + 1, 3)
            || p(x - 1, y + 1, z, 4)
            || p(x + 1, y + 1, z, 5)
    }

    /// `canPushBlock(block, x, y, z, destroyable)`.
    fn can_push(w: &dyn BlockWorld, id: u16, x: i32, y: i32, z: i32, destroyable: bool) -> bool {
        let Some(def) = w.blocks().def(id) else {
            return false;
        };
        if def.info.name == "minecraft:obsidian" {
            return false;
        }
        if is_piston(w, id) {
            if w.metadata(x, y, z) & 8 != 0 {
                return false;
            }
        } else {
            if def.info.hardness == -1.0 {
                return false;
            }
            match def.info.mobility {
                2 => return false,
                1 => return destroyable,
                _ => {}
            }
        }
        !def.info.has_tile_entity
    }

    /// `canExtend` / the first loop of `tryExtend`: the blocks in front
    /// that would move (and one a destroyable block where the line ends,
    /// if any), or `None` when it cannot extend.
    #[allow(clippy::type_complexity)]
    fn line(
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        facing: i32,
    ) -> Option<(Vec<(i32, i32, i32)>, Option<(i32, i32, i32)>)> {
        let (dx, dy, dz) = facing_offset(facing);
        let (mut cx, mut cy, mut cz) = (x + dx, y + dy, z + dz);
        let mut moved = Vec::new();
        for n in 0..13 {
            if cy <= 0 || cy >= 255 {
                return None;
            }
            let id = w.block(cx, cy, cz);
            if w.blocks().fast(id).is_air {
                return Some((moved, None));
            }
            if !Self::can_push(w, id, cx, cy, cz, true) {
                return None;
            }
            if w.blocks().def(id).is_some_and(|d| d.info.mobility == 1) {
                return Some((moved, Some((cx, cy, cz))));
            }
            if n == 12 {
                return None;
            }
            moved.push((cx, cy, cz));
            cx += dx;
            cy += dy;
            cz += dz;
        }
        Some((moved, None))
    }

    /// `updatePistonState`.
    fn update_state(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let meta = i32::from(w.metadata(x, y, z));
        let facing = meta & 7;
        if facing == 7 {
            return;
        }
        let powered = Self::powered(w, x, y, z, facing);
        let extended = meta & 8 != 0;
        if powered && !extended {
            if Self::line(w, x, y, z, facing).is_some() {
                w.add_block_event(x, y, z, self.id, 0, facing);
            }
        } else if !powered && extended {
            w.set_metadata_with_notify(x, y, z, facing, 2);
            w.add_block_event(x, y, z, self.id, 1, facing);
        }
    }

    /// `tryExtend`: the blocks move into piston tile entities, the head in
    /// front, then each moved block's old spot tells its neighbours.
    fn try_extend(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, facing: i32) -> bool {
        let Some((moved, destroyed)) = Self::line(w, x, y, z, facing) else {
            return false;
        };
        if let Some((dx_, dy_, dz_)) = destroyed {
            let meta = w.metadata(dx_, dy_, dz_);
            let id = w.block(dx_, dy_, dz_);
            drop_block_as_item(w, id, dx_, dy_, dz_, meta, 0);
            set_block_to_air(w, dx_, dy_, dz_);
        }
        let (dx, dy, dz) = facing_offset(facing);
        // The end of the line: one past the last moved block.
        let (ex, ey, ez) = moved
            .last()
            .map_or((x + dx, y + dy, z + dz), |&(mx, my, mz)| {
                (mx + dx, my + dy, mz + dz)
            });
        let moving = moving_id(w);
        let head = w.blocks().id_from_name("piston_head").unwrap_or(34);
        let mut carried = Vec::new();
        let (mut cx, mut cy, mut cz) = (ex, ey, ez);
        while (cx, cy, cz) != (x, y, z) {
            let (bx, by, bz) = (cx - dx, cy - dy, cz - dz);
            let id = w.block(bx, by, bz);
            let meta = i32::from(w.metadata(bx, by, bz));
            if id == self.id && (bx, by, bz) == (x, y, z) {
                let m = facing | if self.sticky { 8 } else { 0 };
                w.set_block_with_flags(cx, cy, cz, moving, m, 4);
                w.set_piston_tile(
                    cx,
                    cy,
                    cz,
                    crate::tile::PistonTile::new(head, m, facing, true, false),
                );
            } else {
                w.set_block_with_flags(cx, cy, cz, moving, meta, 4);
                w.set_piston_tile(
                    cx,
                    cy,
                    cz,
                    crate::tile::PistonTile::new(id, meta, facing, true, false),
                );
            }
            carried.push(id);
            (cx, cy, cz) = (bx, by, bz);
        }
        let (mut cx, mut cy, mut cz) = (ex, ey, ez);
        let mut i = 0;
        while (cx, cy, cz) != (x, y, z) {
            let (bx, by, bz) = (cx - dx, cy - dy, cz - dz);
            w.notify_neighbours(bx, by, bz, carried[i]);
            i += 1;
            (cx, cy, cz) = (bx, by, bz);
        }
        true
    }
}

impl BlockBehavior for PistonBase {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "onNeighborBlockChange"
                | "onBlockAdded"
                | "onBlockActivated"
                | "onBlockPlacedBy"
                | "getCollisionBoundingBoxFromPool"
                | "addCollisionBoxesToList"
                | "setBlockBoundsBasedOnState"
                | "onBlockEventReceived"
        )
    }

    fn on_block_placed_by(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, placer: Placer) {
        let facing = determine_orientation(x, y, z, placer);
        w.set_metadata_with_notify(x, y, z, facing, 2);
        self.update_state(w, x, y, z);
    }

    fn on_block_added(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        if w.piston_tile(x, y, z).is_none() {
            self.update_state(w, x, y, z);
        }
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        self.update_state(w, x, y, z);
    }

    fn refuse_reaction(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        unported_power_near(w, x, y + 1, z, 2).or_else(|| unported_power_near(w, x, y, z, 2))
    }

    fn refuse_add(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        self.refuse_reaction(w, x, y, z)
    }

    fn refuse_block_event(
        &self,
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        id: i32,
        param: i32,
    ) -> Option<&'static str> {
        let moving = moving_id(w);
        let (dx, dy, dz) = facing_offset(param);
        if id == 0 {
            let (moved, destroyed) = Self::line(w, x, y, z, param)?;
            if let Some((ax, ay, az)) = destroyed {
                if let Some(what) = w.check_edit(ax, ay, az, 0) {
                    return Some(what);
                }
            }
            let mut spots = vec![(x + dx, y + dy, z + dz)];
            spots.extend(
                moved
                    .iter()
                    .map(|&(mx, my, mz)| (mx + dx, my + dy, mz + dz)),
            );
            for &(mx, my, mz) in &moved {
                let def = w.blocks().def(w.block(mx, my, mz))?;
                if !crate::tile::stored_box_ported(def) {
                    return Some("moving collision of the pushed block not ported");
                }
            }
            for (sx, sy, sz) in spots {
                if let Some(what) = w.check_edit(sx, sy, sz, moving) {
                    return Some(what);
                }
            }
            return w.check_notify(x, y, z);
        }
        let front = (x + dx, y + dy, z + dz);
        if let Some(t) = w.piston_tile(front.0, front.1, front.2) {
            if let Some(what) = w.check_edit(front.0, front.1, front.2, t.block) {
                return Some(what);
            }
        }
        if let Some(what) = w.check_edit(x, y, z, moving) {
            return Some(what);
        }
        let far = (x + 2 * dx, y + 2 * dy, z + 2 * dz);
        if self.sticky {
            let def = w.blocks().def(w.block(far.0, far.1, far.2))?;
            if !crate::tile::stored_box_ported(def) {
                return Some("moving collision of the pulled block not ported");
            }
            if let Some(what) = w
                .check_edit(far.0, far.1, far.2, 0)
                .or_else(|| w.check_edit(front.0, front.1, front.2, moving))
            {
                return Some(what);
            }
            if let Some(t) = w.piston_tile(far.0, far.1, far.2) {
                if let Some(what) = w.check_edit(far.0, far.1, far.2, t.block) {
                    return Some(what);
                }
            }
        }
        w.check_edit(front.0, front.1, front.2, 0)
    }

    fn on_block_event(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        id: i32,
        param: i32,
    ) -> bool {
        let powered = Self::powered(w, x, y, z, param);
        if powered && id == 1 {
            w.set_metadata_with_notify(x, y, z, param | 8, 2);
            return false;
        }
        if !powered && id == 0 {
            return false;
        }
        if id == 0 {
            if !self.try_extend(w, x, y, z, param) {
                return false;
            }
            w.set_metadata_with_notify(x, y, z, param | 8, 2);
            let pitch = w.rand().next_float() * 0.25 + 0.6;
            w.play_sound(
                "tile.piston.out",
                f64::from(x) + 0.5,
                f64::from(y) + 0.5,
                f64::from(z) + 0.5,
                0.5,
                pitch,
            );
        } else if id == 1 {
            let (dx, dy, dz) = facing_offset(param);
            let front = (x + dx, y + dy, z + dz);
            clear_piston(w, front.0, front.1, front.2);
            let moving = moving_id(w);
            w.set_block_with_flags(x, y, z, moving, param, 3);
            w.set_piston_tile(
                x,
                y,
                z,
                crate::tile::PistonTile::new(self.id, param, param, false, true),
            );
            let mut sound_at = (x, y, z);
            if self.sticky {
                let far = (x + 2 * dx, y + 2 * dy, z + 2 * dz);
                let mut block = w.block(far.0, far.1, far.2);
                let mut meta = i32::from(w.metadata(far.0, far.1, far.2));
                let mut pulled = false;
                if block == moving
                    && let Some(t) = w.piston_tile(far.0, far.1, far.2)
                    && i32::from(t.facing) == param
                    && t.extending
                {
                    clear_piston(w, far.0, far.1, far.2);
                    block = t.block;
                    meta = i32::from(t.meta);
                    pulled = true;
                }
                let movable = !w.blocks().fast(block).is_air
                    && Self::can_push(w, block, far.0, far.1, far.2, false)
                    && (w.blocks().def(block).is_some_and(|d| d.info.mobility == 0)
                        || is_piston(w, block));
                if !pulled && movable {
                    sound_at = front;
                    w.set_block_with_flags(front.0, front.1, front.2, moving, meta, 3);
                    w.set_piston_tile(
                        front.0,
                        front.1,
                        front.2,
                        crate::tile::PistonTile::new(block, meta, param, false, false),
                    );
                    set_block_to_air(w, far.0, far.1, far.2);
                } else if !pulled {
                    set_block_to_air(w, front.0, front.1, front.2);
                }
            } else {
                set_block_to_air(w, front.0, front.1, front.2);
            }
            let pitch = w.rand().next_float() * 0.15 + 0.6;
            let (sx, sy, sz) = sound_at;
            w.play_sound(
                "tile.piston.in",
                f64::from(sx) + 0.5,
                f64::from(sy) + 0.5,
                f64::from(sz) + 0.5,
                0.5,
                pitch,
            );
        }
        true
    }
}

/// `BlockPistonExtension`: the head of an extended piston.
#[derive(Debug)]
struct PistonHead {
    id: u16,
}

impl PistonHead {
    /// The piston it belongs to.
    fn base(_w: &dyn BlockWorld, x: i32, y: i32, z: i32, meta: i32) -> (i32, i32, i32) {
        let (dx, dy, dz) = facing_offset(meta & 7);
        (x - dx, y - dy, z - dz)
    }
}

impl BlockBehavior for PistonHead {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "onNeighborBlockChange"
                | "breakBlock"
                | "quantityDropped"
                | "canPlaceBlockOnSide"
                | "canPlaceBlockAt"
                | "addCollisionBoxesToList"
                | "setBlockBoundsBasedOnState"
                | "onBlockHarvested"
                | "getItem"
        )
    }

    fn can_place_block_at(&self, _w: &dyn BlockWorld, _x: i32, _y: i32, _z: i32) -> bool {
        false
    }

    fn can_place_block_on_side(
        &self,
        _w: &dyn BlockWorld,
        _x: i32,
        _y: i32,
        _z: i32,
        _side: i32,
    ) -> bool {
        false
    }

    fn quantity_dropped(&self, _w: &mut dyn BlockWorld, _metadata: u8, _fortune: i32) -> i32 {
        0
    }

    fn on_block_harvested(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        metadata: u8,
        creative: bool,
    ) {
        if creative {
            let (bx, by, bz) = Self::base(w, x, y, z, i32::from(metadata));
            if is_piston(w, w.block(bx, by, bz)) {
                set_block_to_air(w, bx, by, bz);
            }
        }
    }

    fn refuse_break(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        let (bx, by, bz) = Self::base(w, x, y, z, i32::from(w.metadata(x, y, z)));
        if is_piston(w, w.block(bx, by, bz)) {
            w.check_edit(bx, by, bz, 0)
        } else {
            None
        }
    }

    fn break_block(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, metadata: u8) {
        let (bx, by, bz) = Self::base(w, x, y, z, i32::from(metadata));
        let base = w.block(bx, by, bz);
        if is_piston(w, base) {
            let m = w.metadata(bx, by, bz);
            if m & 8 != 0 {
                drop_block_as_item(w, base, bx, by, bz, m, 0);
                set_block_to_air(w, bx, by, bz);
            }
        }
    }

    fn refuse_reaction(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        let (bx, by, bz) = Self::base(w, x, y, z, i32::from(w.metadata(x, y, z)));
        if is_piston(w, w.block(bx, by, bz)) {
            unported_power_near(w, bx, by + 1, bz, 2)
                .or_else(|| unported_power_near(w, bx, by, bz, 2))
        } else {
            w.check_reactions(x, y, z, self.id)
        }
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        neighbor: u16,
    ) {
        let (bx, by, bz) = Self::base(w, x, y, z, i32::from(w.metadata(x, y, z)));
        let base = w.block(bx, by, bz);
        if is_piston(w, base) {
            if let Some(b) = w.blocks().behavior(base).cloned() {
                b.on_neighbor_block_change(w, bx, by, bz, neighbor);
            }
        } else {
            set_block_to_air(w, x, y, z);
        }
    }
}

/// `BlockPistonMoving`: the spot a block moves through, carrying its
/// `TileEntityPiston`.
#[derive(Debug)]
struct PistonMoving;

impl BlockBehavior for PistonMoving {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "onNeighborBlockChange"
                | "onBlockAdded"
                | "breakBlock"
                | "getItemDropped"
                | "dropBlockAsItemWithChance"
                | "canPlaceBlockOnSide"
                | "canPlaceBlockAt"
                | "onBlockActivated"
                | "getCollisionBoundingBoxFromPool"
                | "setBlockBoundsBasedOnState"
                | "onBlockEventReceived"
                | "getItem"
                | "createNewTileEntity"
        )
    }

    fn can_place_block_at(&self, _w: &dyn BlockWorld, _x: i32, _y: i32, _z: i32) -> bool {
        false
    }

    fn can_place_block_on_side(
        &self,
        _w: &dyn BlockWorld,
        _x: i32,
        _y: i32,
        _z: i32,
        _side: i32,
    ) -> bool {
        false
    }

    fn on_block_activated(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        if w.piston_tile(x, y, z).is_none() {
            set_block_to_air(w, x, y, z);
            true
        } else {
            false
        }
    }

    fn break_block(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, _metadata: u8) {
        // While it is being replaced the spot no longer holds a moving
        // block, so this only removes the tile entity.
        clear_piston(w, x, y, z);
    }

    fn drop_as_item(
        &self,
        _own: u16,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _meta: u8,
        _fortune: i32,
    ) -> bool {
        if let Some(t) = w.piston_tile(x, y, z) {
            drop_block_as_item(w, t.block, x, y, z, t.meta, 0);
        }
        true
    }

    fn item_dropped(
        &self,
        _own: u16,
        _w: &mut dyn BlockWorld,
        _metadata: u8,
        _fortune: i32,
    ) -> Option<u16> {
        None
    }
}

/// `BlockJukebox` + `TileEntityJukebox`: holds a record (metadata 1),
/// ejects it on a right-click or when broken; comparators read the
/// record's number.
#[derive(Debug)]
struct Jukebox {
    id: u16,
}

impl Jukebox {
    /// `func_149925_e`: the record pops out (aux effect 1005 with 0 stops
    /// the music), the jukebox empties (metadata 0) and the record flies
    /// out as an item.
    fn eject(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let Some(tile) = w.jukebox_tile(x, y, z) else {
            return;
        };
        let Some(record) = tile.record else {
            return;
        };
        w.play_aux_sfx(false, 1005, x, y, z, 0);
        // World.playRecord(null): nothing on a server.
        w.set_jukebox_tile(
            x,
            y,
            z,
            crate::tile::JukeboxTile {
                record: None,
                ..tile
            },
        );
        notify_comparators(w, x, y, z, self.id);
        w.set_metadata_with_notify(x, y, z, 0, 2);
        let f = 0.7_f32;
        let dx = f64::from(w.rand().next_float() * f) + f64::from(1.0 - f) * 0.5;
        let dy = f64::from(w.rand().next_float() * f) + f64::from(1.0 - f) * 0.2 + 0.6;
        let dz = f64::from(w.rand().next_float() * f) + f64::from(1.0 - f) * 0.5;
        w.drop_item(
            f64::from(x) + dx,
            f64::from(y) + dy,
            f64::from(z) + dz,
            record,
        );
    }

    /// `func_149926_b` (from `ItemRecord.onItemUse`): a copy of the stack
    /// goes in and the jukebox is marked full (metadata 1).
    pub(crate) fn insert(
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        record: crate::item::ItemStack,
    ) {
        let Some(tile) = w.jukebox_tile(x, y, z) else {
            return;
        };
        let id = w.block(x, y, z);
        w.set_jukebox_tile(
            x,
            y,
            z,
            crate::tile::JukeboxTile {
                record: Some(record),
                ..tile
            },
        );
        notify_comparators(w, x, y, z, id);
        w.set_metadata_with_notify(x, y, z, 1, 2);
    }
}

impl BlockBehavior for Jukebox {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "onBlockAdded"
                | "breakBlock"
                | "dropBlockAsItemWithChance"
                | "onBlockActivated"
                | "onBlockEventReceived"
                | "createNewTileEntity"
                | "hasComparatorInputOverride"
                | "getComparatorInputOverride"
        )
    }

    fn on_block_added(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        // Chunk.func_150807_a: a new, empty TileEntityJukebox.
        if w.jukebox_tile(x, y, z).is_none() {
            w.set_jukebox_tile(x, y, z, crate::tile::JukeboxTile::new(None));
        }
    }

    fn break_block(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, _metadata: u8) {
        self.eject(w, x, y, z);
        w.remove_jukebox_tile(x, y, z);
    }

    fn on_block_activated(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        if w.metadata(x, y, z) == 0 {
            return false;
        }
        self.eject(w, x, y, z);
        true
    }

    fn comparator_input_override(
        &self,
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _side: i32,
    ) -> i32 {
        // The record's id + 1 - record_13's id (1 for "13" .. 12 for "wait").
        let record_13 = w
            .items()
            .unwrap_or(fallback_items())
            .id_of("record_13")
            .map_or(0, i32::from);
        w.jukebox_tile(x, y, z)
            .and_then(|t| t.record)
            .map_or(0, |r| i32::from(r.item) + 1 - record_13)
    }
}

/// `ItemRecord.onItemUse` on a jukebox: an empty jukebox takes a copy of
/// the stack (aux effect 1005 with the record's id plays it); whether it
/// was used.
pub fn use_record(
    w: &mut dyn BlockWorld,
    x: i32,
    y: i32,
    z: i32,
    stack: &mut crate::item::ItemStack,
) -> bool {
    if w.blocks().id_from_name("jukebox") != Some(w.block(x, y, z)) || w.metadata(x, y, z) != 0 {
        return false;
    }
    Jukebox::insert(w, x, y, z, stack.clone());
    w.play_aux_sfx(false, 1005, x, y, z, i32::from(stack.item));
    stack.size -= 1;
    true
}

/// `BlockCauldron`: holds 0..=3 levels of water (its metadata). A water
/// bucket fills it, a glass bottle takes a level as a water bottle, and
/// leather armour loses its colour for a level; a burning entity low enough
/// in the water is put out for a level. Comparators read the level. Rain
/// (`fillWithRain`) is not ported: there is no weather yet.
#[derive(Debug)]
struct Cauldron;

impl Cauldron {
    /// `func_150024_a` (`setWaterLevel`): the level clamped to 0..=3, and
    /// `func_147453_f` for the comparators around.
    fn set_water_level(w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, level: i32) {
        let id = w.block(x, y, z);
        w.set_metadata_with_notify(x, y, z, level.clamp(0, 3), 2);
        notify_comparators(w, x, y, z, id);
    }

    fn item(w: &dyn BlockWorld, name: &str) -> Option<u16> {
        w.items().unwrap_or(fallback_items()).id_of(name)
    }
}

/// `BlockCauldron.onEntityCollidedWithBlock` for an entity whose box
/// starts at `min_y`: a burning entity at or below the water line of a
/// filled cauldron is put out (`extinguish`) and the cauldron loses a
/// level. Whether it was put out.
pub fn cauldron_extinguish(
    w: &mut dyn BlockWorld,
    x: i32,
    y: i32,
    z: i32,
    min_y: f64,
    burning: bool,
) -> bool {
    let level = i32::from(w.metadata(x, y, z));
    let surface = y as f32 + (6.0 + (3 * level) as f32) / 16.0;
    if !(burning && level > 0 && min_y <= f64::from(surface)) {
        return false;
    }
    Cauldron::set_water_level(w, x, y, z, level - 1);
    true
}

impl BlockBehavior for Cauldron {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "getItemDropped"
                | "onBlockActivated"
                | "addCollisionBoxesToList"
                | "onEntityCollidedWithBlock"
                | "getItem"
                | "hasComparatorInputOverride"
                | "getComparatorInputOverride"
        )
    }

    fn item_dropped(
        &self,
        _own: u16,
        w: &mut dyn BlockWorld,
        _metadata: u8,
        _fortune: i32,
    ) -> Option<u16> {
        Self::item(w, "cauldron")
    }

    fn comparator_input_override(
        &self,
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _side: i32,
    ) -> i32 {
        i32::from(w.metadata(x, y, z))
    }

    fn on_block_activated(&self, _w: &mut dyn BlockWorld, _x: i32, _y: i32, _z: i32) -> bool {
        // An empty hand.
        true
    }

    fn on_block_activated_holding(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        player: &mut ActingPlayer<'_>,
    ) -> bool {
        let Some(stack) = player.held.as_mut() else {
            return true;
        };
        let level = i32::from(w.metadata(x, y, z));
        if Some(stack.item) == Self::item(w, "water_bucket") {
            if level < 3 {
                if !player.creative
                    && let Some(bucket) = Self::item(w, "bucket")
                {
                    *player.held = Some(crate::item::ItemStack::new(bucket, 1, 0));
                }
                Self::set_water_level(w, x, y, z, 3);
            }
            return true;
        }
        if Some(stack.item) == Self::item(w, "glass_bottle") {
            if level > 0 {
                if !player.creative {
                    if let Some(potion) = Self::item(w, "potion") {
                        let potion = crate::item::ItemStack::new(potion, 1, 0);
                        let mut given = potion.clone();
                        let items = w.items().unwrap_or(fallback_items());
                        if !player.inventory.add_item_stack(&mut given, items, false) {
                            w.spawn_item(
                                f64::from(x) + 0.5,
                                f64::from(y) + 1.5,
                                f64::from(z) + 0.5,
                                potion,
                            );
                        }
                    }
                    stack.size -= 1;
                    if stack.size <= 0 {
                        *player.held = None;
                    }
                }
                Self::set_water_level(w, x, y, z, level - 1);
            }
            // The bottle goes on to Item.onItemUse (which does nothing).
            return false;
        }
        if level > 0
            && w.items()
                .unwrap_or(fallback_items())
                .is_dyeable_armor(stack.item)
        {
            // ItemArmor.removeColor: display.color goes (an emptied display
            // compound stays).
            if let Some(tag) = stack.tag.as_mut()
                && let Some(mc_core::nbt::Tag::Compound(display)) = tag.get_mut("display")
            {
                display.remove("color");
            }
            Self::set_water_level(w, x, y, z, level - 1);
            return true;
        }
        false
    }
}

/// `BlockCake`: on a solid material; a hungry player eats a slice (food 2,
/// saturation 0.1) per right-click or hit, the sixth slice removes it;
/// drops nothing.
#[derive(Debug)]
struct Cake;

impl Cake {
    /// `canBlockStay`: the block below is of a solid material.
    fn can_stay(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        w.blocks()
            .def(w.block(x, y - 1, z))
            .is_some_and(|d| d.material.solid)
    }

    /// `func_150036_b`: one slice eaten.
    fn eat(w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, player: &mut ActingPlayer<'_>) {
        if !player.can_eat() {
            return;
        }
        player.food.add_stats(2, 0.1);
        let meta = i32::from(w.metadata(x, y, z)) + 1;
        if meta >= 6 {
            set_block_to_air(w, x, y, z);
        } else {
            w.set_metadata_with_notify(x, y, z, meta, 2);
        }
    }
}

impl BlockBehavior for Cake {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "setBlockBoundsBasedOnState"
                | "getCollisionBoundingBoxFromPool"
                | "getSelectedBoundingBoxFromPool"
                | "onBlockActivated"
                | "onBlockClicked"
                | "canPlaceBlockAt"
                | "onNeighborBlockChange"
                | "canBlockStay"
                | "quantityDropped"
                | "getItemDropped"
                | "getItem"
        )
    }

    fn can_place_block_at(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        default_can_place(w, x, y, z) && Self::can_stay(w, x, y, z)
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        if !Self::can_stay(w, x, y, z) {
            set_block_to_air(w, x, y, z);
        }
    }

    fn quantity_dropped(&self, _w: &mut dyn BlockWorld, _metadata: u8, _fortune: i32) -> i32 {
        0
    }

    fn item_dropped(
        &self,
        _own: u16,
        _w: &mut dyn BlockWorld,
        _metadata: u8,
        _fortune: i32,
    ) -> Option<u16> {
        None
    }

    fn on_block_activated_holding(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        player: &mut ActingPlayer<'_>,
    ) -> bool {
        Self::eat(w, x, y, z, player);
        true
    }

    fn on_block_clicked_by(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        player: &mut ActingPlayer<'_>,
    ) {
        Self::eat(w, x, y, z, player);
    }
}

/// `BlockFlowerPot` + `TileEntityFlowerPot`: on a solid top surface; a
/// plant clicked into it stays in the tile entity (metadata = the plant's
/// data value) and drops when the pot breaks.
#[derive(Debug)]
struct FlowerPot {
    id: u16,
}

impl FlowerPot {
    /// `createNewTileEntity(meta)`: the plant a pot placed with this
    /// metadata holds (`(block, data)`; none for other values).
    fn contents(meta: u8) -> Option<(&'static str, i32)> {
        Some(match meta {
            1 => ("red_flower", 0),
            2 => ("yellow_flower", 0),
            3..=6 => ("sapling", i32::from(meta) - 3),
            7 => ("red_mushroom", 0),
            8 => ("brown_mushroom", 0),
            9 => ("cactus", 0),
            10 => ("deadbush", 0),
            11 => ("tallgrass", 2),
            12 => ("sapling", 4),
            13 => ("sapling", 5),
            _ => return None,
        })
    }

    /// `func_149928_a`: the plants a pot takes (any flower or sapling,
    /// cactus, mushrooms, dead bushes, and ferns: tall grass 2).
    fn takes(name: &str, data: i32) -> bool {
        matches!(
            name,
            "yellow_flower"
                | "red_flower"
                | "cactus"
                | "brown_mushroom"
                | "red_mushroom"
                | "sapling"
                | "deadbush"
        ) || (name == "tallgrass" && data == 2)
    }
}

impl BlockBehavior for FlowerPot {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "onNeighborBlockChange"
                | "onBlockAdded"
                | "breakBlock"
                | "getItemDropped"
                | "canPlaceBlockAt"
                | "onBlockActivated"
                | "onBlockEventReceived"
                | "onBlockHarvested"
                | "getItem"
                | "getDamageValue"
                | "createNewTileEntity"
        )
    }

    fn reach(&self) -> i32 {
        1
    }

    fn can_place_block_at(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        default_can_place(w, x, y, z) && has_solid_top_surface(w, x, y - 1, z)
    }

    fn on_block_added(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        // Chunk.func_150807_a: the tile entity from createNewTileEntity.
        let (item, data) = match Self::contents(w.metadata(x, y, z)) {
            Some((name, data)) => (
                w.blocks()
                    .id_from_name(name)
                    .and_then(|b| item_from_block(w.blocks(), b)),
                data,
            ),
            None => (None, 0),
        };
        w.set_flower_pot_tile(x, y, z, crate::tile::FlowerPotTile::new(item, data));
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        if !has_solid_top_surface(w, x, y - 1, z) {
            let meta = w.metadata(x, y, z);
            drop_block_as_item(w, self.id, x, y, z, meta, 0);
            set_block_to_air(w, x, y, z);
        }
    }

    fn break_block(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, _metadata: u8) {
        if let Some(tile) = w.flower_pot_tile(x, y, z)
            && let Some(item) = tile.item
        {
            drop_stack(w, x, y, z, crate::item::ItemStack::new(item, 1, tile.data));
        }
        w.remove_flower_pot_tile(x, y, z);
    }

    fn on_block_harvested(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _metadata: u8,
        creative: bool,
    ) {
        // A creative player empties the pot first: nothing drops.
        if creative && let Some(mut tile) = w.flower_pot_tile(x, y, z) {
            tile.item = None;
            tile.data = 0;
            w.set_flower_pot_tile(x, y, z, tile);
        }
    }

    fn item_dropped(
        &self,
        _own: u16,
        w: &mut dyn BlockWorld,
        _metadata: u8,
        _fortune: i32,
    ) -> Option<u16> {
        w.items().and_then(|items| items.id_of("flower_pot"))
    }

    fn on_block_activated(&self, _w: &mut dyn BlockWorld, _x: i32, _y: i32, _z: i32) -> bool {
        false
    }

    fn on_block_activated_holding(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        player: &mut ActingPlayer<'_>,
    ) -> bool {
        let creative = player.creative;
        let held = &mut *player.held;
        let Some(stack) = held.as_mut() else {
            return false;
        };
        // An ItemBlock: its block, and the stack's metadata.
        let Some(block) = w
            .items()
            .and_then(|items| items.get(i32::from(stack.item)))
            .and_then(|i| i.block)
        else {
            return false;
        };
        let Some(mut tile) = w.flower_pot_tile(x, y, z) else {
            return false;
        };
        if tile.item.is_some() {
            return false;
        }
        let data = stack.damage();
        let takes = w
            .blocks()
            .def(block)
            .is_some_and(|d| Self::takes(d.info.name.trim_start_matches("minecraft:"), data));
        if !takes {
            return false;
        }
        tile.item = Some(stack.item);
        tile.data = data;
        w.set_flower_pot_tile(x, y, z, tile);
        if !w.set_metadata_with_notify(x, y, z, data, 2) {
            w.mark_block_for_update(x, y, z);
        }
        if !creative {
            stack.size -= 1;
            if stack.size <= 0 {
                *held = None;
            }
        }
        true
    }
}

/// `BlockSign` (`standing_sign`, `wall_sign`) + `TileEntitySign`: a
/// standing sign needs a solid material below, a wall sign the block
/// behind it (by its facing metadata `2..=5`); both drop a sign item.
/// Bounds and (missing) collision are in `raytrace.rs` / `collision.rs`.
#[derive(Debug)]
struct Sign {
    id: u16,
    standing: bool,
}

impl Sign {
    /// Whether the sign at a position still has its support.
    fn supported(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        let solid = |w: &dyn BlockWorld, x: i32, y: i32, z: i32| {
            w.blocks()
                .def(w.block(x, y, z))
                .is_some_and(|d| d.material.solid)
        };
        if self.standing {
            return solid(w, x, y - 1, z);
        }
        match w.metadata(x, y, z) {
            2 => solid(w, x, y, z + 1),
            3 => solid(w, x, y, z - 1),
            4 => solid(w, x + 1, y, z),
            5 => solid(w, x - 1, y, z),
            _ => false,
        }
    }
}

impl BlockBehavior for Sign {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "onNeighborBlockChange"
                | "onBlockAdded"
                | "breakBlock"
                | "getItemDropped"
                | "getCollisionBoundingBoxFromPool"
                | "setBlockBoundsBasedOnState"
                | "onBlockEventReceived"
                | "getItem"
                | "createNewTileEntity"
        )
    }

    fn reach(&self) -> i32 {
        1
    }

    fn on_block_added(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        // Chunk.func_150807_a: the tile entity from createNewTileEntity.
        w.set_sign_tile(x, y, z, crate::tile::SignTile::new());
    }

    fn break_block(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, _metadata: u8) {
        w.remove_sign_tile(x, y, z);
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        if !self.supported(w, x, y, z) {
            let meta = w.metadata(x, y, z);
            drop_block_as_item(w, self.id, x, y, z, meta, 0);
            set_block_to_air(w, x, y, z);
        }
    }

    fn item_dropped(
        &self,
        _own: u16,
        w: &mut dyn BlockWorld,
        _metadata: u8,
        _fortune: i32,
    ) -> Option<u16> {
        w.items().and_then(|items| items.id_of("minecraft:sign"))
    }
}

/// `BlockDoublePlant`: a two-block plant (metadata `& 7` the type in the
/// lower half, `8` the upper half) on grass, dirt or farmland. Types 2
/// (tall grass) and 3 (large fern) drop only to shears, as two of their
/// small plant.
#[derive(Debug)]
struct DoublePlant {
    id: u16,
}

impl DoublePlant {
    /// `func_149887_c`: the upper half.
    fn is_top(meta: u8) -> bool {
        meta & 8 != 0
    }

    /// Tall grass and large ferns.
    fn grassy(meta: u8) -> bool {
        matches!(meta & 7, 2 | 3)
    }

    /// `BlockBush.canPlaceBlockOn`.
    fn soil(w: &dyn BlockWorld, ground: u16) -> bool {
        ["grass", "dirt", "farmland"]
            .iter()
            .any(|n| w.blocks().id_from_name(n) == Some(ground))
    }

    /// `canBlockStay`: the upper half over its lower half; the lower half
    /// under its upper half and on soil.
    fn can_stay(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        if Self::is_top(w.metadata(x, y, z)) {
            w.block(x, y - 1, z) == self.id
        } else {
            w.block(x, y + 1, z) == self.id && Self::soil(w, w.block(x, y - 1, z))
        }
    }

    /// `checkAndDropBlock`: a lower half drops and takes its upper half;
    /// an upper half just goes (flag 2 for both).
    fn check_and_drop(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        if self.can_stay(w, x, y, z) {
            return;
        }
        let meta = w.metadata(x, y, z);
        if !Self::is_top(meta) {
            drop_block_as_item(w, self.id, x, y, z, meta, 0);
            if w.block(x, y + 1, z) == self.id {
                w.set_block_with_flags(x, y + 1, z, 0, 0, 2);
            }
        }
        w.set_block_with_flags(x, y, z, 0, 0, 2);
    }

    /// `func_149886_b`: shears on tall grass or a large fern drop two of
    /// the small plant (tall grass 1 or fern 2). Whether it dropped.
    fn shear_drop(w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, meta: u8) -> bool {
        if !Self::grassy(meta) {
            return false;
        }
        let damage = if meta & 7 == 3 { 2 } else { 1 };
        if let Some(item) = w
            .blocks()
            .id_from_name("tallgrass")
            .and_then(|g| item_from_block(w.blocks(), g))
        {
            drop_stack(w, x, y, z, crate::item::ItemStack::new(item, 2, damage));
        }
        true
    }
}

impl BlockBehavior for DoublePlant {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "updateTick"
                | "onNeighborBlockChange"
                | "canPlaceBlockAt"
                | "canBlockStay"
                | "getItemDropped"
                | "damageDropped"
                | "onBlockPlacedBy"
                | "harvestBlock"
                | "onBlockHarvested"
                | "getDamageValue"
                | "setBlockBoundsBasedOnState"
                | "getCollisionBoundingBoxFromPool"
        )
    }

    fn reach(&self) -> i32 {
        1
    }

    fn can_place_block_at(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        default_can_place(w, x, y, z)
            && Self::soil(w, w.block(x, y - 1, z))
            && w.blocks().fast(w.block(x, y + 1, z)).is_air
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        self.check_and_drop(w, x, y, z);
    }

    fn update_tick(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        self.check_and_drop(w, x, y, z);
    }

    fn item_dropped(
        &self,
        own: u16,
        w: &mut dyn BlockWorld,
        metadata: u8,
        _fortune: i32,
    ) -> Option<u16> {
        if Self::is_top(metadata) || Self::grassy(metadata) {
            None
        } else {
            item_from_block(w.blocks(), own)
        }
    }

    fn damage_dropped(&self, metadata: u8) -> i32 {
        if Self::is_top(metadata) {
            0
        } else {
            i32::from(metadata & 7)
        }
    }

    fn on_block_placed_by(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, placer: Placer) {
        // The upper half carries the placer's facing (unused by vanilla).
        let facing =
            ((mc_core::math::floor_double(f64::from(placer.yaw * 4.0 / 360.0) + 0.5) & 3) + 2) % 4;
        w.set_block_with_flags(x, y + 1, z, self.id, 8 | facing, 2);
    }

    fn harvest_block(
        &self,
        own: u16,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        metadata: u8,
        h: &mut crate::dig::Harvest<'_>,
    ) {
        // Shears on a lower grassy half: two small plants and nothing else
        // (no exhaustion); otherwise Block.harvestBlock.
        if !(h.holding("shears")
            && !Self::is_top(metadata)
            && Self::shear_drop(w, x, y, z, metadata))
        {
            crate::dig::default_harvest(w, own, x, y, z, metadata, h);
        }
    }

    fn on_block_harvested_with_shears(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        metadata: u8,
        creative: bool,
        shears: bool,
    ) {
        if Self::is_top(metadata) {
            if w.block(x, y - 1, z) != self.id {
                return;
            }
            if creative {
                set_block_to_air(w, x, y - 1, z);
                return;
            }
            let lower = w.metadata(x, y - 1, z);
            if Self::grassy(lower) {
                // The shears' drop lands at the upper half.
                if shears {
                    Self::shear_drop(w, x, y, z, lower);
                }
                set_block_to_air(w, x, y - 1, z);
            } else {
                break_block_with_drops(w, x, y - 1, z);
            }
        } else if creative && w.block(x, y + 1, z) == self.id {
            w.set_block_with_flags(x, y + 1, z, 0, 0, 2);
        }
    }
}

/// `BlockBed.field_149981_a` (`bedDirections`): the step from the foot to
/// the head for each facing (`metadata & 3`).
#[must_use]
pub fn bed_direction(facing: i32) -> (i32, i32) {
    match facing & 3 {
        0 => (0, 1),
        1 => (-1, 0),
        2 => (0, -1),
        _ => (1, 0),
    }
}

/// `BlockBed`: two halves along the facing (`metadata & 3`), `8` the head
/// and `4` the occupied bit. Only the foot drops the bed item. Sleeping
/// (`onBlockActivated`) is not ported.
#[derive(Debug)]
struct Bed {
    id: u16,
}

impl Bed {
    /// `isBlockHeadOfBed`.
    fn is_head(meta: u8) -> bool {
        meta & 8 != 0
    }
}

impl BlockBehavior for Bed {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "onNeighborBlockChange"
                | "getItemDropped"
                | "dropBlockAsItemWithChance"
                | "setBlockBoundsBasedOnState"
                | "onBlockHarvested"
                // The table's mobility 1 (pistons break beds).
                | "getMobilityFlag"
                // Pick block is client-side.
                | "getItem"
        )
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        let meta = w.metadata(x, y, z);
        let (dx, dz) = bed_direction(i32::from(meta));
        if Self::is_head(meta) {
            if w.block(x - dx, y, z - dz) != self.id {
                set_block_to_air(w, x, y, z);
            }
        } else if w.block(x + dx, y, z + dz) != self.id {
            set_block_to_air(w, x, y, z);
            drop_block_as_item(w, self.id, x, y, z, meta, 0);
        }
    }

    fn item_dropped(
        &self,
        _own: u16,
        _w: &mut dyn BlockWorld,
        metadata: u8,
        _fortune: i32,
    ) -> Option<u16> {
        if Self::is_head(metadata) {
            None
        } else {
            // Items.bed.
            Some(355)
        }
    }

    fn drop_as_item(
        &self,
        own: u16,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        metadata: u8,
        _fortune: i32,
    ) -> bool {
        // The head drops nothing (no rand draw); the foot with fortune 0.
        if !Self::is_head(metadata) {
            drop_items_default(w, own, Some(self), x, y, z, metadata, 0);
        }
        true
    }

    fn on_block_harvested(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        metadata: u8,
        creative: bool,
    ) {
        if creative && Self::is_head(metadata) {
            let (dx, dz) = bed_direction(i32::from(metadata));
            if w.block(x - dx, y, z - dz) == self.id {
                set_block_to_air(w, x - dx, y, z - dz);
            }
        }
    }
}

/// `BlockCocoa`: hangs on the side of a jungle log, grows on random ticks
/// (stage `(meta & 12) >> 2`, up to 2) and drops one bean, three when
/// grown.
#[derive(Debug)]
struct Cocoa {
    id: u16,
}

impl Cocoa {
    /// `canBlockStay`: a jungle log (`Blocks.log`, `meta & 3 == 3`) where
    /// the pod faces (`Direction.offsetX/Z` of `meta & 3`).
    fn can_stay(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        const OFFSET_X: [i32; 4] = [0, -1, 0, 1];
        const OFFSET_Z: [i32; 4] = [1, 0, -1, 0];
        let dir = usize::from(w.metadata(x, y, z) & 3);
        let (lx, lz) = (x + OFFSET_X[dir], z + OFFSET_Z[dir]);
        w.blocks().id_from_name("log") == Some(w.block(lx, y, lz)) && w.metadata(lx, y, lz) & 3 == 3
    }

    /// The pod drops when its log goes (flag 2: the neighbours are not
    /// told).
    fn drop_if_cant_stay(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        if Self::can_stay(w, x, y, z) {
            return false;
        }
        let meta = w.metadata(x, y, z);
        drop_block_as_item(w, self.id, x, y, z, meta, 0);
        w.set_block_with_flags(x, y, z, 0, 0, 2);
        true
    }
}

impl BlockBehavior for Cocoa {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "updateTick"
                | "onNeighborBlockChange"
                | "canBlockStay"
                | "onBlockPlaced"
                | "dropBlockAsItemWithChance"
                | "getItem"
                | "getDamageValue"
                | "getCollisionBoundingBoxFromPool"
                | "setBlockBoundsBasedOnState"
        )
    }

    fn reach(&self) -> i32 {
        1
    }

    fn on_block_placed(&self, side: i32, _hit: (f32, f32, f32), _metadata: i32) -> i32 {
        // Direction.rotateOpposite[Direction.facingToDirection[side]], the
        // top and bottom as north.
        match side {
            3 => 2,
            4 => 3,
            5 => 1,
            _ => 0,
        }
    }

    fn update_tick(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        if self.drop_if_cant_stay(w, x, y, z) {
            return;
        }
        if w.rand().next_int_bounded(5) == 0 {
            let meta = i32::from(w.metadata(x, y, z));
            let stage = (meta & 12) >> 2;
            if stage < 2 {
                w.set_metadata_with_notify(x, y, z, (stage + 1) << 2 | meta & 3, 2);
            }
        }
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        self.drop_if_cant_stay(w, x, y, z);
    }

    fn drop_as_item(
        &self,
        _own: u16,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        meta: u8,
        _fortune: i32,
    ) -> bool {
        // No chance roll; cocoa beans are dye 3.
        let count = if (meta & 12) >> 2 >= 2 { 3 } else { 1 };
        for _ in 0..count {
            drop_stack(w, x, y, z, crate::item::ItemStack::new(351, 1, 3));
        }
        true
    }
}

/// `BlockCarpet`: on anything but air; drops (with its colour) when the
/// block below goes.
#[derive(Debug)]
struct Carpet {
    id: u16,
}

impl BlockBehavior for Carpet {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "onNeighborBlockChange"
                | "canPlaceBlockAt"
                | "canBlockStay"
                | "damageDropped"
                | "getCollisionBoundingBoxFromPool"
                | "setBlockBoundsBasedOnState"
        )
    }

    fn reach(&self) -> i32 {
        1
    }

    fn can_place_block_at(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        default_can_place(w, x, y, z) && !w.blocks().fast(w.block(x, y - 1, z)).is_air
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        // func_150090_e: canBlockStay is only "not air below".
        if w.blocks().fast(w.block(x, y - 1, z)).is_air {
            let meta = w.metadata(x, y, z);
            drop_block_as_item(w, self.id, x, y, z, meta, 0);
            set_block_to_air(w, x, y, z);
        }
    }

    fn damage_dropped(&self, metadata: u8) -> i32 {
        i32::from(metadata)
    }
}

/// What a block class whose only own behaviour is its drops gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DropRule {
    /// `count` of the named item (`BlockStone`, `BlockObsidian`,
    /// `BlockClay`, `BlockBookshelf`, `BlockWeb`).
    Item(&'static str, i32),
    /// Itself with the metadata as damage (`BlockWood`, `BlockColored`,
    /// `BlockSandStone`, `BlockStoneBrick`, `BlockWall`).
    Meta,
    /// Itself with damage 0 (`BlockDirt`: podzol drops dirt).
    Plain,
    /// Nothing (`BlockGlass`, `BlockPackedIce`, `BlockStainedGlass`).
    Nothing,
    /// Two to four glowstone dust, more with fortune (`BlockGlowstone`).
    Glowstone,
    /// Up to two mushrooms (`BlockHugeMushroom`; `red` for the red one).
    HugeMushroom { red: bool },
}

/// Block classes whose own server behaviour is only what they drop.
#[derive(Debug)]
struct Drops {
    rule: DropRule,
}

impl BlockBehavior for Drops {
    fn ports(&self, hook: &str) -> bool {
        match self.rule {
            DropRule::Item(..) => matches!(hook, "getItemDropped" | "quantityDropped"),
            DropRule::Meta | DropRule::Plain => hook == "damageDropped",
            DropRule::Nothing => matches!(hook, "quantityDropped" | "damageDropped"),
            DropRule::Glowstone => matches!(
                hook,
                "getItemDropped" | "quantityDropped" | "quantityDroppedWithBonus"
            ),
            DropRule::HugeMushroom { .. } => matches!(hook, "getItemDropped" | "quantityDropped"),
        }
    }

    fn quantity_dropped(&self, w: &mut dyn BlockWorld, _metadata: u8, fortune: i32) -> i32 {
        match self.rule {
            DropRule::Item(_, count) => count,
            DropRule::Meta | DropRule::Plain => 1,
            DropRule::Nothing => 0,
            DropRule::Glowstone => {
                let base = 2 + w.rand().next_int_bounded(3);
                // nextInt(fortune + 1) throws for a negative fortune in
                // vanilla; no bonus here.
                let bonus = w.rand().next_int_bounded(fortune.saturating_add(1).max(1));
                base.wrapping_add(bonus).clamp(1, 4)
            }
            DropRule::HugeMushroom { .. } => (w.rand().next_int_bounded(10) - 7).max(0),
        }
    }

    fn item_dropped(
        &self,
        own: u16,
        w: &mut dyn BlockWorld,
        _metadata: u8,
        _fortune: i32,
    ) -> Option<u16> {
        let named = |w: &dyn BlockWorld, n: &str| w.blocks().id_from_name(n);
        match self.rule {
            DropRule::Item(name, _) => named(w, name)
                .and_then(|b| item_from_block(w.blocks(), b))
                .or_else(|| {
                    ITEM_NAMES
                        .iter()
                        .find(|(n, _)| *n == name)
                        .map(|(_, id)| *id)
                }),
            DropRule::Glowstone => Some(348),
            DropRule::HugeMushroom { red } => named(
                w,
                if red {
                    "red_mushroom"
                } else {
                    "brown_mushroom"
                },
            ),
            _ => item_from_block(w.blocks(), own),
        }
    }

    fn damage_dropped(&self, metadata: u8) -> i32 {
        match self.rule {
            DropRule::Meta => i32::from(metadata),
            _ => 0,
        }
    }
}

/// `BlockOre`: what each ore drops and the experience it gives (min, max).
#[derive(Debug)]
struct Ore {
    /// The item it drops instead of itself, with the experience range.
    gem: Option<(u16, i32, i32)>,
    /// Lapis: four to eight dye (damage 4).
    lapis: bool,
}

impl Ore {
    /// `quantityDropped(rand)`.
    fn base_quantity(&self, w: &mut dyn BlockWorld) -> i32 {
        if self.lapis {
            4 + w.rand().next_int_bounded(5)
        } else {
            1
        }
    }
}

impl BlockBehavior for Ore {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "getItemDropped"
                | "quantityDropped"
                | "quantityDroppedWithBonus"
                | "dropBlockAsItemWithChance"
                | "damageDropped"
        )
    }

    fn quantity_dropped(&self, w: &mut dyn BlockWorld, _metadata: u8, fortune: i32) -> i32 {
        // quantityDroppedWithBonus: only ores that drop something else.
        if fortune > 0 && self.gem.is_some() {
            let bonus = (w.rand().next_int_bounded(fortune.wrapping_add(2)) - 1).max(0);
            self.base_quantity(w).wrapping_mul(bonus + 1)
        } else {
            self.base_quantity(w)
        }
    }

    fn item_dropped(
        &self,
        own: u16,
        w: &mut dyn BlockWorld,
        _metadata: u8,
        _fortune: i32,
    ) -> Option<u16> {
        match self.gem {
            Some((item, ..)) => Some(item),
            None => item_from_block(w.blocks(), own),
        }
    }

    fn damage_dropped(&self, _metadata: u8) -> i32 {
        if self.lapis { 4 } else { 0 }
    }

    fn drop_as_item(
        &self,
        own: u16,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        metadata: u8,
        fortune: i32,
    ) -> bool {
        drop_items_default(w, own, Some(self), x, y, z, metadata, fortune);
        if let Some((_, min, max)) = self.gem {
            // MathHelper.getRandomIntegerInRange(rand, min, max).
            let amount = w.rand().next_int_bounded(max - min + 1) + min;
            w.drop_xp(x, y, z, amount);
        }
        true
    }
}

/// `BlockWorkbench`: right-click opens the 3x3 crafting table GUI.
#[derive(Debug)]
struct Workbench;

impl BlockBehavior for Workbench {
    fn ports(&self, method: &str) -> bool {
        method == "onBlockActivated"
    }

    fn on_block_activated(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        w.open_workbench(x, y, z);
        true
    }
}

/// `Container.calcRedstoneFromInventory(IInventory)`: comparator signal
/// `0..=15` from inventory fullness.
#[must_use]
pub fn calc_redstone_from_inventory(
    slots: &[Option<crate::item::ItemStack>],
    stack_limit: i32,
    items: &crate::item::ItemRegistry,
) -> i32 {
    if slots.is_empty() {
        return 0;
    }
    let mut non_empty = 0;
    let mut fill = 0.0_f32;
    for stack in slots.iter().flatten() {
        let max = stack_limit.min(stack.max_stack_size(items)).max(1);
        fill += stack.size as f32 / max as f32;
        non_empty += 1;
    }
    fill /= slots.len() as f32;
    mc_core::math::floor_float(fill * 14.0) + i32::from(non_empty > 0)
}

/// `BlockChest`: normal (`chest_type == 0`) and trapped (`chest_type == 1`).
#[derive(Debug)]
struct Chest {
    id: u16,
    chest_type: i32,
}

fn fallback_items() -> &'static crate::item::ItemRegistry {
    static ITEMS: std::sync::OnceLock<crate::item::ItemRegistry> = std::sync::OnceLock::new();
    ITEMS.get_or_init(crate::item::ItemRegistry::vanilla)
}

/// `World.func_147453_f`: notifies adjacent comparators (including through a
/// normal cube) when a block's comparator output changes.
pub fn notify_comparators(w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, block: u16) {
    // Direction.offsetX / offsetZ order: south, west, north, east.
    for (dx, dz) in [(0, 1), (-1, 0), (0, -1), (1, 0)] {
        let (nx, nz) = (x + dx, z + dz);
        let id = w.block(nx, y, nz);
        let is_comp = |id: u16| {
            w.blocks().id_from_name("unpowered_comparator") == Some(id)
                || w.blocks().id_from_name("powered_comparator") == Some(id)
        };
        if is_comp(id) {
            w.notify_block(nx, y, nz, block);
        } else if is_normal_cube(w, nx, y, nz) {
            let (fx, fz) = (nx + dx, nz + dz);
            if is_comp(w.block(fx, y, fz)) {
                w.notify_block(fx, y, fz, block);
            }
        }
    }
}

impl Chest {
    fn is_full(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        w.blocks()
            .def(w.block(x, y, z))
            .is_some_and(|d| d.info.full_block)
    }

    fn is_double_chest(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        w.block(x, y, z) == self.id
            && (w.block(x - 1, y, z) == self.id
                || w.block(x + 1, y, z) == self.id
                || w.block(x, y, z - 1) == self.id
                || w.block(x, y, z + 1) == self.id)
    }

    /// `BlockChest.func_149954_e` (`initMetadata`): updates the chest's
    /// facing metadata from adjacent chests and opaque neighbours.
    fn init_metadata(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let z_neg = w.block(x, y, z - 1);
        let z_pos = w.block(x, y, z + 1);
        let x_neg = w.block(x - 1, y, z);
        let x_pos = w.block(x + 1, y, z);

        let facing = if z_neg != self.id && z_pos != self.id {
            if x_neg != self.id && x_pos != self.id {
                let mut f = 3;
                if self.is_full(w, x, y, z - 1) && !self.is_full(w, x, y, z + 1) {
                    f = 3;
                }
                if self.is_full(w, x, y, z + 1) && !self.is_full(w, x, y, z - 1) {
                    f = 2;
                }
                if self.is_full(w, x - 1, y, z) && !self.is_full(w, x + 1, y, z) {
                    f = 5;
                }
                if self.is_full(w, x + 1, y, z) && !self.is_full(w, x - 1, y, z) {
                    f = 4;
                }
                f
            } else {
                let adj_x = if x_neg == self.id { x - 1 } else { x + 1 };
                let adj_z_neg_full = self.is_full(w, adj_x, y, z - 1);
                let adj_z_pos_full = self.is_full(w, adj_x, y, z + 1);
                let mut f = 3;
                let adj_meta = w.metadata(adj_x, y, z);
                if adj_meta == 2 {
                    f = 2;
                }
                if (self.is_full(w, x, y, z - 1) || adj_z_neg_full)
                    && !self.is_full(w, x, y, z + 1)
                    && !adj_z_pos_full
                {
                    f = 3;
                }
                if (self.is_full(w, x, y, z + 1) || adj_z_pos_full)
                    && !self.is_full(w, x, y, z - 1)
                    && !adj_z_neg_full
                {
                    f = 2;
                }
                f
            }
        } else {
            let adj_z = if z_neg == self.id { z - 1 } else { z + 1 };
            let adj_x_neg_full = self.is_full(w, x - 1, y, adj_z);
            let adj_x_pos_full = self.is_full(w, x + 1, y, adj_z);
            let mut f = 5;
            let adj_meta = w.metadata(x, y, adj_z);
            if adj_meta == 4 {
                f = 4;
            }
            if (self.is_full(w, x - 1, y, z) || adj_x_neg_full)
                && !self.is_full(w, x + 1, y, z)
                && !adj_x_pos_full
            {
                f = 5;
            }
            if (self.is_full(w, x + 1, y, z) || adj_x_pos_full)
                && !self.is_full(w, x - 1, y, z)
                && !adj_x_neg_full
            {
                f = 4;
            }
            f
        };
        w.set_metadata_with_notify(x, y, z, facing, 3);
    }

    /// `BlockChest.func_149951_m` (`getInventory`): returns `(upper, lower)`
    /// if the chest is present and not blocked by a normal cube above either
    /// half. Ocelot check (`isOcelotSittingOnTop`) is omitted until ocelots
    /// are ported.
    fn get_inventory_coords(
        &self,
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<crate::tile::ChestCoords> {
        chest_inventory_coords(w, self.id, x, y, z)
    }
}

/// `BlockChest.func_149951_m` (`getInventory`) of chest block `id` at a
/// position: `(upper, lower)` if the chest is present and not blocked by a
/// normal cube above either half. The ocelot check (`isOcelotSittingOnTop`)
/// has nothing to find until ocelots are ported.
pub(crate) fn chest_inventory_coords(
    w: &dyn BlockWorld,
    id: u16,
    x: i32,
    y: i32,
    z: i32,
) -> Option<crate::tile::ChestCoords> {
    let chest = Chest { id, chest_type: 0 };
    chest.inventory_coords(w, x, y, z)
}

impl Chest {
    fn inventory_coords(
        &self,
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<crate::tile::ChestCoords> {
        w.chest_tile(x, y, z)?;
        let blocked_above =
            |bx: i32, bz: i32| w.blocks().fast(w.block(bx, y + 1, bz)).is_normal_cube;
        if blocked_above(x, z) {
            return None;
        }
        // Note: vanilla also checks `isOcelotSittingOnTop` here and on each
        // adjacent half; ocelots are not ported yet.
        if w.block(x - 1, y, z) == self.id && blocked_above(x - 1, z) {
            return None;
        }
        if w.block(x + 1, y, z) == self.id && blocked_above(x + 1, z) {
            return None;
        }
        if w.block(x, y, z - 1) == self.id && blocked_above(x, z - 1) {
            return None;
        }
        if w.block(x, y, z + 1) == self.id && blocked_above(x, z + 1) {
            return None;
        }
        if w.block(x - 1, y, z) == self.id {
            Some(((x - 1, y, z), Some((x, y, z))))
        } else if w.block(x + 1, y, z) == self.id {
            Some(((x, y, z), Some((x + 1, y, z))))
        } else if w.block(x, y, z - 1) == self.id {
            Some(((x, y, z - 1), Some((x, y, z))))
        } else if w.block(x, y, z + 1) == self.id {
            Some(((x, y, z), Some((x, y, z + 1))))
        } else {
            Some(((x, y, z), None))
        }
    }
}

impl BlockBehavior for Chest {
    fn ports(&self, method: &str) -> bool {
        matches!(
            method,
            "onNeighborBlockChange"
                | "onBlockAdded"
                | "breakBlock"
                | "canPlaceBlockAt"
                | "onBlockActivated"
                | "onBlockPlacedBy"
                | "setBlockBoundsBasedOnState"
                | "isProvidingWeakPower"
                | "isProvidingStrongPower"
                | "onBlockEventReceived"
                | "createNewTileEntity"
                | "getComparatorInputOverride"
        )
    }

    fn can_place_block_at(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        let mut count = 0;
        if w.block(x - 1, y, z) == self.id {
            count += 1;
        }
        if w.block(x + 1, y, z) == self.id {
            count += 1;
        }
        if w.block(x, y, z - 1) == self.id {
            count += 1;
        }
        if w.block(x, y, z + 1) == self.id {
            count += 1;
        }
        if count > 1 {
            return false;
        }
        !self.is_double_chest(w, x - 1, y, z)
            && !self.is_double_chest(w, x + 1, y, z)
            && !self.is_double_chest(w, x, y, z - 1)
            && !self.is_double_chest(w, x, y, z + 1)
    }

    fn on_block_added(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        w.set_chest_tile(x, y, z, crate::tile::ChestTile::new(self.chest_type));
        self.init_metadata(w, x, y, z);
        for (nx, nz) in [(x, z - 1), (x, z + 1), (x - 1, z), (x + 1, z)] {
            if w.block(nx, y, nz) == self.id {
                self.init_metadata(w, nx, y, nz);
            }
        }
    }

    fn on_block_placed_by_stack(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        placer: Placer,
        display_name: Option<&str>,
    ) {
        let z_neg = w.block(x, y, z - 1);
        let z_pos = w.block(x, y, z + 1);
        let x_neg = w.block(x - 1, y, z);
        let x_pos = w.block(x + 1, y, z);
        let dir = mc_core::math::floor_double(f64::from(placer.yaw * 4.0 / 360.0) + 0.5) & 3;
        let facing = match dir {
            0 => 2,
            1 => 5,
            2 => 3,
            3 => 4,
            _ => 0,
        };
        if z_neg != self.id && z_pos != self.id && x_neg != self.id && x_pos != self.id {
            w.set_metadata_with_notify(x, y, z, facing, 3);
        } else {
            if (z_neg == self.id || z_pos == self.id) && (facing == 4 || facing == 5) {
                if z_neg == self.id {
                    w.set_metadata_with_notify(x, y, z - 1, facing, 3);
                } else {
                    w.set_metadata_with_notify(x, y, z + 1, facing, 3);
                }
                w.set_metadata_with_notify(x, y, z, facing, 3);
            }
            if (x_neg == self.id || x_pos == self.id) && (facing == 2 || facing == 3) {
                if x_neg == self.id {
                    w.set_metadata_with_notify(x - 1, y, z, facing, 3);
                } else {
                    w.set_metadata_with_notify(x + 1, y, z, facing, 3);
                }
                w.set_metadata_with_notify(x, y, z, facing, 3);
            }
        }
        if let Some(name) = display_name
            && let Some(tile) = w.chest_tile_mut(x, y, z)
        {
            tile.custom_name = Some(name.to_owned());
        }
    }

    fn on_neighbor_block_change(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, _: u16) {
        if let Some(tile) = w.chest_tile_mut(x, y, z) {
            tile.adjacent_checked = false;
        }
    }

    fn break_block(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, _meta: u8) {
        let Some(tile) = w.remove_chest_tile(x, y, z) else {
            return;
        };
        drop_inventory_contents(w, x, y, z, tile.contents);
    }

    fn on_block_activated(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        if let Some((upper, lower)) = self.get_inventory_coords(w, x, y, z) {
            w.open_chest(upper, lower);
        }
        true
    }

    fn weak_power(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32, _side: i32) -> i32 {
        if self.chest_type != 1 {
            return 0;
        }
        w.chest_tile(x, y, z)
            .map_or(0, |t| t.num_players_using.clamp(0, 15))
    }

    fn strong_power(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32, side: i32) -> i32 {
        if side == 1 {
            self.weak_power(w, x, y, z, side)
        } else {
            0
        }
    }

    fn on_block_event(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        id: i32,
        param: i32,
    ) -> bool {
        if id == 1 {
            if let Some(t) = w.chest_tile_mut(x, y, z) {
                t.num_players_using = param;
            }
            true
        } else {
            false
        }
    }

    fn comparator_input_override(
        &self,
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _side: i32,
    ) -> i32 {
        let Some(tile) = w.chest_tile(x, y, z) else {
            return 0;
        };
        let items = w.items().unwrap_or(fallback_items());
        let mate = [(x - 1, z), (x + 1, z), (x, z - 1), (x, z + 1)]
            .into_iter()
            .find(|&(nx, nz)| w.block(nx, y, nz) == self.id)
            .and_then(|(nx, nz)| w.chest_tile(nx, y, nz));
        if let Some(mate) = mate {
            let mut combined = [const { None }; 54];
            combined[..27].clone_from_slice(&tile.contents);
            combined[27..].clone_from_slice(&mate.contents);
            calc_redstone_from_inventory(&combined, 64, items)
        } else {
            calc_redstone_from_inventory(&tile.contents, 64, items)
        }
    }
}

/// Drops every non-empty slot of an inventory with vanilla container-break
/// random offset, `10..=30` stack splits, and Gaussian motion.
fn drop_inventory_contents(
    w: &mut dyn BlockWorld,
    x: i32,
    y: i32,
    z: i32,
    slots: impl IntoIterator<Item = Option<crate::item::ItemStack>>,
) {
    for slot in slots {
        let Some(mut stack) = slot else { continue };
        let ox = w.rand().next_float() * 0.8 + 0.1;
        let oy = w.rand().next_float() * 0.8 + 0.1;
        let oz = w.rand().next_float() * 0.8 + 0.1;
        while stack.size > 0 {
            let split = (w.rand().next_int_bounded(21) + 10).min(stack.size);
            let piece = stack.split(split);
            let mx = f64::from((w.rand().next_gaussian() as f32) * 0.05);
            let my = f64::from((w.rand().next_gaussian() as f32) * 0.05 + 0.2);
            let mz = f64::from((w.rand().next_gaussian() as f32) * 0.05);
            w.drop_item_with_motion(
                f64::from(x as f32 + ox),
                f64::from(y as f32 + oy),
                f64::from(z as f32 + oz),
                (mx, my, mz),
                piece,
            );
        }
    }
}

/// `BlockFurnace`: `furnace` (unlit) and `lit_furnace` (lit).
#[derive(Debug)]
struct Furnace;

impl Furnace {
    fn is_full(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        w.blocks()
            .def(w.block(x, y, z))
            .is_some_and(|d| d.info.full_block)
    }

    /// `BlockFurnace.func_149930_e`: default facing from adjacent opaque walls.
    fn set_default_direction(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let bzn = self.is_full(w, x, y, z - 1);
        let bzp = self.is_full(w, x, y, z + 1);
        let bxn = self.is_full(w, x - 1, y, z);
        let bxp = self.is_full(w, x + 1, y, z);
        let mut facing = 3;
        if bzn && !bzp {
            facing = 3;
        }
        if bzp && !bzn {
            facing = 2;
        }
        if bxn && !bxp {
            facing = 5;
        }
        if bxp && !bxn {
            facing = 4;
        }
        w.set_metadata_with_notify(x, y, z, facing, 2);
    }
}

impl BlockBehavior for Furnace {
    fn ports(&self, method: &str) -> bool {
        matches!(
            method,
            "onBlockAdded"
                | "breakBlock"
                | "getItemDropped"
                | "onBlockActivated"
                | "onBlockPlacedBy"
                | "onBlockEventReceived"
                | "getItem"
                | "createNewTileEntity"
                | "getComparatorInputOverride"
        )
    }

    fn item_dropped(
        &self,
        _id: u16,
        w: &mut dyn BlockWorld,
        _metadata: u8,
        _fortune: i32,
    ) -> Option<u16> {
        w.blocks().id_from_name("furnace")
    }

    fn on_block_added(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        if !w.keep_furnace_inventory() {
            w.set_furnace_tile(x, y, z, crate::tile::FurnaceTile::new());
        }
        self.set_default_direction(w, x, y, z);
    }

    fn on_block_placed_by_stack(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        placer: Placer,
        display_name: Option<&str>,
    ) {
        let dir = mc_core::math::floor_double(f64::from(placer.yaw * 4.0 / 360.0) + 0.5) & 3;
        let facing = match dir {
            0 => 2,
            1 => 5,
            2 => 3,
            3 => 4,
            _ => 0,
        };
        w.set_metadata_with_notify(x, y, z, facing, 2);
        if let Some(name) = display_name
            && let Some(tile) = w.furnace_tile_mut(x, y, z)
        {
            tile.custom_name = Some(name.to_owned());
        }
    }

    fn on_block_activated(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        if w.furnace_tile(x, y, z).is_some() {
            w.open_furnace(x, y, z);
        }
        true
    }

    fn break_block(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, _meta: u8) {
        if w.keep_furnace_inventory() {
            return;
        }
        let Some(tile) = w.remove_furnace_tile(x, y, z) else {
            return;
        };
        drop_inventory_contents(w, x, y, z, tile.contents);
        let block = w.block(x, y, z);
        notify_comparators(w, x, y, z, block);
    }

    fn comparator_input_override(
        &self,
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _side: i32,
    ) -> i32 {
        let Some(tile) = w.furnace_tile(x, y, z) else {
            return 0;
        };
        let items = w.items().unwrap_or(fallback_items());
        calc_redstone_from_inventory(&tile.contents, 64, items)
    }
}

/// `TileEntity.markDirty()` of the tile entity at a position: its chunk
/// needs saving and the comparators next to it (`updateNeighborsAboutBlockChange`
/// with the tile's block) are told.
pub fn tile_mark_dirty(w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, block: u16) {
    w.mark_chunk_modified(x, y, z);
    if !w.blocks().fast(block).is_air {
        notify_comparators(w, x, y, z, block);
    }
}

/// `Facing.oppositeSide`.
const OPPOSITE_SIDE: [i32; 6] = [1, 0, 3, 2, 5, 4];

/// Whether `Bootstrap` (or the `ItemArmor` / `ItemMinecart` constructors)
/// registers a dispense behaviour of its own for this stack's item, other
/// than one that ends in `BehaviorDefaultDispenseItem` for it: arrows, eggs,
/// snowballs, bottles o' enchanting, splash potions, spawn eggs, fireworks,
/// fire charges, boats, buckets, flint and steel, bone meal, TNT, armour and
/// minecarts. (A drinkable potion and a dye other than bone meal go through
/// the default behaviour.)
#[must_use]
pub fn has_own_dispense_behavior(
    items: &crate::item::ItemRegistry,
    stack: &crate::item::ItemStack,
) -> bool {
    let Some(def) = items.get(i32::from(stack.item)) else {
        return false;
    };
    if def.class == "ItemArmor" || def.class == "ItemMinecart" {
        return true;
    }
    match def.name {
        "minecraft:arrow"
        | "minecraft:egg"
        | "minecraft:snowball"
        | "minecraft:experience_bottle"
        | "minecraft:spawn_egg"
        | "minecraft:fireworks"
        | "minecraft:fire_charge"
        | "minecraft:boat"
        | "minecraft:lava_bucket"
        | "minecraft:water_bucket"
        | "minecraft:bucket"
        | "minecraft:flint_and_steel"
        | "minecraft:tnt" => true,
        // ItemPotion.isSplash.
        "minecraft:potion" => stack.damage() & 16384 != 0,
        // Bone meal.
        "minecraft:dye" => stack.damage() == 15,
        _ => false,
    }
}

/// An `IInventory` tile entity that `TileEntityHopper.func_145893_b` finds
/// at a position.
#[derive(Debug, Clone, PartialEq)]
enum HopperTarget {
    /// A chest (`TileEntityChest`) or a double chest
    /// (`InventoryLargeChest`): its halves, upper first.
    Chest(Vec<(i32, i32, i32)>),
    /// A `TileEntityFurnace` (an `ISidedInventory`).
    Furnace((i32, i32, i32)),
    /// A `TileEntityDispenser` or `TileEntityDropper`.
    Dispenser((i32, i32, i32)),
    /// A `TileEntityHopper`.
    Hopper((i32, i32, i32)),
}

/// `TileEntityHopper.func_145893_b(world, x, y, z)`: the tile entity
/// inventory at a position (a chest through `BlockChest.func_149951_m`, so
/// none when it is blocked), `Ok(None)` when there is none. No entity of the
/// port is an inventory (`IEntitySelector.selectInventories`: minecarts with
/// chests or hoppers), so the entity search after it finds nothing and takes
/// no random number. `Err` when the inventory there is not ported.
fn hopper_inventory_at(
    w: &dyn BlockWorld,
    x: i32,
    y: i32,
    z: i32,
) -> Result<Option<HopperTarget>, &'static str> {
    if !(0..256).contains(&y) {
        return Ok(None);
    }
    if !w.chunks_exist(x, y, z, x, y, z) {
        return Err("chunk in front not loaded");
    }
    let id = w.block(x, y, z);
    let Some(def) = w.blocks().def(id) else {
        return Ok(None);
    };
    match def.info.class {
        "BlockBrewingStand" | "BlockBeacon" => Err("brewing stand or beacon inventory not ported"),
        "BlockHopper" => {
            if w.hopper_tile(x, y, z).is_none() {
                return Err("hopper without its tile entity");
            }
            Ok(Some(HopperTarget::Hopper((x, y, z))))
        }
        "BlockChest" => {
            if w.chest_tile(x, y, z).is_none() {
                return Err("chest without its tile entity");
            }
            let joined = [(x - 1, z), (x + 1, z), (x, z - 1), (x, z + 1)]
                .into_iter()
                .filter(|&(nx, nz)| w.block(nx, y, nz) == id)
                .count();
            if joined > 1 {
                return Err("chest joined on more than one side");
            }
            Ok(
                chest_inventory_coords(w, id, x, y, z).map(|(upper, lower)| {
                    let mut halves = vec![upper];
                    halves.extend(lower);
                    HopperTarget::Chest(halves)
                }),
            )
        }
        "BlockFurnace" => {
            if w.furnace_tile(x, y, z).is_none() {
                return Err("furnace without its tile entity");
            }
            Ok(Some(HopperTarget::Furnace((x, y, z))))
        }
        "BlockDispenser" | "BlockDropper" => {
            if w.dispenser_tile(x, y, z).is_none() {
                return Err("dispenser without its tile entity");
            }
            Ok(Some(HopperTarget::Dispenser((x, y, z))))
        }
        // Other tile entities are not inventories.
        _ => Ok(None),
    }
}

impl HopperTarget {
    /// `getSizeInventory()`.
    fn size(&self) -> usize {
        match self {
            Self::Chest(halves) => halves.len() * crate::tile::CHEST_SLOTS,
            Self::Furnace(_) => crate::tile::FURNACE_SLOTS,
            Self::Dispenser(_) => crate::tile::DISPENSER_SLOTS,
            Self::Hopper(_) => crate::tile::HOPPER_SLOTS,
        }
    }

    /// `getStackInSlot(slot)`.
    fn get(&self, w: &dyn BlockWorld, slot: usize) -> Option<crate::item::ItemStack> {
        match self {
            Self::Chest(halves) => {
                let (x, y, z) = *halves.get(slot / crate::tile::CHEST_SLOTS)?;
                w.chest_tile(x, y, z)?.contents[slot % crate::tile::CHEST_SLOTS].clone()
            }
            Self::Furnace((x, y, z)) => w.furnace_tile(*x, *y, *z)?.contents.get(slot)?.clone(),
            Self::Dispenser((x, y, z)) => w.dispenser_tile(*x, *y, *z)?.contents.get(slot)?.clone(),
            Self::Hopper((x, y, z)) => w.hopper_tile(*x, *y, *z)?.contents.get(slot)?.clone(),
        }
    }

    /// Writes a slot without any side effect.
    fn put_raw(&self, w: &mut dyn BlockWorld, slot: usize, stack: Option<crate::item::ItemStack>) {
        match self {
            Self::Chest(halves) => {
                if let Some(&(x, y, z)) = halves.get(slot / crate::tile::CHEST_SLOTS)
                    && let Some(t) = w.chest_tile_mut(x, y, z)
                {
                    t.contents[slot % crate::tile::CHEST_SLOTS] = stack;
                }
            }
            Self::Furnace((x, y, z)) => {
                if let Some(s) = w
                    .furnace_tile_mut(*x, *y, *z)
                    .and_then(|t| t.contents.get_mut(slot))
                {
                    *s = stack;
                }
            }
            Self::Dispenser((x, y, z)) => {
                if let Some(s) = w
                    .dispenser_tile_mut(*x, *y, *z)
                    .and_then(|t| t.contents.get_mut(slot))
                {
                    *s = stack;
                }
            }
            Self::Hopper((x, y, z)) => {
                if let Some(s) = w
                    .hopper_tile_mut(*x, *y, *z)
                    .and_then(|t| t.contents.get_mut(slot))
                {
                    *s = stack;
                }
            }
        }
    }

    /// `markDirty()` (of both halves, upper first, for a double chest).
    fn mark_dirty(&self, w: &mut dyn BlockWorld) {
        let positions: Vec<(i32, i32, i32)> = match self {
            Self::Chest(halves) => halves.clone(),
            Self::Furnace(p) | Self::Dispenser(p) | Self::Hopper(p) => vec![*p],
        };
        for (x, y, z) in positions {
            let block = w.block(x, y, z);
            tile_mark_dirty(w, x, y, z, block);
        }
    }

    /// `markDirty()` of the chest half or dispenser holding `slot` (their
    /// `setInventorySlotContents` and `decrStackSize` call it; the
    /// furnace's and the hopper's do not).
    fn mark_slot_dirty(&self, w: &mut dyn BlockWorld, slot: usize) {
        match self {
            Self::Chest(halves) => {
                if let Some(&(x, y, z)) = halves.get(slot / crate::tile::CHEST_SLOTS) {
                    let block = w.block(x, y, z);
                    tile_mark_dirty(w, x, y, z, block);
                }
            }
            Self::Dispenser((x, y, z)) => {
                let block = w.block(*x, *y, *z);
                tile_mark_dirty(w, *x, *y, *z, block);
            }
            Self::Furnace(_) | Self::Hopper(_) => {}
        }
    }

    /// `setInventorySlotContents(slot, stack)`: cut to the limit of 64; the
    /// chest (half) and the dispenser mark themselves dirty, the furnace and
    /// the hopper do not.
    fn set(&self, w: &mut dyn BlockWorld, slot: usize, stack: Option<crate::item::ItemStack>) {
        let stack = stack.map(|mut s| {
            if s.size > 64 {
                s.size = 64;
            }
            s
        });
        self.put_raw(w, slot, stack);
        self.mark_slot_dirty(w, slot);
    }

    /// `decrStackSize(slot, count)`: the chest (half) and the dispenser
    /// mark themselves dirty when the slot held something.
    fn decr(&self, w: &mut dyn BlockWorld, slot: usize, count: i32) -> Option<crate::item::ItemStack> {
        let mut stack = self.get(w, slot)?;
        let taken = if stack.size <= count {
            self.put_raw(w, slot, None);
            stack
        } else {
            let taken = stack.split(count);
            self.put_raw(w, slot, (stack.size != 0).then_some(stack));
            taken
        };
        self.mark_slot_dirty(w, slot);
        Some(taken)
    }

    /// Whether this is an `ISidedInventory` (the furnace).
    fn is_sided(&self) -> bool {
        matches!(self, Self::Furnace(_))
    }

    /// `isItemValidForSlot` and, for the furnace (an `ISidedInventory`),
    /// `canInsertItem` (the same check): only fuel goes in slot 1, nothing
    /// in slot 2.
    fn can_insert(&self, w: &dyn BlockWorld, slot: usize, stack: &crate::item::ItemStack) -> bool {
        match self {
            Self::Furnace(_) => match slot {
                2 => false,
                1 => {
                    let items = w.items().unwrap_or(fallback_items());
                    let recipes = w.furnace_recipes().unwrap_or(fallback_furnace_recipes());
                    recipes.is_item_fuel(stack, items, w.blocks())
                }
                _ => true,
            },
            Self::Chest(_) | Self::Dispenser(_) | Self::Hopper(_) => true,
        }
    }

    /// `func_145890_b`: `ISidedInventory.canExtractItem` (the furnace's:
    /// not the fuel slot from below, unless it holds a bucket), true for
    /// the others.
    fn can_extract(&self, slot: usize, stack: &crate::item::ItemStack, side: i32) -> bool {
        match self {
            Self::Furnace(_) => side != 0 || slot != 1 || stack.item == 325,
            _ => true,
        }
    }

    /// The slots `TileEntityHopper` goes through for `side`: the furnace's
    /// `getSlotsForFace` (bottom `2, 1`, top `0`, sides `1`) when `side >
    /// -1`, every slot otherwise.
    fn slots_for(&self, side: i32) -> Vec<usize> {
        if self.is_sided() && side > -1 {
            return match side {
                0 => vec![2, 1],
                1 => vec![0],
                _ => vec![1],
            };
        }
        (0..self.size()).collect()
    }

    /// `func_152102_a`: every slot it would fill (for `side`) holds a full
    /// stack (`getMaxStackSize`).
    fn is_full(&self, w: &dyn BlockWorld, side: i32) -> bool {
        let items = w.items().unwrap_or(fallback_items());
        self.slots_for(side).into_iter().all(|slot| {
            self.get(w, slot)
                .is_some_and(|s| s.size == s.max_stack_size(items))
        })
    }

    /// `func_152103_b`: every slot it would give from (for `side`) is
    /// empty.
    fn is_empty(&self, w: &dyn BlockWorld, side: i32) -> bool {
        self.slots_for(side)
            .into_iter()
            .all(|slot| self.get(w, slot).is_none())
    }
}

/// `TileEntityHopper.func_145889_a(inventory, stack, side)`: puts `stack`
/// into the first slots that take it (`func_145899_c`: an empty slot takes
/// the whole stack, a stack of the same item, damage and tag tops up to the
/// item's limit; a hopper that took something waits 8 ticks); returns what
/// is left (`None` when nothing is).
fn hopper_insert(
    w: &mut dyn BlockWorld,
    target: &HopperTarget,
    stack: crate::item::ItemStack,
    side: i32,
) -> Option<crate::item::ItemStack> {
    let mut stack = Some(stack);
    for slot in target.slots_for(side) {
        let Some(mut s) = stack.take() else { break };
        if s.size <= 0 {
            stack = Some(s);
            break;
        }
        if !target.can_insert(w, slot, &s) {
            stack = Some(s);
            continue;
        }
        let mut changed = false;
        match target.get(w, slot) {
            None => {
                target.set(w, slot, Some(s));
                changed = true;
            }
            Some(mut existing) => {
                let items = w.items().unwrap_or(fallback_items());
                // func_145894_a.
                let combine = existing.item == s.item
                    && existing.damage() == s.damage()
                    && existing.size <= existing.max_stack_size(items)
                    && existing.tags_equal(&s);
                if combine {
                    let room = s.max_stack_size(items) - existing.size;
                    let moved = s.size.min(room);
                    s.size -= moved;
                    existing.size += moved;
                    target.put_raw(w, slot, Some(existing));
                    changed = moved > 0;
                }
                stack = Some(s);
            }
        }
        if changed {
            if let HopperTarget::Hopper((x, y, z)) = *target {
                if let Some(t) = w.hopper_tile_mut(x, y, z) {
                    t.transfer_cooldown = 8;
                }
                target.mark_dirty(w);
            }
            target.mark_dirty(w);
        }
    }
    stack.filter(|s| s.size != 0)
}

/// What a hopper's update would look at that is not ported: an unported
/// inventory in front or above, or a facing of 6 or 7 (vanilla throws on
/// `Facing.offsetsXForSide[6]`). `None` when it can run.
fn refuse_hopper_update(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
    let tile = w.hopper_tile(x, y, z)?;
    // updateEntity only transfers when the cooldown runs out, and only
    // while not powered.
    if tile.transfer_cooldown - 1 > 0 {
        return None;
    }
    let meta = w.metadata(x, y, z);
    if meta & 8 != 0 {
        return None;
    }
    let items = w.items().unwrap_or(fallback_items());
    if tile.contents.iter().any(Option::is_some) {
        let Some(&(fx, fy, fz)) = crate::tile::FACING_OFFSETS.get(usize::from(meta & 7)) else {
            return Some("hopper facing 6 or 7");
        };
        if let Err(e) = hopper_inventory_at(w, x + fx, y + fy, z + fz) {
            return Some(e);
        }
    }
    let full = tile
        .contents
        .iter()
        .all(|s| s.as_ref().is_some_and(|s| s.size == s.max_stack_size(items)));
    if !full && let Err(e) = hopper_inventory_at(w, x, y + 1, z) {
        return Some(e);
    }
    None
}

/// `TileEntityHopper.updateEntity`: the cooldown counts down; when it runs
/// out, `func_145887_i` moves an item. Waits (nothing changes) while its
/// update would touch something that is not ported.
pub fn hopper_update_entity<M: crate::light::ChunkMap + ?Sized>(
    w: &mut crate::light::Lighting<'_, M>,
    entities: &mut crate::entity::list::EntityList,
    items: &crate::item::ItemRegistry,
    (x, y, z): (i32, i32, i32),
) {
    if refuse_hopper_update(w, x, y, z).is_some() {
        return;
    }
    let Some(tile) = BlockWorld::hopper_tile_mut(w, x, y, z) else {
        return;
    };
    tile.transfer_cooldown -= 1;
    if tile.is_on_transfer_cooldown() {
        return;
    }
    tile.transfer_cooldown = 0;
    hopper_transfer(w, entities, items, x, y, z);
}

/// `TileEntityHopper.func_145887_i`: while not powered, pushes one item
/// into the inventory it faces (unless it is empty) and pulls one from
/// above (unless it is full); after either, it waits 8 ticks.
fn hopper_transfer<M: crate::light::ChunkMap + ?Sized>(
    w: &mut crate::light::Lighting<'_, M>,
    entities: &mut crate::entity::list::EntityList,
    items: &crate::item::ItemRegistry,
    x: i32,
    y: i32,
    z: i32,
) -> bool {
    let Some(tile) = BlockWorld::hopper_tile(w, x, y, z) else {
        return false;
    };
    let meta = BlockWorld::metadata(w, x, y, z);
    // BlockHopper.getActiveStateFromMetadata.
    if tile.is_on_transfer_cooldown() || meta & 8 == 8 {
        return false;
    }
    let empty = tile.contents.iter().all(Option::is_none);
    let full = tile
        .contents
        .iter()
        .all(|s| s.as_ref().is_some_and(|s| s.size == s.max_stack_size(items)));
    let mut moved = false;
    if !empty {
        moved = hopper_push(w, x, y, z, meta);
    }
    if !full {
        moved = hopper_pull(w, entities, items, x, y, z) || moved;
    }
    if moved {
        if let Some(t) = BlockWorld::hopper_tile_mut(w, x, y, z) {
            t.transfer_cooldown = 8;
        }
        let block = BlockWorld::block(w, x, y, z);
        tile_mark_dirty(w, x, y, z, block);
    }
    moved
}

/// `func_145883_k`: the first stack that can give one item to the
/// inventory in front (from the opposite side) does.
fn hopper_push(w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, meta: u8) -> bool {
    let facing = usize::from(meta & 7);
    let Some(&(fx, fy, fz)) = crate::tile::FACING_OFFSETS.get(facing) else {
        return false;
    };
    let Ok(Some(target)) = hopper_inventory_at(w, x + fx, y + fy, z + fz) else {
        return false;
    };
    let side = OPPOSITE_SIDE[facing];
    if target.is_full(w, side) {
        return false;
    }
    let own = HopperTarget::Hopper((x, y, z));
    for slot in 0..crate::tile::HOPPER_SLOTS {
        let Some(copy) = own.get(w, slot) else {
            continue;
        };
        let Some(one) = own.decr(w, slot, 1) else {
            continue;
        };
        if hopper_insert(w, &target, one, side).is_none() {
            target.mark_dirty(w);
            return true;
        }
        own.set(w, slot, Some(copy));
    }
    false
}

/// `func_145891_a`: one item from the inventory above (from its bottom
/// side), or else the first item entity lying in the block above.
fn hopper_pull<M: crate::light::ChunkMap + ?Sized>(
    w: &mut crate::light::Lighting<'_, M>,
    entities: &mut crate::entity::list::EntityList,
    items: &crate::item::ItemRegistry,
    x: i32,
    y: i32,
    z: i32,
) -> bool {
    let own = HopperTarget::Hopper((x, y, z));
    match hopper_inventory_at(w, x, y + 1, z) {
        Ok(Some(source)) => {
            if source.is_empty(w, 0) {
                return false;
            }
            for slot in source.slots_for(0) {
                // func_145892_a.
                let Some(stack) = source.get(w, slot) else {
                    continue;
                };
                if !source.can_extract(slot, &stack, 0) {
                    continue;
                }
                let Some(one) = source.decr(w, slot, 1) else {
                    continue;
                };
                if hopper_insert(w, &own, one, -1).is_none() {
                    source.mark_dirty(w);
                    return true;
                }
                source.set(w, slot, Some(stack));
            }
            false
        }
        Ok(None) => {
            // func_145897_a: the first living item entity in the block above.
            let bb = mc_core::math::AxisAlignedBB::new(
                f64::from(x),
                f64::from(y + 1),
                f64::from(z),
                f64::from(x + 1),
                f64::from(y + 2),
                f64::from(z + 1),
            );
            let Some(id) = entities
                .items_within(&bb)
                .into_iter()
                .find(|&id| entities.get_item(id).is_some_and(|e| !e.base.dead))
            else {
                return false;
            };
            // func_145898_a.
            let Some(copy) = entities.get_item(id).map(crate::entity::item::EntityItem::stack) else {
                return false;
            };
            let left = hopper_insert(w, &own, copy, -1);
            let Some(e) = entities.get_item_mut(id) else {
                return false;
            };
            match left {
                Some(left) => {
                    e.set_stack(Some(left), items);
                    false
                }
                None => {
                    e.base.set_dead();
                    true
                }
            }
        }
        Err(_) => false,
    }
}

fn fallback_furnace_recipes() -> &'static crate::crafting::FurnaceRecipes {
    static RECIPES: std::sync::OnceLock<crate::crafting::FurnaceRecipes> =
        std::sync::OnceLock::new();
    RECIPES.get_or_init(crate::crafting::FurnaceRecipes::vanilla)
}

/// `BlockDispenser` and its subclass `BlockDropper` (`dropper`), with the
/// block's own `Random` (`field_149942_b`) for scattering the contents when
/// it breaks.
#[derive(Debug)]
struct Dispenser {
    id: u16,
    dropper: bool,
    rand: std::sync::Mutex<mc_core::JavaRandom>,
}

impl Dispenser {
    /// `BlockDispenser.field_149942_b` (`new Random()` of the block
    /// instance), for seeding.
    fn random(&self) -> std::sync::MutexGuard<'_, mc_core::JavaRandom> {
        self.rand
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// `EnumFacing.getFront(metadata & 7)`'s offsets.
    fn facing(meta: u8) -> (i32, i32, i32) {
        crate::tile::FACING_OFFSETS[usize::from(meta & 7) % 6]
    }

    /// `func_149938_m`: faces away from a full block on one side when the
    /// opposite side is not one (south by default).
    fn set_default_direction(w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let full = |w: &dyn BlockWorld, x: i32, z: i32| {
            w.blocks()
                .def(w.block(x, y, z))
                .is_some_and(|d| d.info.full_block)
        };
        let zn = full(w, x, z - 1);
        let zp = full(w, x, z + 1);
        let xn = full(w, x - 1, z);
        let xp = full(w, x + 1, z);
        let mut facing = 3;
        if zn && !zp {
            facing = 3;
        }
        if zp && !zn {
            facing = 2;
        }
        if xn && !xp {
            facing = 5;
        }
        if xp && !xn {
            facing = 4;
        }
        w.set_metadata_with_notify(x, y, z, facing, 2);
    }

    /// `BehaviorDefaultDispenseItem.dispense`: one item of `stack` flies out
    /// 0.7 along the facing (0.3 lower), with the click (1000) and the smoke
    /// (2000) effects.
    fn default_dispense(
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        stack: &mut crate::item::ItemStack,
    ) {
        let (fx, fy, fz) = Self::facing(w.metadata(x, y, z));
        // getIPositionFromBlockSource.
        let px = f64::from(x) + 0.5 + 0.7 * f64::from(fx);
        let py = f64::from(y) + 0.5 + 0.7 * f64::from(fy);
        let pz = f64::from(z) + 0.5 + 0.7 * f64::from(fz);
        let one = stack.split(1);
        // doDispense(world, stack, 6, facing, position).
        let speed = 6.0;
        let v = w.rand().next_double() * 0.1 + 0.2;
        let mut mx = f64::from(fx) * v;
        let mut my = 0.200_000_002_980_232_24;
        let mut mz = f64::from(fz) * v;
        mx += w.rand().next_gaussian() * 0.007_499_999_832_361_937 * speed;
        my += w.rand().next_gaussian() * 0.007_499_999_832_361_937 * speed;
        mz += w.rand().next_gaussian() * 0.007_499_999_832_361_937 * speed;
        w.drop_item_with_motion(px, py - 0.3, pz, (mx, my, mz), one);
        // The facing is read again (the same metadata).
        let (fx, _, fz) = Self::facing(w.metadata(x, y, z));
        w.play_aux_sfx(false, 1000, x, y, z, 0);
        w.play_aux_sfx(false, 2000, x, y, z, fx + 1 + (fz + 1) * 3);
    }

    /// The tile entity, created when missing (`World.getTileEntity` makes a
    /// block's tile entity on demand).
    fn ensure_tile(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        if w.dispenser_tile(x, y, z).is_none() {
            w.set_dispenser_tile(x, y, z, crate::tile::DispenserTile::new(self.dropper));
        }
    }

    /// The slot `func_146017_i` would pick now (on a copy of the tile's
    /// random) and its stack.
    fn next_pick(
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<(usize, crate::item::ItemStack)> {
        let mut tile = w.dispenser_tile(x, y, z)?.clone();
        let slot = tile.pick_slot()?;
        Some((slot, tile.contents[slot].clone()?))
    }

    /// `func_149941_e`: dispenses (or, for a dropper, passes on into the
    /// inventory in front) one item of a random slot.
    fn dispense(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        self.ensure_tile(w, x, y, z);
        let Some(slot) = w.dispenser_tile_mut(x, y, z).and_then(|t| t.pick_slot()) else {
            w.play_aux_sfx(false, 1001, x, y, z, 0);
            return;
        };
        let Some(mut stack) = w
            .dispenser_tile(x, y, z)
            .and_then(|t| t.contents[slot].clone())
        else {
            return;
        };
        let after = if self.dropper {
            let facing = usize::from(w.metadata(x, y, z) & 7);
            // Facing 6 or 7 throws in vanilla (refused before the tick).
            let Some(&(fx, fy, fz)) = crate::tile::FACING_OFFSETS.get(facing) else {
                return;
            };
            match hopper_inventory_at(w, x + fx, y + fy, z + fz) {
                Ok(Some(target)) => {
                    let mut one = stack.clone();
                    let one = one.split(1);
                    if hopper_insert(w, &target, one, OPPOSITE_SIDE[facing]).is_none() {
                        stack.size -= 1;
                        (stack.size != 0).then_some(stack)
                    } else {
                        Some(stack)
                    }
                }
                _ => {
                    Self::default_dispense(w, x, y, z, &mut stack);
                    (stack.size != 0).then_some(stack)
                }
            }
        } else {
            Self::default_dispense(w, x, y, z, &mut stack);
            (stack.size != 0).then_some(stack)
        };
        if let Some(t) = w.dispenser_tile_mut(x, y, z) {
            t.set_slot(slot, after);
        }
        tile_mark_dirty(w, x, y, z, self.id);
    }

    /// Drops every stack the way `breakBlock` does, with the block's own
    /// random.
    fn drop_contents(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        slots: impl IntoIterator<Item = Option<crate::item::ItemStack>>,
    ) {
        let mut rand = self.random();
        drop_contents_with_own_random(&mut rand, w, x, y, z, slots);
    }
}

/// How `BlockDispenser.breakBlock` and `BlockHopper.breakBlock` scatter
/// their contents with the block's own `Random`: each stack from a random
/// spot in the block, in pieces of 10 to 30, with a little random motion.
fn drop_contents_with_own_random(
    rand: &mut mc_core::JavaRandom,
    w: &mut dyn BlockWorld,
    x: i32,
    y: i32,
    z: i32,
    slots: impl IntoIterator<Item = Option<crate::item::ItemStack>>,
) {
    for slot in slots {
        let Some(mut stack) = slot else { continue };
        let ox = rand.next_float() * 0.8 + 0.1;
        let oy = rand.next_float() * 0.8 + 0.1;
        let oz = rand.next_float() * 0.8 + 0.1;
        while stack.size > 0 {
            let split = (rand.next_int_bounded(21) + 10).min(stack.size);
            let piece = stack.split(split);
            let mx = f64::from((rand.next_gaussian() as f32) * 0.05);
            let my = f64::from((rand.next_gaussian() as f32) * 0.05 + 0.2);
            let mz = f64::from((rand.next_gaussian() as f32) * 0.05);
            w.drop_item_with_motion(
                f64::from(x as f32 + ox),
                f64::from(y as f32 + oy),
                f64::from(z as f32 + oz),
                (mx, my, mz),
                piece,
            );
        }
    }
}

impl BlockBehavior for Dispenser {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "updateTick"
                | "onNeighborBlockChange"
                | "onBlockAdded"
                | "breakBlock"
                | "onBlockActivated"
                | "onBlockPlacedBy"
                | "onBlockEventReceived"
                | "tickRate"
                | "createNewTileEntity"
                | "getComparatorInputOverride"
        )
    }

    fn tick_rate(&self, _w: &dyn BlockWorld) -> i32 {
        4
    }

    fn refuse_reaction(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        // isBlockIndirectlyGettingPowered here and one block up.
        unported_power_near(w, x, y, z, 2).or_else(|| unported_power_near(w, x, y + 1, z, 2))
    }

    fn refuse_tick(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        let (_, stack) = Self::next_pick(w, x, y, z)?;
        if self.dropper {
            let facing = usize::from(w.metadata(x, y, z) & 7);
            let Some(&(fx, fy, fz)) = crate::tile::FACING_OFFSETS.get(facing) else {
                // Facing.offsetsXForSide[6 or 7]: vanilla throws.
                return Some("dropper facing 6 or 7");
            };
            return hopper_inventory_at(w, x + fx, y + fy, z + fz).err();
        }
        let items = w.items().unwrap_or(fallback_items());
        has_own_dispense_behavior(items, &stack)
            .then_some("dispense behaviour of the item not ported")
    }

    fn on_block_added(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        // BlockContainer / Chunk: the tile entity comes with the block.
        self.ensure_tile(w, x, y, z);
        Self::set_default_direction(w, x, y, z);
    }

    fn on_block_placed_by_stack(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        placer: Placer,
        display_name: Option<&str>,
    ) {
        let facing = determine_orientation(x, y, z, placer);
        w.set_metadata_with_notify(x, y, z, facing, 2);
        if let Some(name) = display_name {
            self.ensure_tile(w, x, y, z);
            if let Some(tile) = w.dispenser_tile_mut(x, y, z) {
                tile.custom_name = Some(name.to_owned());
            }
        }
    }

    fn on_neighbor_block_change(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, _: u16) {
        let powered = indirectly_powered(w, x, y, z) || indirectly_powered(w, x, y + 1, z);
        let meta = i32::from(w.metadata(x, y, z));
        let triggered = meta & 8 != 0;
        if powered && !triggered {
            w.schedule_update(x, y, z, self.id, self.tick_rate(w));
            w.set_metadata_with_notify(x, y, z, meta | 8, 4);
        } else if !powered && triggered {
            w.set_metadata_with_notify(x, y, z, meta & !8, 4);
        }
    }

    fn update_tick(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        self.dispense(w, x, y, z);
    }

    fn on_block_activated(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        self.ensure_tile(w, x, y, z);
        w.open_dispenser(x, y, z);
        true
    }

    fn break_block(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, _meta: u8) {
        // super.breakBlock (BlockContainer) removes the tile entity.
        let Some(tile) = w.remove_dispenser_tile(x, y, z) else {
            return;
        };
        self.drop_contents(w, x, y, z, tile.contents);
        // updateNeighborsAboutBlockChange(x, y, z, blockBroken).
        notify_comparators(w, x, y, z, self.id);
    }

    fn own_random(&self) -> Option<std::sync::MutexGuard<'_, mc_core::JavaRandom>> {
        Some(self.random())
    }

    fn comparator_input_override(
        &self,
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _side: i32,
    ) -> i32 {
        let Some(tile) = w.dispenser_tile(x, y, z) else {
            return 0;
        };
        let items = w.items().unwrap_or(fallback_items());
        calc_redstone_from_inventory(&tile.contents, 64, items)
    }
}

/// `BlockHopper`, with the block's own `Random` (`field_149922_a`) for
/// scattering the contents when it breaks. Bit 8 of the metadata turns it
/// off (while powered), bits `0..=2` are its facing.
#[derive(Debug)]
struct Hopper {
    id: u16,
    rand: std::sync::Mutex<mc_core::JavaRandom>,
}

impl Hopper {
    /// `BlockHopper.field_149922_a` (`new Random()` of the block
    /// instance), for seeding.
    fn random(&self) -> std::sync::MutexGuard<'_, mc_core::JavaRandom> {
        self.rand
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The tile entity, created when missing (`World.getTileEntity` makes a
    /// block's tile entity on demand).
    fn ensure_tile(w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        if w.hopper_tile(x, y, z).is_none() {
            w.set_hopper_tile(x, y, z, crate::tile::HopperTile::new());
        }
    }

    /// `func_149919_e` (`updateBlockData`): off (bit 8) while powered,
    /// told with flag 4 only.
    fn update_block_data(w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let meta = i32::from(w.metadata(x, y, z));
        // getDirectionFromMetadata / getActiveStateFromMetadata.
        let facing = meta & 7;
        let active = !indirectly_powered(w, x, y, z);
        let was_active = meta & 8 != 8;
        if active != was_active {
            w.set_metadata_with_notify(x, y, z, facing | if active { 0 } else { 8 }, 4);
        }
    }
}

impl BlockBehavior for Hopper {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "onNeighborBlockChange"
                | "onBlockAdded"
                | "breakBlock"
                | "onBlockActivated"
                | "onBlockPlaced"
                | "onBlockPlacedBy"
                | "addCollisionBoxesToList"
                | "setBlockBoundsBasedOnState"
                | "onBlockEventReceived"
                | "createNewTileEntity"
                | "getComparatorInputOverride"
        )
    }

    fn on_block_placed(&self, side: i32, _hit: (f32, f32, f32), _metadata: i32) -> i32 {
        // Facing.oppositeSide[side], never up.
        let facing = usize::try_from(side)
            .ok()
            .and_then(|s| OPPOSITE_SIDE.get(s).copied())
            .unwrap_or(0);
        if facing == 1 { 0 } else { facing }
    }

    fn on_block_placed_by_stack(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _placer: Placer,
        display_name: Option<&str>,
    ) {
        if let Some(name) = display_name {
            Self::ensure_tile(w, x, y, z);
            if let Some(tile) = w.hopper_tile_mut(x, y, z) {
                tile.custom_name = Some(name.to_owned());
            }
        }
    }

    fn refuse_add(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        unported_power_near(w, x, y, z, 2)
    }

    fn refuse_reaction(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        unported_power_near(w, x, y, z, 2)
    }

    fn on_block_added(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        // BlockContainer / Chunk: the tile entity comes with the block.
        Self::ensure_tile(w, x, y, z);
        Self::update_block_data(w, x, y, z);
    }

    fn on_neighbor_block_change(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, _: u16) {
        Self::update_block_data(w, x, y, z);
    }

    fn on_block_activated(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        Self::ensure_tile(w, x, y, z);
        w.open_hopper(x, y, z);
        true
    }

    fn break_block(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, _meta: u8) {
        // super.breakBlock (BlockContainer) removes the tile entity.
        let Some(tile) = w.remove_hopper_tile(x, y, z) else {
            return;
        };
        let mut rand = self.random();
        drop_contents_with_own_random(&mut rand, w, x, y, z, tile.contents);
        drop(rand);
        // updateNeighborsAboutBlockChange(x, y, z, blockBroken).
        notify_comparators(w, x, y, z, self.id);
    }

    fn own_random(&self) -> Option<std::sync::MutexGuard<'_, mc_core::JavaRandom>> {
        Some(self.random())
    }

    fn comparator_input_override(
        &self,
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _side: i32,
    ) -> i32 {
        let Some(tile) = w.hopper_tile(x, y, z) else {
            return 0;
        };
        let items = w.items().unwrap_or(fallback_items());
        calc_redstone_from_inventory(&tile.contents, 64, items)
    }
}

/// `BlockRedstoneComparator`: compare and subtract modes, side inputs,
/// `getComparatorInputOverride` behind it, and `TileEntityComparator`.
#[derive(Debug)]
struct Comparator {
    id: u16,
    powered: bool,
}

impl Comparator {
    fn dir(meta: i32) -> usize {
        (meta & 3) as usize
    }

    fn is_powered_state(&self, meta: i32) -> bool {
        self.powered || (meta & 8) != 0
    }

    fn is_subtract(meta: i32) -> bool {
        (meta & 4) == 4
    }

    fn unpowered_id(&self, w: &dyn BlockWorld) -> u16 {
        if !self.powered {
            self.id
        } else {
            w.blocks()
                .id_from_name("unpowered_comparator")
                .unwrap_or(self.id)
        }
    }

    fn input_strength(w: &dyn BlockWorld, x: i32, y: i32, z: i32, meta: i32) -> i32 {
        let mut strength = Repeater::input(w, x, y, z, meta);
        let d = Self::dir(meta);
        let (bx, bz) = (x + DIODE_DX[d], z + DIODE_DZ[d]);
        let opp_side = DIODE_FACING[(d + 2) % 4];
        let back_id = w.block(bx, y, bz);
        if let Some(def) = w.blocks().def(back_id)
            && def.info.has_comparator_output
            && let Some(b) = w.blocks().behavior(back_id)
        {
            strength = b.comparator_input_override(w, bx, y, bz, opp_side);
        } else if strength < 15 && is_normal_cube(w, bx, y, bz) {
            let (bx2, bz2) = (bx + DIODE_DX[d], bz + DIODE_DZ[d]);
            let back2_id = w.block(bx2, y, bz2);
            if let Some(def) = w.blocks().def(back2_id)
                && def.info.has_comparator_output
                && let Some(b) = w.blocks().behavior(back2_id)
            {
                strength = b.comparator_input_override(w, bx2, y, bz2, opp_side);
            }
        }
        strength
    }

    fn side_input(w: &dyn BlockWorld, x: i32, y: i32, z: i32, meta: i32) -> i32 {
        let side = |bx: i32, bz: i32, s: i32| {
            let id = w.block(bx, y, bz);
            if w.blocks().def(id).is_some_and(|d| d.info.can_provide_power) {
                if w.blocks().id_from_name("redstone_wire") == Some(id) {
                    i32::from(w.metadata(bx, y, bz))
                } else {
                    strong_power(w, bx, y, bz, s)
                }
            } else {
                0
            }
        };
        match Self::dir(meta) {
            0 | 2 => side(x - 1, z, 4).max(side(x + 1, z, 5)),
            _ => side(x, z + 1, 3).max(side(x, z - 1, 2)),
        }
    }

    fn output_strength(w: &dyn BlockWorld, x: i32, y: i32, z: i32, meta: i32) -> i32 {
        let inp = Self::input_strength(w, x, y, z, meta);
        if !Self::is_subtract(meta) {
            inp
        } else {
            (inp - Self::side_input(w, x, y, z, meta)).max(0)
        }
    }

    fn getting_input(w: &dyn BlockWorld, x: i32, y: i32, z: i32, meta: i32) -> bool {
        let inp = Self::input_strength(w, x, y, z, meta);
        if inp >= 15 {
            true
        } else if inp == 0 {
            false
        } else {
            let side = Self::side_input(w, x, y, z, meta);
            side == 0 || inp >= side
        }
    }

    fn update_output(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let meta = i32::from(w.metadata(x, y, z));
        let out = Self::output_strength(w, x, y, z, meta);
        let prev = w.comparator_tile(x, y, z).map_or(0, |t| t.output_signal);
        if let Some(t) = w.comparator_tile_mut(x, y, z) {
            t.output_signal = out;
        }
        if prev != out || !Self::is_subtract(meta) {
            let getting = Self::getting_input(w, x, y, z, meta);
            let was_powered = self.is_powered_state(meta);
            if was_powered && !getting {
                w.set_metadata_with_notify(x, y, z, meta & !8, 2);
            } else if !was_powered && getting {
                w.set_metadata_with_notify(x, y, z, meta | 8, 2);
            }
            self.notify_front(w, x, y, z);
        }
    }

    fn notify_front(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let ((fx, fy, fz), side) = Repeater::front(x, y, z, i32::from(w.metadata(x, y, z)));
        w.notify_block(fx, fy, fz, self.id);
        w.notify_neighbours_except(fx, fy, fz, self.id, side);
    }

    fn notify_all(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        for (dx, dy, dz) in [
            (1, 0, 0),
            (-1, 0, 0),
            (0, 0, 1),
            (0, 0, -1),
            (0, -1, 0),
            (0, 1, 0),
        ] {
            w.notify_neighbours(x + dx, y + dy, z + dz, self.id);
        }
    }

    fn refuse_back_comparator(w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        let d = Self::dir(i32::from(w.metadata(x, y, z)));
        let (bx, bz) = (x + DIODE_DX[d], z + DIODE_DZ[d]);
        let check = |px: i32, pz: i32| {
            let id = w.block(px, y, pz);
            if w.blocks()
                .def(id)
                .is_some_and(|def| def.info.has_comparator_output)
                && !w
                    .blocks()
                    .behavior(id)
                    .is_some_and(|b| b.ports("getComparatorInputOverride"))
            {
                Some("hasComparatorInputOverride")
            } else {
                None
            }
        };
        check(bx, bz).or_else(|| {
            if is_normal_cube(w, bx, y, bz) {
                check(bx + DIODE_DX[d], bz + DIODE_DZ[d])
            } else {
                None
            }
        })
    }
}

impl BlockBehavior for Comparator {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "updateTick"
                | "onNeighborBlockChange"
                | "onBlockAdded"
                | "breakBlock"
                | "getItemDropped"
                | "canPlaceBlockAt"
                | "onBlockActivated"
                | "onBlockPlacedBy"
                | "canBlockStay"
                | "isProvidingWeakPower"
                | "isProvidingStrongPower"
                | "onBlockEventReceived"
                | "onBlockDestroyedByPlayer"
                | "getItem"
                | "createNewTileEntity"
        )
    }

    fn can_place_block_at(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        Repeater::can_stay(w, x, y, z) && default_can_place(w, x, y, z)
    }

    fn refuse_reaction(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        unported_power_near(w, x, y, z, 2)
            .or_else(|| Self::refuse_back_comparator(w, x, y, z))
            .or_else(|| {
                if Repeater::can_stay(w, x, y, z) {
                    None
                } else {
                    w.check_reactions(x, y, z, self.id)
                }
            })
    }

    fn refuse_tick(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        unported_power_near(w, x, y, z, 2)
            .or_else(|| Self::refuse_back_comparator(w, x, y, z))
            .or_else(|| Repeater::refuse_front(w, x, y, z))
    }

    fn refuse_add(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        unported_power_near(w, x, y, z, 2)
            .or_else(|| Self::refuse_back_comparator(w, x, y, z))
            .or_else(|| Repeater::refuse_front(w, x, y, z))
    }

    fn refuse_break(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        Repeater::refuse_front(w, x, y, z)
    }

    fn refuse_activate(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        unported_power_near(w, x, y, z, 2)
            .or_else(|| Self::refuse_back_comparator(w, x, y, z))
            .or_else(|| Repeater::refuse_front(w, x, y, z))
            .or_else(|| w.check_notify(x, y, z))
    }

    fn on_block_placed_by(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, placer: Placer) {
        let facing = mc_core::math::floor_double(f64::from(placer.yaw * 4.0 / 360.0) + 0.5) & 3;
        let meta = (facing + 2) % 4;
        w.set_metadata_with_notify(x, y, z, meta, 3);
        if Self::getting_input(w, x, y, z, meta) {
            w.schedule_update(x, y, z, self.id, 1);
        }
    }

    fn on_block_added(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        self.notify_front(w, x, y, z);
        w.set_comparator_tile(x, y, z, crate::tile::ComparatorTile::new());
    }

    fn break_block(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, _metadata: u8) {
        w.remove_comparator_tile(x, y, z);
        self.notify_front(w, x, y, z);
    }

    fn on_block_destroyed_by_player(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _metadata: u8,
    ) {
        if self.powered {
            self.notify_all(w, x, y, z);
        }
    }

    fn on_block_activated(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        let meta = i32::from(w.metadata(x, y, z));
        let powered = self.is_powered_state(meta);
        let new_subtract = !Self::is_subtract(meta);
        let new_meta =
            (if new_subtract { 4 } else { 0 }) | (if powered { 8 } else { 0 }) | (meta & 3);
        w.play_sound(
            "random.click",
            f64::from(x) + 0.5,
            f64::from(y) + 0.5,
            f64::from(z) + 0.5,
            0.3,
            if new_subtract { 0.55 } else { 0.5 },
        );
        w.set_metadata_with_notify(x, y, z, new_meta, 2);
        self.update_output(w, x, y, z);
        true
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        if !Repeater::can_stay(w, x, y, z) {
            let meta = w.metadata(x, y, z);
            drop_block_as_item(w, self.id, x, y, z, meta, 0);
            set_block_to_air(w, x, y, z);
            self.notify_all(w, x, y, z);
            return;
        }
        if w.tick_scheduled_this_tick(x, y, z, self.id) {
            return;
        }
        let meta = i32::from(w.metadata(x, y, z));
        let out = Self::output_strength(w, x, y, z, meta);
        let prev = w.comparator_tile(x, y, z).map_or(0, |t| t.output_signal);
        if out != prev || self.is_powered_state(meta) != Self::getting_input(w, x, y, z, meta) {
            let d = Self::dir(meta);
            let (ox, oz) = (x - DIODE_DX[d], z - DIODE_DZ[d]);
            let ahead =
                is_diode(w, w.block(ox, y, oz)) && Self::dir(i32::from(w.metadata(ox, y, oz))) != d;
            let priority = if ahead { -1 } else { 0 };
            w.schedule_update_with_priority(x, y, z, self.id, 2, priority);
        }
    }

    fn update_tick(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        if self.powered {
            let meta = i32::from(w.metadata(x, y, z));
            let unpowered = self.unpowered_id(w);
            w.set_block_with_flags(x, y, z, unpowered, meta | 8, 4);
        }
        self.update_output(w, x, y, z);
    }

    fn item_dropped(
        &self,
        _own: u16,
        _w: &mut dyn BlockWorld,
        _metadata: u8,
        _fortune: i32,
    ) -> Option<u16> {
        // Items.comparator.
        Some(404)
    }

    fn weak_power(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32, side: i32) -> i32 {
        let meta = i32::from(w.metadata(x, y, z));
        if !self.is_powered_state(meta) {
            return 0;
        }
        if matches!((Self::dir(meta), side), (0, 3) | (1, 4) | (2, 2) | (3, 5)) {
            w.comparator_tile(x, y, z).map_or(0, |t| t.output_signal)
        } else {
            0
        }
    }

    fn strong_power(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32, side: i32) -> i32 {
        self.weak_power(w, x, y, z, side)
    }

    fn on_block_event(
        &self,
        _w: &mut dyn BlockWorld,
        _x: i32,
        _y: i32,
        _z: i32,
        _id: i32,
        _param: i32,
    ) -> bool {
        false
    }
}

/// `BlockRedstoneLight`: redstone lamp, 4-tick delay before turning off.
#[derive(Debug)]
struct RedstoneLamp {
    id: u16,
    lit: bool,
}

impl RedstoneLamp {
    fn other(&self, w: &dyn BlockWorld) -> Option<u16> {
        w.blocks().id_from_name(if self.lit {
            "redstone_lamp"
        } else {
            "lit_redstone_lamp"
        })
    }

    fn sync(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let powered = indirectly_powered(w, x, y, z);
        if self.lit && !powered {
            w.schedule_update(x, y, z, self.id, 4);
        } else if !self.lit
            && powered
            && let Some(lit_id) = self.other(w)
        {
            w.set_block_with_flags(x, y, z, lit_id, 0, 2);
        }
    }
}

impl BlockBehavior for RedstoneLamp {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "updateTick"
                | "onNeighborBlockChange"
                | "onBlockAdded"
                | "getItemDropped"
                | "getItem"
                | "createStackedBlock"
        )
    }

    fn refuse_add(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        unported_power_near(w, x, y, z, 2)
    }

    fn refuse_reaction(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        unported_power_near(w, x, y, z, 2)
    }

    fn refuse_tick(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        unported_power_near(w, x, y, z, 2)
    }

    fn on_block_added(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        self.sync(w, x, y, z);
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        self.sync(w, x, y, z);
    }

    fn update_tick(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        if self.lit
            && !indirectly_powered(w, x, y, z)
            && let Some(unlit_id) = self.other(w)
        {
            w.set_block_with_flags(x, y, z, unlit_id, 0, 2);
        }
    }

    fn item_dropped(
        &self,
        _own: u16,
        w: &mut dyn BlockWorld,
        _metadata: u8,
        _fortune: i32,
    ) -> Option<u16> {
        w.blocks().id_from_name("redstone_lamp")
    }
}

/// `BlockRedstoneOre`: lights on click/walk/activate, turns off on random tick,
/// drops 4..5 + fortune redstone dust and 1..5 XP.
#[derive(Debug)]
struct RedstoneOre {
    lit: bool,
}

impl RedstoneOre {
    fn activate(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        // func_150186_m: 6 particle attempts, 3 nextFloat() each.
        for _ in 0..6 {
            let _ = w.rand().next_float();
            let _ = w.rand().next_float();
            let _ = w.rand().next_float();
        }
        if !self.lit
            && let Some(lit_id) = w.blocks().id_from_name("lit_redstone_ore")
        {
            w.set_block_with_flags(x, y, z, lit_id, 0, 3);
        }
    }
}

impl BlockBehavior for RedstoneOre {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "updateTick"
                | "quantityDropped"
                | "getItemDropped"
                | "dropBlockAsItemWithChance"
                | "onBlockActivated"
                | "onEntityWalking"
                | "onBlockClicked"
                | "tickRate"
                | "quantityDroppedWithBonus"
                | "createStackedBlock"
        )
    }

    fn tick_rate(&self, _w: &dyn BlockWorld) -> i32 {
        30
    }

    fn on_block_clicked(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        self.activate(w, x, y, z);
    }

    fn on_entity_walking(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        self.activate(w, x, y, z);
    }

    fn on_block_activated(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        self.activate(w, x, y, z);
        false
    }

    fn update_tick(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        if self.lit
            && let Some(unlit_id) = w.blocks().id_from_name("redstone_ore")
        {
            w.set_block_with_flags(x, y, z, unlit_id, 0, 3);
        }
    }

    fn quantity_dropped(&self, w: &mut dyn BlockWorld, _metadata: u8, fortune: i32) -> i32 {
        let base = 4 + w.rand().next_int_bounded(2);
        let bonus = w.rand().next_int_bounded(fortune.max(0) + 1);
        base + bonus
    }

    fn item_dropped(
        &self,
        _own: u16,
        _w: &mut dyn BlockWorld,
        _metadata: u8,
        _fortune: i32,
    ) -> Option<u16> {
        // Items.redstone.
        Some(331)
    }

    fn drop_as_item(
        &self,
        own: u16,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        metadata: u8,
        fortune: i32,
    ) -> bool {
        drop_items_default(w, own, Some(self), x, y, z, metadata, fortune);
        let xp = 1 + w.rand().next_int_bounded(5);
        w.drop_xp(x, y, z, xp);
        true
    }
}

/// `BlockDaylightDetector`: weak power from sky light and sun angle every 20 ticks.
#[derive(Debug)]
struct DaylightDetector;

impl BlockBehavior for DaylightDetector {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "updateTick"
                | "onNeighborBlockChange"
                | "onBlockAdded"
                | "breakBlock"
                | "setBlockBoundsBasedOnState"
                | "isProvidingWeakPower"
                | "onBlockEventReceived"
                | "createNewTileEntity"
        )
    }

    fn weak_power(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32, _side: i32) -> i32 {
        i32::from(w.metadata(x, y, z))
    }

    fn on_block_added(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        w.set_daylight_detector_tile(x, y, z, crate::tile::DaylightDetectorTile::new());
    }

    fn break_block(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, _metadata: u8) {
        w.remove_daylight_detector_tile(x, y, z);
    }

    fn update_tick(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        if !w.has_sky() {
            return;
        }
        let prev = i32::from(w.metadata(x, y, z));
        let sky = w.saved_sky_light(x, y, z) - w.skylight_subtracted();
        let mut angle = w.celestial_angle_radians();
        if angle < std::f32::consts::PI {
            angle += (0.0 - angle) * 0.2;
        } else {
            angle += (std::f32::consts::PI * 2.0 - angle) * 0.2;
        }
        let val = sky as f32 * mc_core::math::cos(angle);
        let power = ((val + 0.5).floor() as i32).clamp(0, 15);
        if prev != power {
            w.set_metadata_with_notify(x, y, z, power, 3);
        }
    }
}

/// `BlockTripWireHook`: pairs up to 40 blocks apart across tripwire, powers on trigger.
#[derive(Debug)]
struct TripWireHook {
    id: u16,
}

impl TripWireHook {
    const ROTATE_OPPOSITE: [usize; 4] = [2, 3, 0, 1];

    fn notify_hook_neighbors(w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, dir: usize, id: u16) {
        w.notify_neighbours(x, y, z, id);
        match dir {
            3 => w.notify_neighbours(x - 1, y, z, id),
            1 => w.notify_neighbours(x + 1, y, z, id),
            0 => w.notify_neighbours(x, y, z - 1, id),
            2 => w.notify_neighbours(x, y, z + 1, id),
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn play_hook_sound(
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        attached: bool,
        powered: bool,
        was_attached: bool,
        was_powered: bool,
    ) {
        let (fx, fy, fz) = (f64::from(x) + 0.5, f64::from(y) + 0.1, f64::from(z) + 0.5);
        if powered && !was_powered {
            w.play_sound("random.click", fx, fy, fz, 0.4, 0.6);
        } else if !powered && was_powered {
            w.play_sound("random.click", fx, fy, fz, 0.4, 0.5);
        } else if attached && !was_attached {
            w.play_sound("random.click", fx, fy, fz, 0.4, 0.7);
        } else if !attached && was_attached {
            let pitch = 1.2 / (w.rand().next_float() * 0.2 + 0.9);
            w.play_sound("random.bowhit", fx, fy, fz, 0.4, pitch);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn update_line(
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        being_broken: bool,
        meta: i32,
        notify_self: bool,
        wire_dist: i32,
        wire_meta: i32,
    ) {
        let Some(hook_id) = w.blocks().id_from_name("tripwire_hook") else {
            return;
        };
        let Some(wire_id) = w.blocks().id_from_name("tripwire") else {
            return;
        };
        let dir = (meta & 3) as usize;
        let was_attached = (meta & 4) == 4;
        let was_powered = (meta & 8) == 8;
        let mut attached = !being_broken;
        let mut powered = false;
        let suspended = !has_solid_top_surface(w, x, y - 1, z);
        let (dx, dz) = (DIODE_DX[dir], DIODE_DZ[dir]);
        let mut other_dist = 0;
        let mut wires = [0_i32; 42];

        for k in 1..42 {
            let (bx, bz) = (x + dx * k, z + dz * k);
            let b = w.block(bx, y, bz);
            if b == hook_id {
                let bm = i32::from(w.metadata(bx, y, bz));
                if (bm & 3) as usize == Self::ROTATE_OPPOSITE[dir] {
                    other_dist = k;
                }
                break;
            }
            if b != wire_id && k != wire_dist {
                wires[k as usize] = -1;
                attached = false;
            } else {
                let wm = if k == wire_dist {
                    wire_meta
                } else {
                    i32::from(w.metadata(bx, y, bz))
                };
                let not_disarmed = (wm & 8) != 8;
                let triggered = (wm & 1) == 1;
                let w_suspended = (wm & 2) == 2;
                attached &= w_suspended == suspended;
                powered |= not_disarmed && triggered;
                wires[k as usize] = wm;
                if k == wire_dist {
                    w.schedule_update(x, y, z, hook_id, 10);
                    attached &= not_disarmed;
                }
            }
        }

        attached &= other_dist > 1;
        powered &= attached;
        let flags = (if attached { 4 } else { 0 }) | (if powered { 8 } else { 0 });
        let new_meta = (dir as i32) | flags;

        if other_dist > 0 {
            let (ox, oz) = (x + dx * other_dist, z + dz * other_dist);
            let opp = Self::ROTATE_OPPOSITE[dir];
            w.set_metadata_with_notify(ox, y, oz, (opp as i32) | flags, 3);
            Self::notify_hook_neighbors(w, ox, y, oz, opp, hook_id);
            Self::play_hook_sound(w, ox, y, oz, attached, powered, was_attached, was_powered);
        }

        Self::play_hook_sound(w, x, y, z, attached, powered, was_attached, was_powered);

        if !being_broken {
            w.set_metadata_with_notify(x, y, z, new_meta, 3);
            if notify_self {
                Self::notify_hook_neighbors(w, x, y, z, dir, hook_id);
            }
        }

        if was_attached != attached {
            for k in 1..other_dist {
                let wm = wires[k as usize];
                if wm >= 0 {
                    let (wx, wz) = (x + dx * k, z + dz * k);
                    let updated = if attached { wm | 4 } else { wm & !4 };
                    w.set_metadata_with_notify(wx, y, wz, updated, 3);
                }
            }
        }
    }
}

impl BlockBehavior for TripWireHook {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "updateTick"
                | "onNeighborBlockChange"
                | "breakBlock"
                | "canPlaceBlockOnSide"
                | "canPlaceBlockAt"
                | "onBlockPlaced"
                | "onPostBlockPlaced"
                | "getCollisionBoundingBoxFromPool"
                | "setBlockBoundsBasedOnState"
                | "isProvidingWeakPower"
                | "isProvidingStrongPower"
                | "tickRate"
        )
    }

    fn tick_rate(&self, _w: &dyn BlockWorld) -> i32 {
        10
    }

    fn can_place_block_on_side(
        &self,
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        side: i32,
    ) -> bool {
        (side == 2 && is_normal_cube(w, x, y, z + 1))
            || (side == 3 && is_normal_cube(w, x, y, z - 1))
            || (side == 4 && is_normal_cube(w, x + 1, y, z))
            || (side == 5 && is_normal_cube(w, x - 1, y, z))
    }

    fn can_place_block_at(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        is_normal_cube(w, x - 1, y, z)
            || is_normal_cube(w, x + 1, y, z)
            || is_normal_cube(w, x, y, z - 1)
            || is_normal_cube(w, x, y, z + 1)
    }

    fn on_block_placed_in(
        &self,
        w: &dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        side: i32,
        _hit: (f32, f32, f32),
        _metadata: i32,
    ) -> i32 {
        if side == 2 && normal_cube_default(w, x, y, z + 1, true) {
            2
        } else if side == 3 && normal_cube_default(w, x, y, z - 1, true) {
            0
        } else if side == 4 && normal_cube_default(w, x + 1, y, z, true) {
            1
        } else if side == 5 && normal_cube_default(w, x - 1, y, z, true) {
            3
        } else {
            0
        }
    }

    fn on_post_block_placed(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, metadata: u8) {
        Self::update_line(w, x, y, z, false, i32::from(metadata), false, -1, 0);
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        neighbor: u16,
    ) {
        if neighbor == self.id {
            return;
        }
        if !self.can_place_block_at(w, x, y, z) {
            let meta = w.metadata(x, y, z);
            drop_block_as_item(w, self.id, x, y, z, meta, 0);
            set_block_to_air(w, x, y, z);
            return;
        }
        let meta = w.metadata(x, y, z);
        let dir = meta & 3;
        let detached = (!is_normal_cube(w, x - 1, y, z) && dir == 3)
            || (!is_normal_cube(w, x + 1, y, z) && dir == 1)
            || (!is_normal_cube(w, x, y, z - 1) && dir == 0)
            || (!is_normal_cube(w, x, y, z + 1) && dir == 2);
        if detached {
            drop_block_as_item(w, self.id, x, y, z, meta, 0);
            set_block_to_air(w, x, y, z);
        }
    }

    fn update_tick(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let meta = i32::from(w.metadata(x, y, z));
        Self::update_line(w, x, y, z, false, meta, true, -1, 0);
    }

    fn break_block(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, metadata: u8) {
        let meta = i32::from(metadata);
        let was_attached = (meta & 4) == 4;
        let was_powered = (meta & 8) == 8;
        if was_attached || was_powered {
            Self::update_line(w, x, y, z, true, meta, false, -1, 0);
        }
        if was_powered {
            Self::notify_hook_neighbors(w, x, y, z, (meta & 3) as usize, self.id);
        }
    }

    fn weak_power(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32, _side: i32) -> i32 {
        if (w.metadata(x, y, z) & 8) == 8 {
            15
        } else {
            0
        }
    }

    fn strong_power(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32, side: i32) -> i32 {
        let meta = i32::from(w.metadata(x, y, z));
        if (meta & 8) != 8 {
            return 0;
        }
        if matches!((meta & 3, side), (2, 2) | (0, 3) | (1, 4) | (3, 5)) {
            15
        } else {
            0
        }
    }
}

/// `BlockTripWire`: string line between two tripwire hooks.
#[derive(Debug)]
struct TripWire {
    id: u16,
}

impl TripWire {
    fn notify_hooks(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, meta: i32) {
        let Some(hook_id) = w.blocks().id_from_name("tripwire_hook") else {
            return;
        };
        for dir in 0..2 {
            for k in 1..42 {
                let (bx, bz) = (x + DIODE_DX[dir] * k, z + DIODE_DZ[dir] * k);
                let b = w.block(bx, y, bz);
                if b == hook_id {
                    let hm = i32::from(w.metadata(bx, y, bz));
                    if (hm & 3) as usize == TripWireHook::ROTATE_OPPOSITE[dir] {
                        TripWireHook::update_line(w, bx, y, bz, false, hm, true, k, meta);
                    }
                    break;
                }
                if b != self.id {
                    break;
                }
            }
        }
    }

    fn check_triggered(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let mut meta = i32::from(w.metadata(x, y, z));
        let was_triggered = (meta & 1) == 1;
        let suspended = (meta & 2) == 2;
        let attached = (meta & 4) == 4;
        let (min_y, max_y) = if !suspended {
            (0.0, 0.09375)
        } else if !attached {
            (0.0, 0.5)
        } else {
            (0.0625, 0.15625)
        };
        let bb = mc_core::math::AxisAlignedBB::new(
            f64::from(x),
            f64::from(y) + min_y,
            f64::from(z),
            f64::from(x) + 1.0,
            f64::from(y) + max_y,
            f64::from(z) + 1.0,
        );
        let triggered = w.entities_touching(&bb, false) > 0;
        if triggered && !was_triggered {
            meta |= 1;
        } else if !triggered && was_triggered {
            meta &= !1;
        }
        if triggered != was_triggered {
            w.set_metadata_with_notify(x, y, z, meta, 3);
            self.notify_hooks(w, x, y, z, meta);
        }
        if triggered {
            w.schedule_update(x, y, z, self.id, 10);
        }
    }
}

impl BlockBehavior for TripWire {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "updateTick"
                | "onNeighborBlockChange"
                | "onBlockAdded"
                | "breakBlock"
                | "getItemDropped"
                | "getCollisionBoundingBoxFromPool"
                | "setBlockBoundsBasedOnState"
                | "onEntityCollidedWithBlock"
                | "onBlockHarvested"
                | "tickRate"
                | "getItem"
        )
    }

    fn tick_rate(&self, _w: &dyn BlockWorld) -> i32 {
        10
    }

    fn item_dropped(
        &self,
        _own: u16,
        _w: &mut dyn BlockWorld,
        _metadata: u8,
        _fortune: i32,
    ) -> Option<u16> {
        // Items.string.
        Some(287)
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        let meta = w.metadata(x, y, z);
        let suspended = (meta & 2) == 2;
        let no_solid = !has_solid_top_surface(w, x, y - 1, z);
        if suspended != no_solid {
            drop_block_as_item(w, self.id, x, y, z, meta, 0);
            set_block_to_air(w, x, y, z);
        }
    }

    fn on_block_added(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        let meta = if has_solid_top_surface(w, x, y - 1, z) {
            0
        } else {
            2
        };
        w.set_metadata_with_notify(x, y, z, meta, 3);
        self.notify_hooks(w, x, y, z, meta);
    }

    fn break_block(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, metadata: u8) {
        self.notify_hooks(w, x, y, z, i32::from(metadata) | 1);
    }

    fn on_block_harvested_with_shears(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        metadata: u8,
        _creative: bool,
        shears: bool,
    ) {
        if shears {
            w.set_metadata_with_notify(x, y, z, i32::from(metadata) | 8, 4);
        }
    }

    fn on_entity_collided(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        if (w.metadata(x, y, z) & 1) != 1 {
            self.check_triggered(w, x, y, z);
        }
    }

    fn update_tick(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        if (w.metadata(x, y, z) & 1) == 1 {
            self.check_triggered(w, x, y, z);
        }
    }
}

/// `BlockNote`: pitch cycling, instrument from block below, S24 + sound on trigger.
#[derive(Debug)]
struct NoteBlock {
    id: u16,
}

impl NoteBlock {
    fn trigger(w: &mut dyn BlockWorld, id: u16, x: i32, y: i32, z: i32, note: u8) {
        let above = w.block(x, y + 1, z);
        if w.blocks()
            .def(above)
            .is_none_or(|d| d.material.name == "air")
        {
            let below = w.block(x, y - 1, z);
            let mat = w.blocks().def(below).map_or("air", |d| d.material.name);
            let instrument = match mat {
                "rock" => 1,
                "sand" => 2,
                "glass" => 3,
                "wood" => 4,
                _ => 0,
            };
            w.add_block_event(x, y, z, id, instrument, i32::from(note));
        }
    }
}

impl BlockBehavior for NoteBlock {
    fn ports(&self, hook: &str) -> bool {
        matches!(
            hook,
            "onNeighborBlockChange"
                | "onBlockAdded"
                | "breakBlock"
                | "onBlockActivated"
                | "onBlockClicked"
                | "onBlockEventReceived"
                | "createNewTileEntity"
        )
    }

    fn refuse_add(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        unported_power_near(w, x, y, z, 2)
    }

    fn refuse_reaction(&self, w: &dyn BlockWorld, x: i32, y: i32, z: i32) -> Option<&'static str> {
        unported_power_near(w, x, y, z, 2)
    }

    fn on_block_added(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        w.set_note_tile(x, y, z, crate::tile::NoteTile::new());
    }

    fn break_block(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32, _metadata: u8) {
        w.remove_note_tile(x, y, z);
    }

    fn on_neighbor_block_change(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        _neighbor: u16,
    ) {
        let powered = indirectly_powered(w, x, y, z);
        if let Some(tile) = w.note_tile(x, y, z).copied()
            && tile.previous_redstone_state != powered
        {
            if powered {
                Self::trigger(w, self.id, x, y, z, tile.note);
            }
            if let Some(t) = w.note_tile_mut(x, y, z) {
                t.previous_redstone_state = powered;
            }
        }
    }

    fn on_block_activated(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) -> bool {
        if let Some(t) = w.note_tile_mut(x, y, z) {
            t.change_pitch();
            let note = t.note;
            Self::trigger(w, self.id, x, y, z, note);
        }
        true
    }

    fn on_block_clicked(&self, w: &mut dyn BlockWorld, x: i32, y: i32, z: i32) {
        if let Some(t) = w.note_tile(x, y, z).copied() {
            Self::trigger(w, self.id, x, y, z, t.note);
        }
    }

    fn on_block_event(
        &self,
        w: &mut dyn BlockWorld,
        x: i32,
        y: i32,
        z: i32,
        id: i32,
        param: i32,
    ) -> bool {
        let pitch = 2.0_f64.powf(f64::from(param - 12) / 12.0) as f32;
        let sound = match id {
            1 => "note.bd",
            2 => "note.snare",
            3 => "note.hat",
            4 => "note.bassattack",
            _ => "note.harp",
        };
        w.play_sound(
            sound,
            f64::from(x) + 0.5,
            f64::from(y) + 0.5,
            f64::from(z) + 0.5,
            3.0,
            pitch,
        );
        true
    }
}

/// Plain items `DropRule::Item` names (they have no block).
const ITEM_NAMES: &[(&str, u16)] = &[("clay_ball", 337), ("book", 340), ("string", 287)];

pub(crate) fn vanilla_behavior(
    id: u16,
    class: &str,
    blocks: &BlockRegistry,
) -> Option<Arc<dyn BlockBehavior>> {
    Some(match class {
        "BlockOldLog" | "BlockNewLog" => Arc::new(Log),
        "BlockHay" => Arc::new(Pillar),
        "BlockQuartz" => Arc::new(Quartz),
        "BlockOldLeaf" => Arc::new(Leaves::new(false)),
        "BlockNewLeaf" => Arc::new(Leaves::new(true)),
        "BlockGrass" | "BlockMycelium" => Arc::new(Turf { id }),
        "BlockIce" => Arc::new(Ice),
        "BlockSnowBlock" => Arc::new(Snow { id, layer: false }),
        "BlockSnow" => Arc::new(Snow { id, layer: true }),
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
        "BlockWorkbench" => Arc::new(Workbench),
        "BlockChest" => Arc::new(Chest {
            id,
            chest_type: i32::from(
                blocks
                    .def(id)
                    .is_some_and(|d| d.info.name == "minecraft:trapped_chest"),
            ),
        }),
        "BlockFurnace" => Arc::new(Furnace),
        "BlockHopper" => Arc::new(Hopper {
            id,
            rand: std::sync::Mutex::new(mc_core::JavaRandom::new_unseeded()),
        }),
        "BlockDispenser" | "BlockDropper" => Arc::new(Dispenser {
            id,
            dropper: class == "BlockDropper",
            rand: std::sync::Mutex::new(mc_core::JavaRandom::new_unseeded()),
        }),
        "BlockTorch" => Arc::new(Torch { id }),
        "BlockLadder" => Arc::new(Ladder { id }),
        "BlockFlower" => Arc::new(Plant {
            id,
            kind: PlantKind::Flower,
        }),
        "BlockSapling" => Arc::new(Plant {
            id,
            kind: PlantKind::Sapling,
        }),
        "BlockTallGrass" => Arc::new(Plant {
            id,
            kind: PlantKind::TallGrass,
        }),
        "BlockDeadBush" => Arc::new(Plant {
            id,
            kind: PlantKind::DeadBush,
        }),
        "BlockMushroom" => Arc::new(Plant {
            id,
            kind: PlantKind::Mushroom,
        }),
        "BlockCrops" | "BlockCarrot" | "BlockPotato" => {
            let (seed, crop) = match class {
                "BlockCarrot" => (391, 391),
                "BlockPotato" => (392, 392),
                _ => (295, 296),
            };
            Arc::new(Plant {
                id,
                kind: PlantKind::Crop {
                    seed,
                    crop,
                    potato: class == "BlockPotato",
                },
            })
        }
        "BlockFarmland" => Arc::new(Farmland),
        "BlockStem" => {
            // Blocks.pumpkin_stem grows pumpkins, melon_stem melons.
            let pumpkin = blocks.def(id)?.info.name == "minecraft:pumpkin_stem";
            Arc::new(Plant {
                id,
                kind: PlantKind::Stem {
                    fruit: if pumpkin { "pumpkin" } else { "melon_block" },
                    seed: if pumpkin { 361 } else { 362 },
                },
            })
        }
        "BlockMelon" => Arc::new(Melon),
        "BlockOre" => {
            let name = blocks.def(id)?.info.name;
            // Items.coal, diamond, dye (lapis), emerald, quartz.
            let gem = match name {
                "minecraft:coal_ore" => Some((263, 0, 2)),
                "minecraft:diamond_ore" => Some((264, 3, 7)),
                "minecraft:lapis_ore" => Some((351, 2, 5)),
                "minecraft:emerald_ore" => Some((388, 3, 7)),
                "minecraft:quartz_ore" => Some((406, 2, 5)),
                _ => None,
            };
            Arc::new(Ore {
                gem,
                lapis: name == "minecraft:lapis_ore",
            })
        }
        "BlockLilyPad" => Arc::new(Plant {
            id,
            kind: PlantKind::LilyPad,
        }),
        "BlockNetherWart" => Arc::new(Plant {
            id,
            kind: PlantKind::NetherWart,
        }),
        "BlockCarpet" => Arc::new(Carpet { id }),
        "BlockCocoa" => Arc::new(Cocoa { id }),
        "BlockBed" => Arc::new(Bed { id }),
        "BlockDoublePlant" => Arc::new(DoublePlant { id }),
        "BlockFlowerPot" => Arc::new(FlowerPot { id }),
        "BlockSign" => Arc::new(Sign {
            id,
            // Blocks.standing_sign is built with field_149967_b = true.
            standing: blocks.def(id)?.info.name == "minecraft:standing_sign",
        }),
        "BlockCake" => Arc::new(Cake),
        "BlockJukebox" => Arc::new(Jukebox { id }),
        "BlockCauldron" => Arc::new(Cauldron),
        "BlockStone" => Arc::new(Drops {
            rule: DropRule::Item("cobblestone", 1),
        }),
        "BlockObsidian" => Arc::new(Drops {
            rule: DropRule::Item("obsidian", 1),
        }),
        "BlockClay" => Arc::new(Drops {
            rule: DropRule::Item("clay_ball", 4),
        }),
        "BlockBookshelf" => Arc::new(Drops {
            rule: DropRule::Item("book", 3),
        }),
        "BlockWeb" => Arc::new(Drops {
            rule: DropRule::Item("string", 1),
        }),
        "BlockWood" | "BlockColored" | "BlockSandStone" | "BlockStoneBrick" | "BlockWall" => {
            Arc::new(Drops {
                rule: DropRule::Meta,
            })
        }
        "BlockDirt" => Arc::new(Drops {
            rule: DropRule::Plain,
        }),
        "BlockGlass" | "BlockPackedIce" => Arc::new(Drops {
            rule: DropRule::Nothing,
        }),
        "BlockStainedGlass" => Arc::new(Drops {
            rule: DropRule::Nothing,
        }),
        "BlockGlowstone" => Arc::new(Drops {
            rule: DropRule::Glowstone,
        }),
        "BlockHugeMushroom" => Arc::new(Drops {
            rule: DropRule::HugeMushroom {
                red: blocks.def(id)?.info.name == "minecraft:red_mushroom_block",
            },
        }),
        "BlockLever" => Arc::new(Switch { id, button: None }),
        "BlockButtonStone" => Arc::new(Switch {
            id,
            button: Some(false),
        }),
        "BlockButtonWood" => Arc::new(Switch {
            id,
            button: Some(true),
        }),
        "BlockCompressedPowered" => Arc::new(RedstoneBlock),
        "BlockRedstoneWire" => Arc::new(Wire::new(id)),
        "BlockTrapDoor" => Arc::new(TrapDoor {
            id,
            iron: blocks.def(id)?.material.name == "iron",
        }),
        "BlockFenceGate" => Arc::new(FenceGate),
        "BlockPistonBase" => Arc::new(PistonBase {
            id,
            sticky: blocks.def(id)?.info.name == "minecraft:sticky_piston",
        }),
        "BlockPistonExtension" => Arc::new(PistonHead { id }),
        "BlockPistonMoving" => Arc::new(PistonMoving),
        "BlockPressurePlate" => Arc::new(Plate {
            id,
            kind: if blocks.def(id)?.material.name == "wood" {
                PlateKind::Everything
            } else {
                PlateKind::Mobs
            },
        }),
        "BlockPressurePlateWeighted" => Arc::new(Plate {
            id,
            kind: PlateKind::Weighted(
                if blocks.def(id)?.info.name == "minecraft:light_weighted_pressure_plate" {
                    15
                } else {
                    150
                },
            ),
        }),
        "BlockRedstoneRepeater" => Arc::new(Repeater {
            id,
            powered: blocks.def(id)?.info.name == "minecraft:powered_repeater",
        }),
        "BlockRedstoneComparator" => Arc::new(Comparator {
            id,
            powered: blocks.def(id)?.info.name == "minecraft:powered_comparator",
        }),
        "BlockRedstoneLight" => Arc::new(RedstoneLamp {
            id,
            lit: blocks.def(id)?.info.name == "minecraft:lit_redstone_lamp",
        }),
        "BlockRedstoneOre" => Arc::new(RedstoneOre {
            lit: blocks.def(id)?.info.name == "minecraft:lit_redstone_ore",
        }),
        "BlockDaylightDetector" => Arc::new(DaylightDetector),
        "BlockTripWireHook" => Arc::new(TripWireHook { id }),
        "BlockTripWire" => Arc::new(TripWire { id }),
        "BlockNote" => Arc::new(NoteBlock { id }),
        "BlockRedstoneTorch" => Arc::new(RedstoneTorch {
            torch: Torch { id },
            lit: blocks.def(id)?.info.name == "minecraft:redstone_torch",
        }),
        "BlockFire" => Arc::new(Fire {
            id,
            table: std::sync::OnceLock::new(),
        }),
        "BlockVine" => Arc::new(Vine { id }),
        "BlockCactus" => Arc::new(Stalk { id, cactus: true }),
        "BlockReed" => Arc::new(Stalk { id, cactus: false }),
        "BlockDragonEgg" => Arc::new(DragonEgg { id }),
        "BlockSand" | "BlockGravel" => Arc::new(Falling {
            id,
            sand: class == "BlockSand",
            gravel: class == "BlockGravel",
        }),
        "BlockDoor" => {
            let iron = blocks.def(id)?.material.name == "iron";
            // getItemDropped: Items.wooden_door / Items.iron_door.
            let item = match blocks.def(id)?.info.name {
                "minecraft:wooden_door" => Some(324),
                "minecraft:iron_door" => Some(330),
                _ => None,
            };
            Arc::new(Door { id, iron, item })
        }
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
