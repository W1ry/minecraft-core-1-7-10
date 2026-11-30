//! `RegistryNamespaced` / `RegistryNamespacedDefaultedByKey`: objects
//! addressable both by numeric id and by `namespace:path` name.
//!
//! Ids index a dense `Vec`, so lookups by id are O(1). Names without a
//! namespace get `minecraft:` (`ensureNamespaced`). A registry built with a
//! default key answers unknown ids and names with that entry, exactly like
//! the block registry's `"air"` fallback. Mods register further ids at run
//! time; nothing here is a closed enum.

use rustc_hash::FxHashMap;

/// Adds the `minecraft:` namespace when `name` has none.
#[must_use]
pub fn ensure_namespaced(name: &str) -> String {
    if name.contains(':') {
        name.to_owned()
    } else {
        format!("minecraft:{name}")
    }
}

/// Registration failures (vanilla's `HashBiMap` throws on these).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RegistryError {
    /// The id is already taken.
    #[error("id {id} is already registered as {existing}")]
    DuplicateId {
        /// Requested id.
        id: u32,
        /// Name holding it.
        existing: String,
    },
    /// The name is already taken.
    #[error("name {0} is already registered")]
    DuplicateName(String),
    /// The id exceeds [`MAX_REGISTRY_ID`].
    #[error("id {0} exceeds the largest registry id")]
    IdTooLarge(u32),
}

/// Largest id a registry accepts (ids index a dense table; vanilla item ids
/// are shorts).
pub const MAX_REGISTRY_ID: u32 = 65_535;

/// A namespaced registry of `T`.
#[derive(Debug, Clone)]
pub struct NamespacedRegistry<T> {
    by_id: Vec<Option<(String, T)>>,
    ids: FxHashMap<String, u32>,
    default_key: Option<String>,
    default_id: Option<u32>,
}

impl<T> Default for NamespacedRegistry<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> NamespacedRegistry<T> {
    /// A registry without a default (`RegistryNamespaced`).
    #[must_use]
    pub fn new() -> Self {
        Self {
            by_id: Vec::new(),
            ids: FxHashMap::default(),
            default_key: None,
            default_id: None,
        }
    }

    /// A registry whose misses resolve to the entry registered as
    /// `default_key` (`RegistryNamespacedDefaultedByKey`).
    #[must_use]
    pub fn with_default(default_key: &str) -> Self {
        Self {
            default_key: Some(ensure_namespaced(default_key)),
            ..Self::new()
        }
    }

    /// `addObject(id, name, value)`.
    pub fn register(&mut self, id: u32, name: &str, value: T) -> Result<(), RegistryError> {
        let name = ensure_namespaced(name);
        if id > MAX_REGISTRY_ID {
            return Err(RegistryError::IdTooLarge(id));
        }
        if let Some(Some((existing, _))) = self.by_id.get(id as usize) {
            return Err(RegistryError::DuplicateId {
                id,
                existing: existing.clone(),
            });
        }
        if self.ids.contains_key(&name) {
            return Err(RegistryError::DuplicateName(name));
        }
        if self.by_id.len() <= id as usize {
            self.by_id.resize_with(id as usize + 1, || None);
        }
        if self.default_key.as_deref() == Some(name.as_str()) {
            self.default_id = Some(id);
        }
        self.ids.insert(name.clone(), id);
        self.by_id[id as usize] = Some((name, value));
        Ok(())
    }

    fn default_entry(&self) -> Option<&T> {
        self.default_id
            .and_then(|id| self.by_id.get(id as usize)?.as_ref().map(|(_, v)| v))
    }

    /// `getObjectById`: falls back to the default entry when there is one.
    #[must_use]
    pub fn get(&self, id: u32) -> Option<&T> {
        self.get_exact(id).or_else(|| self.default_entry())
    }

    /// The entry registered at `id`, without the default fallback.
    #[must_use]
    pub fn get_exact(&self, id: u32) -> Option<&T> {
        self.by_id.get(id as usize)?.as_ref().map(|(_, v)| v)
    }

    /// `getObject(name)`: falls back to the default entry when there is one.
    #[must_use]
    pub fn get_by_name(&self, name: &str) -> Option<&T> {
        self.id_of(name)
            .and_then(|id| self.get_exact(id))
            .or_else(|| self.default_entry())
    }

    /// Numeric id for `name`.
    #[must_use]
    pub fn id_of(&self, name: &str) -> Option<u32> {
        self.ids.get(&ensure_namespaced(name)).copied()
    }

    /// `getNameForObject` by id.
    #[must_use]
    pub fn name_of(&self, id: u32) -> Option<&str> {
        self.by_id
            .get(id as usize)?
            .as_ref()
            .map(|(n, _)| n.as_str())
    }

    /// `containsId`.
    #[must_use]
    pub fn contains_id(&self, id: u32) -> bool {
        self.get_exact(id).is_some()
    }

    /// `containsKey`.
    #[must_use]
    pub fn contains_name(&self, name: &str) -> bool {
        self.id_of(name).is_some()
    }

    /// Entries in id order (`iterator()` skips empty ids).
    pub fn iter(&self) -> impl Iterator<Item = (u32, &str, &T)> {
        self.by_id
            .iter()
            .enumerate()
            .filter_map(|(id, e)| e.as_ref().map(|(n, v)| (id as u32, n.as_str(), v)))
    }

    /// The id of the default entry, if it is registered.
    #[must_use]
    pub fn default_id(&self) -> Option<u32> {
        self.default_id
    }

    /// One past the highest registered id.
    #[must_use]
    pub fn id_bound(&self) -> u32 {
        self.by_id.len() as u32
    }

    /// Number of entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// No entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn namespacing_ids_and_defaults() {
        let mut r = NamespacedRegistry::with_default("air");
        r.register(0, "air", "AIR").unwrap();
        r.register(1, "stone", "STONE").unwrap();
        r.register(200, "mymod:ore", "ORE").unwrap();
        assert_eq!(r.get(1), Some(&"STONE"));
        assert_eq!(r.get(7), Some(&"AIR"), "unknown id -> default");
        assert_eq!(r.get_exact(7), None);
        assert_eq!(r.get_by_name("minecraft:stone"), Some(&"STONE"));
        assert_eq!(r.get_by_name("stone"), Some(&"STONE"));
        assert_eq!(r.get_by_name("nope"), Some(&"AIR"));
        assert_eq!(r.name_of(200), Some("mymod:ore"));
        assert_eq!(r.id_of("mymod:ore"), Some(200));
        assert_eq!(
            r.iter().map(|(id, _, _)| id).collect::<Vec<_>>(),
            [0, 1, 200]
        );
        assert!(r.register(1, "other", "X").is_err());
        assert!(r.register(5, "minecraft:stone", "X").is_err());
        assert_eq!(
            r.register(u32::MAX, "huge", "X"),
            Err(RegistryError::IdTooLarge(u32::MAX))
        );
        assert_eq!(r.default_id(), Some(0));
        let plain: NamespacedRegistry<u8> = NamespacedRegistry::new();
        assert_eq!(plain.get(0), None);
    }
}
