//! `DataWatcher`: an entity's synchronised fields (ids `0..=31`) with the
//! change tracking that drives `S1CPacketEntityMetadata`.
//!
//! Vanilla keeps the objects in a `HashMap<Integer, WatchableObject>` and
//! writes them in that map's iteration order; [`DataWatcher::iter`]
//! reproduces it (Java 8 `HashMap`: bucket `id & (capacity - 1)`, then
//! insertion order within a bucket, capacity 16 doubling past 75% load).
//! A new object starts *watched*, so the first `getChanged` after any
//! update also carries every object never sent that way.

use crate::nbt::NbtCompound;

/// An item stack as a watched value (`writeItemStackToBuffer` fields).
#[derive(Debug, Clone, PartialEq)]
pub struct WatchedItem {
    /// Item id.
    pub id: i16,
    /// Stack size.
    pub count: i8,
    /// Damage.
    pub damage: i16,
    /// Tag sent with the stack.
    pub tag: Option<NbtCompound>,
}

/// A watched value; the variant is the wire type (`0..=6`).
#[derive(Debug, Clone, PartialEq)]
pub enum WatchedValue {
    /// Type 0.
    Byte(i8),
    /// Type 1.
    Short(i16),
    /// Type 2.
    Int(i32),
    /// Type 3.
    Float(f32),
    /// Type 4.
    String(String),
    /// Type 5 (`None` = no stack).
    Item(Option<WatchedItem>),
    /// Type 6: `ChunkCoordinates`.
    Coords(i32, i32, i32),
}

impl WatchedValue {
    /// Wire type id.
    #[must_use]
    pub fn type_id(&self) -> u8 {
        match self {
            Self::Byte(_) => 0,
            Self::Short(_) => 1,
            Self::Int(_) => 2,
            Self::Float(_) => 3,
            Self::String(_) => 4,
            Self::Item(_) => 5,
            Self::Coords(..) => 6,
        }
    }
}

/// One entry: id and value.
#[derive(Debug, Clone, PartialEq)]
pub struct WatchedEntry {
    /// Data value id (`0..=31`).
    pub id: u8,
    /// Value.
    pub value: WatchedValue,
}

#[derive(Debug, Clone, PartialEq)]
struct Slot {
    entry: WatchedEntry,
    watched: bool,
}

/// Errors adding objects (vanilla throws `IllegalArgumentException`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DataWatcherError {
    /// Id above 31.
    #[error("Data value id is too big with {0}! (Max is 31)")]
    IdTooBig(u8),
    /// Id already present.
    #[error("Duplicate id value for {0}!")]
    Duplicate(u8),
}

/// An entity's `DataWatcher`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DataWatcher {
    /// In insertion order.
    slots: Vec<Slot>,
    object_changed: bool,
}

impl DataWatcher {
    /// An empty watcher (`isBlank`).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// `addObject(id, value)`: registered as watched, without marking the
    /// watcher changed.
    pub fn add(&mut self, id: u8, value: WatchedValue) -> Result<(), DataWatcherError> {
        if id > 31 {
            return Err(DataWatcherError::IdTooBig(id));
        }
        if self.slots.iter().any(|s| s.entry.id == id) {
            return Err(DataWatcherError::Duplicate(id));
        }
        self.slots.push(Slot {
            entry: WatchedEntry { id, value },
            watched: true,
        });
        Ok(())
    }

    /// `getIsBlank()`: nothing was ever added.
    #[must_use]
    pub fn is_blank(&self) -> bool {
        self.slots.is_empty()
    }

    /// The value of `id`.
    #[must_use]
    pub fn get(&self, id: u8) -> Option<&WatchedValue> {
        self.slots
            .iter()
            .find(|s| s.entry.id == id)
            .map(|s| &s.entry.value)
    }

    /// `updateObject(id, value)`: marks the object and the watcher changed
    /// when the value differs (Java `equals`: floats compare by bits, item
    /// stacks by identity, so a new stack always counts as a change).
    pub fn update(&mut self, id: u8, value: WatchedValue) {
        let Some(slot) = self.slots.iter_mut().find(|s| s.entry.id == id) else {
            return;
        };
        let same = match (&slot.entry.value, &value) {
            (WatchedValue::Float(a), WatchedValue::Float(b)) => a.to_bits() == b.to_bits(),
            // ItemStack does not override equals: a new stack always differs.
            (WatchedValue::Item(_), WatchedValue::Item(_)) => false,
            (a, b) => a == b,
        };
        if !same {
            slot.entry.value = value;
            slot.watched = true;
            self.object_changed = true;
        }
    }

    /// `setObjectWatched(id)`: the object goes out with the next
    /// `getChanged` whatever its value.
    pub fn set_watched(&mut self, id: u8) {
        if let Some(slot) = self.slots.iter_mut().find(|s| s.entry.id == id) {
            slot.watched = true;
            self.object_changed = true;
        }
    }

    /// Replaces the value of `id` without marking anything: the value a
    /// Java watcher holds by reference changed in place (a watched item
    /// stack whose size the owner changed).
    pub fn set_silently(&mut self, id: u8, value: WatchedValue) {
        if let Some(slot) = self.slots.iter_mut().find(|s| s.entry.id == id) {
            slot.entry.value = value;
        }
    }

    /// `hasObjectChanged()`.
    #[must_use]
    pub fn has_changed(&self) -> bool {
        self.object_changed
    }

    /// Java `HashMap` iteration order of the slots.
    fn order(&self) -> Vec<usize> {
        let mut capacity = 16usize;
        while self.slots.len() * 4 > capacity * 3 {
            capacity *= 2;
        }
        let mut order: Vec<usize> = (0..self.slots.len()).collect();
        // Stable sort keeps insertion order within a bucket.
        order.sort_by_key(|&i| usize::from(self.slots[i].entry.id) & (capacity - 1));
        order
    }

    /// `getAllWatched()` (and `func_151509_a`): every object, in map order.
    #[must_use]
    pub fn all(&self) -> Vec<WatchedEntry> {
        self.order()
            .into_iter()
            .map(|i| self.slots[i].entry.clone())
            .collect()
    }

    /// `getChanged()`: the watched objects (clearing their flags) when the
    /// watcher changed, else `None`; resets the changed flag either way.
    pub fn take_changed(&mut self) -> Option<Vec<WatchedEntry>> {
        let mut out = None;
        if self.object_changed {
            for i in self.order() {
                let slot = &mut self.slots[i];
                if slot.watched {
                    slot.watched = false;
                    out.get_or_insert_with(Vec::new).push(slot.entry.clone());
                }
            }
        }
        self.object_changed = false;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashmap_order_and_first_change_quirk() {
        let mut w = DataWatcher::new();
        for (id, v) in [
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
            w.add(id, v).unwrap();
        }
        let ids: Vec<u8> = w.all().iter().map(|e| e.id).collect();
        assert_eq!(ids, [0, 16, 1, 17, 18, 6, 7, 8, 9]);
        assert!(
            w.take_changed().is_none(),
            "added objects alone do not count"
        );
        w.update(6, WatchedValue::Float(20.0));
        assert_eq!(
            w.take_changed().unwrap().len(),
            9,
            "everything still watched"
        );
        w.update(0, WatchedValue::Byte(2));
        w.update(0, WatchedValue::Byte(2));
        assert_eq!(w.take_changed().unwrap().len(), 1);
        assert_eq!(
            w.add(16, WatchedValue::Byte(0)),
            Err(DataWatcherError::Duplicate(16))
        );
        assert_eq!(
            w.add(32, WatchedValue::Byte(0)),
            Err(DataWatcherError::IdTooBig(32))
        );
    }
}
