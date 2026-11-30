//! Why a connection ended, and the reason component vanilla reports for it.

use mc_core::chat::{ChatComponent, TranslationArg};
use mc_protocol::ProtocolError;

/// Terminal connection error.
#[derive(Debug, thiserror::Error)]
pub enum ConnectionError {
    /// The peer closed the socket (`channelInactive`).
    #[error("end of stream")]
    EndOfStream,
    /// Nothing was received for the read timeout (`ReadTimeoutHandler`).
    #[error("timed out")]
    Timeout,
    /// Socket failure.
    #[error("java.io.IOException: {0}")]
    Io(#[from] std::io::Error),
    /// Malformed frame or packet.
    #[error("java.io.IOException: {0}")]
    Protocol(#[from] ProtocolError),
}

impl ConnectionError {
    /// The component `NetworkManager` stores as the termination reason:
    /// `disconnect.timeout`, `disconnect.endOfStream`, or
    /// `disconnect.genericReason` with `"Internal Exception: …"`.
    #[must_use]
    pub fn reason(&self) -> ChatComponent {
        match self {
            Self::EndOfStream => ChatComponent::translation("disconnect.endOfStream", Vec::new()),
            Self::Timeout => ChatComponent::translation("disconnect.timeout", Vec::new()),
            other => ChatComponent::translation(
                "disconnect.genericReason",
                vec![TranslationArg::Text(format!("Internal Exception: {other}"))],
            ),
        }
    }
}
