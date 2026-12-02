//! `UserList` and its entries: `ops.json`, `whitelist.json`,
//! `banned-players.json` and `banned-ips.json`.
//!
//! Files are pretty-printed Gson arrays of objects. Entries are keyed by the
//! profile UUID string (players) or the IP text (IP bans); entries whose key
//! fields are missing or invalid are skipped on load, like vanilla.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use mc_core::java_date;
use mc_core::json::to_gson_pretty_string;
use mc_core::util::java_uuid_from_string;
use serde_json::{Map, Value};
use uuid::Uuid;

/// File names, relative to the server directory.
pub const OPS_FILE: &str = "ops.json";
/// `whitelist.json`.
pub const WHITELIST_FILE: &str = "whitelist.json";
/// `banned-players.json`.
pub const BANNED_PLAYERS_FILE: &str = "banned-players.json";
/// `banned-ips.json`.
pub const BANNED_IPS_FILE: &str = "banned-ips.json";

/// Errors reading a list file.
#[derive(Debug, thiserror::Error)]
pub enum UserListError {
    /// I/O failure other than a missing file.
    #[error("{path}: {source}")]
    Io {
        /// File.
        path: PathBuf,
        /// Cause.
        #[source]
        source: io::Error,
    },
    /// The file is not a JSON array (vanilla's Gson throws at startup).
    #[error("{path}: {message}")]
    Syntax {
        /// File.
        path: PathBuf,
        /// Parser message.
        message: String,
    },
}

/// `JsonElement.getAsString()` for primitives; `None` for null, arrays and objects.
fn as_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// A profile reference stored in a list (`uuid` + `name`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListProfile {
    /// Profile id.
    pub id: Uuid,
    /// Name when the entry was written.
    pub name: String,
}

impl ListProfile {
    fn read(obj: &Map<String, Value>) -> Option<Self> {
        let uuid = as_string(obj.get("uuid")?)?;
        let name = as_string(obj.get("name")?)?;
        Some(Self {
            id: java_uuid_from_string(&uuid)?,
            name,
        })
    }

    fn write(&self, obj: &mut Map<String, Value>) {
        obj.insert("uuid".into(), self.id.hyphenated().to_string().into());
        obj.insert("name".into(), self.name.clone().into());
    }

    /// `UserList.getObjectKey(profile)`: `profile.getId().toString()`.
    #[must_use]
    pub fn key_for(id: Uuid) -> String {
        id.hyphenated().to_string()
    }
}

/// `BanEntry` fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BanDetails {
    /// `created` (Unix millis).
    pub created: i64,
    /// `source` (who banned).
    pub source: String,
    /// `expires` (`None` = `"forever"`).
    pub expires: Option<i64>,
    /// `reason`.
    pub reason: String,
}

impl BanDetails {
    /// Defaults of `new BanEntry(value, null, null, null, null)`.
    #[must_use]
    pub fn new(
        created: i64,
        source: Option<String>,
        expires: Option<i64>,
        reason: Option<String>,
    ) -> Self {
        Self {
            created,
            source: source.unwrap_or_else(|| "(Unknown)".into()),
            expires,
            reason: reason.unwrap_or_else(|| "Banned by an operator.".into()),
        }
    }

    fn read(obj: &Map<String, Value>, now: i64) -> Self {
        let text = |k: &str| obj.get(k).and_then(as_string);
        Self {
            created: text("created")
                .and_then(|s| java_date::parse_zoned(&s))
                .unwrap_or(now),
            source: text("source").unwrap_or_else(|| "(Unknown)".into()),
            // "forever" (or anything unparsable) means no expiry.
            expires: text("expires").and_then(|s| java_date::parse_zoned(&s)),
            reason: text("reason").unwrap_or_else(|| "Banned by an operator.".into()),
        }
    }

    fn write(&self, obj: &mut Map<String, Value>) {
        obj.insert(
            "created".into(),
            java_date::format_zoned(self.created).into(),
        );
        obj.insert("source".into(), self.source.clone().into());
        obj.insert(
            "expires".into(),
            self.expires
                .map_or_else(|| "forever".to_owned(), java_date::format_zoned)
                .into(),
        );
        obj.insert("reason".into(), self.reason.clone().into());
    }

    /// `hasBanExpired()`.
    #[must_use]
    pub fn expired(&self, now: i64) -> bool {
        self.expires.is_some_and(|e| e < now)
    }
}

/// One list entry type.
pub trait ListEntry: Sized + Clone {
    /// The map key (`getObjectKey`).
    fn key(&self) -> String;
    /// `createEntry(json)`; `None` drops the entry.
    fn read(obj: &Map<String, Value>, now: i64) -> Option<Self>;
    /// `onSerialization`.
    fn write(&self) -> Map<String, Value>;
    /// `hasBanExpired()`.
    fn expired(&self, _now: i64) -> bool {
        false
    }
}

/// `UserListOpsEntry`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpEntry {
    /// The operator.
    pub profile: ListProfile,
    /// Permission level (`op-permission-level` when added by `/op`).
    pub level: i32,
}

impl ListEntry for OpEntry {
    fn key(&self) -> String {
        ListProfile::key_for(self.profile.id)
    }

    fn read(obj: &Map<String, Value>, _now: i64) -> Option<Self> {
        let profile = ListProfile::read(obj)?;
        let level = match obj.get("level") {
            Some(Value::Number(n)) => n.as_i64().map_or(0, |v| v as i32),
            Some(Value::String(s)) => s.trim().parse().unwrap_or(0),
            _ => 0,
        };
        Some(Self { profile, level })
    }

    fn write(&self) -> Map<String, Value> {
        let mut obj = Map::new();
        self.profile.write(&mut obj);
        obj.insert("level".into(), self.level.into());
        obj
    }
}

/// `UserListWhitelistEntry`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WhitelistEntry {
    /// The allowed player.
    pub profile: ListProfile,
}

impl ListEntry for WhitelistEntry {
    fn key(&self) -> String {
        ListProfile::key_for(self.profile.id)
    }

    fn read(obj: &Map<String, Value>, _now: i64) -> Option<Self> {
        Some(Self {
            profile: ListProfile::read(obj)?,
        })
    }

    fn write(&self) -> Map<String, Value> {
        let mut obj = Map::new();
        self.profile.write(&mut obj);
        obj
    }
}

/// `UserListBansEntry`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerBan {
    /// The banned player.
    pub profile: ListProfile,
    /// Ban details.
    pub ban: BanDetails,
}

impl ListEntry for PlayerBan {
    fn key(&self) -> String {
        ListProfile::key_for(self.profile.id)
    }

    fn read(obj: &Map<String, Value>, now: i64) -> Option<Self> {
        Some(Self {
            profile: ListProfile::read(obj)?,
            ban: BanDetails::read(obj, now),
        })
    }

    fn write(&self) -> Map<String, Value> {
        let mut obj = Map::new();
        self.profile.write(&mut obj);
        self.ban.write(&mut obj);
        obj
    }

    fn expired(&self, now: i64) -> bool {
        self.ban.expired(now)
    }
}

/// `IPBanEntry`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IpBan {
    /// Banned address text (e.g. `127.0.0.1`).
    pub ip: String,
    /// Ban details.
    pub ban: BanDetails,
}

impl ListEntry for IpBan {
    fn key(&self) -> String {
        self.ip.clone()
    }

    fn read(obj: &Map<String, Value>, now: i64) -> Option<Self> {
        Some(Self {
            ip: as_string(obj.get("ip")?)?,
            ban: BanDetails::read(obj, now),
        })
    }

    fn write(&self) -> Map<String, Value> {
        let mut obj = Map::new();
        obj.insert("ip".into(), self.ip.clone().into());
        self.ban.write(&mut obj);
        obj
    }

    fn expired(&self, now: i64) -> bool {
        self.ban.expired(now)
    }
}

/// `UserList<E>`.
#[derive(Debug, Clone)]
pub struct UserList<E> {
    path: PathBuf,
    entries: IndexMap<String, E>,
}

impl<E: ListEntry> UserList<E> {
    /// An empty list backed by `path`.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            entries: IndexMap::new(),
        }
    }

    /// `readSavedFile`. A missing file yields an empty list (`Ok(false)`
    /// means "not found"); a file that is not a JSON array is an error,
    /// as vanilla's Gson aborts startup on it.
    pub fn load(&mut self, now: i64) -> Result<bool, UserListError> {
        let text = match fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(source) => {
                return Err(UserListError::Io {
                    path: self.path.clone(),
                    source,
                });
            }
        };
        let syntax = |message: String| UserListError::Syntax {
            path: self.path.clone(),
            message,
        };
        // Gson.fromJson of an empty document is null: the list stays as is.
        if text.trim().is_empty() {
            return Ok(true);
        }
        let value: Value = serde_json::from_str(&text).map_err(|e| syntax(e.to_string()))?;
        let Value::Array(items) = value else {
            return Err(syntax("Expected BEGIN_ARRAY".into()));
        };
        self.entries.clear();
        for item in items {
            if let Value::Object(obj) = item
                && let Some(entry) = E::read(&obj, now)
            {
                self.entries.insert(entry.key(), entry);
            }
        }
        Ok(true)
    }

    /// `writeChanges`: pretty Gson JSON, UTF-8.
    pub fn save(&self) -> io::Result<()> {
        let array = Value::Array(
            self.entries
                .values()
                .map(|e| Value::Object(e.write()))
                .collect(),
        );
        fs::write(&self.path, to_gson_pretty_string(&array))
    }

    /// The file this list reads and writes.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// `removeExpired`.
    pub fn remove_expired(&mut self, now: i64) {
        self.entries.retain(|_, e| !e.expired(now));
    }

    /// `getEntry(key)`: purges expired entries first.
    pub fn get(&mut self, key: &str, now: i64) -> Option<&E> {
        self.remove_expired(now);
        self.entries.get(key)
    }

    /// `hasEntry(key)` (no expiry check).
    #[must_use]
    pub fn contains(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    /// `addEntry` (replaces an existing entry with the same key) and save.
    pub fn add(&mut self, entry: E) -> io::Result<()> {
        self.entries.insert(entry.key(), entry);
        self.save()
    }

    /// `removeEntry` and save.
    pub fn remove(&mut self, key: &str) -> io::Result<Option<E>> {
        let removed = self.entries.shift_remove(key);
        self.save()?;
        Ok(removed)
    }

    /// Entries in file order.
    pub fn entries(&self) -> impl Iterator<Item = &E> {
        self.entries.values()
    }

    /// Number of entries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// No entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Profile lists also support case-insensitive name lookups
/// (`getGameProfileFromName` / `isUsernameBanned`).
pub trait ProfileEntry {
    /// The entry's profile.
    fn profile(&self) -> &ListProfile;
}

impl ProfileEntry for OpEntry {
    fn profile(&self) -> &ListProfile {
        &self.profile
    }
}

impl ProfileEntry for WhitelistEntry {
    fn profile(&self) -> &ListProfile {
        &self.profile
    }
}

impl ProfileEntry for PlayerBan {
    fn profile(&self) -> &ListProfile {
        &self.profile
    }
}

impl<E: ListEntry + ProfileEntry> UserList<E> {
    /// First entry whose stored name equals `name` ignoring case.
    #[must_use]
    pub fn by_name(&self, name: &str) -> Option<&E> {
        self.entries
            .values()
            .find(|e| e.profile().name.eq_ignore_ascii_case(name))
    }

    /// `hasEntry(profile)` by id.
    #[must_use]
    pub fn contains_id(&self, id: Uuid) -> bool {
        self.contains(&ListProfile::key_for(id))
    }
}

/// `BanList.addressToString`: the IP part of a socket address.
#[must_use]
pub fn address_key(addr: std::net::SocketAddr) -> String {
    addr.ip().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mc-lists-{}-{}",
            std::process::id(),
            java_date::now_millis()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn missing_file_and_round_trip() {
        let path = temp("ops.json");
        let mut ops: UserList<OpEntry> = UserList::new(&path);
        assert!(!ops.load(0).unwrap());
        ops.save().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "[]");
        let id = Uuid::from_u128(0x0123);
        ops.add(OpEntry {
            profile: ListProfile {
                id,
                name: "Notch".into(),
            },
            level: 4,
        })
        .unwrap();
        let mut back: UserList<OpEntry> = UserList::new(&path);
        assert!(back.load(0).unwrap());
        assert_eq!(back.by_name("notch").unwrap().level, 4);
        assert!(back.contains_id(id));
    }

    #[test]
    fn skips_bad_entries_and_reads_lenient_fields() {
        let path = temp("banned-players.json");
        fs::write(
            &path,
            r#"[
              {"uuid": "1-2-3-4-5", "name": "Short", "expires": "forever"},
              {"name": "NoUuid"},
              {"uuid": "not-a-uuid", "name": "Bad"},
              {"uuid": "069a79f4-44e9-4726-a5be-fca90e38aaf5", "name": "Notch",
               "created": "garbage", "expires": "2000-01-01 00:00:00 +0000", "reason": "old"},
              42
            ]"#,
        )
        .unwrap();
        let mut bans: UserList<PlayerBan> = UserList::new(&path);
        bans.load(1_000).unwrap();
        assert_eq!(bans.len(), 2);
        let short = bans.by_name("short").unwrap();
        assert_eq!(short.ban.reason, "Banned by an operator.");
        assert_eq!(short.ban.source, "(Unknown)");
        assert_eq!(short.ban.created, 1_000, "missing created = now");
        let notch_key =
            ListProfile::key_for(Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap());
        assert!(bans.contains(&notch_key));
        assert!(
            bans.get(&notch_key, java_date::now_millis()).is_none(),
            "expired bans are purged on lookup"
        );
    }

    #[test]
    fn rejects_non_array() {
        let path = temp("whitelist.json");
        fs::write(&path, "{\"oops\": 1}").unwrap();
        let mut list: UserList<WhitelistEntry> = UserList::new(&path);
        assert!(list.load(0).is_err());
    }

    #[test]
    fn ip_keys() {
        let addr: std::net::SocketAddr = "127.0.0.1:51234".parse().unwrap();
        assert_eq!(address_key(addr), "127.0.0.1");
    }
}
