---
tags: [data-models, storage, nbt, anvil, schemas, rust-migration]
status: ready
layer: data
module: mc-storage
---

# 02 — Data Models and Storage

Linked from [[00_Index]]. Related: [[04_Modules/Core_and_NBT]], [[04_Modules/Storage_and_Anvil]].

---

## 1. NBT Binary & JSON Format (`net/minecraft/nbt/*`)

Every NBT stream begins with a root named tag (`tag_type: u8`, `name: modified_utf8_string` where root writes `0x0000` `""` in `CompressedStreamTools.writeTag`), followed by payload.

| Type ID | Name | Payload Layout (Big-Endian) |
| :---: | :--- | :--- |
| `0` | `TAG_End` | 0 bytes (no name; terminates `TAG_Compound`) |
| `1` | `TAG_Byte` | `i8` (1 byte) |
| `2` | `TAG_Short` | `i16` (2 bytes) |
| `3` | `TAG_Int` | `i32` (4 bytes) |
| `4` | `TAG_Long` | `i64` (8 bytes) |
| `5` | `TAG_Float` | `f32` (4 bytes, IEEE 754) |
| `6` | `TAG_Double` | `f64` (8 bytes, IEEE 754) |
| `7` | `TAG_Byte_Array` | `len: i32` + `[u8; len]` |
| `8` | `TAG_String` | `len: u16` + UTF-8 bytes (Java Modified UTF-8 `DataInput.readUTF`/`writeUTF`) |
| `9` | `TAG_List` | `elem_type: u8`, `len: i32`, `len` un-named payloads of `elem_type` |
| `10` | `TAG_Compound` | Repeated `(tag_type: u8, name: String, payload)` until `tag_type == 0` |
| `11` | `TAG_Int_Array` | `len: i32` + `[i32; len]` |

### NBT Limits & Safety (`NBTSizeTracker`)
- `NBTSizeTracker::add_space_read(bits)`: adds `bits / 8` to running byte counter; panics/errors if `space_read > space_allocated`.
- Network NBT reads (`PacketBuffer.readNBTTagCompoundFromBuffer`) cap at `2,097,152` (`2 MiB`) via `new NBTSizeTracker(2097152L)`.
- File reads (`CompressedStreamTools.read`) use `NBTSizeTracker::INFINITE`.
- `NBTTagCompound` max nesting depth in `read`: `512` (verified in `NBTTagCompound.read`).

> [!warning] Rust Migration Note
> Java `DataInput.readUTF` / `DataOutput.writeUTF` uses **Modified UTF-8** (NUL encoded as `0xC0 0x80`, supplementary characters as surrogate pairs, `u16` byte length limit `65535`). For standard ASCII/BMP text it matches UTF-8, but use a `cesu8` / `mutf8` helper when reading legacy `.mca` or player `.dat` files containing `§` or NULs so strings never fail UTF-8 validation.

---

## 2. World Directory Layout & Session Lock

```text
<world_name>/
├── session.lock           # 8-byte big-endian i64 epoch millis written on startup
├── level.dat              # GZIP-compressed NBT root { "Data": { ... } }
├── level.dat_old          # Previous level.dat backup
├── region/                # Overworld (dim 0) .mca files
│   └── r.<rx>.<rz>.mca    # 32x32 chunks per file; rx = chunkX >> 5, rz = chunkZ >> 5
├── DIM-1/region/          # Nether (dim -1) .mca files
├── DIM1/region/           # The End (dim 1) .mca files
├── playerdata/
│   └── <uuid>.dat         # GZIP-compressed NBT per player (hyphenated UUID string)
├── data/
│   ├── map_<id>.dat       # GZIP NBT map item data
│   ├── idcounts.dat       # Uncompressed/GZIP NBT storing last map short ID
│   ├── scoreboard.dat     # GZIP NBT ScoreboardSaveData
│   ├── villages.dat       # GZIP NBT VillageCollection (also villages_hell.dat / villages_end.dat)
│   └── Temple.dat / Fortress.dat / Mineshaft.dat / Stronghold.dat / Village.dat
└── stats/
    └── <uuid>.json        # Player statistics & achievements JSON
```

### `session.lock` Invariant (`SaveHandler`)
- On world open: writes `initializationTime: i64` (`System.currentTimeMillis()`) to `session.lock`.
- Before saving chunks or level data: `checkSessionLock()` reads `session.lock`; if `readLong() != initializationTime`, throws `MinecraftException("The save is being accessed from another location, aborting")`.

---

## 3. Anvil Region File Format (`r.<rx>.<rz>.mca`)

Source: `net/minecraft/world/chunk/storage/RegionFile.java`.

- **Sector Size:** `4096` bytes (`0x1000`). File length is always padded to a multiple of `4096`.
- **Header (first 2 sectors = 8192 bytes):**
  - Bytes `0..4096`: **1024 `i32` location entries**, indexed by `(cx & 31) + (cz & 31) * 32`:
    - `offset_sectors = entry >> 8` (unsigned 24-bit sector index, `>= 2`).
    - `sector_count = entry & 0xFF` (max `255` sectors = `1,044,480` bytes per chunk; chunks requiring `>= 256` sectors are silently dropped in `RegionFile.write`!).
    - `entry == 0` means chunk does not exist in region.
  - Bytes `4096..8192`: **1024 `i32` timestamps** (Unix seconds: `MinecraftServer.getCurrentTimeMillis() / 1000L`).
- **Chunk Payload at `offset_sectors * 4096`:**
  - `length: i32` (byte length of `compression_type + compressed_bytes`, must satisfy `0 < length <= 4096 * sector_count`).
  - `compression_type: u8`: `1` = GZIP, `2` = Zlib (`DeflaterOutputStream` — default written by `RegionFile`).
  - `compressed_bytes: [u8; length - 1]`: uncompressed NBT root `{ "Level": { ... } }`.

---

## 4. Chunk NBT Schema (`Level` Compound)

Source: `AnvilChunkLoader.java` (`writeChunkToNBT` / `readChunkFromNBT`) & `ExtendedBlockStorage.java`.

| Field | NBT Type | Description & Invariants |
| :--- | :---: | :--- |
| `V` | `TAG_Byte` | Version `1` |
| `xPos` | `TAG_Int` | Chunk X coordinate |
| `zPos` | `TAG_Int` | Chunk Z coordinate |
| `LastUpdate` | `TAG_Long` | World `TotalTime` when saved |
| `HeightMap` | `TAG_Int_Array` | `[i32; 256]` indexed `z * 16 + x` (highest non-transparent Y + 1) |
| `TerrainPopulated` | `TAG_Byte` (bool) | `1` once `populate()` ran |
| `LightPopulated` | `TAG_Byte` (bool) | `1` once initial skylight/blocklight pass finished |
| `InhabitedTime` | `TAG_Long` | Cumulative ticks players spent in chunk (scales local difficulty) |
| `Biomes` | `TAG_Byte_Array` | `[u8; 256]` indexed `z * 16 + x` (biome IDs `0..255`) |
| `Sections` | `TAG_List(Compound)` | Up to `16` non-empty `16x16x16` sections (`Y = 0..15`) |
| `Entities` | `TAG_List(Compound)` | Saved entities (`writeToNBTOptional`, excludes players) |
| `TileEntities` | `TAG_List(Compound)` | Saved tile entities (`id`, `x`, `y`, `z`, + fields) |
| `TileTicks` | `TAG_List(Compound)` | Optional scheduled block ticks: `{ i: i32 (blockId), x: i32, y: i32, z: i32, t: i32 (delta ticks), p: i32 (priority) }` |

### Chunk Section (`Sections[i]`) & Block Index Ordering
- `Y: TAG_Byte` (`0..15`, representing `y_base = Y << 4`).
- `Blocks: TAG_Byte_Array` (`4096` bytes): lower 8 bits of block ID.
- `Add: TAG_Byte_Array` (`2048` bytes, optional): upper 4 bits of block ID (supports IDs `0..4095`).
- `Data: TAG_Byte_Array` (`2048` bytes): 4-bit block metadata (`0..15`).
- `BlockLight: TAG_Byte_Array` (`2048` bytes): 4-bit block light (`0..15`).
- `SkyLight: TAG_Byte_Array` (`2048` bytes): 4-bit skylight (`0..15`; zero-filled if `hasNoSky` e.g. Nether/End).
- **Index formula inside a `16x16x16` section (`ExtendedBlockStorage`):**
  $$\text{index} = (y \ \& \ 15) \ll 8 \ | \ (z \ \& \ 15) \ll 4 \ | \ (x \ \& \ 15)$$
- **NibbleArray indexing (`NibbleArray.java`):**
  - `byte_index = index >> 1`
  - If `index & 1 == 0`: low nibble (`byte & 0x0F`); if `index & 1 == 1`: high nibble (`(byte >> 4) & 0x0F`).

---

## 5. `level.dat` Schema (`WorldInfo.java`)

Stored under root `"Data"` compound:

| Key | Type | Default / Notes |
| :--- | :---: | :--- |
| `RandomSeed` | `TAG_Long` | World RNG seed |
| `generatorName` | `TAG_String` | `"default"`, `"flat"`, `"largeBiomes"`, `"amplified"`, `"default_1_1"` |
| `generatorVersion` | `TAG_Int` | `1` for `"default"`, `0` for others |
| `generatorOptions` | `TAG_String` | Superflat preset string (or `""`) |
| `GameType` | `TAG_Int` | `0`=Survival, `1`=Creative, `2`=Adventure |
| `MapFeatures` | `TAG_Byte` | `true` default |
| `SpawnX`, `SpawnY`, `SpawnZ` | `TAG_Int` | World spawn point |
| `Time` | `TAG_Long` | Total world age in ticks (`TotalTime`) |
| `DayTime` | `TAG_Long` | Time of day (`0..23999` mod 24000, increments if `doDaylightCycle`) |
| `SizeOnDisk` | `TAG_Long` | Disk size estimate |
| `LastPlayed` | `TAG_Long` | Epoch ms at save |
| `LevelName` | `TAG_String` | Display name |
| `version` | `TAG_Int` | Anvil version `19133` (`0x4ABD`) |
| `rainTime`, `raining` | `TAG_Int`, `TAG_Byte` | Weather countdown & active state |
| `thunderTime`, `thundering` | `TAG_Int`, `TAG_Byte` | Thunder countdown & active state |
| `hardcore` | `TAG_Byte` | `true` = Hardcore |
| `allowCommands` | `TAG_Byte` | Cheats enabled (defaults to `GameType == CREATIVE`) |
| `initialized` | `TAG_Byte` | `false` on first creation until spawn generated |
| `GameRules` | `TAG_Compound` | 9 string rules: `doFireTick` (`true`), `mobGriefing` (`true`), `keepInventory` (`false`), `doMobSpawning` (`true`), `doMobLoot` (`true`), `doTileDrops` (`true`), `commandBlockOutput` (`true`), `naturalRegeneration` (`true`), `doDaylightCycle` (`true`) |
| `Player` | `TAG_Compound` | Optional embedded singleplayer host tag (ignored on dedicated multi-player) |

---

## 6. Entity & Player NBT Schemas

### Common `Entity` Tags (`Entity.writeToNBT`)
- `id`: `TAG_String` (registered in `EntityList`, e.g., `"Zombie"`, `"Creeper"`, `"Item"`; legacy `"Minecart"` with `Type` `0/1/2` remaps to `"MinecartRideable"`/`"MinecartChest"`/`"MinecartFurnace"`).
- `Pos`: `TAG_List(Double)` `[x, y, z]`
- `Motion`: `TAG_List(Double)` `[vx, vy, vz]`
- `Rotation`: `TAG_List(Float)` `[yaw, pitch]`
- `FallDistance`: `TAG_Float`
- `Fire`: `TAG_Short` (remaining fire ticks; `-1` / `-20` when not burning)
- `Air`: `TAG_Short` (default `300`)
- `OnGround`: `TAG_Byte` (`0` or `1`)
- `Dimension`: `TAG_Int`
- `Invulnerable`: `TAG_Byte`
- `PortalCooldown`: `TAG_Int` (`300`)
- `UUIDMost`, `UUIDLeast`: `TAG_Long` (128-bit UUID)
- `Riding`: `TAG_Compound` (nested vehicle entity, recursively hydrated in `AnvilChunkLoader` & `ServerConfigurationManager`)

### `EntityPlayerMP` Additions (`playerdata/<uuid>.dat`)
- `Dimension`: `TAG_Int`
- `playerGameType`: `TAG_Int` (`0`/`1`/`2`)
- `Health` (`TAG_Float`), `HealF` (`TAG_Float`), `AbsorptionAmount` (`TAG_Float`)
- `foodLevel` (`TAG_Int`, default `20`), `foodTickTimer` (`TAG_Int`), `foodSaturationLevel` (`TAG_Float`, default `5.0`), `foodExhaustionLevel` (`TAG_Float`)
- `XpLevel` (`TAG_Int`), `XpP` (`TAG_Float`), `XpTotal` (`TAG_Int`), `Score` (`TAG_Int`)
- `Inventory`: `TAG_List(Compound)` (`Slot: i8`, `id: i16`, `Count: i8`, `Damage: i16`, `tag: Compound`) — hotbar `0..8`, main `9..35`, armor `100..103`
- `EnderItems`: `TAG_List(Compound)` (`Slot: 0..26`)
- `abilities`: `TAG_Compound` (`invulnerable`, `flying`, `mayfly`, `instabuild`, `mayBuild`, `flySpeed: 0.05`, `walkSpeed: 0.1`)
- `SpawnX`, `SpawnY`, `SpawnZ`, `SpawnForced` (`TAG_Byte`) — bed/forced respawn
- `Attributes`: `TAG_List(Compound)` (`Name`, `Base`, `Modifiers`)
- `ActiveEffects`: `TAG_List(Compound)` (`Id: i8`, `Amplifier: i8`, `Duration: i32`, `Ambient: i8`)

---

## 7. Server JSON Persistence Schemas (`mc-storage::user_lists`, `stats_io`)

All `UserList*` files are JSON arrays (`[...]`) with `BanEntry.dateFormat = "yyyy-MM-dd HH:mm:ss Z"`.

- **`ops.json`** (`UserListOpsEntry`):
  `[{ "uuid": "<uuid>", "name": "<name>", "level": 4 }]` (`level` `1..4`, default `op-permission-level=4`)
- **`whitelist.json`** (`UserListWhitelistEntry`):
  `[{ "uuid": "<uuid>", "name": "<name>" }]`
- **`banned-players.json`** (`UserListBansEntry`):
  `[{ "uuid": "<uuid>", "name": "<name>", "created": "...", "source": "...", "expires": "forever" | "<date>", "reason": "..." }]`
- **`banned-ips.json`** (`IPBanEntry`):
  `[{ "ip": "1.2.3.4", "created": "...", "source": "...", "expires": "forever" | "<date>", "reason": "..." }]`
- **`usercache.json`** (`PlayerProfileCache`, max `1000` LRU entries, TTL `1 month`, format `"yyyy-MM-dd HH:mm:ss Z"`):
  `[{ "name": "<name>", "uuid": "<uuid>", "expiresOn": "2026-12-30 14:40:00 +0500" }]`
- **`stats/<uuid>.json`** (`StatisticsFile`):
  `{ "stat.walkOneCm": 1234, "achievement.openInventory": { "value": 1, "progress": ... } }`
