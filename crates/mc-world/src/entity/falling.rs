//! `EntityFallingBlock`: a block of sand or gravel on its way down.
//!
//! It removes its block on its first tick and places it again where it
//! lands, or drops it as an item when it cannot. Falling anvils (which hurt
//! what they land on) and falling blocks that carry tile-entity data are
//! not ported; a save that holds them keeps them as raw NBT.

use mc_core::math::{ceiling_float_int, floor_double, floor_float};
use mc_core::nbt::{NbtCompound, Tag, tag_id};

use super::Entity;
use crate::block::behavior::{can_fall_below, item_from_block};
use crate::edit::BlockDrop;
use crate::item::{ItemRegistry, ItemStack};
use crate::light::{ChunkMap, Lighting};
use crate::living::DamageSource as LivingDamageSource;

/// Living entity hit by a falling block (`EntityFallingBlock.fall`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FallingHit {
    /// Target entity id.
    pub entity_id: i32,
    /// `DamageSource.anvil` or `DamageSource.fallingBlock`.
    pub source: LivingDamageSource,
    /// Raw damage amount (`min(floor(ceil(d - 1) * fallHurtAmount), fallHurtMax)`).
    pub amount: f32,
}

/// Entity id string (`EntityList`) and save id.
pub const SAVE_ID: &str = "FallingSand";

/// An `EntityFallingBlock`.
#[derive(Debug, Clone)]
pub struct EntityFallingBlock {
    /// The `Entity` part.
    pub base: Entity,
    /// `blockObj`.
    pub block: u16,
    /// `metadata`.
    pub metadata: i32,
    /// `fallTime`.
    pub fall_time: i32,
    /// `shouldDropItem`.
    pub drop_item: bool,
    /// `field_145808_f` (anvil shattered on impact: vanishes instead of placing or dropping).
    pub broken: bool,
    /// `hurtEntities` (`BlockAnvil.onStartFalling`).
    pub hurt_entities: bool,
    /// `fallHurtAmount`.
    pub fall_hurt_amount: f32,
    /// `fallHurtMax`.
    pub fall_hurt_max: i32,
    /// `tileEntityData` (not ported).
    pub tile_entity_data: Option<NbtCompound>,
}

impl EntityFallingBlock {
    fn with_defaults(base: Entity, block: u16, metadata: i32) -> Self {
        Self {
            base,
            block,
            metadata,
            fall_time: 0,
            drop_item: true,
            broken: false,
            hurt_entities: false,
            fall_hurt_amount: 2.0,
            fall_hurt_max: 40,
            tile_entity_data: None,
        }
    }

    /// `new EntityFallingBlock(world, x, y, z, block, metadata)`.
    #[must_use]
    pub fn new(base: Entity, x: f64, y: f64, z: f64, block: u16, metadata: i32) -> Self {
        let mut e = Self::with_defaults(base, block, metadata);
        e.base.set_size(0.98, 0.98);
        e.base.y_offset = e.base.height / 2.0;
        e.base.set_position(x, y, z);
        e.base.motion = [0.0; 3];
        e.base.prev_pos = [x, y, z];
        e
    }

    /// `entityDropItem(new ItemStack(block, 1, damageDropped(metadata)), 0)`:
    /// an item at the entity's position (no item form: nothing).
    fn drop_as_item<M: ChunkMap + ?Sized>(&self, w: &mut Lighting<'_, M>) {
        let Some(item) = item_from_block(w.blocks, self.block) else {
            return;
        };
        let damage = w
            .blocks
            .behavior(self.block)
            .map_or(0, |b| b.damage_dropped(self.metadata as u8));
        let [x, y, z] = self.base.pos;
        w.drops.push(BlockDrop {
            pos: (x, y, z),
            motion: None,
            pickup_delay: 10,
            stack: ItemStack::new(item, 1, damage),
        });
    }

    /// `onUpdate`. The block's removal and landing are edits that were
    /// checked when it started to fall; should the world around have
    /// changed so that one needs behaviour that is not ported, the entity
    /// gives up before its removal, or waits in the air before landing.
    /// `moveEntity(d)` from outside its own update (a piston pushing it).
    pub fn move_by<M: ChunkMap + ?Sized>(&mut self, w: &mut Lighting<'_, M>, d: (f64, f64, f64)) {
        let mut damage = |e: &mut Entity, _s: super::DamageSource, _a: f32| {
            if !e.invulnerable {
                e.velocity_changed = true;
            }
        };
        w.move_entity(&mut self.base, d.0, d.1, d.2, false, &mut damage);
    }

    /// `EntityFallingBlock.fall(distance)`: hurts entities in the box and
    /// damages a falling anvil (`rand.nextFloat() < 0.05 + damage * 0.05`).
    fn fall<M: ChunkMap + ?Sized>(&mut self, w: &mut Lighting<'_, M>, distance: f32) {
        if !self.hurt_entities {
            return;
        }
        let var2 = ceiling_float_int(distance - 1.0);
        if var2 <= 0 {
            return;
        }
        let is_anvil = w
            .blocks
            .def(self.block)
            .is_some_and(|d| d.info.class == "BlockAnvil");
        let source = if is_anvil {
            LivingDamageSource::Anvil
        } else {
            LivingDamageSource::FallingBlock
        };
        let amount =
            floor_float(var2 as f32 * self.fall_hurt_amount).min(self.fall_hurt_max) as f32;
        for b in &w.entity_boxes {
            if b.id != self.base.id && b.living && b.bb.intersects_with(&self.base.bb) {
                w.falling_hits.push(FallingHit {
                    entity_id: b.id,
                    source,
                    amount,
                });
            }
        }
        if is_anvil
            && f64::from(self.base.rand.next_float())
                < 0.050_000_000_745_058_06 + f64::from(var2) * 0.05
        {
            let mut dmg = self.metadata >> 2;
            let rot = self.metadata & 3;
            dmg += 1;
            if dmg > 2 {
                self.broken = true;
            } else {
                self.metadata = rot | (dmg << 2);
            }
        }
    }

    pub fn update<M: ChunkMap + ?Sized>(&mut self, w: &mut Lighting<'_, M>, _items: &ItemRegistry) {
        if w.blocks.fast(self.block).is_air {
            self.base.set_dead();
            return;
        }
        let e = &mut self.base;
        e.prev_pos = e.pos;
        self.fall_time += 1;
        e.motion[1] -= 0.039_999_999_105_930_33;
        let [mx, my, mz] = e.motion;
        // Entity.attackEntityFrom: only marks the velocity changed.
        let mut damage = |e: &mut Entity, _s: super::DamageSource, _a: f32| {
            if !e.invulnerable {
                e.velocity_changed = true;
            }
        };
        let fell = w.move_entity(e, mx, my, mz, false, &mut damage);
        if fell > 0.0 {
            self.fall(w, fell);
        }
        let e = &mut self.base;
        for m in &mut e.motion {
            *m *= 0.980_000_019_073_486_3;
        }
        let (x, y, z) = (
            floor_double(e.pos[0]),
            floor_double(e.pos[1]),
            floor_double(e.pos[2]),
        );
        if self.fall_time == 1 {
            if w.block_id(x, y, z) != self.block || w.check_set_block(x, y, z, 0).is_err() {
                self.base.set_dead();
                return;
            }
            w.set_block(x, y, z, 0, 0);
        }
        if self.base.on_ground {
            let e = &mut self.base;
            e.motion[0] *= 0.699_999_988_079_071;
            e.motion[2] *= 0.699_999_988_079_071;
            e.motion[1] *= -0.5;
            let piston = w.blocks.id_from_name("piston_extension");
            if Some(w.block_id(x, y, z)) != piston {
                let placeable = !self.broken
                    && w.can_place_on_side(self.block, x, y, z, 1, &[])
                    && !can_fall_below(&*w, x, y - 1, z);
                if placeable && w.check_set_block(x, y, z, self.block).is_err() {
                    return;
                }
                self.base.set_dead();
                let placed = placeable && w.set_block(x, y, z, self.block, self.metadata);
                if placed && let Some(b) = w.blocks.behavior(self.block) {
                    b.on_end_falling(w, x, y, z, self.metadata);
                } else if !placed && self.drop_item && !self.broken {
                    self.drop_as_item(w);
                }
            }
        } else if (self.fall_time > 100 && !(1..=256).contains(&y)) || self.fall_time > 600 {
            if self.drop_item {
                self.drop_as_item(w);
            }
            self.base.set_dead();
        }
    }

    /// `writeToNBTOptional` + `writeToNBT`: `None` for a dead entity.
    #[must_use]
    pub fn to_nbt(&self) -> Option<NbtCompound> {
        if self.base.dead {
            return None;
        }
        let mut nbt = NbtCompound::default();
        nbt.set_string("id", SAVE_ID);
        self.base.write_nbt(&mut nbt);
        nbt.set_byte("Tile", self.block as i8);
        nbt.set_int("TileID", i32::from(self.block));
        nbt.set_byte("Data", self.metadata as i8);
        nbt.set_byte("Time", self.fall_time as i8);
        nbt.set_bool("DropItem", self.drop_item);
        nbt.set_bool("HurtEntities", self.hurt_entities);
        nbt.set_float("FallHurtAmount", self.fall_hurt_amount);
        nbt.set_int("FallHurtMax", self.fall_hurt_max);
        if let Some(t) = &self.tile_entity_data {
            nbt.insert("TileEntityData", Tag::Compound(t.clone()));
        }
        Some(nbt)
    }

    /// `readFromNBT` into a fresh entity (an unknown or air block becomes
    /// sand; anvils without `HurtEntities` hurt).
    #[must_use]
    pub fn from_nbt(base: Entity, nbt: &NbtCompound, blocks: &crate::BlockRegistry) -> Self {
        let mut e = Self::with_defaults(base, 0, 0);
        e.base.read_nbt(nbt);
        let id = if nbt.has_key_of_type("TileID", tag_id::ANY_NUMERIC) {
            nbt.get_int("TileID")
        } else {
            i32::from(nbt.get_byte("Tile") as u8)
        };
        // Block.getBlockById: unregistered ids read as air.
        let block = u16::try_from(id)
            .ok()
            .filter(|&b| blocks.def_exact(b).is_some())
            .unwrap_or(0);
        e.metadata = i32::from(nbt.get_byte("Data") as u8);
        e.fall_time = i32::from(nbt.get_byte("Time") as u8);
        let anvil = blocks.id_from_name("anvil");
        if nbt.has_key_of_type("HurtEntities", tag_id::ANY_NUMERIC) {
            e.hurt_entities = nbt.get_bool("HurtEntities");
            e.fall_hurt_amount = nbt.get_float("FallHurtAmount");
            e.fall_hurt_max = nbt.get_int("FallHurtMax");
        } else if Some(block) == anvil {
            e.hurt_entities = true;
        }
        if nbt.has_key_of_type("DropItem", tag_id::ANY_NUMERIC) {
            e.drop_item = nbt.get_bool("DropItem");
        }
        if nbt.has_key_of_type("TileEntityData", tag_id::COMPOUND) {
            e.tile_entity_data = nbt.get_compound("TileEntityData").ok().cloned();
        }
        e.block = if blocks.fast(block).is_air {
            blocks.id_from_name("sand").unwrap_or(12)
        } else {
            block
        };
        e.base.finish_read_nbt();
        e
    }

    /// Whether this entity's behaviour is fully ported (no tile-entity data).
    #[must_use]
    pub fn is_ported(&self) -> bool {
        self.tile_entity_data.is_none()
    }
}
