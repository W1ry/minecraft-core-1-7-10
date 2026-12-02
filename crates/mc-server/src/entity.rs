//! The entity side of `EntityPlayerMP` that other players see: the
//! `DataWatcher`, the two watched attributes, the arm swing, head yaw and
//! the equipment last announced (`previousEquipment`).
//!
//! Packets meant for the players tracking this one (`S04`, `S0B`) are put
//! in [`PlayerEntity::outbox`]; the server hands them to the
//! [`crate::tracker::EntityTracker`].

use mc_core::data_watcher::{DataWatcher, WatchedValue};
use mc_protocol::packets::play::PlayClientbound;
use mc_protocol::packets::play::clientbound::{
    Animation, AttributeSnapshot, EntityEquipment, ModifierSnapshot,
};
use mc_world::{ItemRegistry, ItemStack, PlayerInventory};

use crate::inventory::wire_stack;

/// `EntityLivingBase.sprintingSpeedBoostModifier`.
const SPRINT_MODIFIER: ModifierSnapshot = ModifierSnapshot {
    uuid_most: 0x662A_6B8D_DA3E_4C1C_u64 as i64,
    uuid_least: 0x8813_96EA_6097_278D_u64 as i64,
    amount: 0.300_000_011_920_928_96,
    operation: 2,
};

/// `generic.maxHealth` default.
const MAX_HEALTH: f32 = 20.0;

/// `getArmSwingAnimationEnd()` without dig-speed potions.
const SWING_END: i32 = 6;

/// Entity state of a player.
#[derive(Debug, Clone)]
pub struct PlayerEntity {
    /// `getDataWatcher()`.
    pub watcher: DataWatcher,
    /// `movementSpeed` is in the attribute map's dirty set.
    speed_dirty: bool,
    /// The sprint modifier is applied.
    sprint_modifier: bool,
    swing_in_progress: bool,
    swing_progress: i32,
    /// `rotationYawHead`.
    pub head_yaw: f32,
    previous_equipment: [Option<ItemStack>; 5],
    /// Packets for the players tracking this one.
    pub outbox: Vec<PlayClientbound>,
}

impl PlayerEntity {
    /// A new `EntityPlayerMP` facing `yaw`: the watcher of `Entity` /
    /// `EntityLivingBase` / `EntityPlayer`, health set to the maximum and
    /// the movement speed base value changed (so it is dirty).
    #[must_use]
    pub fn new(yaw: f32) -> Self {
        let mut watcher = DataWatcher::new();
        for (id, value) in [
            (0, WatchedValue::Byte(0)),
            (1, WatchedValue::Short(300)),
            (7, WatchedValue::Int(0)),
            (8, WatchedValue::Byte(0)),
            (9, WatchedValue::Byte(0)),
            (6, WatchedValue::Float(1.0)),
            (16, WatchedValue::Byte(0)),
            (17, WatchedValue::Float(0.0)),
            (18, WatchedValue::Int(0)),
        ] {
            watcher
                .add(id, value)
                .expect("the vanilla player watcher ids are distinct and below 32");
        }
        let mut entity = Self {
            watcher,
            speed_dirty: true,
            sprint_modifier: false,
            swing_in_progress: false,
            swing_progress: 0,
            head_yaw: yaw,
            previous_equipment: Default::default(),
            outbox: Vec::new(),
        };
        entity.set_health(MAX_HEALTH);
        entity
    }

    /// `setHealth`: clamped to `0..=maxHealth`.
    pub fn set_health(&mut self, health: f32) {
        self.watcher
            .update(6, WatchedValue::Float(health.clamp(0.0, MAX_HEALTH)));
    }

    /// `setAbsorptionAmount` (negative becomes 0).
    pub fn set_absorption(&mut self, amount: f32) {
        self.watcher
            .update(17, WatchedValue::Float(amount.max(0.0)));
    }

    /// `setScore`.
    pub fn set_score(&mut self, score: i32) {
        self.watcher.update(18, WatchedValue::Int(score));
    }

    /// `getScore`.
    #[must_use]
    pub fn score(&self) -> i32 {
        match self.watcher.get(18) {
            Some(WatchedValue::Int(s)) => *s,
            _ => 0,
        }
    }

    fn flag(&self, bit: u8) -> bool {
        matches!(self.watcher.get(0), Some(WatchedValue::Byte(b)) if b & (1 << bit) != 0)
    }

    fn set_flag(&mut self, bit: u8, on: bool) {
        let current = match self.watcher.get(0) {
            Some(WatchedValue::Byte(b)) => *b,
            _ => 0,
        };
        let next = if on {
            current | (1 << bit)
        } else {
            current & !(1 << bit)
        };
        self.watcher.update(0, WatchedValue::Byte(next));
    }

    /// `isSneaking()`.
    #[must_use]
    pub fn sneaking(&self) -> bool {
        self.flag(1)
    }

    /// `setSneaking`.
    pub fn set_sneaking(&mut self, on: bool) {
        self.set_flag(1, on);
    }

    /// `isBurning()` (flag 0 bit 0).
    pub fn set_burning(&mut self, on: bool) {
        self.set_flag(0, on);
    }

    /// `setAir` (watched object 1).
    pub fn set_air(&mut self, air: i16) {
        self.watcher.update(1, WatchedValue::Short(air));
    }

    /// `isSprinting()`.
    #[must_use]
    pub fn sprinting(&self) -> bool {
        self.flag(3)
    }

    /// `EntityLivingBase.setSprinting`: the flag, and the sprint speed
    /// modifier removed and re-applied (each marks the attribute dirty).
    pub fn set_sprinting(&mut self, on: bool) {
        self.set_flag(3, on);
        if self.sprint_modifier {
            self.sprint_modifier = false;
            self.speed_dirty = true;
        }
        if on {
            self.sprint_modifier = true;
            self.speed_dirty = true;
        }
    }

    /// The watched attributes (`getWatchedAttributes`): max health and
    /// movement speed.
    #[must_use]
    pub fn watched_attributes(&self) -> Vec<AttributeSnapshot> {
        vec![
            AttributeSnapshot {
                key: "generic.maxHealth".into(),
                base: f64::from(MAX_HEALTH),
                modifiers: Vec::new(),
            },
            self.speed_snapshot(),
        ]
    }

    fn speed_snapshot(&self) -> AttributeSnapshot {
        AttributeSnapshot {
            key: "generic.movementSpeed".into(),
            base: 0.100_000_001_490_116_12,
            modifiers: if self.sprint_modifier {
                vec![SPRINT_MODIFIER]
            } else {
                Vec::new()
            },
        }
    }

    /// `getAttributeInstanceSet()` then `clear()`: the changed watched
    /// attributes since the last call.
    pub fn take_dirty_attributes(&mut self) -> Vec<AttributeSnapshot> {
        if std::mem::take(&mut self.speed_dirty) {
            vec![self.speed_snapshot()]
        } else {
            Vec::new()
        }
    }

    /// `swingItem()`: starts a swing unless one is past its first half.
    pub fn swing_item(&mut self, entity_id: i32) {
        if !self.swing_in_progress
            || self.swing_progress >= SWING_END / 2
            || self.swing_progress < 0
        {
            self.swing_progress = -1;
            self.swing_in_progress = true;
            self.outbox.push(
                Animation {
                    entity_id,
                    animation: 0,
                }
                .into(),
            );
        }
    }

    /// The parts of `EntityPlayerMP.onUpdateEntity` (`EntityLivingBase.onUpdate`)
    /// other players see, run before the moved position and rotation are
    /// applied: changed equipment (`S04`), the arm swing progress, and the
    /// head following the body (`rotationYawHead = rotationYaw`).
    pub fn update(
        &mut self,
        entity_id: i32,
        yaw: f32,
        inventory: &PlayerInventory,
        items: &ItemRegistry,
    ) {
        for slot in 0..5 {
            let current = equipment(inventory, slot);
            if self.previous_equipment[slot] != current {
                self.outbox.push(
                    EntityEquipment {
                        entity_id,
                        slot: slot as i16,
                        stack: wire_stack(current.as_ref(), items),
                    }
                    .into(),
                );
                self.previous_equipment[slot] = current;
            }
        }
        // updateArmSwingProgress
        if self.swing_in_progress {
            self.swing_progress += 1;
            if self.swing_progress >= SWING_END {
                self.swing_progress = 0;
                self.swing_in_progress = false;
            }
        } else {
            self.swing_progress = 0;
        }
        self.head_yaw = yaw;
    }
}

/// `getEquipmentInSlot(slot)`: 0 the held item, 1..=4 boots..helmet.
#[must_use]
pub fn equipment(inventory: &PlayerInventory, slot: usize) -> Option<ItemStack> {
    match slot {
        0 => inventory.current_stack().cloned(),
        1..=4 => inventory.armor[slot - 1].clone(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sprint_marks_the_speed_attribute() {
        let mut e = PlayerEntity::new(0.0);
        assert_eq!(
            e.take_dirty_attributes().len(),
            1,
            "base value set at construction"
        );
        e.set_sprinting(false);
        assert!(e.take_dirty_attributes().is_empty());
        e.set_sprinting(true);
        let speed = e.take_dirty_attributes();
        assert_eq!(speed[0].modifiers, vec![SPRINT_MODIFIER]);
        e.set_sprinting(false);
        assert!(e.take_dirty_attributes()[0].modifiers.is_empty());
    }

    #[test]
    fn swing_restarts_only_after_half_way() {
        let mut e = PlayerEntity::new(0.0);
        let inv = PlayerInventory::default();
        let items = ItemRegistry::empty();
        e.swing_item(1);
        e.swing_item(1);
        assert_eq!(e.outbox.len(), 2, "progress -1 (< 0) allows a restart");
        e.update(1, 0.0, &inv, &items);
        e.swing_item(1);
        assert_eq!(e.outbox.len(), 2, "progress 0 < 6 / 2");
        for _ in 0..3 {
            e.update(1, 0.0, &inv, &items);
        }
        e.swing_item(1);
        assert_eq!(e.outbox.len(), 3, "progress 3 >= 6 / 2");
    }
}
