//! Packet definitions and the per-state id tables (`EnumConnectionState`).
//!
//! Every packet struct implements [`PacketBody`] (`readPacketData` /
//! `writePacketData`). The `packet_group!` macro builds one enum per
//! state and direction that maps vanilla ids to those structs, and
//! [`Serverbound`] / [`Clientbound`] tie the groups to [`ConnectionState`] for
//! the frame codec.

use bytes::BytesMut;

use crate::buffer::PacketReader;
use crate::error::ProtocolError;
use crate::state::ConnectionState;

pub mod handshake;
pub mod login;
pub mod play;
pub mod status;

/// Wire body of a single packet type.
pub trait PacketBody: Sized {
    /// `hasPriority()`: handled on the network task immediately instead of
    /// being queued for the tick loop.
    const PRIORITY: bool = false;

    /// `readPacketData`.
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError>;

    /// `writePacketData`.
    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError>;
}

/// A direction's packets across all states, as used by the frame codec.
pub trait PacketSet: Sized {
    /// Decodes the body of packet `id` in `state` (`"Bad packet id"` if unknown).
    fn decode(state: ConnectionState, id: i32, r: &mut PacketReader)
    -> Result<Self, ProtocolError>;

    /// The state this packet belongs to.
    fn state(&self) -> ConnectionState;

    /// The packet id within its state.
    fn id(&self) -> i32;

    /// Writes the packet body (without id or frame header).
    fn encode_body(&self, w: &mut BytesMut) -> Result<(), ProtocolError>;

    /// `hasPriority()`.
    fn has_priority(&self) -> bool;
}

/// Declares one state/direction id table.
macro_rules! packet_group {
    (
        $(#[$meta:meta])*
        $name:ident: $state:expr => {
            $( $id:literal => $variant:ident($ty:ty), )+
        }
    ) => {
        $(#[$meta])*
        // Packets are built once and moved into the outbound queue; boxing the
        // large variants would add an allocation per packet for no benefit.
        #[allow(clippy::large_enum_variant)]
        #[derive(Debug, Clone, PartialEq)]
        pub enum $name {
            $(
                #[doc = concat!("Packet id `", stringify!($id), "`.")]
                $variant($ty),
            )+
        }

        impl $name {
            /// State whose id table this is.
            pub const STATE: $crate::state::ConnectionState = $state;

            /// Packet id.
            #[must_use]
            pub fn id(&self) -> i32 {
                match self {
                    $( Self::$variant(_) => $id, )+
                }
            }

            /// Decodes the body of packet `id`.
            pub fn decode(
                id: i32,
                r: &mut $crate::buffer::PacketReader,
            ) -> Result<Self, $crate::error::ProtocolError> {
                match id {
                    $( $id => Ok(Self::$variant(
                        <$ty as $crate::packets::PacketBody>::decode(r)?,
                    )), )+
                    _ => Err($crate::error::ProtocolError::BadPacketId(id)),
                }
            }

            /// Writes the packet body.
            pub fn encode_body(
                &self,
                w: &mut ::bytes::BytesMut,
            ) -> Result<(), $crate::error::ProtocolError> {
                match self {
                    $( Self::$variant(p) => $crate::packets::PacketBody::encode(p, w), )+
                }
            }

            /// `hasPriority()`.
            #[must_use]
            pub fn has_priority(&self) -> bool {
                match self {
                    $( Self::$variant(_) => <$ty as $crate::packets::PacketBody>::PRIORITY, )+
                }
            }
        }

        $(
            impl From<$ty> for $name {
                fn from(p: $ty) -> Self {
                    Self::$variant(p)
                }
            }
        )+
    };
}
pub(crate) use packet_group;

/// Any client-to-server packet.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum Serverbound {
    /// `HANDSHAKING` state.
    Handshake(handshake::HandshakeServerbound),
    /// `STATUS` state.
    Status(status::StatusServerbound),
    /// `LOGIN` state.
    Login(login::LoginServerbound),
    /// `PLAY` state.
    Play(play::PlayServerbound),
}

/// Any server-to-client packet.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum Clientbound {
    /// `STATUS` state.
    Status(status::StatusClientbound),
    /// `LOGIN` state.
    Login(login::LoginClientbound),
    /// `PLAY` state.
    Play(play::PlayClientbound),
}

impl PacketSet for Serverbound {
    fn decode(
        state: ConnectionState,
        id: i32,
        r: &mut PacketReader,
    ) -> Result<Self, ProtocolError> {
        Ok(match state {
            ConnectionState::Handshaking => {
                Self::Handshake(handshake::HandshakeServerbound::decode(id, r)?)
            }
            ConnectionState::Status => Self::Status(status::StatusServerbound::decode(id, r)?),
            ConnectionState::Login => Self::Login(login::LoginServerbound::decode(id, r)?),
            ConnectionState::Play => Self::Play(play::PlayServerbound::decode(id, r)?),
        })
    }

    fn state(&self) -> ConnectionState {
        match self {
            Self::Handshake(_) => ConnectionState::Handshaking,
            Self::Status(_) => ConnectionState::Status,
            Self::Login(_) => ConnectionState::Login,
            Self::Play(_) => ConnectionState::Play,
        }
    }

    fn id(&self) -> i32 {
        match self {
            Self::Handshake(p) => p.id(),
            Self::Status(p) => p.id(),
            Self::Login(p) => p.id(),
            Self::Play(p) => p.id(),
        }
    }

    fn encode_body(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        match self {
            Self::Handshake(p) => p.encode_body(w),
            Self::Status(p) => p.encode_body(w),
            Self::Login(p) => p.encode_body(w),
            Self::Play(p) => p.encode_body(w),
        }
    }

    fn has_priority(&self) -> bool {
        match self {
            Self::Handshake(p) => p.has_priority(),
            Self::Status(p) => p.has_priority(),
            Self::Login(p) => p.has_priority(),
            Self::Play(p) => p.has_priority(),
        }
    }
}

impl PacketSet for Clientbound {
    fn decode(
        state: ConnectionState,
        id: i32,
        r: &mut PacketReader,
    ) -> Result<Self, ProtocolError> {
        Ok(match state {
            // No clientbound packets exist in HANDSHAKING.
            ConnectionState::Handshaking => return Err(ProtocolError::BadPacketId(id)),
            ConnectionState::Status => Self::Status(status::StatusClientbound::decode(id, r)?),
            ConnectionState::Login => Self::Login(login::LoginClientbound::decode(id, r)?),
            ConnectionState::Play => Self::Play(play::PlayClientbound::decode(id, r)?),
        })
    }

    fn state(&self) -> ConnectionState {
        match self {
            Self::Status(_) => ConnectionState::Status,
            Self::Login(_) => ConnectionState::Login,
            Self::Play(_) => ConnectionState::Play,
        }
    }

    fn id(&self) -> i32 {
        match self {
            Self::Status(p) => p.id(),
            Self::Login(p) => p.id(),
            Self::Play(p) => p.id(),
        }
    }

    fn encode_body(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        match self {
            Self::Status(p) => p.encode_body(w),
            Self::Login(p) => p.encode_body(w),
            Self::Play(p) => p.encode_body(w),
        }
    }

    fn has_priority(&self) -> bool {
        match self {
            Self::Status(p) => p.has_priority(),
            Self::Login(p) => p.has_priority(),
            Self::Play(p) => p.has_priority(),
        }
    }
}

macro_rules! impl_from_group {
    ($outer:ident :: $variant:ident ( $group:ty )) => {
        impl From<$group> for $outer {
            fn from(p: $group) -> Self {
                Self::$variant(p)
            }
        }
    };
}
impl_from_group!(Serverbound::Handshake(handshake::HandshakeServerbound));
impl_from_group!(Serverbound::Status(status::StatusServerbound));
impl_from_group!(Serverbound::Login(login::LoginServerbound));
impl_from_group!(Serverbound::Play(play::PlayServerbound));
impl_from_group!(Clientbound::Status(status::StatusClientbound));
impl_from_group!(Clientbound::Login(login::LoginClientbound));
impl_from_group!(Clientbound::Play(play::PlayClientbound));

/// Chat JSON helpers shared by disconnect/chat packets.
pub(crate) mod chat_json {
    use bytes::BytesMut;
    use mc_core::chat::ChatComponent;

    use crate::buffer::{PacketReader, PacketWrite};
    use crate::error::ProtocolError;

    /// `IChatComponent.Serializer.jsonToComponent(readStringFromBuffer(32767))`.
    pub(crate) fn read(r: &mut PacketReader) -> Result<ChatComponent, ProtocolError> {
        let json = r.read_string(32767)?;
        ChatComponent::from_json(&json)?.ok_or(ProtocolError::MissingChatComponent)
    }

    /// `writeStringToBuffer(componentToJson(component))`.
    pub(crate) fn write(component: &ChatComponent, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_string(&component.to_json())
    }
}
