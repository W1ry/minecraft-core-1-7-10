//! Java "modified UTF-8" (`DataInput.readUTF` / `DataOutput.writeUTF`).
//!
//! Differences from standard UTF-8: U+0000 is written as `C0 80`, and
//! supplementary characters are written as two separately encoded UTF-16
//! surrogates (6 bytes). The length prefix is a big-endian `u16` byte count.

use std::io::{self, Read, Write};

/// Maximum encoded length accepted by `writeUTF`.
pub const MAX_UTF_LEN: usize = 65535;

/// Encoded length of `s` in modified UTF-8.
pub fn encoded_len(s: &str) -> usize {
    s.encode_utf16()
        .map(|u| match u {
            0x0001..=0x007f => 1,
            0x0000 | 0x0080..=0x07ff => 2,
            _ => 3,
        })
        .sum()
}

/// Encodes `s` as modified UTF-8 (without the length prefix).
pub fn encode(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(encoded_len(s));
    for u in s.encode_utf16() {
        match u {
            0x0001..=0x007f => out.push(u as u8),
            0x0000 | 0x0080..=0x07ff => {
                out.push(0xc0 | ((u >> 6) & 0x1f) as u8);
                out.push(0x80 | (u & 0x3f) as u8);
            }
            _ => {
                out.push(0xe0 | ((u >> 12) & 0x0f) as u8);
                out.push(0x80 | ((u >> 6) & 0x3f) as u8);
                out.push(0x80 | (u & 0x3f) as u8);
            }
        }
    }
    out
}

/// A decoded string together with its length in UTF-16 code units (Java's
/// `String.length()`, which `NBTSizeTracker` accounting is based on).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedUtf {
    pub text: String,
    pub utf16_len: usize,
}

/// Decodes modified UTF-8 bytes exactly like `DataInputStream.readUTF`.
///
/// Java accepts overlong 2- and 3-byte forms and raw `0x00` bytes; it rejects
/// a lead byte of `10xxxxxx` or `1111xxxx`, a bad continuation byte, or a
/// truncated sequence. Unpaired surrogates (legal in a Java `String`) cannot
/// live in a Rust `String` and are replaced with U+FFFD; `utf16_len` still
/// counts them so size accounting matches Java.
pub fn decode(bytes: &[u8]) -> io::Result<DecodedUtf> {
    let mut units: Vec<u16> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        match c >> 4 {
            0..=7 => {
                units.push(c as u16);
                i += 1;
            }
            12 | 13 => {
                let c2 = *bytes
                    .get(i + 1)
                    .ok_or_else(|| malformed("partial character at end"))?;
                if c2 & 0xc0 != 0x80 {
                    return Err(malformed(&format!("malformed input around byte {}", i + 1)));
                }
                units.push((((c & 0x1f) as u16) << 6) | (c2 & 0x3f) as u16);
                i += 2;
            }
            14 => {
                if i + 2 >= bytes.len() {
                    return Err(malformed("partial character at end"));
                }
                let (c2, c3) = (bytes[i + 1], bytes[i + 2]);
                if c2 & 0xc0 != 0x80 || c3 & 0xc0 != 0x80 {
                    return Err(malformed(&format!("malformed input around byte {}", i + 2)));
                }
                units.push(
                    (((c & 0x0f) as u16) << 12) | (((c2 & 0x3f) as u16) << 6) | (c3 & 0x3f) as u16,
                );
                i += 3;
            }
            _ => return Err(malformed(&format!("malformed input around byte {i}"))),
        }
    }
    let text = char::decode_utf16(units.iter().copied())
        .map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect();
    Ok(DecodedUtf {
        text,
        utf16_len: units.len(),
    })
}

fn malformed(msg: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("UTFDataFormatException: {msg}"),
    )
}

/// `DataInput.readUTF`: `u16` length prefix followed by modified UTF-8.
pub fn read_utf<R: Read + ?Sized>(r: &mut R) -> io::Result<DecodedUtf> {
    let mut len = [0_u8; 2];
    r.read_exact(&mut len)?;
    let len = u16::from_be_bytes(len) as usize;
    let mut buf = vec![0_u8; len];
    r.read_exact(&mut buf)?;
    decode(&buf)
}

/// `DataOutput.writeUTF`: fails when the encoding exceeds 65535 bytes.
pub fn write_utf<W: Write + ?Sized>(w: &mut W, s: &str) -> io::Result<()> {
    let encoded = encode(s);
    if encoded.len() > MAX_UTF_LEN {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "UTFDataFormatException: encoded string too long: {} bytes",
                encoded.len()
            ),
        ));
    }
    w.write_all(&(encoded.len() as u16).to_be_bytes())?;
    w.write_all(&encoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_nul_bmp_and_supplementary_like_java() {
        assert_eq!(encode("A"), [0x41]);
        assert_eq!(encode("\0"), [0xc0, 0x80]);
        assert_eq!(encode("§"), [0xc2, 0xa7]);
        assert_eq!(encode("日"), [0xe6, 0x97, 0xa5]);
        // U+1F600 -> surrogates D83D DE00, each 3 bytes.
        assert_eq!(encode("😀"), [0xed, 0xa0, 0xbd, 0xed, 0xb8, 0x80]);
        assert_eq!(encoded_len("A\0§日😀"), 1 + 2 + 2 + 3 + 6);
    }

    #[test]
    fn decode_round_trips_and_counts_utf16_units() {
        let s = "A\0§日😀";
        let d = decode(&encode(s)).expect("valid modified UTF-8");
        assert_eq!(d.text, s);
        assert_eq!(d.utf16_len, 6);
    }

    #[test]
    fn decode_accepts_java_leniencies_and_rejects_bad_input() {
        // Raw NUL byte and overlong 'A' are accepted by Java.
        assert_eq!(decode(&[0x00, 0xc1, 0x81]).expect("lenient").text, "\0A");
        assert!(decode(&[0x80]).is_err());
        assert!(decode(&[0xf0, 0x80, 0x80, 0x80]).is_err());
        assert!(decode(&[0xc2]).is_err());
        assert!(decode(&[0xe6, 0x97]).is_err());
        // Lone surrogate is replaced but still counted.
        let lone = decode(&[0xed, 0xa0, 0xbd]).expect("lone surrogate is legal in Java");
        assert_eq!((lone.text.as_str(), lone.utf16_len), ("\u{fffd}", 1));
    }

    #[test]
    fn write_utf_rejects_oversized_strings() {
        let mut out = Vec::new();
        write_utf(&mut out, &"a".repeat(65535)).expect("exactly at the limit");
        assert_eq!(out.len(), 65537);
        assert!(write_utf(&mut Vec::new(), &"a".repeat(65536)).is_err());
    }
}
