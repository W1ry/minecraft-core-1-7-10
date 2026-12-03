//! The player's inventory (`InventoryPlayer`) and its window
//! (`ContainerPlayer`, window id 0), with the 2x2 crafting grid, result
//! slot, `slotClick` (modes 0..=6), and change tracking that drives
//! `S2FPacketSetSlot` (`Container.detectAndSendChanges`).

use mc_core::nbt::{NbtCompound, NbtList, Tag, tag_id};

use crate::block::BlockRegistry;
use crate::crafting::{CraftingContext, CraftingGrid, CraftingManager, FurnaceRecipes};
use crate::item::{ItemRegistry, ItemStack};

/// `mainInventory.length`.
pub const MAIN_SIZE: usize = 36;
/// `armorInventory.length`.
pub const ARMOR_SIZE: usize = 4;
/// `InventoryPlayer.getHotbarSize()`.
pub const HOTBAR_SIZE: usize = 9;
/// `getInventoryStackLimit()`.
pub const STACK_LIMIT: i32 = 64;
/// `getSizeInventory()`.
pub const INVENTORY_SIZE: usize = MAIN_SIZE + ARMOR_SIZE;
/// Slots of `ContainerPlayer`.
pub const PLAYER_WINDOW_SLOTS: usize = 45;
/// Slots of `ContainerWorkbench`.
pub const WORKBENCH_WINDOW_SLOTS: usize = 46;
/// Slots of `ContainerFurnace`.
pub const FURNACE_WINDOW_SLOTS: usize = 39;

/// `InventoryPlayer`.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerInventory {
    /// `mainInventory`: 0..9 is the hotbar.
    pub main: [Option<ItemStack>; MAIN_SIZE],
    /// `armorInventory`: 0 = boots .. 3 = helmet.
    pub armor: [Option<ItemStack>; ARMOR_SIZE],
    /// `currentItem`: the selected hotbar slot (as loaded, unchecked).
    pub current_item: i32,
    /// `itemStack`: the stack held by the cursor.
    pub cursor: Option<ItemStack>,
}

impl Default for PlayerInventory {
    fn default() -> Self {
        Self {
            main: std::array::from_fn(|_| None),
            armor: Default::default(),
            current_item: 0,
            cursor: None,
        }
    }
}

impl PlayerInventory {
    /// `getStackInSlot(index)`: 0..36 main, 36..40 armor.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<&ItemStack> {
        if index < MAIN_SIZE {
            self.main[index].as_ref()
        } else {
            self.armor.get(index - MAIN_SIZE)?.as_ref()
        }
    }

    /// `setInventorySlotContents(index, stack)`; indexes past the armor
    /// are ignored.
    pub fn set(&mut self, index: usize, stack: Option<ItemStack>) {
        let slot = if index < MAIN_SIZE {
            self.main.get_mut(index)
        } else {
            self.armor.get_mut(index - MAIN_SIZE)
        };
        if let Some(slot) = slot {
            *slot = stack;
        }
    }

    /// `getFirstEmptyStack()`.
    #[must_use]
    pub fn first_empty_stack(&self) -> Option<usize> {
        self.main.iter().position(Option::is_none)
    }

    /// `storeItemStack(stack)`: a main slot that can take more of it.
    fn store_item_stack(&self, stack: &ItemStack, items: &ItemRegistry) -> Option<usize> {
        self.main.iter().position(|slot| {
            slot.as_ref().is_some_and(|s| {
                s.item == stack.item
                    && s.is_stackable(items)
                    && s.size < s.max_stack_size(items)
                    && s.size < STACK_LIMIT
                    && (!s.has_subtypes(items) || s.damage() == stack.damage())
                    && s.tags_equal(stack)
            })
        })
    }

    /// `storePartialItemStack(stack)`: puts what fits into one slot and
    /// returns how many are left.
    fn store_partial_item_stack(&mut self, stack: &ItemStack, items: &ItemRegistry) -> i32 {
        let left = stack.size;
        if stack.max_stack_size(items) == 1 {
            let Some(i) = self.first_empty_stack() else {
                return left;
            };
            self.main[i] = Some(stack.clone());
            return 0;
        }
        let Some(i) = self
            .store_item_stack(stack, items)
            .or_else(|| self.first_empty_stack())
        else {
            return left;
        };
        let slot = self.main[i].get_or_insert_with(|| {
            let mut s = ItemStack::new(stack.item, 0, stack.damage());
            s.tag.clone_from(&stack.tag);
            s
        });
        let mut moved = left;
        if moved > slot.max_stack_size(items) - slot.size {
            moved = slot.max_stack_size(items) - slot.size;
        }
        if moved > STACK_LIMIT - slot.size {
            moved = STACK_LIMIT - slot.size;
        }
        if moved == 0 {
            return left;
        }
        slot.size += moved;
        left - moved
    }

    /// `addItemStackToInventory(stack)`: moves as much of `stack` as fits
    /// into the main inventory (its size drops accordingly) and returns
    /// whether anything moved. In creative mode a stack with no room is
    /// used up anyway.
    pub fn add_item_stack(
        &mut self,
        stack: &mut ItemStack,
        items: &ItemRegistry,
        creative: bool,
    ) -> bool {
        if stack.size == 0 || items.get(i32::from(stack.item)).is_none() {
            return false;
        }
        if stack.is_damaged(items) {
            if let Some(i) = self.first_empty_stack() {
                self.main[i] = Some(stack.clone());
                stack.size = 0;
                return true;
            }
            if creative {
                stack.size = 0;
                return true;
            }
            return false;
        }
        let mut before;
        loop {
            before = stack.size;
            stack.size = self.store_partial_item_stack(stack, items);
            if !(stack.size > 0 && stack.size < before) {
                break;
            }
        }
        if stack.size == before && creative {
            stack.size = 0;
            return true;
        }
        stack.size < before
    }

    /// `decrStackSize(index, count)`: takes up to `count` items out of a
    /// slot (0..36 main, 36..40 armor).
    pub fn decr_stack_size(&mut self, index: usize, count: i32) -> Option<ItemStack> {
        let slot = if index < MAIN_SIZE {
            self.main.get_mut(index)?
        } else {
            self.armor.get_mut(index - MAIN_SIZE)?
        };
        let stack = slot.as_mut()?;
        if stack.size <= count {
            return slot.take();
        }
        // splitStack(count).
        let mut part = stack.clone();
        part.size = count;
        stack.size -= count;
        if stack.size == 0 {
            *slot = None;
        }
        Some(part)
    }

    /// `getCurrentItem()`: the selected hotbar stack.
    #[must_use]
    pub fn current_stack(&self) -> Option<&ItemStack> {
        usize::try_from(self.current_item)
            .ok()
            .filter(|&i| i < HOTBAR_SIZE)
            .and_then(|i| self.main[i].as_ref())
    }

    /// `readFromNBT(list)`: clears main and armor, then places every stack
    /// of a registered item at its `Slot` (0..36 main, 100..104 armor;
    /// later entries win).
    pub fn read_nbt(&mut self, list: &NbtList, items: &ItemRegistry) {
        self.main = std::array::from_fn(|_| None);
        self.armor = Default::default();
        for i in 0..list.len() {
            let entry = list.get_compound_at(i);
            let slot = usize::from(entry.get_byte("Slot") as u8);
            let Some(stack) = ItemStack::read_nbt(entry, items) else {
                continue;
            };
            if slot < MAIN_SIZE {
                self.main[slot] = Some(stack);
            } else if (100..100 + ARMOR_SIZE).contains(&slot) {
                self.armor[slot - 100] = Some(stack);
            }
        }
    }

    /// `writeToNBT(list)`: main stacks then armor stacks (`Slot` 100+).
    #[must_use]
    pub fn write_nbt(&self) -> NbtList {
        let mut list = NbtList::new();
        let slots = self
            .main
            .iter()
            .enumerate()
            .chain(self.armor.iter().enumerate().map(|(i, s)| (i + 100, s)));
        for (slot, stack) in slots {
            if let Some(stack) = stack {
                let mut c = NbtCompound::new();
                c.set_byte("Slot", slot as u8 as i8);
                stack.write_nbt(&mut c);
                list.push(Tag::Compound(c));
            }
        }
        list
    }

    /// `EntityPlayer.readEntityFromNBT`: `Inventory` and `SelectedItemSlot`.
    pub fn read_player_nbt(&mut self, player: &NbtCompound, items: &ItemRegistry) {
        self.read_nbt(player.get_list("Inventory", tag_id::COMPOUND), items);
        self.current_item = player.get_int("SelectedItemSlot");
    }

    /// `EntityPlayer.writeEntityToNBT`: `Inventory` and `SelectedItemSlot`.
    pub fn write_player_nbt(&self, player: &mut NbtCompound) {
        player.insert("Inventory", Tag::List(self.write_nbt()));
        player.set_int("SelectedItemSlot", self.current_item);
    }
}

/// What a `ContainerPlayer` slot shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerSlot {
    /// Slot 0: the crafting result (`SlotCrafting`).
    CraftResult,
    /// Slots 1..=4: the 2x2 crafting grid.
    CraftMatrix(usize),
    /// An `InventoryPlayer` index.
    Inventory(usize),
    /// A chest inventory index (`0..27` or `0..54`).
    Chest(usize),
}

/// `ContainerPlayer` slot layout: 0 result, 1..=4 grid, 5..=8 armor
/// (helmet first: inventory 39..=36), 9..=35 main 9..=35, 36..=44 hotbar.
#[must_use]
pub fn player_window_slot(slot: usize) -> Option<PlayerSlot> {
    Some(match slot {
        0 => PlayerSlot::CraftResult,
        1..=4 => PlayerSlot::CraftMatrix(slot - 1),
        5..=8 => PlayerSlot::Inventory(44 - slot),
        9..=35 => PlayerSlot::Inventory(slot),
        36..=44 => PlayerSlot::Inventory(slot - 36),
        _ => return None,
    })
}

/// `ContainerWorkbench` slot layout: 0 result, 1..=9 3x3 grid,
/// 10..=36 main 9..=35, 37..=45 hotbar 0..=8.
#[must_use]
pub fn workbench_window_slot(slot: usize) -> Option<PlayerSlot> {
    Some(match slot {
        0 => PlayerSlot::CraftResult,
        1..=9 => PlayerSlot::CraftMatrix(slot - 1),
        10..=36 => PlayerSlot::Inventory(slot - 1),
        37..=45 => PlayerSlot::Inventory(slot - 37),
        _ => return None,
    })
}

/// `ContainerChest` slot layout for `chest_slots` (27 or 54):
/// `0..chest_slots` chest, `chest_slots..chest_slots+27` main `9..=35`,
/// `chest_slots+27..chest_slots+36` hotbar `0..=8`.
#[must_use]
pub fn chest_window_slot(chest_slots: usize, slot: usize) -> Option<PlayerSlot> {
    if slot < chest_slots {
        Some(PlayerSlot::Chest(slot))
    } else if slot < chest_slots + 27 {
        Some(PlayerSlot::Inventory(slot - chest_slots + 9))
    } else if slot < chest_slots + 36 {
        Some(PlayerSlot::Inventory(slot - chest_slots - 27))
    } else {
        None
    }
}

/// `ContainerFurnace` slot layout: `0` input, `1` fuel, `2` output,
/// `3..=29` main `9..=35`, `30..=38` hotbar `0..=8`.
#[must_use]
pub fn furnace_window_slot(slot: usize) -> Option<PlayerSlot> {
    Some(match slot {
        0..=2 => PlayerSlot::Chest(slot),
        3..=29 => PlayerSlot::Inventory(slot + 6),
        30..=38 => PlayerSlot::Inventory(slot - 30),
        _ => return None,
    })
}

/// Result of `Container.slotClick`.
#[derive(Debug, Clone, PartialEq)]
pub struct SlotClickResult {
    /// Return value of `Container.slotClick` (compared against `C0E.clicked_item`).
    pub clicked_item: Option<ItemStack>,
    /// Items dropped into the world: `(stack, drop_around)`.
    pub dropped: Vec<(ItemStack, bool)>,
    /// Experience orb values spawned by `SlotFurnace.onCrafting`.
    pub xp_orbs: Vec<i32>,
}

/// Drag state shared across `Container` implementations (`mode == 5`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct DragState {
    mode: i32,
    event: i32,
    slots: Vec<usize>,
}

impl Default for DragState {
    fn default() -> Self {
        Self {
            mode: -1,
            event: 0,
            slots: Vec::new(),
        }
    }
}

impl DragState {
    fn reset(&mut self) {
        self.event = 0;
        self.slots.clear();
    }
}

/// Server-side container window (`ContainerPlayer`, `ContainerWorkbench`, ...).
pub trait Container {
    /// `getInventory()`: every slot, in window order.
    fn contents(&self, inv: &PlayerInventory) -> Vec<Option<ItemStack>>;
    /// `detectAndSendChanges`: changed slots (skipping `SlotCrafting` slot 0).
    fn detect_changes(&mut self, inv: &PlayerInventory) -> Vec<(i16, Option<ItemStack>)>;
    /// Updates `sent` without emitting `S2F` packets.
    fn sync_sent(&mut self, inv: &PlayerInventory);
    /// `Container.getCanCraft(player)`.
    fn can_craft(&self) -> bool;
    /// `Container.setCanCraft(player, canCraft)`.
    fn set_can_craft(&mut self, can_craft: bool);
    /// `Container.slotClick(slotId, clickedButton, mode, player)`.
    #[allow(clippy::too_many_arguments)]
    fn slot_click(
        &mut self,
        inv: &mut PlayerInventory,
        slot_id: i32,
        clicked_button: i32,
        mode: i32,
        creative: bool,
        items: &ItemRegistry,
        recipes: &CraftingManager,
        ctx: &CraftingContext<'_>,
    ) -> SlotClickResult;
    /// `Container.onContainerClosed(player)`.
    fn on_container_closed(&mut self, inv: &mut PlayerInventory) -> Vec<ItemStack>;
}

/// `ContainerPlayer` (window 0): 2x2 crafting grid, result slot,
/// `slotClick` (modes 0..=6), and the change-tracking cache (`inventoryItemStacks`).
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerWindow {
    /// `craftMatrix` (2x2).
    pub craft_matrix: CraftingGrid,
    /// `craftResult` (slot 0).
    pub craft_result: Option<ItemStack>,
    /// Last stacks sent to the player (`inventoryItemStacks`).
    sent: Vec<Option<ItemStack>>,
    /// Drag state for mode 5.
    drag: DragState,
    /// `Container.getCanCraft(player)` (`!playerList.contains(player)`).
    pub can_craft: bool,
}

impl Default for PlayerWindow {
    fn default() -> Self {
        Self {
            craft_matrix: CraftingGrid::new(2, 2),
            craft_result: None,
            sent: vec![None; PLAYER_WINDOW_SLOTS],
            drag: DragState::default(),
            can_craft: true,
        }
    }
}

/// `ContainerWorkbench`: 3x3 crafting grid, result slot, block position,
/// `slotClick` (modes 0..=6), and `canInteractWith`.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkbenchWindow {
    /// `craftMatrix` (3x3).
    pub craft_matrix: CraftingGrid,
    /// `craftResult` (slot 0).
    pub craft_result: Option<ItemStack>,
    /// Block coordinates of the crafting table.
    pub pos: (i32, i32, i32),
    /// Registered block id of `minecraft:crafting_table`.
    crafting_table_id: u16,
    /// Last stacks sent to the player (`inventoryItemStacks`).
    sent: Vec<Option<ItemStack>>,
    /// Drag state for mode 5.
    drag: DragState,
    /// `Container.getCanCraft(player)`.
    pub can_craft: bool,
}

impl WorkbenchWindow {
    /// Creates a new `ContainerWorkbench` at `(x, y, z)`.
    #[must_use]
    pub fn new(x: i32, y: i32, z: i32, crafting_table_id: u16) -> Self {
        Self {
            craft_matrix: CraftingGrid::new(3, 3),
            craft_result: None,
            pos: (x, y, z),
            crafting_table_id,
            sent: vec![None; WORKBENCH_WINDOW_SLOTS],
            drag: DragState::default(),
            can_craft: true,
        }
    }

    /// `ContainerWorkbench.canInteractWith`: block is still a crafting table
    /// and player is within 8 blocks of its centre (`distSq <= 64.0`).
    #[must_use]
    pub fn can_interact_with(&self, block_at_pos: u16, player_pos: (f64, f64, f64)) -> bool {
        if block_at_pos != self.crafting_table_id {
            return false;
        }
        let dx = player_pos.0 - (f64::from(self.pos.0) + 0.5);
        let dy = player_pos.1 - (f64::from(self.pos.1) + 0.5);
        let dz = player_pos.2 - (f64::from(self.pos.2) + 0.5);
        dx * dx + dy * dy + dz * dz <= 64.0
    }

    /// `getSlot(slot).getStack()`.
    #[must_use]
    pub fn stack<'a>(&'a self, inv: &'a PlayerInventory, slot: usize) -> Option<&'a ItemStack> {
        CraftingWindowOps::stack(self, inv, slot)
    }

    /// `putStackInSlot(slot, stack)`.
    pub fn put(
        &mut self,
        inv: &mut PlayerInventory,
        slot: usize,
        stack: Option<ItemStack>,
        items: &ItemRegistry,
        recipes: &CraftingManager,
        ctx: &CraftingContext<'_>,
    ) -> bool {
        CraftingWindowOps::put(self, inv, slot, stack, items, recipes, ctx)
    }

    /// `Container.slotClick(slotId, clickedButton, mode, player)`.
    #[allow(clippy::too_many_arguments)]
    pub fn slot_click(
        &mut self,
        inv: &mut PlayerInventory,
        slot_id: i32,
        clicked_button: i32,
        mode: i32,
        creative: bool,
        items: &ItemRegistry,
        recipes: &CraftingManager,
        ctx: &CraftingContext<'_>,
    ) -> SlotClickResult {
        CraftingWindowOps::slot_click(
            self,
            inv,
            slot_id,
            clicked_button,
            mode,
            creative,
            items,
            recipes,
            ctx,
        )
    }

    /// `ContainerWorkbench.onContainerClosed`: drops the cursor stack then
    /// the 3x3 crafting grid, clearing `craftResult`.
    pub fn on_container_closed(&mut self, inv: &mut PlayerInventory) -> Vec<ItemStack> {
        CraftingWindowOps::on_container_closed(self, inv)
    }

    /// `getInventory()`: every slot, in window order.
    #[must_use]
    pub fn contents(&self, inv: &PlayerInventory) -> Vec<Option<ItemStack>> {
        CraftingWindowOps::contents(self, inv)
    }

    /// `detectAndSendChanges`.
    pub fn detect_changes(&mut self, inv: &PlayerInventory) -> Vec<(i16, Option<ItemStack>)> {
        CraftingWindowOps::detect_changes(self, inv)
    }

    /// Updates `sent` without emitting `S2F` packets.
    pub fn sync_sent(&mut self, inv: &PlayerInventory) {
        CraftingWindowOps::sync_sent(self, inv);
    }
}

impl PlayerWindow {
    /// `getSlot(slot).getStack()`.
    #[must_use]
    pub fn stack<'a>(&'a self, inv: &'a PlayerInventory, slot: usize) -> Option<&'a ItemStack> {
        CraftingWindowOps::stack(self, inv, slot)
    }

    /// `putStackInSlot(slot, stack)`: places `stack` in `slot` and updates
    /// the crafting result when a crafting matrix slot changes.
    pub fn put(
        &mut self,
        inv: &mut PlayerInventory,
        slot: usize,
        stack: Option<ItemStack>,
        items: &ItemRegistry,
        recipes: &CraftingManager,
        ctx: &CraftingContext<'_>,
    ) -> bool {
        CraftingWindowOps::put(self, inv, slot, stack, items, recipes, ctx)
    }

    /// `ContainerPlayer.onCraftMatrixChanged`.
    pub fn on_craft_matrix_changed(
        &mut self,
        items: &ItemRegistry,
        recipes: &CraftingManager,
        ctx: &CraftingContext<'_>,
    ) {
        self.craft_result = recipes.find_matching_recipe(&self.craft_matrix, items, ctx);
    }

    /// `getInventory()`: every slot, in window order.
    #[must_use]
    pub fn contents(&self, inv: &PlayerInventory) -> Vec<Option<ItemStack>> {
        CraftingWindowOps::contents(self, inv)
    }

    /// `detectAndSendChanges` for the player listener: remembers every
    /// changed slot and returns those `EntityPlayerMP.sendSlotContents`
    /// sends (all but the crafting result).
    pub fn detect_changes(&mut self, inv: &PlayerInventory) -> Vec<(i16, Option<ItemStack>)> {
        CraftingWindowOps::detect_changes(self, inv)
    }

    /// Updates `sent` without emitting `S2F` packets (used when
    /// `EntityPlayerMP.isChangingQuantityOnly` is true after an accepted `C0E`).
    pub fn sync_sent(&mut self, inv: &PlayerInventory) {
        CraftingWindowOps::sync_sent(self, inv);
    }

    /// `Slot.getSlotStackLimit()` for `ContainerPlayer`.
    #[must_use]
    pub fn slot_stack_limit(slot: usize) -> i32 {
        if (5..=8).contains(&slot) {
            1
        } else {
            STACK_LIMIT
        }
    }

    /// `Slot.isItemValid(stack)` for `ContainerPlayer`.
    #[must_use]
    pub fn is_item_valid(slot: usize, stack: &ItemStack, items: &ItemRegistry) -> bool {
        match slot {
            0 => false,
            1..=4 | 9..=44 => true,
            5..=8 => {
                let armor_slot = (slot - 5) as u8;
                let Some(def) = items.get(i32::from(stack.item)) else {
                    return false;
                };
                if let Some(armor_type) = def.armor_type {
                    armor_type == armor_slot
                } else {
                    armor_slot == 0
                        && (def.name == "minecraft:pumpkin" || def.name == "minecraft:skull")
                }
            }
            _ => false,
        }
    }

    /// `ContainerPlayer.onContainerClosed`: drops the 2x2 crafting grid and
    /// the cursor stack (`drop_around = false`), clearing `craftResult`.
    pub fn on_container_closed(&mut self, inv: &mut PlayerInventory) -> Vec<ItemStack> {
        CraftingWindowOps::on_container_closed(self, inv)
    }

    /// `Container.slotClick(slotId, clickedButton, mode, player)`.
    #[allow(clippy::too_many_arguments)]
    pub fn slot_click(
        &mut self,
        inv: &mut PlayerInventory,
        slot_id: i32,
        clicked_button: i32,
        mode: i32,
        creative: bool,
        items: &ItemRegistry,
        recipes: &CraftingManager,
        ctx: &CraftingContext<'_>,
    ) -> SlotClickResult {
        CraftingWindowOps::slot_click(
            self,
            inv,
            slot_id,
            clicked_button,
            mode,
            creative,
            items,
            recipes,
            ctx,
        )
    }
}

impl Container for PlayerWindow {
    fn contents(&self, inv: &PlayerInventory) -> Vec<Option<ItemStack>> {
        self.contents(inv)
    }
    fn detect_changes(&mut self, inv: &PlayerInventory) -> Vec<(i16, Option<ItemStack>)> {
        self.detect_changes(inv)
    }
    fn sync_sent(&mut self, inv: &PlayerInventory) {
        self.sync_sent(inv);
    }
    fn can_craft(&self) -> bool {
        self.can_craft
    }
    fn set_can_craft(&mut self, can_craft: bool) {
        self.can_craft = can_craft;
    }
    fn slot_click(
        &mut self,
        inv: &mut PlayerInventory,
        slot_id: i32,
        clicked_button: i32,
        mode: i32,
        creative: bool,
        items: &ItemRegistry,
        recipes: &CraftingManager,
        ctx: &CraftingContext<'_>,
    ) -> SlotClickResult {
        self.slot_click(
            inv,
            slot_id,
            clicked_button,
            mode,
            creative,
            items,
            recipes,
            ctx,
        )
    }
    fn on_container_closed(&mut self, inv: &mut PlayerInventory) -> Vec<ItemStack> {
        self.on_container_closed(inv)
    }
}

impl Container for WorkbenchWindow {
    fn contents(&self, inv: &PlayerInventory) -> Vec<Option<ItemStack>> {
        self.contents(inv)
    }
    fn detect_changes(&mut self, inv: &PlayerInventory) -> Vec<(i16, Option<ItemStack>)> {
        self.detect_changes(inv)
    }
    fn sync_sent(&mut self, inv: &PlayerInventory) {
        self.sync_sent(inv);
    }
    fn can_craft(&self) -> bool {
        self.can_craft
    }
    fn set_can_craft(&mut self, can_craft: bool) {
        self.can_craft = can_craft;
    }
    fn slot_click(
        &mut self,
        inv: &mut PlayerInventory,
        slot_id: i32,
        clicked_button: i32,
        mode: i32,
        creative: bool,
        items: &ItemRegistry,
        recipes: &CraftingManager,
        ctx: &CraftingContext<'_>,
    ) -> SlotClickResult {
        self.slot_click(
            inv,
            slot_id,
            clicked_button,
            mode,
            creative,
            items,
            recipes,
            ctx,
        )
    }
    fn on_container_closed(&mut self, inv: &mut PlayerInventory) -> Vec<ItemStack> {
        self.on_container_closed(inv)
    }
}

trait CraftingWindowOps {
    fn slot_count(&self) -> usize;
    fn map_slot(&self, slot: usize) -> Option<PlayerSlot>;
    fn is_item_valid(&self, slot: usize, stack: &ItemStack, items: &ItemRegistry) -> bool;
    fn slot_stack_limit(&self, slot: usize) -> i32;
    fn is_inventory_slot(&self, slot: usize) -> bool;
    fn can_take_stack(&self, _slot: usize, _creative: bool) -> bool {
        true
    }
    fn has_craft_result(&self) -> bool {
        true
    }
    fn is_craft_result(&self, slot: usize) -> bool {
        self.has_craft_result() && slot == 0
    }
    fn take_xp_orbs(&mut self) -> Vec<i32> {
        Vec::new()
    }
    fn chest_get(&self, _index: usize) -> Option<&ItemStack> {
        None
    }
    fn chest_set(&mut self, _index: usize, _stack: Option<ItemStack>) {}
    fn chest_decr(&mut self, _index: usize, _count: i32) -> Option<ItemStack> {
        None
    }
    fn craft_matrix(&self) -> Option<&CraftingGrid>;
    fn craft_matrix_mut(&mut self) -> Option<&mut CraftingGrid>;
    fn craft_result(&self) -> Option<&ItemStack>;
    fn craft_result_mut(&mut self) -> Option<&mut Option<ItemStack>>;
    fn sent_mut(&mut self) -> &mut Vec<Option<ItemStack>>;
    fn drag_mut(&mut self) -> &mut DragState;

    #[allow(clippy::too_many_arguments)]
    fn transfer_stack_in_slot(
        &mut self,
        inv: &mut PlayerInventory,
        index: usize,
        creative: bool,
        items: &ItemRegistry,
        recipes: &CraftingManager,
        ctx: &CraftingContext<'_>,
        dropped: &mut Vec<(ItemStack, bool)>,
    ) -> Option<ItemStack>;

    fn stack<'a>(&'a self, inv: &'a PlayerInventory, slot: usize) -> Option<&'a ItemStack> {
        match self.map_slot(slot)? {
            PlayerSlot::CraftResult => self.craft_result(),
            PlayerSlot::CraftMatrix(i) => self.craft_matrix()?.get(i),
            PlayerSlot::Inventory(i) => inv.get(i),
            PlayerSlot::Chest(i) => self.chest_get(i),
        }
    }

    fn on_craft_matrix_changed(
        &mut self,
        items: &ItemRegistry,
        recipes: &CraftingManager,
        ctx: &CraftingContext<'_>,
    ) {
        let result = self
            .craft_matrix()
            .and_then(|grid| recipes.find_matching_recipe(grid, items, ctx));
        if let Some(res) = self.craft_result_mut() {
            *res = result;
        }
    }

    fn put(
        &mut self,
        inv: &mut PlayerInventory,
        slot: usize,
        stack: Option<ItemStack>,
        items: &ItemRegistry,
        recipes: &CraftingManager,
        ctx: &CraftingContext<'_>,
    ) -> bool {
        match self.map_slot(slot) {
            Some(PlayerSlot::CraftResult) => {
                if let Some(res) = self.craft_result_mut() {
                    *res = stack;
                }
                true
            }
            Some(PlayerSlot::CraftMatrix(i)) => {
                if let Some(grid) = self.craft_matrix_mut() {
                    grid.set(i, stack);
                }
                self.on_craft_matrix_changed(items, recipes, ctx);
                true
            }
            Some(PlayerSlot::Inventory(i)) => {
                inv.set(i, stack);
                true
            }
            Some(PlayerSlot::Chest(i)) => {
                self.chest_set(i, stack);
                true
            }
            None => false,
        }
    }

    fn contents(&self, inv: &PlayerInventory) -> Vec<Option<ItemStack>> {
        (0..self.slot_count())
            .map(|s| self.stack(inv, s).cloned())
            .collect()
    }

    fn detect_changes(&mut self, inv: &PlayerInventory) -> Vec<(i16, Option<ItemStack>)> {
        let mut changed = Vec::new();
        let len = self.sent_mut().len();
        for slot in 0..len {
            let current = self.stack(inv, slot).cloned();
            if self.sent_mut()[slot] != current {
                self.sent_mut()[slot] = current.clone();
                if !self.is_craft_result(slot) {
                    changed.push((slot as i16, current));
                }
            }
        }
        changed
    }

    fn sync_sent(&mut self, inv: &PlayerInventory) {
        let len = self.sent_mut().len();
        for slot in 0..len {
            self.sent_mut()[slot] = self.stack(inv, slot).cloned();
        }
    }

    fn on_container_closed(&mut self, inv: &mut PlayerInventory) -> Vec<ItemStack> {
        let mut dropped = Vec::new();
        if let Some(cursor) = inv.cursor.take() {
            dropped.push(cursor);
        }
        if let Some(grid) = self.craft_matrix_mut() {
            let grid_len = grid.len();
            for i in 0..grid_len {
                if let Some(stack) = grid.take(i) {
                    dropped.push(stack);
                }
            }
        }
        if let Some(res) = self.craft_result_mut() {
            *res = None;
        }
        dropped
    }

    fn decr_slot(
        &mut self,
        inv: &mut PlayerInventory,
        slot: usize,
        count: i32,
        items: &ItemRegistry,
        recipes: &CraftingManager,
        ctx: &CraftingContext<'_>,
    ) -> Option<ItemStack> {
        match self.map_slot(slot)? {
            PlayerSlot::CraftResult => self.craft_result_mut().and_then(Option::take),
            PlayerSlot::CraftMatrix(i) => {
                let taken = self.craft_matrix_mut()?.decr_stack_size(i, count);
                if taken.is_some() {
                    self.on_craft_matrix_changed(items, recipes, ctx);
                }
                taken
            }
            PlayerSlot::Inventory(i) => inv.decr_stack_size(i, count),
            PlayerSlot::Chest(i) => self.chest_decr(i, count),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn on_pickup_from_slot(
        &mut self,
        inv: &mut PlayerInventory,
        slot: usize,
        creative: bool,
        items: &ItemRegistry,
        recipes: &CraftingManager,
        ctx: &CraftingContext<'_>,
        dropped: &mut Vec<(ItemStack, bool)>,
    ) {
        if !self.is_craft_result(slot) {
            return;
        }
        let Some(grid_len) = self.craft_matrix().map(CraftingGrid::len) else {
            return;
        };
        for i in 0..grid_len {
            let Some(ingredient) = self.craft_matrix().and_then(|g| g.get(i)).cloned() else {
                continue;
            };
            if let Some(g) = self.craft_matrix_mut() {
                let _ = g.decr_stack_size(i, 1);
            }
            self.on_craft_matrix_changed(items, recipes, ctx);
            if let Some(container_id) = items
                .get(i32::from(ingredient.item))
                .and_then(|def| def.container_item)
            {
                let mut container_stack = ItemStack::new(container_id, 1, 0);
                if !inv.add_item_stack(&mut container_stack, items, creative) {
                    if self.craft_matrix().and_then(|g| g.get(i)).is_none() {
                        if let Some(g) = self.craft_matrix_mut() {
                            g.set(i, Some(container_stack));
                        }
                        self.on_craft_matrix_changed(items, recipes, ctx);
                    } else {
                        dropped.push((container_stack, false));
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn merge_item_stack(
        &mut self,
        inv: &mut PlayerInventory,
        stack: &mut ItemStack,
        start: usize,
        end: usize,
        reverse: bool,
        items: &ItemRegistry,
        recipes: &CraftingManager,
        ctx: &CraftingContext<'_>,
    ) -> bool {
        let mut changed = false;
        if stack.is_stackable(items) {
            let mut idx: isize = if reverse {
                end as isize - 1
            } else {
                start as isize
            };
            while stack.size > 0
                && ((!reverse && (idx as usize) < end) || (reverse && idx >= start as isize))
            {
                let slot = idx as usize;
                if let Some(mut existing) = self.stack(inv, slot).cloned()
                    && existing.item == stack.item
                    && (!stack.has_subtypes(items) || stack.damage() == existing.damage())
                    && stack.tags_equal(&existing)
                {
                    let combined = existing.size + stack.size;
                    let max = stack.max_stack_size(items);
                    if combined <= max {
                        stack.size = 0;
                        existing.size = combined;
                        self.put(inv, slot, Some(existing), items, recipes, ctx);
                        changed = true;
                    } else if existing.size < max {
                        stack.size -= max - existing.size;
                        existing.size = max;
                        self.put(inv, slot, Some(existing), items, recipes, ctx);
                        changed = true;
                    }
                }
                idx += if reverse { -1 } else { 1 };
            }
        }
        if stack.size > 0 {
            let mut idx: isize = if reverse {
                end as isize - 1
            } else {
                start as isize
            };
            while (!reverse && (idx as usize) < end) || (reverse && idx >= start as isize) {
                let slot = idx as usize;
                if self.stack(inv, slot).is_none() {
                    let copy = stack.clone();
                    self.put(inv, slot, Some(copy), items, recipes, ctx);
                    stack.size = 0;
                    changed = true;
                    break;
                }
                idx += if reverse { -1 } else { 1 };
            }
        }
        changed
    }

    #[allow(clippy::too_many_arguments)]
    fn slot_click(
        &mut self,
        inv: &mut PlayerInventory,
        slot_id: i32,
        clicked_button: i32,
        mode: i32,
        creative: bool,
        items: &ItemRegistry,
        recipes: &CraftingManager,
        ctx: &CraftingContext<'_>,
    ) -> SlotClickResult {
        let mut dropped = Vec::new();
        let clicked_item = self.slot_click_inner(
            inv,
            slot_id,
            clicked_button,
            mode,
            creative,
            items,
            recipes,
            ctx,
            &mut dropped,
        );
        let xp_orbs = self.take_xp_orbs();
        SlotClickResult {
            clicked_item,
            dropped,
            xp_orbs,
        }
    }

    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn slot_click_inner(
        &mut self,
        inv: &mut PlayerInventory,
        slot_id: i32,
        clicked_button: i32,
        mode: i32,
        creative: bool,
        items: &ItemRegistry,
        recipes: &CraftingManager,
        ctx: &CraftingContext<'_>,
        dropped: &mut Vec<(ItemStack, bool)>,
    ) -> Option<ItemStack> {
        let mut clicked_item = None;
        let slot_count = self.slot_count();

        if mode == 5 {
            let prev_event = self.drag_mut().event;
            self.drag_mut().event = clicked_button & 3;
            let event = self.drag_mut().event;
            if ((prev_event != 1 || event != 2) && prev_event != event) || inv.cursor.is_none() {
                self.drag_mut().reset();
            } else if event == 0 {
                let drag_mode = (clicked_button >> 2) & 3;
                self.drag_mut().mode = drag_mode;
                if drag_mode == 0 || drag_mode == 1 {
                    self.drag_mut().event = 1;
                    self.drag_mut().slots.clear();
                } else {
                    self.drag_mut().reset();
                }
            } else if event == 1 {
                if let Ok(slot) = usize::try_from(slot_id)
                    && slot < slot_count
                    && let Some(cursor) = &inv.cursor
                    && can_add_item_to_slot(self.stack(inv, slot), cursor)
                    && self.is_item_valid(slot, cursor, items)
                    && cursor.size > self.drag_mut().slots.len() as i32
                    && !self.drag_mut().slots.contains(&slot)
                {
                    self.drag_mut().slots.push(slot);
                }
            } else if event == 2 {
                if !self.drag_mut().slots.is_empty()
                    && let Some(cursor) = inv.cursor.clone()
                {
                    let mut remaining = cursor.size;
                    let n_slots = self.drag_mut().slots.len() as i32;
                    let drag_mode = self.drag_mut().mode;
                    let drag_slots = self.drag_mut().slots.clone();
                    for slot in drag_slots {
                        if can_add_item_to_slot(self.stack(inv, slot), &cursor)
                            && self.is_item_valid(slot, &cursor, items)
                            && cursor.size >= n_slots
                        {
                            let mut placed = cursor.clone();
                            let existing = self.stack(inv, slot).map_or(0, |s| s.size);
                            match drag_mode {
                                0 => {
                                    placed.size =
                                        (placed.size as f32 / n_slots as f32).floor() as i32;
                                }
                                1 => placed.size = 1,
                                _ => {}
                            }
                            placed.size += existing;
                            let max_item = placed.max_stack_size(items);
                            if placed.size > max_item {
                                placed.size = max_item;
                            }
                            let max_slot = self.slot_stack_limit(slot);
                            if placed.size > max_slot {
                                placed.size = max_slot;
                            }
                            remaining -= placed.size - existing;
                            self.put(inv, slot, Some(placed), items, recipes, ctx);
                        }
                    }
                    let mut updated = cursor;
                    updated.size = remaining;
                    inv.cursor = if updated.size <= 0 {
                        None
                    } else {
                        Some(updated)
                    };
                }
                self.drag_mut().reset();
            } else {
                self.drag_mut().reset();
            }
            return None;
        }

        if self.drag_mut().event != 0 {
            self.drag_mut().reset();
            return None;
        }

        if (mode == 0 || mode == 1) && (clicked_button == 0 || clicked_button == 1) {
            if slot_id == -999 {
                if let Some(cursor) = &mut inv.cursor {
                    if clicked_button == 0 {
                        if let Some(c) = inv.cursor.take() {
                            dropped.push((c, true));
                        }
                    } else {
                        let part = cursor.split(1);
                        dropped.push((part, true));
                        if cursor.size == 0 {
                            inv.cursor = None;
                        }
                    }
                }
                return None;
            }
            let Ok(slot) = usize::try_from(slot_id) else {
                return None;
            };
            if slot >= slot_count {
                return None;
            }
            if mode == 1 {
                if !self.can_take_stack(slot, creative) {
                    return None;
                }
                if let Some(transferred) =
                    self.transfer_stack_in_slot(inv, slot, creative, items, recipes, ctx, dropped)
                {
                    let item_id = transferred.item;
                    clicked_item = Some(transferred);
                    if self.stack(inv, slot).is_some_and(|s| s.item == item_id) {
                        let _ = self.slot_click_inner(
                            inv,
                            slot_id,
                            clicked_button,
                            1,
                            creative,
                            items,
                            recipes,
                            ctx,
                            dropped,
                        );
                    }
                }
            } else {
                let slot_stack = self.stack(inv, slot).cloned();
                let cursor_stack = inv.cursor.clone();
                if let Some(s) = &slot_stack {
                    clicked_item = Some(s.clone());
                }
                match (slot_stack, cursor_stack) {
                    (None, Some(mut cursor)) => {
                        if self.is_item_valid(slot, &cursor, items) {
                            let amount = if clicked_button == 0 { cursor.size } else { 1 }
                                .min(self.slot_stack_limit(slot));
                            if cursor.size >= amount {
                                let taken = cursor.split(amount);
                                self.put(inv, slot, Some(taken), items, recipes, ctx);
                            }
                            inv.cursor = if cursor.size == 0 { None } else { Some(cursor) };
                        }
                    }
                    (Some(slot_s), None) => {
                        if !self.can_take_stack(slot, creative) {
                            return None;
                        }
                        let amount = if clicked_button == 0 {
                            slot_s.size
                        } else {
                            (slot_s.size + 1) / 2
                        };
                        let taken = self.decr_slot(inv, slot, amount, items, recipes, ctx);
                        inv.cursor = taken;
                        if self.stack(inv, slot).is_some_and(|s| s.size == 0) {
                            self.put(inv, slot, None, items, recipes, ctx);
                        }
                        self.on_pickup_from_slot(inv, slot, creative, items, recipes, ctx, dropped);
                    }
                    (Some(mut slot_s), Some(mut cursor)) => {
                        if self.is_item_valid(slot, &cursor, items) {
                            if slot_s.item == cursor.item
                                && slot_s.damage() == cursor.damage()
                                && slot_s.tags_equal(&cursor)
                            {
                                let amount = if clicked_button == 0 { cursor.size } else { 1 }
                                    .min(self.slot_stack_limit(slot) - slot_s.size)
                                    .min(cursor.max_stack_size(items) - slot_s.size);
                                let _ = cursor.split(amount);
                                inv.cursor = if cursor.size == 0 { None } else { Some(cursor) };
                                slot_s.size += amount;
                                self.put(inv, slot, Some(slot_s), items, recipes, ctx);
                            } else if cursor.size <= self.slot_stack_limit(slot) {
                                self.put(inv, slot, Some(cursor), items, recipes, ctx);
                                inv.cursor = Some(slot_s);
                            }
                        } else if self.can_take_stack(slot, creative)
                            && slot_s.item == cursor.item
                            && cursor.max_stack_size(items) > 1
                            && (!slot_s.has_subtypes(items) || slot_s.damage() == cursor.damage())
                            && slot_s.tags_equal(&cursor)
                        {
                            let amount = slot_s.size;
                            if amount > 0 && amount + cursor.size <= cursor.max_stack_size(items) {
                                cursor.size += amount;
                                inv.cursor = Some(cursor);
                                let taken = self.decr_slot(inv, slot, amount, items, recipes, ctx);
                                if taken.is_some_and(|t| t.size == 0)
                                    || self.stack(inv, slot).is_some_and(|s| s.size == 0)
                                {
                                    self.put(inv, slot, None, items, recipes, ctx);
                                }
                                self.on_pickup_from_slot(
                                    inv, slot, creative, items, recipes, ctx, dropped,
                                );
                            }
                        }
                    }
                    (None, None) => {}
                }
            }
        } else if mode == 2
            && (0..HOTBAR_SIZE as i32).contains(&clicked_button)
            && let Ok(slot) = usize::try_from(slot_id)
            && slot < slot_count
        {
            let hotbar_idx = clicked_button as usize;
            let hotbar_stack = inv.get(hotbar_idx).cloned();
            let valid_direct = hotbar_stack.as_ref().is_none_or(|hs| {
                self.is_inventory_slot(slot) && self.is_item_valid(slot, hs, items)
            });
            let mut empty_idx = None;
            let can_move = if valid_direct {
                true
            } else {
                empty_idx = inv.first_empty_stack();
                empty_idx.is_some()
            };

            if let Some(slot_s) = self.stack(inv, slot).cloned() {
                if can_move && self.can_take_stack(slot, creative) {
                    inv.set(hotbar_idx, Some(slot_s.clone()));
                    if (!self.is_inventory_slot(slot)
                        || !hotbar_stack
                            .as_ref()
                            .is_none_or(|hs| self.is_item_valid(slot, hs, items)))
                        && let Some(mut hs) = hotbar_stack
                    {
                        if empty_idx.is_some() {
                            inv.add_item_stack(&mut hs, items, creative);
                            let _ = self.decr_slot(inv, slot, slot_s.size, items, recipes, ctx);
                            self.put(inv, slot, None, items, recipes, ctx);
                            self.on_pickup_from_slot(
                                inv, slot, creative, items, recipes, ctx, dropped,
                            );
                        }
                    } else {
                        let _ = self.decr_slot(inv, slot, slot_s.size, items, recipes, ctx);
                        self.put(inv, slot, hotbar_stack, items, recipes, ctx);
                        self.on_pickup_from_slot(inv, slot, creative, items, recipes, ctx, dropped);
                    }
                }
            } else if let Some(hs) = hotbar_stack
                && self.is_item_valid(slot, &hs, items)
            {
                inv.set(hotbar_idx, None);
                self.put(inv, slot, Some(hs), items, recipes, ctx);
            }
        } else if mode == 3
            && creative
            && inv.cursor.is_none()
            && let Ok(slot) = usize::try_from(slot_id)
            && slot < slot_count
        {
            if let Some(s) = self.stack(inv, slot) {
                let mut copy = s.clone();
                copy.size = copy.max_stack_size(items);
                inv.cursor = Some(copy);
            }
        } else if mode == 4
            && inv.cursor.is_none()
            && let Ok(slot) = usize::try_from(slot_id)
            && slot < slot_count
        {
            if let Some(s) = self.stack(inv, slot) {
                if !self.can_take_stack(slot, creative) {
                    return None;
                }
                let amount = if clicked_button == 0 { 1 } else { s.size };
                if let Some(taken) = self.decr_slot(inv, slot, amount, items, recipes, ctx) {
                    self.on_pickup_from_slot(inv, slot, creative, items, recipes, ctx, dropped);
                    dropped.push((taken, true));
                }
            }
        } else if mode == 6
            && let Ok(slot) = usize::try_from(slot_id)
            && slot < slot_count
            && let Some(mut cursor) = inv.cursor.clone()
            && self.stack(inv, slot).is_none()
        {
            let reverse = clicked_button != 0;
            let max_stack = cursor.max_stack_size(items);
            for pass in 0..2 {
                let mut i: isize = if reverse { slot_count as isize - 1 } else { 0 };
                while i >= 0 && (i as usize) < slot_count && cursor.size < max_stack {
                    let s_idx = i as usize;
                    if !self.is_craft_result(s_idx)
                        && let Some(s) = self.stack(inv, s_idx).cloned()
                        && can_add_item_to_slot(Some(&s), &cursor)
                        && (pass != 0 || s.size != s.max_stack_size(items))
                    {
                        let take = (max_stack - cursor.size).min(s.size);
                        if let Some(taken) = self.decr_slot(inv, s_idx, take, items, recipes, ctx) {
                            cursor.size += take;
                            if taken.size <= 0 {
                                self.put(inv, s_idx, None, items, recipes, ctx);
                            }
                            self.on_pickup_from_slot(
                                inv, s_idx, creative, items, recipes, ctx, dropped,
                            );
                        }
                    }
                    i += if reverse { -1 } else { 1 };
                }
            }
            inv.cursor = Some(cursor);
        }

        clicked_item
    }
}

impl CraftingWindowOps for PlayerWindow {
    fn slot_count(&self) -> usize {
        PLAYER_WINDOW_SLOTS
    }
    fn map_slot(&self, slot: usize) -> Option<PlayerSlot> {
        player_window_slot(slot)
    }
    fn is_item_valid(&self, slot: usize, stack: &ItemStack, items: &ItemRegistry) -> bool {
        Self::is_item_valid(slot, stack, items)
    }
    fn slot_stack_limit(&self, slot: usize) -> i32 {
        Self::slot_stack_limit(slot)
    }
    fn is_inventory_slot(&self, slot: usize) -> bool {
        (5..PLAYER_WINDOW_SLOTS).contains(&slot)
    }
    fn craft_matrix(&self) -> Option<&CraftingGrid> {
        Some(&self.craft_matrix)
    }
    fn craft_matrix_mut(&mut self) -> Option<&mut CraftingGrid> {
        Some(&mut self.craft_matrix)
    }
    fn craft_result(&self) -> Option<&ItemStack> {
        self.craft_result.as_ref()
    }
    fn craft_result_mut(&mut self) -> Option<&mut Option<ItemStack>> {
        Some(&mut self.craft_result)
    }
    fn sent_mut(&mut self) -> &mut Vec<Option<ItemStack>> {
        &mut self.sent
    }
    fn drag_mut(&mut self) -> &mut DragState {
        &mut self.drag
    }
    fn transfer_stack_in_slot(
        &mut self,
        inv: &mut PlayerInventory,
        index: usize,
        creative: bool,
        items: &ItemRegistry,
        recipes: &CraftingManager,
        ctx: &CraftingContext<'_>,
        dropped: &mut Vec<(ItemStack, bool)>,
    ) -> Option<ItemStack> {
        let mut stack = self.stack(inv, index)?.clone();
        let orig = stack.clone();

        if index == 0 {
            if !self.merge_item_stack(inv, &mut stack, 9, 45, true, items, recipes, ctx) {
                return None;
            }
        } else if (1..5).contains(&index) || (5..9).contains(&index) {
            if !self.merge_item_stack(inv, &mut stack, 9, 45, false, items, recipes, ctx) {
                return None;
            }
        } else if let Some(armor_type) = items
            .get(i32::from(orig.item))
            .and_then(|def| def.armor_type)
            && self.stack(inv, 5 + usize::from(armor_type)).is_none()
        {
            let target = 5 + usize::from(armor_type);
            if !self.merge_item_stack(
                inv,
                &mut stack,
                target,
                target + 1,
                false,
                items,
                recipes,
                ctx,
            ) {
                return None;
            }
        } else if (9..36).contains(&index) {
            if !self.merge_item_stack(inv, &mut stack, 36, 45, false, items, recipes, ctx) {
                return None;
            }
        } else if (36..45).contains(&index) {
            if !self.merge_item_stack(inv, &mut stack, 9, 36, false, items, recipes, ctx) {
                return None;
            }
        } else if !self.merge_item_stack(inv, &mut stack, 9, 45, false, items, recipes, ctx) {
            return None;
        }

        if stack.size == 0 {
            self.put(inv, index, None, items, recipes, ctx);
        } else {
            self.put(inv, index, Some(stack.clone()), items, recipes, ctx);
        }

        if stack.size == orig.size {
            return None;
        }

        self.on_pickup_from_slot(inv, index, creative, items, recipes, ctx, dropped);
        Some(orig)
    }
}

impl CraftingWindowOps for WorkbenchWindow {
    fn slot_count(&self) -> usize {
        WORKBENCH_WINDOW_SLOTS
    }
    fn map_slot(&self, slot: usize) -> Option<PlayerSlot> {
        workbench_window_slot(slot)
    }
    fn is_item_valid(&self, slot: usize, _stack: &ItemStack, _items: &ItemRegistry) -> bool {
        (1..WORKBENCH_WINDOW_SLOTS).contains(&slot)
    }
    fn slot_stack_limit(&self, _slot: usize) -> i32 {
        STACK_LIMIT
    }
    fn is_inventory_slot(&self, slot: usize) -> bool {
        (10..WORKBENCH_WINDOW_SLOTS).contains(&slot)
    }
    fn craft_matrix(&self) -> Option<&CraftingGrid> {
        Some(&self.craft_matrix)
    }
    fn craft_matrix_mut(&mut self) -> Option<&mut CraftingGrid> {
        Some(&mut self.craft_matrix)
    }
    fn craft_result(&self) -> Option<&ItemStack> {
        self.craft_result.as_ref()
    }
    fn craft_result_mut(&mut self) -> Option<&mut Option<ItemStack>> {
        Some(&mut self.craft_result)
    }
    fn sent_mut(&mut self) -> &mut Vec<Option<ItemStack>> {
        &mut self.sent
    }
    fn drag_mut(&mut self) -> &mut DragState {
        &mut self.drag
    }
    fn transfer_stack_in_slot(
        &mut self,
        inv: &mut PlayerInventory,
        index: usize,
        creative: bool,
        items: &ItemRegistry,
        recipes: &CraftingManager,
        ctx: &CraftingContext<'_>,
        dropped: &mut Vec<(ItemStack, bool)>,
    ) -> Option<ItemStack> {
        let mut stack = self.stack(inv, index)?.clone();
        let orig = stack.clone();

        if index == 0 {
            if !self.merge_item_stack(inv, &mut stack, 10, 46, true, items, recipes, ctx) {
                return None;
            }
        } else if (10..37).contains(&index) {
            if !self.merge_item_stack(inv, &mut stack, 37, 46, false, items, recipes, ctx) {
                return None;
            }
        } else if (37..46).contains(&index) {
            if !self.merge_item_stack(inv, &mut stack, 10, 37, false, items, recipes, ctx) {
                return None;
            }
        } else if !self.merge_item_stack(inv, &mut stack, 10, 46, false, items, recipes, ctx) {
            return None;
        }

        if stack.size == 0 {
            self.put(inv, index, None, items, recipes, ctx);
        } else {
            self.put(inv, index, Some(stack.clone()), items, recipes, ctx);
        }

        if stack.size == orig.size {
            return None;
        }

        self.on_pickup_from_slot(inv, index, creative, items, recipes, ctx, dropped);
        Some(orig)
    }
}

/// Number of slots of an `InventoryEnderChest`.
pub const ENDER_CHEST_SLOTS: usize = 27;

/// `InventoryEnderChest`: a player's own 27 slots, shown by every ender
/// chest (`InventoryBasic("container.enderchest", false, 27)`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EnderInventory {
    /// `inventoryContents`.
    pub slots: [Option<ItemStack>; ENDER_CHEST_SLOTS],
    /// `associatedChest`: the ender chest tile entity it was opened from
    /// (position and identity), cleared by `closeChest`.
    pub associated: Option<((i32, i32, i32), u64)>,
}

impl EnderInventory {
    /// `getInventoryName()`.
    pub const NAME: &'static str = "container.enderchest";

    /// `setInventorySlotContents`: a stack over the limit (64) is cut down.
    pub fn set(&mut self, index: usize, stack: Option<ItemStack>) {
        if let Some(slot) = self.slots.get_mut(index) {
            *slot = stack.map(|mut s| {
                s.size = s.size.min(STACK_LIMIT);
                s
            });
        }
    }

    /// `loadInventoryFromNBT(list)`: every slot cleared, then each entry
    /// put at `Slot & 255` when that is a slot (an unknown item empties it).
    pub fn read_nbt(&mut self, list: &NbtList, items: &ItemRegistry) {
        for i in 0..ENDER_CHEST_SLOTS {
            self.set(i, None);
        }
        for i in 0..list.len() {
            let entry = list.get_compound_at(i);
            let slot = usize::from(entry.get_byte("Slot") as u8);
            if slot < ENDER_CHEST_SLOTS {
                self.set(slot, ItemStack::read_nbt(entry, items));
            }
        }
    }

    /// `saveInventoryToNBT()`: the stacks in slot order with their `Slot`.
    #[must_use]
    pub fn write_nbt(&self) -> NbtList {
        let mut list = NbtList::new();
        for (slot, stack) in self.slots.iter().enumerate() {
            if let Some(stack) = stack {
                let mut c = NbtCompound::new();
                c.set_byte("Slot", slot as i8);
                stack.write_nbt(&mut c);
                list.push(Tag::Compound(c));
            }
        }
        list
    }

    /// `EntityPlayer.readEntityFromNBT`: `EnderItems` when it is a list.
    pub fn read_player_nbt(&mut self, player: &NbtCompound, items: &ItemRegistry) {
        if player.has_key_of_type("EnderItems", tag_id::LIST) {
            self.read_nbt(player.get_list("EnderItems", tag_id::COMPOUND), items);
        }
    }

    /// `EntityPlayer.writeEntityToNBT`: `EnderItems`.
    pub fn write_player_nbt(&self, player: &mut NbtCompound) {
        player.insert("EnderItems", Tag::List(self.write_nbt()));
    }
}

/// Read-only view of a single or double chest's 27 or 54 slots.
#[derive(Debug)]
pub enum ChestInv<'a> {
    /// Single chest (27 slots).
    Single(&'a [Option<ItemStack>; 27]),
    /// Double chest (54 slots: `upper` then `lower`).
    Double(&'a [Option<ItemStack>; 27], &'a [Option<ItemStack>; 27]),
}

impl ChestInv<'_> {
    fn get(&self, index: usize) -> Option<&ItemStack> {
        match self {
            Self::Single(a) => a.get(index).and_then(Option::as_ref),
            Self::Double(a, b) => {
                if index < 27 {
                    a[index].as_ref()
                } else {
                    b.get(index - 27).and_then(Option::as_ref)
                }
            }
        }
    }
}

/// Mutable view of a single or double chest's 27 or 54 slots.
#[derive(Debug)]
pub enum ChestInvMut<'a> {
    /// Single chest (27 slots).
    Single(&'a mut [Option<ItemStack>; 27]),
    /// Double chest (54 slots: `upper` then `lower`).
    Double(
        &'a mut [Option<ItemStack>; 27],
        &'a mut [Option<ItemStack>; 27],
    ),
}

impl ChestInvMut<'_> {
    fn slot_mut(&mut self, index: usize) -> Option<&mut Option<ItemStack>> {
        match self {
            Self::Single(a) => a.get_mut(index),
            Self::Double(a, b) => {
                if index < 27 {
                    a.get_mut(index)
                } else {
                    b.get_mut(index - 27)
                }
            }
        }
    }

    fn set(&mut self, index: usize, stack: Option<ItemStack>) {
        if let Some(slot) = self.slot_mut(index) {
            *slot = stack;
        }
    }

    fn decr(&mut self, index: usize, count: i32) -> Option<ItemStack> {
        let slot = self.slot_mut(index)?;
        let existing = slot.as_mut()?;
        if existing.size <= count {
            slot.take()
        } else {
            let taken = existing.split(count);
            if existing.size == 0 {
                *slot = None;
            }
            Some(taken)
        }
    }
}

/// `ContainerChest`: 27-slot single or 54-slot double chest window.
#[derive(Debug, Clone, PartialEq)]
pub struct ChestWindow {
    /// Upper (or only) chest coordinates.
    pub upper: (i32, i32, i32),
    /// Lower chest coordinates if a double chest.
    pub lower: Option<(i32, i32, i32)>,
    /// Last stacks sent to the player (`inventoryItemStacks`).
    sent: Vec<Option<ItemStack>>,
    /// Drag state for mode 5.
    drag: DragState,
    /// `Container.getCanCraft(player)`.
    pub can_craft: bool,
}

impl ChestWindow {
    /// Creates a new `ContainerChest` for `upper` and optional `lower`.
    #[must_use]
    pub fn new(upper: (i32, i32, i32), lower: Option<(i32, i32, i32)>) -> Self {
        let chest_slots = if lower.is_some() { 54 } else { 27 };
        Self {
            upper,
            lower,
            sent: vec![None; chest_slots + 36],
            drag: DragState::default(),
            can_craft: true,
        }
    }

    /// Number of chest slots (`27` or `54`).
    #[must_use]
    pub fn chest_slots(&self) -> usize {
        if self.lower.is_some() { 54 } else { 27 }
    }

    /// `ContainerChest.canInteractWith`: each chest half is still present
    /// and within 8 blocks of the player (`distSq <= 64.0`).
    #[must_use]
    pub fn can_interact_with(
        &self,
        upper_exists: bool,
        lower_exists: bool,
        player_pos: (f64, f64, f64),
    ) -> bool {
        let within = |pos: (i32, i32, i32)| {
            let dx = player_pos.0 - (f64::from(pos.0) + 0.5);
            let dy = player_pos.1 - (f64::from(pos.1) + 0.5);
            let dz = player_pos.2 - (f64::from(pos.2) + 0.5);
            dx * dx + dy * dy + dz * dz <= 64.0
        };
        if !upper_exists || !within(self.upper) {
            return false;
        }
        if let Some(l) = self.lower
            && (!lower_exists || !within(l))
        {
            return false;
        }
        true
    }

    /// `getInventory()`: every slot, in window order.
    #[must_use]
    pub fn contents(&self, inv: &PlayerInventory, chest: ChestInv<'_>) -> Vec<Option<ItemStack>> {
        let chest_slots = self.chest_slots();
        let total = chest_slots + 36;
        (0..total)
            .map(|slot| match chest_window_slot(chest_slots, slot)? {
                PlayerSlot::Chest(i) => chest.get(i).cloned(),
                PlayerSlot::Inventory(i) => inv.get(i).cloned(),
                PlayerSlot::CraftResult | PlayerSlot::CraftMatrix(_) => None,
            })
            .collect()
    }

    /// `detectAndSendChanges`.
    pub fn detect_changes(
        &mut self,
        inv: &PlayerInventory,
        chest: ChestInv<'_>,
    ) -> Vec<(i16, Option<ItemStack>)> {
        let chest_slots = self.chest_slots();
        let mut changed = Vec::new();
        for slot in 0..self.sent.len() {
            let current = match chest_window_slot(chest_slots, slot) {
                Some(PlayerSlot::Chest(i)) => chest.get(i).cloned(),
                Some(PlayerSlot::Inventory(i)) => inv.get(i).cloned(),
                _ => None,
            };
            if self.sent[slot] != current {
                self.sent[slot] = current.clone();
                changed.push((slot as i16, current));
            }
        }
        changed
    }

    /// Updates `sent` without emitting `S2F` packets.
    pub fn sync_sent(&mut self, inv: &PlayerInventory, chest: ChestInv<'_>) {
        let chest_slots = self.chest_slots();
        for slot in 0..self.sent.len() {
            self.sent[slot] = match chest_window_slot(chest_slots, slot) {
                Some(PlayerSlot::Chest(i)) => chest.get(i).cloned(),
                Some(PlayerSlot::Inventory(i)) => inv.get(i).cloned(),
                _ => None,
            };
        }
    }

    /// `Container.slotClick(slotId, clickedButton, mode, player)`.
    #[allow(clippy::too_many_arguments)]
    pub fn slot_click(
        &mut self,
        inv: &mut PlayerInventory,
        chest: ChestInvMut<'_>,
        slot_id: i32,
        clicked_button: i32,
        mode: i32,
        creative: bool,
        items: &ItemRegistry,
    ) -> SlotClickResult {
        let recipes = CraftingManager::default();
        let ctx = CraftingContext::default();
        let mut container = ChestContainer {
            window: self,
            chest,
        };
        container.slot_click(
            inv,
            slot_id,
            clicked_button,
            mode,
            creative,
            items,
            &recipes,
            &ctx,
        )
    }

    /// `ContainerChest.onContainerClosed`: drops the cursor stack (the caller
    /// also closes the chest tile entity in the world).
    pub fn on_container_closed(&mut self, inv: &mut PlayerInventory) -> Vec<ItemStack> {
        let mut dropped = Vec::new();
        if let Some(cursor) = inv.cursor.take() {
            dropped.push(cursor);
        }
        dropped
    }
}

struct ChestContainer<'a, 'b> {
    window: &'a mut ChestWindow,
    chest: ChestInvMut<'b>,
}

impl CraftingWindowOps for ChestContainer<'_, '_> {
    fn slot_count(&self) -> usize {
        self.window.chest_slots() + 36
    }
    fn map_slot(&self, slot: usize) -> Option<PlayerSlot> {
        chest_window_slot(self.window.chest_slots(), slot)
    }
    fn is_item_valid(&self, _slot: usize, _stack: &ItemStack, _items: &ItemRegistry) -> bool {
        true
    }
    fn slot_stack_limit(&self, _slot: usize) -> i32 {
        STACK_LIMIT
    }
    fn is_inventory_slot(&self, slot: usize) -> bool {
        (self.window.chest_slots()..self.slot_count()).contains(&slot)
    }
    fn has_craft_result(&self) -> bool {
        false
    }
    fn chest_get(&self, index: usize) -> Option<&ItemStack> {
        match &self.chest {
            ChestInvMut::Single(a) => a.get(index).and_then(Option::as_ref),
            ChestInvMut::Double(a, b) => {
                if index < 27 {
                    a[index].as_ref()
                } else {
                    b.get(index - 27).and_then(Option::as_ref)
                }
            }
        }
    }
    fn chest_set(&mut self, index: usize, stack: Option<ItemStack>) {
        self.chest.set(index, stack);
    }
    fn chest_decr(&mut self, index: usize, count: i32) -> Option<ItemStack> {
        self.chest.decr(index, count)
    }
    fn craft_matrix(&self) -> Option<&CraftingGrid> {
        None
    }
    fn craft_matrix_mut(&mut self) -> Option<&mut CraftingGrid> {
        None
    }
    fn craft_result(&self) -> Option<&ItemStack> {
        None
    }
    fn craft_result_mut(&mut self) -> Option<&mut Option<ItemStack>> {
        None
    }
    fn sent_mut(&mut self) -> &mut Vec<Option<ItemStack>> {
        &mut self.window.sent
    }
    fn drag_mut(&mut self) -> &mut DragState {
        &mut self.window.drag
    }
    fn transfer_stack_in_slot(
        &mut self,
        inv: &mut PlayerInventory,
        index: usize,
        creative: bool,
        items: &ItemRegistry,
        recipes: &CraftingManager,
        ctx: &CraftingContext<'_>,
        dropped: &mut Vec<(ItemStack, bool)>,
    ) -> Option<ItemStack> {
        let mut stack = self.stack(inv, index)?.clone();
        let orig = stack.clone();
        let chest_slots = self.window.chest_slots();
        let total = self.slot_count();

        if index < chest_slots {
            if !self.merge_item_stack(
                inv,
                &mut stack,
                chest_slots,
                total,
                true,
                items,
                recipes,
                ctx,
            ) {
                return None;
            }
        } else if !self.merge_item_stack(
            inv,
            &mut stack,
            0,
            chest_slots,
            false,
            items,
            recipes,
            ctx,
        ) {
            return None;
        }

        if stack.size == 0 {
            self.put(inv, index, None, items, recipes, ctx);
        } else {
            self.put(inv, index, Some(stack.clone()), items, recipes, ctx);
        }

        if stack.size == orig.size {
            return None;
        }

        self.on_pickup_from_slot(inv, index, creative, items, recipes, ctx, dropped);
        Some(orig)
    }
}

/// Window slots of a `ContainerDispenser`.
pub const DISPENSER_WINDOW_SLOTS: usize = 45;

/// `ContainerDispenser` slot layout: `0..=8` the dispenser, `9..=35` main
/// `9..=35`, `36..=44` hotbar `0..=8`.
#[must_use]
pub fn dispenser_window_slot(slot: usize) -> Option<PlayerSlot> {
    Some(match slot {
        0..=8 => PlayerSlot::Chest(slot),
        9..=35 => PlayerSlot::Inventory(slot),
        36..=44 => PlayerSlot::Inventory(slot - 36),
        _ => return None,
    })
}

/// `ContainerDispenser`: the 9 slots of a dispenser or dropper and the 36
/// player inventory slots.
#[derive(Debug, Clone, PartialEq)]
pub struct DispenserWindow {
    /// The dispenser's position.
    pub pos: (i32, i32, i32),
    /// The tile entity the window was opened on (`isUseableByPlayer`
    /// wants that same one still there).
    pub serial: u64,
    /// Last stacks sent to the player (`inventoryItemStacks`).
    sent: Vec<Option<ItemStack>>,
    /// Drag state for mode 5.
    drag: DragState,
    /// `Container.getCanCraft(player)`.
    pub can_craft: bool,
}

impl DispenserWindow {
    /// `new ContainerDispenser(inventory, tile)` for the tile at `pos`.
    #[must_use]
    pub fn new(pos: (i32, i32, i32), serial: u64) -> Self {
        Self {
            pos,
            serial,
            sent: vec![None; DISPENSER_WINDOW_SLOTS],
            drag: DragState::default(),
            can_craft: true,
        }
    }

    /// `ContainerDispenser.canInteractWith` (`TileEntityDispenser.isUseableByPlayer`):
    /// the same tile entity is still there and the player is within 8 blocks
    /// of its middle (`distSq <= 64.0`).
    #[must_use]
    pub fn can_interact_with(&self, tile_serial: Option<u64>, player_pos: (f64, f64, f64)) -> bool {
        if tile_serial != Some(self.serial) {
            return false;
        }
        let dx = player_pos.0 - (f64::from(self.pos.0) + 0.5);
        let dy = player_pos.1 - (f64::from(self.pos.1) + 0.5);
        let dz = player_pos.2 - (f64::from(self.pos.2) + 0.5);
        dx * dx + dy * dy + dz * dz <= 64.0
    }

    fn current(
        slot: usize,
        inv: &PlayerInventory,
        tile: &crate::tile::DispenserTile,
    ) -> Option<ItemStack> {
        match dispenser_window_slot(slot)? {
            PlayerSlot::Chest(i) => tile.contents[i].clone(),
            PlayerSlot::Inventory(i) => inv.get(i).cloned(),
            PlayerSlot::CraftResult | PlayerSlot::CraftMatrix(_) => None,
        }
    }

    /// `getInventory()`: every slot, in window order.
    #[must_use]
    pub fn contents(
        &self,
        inv: &PlayerInventory,
        tile: &crate::tile::DispenserTile,
    ) -> Vec<Option<ItemStack>> {
        (0..DISPENSER_WINDOW_SLOTS)
            .map(|slot| Self::current(slot, inv, tile))
            .collect()
    }

    /// `detectAndSendChanges`: the changed slots.
    pub fn detect_changes(
        &mut self,
        inv: &PlayerInventory,
        tile: &crate::tile::DispenserTile,
    ) -> Vec<(i16, Option<ItemStack>)> {
        let mut changed = Vec::new();
        for slot in 0..self.sent.len() {
            let current = Self::current(slot, inv, tile);
            if self.sent[slot] != current {
                self.sent[slot] = current.clone();
                changed.push((slot as i16, current));
            }
        }
        changed
    }

    /// Updates `sent` without emitting `S2F` packets.
    pub fn sync_sent(&mut self, inv: &PlayerInventory, tile: &crate::tile::DispenserTile) {
        for slot in 0..self.sent.len() {
            self.sent[slot] = Self::current(slot, inv, tile);
        }
    }

    /// `Container.slotClick(slotId, clickedButton, mode, player)`.
    #[allow(clippy::too_many_arguments)]
    pub fn slot_click(
        &mut self,
        inv: &mut PlayerInventory,
        tile: &mut crate::tile::DispenserTile,
        slot_id: i32,
        clicked_button: i32,
        mode: i32,
        creative: bool,
        items: &ItemRegistry,
    ) -> SlotClickResult {
        let recipes = CraftingManager::default();
        let ctx = CraftingContext::default();
        let mut container = DispenserContainer { window: self, tile };
        container.slot_click(
            inv,
            slot_id,
            clicked_button,
            mode,
            creative,
            items,
            &recipes,
            &ctx,
        )
    }

    /// `Container.onContainerClosed`: drops the cursor stack.
    pub fn on_container_closed(&mut self, inv: &mut PlayerInventory) -> Vec<ItemStack> {
        inv.cursor.take().into_iter().collect()
    }
}

struct DispenserContainer<'a, 'b> {
    window: &'a mut DispenserWindow,
    tile: &'b mut crate::tile::DispenserTile,
}

impl CraftingWindowOps for DispenserContainer<'_, '_> {
    fn slot_count(&self) -> usize {
        DISPENSER_WINDOW_SLOTS
    }
    fn map_slot(&self, slot: usize) -> Option<PlayerSlot> {
        dispenser_window_slot(slot)
    }
    fn is_item_valid(&self, _slot: usize, _stack: &ItemStack, _items: &ItemRegistry) -> bool {
        true
    }
    fn slot_stack_limit(&self, _slot: usize) -> i32 {
        STACK_LIMIT
    }
    fn is_inventory_slot(&self, slot: usize) -> bool {
        (9..DISPENSER_WINDOW_SLOTS).contains(&slot)
    }
    fn has_craft_result(&self) -> bool {
        false
    }
    fn chest_get(&self, index: usize) -> Option<&ItemStack> {
        self.tile.contents.get(index).and_then(Option::as_ref)
    }
    fn chest_set(&mut self, index: usize, stack: Option<ItemStack>) {
        self.tile.set_slot(index, stack);
    }
    fn chest_decr(&mut self, index: usize, count: i32) -> Option<ItemStack> {
        self.tile.decr_stack_size(index, count)
    }
    fn craft_matrix(&self) -> Option<&CraftingGrid> {
        None
    }
    fn craft_matrix_mut(&mut self) -> Option<&mut CraftingGrid> {
        None
    }
    fn craft_result(&self) -> Option<&ItemStack> {
        None
    }
    fn craft_result_mut(&mut self) -> Option<&mut Option<ItemStack>> {
        None
    }
    fn sent_mut(&mut self) -> &mut Vec<Option<ItemStack>> {
        &mut self.window.sent
    }
    fn drag_mut(&mut self) -> &mut DragState {
        &mut self.window.drag
    }
    fn transfer_stack_in_slot(
        &mut self,
        inv: &mut PlayerInventory,
        index: usize,
        creative: bool,
        items: &ItemRegistry,
        recipes: &CraftingManager,
        ctx: &CraftingContext<'_>,
        dropped: &mut Vec<(ItemStack, bool)>,
    ) -> Option<ItemStack> {
        let mut stack = self.stack(inv, index)?.clone();
        let orig = stack.clone();
        if index < 9 {
            if !self.merge_item_stack(inv, &mut stack, 9, 45, true, items, recipes, ctx) {
                return None;
            }
        } else if !self.merge_item_stack(inv, &mut stack, 0, 9, false, items, recipes, ctx) {
            return None;
        }
        if stack.size == 0 {
            self.put(inv, index, None, items, recipes, ctx);
        } else {
            self.put(inv, index, Some(stack.clone()), items, recipes, ctx);
        }
        if stack.size == orig.size {
            return None;
        }
        self.on_pickup_from_slot(inv, index, creative, items, recipes, ctx, dropped);
        Some(orig)
    }
}

/// Changes detected by `FurnaceWindow::detect_changes`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FurnaceChanges {
    /// Changed window slots (`S2F`).
    pub slots: Vec<(i16, Option<ItemStack>)>,
    /// Changed progress bar properties (`S31`).
    pub properties: Vec<(i16, i16)>,
}

/// `ContainerFurnace`: 3-slot furnace window (`0` input, `1` fuel, `2` output)
/// plus the 36 player inventory slots (`3..=38`).
#[derive(Debug, Clone, PartialEq)]
pub struct FurnaceWindow {
    /// Furnace block coordinates.
    pub pos: (i32, i32, i32),
    /// Last stacks sent to the player (`inventoryItemStacks`).
    sent: Vec<Option<ItemStack>>,
    /// Drag state for mode 5.
    drag: DragState,
    /// `Container.getCanCraft(player)`.
    pub can_craft: bool,
    /// `lastCookTime` for `S31` property `0`.
    last_cook_time: i32,
    /// `lastBurnTime` for `S31` property `1`.
    last_burn_time: i32,
    /// `lastItemBurnTime` for `S31` property `2`.
    last_item_burn_time: i32,
}

impl FurnaceWindow {
    /// Creates a new `ContainerFurnace` for the furnace at `pos`.
    #[must_use]
    pub fn new(pos: (i32, i32, i32)) -> Self {
        Self {
            pos,
            sent: vec![None; FURNACE_WINDOW_SLOTS],
            drag: DragState::default(),
            can_craft: true,
            last_cook_time: 0,
            last_burn_time: 0,
            last_item_burn_time: 0,
        }
    }

    /// `ContainerFurnace.canInteractWith`: furnace exists and player is within
    /// 8 blocks (`distSq <= 64.0`).
    #[must_use]
    pub fn can_interact_with(&self, furnace_exists: bool, player_pos: (f64, f64, f64)) -> bool {
        if !furnace_exists {
            return false;
        }
        let dx = player_pos.0 - (f64::from(self.pos.0) + 0.5);
        let dy = player_pos.1 - (f64::from(self.pos.1) + 0.5);
        let dz = player_pos.2 - (f64::from(self.pos.2) + 0.5);
        dx * dx + dy * dy + dz * dz <= 64.0
    }

    /// `getInventory()`: every slot, in window order.
    #[must_use]
    pub fn contents(
        &self,
        inv: &PlayerInventory,
        furnace: &crate::tile::FurnaceTile,
    ) -> Vec<Option<ItemStack>> {
        (0..FURNACE_WINDOW_SLOTS)
            .map(|slot| match furnace_window_slot(slot)? {
                PlayerSlot::Chest(i) => furnace.contents[i].clone(),
                PlayerSlot::Inventory(i) => inv.get(i).cloned(),
                PlayerSlot::CraftResult | PlayerSlot::CraftMatrix(_) => None,
            })
            .collect()
    }

    /// `ContainerFurnace.onCraftGuiOpened`: initial `(property_id, value)`
    /// pairs (`0` cookTime, `1` burnTime, `2` currentItemBurnTime).
    pub fn initial_properties(&mut self, furnace: &crate::tile::FurnaceTile) -> [(i16, i16); 3] {
        self.last_cook_time = furnace.cook_time;
        self.last_burn_time = furnace.burn_time;
        self.last_item_burn_time = furnace.current_item_burn_time;
        [
            (0, furnace.cook_time as i16),
            (1, furnace.burn_time as i16),
            (2, furnace.current_item_burn_time as i16),
        ]
    }

    /// `ContainerFurnace.detectAndSendChanges`: changed slots (`S2F`) and
    /// changed progress properties (`S31`).
    pub fn detect_changes(
        &mut self,
        inv: &PlayerInventory,
        furnace: &crate::tile::FurnaceTile,
    ) -> FurnaceChanges {
        let mut slots = Vec::new();
        for slot in 0..self.sent.len() {
            let current = match furnace_window_slot(slot) {
                Some(PlayerSlot::Chest(i)) => furnace.contents[i].clone(),
                Some(PlayerSlot::Inventory(i)) => inv.get(i).cloned(),
                _ => None,
            };
            if self.sent[slot] != current {
                self.sent[slot] = current.clone();
                slots.push((slot as i16, current));
            }
        }
        let mut properties = Vec::new();
        if self.last_cook_time != furnace.cook_time {
            properties.push((0, furnace.cook_time as i16));
            self.last_cook_time = furnace.cook_time;
        }
        if self.last_burn_time != furnace.burn_time {
            properties.push((1, furnace.burn_time as i16));
            self.last_burn_time = furnace.burn_time;
        }
        if self.last_item_burn_time != furnace.current_item_burn_time {
            properties.push((2, furnace.current_item_burn_time as i16));
            self.last_item_burn_time = furnace.current_item_burn_time;
        }
        FurnaceChanges { slots, properties }
    }

    /// Updates `sent` without emitting `S2F` packets.
    pub fn sync_sent(&mut self, inv: &PlayerInventory, furnace: &crate::tile::FurnaceTile) {
        for slot in 0..self.sent.len() {
            self.sent[slot] = match furnace_window_slot(slot) {
                Some(PlayerSlot::Chest(i)) => furnace.contents[i].clone(),
                Some(PlayerSlot::Inventory(i)) => inv.get(i).cloned(),
                _ => None,
            };
        }
    }

    /// `Container.slotClick(slotId, clickedButton, mode, player)`.
    #[allow(clippy::too_many_arguments)]
    pub fn slot_click(
        &mut self,
        inv: &mut PlayerInventory,
        furnace: &mut crate::tile::FurnaceTile,
        slot_id: i32,
        clicked_button: i32,
        mode: i32,
        creative: bool,
        items: &ItemRegistry,
        blocks: &BlockRegistry,
        furnace_recipes: &FurnaceRecipes,
        rand: &mut mc_core::JavaRandom,
    ) -> SlotClickResult {
        let recipes = CraftingManager::default();
        let ctx = CraftingContext::default();
        let mut container = FurnaceContainer {
            window: self,
            furnace,
            blocks,
            furnace_recipes,
            rand,
            removed_count: 0,
            removed_stack: None,
            xp_orbs: Vec::new(),
        };
        container.slot_click(
            inv,
            slot_id,
            clicked_button,
            mode,
            creative,
            items,
            &recipes,
            &ctx,
        )
    }

    /// `Container.onContainerClosed`: drops the cursor stack.
    pub fn on_container_closed(&mut self, inv: &mut PlayerInventory) -> Vec<ItemStack> {
        let mut dropped = Vec::new();
        if let Some(cursor) = inv.cursor.take() {
            dropped.push(cursor);
        }
        dropped
    }
}

struct FurnaceContainer<'a, 'b> {
    window: &'a mut FurnaceWindow,
    furnace: &'b mut crate::tile::FurnaceTile,
    blocks: &'b BlockRegistry,
    furnace_recipes: &'b FurnaceRecipes,
    rand: &'b mut mc_core::JavaRandom,
    removed_count: i32,
    removed_stack: Option<ItemStack>,
    xp_orbs: Vec<i32>,
}

impl FurnaceContainer<'_, '_> {
    /// `SlotFurnace.onCrafting(ItemStack)`: awards smelting experience orbs.
    ///
    /// Uses `self.rand` (server `JavaRandom`) for the fractional XP rounding
    /// where vanilla calls `Math.random()`.
    fn award_xp(&mut self, stack: &ItemStack) {
        if self.removed_count <= 0 {
            return;
        }
        let count = self.removed_count;
        let xp_per_item = self.furnace_recipes.get_smelting_experience(stack);
        let mut total = if xp_per_item == 0.0 {
            0
        } else if xp_per_item < 1.0 {
            let f = count as f32 * xp_per_item;
            let mut amt = mc_core::math::floor_float(f);
            if amt < mc_core::math::ceiling_float_int(f)
                && self.rand.next_float() < (f - amt as f32)
            {
                amt += 1;
            }
            amt
        } else {
            count
        };
        while total > 0 {
            let split = crate::entity::xp::xp_split(total);
            total -= split;
            self.xp_orbs.push(split);
        }
        self.removed_count = 0;
    }
}

impl CraftingWindowOps for FurnaceContainer<'_, '_> {
    fn slot_count(&self) -> usize {
        FURNACE_WINDOW_SLOTS
    }
    fn map_slot(&self, slot: usize) -> Option<PlayerSlot> {
        furnace_window_slot(slot)
    }
    fn is_item_valid(&self, slot: usize, _stack: &ItemStack, _items: &ItemRegistry) -> bool {
        slot != 2
    }
    fn slot_stack_limit(&self, _slot: usize) -> i32 {
        STACK_LIMIT
    }
    fn is_inventory_slot(&self, slot: usize) -> bool {
        (3..FURNACE_WINDOW_SLOTS).contains(&slot)
    }
    fn has_craft_result(&self) -> bool {
        false
    }
    fn take_xp_orbs(&mut self) -> Vec<i32> {
        std::mem::take(&mut self.xp_orbs)
    }
    fn chest_get(&self, index: usize) -> Option<&ItemStack> {
        self.furnace.contents.get(index).and_then(Option::as_ref)
    }
    fn chest_set(&mut self, index: usize, stack: Option<ItemStack>) {
        if let Some(slot) = self.furnace.contents.get_mut(index) {
            *slot = stack;
        }
    }
    fn chest_decr(&mut self, index: usize, count: i32) -> Option<ItemStack> {
        let slot = self.furnace.contents.get_mut(index)?;
        let stack = slot.as_mut()?;
        let taken = if stack.size <= count {
            slot.take()?
        } else {
            let t = stack.split(count);
            if stack.size == 0 {
                *slot = None;
            }
            t
        };
        if index == 2 && taken.size > 0 {
            self.removed_count += taken.size;
            self.removed_stack = Some(taken.clone());
        }
        Some(taken)
    }
    fn craft_matrix(&self) -> Option<&CraftingGrid> {
        None
    }
    fn craft_matrix_mut(&mut self) -> Option<&mut CraftingGrid> {
        None
    }
    fn craft_result(&self) -> Option<&ItemStack> {
        None
    }
    fn craft_result_mut(&mut self) -> Option<&mut Option<ItemStack>> {
        None
    }
    fn sent_mut(&mut self) -> &mut Vec<Option<ItemStack>> {
        &mut self.window.sent
    }
    fn drag_mut(&mut self) -> &mut DragState {
        &mut self.window.drag
    }
    fn on_pickup_from_slot(
        &mut self,
        _inv: &mut PlayerInventory,
        slot: usize,
        _creative: bool,
        _items: &ItemRegistry,
        _recipes: &CraftingManager,
        _ctx: &CraftingContext<'_>,
        _dropped: &mut Vec<(ItemStack, bool)>,
    ) {
        if slot == 2
            && let Some(stack) = self.removed_stack.take()
        {
            self.award_xp(&stack);
        }
    }
    fn transfer_stack_in_slot(
        &mut self,
        inv: &mut PlayerInventory,
        index: usize,
        creative: bool,
        items: &ItemRegistry,
        recipes: &CraftingManager,
        ctx: &CraftingContext<'_>,
        dropped: &mut Vec<(ItemStack, bool)>,
    ) -> Option<ItemStack> {
        let mut stack = self.stack(inv, index)?.clone();
        let orig = stack.clone();

        if index == 2 {
            if !self.merge_item_stack(inv, &mut stack, 3, 39, true, items, recipes, ctx) {
                return None;
            }
            let diff = orig.size - stack.size;
            if diff > 0 {
                self.removed_count += diff;
                self.award_xp(&orig);
            }
        } else if index != 1 && index != 0 {
            if self.furnace_recipes.get_smelting_result(&stack).is_some() {
                if !self.merge_item_stack(inv, &mut stack, 0, 1, false, items, recipes, ctx) {
                    return None;
                }
            } else if self
                .furnace_recipes
                .is_item_fuel(&stack, items, self.blocks)
            {
                if !self.merge_item_stack(inv, &mut stack, 1, 2, false, items, recipes, ctx) {
                    return None;
                }
            } else if (3..30).contains(&index) {
                if !self.merge_item_stack(inv, &mut stack, 30, 39, false, items, recipes, ctx) {
                    return None;
                }
            } else if (30..39).contains(&index)
                && !self.merge_item_stack(inv, &mut stack, 3, 30, false, items, recipes, ctx)
            {
                return None;
            }
        } else if !self.merge_item_stack(inv, &mut stack, 3, 39, false, items, recipes, ctx) {
            return None;
        }

        if stack.size == 0 {
            self.put(inv, index, None, items, recipes, ctx);
        } else {
            self.put(inv, index, Some(stack.clone()), items, recipes, ctx);
        }

        if stack.size == orig.size {
            return None;
        }

        self.on_pickup_from_slot(inv, index, creative, items, recipes, ctx, dropped);
        Some(orig)
    }
}

/// Slot count of `ContainerEnchantment` (1 table slot + 36 player slots).
pub const ENCHANT_WINDOW_SLOTS: usize = 37;

/// Maps a `ContainerEnchantment` window slot index (`0..37`) to a
/// [`PlayerSlot`] (`Chest(0)` is the table's single slot).
#[must_use]
pub const fn enchant_window_slot(slot: usize) -> Option<PlayerSlot> {
    match slot {
        0 => Some(PlayerSlot::Chest(0)),
        1..=27 => Some(PlayerSlot::Inventory(slot + 8)),
        28..=36 => Some(PlayerSlot::Inventory(slot - 28)),
        _ => None,
    }
}

/// Result of `ContainerEnchantment.enchantItem`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnchantOutcome {
    /// Whether `enchantItem` accepted the click and returned `true`.
    pub accepted: bool,
    /// `addExperienceLevel` delta (`-cost` when enchanted, `0` otherwise).
    pub xp_level_delta: i32,
}

/// Delta produced by `EnchantmentWindow::detect_changes`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EnchantmentChanges {
    /// Changed window slots (`S2F`).
    pub slots: Vec<(i16, Option<ItemStack>)>,
    /// The three enchantment level properties (`S31` properties `0..=2`).
    pub properties: [(i16, i16); 3],
}

/// `ContainerEnchantment`: 1 enchanting slot (`0`) plus 36 player inventory
/// slots (`1..=36`).
#[derive(Debug, Clone, PartialEq)]
pub struct EnchantmentWindow {
    /// `tableInventory` slot 0 (stack limit 1).
    pub table_slot: Option<ItemStack>,
    /// Enchanting table block coordinates.
    pub pos: (i32, i32, i32),
    /// Block id of `minecraft:enchanting_table` (116).
    enchant_table_id: u16,
    /// Block id of `minecraft:bookshelf` (47).
    bookshelf_id: u16,
    /// `ContainerEnchantment.rand`.
    pub rand: mc_core::JavaRandom,
    /// `ContainerEnchantment.nameSeed`.
    pub name_seed: i64,
    /// `ContainerEnchantment.enchantLevels[0..3]`.
    pub enchant_levels: [i32; 3],
    /// Last stacks sent to the player (`inventoryItemStacks`).
    sent: Vec<Option<ItemStack>>,
    /// Drag state for mode 5.
    drag: DragState,
    /// `Container.getCanCraft(player)`.
    pub can_craft: bool,
}

impl EnchantmentWindow {
    /// Creates a new `ContainerEnchantment` at `pos`.
    #[must_use]
    pub fn new(pos: (i32, i32, i32), enchant_table_id: u16, bookshelf_id: u16) -> Self {
        Self::with_rand(
            pos,
            enchant_table_id,
            bookshelf_id,
            mc_core::JavaRandom::new_unseeded(),
        )
    }

    /// Creates a new `ContainerEnchantment` with an explicit RNG (for tests).
    #[must_use]
    pub fn with_rand(
        pos: (i32, i32, i32),
        enchant_table_id: u16,
        bookshelf_id: u16,
        rand: mc_core::JavaRandom,
    ) -> Self {
        Self {
            table_slot: None,
            pos,
            enchant_table_id,
            bookshelf_id,
            rand,
            name_seed: 0,
            enchant_levels: [0; 3],
            sent: vec![None; ENCHANT_WINDOW_SLOTS],
            drag: DragState::default(),
            can_craft: true,
        }
    }

    /// `ContainerEnchantment.canInteractWith`: table is still there and player
    /// is within 8 blocks (`distSq <= 64.0`).
    #[must_use]
    pub fn can_interact_with(&self, block_at_pos: u16, player_pos: (f64, f64, f64)) -> bool {
        if block_at_pos != self.enchant_table_id {
            return false;
        }
        let dx = player_pos.0 - (f64::from(self.pos.0) + 0.5);
        let dy = player_pos.1 - (f64::from(self.pos.1) + 0.5);
        let dz = player_pos.2 - (f64::from(self.pos.2) + 0.5);
        dx * dx + dy * dy + dz * dz <= 64.0
    }

    /// `ContainerEnchantment.onCraftMatrixChanged(tableInventory)`.
    pub fn on_craft_matrix_changed(
        &mut self,
        chunks: &dyn crate::light::ChunkMap,
        items: &ItemRegistry,
    ) {
        let Some(stack) = self.table_slot.as_ref() else {
            self.enchant_levels = [0; 3];
            return;
        };
        if !stack.is_enchantable(items) {
            self.enchant_levels = [0; 3];
            return;
        }
        self.name_seed = self.rand.next_long();

        let (x, y, z) = self.pos;
        let block_at = |bx: i32, by: i32, bz: i32| -> u16 {
            if !(0..256).contains(&by) {
                return 0;
            }
            chunks
                .chunk(bx >> 4, bz >> 4)
                .map_or(0, |c| c.block_id((bx & 15) as usize, by, (bz & 15) as usize))
        };

        let mut shelves = 0;
        for dz in -1..=1 {
            for dx in -1..=1 {
                if (dz != 0 || dx != 0)
                    && block_at(x + dx, y, z + dz) == 0
                    && block_at(x + dx, y + 1, z + dz) == 0
                {
                    if block_at(x + dx * 2, y, z + dz * 2) == self.bookshelf_id {
                        shelves += 1;
                    }
                    if block_at(x + dx * 2, y + 1, z + dz * 2) == self.bookshelf_id {
                        shelves += 1;
                    }
                    if dx != 0 && dz != 0 {
                        if block_at(x + dx * 2, y, z + dz) == self.bookshelf_id {
                            shelves += 1;
                        }
                        if block_at(x + dx * 2, y + 1, z + dz) == self.bookshelf_id {
                            shelves += 1;
                        }
                        if block_at(x + dx, y, z + dz * 2) == self.bookshelf_id {
                            shelves += 1;
                        }
                        if block_at(x + dx, y + 1, z + dz * 2) == self.bookshelf_id {
                            shelves += 1;
                        }
                    }
                }
            }
        }

        for slot in 0..3 {
            self.enchant_levels[slot] = crate::enchant::calc_item_stack_enchantability(
                &mut self.rand,
                slot,
                shelves,
                stack,
                items,
            );
        }
    }

    /// `ContainerEnchantment.enchantItem(player, id)`.
    pub fn enchant_item(
        &mut self,
        button_id: i32,
        player_xp_level: i32,
        creative: bool,
        chunks: &dyn crate::light::ChunkMap,
        items: &ItemRegistry,
        enchants: &crate::enchant::EnchantmentRegistry,
    ) -> EnchantOutcome {
        let Ok(idx) = usize::try_from(button_id) else {
            return EnchantOutcome {
                accepted: false,
                xp_level_delta: 0,
            };
        };
        if idx >= 3 {
            return EnchantOutcome {
                accepted: false,
                xp_level_delta: 0,
            };
        }
        let cost = self.enchant_levels[idx];
        if cost <= 0 || !(player_xp_level >= cost || creative) {
            return EnchantOutcome {
                accepted: false,
                xp_level_delta: 0,
            };
        }
        let Some(stack) = self.table_slot.as_mut() else {
            return EnchantOutcome {
                accepted: false,
                xp_level_delta: 0,
            };
        };
        let list = crate::enchant::build_enchantment_list(
            &mut self.rand,
            stack,
            cost,
            items,
            enchants,
        );
        let is_book = stack.item == 340;
        if let Some(list) = list {
            if is_book {
                stack.item = 403;
            }
            let skip_idx = if is_book && list.len() > 1 {
                Some(self.rand.next_int_bounded(list.len() as i32) as usize)
            } else {
                None
            };
            for (i, data) in list.iter().enumerate() {
                if !is_book || Some(i) != skip_idx {
                    if is_book {
                        stack.add_stored_enchantment(i16::from(data.id), data.level);
                    } else {
                        stack.add_enchantment(i16::from(data.id), data.level);
                    }
                }
            }
            self.on_craft_matrix_changed(chunks, items);
            EnchantOutcome {
                accepted: true,
                xp_level_delta: -cost,
            }
        } else {
            EnchantOutcome {
                accepted: true,
                xp_level_delta: 0,
            }
        }
    }

    /// `getInventory()`: every slot, in window order.
    #[must_use]
    pub fn contents(&self, inv: &PlayerInventory) -> Vec<Option<ItemStack>> {
        (0..ENCHANT_WINDOW_SLOTS)
            .map(|slot| match enchant_window_slot(slot)? {
                PlayerSlot::Chest(0) => self.table_slot.clone(),
                PlayerSlot::Inventory(i) => inv.get(i).cloned(),
                PlayerSlot::CraftResult | PlayerSlot::CraftMatrix(_) => None,
                _ => None,
            })
            .collect()
    }

    /// `ContainerEnchantment.onCraftGuiOpened`: initial `(property_id, value)`
    /// pairs (`0..=2` -> `enchantLevels[0..3]`).
    #[must_use]
    pub fn initial_properties(&self) -> [(i16, i16); 3] {
        [
            (0, self.enchant_levels[0] as i16),
            (1, self.enchant_levels[1] as i16),
            (2, self.enchant_levels[2] as i16),
        ]
    }

    /// `ContainerEnchantment.detectAndSendChanges`: changed slots (`S2F`) and
    /// the three enchantment level properties (`S31`).
    pub fn detect_changes(&mut self, inv: &PlayerInventory) -> EnchantmentChanges {
        let mut slots = Vec::new();
        for slot in 0..self.sent.len() {
            let current = match enchant_window_slot(slot) {
                Some(PlayerSlot::Chest(0)) => self.table_slot.clone(),
                Some(PlayerSlot::Inventory(i)) => inv.get(i).cloned(),
                _ => None,
            };
            if self.sent[slot] != current {
                self.sent[slot] = current.clone();
                slots.push((slot as i16, current));
            }
        }
        EnchantmentChanges {
            slots,
            properties: self.initial_properties(),
        }
    }

    /// Updates `sent` without emitting `S2F` packets.
    pub fn sync_sent(&mut self, inv: &PlayerInventory) {
        for slot in 0..self.sent.len() {
            self.sent[slot] = match enchant_window_slot(slot) {
                Some(PlayerSlot::Chest(0)) => self.table_slot.clone(),
                Some(PlayerSlot::Inventory(i)) => inv.get(i).cloned(),
                _ => None,
            };
        }
    }

    /// `Container.slotClick(slotId, clickedButton, mode, player)`.
    #[allow(clippy::too_many_arguments)]
    pub fn slot_click(
        &mut self,
        inv: &mut PlayerInventory,
        chunks: &dyn crate::light::ChunkMap,
        slot_id: i32,
        clicked_button: i32,
        mode: i32,
        creative: bool,
        items: &ItemRegistry,
        recipes: &CraftingManager,
        ctx: &CraftingContext<'_>,
    ) -> SlotClickResult {
        let mut c = EnchantmentContainer {
            window: self,
            chunks,
            items,
        };
        c.slot_click(inv, slot_id, clicked_button, mode, creative, items, recipes, ctx)
    }

    /// `ContainerEnchantment.onContainerClosed`: drops the cursor stack and
    /// any item left in the table's slot.
    pub fn on_container_closed(&mut self, inv: &mut PlayerInventory) -> Vec<ItemStack> {
        let mut dropped = Vec::new();
        if let Some(cursor) = inv.cursor.take() {
            dropped.push(cursor);
        }
        if let Some(stack) = self.table_slot.take() {
            self.enchant_levels = [0; 3];
            dropped.push(stack);
        }
        dropped
    }
}

struct EnchantmentContainer<'a> {
    window: &'a mut EnchantmentWindow,
    chunks: &'a dyn crate::light::ChunkMap,
    items: &'a ItemRegistry,
}

impl CraftingWindowOps for EnchantmentContainer<'_> {
    fn slot_count(&self) -> usize {
        ENCHANT_WINDOW_SLOTS
    }
    fn map_slot(&self, slot: usize) -> Option<PlayerSlot> {
        enchant_window_slot(slot)
    }
    fn is_item_valid(&self, _slot: usize, _stack: &ItemStack, _items: &ItemRegistry) -> bool {
        true
    }
    fn slot_stack_limit(&self, slot: usize) -> i32 {
        if slot == 0 { 1 } else { STACK_LIMIT }
    }
    fn is_inventory_slot(&self, slot: usize) -> bool {
        (1..ENCHANT_WINDOW_SLOTS).contains(&slot)
    }
    fn has_craft_result(&self) -> bool {
        false
    }
    fn chest_get(&self, index: usize) -> Option<&ItemStack> {
        if index == 0 {
            self.window.table_slot.as_ref()
        } else {
            None
        }
    }
    fn chest_set(&mut self, index: usize, stack: Option<ItemStack>) {
        if index == 0 {
            self.window.table_slot = stack;
            // `InventoryBasic.setInventorySlotContents` calls `markDirty()`,
            // then `Slot.putStack` calls `onSlotChanged()` -> `markDirty()`.
            self.window.on_craft_matrix_changed(self.chunks, self.items);
            self.window.on_craft_matrix_changed(self.chunks, self.items);
        }
    }
    fn chest_decr(&mut self, index: usize, count: i32) -> Option<ItemStack> {
        if index != 0 {
            return None;
        }
        let stack = self.window.table_slot.as_mut()?;
        let taken = if stack.size <= count {
            self.window.table_slot.take()?
        } else {
            let t = stack.split(count);
            if stack.size == 0 {
                self.window.table_slot = None;
            }
            t
        };
        self.window.on_craft_matrix_changed(self.chunks, self.items);
        Some(taken)
    }
    fn craft_matrix(&self) -> Option<&CraftingGrid> {
        None
    }
    fn craft_matrix_mut(&mut self) -> Option<&mut CraftingGrid> {
        None
    }
    fn craft_result(&self) -> Option<&ItemStack> {
        None
    }
    fn craft_result_mut(&mut self) -> Option<&mut Option<ItemStack>> {
        None
    }
    fn sent_mut(&mut self) -> &mut Vec<Option<ItemStack>> {
        &mut self.window.sent
    }
    fn drag_mut(&mut self) -> &mut DragState {
        &mut self.window.drag
    }
    fn transfer_stack_in_slot(
        &mut self,
        inv: &mut PlayerInventory,
        index: usize,
        creative: bool,
        items: &ItemRegistry,
        recipes: &CraftingManager,
        ctx: &CraftingContext<'_>,
        dropped: &mut Vec<(ItemStack, bool)>,
    ) -> Option<ItemStack> {
        let mut stack = self.stack(inv, index)?.clone();
        let orig = stack.clone();

        if index == 0 {
            if !self.merge_item_stack(inv, &mut stack, 1, 37, true, items, recipes, ctx) {
                return None;
            }
        } else {
            if self.window.table_slot.is_some() {
                return None;
            }
            if stack.tag.is_some() && stack.size == 1 {
                self.put(inv, 0, Some(stack.clone()), items, recipes, ctx);
                stack.size = 0;
            } else if stack.size >= 1 {
                let single = ItemStack::new(stack.item, 1, stack.damage());
                self.put(inv, 0, Some(single), items, recipes, ctx);
                stack.size -= 1;
            }
        }

        if stack.size == 0 {
            self.put(inv, index, None, items, recipes, ctx);
        } else {
            self.put(inv, index, Some(stack.clone()), items, recipes, ctx);
        }

        if stack.size == orig.size {
            return None;
        }

        self.on_pickup_from_slot(inv, index, creative, items, recipes, ctx, dropped);
        Some(orig)
    }
}

/// Slot count of `ContainerRepair` (2 inputs + 1 output + 36 player slots).
pub const REPAIR_WINDOW_SLOTS: usize = 39;

/// Maps a `ContainerRepair` window slot index (`0..39`) to a
/// [`PlayerSlot`].
#[must_use]
pub const fn repair_window_slot(slot: usize) -> Option<PlayerSlot> {
    match slot {
        0..=2 => Some(PlayerSlot::Chest(slot)),
        3..=29 => Some(PlayerSlot::Inventory(slot - 3 + 9)),
        30..=38 => Some(PlayerSlot::Inventory(slot - 30)),
        _ => None,
    }
}

/// `StringUtils.isBlank` (Apache Commons Lang 3: all characters satisfy
/// `Character.isWhitespace`).
fn is_java_blank(s: &str) -> bool {
    s.chars().all(char::is_whitespace)
}

/// `ContainerRepair`: 2 input slots (`0..=1`), 1 output slot (`2`), plus 36
/// player inventory slots (`3..39`).
#[derive(Debug, Clone)]
pub struct RepairWindow {
    /// Anvil block coordinates.
    pub pos: (i32, i32, i32),
    /// Block id of `minecraft:anvil` (145).
    anvil_id: u16,
    /// `inputSlots` (slots `0..=1`).
    pub input_slots: [Option<ItemStack>; 2],
    /// `outputSlot` (slot `2`).
    pub output_slot: Option<ItemStack>,
    /// `maximumCost`.
    pub maximum_cost: i32,
    /// `materialCost` (`stackSizeToBeUsedInRepair`).
    pub material_cost: i32,
    /// `repairedItemName`.
    pub repaired_item_name: String,
    /// Current `player.experienceLevel` synced before `slot_click`.
    pub experience_level: i32,
    /// Accumulated `addExperienceLevel` delta (`-maximumCost` per survival take).
    pub level_delta: i32,
    /// Number of times `SlotRepair.onPickupFromSlot` ran since last drain.
    pub pending_uses: usize,
    sent: Vec<Option<ItemStack>>,
    drag: DragState,
    /// `Container.playerList` (`canInteractWith` check flag).
    pub can_craft: bool,
}

impl RepairWindow {
    /// Creates a new `ContainerRepair` at `pos`.
    #[must_use]
    pub fn new(pos: (i32, i32, i32), anvil_id: u16, experience_level: i32) -> Self {
        Self {
            pos,
            anvil_id,
            input_slots: [None, None],
            output_slot: None,
            maximum_cost: 0,
            material_cost: 0,
            repaired_item_name: String::new(),
            experience_level,
            level_delta: 0,
            pending_uses: 0,
            sent: vec![None; REPAIR_WINDOW_SLOTS],
            drag: DragState::default(),
            can_craft: true,
        }
    }

    /// `ContainerRepair.canInteractWith`: anvil is still there and player is
    /// within 8 blocks (`<= 64.0` squared).
    #[must_use]
    pub fn can_interact_with(&self, block_at_pos: u16, player_pos: (f64, f64, f64)) -> bool {
        if block_at_pos != self.anvil_id {
            return false;
        }
        let dx = player_pos.0 - (f64::from(self.pos.0) + 0.5);
        let dy = player_pos.1 - (f64::from(self.pos.1) + 0.5);
        let dz = player_pos.2 - (f64::from(self.pos.2) + 0.5);
        dx * dx + dy * dy + dz * dz <= 64.0
    }

    /// `ContainerRepair.updateRepairOutput`.
    pub fn update_repair_output(
        &mut self,
        creative: bool,
        items: &ItemRegistry,
        enchants: &crate::enchant::EnchantmentRegistry,
    ) {
        let Some(var1) = self.input_slots[0].clone() else {
            self.output_slot = None;
            self.maximum_cost = 0;
            return;
        };
        self.maximum_cost = 0;
        let mut var2: i32 = 0;
        let mut var4: i32 = 0;

        let mut var5 = var1.clone();
        let var6 = self.input_slots[1].clone();
        let mut var7 = var5.enchantments(items);
        let mut var8 = false;
        let mut var19 = var1.repair_cost() + var6.as_ref().map_or(0, ItemStack::repair_cost);
        self.material_cost = 0;

        if let Some(var6) = var6.as_ref() {
            let book_enchants = var6.enchantments(items);
            var8 = items
                .get(i32::from(var6.item))
                .is_some_and(|i| i.class == "ItemEnchantedBook")
                && !book_enchants.is_empty();

            if var5.is_damageable(items) && items.is_repairable(var1.item, var6.item) {
                let max_dur = var5.max_durability(items);
                let mut var9 = var5.damage().min(max_dur / 4);
                if var9 <= 0 {
                    self.output_slot = None;
                    self.maximum_cost = 0;
                    return;
                }
                let mut var10 = 0;
                while var9 > 0 && var10 < var6.size {
                    let var11 = var5.damage() - var9;
                    var5.set_damage(var11);
                    var2 += (var9 / 100).max(1) + var7.len() as i32;
                    var9 = var5.damage().min(max_dur / 4);
                    var10 += 1;
                }
                self.material_cost = var10;
            } else {
                if !var8 && (var5.item != var6.item || !var5.is_damageable(items)) {
                    self.output_slot = None;
                    self.maximum_cost = 0;
                    return;
                }
                if var5.is_damageable(items) && !var8 {
                    let max_dur = var5.max_durability(items);
                    let var9 = var1.max_durability(items) - var1.damage();
                    let var10 = var6.max_durability(items) - var6.damage();
                    let var11 = var10 + max_dur * 12 / 100;
                    let var12 = var9 + var11;
                    let mut var13 = max_dur - var12;
                    if var13 < 0 {
                        var13 = 0;
                    }
                    if var13 < var5.damage() {
                        var5.set_damage(var13);
                        var2 += (var11 / 100).max(1);
                    }
                }

                let var1_is_book = items
                    .get(i32::from(var1.item))
                    .is_some_and(|i| i.class == "ItemEnchantedBook");

                for (ench_id, book_lvl) in book_enchants {
                    let Some(var22) = u8::try_from(ench_id).ok().and_then(|id| enchants.get(id))
                    else {
                        continue;
                    };
                    let var13 = var7
                        .iter()
                        .find(|(id, _)| *id == ench_id)
                        .map_or(0, |(_, l)| *l);
                    let mut var14 = if var13 == book_lvl {
                        book_lvl + 1
                    } else {
                        book_lvl.max(var13)
                    };
                    let var15 = var14 - var13;
                    let mut var16 = var22.can_apply(&var1, items);
                    if creative || var1_is_book {
                        var16 = true;
                    }
                    for &(var18, _) in &var7 {
                        if var18 != ench_id {
                            let compat = u8::try_from(var18)
                                .ok()
                                .and_then(|id| enchants.get(id))
                                .is_some_and(|other| var22.can_apply_together(other));
                            if !compat {
                                var16 = false;
                                var2 += var15;
                            }
                        }
                    }
                    if var16 {
                        if var14 > var22.max_level {
                            var14 = var22.max_level;
                        }
                        if let Some(existing) = var7.iter_mut().find(|(id, _)| *id == ench_id) {
                            existing.1 = var14;
                        } else {
                            var7.push((ench_id, var14));
                        }
                        let mut var23 = match var22.weight {
                            1 => 8,
                            2 => 4,
                            5 => 2,
                            10 => 1,
                            _ => 0,
                        };
                        if var8 {
                            var23 = (var23 / 2).max(1);
                        }
                        var2 += var23 * var15;
                    }
                }
            }
        }

        if is_java_blank(&self.repaired_item_name) {
            if var1.custom_display_name().is_some() {
                var4 = if var1.is_damageable(items) {
                    7
                } else {
                    var1.size * 5
                };
                var2 += var4;
                var5.clear_custom_display_name();
            }
        } else if self.repaired_item_name != var1.display_name(items) {
            var4 = if var1.is_damageable(items) {
                7
            } else {
                var1.size * 5
            };
            var2 += var4;
            if var1.custom_display_name().is_some() {
                var19 += var4 / 2;
            }
            var5.set_stack_display_name(&self.repaired_item_name);
        }

        let mut var9 = 0;
        for &(ench_id, var13) in &var7 {
            let Some(var22) = u8::try_from(ench_id).ok().and_then(|id| enchants.get(id)) else {
                continue;
            };
            var9 += 1;
            let mut var14 = match var22.weight {
                1 => 8,
                2 => 4,
                5 => 2,
                10 => 1,
                _ => 0,
            };
            if var8 {
                var14 = (var14 / 2).max(1);
            }
            var19 += var9 + var13 * var14;
        }

        if var8 {
            var19 = (var19 / 2).max(1);
        }

        self.maximum_cost = var19 + var2;
        let mut out = Some(var5);
        if var2 <= 0 {
            out = None;
        }
        if var4 == var2 && var4 > 0 && self.maximum_cost >= 40 {
            self.maximum_cost = 39;
        }
        if self.maximum_cost >= 40 && !creative {
            out = None;
        }
        if let Some(ref mut stack) = out {
            let mut var10 = stack.repair_cost();
            if let Some(ref r) = var6
                && var10 < r.repair_cost()
            {
                var10 = r.repair_cost();
            }
            if stack.custom_display_name().is_some() {
                var10 -= 9;
            }
            if var10 < 0 {
                var10 = 0;
            }
            var10 += 2;
            stack.set_repair_cost(var10);
            stack.set_enchantments(&var7, items);
        }
        self.output_slot = out;
    }

    /// `ContainerRepair.updateItemName(name)`.
    pub fn update_item_name(
        &mut self,
        name: &str,
        creative: bool,
        items: &ItemRegistry,
        enchants: &crate::enchant::EnchantmentRegistry,
    ) {
        self.repaired_item_name = name.to_owned();
        if let Some(ref mut stack) = self.output_slot {
            if is_java_blank(name) {
                stack.clear_custom_display_name();
            } else {
                stack.set_stack_display_name(name);
            }
        }
        self.update_repair_output(creative, items, enchants);
    }

    /// `Container.getInventory()`: all 39 slots in `S30` order.
    #[must_use]
    pub fn window_items(&self, inv: &PlayerInventory) -> Vec<Option<ItemStack>> {
        (0..REPAIR_WINDOW_SLOTS)
            .map(|slot| match repair_window_slot(slot)? {
                PlayerSlot::Chest(0) => self.input_slots[0].clone(),
                PlayerSlot::Chest(1) => self.input_slots[1].clone(),
                PlayerSlot::Chest(2) => self.output_slot.clone(),
                PlayerSlot::Chest(_) => None,
                PlayerSlot::Inventory(i) => inv.get(i).cloned(),
                PlayerSlot::CraftResult | PlayerSlot::CraftMatrix(_) => None,
            })
            .collect()
    }

    /// `ContainerRepair.onCraftGuiOpened`: initial `(property_id, value)`
    /// (`0` -> `maximumCost`).
    #[must_use]
    pub fn initial_properties(&self) -> [(i16, i16); 1] {
        [(0, self.maximum_cost as i16)]
    }

    /// `Container.detectAndSendChanges`: changed slots (`S2F`).
    pub fn detect_changes(&mut self, inv: &PlayerInventory) -> Vec<(i16, Option<ItemStack>)> {
        let mut changed = Vec::new();
        for slot in 0..REPAIR_WINDOW_SLOTS {
            let current = match repair_window_slot(slot) {
                Some(PlayerSlot::Chest(0)) => self.input_slots[0].clone(),
                Some(PlayerSlot::Chest(1)) => self.input_slots[1].clone(),
                Some(PlayerSlot::Chest(2)) => self.output_slot.clone(),
                Some(PlayerSlot::Inventory(i)) => inv.get(i).cloned(),
                _ => None,
            };
            if self.sent[slot] != current {
                self.sent[slot] = current.clone();
                changed.push((slot as i16, current));
            }
        }
        changed
    }

    /// Updates `sent` after sending a full `S30` window snapshot.
    pub fn sync_sent(&mut self, inv: &PlayerInventory) {
        for slot in 0..REPAIR_WINDOW_SLOTS {
            self.sent[slot] = match repair_window_slot(slot) {
                Some(PlayerSlot::Chest(0)) => self.input_slots[0].clone(),
                Some(PlayerSlot::Chest(1)) => self.input_slots[1].clone(),
                Some(PlayerSlot::Chest(2)) => self.output_slot.clone(),
                Some(PlayerSlot::Inventory(i)) => inv.get(i).cloned(),
                _ => None,
            };
        }
    }

    /// `Container.slotClick` on `ContainerRepair`.
    #[allow(clippy::too_many_arguments)]
    pub fn slot_click(
        &mut self,
        inv: &mut PlayerInventory,
        slot_id: i32,
        clicked_button: i32,
        mode: i32,
        creative: bool,
        items: &ItemRegistry,
        recipes: &CraftingManager,
        ctx: &CraftingContext<'_>,
        enchants: &crate::enchant::EnchantmentRegistry,
    ) -> SlotClickResult {
        let mut c = RepairContainer {
            window: self,
            items,
            enchants,
            creative,
        };
        c.slot_click(inv, slot_id, clicked_button, mode, creative, items, recipes, ctx)
    }

    /// `ContainerRepair.onContainerClosed`: drops the cursor stack and
    /// any items left in the 2 input slots.
    pub fn on_container_closed(&mut self, inv: &mut PlayerInventory) -> Vec<ItemStack> {
        let mut dropped = Vec::new();
        if let Some(cursor) = inv.cursor.take() {
            dropped.push(cursor);
        }
        for slot in &mut self.input_slots {
            if let Some(stack) = slot.take() {
                dropped.push(stack);
            }
        }
        self.output_slot = None;
        self.maximum_cost = 0;
        dropped
    }
}

struct RepairContainer<'a> {
    window: &'a mut RepairWindow,
    items: &'a ItemRegistry,
    enchants: &'a crate::enchant::EnchantmentRegistry,
    creative: bool,
}

impl CraftingWindowOps for RepairContainer<'_> {
    fn slot_count(&self) -> usize {
        REPAIR_WINDOW_SLOTS
    }
    fn map_slot(&self, slot: usize) -> Option<PlayerSlot> {
        repair_window_slot(slot)
    }
    fn is_item_valid(&self, slot: usize, _stack: &ItemStack, _items: &ItemRegistry) -> bool {
        slot != 2
    }
    fn slot_stack_limit(&self, _slot: usize) -> i32 {
        STACK_LIMIT
    }
    fn is_inventory_slot(&self, slot: usize) -> bool {
        (3..REPAIR_WINDOW_SLOTS).contains(&slot)
    }
    fn can_take_stack(&self, slot: usize, creative: bool) -> bool {
        if slot == 2 {
            (creative || self.window.experience_level >= self.window.maximum_cost)
                && self.window.maximum_cost > 0
                && self.window.output_slot.is_some()
        } else {
            true
        }
    }
    fn has_craft_result(&self) -> bool {
        false
    }
    fn chest_get(&self, index: usize) -> Option<&ItemStack> {
        match index {
            0 => self.window.input_slots[0].as_ref(),
            1 => self.window.input_slots[1].as_ref(),
            2 => self.window.output_slot.as_ref(),
            _ => None,
        }
    }
    fn chest_set(&mut self, index: usize, stack: Option<ItemStack>) {
        match index {
            0 | 1 => {
                self.window.input_slots[index] = stack;
                self.window
                    .update_repair_output(self.creative, self.items, self.enchants);
            }
            2 => {
                self.window.output_slot = stack;
            }
            _ => {}
        }
    }
    fn chest_decr(&mut self, index: usize, count: i32) -> Option<ItemStack> {
        let slot = match index {
            0 => &mut self.window.input_slots[0],
            1 => &mut self.window.input_slots[1],
            2 => &mut self.window.output_slot,
            _ => return None,
        };
        let s = slot.as_mut()?;
        let taken = if s.size <= count {
            slot.take()
        } else {
            Some(s.split(count))
        };
        if index < 2 {
            self.window
                .update_repair_output(self.creative, self.items, self.enchants);
        }
        taken
    }
    fn craft_matrix(&self) -> Option<&CraftingGrid> {
        None
    }
    fn craft_matrix_mut(&mut self) -> Option<&mut CraftingGrid> {
        None
    }
    fn craft_result(&self) -> Option<&ItemStack> {
        None
    }
    fn craft_result_mut(&mut self) -> Option<&mut Option<ItemStack>> {
        None
    }
    fn sent_mut(&mut self) -> &mut Vec<Option<ItemStack>> {
        &mut self.window.sent
    }
    fn drag_mut(&mut self) -> &mut DragState {
        &mut self.window.drag
    }
    fn on_pickup_from_slot(
        &mut self,
        _inv: &mut PlayerInventory,
        slot: usize,
        creative: bool,
        _items: &ItemRegistry,
        _recipes: &CraftingManager,
        _ctx: &CraftingContext<'_>,
        _dropped: &mut Vec<(ItemStack, bool)>,
    ) {
        if slot != 2 {
            return;
        }
        if !creative {
            self.window.level_delta -= self.window.maximum_cost;
            self.window.experience_level -= self.window.maximum_cost;
        }
        self.window.input_slots[0] = None;
        self.window
            .update_repair_output(self.creative, self.items, self.enchants);
        if self.window.material_cost > 0 {
            if let Some(ref mut s1) = self.window.input_slots[1]
                && s1.size > self.window.material_cost
            {
                s1.size -= self.window.material_cost;
            } else {
                self.window.input_slots[1] = None;
            }
        } else {
            self.window.input_slots[1] = None;
        }
        self.window
            .update_repair_output(self.creative, self.items, self.enchants);
        self.window.maximum_cost = 0;
        self.window.pending_uses += 1;
    }
    fn transfer_stack_in_slot(
        &mut self,
        inv: &mut PlayerInventory,
        index: usize,
        creative: bool,
        items: &ItemRegistry,
        recipes: &CraftingManager,
        ctx: &CraftingContext<'_>,
        dropped: &mut Vec<(ItemStack, bool)>,
    ) -> Option<ItemStack> {
        let mut var5 = self.stack(inv, index)?.clone();
        let var3 = var5.clone();
        if index == 2 {
            if !self.merge_item_stack(inv, &mut var5, 3, REPAIR_WINDOW_SLOTS, true, items, recipes, ctx) {
                return None;
            }
        } else if index != 0 && index != 1 {
            if (3..REPAIR_WINDOW_SLOTS).contains(&index)
                && !self.merge_item_stack(inv, &mut var5, 0, 2, false, items, recipes, ctx)
            {
                return None;
            }
        } else if !self.merge_item_stack(
            inv,
            &mut var5,
            3,
            REPAIR_WINDOW_SLOTS,
            false,
            items,
            recipes,
            ctx,
        ) {
            return None;
        }
        if var5.size == 0 {
            self.put(inv, index, None, items, recipes, ctx);
        } else {
            self.put(inv, index, Some(var5.clone()), items, recipes, ctx);
        }
        if var5.size == var3.size {
            return None;
        }
        self.on_pickup_from_slot(inv, index, creative, items, recipes, ctx, dropped);
        Some(var3)
    }
}

fn can_add_item_to_slot(slot_stack: Option<&ItemStack>, stack: &ItemStack) -> bool {
    let Some(existing) = slot_stack else {
        return true;
    };
    existing.is_item_equal(stack) && existing.tags_equal(stack)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_matches_container_player() {
        assert_eq!(player_window_slot(5), Some(PlayerSlot::Inventory(39)));
        assert_eq!(player_window_slot(8), Some(PlayerSlot::Inventory(36)));
        assert_eq!(player_window_slot(9), Some(PlayerSlot::Inventory(9)));
        assert_eq!(player_window_slot(36), Some(PlayerSlot::Inventory(0)));
        assert_eq!(player_window_slot(44), Some(PlayerSlot::Inventory(8)));
        assert_eq!(player_window_slot(45), None);
    }

    #[test]
    fn current_stack_ignores_out_of_range_selection() {
        let mut inv = PlayerInventory::default();
        inv.main[3] = Some(ItemStack::new(1, 1, 0));
        inv.current_item = 3;
        assert!(inv.current_stack().is_some());
        inv.current_item = 9;
        assert!(inv.current_stack().is_none());
        inv.current_item = -1;
        assert!(inv.current_stack().is_none());
    }

    #[test]
    fn changes_are_sent_once() {
        let items = ItemRegistry::vanilla();
        let recipes = CraftingManager::vanilla();
        let ctx = CraftingContext::default();
        let mut inv = PlayerInventory::default();
        let mut window = PlayerWindow::default();
        assert!(window.detect_changes(&inv).is_empty());
        assert!(window.put(
            &mut inv,
            36,
            Some(ItemStack::new(1, 64, 0)),
            &items,
            &recipes,
            &ctx
        ));
        assert!(window.put(
            &mut inv,
            2,
            Some(ItemStack::new(1, 1, 0)),
            &items,
            &recipes,
            &ctx
        ));
        assert_eq!(
            window.detect_changes(&inv),
            vec![
                (2, Some(ItemStack::new(1, 1, 0))),
                (36, Some(ItemStack::new(1, 64, 0))),
            ]
        );
        assert!(window.detect_changes(&inv).is_empty());
    }
}
