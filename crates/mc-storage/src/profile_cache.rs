//! `PlayerProfileCache`: `usercache.json`, a name <-> UUID cache with a
//! one-month expiry, most recently used first, at most 1000 entries saved.
//!
//! Vanilla keeps a separate by-id map that it forgets to update when a
//! player renames, so the saved file can repeat the old name; here both
//! lookups always agree.

use std::collections::VecDeque;
use std::fs;
use std::io;
use std::path::PathBuf;

use mc_core::java_date;
use mc_core::json::to_gson_string;
use mc_core::util::java_uuid_from_string;
use rustc_hash::FxHashMap;
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::user_list::UserListError;

/// `usercache.json`.
pub const USERCACHE_FILE: &str = "usercache.json";
/// Entries written by `save`.
pub const MAX_SAVED: usize = 1000;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    name: String,
    expires: i64,
}

/// The cache.
#[derive(Debug)]
pub struct ProfileCache {
    path: PathBuf,
    by_id: FxHashMap<Uuid, Entry>,
    by_name: FxHashMap<String, Uuid>,
    /// Most recently used first.
    lru: VecDeque<Uuid>,
}

impl ProfileCache {
    /// An empty cache backed by `path`.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            by_id: FxHashMap::default(),
            by_name: FxHashMap::default(),
            lru: VecDeque::new(),
        }
    }

    /// Loads the file (a missing file leaves the cache empty). Entries are
    /// re-added oldest first so the file's order becomes the LRU order; a
    /// missing or unparsable `expiresOn` gets a fresh month.
    pub fn load(&mut self, now: i64) -> Result<(), UserListError> {
        let text = match fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(source) => {
                return Err(UserListError::Io {
                    path: self.path.clone(),
                    source,
                });
            }
        };
        if text.trim().is_empty() {
            return Ok(());
        }
        let value: Value = serde_json::from_str(&text).map_err(|e| UserListError::Syntax {
            path: self.path.clone(),
            message: e.to_string(),
        })?;
        let Value::Array(items) = value else {
            return Err(UserListError::Syntax {
                path: self.path.clone(),
                message: "Expected BEGIN_ARRAY".into(),
            });
        };
        self.by_id.clear();
        self.by_name.clear();
        self.lru.clear();
        for item in items.iter().rev() {
            let Value::Object(obj) = item else { continue };
            let text = |k: &str| match obj.get(k) {
                Some(Value::String(s)) => Some(s.clone()),
                Some(Value::Number(n)) => Some(n.to_string()),
                Some(Value::Bool(b)) => Some(b.to_string()),
                _ => None,
            };
            let (Some(name), Some(uuid)) = (text("name"), text("uuid")) else {
                continue;
            };
            let Some(id) = java_uuid_from_string(&uuid) else {
                continue;
            };
            let expires = text("expiresOn").and_then(|s| java_date::parse_zoned(&s));
            self.add_at(id, &name, expires, now);
        }
        Ok(())
    }

    /// `func_152649_a`: record a profile seen now (expires in one month).
    pub fn add(&mut self, id: Uuid, name: &str, now: i64) {
        self.add_at(id, name, None, now);
    }

    fn add_at(&mut self, id: Uuid, name: &str, expires: Option<i64>, now: i64) {
        let expires = expires.unwrap_or_else(|| java_date::add_months(now, 1));
        if let Some(old) = self.by_id.get(&id) {
            let old_key = old.name.to_lowercase();
            if self.by_name.get(&old_key) == Some(&id) {
                self.by_name.remove(&old_key);
            }
        }
        self.by_name.insert(name.to_lowercase(), id);
        self.by_id.insert(
            id,
            Entry {
                name: name.to_owned(),
                expires,
            },
        );
        self.touch(id);
    }

    fn touch(&mut self, id: Uuid) {
        self.lru.retain(|&x| x != id);
        self.lru.push_front(id);
    }

    /// `func_152652_a`: the name last seen for `id`.
    #[must_use]
    pub fn name_of(&self, id: Uuid) -> Option<&str> {
        self.by_id.get(&id).map(|e| e.name.as_str())
    }

    /// `getGameProfileForUsername` without the Mojang lookup: a cached,
    /// unexpired entry (expired ones are dropped), marked as recently used.
    pub fn lookup(&mut self, name: &str, now: i64) -> Option<(Uuid, String)> {
        let id = *self.by_name.get(&name.to_lowercase())?;
        let entry = self.by_id.get(&id)?.clone();
        if now >= entry.expires {
            self.by_id.remove(&id);
            self.by_name.remove(&name.to_lowercase());
            self.lru.retain(|&x| x != id);
            return None;
        }
        self.touch(id);
        Some((id, entry.name))
    }

    /// `func_152658_c`: compact Gson JSON of the 1000 most recent entries.
    pub fn save(&self) -> io::Result<()> {
        let list: Vec<Value> = self
            .lru
            .iter()
            .take(MAX_SAVED)
            .filter_map(|id| {
                let e = self.by_id.get(id)?;
                let mut obj = Map::new();
                obj.insert("name".into(), e.name.clone().into());
                obj.insert("uuid".into(), id.hyphenated().to_string().into());
                obj.insert(
                    "expiresOn".into(),
                    java_date::format_zoned(e.expires).into(),
                );
                Some(Value::Object(obj))
            })
            .collect();
        fs::write(&self.path, to_gson_string(&Value::Array(list)))
    }

    /// Number of cached profiles.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    /// Nothing cached.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lru_order_rename_and_expiry() {
        let path = std::env::temp_dir().join(format!("mc-usercache-{}.json", std::process::id()));
        let mut c = ProfileCache::new(&path);
        let now = java_date::parse_zoned("2026-01-31 00:00:00 +0000").unwrap();
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        c.add(a, "Alpha", now);
        c.add(b, "Beta", now);
        c.add(a, "AlphaRenamed", now);
        assert_eq!(c.name_of(a), Some("AlphaRenamed"));
        assert!(c.lookup("alpha", now).is_none(), "old name forgotten");
        assert_eq!(c.lookup("ALPHARENAMED", now).unwrap().0, a);
        c.save().unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.starts_with(r#"[{"name":"AlphaRenamed","uuid":"00000000-0000-0000-0000-000000000001","expiresOn":"2026-02-28 00:00:00 +0000"}"#), "{text}");

        let mut back = ProfileCache::new(&path);
        back.load(now).unwrap();
        assert_eq!(back.lru, c.lru);
        let later = java_date::add_months(now, 2);
        assert!(
            back.lookup("beta", later).is_none(),
            "expired after a month"
        );
        let _ = fs::remove_file(&path);
    }
}
