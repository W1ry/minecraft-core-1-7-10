//! `mc-network` — Tokio transport and the pre-PLAY handlers.
//!
//! - [`NetworkSystem`]: TCP listener (`IP_TOS = 24`, Nagle on, 30 s read
//!   timeout).
//! - One task per connection runs the legacy `0xFE` ping check, the
//!   handshake, status and login handlers (RSA/AES, Mojang `hasJoined`,
//!   offline UUIDs, admission checks).
//! - After `S02PacketLoginSuccess` the connection becomes a
//!   [`NewPlayerSession`]: a reader task feeding [`InboundEvent`]s and a writer
//!   task behind a [`PlayConnection`] handle.
//!
//! Depends only on `mc-core` and `mc-protocol`; the server plugs in through
//! [`StatusProvider`], [`AdmissionGuard`] and [`SessionService`].
//!
//! Specification: `docs/rust-migration/04_Modules/Network_Transport.md`.

pub mod context;
pub mod error;
mod handlers;
pub mod listener;
pub mod mojang;
pub mod session;
mod transport;

pub use context::{
    AdmissionGuard, AuthUnavailable, HasJoinedFuture, LegacyStatus, NetworkConfig, NetworkContext,
    SessionService, StatusProvider,
};
pub use error::ConnectionError;
pub use listener::NetworkSystem;
pub use mojang::MojangSessionService;
pub use session::{InboundEvent, NewPlayerSession, PlayConnection};
