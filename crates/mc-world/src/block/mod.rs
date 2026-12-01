//! Block registry: names and numeric ids (`Block.blockRegistry`), the hot
//! per-id property table ([`BlockFastProps`]) and the colder per-block
//! definition ([`BlockDef`]).
//!
//! The vanilla entries come from [`vanilla`], a table extracted from the
//! registered 1.7.10 `Block` objects by `tools/golden-java/McWorldBlocks.java`.
//! Ids are open: mods register more with [`BlockRegistry::register`]. Hot
//! paths (collision, lighting, chunk sending, random ticks) index
//! [`BlockRegistry::fast`] by id instead of matching on block kinds.

pub mod behavior;
pub mod liquid;
pub mod lookup;
#[rustfmt::skip]
pub mod vanilla;

use mc_core::registry::{NamespacedRegistry, RegistryError, ensure_namespaced};

/// Largest block id the chunk format can store (12 bits).
pub const MAX_BLOCK_ID: u16 = 4095;

/// A `Material` constant as extracted from vanilla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VanillaMaterial {
    /// Field name in `Material` (e.g. `"rock"`).
    pub name: &'static str,
    /// `isLiquid()`.
    pub liquid: bool,
    /// `isSolid()`.
    pub solid: bool,
    /// `blocksLight()`.
    pub blocks_light: bool,
    /// `blocksMovement()`.
    pub blocks_movement: bool,
    /// `getCanBurn()`.
    pub can_burn: bool,
    /// `isReplaceable()`.
    pub replaceable: bool,
    /// `isOpaque()`.
    pub opaque: bool,
    /// `isToolNotRequired()`.
    pub tool_not_required: bool,
    /// `getMaterialMobility()` (0 normal, 1 breaks when pushed, 2 immovable).
    pub mobility: i32,
    /// `isAdventureModeExempt()`.
    pub adventure_exempt: bool,
    /// `MapColor.colorIndex`.
    pub map_color: i32,
}

/// `Block.SoundType`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VanillaSound {
    /// `soundName`.
    pub name: &'static str,
    /// `getVolume()`.
    pub volume: f32,
    /// `getFrequency()`.
    pub pitch: f32,
    /// `getDigResourcePath()` (break sound).
    pub dig: &'static str,
    /// `getStepSound()`.
    pub step: &'static str,
    /// `getPlaceSound()`.
    pub place: &'static str,
}

/// One registered vanilla block as extracted from the Java objects.
#[derive(Debug, Clone, PartialEq)]
pub struct VanillaBlock {
    /// Numeric id.
    pub id: u16,
    /// Registry name (`minecraft:stone`).
    pub name: &'static str,
    /// `getUnlocalizedName()` (`tile.stone`).
    pub unlocalized: &'static str,
    /// Java class (`BlockStairs`): which behaviour implementation applies.
    pub class: &'static str,
    /// [`VanillaMaterial::name`].
    pub material: &'static str,
    /// `blockHardness` (`-1` = unbreakable).
    pub hardness: f32,
    /// `blockResistance` (explosion resistance is this divided by 5).
    pub resistance: f32,
    /// `slipperiness`.
    pub slipperiness: f32,
    /// `getLightOpacity()`.
    pub light_opacity: u8,
    /// `getLightValue()`.
    pub light_value: u8,
    /// `isFullBlock()`.
    pub full_block: bool,
    /// `isTranslucent()`.
    pub translucent: bool,
    /// `getUseNeighborBrightness()`.
    pub use_neighbor_brightness: bool,
    /// `getTickRandomly()`.
    pub tick_randomly: bool,
    /// `hasTileEntity()`.
    pub has_tile_entity: bool,
    /// `isOpaqueCube()`.
    pub opaque_cube: bool,
    /// `isNormalCube()`.
    pub normal_cube: bool,
    /// `isBlockNormalCube()`.
    pub block_normal_cube: bool,
    /// `renderAsNormalBlock()`.
    pub render_as_normal: bool,
    /// `getRenderType()`.
    pub render_type: i32,
    /// `isCollidable()`.
    pub collidable: bool,
    /// `canProvidePower()`.
    pub can_provide_power: bool,
    /// `getMobilityFlag()`.
    pub mobility: i32,
    /// `getEnableStats()`.
    pub enable_stats: bool,
    /// `requiresUpdates()`.
    pub requires_updates: bool,
    /// `hasComparatorInputOverride()`.
    pub has_comparator_output: bool,
    /// Default bounds `[minX, minY, minZ, maxX, maxY, maxZ]`.
    pub bounds: [f64; 6],
    /// Step sound.
    pub sound: VanillaSound,
    /// `Item.getItemFromBlock(block)` class, if the block has an item form.
    pub item_class: Option<&'static str>,
    /// The item has subtypes.
    pub item_has_subtypes: bool,
    /// `itemBlock.getMetadata(damage) == damage` (placement keeps the damage as metadata).
    pub item_metadata_from_damage: bool,
    /// Behaviour hooks the Java class overrides (`onBlockPlaced`, `updateTick`, ...).
    pub overrides: &'static [&'static str],
}

impl VanillaBlock {
    /// Whether the Java class overrides `hook`.
    #[must_use]
    pub fn overrides(&self, hook: &str) -> bool {
        self.overrides.contains(&hook)
    }
}

/// Hot-path properties, one entry per numeric id.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlockFastProps {
    /// `getBlockById(id) == air` (unregistered ids resolve to air).
    pub is_air: bool,
    /// `getMaterial().isSolid()`.
    pub is_solid: bool,
    /// `isOpaqueCube()`.
    pub is_opaque: bool,
    /// `isNormalCube()`.
    pub is_normal_cube: bool,
    /// `getLightOpacity()`.
    pub light_opacity: u8,
    /// `getLightValue()`.
    pub light_value: u8,
    /// `blockHardness`.
    pub hardness: f32,
    /// `getMaterial().blocksMovement()`.
    pub blocks_movement: bool,
    /// `getMaterial().isLiquid()`.
    pub is_liquid: bool,
    /// `getMaterial().isReplaceable()`.
    pub is_replaceable: bool,
    /// `getTickRandomly()`.
    pub tick_randomly: bool,
    /// `getUseNeighborBrightness()`.
    pub use_neighbor_brightness: bool,
    /// How `addCollisionBoxesToList` builds the collision boxes.
    pub shape: crate::collision::CollisionShape,
}

/// Cold per-block data.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockDef {
    /// Vanilla description, or the mod's own.
    pub info: VanillaBlock,
    /// Its material.
    pub material: VanillaMaterial,
}

/// Errors building the registry.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BlockRegistryError {
    /// Duplicate id or name.
    #[error(transparent)]
    Registry(#[from] RegistryError),
    /// Id above 4095.
    #[error("block id {0} does not fit the 12-bit chunk format")]
    IdOutOfRange(u32),
    /// The block names a material that is not registered.
    #[error("unknown material {0}")]
    UnknownMaterial(&'static str),
    /// A material with this name exists already.
    #[error("material {0} is already registered")]
    DuplicateMaterial(&'static str),
}

/// The block registry.
#[derive(Debug, Clone)]
pub struct BlockRegistry {
    registry: NamespacedRegistry<BlockDef>,
    fast: Box<[BlockFastProps]>,
    materials: Vec<VanillaMaterial>,
    /// Cold-path behaviour per id (`None` = `Block`'s defaults).
    behaviors: Vec<Option<std::sync::Arc<dyn behavior::BlockBehavior>>>,
}

impl BlockRegistry {
    /// An empty registry that defaults to `minecraft:air`.
    #[must_use]
    pub fn empty(materials: Vec<VanillaMaterial>) -> Self {
        Self {
            registry: NamespacedRegistry::with_default("air"),
            fast: vec![BlockFastProps::AIR; usize::from(MAX_BLOCK_ID) + 1].into_boxed_slice(),
            behaviors: Vec::new(),
            materials,
        }
    }

    /// `Block.registerBlocks()`: every vanilla block.
    #[must_use]
    pub fn vanilla() -> Self {
        let mut reg = Self::empty(vanilla::MATERIALS.to_vec());
        for b in vanilla::BLOCKS {
            reg.register(b.clone())
                .expect("the extracted vanilla table is consistent");
        }
        for b in vanilla::BLOCKS {
            let behavior = behavior::vanilla_behavior(b.id, b.class, &reg);
            reg.set_behavior(b.id, behavior);
        }
        reg
    }

    /// Registers a block at `info.id` (vanilla or mod).
    pub fn register(&mut self, info: VanillaBlock) -> Result<(), BlockRegistryError> {
        let id = u32::from(info.id);
        if id > u32::from(MAX_BLOCK_ID) {
            return Err(BlockRegistryError::IdOutOfRange(id));
        }
        let material = *self
            .materials
            .iter()
            .find(|m| m.name == info.material)
            .ok_or(BlockRegistryError::UnknownMaterial(info.material))?;
        let fast = BlockFastProps {
            is_air: ensure_namespaced(info.name) == "minecraft:air",
            is_solid: material.solid,
            is_opaque: info.opaque_cube,
            is_normal_cube: info.normal_cube,
            light_opacity: info.light_opacity,
            light_value: info.light_value,
            hardness: info.hardness,
            blocks_movement: material.blocks_movement,
            is_liquid: material.liquid,
            is_replaceable: material.replaceable,
            tick_randomly: info.tick_randomly,
            use_neighbor_brightness: info.use_neighbor_brightness,
            shape: crate::collision::CollisionShape::of_class(
                info.class,
                vanilla::SLABS.iter().any(|&(s, full)| s == info.id && full),
            ),
        };
        let name = info.name;
        self.registry
            .register(id, name, BlockDef { info, material })?;
        self.fast[id as usize] = fast;
        Ok(())
    }

    /// The behaviour of `id` (`None`: `Block`'s defaults).
    #[must_use]
    pub fn behavior(&self, id: u16) -> Option<&std::sync::Arc<dyn behavior::BlockBehavior>> {
        self.behaviors.get(usize::from(id))?.as_ref()
    }

    /// Sets (or clears) the behaviour of `id` (vanilla or mod).
    pub fn set_behavior(
        &mut self,
        id: u16,
        behavior: Option<std::sync::Arc<dyn behavior::BlockBehavior>>,
    ) {
        let i = usize::from(id);
        if self.behaviors.len() <= i {
            self.behaviors.resize_with(i + 1, || None);
        }
        self.behaviors[i] = behavior;
    }

    /// Hot properties of `id`; unregistered ids read as air.
    #[inline]
    #[must_use]
    pub fn fast(&self, id: u16) -> &BlockFastProps {
        self.fast
            .get(usize::from(id))
            .unwrap_or(&BlockFastProps::AIR)
    }

    /// Definition of `id`, falling back to air (`getBlockById`); `None` only
    /// when nothing (not even air) is registered for it.
    #[must_use]
    pub fn def(&self, id: u16) -> Option<&BlockDef> {
        self.registry.get(u32::from(id))
    }

    /// Definition of `id` without the air fallback.
    #[must_use]
    pub fn def_exact(&self, id: u16) -> Option<&BlockDef> {
        self.registry.get_exact(u32::from(id))
    }

    /// `getBlockFromName`: a registered name, else `Integer.parseInt(name)`
    /// looked up by id, which (as in vanilla) resolves any unknown number
    /// to air. `None` for a non-numeric unknown name.
    #[must_use]
    pub fn id_from_name(&self, name: &str) -> Option<u16> {
        if let Some(id) = self.registry.id_of(name) {
            return u16::try_from(id).ok();
        }
        let number: i32 = name.parse().ok()?;
        let registered = u32::try_from(number)
            .ok()
            .filter(|&id| self.registry.contains_id(id));
        registered
            .or_else(|| self.registry.default_id())
            .and_then(|id| u16::try_from(id).ok())
    }

    /// Adds a material mods can refer to by name.
    pub fn register_material(
        &mut self,
        material: VanillaMaterial,
    ) -> Result<(), BlockRegistryError> {
        if self.materials.iter().any(|m| m.name == material.name) {
            return Err(BlockRegistryError::DuplicateMaterial(material.name));
        }
        self.materials.push(material);
        Ok(())
    }

    /// The lowest unused id at or above `start` (mods allocate from 176).
    #[must_use]
    pub fn first_free_id(&self, start: u16) -> Option<u16> {
        (start..=MAX_BLOCK_ID).find(|&id| !self.registry.contains_id(u32::from(id)))
    }

    /// Registry name of `id`.
    #[must_use]
    pub fn name_of(&self, id: u16) -> Option<&str> {
        self.registry.name_of(u32::from(id))
    }

    /// Registered blocks in id order.
    pub fn iter(&self) -> impl Iterator<Item = (u16, &BlockDef)> {
        self.registry.iter().map(|(id, _, def)| (id as u16, def))
    }

    /// Number of registered blocks.
    #[must_use]
    pub fn len(&self) -> usize {
        self.registry.len()
    }

    /// No blocks registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.registry.is_empty()
    }
}

impl BlockFastProps {
    /// Properties of `minecraft:air` (and of every unregistered id).
    pub const AIR: Self = Self {
        is_air: true,
        is_solid: false,
        is_opaque: false,
        is_normal_cube: false,
        light_opacity: 0,
        light_value: 0,
        hardness: 0.0,
        blocks_movement: false,
        is_liquid: false,
        is_replaceable: true,
        tick_randomly: false,
        use_neighbor_brightness: false,
        shape: crate::collision::CollisionShape::Empty,
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vanilla_registry_shape() {
        let reg = BlockRegistry::vanilla();
        assert_eq!(reg.len(), vanilla::BLOCKS.len());
        assert_eq!(reg.id_from_name("stone"), Some(1));
        assert_eq!(reg.id_from_name("minecraft:grass"), Some(2));
        assert_eq!(reg.id_from_name("7"), Some(7));
        assert_eq!(reg.id_from_name("nope"), None);
        assert_eq!(
            reg.id_from_name("9999"),
            Some(0),
            "unknown numbers resolve to air"
        );
        assert_eq!(reg.id_from_name("-1"), Some(0));
        assert_eq!(reg.name_of(54), Some("minecraft:chest"));

        let air = reg.fast(0);
        assert!(air.is_air && !air.is_solid && air.is_replaceable);
        assert_eq!(
            reg.fast(3000),
            &BlockFastProps::AIR,
            "unregistered ids read as air"
        );
        assert_eq!(reg.def(3000).unwrap().info.name, "minecraft:air");
        assert!(BlockRegistry::empty(Vec::new()).def(0).is_none());

        let stone = reg.fast(1);
        assert!(stone.is_solid && stone.is_opaque && !stone.is_air);
        assert_eq!((stone.light_opacity, stone.hardness), (255, 1.5));
        assert!(reg.fast(2).tick_randomly, "grass ticks");
        assert_eq!(reg.fast(89).light_value, 15, "glowstone");
        assert!(
            reg.fast(8).is_liquid && reg.fast(31).is_replaceable,
            "water, tall grass"
        );
        assert!(
            reg.def(67).unwrap().info.overrides("onBlockPlacedBy"),
            "stairs orient on placement"
        );
        assert_eq!(reg.def(1).unwrap().info.sound.dig, "dig.stone");
    }

    #[test]
    fn mods_can_add_blocks() {
        let mut reg = BlockRegistry::vanilla();
        let mut ore = vanilla::BLOCKS[1].clone();
        ore.id = 300;
        ore.name = "mymod:ore";
        reg.register(ore).unwrap();
        assert_eq!(reg.id_from_name("mymod:ore"), Some(300));
        assert!(reg.fast(300).is_solid);
        let mut dup = vanilla::BLOCKS[1].clone();
        dup.name = "mymod:dup";
        assert!(reg.register(dup).is_err(), "id 1 is taken");
        assert_eq!(reg.first_free_id(176), Some(176));
        let mut material = vanilla::MATERIALS[0];
        material.name = "mymod:goo";
        reg.register_material(material).unwrap();
        assert!(reg.register_material(material).is_err());
        let mut goo = vanilla::BLOCKS[1].clone();
        goo.id = reg.first_free_id(176).unwrap();
        goo.name = "mymod:goo";
        goo.material = "mymod:goo";
        reg.register(goo).unwrap();
        assert_eq!(reg.first_free_id(176), Some(177));
        // An un-namespaced "air" is still air.
        let mut bare = BlockRegistry::empty(vanilla::MATERIALS.to_vec());
        let mut air = vanilla::BLOCKS[0].clone();
        air.name = "air";
        bare.register(air).unwrap();
        assert!(bare.fast(0).is_air);
        let mut big = vanilla::BLOCKS[1].clone();
        big.id = 4095;
        big.name = "mymod:last";
        assert!(reg.register(big).is_ok());
    }
}
