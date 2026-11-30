//! Protocol errors.
//!
//! Every variant that corresponds to an `IOException` / `CorruptedFrameException`
//! / `IllegalArgumentException` thrown by the vanilla codec renders the exact
//! vanilla message, so logs and disconnect reasons read the same as on a Java
//! server. Variants for Netty runtime failures (buffer underflow, array index
//! errors) carry structured data instead; vanilla only ever logs those.

use mc_core::chat::ChatError;
use mc_core::nbt::NbtError;

/// Error raised while framing, decoding or encoding a packet.
#[derive(Debug, thiserror::Error)]
pub enum ProtocolError {
    /// A read ran past the end of the frame (Netty `IndexOutOfBoundsException`).
    #[error("buffer underflow: needed {needed} bytes but only {remaining} remain")]
    Underflow {
        /// Bytes the read required.
        needed: usize,
        /// Bytes left in the frame.
        remaining: usize,
    },

    /// `PacketBuffer.readVarIntFromBuffer` read more than five bytes.
    #[error("VarInt too big")]
    VarIntTooBig,

    /// `readStringFromBuffer`: encoded byte length above `max * 4`.
    #[error(
        "The received encoded string buffer length is longer than maximum allowed ({len} > {max_bytes})"
    )]
    StringBytesTooLong {
        /// Encoded length prefix.
        len: i32,
        /// `max_length * 4`.
        max_bytes: i32,
    },

    /// `readStringFromBuffer`: negative byte length.
    #[error("The received encoded string buffer length is less than zero! Weird string!")]
    StringNegativeLength,

    /// `readStringFromBuffer`: decoded UTF-16 length above `max`.
    ///
    /// Vanilla prints the *byte* length here, not the character count.
    #[error("The received string length is longer than maximum allowed ({len} > {max})")]
    StringTooLong {
        /// Encoded byte length (as vanilla reports it).
        len: i32,
        /// Maximum UTF-16 length.
        max: i32,
    },

    /// `writeStringToBuffer`: more than 32767 UTF-8 bytes.
    #[error("String too big (was {utf16_len} bytes encoded, max 32767)")]
    StringTooBig {
        /// UTF-16 length of the string (vanilla prints `str.length()`).
        utf16_len: usize,
    },

    /// `Packet.readBlob`: negative length prefix.
    #[error("Key was smaller than nothing!  Weird key!")]
    NegativeBlobLength,

    /// A negative length prefix sized an array (`NegativeArraySizeException`).
    #[error("negative array length {0}")]
    NegativeLength(i32),

    /// `MessageDeserializer2`: the frame length header does not end within three bytes.
    #[error("length wider than 21-bit")]
    FrameLengthTooWide,

    /// `MessageSerializer2`: the payload needs a length header wider than three bytes.
    #[error("unable to fit {0} into 3")]
    FrameTooLarge(usize),

    /// `MessageDeserializer`: no packet with this id in the current state.
    #[error("Bad packet id {0}")]
    BadPacketId(i32),

    /// `MessageDeserializer`: `readPacketData` left bytes unread.
    #[error(
        "Packet was larger than I expected, found {extra} bytes extra whilst reading packet {id}"
    )]
    TrailingBytes {
        /// Unread byte count.
        extra: usize,
        /// Packet id.
        id: i32,
    },

    /// `MessageSerializer`: the packet does not belong to the connection's current state.
    #[error("Can't serialize unregistered packet")]
    UnregisteredPacket,

    /// A wire enum index outside the vanilla lookup table
    /// (`ArrayIndexOutOfBoundsException` in `ACTIONS[b % n]` style lookups).
    #[error("invalid {what} index {value}")]
    InvalidEnumIndex {
        /// Which table was indexed.
        what: &'static str,
        /// The computed index.
        value: i32,
    },

    /// A length does not fit its wire prefix. Vanilla would silently
    /// truncate it (`writeShort((short) len)`) and desynchronise the peer.
    #[error("{what} length {len} does not fit its length prefix (max {max})")]
    LengthOverflow {
        /// What was being written.
        what: &'static str,
        /// Actual length.
        len: usize,
        /// Largest encodable length.
        max: usize,
    },

    /// A custom payload exceeded the vanilla constructor limit.
    #[error("Payload may not be larger than {limit}")]
    PayloadTooLarge {
        /// Vanilla limit description (`32k` / `1048576 bytes`).
        limit: &'static str,
    },

    /// `Inflater` rejected chunk data.
    #[error("Bad compressed data format")]
    BadCompressedData,

    /// Chunk data could not be compressed.
    #[error("chunk compression failed: {0}")]
    Compression(#[source] std::io::Error),

    /// A UUID string could not be parsed.
    #[error("Invalid UUID string: {0}")]
    InvalidUuid(String),

    /// A JSON payload (chat component or status response) was malformed.
    #[error("invalid JSON payload: {0}")]
    InvalidJson(String),

    /// A chat component in a packet was JSON `null`.
    #[error("missing chat component")]
    MissingChatComponent,

    /// Network NBT failed to decode or exceeded the 2 MiB tracker.
    #[error(transparent)]
    Nbt(#[from] NbtError),

    /// Chat component JSON was structurally invalid.
    #[error(transparent)]
    Chat(#[from] ChatError),
}
