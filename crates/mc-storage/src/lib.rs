//! `mc-storage` — persistence formats.
//!
//! Anvil `.mca` region files, chunk/level/player NBT DTOs, `level.dat`,
//! `playerdata/<uuid>.dat` and the JSON user lists. Works on DTOs and NBT
//! compounds only and must never depend on `mc-world`.
//!
//! Specification: `docs/rust-migration/04_Modules/Storage_and_Anvil.md`.

pub mod nibble;
pub mod profile_cache;
pub mod region;
pub mod save_handler;
pub mod section;
pub mod user_list;
pub mod world_info;

pub use nibble::NibbleArray;
pub use profile_cache::ProfileCache;
pub use region::{RegionFile, RegionFileCache, WriteOutcome};
pub use save_handler::{SaveError, SaveHandler};
pub use section::{BlockLookup, ChunkSection};
pub use user_list::{IpBan, OpEntry, PlayerBan, UserList, WhitelistEntry};
pub use world_info::{GameRules, WorldInfo};
