//! Clientbound `PLAY` packets needed to join, spawn and move (Phase A).

use bytes::{BufMut, Bytes, BytesMut};
use mc_core::chat::ChatComponent;

use crate::buffer::{PacketReader, PacketWrite};
use crate::chunk::{self, ExtractedChunk, MAX_CHUNK_PAYLOAD};
use crate::error::ProtocolError;
use crate::packets::{PacketBody, chat_json};
use crate::types::{
    Difficulty, GameType, ItemStackWire, canonical_world_type, read_metadata, write_metadata,
};
use mc_core::data_watcher::WatchedEntry;

/// `S00PacketKeepAlive`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeepAlive {
    /// Random key the client echoes in `C00PacketKeepAlive`.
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

/// `S01PacketJoinGame`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinGame {
    /// The player's entity id.
    pub entity_id: i32,
    /// Game mode.
    pub game_type: GameType,
    /// Hardcore flag (bit `8` of the game-mode byte).
    pub hardcore: bool,
    /// Dimension (`-1` nether, `0` overworld, `1` end).
    pub dimension: i8,
    /// World difficulty.
    pub difficulty: Difficulty,
    /// Tab-list size (`readUnsignedByte`).
    pub max_players: u8,
    /// `WorldType` name (`String(16)`); decoding canonicalises it and
    /// falls back to `"default"` like `WorldType.parseWorldType`.
    pub level_type: String,
}

impl PacketBody for JoinGame {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        let entity_id = r.read_i32()?;
        let mode = i32::from(r.read_u8()?);
        Ok(Self {
            entity_id,
            hardcore: mode & 8 == 8,
            game_type: GameType::from_id(mode & !8),
            dimension: r.read_i8()?,
            difficulty: Difficulty::from_id(i32::from(r.read_u8()?))?,
            max_players: r.read_u8()?,
            level_type: canonical_world_type(&r.read_string(16)?).to_owned(),
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.entity_id);
        let mut mode = self.game_type.id();
        if self.hardcore {
            mode |= 8;
        }
        w.put_u8(mode as u8);
        w.put_i8(self.dimension);
        w.put_u8(self.difficulty.id() as u8);
        w.put_u8(self.max_players);
        w.put_string(&self.level_type)
    }
}

/// `S07PacketRespawn`: the client starts a new world (after death or a
/// dimension change).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Respawn {
    /// Dimension (`writeInt`).
    pub dimension: i32,
    /// Difficulty.
    pub difficulty: Difficulty,
    /// Game mode (no hardcore bit).
    pub game_type: GameType,
    /// `WorldType.getWorldTypeName()`.
    pub level_type: String,
}

impl PacketBody for Respawn {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            dimension: r.read_i32()?,
            difficulty: Difficulty::from_id(i32::from(r.read_u8()?))?,
            game_type: GameType::from_id(i32::from(r.read_u8()?)),
            level_type: canonical_world_type(&r.read_string(16)?).to_owned(),
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.dimension);
        w.put_u8(self.difficulty.id() as u8);
        w.put_u8(self.game_type.id() as u8);
        w.put_string(&self.level_type)
    }
}

/// `S19PacketEntityStatus` (id `0x1A`): an entity event (2 hurt, 3 dead,
/// ...).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntityStatus {
    /// Entity id (`writeInt`).
    pub entity_id: i32,
    /// The event.
    pub status: i8,
}

impl PacketBody for EntityStatus {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            entity_id: r.read_i32()?,
            status: r.read_i8()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.entity_id);
        w.put_i8(self.status);
        Ok(())
    }
}

/// `S02PacketChat`.
#[derive(Debug, Clone, PartialEq)]
pub struct Chat {
    /// Message component.
    pub message: ChatComponent,
}

impl PacketBody for Chat {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            message: chat_json::read(r)?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        chat_json::write(&self.message, w)
    }
}

/// `S03PacketTimeUpdate`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeUpdate {
    /// `getTotalWorldTime()`.
    pub total_world_time: i64,
    /// Time of day; negative tells the client the daylight cycle is frozen.
    pub world_time: i64,
}

impl TimeUpdate {
    /// Vanilla constructor: with `doDaylightCycle == false` the time of day is
    /// negated, and `0` becomes `-1` so the sign still carries the flag.
    #[must_use]
    pub fn new(total_world_time: i64, world_time: i64, do_daylight_cycle: bool) -> Self {
        let mut world_time = world_time;
        if !do_daylight_cycle {
            world_time = world_time.wrapping_neg();
            if world_time == 0 {
                world_time = -1;
            }
        }
        Self {
            total_world_time,
            world_time,
        }
    }
}

impl PacketBody for TimeUpdate {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            total_world_time: r.read_i64()?,
            world_time: r.read_i64()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i64(self.total_world_time);
        w.put_i64(self.world_time);
        Ok(())
    }
}

/// `S05PacketSpawnPosition` (compass target).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpawnPosition {
    /// Spawn x.
    pub x: i32,
    /// Spawn y.
    pub y: i32,
    /// Spawn z.
    pub z: i32,
}

impl PacketBody for SpawnPosition {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            x: r.read_i32()?,
            y: r.read_i32()?,
            z: r.read_i32()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.x);
        w.put_i32(self.y);
        w.put_i32(self.z);
        Ok(())
    }
}

/// `S06PacketUpdateHealth`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UpdateHealth {
    /// Health (`0` = dead).
    pub health: f32,
    /// Food level (`writeShort`).
    pub food: i16,
    /// Food saturation.
    pub saturation: f32,
}

impl PacketBody for UpdateHealth {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            health: r.read_f32()?,
            food: r.read_i16()?,
            saturation: r.read_f32()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_f32_bits(self.health);
        w.put_i16(self.food);
        w.put_f32_bits(self.saturation);
        Ok(())
    }
}

/// `S09PacketHeldItemChange`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeldItemChange {
    /// Selected hotbar slot (`writeByte`).
    pub slot: i8,
}

impl PacketBody for HeldItemChange {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self { slot: r.read_i8()? })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i8(self.slot);
        Ok(())
    }
}

/// `S22PacketMultiBlockChange`: up to 63 changed blocks of one chunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MultiBlockChange {
    /// Chunk x.
    pub chunk_x: i32,
    /// Chunk z.
    pub chunk_z: i32,
    /// Per block: position `x << 12 | z << 8 | y` and state
    /// `(id & 4095) << 4 | meta & 15`.
    pub records: Vec<(u16, u16)>,
}

impl PacketBody for MultiBlockChange {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        let chunk_x = r.read_i32()?;
        let chunk_z = r.read_i32()?;
        let count = usize::from(r.read_i16()? as u16);
        let len = r.read_i32()?;
        let mut records = Vec::new();
        if len > 0 {
            let data = r.read_bytes_signed(len)?;
            records = data
                .chunks_exact(4)
                .take(count)
                .map(|c| {
                    (
                        u16::from_be_bytes([c[0], c[1]]),
                        u16::from_be_bytes([c[2], c[3]]),
                    )
                })
                .collect();
        }
        Ok(Self {
            chunk_x,
            chunk_z,
            records,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.chunk_x);
        w.put_i32(self.chunk_z);
        w.put_i16(self.records.len() as i16);
        w.put_i32((self.records.len() * 4) as i32);
        for &(pos, state) in &self.records {
            w.put_u16(pos);
            w.put_u16(state);
        }
        Ok(())
    }
}

/// `S23PacketBlockChange`: one block's id and metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockChange {
    /// Block x.
    pub x: i32,
    /// Block y (`writeByte`, read back unsigned).
    pub y: u8,
    /// Block z.
    pub z: i32,
    /// Block id (VarInt).
    pub block_id: i32,
    /// Metadata (`writeByte`).
    pub metadata: u8,
}

impl PacketBody for BlockChange {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            x: r.read_i32()?,
            y: r.read_u8()?,
            z: r.read_i32()?,
            block_id: r.read_var_int()?,
            metadata: r.read_u8()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.x);
        w.put_u8(self.y);
        w.put_i32(self.z);
        w.put_var_int(self.block_id);
        w.put_u8(self.metadata);
        Ok(())
    }
}

/// `S24PacketBlockAction`: a block event (piston moving, note played,
/// chest lid) for clients to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockAction {
    /// Block x.
    pub x: i32,
    /// Block y (`writeShort`).
    pub y: i16,
    /// Block z.
    pub z: i32,
    /// Event id (`writeByte`).
    pub event_id: u8,
    /// Event parameter (`writeByte`).
    pub param: u8,
    /// Block id (`& 4095`, VarInt).
    pub block_id: i32,
}

impl PacketBody for BlockAction {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            x: r.read_i32()?,
            y: r.read_i16()?,
            z: r.read_i32()?,
            event_id: r.read_u8()?,
            param: r.read_u8()?,
            block_id: r.read_var_int()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.x);
        w.put_i16(self.y);
        w.put_i32(self.z);
        w.put_u8(self.event_id);
        w.put_u8(self.param);
        w.put_var_int(self.block_id & 4095);
        Ok(())
    }
}

/// `S33PacketUpdateSign`: a sign's four lines (`String(15)` each).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateSign {
    /// Sign x.
    pub x: i32,
    /// Sign y (`writeShort`).
    pub y: i16,
    /// Sign z.
    pub z: i32,
    /// The four lines.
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

/// `S35PacketUpdateTileEntity`: a tile entity's description NBT (action 1
/// mob spawner, 2 command block, 3 beacon, 4 skull, 5 flower pot).
#[derive(Debug, Clone, PartialEq)]
pub struct UpdateTileEntity {
    /// Block x.
    pub x: i32,
    /// Block y (`writeShort`).
    pub y: i16,
    /// Block z.
    pub z: i32,
    /// The action (`writeByte`, read unsigned).
    pub action: u8,
    /// The tile entity's NBT (GZIP network NBT, `-1` length when absent).
    pub nbt: Option<mc_core::nbt::NbtCompound>,
}

impl PacketBody for UpdateTileEntity {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            x: r.read_i32()?,
            y: r.read_i16()?,
            z: r.read_i32()?,
            action: r.read_u8()?,
            nbt: r.read_nbt()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.x);
        w.put_i16(self.y);
        w.put_i32(self.z);
        w.put_u8(self.action);
        w.put_nbt(self.nbt.as_ref())
    }
}

/// `S36PacketSignEditorOpen`: opens the sign editor (three `int`s).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignEditorOpen {
    /// Sign x.
    pub x: i32,
    /// Sign y (`writeInt`).
    pub y: i32,
    /// Sign z.
    pub z: i32,
}

impl PacketBody for SignEditorOpen {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            x: r.read_i32()?,
            y: r.read_i32()?,
            z: r.read_i32()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.x);
        w.put_i32(self.y);
        w.put_i32(self.z);
        Ok(())
    }
}

/// `S11PacketSpawnExperienceOrb`: an experience orb comes into view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpawnExperienceOrb {
    /// Entity id (VarInt).
    pub entity_id: i32,
    /// `floor(posX * 32)`.
    pub x: i32,
    /// `floor(posY * 32)`.
    pub y: i32,
    /// `floor(posZ * 32)`.
    pub z: i32,
    /// `xpValue` (`writeShort`).
    pub count: i16,
}

impl SpawnExperienceOrb {
    /// The packet of an orb at `pos` worth `value`.
    #[must_use]
    pub fn new(entity_id: i32, pos: [f64; 3], value: i32) -> Self {
        let fixed = |v: f64| mc_core::math::floor_double(v * 32.0);
        Self {
            entity_id,
            x: fixed(pos[0]),
            y: fixed(pos[1]),
            z: fixed(pos[2]),
            count: value as i16,
        }
    }
}

impl PacketBody for SpawnExperienceOrb {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            entity_id: r.read_var_int()?,
            x: r.read_i32()?,
            y: r.read_i32()?,
            z: r.read_i32()?,
            count: r.read_i16()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_var_int(self.entity_id);
        w.put_i32(self.x);
        w.put_i32(self.y);
        w.put_i32(self.z);
        w.put_i16(self.count);
        Ok(())
    }
}

/// `S25PacketBlockBreakAnim`: the cracks another player's digging leaves
/// on a block (0..9; anything else clears them).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockBreakAnim {
    /// The digging player's entity id (VarInt).
    pub entity_id: i32,
    /// Block x.
    pub x: i32,
    /// Block y.
    pub y: i32,
    /// Block z.
    pub z: i32,
    /// Progress (`writeByte`; `-1` goes out as 255).
    pub progress: u8,
}

impl PacketBody for BlockBreakAnim {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            entity_id: r.read_var_int()?,
            x: r.read_i32()?,
            y: r.read_i32()?,
            z: r.read_i32()?,
            progress: r.read_u8()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_var_int(self.entity_id);
        w.put_i32(self.x);
        w.put_i32(self.y);
        w.put_i32(self.z);
        w.put_u8(self.progress);
        Ok(())
    }
}

/// `S28PacketEffect`: a client-side effect (sound and/or particles) by id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Effect {
    /// Effect id (`2001` block break, `1004` fire extinguished, ...).
    pub effect_id: i32,
    /// Block x.
    pub x: i32,
    /// Block y (`writeByte(y & 255)`).
    pub y: u8,
    /// Block z.
    pub z: i32,
    /// Effect data (`2001`: `blockId + (meta << 12)`).
    pub data: i32,
    /// Heard everywhere (`serverWide`).
    pub broadcast: bool,
}

impl PacketBody for Effect {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            effect_id: r.read_i32()?,
            x: r.read_i32()?,
            y: r.read_u8()?,
            z: r.read_i32()?,
            data: r.read_i32()?,
            broadcast: r.read_bool()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.effect_id);
        w.put_i32(self.x);
        w.put_u8(self.y);
        w.put_i32(self.z);
        w.put_i32(self.data);
        w.put_u8(u8::from(self.broadcast));
        Ok(())
    }
}

/// `S29PacketSoundEffect`: a named sound at a position.
#[derive(Debug, Clone, PartialEq)]
pub struct SoundEffect {
    /// Sound name (`dig.stone`).
    pub name: String,
    /// `(int) (x * 8)`.
    pub x: i32,
    /// `(int) (y * 8)`.
    pub y: i32,
    /// `(int) (z * 8)`.
    pub z: i32,
    /// Volume.
    pub volume: f32,
    /// `(int) (pitch * 63)` clamped to `0..=255`.
    pub pitch: u8,
}

impl SoundEffect {
    /// `new S29PacketSoundEffect(name, x, y, z, volume, pitch)`.
    #[must_use]
    pub fn new(name: impl Into<String>, x: f64, y: f64, z: f64, volume: f32, pitch: f32) -> Self {
        Self {
            name: name.into(),
            x: (x * 8.0) as i32,
            y: (y * 8.0) as i32,
            z: (z * 8.0) as i32,
            volume,
            pitch: ((pitch * 63.0) as i32).clamp(0, 255) as u8,
        }
    }
}

impl PacketBody for SoundEffect {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            name: r.read_string(256)?,
            x: r.read_i32()?,
            y: r.read_i32()?,
            z: r.read_i32()?,
            volume: r.read_f32()?,
            pitch: r.read_u8()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_string(&self.name)?;
        w.put_i32(self.x);
        w.put_i32(self.y);
        w.put_i32(self.z);
        w.put_f32(self.volume);
        w.put_u8(self.pitch);
        Ok(())
    }
}

/// `S2DPacketOpenWindow`: opens a container window on the client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenWindow {
    /// Window id (`writeByte`, read back unsigned).
    pub window_id: u8,
    /// Inventory type (`writeByte`, read back unsigned; `1` = crafting table, `11` = horse).
    pub inventory_type: u8,
    /// Window title (max 32 chars).
    pub window_title: String,
    /// Number of non-player slots (`writeByte`, read back unsigned).
    pub slot_count: u8,
    /// Whether the client should display `window_title` literally.
    pub use_provided_title: bool,
    /// Entity id when `inventory_type == 11` (horse inventory).
    pub entity_id: Option<i32>,
}

impl PacketBody for OpenWindow {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        let window_id = r.read_u8()?;
        let inventory_type = r.read_u8()?;
        let window_title = r.read_string(32)?;
        let slot_count = r.read_u8()?;
        let use_provided_title = r.read_bool()?;
        let entity_id = if inventory_type == 11 {
            Some(r.read_i32()?)
        } else {
            None
        };
        Ok(Self {
            window_id,
            inventory_type,
            window_title,
            slot_count,
            use_provided_title,
            entity_id,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_u8(self.window_id);
        w.put_u8(self.inventory_type);
        w.put_string(&self.window_title)?;
        w.put_u8(self.slot_count);
        w.put_u8(u8::from(self.use_provided_title));
        if self.inventory_type == 11 {
            w.put_i32(self.entity_id.unwrap_or(0));
        }
        Ok(())
    }
}

/// `S2EPacketCloseWindow`: closes an open window on the client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CloseWindow {
    /// Window id (`writeByte`, read back unsigned).
    pub window_id: u8,
}

impl PacketBody for CloseWindow {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            window_id: r.read_u8()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_u8(self.window_id);
        Ok(())
    }
}

/// `S2FPacketSetSlot`: one slot of a window (`-1`/`-1` = the stack held by
/// the cursor).
#[derive(Debug, Clone, PartialEq)]
pub struct SetSlot {
    /// Window id (`writeByte`; 0 = player inventory, -1 = cursor).
    pub window_id: i8,
    /// Slot index in the window.
    pub slot: i16,
    /// New contents.
    pub stack: Option<ItemStackWire>,
}

impl PacketBody for SetSlot {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            window_id: r.read_i8()?,
            slot: r.read_i16()?,
            stack: ItemStackWire::read(r)?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i8(self.window_id);
        w.put_i16(self.slot);
        ItemStackWire::write(self.stack.as_ref(), w)
    }
}

/// `S30PacketWindowItems`: every slot of a window.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowItems {
    /// Window id (`writeByte`, read back unsigned).
    pub window_id: u8,
    /// Slot contents in window order.
    pub stacks: Vec<Option<ItemStackWire>>,
}

impl PacketBody for WindowItems {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        let window_id = r.read_u8()?;
        let count = r.read_i16()?;
        // `new ItemStack[count]` throws for a negative count.
        let count =
            usize::try_from(count).map_err(|_| ProtocolError::NegativeLength(i32::from(count)))?;
        let mut stacks = Vec::with_capacity(count.min(r.remaining()));
        for _ in 0..count {
            stacks.push(ItemStackWire::read(r)?);
        }
        Ok(Self { window_id, stacks })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_u8(self.window_id);
        let count =
            i16::try_from(self.stacks.len()).map_err(|_| ProtocolError::LengthOverflow {
                what: "window items",
                len: self.stacks.len(),
                max: i16::MAX as usize,
            })?;
        w.put_i16(count);
        for s in &self.stacks {
            ItemStackWire::write(s.as_ref(), w)?;
        }
        Ok(())
    }
}

/// `S31PacketWindowProperty`: updates a progress bar / numeric property of a
/// window (for example, furnace cook/burn time).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowProperty {
    /// Window id (`writeByte`, read back unsigned).
    pub window_id: u8,
    /// Property id (`short`, e.g. `0` cook time, `1` burn time, `2` item burn time).
    pub property: i16,
    /// Property value (`short`).
    pub value: i16,
}

impl PacketBody for WindowProperty {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            window_id: r.read_u8()?,
            property: r.read_i16()?,
            value: r.read_i16()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_u8(self.window_id);
        w.put_i16(self.property);
        w.put_i16(self.value);
        Ok(())
    }
}

/// `S32PacketConfirmTransaction`: server ack/reject for `C0EPacketClickWindow`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConfirmTransaction {
    /// Window id (`writeByte`, read back unsigned).
    pub window_id: u8,
    /// Transaction id (`short`).
    pub action_number: i16,
    /// Whether the click was accepted.
    pub accepted: bool,
}

impl PacketBody for ConfirmTransaction {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            window_id: r.read_u8()?,
            action_number: r.read_i16()?,
            accepted: r.read_u8()? != 0,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_u8(self.window_id);
        w.put_i16(self.action_number);
        w.put_u8(u8::from(self.accepted));
        Ok(())
    }
}

/// `S04PacketEntityEquipment`: what an entity holds (0) or wears (1..=4).
#[derive(Debug, Clone, PartialEq)]
pub struct EntityEquipment {
    /// Entity id.
    pub entity_id: i32,
    /// Equipment slot.
    pub slot: i16,
    /// Stack.
    pub stack: Option<ItemStackWire>,
}

impl PacketBody for EntityEquipment {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            entity_id: r.read_i32()?,
            slot: r.read_i16()?,
            stack: ItemStackWire::read(r)?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.entity_id);
        w.put_i16(self.slot);
        ItemStackWire::write(self.stack.as_ref(), w)
    }
}

/// `S0BPacketAnimation` (`0` = swing arm).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Animation {
    /// Entity id (VarInt).
    pub entity_id: i32,
    /// Animation type.
    pub animation: u8,
}

impl PacketBody for Animation {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            entity_id: r.read_var_int()?,
            animation: r.read_u8()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_var_int(self.entity_id);
        w.put_u8(self.animation);
        Ok(())
    }
}

/// A `GameProfile` property in `S0C` (`textures`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfilePropertyWire {
    /// Name.
    pub name: String,
    /// Value.
    pub value: String,
    /// Signature (written even when empty).
    pub signature: String,
}

/// `S0CPacketSpawnPlayer`.
#[derive(Debug, Clone, PartialEq)]
pub struct SpawnPlayer {
    /// Entity id (VarInt).
    pub entity_id: i32,
    /// `uuid.toString()` (empty without one).
    pub uuid: String,
    /// Player name.
    pub name: String,
    /// Profile properties.
    pub properties: Vec<ProfilePropertyWire>,
    /// `floor(x * 32)`.
    pub x: i32,
    /// `floor(y * 32)`.
    pub y: i32,
    /// `floor(z * 32)`.
    pub z: i32,
    /// `(byte) (int) (yaw * 256 / 360)`.
    pub yaw: i8,
    /// `(byte) (int) (pitch * 256 / 360)`.
    pub pitch: i8,
    /// Held item id (0 = none).
    pub current_item: i16,
    /// Every watched object.
    pub metadata: Vec<WatchedEntry>,
}

impl PacketBody for SpawnPlayer {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        let entity_id = r.read_var_int()?;
        let uuid = r.read_string(36)?;
        let name = r.read_string(16)?;
        let count = r.read_var_int()?;
        let mut properties = Vec::new();
        for _ in 0..count.max(0) {
            properties.push(ProfilePropertyWire {
                name: r.read_string(32767)?,
                value: r.read_string(32767)?,
                signature: r.read_string(32767)?,
            });
        }
        Ok(Self {
            entity_id,
            uuid,
            name,
            properties,
            x: r.read_i32()?,
            y: r.read_i32()?,
            z: r.read_i32()?,
            yaw: r.read_i8()?,
            pitch: r.read_i8()?,
            current_item: r.read_i16()?,
            metadata: read_metadata(r)?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_var_int(self.entity_id);
        w.put_string(&self.uuid)?;
        w.put_string(&self.name)?;
        w.put_var_int(self.properties.len() as i32);
        for p in &self.properties {
            w.put_string(&p.name)?;
            w.put_string(&p.value)?;
            w.put_string(&p.signature)?;
        }
        w.put_i32(self.x);
        w.put_i32(self.y);
        w.put_i32(self.z);
        w.put_i8(self.yaw);
        w.put_i8(self.pitch);
        w.put_i16(self.current_item);
        write_metadata(&self.metadata, w)
    }
}

/// `S13PacketDestroyEntities` (count as a byte).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DestroyEntities {
    /// Entity ids.
    pub ids: Vec<i32>,
}

impl PacketBody for DestroyEntities {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        let count = r.read_i8()?;
        let count =
            usize::try_from(count).map_err(|_| ProtocolError::NegativeLength(i32::from(count)))?;
        let mut ids = Vec::with_capacity(count);
        for _ in 0..count {
            ids.push(r.read_i32()?);
        }
        Ok(Self { ids })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        if self.ids.len() > 127 {
            return Err(ProtocolError::LengthOverflow {
                what: "destroyed entities",
                len: self.ids.len(),
                max: 127,
            });
        }
        w.put_u8(self.ids.len() as u8);
        for id in &self.ids {
            w.put_i32(*id);
        }
        Ok(())
    }
}

/// `S14PacketEntity`: an entity is still there (no change).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntityIdle {
    /// Entity id.
    pub entity_id: i32,
}

impl PacketBody for EntityIdle {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            entity_id: r.read_i32()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.entity_id);
        Ok(())
    }
}

/// `S15PacketEntityRelMove`: a move in 1/32 blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntityRelMove {
    /// Entity id.
    pub entity_id: i32,
    /// Deltas.
    pub dx: i8,
    /// Deltas.
    pub dy: i8,
    /// Deltas.
    pub dz: i8,
}

impl PacketBody for EntityRelMove {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            entity_id: r.read_i32()?,
            dx: r.read_i8()?,
            dy: r.read_i8()?,
            dz: r.read_i8()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.entity_id);
        w.put_i8(self.dx);
        w.put_i8(self.dy);
        w.put_i8(self.dz);
        Ok(())
    }
}

/// `S16PacketEntityLook`: rotation in 1/256 turns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntityLook {
    /// Entity id.
    pub entity_id: i32,
    /// Yaw.
    pub yaw: i8,
    /// Pitch.
    pub pitch: i8,
}

impl PacketBody for EntityLook {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            entity_id: r.read_i32()?,
            yaw: r.read_i8()?,
            pitch: r.read_i8()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.entity_id);
        w.put_i8(self.yaw);
        w.put_i8(self.pitch);
        Ok(())
    }
}

/// `S17PacketEntityLookMove`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntityLookMove {
    /// Entity id.
    pub entity_id: i32,
    /// Deltas.
    pub dx: i8,
    /// Deltas.
    pub dy: i8,
    /// Deltas.
    pub dz: i8,
    /// Yaw.
    pub yaw: i8,
    /// Pitch.
    pub pitch: i8,
}

impl PacketBody for EntityLookMove {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            entity_id: r.read_i32()?,
            dx: r.read_i8()?,
            dy: r.read_i8()?,
            dz: r.read_i8()?,
            yaw: r.read_i8()?,
            pitch: r.read_i8()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.entity_id);
        w.put_i8(self.dx);
        w.put_i8(self.dy);
        w.put_i8(self.dz);
        w.put_i8(self.yaw);
        w.put_i8(self.pitch);
        Ok(())
    }
}

/// `S18PacketEntityTeleport`: absolute position in 1/32 blocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntityTeleport {
    /// Entity id.
    pub entity_id: i32,
    /// Position.
    pub x: i32,
    /// Position.
    pub y: i32,
    /// Position.
    pub z: i32,
    /// Yaw.
    pub yaw: i8,
    /// Pitch.
    pub pitch: i8,
}

impl PacketBody for EntityTeleport {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            entity_id: r.read_i32()?,
            x: r.read_i32()?,
            y: r.read_i32()?,
            z: r.read_i32()?,
            yaw: r.read_i8()?,
            pitch: r.read_i8()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.entity_id);
        w.put_i32(self.x);
        w.put_i32(self.y);
        w.put_i32(self.z);
        w.put_i8(self.yaw);
        w.put_i8(self.pitch);
        Ok(())
    }
}

/// `S19PacketEntityHeadLook`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntityHeadLook {
    /// Entity id.
    pub entity_id: i32,
    /// Head yaw.
    pub head_yaw: i8,
}

impl PacketBody for EntityHeadLook {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            entity_id: r.read_i32()?,
            head_yaw: r.read_i8()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.entity_id);
        w.put_i8(self.head_yaw);
        Ok(())
    }
}

/// `S1CPacketEntityMetadata`.
#[derive(Debug, Clone, PartialEq)]
pub struct EntityMetadata {
    /// Entity id.
    pub entity_id: i32,
    /// The entries sent (all, or the changed ones).
    pub metadata: Vec<WatchedEntry>,
}

impl PacketBody for EntityMetadata {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            entity_id: r.read_i32()?,
            metadata: read_metadata(r)?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.entity_id);
        write_metadata(&self.metadata, w)
    }
}

/// An `AttributeModifier` in `S20`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModifierSnapshot {
    /// UUID most significant bits.
    pub uuid_most: i64,
    /// UUID least significant bits.
    pub uuid_least: i64,
    /// Amount.
    pub amount: f64,
    /// Operation (0 add, 1 multiply base, 2 multiply total).
    pub operation: i8,
}

/// One attribute in `S20`.
#[derive(Debug, Clone, PartialEq)]
pub struct AttributeSnapshot {
    /// `generic.movementSpeed`.
    pub key: String,
    /// Base value.
    pub base: f64,
    /// Modifiers.
    pub modifiers: Vec<ModifierSnapshot>,
}

/// `S20PacketEntityProperties`.
#[derive(Debug, Clone, PartialEq)]
pub struct EntityProperties {
    /// Entity id.
    pub entity_id: i32,
    /// Attributes.
    pub attributes: Vec<AttributeSnapshot>,
}

impl PacketBody for EntityProperties {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        let entity_id = r.read_i32()?;
        let count = r.read_i32()?;
        let mut attributes = Vec::new();
        for _ in 0..count.max(0) {
            let key = r.read_string(64)?;
            let base = r.read_f64()?;
            let n = r.read_i16()?;
            let mut modifiers = Vec::new();
            for _ in 0..n.max(0) {
                modifiers.push(ModifierSnapshot {
                    uuid_most: r.read_i64()?,
                    uuid_least: r.read_i64()?,
                    amount: r.read_f64()?,
                    operation: r.read_i8()?,
                });
            }
            attributes.push(AttributeSnapshot {
                key,
                base,
                modifiers,
            });
        }
        Ok(Self {
            entity_id,
            attributes,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.entity_id);
        w.put_i32(self.attributes.len() as i32);
        for a in &self.attributes {
            w.put_string(&a.key)?;
            w.put_f64(a.base);
            w.put_i16(a.modifiers.len() as i16);
            for m in &a.modifiers {
                w.put_i64(m.uuid_most);
                w.put_i64(m.uuid_least);
                w.put_f64(m.amount);
                w.put_i8(m.operation);
            }
        }
        Ok(())
    }
}

/// `S1FPacketSetExperience`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SetExperience {
    /// Progress through the current level (`0..1`).
    pub bar: f32,
    /// Level (written first of the two shorts).
    pub level: i16,
    /// Total experience.
    pub total: i16,
}

impl PacketBody for SetExperience {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            bar: r.read_f32()?,
            level: r.read_i16()?,
            total: r.read_i16()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_f32_bits(self.bar);
        w.put_i16(self.level);
        w.put_i16(self.total);
        Ok(())
    }
}

/// `S08PacketPlayerPosLook`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerPosLook {
    /// Feet x.
    pub x: f64,
    /// **Eye** y: the server sends `posY + yOffset` (`+ (double) 1.62F`).
    pub y: f64,
    /// Feet z.
    pub z: f64,
    /// Yaw.
    pub yaw: f32,
    /// Pitch.
    pub pitch: f32,
    /// On ground.
    pub on_ground: bool,
}

impl PacketBody for PlayerPosLook {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            x: r.read_f64()?,
            y: r.read_f64()?,
            z: r.read_f64()?,
            yaw: r.read_f32()?,
            pitch: r.read_f32()?,
            on_ground: r.read_bool()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_f64_bits(self.x);
        w.put_f64_bits(self.y);
        w.put_f64_bits(self.z);
        w.put_f32_bits(self.yaw);
        w.put_f32_bits(self.pitch);
        w.put_u8(u8::from(self.on_ground));
        Ok(())
    }
}

/// `S21PacketChunkData`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkData {
    /// Chunk x.
    pub x: i32,
    /// Chunk z.
    pub z: i32,
    /// Ground-up continuous (biomes included; empty mask = unload).
    pub ground_up_continuous: bool,
    /// Sections included.
    pub primary_bit_mask: u16,
    /// Included sections with an `Add` array.
    pub add_bit_mask: u16,
    /// zlib-compressed payload (see [`crate::chunk`]).
    pub compressed: Bytes,
}

impl ChunkData {
    /// Builds the packet from an extracted payload, compressing it.
    pub fn from_extracted(
        x: i32,
        z: i32,
        ground_up_continuous: bool,
        extracted: &ExtractedChunk,
    ) -> Result<Self, ProtocolError> {
        Ok(Self {
            x,
            z,
            ground_up_continuous,
            primary_bit_mask: extracted.primary_bit_mask,
            add_bit_mask: extracted.add_bit_mask,
            compressed: chunk::compress(&extracted.data)?,
        })
    }

    /// The vanilla client unload signal: continuous, no sections, no data
    /// besides biomes.
    pub fn unload(x: i32, z: i32) -> Result<Self, ProtocolError> {
        let empty = chunk::extract_chunk(
            &[None; chunk::SECTIONS],
            true,
            Some(&[0; chunk::BIOMES_LEN]),
        );
        Self::from_extracted(x, z, true, &empty)
    }

    /// Inflates the payload into the buffer size the vanilla client uses.
    pub fn inflate(&self) -> Result<Vec<u8>, ProtocolError> {
        chunk::inflate(
            &self.compressed,
            chunk::s21_inflate_len(self.primary_bit_mask, self.ground_up_continuous),
        )
    }
}

impl PacketBody for ChunkData {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        let x = r.read_i32()?;
        let z = r.read_i32()?;
        let ground_up_continuous = r.read_bool()?;
        let primary_bit_mask = r.read_u16()?;
        let add_bit_mask = r.read_u16()?;
        let len = r.read_i32()?;
        Ok(Self {
            x,
            z,
            ground_up_continuous,
            primary_bit_mask,
            add_bit_mask,
            compressed: r.read_bytes_signed(len)?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.x);
        w.put_i32(self.z);
        w.put_u8(u8::from(self.ground_up_continuous));
        w.put_u16(self.primary_bit_mask);
        w.put_u16(self.add_bit_mask);
        w.put_i32(self.compressed.len() as i32);
        w.put_slice(&self.compressed);
        Ok(())
    }
}

/// Per-chunk header of `S26PacketMapChunkBulk`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BulkChunkMeta {
    /// Chunk x.
    pub x: i32,
    /// Chunk z.
    pub z: i32,
    /// Sections included.
    pub primary_bit_mask: u16,
    /// Included sections with an `Add` array.
    pub add_bit_mask: u16,
}

/// `S26PacketMapChunkBulk`: several full (ground-up) chunks in one zlib stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapChunkBulk {
    /// Sky light arrays present (`!hasNoSky` of the first chunk's world).
    pub sky_light: bool,
    /// zlib stream of all chunk payloads concatenated in `chunks` order.
    pub compressed: Bytes,
    /// Chunk headers.
    pub chunks: Vec<BulkChunkMeta>,
}

/// `S26PacketMapChunkBulk.func_149258_c()`: chunks per bulk packet.
pub const MAX_BULK_CHUNKS: usize = 5;

impl MapChunkBulk {
    /// Builds the packet from full-chunk payloads (`extract_chunk` with
    /// biomes), concatenating and compressing them.
    pub fn from_extracted<'a>(
        sky_light: bool,
        chunks: impl IntoIterator<Item = (i32, i32, &'a ExtractedChunk)>,
    ) -> Result<Self, ProtocolError> {
        let chunks: Vec<_> = chunks.into_iter().collect();
        let mut data = Vec::with_capacity(chunks.iter().map(|(_, _, e)| e.data.len()).sum());
        let mut metas = Vec::with_capacity(chunks.len());
        for (x, z, e) in chunks {
            data.extend_from_slice(&e.data);
            metas.push(BulkChunkMeta {
                x,
                z,
                primary_bit_mask: e.primary_bit_mask,
                add_bit_mask: e.add_bit_mask,
            });
        }
        Ok(Self {
            sky_light,
            compressed: chunk::compress(&data)?,
            chunks: metas,
        })
    }

    /// Inflates and splits the payload per chunk exactly as the vanilla client does.
    ///
    /// The client sizes its buffer as `196864 * count`; packets with more
    /// than [`MAX_BULK_CHUNKS`] chunks (never sent by vanilla servers) are
    /// rejected so a hostile count cannot force a multi-gigabyte allocation.
    pub fn inflate(&self) -> Result<Vec<Vec<u8>>, ProtocolError> {
        if self.chunks.len() > MAX_BULK_CHUNKS {
            return Err(ProtocolError::LengthOverflow {
                what: "chunk bulk",
                len: self.chunks.len(),
                max: MAX_BULK_CHUNKS,
            });
        }
        let all = chunk::inflate(&self.compressed, MAX_CHUNK_PAYLOAD * self.chunks.len())?;
        let mut offset = 0;
        let mut out = Vec::with_capacity(self.chunks.len());
        for m in &self.chunks {
            let len = chunk::s26_chunk_len(m.primary_bit_mask, m.add_bit_mask, self.sky_light);
            let end = offset + len;
            let slice = all.get(offset..end).ok_or(ProtocolError::Underflow {
                needed: end,
                remaining: all.len(),
            })?;
            out.push(slice.to_vec());
            offset = end;
        }
        Ok(out)
    }
}

impl PacketBody for MapChunkBulk {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        let count = r.read_i16()?;
        let len = r.read_i32()?;
        let sky_light = r.read_bool()?;
        if count < 0 {
            return Err(ProtocolError::NegativeLength(i32::from(count)));
        }
        let compressed = r.read_bytes_signed(len)?;
        let mut chunks = Vec::with_capacity(count as usize);
        for _ in 0..count {
            chunks.push(BulkChunkMeta {
                x: r.read_i32()?,
                z: r.read_i32()?,
                primary_bit_mask: r.read_u16()?,
                add_bit_mask: r.read_u16()?,
            });
        }
        Ok(Self {
            sky_light,
            compressed,
            chunks,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i16(crate::buffer::short_len(
            "chunk bulk count",
            self.chunks.len(),
        )?);
        w.put_i32(self.compressed.len() as i32);
        w.put_u8(u8::from(self.sky_light));
        w.put_slice(&self.compressed);
        for m in &self.chunks {
            w.put_i32(m.x);
            w.put_i32(m.z);
            w.put_u16(m.primary_bit_mask);
            w.put_u16(m.add_bit_mask);
        }
        Ok(())
    }
}

/// `S38PacketPlayerListItem`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerListItem {
    /// Display name (`String(16)`).
    pub name: String,
    /// `true` adds/updates, `false` removes.
    pub online: bool,
    /// Latency in ms.
    pub ping: i16,
}

impl PacketBody for PlayerListItem {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            name: r.read_string(16)?,
            online: r.read_bool()?,
            ping: r.read_i16()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_string(&self.name)?;
        w.put_u8(u8::from(self.online));
        w.put_i16(self.ping);
        Ok(())
    }
}

/// `S3FPacketCustomPayload`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomPayload {
    /// Channel (`String(20)`).
    pub channel: String,
    /// Payload.
    pub data: Bytes,
}

/// Largest clientbound plugin payload this codec writes.
///
/// Vanilla's constructor allows up to `1048575` bytes but writes the length
/// with `writeShort`, so anything above `65535` desynchronises the client's
/// `readUnsignedShort`; such payloads are rejected here instead.
pub const MAX_CLIENTBOUND_PAYLOAD: usize = 65535;

impl PacketBody for CustomPayload {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        let channel = r.read_string(20)?;
        let len = r.read_u16()?;
        Ok(Self {
            channel,
            data: r.read_bytes(usize::from(len))?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        if self.data.len() > MAX_CLIENTBOUND_PAYLOAD {
            return Err(ProtocolError::PayloadTooLarge {
                limit: "65535 bytes",
            });
        }
        w.put_string(&self.channel)?;
        w.put_u16(self.data.len() as u16);
        w.put_slice(&self.data);
        Ok(())
    }
}

/// `S40PacketDisconnect`.
#[derive(Debug, Clone, PartialEq)]
pub struct Disconnect {
    /// Kick reason.
    pub reason: ChatComponent,
}

impl PacketBody for Disconnect {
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

/// A motion component as `S0E`/`S12` send it: clamped to `±3.9`, then
/// `(int) (v * 8000)` written as a short.
#[must_use]
pub fn wire_velocity(v: f64) -> i16 {
    // NaN stays NaN (Java's comparisons are false) and becomes 0.
    let v = v.clamp(-3.9, 3.9);
    (v * 8000.0) as i32 as i16
}

/// `S0DPacketCollectItem`: an entity picked another up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CollectItem {
    /// The collected entity.
    pub collected_id: i32,
    /// The collector.
    pub collector_id: i32,
}

impl PacketBody for CollectItem {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            collected_id: r.read_i32()?,
            collector_id: r.read_i32()?,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.collected_id);
        w.put_i32(self.collector_id);
        Ok(())
    }
}

/// `S0EPacketSpawnObject`: a non-living entity (`type` 2 = item).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpawnObject {
    /// Entity id (VarInt).
    pub entity_id: i32,
    /// Object type.
    pub kind: i8,
    /// `floor(x * 32)`.
    pub x: i32,
    /// `floor(y * 32)`.
    pub y: i32,
    /// `floor(z * 32)`.
    pub z: i32,
    /// `floor(pitch * 256 / 360)`.
    pub pitch: i8,
    /// `floor(yaw * 256 / 360)`.
    pub yaw: i8,
    /// Type-specific data; the motion follows when it is positive.
    pub data: i32,
    /// Motion in 1/8000 blocks per tick (sent when `data > 0`).
    pub velocity: (i16, i16, i16),
}

impl SpawnObject {
    /// `new S0EPacketSpawnObject(entity, type, data)`.
    #[must_use]
    pub fn new(
        entity_id: i32,
        kind: i8,
        data: i32,
        pos: [f64; 3],
        yaw: f32,
        pitch: f32,
        motion: [f64; 3],
    ) -> Self {
        let velocity = if data > 0 {
            (
                wire_velocity(motion[0]),
                wire_velocity(motion[1]),
                wire_velocity(motion[2]),
            )
        } else {
            (0, 0, 0)
        };
        Self {
            entity_id,
            kind,
            x: mc_core::math::floor_double(pos[0] * 32.0),
            y: mc_core::math::floor_double(pos[1] * 32.0),
            z: mc_core::math::floor_double(pos[2] * 32.0),
            pitch: mc_core::math::floor_float(pitch * 256.0 / 360.0) as i8,
            yaw: mc_core::math::floor_float(yaw * 256.0 / 360.0) as i8,
            data,
            velocity,
        }
    }
}

impl PacketBody for SpawnObject {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        let entity_id = r.read_var_int()?;
        let kind = r.read_i8()?;
        let (x, y, z) = (r.read_i32()?, r.read_i32()?, r.read_i32()?);
        let pitch = r.read_i8()?;
        let yaw = r.read_i8()?;
        let data = r.read_i32()?;
        let velocity = if data > 0 {
            (r.read_i16()?, r.read_i16()?, r.read_i16()?)
        } else {
            (0, 0, 0)
        };
        Ok(Self {
            entity_id,
            kind,
            x,
            y,
            z,
            pitch,
            yaw,
            data,
            velocity,
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_var_int(self.entity_id);
        w.put_i8(self.kind);
        w.put_i32(self.x);
        w.put_i32(self.y);
        w.put_i32(self.z);
        w.put_i8(self.pitch);
        w.put_i8(self.yaw);
        w.put_i32(self.data);
        if self.data > 0 {
            w.put_i16(self.velocity.0);
            w.put_i16(self.velocity.1);
            w.put_i16(self.velocity.2);
        }
        Ok(())
    }
}

/// `S12PacketEntityVelocity`: motion in 1/8000 blocks per tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntityVelocity {
    /// Entity id.
    pub entity_id: i32,
    /// Motion.
    pub velocity: (i16, i16, i16),
}

impl EntityVelocity {
    /// `new S12PacketEntityVelocity(id, x, y, z)`.
    #[must_use]
    pub fn new(entity_id: i32, motion: [f64; 3]) -> Self {
        Self {
            entity_id,
            velocity: (
                wire_velocity(motion[0]),
                wire_velocity(motion[1]),
                wire_velocity(motion[2]),
            ),
        }
    }
}

impl PacketBody for EntityVelocity {
    fn decode(r: &mut PacketReader) -> Result<Self, ProtocolError> {
        Ok(Self {
            entity_id: r.read_i32()?,
            velocity: (r.read_i16()?, r.read_i16()?, r.read_i16()?),
        })
    }

    fn encode(&self, w: &mut BytesMut) -> Result<(), ProtocolError> {
        w.put_i32(self.entity_id);
        w.put_i16(self.velocity.0);
        w.put_i16(self.velocity.1);
        w.put_i16(self.velocity.2);
        Ok(())
    }
}
