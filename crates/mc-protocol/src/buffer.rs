//! `PacketBuffer` primitives: big-endian numbers, `VarInt`, length-capped
//! UTF-8 strings, `short`-prefixed blobs and GZIP network NBT.
//!
//! Reading works on a [`PacketReader`] that owns a cheap reference-counted
//! [`Bytes`] frame, so byte arrays (chunk data, plugin payloads, keys) are
//! zero-copy slices of the received frame. Writing goes through
//! [`PacketWrite`], implemented for [`BytesMut`], so encoders append straight
//! into a reusable per-connection buffer.

use bytes::{Buf, BufMut, Bytes, BytesMut};
use mc_core::nbt::{self, NETWORK_NBT_LIMIT, NbtCompound, NbtSizeTracker};

use crate::error::ProtocolError;

/// Largest UTF-8 byte length `writeStringToBuffer` accepts.
pub const MAX_STRING_BYTES: usize = 32767;

/// `PacketBuffer.getVarIntSize`: encoded size of `value` in bytes (1..=5).
#[must_use]
pub const fn var_int_size(value: i32) -> usize {
    if value & -128 == 0 {
        1
    } else if value & -16384 == 0 {
        2
    } else if value & -2_097_152 == 0 {
        3
    } else if value & -268_435_456 == 0 {
        4
    } else {
        5
    }
}

/// UTF-16 length of `s` (Java `String.length()`).
#[must_use]
pub fn utf16_len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// `new String(bytes, StandardCharsets.UTF_8)`: decodes UTF-8 replacing
/// malformed input with U+FFFD exactly like the JDK decoder.
///
/// The JDK differs from [`String::from_utf8_lossy`] in how many
/// replacement characters it emits: an encoded surrogate (`ED A0 80`) or a
/// structurally valid 4-byte sequence outside the Unicode range becomes a
/// *single* U+FFFD, which changes the UTF-16 length that
/// `readStringFromBuffer` checks.
#[must_use]
pub fn java_utf8_decode(src: &[u8]) -> String {
    const REPL: char = '\u{FFFD}';
    let cont = |b: u8| b & 0xC0 == 0x80;
    let mut out = String::with_capacity(src.len());
    let len = src.len();
    let mut sp = 0;
    while sp < len {
        let b1 = src[sp];
        sp += 1;
        if b1 < 0x80 {
            out.push(char::from(b1));
        } else if b1 >> 5 == 0b110 && b1 & 0x1E != 0 {
            // Two-byte sequence (C2..DF).
            if sp < len {
                let b2 = src[sp];
                if cont(b2) {
                    sp += 1;
                    let c = (u32::from(b1 & 0x1F) << 6) | u32::from(b2 & 0x3F);
                    out.push(char::from_u32(c).unwrap_or(REPL));
                } else {
                    out.push(REPL);
                }
                continue;
            }
            out.push(REPL);
            break;
        } else if b1 >> 4 == 0b1110 {
            // Three-byte sequence.
            let overlong = |b2: u8| b1 == 0xE0 && b2 & 0xE0 == 0x80;
            if sp + 1 < len {
                let (b2, b3) = (src[sp], src[sp + 1]);
                if overlong(b2) || !cont(b2) || !cont(b3) {
                    out.push(REPL);
                    // malformed3: skip just the lead byte, or lead + b2.
                    sp += if overlong(b2) || !cont(b2) { 0 } else { 1 };
                } else {
                    sp += 2;
                    let c = (u32::from(b1 & 0x0F) << 12)
                        | (u32::from(b2 & 0x3F) << 6)
                        | u32::from(b3 & 0x3F);
                    // Encoded surrogates are a single malformed unit.
                    out.push(char::from_u32(c).unwrap_or(REPL));
                }
                continue;
            }
            if sp < len && (overlong(src[sp]) || !cont(src[sp])) {
                out.push(REPL);
                continue;
            }
            out.push(REPL);
            break;
        } else if b1 >> 3 == 0b11110 {
            // Four-byte sequence (F0..F7 lead).
            let bad_b2 = |b2: u8| {
                (b1 == 0xF0 && !(0x90..=0xBF).contains(&b2))
                    || (b1 == 0xF4 && b2 & 0xF0 != 0x80)
                    || !cont(b2)
            };
            if sp + 2 < len {
                let (b2, b3, b4) = (src[sp], src[sp + 1], src[sp + 2]);
                let cp = (u32::from(b1 & 0x07) << 18)
                    | (u32::from(b2 & 0x3F) << 12)
                    | (u32::from(b3 & 0x3F) << 6)
                    | u32::from(b4 & 0x3F);
                if !cont(b2) || !cont(b3) || !cont(b4) || !(0x1_0000..=0x10_FFFF).contains(&cp) {
                    out.push(REPL);
                    // malformed4: consume 1, 2 or 3 bytes of the sequence.
                    sp += if b1 > 0xF4 || bad_b2(b2) {
                        0
                    } else if !cont(b3) {
                        1
                    } else {
                        2
                    };
                } else {
                    sp += 3;
                    out.push(char::from_u32(cp).unwrap_or(REPL));
                }
                continue;
            }
            if b1 > 0xF4 || (sp < len && bad_b2(src[sp])) {
                out.push(REPL);
                continue;
            }
            sp += 1;
            if sp < len && !cont(src[sp]) {
                out.push(REPL);
                continue;
            }
            out.push(REPL);
            break;
        } else {
            out.push(REPL);
        }
    }
    out
}

/// A length for a `short` prefix, or [`ProtocolError::LengthOverflow`].
pub(crate) fn short_len(what: &'static str, len: usize) -> Result<i16, ProtocolError> {
    i16::try_from(len).map_err(|_| ProtocolError::LengthOverflow {
        what,
        len,
        max: i16::MAX as usize,
    })
}

/// Read cursor over one received frame.
#[derive(Debug, Clone)]
pub struct PacketReader {
    buf: Bytes,
}

impl PacketReader {
    /// Wraps a frame.
    #[must_use]
    pub fn new(buf: Bytes) -> Self {
        Self { buf }
    }

    /// Unread byte count (`readableBytes()`).
    #[must_use]
    pub fn remaining(&self) -> usize {
        self.buf.len()
    }

    /// The unread bytes, without consuming them.
    #[must_use]
    pub fn peek(&self) -> &[u8] {
        &self.buf
    }

    fn need(&self, needed: usize) -> Result<(), ProtocolError> {
        if self.buf.len() < needed {
            Err(ProtocolError::Underflow {
                needed,
                remaining: self.buf.len(),
            })
        } else {
            Ok(())
        }
    }

    /// `readByte()`.
    pub fn read_i8(&mut self) -> Result<i8, ProtocolError> {
        self.need(1)?;
        Ok(self.buf.get_i8())
    }

    /// `readUnsignedByte()`.
    pub fn read_u8(&mut self) -> Result<u8, ProtocolError> {
        self.need(1)?;
        Ok(self.buf.get_u8())
    }

    /// `readBoolean()`: any non-zero byte is `true`.
    pub fn read_bool(&mut self) -> Result<bool, ProtocolError> {
        Ok(self.read_u8()? != 0)
    }

    /// `readShort()`.
    pub fn read_i16(&mut self) -> Result<i16, ProtocolError> {
        self.need(2)?;
        Ok(self.buf.get_i16())
    }

    /// `readUnsignedShort()`.
    pub fn read_u16(&mut self) -> Result<u16, ProtocolError> {
        self.need(2)?;
        Ok(self.buf.get_u16())
    }

    /// `readInt()`.
    pub fn read_i32(&mut self) -> Result<i32, ProtocolError> {
        self.need(4)?;
        Ok(self.buf.get_i32())
    }

    /// `readLong()`.
    pub fn read_i64(&mut self) -> Result<i64, ProtocolError> {
        self.need(8)?;
        Ok(self.buf.get_i64())
    }

    /// `readFloat()` (raw IEEE bits, NaN payloads preserved).
    pub fn read_f32(&mut self) -> Result<f32, ProtocolError> {
        self.need(4)?;
        Ok(f32::from_bits(self.buf.get_u32()))
    }

    /// `readDouble()` (raw IEEE bits, NaN payloads preserved).
    pub fn read_f64(&mut self) -> Result<f64, ProtocolError> {
        self.need(8)?;
        Ok(f64::from_bits(self.buf.get_u64()))
    }

    /// `readBytes(len)` as a zero-copy slice of the frame.
    pub fn read_bytes(&mut self, len: usize) -> Result<Bytes, ProtocolError> {
        self.need(len)?;
        Ok(self.buf.split_to(len))
    }

    /// Reads `len` bytes where `len` came off the wire as a signed Java int.
    pub fn read_bytes_signed(&mut self, len: i32) -> Result<Bytes, ProtocolError> {
        let len = usize::try_from(len).map_err(|_| ProtocolError::NegativeLength(len))?;
        self.read_bytes(len)
    }

    /// Consumes everything left in the frame.
    pub fn read_remaining(&mut self) -> Bytes {
        self.buf.split_to(self.buf.len())
    }

    /// `readVarIntFromBuffer()`: little-endian base-128, at most five bytes.
    pub fn read_var_int(&mut self) -> Result<i32, ProtocolError> {
        let mut value: i32 = 0;
        let mut count = 0u32;
        loop {
            let byte = self.read_u8()?;
            // Vanilla throws once a sixth byte has been consumed.
            if count == 5 {
                return Err(ProtocolError::VarIntTooBig);
            }
            value |= i32::from(byte & 0x7F) << (count * 7);
            count += 1;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
    }

    /// `readStringFromBuffer(max)`.
    ///
    /// The byte length is capped at `max * 4`, malformed UTF-8 is replaced
    /// by [`java_utf8_decode`] like `new String(bytes, UTF_8)`, and the decoded UTF-16
    /// length is capped at `max`.
    pub fn read_string(&mut self, max: i32) -> Result<String, ProtocolError> {
        let len = self.read_var_int()?;
        let max_bytes = max.wrapping_mul(4);
        if len > max_bytes {
            return Err(ProtocolError::StringBytesTooLong { len, max_bytes });
        }
        if len < 0 {
            return Err(ProtocolError::StringNegativeLength);
        }
        let raw = self.read_bytes_signed(len)?;
        let text = java_utf8_decode(&raw);
        if utf16_len(&text) > usize::try_from(max).unwrap_or(0) {
            return Err(ProtocolError::StringTooLong { len, max });
        }
        Ok(text)
    }

    /// `Packet.readBlob`: `short` length (negative is an error) + bytes.
    pub fn read_blob(&mut self) -> Result<Bytes, ProtocolError> {
        let len = self.read_i16()?;
        if len < 0 {
            return Err(ProtocolError::NegativeBlobLength);
        }
        self.read_bytes(len as usize)
    }

    /// `readNBTTagCompoundFromBuffer()`: `short` length, `-1`/negative means
    /// absent, otherwise GZIP NBT read under the 2 MiB network size tracker.
    pub fn read_nbt(&mut self) -> Result<Option<NbtCompound>, ProtocolError> {
        let len = self.read_i16()?;
        if len < 0 {
            return Ok(None);
        }
        let raw = self.read_bytes(len as usize)?;
        let mut tracker = NbtSizeTracker::new(NETWORK_NBT_LIMIT);
        Ok(Some(nbt::decompress(&raw, &mut tracker)?))
    }
}

/// `PacketBuffer` write primitives for [`BytesMut`].
pub trait PacketWrite {
    /// `writeVarIntToBuffer(value)` (logical shift, so negatives take five bytes).
    fn put_var_int(&mut self, value: i32);

    /// `writeStringToBuffer(s)`: VarInt UTF-8 length + bytes, at most 32767 bytes.
    fn put_string(&mut self, s: &str) -> Result<(), ProtocolError>;

    /// `Packet.writeBlob`: `writeShort(len)` + bytes.
    ///
    /// Blobs longer than 32767 bytes are rejected instead of truncating the
    /// length like vanilla.
    fn put_blob(&mut self, blob: &[u8]) -> Result<(), ProtocolError>;

    /// `writeNBTTagCompoundToBuffer`: `-1` for `None`, else `short` length + GZIP NBT.
    ///
    /// Compressed tags longer than 32767 bytes are rejected instead of
    /// truncating the length like vanilla.
    fn put_nbt(&mut self, nbt: Option<&NbtCompound>) -> Result<(), ProtocolError>;

    /// `writeFloat` with raw bits.
    fn put_f32_bits(&mut self, value: f32);

    /// `writeDouble` with raw bits.
    fn put_f64_bits(&mut self, value: f64);
}

impl PacketWrite for BytesMut {
    fn put_var_int(&mut self, value: i32) {
        let mut v = value as u32;
        while v & !0x7F != 0 {
            self.put_u8((v & 0x7F) as u8 | 0x80);
            v >>= 7;
        }
        self.put_u8(v as u8);
    }

    fn put_string(&mut self, s: &str) -> Result<(), ProtocolError> {
        if s.len() > MAX_STRING_BYTES {
            return Err(ProtocolError::StringTooBig {
                utf16_len: utf16_len(s),
            });
        }
        // Length checked above: at most 32767, so the cast is lossless.
        self.put_var_int(s.len() as i32);
        self.put_slice(s.as_bytes());
        Ok(())
    }

    fn put_blob(&mut self, blob: &[u8]) -> Result<(), ProtocolError> {
        self.put_i16(short_len("blob", blob.len())?);
        self.put_slice(blob);
        Ok(())
    }

    fn put_nbt(&mut self, nbt: Option<&NbtCompound>) -> Result<(), ProtocolError> {
        match nbt {
            None => self.put_i16(-1),
            Some(compound) => {
                let raw = nbt::compress(compound)?;
                self.put_i16(short_len("network NBT", raw.len())?);
                self.put_slice(&raw);
            }
        }
        Ok(())
    }

    fn put_f32_bits(&mut self, value: f32) {
        self.put_u32(value.to_bits());
    }

    fn put_f64_bits(&mut self, value: f64) {
        self.put_u64(value.to_bits());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn var_int_bytes(v: i32) -> Vec<u8> {
        let mut b = BytesMut::new();
        b.put_var_int(v);
        b.to_vec()
    }

    #[test]
    fn var_int_spec_vectors() {
        assert_eq!(var_int_bytes(0), [0x00]);
        assert_eq!(var_int_bytes(127), [0x7F]);
        assert_eq!(var_int_bytes(128), [0x80, 0x01]);
        assert_eq!(var_int_bytes(25565), [0xDD, 0xC7, 0x01]);
        assert_eq!(var_int_bytes(2_097_151), [0xFF, 0xFF, 0x7F]);
        assert_eq!(var_int_bytes(-1), [0xFF, 0xFF, 0xFF, 0xFF, 0x0F]);
    }

    #[test]
    fn var_int_round_trip_and_size() {
        for v in [
            0,
            1,
            127,
            128,
            16383,
            16384,
            2_097_151,
            2_097_152,
            i32::MAX,
            -1,
            i32::MIN,
        ] {
            let bytes = var_int_bytes(v);
            assert_eq!(bytes.len(), var_int_size(v), "size of {v}");
            let mut r = PacketReader::new(Bytes::from(bytes));
            assert_eq!(r.read_var_int().unwrap(), v);
            assert_eq!(r.remaining(), 0);
        }
    }

    #[test]
    fn var_int_rejects_six_bytes() {
        let mut r = PacketReader::new(Bytes::from_static(&[0x80, 0x80, 0x80, 0x80, 0x80, 0x01]));
        assert!(matches!(r.read_var_int(), Err(ProtocolError::VarIntTooBig)));
    }

    #[test]
    fn string_caps() {
        // VarInt(65) with max 16: 65 > 64 -> rejected before reading the body.
        let mut r = PacketReader::new(Bytes::from_static(&[65]));
        let err = r.read_string(16).unwrap_err();
        assert_eq!(
            err.to_string(),
            "The received encoded string buffer length is longer than maximum allowed (65 > 64)"
        );

        // 17 ASCII chars fit the byte cap (17 <= 64) but not the char cap.
        let mut b = BytesMut::new();
        b.put_string("abcdefghijklmnopq").unwrap();
        let mut r = PacketReader::new(b.freeze());
        assert_eq!(
            r.read_string(16).unwrap_err().to_string(),
            "The received string length is longer than maximum allowed (17 > 16)"
        );
    }

    #[test]
    fn string_write_limit() {
        let mut b = BytesMut::new();
        assert!(b.put_string(&"a".repeat(32767)).is_ok());
        let err = b.put_string(&"a".repeat(32768)).unwrap_err();
        assert_eq!(
            err.to_string(),
            "String too big (was 32768 bytes encoded, max 32767)"
        );
    }

    #[test]
    fn blob_rejects_negative_length() {
        let mut r = PacketReader::new(Bytes::from_static(&[0xFF, 0xFF]));
        assert_eq!(
            r.read_blob().unwrap_err().to_string(),
            "Key was smaller than nothing!  Weird key!"
        );
    }

    #[test]
    fn nbt_absent_and_present() {
        let mut b = BytesMut::new();
        b.put_nbt(None).unwrap();
        let mut tag = NbtCompound::new();
        tag.insert("Damage", mc_core::nbt::Tag::Short(3));
        b.put_nbt(Some(&tag)).unwrap();
        let mut r = PacketReader::new(b.freeze());
        assert_eq!(r.read_nbt().unwrap(), None);
        assert_eq!(r.read_nbt().unwrap(), Some(tag));
        assert_eq!(r.remaining(), 0);
    }

    #[test]
    fn underflow_is_an_error() {
        let mut r = PacketReader::new(Bytes::from_static(&[0, 0, 0]));
        assert!(matches!(
            r.read_i32(),
            Err(ProtocolError::Underflow {
                needed: 4,
                remaining: 3
            })
        ));
    }
}
