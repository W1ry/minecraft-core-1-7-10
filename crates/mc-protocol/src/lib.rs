//! `mc-protocol` — protocol version 5 wire format.
//!
//! VarInt framing (`<= 3`-byte length header), `AES/CFB8/NoPadding` stream
//! cipher, `EnumConnectionState` FSM, Legacy `0xFE` ping, `DataWatcher` codec
//! and the 99 Handshake/Status/Login/Play packets. Depends only on `mc-core`.
//!
//! Specification: `docs/rust-migration/04_Modules/Protocol_and_Codec.md`.
