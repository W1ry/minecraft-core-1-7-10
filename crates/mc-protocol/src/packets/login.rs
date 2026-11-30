//! `LOGIN` state: authentication and encryption setup.

use bytes::{Bytes, BytesMut};
use mc_core::chat::ChatComponent;
use uuid::Uuid;

use super::{PacketBody, chat_json, packet_group};
use crate::buffer::{PacketReader, PacketWrite};
use crate::error::ProtocolError;
use crate::state::ConnectionState;

/// `C00PacketLoginStart`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginStart {
    /// Requested player name (`String(16)`).
    pub name: String,
}

impl PacketBody for LoginStart {
    // Vanilla does not override hasPriority(): queued for the tick loop.
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            name: r.read_string(16)?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_string(&self.name)
    }
}

/// `C01PacketEncryptionResponse`: both fields RSA-encrypted with the server key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncryptionResponse {
    /// Encrypted 16-byte shared secret.
    pub shared_secret: Bytes,
    /// Encrypted verify token.
    pub verify_token: Bytes,
}

impl PacketBody for EncryptionResponse {
    // Vanilla does not override hasPriority(): queued for the tick loop.
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            shared_secret: r.read_blob()?,
            verify_token: r.read_blob()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_blob(&self.shared_secret)?;
        w.put_blob(&self.verify_token)
    }
}

/// `S00PacketDisconnect` (login state).
#[derive(Debug, Clone, PartialEq)]
pub struct LoginDisconnect {
    /// Kick reason.
    pub reason: ChatComponent,
}

impl PacketBody for LoginDisconnect {
    const PRIORITY: bool = true;

    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            reason: chat_json::read(r)?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        chat_json::write(&self.reason, w)
    }
}

/// `S01PacketEncryptionRequest`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncryptionRequest {
    /// Server id (`String(20)`; random hex in online mode).
    pub server_id: String,
    /// X.509 DER public key.
    pub public_key: Bytes,
    /// 4-byte verify token.
    pub verify_token: Bytes,
}

impl PacketBody for EncryptionRequest {
    // Vanilla does not override hasPriority(): queued for the tick loop.
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            server_id: r.read_string(20)?,
            public_key: r.read_blob()?,
            verify_token: r.read_blob()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_string(&self.server_id)?;
        w.put_blob(&self.public_key)?;
        w.put_blob(&self.verify_token)
    }
}

/// `S02PacketLoginSuccess`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginSuccess {
    /// Profile id, written hyphenated lower-case (`""` when absent, as vanilla
    /// writes for a `null` id).
    pub uuid: Option<Uuid>,
    /// Profile name (`String(16)`).
    pub name: String,
}

impl PacketBody for LoginSuccess {
    const PRIORITY: bool = true;

    /// Client-side decode. The id must be a 36-character hyphenated UUID
    /// (vanilla `UUID.fromString` also accepts shortened groups such as
    /// `1-2-3-4-5`, which no server sends).
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        let id = r.read_string(36)?;
        let name = r.read_string(16)?;
        let uuid = if id.len() == 36 {
            Uuid::try_parse(&id).ok()
        } else {
            None
        };
        let uuid = uuid.ok_or(ProtocolError::InvalidUuid(id))?;
        Ok(Self {
            uuid: Some(uuid),
            name,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        match self.uuid {
            Some(u) => w.put_string(u.hyphenated().encode_lower(&mut Uuid::encode_buffer()))?,
            None => w.put_string("")?,
        }
        w.put_string(&self.name)
    }
}

packet_group! {
    /// Serverbound `LOGIN` packets.
    LoginServerbound: ConnectionState::Login => {
        0x00 => LoginStart(LoginStart),
        0x01 => EncryptionResponse(EncryptionResponse),
    }
}

packet_group! {
    /// Clientbound `LOGIN` packets.
    LoginClientbound: ConnectionState::Login => {
        0x00 => Disconnect(LoginDisconnect),
        0x01 => EncryptionRequest(EncryptionRequest),
        0x02 => LoginSuccess(LoginSuccess),
    }
}
