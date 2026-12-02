//! `STATUS` state: server list ping.

use bytes::{BufMut, BytesMut};

use super::{PacketBody, packet_group};
use crate::buffer::{PacketReader, PacketWrite};
use crate::error::ProtocolError;
use crate::state::ConnectionState;
use crate::status_response::ServerStatusResponse;

/// `C00PacketServerQuery` (empty body).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ServerQuery;

impl PacketBody for ServerQuery {
    const PRIORITY: bool = true;

    fn decode(_: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self)
    }

    fn encode(&self, _: &mut BytesMut) -> Result<(), ProtocolError> {
        Ok(())
    }
}

/// `C01PacketPing`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ping {
    /// Client timestamp, echoed back in [`Pong`].
    pub client_time: i64,
}

impl PacketBody for Ping {
    const PRIORITY: bool = true;

    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            client_time: r.read_i64()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i64(self.client_time);
        Ok(())
    }
}

/// `S00PacketServerInfo`.
#[derive(Debug, Clone, PartialEq)]
pub struct ServerInfo {
    /// The status JSON.
    pub response: ServerStatusResponse,
}

impl PacketBody for ServerInfo {
    const PRIORITY: bool = true;

    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            response: ServerStatusResponse::from_json(&r.read_string(32767)?)?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_string(&self.response.to_json())
    }
}

/// `S01PacketPong`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pong {
    /// The [`Ping`] timestamp.
    pub client_time: i64,
}

impl PacketBody for Pong {
    const PRIORITY: bool = true;

    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            client_time: r.read_i64()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i64(self.client_time);
        Ok(())
    }
}

packet_group! {
    /// Serverbound `STATUS` packets.
    StatusServerbound: ConnectionState::Status => {
        0x00 => ServerQuery(ServerQuery),
        0x01 => Ping(Ping),
    }
}

packet_group! {
    /// Clientbound `STATUS` packets.
    StatusClientbound: ConnectionState::Status => {
        0x00 => ServerInfo(ServerInfo),
        0x01 => Pong(Pong),
    }
}
