//! The player's inventory (`InventoryPlayer`) and its window
//! (`ContainerPlayer`, window id 0), with the change tracking that drives
//! `S2FPacketSetSlot` (`Container.detectAndSendChanges`).
//!
//! The 2x2 crafting grid and its result slot (window slots 0..=4) are not
//! modelled yet: crafting needs `CraftingManager`, which is not ported.
//! They always read as empty; callers refuse to put items there.

use mc_core::nbt::{NbtCompound, NbtList, Tag, tag_id};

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

/// `ContainerPlayer` (window 0) as seen by its one listener, the player:
/// the stacks last sent (`inventoryItemStacks`).
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerWindow {
    sent: Vec<Option<ItemStack>>,
}

impl Default for PlayerWindow {
    fn default() -> Self {
        Self {
            sent: vec![None; PLAYER_WINDOW_SLOTS],
        }
    }
}

impl PlayerWindow {
    /// `getSlot(slot).getStack()`.
    #[must_use]
    pub fn stack(inv: &PlayerInventory, slot: usize) -> Option<&ItemStack> {
        match player_window_slot(slot)? {
            PlayerSlot::Inventory(i) => inv.get(i),
            PlayerSlot::CraftResult | PlayerSlot::CraftMatrix(_) => None,
        }
    }

    /// `putStackInSlot(slot, stack)` for an inventory-backed slot; returns
    /// `false` (and changes nothing) for the crafting slots, which are not
    /// modelled yet.
    pub fn put(inv: &mut PlayerInventory, slot: usize, stack: Option<ItemStack>) -> bool {
        match player_window_slot(slot) {
            Some(PlayerSlot::Inventory(i)) => {
                inv.set(i, stack);
                true
            }
            _ => false,
        }
    }

    /// `getInventory()`: every slot, in window order.
    #[must_use]
    pub fn contents(inv: &PlayerInventory) -> Vec<Option<ItemStack>> {
        (0..PLAYER_WINDOW_SLOTS)
            .map(|s| Self::stack(inv, s).cloned())
            .collect()
    }

    /// `detectAndSendChanges` for the player listener: remembers every
    /// changed slot and returns those `EntityPlayerMP.sendSlotContents`
    /// sends (all but the crafting result).
    pub fn detect_changes(&mut self, inv: &PlayerInventory) -> Vec<(i16, Option<ItemStack>)> {
        let mut changed = Vec::new();
        for (slot, sent) in self.sent.iter_mut().enumerate() {
            let current = Self::stack(inv, slot);
            if sent.as_ref() != current {
                *sent = current.cloned();
                if slot != 0 {
                    changed.push((slot as i16, current.cloned()));
                }
            }
        }
        changed
    }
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
        let mut inv = PlayerInventory::default();
        let mut window = PlayerWindow::default();
        assert!(window.detect_changes(&inv).is_empty());
        assert!(PlayerWindow::put(
            &mut inv,
            36,
            Some(ItemStack::new(1, 64, 0))
        ));
        assert!(!PlayerWindow::put(
            &mut inv,
            2,
            Some(ItemStack::new(1, 1, 0))
        ));
        assert_eq!(
            window.detect_changes(&inv),
            vec![(36, Some(ItemStack::new(1, 64, 0)))]
        );
        assert!(window.detect_changes(&inv).is_empty());
    }
}
