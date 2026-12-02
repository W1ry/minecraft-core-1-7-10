//! Adapts [`BlockRegistry`] to `mc_core::chunk::BlockLookup`, the view
//! chunk sections need for their reference counts.

use mc_core::chunk::BlockLookup;

use super::BlockRegistry;

/// `BlockLookup` backed by a registry.
#[derive(Debug, Clone, Copy)]
pub struct RegistryLookup<'a>(pub &'a BlockRegistry);

impl BlockLookup for RegistryLookup<'_> {
    fn is_air(&self, id: u16) -> bool {
        self.0.fast(id).is_air
    }

    fn ticks_randomly(&self, id: u16) -> bool {
        self.0.fast(id).tick_randomly
    }
}
