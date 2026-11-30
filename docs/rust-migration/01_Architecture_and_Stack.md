---
tags: [architecture, stack, concurrency, lifecycle, rust-migration]
status: ready
layer: architecture
module: system
---

# 01 — Architecture and Tech Stack

Linked from [[00_Index]].

---

## 1. Current Java Stack & Recommended Rust Crates

Original source: Minecraft `1.7.10` decompiled with MCP `v9.08` (Java 8 target, manifests in `jars/versions/1.7.10/1.7.10.json` and `jars/libraries/`).

| Original Java Dependency / Mechanism | Role in Original Project | Recommended Rust Crate | Notes for 1-to-1 Parity & Performance |
| :--- | :--- | :--- | :--- |
| `io.netty:netty-all:4.0.10.Final` | Async TCP server, `ByteBuf`, `ReadTimeoutHandler(30)`, channel pipeline | `tokio` (`full`), `bytes` | Zero-alloc I/O: reuse per-connection `BytesMut` read/write buffers; `tokio::time::timeout(Duration::from_secs(30), ...)` |
| `javax.crypto.*` (`AES/CFB8/NoPadding`), `java.security.*` (`RSA` 1024, `SHA-1`) | Packet stream encryption, login verify keypair, Yggdrasil server hash | `rsa`, `aes`, `cfb8`, `sha1`, `rand`, `num-bigint` | **Critical:** `cfb8` 1-byte feedback (NOT `cfb` block mode); `num-bigint::BigInt::from_signed_bytes_be` for Mojang hex hash |
| `java.util.zip` (`GZIP`, `Deflater`, `Inflater`) | NBT compression, `.mca` chunk compression (type `1` GZIP / type `2` zlib), `S21`/`S26` chunk packets | `libdeflater` / `zlib-rs` (+ `flate2` for GZIP) | Use `libdeflater` or `zlib-rs` for high-throughput `S21`/`S26` zlib compression offloaded to `rayon` |
| `net.minecraft.nbt.*` | Binary NBT parsing/serialization for `.mca` chunks & player `.dat` | `fastnbt` / `simdnbt` (or zero-copy reader) + `mc-core::nbt` | Preserve `NBTSizeTracker` (`bits / 8`) & MUTF-8 edge cases on untrusted network inputs |
| `com.google.code.gson:2.2.4` | `ServerStatusResponse`, `IChatComponent` JSON, `UserList*`, `usercache.json`, `stats/*.json` | `serde`, `serde_json` | Watch for lenient Gson quirks (legacy string chat vs JSON object) |
| `com.google.guava:15.0` & `net.sf.trove4j:3.0.3` | Collections, `BiMap`, `TIntObjectHashMap`, `ThreadFactoryBuilder`, `Charsets` | `rustc-hash` (`FxHashMap`), `ahash` (`AHashMap`), `indexmap`, `bimap` | Replace `SipHash` `HashMap` with `FxHashMap`/`AHashMap` for all integer/coord keys (`ChunkCoordIntPair`, `EntityId`, `BlockId`) |
| OOP Entity Hierarchy & AABB Math | Entities, AI, collision broadphase, `EntityTracker` distance checks | `hecs` / `bevy_ecs` (or SoA), `glam`, `rayon` | SoA/ECS for hot components; `#[derive(Copy, Clone)]` stack math + `glam` SIMD broadphase; `rayon` read-only parallel phases |
| `org.apache.httpcomponents:httpclient:4.3.3` & `com.mojang:authlib:1.5.21` | Mojang `hasJoined` verification, UUID/profile lookup | `reqwest` (`rustls-tls`, `json`) | Async HTTP call offloaded onto Tokio runtime without blocking 20 TPS loop |
| `org.apache.logging.log4j:2.0-beta9` | Structured logging with markers (`NETWORK`, `NETWORK_PACKETS`) | `tracing`, `tracing-subscriber` | Preserve log levels and crash-report file dumping |
| `net.sf.jopt-simple:4.5` & `java.util.Properties` | CLI arguments & `server.properties` | `clap` (derive), custom `.properties` parser | Must support `key=value` escaping/comments like `java.util.Properties` |
| `java.util.Random` | Gameplay RNG, worldgen LCG | Custom `JavaRandom` struct in `mc-core` | **Mandatory:** implement exact 48-bit LCG `(seed * 0x5DEECE66D + 0xB) & ((1 << 48) - 1)`; never use `StdRng` where parity matters |
| `gnu`/`java.util.UUID` | Offline UUID v3 (`MD5("OfflinePlayer:" + name)`), entity UUIDs | `uuid` (`v3`, `v4`, `serde`) | Offline mode uses `Uuid::new_v3` on `"OfflinePlayer:<name>"` |

---

## 2. Concurrency & Runtime Model

Original Java runs two primary runtime domains:
1. **Netty IO Thread Pool (`Netty IO #%d`)**: Accepts TCP sockets, runs `ReadTimeoutHandler(30)`, `PingResponseHandler`, `MessageDeserializer2` (VarInt splitter), `MessageDeserializer`, `MessageSerializer2`, `MessageSerializer`, and optional `NettyEncryptingDecoder`/`Encoder`. Incoming decoded packets with `hasPriority() == true` are processed immediately on the IO thread; all other packets are pushed into `NetworkManager.receivedPacketsQueue` (`ConcurrentLinkedQueue`).
2. **Server Main Thread (`Server thread`)**: Runs `MinecraftServer.run()` at **20 TPS (50 ms/tick)**:
   - Calls `WorldServer.tick()` & `WorldServer.updateEntities()` & `EntityTracker.updateTrackedEntities()` for dimensions `[0 (Overworld), -1 (Nether), 1 (End)]`.
   - Calls `NetworkSystem.networkTick()` — drains up to **1,001** packets (`var2 = 1000; var2 >= 0; --var2`) per connection from `receivedPacketsQueue` synchronously on the server thread, then calls `packetListener.onNetworkTick()` and flushes outbound writes.
   - Calls `ServerConfigurationManager.onTick()` (periodic `S38PacketPlayerListItem` ping updates).
   - Periodically triggers `ThreadedFileIOBase` background disk writes for Anvil `.mca` chunks.
3. **Authenticator Threads (`User Authenticator #%d`)**: Spawned per online-mode login in `NetHandlerLoginServer.processEncryptionResponse` to call Mojang `hasJoinedServer` without stalling the 20 TPS loop.

### Target Rust Hybrid Async/Sync Architecture

```mermaid
sequenceDiagram
    participant Client as Vanilla 1.7.10 Client
    participant Tokio as Tokio IO Task (per conn)
    participant Auth as Tokio Auth Task
    participant Main as Dedicated Server Tick Thread (20 TPS)
    participant Disk as Storage Writer Task

    Client->>Tokio: TCP Bytes (Handshake -> Login)
    Tokio->>Tokio: Decrypt AES-CFB8 + Split VarInt + Decode Packet
    Tokio->>Main: InboundPacket (mpsc channel)
    Main->>Tokio: OutboundFrame (S01EncryptionRequest)
    Client->>Tokio: C01EncryptionResponse
    Tokio->>Tokio: Enable AES-CFB8 on read/write halves
    Tokio->>Auth: Spawn hasJoined(username, serverHash)
    Auth-->>Main: LoginAuthResult(GameProfile)
    Main->>Tokio: S02LoginSuccess -> transition state to PLAY
    loop Every 50ms (20 TPS)
        Main->>Main: Drain up to 1001 packets/conn -> World Tick -> EntityTracker -> PlayerManager
        Main-->>Tokio: Enqueue S* Play packets
        Main-->>Disk: Queue dirty chunks (AnvilChunkLoader)
    end
```

> [!warning] Rust Migration Note
> **Deterministic 20 TPS Core + Safe Off-Tick & Parallel Read-Only Work!**
> - Do **not** scatter `Arc<Mutex<World>>` across Tokio tasks. Tokio owns socket IO (with reusable `BytesMut` buffers), AES-CFB8 encryption, framing, Mojang HTTP auth, and async `.mca` region I/O.
> - **Off-Tick Workers (`rayon` + Tokio):** Keep world generation, `.mca` region I/O, Mojang auth HTTP, and `S21`/`S26` chunk zlib compression (`libdeflater` / `zlib-rs`) **completely off** the 20 TPS main thread.
> - **Parallel Read-Only Phases (`rayon`):** Inside the tick, parallelize read-only `EntityTracker` visibility/delta computation and mob A* pathfinding across immutable world snapshots via `rayon`, then **apply all mutations sequentially in deterministic order** so vanilla redstone and 1.7.10 tick semantics remain 100% identical.

---

## 3. Application Lifecycle (Startup, Tick Pacing, Shutdown)

### Startup Sequence (`MinecraftServer` + `Bootstrap`)
1. **Static Bootstrap (`Bootstrap.register()`)**:
   - Registers all blocks (`Block.registerBlocks()`) in ID order `0..175`.
   - Initializes fire flammability table (`BlockFire`).
   - Registers all items (`Item.registerItems()`) in ID order `256..2267` + `ItemBlock` wrappers.
   - Initializes stats (`StatList`), recipes (`CraftingManager`, `FurnaceRecipes`), and `BlockDispenser` behaviors.
2. **Config & RSA Setup**:
   - Load CLI flags & `server.properties` (`jars/server.properties` defines defaults).
   - Generate 1024-bit RSA `KeyPair` (`CryptManager.generateKeyPair()`).
   - Load JSON user lists (`banned-players.json`, `banned-ips.json`, `ops.json`, `whitelist.json`, `usercache.json`).
   - Load `server-icon.png` (must be strictly `64x64` PNG, encoded as `"data:image/png;base64,<b64>"` in `ServerStatusResponse`).
3. **World Loading (`loadAllWorlds`)**:
   - Create `worldServers[3]` for dimensions `0` (Overworld), `-1` (Nether), `1` (End) — note: `worldServers[1]` is `-1`, `worldServers[2]` is `1`.
   - Acquire `session.lock` (write `i64` current epoch ms).
   - Load `level.dat` (fallback `level.dat_old`) via `SaveHandler`.
   - Spawn-chunk preload (`initialWorldChunkLoad`): loads `(-192..=192)` step `16` around spawn (`25 x 25 = 625` chunks around world spawn `SpawnX, SpawnZ`) in Overworld.
4. **Bind Network**:
   - Bind TCP `NetworkSystem` on `server-ip:server-port` (default `0.0.0.0:25565`) with `IP_TOS = 24` and `TCP_NODELAY = false` (Nagle enabled by default in 1.7.10, though configurable).

### Tick Pacing & Drift Recovery (`MinecraftServer.run()`, lines 391–428)
- Target tick period: **`50 ms`** (`20 TPS`).
- Accumulates `delta_ms = now - last_ms`:
  - If `delta_ms > 2000` and `now - time_of_last_warning >= 15000`: log `"Can't keep up! ..."` and clamp `delta_ms = 2000`.
  - If `delta_ms < 0`: log `"Time ran backwards! ..."` and clamp `delta_ms = 0`.
  - If all players in Overworld are asleep (`areAllPlayersAsleep()`): run 1 `tick()` and reset accumulator to `0`.
  - Else: `while accumulator > 50 { accumulator -= 50; tick(); }` (note strict `>` 50, not `>=`!).
- Sleep `max(1, 50 - accumulator) ms`.
- **Periodic Tasks inside `tick()`**:
  - Every `20` ticks (`1s`): broadcast `S03PacketTimeUpdate` per dimension.
  - Every `5s` (`5_000_000_000 ns`): refresh `ServerStatusResponse` player count & random sample of up to `12` online players (shuffled).
  - Every `900` ticks (`45s`): auto-save all player data (`saveAllPlayerData()`) and worlds (`saveAllWorlds(true)`).
  - Every `6000` ticks (`5m`): snooper stats update (optional/no-op in headless Rust unless enabled).

### Graceful Shutdown (`stopServer()`, lines 332–367)
Triggered via `/stop` command or `SIGINT`/`SIGTERM`:
1. Set `serverRunning = false` (`initiateShutdown()`).
2. Close TCP endpoints (`NetworkSystem.terminateEndpoints()`).
3. Save all online players (`saveAllPlayerData()`) and disconnect all players (`removeAllPlayers()`, sending `"Server closed"` `S40PacketDisconnect`).
4. Save all worlds (`saveAllWorlds(false)`) and flush `AnvilChunkLoader` pending IO queue synchronously (`ThreadedFileIOBase.waitForFinish()` / `flush()`).
5. Write `usercache.json` and release locks cleanly.

> [!warning] Rust Migration Note
> Java stores `MinecraftServer.mcServer` as a global static singleton (`MinecraftServer.getServer()`) accessed from dozens of unrelated classes (`WorldInfo`, `ServerCommandManager`, `Entity`, `TileEntityCommandBlock`). In Rust, **never** use `static OnceLock` for mutable server state. Pass explicit `&mut ServerContext` / `WorldHandle` downward through tick/command/packet dispatchers.
