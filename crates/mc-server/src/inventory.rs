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
use mc_world::inventory::{HOTBAR_SIZE, PLAYER_WINDOW_SLOTS};
use mc_world::{CraftingContext, CraftingManager, ItemRegistry, ItemStack};
use tracing::warn;

use crate::player::Player;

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
        for (slot, stack) in self.window.detect_changes(&self.inventory) {
            self.connection.send(clientbound::SetSlot {
                window_id: 0,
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

    /// `processClickWindow` for window 0 (`ContainerPlayer`).
    /// Returns any items dropped into the world (`(stack, drop_around)`).
    pub fn handle_click_window(
        &mut self,
        packet: &ClickWindow,
        items: &ItemRegistry,
        recipes: &CraftingManager,
    ) -> Vec<(ItemStack, bool)> {
        if packet.window_id != 0 || !self.window.can_craft {
            return Vec::new();
        }
        let expected = match &packet.clicked_item {
            None => Some(None),
            Some(w) => ItemStack::from_wire(w.item_id, w.count, w.damage, w.tag.clone(), items)
                .map(Some),
        };
        let result = self.window.slot_click(
            &mut self.inventory,
            i32::from(packet.slot),
            i32::from(packet.button),
            i32::from(packet.mode),
            self.game_type == GameType::Creative,
            items,
            recipes,
            &CraftingContext::default(),
        );
        let matches = expected == Some(result.clicked_item);
        if matches {
            self.connection.send(clientbound::ConfirmTransaction {
                window_id: packet.window_id as u8,
                action_number: packet.action_number,
                accepted: true,
            });
            self.window.sync_sent(&self.inventory);
        } else {
            self.pending_transaction = Some(packet.action_number);
            self.connection.send(clientbound::ConfirmTransaction {
                window_id: packet.window_id as u8,
                action_number: packet.action_number,
                accepted: false,
            });
            self.window.can_craft = false;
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
        }
        result.dropped
    }

    /// `processCloseWindow`: closes the container and returns any dropped
    /// items (2x2 crafting grid + cursor).
    pub fn handle_close_window(&mut self, _packet: &CloseWindow) -> Vec<ItemStack> {
        self.window.on_container_closed(&mut self.inventory)
    }

    /// `processConfirmTransaction`: re-enables crafting after a rejected
    /// `C0E` is acknowledged.
    pub fn handle_confirm_transaction(&mut self, packet: &ConfirmTransaction) {
        if packet.window_id == 0
            && self.pending_transaction == Some(packet.uid)
            && !self.window.can_craft
        {
            self.window.can_craft = true;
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
