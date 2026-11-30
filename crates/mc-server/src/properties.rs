//! `server.properties`: a `java.util.Properties` reader/writer and the
//! `PropertyManager` default-filling semantics of the dedicated server.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use tracing::{info, warn};

/// Parses `java.util.Properties.load` text (ISO-8859-1 already decoded).
///
/// Supports `#`/`!` comments, `=`/`:`/whitespace separators, backslash line
/// continuations and the `\t \n \r \f \uXXXX \x` escapes. Later duplicates
/// replace earlier ones, keeping the first position.
#[must_use]
pub fn parse_properties(text: &str) -> Vec<(String, String)> {
    let mut entries: Vec<(String, String)> = Vec::new();
    // `\r`, `\n` and `\r\n` all terminate a line.
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines = text.split('\n');
    while let Some(raw) = lines.next() {
        let mut logical = raw.trim_start_matches([' ', '\t', '\u{c}']).to_owned();
        if logical.is_empty() || logical.starts_with('#') || logical.starts_with('!') {
            continue;
        }
        // An odd number of trailing backslashes continues the line.
        while ends_with_odd_backslashes(&logical) {
            logical.pop();
            match lines.next() {
                Some(next) => logical.push_str(next.trim_start_matches([' ', '\t', '\u{c}'])),
                None => break,
            }
        }
        let (key, value) = split_key_value(&logical);
        let key = unescape(key);
        let value = unescape(value);
        match entries.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = value,
            None => entries.push((key, value)),
        }
    }
    entries
}

fn ends_with_odd_backslashes(s: &str) -> bool {
    s.bytes().rev().take_while(|&b| b == b'\\').count() % 2 == 1
}

fn split_key_value(line: &str) -> (&str, &str) {
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut key_end = line.len();
    let mut value_start = line.len();
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'=' | b':' => {
                key_end = i;
                value_start = i + 1;
                break;
            }
            b' ' | b'\t' | b'\x0c' => {
                key_end = i;
                // Skip whitespace, then at most one separator.
                let mut j = i;
                while j < bytes.len() && matches!(bytes[j], b' ' | b'\t' | b'\x0c') {
                    j += 1;
                }
                if j < bytes.len() && matches!(bytes[j], b'=' | b':') {
                    j += 1;
                }
                value_start = j;
                break;
            }
            _ => i += 1,
        }
    }
    let key_end = key_end.min(line.len());
    let value = line
        .get(value_start.min(line.len())..)
        .unwrap_or_default()
        .trim_start_matches([' ', '\t', '\u{c}']);
    (&line[..key_end], value)
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('f') => out.push('\u{c}'),
            Some('u') => {
                let hex: String = chars.by_ref().take(4).collect();
                match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    Some(ch) if hex.len() == 4 => out.push(ch),
                    // Java throws "Malformed \uxxxx encoding"; keep the text.
                    _ => {
                        out.push_str("\\u");
                        out.push_str(&hex);
                    }
                }
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// `Properties.saveConvert`.
fn escape(s: &str, is_key: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for (i, c) in s.chars().enumerate() {
        match c {
            ' ' if i == 0 || is_key => out.push_str("\\ "),
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\u{c}' => out.push_str("\\f"),
            '=' | ':' | '#' | '!' => {
                out.push('\\');
                out.push(c);
            }
            c if !(' '..='~').contains(&c) => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    out.push_str(&format!("\\u{unit:04X}"));
                }
            }
            c => out.push(c),
        }
    }
    out
}

/// `new Date().toString()` in UTC, e.g. `Mon Nov 30 17:05:09 UTC 2026`.
fn java_date_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!(
        "{} {} {:02} {:02}:{:02}:{:02} UTC {}",
        DAYS[days.rem_euclid(7) as usize],
        MONTHS[(month - 1) as usize],
        day,
        rem / 3600,
        rem / 60 % 60,
        rem % 60,
        year
    )
}

/// `PropertyManager`: typed getters that insert (and persist) defaults.
#[derive(Debug)]
pub struct PropertyManager {
    path: PathBuf,
    entries: Vec<(String, String)>,
    dirty: bool,
}

impl PropertyManager {
    /// Loads `path`, or starts empty ("Generating new properties file").
    pub fn load(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let (entries, dirty) = match fs::read(&path) {
            // Properties.load(InputStream) decodes ISO-8859-1.
            Ok(bytes) => (
                parse_properties(&bytes.iter().map(|&b| char::from(b)).collect::<String>()),
                false,
            ),
            Err(e) => {
                if e.kind() != io::ErrorKind::NotFound {
                    warn!("Failed to load {}: {e}", path.display());
                }
                warn!("{} does not exist", path.display());
                info!("Generating new properties file");
                (Vec::new(), true)
            }
        };
        Self {
            path,
            entries,
            dirty,
        }
    }

    /// Raw lookup.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// `setProperty`.
    pub fn set(&mut self, key: &str, value: impl Into<String>) {
        let value = value.into();
        match self.entries.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = value,
            None => self.entries.push((key.to_owned(), value)),
        }
        self.dirty = true;
    }

    /// `getStringProperty(key, default)`.
    pub fn string(&mut self, key: &str, default: &str) -> String {
        if let Some(v) = self.get(key) {
            return v.to_owned();
        }
        self.set(key, default);
        default.to_owned()
    }

    /// `getIntProperty(key, default)`: unparsable values are replaced by the default.
    pub fn int(&mut self, key: &str, default: i32) -> i32 {
        match self.get(key).map(str::parse::<i32>) {
            Some(Ok(v)) => v,
            _ => {
                self.set(key, default.to_string());
                default
            }
        }
    }

    /// `getBooleanProperty(key, default)`: `Boolean.parseBoolean`
    /// (only a case-insensitive `"true"` is true).
    pub fn bool(&mut self, key: &str, default: bool) -> bool {
        self.string(key, if default { "true" } else { "false" })
            .eq_ignore_ascii_case("true")
    }

    /// `saveProperties` when anything changed.
    pub fn save_if_dirty(&mut self) -> io::Result<()> {
        if !self.dirty {
            return Ok(());
        }
        let mut text = String::from("#Minecraft server properties\n");
        text.push('#');
        text.push_str(&java_date_now());
        text.push('\n');
        for (k, v) in &self.entries {
            text.push_str(&escape(k, true));
            text.push('=');
            text.push_str(&escape(v, false));
            text.push('\n');
        }
        fs::write(&self.path, text)?;
        self.dirty = false;
        Ok(())
    }

    /// File this manager reads and writes.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Settings the Phase A server uses (defaults from `03_External_Contracts.md` §4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerProperties {
    /// `server-ip` (empty = all interfaces).
    pub server_ip: String,
    /// `server-port`.
    pub server_port: i32,
    /// `online-mode`.
    pub online_mode: bool,
    /// `motd`.
    pub motd: String,
    /// `max-players`.
    pub max_players: i32,
    /// `view-distance` (clamped to `3..=20` by `PlayerManager`).
    pub view_distance: i32,
    /// `level-name`.
    pub level_name: String,
    /// `level-seed`.
    pub level_seed: String,
    /// `level-type`.
    pub level_type: String,
    /// `generator-settings`.
    pub generator_settings: String,
    /// `gamemode`.
    pub gamemode: i32,
    /// `difficulty`.
    pub difficulty: i32,
    /// `hardcore`.
    pub hardcore: bool,
    /// `pvp`.
    pub pvp: bool,
    /// `allow-nether`.
    pub allow_nether: bool,
    /// `allow-flight`.
    pub allow_flight: bool,
    /// `spawn-animals`.
    pub spawn_animals: bool,
    /// `spawn-npcs`.
    pub spawn_npcs: bool,
    /// `spawn-monsters`.
    pub spawn_monsters: bool,
    /// `generate-structures`.
    pub generate_structures: bool,
    /// `spawn-protection`.
    pub spawn_protection: i32,
    /// `max-build-height`.
    pub max_build_height: i32,
    /// `white-list`.
    pub white_list: bool,
    /// `enable-query`.
    pub enable_query: bool,
    /// `enable-rcon`.
    pub enable_rcon: bool,
    /// `snooper-enabled`.
    pub snooper_enabled: bool,
}

impl ServerProperties {
    /// Reads every key, inserting missing defaults, then saves if needed.
    pub fn load(path: impl Into<PathBuf>) -> io::Result<Self> {
        let mut pm = PropertyManager::load(path);
        let props = Self::from_manager(&mut pm);
        pm.save_if_dirty()?;
        Ok(props)
    }

    /// Reads every key from `pm`, inserting defaults.
    pub fn from_manager(pm: &mut PropertyManager) -> Self {
        Self {
            server_ip: pm.string("server-ip", ""),
            server_port: pm.int("server-port", 25565),
            online_mode: pm.bool("online-mode", true),
            motd: pm.string("motd", "A Minecraft Server"),
            max_players: pm.int("max-players", 20),
            view_distance: pm.int("view-distance", 10),
            level_name: pm.string("level-name", "world"),
            level_seed: pm.string("level-seed", ""),
            level_type: pm.string("level-type", "DEFAULT"),
            generator_settings: pm.string("generator-settings", ""),
            gamemode: pm.int("gamemode", 0),
            difficulty: pm.int("difficulty", 1),
            hardcore: pm.bool("hardcore", false),
            pvp: pm.bool("pvp", true),
            allow_nether: pm.bool("allow-nether", true),
            allow_flight: pm.bool("allow-flight", false),
            spawn_animals: pm.bool("spawn-animals", true),
            spawn_npcs: pm.bool("spawn-npcs", true),
            spawn_monsters: pm.bool("spawn-monsters", true),
            generate_structures: pm.bool("generate-structures", true),
            spawn_protection: pm.int("spawn-protection", 16),
            max_build_height: pm.int("max-build-height", 256),
            white_list: pm.bool("white-list", false),
            enable_query: pm.bool("enable-query", false),
            enable_rcon: pm.bool("enable-rcon", false),
            snooper_enabled: pm.bool("snooper-enabled", true),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_properties_syntax() {
        let text = "#comment\n! also\n  motd = Hello \\u00a7aWorld\nkey:value\nspaced value here\n\
                    multi=one \\\n    two\nesc\\=key=v\\:1\nempty=\nmotd=second\n";
        let p = parse_properties(text);
        assert_eq!(
            p,
            vec![
                ("motd".into(), "second".into()),
                ("key".into(), "value".into()),
                ("spaced".into(), "value here".into()),
                ("multi".into(), "one two".into()),
                ("esc=key".into(), "v:1".into()),
                ("empty".into(), String::new()),
            ]
        );
    }

    #[test]
    fn crlf_continuations() {
        let p = parse_properties("a=1 \\\r\n  2\r\nb=3\r\n");
        assert_eq!(
            p,
            vec![("a".into(), "1 2".into()), ("b".into(), "3".into())]
        );
    }

    #[test]
    fn escaping_round_trips() {
        for (k, v) in [
            ("motd", "\u{a7}6Gold: #1!"),
            ("a b", " lead"),
            ("x", "tab\there"),
        ] {
            let line = format!("{}={}", escape(k, true), escape(v, false));
            assert_eq!(
                parse_properties(&line),
                vec![(k.to_owned(), v.to_owned())],
                "{line}"
            );
        }
        assert_eq!(escape("\u{a7}", false), "\\u00A7");
    }

    #[test]
    fn defaults_are_inserted_and_saved() {
        let dir = std::env::temp_dir().join(format!("mc-props-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("server.properties");
        fs::write(&path, "server-port=abc\nonline-mode=YES\nmotd=Hi\n").unwrap();
        let props = ServerProperties::load(&path).unwrap();
        assert_eq!(
            props.server_port, 25565,
            "invalid int falls back to default"
        );
        assert!(!props.online_mode, "only \"true\" parses as true");
        assert_eq!(props.motd, "Hi");
        assert_eq!(props.view_distance, 10);
        let saved = parse_properties(&fs::read_to_string(&path).unwrap());
        assert!(saved.contains(&("server-port".into(), "25565".into())));
        assert!(saved.contains(&("level-name".into(), "world".into())));
        assert!(saved.contains(&("online-mode".into(), "YES".into())));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn date_format_shape() {
        let d = java_date_now();
        let parts: Vec<_> = d.split(' ').collect();
        assert_eq!(parts.len(), 6, "{d}");
        assert_eq!(parts[4], "UTC");
    }
}
