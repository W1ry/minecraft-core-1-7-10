//! `com.mojang.authlib.GameProfile`: a player's id, name and signed properties.

use uuid::Uuid;

use crate::util::offline_player_uuid;

/// One signed profile property (e.g. `textures`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileProperty {
    /// Property name.
    pub name: String,
    /// Base64 value.
    pub value: String,
    /// Yggdrasil signature, when the session server signed it.
    pub signature: Option<String>,
}

/// `GameProfile`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameProfile {
    /// Profile id; `None` until the profile is resolved.
    pub id: Option<Uuid>,
    /// Player name.
    pub name: String,
    /// Signed properties (skins/capes).
    pub properties: Vec<ProfileProperty>,
}

impl GameProfile {
    /// A profile with only a name (what `C00PacketLoginStart` carries).
    #[must_use]
    pub fn unresolved(name: impl Into<String>) -> Self {
        Self {
            id: None,
            name: name.into(),
            properties: Vec::new(),
        }
    }

    /// `NetHandlerLoginServer.getOfflineProfile`: id is
    /// `UUID.nameUUIDFromBytes("OfflinePlayer:" + name)`.
    #[must_use]
    pub fn offline(name: impl Into<String>) -> Self {
        let name = name.into();
        Self {
            id: Some(offline_player_uuid(&name)),
            name,
            properties: Vec::new(),
        }
    }

    /// `isComplete()`: both id and a non-blank name are present.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.id.is_some() && !self.name.trim().is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_profile() {
        let p = GameProfile::offline("Notch");
        assert!(p.is_complete());
        assert_eq!(p.id, Some(offline_player_uuid("Notch")));
        assert!(!GameProfile::unresolved("Notch").is_complete());
        let blank = GameProfile {
            id: Some(Uuid::nil()),
            name: " ".into(),
            properties: Vec::new(),
        };
        assert!(!blank.is_complete());
    }
}
