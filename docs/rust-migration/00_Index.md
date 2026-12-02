---
tags: [moc, index, rust-migration, minecraft-1.7.10]
status: ready
layer: overview
module: index
---

# Minecraft 1.7.10 Headless Core — Rust Rewrite Knowledge Base

This knowledge base is the **single source of truth** for rewriting the **Minecraft 1.7.10 server & game core** (`c:\Users\User\Desktop\1710`, MCP v9.08) from Java into idiomatic Rust (`C:\Users\User\Desktop\minecraft-core-1-7-10`).

- **Goal:** 1-to-1 behavioral replica of the vanilla 1.7.10 core & server (protocol `5`, Anvil save format, 20 TPS simulation, deterministic worldgen), **100% compatible with unmodified vanilla 1.7.10 clients**, with **client-only code excluded** (`401` files) and **modding extension hooks** built in from day one.
- **Claude Instructions:** See [[../../CLAUDE|CLAUDE.md]] at the repository root.

---

## High-Level Architecture

```mermaid
flowchart TB
    Client["Vanilla 1.7.10 Client (External TCP)"]
    Mojang["Mojang Yggdrasil Auth / Profile API"]

    subgraph Workspace["minecraft-1710-core-rs (Cargo Workspace)"]
        Server["mc-server<br/>Tick Loop, WorldServer, PlayerManager,<br/>NetHandlerPlayServer, 64 Commands"]
        ModAPI["mc-mod-api<br/>Open Registries, EventBus,<br/>CustomPayload Router, Capabilities"]
        World["mc-world<br/>Blocks, Items, Inventory, Entities/AI,<br/>World Tick, Lighting, WorldGen, Villages"]
        Storage["mc-storage<br/>RegionFile (.mca), Anvil DTOs,<br/>level.dat, Player NBT, UserLists, Stats"]
        Network["mc-network<br/>Tokio TCP, ReadTimeout (30s),<br/>Handshake/Status/Login, Auth HTTP, RCON"]
        Protocol["mc-protocol<br/>VarInt Framing, AES-CFB8, FSM,<br/>99 Wire Packets, Legacy 1.6 Ping"]
        Core["mc-core<br/>Math, Java LCG, NBT, Chat/i18n,<br/>Registries, RSA/AES/SHA-1, Profiler"]
    end

    Client <-->|"TCP :25565 (Protocol v5)"| Network
    Network <-->|"hasJoined / profiles"| Mojang
    Network -->|"encode/decode"| Protocol
    Protocol --> Core
    Network --> Core
    Server --> Network
    Server --> Protocol
    Server --> Storage
    Server --> World
    Server --> ModAPI
    ModAPI --> World
    ModAPI --> Protocol
    ModAPI --> Core
    World --> Core
    Storage --> Core
```

---

## Approved Responsibility Layers

| Crate | Java Files Mapped | Core Responsibility |
| :--- | :---: | :--- |
| **`mc-core`** | 69 | Math, `JavaRandom`/LCG, collections/registries, binary & JSON NBT, `IChatComponent`/i18n, RSA/AES/SHA-1 crypto, profiler, crash reports |
| **`mc-protocol`** | 113 | VarInt framing, `AesCfb8` cipher stream, `EnumConnectionState` FSM, `DataWatcher` codec, Legacy 1.6 ping, all 99 wire packets (`C00..C17`, `S00..S40`, Handshake, Status, Login) |
| **`mc-network`** | 8 | Tokio TCP listener, per-session IO tasks, pre-PLAY Handshake/Status/Login state machine, Mojang auth HTTP client, RCON console |
| **`mc-storage`** | 38 | Anvil `.mca` `RegionFile`/`RegionFileCache`, chunk/level/player/map NBT DTOs, `NibbleArray`, JSON `UserList*`/`PlayerProfileCache`, stats JSON |
| **`mc-world`** | 659 | Headless game rules: `Bootstrap`, 138 blocks, 22 tile entities, dispensers, 70 items, crafting/smelting, enchantments, potions, 28 containers, 174 entity/AI/pathfinding classes, world tick/lighting, biomes, `GenLayer`, structures, villages, scoreboard, stats |
| **`mc-mod-api`** | *(new)* | Future modding boundary: dynamic string+numeric registries, cancellable `EventBus`, `CustomPayload` channel router, `ExtraDataMap` attachments |
| **`mc-server`** | 82 | Standalone entrypoint (`server.properties`, CLI, signals), 20 TPS `MinecraftServer` loop, `WorldServer`/`ChunkProviderServer`, `PlayerManager`/`ServerConfigurationManager`/`ItemInWorldManager`, `NetHandlerPlayServer`, 64 commands |
| **Excluded (Client)** | 401 | Out of scope (`net/minecraft/client/**`, `net/minecraft/realms/**`, `Start.java`, client input/render helpers) |

---

## Reading Order & Documentation Map

1. [[01_Architecture_and_Stack]] — Tech stack, Java→Rust crate mapping, async/sync concurrency model, startup & graceful shutdown.
2. [[02_Data_Models_and_Storage]] — Core entities, NBT/Anvil schemas, `level.dat`, `playerdata`, `UserList` JSON schemas, validation & invariants.
3. [[03_External_Contracts]] — Complete wire protocol (`v5` & Legacy `0xFE`), CLI flags, `server.properties`, Mojang Yggdrasil HTTP API, RCON & `MC|*` channels.
4. **Module Specifications (`04_Modules/`)**:
   1. [[04_Modules/Core_and_NBT]] (`mc-core`)
   2. [[04_Modules/Protocol_and_Codec]] (`mc-protocol`)
   3. [[04_Modules/Network_Transport]] (`mc-network`)
   4. [[04_Modules/Storage_and_Anvil]] (`mc-storage`)
   5. [[04_Modules/World_Blocks_and_Items]] (`mc-world`: blocks, tile entities, items, recipes, containers)
   6. [[04_Modules/World_Simulation_and_Gen]] (`mc-world`: entities, AI, physics, world tick, lighting, biomes, worldgen)
   7. [[04_Modules/Server_Runtime_and_Modding]] (`mc-server` + `mc-mod-api`)
5. [[05_Testing_and_Verification]] — Golden byte/behavior test suite proving 1-to-1 parity with 1.7.10.
6. [[06_Migration_Checklist]] — Step-by-step implementation & verification checklist.
7. [[07_Vanilla_Quirks]] — Bugs and oddities in the vanilla code, and whether the rewrite keeps or fixes each.

---

## Strict Build Order for Rust Rewrite (Vertical Slice MVP First)

Do **not** implement all 659 files of `mc-world` upfront before running the server. Build in two phases so an unmodified **Minecraft 1.7.10 client** can ping, log in, spawn, and walk around as early as possible; **do not advance until `cargo test` and `cargo clippy` pass for the current unit**:

```text
Phase A — Vertical Slice MVP (First Client Login & Walkable Flat Chunk):
  A1: mc-core (MVP)      -> types, NBT, IChatComponent, CryptManager (RSA/AES/SHA-1)
  A2: mc-protocol (MVP)  -> VarInt framing, FSM, Handshake, Status, Login, Legacy 0xFE,
                            minimum Play packets (S00, S01, S03, S05, S08, S21/S26, S38, S39, S3F, S40,
                            C00, C03..C06, C15, C17)
  A3: mc-network         -> Tokio TCP listener, 30s read timeout, AES-CFB8, Status/Login/Auth
  A4: mc-server (MVP)    -> 20 TPS loop + hardcoded flat chunk + spawn/walk verification with 1.7.10 client

Phase B — Incremental Expansion on Live Server:
  B1: mc-core (Full)     -> JavaRandom (48-bit LCG), MathHelper, Registries, JsonToNBT, Profiler, CrashReport
  B2: mc-protocol (Full) -> DataWatcher + all remaining Play packets (99 wire packets total)
  B3: mc-storage         -> NibbleArray, RegionFile (.mca), AnvilChunkLoader DTOs, level.dat, playerdata, UserLists, Stats
  B4: mc-mod-api         -> Open registries, BlockFastProps table, EventBus, CustomPayloadRouter, ExtraDataMap
  B5: mc-world           -> Bootstrap -> Blocks/Items/Recipes -> Inventory -> WorldGen/GenLayer -> Entities/AI -> World Tick/Light
  B6: mc-server (Full)   -> WorldServer/ChunkProviderServer, PlayerManager, ItemInWorldManager, NetHandlerPlayServer, 64 Commands
```
