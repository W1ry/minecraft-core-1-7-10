//! Survival digging: how fast a player breaks a block
//! (`Block.getPlayerRelativeBlockHardness`, `EntityPlayer.getBreakSpeed`,
//! the tools' `getStrVsBlock` / `canItemHarvestBlock`), what breaking it
//! does to the held tool (`onBlockDestroyed`, `ItemStack.damageItem`), what
//! it drops (`Block.harvestBlock` with silk touch and fortune), and
//! `ItemInWorldManager`'s dig progress ([`DigState`]).
//!
//! Tools are told apart by their Java class and blocks by their registry
//! name, as vanilla compares `Blocks.*` instances; mods register tool
//! materials with [`crate::item::ItemRegistry::register_tool`].
//!
//! Not ported: potion effects (haste, mining fatigue) and statistics
//! (`addStat`).

use mc_core::JavaRandom;
use mc_core::math::{floor_double, floor_float};

use crate::block::BlockRegistry;
use crate::block::behavior::{BlockWorld, drop_block_as_item, drop_stack, item_from_block};
use crate::entity::physics::liquid_height_percent;
use crate::item::{ItemRegistry, ItemStack};

/// `Enchantment.aquaAffinity.effectId`.
pub const AQUA_AFFINITY: i16 = 6;
/// `Enchantment.efficiency.effectId`.
pub const EFFICIENCY: i16 = 32;
/// `Enchantment.silkTouch.effectId`.
pub const SILK_TOUCH: i16 = 33;
/// `Enchantment.unbreaking.effectId`.
pub const UNBREAKING: i16 = 34;
/// `Enchantment.fortune.effectId`.
pub const FORTUNE: i16 = 35;

/// `ItemPickaxe.effectiveBlocks`.
const PICKAXE_BLOCKS: &[&str] = &[
    "cobblestone",
    "double_stone_slab",
    "stone_slab",
    "stone",
    "sandstone",
    "mossy_cobblestone",
    "iron_ore",
    "iron_block",
    "coal_ore",
    "gold_block",
    "gold_ore",
    "diamond_ore",
    "diamond_block",
    "ice",
    "netherrack",
    "lapis_ore",
    "lapis_block",
    "redstone_ore",
    "lit_redstone_ore",
    "rail",
    "detector_rail",
    "golden_rail",
    "activator_rail",
];
/// `ItemAxe.field_150917_c`.
const AXE_BLOCKS: &[&str] = &[
    "planks",
    "bookshelf",
    "log",
    "log2",
    "chest",
    "pumpkin",
    "lit_pumpkin",
];
/// `ItemSpade.field_150916_c`.
const SPADE_BLOCKS: &[&str] = &[
    "grass",
    "dirt",
    "sand",
    "gravel",
    "snow_layer",
    "snow",
    "clay",
    "farmland",
    "soul_sand",
    "mycelium",
];

/// The block's registry name without `minecraft:`, and its material.
fn name_and_material(blocks: &BlockRegistry, block: u16) -> (&str, &str) {
    blocks.def(block).map_or(("", ""), |d| {
        (
            d.info.name.strip_prefix("minecraft:").unwrap_or(d.info.name),
            d.material.name,
        )
    })
}

/// `Item.getStrVsBlock(stack, block)` of the stack's item.
#[must_use]
pub fn str_vs_block(items: &ItemRegistry, blocks: &BlockRegistry, stack: &ItemStack, block: u16) -> f32 {
    let Some(item) = items.get(i32::from(stack.item)) else {
        return 1.0;
    };
    let (name, material) = name_and_material(blocks, block);
    // ItemTool: the efficiency on its own blocks.
    let tool = |set: &[&str]| {
        items
            .tool(stack.item)
            .filter(|_| set.contains(&name))
            .map_or(1.0, |t| t.efficiency)
    };
    match item.class {
        "ItemPickaxe" => match items.tool(stack.item) {
            Some(t) if matches!(material, "iron" | "anvil" | "rock") => t.efficiency,
            _ => tool(PICKAXE_BLOCKS),
        },
        "ItemAxe" => match items.tool(stack.item) {
            Some(t) if matches!(material, "wood" | "plants" | "vine") => t.efficiency,
            _ => tool(AXE_BLOCKS),
        },
        "ItemSpade" => tool(SPADE_BLOCKS),
        "ItemSword" => {
            if name == "web" {
                15.0
            } else if matches!(material, "plants" | "vine" | "coral" | "leaves" | "gourd") {
                1.5
            } else {
                1.0
            }
        }
        "ItemShears" => {
            if name == "web" || material == "leaves" {
                15.0
            } else if name == "wool" {
                5.0
            } else {
                1.0
            }
        }
        _ => 1.0,
    }
}

/// `Item.canItemHarvestBlock(block)` (`func_150897_b`) of the stack's item.
#[must_use]
pub fn can_item_harvest(items: &ItemRegistry, blocks: &BlockRegistry, stack: &ItemStack, block: u16) -> bool {
    let Some(item) = items.get(i32::from(stack.item)) else {
        return false;
    };
    let (name, material) = name_and_material(blocks, block);
    match item.class {
        "ItemPickaxe" => {
            let level = items.tool(stack.item).map_or(0, |t| t.harvest_level);
            match name {
                "obsidian" => level == 3,
                "diamond_block" | "diamond_ore" | "emerald_ore" | "emerald_block" | "gold_block"
                | "gold_ore" | "redstone_ore" | "lit_redstone_ore" => level >= 2,
                "iron_block" | "iron_ore" | "lapis_block" | "lapis_ore" => level >= 1,
                _ => matches!(material, "rock" | "iron" | "anvil"),
            }
        }
        "ItemSpade" => matches!(name, "snow_layer" | "snow"),
        "ItemSword" => name == "web",
        "ItemShears" => matches!(name, "web" | "redstone_wire" | "tripwire"),
        _ => false,
    }
}

/// `EntityPlayer.canHarvestBlock(block)` (`InventoryPlayer.func_146025_b`):
/// the material needs no tool, or the held item can harvest it.
#[must_use]
pub fn can_harvest_block(
    items: &ItemRegistry,
    blocks: &BlockRegistry,
    held: Option<&ItemStack>,
    block: u16,
) -> bool {
    blocks.def(block).is_some_and(|d| d.material.tool_not_required)
        || held.is_some_and(|s| can_item_harvest(items, blocks, s, block))
}

/// The digging player as `getBreakSpeed` sees it.
#[derive(Debug, Clone, Copy)]
pub struct Miner<'a> {
    /// `getCurrentEquippedItem()`.
    pub held: Option<&'a ItemStack>,
    /// `EnchantmentHelper.getAquaAffinityModifier`: an armour piece has
    /// aqua affinity.
    pub aqua_affinity: bool,
    /// `isInsideOfMaterial(Material.water)` (see [`eyes_in_water`]).
    pub in_water: bool,
    /// `onGround`.
    pub on_ground: bool,
}

/// `EnchantmentHelper.getAquaAffinityModifier`: the highest aqua affinity
/// level among the armour is above 0.
#[must_use]
pub fn aqua_affinity(armor: &[Option<ItemStack>]) -> bool {
    armor
        .iter()
        .flatten()
        .map(|s| s.enchantment_level(AQUA_AFFINITY))
        .max()
        .unwrap_or(0)
        > 0
}

/// `Entity.isInsideOfMaterial(Material.water)` for a player whose feet are
/// at `pos` (`getEyeHeight()` 1.62 for `EntityPlayerMP`): the eyes are in a
/// water block, below its surface.
#[must_use]
pub fn eyes_in_water(w: &dyn BlockWorld, pos: (f64, f64, f64)) -> bool {
    let eyes = pos.1 + f64::from(1.62_f32);
    let x = floor_double(pos.0);
    let y = floor_float(floor_double(eyes) as f32);
    let z = floor_double(pos.2);
    let id = w.block(x, y, z);
    if w.blocks().def(id).is_none_or(|d| d.material.name != "water") {
        return false;
    }
    let percent = liquid_height_percent(i32::from(w.metadata(x, y, z))) - 0.111_111_11;
    let surface = (y + 1) as f32 - percent;
    eyes < f64::from(surface)
}

/// `EntityPlayer.getBreakSpeed(block, ...)`. Potion effects are not ported.
#[must_use]
pub fn break_speed(items: &ItemRegistry, blocks: &BlockRegistry, m: &Miner<'_>, block: u16) -> f32 {
    // InventoryPlayer.getStrVsBlock.
    let mut speed = 1.0_f32;
    if let Some(held) = m.held {
        speed *= str_vs_block(items, blocks, held, block);
    }
    if speed > 1.0
        && let Some(held) = m.held
    {
        let level = held.enchantment_level(EFFICIENCY);
        if level > 0 {
            let bonus = level.wrapping_mul(level).wrapping_add(1) as f32;
            if !can_item_harvest(items, blocks, held, block) && speed <= 1.0 {
                speed += bonus * 0.08;
            } else {
                speed += bonus;
            }
        }
    }
    if m.in_water && !m.aqua_affinity {
        speed /= 5.0;
    }
    if !m.on_ground {
        speed /= 5.0;
    }
    speed
}

/// `Block.getPlayerRelativeBlockHardness`: the share of the block broken
/// per tick (0 for unbreakable blocks).
#[must_use]
pub fn relative_hardness(items: &ItemRegistry, blocks: &BlockRegistry, m: &Miner<'_>, block: u16) -> f32 {
    let hardness = blocks.def(block).map_or(0.0, |d| d.info.hardness);
    if hardness < 0.0 {
        return 0.0;
    }
    let speed = break_speed(items, blocks, m, block);
    if can_harvest_block(items, blocks, m.held, block) {
        speed / hardness / 30.0
    } else {
        speed / hardness / 100.0
    }
}

/// `Item.onBlockDestroyed`: how much wear breaking `block` puts on the
/// held stack (`ItemTool` 1, `ItemSword` 2 when the block has a hardness,
/// `ItemShears` 1 on leaves, cobwebs, grass, vines and tripwire).
#[must_use]
pub fn destroy_wear(items: &ItemRegistry, blocks: &BlockRegistry, stack: &ItemStack, block: u16) -> i32 {
    let Some(item) = items.get(i32::from(stack.item)) else {
        return 0;
    };
    let hard = blocks.def(block).is_some_and(|d| f64::from(d.info.hardness) != 0.0);
    match item.class {
        "ItemPickaxe" | "ItemAxe" | "ItemSpade" => i32::from(hard),
        "ItemSword" => 2 * i32::from(hard),
        "ItemShears" => {
            let (name, material) = name_and_material(blocks, block);
            i32::from(material == "leaves" || matches!(name, "web" | "tallgrass" | "vine" | "tripwire"))
        }
        _ => 0,
    }
}

/// `ItemStack.damageItem(amount, player)` for a survival player with the
/// player's `rand`: wear on a damageable stack, less with Unbreaking; past
/// its durability it breaks and the stack shrinks by one. On a break
/// (`renderBrokenItemStack`) the `random.break` pitch is drawn from the
/// world's rand and returned (`EntityPlayer.playSound` sends it to the
/// players near this one, not to it), and the particles draw from the
/// player's.
pub fn damage_item(
    world_rand: &mut JavaRandom,
    stack: &mut ItemStack,
    amount: i32,
    items: &ItemRegistry,
    rand: &mut JavaRandom,
) -> Option<f32> {
    if !stack.is_damageable(items) {
        return None;
    }
    let item = items.get(i32::from(stack.item))?;
    let armor = item.class == "ItemArmor";
    let max = item.max_damage;
    let level = stack.enchantment_level(UNBREAKING);
    let mut amount = amount;
    if amount > 0 {
        let mut negated = 0;
        for _ in 0..amount {
            if level <= 0 {
                break;
            }
            // EnchantmentDurability.negateDamage.
            let kept = if armor && rand.next_float() < 0.6 {
                false
            } else {
                rand.next_int_bounded(level + 1) > 0
            };
            if kept {
                negated += 1;
            }
        }
        amount -= negated;
        if amount <= 0 {
            return None;
        }
    }
    stack.set_damage(stack.damage() + amount);
    if stack.damage() <= max {
        return None;
    }
    let pitch = 0.8 + world_rand.next_float() * 0.4;
    for _ in 0..5 {
        for _ in 0..3 {
            rand.next_float();
        }
    }
    stack.size = (stack.size - 1).max(0);
    stack.set_damage(0);
    Some(pitch)
}

/// `Block.canSilkHarvest()`: a normal block without a tile entity, or a
/// class that says so (glass, panes, cobwebs, ender chests).
#[must_use]
pub fn can_silk_harvest(blocks: &BlockRegistry, block: u16) -> bool {
    blocks.def(block).is_some_and(|d| {
        d.info.overrides("canSilkHarvest") || (d.info.render_as_normal && !d.info.has_tile_entity)
    })
}

/// `Block.createStackedBlock(meta)`: what silk touch drops. `Err` for a
/// class whose override is not ported; `Ok(None)` when the block has no
/// item form.
pub fn create_stacked_block(
    blocks: &BlockRegistry,
    items: &ItemRegistry,
    block: u16,
    meta: u8,
) -> Result<Option<ItemStack>, &'static str> {
    let Some(def) = blocks.def(block) else {
        return Ok(None);
    };
    let meta = i32::from(meta);
    let named = |n: &str| blocks.id_from_name(n);
    let own = |damage: i32| item_from_block(blocks, block).map(|i| ItemStack::new(i, 1, damage));
    if !def.info.overrides("createStackedBlock") {
        return Ok(own(meta).map(|s| plain_stacked(items, s, meta)));
    }
    Ok(match def.info.class {
        "BlockDirt" => own(0).map(|s| plain_stacked(items, s, if meta == 1 { 0 } else { meta })),
        "BlockOldLeaf" | "BlockNewLeaf" | "BlockOldLog" | "BlockNewLog" | "BlockHay" => own(meta & 3),
        "BlockQuartz" => {
            if meta == 3 || meta == 4 {
                own(2)
            } else {
                own(0).map(|s| plain_stacked(items, s, meta))
            }
        }
        "BlockRedstoneLight" => named("redstone_lamp").map(|i| ItemStack::new(i, 1, 0)),
        "BlockRedstoneOre" => named("redstone_ore").map(|i| ItemStack::new(i, 1, 0)),
        "BlockSilverfish" => {
            let (name, damage) = match meta {
                1 => ("cobblestone", 0),
                2 => ("stonebrick", 0),
                3 => ("stonebrick", 1),
                4 => ("stonebrick", 2),
                5 => ("stonebrick", 3),
                _ => ("stone", 0),
            };
            named(name).map(|i| ItemStack::new(i, 1, damage))
        }
        "BlockStoneSlab" => named("stone_slab").map(|i| ItemStack::new(i, 2, meta & 7)),
        "BlockWoodSlab" => named("wooden_slab").map(|i| ItemStack::new(i, 2, meta & 7)),
        _ => return Err("createStackedBlock"),
    })
}

/// `Block.createStackedBlock`'s default: the metadata as damage when the
/// item has subtypes.
fn plain_stacked(items: &ItemRegistry, mut stack: ItemStack, meta: i32) -> ItemStack {
    let subtypes = items
        .get(i32::from(stack.item))
        .is_some_and(|i| i.has_subtypes);
    stack.set_damage(if subtypes { meta } else { 0 });
    stack
}

/// The harvesting player as `Block.harvestBlock` sees it.
#[derive(Debug)]
pub struct Harvest<'a> {
    /// `getCurrentEquippedItem()` after the tool took its wear.
    pub held: Option<ItemStack>,
    /// The item registry.
    pub items: &'a ItemRegistry,
    /// `addExhaustion` calls made.
    pub exhaustion: f32,
}

impl Harvest<'_> {
    /// The held item is `name` (`minecraft:` implied).
    #[must_use]
    pub fn holding(&self, name: &str) -> bool {
        self.held
            .as_ref()
            .is_some_and(|s| self.items.id_of(name) == Some(s.item))
    }

    /// `EnchantmentHelper.getSilkTouchModifier`.
    #[must_use]
    pub fn silk_touch(&self) -> bool {
        self.held
            .as_ref()
            .is_some_and(|s| s.enchantment_level(SILK_TOUCH) > 0)
    }

    /// `EnchantmentHelper.getFortuneModifier`.
    #[must_use]
    pub fn fortune(&self) -> i32 {
        self.held
            .as_ref()
            .map_or(0, |s| s.enchantment_level(FORTUNE))
    }
}

/// `Block.harvestBlock`: exhaustion, then the silk-touch stack or the
/// fortune drops. `createStackedBlock` was checked before the harvest.
pub fn default_harvest(
    w: &mut dyn BlockWorld,
    block: u16,
    x: i32,
    y: i32,
    z: i32,
    meta: u8,
    h: &mut Harvest<'_>,
) {
    h.exhaustion += 0.025;
    silk_or_fortune(w, block, x, y, z, meta, h, |_| true);
}

/// The drop half of `harvestBlock`: silk touch, else `dropBlockAsItem`
/// with fortune once `before_fortune` allows it (`BlockIce` stops there in
/// the Nether).
#[allow(clippy::too_many_arguments)]
pub fn silk_or_fortune(
    w: &mut dyn BlockWorld,
    block: u16,
    x: i32,
    y: i32,
    z: i32,
    meta: u8,
    h: &Harvest<'_>,
    before_fortune: impl FnOnce(&mut dyn BlockWorld) -> bool,
) -> bool {
    if can_silk_harvest(w.blocks(), block) && h.silk_touch() {
        if let Ok(Some(stack)) = create_stacked_block(w.blocks(), h.items, block, meta) {
            drop_stack(w, x, y, z, stack);
        }
        false
    } else {
        if !before_fortune(w) {
            return false;
        }
        drop_block_as_item(w, block, x, y, z, meta, h.fortune());
        true
    }
}

/// What `ItemInWorldManager` does to the world as digging goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DigAction {
    /// `destroyBlockInWorldPartially(player, x, y, z, progress)` (`-1`
    /// clears the cracks).
    Progress((i32, i32, i32), i32),
    /// `tryHarvestBlock(x, y, z)`.
    Harvest((i32, i32, i32)),
}

/// `ItemInWorldManager`'s survival digging state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DigState {
    /// `curblockDamage`: ticks counted since the player joined.
    ticks: i32,
    /// `initialDamage`: the tick the current dig started.
    initial_damage: i32,
    /// `isDestroyingBlock`.
    destroying: bool,
    /// `curBlockX/Y/Z`.
    current: (i32, i32, i32),
    /// `receivedFinishDiggingPacket`: the client finished early; the
    /// server breaks the block once it is due.
    finish_received: bool,
    /// `posX/Y/Z`: the block waiting for that.
    pending: (i32, i32, i32),
    /// `initialBlockDamage`.
    pending_start: i32,
    /// `durabilityRemainingOnBlock`: the progress last sent.
    sent: i32,
}

impl Default for DigState {
    fn default() -> Self {
        Self {
            ticks: 0,
            initial_damage: 0,
            destroying: false,
            current: (0, 0, 0),
            finish_received: false,
            pending: (0, 0, 0),
            pending_start: 0,
            sent: -1,
        }
    }
}

/// `(int)(progress * 10.0F)`.
fn tenths(progress: f32) -> i32 {
    (progress * 10.0) as i32
}

impl DigState {
    /// `updateBlockRemoving`, once per tick. `hardness` gives
    /// `getPlayerRelativeBlockHardness` of the block at a position, `None`
    /// when its material is air.
    pub fn update(
        &mut self,
        mut hardness: impl FnMut((i32, i32, i32)) -> Option<f32>,
    ) -> Vec<DigAction> {
        self.ticks = self.ticks.wrapping_add(1);
        let mut out = Vec::new();
        if self.finish_received {
            let elapsed = self.ticks.wrapping_sub(self.pending_start);
            match hardness(self.pending) {
                None => self.finish_received = false,
                Some(h) => {
                    let progress = h * elapsed.wrapping_add(1) as f32;
                    let value = tenths(progress);
                    if value != self.sent {
                        out.push(DigAction::Progress(self.pending, value));
                        self.sent = value;
                    }
                    if progress >= 1.0 {
                        self.finish_received = false;
                        out.push(DigAction::Harvest(self.pending));
                    }
                }
            }
        } else if self.destroying {
            match hardness(self.current) {
                None => {
                    out.push(DigAction::Progress(self.current, -1));
                    self.sent = -1;
                    self.destroying = false;
                }
                Some(h) => {
                    let elapsed = self.ticks.wrapping_sub(self.initial_damage);
                    let value = tenths(h * elapsed.wrapping_add(1) as f32);
                    if value != self.sent {
                        out.push(DigAction::Progress(self.current, value));
                        self.sent = value;
                    }
                }
            }
        }
        out
    }

    /// `onBlockClicked` in survival, after `extinguishFire` and the block's
    /// own `onBlockClicked`: `hardness` as in [`Self::update`] for the
    /// clicked block.
    pub fn click(&mut self, pos: (i32, i32, i32), hardness: Option<f32>) -> DigAction {
        self.initial_damage = self.ticks;
        let h = hardness.unwrap_or(1.0);
        if hardness.is_some() && h >= 1.0 {
            DigAction::Harvest(pos)
        } else {
            self.destroying = true;
            self.current = pos;
            let value = tenths(h);
            self.sent = value;
            DigAction::Progress(pos, value)
        }
    }

    /// `blockRemoving` (the client finished digging): breaks the block when
    /// at least 70 % done, else remembers to break it once it is due.
    pub fn finish(&mut self, pos: (i32, i32, i32), hardness: Option<f32>) -> Vec<DigAction> {
        if pos != self.current {
            return Vec::new();
        }
        let Some(h) = hardness else {
            return Vec::new();
        };
        let elapsed = self.ticks.wrapping_sub(self.initial_damage);
        if h * elapsed.wrapping_add(1) as f32 >= 0.7 {
            self.destroying = false;
            vec![DigAction::Progress(pos, -1), DigAction::Harvest(pos)]
        } else {
            if !self.finish_received {
                self.destroying = false;
                self.finish_received = true;
                self.pending = pos;
                self.pending_start = self.initial_damage;
            }
            Vec::new()
        }
    }

    /// `cancelDestroyingBlock`.
    pub fn cancel(&mut self) -> DigAction {
        self.destroying = false;
        DigAction::Progress(self.current, -1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finishing_early_waits_until_the_block_is_due() {
        let mut d = DigState::default();
        let pos = (1, 2, 3);
        assert_eq!(d.click(pos, Some(0.1)), DigAction::Progress(pos, 1));
        // Ticks 1..=4: 0.2 .. 0.5 done.
        for i in 2..=5 {
            assert_eq!(d.update(|_| Some(0.1)), vec![DigAction::Progress(pos, i)]);
        }
        // 0.5 < 0.7: the server waits.
        assert!(d.finish(pos, Some(0.1)).is_empty());
        for i in 6..=9 {
            assert_eq!(d.update(|_| Some(0.1)), vec![DigAction::Progress(pos, i)]);
        }
        // Counted from the click: the tenth tick is due.
        assert_eq!(
            d.update(|_| Some(0.1)),
            vec![DigAction::Progress(pos, 10), DigAction::Harvest(pos)]
        );
        assert!(d.update(|_| Some(0.1)).is_empty());
    }

    #[test]
    fn finishing_at_seventy_percent_breaks_at_once() {
        let mut d = DigState::default();
        let pos = (0, 64, 0);
        d.click(pos, Some(0.25));
        d.update(|_| Some(0.25));
        d.update(|_| Some(0.25));
        assert_eq!(
            d.finish(pos, Some(0.25)),
            vec![DigAction::Progress(pos, -1), DigAction::Harvest(pos)]
        );
        // Another position is ignored; a vanished block clears the cracks.
        assert!(d.finish((9, 9, 9), Some(1.0)).is_empty());
        d.click(pos, Some(0.25));
        assert_eq!(d.update(|_| None), vec![DigAction::Progress(pos, -1)]);
        assert!(d.update(|_| None).is_empty());
    }

    #[test]
    fn instant_blocks_and_air() {
        let mut d = DigState::default();
        assert_eq!(d.click((1, 1, 1), Some(1.5)), DigAction::Harvest((1, 1, 1)));
        // Air: vanilla still starts a dig with progress 10.
        assert_eq!(d.click((2, 2, 2), None), DigAction::Progress((2, 2, 2), 10));
        assert_eq!(d.cancel(), DigAction::Progress((2, 2, 2), -1));
    }
}
