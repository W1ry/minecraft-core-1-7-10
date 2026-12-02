---
tags: [module, mc-storage, anvil, regionfile, persistence, rust-migration]
status: ready
layer: storage
module: mc-storage
---

# Module: `mc-storage` (`Storage_and_Anvil`)

Linked from [[00_Index]]. Related: [[02_Data_Models_and_Storage]], [[04_Modules/Core_and_NBT]], [[04_Modules/World_Simulation_and_Gen]].

---

## 1. Responsibilities & Dependencies

`mc-storage` (**38 Java files** mapped) depends **only on `mc-core`** and owns all persistent disk formats:
- `RegionFile` & `RegionFileCache` (`r.<rx>.<rz>.mca` random-access 4 KiB sector allocator).
- `AnvilChunkLoader` + `ExtendedBlockStorage` + `NibbleArray` + `ThreadedFileIOBase` (async chunk write-behind queue with pending-save read-through cache).
- `SaveHandler` / `AnvilSaveHandler` / `AnvilSaveConverter` (`session.lock`, `level.dat` atomic rotation `level.dat_new -> level.dat -> level.dat_old`, `playerdata/<uuid>.dat`, `data/*.dat`).
- `MapStorage` / `MapData` (`idcounts.dat`, `map_<id>.dat`).
- `UserList*` (`ops.json`, `whitelist.json`, `banned-players.json`, `banned-ips.json`), `PlayerProfileCache` (`usercache.json`), `PreYggdrasilConverter`, and `StatisticsFile` (`stats/<uuid>.json`).

---

## 2. Key Algorithms & Edge Cases

### 2.1 `RegionFile` Sector Allocator (`RegionFile.java`)
- **File Initialization:**
  - If file length `< 4096`: writes `2048` zero `i32`s (`8192` bytes = 2 header sectors).
  - If file length `% 4096 != 0`: pads trailing bytes with `0` up to next `4096` boundary.
  - Builds `sectorFree: Vec<bool>` of size `file_len / 4096`; marks sectors `0` and `1` as `false` (occupied by header).
  - Reads `offsets[1024]`: for any `off != 0`, marks `sector .. sector + count` as `false` (if `sector + count <= total_sectors`).
- **Write Allocation (`write(cx, cz, data, len)`):**
  - `sectors_needed = (len + 5) / 4096 + 1` (5 bytes = 4-byte length + 1-byte compression type).
  - **Hard cap:** if `sectors_needed >= 256` (`>= 1 MiB`), write is **silently aborted** (`return;`).
  - If existing allocation has `old_count == sectors_needed`, overwrites in-place.
  - Otherwise frees old sectors, performs **first-fit contiguous free-sector scan** across `sectorFree`; if none found, appends zeroed `4096`-byte sectors at EOF.
  - Always pads written payload to `4096`-byte sector boundary and updates both `offsets[idx]` and `timestamps[idx] = epoch_secs`.

### 2.2 `RegionFileCache` (`RegionFileCache.java`)
- Keeps an in-memory `HashMap<Path, RegionFile>` cache (`regionsByFilename`).
- **Eviction cap:** if `regionsByFilename.size() >= 256`, clears & closes ALL open `RegionFile` handles (`clearRegionFileReferences()`) before opening a new one!
- Region coordinate mapping: `rx = chunk_x >> 5`, `rz = chunk_z >> 5`; chunk index inside file: `(chunk_x & 31) + (chunk_z & 31) * 32`.

### 2.3 `AnvilChunkLoader`, Data-Oriented Sections & Async Fast NBT (`AnvilChunkLoader.java`)
- **Data-Oriented Chunk Sections (`ExtendedBlockStorage`):**
  Store each of the 16 vertical sections in a chunk as `Option<Box<ChunkSection>>` (lazy allocation: empty air sections allocate **zero heap memory**). Inside `ChunkSection`, store flat, cache-friendly fixed arrays: `blocks_lsb: Box<[u8; 4096]>`, `blocks_msb: Option<Box<[u8; 2048]>>`, `data: Box<[u8; 2048]>`, `block_light: Box<[u8; 2048]>`, `sky_light: Option<Box<[u8; 2048]>>`.
- **Async Region I/O & Fast NBT:**
  Perform `.mca` `RegionFile` reads and writes **asynchronously off the 20 TPS tick thread** (`tokio::task::spawn_blocking` / dedicated storage worker) using fast NBT parsing (`fastnbt` / `simdnbt` or zero-copy reader) and `libdeflater` / `zlib-rs` compression.
- **Write-Behind & Read-Through:**
  1. `saveChunk` snapshots/serializes the chunk and pushes `(ChunkCoordIntPair, ChunkBlob / Bytes)` into the async writer queue (replacing any existing queued entry for the same `(cx, cz)`).
  2. `loadChunk(cx, cz)` **checks pending write-behind entries first** before hitting `RegionFileCache`, preventing stale reads when a chunk is unloaded and immediately reloaded!
- `saveExtraData()` drains `writeNextIO()` synchronously on world shutdown/save-all.
- **Wrong-location self-healing (`checkedReadChunkFromNBT`):** if `xPos != expected_cx || zPos != expected_cz`, logs error and overwrites `xPos`/`zPos` (note: original Java code has a minor bug setting `xPos` on outer compound instead of `Level`, preserve expected behavior cleanly).

### 2.4 Atomic `level.dat` & `playerdata/<uuid>.dat` Rotation
- `SaveHandler.saveWorldInfo`:
  1. Writes `level.dat_new` (GZIP NBT).
  2. Deletes `level.dat_old`, renames `level.dat` -> `level.dat_old`, renames `level.dat_new` -> `level.dat`.
- `SaveHandler.writePlayerData`:
  1. Writes `<uuid>.dat.tmp` (GZIP NBT), deletes `<uuid>.dat`, renames `<uuid>.dat.tmp` -> `<uuid>.dat`.
- `SaveHandler.loadWorldInfo`: tries `level.dat`, falls back to `level.dat_old`.

### 2.5 `UserList` & `PlayerProfileCache` (`UserList.java`, `PlayerProfileCache.java`)
- `UserList.getEntry` lazily purges expired entries (`hasBanExpired()`) on lookup.
- `UserList.getObjectKey` lowercases keys for player/IP lookups where applicable (`LowerStringMap` for player usernames).
- `PlayerProfileCache`: keeps up to `1000` entries in LRU `LinkedList`, TTL `1 month`, format `"yyyy-MM-dd HH:mm:ss Z"`. Note `UserList` and `PlayerProfileCache` gracefully ignore missing files on first startup.

> [!warning] Rust Migration Note
> Keep `mc-storage` **strictly decoupled** from `mc-world`: `AnvilChunkLoader` in Rust should accept/return a pure `ChunkBlob { x: i32, z: i32, height_map: [i32; 256], biomes: [u8; 256], sections: [Option<SectionBlob>; 16], entities: Vec<NbtCompound>, tile_entities: Vec<NbtCompound>, tile_ticks: Vec<TileTickBlob>, inhabited_time: i64, terrain_populated: bool, light_populated: bool }`. `mc-server` / `mc-world` handles converting `ChunkBlob` <-> live `Chunk`, `Entity`, and `TileEntity`.
