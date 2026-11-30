//! `HANDSHAKING` state: `C00Handshake`.

use bytes::{BufMut, BytesMut};

use super::{PacketBody, packet_group};
use crate::buffer::{PacketReader, PacketWrite};
use crate::error::ProtocolError;
use crate::state::ConnectionState;

/// `C00Handshake`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handshake {
    /// Client protocol version (`5` for 1.7.10).
    pub protocol_version: i32,
    /// Address the client connected to (`String(255)`).
    pub server_address: String,
    /// Port the client connected to (`readUnsignedShort`).
    pub server_port: u16,
    /// Requested next state id (`1` = status, `2` = login). Kept raw: vanilla
    /// resolves it with `EnumConnectionState.getById`, which yields `null`
    /// for unknown ids, and the handshake handler decides what to do.
    pub next_state: i32,
}

impl Handshake {
    /// `getRequestedState()`.
    #[must_use]
    pub fn requested_state(&self) -> Option<ConnectionState> {
        ConnectionState::from_id(self.next_state)
    }
}

impl PacketBody for Handshake {
    const PRIORITY: bool = true;

    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            protocol_version: r.read_var_int()?,
            server_address: r.read_string(255)?,
            server_port: r.read_u16()?,
            next_state: r.read_var_int()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_var_int(self.protocol_version);
        w.put_string(&self.server_address)?;
        w.put_u16(self.server_port);
        w.put_var_int(self.next_state);
        Ok(())
    }
}

packet_group! {
    /// Serverbound `HANDSHAKING` packets.
    HandshakeServerbound: ConnectionState::Handshaking => {
        0x00 => Handshake(Handshake),
    }
}
