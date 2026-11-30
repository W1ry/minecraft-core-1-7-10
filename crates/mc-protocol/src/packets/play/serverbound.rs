//! Serverbound `PLAY` packets `C00`..`C17` (all 24 that a 1.7.10 client sends).

use bytes::{BufMut, Bytes, BytesMut};

use super::PlayerAbilities;
use crate::buffer::{PacketReader, PacketWrite, utf16_len};
use crate::error::ProtocolError;
use crate::packets::PacketBody;
use crate::types::{
    ChatVisibility, ClientStatusAction, Difficulty, ItemStackWire, UseEntityAction,
};

/// `C00PacketKeepAlive`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeepAlive {
    /// Echo of the server's `S00PacketKeepAlive` key.
    pub key: i32,
}

impl PacketBody for KeepAlive {
    const PRIORITY: bool = true;

    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self { key: r.read_i32()? })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.key);
        Ok(())
    }
}

/// `C01PacketChatMessage`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    /// Raw chat line or command (`String(100)`).
    pub message: String,
}

impl PacketBody for ChatMessage {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            message: r.read_string(100)?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_string(&self.message)
    }
}

/// `C02PacketUseEntity`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UseEntity {
    /// Target entity id.
    pub entity_id: i32,
    /// Interact or attack.
    pub action: UseEntityAction,
}

impl PacketBody for UseEntity {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            entity_id: r.read_i32()?,
            action: UseEntityAction::from_id(i32::from(r.read_i8()?))?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.entity_id);
        w.put_i8(self.action.id() as i8);
        Ok(())
    }
}

/// `C03PacketPlayer`: ground state only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Player {
    /// `readUnsignedByte() != 0`.
    pub on_ground: bool,
}

impl PacketBody for Player {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            on_ground: r.read_u8()? != 0,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_u8(u8::from(self.on_ground));
        Ok(())
    }
}

/// `C04PacketPlayerPosition`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerPosition {
    /// Feet x.
    pub x: f64,
    /// Feet y (bounding box minimum).
    pub y: f64,
    /// Eye-level `stance` (`y + 1.62` while standing).
    pub stance: f64,
    /// Feet z.
    pub z: f64,
    /// On ground.
    pub on_ground: bool,
}

impl PacketBody for PlayerPosition {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            x: r.read_f64()?,
            y: r.read_f64()?,
            stance: r.read_f64()?,
            z: r.read_f64()?,
            on_ground: r.read_u8()? != 0,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_f64_bits(self.x);
        w.put_f64_bits(self.y);
        w.put_f64_bits(self.stance);
        w.put_f64_bits(self.z);
        w.put_u8(u8::from(self.on_ground));
        Ok(())
    }
}

/// `C05PacketPlayerLook`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerLook {
    /// Yaw in degrees.
    pub yaw: f32,
    /// Pitch in degrees.
    pub pitch: f32,
    /// On ground.
    pub on_ground: bool,
}

impl PacketBody for PlayerLook {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            yaw: r.read_f32()?,
            pitch: r.read_f32()?,
            on_ground: r.read_u8()? != 0,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_f32_bits(self.yaw);
        w.put_f32_bits(self.pitch);
        w.put_u8(u8::from(self.on_ground));
        Ok(())
    }
}

/// `C06PacketPlayerPosLook`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerPosLook {
    /// Feet x.
    pub x: f64,
    /// Feet y.
    pub y: f64,
    /// Eye-level stance.
    pub stance: f64,
    /// Feet z.
    pub z: f64,
    /// Yaw in degrees.
    pub yaw: f32,
    /// Pitch in degrees.
    pub pitch: f32,
    /// On ground.
    pub on_ground: bool,
}

impl PacketBody for PlayerPosLook {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            x: r.read_f64()?,
            y: r.read_f64()?,
            stance: r.read_f64()?,
            z: r.read_f64()?,
            yaw: r.read_f32()?,
            pitch: r.read_f32()?,
            on_ground: r.read_u8()? != 0,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_f64_bits(self.x);
        w.put_f64_bits(self.y);
        w.put_f64_bits(self.stance);
        w.put_f64_bits(self.z);
        w.put_f32_bits(self.yaw);
        w.put_f32_bits(self.pitch);
        w.put_u8(u8::from(self.on_ground));
        Ok(())
    }
}

/// `C07PacketPlayerDigging`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerDigging {
    /// `0` start, `1` cancel, `2` finish, `3` drop stack, `4` drop item, `5` release use.
    pub status: u8,
    /// Block x.
    pub x: i32,
    /// Block y (`readUnsignedByte`).
    pub y: u8,
    /// Block z.
    pub z: i32,
    /// Face (`0..=5`, `255` for none).
    pub face: u8,
}

impl PacketBody for PlayerDigging {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            status: r.read_u8()?,
            x: r.read_i32()?,
            y: r.read_u8()?,
            z: r.read_i32()?,
            face: r.read_u8()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_u8(self.status);
        w.put_i32(self.x);
        w.put_u8(self.y);
        w.put_i32(self.z);
        w.put_u8(self.face);
        Ok(())
    }
}

/// `C08PacketPlayerBlockPlacement`.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerBlockPlacement {
    /// Block x (`-1` with direction 255 for "use item").
    pub x: i32,
    /// Block y (`readUnsignedByte`).
    pub y: u8,
    /// Block z.
    pub z: i32,
    /// Clicked face (`255` = use item in air).
    pub direction: u8,
    /// Held stack as the client sees it.
    pub stack: Option<ItemStackWire>,
    /// Cursor x within the block (`byte / 16`).
    pub facing_x: f32,
    /// Cursor y within the block.
    pub facing_y: f32,
    /// Cursor z within the block.
    pub facing_z: f32,
}

/// `(int)(f * 16.0F)` written with `writeByte` (low 8 bits).
fn facing_byte(f: f32) -> u8 {
    (f * 16.0) as i32 as u8
}

impl PacketBody for PlayerBlockPlacement {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            x: r.read_i32()?,
            y: r.read_u8()?,
            z: r.read_i32()?,
            direction: r.read_u8()?,
            stack: ItemStackWire::read(r)?,
            facing_x: f32::from(r.read_u8()?) / 16.0,
            facing_y: f32::from(r.read_u8()?) / 16.0,
            facing_z: f32::from(r.read_u8()?) / 16.0,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.x);
        w.put_u8(self.y);
        w.put_i32(self.z);
        w.put_u8(self.direction);
        ItemStackWire::write(self.stack.as_ref(), w)?;
        w.put_u8(facing_byte(self.facing_x));
        w.put_u8(facing_byte(self.facing_y));
        w.put_u8(facing_byte(self.facing_z));
        Ok(())
    }
}

/// `C09PacketHeldItemChange`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeldItemChange {
    /// Hotbar slot (`readShort`).
    pub slot: i16,
}

impl PacketBody for HeldItemChange {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            slot: r.read_i16()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i16(self.slot);
        Ok(())
    }
}

/// `C0APacketAnimation`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Animation {
    /// Entity id.
    pub entity_id: i32,
    /// Animation type (`1` = swing arm).
    pub animation: i8,
}

impl PacketBody for Animation {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            entity_id: r.read_i32()?,
            animation: r.read_i8()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.entity_id);
        w.put_i8(self.animation);
        Ok(())
    }
}

/// `C0BPacketEntityAction`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntityAction {
    /// Entity id.
    pub entity_id: i32,
    /// `1` sneak, `2` unsneak, `3` leave bed, `4` sprint, `5` unsprint, `6` horse jump.
    pub action: i8,
    /// Horse jump boost (`0..=100`).
    pub jump_boost: i32,
}

impl PacketBody for EntityAction {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            entity_id: r.read_i32()?,
            action: r.read_i8()?,
            jump_boost: r.read_i32()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.entity_id);
        w.put_i8(self.action);
        w.put_i32(self.jump_boost);
        Ok(())
    }
}

/// `C0CPacketInput` (steering a vehicle).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Input {
    /// Sideways input.
    pub strafe: f32,
    /// Forward input.
    pub forward: f32,
    /// Jump key held.
    pub jumping: bool,
    /// Sneak key held (dismount).
    pub sneaking: bool,
}

impl PacketBody for Input {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            strafe: r.read_f32()?,
            forward: r.read_f32()?,
            jumping: r.read_bool()?,
            sneaking: r.read_bool()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_f32_bits(self.strafe);
        w.put_f32_bits(self.forward);
        w.put_u8(u8::from(self.jumping));
        w.put_u8(u8::from(self.sneaking));
        Ok(())
    }
}

/// `C0DPacketCloseWindow`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CloseWindow {
    /// Window id.
    pub window_id: i8,
}

impl PacketBody for CloseWindow {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            window_id: r.read_i8()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i8(self.window_id);
        Ok(())
    }
}

/// `C0EPacketClickWindow`.
#[derive(Debug, Clone, PartialEq)]
pub struct ClickWindow {
    /// Window id.
    pub window_id: i8,
    /// Clicked slot (`-999` = outside).
    pub slot: i16,
    /// Mouse button / hotbar key.
    pub button: i8,
    /// Transaction id for `S32`/`C0F` confirmation.
    pub action_number: i16,
    /// Click mode (`0..=6`).
    pub mode: i8,
    /// Stack the client predicted in the slot.
    pub clicked_item: Option<ItemStackWire>,
}

impl PacketBody for ClickWindow {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            window_id: r.read_i8()?,
            slot: r.read_i16()?,
            button: r.read_i8()?,
            action_number: r.read_i16()?,
            mode: r.read_i8()?,
            clicked_item: ItemStackWire::read(r)?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i8(self.window_id);
        w.put_i16(self.slot);
        w.put_i8(self.button);
        w.put_i16(self.action_number);
        w.put_i8(self.mode);
        ItemStackWire::write(self.clicked_item.as_ref(), w)
    }
}

/// `C0FPacketConfirmTransaction`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConfirmTransaction {
    /// Window id.
    pub window_id: i8,
    /// Transaction id.
    pub uid: i16,
    /// `readByte() != 0`.
    pub accepted: bool,
}

impl PacketBody for ConfirmTransaction {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            window_id: r.read_i8()?,
            uid: r.read_i16()?,
            accepted: r.read_i8()? != 0,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i8(self.window_id);
        w.put_i16(self.uid);
        w.put_u8(u8::from(self.accepted));
        Ok(())
    }
}

/// `C10PacketCreativeInventoryAction`.
#[derive(Debug, Clone, PartialEq)]
pub struct CreativeInventoryAction {
    /// Inventory slot (`-1` = drop).
    pub slot: i16,
    /// Stack to place.
    pub stack: Option<ItemStackWire>,
}

impl PacketBody for CreativeInventoryAction {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            slot: r.read_i16()?,
            stack: ItemStackWire::read(r)?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i16(self.slot);
        ItemStackWire::write(self.stack.as_ref(), w)
    }
}

/// `C11PacketEnchantItem`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnchantItem {
    /// Window id.
    pub window_id: i8,
    /// Enchantment slot (`0..=2`).
    pub button: i8,
}

impl PacketBody for EnchantItem {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            window_id: r.read_i8()?,
            button: r.read_i8()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i8(self.window_id);
        w.put_i8(self.button);
        Ok(())
    }
}

/// `C12PacketUpdateSign`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateSign {
    /// Sign x.
    pub x: i32,
    /// Sign y (`readShort`).
    pub y: i16,
    /// Sign z.
    pub z: i32,
    /// Four lines of at most 15 characters.
    pub lines: [String; 4],
}

impl PacketBody for UpdateSign {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        let x = r.read_i32()?;
        let y = r.read_i16()?;
        let z = r.read_i32()?;
        let lines = [
            r.read_string(15)?,
            r.read_string(15)?,
            r.read_string(15)?,
            r.read_string(15)?,
        ];
        Ok(Self { x, y, z, lines })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.x);
        w.put_i16(self.y);
        w.put_i32(self.z);
        for line in &self.lines {
            w.put_string(line)?;
        }
        Ok(())
    }
}

/// `C14PacketTabComplete`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabComplete {
    /// Partial chat line (`String(32767)`).
    pub message: String,
}

impl PacketBody for TabComplete {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            message: r.read_string(32767)?,
        })
    }

    /// `StringUtils.substring(message, 0, 32767)` (UTF-16 units) before writing.
    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        if utf16_len(&self.message) <= 32767 {
            return w.put_string(&self.message);
        }
        let mut units = 0;
        let end = self
            .message
            .char_indices()
            .find(|(_, c)| {
                units += c.len_utf16();
                units > 32767
            })
            .map_or(self.message.len(), |(i, _)| i);
        w.put_string(&self.message[..end])
    }
}

/// `C15PacketClientSettings`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientSettings {
    /// Locale (`String(7)`, e.g. `en_US`).
    pub locale: String,
    /// Render distance setting (`0` far .. `3` tiny).
    pub view_distance: i8,
    /// Chat visibility.
    pub chat_visibility: ChatVisibility,
    /// Chat colours enabled.
    pub chat_colors: bool,
    /// Client-side difficulty (ignored by servers).
    pub difficulty: Difficulty,
    /// Show cape.
    pub show_cape: bool,
}

impl PacketBody for ClientSettings {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            locale: r.read_string(7)?,
            view_distance: r.read_i8()?,
            chat_visibility: ChatVisibility::from_id(i32::from(r.read_i8()?))?,
            chat_colors: r.read_bool()?,
            difficulty: Difficulty::from_id(i32::from(r.read_i8()?))?,
            show_cape: r.read_bool()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_string(&self.locale)?;
        w.put_i8(self.view_distance);
        w.put_i8(self.chat_visibility.id() as i8);
        w.put_u8(u8::from(self.chat_colors));
        w.put_i8(self.difficulty.id() as i8);
        w.put_u8(u8::from(self.show_cape));
        Ok(())
    }
}

/// `C16PacketClientStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientStatus {
    /// Requested action.
    pub status: ClientStatusAction,
}

impl PacketBody for ClientStatus {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            status: ClientStatusAction::from_id(i32::from(r.read_i8()?))?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i8(self.status.id() as i8);
        Ok(())
    }
}

/// `C17PacketCustomPayload`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomPayload {
    /// Channel name (`String(20)`, e.g. `MC|Brand`).
    pub channel: String,
    /// Payload. Vanilla reads data only when the `short` length is in
    /// `1..=32766`; other lengths yield no data (and any bytes the client
    /// did send then fail the trailing-bytes check).
    pub data: Bytes,
}

/// Largest serverbound plugin payload (`length >= 32767` is rejected).
pub const MAX_SERVERBOUND_PAYLOAD: usize = 32766;

impl PacketBody for CustomPayload {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        let channel = r.read_string(20)?;
        let len = r.read_i16()?;
        let data = if len > 0 && len < 32767 {
            r.read_bytes(len as usize)?
        } else {
            Bytes::new()
        };
        Ok(Self { channel, data })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        if self.data.len() > MAX_SERVERBOUND_PAYLOAD {
            return Err(ProtocolError::PayloadTooLarge { limit: "32k" });
        }
        w.put_string(&self.channel)?;
        w.put_i16(self.data.len() as i16);
        w.put_slice(&self.data);
        Ok(())
    }
}

impl PacketBody for PlayerAbilities {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Self::read(r)
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        self.write(w);
        Ok(())
    }
}
