//! The player's inventory window on the server: login sync
//! (`onCraftGuiOpened`), per-tick change detection, and the
//! `NetHandlerPlayServer` handlers for `C09PacketHeldItemChange`,
//! `C0DPacketCloseWindow`, `C0EPacketClickWindow`,
//! `C0FPacketConfirmTransaction`, and `C10PacketCreativeInventoryAction`.

use mc_protocol::packets::play::clientbound;
use mc_protocol::packets::play::serverbound::{
    ClickWindow, CloseWindow, ConfirmTransaction, CreativeInventoryAction,
};
use mc_protocol::types::{GameType, ItemStackWire};
use mc_world::inventory::{Container, HOTBAR_SIZE, PLAYER_WINDOW_SLOTS, WorkbenchWindow};
use mc_world::{CraftingContext, CraftingManager, ItemRegistry, ItemStack};
use tracing::warn;

use crate::player::Player;

/// An open non-0 container window (`EntityPlayerMP.openContainer`).
#[derive(Debug, Clone)]
pub struct OpenContainer {
    /// Window id (`1..=100`).
    pub window_id: u8,
    /// The open workbench window.
    pub workbench: WorkbenchWindow,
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

    fn active_container(&self) -> &dyn Container {
        match &self.open_container {
            Some(c) => &c.workbench,
            None => &self.window,
        }
    }

    fn active_container_mut(&mut self) -> &mut dyn Container {
        match &mut self.open_container {
            Some(c) => &mut c.workbench,
            None => &mut self.window,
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
            workbench: wb,
        });
        self.connection.send(clientbound::WindowItems { window_id, stacks });
        self.connection.send(clientbound::SetSlot {
            window_id: -1,
            slot: -1,
            stack: wire_stack(self.inventory.cursor.as_ref(), items),
        });
        self.sync_inventory_window(items);
    }

    /// `EntityPlayerMP.closeScreen()`: sends `S2EPacketCloseWindow` and
    /// closes the container, returning any dropped items.
    pub fn close_screen(&mut self) -> Vec<ItemStack> {
        let window_id = self.active_window_id();
        self.connection.send(clientbound::CloseWindow { window_id });
        self.close_container()
    }

    /// `EntityPlayerMP.closeContainer()`: closes the open container (or
    /// window 0), drops its crafting grid and cursor, and resets `openContainer`.
    pub fn close_container(&mut self) -> Vec<ItemStack> {
        if let Some(mut open) = self.open_container.take() {
            open.workbench.on_container_closed(&mut self.inventory)
        } else {
            self.window.on_container_closed(&mut self.inventory)
        }
    }

    /// `EntityPlayer.setDead`: the inventory window closes (the cursor and
    /// the 2x2 grid fall out), then the open container (its grid).
    pub fn close_on_set_dead(&mut self) -> Vec<ItemStack> {
        let mut dropped = self.window.on_container_closed(&mut self.inventory);
        if let Some(mut open) = self.open_container.take() {
            dropped.extend(open.workbench.on_container_closed(&mut self.inventory));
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
        self.sync_inventory_window(items);
    }

    /// `Container.detectAndSendChanges` (from `EntityPlayerMP.onUpdate`).
    pub fn sync_inventory_window(&mut self, items: &ItemRegistry) {
        let window_id = self.active_window_id();
        let changes = match &mut self.open_container {
            Some(c) => c.workbench.detect_changes(&self.inventory),
            None => self.window.detect_changes(&self.inventory),
        };
        for (slot, stack) in changes {
            self.connection.send(clientbound::SetSlot {
                window_id: window_id as i8,
                slot,
                stack: wire_stack(stack.as_ref(), items),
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
        packet: &ClickWindow,
        items: &ItemRegistry,
        recipes: &CraftingManager,
    ) -> Vec<(ItemStack, bool)> {
        let window_id = self.active_window_id();
        if packet.window_id != window_id as i8 || !self.active_container().can_craft() {
            return Vec::new();
        }
        let expected = match &packet.clicked_item {
            None => Some(None),
            Some(w) => ItemStack::from_wire(w.item_id, w.count, w.damage, w.tag.clone(), items)
                .map(Some),
        };
        let creative = self.game_type == GameType::Creative;
        let ctx = CraftingContext::default();
        let result = match &mut self.open_container {
            Some(c) => c.workbench.slot_click(
                &mut self.inventory,
                i32::from(packet.slot),
                i32::from(packet.button),
                i32::from(packet.mode),
                creative,
                items,
                recipes,
                &ctx,
            ),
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
        let matches = expected == Some(result.clicked_item);
        if matches {
            self.connection.send(clientbound::ConfirmTransaction {
                window_id: packet.window_id as u8,
                action_number: packet.action_number,
                accepted: true,
            });
            match &mut self.open_container {
                Some(c) => c.workbench.sync_sent(&self.inventory),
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
                Some(c) => {
                    c.workbench.can_craft = false;
                    c.workbench
                        .contents(&self.inventory)
                        .iter()
                        .map(|s| wire_stack(s.as_ref(), items))
                        .collect()
                }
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
    pub fn handle_close_window(&mut self, _packet: &CloseWindow) -> Vec<ItemStack> {
        self.close_container()
    }

    /// `processConfirmTransaction`: re-enables crafting after a rejected
    /// `C0E` is acknowledged.
    pub fn handle_confirm_transaction(&mut self, packet: &ConfirmTransaction) {
        let window_id = self.active_window_id();
        if packet.window_id as u8 == window_id
            && self.pending_transaction == Some((window_id, packet.uid))
            && !self.active_container().can_craft()
        {
            self.active_container_mut().set_can_craft(true);
        }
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
