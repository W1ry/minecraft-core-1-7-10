//! `mc-storage` — persistence formats.
//!
//! Anvil `.mca` region files, chunk/level/player NBT DTOs, `level.dat`,
//! `playerdata/<uuid>.dat` and the JSON user lists. Works on DTOs and NBT
//! compounds only and must never depend on `mc-world`.
//!
//! Specification: `docs/rust-migration/04_Modules/Storage_and_Anvil.md`.

pub mod nibble;
pub mod region;
pub mod section;

pub use nibble::NibbleArray;
pub use region::{RegionFile, RegionFileCache, WriteOutcome};
pub use section::{BlockLookup, ChunkSection};
