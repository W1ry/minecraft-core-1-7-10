//! The player's inventory window on the server: login sync
//! (`onCraftGuiOpened`), per-tick change detection, and the
//! `NetHandlerPlayServer` handlers for `C09PacketHeldItemChange` and
//! `C10PacketCreativeInventoryAction`.

use mc_protocol::packets::play::clientbound;
use mc_protocol::packets::play::serverbound::CreativeInventoryAction;
use mc_protocol::types::{GameType, ItemStackWire};
use mc_world::inventory::{HOTBAR_SIZE, PLAYER_WINDOW_SLOTS};
use mc_world::{ItemRegistry, ItemStack, PlayerWindow};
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreativeOutcome {
    /// Not in creative mode: ignored.
    NotCreative,
    /// The slot now holds the stack (or is cleared).
    Placed,
    /// A crafting-grid slot (1..=4): crafting is not ported, so the slot
    /// stays empty and the client is told so.
    CraftingRefused,
    /// A drop (`slot < 0`) within the spam threshold. Vanilla spawns an
    /// item entity; entities are not ported, so the stack is discarded.
    Dropped,
    /// Rejected by vanilla's checks (unknown item, bad size, bad slot, or
    /// drop spam).
    Ignored,
}

impl Player {
    /// `onCraftGuiOpened` for the inventory window: every slot (`S30`),
    /// the cursor stack, then the per-slot changes.
    pub fn send_inventory_window(&mut self, items: &ItemRegistry) {
        let stacks = PlayerWindow::contents(&self.inventory)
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

    /// `processCreativeInventoryAction`.
    pub fn handle_creative_action(
        &mut self,
        action: &CreativeInventoryAction,
        items: &ItemRegistry,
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
            if PlayerWindow::put(&mut self.inventory, slot, stack) {
                CreativeOutcome::Placed
            } else {
                self.connection.send(clientbound::SetSlot {
                    window_id: 0,
                    slot: action.slot,
                    stack: None,
                });
                CreativeOutcome::CraftingRefused
            }
        } else if drop && known && valid && self.item_drop_threshold < 200 {
            self.item_drop_threshold += 20;
            CreativeOutcome::Dropped
        } else {
            CreativeOutcome::Ignored
        }
    }
}
