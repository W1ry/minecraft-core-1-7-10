//! `mc-protocol` — protocol version 5 wire format.
//!
//! VarInt framing (`<= 3`-byte length header), `AES/CFB8/NoPadding` stream
//! cipher, `EnumConnectionState` FSM, Legacy `0xFE` ping, and the
//! Handshake/Status/Login/Play packets. Pure and IO-free; depends only on
//! `mc-core`.
//!
//! Specification: `docs/rust-migration/04_Modules/Protocol_and_Codec.md`.

pub mod buffer;
pub mod chunk;
pub mod cipher;
pub mod error;
pub mod frame;
pub mod legacy_ping;
pub mod packets;
pub mod state;
pub mod status_response;
pub mod types;

pub use buffer::{PacketReader, PacketWrite};
pub use error::ProtocolError;
pub use frame::{decode_frame, decode_packet, encode_packet, split_frame, write_frame};
pub use packets::{Clientbound, PacketBody, PacketSet, Serverbound};
pub use state::{ConnectionState, PacketDirection};
