//! `mc-network` — Tokio TCP transport.
//!
//! Listener (`IP_TOS = 24`, 30 s read timeout), per-connection read/write
//! tasks with reusable `BytesMut` buffers, encryption activation and the
//! pre-PLAY Handshake/Status/Login handlers including the Mojang `hasJoined`
//! verifier. Must never depend on `mc-world` or `mc-server`.
//!
//! Specification: `docs/rust-migration/04_Modules/Network_Transport.md`.
