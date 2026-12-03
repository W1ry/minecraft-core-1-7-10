//! Tile entities the simulation models: `TileEntityPiston` (a block in
//! motion), `TileEntityChest` (27-slot chest inventory, lid angle and
//! open/close events), block events (`addBlockEvent`, sent as `S24`) and
//! the world's ticking list of tile entities (`loadedTileEntityList`).
//!
//! Tile entities live in their chunk ([`crate::Chunk::pistons`],
//! [`crate::Chunk::chests`]); the world keeps the order they tick in.
//! Other tile entities (furnaces, signs...) are kept as raw NBT and do
//! not tick.

use std::sync::atomic::{AtomicU64, Ordering};

use mc_core::math::AxisAlignedBB;
use mc_core::nbt::{NbtCompound, NbtList, Tag, tag_id};

use crate::block::BlockRegistry;
use crate::crafting::FurnaceRecipes;
use crate::entity::list::EntityList;
use crate::item::{ItemRegistry, ItemStack};
use crate::light::{ChunkMap, Lighting};

static NEXT_SERIAL: AtomicU64 = AtomicU64::new(1);

/// `Facing.offsets{X,Y,Z}ForSide`.
pub const FACING_OFFSETS: [(i32, i32, i32); 6] = [
    (0, -1, 0),
    (0, 1, 0),
    (0, 0, -1),
    (0, 0, 1),
    (-1, 0, 0),
    (1, 0, 0),
];

/// `TileEntityPiston`: a block moving one step, carried by a
/// `piston_extension` block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PistonTile {
    /// Identity in the ticking list (a replaced tile entity at the same
    /// spot is a different one).
    pub serial: u64,
    /// `storedBlock`.
    pub block: u16,
    /// `storedMetadata`.
    pub meta: u8,
    /// `storedOrientation`.
    pub facing: u8,
    /// `extending`.
    pub extending: bool,
    /// `shouldHeadBeRendered` (client only, not saved).
    pub head: bool,
    /// `progress`.
    pub progress: f32,
    /// `lastProgress`.
    pub last_progress: f32,
}

impl PistonTile {
    /// `new TileEntityPiston(block, meta, facing, extending, head)`.
    #[must_use]
    pub fn new(block: u16, meta: i32, facing: i32, extending: bool, head: bool) -> Self {
        Self {
            serial: NEXT_SERIAL.fetch_add(1, Ordering::Relaxed),
            block,
            meta: (meta & 255) as u8,
            facing: (facing & 255) as u8,
            extending,
            head,
            progress: 0.0,
            last_progress: 0.0,
        }
    }

    /// `func_145860_a(partial)`: the progress between the last two ticks.
    #[must_use]
    pub fn progress_at(&self, partial: f32) -> f32 {
        let p = partial.min(1.0);
        self.last_progress + (self.progress - self.last_progress) * p
    }

    /// `writeToNBT`: `id`, `x`, `y`, `z`, then the piston's fields.
    #[must_use]
    pub fn to_nbt(&self, x: i32, y: i32, z: i32) -> NbtCompound {
        let mut c = NbtCompound::default();
        c.set_string("id", "Piston");
        c.set_int("x", x);
        c.set_int("y", y);
        c.set_int("z", z);
        c.set_int("blockId", i32::from(self.block));
        c.set_int("blockData", i32::from(self.meta));
        c.set_int("facing", i32::from(self.facing));
        c.set_float("progress", self.last_progress);
        c.set_bool("extending", self.extending);
        c
    }

    /// `readFromNBT` of a `Piston` tile entity: its position and itself.
    #[must_use]
    pub fn from_nbt(c: &NbtCompound) -> Option<((i32, i32, i32), Self)> {
        if c.get_string("id") != "Piston" {
            return None;
        }
        let mut t = Self::new(
            (c.get_int("blockId") & 4095) as u16,
            c.get_int("blockData"),
            c.get_int("facing"),
            c.get_bool("extending"),
            false,
        );
        t.progress = c.get_float("progress");
        t.last_progress = t.progress;
        Some(((c.get_int("x"), c.get_int("y"), c.get_int("z")), t))
    }
}

/// Number of inventory slots in a single `TileEntityChest`.
pub const CHEST_SLOTS: usize = 27;

/// `TileEntityChest`: 27-slot chest inventory, optional custom name,
/// `numPlayersUsing` and lid animation state.
#[derive(Debug, Clone, PartialEq)]
pub struct ChestTile {
    /// Identity in the ticking list.
    pub serial: u64,
    /// `chestContents` (27 slots).
    pub contents: [Option<ItemStack>; CHEST_SLOTS],
    /// `customName`.
    pub custom_name: Option<String>,
    /// `numPlayersUsing`.
    pub num_players_using: i32,
    /// `lidAngle`.
    pub lid_angle: f32,
    /// `prevLidAngle`.
    pub prev_lid_angle: f32,
    /// `ticksSinceSync`.
    pub ticks_since_sync: i32,
    /// `cachedChestType` (`-1` unknown, `0` normal, `1` trapped).
    pub cached_chest_type: i32,
    /// `adjacentChestChecked`.
    pub adjacent_checked: bool,
}

impl ChestTile {
    /// `new TileEntityChest(chestType)`.
    #[must_use]
    pub fn new(chest_type: i32) -> Self {
        Self {
            serial: NEXT_SERIAL.fetch_add(1, Ordering::Relaxed),
            contents: std::array::from_fn(|_| None),
            custom_name: None,
            num_players_using: 0,
            lid_angle: 0.0,
            prev_lid_angle: 0.0,
            ticks_since_sync: 0,
            cached_chest_type: chest_type,
            adjacent_checked: false,
        }
    }

    /// `isCustomInventoryName()`: non-empty custom name.
    #[must_use]
    pub fn is_custom_name(&self) -> bool {
        self.custom_name.as_deref().is_some_and(|s| !s.is_empty())
    }

    /// `getInventoryName()`.
    #[must_use]
    pub fn inventory_name(&self) -> &str {
        if self.is_custom_name() {
            self.custom_name.as_deref().unwrap_or("container.chest")
        } else {
            "container.chest"
        }
    }

    /// `writeToNBT`: `id`, `x`, `y`, `z`, `Items`, and optional `CustomName`.
    #[must_use]
    pub fn to_nbt(&self, x: i32, y: i32, z: i32) -> NbtCompound {
        let mut c = NbtCompound::default();
        c.set_string("id", "Chest");
        c.set_int("x", x);
        c.set_int("y", y);
        c.set_int("z", z);
        let mut list = NbtList::new();
        for (i, stack) in self.contents.iter().enumerate() {
            if let Some(s) = stack {
                let mut item = NbtCompound::default();
                item.set_byte("Slot", i as i8);
                s.write_nbt(&mut item);
                list.push(Tag::Compound(item));
            }
        }
        c.set_list("Items", list);
        if self.is_custom_name()
            && let Some(name) = &self.custom_name
        {
            c.set_string("CustomName", name.clone());
        }
        c
    }

    /// `readFromNBT` of a `Chest` tile entity: its position and itself.
    #[must_use]
    pub fn from_nbt(c: &NbtCompound, items: &ItemRegistry) -> Option<((i32, i32, i32), Self)> {
        if c.get_string("id") != "Chest" {
            return None;
        }
        let mut t = Self::new(-1);
        if let Some(Tag::String(name)) = c.get("CustomName") {
            t.custom_name = Some(name.clone());
        }
        for tag in c.get_list("Items", tag_id::COMPOUND).iter() {
            if let Tag::Compound(item) = tag {
                let slot = usize::from(item.get_byte("Slot") as u8);
                if slot < CHEST_SLOTS {
                    t.contents[slot] = ItemStack::read_nbt(item, items);
                }
            }
        }
        Some(((c.get_int("x"), c.get_int("y"), c.get_int("z")), t))
    }
}

/// Number of inventory slots in a `TileEntityFurnace` (0 input, 1 fuel, 2 output).
pub const FURNACE_SLOTS: usize = 3;

/// `TileEntityFurnace`: 3-slot smelting inventory, burn/cook timers, and
/// optional custom name.
#[derive(Debug, Clone, PartialEq)]
pub struct FurnaceTile {
    /// Identity in the ticking list.
    pub serial: u64,
    /// `furnaceItemStacks` (`0` = input, `1` = fuel, `2` = output).
    pub contents: [Option<ItemStack>; FURNACE_SLOTS],
    /// `furnaceBurnTime`: ticks remaining on the current fuel.
    pub burn_time: i32,
    /// `currentItemBurnTime`: total burn ticks of the fuel that started the current burn.
    pub current_item_burn_time: i32,
    /// `furnaceCookTime`: ticks spent cooking the current input (`0..200`).
    pub cook_time: i32,
    /// `furnaceCustomName`.
    pub custom_name: Option<String>,
}

impl Default for FurnaceTile {
    fn default() -> Self {
        Self::new()
    }
}

impl FurnaceTile {
    /// `new TileEntityFurnace()`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            serial: NEXT_SERIAL.fetch_add(1, Ordering::Relaxed),
            contents: std::array::from_fn(|_| None),
            burn_time: 0,
            current_item_burn_time: 0,
            cook_time: 0,
            custom_name: None,
        }
    }

    /// `isCustomInventoryName()`: non-empty custom name.
    #[must_use]
    pub fn is_custom_name(&self) -> bool {
        self.custom_name.as_deref().is_some_and(|s| !s.is_empty())
    }

    /// `getInventoryName()`.
    #[must_use]
    pub fn inventory_name(&self) -> &str {
        if self.is_custom_name() {
            self.custom_name.as_deref().unwrap_or("container.furnace")
        } else {
            "container.furnace"
        }
    }

    /// `TileEntityFurnace.isBurning()`.
    #[must_use]
    pub fn is_burning(&self) -> bool {
        self.burn_time > 0
    }

    /// `TileEntityFurnace.canSmelt()`.
    #[must_use]
    pub fn can_smelt(&self, recipes: &FurnaceRecipes, items: &ItemRegistry) -> bool {
        let Some(input) = &self.contents[0] else {
            return false;
        };
        let Some(result) = recipes.get_smelting_result(input) else {
            return false;
        };
        let Some(out) = &self.contents[2] else {
            return true;
        };
        if !out.is_item_equal(&result) {
            return false;
        }
        let limit = 64;
        if out.size < limit && out.size < out.max_stack_size(items) {
            return true;
        }
        out.size < result.max_stack_size(items)
    }

    /// `TileEntityFurnace.smeltItem()`.
    pub fn smelt_item(&mut self, recipes: &FurnaceRecipes, items: &ItemRegistry) {
        if !self.can_smelt(recipes, items) {
            return;
        }
        let Some(input) = self.contents[0].as_ref() else {
            return;
        };
        let Some(result) = recipes.get_smelting_result(input) else {
            return;
        };
        match &mut self.contents[2] {
            None => self.contents[2] = Some(result),
            Some(out) if out.item == result.item => out.size += 1,
            Some(_) => {}
        }
        if let Some(input) = self.contents[0].as_mut() {
            input.size -= 1;
            if input.size <= 0 {
                self.contents[0] = None;
            }
        }
    }

    /// `writeToNBT`: `id`, `x`, `y`, `z`, `BurnTime`, `CookTime`, `Items`, and
    /// optional `CustomName`.
    #[must_use]
    pub fn to_nbt(&self, x: i32, y: i32, z: i32) -> NbtCompound {
        let mut c = NbtCompound::default();
        c.set_string("id", "Furnace");
        c.set_int("x", x);
        c.set_int("y", y);
        c.set_int("z", z);
        c.set_short("BurnTime", self.burn_time as i16);
        c.set_short("CookTime", self.cook_time as i16);
        let mut list = NbtList::new();
        for (i, stack) in self.contents.iter().enumerate() {
            if let Some(s) = stack {
                let mut item = NbtCompound::default();
                item.set_byte("Slot", i as i8);
                s.write_nbt(&mut item);
                list.push(Tag::Compound(item));
            }
        }
        c.set_list("Items", list);
        if self.is_custom_name()
            && let Some(name) = &self.custom_name
        {
            c.set_string("CustomName", name.clone());
        }
        c
    }

    /// `readFromNBT` of a `Furnace` tile entity: its position and itself.
    #[must_use]
    pub fn from_nbt(
        c: &NbtCompound,
        items: &ItemRegistry,
        blocks: &BlockRegistry,
        recipes: &FurnaceRecipes,
    ) -> Option<((i32, i32, i32), Self)> {
        if c.get_string("id") != "Furnace" {
            return None;
        }
        let mut t = Self::new();
        for tag in c.get_list("Items", tag_id::COMPOUND).iter() {
            if let Tag::Compound(item) = tag {
                let slot = usize::from(item.get_byte("Slot") as u8);
                if slot < FURNACE_SLOTS {
                    t.contents[slot] = ItemStack::read_nbt(item, items);
                }
            }
        }
        t.burn_time = i32::from(c.get_short("BurnTime"));
        t.cook_time = i32::from(c.get_short("CookTime"));
        t.current_item_burn_time = t.contents[1]
            .as_ref()
            .map_or(0, |s| recipes.get_item_burn_time(s, items, blocks));
        if let Some(Tag::String(name)) = c.get("CustomName") {
            t.custom_name = Some(name.clone());
        }
        Some(((c.get_int("x"), c.get_int("y"), c.get_int("z")), t))
    }
}

/// Number of inventory slots in a `TileEntityBrewingStand`.
pub const BREWING_SLOTS: usize = 4;

/// `TileEntityBrewingStand`: 4-slot brewing inventory (`0..=2` bottles, `3`
/// ingredient), brew timer (`0..=400`), and optional custom name.
///
/// Vanilla saves this tile entity under `"Cauldron"`.
#[derive(Debug, Clone, PartialEq)]
pub struct BrewingStandTile {
    /// Identity in the ticking list.
    pub serial: u64,
    /// `brewingItemStacks` (`0..=2` = bottles, `3` = ingredient).
    pub contents: [Option<ItemStack>; BREWING_SLOTS],
    /// `brewTime`: ticks remaining (`0..=400`).
    pub brew_time: i32,
    /// `filledSlots`: last 3-bit bottle mask synced to block metadata.
    pub filled_slots: i32,
    /// `ingredientID`: item id of the ingredient when brewing started.
    pub ingredient_id: Option<u16>,
    /// `field_145942_n`: custom name (`CustomName`).
    pub custom_name: Option<String>,
}

impl Default for BrewingStandTile {
    fn default() -> Self {
        Self::new()
    }
}

impl BrewingStandTile {
    /// `new TileEntityBrewingStand()`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            serial: NEXT_SERIAL.fetch_add(1, Ordering::Relaxed),
            contents: std::array::from_fn(|_| None),
            brew_time: 0,
            filled_slots: 0,
            ingredient_id: None,
            custom_name: None,
        }
    }

    /// `isCustomInventoryName()`: non-empty custom name.
    #[must_use]
    pub fn is_custom_name(&self) -> bool {
        self.custom_name.as_deref().is_some_and(|s| !s.is_empty())
    }

    /// `getInventoryName()`.
    #[must_use]
    pub fn inventory_name(&self) -> &str {
        if self.is_custom_name() {
            self.custom_name.as_deref().unwrap_or("container.brewing")
        } else {
            "container.brewing"
        }
    }

    /// `getFilledSlots()`: 3-bit mask of non-empty bottle slots `0..3`.
    #[must_use]
    pub fn get_filled_slots(&self) -> i32 {
        let mut mask = 0;
        for (i, slot) in self.contents.iter().enumerate().take(3) {
            if slot.is_some() {
                mask |= 1 << i;
            }
        }
        mask
    }

    /// `isItemValidForSlot(index, stack)`.
    #[must_use]
    pub fn is_item_valid_for_slot(
        slot: usize,
        stack: &ItemStack,
        items: &ItemRegistry,
    ) -> bool {
        let Some(def) = items.get(i32::from(stack.item)) else {
            return false;
        };
        if slot == 3 {
            crate::potion::is_potion_ingredient(def.name, stack.damage())
        } else {
            def.name == "minecraft:potion" || def.name == "minecraft:glass_bottle"
        }
    }

    /// `TileEntityBrewingStand.canBrew()`.
    #[must_use]
    pub fn can_brew(&self, items: &ItemRegistry) -> bool {
        let Some(ing) = &self.contents[3] else {
            return false;
        };
        if ing.size <= 0 {
            return false;
        }
        let Some(ing_def) = items.get(i32::from(ing.item)) else {
            return false;
        };
        let Some(ing_effect) = crate::potion::ingredient_effect(ing_def.name, ing.damage()) else {
            return false;
        };

        for slot in self.contents.iter().take(3) {
            let Some(bottle) = slot else {
                continue;
            };
            if !items
                .get(i32::from(bottle.item))
                .is_some_and(|d| d.name == "minecraft:potion")
            {
                continue;
            }
            let old_dmg = bottle.damage();
            let new_dmg = crate::potion::apply_ingredient(old_dmg, ing_effect);
            if !crate::potion::is_splash(old_dmg) && crate::potion::is_splash(new_dmg) {
                return true;
            }
            let old_fx = crate::potion::get_potion_effects(old_dmg, false);
            let new_fx = crate::potion::get_potion_effects(new_dmg, false);
            let old_empty = old_fx.is_empty();
            let new_empty = new_fx.is_empty();
            if (old_dmg <= 0 || old_empty != new_empty || !old_empty)
                && (old_empty || (!new_empty && old_fx != new_fx))
                && old_dmg != new_dmg
            {
                return true;
            }
        }
        false
    }

    /// `TileEntityBrewingStand.brewPotions()`.
    pub fn brew_potions(&mut self, items: &ItemRegistry) {
        if !self.can_brew(items) {
            return;
        }
        let Some(ing) = self.contents[3].as_ref() else {
            return;
        };
        let Some(ing_def) = items.get(i32::from(ing.item)) else {
            return;
        };
        let Some(ing_effect) = crate::potion::ingredient_effect(ing_def.name, ing.damage()) else {
            return;
        };
        let container_item = ing_def.container_item;

        for slot in self.contents.iter_mut().take(3) {
            let Some(bottle) = slot.as_mut() else {
                continue;
            };
            if !items
                .get(i32::from(bottle.item))
                .is_some_and(|d| d.name == "minecraft:potion")
            {
                continue;
            }
            let old_dmg = bottle.damage();
            let new_dmg = crate::potion::apply_ingredient(old_dmg, ing_effect);
            let old_fx = crate::potion::get_potion_effects(old_dmg, false);
            let new_fx = crate::potion::get_potion_effects(new_dmg, false);
            let old_empty = old_fx.is_empty();
            let new_empty = new_fx.is_empty();
            if (old_dmg <= 0 || old_empty != new_empty || !old_empty)
                && (old_empty || (!new_empty && old_fx != new_fx))
            {
                if old_dmg != new_dmg {
                    bottle.set_damage(new_dmg);
                }
            } else if !crate::potion::is_splash(old_dmg) && crate::potion::is_splash(new_dmg) {
                bottle.set_damage(new_dmg);
            }
        }

        if let Some(cid) = container_item {
            self.contents[3] = Some(ItemStack::new(cid, 1, 0));
        } else if let Some(ing) = self.contents[3].as_mut() {
            ing.size -= 1;
            if ing.size <= 0 {
                self.contents[3] = None;
            }
        }
    }

    /// `writeToNBT`: `id` (`"Cauldron"`), `x`, `y`, `z`, `BrewTime`, `Items`,
    /// and optional `CustomName`.
    #[must_use]
    pub fn to_nbt(&self, x: i32, y: i32, z: i32) -> NbtCompound {
        let mut c = NbtCompound::default();
        c.set_string("id", "Cauldron");
        c.set_int("x", x);
        c.set_int("y", y);
        c.set_int("z", z);
        c.set_short("BrewTime", self.brew_time as i16);
        let mut list = NbtList::new();
        for (i, stack) in self.contents.iter().enumerate() {
            if let Some(s) = stack {
                let mut item = NbtCompound::default();
                item.set_byte("Slot", i as i8);
                s.write_nbt(&mut item);
                list.push(Tag::Compound(item));
            }
        }
        c.set_list("Items", list);
        if self.is_custom_name()
            && let Some(name) = &self.custom_name
        {
            c.set_string("CustomName", name.clone());
        }
        c
    }

    /// `readFromNBT` of a `Cauldron` (`TileEntityBrewingStand`) tile entity.
    #[must_use]
    pub fn from_nbt(c: &NbtCompound, items: &ItemRegistry) -> Option<((i32, i32, i32), Self)> {
        if c.get_string("id") != "Cauldron" {
            return None;
        }
        let mut t = Self::new();
        for tag in c.get_list("Items", tag_id::COMPOUND).iter() {
            if let Tag::Compound(item) = tag {
                let slot = usize::from(item.get_byte("Slot") as u8);
                if slot < BREWING_SLOTS {
                    t.contents[slot] = ItemStack::read_nbt(item, items);
                }
            }
        }
        t.brew_time = i32::from(c.get_short("BrewTime"));
        if c.has_key_of_type("CustomName", tag_id::STRING) {
            t.custom_name = Some(c.get_string("CustomName").to_owned());
        }
        Some(((c.get_int("x"), c.get_int("y"), c.get_int("z")), t))
    }
}

/// Number of inventory slots in a `TileEntityDispenser` / `TileEntityDropper`.
pub const DISPENSER_SLOTS: usize = 9;

/// `TileEntityDispenser` (and its subclass `TileEntityDropper`): 9 slots,
/// an optional custom name, and the tile's own `Random` that picks the
/// slot to dispense from.
#[derive(Debug, Clone, PartialEq)]
pub struct DispenserTile {
    /// Identity in the chunk.
    pub serial: u64,
    /// `TileEntityDropper` (saved as `"Dropper"`) rather than a plain
    /// `TileEntityDispenser` (`"Trap"`).
    pub dropper: bool,
    /// `field_146022_i` (9 slots).
    pub contents: [Option<ItemStack>; DISPENSER_SLOTS],
    /// `field_146020_a`: the custom name (custom whenever it is set, even
    /// when empty).
    pub custom_name: Option<String>,
    /// `field_146021_j`: the tile's own `new Random()`.
    pub rand: mc_core::JavaRandom,
}

impl DispenserTile {
    /// `new TileEntityDispenser()` / `new TileEntityDropper()`: empty, with
    /// a freshly seeded `Random`.
    #[must_use]
    pub fn new(dropper: bool) -> Self {
        Self {
            serial: NEXT_SERIAL.fetch_add(1, Ordering::Relaxed),
            dropper,
            contents: std::array::from_fn(|_| None),
            custom_name: None,
            rand: mc_core::JavaRandom::new_unseeded(),
        }
    }

    /// `isCustomInventoryName()`: a name was set (`!= null`).
    #[must_use]
    pub fn is_custom_name(&self) -> bool {
        self.custom_name.is_some()
    }

    /// `getInventoryName()`.
    #[must_use]
    pub fn inventory_name(&self) -> &str {
        match &self.custom_name {
            Some(name) => name,
            None if self.dropper => "container.dropper",
            None => "container.dispenser",
        }
    }

    /// `func_146017_i()`: a random non-empty slot (each candidate replaces
    /// the pick with chance `1 / n`), or `None` when all are empty.
    pub fn pick_slot(&mut self) -> Option<usize> {
        let mut picked = None;
        let mut n = 1;
        for (i, slot) in self.contents.iter().enumerate() {
            if slot.is_some() {
                let r = self.rand.next_int_bounded(n);
                n += 1;
                if r == 0 {
                    picked = Some(i);
                }
            }
        }
        picked
    }

    /// `setInventorySlotContents(index, stack)`: the stack is cut to the
    /// inventory's limit of 64.
    pub fn set_slot(&mut self, index: usize, stack: Option<ItemStack>) {
        let Some(slot) = self.contents.get_mut(index) else {
            return;
        };
        *slot = stack;
        if let Some(s) = slot
            && s.size > 64
        {
            s.size = 64;
        }
    }

    /// `decrStackSize(index, count)`.
    pub fn decr_stack_size(&mut self, index: usize, count: i32) -> Option<ItemStack> {
        let slot = self.contents.get_mut(index)?;
        let stack = slot.as_mut()?;
        if stack.size <= count {
            return slot.take();
        }
        let taken = stack.split(count);
        if stack.size == 0 {
            *slot = None;
        }
        Some(taken)
    }

    /// `writeToNBT`: `id` (`"Trap"` or `"Dropper"`), `x`, `y`, `z`, `Items`
    /// and, when set, `CustomName`.
    #[must_use]
    pub fn to_nbt(&self, x: i32, y: i32, z: i32) -> NbtCompound {
        let mut c = NbtCompound::default();
        c.set_string("id", if self.dropper { "Dropper" } else { "Trap" });
        c.set_int("x", x);
        c.set_int("y", y);
        c.set_int("z", z);
        let mut list = NbtList::new();
        for (i, stack) in self.contents.iter().enumerate() {
            if let Some(s) = stack {
                let mut item = NbtCompound::default();
                item.set_byte("Slot", i as i8);
                s.write_nbt(&mut item);
                list.push(Tag::Compound(item));
            }
        }
        c.set_list("Items", list);
        if let Some(name) = &self.custom_name {
            c.set_string("CustomName", name.clone());
        }
        c
    }

    /// `readFromNBT` of a `Trap` or `Dropper` tile entity: its position and
    /// itself (with a new `Random`).
    #[must_use]
    pub fn from_nbt(c: &NbtCompound, items: &ItemRegistry) -> Option<((i32, i32, i32), Self)> {
        let dropper = match c.get_string("id").as_str() {
            "Trap" => false,
            "Dropper" => true,
            _ => return None,
        };
        let mut t = Self::new(dropper);
        for tag in c.get_list("Items", tag_id::COMPOUND).iter() {
            if let Tag::Compound(item) = tag {
                let slot = usize::from(item.get_byte("Slot") as u8);
                if slot < DISPENSER_SLOTS {
                    t.contents[slot] = ItemStack::read_nbt(item, items);
                }
            }
        }
        if let Some(Tag::String(name)) = c.get("CustomName") {
            t.custom_name = Some(name.clone());
        }
        Some(((c.get_int("x"), c.get_int("y"), c.get_int("z")), t))
    }
}

/// `TileEntityEnderChest`: the lid of an ender chest. Its items are the
/// opening player's own (`InventoryEnderChest`); only the base tile entity
/// (`id`, `x`, `y`, `z`) is saved.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EnderChestTile {
    /// Identity in the ticking list (`getTileEntity(..) == this`).
    pub serial: u64,
    /// `field_145972_a`: the lid angle (`0..=1`).
    pub lid_angle: f32,
    /// `prevLidAngle`.
    pub prev_lid_angle: f32,
    /// `field_145973_j`: how many players have it open.
    pub num_using_players: i32,
    /// `field_145974_k`: ticks since it was created (a block event every 20).
    pub ticks: i32,
}

impl Default for EnderChestTile {
    fn default() -> Self {
        Self::new()
    }
}

impl EnderChestTile {
    /// `new TileEntityEnderChest()`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            serial: NEXT_SERIAL.fetch_add(1, Ordering::Relaxed),
            lid_angle: 0.0,
            prev_lid_angle: 0.0,
            num_using_players: 0,
            ticks: 0,
        }
    }

    /// `TileEntity.writeToNBT`: `id` (`EnderChest`), `x`, `y`, `z`.
    #[must_use]
    pub fn to_nbt(&self, x: i32, y: i32, z: i32) -> NbtCompound {
        let mut c = NbtCompound::default();
        c.set_string("id", "EnderChest");
        c.set_int("x", x);
        c.set_int("y", y);
        c.set_int("z", z);
        c
    }

    /// `readFromNBT` of an `EnderChest` tile entity: its position and itself.
    #[must_use]
    pub fn from_nbt(c: &NbtCompound) -> Option<((i32, i32, i32), Self)> {
        if c.get_string("id") != "EnderChest" {
            return None;
        }
        Some(((c.get_int("x"), c.get_int("y"), c.get_int("z")), Self::new()))
    }

    /// `func_145971_a(player)`: the tile is still the one in the world
    /// (`still_there`) and the player's feet are within 8 blocks of its
    /// middle (`getDistanceSq <= 64`).
    #[must_use]
    pub fn usable_by(
        still_there: bool,
        (x, y, z): (i32, i32, i32),
        player_pos: (f64, f64, f64),
    ) -> bool {
        if !still_there {
            return false;
        }
        let dx = player_pos.0 - (f64::from(x) + 0.5);
        let dy = player_pos.1 - (f64::from(y) + 0.5);
        let dz = player_pos.2 - (f64::from(z) + 0.5);
        dx * dx + dy * dy + dz * dz <= 64.0
    }
}

/// Coordinates of a single or double chest (`(upper, lower)`).
pub type ChestCoords = ((i32, i32, i32), Option<(i32, i32, i32)>);

/// A player currently viewing a chest container, for the 200-tick
/// `TileEntityChest.updateEntity` resync.
#[derive(Debug, Clone, Copy)]
pub struct OpenChestViewer {
    /// Player's bounding box (`EntityPlayer`).
    pub box_bb: AxisAlignedBB,
    /// Upper (or single) chest coordinates.
    pub upper: (i32, i32, i32),
    /// Lower chest coordinates if a double chest.
    pub lower: Option<(i32, i32, i32)>,
}

/// `TileEntityComparator`: stores the comparator's `OutputSignal` (0..=15).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ComparatorTile {
    /// Identity in the chunk.
    pub serial: u64,
    /// `outputSignal`.
    pub output_signal: i32,
}

impl Default for ComparatorTile {
    fn default() -> Self {
        Self::new()
    }
}

impl ComparatorTile {
    /// `new TileEntityComparator()`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            serial: NEXT_SERIAL.fetch_add(1, Ordering::Relaxed),
            output_signal: 0,
        }
    }

    /// `writeToNBT`: `id = "Comparator"`, `x`, `y`, `z`, `OutputSignal`.
    #[must_use]
    pub fn to_nbt(&self, x: i32, y: i32, z: i32) -> NbtCompound {
        let mut c = NbtCompound::default();
        c.set_string("id", "Comparator");
        c.set_int("x", x);
        c.set_int("y", y);
        c.set_int("z", z);
        c.set_int("OutputSignal", self.output_signal);
        c
    }

    /// `readFromNBT` of a `Comparator` tile entity.
    #[must_use]
    pub fn from_nbt(c: &NbtCompound) -> Option<((i32, i32, i32), Self)> {
        if c.get_string("id") != "Comparator" {
            return None;
        }
        let mut t = Self::new();
        t.output_signal = c.get_int("OutputSignal");
        Some(((c.get_int("x"), c.get_int("y"), c.get_int("z")), t))
    }
}

/// `TileEntityDaylightDetector`: updates its block's power every 20 ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DaylightDetectorTile {
    /// Identity in the ticking list.
    pub serial: u64,
}

impl Default for DaylightDetectorTile {
    fn default() -> Self {
        Self::new()
    }
}

impl DaylightDetectorTile {
    /// `new TileEntityDaylightDetector()`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            serial: NEXT_SERIAL.fetch_add(1, Ordering::Relaxed),
        }
    }

    /// `writeToNBT`: `id = "DLDetector"`, `x`, `y`, `z`.
    #[must_use]
    pub fn to_nbt(&self, x: i32, y: i32, z: i32) -> NbtCompound {
        let mut c = NbtCompound::default();
        c.set_string("id", "DLDetector");
        c.set_int("x", x);
        c.set_int("y", y);
        c.set_int("z", z);
        c
    }

    /// `readFromNBT` of a `DLDetector` tile entity.
    #[must_use]
    pub fn from_nbt(c: &NbtCompound) -> Option<((i32, i32, i32), Self)> {
        if c.get_string("id") != "DLDetector" {
            return None;
        }
        Some((
            (c.get_int("x"), c.get_int("y"), c.get_int("z")),
            Self::new(),
        ))
    }
}

/// `TileEntityNote`: note pitch (`0..=24`) and rising-edge redstone memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoteTile {
    /// Identity in the chunk.
    pub serial: u64,
    /// `note` (`0..=24`).
    pub note: u8,
    /// `previousRedstoneState` (not saved to NBT).
    pub previous_redstone_state: bool,
}

impl Default for NoteTile {
    fn default() -> Self {
        Self::new()
    }
}

impl NoteTile {
    /// `new TileEntityNote()`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            serial: NEXT_SERIAL.fetch_add(1, Ordering::Relaxed),
            note: 0,
            previous_redstone_state: false,
        }
    }

    /// `changePitch()`: cycles `note` through `0..=24`.
    pub fn change_pitch(&mut self) {
        self.note = (self.note + 1) % 25;
    }

    /// `writeToNBT`: `id = "Music"`, `x`, `y`, `z`, `note`.
    #[must_use]
    pub fn to_nbt(&self, x: i32, y: i32, z: i32) -> NbtCompound {
        let mut c = NbtCompound::default();
        c.set_string("id", "Music");
        c.set_int("x", x);
        c.set_int("y", y);
        c.set_int("z", z);
        c.set_byte("note", self.note as i8);
        c
    }

    /// `readFromNBT` of a `Music` tile entity.
    #[must_use]
    pub fn from_nbt(c: &NbtCompound) -> Option<((i32, i32, i32), Self)> {
        if c.get_string("id") != "Music" {
            return None;
        }
        let mut t = Self::new();
        t.note = c.get_byte("note").clamp(0, 24) as u8;
        Some(((c.get_int("x"), c.get_int("y"), c.get_int("z")), t))
    }
}

/// `BlockJukebox.TileEntityJukebox`: the record in the jukebox.
#[derive(Debug, Clone, PartialEq)]
pub struct JukeboxTile {
    /// Identity in the chunk.
    pub serial: u64,
    /// `func_145856_a()`: the record (a copy of the stack put in).
    pub record: Option<ItemStack>,
}

impl JukeboxTile {
    /// `new TileEntityJukebox()`: empty.
    #[must_use]
    pub fn new(record: Option<ItemStack>) -> Self {
        Self {
            serial: NEXT_SERIAL.fetch_add(1, Ordering::Relaxed),
            record,
        }
    }

    /// `writeToNBT`: `id = "RecordPlayer"`, `x`, `y`, `z`, and with a
    /// record `RecordItem` (the stack) and `Record` (its item id).
    #[must_use]
    pub fn to_nbt(&self, x: i32, y: i32, z: i32) -> NbtCompound {
        let mut c = NbtCompound::default();
        c.set_string("id", "RecordPlayer");
        c.set_int("x", x);
        c.set_int("y", y);
        c.set_int("z", z);
        if let Some(record) = &self.record {
            let mut item = NbtCompound::default();
            record.write_nbt(&mut item);
            c.set_compound("RecordItem", item);
            c.set_int("Record", i32::from(record.item));
        }
        c
    }

    /// `readFromNBT`: `RecordItem` when it is a compound, else a `Record`
    /// id above 0 as one record (damage 0).
    #[must_use]
    pub fn from_nbt(c: &NbtCompound, items: &ItemRegistry) -> Option<((i32, i32, i32), Self)> {
        if c.get_string("id") != "RecordPlayer" {
            return None;
        }
        let record = if let Some(Tag::Compound(item)) = c.get("RecordItem") {
            ItemStack::read_nbt(item, items)
        } else {
            let id = c.get_int("Record");
            u16::try_from(id)
                .ok()
                .filter(|_| id > 0 && items.get(id).is_some())
                .map(|id| ItemStack::new(id, 1, 0))
        };
        Some((
            (c.get_int("x"), c.get_int("y"), c.get_int("z")),
            Self::new(record),
        ))
    }
}

/// `TileEntityEnchantmentTable` (`"EnchantTable"`): optional `CustomName`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EnchantTableTile {
    /// `field_145922_s` (`CustomName`).
    pub custom_name: Option<String>,
}

impl EnchantTableTile {
    /// `new TileEntityEnchantmentTable()`.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// `func_145921_b()` (`hasCustomInventoryName`): non-empty `CustomName`.
    #[must_use]
    pub fn has_custom_name(&self) -> bool {
        self.custom_name.as_ref().is_some_and(|s| !s.is_empty())
    }

    /// Name passed to `displayGUIEnchantment`: `Some(name)` when custom, `None` otherwise.
    #[must_use]
    pub fn gui_name(&self) -> Option<&str> {
        if self.has_custom_name() {
            self.custom_name.as_deref()
        } else {
            None
        }
    }

    /// `writeToNBT`: `id = "EnchantTable"`, `x`, `y`, `z`, and `CustomName` when set.
    #[must_use]
    pub fn to_nbt(&self, x: i32, y: i32, z: i32) -> NbtCompound {
        let mut c = NbtCompound::default();
        c.set_string("id", "EnchantTable");
        c.set_int("x", x);
        c.set_int("y", y);
        c.set_int("z", z);
        if let Some(name) = self.gui_name() {
            c.set_string("CustomName", name);
        }
        c
    }

    /// `readFromNBT`: `id = "EnchantTable"`.
    #[must_use]
    pub fn from_nbt(c: &NbtCompound) -> Option<((i32, i32, i32), Self)> {
        if c.get_string("id") != "EnchantTable" {
            return None;
        }
        let custom_name = if c.has_key_of_type("CustomName", tag_id::STRING) {
            Some(c.get_string("CustomName").to_owned())
        } else {
            None
        };
        Some((
            (c.get_int("x"), c.get_int("y"), c.get_int("z")),
            Self { custom_name },
        ))
    }
}

/// `TileEntityFlowerPot`: the item in the pot (`None` when empty) and its
/// data value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlowerPotTile {
    /// Identity in the chunk.
    pub serial: u64,
    /// `flowerPotItem` (an item id; `None` is a null item).
    pub item: Option<u16>,
    /// `flowerPotData`.
    pub data: i32,
}

impl FlowerPotTile {
    /// `new TileEntityFlowerPot(item, data)`.
    #[must_use]
    pub fn new(item: Option<u16>, data: i32) -> Self {
        Self {
            serial: NEXT_SERIAL.fetch_add(1, Ordering::Relaxed),
            item,
            data,
        }
    }

    /// `writeToNBT`: `id = "FlowerPot"`, `x`, `y`, `z`, `Item` (`0` for no
    /// item: `getIdFromItem(null)`), `Data`.
    #[must_use]
    pub fn to_nbt(&self, x: i32, y: i32, z: i32) -> NbtCompound {
        let mut c = NbtCompound::default();
        c.set_string("id", "FlowerPot");
        c.set_int("x", x);
        c.set_int("y", y);
        c.set_int("z", z);
        c.set_int("Item", self.item.map_or(0, i32::from));
        c.set_int("Data", self.data);
        c
    }

    /// `readFromNBT` of a `FlowerPot` tile entity: an unknown item id reads
    /// as no item (`getItemById`).
    #[must_use]
    pub fn from_nbt(c: &NbtCompound, items: &ItemRegistry) -> Option<((i32, i32, i32), Self)> {
        if c.get_string("id") != "FlowerPot" {
            return None;
        }
        let id = c.get_int("Item");
        let item = u16::try_from(id).ok().filter(|_| items.get(id).is_some());
        Some((
            (c.get_int("x"), c.get_int("y"), c.get_int("z")),
            Self::new(item, c.get_int("Data")),
        ))
    }
}

/// `TileEntitySign`: four lines of text, whether a player may still
/// send them (`isEditable`), and that player (`func_145911_b`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignTile {
    /// Identity in the chunk.
    pub serial: u64,
    /// `signText`.
    pub text: [String; 4],
    /// `isEditable`: `true` for a new sign, `false` once read from NBT
    /// (nothing on the server ever sets it back).
    pub editable: bool,
    /// `func_145911_b()`: the entity id of the player the sign editor was
    /// opened for (`func_145912_a`), if any.
    pub player: Option<i32>,
}

impl Default for SignTile {
    fn default() -> Self {
        Self::new()
    }
}

/// `s.substring(0, n)` of a Java `String` (UTF-16 units). A surrogate pair
/// cut in half leaves its high surrogate, which a Rust string holds as
/// U+FFFD, as the NBT reader decodes a lone surrogate.
#[must_use]
pub fn java_substring(s: &str, n: usize) -> String {
    let units: Vec<u16> = s.encode_utf16().take(n).collect();
    String::from_utf16_lossy(&units)
}

impl SignTile {
    /// `new TileEntitySign()`: four empty lines, editable, no player.
    #[must_use]
    pub fn new() -> Self {
        Self {
            serial: NEXT_SERIAL.fetch_add(1, Ordering::Relaxed),
            text: Default::default(),
            editable: true,
            player: None,
        }
    }

    /// `writeToNBT`: `id = "Sign"`, `x`, `y`, `z`, `Text1`..`Text4`.
    #[must_use]
    pub fn to_nbt(&self, x: i32, y: i32, z: i32) -> NbtCompound {
        let mut c = NbtCompound::default();
        c.set_string("id", "Sign");
        c.set_int("x", x);
        c.set_int("y", y);
        c.set_int("z", z);
        for (i, line) in self.text.iter().enumerate() {
            c.set_string(format!("Text{}", i + 1), line.clone());
        }
        c
    }

    /// `readFromNBT` of a `Sign` tile entity: not editable, each line cut
    /// to 15 characters (UTF-16 units).
    #[must_use]
    pub fn from_nbt(c: &NbtCompound) -> Option<((i32, i32, i32), Self)> {
        if c.get_string("id") != "Sign" {
            return None;
        }
        let mut t = Self::new();
        t.editable = false;
        for (i, line) in t.text.iter_mut().enumerate() {
            let s = c.get_string(&format!("Text{}", i + 1));
            *line = if s.encode_utf16().count() > 15 {
                java_substring(&s, 15)
            } else {
                s
            };
        }
        Some(((c.get_int("x"), c.get_int("y"), c.get_int("z")), t))
    }
}

/// `NetHandlerPlayServer.processUpdateSign`'s check of a line: at most 15
/// characters (UTF-16 units), each `ChatAllowedCharacters.isAllowedCharacter`
/// (not `§`, not below a space, not DEL); any other line becomes `"!?"`.
#[must_use]
pub fn filter_sign_line(line: &str) -> String {
    let allowed = |c: u16| c != 167 && c >= 32 && c != 127;
    let mut len = 0;
    let mut ok = true;
    for c in line.encode_utf16() {
        len += 1;
        ok &= allowed(c);
    }
    if len > 15 || !ok {
        "!?".to_owned()
    } else {
        line.to_owned()
    }
}

/// The key of a block inside its chunk.
#[must_use]
pub fn local_key(x: i32, y: i32, z: i32) -> u16 {
    ((y & 255) as u16) << 8 | ((z & 15) as u16) << 4 | (x & 15) as u16
}

/// A block event (`BlockEventData`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockEvent {
    /// Position.
    pub pos: (i32, i32, i32),
    /// The block it is for.
    pub block: u16,
    /// Event id.
    pub id: i32,
    /// Event parameter.
    pub param: i32,
}

/// `WorldServer.field_147490_S`: the two block event lists, filled by
/// `addBlockEvent` and run at the end of the world tick.
#[derive(Debug, Default, Clone)]
pub struct BlockEventQueue {
    lists: [Vec<BlockEvent>; 2],
    index: usize,
    /// Events whose behaviour is not ported here yet: tried again on the
    /// next run.
    deferred: Vec<BlockEvent>,
}

impl BlockEventQueue {
    /// The events queued and not run yet (both lists), emptied.
    #[must_use]
    pub fn clone_pending(&mut self) -> Vec<BlockEvent> {
        let mut out = std::mem::take(&mut self.lists[self.index]);
        out.extend(std::mem::take(&mut self.lists[self.index ^ 1]));
        out
    }

    /// `addBlockEvent`: queued unless an equal event already is.
    pub fn add(&mut self, e: BlockEvent) {
        let list = &mut self.lists[self.index];
        if !list.contains(&e) {
            list.push(e);
        }
    }

    /// `func_147488_Z`: runs the queued events (and those they queue) with
    /// `run`, which says whether the event happened (it is then sent to
    /// clients) or `None` when it cannot run here yet. Returns the events
    /// to send, in order.
    pub fn run(
        &mut self,
        mut run: impl FnMut(&BlockEvent) -> (Option<bool>, Vec<BlockEvent>),
    ) -> Vec<BlockEvent> {
        for e in std::mem::take(&mut self.deferred) {
            self.add(e);
        }
        let mut sent = Vec::new();
        while !self.lists[self.index].is_empty() {
            let current = self.index;
            self.index ^= 1;
            let list = std::mem::take(&mut self.lists[current]);
            for e in &list {
                let (outcome, queued) = run(e);
                for q in queued {
                    self.add(q);
                }
                match outcome {
                    Some(true) => sent.push(*e),
                    Some(false) => {}
                    None => self.deferred.push(*e),
                }
            }
        }
        sent
    }
}

/// `loadedTileEntityList`: the tile entities that tick, in order, by
/// position and serial.
pub type TileList = Vec<((i32, i32, i32), u64)>;

impl<M: ChunkMap + ?Sized> Lighting<'_, M> {
    /// `func_147485_a`: runs a block event if the block is still there
    /// (`Some(true)`: clients are sent it), `None` when its behaviour cannot
    /// run here yet. The events it queues are in [`Self::block_events`].
    pub fn run_block_event(&mut self, e: &BlockEvent) -> Option<bool> {
        let (x, y, z) = e.pos;
        if self.block_id(x, y, z) != e.block {
            return Some(false);
        }
        let Some(b) = self.blocks.behavior(e.block).cloned() else {
            // Block.onBlockEventReceived: false.
            return Some(false);
        };
        if !b.ports("onBlockEventReceived") {
            if self
                .blocks
                .def(e.block)
                .is_some_and(|d| d.info.overrides("onBlockEventReceived"))
            {
                return None;
            }
            return Some(false);
        }
        if b.refuse_block_event(self, x, y, z, e.id, e.param).is_some() {
            return None;
        }
        Some(b.on_block_event(self, x, y, z, e.id, e.param))
    }

    /// The piston tile entity at a position.
    #[must_use]
    pub fn piston_tile_at(&self, x: i32, y: i32, z: i32) -> Option<PistonTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        self.chunks
            .chunk(x >> 4, z >> 4)?
            .pistons
            .get(&local_key(x, y, z))
            .copied()
    }

    /// The chest tile entity at a position.
    #[must_use]
    pub fn chest_tile_at(&self, x: i32, y: i32, z: i32) -> Option<&ChestTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        self.chunks
            .chunk(x >> 4, z >> 4)?
            .chests
            .get(&local_key(x, y, z))
    }

    /// Mutable access to the chest tile entity at a position.
    pub fn chest_tile_mut(&mut self, x: i32, y: i32, z: i32) -> Option<&mut ChestTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        let c = self.chunks.chunk_mut(x >> 4, z >> 4)?;
        c.chests.get_mut(&local_key(x, y, z))
    }

    /// The furnace tile entity at a position.
    #[must_use]
    pub fn furnace_tile_at(&self, x: i32, y: i32, z: i32) -> Option<&FurnaceTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        self.chunks
            .chunk(x >> 4, z >> 4)?
            .furnaces
            .get(&local_key(x, y, z))
    }

    /// Mutable access to the furnace tile entity at a position.
    pub fn furnace_tile_mut(&mut self, x: i32, y: i32, z: i32) -> Option<&mut FurnaceTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        let c = self.chunks.chunk_mut(x >> 4, z >> 4)?;
        c.furnaces.get_mut(&local_key(x, y, z))
    }

    /// The comparator tile entity at a position.
    #[must_use]
    pub fn comparator_tile_at(&self, x: i32, y: i32, z: i32) -> Option<&ComparatorTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        self.chunks
            .chunk(x >> 4, z >> 4)?
            .comparators
            .get(&local_key(x, y, z))
    }

    /// Mutable access to the comparator tile entity at a position.
    pub fn comparator_tile_mut(&mut self, x: i32, y: i32, z: i32) -> Option<&mut ComparatorTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        let c = self.chunks.chunk_mut(x >> 4, z >> 4)?;
        c.comparators.get_mut(&local_key(x, y, z))
    }

    /// The daylight detector tile entity at a position.
    #[must_use]
    pub fn daylight_detector_tile_at(
        &self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<&DaylightDetectorTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        self.chunks
            .chunk(x >> 4, z >> 4)?
            .daylight_detectors
            .get(&local_key(x, y, z))
    }

    /// The note tile entity at a position.
    #[must_use]
    pub fn note_tile_at(&self, x: i32, y: i32, z: i32) -> Option<&NoteTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        self.chunks
            .chunk(x >> 4, z >> 4)?
            .notes
            .get(&local_key(x, y, z))
    }

    /// Mutable access to the note tile entity at a position.
    pub fn note_tile_mut(&mut self, x: i32, y: i32, z: i32) -> Option<&mut NoteTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        let c = self.chunks.chunk_mut(x >> 4, z >> 4)?;
        c.notes.get_mut(&local_key(x, y, z))
    }

    /// The ender chest tile entity at a position.
    #[must_use]
    pub fn ender_chest_tile_at(&self, x: i32, y: i32, z: i32) -> Option<&EnderChestTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        self.chunks
            .chunk(x >> 4, z >> 4)?
            .ender_chests
            .get(&local_key(x, y, z))
    }

    /// Mutable access to the ender chest tile entity at a position.
    pub fn ender_chest_tile_mut(&mut self, x: i32, y: i32, z: i32) -> Option<&mut EnderChestTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        let c = self.chunks.chunk_mut(x >> 4, z >> 4)?;
        c.ender_chests.get_mut(&local_key(x, y, z))
    }

    /// `TileEntityEnderChest.func_145969_a` (`InventoryEnderChest.openChest`)
    /// on the tile at a position with identity `serial`: one more player,
    /// and block event 1 with the count.
    pub fn open_ender_chest_tile(&mut self, (x, y, z): (i32, i32, i32), serial: u64) {
        self.ender_chest_users(x, y, z, serial, 1);
    }

    /// `TileEntityEnderChest.func_145970_b` (`InventoryEnderChest.closeChest`):
    /// one player less, and block event 1 with the count.
    pub fn close_ender_chest_tile(&mut self, (x, y, z): (i32, i32, i32), serial: u64) {
        self.ender_chest_users(x, y, z, serial, -1);
    }

    /// Changes the count of the tile with identity `serial` (a tile that
    /// left the world has nobody left to tell).
    fn ender_chest_users(&mut self, x: i32, y: i32, z: i32, serial: u64, delta: i32) {
        // Blocks.ender_chest, whatever stands there now.
        let Some(block) = self.blocks.id_from_name("ender_chest") else {
            return;
        };
        let Some(t) = self
            .ender_chest_tile_mut(x, y, z)
            .filter(|t| t.serial == serial)
        else {
            return;
        };
        t.num_using_players += delta;
        let count = t.num_using_players;
        self.block_events.push(BlockEvent {
            pos: (x, y, z),
            block,
            id: 1,
            param: count,
        });
    }

    /// `TileEntityChest.openChest()`: increments `numPlayersUsing`, queues
    /// block event 1, and notifies neighbours at `(x, y, z)` and `(x, y - 1, z)`.
    pub fn open_chest_tile(&mut self, x: i32, y: i32, z: i32) {
        let block = self.block_id(x, y, z);
        let Some(t) = self.chest_tile_mut(x, y, z) else {
            return;
        };
        if t.num_players_using < 0 {
            t.num_players_using = 0;
        }
        t.num_players_using += 1;
        let count = t.num_players_using;
        self.block_events.push(BlockEvent {
            pos: (x, y, z),
            block,
            id: 1,
            param: count,
        });
        self.notify_neighbours(x, y, z, block);
        self.notify_neighbours(x, y - 1, z, block);
    }

    /// `TileEntityChest.closeChest()`: decrements `numPlayersUsing`, queues
    /// block event 1, and notifies neighbours at `(x, y, z)` and `(x, y - 1, z)`.
    pub fn close_chest_tile(&mut self, x: i32, y: i32, z: i32) {
        let block = self.block_id(x, y, z);
        if self
            .blocks
            .def(block)
            .is_none_or(|d| d.info.class != "BlockChest")
        {
            return;
        }
        let Some(t) = self.chest_tile_mut(x, y, z) else {
            return;
        };
        t.num_players_using -= 1;
        let count = t.num_players_using;
        self.block_events.push(BlockEvent {
            pos: (x, y, z),
            block,
            id: 1,
            param: count,
        });
        self.notify_neighbours(x, y, z, block);
        self.notify_neighbours(x, y - 1, z, block);
    }

    /// `World.updateEntities`' tile entity part for piston, chest, and furnace
    /// tile entities: each ticks in list order; removed ones leave the list
    /// and new ones join at its end.
    pub fn tick_tiles(
        &mut self,
        entities: &mut EntityList,
        items: &ItemRegistry,
        furnace_recipes: &FurnaceRecipes,
        list: &mut TileList,
        open_chests: &[OpenChestViewer],
    ) {
        let mut i = 0;
        while i < list.len() {
            let (pos, serial) = list[i];
            if let Some(t) = self
                .piston_tile_at(pos.0, pos.1, pos.2)
                .filter(|t| t.serial == serial)
            {
                if self.piston_tile_ready(&t, pos) {
                    self.update_piston_tile(entities, items, pos);
                }
            } else if self
                .chest_tile_at(pos.0, pos.1, pos.2)
                .is_some_and(|t| t.serial == serial)
            {
                self.update_chest_tile(pos, open_chests);
            } else if self
                .furnace_tile_at(pos.0, pos.1, pos.2)
                .is_some_and(|t| t.serial == serial)
            {
                self.update_furnace_tile(pos, items, furnace_recipes);
            } else if self
                .brewing_stand_tile_at(pos.0, pos.1, pos.2)
                .is_some_and(|t| t.serial == serial)
            {
                self.update_brewing_stand_tile(pos, items);
            } else if self
                .daylight_detector_tile_at(pos.0, pos.1, pos.2)
                .is_some_and(|t| t.serial == serial)
            {
                self.update_daylight_detector_tile(pos);
            } else if self
                .ender_chest_tile_at(pos.0, pos.1, pos.2)
                .is_some_and(|t| t.serial == serial)
            {
                self.update_ender_chest_tile(pos);
            }
            let still = self
                .piston_tile_at(pos.0, pos.1, pos.2)
                .is_some_and(|t| t.serial == serial)
                || self
                    .chest_tile_at(pos.0, pos.1, pos.2)
                    .is_some_and(|t| t.serial == serial)
                || self
                    .furnace_tile_at(pos.0, pos.1, pos.2)
                    .is_some_and(|t| t.serial == serial)
                || self
                    .brewing_stand_tile_at(pos.0, pos.1, pos.2)
                    .is_some_and(|t| t.serial == serial)
                || self
                    .daylight_detector_tile_at(pos.0, pos.1, pos.2)
                    .is_some_and(|t| t.serial == serial)
                || self
                    .ender_chest_tile_at(pos.0, pos.1, pos.2)
                    .is_some_and(|t| t.serial == serial);
            if still {
                i += 1;
            } else {
                list.remove(i);
            }
        }
        list.append(&mut self.tiles_added);
    }

    /// `TileEntityBrewingStand.updateEntity`.
    fn update_brewing_stand_tile(&mut self, (x, y, z): (i32, i32, i32), items: &ItemRegistry) {
        let Some(mut t) = self.brewing_stand_tile_at(x, y, z).cloned() else {
            return;
        };
        let mut dirty = false;
        if t.brew_time > 0 {
            t.brew_time -= 1;
            if t.brew_time == 0 {
                t.brew_potions(items);
                dirty = true;
            } else if !t.can_brew(items)
                || t.ingredient_id != t.contents[3].as_ref().map(|s| s.item)
            {
                t.brew_time = 0;
                dirty = true;
            }
        } else if t.can_brew(items) {
            t.brew_time = 400;
            t.ingredient_id = t.contents[3].as_ref().map(|s| s.item);
        }

        let filled = t.get_filled_slots();
        if filled != t.filled_slots {
            t.filled_slots = filled;
            let _ = self.set_metadata_with_notify(x, y, z, filled, 2);
        }

        if let Some(slot) = self.brewing_stand_tile_at_mut(x, y, z) {
            *slot = t;
        }
        if dirty && let Some(c) = self.chunks.chunk_mut(x >> 4, z >> 4) {
            c.modified = true;
        }
    }

    /// `TileEntityFurnace.updateEntity`.
    fn update_furnace_tile(
        &mut self,
        (x, y, z): (i32, i32, i32),
        items: &ItemRegistry,
        recipes: &FurnaceRecipes,
    ) {
        let Some(mut t) = self.furnace_tile_at(x, y, z).cloned() else {
            return;
        };
        let was_burning = t.burn_time > 0;
        let mut dirty = false;
        if t.burn_time > 0 {
            t.burn_time -= 1;
        }
        if t.burn_time != 0 || (t.contents[1].is_some() && t.contents[0].is_some()) {
            if t.burn_time == 0 && t.can_smelt(recipes, items) {
                let burn = t.contents[1]
                    .as_ref()
                    .map_or(0, |s| recipes.get_item_burn_time(s, items, self.blocks));
                t.current_item_burn_time = burn;
                t.burn_time = burn;
                if t.burn_time > 0 {
                    dirty = true;
                    if let Some(fuel) = t.contents[1].as_mut() {
                        fuel.size -= 1;
                        if fuel.size == 0 {
                            let container = items
                                .get(i32::from(fuel.item))
                                .and_then(|d| d.container_item);
                            t.contents[1] = container.map(|id| ItemStack::new(id, 1, 0));
                        }
                    }
                }
            }
            if t.is_burning() && t.can_smelt(recipes, items) {
                t.cook_time += 1;
                if t.cook_time == 200 {
                    t.cook_time = 0;
                    t.smelt_item(recipes, items);
                    dirty = true;
                }
            } else {
                t.cook_time = 0;
            }
        }
        let now_burning = t.burn_time > 0;
        if let Some(c) = self.chunks.chunk_mut(x >> 4, z >> 4) {
            c.furnaces.insert(local_key(x, y, z), t);
            if dirty {
                c.modified = true;
            }
        }
        if was_burning != now_burning {
            if let Some(c) = self.chunks.chunk_mut(x >> 4, z >> 4) {
                c.modified = true;
            }
            self.update_furnace_block_state(now_burning, x, y, z);
        }
        if dirty {
            let block = self.block_id(x, y, z);
            crate::block::behavior::notify_comparators(self, x, y, z, block);
        }
    }

    /// `BlockFurnace.updateFurnaceBlockState(burning, world, x, y, z)`.
    fn update_furnace_block_state(&mut self, burning: bool, x: i32, y: i32, z: i32) {
        use crate::block::behavior::BlockWorld;
        let meta = self.metadata(x, y, z);
        let tile = self.furnace_tile_at(x, y, z).cloned();
        let target = if burning {
            self.blocks.id_from_name("lit_furnace")
        } else {
            self.blocks.id_from_name("furnace")
        };
        let Some(target) = target else {
            return;
        };
        self.keep_furnace_inventory = true;
        self.set_block_with_flags(x, y, z, target, 0, 3);
        self.keep_furnace_inventory = false;
        self.set_metadata_with_notify(x, y, z, i32::from(meta), 2);
        if let Some(tile) = tile {
            self.store_furnace_tile(x, y, z, tile);
        }
    }

    /// `TileEntityEnderChest.updateEntity`: block event 1 with the count
    /// every 20 ticks, then the lid opening or closing with its sounds.
    fn update_ender_chest_tile(&mut self, (x, y, z): (i32, i32, i32)) {
        use crate::block::behavior::BlockWorld;
        let Some(mut t) = self.ender_chest_tile_at(x, y, z).copied() else {
            return;
        };
        t.ticks = t.ticks.wrapping_add(1);
        // `++field_145974_k % 20 * 4 == 0` is `(k % 20) * 4 == 0`.
        if (t.ticks % 20) * 4 == 0
            && let Some(block) = self.blocks.id_from_name("ender_chest")
        {
            self.block_events.push(BlockEvent {
                pos: (x, y, z),
                block,
                id: 1,
                param: t.num_using_players,
            });
        }
        t.prev_lid_angle = t.lid_angle;
        let step = 0.1_f32;
        let (sx, sy, sz) = (f64::from(x) + 0.5, f64::from(y) + 0.5, f64::from(z) + 0.5);
        if t.num_using_players > 0 && t.lid_angle == 0.0 {
            let pitch = self.rand().next_float() * 0.1 + 0.9;
            self.play_sound("random.chestopen", sx, sy, sz, 0.5, pitch);
        }
        if (t.num_using_players == 0 && t.lid_angle > 0.0)
            || (t.num_using_players > 0 && t.lid_angle < 1.0)
        {
            let prev = t.lid_angle;
            if t.num_using_players > 0 {
                t.lid_angle += step;
            } else {
                t.lid_angle -= step;
            }
            if t.lid_angle > 1.0 {
                t.lid_angle = 1.0;
            }
            if t.lid_angle < 0.5 && prev >= 0.5 {
                let pitch = self.rand().next_float() * 0.1 + 0.9;
                self.play_sound("random.chestclosed", sx, sy, sz, 0.5, pitch);
            }
            if t.lid_angle < 0.0 {
                t.lid_angle = 0.0;
            }
        }
        if let Some(c) = self.chunks.chunk_mut(x >> 4, z >> 4) {
            c.ender_chests.insert(local_key(x, y, z), t);
        }
    }

    /// `TileEntityChest.updateEntity`.
    fn update_chest_tile(&mut self, (x, y, z): (i32, i32, i32), open_chests: &[OpenChestViewer]) {
        use crate::block::behavior::BlockWorld;
        let block = self.block_id(x, y, z);
        let is_same = |nx: i32, nz: i32| {
            self.blocks
                .def(self.block_id(nx, y, nz))
                .is_some_and(|d| d.info.class == "BlockChest")
                && self.block_id(nx, y, nz) == block
        };
        let adj_x_neg = is_same(x - 1, z);
        let adj_x_pos = is_same(x + 1, z);
        let adj_z_neg = is_same(x, z - 1);
        let adj_z_pos = is_same(x, z + 1);

        let Some(mut t) = self.chest_tile_at(x, y, z).cloned() else {
            return;
        };
        t.adjacent_checked = true;
        t.ticks_since_sync = t.ticks_since_sync.wrapping_add(1);
        if t.num_players_using != 0 && (t.ticks_since_sync + x + y + z) % 200 == 0 {
            t.num_players_using = 0;
            let r = 5.0_f64;
            let box_bb = AxisAlignedBB::new(
                f64::from(x) - r,
                f64::from(y) - r,
                f64::from(z) - r,
                f64::from(x + 1) + r,
                f64::from(y + 1) + r,
                f64::from(z + 1) + r,
            );
            for viewer in open_chests {
                if (viewer.upper == (x, y, z) || viewer.lower == Some((x, y, z)))
                    && viewer.box_bb.intersects_with(&box_bb)
                {
                    t.num_players_using += 1;
                }
            }
        }

        t.prev_lid_angle = t.lid_angle;
        let step = 0.1_f32;
        if t.num_players_using > 0 && t.lid_angle == 0.0 && !adj_z_neg && !adj_x_neg {
            let sx = f64::from(x) + 0.5 + if adj_x_pos { 0.5 } else { 0.0 };
            let sz = f64::from(z) + 0.5 + if adj_z_pos { 0.5 } else { 0.0 };
            let pitch = self.rand().next_float() * 0.1 + 0.9;
            self.play_sound("random.chestopen", sx, f64::from(y) + 0.5, sz, 0.5, pitch);
        }
        if (t.num_players_using == 0 && t.lid_angle > 0.0)
            || (t.num_players_using > 0 && t.lid_angle < 1.0)
        {
            let prev = t.lid_angle;
            if t.num_players_using > 0 {
                t.lid_angle += step;
            } else {
                t.lid_angle -= step;
            }
            if t.lid_angle > 1.0 {
                t.lid_angle = 1.0;
            }
            if t.lid_angle < 0.5 && prev >= 0.5 && !adj_z_neg && !adj_x_neg {
                let sx = f64::from(x) + 0.5 + if adj_x_pos { 0.5 } else { 0.0 };
                let sz = f64::from(z) + 0.5 + if adj_z_pos { 0.5 } else { 0.0 };
                let pitch = self.rand().next_float() * 0.1 + 0.9;
                self.play_sound("random.chestclosed", sx, f64::from(y) + 0.5, sz, 0.5, pitch);
            }
            if t.lid_angle < 0.0 {
                t.lid_angle = 0.0;
            }
        }
        if let Some(c) = self.chunks.chunk_mut(x >> 4, z >> 4) {
            c.chests.insert(local_key(x, y, z), t);
        }
    }

    /// Whether the tile entity's update can run here: when its block lands
    /// (the second update after it reached the end), that edit must be
    /// ported; until then it waits.
    fn piston_tile_ready(&self, t: &PistonTile, (x, y, z): (i32, i32, i32)) -> bool {
        use crate::block::behavior::BlockWorld;
        if t.progress < 1.0 {
            return true;
        }
        self.check_edit(x, y, z, t.block).is_none() && self.check_block_reaction(x, y, z).is_none()
    }

    /// `TileEntityPiston.updateEntity`.
    fn update_piston_tile(
        &mut self,
        entities: &mut EntityList,
        items: &ItemRegistry,
        (x, y, z): (i32, i32, i32),
    ) {
        use crate::block::behavior::BlockWorld;
        let Some(mut t) = self.piston_tile_at(x, y, z) else {
            return;
        };
        t.last_progress = t.progress;
        if t.last_progress >= 1.0 {
            self.push_entities(entities, items, &t, (x, y, z), 1.0, 0.25);
            self.remove_piston_tile(x, y, z);
            let moving = self.blocks.id_from_name("piston_extension");
            if Some(self.block(x, y, z)) == moving {
                self.set_block_with_flags(x, y, z, t.block, i32::from(t.meta), 3);
                BlockWorld::notify_block(self, x, y, z, t.block);
            }
            return;
        }
        t.progress = (t.progress + 0.5).min(1.0);
        self.store_piston_tile(x, y, z, t);
        if t.extending {
            self.push_entities(
                entities,
                items,
                &t,
                (x, y, z),
                t.progress,
                t.progress - t.last_progress + 0.0625,
            );
        }
    }

    /// `func_145863_a(progress, distance)`: entities in the moving block's
    /// box are moved along with it (players are not: their position is the
    /// client's).
    #[allow(clippy::too_many_arguments)]
    fn push_entities(
        &mut self,
        entities: &mut EntityList,
        items: &ItemRegistry,
        t: &PistonTile,
        (x, y, z): (i32, i32, i32),
        progress: f32,
        distance: f32,
    ) {
        let f = if t.extending {
            1.0 - progress
        } else {
            progress - 1.0
        };
        let Some(bb) = self.moving_box(t, x, y, z, f) else {
            return;
        };
        let (dx, dy, dz) = FACING_OFFSETS[usize::from(t.facing).min(5)];
        let d = (
            f64::from(distance * dx as f32),
            f64::from(distance * dy as f32),
            f64::from(distance * dz as f32),
        );
        entities.push_within(self, items, &bb, d);
    }

    /// `BlockPistonMoving.func_149964_a`: the stored block's box at the
    /// spot, pulled back along the facing by `f`.
    #[must_use]
    pub fn moving_box(
        &self,
        t: &PistonTile,
        x: i32,
        y: i32,
        z: i32,
        f: f32,
    ) -> Option<AxisAlignedBB> {
        let moving = self.blocks.id_from_name("piston_extension");
        if Some(t.block) == moving || self.blocks.fast(t.block).is_air {
            return None;
        }
        let mut bb = self.stored_collision_box(t, x, y, z)?;
        let (dx, dy, dz) = FACING_OFFSETS[usize::from(t.facing).min(5)];
        let shift = |o: i32| f64::from(o as f32 * f);
        if dx < 0 {
            bb.min_x -= shift(dx);
        } else {
            bb.max_x -= shift(dx);
        }
        if dy < 0 {
            bb.min_y -= shift(dy);
        } else {
            bb.max_y -= shift(dy);
        }
        if dz < 0 {
            bb.min_z -= shift(dz);
        } else {
            bb.max_z -= shift(dz);
        }
        Some(bb)
    }

    /// The stored block's `getCollisionBoundingBoxFromPool` at the spot:
    /// its fixed bounds, a piston base's by its metadata, a piston head's
    /// full cube (the bounds its collision boxes leave behind), or none.
    /// Blocks whose box depends on more are not pushed
    /// ([`stored_box_ported`]).
    fn stored_collision_box(
        &self,
        t: &PistonTile,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<AxisAlignedBB> {
        use crate::collision::CollisionShape;
        let def = self.blocks.def(t.block)?;
        let b: [f64; 6] = match CollisionShape::of_class(def.info.class, def.info.full_block) {
            CollisionShape::Empty | CollisionShape::NoBoxes => return None,
            CollisionShape::PistonBase => {
                let m = t.meta;
                let f: [f32; 6] = if m & 8 == 0 {
                    [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]
                } else {
                    match m & 7 {
                        0 => [0.0, 0.25, 0.0, 1.0, 1.0, 1.0],
                        1 => [0.0, 0.0, 0.0, 1.0, 0.75, 1.0],
                        2 => [0.0, 0.0, 0.25, 1.0, 1.0, 1.0],
                        3 => [0.0, 0.0, 0.0, 1.0, 1.0, 0.75],
                        4 => [0.25, 0.0, 0.0, 1.0, 1.0, 1.0],
                        5 => [0.0, 0.0, 0.0, 0.75, 1.0, 1.0],
                        _ => [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                    }
                };
                f.map(f64::from)
            }
            CollisionShape::PistonExtension | CollisionShape::FullCube => {
                [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]
            }
            _ => def.info.bounds,
        };
        let (fx, fy, fz) = (f64::from(x), f64::from(y), f64::from(z));
        Some(AxisAlignedBB::new(
            fx + b[0],
            fy + b[1],
            fz + b[2],
            fx + b[3],
            fy + b[4],
            fz + b[5],
        ))
    }

    pub(crate) fn store_piston_tile(&mut self, x: i32, y: i32, z: i32, t: PistonTile) {
        if let Some(c) = self.chunks.chunk_mut(x >> 4, z >> 4) {
            c.pistons.insert(local_key(x, y, z), t);
            c.modified = true;
        }
    }

    pub(crate) fn remove_piston_tile(&mut self, x: i32, y: i32, z: i32) -> Option<PistonTile> {
        let c = self.chunks.chunk_mut(x >> 4, z >> 4)?;
        c.modified = true;
        c.pistons.remove(&local_key(x, y, z))
    }

    pub(crate) fn store_chest_tile(&mut self, x: i32, y: i32, z: i32, t: ChestTile) {
        if let Some(c) = self.chunks.chunk_mut(x >> 4, z >> 4) {
            c.chests.insert(local_key(x, y, z), t);
            c.modified = true;
        }
    }

    pub(crate) fn remove_chest_tile(&mut self, x: i32, y: i32, z: i32) -> Option<ChestTile> {
        let c = self.chunks.chunk_mut(x >> 4, z >> 4)?;
        c.modified = true;
        c.chests.remove(&local_key(x, y, z))
    }

    pub(crate) fn store_ender_chest_tile(&mut self, x: i32, y: i32, z: i32, t: EnderChestTile) {
        if let Some(c) = self.chunks.chunk_mut(x >> 4, z >> 4) {
            c.ender_chests.insert(local_key(x, y, z), t);
            c.modified = true;
        }
    }

    pub(crate) fn remove_ender_chest_tile(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<EnderChestTile> {
        let c = self.chunks.chunk_mut(x >> 4, z >> 4)?;
        c.modified = true;
        c.ender_chests.remove(&local_key(x, y, z))
    }

    pub(crate) fn store_furnace_tile(&mut self, x: i32, y: i32, z: i32, t: FurnaceTile) {
        if let Some(c) = self.chunks.chunk_mut(x >> 4, z >> 4) {
            c.furnaces.insert(local_key(x, y, z), t);
            c.modified = true;
        }
    }

    pub(crate) fn remove_furnace_tile(&mut self, x: i32, y: i32, z: i32) -> Option<FurnaceTile> {
        let c = self.chunks.chunk_mut(x >> 4, z >> 4)?;
        c.modified = true;
        c.furnaces.remove(&local_key(x, y, z))
    }

    /// `TileEntityBrewingStand` at `(x, y, z)`, if loaded.
    #[must_use]
    pub fn brewing_stand_tile_at(&self, x: i32, y: i32, z: i32) -> Option<&BrewingStandTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        self.chunks
            .chunk(x >> 4, z >> 4)?
            .brewing_stands
            .get(&local_key(x, y, z))
    }

    /// Mutable `TileEntityBrewingStand` at `(x, y, z)`, if loaded.
    pub fn brewing_stand_tile_at_mut(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<&mut BrewingStandTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        let c = self.chunks.chunk_mut(x >> 4, z >> 4)?;
        c.modified = true;
        c.brewing_stands.get_mut(&local_key(x, y, z))
    }

    pub(crate) fn store_brewing_stand_tile(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        t: BrewingStandTile,
    ) {
        if let Some(c) = self.chunks.chunk_mut(x >> 4, z >> 4) {
            c.brewing_stands.insert(local_key(x, y, z), t);
            c.modified = true;
        }
    }

    pub(crate) fn remove_brewing_stand_tile(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<BrewingStandTile> {
        let c = self.chunks.chunk_mut(x >> 4, z >> 4)?;
        c.modified = true;
        c.brewing_stands.remove(&local_key(x, y, z))
    }

    pub(crate) fn store_comparator_tile(&mut self, x: i32, y: i32, z: i32, t: ComparatorTile) {
        if let Some(c) = self.chunks.chunk_mut(x >> 4, z >> 4) {
            c.comparators.insert(local_key(x, y, z), t);
            c.modified = true;
        }
    }

    pub(crate) fn remove_comparator_tile(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<ComparatorTile> {
        let c = self.chunks.chunk_mut(x >> 4, z >> 4)?;
        c.modified = true;
        c.comparators.remove(&local_key(x, y, z))
    }

    pub(crate) fn store_daylight_detector_tile(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        t: DaylightDetectorTile,
    ) {
        if let Some(c) = self.chunks.chunk_mut(x >> 4, z >> 4) {
            c.daylight_detectors.insert(local_key(x, y, z), t);
            c.modified = true;
        }
    }

    pub(crate) fn remove_daylight_detector_tile(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<DaylightDetectorTile> {
        let c = self.chunks.chunk_mut(x >> 4, z >> 4)?;
        c.modified = true;
        c.daylight_detectors.remove(&local_key(x, y, z))
    }

    /// The flower pot tile entity at a position.
    #[must_use]
    pub fn flower_pot_tile_at(&self, x: i32, y: i32, z: i32) -> Option<&FlowerPotTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        self.chunks
            .chunk(x >> 4, z >> 4)?
            .flower_pots
            .get(&local_key(x, y, z))
    }

    /// The sign tile entity at a position.
    #[must_use]
    pub fn sign_tile_at(&self, x: i32, y: i32, z: i32) -> Option<&SignTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        self.chunks
            .chunk(x >> 4, z >> 4)?
            .signs
            .get(&local_key(x, y, z))
    }

    /// Mutable access to the sign tile entity at a position; the chunk is
    /// marked modified (`markDirty`).
    pub fn sign_tile_at_mut(&mut self, x: i32, y: i32, z: i32) -> Option<&mut SignTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        let c = self.chunks.chunk_mut(x >> 4, z >> 4)?;
        let t = c.signs.get_mut(&local_key(x, y, z))?;
        c.modified = true;
        Some(t)
    }

    /// `setTileEntity` of a sign tile entity in a loaded chunk (also
    /// replaces the one there).
    pub fn store_sign_tile(&mut self, x: i32, y: i32, z: i32, t: SignTile) {
        if !(0..256).contains(&y) {
            return;
        }
        if let Some(c) = self.chunks.chunk_mut(x >> 4, z >> 4) {
            c.signs.insert(local_key(x, y, z), t);
            c.modified = true;
        }
    }

    pub(crate) fn remove_sign_tile(&mut self, x: i32, y: i32, z: i32) -> Option<SignTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        let c = self.chunks.chunk_mut(x >> 4, z >> 4)?;
        c.modified = true;
        c.signs.remove(&local_key(x, y, z))
    }

    /// The jukebox tile entity at a position.
    #[must_use]
    pub fn jukebox_tile_at(&self, x: i32, y: i32, z: i32) -> Option<&JukeboxTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        self.chunks
            .chunk(x >> 4, z >> 4)?
            .jukeboxes
            .get(&local_key(x, y, z))
    }

    pub(crate) fn store_jukebox_tile(&mut self, x: i32, y: i32, z: i32, t: JukeboxTile) {
        if let Some(c) = self.chunks.chunk_mut(x >> 4, z >> 4) {
            c.jukeboxes.insert(local_key(x, y, z), t);
            c.modified = true;
        }
    }

    pub(crate) fn remove_jukebox_tile(&mut self, x: i32, y: i32, z: i32) -> Option<JukeboxTile> {
        let c = self.chunks.chunk_mut(x >> 4, z >> 4)?;
        c.modified = true;
        c.jukeboxes.remove(&local_key(x, y, z))
    }

    /// The enchantment table tile entity at a position.
    #[must_use]
    pub fn enchant_table_tile_at(&self, x: i32, y: i32, z: i32) -> Option<&EnchantTableTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        self.chunks
            .chunk(x >> 4, z >> 4)?
            .enchant_tables
            .get(&local_key(x, y, z))
    }

    /// Mutable enchantment table tile entity at a position.
    pub fn enchant_table_tile_at_mut(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<&mut EnchantTableTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        let c = self.chunks.chunk_mut(x >> 4, z >> 4)?;
        c.modified = true;
        c.enchant_tables.get_mut(&local_key(x, y, z))
    }

    pub(crate) fn store_enchant_table_tile(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        t: EnchantTableTile,
    ) {
        if let Some(c) = self.chunks.chunk_mut(x >> 4, z >> 4) {
            c.enchant_tables.insert(local_key(x, y, z), t);
            c.modified = true;
        }
    }

    pub(crate) fn remove_enchant_table_tile(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<EnchantTableTile> {
        let c = self.chunks.chunk_mut(x >> 4, z >> 4)?;
        c.modified = true;
        c.enchant_tables.remove(&local_key(x, y, z))
    }

    /// The dispenser or dropper tile entity at a position.
    #[must_use]
    pub fn dispenser_tile_at(&self, x: i32, y: i32, z: i32) -> Option<&DispenserTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        self.chunks
            .chunk(x >> 4, z >> 4)?
            .dispensers
            .get(&local_key(x, y, z))
    }

    /// Mutable access to the dispenser or dropper tile entity at a
    /// position; the chunk is marked modified (`markTileEntityChunkModified`).
    pub fn dispenser_tile_mut(&mut self, x: i32, y: i32, z: i32) -> Option<&mut DispenserTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        let c = self.chunks.chunk_mut(x >> 4, z >> 4)?;
        let t = c.dispensers.get_mut(&local_key(x, y, z))?;
        c.modified = true;
        Some(t)
    }

    pub(crate) fn store_dispenser_tile(&mut self, x: i32, y: i32, z: i32, t: DispenserTile) {
        if !(0..256).contains(&y) {
            return;
        }
        if let Some(c) = self.chunks.chunk_mut(x >> 4, z >> 4) {
            c.dispensers.insert(local_key(x, y, z), t);
            c.modified = true;
        }
    }

    pub(crate) fn remove_dispenser_tile(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<DispenserTile> {
        if !(0..256).contains(&y) {
            return None;
        }
        let c = self.chunks.chunk_mut(x >> 4, z >> 4)?;
        c.modified = true;
        c.dispensers.remove(&local_key(x, y, z))
    }

    pub(crate) fn store_flower_pot_tile(&mut self, x: i32, y: i32, z: i32, t: FlowerPotTile) {
        if let Some(c) = self.chunks.chunk_mut(x >> 4, z >> 4) {
            c.flower_pots.insert(local_key(x, y, z), t);
            c.modified = true;
        }
    }

    pub(crate) fn remove_flower_pot_tile(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<FlowerPotTile> {
        let c = self.chunks.chunk_mut(x >> 4, z >> 4)?;
        c.modified = true;
        c.flower_pots.remove(&local_key(x, y, z))
    }

    pub(crate) fn store_note_tile(&mut self, x: i32, y: i32, z: i32, t: NoteTile) {
        if let Some(c) = self.chunks.chunk_mut(x >> 4, z >> 4) {
            c.notes.insert(local_key(x, y, z), t);
            c.modified = true;
        }
    }

    pub(crate) fn remove_note_tile(&mut self, x: i32, y: i32, z: i32) -> Option<NoteTile> {
        let c = self.chunks.chunk_mut(x >> 4, z >> 4)?;
        c.modified = true;
        c.notes.remove(&local_key(x, y, z))
    }

    /// `TileEntityDaylightDetector.updateEntity`: every 20 ticks, updates the
    /// daylight detector's metadata from sky light and the sun angle.
    fn update_daylight_detector_tile(&mut self, (x, y, z): (i32, i32, i32)) {
        if self.total_time % 20 != 0 {
            return;
        }
        let id = self.block_id(x, y, z);
        let Some(b) = self.blocks.behavior(id).cloned() else {
            return;
        };
        if self
            .blocks
            .def(id)
            .is_some_and(|d| d.info.class == "BlockDaylightDetector")
        {
            b.update_tick(self, x, y, z);
        }
    }
}

/// Whether a block's collision box while it moves is ported: blocks with
/// fixed bounds, pistons and air.
#[must_use]
pub fn stored_box_ported(def: &crate::block::BlockDef) -> bool {
    use crate::collision::CollisionShape;
    match CollisionShape::of_class(def.info.class, def.info.full_block) {
        CollisionShape::Empty
        | CollisionShape::NoBoxes
        | CollisionShape::FullCube
        | CollisionShape::PistonBase
        | CollisionShape::PistonExtension => true,
        CollisionShape::Bounds => {
            !def.info.overrides("setBlockBoundsBasedOnState")
                && !def.info.overrides("getCollisionBoundingBoxFromPool")
        }
        _ => false,
    }
}
