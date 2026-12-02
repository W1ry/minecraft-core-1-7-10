//! Chunk storage primitives shared by the world simulation (`mc-world`) and
//! the save format (`mc-storage`): `NibbleArray` and `ExtendedBlockStorage`.
//!
//! They live in the foundation crate because both of those crates may only
//! depend on `mc-core`.

pub mod nibble;
pub mod section;

pub use nibble::{NibbleArray, SECTION_NIBBLE_BYTES};
pub use section::{BlockLookup, ChunkSection, SECTION_BLOCKS};
