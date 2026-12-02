//! `MinecraftServer.addFaviconToStatusResponse`: `server-icon.png` as a
//! `data:image/png;base64,` URI.

use std::fs;
use std::path::Path;

use tracing::error;

/// Loads `path` if it exists. Vanilla requires a 64x64 image; the PNG header
/// is checked for that. The file bytes are sent as-is (vanilla re-encodes
/// through `ImageIO`, which yields an equivalent PNG).
#[must_use]
pub fn load(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    match png_size(&bytes) {
        Some((64, 64)) => Some(format!("data:image/png;base64,{}", base64(&bytes))),
        Some((w, h)) => {
            error!("Could not load server icon: must be 64x64 pixels (was {w}x{h})");
            None
        }
        None => {
            error!("Could not load server icon: not a PNG image");
            None
        }
    }
}

/// Width and height from the PNG `IHDR` chunk.
fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
    if bytes.len() < 24 || !bytes.starts_with(SIGNATURE) || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    Some((w, h))
}

/// Standard base64 with padding.
fn base64(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(TABLE[(n >> (18 - 6 * i) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn png_header() {
        let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        png.extend_from_slice(&64u32.to_be_bytes());
        png.extend_from_slice(&64u32.to_be_bytes());
        assert_eq!(png_size(&png), Some((64, 64)));
        assert_eq!(png_size(b"GIF89a"), None);
    }
}
