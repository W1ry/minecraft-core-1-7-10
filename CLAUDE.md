# CLAUDE.md — Minecraft 1.7.10 Headless Core Rewrite (Rust)

This repository is a **from-scratch Rust rewrite of the Minecraft 1.7.10 server/game core**, designed to achieve **1-to-1 behavioral parity** with the vanilla 1.7.10 server (protocol version `5`) while maintaining **full wire & save compatibility with unmodified vanilla 1.7.10 clients** and providing clean extension points for **future modding support**.

The complete reverse-engineered specification lives in [`docs/rust-migration/`](docs/rust-migration/00_Index.md). Treat it as your single source of truth.

---

## 1. Non-Negotiable Rules

1. **Headless Core Only (No Client Code):**
   - Do **not** implement rendering, OpenGL, shaders, models, particles, client audio, GUI screens, Twitch, or Realms.
   - Strip all client-only hooks (`IIconRegister`, `IconFlipped`, `SideOnly`) from blocks and items.
2. **100% Vanilla 1.7.10 Client Compatibility:**
   - Protocol version is **`5`**, version string **`"1.7.10"`**.
   - Match exact VarInt framing (max 3-byte length header), big-endian primitives, `AES/CFB8/NoPadding` encryption (IV = 16-byte shared secret), Mojang Yggdrasil SHA-1 two's-complement hex hash (`BigInteger.toString(16)`), GZIP-compressed NBT inside packets, `DataWatcher` bit-packed headers, and `S21`/`S26` chunk zlib layout.
   - Match exact Anvil `.mca` region file format, `level.dat`, `playerdata/<uuid>.dat`, and `ops.json`/`whitelist.json`/`banned-players.json`/`banned-ips.json`/`usercache.json`.
   - Match the **20 TPS (50 ms/tick)** simulation loop, tick order, catch-up clamping (`2000 ms` max), and deterministic `GenLayer` / Java `Random` LCG (`6364136223846793005 * seed + 1442695040888963407` and `java.util.Random` 48-bit LCG).
3. **Mod-Ready Architecture (No Closed Enums + Hot-Path Fast Table):**
   - Never hardcode closed `enum BlockId` or `enum ItemId` `match` statements in core simulation loops.
   - Register all vanilla blocks (`0..175`), items (`256..2267`), entities, tile entities, biomes, recipes, enchantments, and commands into **dynamic string+numeric registries** (`mc-core::collections` + `mc-mod-api`), preserving vanilla numeric IDs while allowing mods to register new IDs and subscribe to `EventBus` hooks and `CustomPayload` (`C17`/`S3F`) channels.
   - Store hot-path block properties in a flat `Vec<BlockFastProps>` indexed directly by numeric `BlockId` (`u16`) inside `BlockRegistry` so collision/AABB, lighting, chunk sending, and random ticks read properties in $O(1)$ without vtable indirection; invoke `dyn BlockBehavior` only on cold/event paths.
4. **Strict Acyclic Crate Boundaries:**
   - Never introduce circular dependencies between crates.
   - `mc-network` must **never** depend on `mc-world` or `mc-server`.
   - `mc-storage` must **never** depend on `mc-world` entity/block implementations (use DTOs + `NBTTagCompound`).
   - `mc-world` must **never** touch sockets, files, or `std::thread::sleep`.
5. **Rust-Native Performance Architecture & Parity Guardrails:**
   - **Zero-Alloc Network & Chunk Compression:** Use `tokio` + reusable `bytes::BytesMut` per connection; compress `S21`/`S26` with `libdeflater` or `zlib-rs` on a `rayon` worker pool off the 20 TPS thread, and cache dirty-flagged compressed `bytes::Bytes` on each `Chunk`.
   - **Data-Oriented Chunks & Storage:** Store `ExtendedBlockStorage` as `Option<Box<ChunkSection>>` (lazy alloc for empty air sections) with flat `Box<[u8; 4096]>` + nibble arrays; run `.mca` I/O asynchronously off-tick using fast/zero-copy NBT (`fastnbt` / `simdnbt`).
   - **Stack Math, ECS/SoA & Fast Maps:** `AxisAlignedBB`, `Vec3`, `BlockPos`, and `ChunkCoordinates` MUST be `#[derive(Copy, Clone)]` stack structs. Use a lightweight ECS (`hecs` / `bevy_ecs`) or SoA layout for hot entity components + `glam` SIMD broadphase for distance/AABB checks, and `FxHashMap` (`rustc-hash`) / `AHashMap` for integer/coordinate keys.
   - **Iterative Lighting Engine:** Replace Java's recursive BFS with an iterative Starlight-style engine using a pre-allocated ring buffer / `VecDeque` and `u64`-packed coordinates + light level.
   - **Off-Tick & Parallel Read-Only Phases:** Keep worldgen, `.mca` I/O, Mojang auth HTTP, and chunk compression off-tick. Parallelize `EntityTracker` visibility/delta checks and mob A* pathfinding over read-only snapshots with `rayon`, then apply mutations sequentially in deterministic order.
   - **Mandatory Math & RNG Parity:** Keep the exact 65536-entry `MathHelper::SIN_TABLE` + `f32` rounding for movement, and exact 48-bit `JavaRandom` LCG for worldgen/loot/mobs (never substitute `StdRng`).

---

## 2. Target Workspace Structure & Vertical Slice Build Order

Convert the root `Cargo.toml` into a Cargo workspace with these 7 crates, but **do not** try to build all 659 files of `mc-world` before running the server. Build in **two phases** so a live vanilla 1.7.10 client can connect as early as possible:

### Workspace Crates
1. `crates/mc-core` — Math, Java `Random` / `GenLayer` LCG, registries, binary & JSON NBT, `IChatComponent`, RSA/AES/SHA-1 crypto, profiler, crash reports.
2. `crates/mc-protocol` — Packet framing (`VarInt` <= 3 bytes), `EnumConnectionState` FSM, `DataWatcher` wire codec, `ServerStatusResponse` JSON, Legacy 1.6 Ping, and all **99 wire packets** (`Handshake`, `Status`, `Login`, `Play C00..C17` + `S00..S40`).
3. `crates/mc-network` — Tokio TCP listener (`IP_TOS=24`, `30s` read timeout), per-connection async read/write tasks, encryption activation, Mojang `hasJoined` HTTP verifier, RCON/HTTP utilities.
4. `crates/mc-storage` — Anvil `.mca` `RegionFile` + `RegionFileCache`, `AnvilChunkLoader` DTOs, `NibbleArray`, `WorldInfo` (`level.dat`), `playerdata/<uuid>.dat`, `MapData`, `UserList*` JSON, `PlayerProfileCache`, `StatisticsFile`.
5. `crates/mc-world` — `Bootstrap` registration order, 138 blocks + flat `Vec<BlockFastProps>`, 22 tile entities, dispenser behaviors, 70 items, crafting/smelting, 20 enchantments, 7 potions, 28 containers, 174 entity/AI/pathfinding classes, `World`/`Chunk` tick & lighting, `WorldGen`/`GenLayer`/structures, villages, scoreboard, stats.
6. `crates/mc-mod-api` — Modding hooks: dynamic registry traits, cancellable `EventBus`, `CustomPayload` router, and `ExtraDataMap` attachments on entities/chunks/tile entities/worlds.
7. `crates/mc-server` — Standalone server binary (`server.properties`, CLI, graceful `SIGTERM`/`SIGINT` shutdown), `MinecraftServer` 20 TPS loop, `WorldServer`/`ChunkProviderServer`, `PlayerManager`/`ServerConfigurationManager`/`ItemInWorldManager`, `NetHandlerPlayServer`, and 64 commands.

### Build Phases (Vertical Slice MVP First)
- **Phase A (Vertical Slice MVP — First Client Login):**
  1. `mc-core` (minimal types, `PacketBuffer` primitives support, NBT, `CryptManager`, `IChatComponent`)
  2. `mc-protocol` (framing, FSM, Handshake, Status, Login, + minimum Play packets to spawn & walk: `S00`, `S01`, `S03`, `S05`, `S08`, `S21`/`S26`, `S38`, `S39`, `S3F`, `S40`, `C00`, `C03..C06`, `C15`, `C17`)
  3. `mc-network` (Tokio TCP, encryption, Status/Login/auth)
  4. Minimal `mc-server` (20 TPS loop + hardcoded flat spawn chunk) -> **verify an unmodified vanilla 1.7.10 client can ping, log in, spawn, and walk around.**
- **Phase B (Incremental Expansion):**
  5. Complete `mc-core` (`JavaRandom`, `MathHelper`, `JsonToNBT`, registries) & `mc-protocol` (remaining Play packets)
  6. `mc-storage` (Anvil `.mca`, `level.dat`, `playerdata`, `UserList*`)
  7. `mc-mod-api` (open registries, `BlockFastProps`, `EventBus`, `CustomPayloadRouter`, `ExtraDataMap`)
  8. `mc-world` incrementally (`Bootstrap` + blocks/items -> inventories -> `GenLayer`/worldgen -> entities/AI -> full world tick/lighting)
  9. Full `mc-server` (`WorldServer`, `PlayerManager` spiral/batching, `ItemInWorldManager`, full `NetHandlerPlayServer`, 64 commands)

### Current Status & Gameplay Order (agreed with the user)
Done:
- Phase A, verified with a real client.
- Storage: region files, `level.dat`, `playerdata`, lists.
- Lighting.
- Block and item registries and the player inventory.
- Creative breaking and placing of plain blocks, plus the first block behaviours: logs, hay, quartz, leaves, stairs, slabs (incl. double), pumpkins, fences, panes.
- Scheduled block updates (`TileTicks` saved) and liquids: water and lava flow and harden like vanilla.
- Player visibility: entity tracker, `DataWatcher`, spawn/move/look/metadata/attribute/equipment/animation packets.
- Collision boxes of every block, entity physics (`moveEntity`, currents, lava, fire) and item entities: Q / ctrl-Q and creative drops, merging, pickup, despawn, saving with the chunk.
- Block drops (`dropBlockAsItem`), torches, ladders, doors, falling sand and gravel, flowers, saplings, tall grass, dead bushes, mushrooms.
- Random ticks (`func_147456_g`): mushrooms spread, flowing water and lava move on, still water freezes in cold biomes, cave ambience, grass and mycelium spread and die, leaves decay, ice and snow melt.
- Farming: hoes and farmland, wheat, carrots and potatoes, cactus and sugar cane, pumpkin and melon stems, vines.
- Fire: flint and steel, fire charges, spreading and burning away, burning forever on netherrack, still lava setting fire.
- Ray tracing (`World.rayTraceBlocks` with every block's selection bounds) and buckets of water and lava.
- Redstone power sources: levers, buttons, redstone torches (with burnout), blocks of redstone, and doors opened by power; redstone dust and repeaters; trap doors and fence gates; pressure plates; pistons (block events and the piston tile entity).
- Survival digging: dig progress and `S25` cracks, tool speeds and harvest rules, tool wear, silk touch, fortune, shears; drops of stone, dirt, planks, wool, glass, obsidian, clay, bookshelves, glowstone, cobwebs and huge mushrooms; ores with experience orbs, picked up into the experience bar.
- Health, food, damage, death and respawn: `FoodStats` (hunger, saturation, natural regeneration, starvation), armour and protection enchantments, absorption and hurt resistance, fall damage (and farmland trampling), void damage below `y = -64`, death messages, inventory/XP drops on death, and `C16` -> `S07` respawn (with `keepInventory`).
- Crafting and player inventory window (window 0): `CraftingManager` (all 317 vanilla recipes, 2-item repair, and the five special `IRecipe` classes), `ContainerPlayer` 2x2 crafting grid/result (`SlotCrafting` container-item return, armour slot validation, `slotClick` modes 0..=6, `onContainerClosed` dropping grid + cursor), and `C0E`/`C0D`/`C0F` (`S32` confirm/reject + `S30`/`S2F` resync).
- Workbench and opened container windows: `ContainerWorkbench` (3x3 crafting grid + result, `transferStackInSlot`, `canInteractWith`, `onContainerClosed`), `BlockWorkbench.onBlockActivated`, `S2D OpenWindow` / `S2E CloseWindow`, `currentWindowId` (1..100), and generalized `openContainer` routing for `C0E`/`C0D`/`C0F`, `detectAndSendChanges`, and `closeScreen` when the table is broken or out of range.
- Chests and trapped chests: `TileEntityChest` (27 slots, `Items` + `CustomName` NBT, chunk load/save, `numPlayersUsing`, `S24` lid events, `random.chestopen`/`random.chestclosed`, 200-tick `ticksSinceSync` resync), `BlockChest` (normal & trapped: facings, double-chest joining, 3rd-chest refusal, `breakBlock` random stack splits & Gaussian motion, `onBlockActivated` opaque-above check, trapped-chest weak/strong power), and `ContainerChest` (27/54 slots, `S2D` type 0, `transferStackInSlot`, `canInteractWith`, `onContainerClosed`).
- Furnaces: `FurnaceRecipes` (22 vanilla smelting recipes + XP, 35 fuel burn times, mod-extensible), `TileEntityFurnace` (3 slots, `BurnTime`/`CookTime` NBT, 200-tick smelting, `lava_bucket` empty bucket return, `furnace`/`lit_furnace` switching), `BlockFurnace` (facings, `S2D` type 2, `breakBlock` drops, `getItemDropped` always unlit), `ContainerFurnace` + `SlotFurnace` (shift-click routing, fractional XP orbs, `S31` progress bars).
- Nether wart, carpets, cocoa, lily pads and double plants.
- Flower pots (`TileEntityFlowerPot`, `S35` description packets with chunks and block changes), cakes and jukeboxes.
- Beds: placing both halves (`ItemBed`) and breaking either half (`BlockBed`); sleeping is not ported.
- Dispensers and droppers: `TileEntityDispenser`/`TileEntityDropper` (9 slots, NBT, the tile's own slot-picking `Random`), `BlockDispenser`/`BlockDropper` (facings, rising-edge power here or one up, the default dispense with effects 1000/2000/1001, breaking with the block's own `Random`, comparator output), the dropper filling chests, double chests, furnaces (sided) and dispensers in front, and `ContainerDispenser` (`S2D` type 3/10).
- Signs: `BlockSign` (standing and wall), `ItemSign`, `TileEntitySign` (`Text1..4` NBT), `S36` sign editor for the placer, `C12` sign editing (`processUpdateSign`) and `S33` with chunks and block changes.
- Cauldrons: water buckets, glass bottles (water bottles into the inventory), washing leather armour, comparators, putting out burning entities.
- Dragon eggs: falling like sand, and teleporting on right- and left-clicks with `World.rand`.
- Ender chests: `BlockEnderChest` (facings, opening refused under a normal cube, eight obsidian or itself with silk touch), `TileEntityEnderChest` (open/close counts, `S24` lid events and the 20-tick resync, lid sounds, base NBT with the chunk) and the player's `InventoryEnderChest` (`EnderItems` in `playerdata`, kept across respawns) in a 27-slot `ContainerChest` window.
- The remaining redstone blocks: comparators, redstone lamps, redstone ore, daylight detectors, tripwires and hooks, note blocks.
- Environmental damage and PvP: burning (`fire` ticks, `onFire`, water extinguishes, Fire Protection, watched burning flag), lava (`lava` 4 + 15s fire), suffocation (`inWall` 1), drowning (`air` watched object 1 with Respiration, `drown` 2 at `-20`), block contact (`BlockCactus`, `BlockFire` / `fire_in_bb`, `BlockWeb`), and `C02` PvP (`pvp` property, reach check, item attack damage, Sharpness, critical hits, Knockback + sprint `S12`, Fire Aspect, sword/tool wear, `0.3` exhaustion, `CombatTracker` attacker death messages).
- Enchanting: all 24 vanilla enchantments (`mc-world::enchant`), `Item.getItemEnchantability()` on `VanillaItem`, `EnchantmentHelper` (`calcItemStackEnchantability`, `buildEnchantmentList`, `addRandomEnchantment`), `BlockEnchantmentTable` (116), `TileEntityEnchantmentTable` (`CustomName`), `ContainerEnchantment` (bookshelf scan, `S2D` type 4, `S31` levels, `C11` enchanting, books -> enchanted books).
- Anvils: `BlockAnvil` (145: facings, damage bits, `damageDropped`, falling with `hurtEntities` and aux 1022), `EntityFallingBlock.fall` (`DamageSource.anvil`, `death.attack.anvil`, anvil damage/shatter), `ContainerRepair` (`S2D` type 8 `"Repairing"`, material repair, 12% 2-item repair, enchantment/book combining, renaming via `C17` `MC|ItemName`, `RepairCost` NBT, 40-level limit, `S31` cost, 12% anvil damage/shatter aux 1021/1020).

Unported block callbacks are refused through `mc_world::edit::Unsupported`, never stubbed. `docs/rust-migration/06_Migration_Checklist.md` is the authoritative list of open items.

Take the remaining work in this order, highest visible gameplay value first. Each one is split into checklist-sized steps:
1. **Core block behaviours** — the framework, the orientation-only blocks, scheduled ticks, liquids and dropped items (`EntityItem`), torches, ladders, doors, falling sand/gravel and plants (flowers, saplings, grass, dead bushes, mushrooms) are done; next come the remaining blocks, lifting `edit::Unsupported` refusals one block class at a time.
2. **Survival** — digging with hardness and tools, `S25` break progress, `EntityItem` drops and pickup, health/damage/food, death and respawn, experience.
3. **Crafting & containers** — `CraftingManager`, `FurnaceRecipes`, `C0E`/`C0D`/`C0F` window handling, tile-entity containers (chest, furnace, workbench).
4. **World generation** — biomes, `GenLayer`, `ChunkProviderGenerate`, caves, ores, structures, population; then Nether/End and portals.
5. **Mobs** — AI tasks, pathfinding, `SpawnerAnimals`.
6. Remaining world simulation, items, enchantments, potions, redstone, commands, `mc-mod-api`, and the remaining storage files.

---

## 3. Strict Anti-Stub & Session Workflow Rules

1. **Zero Silent Stubs:**
   - **Never** leave `// TODO: implement remaining...`, `unimplemented!()`, `todo!()`, or simplified placeholder logic in any completed checklist item.
   - If a sub-task is too large for one session/turn (e.g., all 138 blocks or all 65 Play S->C packets), **split it explicitly** into smaller checklist items rather than truncating or stubbing.
2. **Small Atomic Steps:**
   - Work strictly on **one focused sub-module per session** (e.g., `mc-core::nbt` only, or `mc-protocol::packets::login` only).
   - Before coding that unit, read `docs/rust-migration/00_Index.md`, `01_Architecture_and_Stack.md`, `02_Data_Models_and_Storage.md`, `03_External_Contracts.md`, and the corresponding `04_Modules/<Module>.md` (paying close attention to every `> [!warning] Rust Migration Note`).
3. **Verify Before Done:**
   - Golden test vectors from `docs/rust-migration/05_Testing_and_Verification.md` (generated from the Java classes) are the main proof of parity. Add unit tests only where internal logic has no direct Java reference.
   - Follow the check cycle in §5: quick checks while working, the full Definition of Done once before the final commit.
   - Never proceed to a dependent crate or phase while tests or clippy checks are failing.

---

## 4. Reference Source Location

The original MCP v9.08 decompiled Java 1.7.10 source tree used to derive this specification is located at:
`c:\Users\User\Desktop\1710\src\minecraft\net\minecraft\` (and `c:\Users\User\Desktop\1710\jars\server.properties`).
If any obscure block/item/entity subclass detail needs extra verification during implementation, inspect the exact original `.java` file cited in `04_Modules/`.

---

## 5. Check Cycle & Finishing a Task

### While working (intermediate steps)
- Run only fast local checks: `cargo check` and targeted tests (`cargo test -p <crate>`, or a single test).
- Do **not** run `clippy -D warnings` on intermediate iterations. Do not spend cycles cleaning up `dead_code` or temporary variables while the feature is unfinished.
- Do **not** write separate unit tests for simple structs, getters and wrappers whose behaviour is already covered by golden or e2e tests. Unit tests are for complex internal logic with no direct Java reference.

### Before finishing a feature (Definition of Done)
Run the full pass **once**, before the final commit:
1. **Golden tests and crate suites:** `cargo test --workspace`. This includes the golden tests against Java 1.7.10, the network tests, e2e, and the `crate_dag.rs` dependency check.
2. **Lint:** `cargo clippy --workspace --all-targets -- -D warnings`.
3. **Update the plan:** check off finished items in `docs/rust-migration/06_Migration_Checklist.md`. Always take the current work order from that file, not from session memory.
4. **Record vanilla quirks:** add any bug or oddity in the vanilla code found while porting to `docs/rust-migration/07_Vanilla_Quirks.md`, marked kept or fixed.

### External review (Antigravity)
- Do **not** run it on every step or small commit.
- Run it only when the user explicitly asks, or when closing a major milestone: player visibility, block behaviours, survival, crafting, world generation, mobs.
- The command is read-only and runs in print mode:
  ```bash
  git diff <milestone-base>..HEAD -- . ':!**/vectors.rs' > .tmp_review.diff
  antigravity --mode plan --print-timeout 900s -p "Review .tmp_review.diff against docs/rust-migration/ for Minecraft 1.7.10 (protocol 5) 1-to-1 parity, wire-format bugs, panics on untrusted input, and Rust performance issues. Do not modify files. List only concrete CRITICAL and WARNING issues with file:line."
  rm .tmp_review.diff
  ```
- **Acting on findings:** verify each reported issue against the code and the Java sources before acting on it. Fix every confirmed CRITICAL issue before checking the milestone off.
- **Files:** `.tmp_review.diff` is git-ignored. Generated vector files are excluded from the diff.
- **Model:** the CLI uses its default model from `~/.gemini/antigravity-cli/settings.json` (currently `Gemini 4 Hydrogen (Medium)`). Pass `--model` only if the user asks for another.
- **If the review cannot run:** when `antigravity` is not installed or its quota is exhausted (`RESOURCE_EXHAUSTED`), self-review the same points, say so in the report, and re-run the review once it is available.

---

## 6. Verification Inventory

### Automated (run by `cargo test --workspace`)
- **Golden vectors from the real Java classes** (`tools/golden-java/`, commands in its `README.md`):
  - `McCoreGolden` -> `mc-core/tests/golden`: Random, math, NBT, chat, crypto.
  - `McProtocolGolden` -> `mc-protocol/tests/golden`: packet bytes, VarInt, framing, AES, legacy ping, chunk packets.
  - `McStorageGolden` -> `mc-storage/tests/golden`: NibbleArray, sections, region files, a vanilla-written chunk, lists.
  - `McWorldLightGolden` -> `mc-world/tests/golden`: lighting, `World.setBlock`, block behaviours, ticks, entities and random ticks replayed on a real vanilla `World`.
  - `McWorldBiomes` -> `mc-world/src/biome/vanilla.rs` (the biome table) and `mc-world/tests/golden`: `getFloatTemperature`.
  - `McWorldInventoryGolden` -> `mc-server/tests/inventory_golden`: inventory NBT, `ContainerPlayer` layout, S30/S2F.
  - `McEntityGolden` -> `mc-server/tests/entity_golden`: S0C/S1C/S20 from a real `EntityPlayer`, `multiplyBy32AndRound`.
  - `McCollisionGolden` -> `mc-world/tests/golden`: `getCollidingBoundingBoxes` and `isBlockFullCube` for every block and metadata value.
  - `McEntityItemGolden` -> `mc-world/tests/golden`: real `EntityItem`s and `EntityXPOrb`s ticked by `World.updateEntities` (physics, merging, liquids, fire, flying to a player, NBT).
  - `McRayTraceGolden` -> `mc-world/tests/golden`: `World.rayTraceBlocks` through every block and metadata value.
  - `McEnchantGolden` -> `mc-world/tests/golden`: all 24 enchantments' bounds, `canApplyTogether`, `canApply`, `calcItemStackEnchantability`, `buildEnchantmentList`, `TileEntityEnchantmentTable` NBT, bookshelf layouts, and `ContainerEnchantment` replay.
  - `McWorldBlocks` / `McWorldItems` generate the block and item tables (source data, not tests).
- **Unit tests** in every crate.
- **`mc-server/tests/e2e.rs`**: a real server and protocol-5 test clients. It covers:
  - login and join order, chunks, walking, keep-alive;
  - relog/restart persistence, unmodelled player data, duplicate login;
  - bans/whitelist/ops;
  - creative inventory;
  - placing and breaking blocks with two players;
  - players seeing each other: spawn, sneak metadata, movement, arm swing, leave;
  - item entities: Q drop seen by another player, pickup, and a dropped stack surviving a restart;
  - a torch dropping when its block is broken, a door placed and opened, sand falling, a fire lit with flint and steel, water poured and taken with buckets, a lily pad put on poured water, a sunflower placed and broken by its top, a flower pot filled, seen (`S35`) and kept across a restart, a hungry player eating cake, a record played in a jukebox and ejected, a bed placed and broken by its head, a sign placed (`S36` editor), written (`C12`), seen by another player (`S33`) and kept across a restart, a cauldron filled with a water bucket and emptied into a water bottle by a survival player, a dragon egg right-clicked and seen teleporting by another player, an item stored in one ender chest and found in another and again after a relog (with `S24` lid events seen by another player), an enchanting table opened (`S2D` type 4), receiving `S31` levels, and enchanting a diamond pickaxe (`C11`) for a survival player, an anvil opened (`S2D` type 8), repairing a damaged iron pickaxe with iron ingots, renaming via `MC|ItemName` (`C17`), and deducting `S31` levels, a lever placed and flipped, powered dust beside it, a pressure plate pressed by walking onto it, a piston flipped by a lever, grass dug by hand in survival, diamond ore mined for experience, a chest placed, opened (`S2D`), stored into, closed with `S24` lid events seen by another player, and persisted across restart, a furnace smelting iron ore with coal (`S31` progress, XP, and resuming mid-smelt across restart), a player burning in lava, drowning underwater, and two survival players hitting each other with `pvp=true`/`pvp=false`, a dispenser filled through its window (`S2D` type 3) and fired by a lever with the item and the 1000/2000 effects seen by another player, and a dropper feeding a chest.
- **`mc-network/tests/connection.rs`**: transport, encryption, status.
- **`mc-server/tests/crate_dag.rs`**: fails on any forbidden crate dependency (dev-dependencies included).
- `cargo clippy --workspace --all-targets -- -D warnings` as part of the Definition of Done (§5). There is no CI; run both locally.

### Manual check with an unmodified 1.7.10 client
Start the server with `start-server.bat` (git-ignored, at the repo root). It builds the release binary and uses `server/` as the server directory; stop it with Ctrl+C so the world is saved. The saved `playerGameType` wins over `server.properties`, and there is no `/gamemode` yet: for creative tests set `gamemode=1` and log in with a new name (offline mode).

Expected to work:
1. Creative breaking (grass, dirt, stone, bedrock) is instant and permanent.
2. Placing stone, dirt, planks, cobblestone, glass, coloured wool, leaves and glowstone with the right variant and place sound; logs and quartz pillars along the clicked axis; stairs facing the player (upside down from a high click); slabs top/bottom and merging into double slabs; pumpkins facing the player (only on solid tops); fences and panes.
3. Lighting: shade under a roof and in a pit, light around glowstone.
4. A block at y=255 gives the red "Height limit for building is 256".
5. Inventory items and the selected hotbar slot survive a relog.
6. Builds survive a restart.
7. A second client sees block changes and break particles.
8. Two clients see each other: walking, looking around, sneaking, sprinting, arm swing, the held item and armour, and disappearing on logout.
9. Torches stand on blocks, glass, fences and walls and hang on walls; ladders hang on walls. Both drop as items when their block is broken, and water washes torches away.
10. Wooden and iron doors are placed facing away from the player with the hinge on the vanilla side; right-click opens and closes a wooden door (others hear it), an iron door does not move; breaking either half removes the whole door and drops one door.
11. Sand and gravel fall when nothing holds them, land on the ground (or on water's floor), and drop as an item when they land on a torch.
12. Grass spreads onto nearby dirt in daylight and dies under a block; leaves of a tree whose logs were broken decay over a few minutes, dropping saplings (and apples from oak); ice and snow melt next to glowstone or torches.
13. Flowers, saplings, tall grass and ferns go on grass and dirt, dead bushes on sand, clay and dirt, mushrooms on mycelium or podzol (or in the dark). Breaking the ground pops them off as items (tall grass sometimes gives seeds); water washes them away.
14. Q drops one item, ctrl+Q the stack, and dragging an item out of the creative inventory throws it. Items fall, bounce, slide further on ice, float along water currents, burn in lava and fire, merge into stacks, and are picked up after 2 seconds with the pop sound. Thrown items stay after a restart and vanish after 5 minutes (1 minute for creative drops).
15. A hoe turns grass and dirt into farmland (a survival hoe wears out); farmland near water darkens and stays, far from it dries back to dirt unless planted. Seeds, carrots and potatoes go on farmland and grow over time in the light, dropping their crop and seeds when grown. Cactus goes on sand and breaks when a block is put beside it; sugar cane goes on grass, dirt or sand next to water and drops when the water goes. Both grow three high.
16. Pumpkin and melon seeds go on farmland; the stem grows and then sets a pumpkin or melon beside it on farmland, dirt or grass. Vines go on the side of a solid block, spread over walls and hang down over time, and fall when their block is broken.
17. Flint and steel and fire charges light fire (with the ignite sound). Fire spreads through planks, leaves, wool and logs and burns them away, burns out on its own on stone or grass, and burns forever on netherrack; still lava sets wood near it alight.
18. Buckets take still water and lava (a stack of empty buckets fills one at a time) and pour them back out, onto the ground, against walls and over tall grass or flowers (washed away); flowing water cannot be taken. In creative the bucket stays as it is.
19. Levers go on walls, floors and ceilings and click on and off; buttons go on walls and come back out after a second (wooden ones after a second and a half). A redstone torch goes out when the block it stands on is powered and powers the block above it; flipped too fast it burns out with a fizz and comes back later. Iron and wooden doors open next to a powered lever, button, torch or block of redstone, or a block powered by one, and close again.
20. Redstone dust goes on solid tops and glowstone, carries power fifteen blocks (one less per block), climbs up and down one-block steps, powers the block it lies on and what it points into (doors, a block with a torch on it), and drops when its ground is broken.
21. Repeaters face away from the player, right-clicks cycle their delay, they pass power on after the delay, stretch short pulses to their delay, and stop changing while a powered repeater points into their side.
22. Trap doors hang on the sides of blocks (glowstone, slabs and stairs too), high or low by where you click, and open by hand or by power; fence gates face the player, open away from whoever opens them, and open and close with a lever.
23. Pressure plates go on solid tops and fences: wooden ones react to players and items, stone ones to players only, gold and iron ones give power by how many entities are on them; they click down and back up a second (half a second for weighted) after the last one leaves.
24. Pistons face away from the player (up or down when placed close above or below), push up to twelve blocks and items when powered (also from beside the block above them), break torches and plants in the way, cannot move obsidian; sticky pistons pull their block back.
25. In survival, blocks break after the vanilla time for the held tool (faster with the right tool and efficiency, slower in water or in the air), others see the cracks, and the right tool drops the block (grass gives dirt, gravel sometimes flint, logs and leaves themselves with silk touch or shears); stone gives cobblestone, glass and packed ice nothing, glowstone dust, clay balls, bookshelves books, cobwebs string (with a sword or shears); stone-type blocks dug by hand drop nothing; tools wear out and break with a sound; ice dug by hand leaves water.
26. Ores drop coal, diamonds, lapis, emeralds and quartz (more with fortune; iron and gold ore themselves) and experience orbs that fly to a player close by and fill the experience bar with the orb sound, with the level-up sound every fifth level.
27. In survival, falling more than three blocks deals fall damage (reduced by armour/feather falling; farmland is trampled on landing), falling into the void (`y < -64`) kills the player, hunger drains and starves on empty (or heals when full), death broadcasts the death message and drops the inventory and experience (unless `keepInventory` is on), and clicking Respawn (`C16`) respawns the player at spawn with full health and food.
28. In survival, the 2x2 inventory crafting grid crafts planks, sticks, torches, workbenches, repaired tools, dyed leather armour, and shapeless recipes (single-click, shift-click until ingredients run out, number-key swap, Q/ctrl-Q drop, drag-paint, double-click collect), armour slots accept only matching armour/pumpkins/skulls, and closing the inventory drops anything left in the 2x2 grid or on the cursor.
29. Right-clicking a crafting table opens the 3x3 crafting GUI (`S2D`), crafts 3x3 shaped/mirrored/shapeless recipes, drops left-over grid/cursor items on close, and closes automatically (`S2E`) if the table is broken or you walk more than 8 blocks away.
30. Placing chests faces the player, joins adjacent chests into a double chest, and refuses a third chest in a row; right-clicking opens the 27- or 54-slot chest GUI (`S2D`) unless blocked by a solid block above, plays open/close sounds and `S24` lid animations for other players, persists contents across restarts, drops contents when broken, and trapped chests power adjacent redstone while open.
31. Placing furnaces faces the player; right-clicking opens the furnace GUI (`S2D` type 2), shift-click routes smeltable items and fuels into slots 0/1, smelting lights the block (`lit_furnace`, light 13), updates `S31` burn/cook progress, leaves an empty bucket when burning lava buckets, awards experience when taking smelted items, drops contents when broken, and resumes mid-smelt across restarts.
32. In survival, standing in fire, lava or cactus hurts and sets the player on fire (extinguished in water, reduced by Fire Protection), standing with the head in a solid block suffocates (`inWall`), staying underwater drains air bubbles (slowed by Respiration) and drowns at `-20`, and with `pvp=true` players can hit each other (weapon damage, Sharpness, critical hits, Knockback `S12`, Fire Aspect, sword wear, attacker death messages; blocked when `pvp=false`).
33. Comparators pass on the power behind them (or how full a chest or furnace behind them is), subtract the side input after a right-click (the higher click), and keep their output after a restart; redstone lamps light at once and go out a little after the power goes; redstone ore glows when touched or walked on and drops redstone and experience; daylight detectors give more power the higher the sun; tripwire hooks on both ends of a string click on when a player or item crosses it, and shears cut it without a click; note blocks go up a note per right-click and play by the block under them when powered or hit.
34. Nether wart goes on soul sand only, grows slowly in any light and drops two to four warts when ripe (more with fortune); carpets go on any block, in every colour, and drop when the block below goes.
35. Cocoa beans go on the sides of jungle logs only (not on top, not on other wood), grow in three stages over time, drop one bean (three when ripe), and drop when their log is broken or replaced.
36. Lily pads go on still water (right-click while looking at the water), not on flowing water or ground, and pop off as an item when the water under them starts to flow or goes.
37. Sunflowers, lilacs, double tall grass, large ferns, rose bushes and peonies go on grass, dirt or farmland with room above, as two blocks; breaking either half removes both and drops one plant (tall grass and large ferns drop nothing, but two tall grass or ferns with shears), and they pop off when their ground goes.
38. Flower pots go on solid tops; right-clicking one with a flower, sapling, cactus, mushroom, dead bush or fern puts it in (one used up in survival), other players and players who join later see it, it stays after a restart, and breaking the pot (or its ground) drops the plant (not in creative) and the pot.
39. Cakes go on blocks of a solid material (not on carpets); a hungry survival player eats a slice (two food points) per right-click or hit, a full one or a creative player cannot, the sixth slice removes the cake, and it disappears without a drop when its ground goes.
40. A record right-clicked into an empty jukebox plays for everyone near (one record used up in survival); right-clicking the jukebox, or breaking it, stops the music and throws the record out; a comparator behind a jukebox gives the record's number (1 for "13" to 12 for "wait"); the record stays in the jukebox after a restart.
41. Beds go on the top of a block, the foot on the clicked block and the head one block further along where the player looks, only when both spots are air (not tall grass or snow) over solid tops (not glass or a bottom slab); other players see both halves. Breaking either half removes the whole bed and drops one bed in survival (nothing in creative), and a bed stays when the ground under it goes.
42. Dispensers and droppers face away from the player (up or down when placed close above or below), or away from a full block beside them when set without a player; right-clicking opens the 9-slot window (named after the item's name, if any); a lever, torch or powered block beside them (or beside the block above) fires them once per switch-on: a dispenser throws one plain item out of a random slot with a click and smoke (an empty one only clicks), a dropper puts it into the chest, double chest, furnace (top: input, sides and bottom: fuel only), dispenser or dropper in front, keeps it when there is no room, and throws it out when nothing is in front or the chest there is blocked from above; comparators read how full they are; breaking one spills its contents.
43. Signs go on top of solid blocks facing the player (sixteen directions) and on their sides as wall signs (not from below, not on plants, torches or other non-solid blocks); the sign editor opens for the placer, the text appears for other players and for players who join later, stays after a restart, a line with `§` or control characters shows `!?`, and the sign drops as an item when its block (below or behind) goes.
44. Cauldrons go down like other blocks; a water bucket fills one (an empty bucket back in survival), a glass bottle takes a level and gives a water bottle (one bottle used up in survival; dropped above the cauldron when the inventory is full), leather armour loses its dye for a level, a comparator behind a cauldron gives its level (0 to 3), a burning player standing in the water is put out for a level, and a pickaxe breaks a cauldron into its item.
45. A dragon egg falls when nothing holds it (through water, dropping as an item onto a torch); right-clicking or hitting it moves it to a random free spot up to 15 blocks away and 7 up or down (others see it vanish and appear), and it falls again from there if that spot is in the air.
46. Ender chests face the player and open a 27-slot "Ender Chest" window (not under a solid block; glass or a slab above is fine); what a player puts in one is in every ender chest for that player (and only for that player) and survives a relog, a restart and death; other players see and hear the lid open and close; breaking one gives eight obsidian with a pickaxe (the ender chest itself with silk touch, nothing by hand), and a player whose ender chest is broken or who walks more than 8 blocks away has the window closed.
47. Right-clicking an enchanting table opens the enchanting GUI (`S2D` type 4); putting in a tool, armour piece or book shows three level offers (`S31`, raised by up to 15 unblocked bookshelves around it), and clicking an option (`C11`) enchants the item (books become enchanted books) and deducts the levels.
48. Anvils face the player when placed, keep their damage level when dropped, fall like sand (hurting players below, damaging or shattering the anvil, and playing the land sound), and open the repair GUI (`S2D` type 8) to repair tools with materials or matching items, combine enchantments and enchanted books, rename items (`MC|ItemName`), enforce the 40-level limit (except in creative), deduct levels, and damage/shatter the anvil on use.

Expected limitations (not bugs at the current stage):
- Edits whose reactions would read power from detector rails and other unported sources are refused.
- Edits next to blocks that are not ported yet (rails, hoppers...) are refused; water and lava wait at such blocks instead of flowing past them.
- Saplings do not grow (tree generation): their random ticks are not ported yet. Fire that would light TNT or a nether portal waits (neither is ported). Bone meal does nothing. Cauldrons do not fill in the rain (there is no weather yet).
- Right-clicking a bed does nothing: sleeping (`onBlockActivated`, `EntityPlayer.sleepInBedAt`, the bed spawn, skipping the night, beds exploding in the Nether and the End) is not ported yet.
- In survival, redstone ore and other blocks whose drops are not ported yet cannot be broken: they come back.
- A dragon egg whose teleport would reach a chunk that is not loaded (vanilla would load or generate it) stays where it is.
- A dispenser holding arrows, eggs, snowballs, bottles o' enchanting, splash potions, spawn eggs, fireworks, fire charges, boats, buckets, flint and steel, bone meal, TNT, armour or minecarts waits instead of firing when the random slot it would pick holds one; a dropper waits in front of a hopper, brewing stand or beacon.

When the user reports a problem, ask for what they did, what they saw, and the server window output (`ERROR`/`WARN` lines, or everything after a crash).
