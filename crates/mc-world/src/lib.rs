//! `mc-world` — headless game rules.
//!
//! Blocks, items, inventories, entities/AI, world and chunk ticking,
//! lighting and world generation. Pure simulation: no sockets, no file I/O
//! and no `std::thread::sleep`.
//!
//! Specifications: `docs/rust-migration/04_Modules/World_Blocks_and_Items.md`
//! and `docs/rust-migration/04_Modules/World_Simulation_and_Gen.md`.

pub mod biome;
pub mod block;
pub mod chunk;
pub mod collision;
pub mod crafting;
pub mod dig;
pub mod edit;
pub mod enchant;
pub mod entity;
pub mod inventory;
pub mod item;
pub mod light;
pub mod living;
pub mod potion;
pub mod random_tick;
pub mod raytrace;
pub mod tick;
pub mod tile;
pub mod worldgen;

pub use block::{BlockFastProps, BlockRegistry};
pub use chunk::Chunk;
pub use crafting::{CraftingContext, CraftingGrid, CraftingManager};
pub use inventory::{PlayerInventory, PlayerWindow};
pub use item::{ItemRegistry, ItemStack};
pub use light::{ChunkMap, LightQueue, LightType, Lighting};
