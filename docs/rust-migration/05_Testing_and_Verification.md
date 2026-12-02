---
tags: [testing, verification, golden-tests, parity, rust-migration]
status: ready
layer: qa
module: workspace
---

# 05 — Testing and Verification

Linked from [[00_Index]].

---

## 1. Current Test Setup & Parity Strategy

The original MCP v9.08 workspace (`c:\Users\User\Desktop\1710`) has **no automated unit tests** (`src/minecraft` is pure decompiled game code). Therefore, **1-to-1 parity** in Rust must be proven via:
1. **Unit Golden Tests** in every crate (`mc-core`, `mc-protocol`, `mc-storage`, `mc-network`, `mc-world`, `mc-mod-api`, `mc-server`) verifying exact bytes, hashes, PRNG sequences, and edge cases.
2. **Differential Save Verification**: loading and re-saving real Minecraft `1.7.10` Anvil world folders (`level.dat`, `r.0.0.mca`, `playerdata/*.dat`) and asserting round-trip NBT/sector integrity.
3. **Vanilla Client E2E Verification**: connecting an unmodified vanilla **Minecraft 1.7.10** client (`protocol = 5`) to `cargo run -p mc-server` in both `online-mode=false` and `online-mode=true`, checking server list ping (`0xFE` + Status JSON), chunk streaming (`S26`), movement, digging, chest/crafting/furnace transactions, chat, and commands.

---

## 2. Golden Test Cases (Exact Input -> Expected Output)

### 2.1 `mc-core` Golden Tests

| Case | Input | Expected Output |
| :--- | :--- | :--- |
| **Mojang SHA-1 Positive** | `sha1(b"Notch")` | `"4ed1f46bbe04bc756bcb17c0c7ce3e4632f06a48"` |
| **Mojang SHA-1 Negative** | `sha1(b"jeb_")` | `"-7c9d5b0044c130109a5d7b5fb5c317c02b4e28c1"` |
| **Offline UUID v3** | `offline_uuid("Steve")` (`MD5("OfflinePlayer:Steve")`) | `"5627dd98-e6be-3c21-b8a8-e92344183641"` |
| **JavaRandom LCG** | `JavaRandom::new(12345)` -> `5 × next_int(100)` | `[51, 80, 41, 28, 55]` |
| **MathHelper::floor_double** | `-0.1_f64`, `-1.0_f64`, `1.9_f64` | `-1`, `-1`, `1` |
| **MathHelper::bucketInt** | `(-1, 16)`, `(-16, 16)`, `(-17, 16)`, `(16, 16)` | `-1`, `-1`, `-2`, `1` |
| **ChunkCoordIntPair::chunkXZ2Int** | `(-1, -1)` | `0xFFFFFFFF_FFFFFFFF_u64 as i64` (`-1`) |
| **NBTSizeTracker quirk** | `cap = 2_097_152`, `add_space_read(16_777_216)` vs `add_space_read(16_777_224)` | `Ok(())` (`16777216 / 8 == 2097152`), `Err(...)` (`2097153 > 2097152`) |
| **SNBT (`JsonToNBT`)** | `"{id:\"minecraft:stone\",Count:1b,Damage:0s,Arr:[1,2,3]}"` | Compound with `String("id")`, `Byte("Count", 1)`, `Short("Damage", 0)`, `IntArray("Arr", [1,2,3])` |

### 2.2 `mc-protocol` Golden Tests

| Case | Input | Expected Output |
| :--- | :--- | :--- |
| **VarInt Encoding** | `0`, `127`, `128`, `25565`, `2097151`, `-1` | `[0x00]`, `[0x7F]`, `[0x80, 0x01]`, `[0xDD, 0xC7, 0x01]`, `[0xFF, 0xFF, 0x7F]`, `[0xFF, 0xFF, 0xFF, 0xFF, 0x0F]` |
| **Frame Splitter 21-bit limit** | Frame prefix `[0x80, 0x80, 0x80, 0x01]` | `Err(CorruptedFrame("length wider than 21-bit"))` |
| **String byte-vs-char cap** | `readStringFromBuffer(16)` on `VarInt(65)` bytes | `Err` (`65 > 16 * 4`) |
| **C00Handshake Round-Trip** | `proto=5, ip="localhost", port=25565, state=2` | `[0x10, 0x00, 0x05, 0x09, b"localhost", 0x63, 0xDD, 0x02]` |
| **S08 Eye-Height Y** | `setPlayerLocation(0.5, 64.0, 0.5, 90.0, 0.0)` | Wire `S08.y == 65.62000000476837` (`64.0 + 1.6200000047683716`) |
| **S03 Frozen Daylight** | `totalTime=1000, worldTime=6000, doDaylightCycle=false` | Wire `S03.worldTime == -6000` (and `-1` if `worldTime == 0`) |
| **S22 MultiBlockChange Record** | `local=(3, 64, 5), blockId=1 (stone), meta=0` | `u32 = 0x3540_0010` (`(3<<28)\|(5<<24)\|(64<<16)\|(1<<4)\|0`) |
| **DataWatcher Encoding** | `[(type=0, id=0, val=0x02i8), (type=3, id=6, val=20.0f32)]` | `[0x00, 0x02, 0x66, 0x41, 0xA0, 0x00, 0x00, 0x7F]` |
| **AES/CFB8 Stream** | `key = [0x01; 16]`, `iv = key`, encrypt `[0x05, 0x00, 0x01, 0x02, 0x03]` in 2 chunks `[2 bytes]` + `[3 bytes]` | Identical ciphertext to single 5-byte call, decrypts back 1-to-1 |
| **Legacy Ping `<1.3`** | `0xFE` | `0xFF`, `len: i16`, UTF-16BE `"<motd>§<online>§<max>"` |
| **Legacy Ping `1.4-1.5`** | `0xFE 0x01` | `0xFF`, `len: i16`, UTF-16BE `"§1\0127\01.7.10\0<motd>\0<online>\0<max>"` |

### 2.3 `mc-storage` Golden Tests

| Case | Input | Expected Output |
| :--- | :--- | :--- |
| **NibbleArray Indexing** | `set(0, 0xA)`, `set(1, 0x5)` | `data[0] == 0x5A` (even index = low nibble, odd index = high nibble) |
| **Section Block Index** | `(x=1, y=2, z=3)` | `(2 << 8) \| (3 << 4) \| 1 == 561` |
| **Region Sector Index** | `chunkX = -1, chunkZ = -1` | Region file `r.-1.-1.mca`, header index `(31) + (31 * 32) == 1023` |
| **Region Oversize Guard** | Compressed chunk requiring `256` sectors (`>= 1,044,480` bytes) | Write aborted without corrupting header |
| **Anvil Read-Through** | `saveChunk(cx, cz)` queued in `AnvilChunkLoader` followed immediately by `loadChunk(cx, cz)` | Returns newly queued NBT before background flush completes |

### 2.4 `mc-world`, `mc-mod-api`, `mc-server` Golden Tests

| Case | Input | Expected Output |
| :--- | :--- | :--- |
| **Bootstrap IDs** | `Bootstrap::register()` | `air=0, stone=1, ..., double_plant=175`; `iron_shovel=256, ..., record_wait=2267`; `blockRegistry.get("stone") == 1` |
| **GenLayer Determinism** | `seed = 123456789`, `WorldType::DEFAULT`, `getInts(0, 0, 16, 16)` | Exact byte-for-byte match against Java `GenLayer.initializeAllBiomeGenerators` output |
| **PlayerManager Spiral** | `view_distance = 4`, player at `(0, 0)` | `loadedChunks` contains `81` chunks ordered radially outward from `(0, 0)` |
| **PlayerManager Batching** | `64` changed blocks in 1 chunk vs `63` changed blocks | `63` -> `S22PacketMultiBlockChange`; `64` -> `S21PacketChunkData` |
| **NetHandlerPlayServer Reach** | `C07` digging block at distance `6.1` blocks from `(posX, posY+1.5, posZ)` | Rejected (`distSq > 36.0`), block unchanged |
| **NetHandlerPlayServer Fly Kick** | Survival player hovering `81` ticks with `allow-flight=false` | Kicked with `"Flying is not enabled on this server"` |
| **Mod Registry & Event Hook** | Mod registers `"testmod:ruby_ore"` + cancels `BlockBreakEvent` | Assigned numeric ID `>= 176`; cancelled break sends `S23PacketBlockChange` restoring original block |
