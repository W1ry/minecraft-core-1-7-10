//! `PingResponseHandler`: pre-Netty (`< 1.7`) server list ping on the first
//! read of a connection.
//!
//! Vanilla inspects only the first chunk the socket delivers. If it is a
//! legacy ping, the server answers with a `0xFF` kick packet and closes the
//! connection; anything else (including a malformed legacy ping) falls
//! through to normal VarInt framing.

use std::fmt::Write as _;

/// Which legacy ping variant the client sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegacyPing {
    /// `[0xFE]` alone (Beta 1.8 – 1.3).
    Pre13,
    /// `[0xFE, 0x01]` (1.4 – 1.5).
    V14,
    /// `[0xFE, 0x01, 0xFA, "MC|PingHost", …]` (1.6).
    V16,
}

/// Protocol number vanilla 1.7.10 advertises in legacy ping replies.
pub const LEGACY_PROTOCOL_VERSION: i32 = 127;

/// Detects a legacy ping in the first bytes read from a connection.
///
/// Mirrors `PingResponseHandler.channelRead`: every read of the 1.6 form is
/// performed, any underflow means "not a legacy ping", and all checks must
/// pass (port `<= 65535`, no trailing bytes, …).
#[must_use]
pub fn detect(first_read: &[u8]) -> Option<LegacyPing> {
    let (&first, rest) = first_read.split_first()?;
    if first != 0xFE {
        return None;
    }
    match rest.len() {
        0 => Some(LegacyPing::Pre13),
        1 => (rest[0] == 1).then_some(LegacyPing::V14),
        _ => detect_v16(rest).then_some(LegacyPing::V16),
    }
}

fn detect_v16(data: &[u8]) -> bool {
    parse_v16(&mut Cursor { data }).unwrap_or(false)
}

/// `None` = a read underflowed (vanilla: `RuntimeException`, falls through).
fn parse_v16(cur: &mut Cursor<'_>) -> Option<bool> {
    let mut ok = cur.u8()? == 1;
    ok &= cur.u8()? == 0xFA;
    let channel_len = cur.i16()?;
    let channel = cur.utf16_bytes(i32::from(channel_len) * 2)?;
    ok &= channel == "MC|PingHost";
    let payload_len = cur.u16()?;
    ok &= cur.u8()? >= 73;
    let host_len = cur.i16()?;
    let host_bytes = cur.bytes(i32::from(host_len) * 2)?.len();
    ok &= 3 + host_bytes + 4 == usize::from(payload_len);
    ok &= cur.i32()? <= 65535;
    ok &= cur.data.is_empty();
    Some(ok)
}

struct Cursor<'a> {
    data: &'a [u8],
}

impl<'a> Cursor<'a> {
    fn bytes(&mut self, len: i32) -> Option<&'a [u8]> {
        let len = usize::try_from(len).ok()?;
        if self.data.len() < len {
            return None;
        }
        let (head, tail) = self.data.split_at(len);
        self.data = tail;
        Some(head)
    }

    fn u8(&mut self) -> Option<u8> {
        Some(self.bytes(1)?[0])
    }

    fn u16(&mut self) -> Option<u16> {
        let b = self.bytes(2)?;
        Some(u16::from_be_bytes([b[0], b[1]]))
    }

    fn i16(&mut self) -> Option<i16> {
        let b = self.bytes(2)?;
        Some(i16::from_be_bytes([b[0], b[1]]))
    }

    fn i32(&mut self) -> Option<i32> {
        let b = self.bytes(4)?;
        Some(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn utf16_bytes(&mut self, len: i32) -> Option<String> {
        let raw = self.bytes(len)?;
        let units: Vec<u16> = raw
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        Some(String::from_utf16_lossy(&units))
    }
}

/// Server facts a legacy ping reply reports.
#[derive(Debug, Clone, Copy)]
pub struct LegacyPingInfo<'a> {
    /// `getMOTD()`.
    pub motd: &'a str,
    /// `getMinecraftVersion()` (`"1.7.10"`).
    pub version: &'a str,
    /// `getCurrentPlayerCount()`.
    pub online: i32,
    /// `getMaxPlayers()`.
    pub max: i32,
}

/// The reply text for `kind` (before `0xFF` framing).
#[must_use]
pub fn response_text(kind: LegacyPing, info: &LegacyPingInfo<'_>) -> String {
    let mut s = String::new();
    // Writing to a String cannot fail.
    let _ = match kind {
        LegacyPing::Pre13 => write!(s, "{}\u{a7}{}\u{a7}{}", info.motd, info.online, info.max),
        LegacyPing::V14 | LegacyPing::V16 => write!(
            s,
            "\u{a7}1\0{}\0{}\0{}\0{}\0{}",
            LEGACY_PROTOCOL_VERSION, info.version, info.motd, info.online, info.max
        ),
    };
    s
}

/// `getStringBuffer`: `0xFF`, `short` UTF-16 length, UTF-16BE code units.
#[must_use]
pub fn encode_response(text: &str) -> Vec<u8> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut out = Vec::with_capacity(3 + units.len() * 2);
    out.push(0xFF);
    // Vanilla writes `writeShort(chars.length)`, truncating to 16 bits.
    out.extend_from_slice(&(units.len() as u16).to_be_bytes());
    for unit in units {
        out.extend_from_slice(&unit.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v16_ping(host: &str, port: i32, protocol: u8) -> Vec<u8> {
        let mut v = vec![0xFE, 0x01, 0xFA];
        let channel: Vec<u16> = "MC|PingHost".encode_utf16().collect();
        v.extend_from_slice(&(channel.len() as i16).to_be_bytes());
        channel
            .iter()
            .for_each(|u| v.extend_from_slice(&u.to_be_bytes()));
        let host_units: Vec<u16> = host.encode_utf16().collect();
        let payload_len = 3 + host_units.len() * 2 + 4;
        v.extend_from_slice(&(payload_len as u16).to_be_bytes());
        v.push(protocol);
        v.extend_from_slice(&(host_units.len() as i16).to_be_bytes());
        host_units
            .iter()
            .for_each(|u| v.extend_from_slice(&u.to_be_bytes()));
        v.extend_from_slice(&port.to_be_bytes());
        v
    }

    #[test]
    fn detects_each_variant() {
        assert_eq!(detect(&[0xFE]), Some(LegacyPing::Pre13));
        assert_eq!(detect(&[0xFE, 0x01]), Some(LegacyPing::V14));
        assert_eq!(detect(&[0xFE, 0x02]), None);
        assert_eq!(
            detect(&v16_ping("localhost", 25565, 78)),
            Some(LegacyPing::V16)
        );
        assert_eq!(detect(&[]), None);
        assert_eq!(detect(&[0x10, 0x00]), None);
    }

    #[test]
    fn rejects_malformed_v16() {
        let good = v16_ping("localhost", 25565, 78);
        assert_eq!(detect(&good[..good.len() - 1]), None, "truncated");
        let mut trailing = good.clone();
        trailing.push(0);
        assert_eq!(detect(&trailing), None, "trailing byte");
        assert_eq!(
            detect(&v16_ping("localhost", 65536, 78)),
            None,
            "port too large"
        );
        assert_eq!(
            detect(&v16_ping("localhost", 25565, 72)),
            None,
            "protocol < 73"
        );
    }

    #[test]
    fn response_layout() {
        let info = LegacyPingInfo {
            motd: "A Minecraft Server",
            version: "1.7.10",
            online: 3,
            max: 20,
        };
        assert_eq!(
            response_text(LegacyPing::Pre13, &info),
            "A Minecraft Server\u{a7}3\u{a7}20"
        );
        let text = response_text(LegacyPing::V16, &info);
        assert_eq!(
            text,
            "\u{a7}1\x00127\x001.7.10\x00A Minecraft Server\x003\x0020"
        );
        let bytes = encode_response("\u{a7}1");
        assert_eq!(bytes, [0xFF, 0x00, 0x02, 0x00, 0xA7, 0x00, 0x31]);
    }
}
