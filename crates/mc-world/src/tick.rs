//! Scheduled block updates: `WorldServer`'s `NextTickListEntry` lists.
//!
//! Pending entries are ordered like the `TreeSet` (scheduled time, then
//! priority, then the global creation counter) and de-duplicated like the
//! `HashSet` (position and block, with the powered/unpowered redstone pairs
//! counting as the same block). Every `new NextTickListEntry` takes the next
//! id from one counter, including the temporary entries of
//! `isBlockTickScheduledThisTick`, so the counter is advanced the same way.
//!
//! The entries due in a tick move to `pendingTickListEntriesThisTick`, an
//! `ArrayList`, and run in that (scheduled) order.

use std::collections::BTreeSet;

use mc_core::nbt::NbtCompound;
use rustc_hash::FxHashMap;

use crate::block::BlockRegistry;

/// One scheduled update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TickEntry {
    /// Position.
    pub x: i32,
    /// Position.
    pub y: i32,
    /// Position.
    pub z: i32,
    /// The block to tick (`func_151351_a`).
    pub block: u16,
    /// `scheduledTime` (0 when scheduled for air).
    pub time: i64,
    /// `priority`.
    pub priority: i32,
    /// `tickEntryID`.
    pub id: i64,
}

impl TickEntry {
    fn order_key(&self) -> (i64, i32, i64) {
        (self.time, self.priority, self.id)
    }
}

/// `Block.isEqualTo` classes: the redstone blocks whose two states count as
/// one block for scheduled ticks.
pub(crate) fn tick_class(blocks: &BlockRegistry, block: u16) -> u16 {
    let pair = |a: &str, b: &str| {
        let (a, b) = (blocks.id_from_name(a), blocks.id_from_name(b));
        (Some(block) == a || Some(block) == b).then(|| a.unwrap_or(block))
    };
    pair("unpowered_repeater", "powered_repeater")
        .or_else(|| pair("unpowered_comparator", "powered_comparator"))
        .or_else(|| pair("unlit_redstone_torch", "redstone_torch"))
        .unwrap_or(block)
}

type DedupKey = (i32, i32, i32, u16);

/// `WorldServer`'s scheduled update lists.
#[derive(Debug, Default, Clone)]
pub struct TickList {
    /// `pendingTickListEntriesTreeSet`.
    ordered: BTreeSet<(i64, i32, i64)>,
    /// The entries by order key.
    by_key: FxHashMap<(i64, i32, i64), TickEntry>,
    /// `pendingTickListEntriesHashSet`: dedup key -> order key.
    pending: FxHashMap<DedupKey, (i64, i32, i64)>,
    /// `NextTickListEntry.nextTickEntryID`.
    next_id: i64,
}

impl TickList {
    /// An empty list.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of pending entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.ordered.len()
    }

    /// No pending entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ordered.is_empty()
    }

    fn new_entry(&mut self, x: i32, y: i32, z: i32, block: u16) -> TickEntry {
        let id = self.next_id;
        self.next_id += 1;
        TickEntry {
            x,
            y,
            z,
            block,
            time: 0,
            priority: 0,
            id,
        }
    }

    fn insert(&mut self, blocks: &BlockRegistry, entry: TickEntry) {
        let dedup = (entry.x, entry.y, entry.z, tick_class(blocks, entry.block));
        if self.pending.contains_key(&dedup) {
            return;
        }
        let key = entry.order_key();
        self.pending.insert(dedup, key);
        self.ordered.insert(key);
        self.by_key.insert(key, entry);
    }

    /// `scheduleBlockUpdateWithPriority` (not during world generation):
    /// added when the chunk is loaded and no equal entry is pending; an air
    /// block keeps scheduled time and priority 0.
    #[allow(clippy::too_many_arguments)]
    pub fn schedule(
        &mut self,
        blocks: &BlockRegistry,
        (x, y, z): (i32, i32, i32),
        block: u16,
        delay: i32,
        priority: i32,
        now: i64,
        chunk_loaded: bool,
    ) {
        let mut entry = self.new_entry(x, y, z, block);
        if !chunk_loaded {
            return;
        }
        if !blocks.fast(block).is_air {
            entry.time = i64::from(delay) + now;
            entry.priority = priority;
        }
        self.insert(blocks, entry);
    }

    /// `func_147446_b`: re-adds a saved entry (no chunk check; priority is
    /// always kept).
    pub fn restore(
        &mut self,
        blocks: &BlockRegistry,
        (x, y, z): (i32, i32, i32),
        block: u16,
        delay: i32,
        priority: i32,
        now: i64,
    ) {
        let mut entry = self.new_entry(x, y, z, block);
        entry.priority = priority;
        if !blocks.fast(block).is_air {
            entry.time = i64::from(delay) + now;
        }
        self.insert(blocks, entry);
    }

    /// The keys `isBlockTickScheduledThisTick` compares for these entries
    /// (position and the block's tick class).
    #[must_use]
    pub fn this_tick_keys(
        blocks: &BlockRegistry,
        entries: &[TickEntry],
    ) -> Vec<(i32, i32, i32, u16)> {
        entries
            .iter()
            .map(|e| (e.x, e.y, e.z, tick_class(blocks, e.block)))
            .collect()
    }

    /// The `isBlockTickScheduledThisTick` probe consumes an entry id.
    pub fn consume_probe_id(&mut self) {
        self.next_id += 1;
    }

    /// The `tickUpdates(false)` selection: up to 1000 due entries leave the
    /// pending lists, in the order they are run.
    pub fn take_due(&mut self, blocks: &BlockRegistry, now: i64) -> Vec<TickEntry> {
        let limit = self.ordered.len().min(1000);
        let mut due = Vec::new();
        for _ in 0..limit {
            let Some(&key) = self.ordered.first() else {
                break;
            };
            let entry = self.by_key[&key];
            if entry.time > now {
                break;
            }
            self.ordered.remove(&key);
            self.by_key.remove(&key);
            self.pending
                .remove(&(entry.x, entry.y, entry.z, tick_class(blocks, entry.block)));
            due.push(entry);
        }
        due
    }

    /// `getPendingBlockUpdates(chunk, false)`: the pending entries within two
    /// blocks of chunk `(cx, cz)`, in scheduled order.
    #[must_use]
    pub fn entries_near_chunk(&self, cx: i32, cz: i32) -> Vec<TickEntry> {
        let (x0, z0) = ((cx << 4) - 2, (cz << 4) - 2);
        let (x1, z1) = (x0 + 16 + 2, z0 + 16 + 2);
        self.ordered
            .iter()
            .map(|k| self.by_key[k])
            .filter(|e| e.x >= x0 && e.x < x1 && e.z >= z0 && e.z < z1)
            .collect()
    }

    /// `TileTicks` of a chunk being saved (`None`: no tag).
    #[must_use]
    pub fn to_nbt(&self, cx: i32, cz: i32, now: i64) -> Option<Vec<NbtCompound>> {
        let entries = self.entries_near_chunk(cx, cz);
        if entries.is_empty() {
            return None;
        }
        Some(
            entries
                .iter()
                .map(|e| {
                    let mut c = NbtCompound::new();
                    c.set_int("i", i32::from(e.block));
                    c.set_int("x", e.x);
                    c.set_int("y", e.y);
                    c.set_int("z", e.z);
                    c.set_int("t", (e.time - now) as i32);
                    c.set_int("p", e.priority);
                    c
                })
                .collect(),
        )
    }

    /// `readChunkFromNBT`'s `TileTicks`: every entry re-added with
    /// `func_147446_b` (unknown ids become air).
    pub fn load_nbt(&mut self, blocks: &BlockRegistry, ticks: &[NbtCompound], now: i64) {
        for c in ticks {
            let id = c.get_int("i");
            let block = u16::try_from(id)
                .ok()
                .filter(|&b| blocks.def_exact(b).is_some())
                .unwrap_or(0);
            self.restore(
                blocks,
                (c.get_int("x"), c.get_int("y"), c.get_int("z")),
                block,
                c.get_int("t"),
                c.get_int("p"),
                now,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_dedup_and_ids() {
        let blocks = BlockRegistry::vanilla();
        let mut t = TickList::new();
        t.schedule(&blocks, (0, 5, 0), 8, 5, 0, 100, true);
        t.schedule(&blocks, (0, 5, 0), 8, 1, 0, 100, true); // duplicate
        t.schedule(&blocks, (1, 5, 0), 8, 1, 0, 100, true);
        t.schedule(&blocks, (2, 5, 0), 8, 1, 0, 100, false); // chunk missing
        t.schedule(&blocks, (3, 5, 0), 94, 2, 0, 100, true);
        t.schedule(&blocks, (3, 5, 0), 93, 9, 0, 100, true); // same repeater
        assert_eq!(t.len(), 3);
        assert_eq!(t.next_id, 6, "every construction takes an id");
        assert!(t.take_due(&blocks, 100).is_empty());
        let due = t.take_due(&blocks, 105);
        assert_eq!(due.len(), 3);
        assert!(t.is_empty());
        let nbt_free = t.to_nbt(0, 0, 105);
        assert!(nbt_free.is_none());
    }
}
