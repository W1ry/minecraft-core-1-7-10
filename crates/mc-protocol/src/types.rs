//! Small wire-level value types shared by several packets.

use bytes::{BufMut, BytesMut};
use mc_core::data_watcher::{WatchedEntry, WatchedItem, WatchedValue};
use mc_core::nbt::NbtCompound;

use crate::buffer::{PacketReader, PacketWrite};
use crate::error::ProtocolError;

/// Vanilla `table[b % len]` lookup: Java's `%` keeps the dividend's sign, so
/// a negative byte indexes out of bounds (an exception that drops the client).
fn java_mod_index(value: i32, len: i32, what: &'static str) -> Result<usize, ProtocolError> {
    let index = value % len;
    usize::try_from(index).map_err(|_| ProtocolError::InvalidEnumIndex { what, value: index })
}

/// `WorldSettings.GameType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GameType {
    /// `NOT_SET` (`-1`).
    NotSet,
    /// `SURVIVAL` (`0`).
    Survival,
    /// `CREATIVE` (`1`).
    Creative,
    /// `ADVENTURE` (`2`).
    Adventure,
}

impl GameType {
    /// `getID()`.
    #[must_use]
    pub const fn id(self) -> i32 {
        match self {
            Self::NotSet => -1,
            Self::Survival => 0,
            Self::Creative => 1,
            Self::Adventure => 2,
        }
    }

    /// `getByID(id)`: unknown ids fall back to `SURVIVAL`.
    #[must_use]
    pub const fn from_id(id: i32) -> Self {
        match id {
            -1 => Self::NotSet,
            1 => Self::Creative,
            2 => Self::Adventure,
            _ => Self::Survival,
        }
    }

    /// `getName()` (`""` for `NOT_SET`).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::NotSet => "",
            Self::Survival => "survival",
            Self::Creative => "creative",
            Self::Adventure => "adventure",
        }
    }
}

/// `EnumDifficulty`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Difficulty {
    /// `0`.
    Peaceful,
    /// `1`.
    Easy,
    /// `2`.
    Normal,
    /// `3`.
    Hard,
}

impl Difficulty {
    const BY_ID: [Self; 4] = [Self::Peaceful, Self::Easy, Self::Normal, Self::Hard];

    /// `getDifficultyId()`.
    #[must_use]
    pub const fn id(self) -> i32 {
        self as i32
    }

    /// `getDifficultyEnum(id)`: `difficultyEnums[id % 4]` (negative ids fail).
    pub fn from_id(id: i32) -> Result<Self, ProtocolError> {
        Ok(Self::BY_ID[java_mod_index(id, 4, "difficulty")?])
    }

    /// Translation key (`options.difficulty.*`).
    #[must_use]
    pub const fn translation_key(self) -> &'static str {
        match self {
            Self::Peaceful => "options.difficulty.peaceful",
            Self::Easy => "options.difficulty.easy",
            Self::Normal => "options.difficulty.normal",
            Self::Hard => "options.difficulty.hard",
        }
    }
}

/// `EntityPlayer.EnumChatVisibility`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChatVisibility {
    /// `FULL` (`0`).
    Full,
    /// `SYSTEM` (`1`): commands only.
    System,
    /// `HIDDEN` (`2`).
    Hidden,
}

impl ChatVisibility {
    const BY_ID: [Self; 3] = [Self::Full, Self::System, Self::Hidden];

    /// `getChatVisibility()`.
    #[must_use]
    pub const fn id(self) -> i32 {
        self as i32
    }

    /// `getEnumChatVisibility(id)`: `table[id % 3]` (negative ids fail).
    pub fn from_id(id: i32) -> Result<Self, ProtocolError> {
        Ok(Self::BY_ID[java_mod_index(id, 3, "chat visibility")?])
    }
}

/// `C02PacketUseEntity.Action`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UseEntityAction {
    /// `INTERACT` (`0`).
    Interact,
    /// `ATTACK` (`1`).
    Attack,
}

impl UseEntityAction {
    const BY_ID: [Self; 2] = [Self::Interact, Self::Attack];

    /// Wire id.
    #[must_use]
    pub const fn id(self) -> i32 {
        self as i32
    }

    /// `ACTIONS[b % 2]` (negative odd bytes fail).
    pub fn from_id(id: i32) -> Result<Self, ProtocolError> {
        Ok(Self::BY_ID[java_mod_index(id, 2, "use-entity action")?])
    }
}

/// `C16PacketClientStatus.EnumState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClientStatusAction {
    /// `PERFORM_RESPAWN` (`0`).
    PerformRespawn,
    /// `REQUEST_STATS` (`1`).
    RequestStats,
    /// `OPEN_INVENTORY_ACHIEVEMENT` (`2`).
    OpenInventoryAchievement,
}

impl ClientStatusAction {
    const BY_ID: [Self; 3] = [
        Self::PerformRespawn,
        Self::RequestStats,
        Self::OpenInventoryAchievement,
    ];

    /// Wire id.
    #[must_use]
    pub const fn id(self) -> i32 {
        self as i32
    }

    /// `BY_ID[b % 3]` (negative bytes not divisible by 3 fail).
    pub fn from_id(id: i32) -> Result<Self, ProtocolError> {
        Ok(Self::BY_ID[java_mod_index(id, 3, "client status")?])
    }
}

/// `WorldType.worldTypes` names in id order (`null` slots skipped).
pub const WORLD_TYPE_NAMES: [&str; 5] =
    ["default", "flat", "largeBiomes", "amplified", "default_1_1"];

/// `WorldType.parseWorldType(name)` falling back to `DEFAULT` as
/// `S01PacketJoinGame` does: case-insensitive match, canonical spelling.
#[must_use]
pub fn canonical_world_type(name: &str) -> &'static str {
    WORLD_TYPE_NAMES
        .iter()
        .find(|t| t.eq_ignore_ascii_case(name))
        .copied()
        .unwrap_or("default")
}

/// An `ItemStack` as it appears on the wire (`readItemStackFromBuffer`).
///
/// The protocol layer keeps raw ids; resolving the item and deciding whether
/// the tag is sent (`isDamageable() || getShareTag()`) belongs to the item
/// registry in `mc-world`, which builds this value with `tag` already filtered.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemStackWire {
    /// Item id (`>= 0`; a negative id on the wire means "no stack").
    pub item_id: i16,
    /// `stackSize` (a signed byte on the wire).
    pub count: i8,
    /// `getMetadata()` / damage.
    pub damage: i16,
    /// `stackTagCompound` as sent.
    pub tag: Option<NbtCompound>,
}

impl ItemStackWire {
    /// `readItemStackFromBuffer()`: `None` when the id is negative.
    pub fn read(r: &mut PacketReader) -> Result<Option<Self>, ProtocolError> {
        let item_id = r.read_i16()?;
        if item_id < 0 {
            return Ok(None);
        }
        let count = r.read_i8()?;
        let damage = r.read_i16()?;
        let tag = r.read_nbt()?;
        Ok(Some(Self {
            item_id,
            count,
            damage,
            tag,
        }))
    }

    /// `writeItemStackToBuffer(stack)`: `-1` for `None`.
    pub fn write(stack: Option<&Self>, w: &mut BytesMut) -> Result<(), ProtocolError> {
        match stack {
            None => w.put_i16(-1),
            Some(s) => {
                w.put_i16(s.item_id);
                w.put_i8(s.count);
                w.put_i16(s.damage);
                w.put_nbt(s.tag.as_ref())?;
            }
        }
        Ok(())
    }
}

/// `DataWatcher.writeWatchedListToPacketBuffer` / `func_151509_a`: each
/// entry as `type << 5 | id` plus its value, then `127`.
pub fn write_metadata(entries: &[WatchedEntry], w: &mut BytesMut) -> Result<(), ProtocolError> {
    for e in entries {
        w.put_u8((e.value.type_id() << 5) | (e.id & 31));
        match &e.value {
            WatchedValue::Byte(v) => w.put_i8(*v),
            WatchedValue::Short(v) => w.put_i16(*v),
            WatchedValue::Int(v) => w.put_i32(*v),
            WatchedValue::Float(v) => w.put_f32(*v),
            WatchedValue::String(v) => w.put_string(v)?,
            WatchedValue::Item(item) => {
                let wire = item.as_ref().map(|i| ItemStackWire {
                    item_id: i.id,
                    count: i.count,
                    damage: i.damage,
                    tag: i.tag.clone(),
                });
                ItemStackWire::write(wire.as_ref(), w)?;
            }
            WatchedValue::Coords(x, y, z) => {
                w.put_i32(*x);
                w.put_i32(*y);
                w.put_i32(*z);
            }
        }
    }
    w.put_u8(127);
    Ok(())
}

/// `DataWatcher.readWatchedListFromPacketBuffer`. Vanilla adds a `null`
/// entry for the unused type 7; it is rejected here.
pub fn read_metadata(r: &mut PacketReader) -> Result<Vec<WatchedEntry>, ProtocolError> {
    let mut out = Vec::new();
    loop {
        let header = r.read_u8()?;
        if header == 127 {
            return Ok(out);
        }
        let id = header & 31;
        let value = match header >> 5 {
            0 => WatchedValue::Byte(r.read_i8()?),
            1 => WatchedValue::Short(r.read_i16()?),
            2 => WatchedValue::Int(r.read_i32()?),
            3 => WatchedValue::Float(r.read_f32()?),
            4 => WatchedValue::String(r.read_string(32767)?),
            5 => WatchedValue::Item(ItemStackWire::read(r)?.map(|s| WatchedItem {
                id: s.item_id,
                count: s.count,
                damage: s.damage,
                tag: s.tag,
            })),
            6 => WatchedValue::Coords(r.read_i32()?, r.read_i32()?, r.read_i32()?),
            t => {
                return Err(ProtocolError::InvalidEnumIndex {
                    what: "DataWatcher type",
                    value: i32::from(t),
                });
            }
        };
        out.push(WatchedEntry { id, value });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;

    #[test]
    fn java_remainder_lookups() {
        assert_eq!(
            UseEntityAction::from_id(1).unwrap(),
            UseEntityAction::Attack
        );
        assert_eq!(
            UseEntityAction::from_id(3).unwrap(),
            UseEntityAction::Attack
        );
        assert_eq!(
            UseEntityAction::from_id(-2).unwrap(),
            UseEntityAction::Interact
        );
        assert!(UseEntityAction::from_id(-1).is_err());
        assert_eq!(
            ClientStatusAction::from_id(-3).unwrap(),
            ClientStatusAction::PerformRespawn
        );
        assert!(ClientStatusAction::from_id(-4).is_err());
        assert_eq!(Difficulty::from_id(7).unwrap(), Difficulty::Hard);
        assert_eq!(ChatVisibility::from_id(5).unwrap(), ChatVisibility::Hidden);
    }

    #[test]
    fn game_type_fallback() {
        assert_eq!(GameType::from_id(9), GameType::Survival);
        assert_eq!(GameType::from_id(-1), GameType::NotSet);
        assert_eq!(GameType::Adventure.id(), 2);
    }

    #[test]
    fn world_type_parse() {
        assert_eq!(canonical_world_type("FLAT"), "flat");
        assert_eq!(canonical_world_type("largebiomes"), "largeBiomes");
        assert_eq!(canonical_world_type("customized"), "default");
    }

    #[test]
    fn item_stack_round_trip() {
        let mut tag = NbtCompound::new();
        tag.insert("RepairCost", mc_core::nbt::Tag::Int(2));
        let stack = ItemStackWire {
            item_id: 276,
            count: 1,
            damage: 12,
            tag: Some(tag),
        };
        let mut w = BytesMut::new();
        ItemStackWire::write(Some(&stack), &mut w).unwrap();
        ItemStackWire::write(None, &mut w).unwrap();
        let mut r = PacketReader::new(w.freeze());
        assert_eq!(ItemStackWire::read(&mut r).unwrap(), Some(stack));
        assert_eq!(ItemStackWire::read(&mut r).unwrap(), None);
        assert_eq!(r.remaining(), 0);

        let mut r = PacketReader::new(Bytes::from_static(&[
            0x00, 0x01, 0x40, 0x00, 0x00, 0xFF, 0xFF,
        ]));
        let stone = ItemStackWire::read(&mut r).unwrap().unwrap();
        assert_eq!(
            (stone.item_id, stone.count, stone.damage, stone.tag),
            (1, 64, 0, None)
        );
    }
}
