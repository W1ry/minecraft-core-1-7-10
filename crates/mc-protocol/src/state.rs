//! `EnumConnectionState`: the four protocol phases and their wire ids.

/// Connection phase. Each phase has its own packet id tables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConnectionState {
    /// Initial state; only `C00Handshake` is valid.
    Handshaking,
    /// In-game.
    Play,
    /// Server list ping.
    Status,
    /// Authentication and encryption setup.
    Login,
}

impl ConnectionState {
    /// All states in declaration order.
    pub const ALL: [Self; 4] = [Self::Handshaking, Self::Play, Self::Status, Self::Login];

    /// `getId()`: `HANDSHAKING=-1`, `PLAY=0`, `STATUS=1`, `LOGIN=2`.
    #[must_use]
    pub const fn id(self) -> i32 {
        match self {
            Self::Handshaking => -1,
            Self::Play => 0,
            Self::Status => 1,
            Self::Login => 2,
        }
    }

    /// `getById(id)`; `None` where vanilla returns `null`.
    #[must_use]
    pub const fn from_id(id: i32) -> Option<Self> {
        match id {
            -1 => Some(Self::Handshaking),
            0 => Some(Self::Play),
            1 => Some(Self::Status),
            2 => Some(Self::Login),
            _ => None,
        }
    }
}

/// Which side sends a packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PacketDirection {
    /// Client to server (`C*` packets).
    Serverbound,
    /// Server to client (`S*` packets).
    Clientbound,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip() {
        for s in ConnectionState::ALL {
            assert_eq!(ConnectionState::from_id(s.id()), Some(s));
        }
        assert_eq!(ConnectionState::from_id(3), None);
        assert_eq!(ConnectionState::from_id(-2), None);
    }
}
