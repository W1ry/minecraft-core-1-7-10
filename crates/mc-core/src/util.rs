//! `net.minecraft.util.Util` and `StringUtils`, plus the offline-mode player
//! UUID (`EntityPlayer.func_146094_a`).

use md5::{Digest, Md5};
use uuid::Uuid;

/// `Util.EnumOS`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EnumOs {
    Linux,
    Solaris,
    Windows,
    Osx,
    Unknown,
}

impl EnumOs {
    /// `Util.getOSType()` applied to a Java `os.name` value.
    pub fn from_os_name(os_name: &str) -> Self {
        let name = os_name.to_lowercase();
        if name.contains("win") {
            Self::Windows
        } else if name.contains("mac") {
            Self::Osx
        } else if name.contains("solaris") || name.contains("sunos") {
            Self::Solaris
        } else if name.contains("linux") || name.contains("unix") {
            Self::Linux
        } else {
            Self::Unknown
        }
    }

    /// `Util.getOSType()` for the running platform.
    pub fn current() -> Self {
        Self::from_os_name(java_os_name())
    }
}

/// The `os.name` system property a JVM reports on the current platform.
fn java_os_name() -> &'static str {
    match std::env::consts::OS {
        "windows" => "Windows",
        "macos" => "Mac OS X",
        "linux" | "android" => "Linux",
        "solaris" | "illumos" => "SunOS",
        "freebsd" => "FreeBSD",
        "openbsd" => "OpenBSD",
        "netbsd" => "NetBSD",
        other => other,
    }
}

/// `StringUtils.ticksToElapsedTime`: formats ticks as `m:ss`.
///
/// Uses Java's truncating integer division, so negative inputs produce the
/// same odd output as vanilla (e.g. `-100` ticks gives `"0:0-5"`).
pub fn ticks_to_elapsed_time(ticks: i32) -> String {
    let mut seconds = ticks / 20;
    let minutes = seconds / 60;
    seconds %= 60;
    if seconds < 10 {
        format!("{minutes}:0{seconds}")
    } else {
        format!("{minutes}:{seconds}")
    }
}

/// `true` for the characters accepted after `§` by the pattern
/// `(?i)§[0-9A-FK-OR]`.
pub(crate) fn is_formatting_code_char(c: char) -> bool {
    matches!(c.to_ascii_lowercase(), '0'..='9' | 'a'..='f' | 'k'..='o' | 'r')
}

/// `StringUtils.stripControlCodes` / `EnumChatFormatting.getTextWithoutFormattingCodes`:
/// removes every `§` + formatting-code pair.
pub fn strip_control_codes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '§' && chars.peek().is_some_and(|n| is_formatting_code_char(*n)) {
            chars.next();
            continue;
        }
        out.push(c);
    }
    out
}

/// `StringUtils.isNullOrEmpty`.
pub fn is_null_or_empty(s: Option<&str>) -> bool {
    s.is_none_or(str::is_empty)
}

/// Offline-mode player UUID: `UUID.nameUUIDFromBytes(("OfflinePlayer:" + name).getBytes(UTF_8))`
/// (an MD5 name-based version 3 UUID *without* a namespace prefix).
pub fn offline_player_uuid(name: &str) -> Uuid {
    java_name_uuid_from_bytes(format!("OfflinePlayer:{name}").as_bytes())
}

/// `UUID.fromString(name)` (JDK 17+): five dash-separated hex groups of
/// any width up to 36 characters in total, each group masked to its field
/// size; `None` where Java throws `IllegalArgumentException`.
#[must_use]
pub fn java_uuid_from_string(name: &str) -> Option<Uuid> {
    if name.len() > 36 {
        return None;
    }
    let parts: Vec<&str> = name.split('-').collect();
    if parts.len() != 5 {
        return None;
    }
    let mut fields = [0u64; 5];
    for (field, part) in fields.iter_mut().zip(&parts) {
        // Long.parseLong(s, 16): optional sign, at least one hex digit.
        let (negative, digits) = match part.as_bytes().first() {
            Some(b'-') => (true, &part[1..]),
            Some(b'+') => (false, &part[1..]),
            _ => (false, *part),
        };
        if digits.is_empty() {
            return None;
        }
        let magnitude = i64::from_str_radix(digits, 16).ok()?;
        *field = (if negative { -magnitude } else { magnitude }) as u64;
    }
    let most =
        ((fields[0] & 0xFFFF_FFFF) << 32) | ((fields[1] & 0xFFFF) << 16) | (fields[2] & 0xFFFF);
    let least = ((fields[3] & 0xFFFF) << 48) | (fields[4] & 0xFFFF_FFFF_FFFF);
    Some(Uuid::from_u64_pair(most, least))
}

/// `java.util.UUID.nameUUIDFromBytes(bytes)`.
pub fn java_name_uuid_from_bytes(bytes: &[u8]) -> Uuid {
    let digest: [u8; 16] = Md5::digest(bytes).into();
    uuid::Builder::from_md5_bytes(digest).into_uuid()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_uuid_parsing() {
        assert_eq!(
            java_uuid_from_string("069a79f4-44e9-4726-a5be-fca90e38aaf5"),
            Some(Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap())
        );
        assert_eq!(
            java_uuid_from_string("1-2-3-4-5"),
            Some(Uuid::from_u64_pair(
                0x0000_0001_0002_0003,
                0x0004_0000_0000_0005
            ))
        );
        assert_eq!(
            java_uuid_from_string("069a79f444e94726a5befca90e38aaf5"),
            None
        );
        assert_eq!(java_uuid_from_string("1-2-3-4"), None);
        assert_eq!(java_uuid_from_string("1--3-4-5"), None);
        assert_eq!(java_uuid_from_string("g-2-3-4-5"), None);
    }

    #[test]
    fn os_type_mapping() {
        assert_eq!(EnumOs::from_os_name("Windows 10"), EnumOs::Windows);
        assert_eq!(EnumOs::from_os_name("Mac OS X"), EnumOs::Osx);
        assert_eq!(EnumOs::from_os_name("SunOS"), EnumOs::Solaris);
        assert_eq!(EnumOs::from_os_name("Linux"), EnumOs::Linux);
        assert_eq!(EnumOs::from_os_name("FreeBSD"), EnumOs::Unknown);
        assert_ne!(EnumOs::current(), EnumOs::Unknown);
    }

    #[test]
    fn elapsed_time_formatting() {
        assert_eq!(ticks_to_elapsed_time(0), "0:00");
        assert_eq!(ticks_to_elapsed_time(200), "0:10");
        assert_eq!(ticks_to_elapsed_time(1300), "1:05");
        assert_eq!(ticks_to_elapsed_time(-100), "0:0-5");
    }

    #[test]
    fn strips_control_codes() {
        assert_eq!(strip_control_codes("§aHello §LWorld§r!"), "Hello World!");
        assert_eq!(strip_control_codes("§§a"), "§");
        assert_eq!(strip_control_codes("§p§"), "§p§");
        assert!(is_null_or_empty(None));
        assert!(is_null_or_empty(Some("")));
        assert!(!is_null_or_empty(Some("x")));
    }

    #[test]
    fn golden_offline_uuid() {
        assert_eq!(
            offline_player_uuid("Steve").to_string(),
            "5627dd98-e6be-3c21-b8a8-e92344183641"
        );
    }
}
