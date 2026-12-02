//! `PLAY` state packets.
//!
//! Serverbound: all 24 packets (`C00`..`C17`), so a vanilla client never hits
//! `"Bad packet id"`. Clientbound: the Phase A subset needed to join, spawn
//! and move; the remaining `S*` packets land in Stage B2.

use bytes::{BufMut, BytesMut};

use super::packet_group;
use crate::buffer::{PacketReader, PacketWrite};
use crate::error::ProtocolError;
use crate::state::ConnectionState;

pub mod clientbound;
pub mod serverbound;

/// `C13PacketPlayerAbilities` / `S39PacketPlayerAbilities` (same wire layout).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerAbilities {
    /// Flag bit `1`: `disableDamage`.
    pub invulnerable: bool,
    /// Flag bit `2`: `isFlying`.
    pub flying: bool,
    /// Flag bit `4`: `allowFlying`.
    pub allow_flying: bool,
    /// Flag bit `8`: `isCreativeMode`.
    pub creative_mode: bool,
    /// Fly speed (`0.05` default).
    pub fly_speed: f32,
    /// Walk speed (`0.1` default).
    pub walk_speed: f32,
}

impl PlayerAbilities {
    fn read(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        let flags = r.read_i8()?;
        Ok(Self {
            invulnerable: flags & 1 > 0,
            flying: flags & 2 > 0,
            allow_flying: flags & 4 > 0,
            creative_mode: flags & 8 > 0,
            fly_speed: r.read_f32()?,
            walk_speed: r.read_f32()?,
        })
    }

    fn write(&self, w: &mut BytesMut) {
        let mut flags = 0u8;
        if self.invulnerable {
            flags |= 1;
        }
        if self.flying {
            flags |= 2;
        }
        if self.allow_flying {
            flags |= 4;
        }
        if self.creative_mode {
            flags |= 8;
        }
        w.put_u8(flags);
        w.put_f32_bits(self.fly_speed);
        w.put_f32_bits(self.walk_speed);
    }
}

packet_group! {
    /// Serverbound `PLAY` packets.
    PlayServerbound: ConnectionState::Play => {
        0x00 => KeepAlive(serverbound::KeepAlive),
        0x01 => ChatMessage(serverbound::ChatMessage),
        0x02 => UseEntity(serverbound::UseEntity),
        0x03 => Player(serverbound::Player),
        0x04 => PlayerPosition(serverbound::PlayerPosition),
        0x05 => PlayerLook(serverbound::PlayerLook),
        0x06 => PlayerPosLook(serverbound::PlayerPosLook),
        0x07 => PlayerDigging(serverbound::PlayerDigging),
        0x08 => PlayerBlockPlacement(serverbound::PlayerBlockPlacement),
        0x09 => HeldItemChange(serverbound::HeldItemChange),
        0x0A => Animation(serverbound::Animation),
        0x0B => EntityAction(serverbound::EntityAction),
        0x0C => Input(serverbound::Input),
        0x0D => CloseWindow(serverbound::CloseWindow),
        0x0E => ClickWindow(serverbound::ClickWindow),
        0x0F => ConfirmTransaction(serverbound::ConfirmTransaction),
        0x10 => CreativeInventoryAction(serverbound::CreativeInventoryAction),
        0x11 => EnchantItem(serverbound::EnchantItem),
        0x12 => UpdateSign(serverbound::UpdateSign),
        0x13 => PlayerAbilities(PlayerAbilities),
        0x14 => TabComplete(serverbound::TabComplete),
        0x15 => ClientSettings(serverbound::ClientSettings),
        0x16 => ClientStatus(serverbound::ClientStatus),
        0x17 => CustomPayload(serverbound::CustomPayload),
    }
}

packet_group! {
    /// Clientbound `PLAY` packets (Phase A subset).
    PlayClientbound: ConnectionState::Play => {
        0x00 => KeepAlive(clientbound::KeepAlive),
        0x01 => JoinGame(clientbound::JoinGame),
        0x02 => Chat(clientbound::Chat),
        0x03 => TimeUpdate(clientbound::TimeUpdate),
        0x04 => EntityEquipment(clientbound::EntityEquipment),
        0x05 => SpawnPosition(clientbound::SpawnPosition),
        0x06 => UpdateHealth(clientbound::UpdateHealth),
        0x07 => Respawn(clientbound::Respawn),
        0x08 => PlayerPosLook(clientbound::PlayerPosLook),
        0x09 => HeldItemChange(clientbound::HeldItemChange),
        0x0B => Animation(clientbound::Animation),
        0x0C => SpawnPlayer(clientbound::SpawnPlayer),
        0x0D => CollectItem(clientbound::CollectItem),
        0x0E => SpawnObject(clientbound::SpawnObject),
        0x11 => SpawnExperienceOrb(clientbound::SpawnExperienceOrb),
        0x12 => EntityVelocity(clientbound::EntityVelocity),
        0x13 => DestroyEntities(clientbound::DestroyEntities),
        0x14 => EntityIdle(clientbound::EntityIdle),
        0x15 => EntityRelMove(clientbound::EntityRelMove),
        0x16 => EntityLook(clientbound::EntityLook),
        0x17 => EntityLookMove(clientbound::EntityLookMove),
        0x18 => EntityTeleport(clientbound::EntityTeleport),
        0x19 => EntityHeadLook(clientbound::EntityHeadLook),
        0x1A => EntityStatus(clientbound::EntityStatus),
        0x1C => EntityMetadata(clientbound::EntityMetadata),
        0x1F => SetExperience(clientbound::SetExperience),
        0x20 => EntityProperties(clientbound::EntityProperties),
        0x21 => ChunkData(clientbound::ChunkData),
        0x22 => MultiBlockChange(clientbound::MultiBlockChange),
        0x23 => BlockChange(clientbound::BlockChange),
        0x24 => BlockAction(clientbound::BlockAction),
        0x25 => BlockBreakAnim(clientbound::BlockBreakAnim),
        0x26 => MapChunkBulk(clientbound::MapChunkBulk),
        0x28 => Effect(clientbound::Effect),
        0x29 => SoundEffect(clientbound::SoundEffect),
        0x2D => OpenWindow(clientbound::OpenWindow),
        0x2E => CloseWindow(clientbound::CloseWindow),
        0x2F => SetSlot(clientbound::SetSlot),
        0x30 => WindowItems(clientbound::WindowItems),
        0x31 => WindowProperty(clientbound::WindowProperty),
        0x32 => ConfirmTransaction(clientbound::ConfirmTransaction),
        0x33 => UpdateSign(clientbound::UpdateSign),
        0x35 => UpdateTileEntity(clientbound::UpdateTileEntity),
        0x36 => SignEditorOpen(clientbound::SignEditorOpen),
        0x38 => PlayerListItem(clientbound::PlayerListItem),
        0x39 => PlayerAbilities(PlayerAbilities),
        0x3F => CustomPayload(clientbound::CustomPayload),
        0x40 => Disconnect(clientbound::Disconnect),
    }
}
