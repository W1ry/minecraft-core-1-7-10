//! The player's inventory window on the server: login sync
//! (`onCraftGuiOpened`), per-tick change detection, and the
//! `NetHandlerPlayServer` handlers for `C09PacketHeldItemChange`,
//! `C0DPacketCloseWindow`, `C0EPacketClickWindow`,
//! `C0FPacketConfirmTransaction`, and `C10PacketCreativeInventoryAction`.

use mc_protocol::packets::play::clientbound;
use mc_protocol::packets::play::serverbound::{
    ClickWindow, CloseWindow, ConfirmTransaction, CreativeInventoryAction, EnchantItem,
};
use mc_protocol::types::{GameType, ItemStackWire};
use mc_world::inventory::{
    BrewingStandWindow, ChestInv, ChestInvMut, ChestWindow, DispenserWindow, EnchantmentWindow,
    EnderInventory, FurnaceWindow, HOTBAR_SIZE, PLAYER_WINDOW_SLOTS, WorkbenchWindow,
};
use mc_world::{CraftingContext, CraftingManager, ItemRegistry, ItemStack};
use tracing::warn;

use crate::player::Player;
use crate::world::World;

/// Which non-0 container is open (`EntityPlayerMP.openContainer`).
#[derive(Debug, Clone)]
pub enum OpenKind {
    /// `ContainerWorkbench`.
    Workbench(WorkbenchWindow),
    /// `ContainerChest` (27 or 54 slots).
    Chest(ChestWindow),
    /// `ContainerFurnace` (3 furnace slots).
    Furnace(FurnaceWindow),
    /// `ContainerDispenser` (9 dispenser or dropper slots).
    Dispenser(DispenserWindow),
    /// `ContainerChest` over the player's `InventoryEnderChest` (27 slots).
    EnderChest(ChestWindow),
    /// `ContainerEnchantment` (1 enchanting slot).
    Enchantment(EnchantmentWindow),
    /// `ContainerBrewingStand` (4 brewing stand slots).
    BrewingStand(BrewingStandWindow),
}

/// An open non-0 container window (`EntityPlayerMP.openContainer`).
#[derive(Debug, Clone)]
pub struct OpenContainer {
    /// Window id (`1..=100`).
    pub window_id: u8,
    /// The open container.
    pub kind: OpenKind,
}

/// `writeItemStackToBuffer` fields of `stack`.
#[must_use]
pub fn wire_stack(stack: Option<&ItemStack>, items: &ItemRegistry) -> Option<ItemStackWire> {
    stack.map(|s| {
        let w = s.to_wire(items);
        ItemStackWire {
            item_id: w.item_id,
            count: w.count,
            damage: w.damage,
            tag: w.tag,
        }
    })
}

/// What a creative action did (for tests and logging).
#[derive(Debug, Clone, PartialEq)]
pub enum CreativeOutcome {
    /// Not in creative mode: ignored.
    NotCreative,
    /// The slot now holds the stack (or is cleared).
    Placed,
    /// A drop (`slot < 0`) within the spam threshold: the stack (none for
    /// an empty one) for the server to drop.
    Dropped(Option<ItemStack>),
    /// Rejected by vanilla's checks (unknown item, bad size, bad slot, or
    /// drop spam).
    Ignored,
}

impl Player {
    /// `EntityPlayerMP.getNextWindowId()`: cycles `1..=100`.
    pub fn next_window_id(&mut self) -> u8 {
        self.current_window_id = self.current_window_id % 100 + 1;
        self.current_window_id
    }

    /// Window id of `openContainer` (`0` for `inventoryContainer`).
    #[must_use]
    pub fn active_window_id(&self) -> u8 {
        self.open_container.as_ref().map_or(0, |c| c.window_id)
    }

    fn active_can_craft(&self) -> bool {
        match &self.open_container {
            Some(c) => match &c.kind {
                OpenKind::Workbench(w) => w.can_craft,
                OpenKind::Chest(ch) => ch.can_craft,
                OpenKind::Furnace(fu) => fu.can_craft,
                OpenKind::Dispenser(d) => d.can_craft,
                OpenKind::EnderChest(ch) => ch.can_craft,
                OpenKind::Enchantment(en) => en.can_craft,
                OpenKind::BrewingStand(bs) => bs.can_craft,
            },
            None => self.window.can_craft,
        }
    }

    fn set_active_can_craft(&mut self, can_craft: bool) {
        match &mut self.open_container {
            Some(c) => match &mut c.kind {
                OpenKind::Workbench(w) => w.can_craft = can_craft,
                OpenKind::Chest(ch) => ch.can_craft = can_craft,
                OpenKind::Furnace(fu) => fu.can_craft = can_craft,
                OpenKind::Dispenser(d) => d.can_craft = can_craft,
                OpenKind::EnderChest(ch) => ch.can_craft = can_craft,
                OpenKind::Enchantment(en) => en.can_craft = can_craft,
                OpenKind::BrewingStand(bs) => bs.can_craft = can_craft,
            },
            None => self.window.can_craft = can_craft,
        }
    }

    /// `EntityPlayerMP.displayGUIWorkbench(x, y, z)`: sends `S2D` (type 1,
    /// `"Crafting"`, 9 slots, `useProvidedTitle = true`), opens `ContainerWorkbench`,
    /// and runs `onCraftGuiOpened` (`S30` + cursor `S2F` + `detectAndSendChanges`).
    pub fn display_gui_workbench(
        &mut self,
        x: i32,
        y: i32,
        z: i32,
        crafting_table_id: u16,
        items: &ItemRegistry,
    ) {
        let window_id = self.next_window_id();
        self.connection.send(clientbound::OpenWindow {
            window_id,
            inventory_type: 1,
            window_title: "Crafting".to_owned(),
            slot_count: 9,
            use_provided_title: true,
            entity_id: None,
        });
        let wb = WorkbenchWindow::new(x, y, z, crafting_table_id);
        let stacks = wb
            .contents(&self.inventory)
            .iter()
            .map(|s| wire_stack(s.as_ref(), items))
            .collect();
        self.open_container = Some(OpenContainer {
            window_id,
            kind: OpenKind::Workbench(wb),
        });
        self.connection
            .send(clientbound::WindowItems { window_id, stacks });
        self.connection.send(clientbound::SetSlot {
            window_id: -1,
            slot: -1,
            stack: wire_stack(self.inventory.cursor.as_ref(), items),
        });
        self.sync_inventory_window_inner(None, items);
    }

    /// `EntityPlayerMP.displayGUIChest(inv)`: sends `S2D` (type 0,
    /// `inventory_name`, `27` or `54` slots, `use_provided_title`), opens
    /// `ContainerChest`, increments `numPlayersUsing`, and runs `onCraftGuiOpened`.
    pub fn display_gui_chest(
        &mut self,
        world: &mut World,
        upper: (i32, i32, i32),
        lower: Option<(i32, i32, i32)>,
        items: &ItemRegistry,
    ) -> Vec<ItemStack> {
        let mut dropped = Vec::new();
        if self.open_container.is_some() {
            dropped = self.close_screen(world);
        }
        let Some((window_title, use_provided_title, slot_count)) =
            world.open_chest_tiles(upper, lower)
        else {
            return dropped;
        };
        let window_id = self.next_window_id();
        self.connection.send(clientbound::OpenWindow {
            window_id,
            inventory_type: 0,
            window_title,
            slot_count,
            use_provided_title,
            entity_id: None,
        });
        let chest_win = ChestWindow::new(upper, lower);
        let stacks = world
            .chest_inv(upper, lower)
            .map(|inv| {
                chest_win
                    .contents(&self.inventory, inv)
                    .into_iter()
                    .map(|s| wire_stack(s.as_ref(), items))
                    .collect()
            })
            .unwrap_or_default();
        self.open_container = Some(OpenContainer {
            window_id,
            kind: OpenKind::Chest(chest_win),
        });
        self.connection
            .send(clientbound::WindowItems { window_id, stacks });
        self.connection.send(clientbound::SetSlot {
            window_id: -1,
            slot: -1,
            stack: wire_stack(self.inventory.cursor.as_ref(), items),
        });
        self.sync_inventory_window(world, items);
        dropped
    }

    /// `BlockEnderChest.onBlockActivated` on the server:
    /// `InventoryEnderChest.setChestTileEntity(tile)`, then
    /// `EntityPlayerMP.displayGUIChest(InventoryEnderChest)`: an open
    /// container closes first (with the new tile already associated), then
    /// `S2D` (type 0, `"container.enderchest"`, 27 slots, not custom) and
    /// `ContainerChest`, whose `openChest` counts the player in.
    pub fn display_gui_ender_chest(
        &mut self,
        world: &mut World,
        pos: (i32, i32, i32),
        serial: u64,
        items: &ItemRegistry,
    ) -> Vec<ItemStack> {
        self.ender_inventory.associated = Some((pos, serial));
        let mut dropped = Vec::new();
        if self.open_container.is_some() {
            dropped = self.close_screen(world);
        }
        let window_id = self.next_window_id();
        self.connection.send(clientbound::OpenWindow {
            window_id,
            inventory_type: 0,
            window_title: EnderInventory::NAME.to_owned(),
            slot_count: 27,
            use_provided_title: false,
            entity_id: None,
        });
        // new ContainerChest(inventory, enderInventory): openChest.
        if let Some((p, s)) = self.ender_inventory.associated {
            world.open_ender_chest_tile(p, s);
        }
        let chest_win = ChestWindow::new(pos, None);
        let stacks = chest_win
            .contents(&self.inventory, ChestInv::Single(&self.ender_inventory.slots))
            .into_iter()
            .map(|s| wire_stack(s.as_ref(), items))
            .collect();
        self.open_container = Some(OpenContainer {
            window_id,
            kind: OpenKind::EnderChest(chest_win),
        });
        self.connection.send(clientbound::WindowItems { window_id, stacks });
        self.connection.send(clientbound::SetSlot {
            window_id: -1,
            slot: -1,
            stack: wire_stack(self.inventory.cursor.as_ref(), items),
        });
        self.sync_inventory_window(world, items);
        dropped
    }

    /// `InventoryEnderChest.closeChest()`: the associated tile counts the
    /// player out, and the association ends.
    fn close_ender_inventory(&mut self, world: &mut World) {
        if let Some((pos, serial)) = self.ender_inventory.associated.take() {
            world.close_ender_chest_tile(pos, serial);
        }
    }

    /// `ContainerChest.canInteractWith` for the ender chest window
    /// (`InventoryEnderChest.isUseableByPlayer`): with an associated tile,
    /// it must still be in the world and within 8 blocks.
    #[must_use]
    pub fn can_use_ender_inventory(&self, world: &World) -> bool {
        match self.ender_inventory.associated {
            Some((pos, serial)) => mc_world::tile::EnderChestTile::usable_by(
                world.ender_chest_serial(pos) == Some(serial),
                pos,
                self.pos,
            ),
            None => true,
        }
    }

    /// `EntityPlayerMP.func_146101_a(TileEntityFurnace)`: sends `S2D` (type 2,
    /// `inventory_name`, `3` slots, `use_provided_title`), opens
    /// `ContainerFurnace`, and runs `onCraftGuiOpened` (`S30`, cursor `S2F`,
    /// initial `S31` properties 0/1/2, and `detectAndSendChanges`).
    pub fn display_gui_furnace(
        &mut self,
        world: &mut World,
        pos: (i32, i32, i32),
        items: &ItemRegistry,
    ) -> Vec<ItemStack> {
        let mut dropped = Vec::new();
        if self.open_container.is_some() {
            dropped = self.close_screen(world);
        }
        let Some(tile) = world.furnace_tile(pos) else {
            return dropped;
        };
        let window_title = tile.inventory_name().to_owned();
        let use_provided_title = tile.is_custom_name();
        let window_id = self.next_window_id();
        self.connection.send(clientbound::OpenWindow {
            window_id,
            inventory_type: 2,
            window_title,
            slot_count: 3,
            use_provided_title,
            entity_id: None,
        });
        let mut furnace_win = FurnaceWindow::new(pos);
        let stacks = furnace_win
            .contents(&self.inventory, tile)
            .into_iter()
            .map(|s| wire_stack(s.as_ref(), items))
            .collect();
        let props = furnace_win.initial_properties(tile);
        self.open_container = Some(OpenContainer {
            window_id,
            kind: OpenKind::Furnace(furnace_win),
        });
        self.connection
            .send(clientbound::WindowItems { window_id, stacks });
        self.connection.send(clientbound::SetSlot {
            window_id: -1,
            slot: -1,
            stack: wire_stack(self.inventory.cursor.as_ref(), items),
        });
        for (property, value) in props {
            self.connection.send(clientbound::WindowProperty {
                window_id,
                property,
                value,
            });
        }
        self.sync_inventory_window(world, items);
        dropped
    }

    /// `EntityPlayerMP.func_146102_a(TileEntityDispenser)`: sends `S2D` (type
    /// 3 for a dispenser, 10 for a dropper, `inventory_name`, 9 slots,
    /// `isCustomInventoryName`), opens `ContainerDispenser` (in place of
    /// whatever was open, without closing it, as vanilla does), and runs
    /// `onCraftGuiOpened`.
    pub fn display_gui_dispenser(
        &mut self,
        world: &mut World,
        pos: (i32, i32, i32),
        items: &ItemRegistry,
    ) {
        let Some(tile) = world.dispenser_tile(pos) else {
            return;
        };
        let window_id = self.next_window_id();
        self.connection.send(clientbound::OpenWindow {
            window_id,
            inventory_type: if tile.dropper { 10 } else { 3 },
            window_title: tile.inventory_name().to_owned(),
            slot_count: 9,
            use_provided_title: tile.is_custom_name(),
            entity_id: None,
        });
        let window = DispenserWindow::new(pos, tile.serial);
        let stacks = window
            .contents(&self.inventory, tile)
            .into_iter()
            .map(|s| wire_stack(s.as_ref(), items))
            .collect();
        self.open_container = Some(OpenContainer {
            window_id,
            kind: OpenKind::Dispenser(window),
        });
        self.connection
            .send(clientbound::WindowItems { window_id, stacks });
        self.connection.send(clientbound::SetSlot {
            window_id: -1,
            slot: -1,
            stack: wire_stack(self.inventory.cursor.as_ref(), items),
        });
        self.sync_inventory_window(world, items);
    }

    /// `EntityPlayerMP.displayGUIEnchantment(x, y, z, customName)`: sends
    /// `S2D` (type 4, `customName` or `""`, 9 slots, `useProvidedTitle =
    /// customName.is_some()`), opens `ContainerEnchantment`, and runs
    /// `onCraftGuiOpened`.
    pub fn display_gui_enchantment(
        &mut self,
        world: &World,
        pos: (i32, i32, i32),
        custom_name: Option<String>,
        items: &ItemRegistry,
    ) {
        let window_id = self.next_window_id();
        let use_provided_title = custom_name.is_some();
        let window_title = custom_name.unwrap_or_default();
        self.connection.send(clientbound::OpenWindow {
            window_id,
            inventory_type: 4,
            window_title,
            slot_count: 9,
            use_provided_title,
            entity_id: None,
        });
        let table_id = world.blocks().id_from_name("enchanting_table").unwrap_or(116);
        let bookshelf_id = world.blocks().id_from_name("bookshelf").unwrap_or(47);
        let ench_win = EnchantmentWindow::new(pos, table_id, bookshelf_id);
        let stacks = ench_win
            .contents(&self.inventory)
            .into_iter()
            .map(|s| wire_stack(s.as_ref(), items))
            .collect();
        let props = ench_win.initial_properties();
        self.open_container = Some(OpenContainer {
            window_id,
            kind: OpenKind::Enchantment(ench_win),
        });
        self.connection.send(clientbound::WindowItems { window_id, stacks });
        self.connection.send(clientbound::SetSlot {
            window_id: -1,
            slot: -1,
            stack: wire_stack(self.inventory.cursor.as_ref(), items),
        });
        for (property, value) in props {
            self.connection.send(clientbound::WindowProperty {
                window_id,
                property,
                value,
            });
        }
        self.sync_inventory_window_inner(Some(world), items);
    }

    /// `EntityPlayerMP.closeScreen()`: sends `S2EPacketCloseWindow` and
    /// closes the container, returning any dropped items.
    pub fn close_screen(&mut self, world: &mut World) -> Vec<ItemStack> {
        let window_id = self.active_window_id();
        self.connection.send(clientbound::CloseWindow { window_id });
        self.close_container(world)
    }

    /// `EntityPlayerMP.closeContainer()`: closes the open container (or
    /// window 0), drops its crafting grid and cursor, and resets `openContainer`.
    pub fn close_container(&mut self, world: &mut World) -> Vec<ItemStack> {
        match self.open_container.take() {
            Some(mut open) => match &mut open.kind {
                OpenKind::Workbench(wb) => wb.on_container_closed(&mut self.inventory),
                OpenKind::Chest(ch) => {
                    let dropped = ch.on_container_closed(&mut self.inventory);
                    world.close_chest_tiles(ch.upper, ch.lower);
                    dropped
                }
                OpenKind::Furnace(fu) => fu.on_container_closed(&mut self.inventory),
                OpenKind::Dispenser(d) => d.on_container_closed(&mut self.inventory),
                OpenKind::EnderChest(ch) => {
                    let dropped = ch.on_container_closed(&mut self.inventory);
                    self.close_ender_inventory(world);
                    dropped
                }
                OpenKind::Enchantment(en) => en.on_container_closed(&mut self.inventory),
                OpenKind::BrewingStand(bs) => bs.on_container_closed(&mut self.inventory),
            },
            None => self.window.on_container_closed(&mut self.inventory),
        }
    }

    /// `EntityPlayer.setDead`: the inventory window closes (the cursor and
    /// the 2x2 grid fall out), then the open container (its grid / chest).
    pub fn close_on_set_dead(&mut self, world: &mut World) -> Vec<ItemStack> {
        let mut dropped = self.window.on_container_closed(&mut self.inventory);
        if let Some(mut open) = self.open_container.take() {
            match &mut open.kind {
                OpenKind::Workbench(wb) => {
                    dropped.extend(wb.on_container_closed(&mut self.inventory));
                }
                OpenKind::Chest(ch) => {
                    dropped.extend(ch.on_container_closed(&mut self.inventory));
                    world.close_chest_tiles(ch.upper, ch.lower);
                }
                OpenKind::Furnace(fu) => {
                    dropped.extend(fu.on_container_closed(&mut self.inventory));
                }
                OpenKind::Dispenser(d) => {
                    dropped.extend(d.on_container_closed(&mut self.inventory));
                }
                OpenKind::EnderChest(ch) => {
                    dropped.extend(ch.on_container_closed(&mut self.inventory));
                    self.close_ender_inventory(world);
                }
                OpenKind::Enchantment(en) => {
                    dropped.extend(en.on_container_closed(&mut self.inventory));
                }
                OpenKind::BrewingStand(bs) => {
                    dropped.extend(bs.on_container_closed(&mut self.inventory));
                }
            }
        }
        dropped
    }

    /// `onCraftGuiOpened` for the inventory window: every slot (`S30`),
    /// the cursor stack, then the per-slot changes.
    pub fn send_inventory_window(&mut self, items: &ItemRegistry) {
        let stacks = self
            .window
            .contents(&self.inventory)
            .iter()
            .map(|s| wire_stack(s.as_ref(), items))
            .collect();
        self.connection.send(clientbound::WindowItems {
            window_id: 0,
            stacks,
        });
        self.connection.send(clientbound::SetSlot {
            window_id: -1,
            slot: -1,
            stack: wire_stack(self.inventory.cursor.as_ref(), items),
        });
        self.sync_inventory_window_inner(None, items);
    }

    /// `Container.detectAndSendChanges` (from `EntityPlayerMP.onUpdate`).
    pub fn sync_inventory_window(&mut self, world: &World, items: &ItemRegistry) {
        self.sync_inventory_window_inner(Some(world), items);
    }

    /// `EntityPlayerMP.func_146098_a(TileEntityBrewingStand)`: sends `S2D`
    /// (type 5, `inventory_name`, `4` slots, `isCustomInventoryName`), opens
    /// `ContainerBrewingStand` (replacing any open container without closing
    /// it, as vanilla does), and runs `onCraftGuiOpened` (`S30`, cursor `S2F`,
    /// initial `S31` property 0 = `brewTime`, and `detectAndSendChanges`).
    pub fn display_gui_brewing_stand(
        &mut self,
        world: &World,
        pos: (i32, i32, i32),
        items: &ItemRegistry,
    ) {
        let Some(tile) = world.brewing_stand_tile(pos) else {
            return;
        };
        let window_title = tile.inventory_name().to_owned();
        let use_provided_title = tile.is_custom_name();
        let window_id = self.next_window_id();
        self.connection.send(clientbound::OpenWindow {
            window_id,
            inventory_type: 5,
            window_title,
            slot_count: 4,
            use_provided_title,
            entity_id: None,
        });
        let mut bs_win = BrewingStandWindow::new(pos);
        let stacks = bs_win
            .contents(&self.inventory, tile)
            .into_iter()
            .map(|s| wire_stack(s.as_ref(), items))
            .collect();
        let prop = bs_win.initial_property(tile);
        self.open_container = Some(OpenContainer {
            window_id,
            kind: OpenKind::BrewingStand(bs_win),
        });
        self.connection
            .send(clientbound::WindowItems { window_id, stacks });
        self.connection.send(clientbound::SetSlot {
            window_id: -1,
            slot: -1,
            stack: wire_stack(self.inventory.cursor.as_ref(), items),
        });
        self.connection.send(clientbound::WindowProperty {
            window_id,
            property: prop.0,
            value: prop.1,
        });
        self.sync_inventory_window_inner(Some(world), items);
    }

    fn sync_inventory_window_inner(&mut self, world: Option<&World>, items: &ItemRegistry) {
        let window_id = self.active_window_id();
        let mut prop_changes = Vec::new();
        let changes = match &mut self.open_container {
            Some(c) => match &mut c.kind {
                OpenKind::Workbench(wb) => wb.detect_changes(&self.inventory),
                OpenKind::Chest(ch) => {
                    if let Some(inv) = world.and_then(|w| w.chest_inv(ch.upper, ch.lower)) {
                        ch.detect_changes(&self.inventory, inv)
                    } else {
                        Vec::new()
                    }
                }
                OpenKind::Furnace(fu) => {
                    if let Some(tile) = world.and_then(|w| w.furnace_tile(fu.pos)) {
                        let ch = fu.detect_changes(&self.inventory, tile);
                        prop_changes = ch.properties;
                        ch.slots
                    } else {
                        Vec::new()
                    }
                }
                OpenKind::Dispenser(d) => match world.and_then(|w| w.dispenser_tile(d.pos)) {
                    Some(tile) => d.detect_changes(&self.inventory, tile),
                    None => Vec::new(),
                },
                OpenKind::EnderChest(ch) => ch.detect_changes(
                    &self.inventory,
                    ChestInv::Single(&self.ender_inventory.slots),
                ),
                OpenKind::Enchantment(en) => {
                    let ch = en.detect_changes(&self.inventory);
                    prop_changes = ch.properties.to_vec();
                    ch.slots
                }
                OpenKind::BrewingStand(bs) => {
                    if let Some(tile) = world.and_then(|w| w.brewing_stand_tile(bs.pos)) {
                        let ch = bs.detect_changes(&self.inventory, tile);
                        prop_changes = ch.properties;
                        ch.slots
                    } else {
                        Vec::new()
                    }
                }
            },
            None => self.window.detect_changes(&self.inventory),
        };
        for (slot, stack) in changes {
            self.connection.send(clientbound::SetSlot {
                window_id: window_id as i8,
                slot,
                stack: wire_stack(stack.as_ref(), items),
            });
        }
        for (property, value) in prop_changes {
            self.connection.send(clientbound::WindowProperty {
                window_id,
                property,
                value,
            });
        }
    }

    /// `processHeldItemChange`.
    pub fn handle_held_item_change(&mut self, slot: i16) {
        if (0..HOTBAR_SIZE as i16).contains(&slot) {
            self.inventory.current_item = i32::from(slot);
        } else {
            warn!("{} tried to set an invalid carried item", self.name());
        }
    }

    /// `processClickWindow` for the open container (`openContainer` or window 0).
    /// Returns any items dropped into the world (`(stack, drop_around)`).
    pub fn handle_click_window(
        &mut self,
        world: &mut World,
        packet: &ClickWindow,
        items: &ItemRegistry,
        recipes: &CraftingManager,
    ) -> Vec<(ItemStack, bool)> {
        let window_id = self.active_window_id();
        if packet.window_id != window_id as i8 || !self.active_can_craft() {
            return Vec::new();
        }
        let expected = match &packet.clicked_item {
            None => Some(None),
            Some(w) => {
                ItemStack::from_wire(w.item_id, w.count, w.damage, w.tag.clone(), items).map(Some)
            }
        };
        let creative = self.game_type == GameType::Creative;
        let ctx = CraftingContext::default();
        let result = match &mut self.open_container {
            Some(c) => match &mut c.kind {
                OpenKind::Workbench(wb) => wb.slot_click(
                    &mut self.inventory,
                    i32::from(packet.slot),
                    i32::from(packet.button),
                    i32::from(packet.mode),
                    creative,
                    items,
                    recipes,
                    &ctx,
                ),
                OpenKind::Chest(ch) => {
                    let Some(chest_inv) = world.chest_inv_mut(ch.upper, ch.lower) else {
                        return Vec::new();
                    };
                    let res = ch.slot_click(
                        &mut self.inventory,
                        chest_inv,
                        i32::from(packet.slot),
                        i32::from(packet.button),
                        i32::from(packet.mode),
                        creative,
                        items,
                    );
                    world.mark_chest_modified(ch.upper, ch.lower);
                    world.notify_comparators(ch.upper);
                    if let Some(lower) = ch.lower {
                        world.notify_comparators(lower);
                    }
                    res
                }
                OpenKind::EnderChest(ch) => ch.slot_click(
                    &mut self.inventory,
                    ChestInvMut::Single(&mut self.ender_inventory.slots),
                    i32::from(packet.slot),
                    i32::from(packet.button),
                    i32::from(packet.mode),
                    creative,
                    items,
                ),
                OpenKind::Furnace(fu) => {
                    let pos = fu.pos;
                    let Some(mut tile) = world.furnace_tile(pos).cloned() else {
                        return Vec::new();
                    };
                    let res = {
                        let blocks = world.blocks();
                        let furnace_recipes = &world.furnace_recipes;
                        let mut rand = mc_core::JavaRandom::new(world.total_time ^ 0x5EED_F00D);
                        fu.slot_click(
                            &mut self.inventory,
                            &mut tile,
                            i32::from(packet.slot),
                            i32::from(packet.button),
                            i32::from(packet.mode),
                            creative,
                            items,
                            blocks,
                            furnace_recipes,
                            &mut rand,
                        )
                    };
                    if let Some(slot_tile) = world.furnace_tile_mut(pos) {
                        *slot_tile = tile;
                    }
                    world.notify_comparators(pos);
                    res
                }
                OpenKind::Dispenser(d) => {
                    let pos = d.pos;
                    let Some(tile) = world.dispenser_tile_mut(pos) else {
                        return Vec::new();
                    };
                    let res = d.slot_click(
                        &mut self.inventory,
                        tile,
                        i32::from(packet.slot),
                        i32::from(packet.button),
                        i32::from(packet.mode),
                        creative,
                        items,
                    );
                    // Slot.onSlotChanged / decrStackSize: markDirty.
                    world.notify_comparators(pos);
                    res
                }
                OpenKind::Enchantment(en) => en.slot_click(
                    &mut self.inventory,
                    world.chunk_map(),
                    i32::from(packet.slot),
                    i32::from(packet.button),
                    i32::from(packet.mode),
                    creative,
                    items,
                    recipes,
                    &ctx,
                ),
                OpenKind::BrewingStand(bs) => {
                    let pos = bs.pos;
                    let Some(tile) = world.brewing_stand_tile_mut(pos) else {
                        return Vec::new();
                    };
                    let res = bs.slot_click(
                        &mut self.inventory,
                        tile,
                        i32::from(packet.slot),
                        i32::from(packet.button),
                        i32::from(packet.mode),
                        creative,
                        items,
                    );
                    world.notify_comparators(pos);
                    res
                }
            },
            None => self.window.slot_click(
                &mut self.inventory,
                i32::from(packet.slot),
                i32::from(packet.button),
                i32::from(packet.mode),
                creative,
                items,
                recipes,
                &ctx,
            ),
        };
        for xp in result.xp_orbs {
            world.spawn_xp((self.pos.0, self.pos.1 + 0.5, self.pos.2 + 0.5), xp);
        }
        let matches = expected == Some(result.clicked_item);
        if matches {
            self.connection.send(clientbound::ConfirmTransaction {
                window_id: packet.window_id as u8,
                action_number: packet.action_number,
                accepted: true,
            });
            match &mut self.open_container {
                Some(c) => match &mut c.kind {
                    OpenKind::Workbench(wb) => wb.sync_sent(&self.inventory),
                    OpenKind::Chest(ch) => {
                        if let Some(inv) = world.chest_inv(ch.upper, ch.lower) {
                            ch.sync_sent(&self.inventory, inv);
                        }
                    }
                    OpenKind::Furnace(fu) => {
                        if let Some(tile) = world.furnace_tile(fu.pos) {
                            fu.sync_sent(&self.inventory, tile);
                        }
                    }
                    OpenKind::Dispenser(d) => {
                        if let Some(tile) = world.dispenser_tile(d.pos) {
                            d.sync_sent(&self.inventory, tile);
                        }
                    }
                    OpenKind::EnderChest(ch) => ch.sync_sent(
                        &self.inventory,
                        ChestInv::Single(&self.ender_inventory.slots),
                    ),
                    OpenKind::Enchantment(en) => en.sync_sent(&self.inventory),
                    OpenKind::BrewingStand(bs) => {
                        if let Some(tile) = world.brewing_stand_tile(bs.pos) {
                            bs.sync_sent(&self.inventory, tile);
                        }
                    }
                },
                None => self.window.sync_sent(&self.inventory),
            }
        } else {
            self.pending_transaction = Some((window_id, packet.action_number));
            self.connection.send(clientbound::ConfirmTransaction {
                window_id: packet.window_id as u8,
                action_number: packet.action_number,
                accepted: false,
            });
            let stacks = match &mut self.open_container {
                Some(c) => match &mut c.kind {
                    OpenKind::Workbench(wb) => {
                        wb.can_craft = false;
                        wb.contents(&self.inventory)
                            .iter()
                            .map(|s| wire_stack(s.as_ref(), items))
                            .collect()
                    }
                    OpenKind::Chest(ch) => {
                        ch.can_craft = false;
                        world
                            .chest_inv(ch.upper, ch.lower)
                            .map(|inv| {
                                ch.contents(&self.inventory, inv)
                                    .iter()
                                    .map(|s| wire_stack(s.as_ref(), items))
                                    .collect()
                            })
                            .unwrap_or_default()
                    }
                    OpenKind::EnderChest(ch) => {
                        ch.can_craft = false;
                        ch.contents(&self.inventory, ChestInv::Single(&self.ender_inventory.slots))
                            .iter()
                            .map(|s| wire_stack(s.as_ref(), items))
                            .collect()
                    }
                    OpenKind::Furnace(fu) => {
                        fu.can_craft = false;
                        world
                            .furnace_tile(fu.pos)
                            .map(|tile| {
                                fu.contents(&self.inventory, tile)
                                    .iter()
                                    .map(|s| wire_stack(s.as_ref(), items))
                                    .collect()
                            })
                            .unwrap_or_default()
                    }
                    OpenKind::Dispenser(d) => {
                        d.can_craft = false;
                        world
                            .dispenser_tile(d.pos)
                            .map(|tile| {
                                d.contents(&self.inventory, tile)
                                    .iter()
                                    .map(|s| wire_stack(s.as_ref(), items))
                                    .collect()
                            })
                            .unwrap_or_default()
                    }
                    OpenKind::Enchantment(en) => {
                        en.can_craft = false;
                        en.contents(&self.inventory)
                            .iter()
                            .map(|s| wire_stack(s.as_ref(), items))
                            .collect()
                    }
                    OpenKind::BrewingStand(bs) => {
                        bs.can_craft = false;
                        world
                            .brewing_stand_tile(bs.pos)
                            .map(|tile| {
                                bs.contents(&self.inventory, tile)
                                    .iter()
                                    .map(|s| wire_stack(s.as_ref(), items))
                                    .collect()
                            })
                            .unwrap_or_default()
                    }
                },
                None => {
                    self.window.can_craft = false;
                    self.window
                        .contents(&self.inventory)
                        .iter()
                        .map(|s| wire_stack(s.as_ref(), items))
                        .collect()
                }
            };
            self.connection
                .send(clientbound::WindowItems { window_id, stacks });
            self.connection.send(clientbound::SetSlot {
                window_id: -1,
                slot: -1,
                stack: wire_stack(self.inventory.cursor.as_ref(), items),
            });
        }
        result.dropped
    }

    /// `processCloseWindow`: closes the container and returns any dropped
    /// items (crafting grid + cursor).
    pub fn handle_close_window(
        &mut self,
        world: &mut World,
        _packet: &CloseWindow,
    ) -> Vec<ItemStack> {
        self.close_container(world)
    }

    /// `processConfirmTransaction`: re-enables crafting after a rejected
    /// `C0E` is acknowledged.
    pub fn handle_confirm_transaction(&mut self, packet: &ConfirmTransaction) {
        let window_id = self.active_window_id();
        if packet.window_id as u8 == window_id
            && self.pending_transaction == Some((window_id, packet.uid))
            && !self.active_can_craft()
        {
            self.set_active_can_craft(true);
        }
    }

    /// `NetHandlerPlayServer.processEnchantItem` (`C11PacketEnchantItem`).
    pub fn handle_enchant_item(
        &mut self,
        world: &mut World,
        packet: &EnchantItem,
        items: &ItemRegistry,
    ) {
        let creative = self.game_type == GameType::Creative;
        let xp_level = self.experience_level;
        let Some(open) = self.open_container.as_mut() else {
            return;
        };
        if i32::from(open.window_id) != i32::from(packet.window_id) {
            return;
        }
        let OpenKind::Enchantment(en) = &mut open.kind else {
            return;
        };
        if !en.can_craft {
            return;
        }
        let outcome = en.enchant_item(
            i32::from(packet.button),
            xp_level,
            creative,
            world.chunk_map(),
            items,
            &world.enchantments,
        );
        if outcome.xp_level_delta != 0 {
            self.add_experience_level(outcome.xp_level_delta, world);
        }
        self.sync_inventory_window(world, items);
    }

    /// `processCreativeInventoryAction`.
    pub fn handle_creative_action(
        &mut self,
        action: &CreativeInventoryAction,
        items: &ItemRegistry,
        recipes: &CraftingManager,
    ) -> CreativeOutcome {
        if self.game_type != GameType::Creative {
            return CreativeOutcome::NotCreative;
        }
        let drop = action.slot < 0;
        // readItemStackFromBuffer: an unknown id gives a stack without item.
        let (known, stack) = match &action.stack {
            None => (true, None),
            Some(w) => {
                match ItemStack::from_wire(w.item_id, w.count, w.damage, w.tag.clone(), items) {
                    Some(s) => (true, Some(s)),
                    None => (false, None),
                }
            }
        };
        let valid = stack
            .as_ref()
            .is_none_or(|s| s.damage() >= 0 && s.size <= 64 && s.size > 0);
        let in_window = action.slot >= 1 && (action.slot as usize) < PLAYER_WINDOW_SLOTS;
        if in_window && known && valid {
            let slot = action.slot as usize;
            let _ = self.window.put(
                &mut self.inventory,
                slot,
                stack,
                items,
                recipes,
                &CraftingContext::default(),
            );
            self.window.can_craft = true;
            CreativeOutcome::Placed
        } else if drop && known && valid && self.item_drop_threshold < 200 {
            self.item_drop_threshold += 20;
            CreativeOutcome::Dropped(stack)
        } else {
            CreativeOutcome::Ignored
        }
    }
}
