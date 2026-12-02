---
tags: [checklist, migration, roadmap, rust-migration]
status: ready
layer: plan
module: workspace
---

# 06 — Migration Checklist

Linked from [[00_Index]]. Follow **Phase A (Vertical Slice MVP)** first to reach a playable client login as early as possible, then expand incrementally in **Phase B**. Check off `[x]` **only** after `cargo test` and `cargo clippy` pass for that unit (zero stubs / `todo!()`).

---

## Phase A: Vertical Slice MVP (First Client Login & Walkable Flat World)

### Stage A0: Workspace Setup
- [x] Convert root `Cargo.toml` into `[workspace]` with `crates/{mc-core, mc-protocol, mc-network, mc-storage, mc-world, mc-mod-api, mc-server}`
- [x] Configure shared workspace dependencies (`tokio`, `bytes`, `serde`, `serde_json`, `flate2`, `rsa`, `aes`, `cfb8`, `sha1`, `num-bigint`, `uuid`, `tracing`, `clap`, `thiserror`)
- [x] Verify `cargo check --workspace` and `cargo clippy --workspace --all-targets` pass
  - *Notes (Milestone 1):* `S21`/`S26` zlib and NBT GZIP use `flate2` with the pure-Rust `zlib-rs` backend (no C toolchain). The catalog also pins `rustc-hash`, `rayon`, `rand`, `tracing-subscriber`. Crates opt into catalog entries in the milestone that first uses them (`cargo::unused_dependencies` stays `warn`), and `crates/mc-server/tests/crate_dag.rs` enforces the crate DAG.

### Stage A1: `mc-core` (MVP Subset — `[[04_Modules/Core_and_NBT]]`)
- [x] Implement `ResourceLocation`, `MinecraftError` / `ReportedException`, `Util`, `StringUtils`
- [x] Implement binary NBT (`TAG_End`..`TAG_Int_Array`), `NBTSizeTracker` (`bits / 8`), `CompressedStreamTools` (GZIP)
- [x] Implement `IChatComponent`, `ChatStyle`, `ClickEvent`, `HoverEvent`, `EnumChatFormatting`, `ChatAllowedCharacters`
- [x] Implement `CryptManager` (RSA-1024 PKCS1, `AES/CFB8/NoPadding` with IV=key, `BigInt` signed SHA-1 hex hash)
- [x] Pass `mc-core` MVP golden tests (SHA-1 signed hex, NBT size tracker, chat JSON) in [[05_Testing_and_Verification]]
- [x] Implement `JavaRandom` (48-bit LCG, fdlibm `StrictMath.log` for `nextGaussian`), `MathHelper` (`65536`-entry `SIN_TABLE`, `floor_double`, `bucketInt`, power-of-two/angle helpers), `Vec3`, `AxisAlignedBB` (incl. `calculateIntercept`), `ChunkCoordinates`, `ChunkPosition`, `ChunkCoordIntPair` *(pulled forward from B1 for Phase A milestone 2)*
  - *Notes (Milestone 2):* expected values are generated from the vanilla classes by `tools/golden-java/McCoreGolden.java` into `crates/mc-core/tests/golden/vectors.rs` (22 parity suites: Random/Gaussian/StrictMath.log streams, full `SIN_TABLE`, Java number formatting, modified UTF-8, NBT byte-for-byte round trip + tracker totals, chat JSON/formatted text, RSA/X.509 interop, AES/CFB8, offline UUIDs). The NBT reader is iterative so 512-level nesting cannot overflow worker stacks. Documented parity limits (display-only or never produced by vanilla): compound entry order is insertion order rather than Java `HashMap` order; chat JSON parsing is strict JSON (Gson is lenient); unpaired UTF-16 surrogates become U+FFFD; translation literals like `%5%` are rejected.

### Stage A2: `mc-protocol` (MVP Subset — `[[04_Modules/Protocol_and_Codec]]`)
- [x] Implement `PacketBuffer` (`VarInt`, `String` byte/char limits, GZIP NBT) and VarInt frame splitter/prepender (`<= 3` byte header / `2 MiB - 1` max, trailing-bytes check)
- [x] Implement `AesCfb8` streaming encryptor/decryptor
- [x] Implement `EnumConnectionState` (`HANDSHAKING=-1`, `PLAY=0`, `STATUS=1`, `LOGIN=2`), `ServerStatusResponse` JSON, and Legacy `0xFE` ping
- [x] Implement Handshake (`C00`), Status (`C00`, `C01`, `S00`, `S01`), and Login (`C00`, `C01`, `S00`, `S01`, `S02`) packets
- [x] Implement minimum Play packets for spawn & movement: `S00KeepAlive`, `S01JoinGame`, `S03TimeUpdate`, `S05SpawnPosition`, `S08PlayerPosLook`, `S21ChunkData`, `S26MapChunkBulk`, `S38PlayerListItem`, `S39PlayerAbilities`, `S3FCustomPayload`, `S40Disconnect`, `C00KeepAlive`, `C03..C06Player*`, `C15ClientSettings`, `C17CustomPayload`
- [x] Pass `mc-protocol` MVP golden tests in [[05_Testing_and_Verification]]
  - *Notes (Milestone 3):*
    - **Golden vectors.** `tools/golden-java/McProtocolGolden.java` runs the vanilla `PacketBuffer`, `MessageDeserializer2`/`MessageSerializer2`, packet classes, `PingResponseHandler` and `CryptManager` to produce `crates/mc-protocol/tests/golden/vectors.rs`. It has 12 suites:
      - VarInt bytes and errors;
      - string read/write, including JDK malformed-UTF-8 replacement;
      - frame split and prepend;
      - byte-exact encode/decode of 47 packets;
      - decoder outcomes: bad id, trailing bytes, negative enum indices;
      - `S21`/`S26` client-side inflate and slicing;
      - tagged `ItemStack` decode;
      - legacy ping replies;
      - the AES/CFB8 stream.
    - **Pulled forward from B2.** All 24 serverbound Play packets (`C00`..`C17`) and the `ItemStack` wire codec are implemented, so a vanilla client never gets `Bad packet id`. `S02Chat` is implemented as well.
    - **String decoding.** `readStringFromBuffer` uses a port of the JDK UTF-8 decoder, because `from_utf8_lossy` emits a different number of U+FFFD characters for encoded surrogates and out-of-range 4-byte sequences.
    - **Chunk inflate.** `chunk::inflate` zero-fills the buffer tail explicitly, because zlib-rs uses spare output space as scratch.
    - **Deliberate deviations:**
      - `S3F` payloads over 65535 bytes are rejected; vanilla truncates the `short` length and desynchronises the client.
      - Client-side decoders (`S02LoginSuccess` UUID, status JSON) are strict where Gson/`UUID.fromString` are lenient.

### Stage A3: `mc-network` (`[[04_Modules/Network_Transport]]`)
- [x] Implement `NetworkSystem` Tokio TCP listener (`IP_TOS=24`, `30s` read timeout) and `PingResponseHandler` pre-frame hook
- [x] Implement per-connection async IO loop with immediate priority transition on `C00Handshake`
- [x] Implement `NetHandlerStatusServer` and `NetHandlerLoginServer` (600-tick login timeout, RSA/AES activation, offline MD5 UUID, async Mojang `hasJoined` verifier)
- [x] Implement `AdmissionGuard` trait & `PlaySessionHandle` handoff (`tx`/`rx` channels)
  - *Notes (Milestone 4):*
    - **Pluggable server facts.** The server plugs in through the `StatusProvider`, `AdmissionGuard` and `SessionService` traits, so `mc-network` depends only on `mc-core` and `mc-protocol`.
    - **Play handoff.** Logged-in players arrive as `NewPlayerSession`:
      - an ordered `InboundEvent` receiver whose last event is always `Disconnected(reason)`, with the vanilla `disconnect.*` reasons;
      - a cloneable `PlayConnection` handle, backed by a writer task that coalesces each tick's packets into one encrypted write.
    - **Error paths follow vanilla.**
      - Decode failures and failures in priority packets close the connection silently.
      - Failures in `C00PacketLoginStart`/`C01PacketEncryptionResponse` send a PLAY-id `S40 "Internal server error"`.
      - Version mismatch, auth failure, admission refusal and the login timeout send a login `S00` with the vanilla text.
    - **`serverId` is `""`**, as in 1.7.10.
    - **Mojang `hasJoined`.** Uses authlib's query encoding and keeps the login name. An empty body or an `error` response means an invalid session; transport or JSON failures mean "servers are down".
    - **Tests.** 14 end-to-end tests run on real sockets:
      - legacy ping, status, offline and online login (encrypted `S02` and PLAY traffic, `hasJoined` hash);
      - wrong nonce, failed and unavailable auth, version mismatch, admission, login and read timeouts;
      - kicks, including while the inbound queue is full.
    - **Deliberate hardening** (from the Antigravity review):
      - RSA decryption runs on `spawn_blocking`.
      - A socket write stalled for the read timeout disconnects with `disconnect.timeout`.
      - Inbound PLAY packets are bounded (`inbound_capacity`) instead of vanilla's unbounded queue.
      - A kick is honoured while the reader waits on a full inbound queue.
    - **Other changes.** `GameProfile`/`ProfileProperty` were added to `mc-core`, because `mc-storage` (`usercache.json`) needs them too.

### Stage A4: `mc-server` (MVP — Live Client Spawn & Walk)
- [x] Implement minimal `server.properties` loader, CLI flags, `SIGINT`/`SIGTERM` shutdown, and `MinecraftServer` 20 TPS tick loop
- [x] Implement hardcoded flat chunk generator (`S21`/`S26` bedrock + dirt + grass) and minimal `NetHandlerPlayServer` (KeepAlive, `C03..C06` position tracking, `S08` eye-height `y + 1.62`, disconnect)
- [x] **Automated E2E check** (`crates/mc-server/tests/e2e.rs`): a protocol-5 test client against the real server covers status ping, offline login, the vanilla join packet order, 7x7 spawn chunks in spiral order, teleport confirmation, walking with chunk load/unload, health sync, keep-alive, a second player's join/leave broadcasts, an `Illegal stance` kick, and shutdown with "Server closed". A smoke run of the binary answers the legacy ping and writes `server.properties` with all defaults.
- [x] **MVP Milestone E2E Check:** Connect an unmodified vanilla **Minecraft 1.7.10** client (`protocol = 5`), verify Server List Ping, Login (offline & online mode), spawn onto the flat chunk, and walk around cleanly!
  - *Verified 2026-11-30 with a real vanilla 1.7.10 client in offline mode: join, spawn and walking work. Online-mode login is covered by the automated tests with a mocked session server; a live Mojang login has not been tried yet.*
  - *Notes (Milestone 5):*
    - **Join sequence.** `S01`, `MC|Brand`, `S05`, `S39`, `S09`, then the join chat to existing players, `S38` entries, `S08`, `S03`. Health and XP (`S06`/`S1F`) are synced on the first accepted move, as `onUpdateEntity` does.
    - **Not in Phase A** (Stage B6): saved player data, statistics, scoreboard, inventory (`S30`) and entity tracking (other players are listed but not visible).
    - **Tick loop.** `MinecraftServer.run` pacing, including the quirk that the 2000 ms clamp only applies together with the 15 s rate-limited warning.
    - **Status and admission.** Status refreshes every 5 s with a sample of up to 12 players. Admission checks the player limit both before `S02` and again on the tick thread. Bans and the whitelist need `mc-storage` (B3).
    - **Chunks.** Spiral queue and the 8-block move threshold follow `PlayerManager`. The view radius is clamped to `3..=20`, as in the code; the spec text said 15.
      - Each column caches its zlib payload as `Bytes`, compressed on `rayon` with a generation tag so stale results are dropped. A chunk that is not ready yet stays queued.
      - Up to 5 chunks per tick are sent as individual `S21` packets that reuse the cached bytes. Vanilla batches them into one `S26`; the client result is identical.
      - Unwatched columns outside the 128-block spawn square are unloaded, up to 100 per pass.
    - **Movement.** The teleport gate (with the 20-tick `S08` resend), the `-999` sentinel, and the stance and position kicks are implemented. Collision-based checks (moved wrongly/too quickly, flying) need entity physics (B5/B6).
    - **Hardening** (from the Antigravity review):
      - Non-finite coordinates are an illegal position; vanilla lets NaN through.
      - Packets from a kicked player are ignored.
      - The per-move chunk recomputation is no longer quadratic.
    - **Properties.** `server.properties` follows `java.util.Properties` (escapes, continuations, ISO-8859-1) and `PropertyManager` (invalid ints and missing keys are replaced by defaults and saved).
    - **Favicon.** `server-icon.png` (64x64) is sent as-is rather than re-encoded.

---

## Phase B: Incremental Expansion

### Stage B1: `mc-core` (Full — `[[04_Modules/Core_and_NBT]]`)
- [x] Implement `JavaRandom` and `MathHelper` core (`SIN_TABLE`, `floor_double`, `bucketInt`), `Vec3`, `AxisAlignedBB` — done in Stage A1 (see above)
- [ ] Implement `MovingObjectPosition`, `EnumFacing` / `Facing` / `Direction`, `WeightedRandom`, and the `MathHelper` string-parse helpers (`parseIntWithDefault*`, `parseDoubleWithDefault*`)
- [x] Implement `RegistryNamespaced`, `RegistryNamespacedDefaultedByKey` and `ObjectIntIdentityMap` (`mc-core::registry::NamespacedRegistry`: dense id `Vec` + name map, `minecraft:` namespacing, default-key fallback)
- [ ] Implement `IntHashMap` and `LongHashMap` equivalents (only where iteration order is observable; otherwise `FxHashMap`)
- [ ] Implement `JsonToNBT` SNBT parser, `Profiler`, and `CrashReport`
- [ ] Pass all remaining `mc-core` golden tests from [[05_Testing_and_Verification]]

### Stage B2: `mc-protocol` (Full — `[[04_Modules/Protocol_and_Codec]]`)
- [x] Implement `PacketBuffer` `ItemStack` wire codec (`ItemStackWire`) — done in Stage A2
- [x] Apply the `isDamageable() || getShareTag()` tag filter when building `ItemStackWire` from world items (`ItemStack::to_wire` with the extracted item registry)
- [x] Implement the `DataWatcher` wire codec (`mc-core::data_watcher` model with Java `HashMap` iteration order and the initially-watched quirk; `mc-protocol` `write_metadata`/`read_metadata`)
- [x] Implement Play `C07..C14`, `C16` and `S02` — done in Stage A2
- [x] Implement `S22MultiBlockChange`, `S23BlockChange`, `S28Effect` and `S29SoundEffect` (byte-exact golden cases, including the sound pitch clamp and coordinate truncation)
- [x] Implement `S2FSetSlot` and `S30WindowItems` (byte-exact golden cases in `McProtocolGolden`, including a negative stack size)
- [x] Implement `S04`, `S0B`, `S0C`, `S13`..`S19`, `S1C`, `S20` (byte-exact golden cases, including `S0C` with profile properties and metadata in `HashMap` order)
- [x] Play `S0D` (collect item), `S0E` (spawn object, with the clamped 1/8000 velocity when the data is positive) and `S12` (entity velocity), golden-tested against the Java packets
- [ ] Implement remaining Play `S07`, `S0A`, `S0F..S11`, `S1A..S1B`, `S1D..S1E`, `S24..S25`, `S27`, `S2A..S2E`, `S31..S37`, `S3A..S3E` packets (all 99 wire packets complete)
- [ ] Pass all `mc-protocol` golden tests from [[05_Testing_and_Verification]]

### Stage B3: `mc-storage` (`[[04_Modules/Storage_and_Anvil]]`)
- [x] Implement `NibbleArray` (4-bit even/odd nibble packing) and `ExtendedBlockStorage` (`y<<8 | z<<4 | x`)
- [x] Implement `RegionFile` (8 KiB header, first-fit 4 KiB sector allocator, `< 256` sector cap, zlib/gzip chunk IO) & `RegionFileCache` (256-file eviction cap)
  - *Notes (B3 step 1):*
    - **Golden vectors.** `tools/golden-java/McStorageGolden.java` checks:
      - `NibbleArray` packing;
      - `ExtendedBlockStorage` reference counts against the real block registry (unregistered ids count as air);
      - the sector allocator: the final region file after 120 random writes is byte-identical to vanilla, timestamps aside;
      - reading a chunk vanilla wrote through `DeflaterOutputStream`.
    - **Section design.** `ChunkSection` takes block properties through the `BlockLookup` trait, so `mc-storage` stays independent of `mc-world`. The raw `ChunkSection::from_arrays` rebuild is in place; the `ChunkBlob` NBT mapping is the next item.
    - **Corrections to the spec, from the code:**
      - Vanilla does not pad the sector tail of a record.
      - For a file length that is not a multiple of 4 KiB, vanilla writes the padding zeros at the *start* of the file, over the offset table.
    - **Deliberate deviations** (no reachable case differs for a well-formed file):
      - Unaligned files are padded at the end.
      - A file holding only the offset table is completed instead of throwing.
      - Corrupt or negative offset entries are treated as absent on write instead of freeing header sectors.
      - Record data is written before its header entry.
      - Decompression is capped at 128 MiB per chunk.
      - Short nibble arrays from corrupt saves are rejected.
- [x] Implement `AnvilChunkLoader` DTOs (`ChunkBlob`) + async background write queue + pending-chunk read-through cache
  - *Notes:*
    - **`ChunkBlob` codec** (`mc-storage::anvil`). Writes the vanilla `Level` layout:
      - `V`, `xPos`, `zPos`, `LastUpdate`, `HeightMap`, `TerrainPopulated`, `LightPopulated`, `InhabitedTime`;
      - `Sections` with `Y`, `Blocks`, `Add?`, `Data`, `BlockLight`, `SkyLight` (zeros without sky);
      - `Biomes`.

      Entities, tile entities and `TileTicks` are carried as raw NBT so vanilla data survives.
    - **Read rules.** "missing level/block data, skipping" behave as in vanilla. A record in the wrong location is relocated properly (vanilla writes the fix into the wrong compound). Malformed sections (bad `Y`, wrong array sizes) are rejected instead of failing later.
    - **I/O.** `NibbleArray`/`ChunkSection` moved to `mc-core::chunk`, since both `mc-world` and `mc-storage` need them. The server's `Chunk IO Thread`:
      - loads from region files, using a queued save first if there is one;
      - generates missing chunks;
      - serializes and writes saves behind the tick thread, after checking the session lock.
    - **Saving.** Chunks are saved on unload (modified only), every 900 ticks and at shutdown.
    - **Deviation** (from the Antigravity review): a chunk whose record cannot be read is replaced in memory by a generated chunk, but that chunk is not written back unless gameplay changes it. Vanilla overwrites the damaged record on the next save.
    - **Not covered:** no Java golden for `Level` NBT. The MCP sample world has no region files, and `writeChunkToNBT` needs a live `World`. The format is checked against `AnvilChunkLoader.java` and by round-trip tests.
- [x] Implement `SaveHandler` (`session.lock`, `level.dat` atomic rotation, `playerdata/<uuid>.dat`) and the `WorldInfo` DTO
  - *Notes (B3 step 2):*
    - **Golden vectors.** `WorldInfo` read/write matches vanilla `new WorldInfo(nbt).getNBTTagCompound()` for 4 inputs:
      - an empty compound;
      - legacy `DEFAULT` without a version, which becomes `default_1_1`;
      - a full compound with custom game rules and a `Player` tag;
      - `LARGEBIOMES`.
    - **Server wiring.**
      - Player data is loaded on join and saved on leave, every 900 ticks and on shutdown, together with `level.dat` (time, spawn, `doDaylightCycle`).
      - A new world is recorded as `flat`, because Phase A only generates superflat terrain.
      - Disk writes go through a background `File IO Thread`. Queued saves are visible to reads, so a quick re-login sees the newest state; entries are tracked by sequence number, so NaN values cannot pin them.
    - **Player NBT.** Saving keeps every key this server does not simulate yet (inventory, attributes, effects, bed spawn, ender chest). New players get the full vanilla key set. 3 end-to-end tests cover relog, restart, preservation of unmodelled data and duplicate login.
    - **Deliberate deviations** (from the Antigravity review):
      - A second login saves and removes the old session before reading the file. Vanilla reads first, so the new session can see stale data and the old session's later save can overwrite it.
      - Unreadable `level.dat` *and* `level.dat_old` abort startup. Vanilla silently creates a new world and rotates the damaged files away.
      - A player saved in the Nether or End starts at the overworld spawn, because only the overworld exists yet.
      - A non-finite saved rotation becomes `0`.
- [ ] Implement `MapStorage` / `MapData` (`data/idcounts.dat`, `data/map_<id>.dat`)
- [x] Implement `UserList*` (`ops.json`, `whitelist.json`, `banned-players.json`, `banned-ips.json`) and `PlayerProfileCache` (`usercache.json`)
  - *Notes (B3 step 3):*
    - **Golden vectors.** The files vanilla writes (Gson pretty printing, HTML-safe escapes, `yyyy-MM-dd HH:mm:ss Z` dates, `forever`) and `usercache.json` (compact JSON, most recent first) are reproduced byte-for-byte, and vanilla files read back to the same entries.
    - **Server wiring.**
      - Login admission follows `allowUserToConnect`: ban (with expiry date), whitelist (operators bypass it), IP ban, player limit.
      - Missing lists are created at startup, and a list file that is not a JSON array aborts startup, as vanilla's Gson does.
      - The profile cache drives the `multiplayer.player.joined.renamed` message.
    - **Dates.** Written in UTC; any `+HHMM` offset is accepted when reading. Implemented in `mc-core::java_date` with `Calendar.add(MONTH)` clamping, with fields bounded against overflow.
    - **Deliberate deviations:**
      - An expired player ban admits the player. Vanilla hits a `NullPointerException` ("Internal server error") because `isBanned` ignores expiry while `getEntry` deletes the entry.
      - `usercache.json` is saved on shutdown. 1.7.10 only writes it after a name lookup, which needs commands.
      - A rename updates both cache maps; vanilla keeps the stale name in its by-id map.
      - IP keys are the socket IP text, which fixes vanilla's IPv6 truncation at the first `:`.
    - **Not yet:** editing lists in-game (`/op`, `/ban`, `/whitelist` arrive with the commands in B6). Edit the JSON files and restart.
- [ ] Implement `StatisticsFile` (`stats/<uuid>.json`) and `PreYggdrasilConverter` (legacy `*.txt` lists)
- [ ] Pass all `mc-storage` golden tests (and test loading an existing 1.7.10 save directory)

### Stage B4: `mc-mod-api` (`[[04_Modules/Server_Runtime_and_Modding]]`)
- [ ] Implement `ContentRegistrar` (owned / `Cow` names so runtime-loaded mods can register without `&'static` data; materials and free-id allocation already exist on `BlockRegistry`) with dual `Vec<BlockFastProps>` hot-path table (`is_solid`, `is_opaque`, `light_opacity`, `light_value`, `hardness`, `blocks_movement`, `is_liquid`, `tick_randomly`) + cold `Vec<Arc<dyn BlockBehavior>>` / item / entity / tile-entity / biome / recipe registries (`>= 176` / `>= 4096`)
- [ ] Implement cancellable `EventBus` (`BlockBreak`, `BlockPlace`, `PlayerInteract`, `EntitySpawn`, `EntityDamage`, `ServerChat`, `PlayerJoin/Quit`, `Tick`)
- [ ] Implement `CustomPayloadRouter` (`MC|*` vanilla channels + arbitrary mod channels)
- [ ] Implement `ExtraDataMap` attachments on `Entity`, `TileEntity`, `Chunk`, `WorldServer`

### Stage B5: `mc-world` (Incremental — `[[04_Modules/World_Blocks_and_Items]]` & `[[04_Modules/World_Simulation_and_Gen]]`)
- [x] Register the vanilla blocks with their properties: `mc-world::block::BlockRegistry::vanilla()` fills the per-id `BlockFastProps` table and the cold `BlockDef`s
  - *Notes:*
    - **Source of the data.** The table `crates/mc-world/src/block/vanilla.rs` is extracted by `tools/golden-java/McWorldBlocks.java` from the registered 1.7.10 objects after `Bootstrap.register()`, so no value is typed by hand. It covers 171 blocks and 34 materials:
      - names and unlocalized names;
      - material flags;
      - hardness and resistance (as raw float bits);
      - light opacity and value;
      - cube, normal-cube and render flags;
      - default bounds;
      - sound type, item class and metadata pass-through;
      - the behaviour hooks each Java class overrides (`onBlockPlaced`, `updateTick`, ...).
    - **Open ids.** Unregistered ids read as air (the defaulted registry), and mods can register further ids up to 4095.
- [ ] Implement block behaviours (`dyn BlockBehavior` per Java class: placement orientation, updates, drops, collision shapes), `BlockFire` flammability, `Items` `256..=2267`, `StatList`, `Dispenser` behaviors
- [ ] Port `Material`, core solid/transparent/gravity/crop/fluid blocks, `TileEntity*` (`20` vanilla IDs + NBT), redstone wire/repeaters/comparators/pistons, TNT
- [x] Item registry and the player inventory: `mc-world::item` (`ItemRegistry`, `ItemStack` NBT/wire rules) from `McWorldItems.java` (315 items, block item forms included), `mc-world::inventory` (`InventoryPlayer` NBT, `ContainerPlayer` layout, `detectAndSendChanges` cache)
  - *Notes:*
    - **Golden:** `McWorldInventoryGolden.java` runs the real `InventoryPlayer`/`ContainerPlayer` (on an `EntityPlayer` in an in-memory `World`). It checks NBT edge cases (unknown and item-less ids, negative damage, zero/negative counts, slots 36..99 and 104+, duplicates, non-compound `tag`, out-of-range `SelectedItemSlot`), the 45-slot layout, and the S30/S2F a listener receives at login and after edits. The test lives in `mc-server/tests/inventory_golden` because it needs the protocol codecs (the crate DAG forbids `mc-world -> mc-protocol`).
    - **Crafting grid not modelled:** slots 0..=4 of the window always read empty, because `CraftingManager` is not ported.
- [ ] Port `CraftingManager` and the `ContainerPlayer` 2x2 crafting grid/result (`onCraftMatrixChanged`, `SlotCrafting`, dropping the grid on close)
- [ ] Port the other `Item*` behaviours, `FurnaceRecipes`, `Enchantment*`, `Potion*` / `PotionHelper`, and the remaining `27` `Container*` / `Slot*` inventories (`C0E` window clicks, `C0D` close, `C0F` transactions, `S2D`/`S2E`/`S31`/`S32`)
- [ ] Port `BiomeGen*` (`0..=39` + mutated `+128`), `21` `GenLayer*` layers, `NoiseGenerator*`, `ChunkProviderGenerate` / `Hell` / `End` / `Flat`, carvers, and `MapGenStructure*`
- [x] Player visibility: `EntityTracker` / `EntityTrackerEntry` for players (range `min(512, viewDistance*16-16)`, frequency 2), the player `DataWatcher` (`Entity`/`EntityLivingBase`/`EntityPlayer` fields, health/absorption/score from NBT, sneak and sprint flags), the watched attributes (`maxHealth`, `movementSpeed` with the sprint modifier), arm swing (`C0A` -> `S0B`), head yaw and equipment (`S04`) from `onUpdateEntity`, `func_85172_a` after chunk sends, untracking on leave
  - *Notes:*
    - **Golden:** `McEntityGolden.java` builds `S0C`, the first `getChanged` `S1C`, the sneak/sprint `S1C` and the `S20` dirty sets from a real `EntityPlayer`, plus `multiplyBy32AndRound` for all six size classes.
    - **Movement:** the movement packet choice (`S15`/`S16`/`S17`, `S18` after 400 ticks or large deltas, forced every 60 updates) and `S19` are ported from `EntityTrackerEntry.updatePlayerList`. They are covered by the two-client e2e test, not by a golden vector, because a real tracker needs a running `MinecraftServer`.
    - **Fix found by this work:** the active chunk set and the tracker use the configured `view-distance` unclamped (`getRenderDistanceChunks`), as vanilla does.
    - **Deviations:**
      - The initial head yaw equals the body yaw; vanilla starts from a random value, which is corrected on the first update anyway.
      - `isAirBorne`, riding, leashes, sleeping, potion effects and velocity are not ported.
    - **Review (Antigravity):** the CRITICAL integer overflow on infinite client rotations is fixed with Java's wrapping `int` arithmetic. The claim that `onUpdateEntity` must run before the `hasMoved` gate was checked against `NetHandlerPlayServer` and rejected: it sits inside `if (hasMoved)`. Open performance note: visibility checks scan `chunk_queue` and the player list linearly, which is fine for tens of players and should become indexed lookups before large player counts.
- [ ] Port `Entity` / `EntityLivingBase` for the other entities, `EntityAITasks`, `PathNavigate`, `DamageSource`, `FoodStats`, item attribute modifiers, and the remaining `EntityTracker` rules (objects, mobs, velocity, attach)
- [x] Port `Chunk` storage: sections, biomes, `generateHeightMap`, `generateSkylightMap` (vertical pass), `getPrecipitationHeight`, `getTopSolidOrLiquidBlock`; superflat `FlatGeneratorInfo` / `ChunkProviderFlat.provideChunk` including the vanilla `yBase` quirk; and `createSpawnPosition` for superflat (same spawn as vanilla for a given seed, with the 1000-step walk)
- [x] Port the lighting engine: `updateLightByType` / `computeLightValue` / `updateAllLightTypes`, `get/setSavedLightValue` (World and Chunk, incl. section creation + `generateSkylightMap`), `relightBlock`, `propagateSkylightOcclusion`, `recheckGaps`, `func_150804_b`, `func_150809_p` / `func_150811_f` / `func_150801_a`, `enqueueRelightChecks`; server ticks the active chunks (`setActivePlayerChunksAndCheckLight` light part)
  - *Notes:*
    - **Exact port, not Starlight.** The vanilla engine is already iterative (fixed 32768-entry queue, packed 6-bit offsets, 17-block radius). The spec's Starlight-style suggestion would change light values that clients receive in `S21`, so `mc-world::light` reproduces vanilla line by line over a `ChunkMap` trait.
    - **Golden:** `McWorldLightGolden.java` runs a script on a real vanilla `World` (5x5 in-memory chunks): flat ground, a stone hill above y=63 with caves, roof, glass, water, ice, leaves, torches, glowstone, lava, jack-o'-lantern, removals (darkening), `relightBlock` on placement and removal, gap rechecks, `func_150809_p`, `enqueueRelightChecks`, updates near unloaded chunks and out-of-range `y`. All 8 snapshots match vanilla (height maps, light arrays, lighting flags, update return values).
    - **Vanilla quirk kept:** `queuedLightChecks` starts at 4096 and only the Nether generator resets it, so overworld chunks never run the gradual relight.
    - **Deviations:** vanilla `getBlock` loads a missing chunk synchronously. Here an unloaded chunk reads as air in three places: `func_150809_p`'s east/south neighbours, `enqueueRelightChecks` neighbours, and the active chunk set. The engine otherwise only runs where vanilla's own existence checks passed.
    - **Not yet used:** chunks are still sent without waiting for `func_150802_k` (ticked + populated + lit), because population (`ChunkProviderServer.populate`) is not ported. `func_150809_p` therefore only runs once population exists. The ambient cave sound in `func_147467_a` is part of the World simulation item.
- [x] Port block edits: `World.setBlock` / `Chunk.setBlockIDWithMetadata` (precipitation reset, section creation, `generateSkylightMap` above the height map, `relightBlock`, `propagateSkylightOcclusion`, unmasked metadata comparison, then `updateAllLightTypes`) and `ItemBlock.onItemUse` (snow/vine/tall grass/dead bush targeting, y=255 rule, `canPlaceEntityOnSide` with other players' boxes, `getMetadata` of `ItemBlock`/`ItemCloth`/`ItemMultiTexture`/`ItemColored`/`ItemLeaves`) in `mc-world::edit`
  - *Notes:*
    - **Golden:** `McWorldLightGolden` now also runs `World.setBlock` on the real `World` (towers, metadata over 15, new sections above the height map, glowstone, removals, out-of-range y). The snapshot hashes now cover block ids and metadata as well. All 9 snapshots match.
    - **No block behaviours yet.** An edit is refused (`edit::Unsupported`) when it would run any non-default Java callback:
      - on the placed block: placement checks, `onBlockPlaced`, `onBlockAdded`, `onBlockPlacedBy`, `onPostBlockPlaced`;
      - also refused: tile entities and comparator output;
      - on the replaced or harvested block: `onBlockPreDestroy`, `breakBlock`, `onBlockHarvested`, `onBlockDestroyedByPlayer`;
      - on any neighbour: `onNeighborBlockChange`, or the neighbour's chunk is not loaded.

      The callers then re-send the block, so the world never reaches a state vanilla could not.
- [x] Block behaviour framework and first batch: `mc-world::block::behavior` (`BlockBehavior` per Java class with `ports(hook)`, `BlockWorld`, per-id registration open to mods), `setBlockMetadataWithNotify`, behaviour calls in `setBlock` (`breakBlock` of the old block, `refuse_add` before `onBlockAdded`), `onBlockPlaced`/`onBlockPlacedBy`/`canPlaceBlockAt` in placement, `ItemSlab.onItemUse` (both merging paths) and the generic `use_item`; behaviours for logs (axis + leaf decay flags), hay, quartz pillars, leaves (decay flags), all 12 stairs (facing, upside down, model-block delegation), stone/wood slabs (top/bottom), pumpkins/jack-o'-lanterns (facing, solid-top rule, golem shapes refused), fences, panes
  - *Notes:*
    - **Golden:** `McWorldLightGolden` now also places items with `ItemStack.tryPlaceItemIntoWorld` and removes blocks like `ItemInWorldManager.removeBlock` on the real `World`. It covers 75 placements and removals across every behaviour above, including refused ones. Return values, stack sizes and 15 snapshots (blocks, metadata, light) all match vanilla.
    - **Data:** the stairs' model blocks, `isFullBlock` of slabs and the `ItemSlab` parameters are extracted by `McWorldBlocks` / `McWorldItems`.
    - **Bounds:** for slabs, fences and panes, `getCollisionBoundingBoxFromPool` uses the class's default bounds. Vanilla uses whatever bounds the shared block instance was last left with by `setBlockBoundsBasedOnState`, which depends on earlier collision checks.
    - **Golems:** a pumpkin that would complete a snow or iron golem is refused, because golems are not ported.
- [x] Scheduled block updates and liquids: `mc-world::tick::TickList` (`NextTickListEntry` `TreeSet` order, `HashSet` dedup with the redstone pairs as one block, the global entry-id counter incl. failed schedules, 1000 per tick, the `ArrayList` run order, re-scheduling for unloaded chunks), `TileTicks` save (entries within 2 blocks of the chunk, kept in the list) and load (`func_147446_b`), `notifyBlocksOfNeighborChange` dispatch, `onBlockAdded`, `setBlock` flags 1/2, `World.rand` in edits; `BlockLiquid` / `BlockDynamicLiquid` / `BlockStaticLiquid` (flow with the 4-step path search, sources, falling, settling, `setNotStationary`, lava hardening into obsidian/cobblestone/stone with the fizz sound)
  - *Notes:*
    - **Golden:** `McWorldLightGolden`'s `TestWorld` carries `WorldServer`'s tick-list code. It runs about 580 ticks of water and lava (seeded `World.rand`: lava's random speed-up and the fizz pitch), including a removed source, a hole and still water woken by a neighbour. All 20 snapshots match.
    - **Deferred ticks:** a scheduled update whose block, or any block within its reach (2 for liquids), needs behaviour that is not ported is not run. It is scheduled again after the block's tick rate, so liquids wait at torches, plants, redstone and similar blocks.
    - **Not ported here:**
      - items washed away by water vanish (no item entities);
      - still lava's fire spreading needs random ticks;
      - `scheduledUpdatesAreImmediate` (world generation) is not used.
- [x] Block collision geometry: `mc-world::collision` (`CollisionShape` per Java class in `BlockFastProps`, `addCollisionBoxesToList` for every vanilla block: cactus, cake, carpet, snow layers, soul sand, cauldron, hopper, brewing stand, end portal frame, fences/fence gates/walls/panes with their neighbour rules, stairs with corner pieces, slabs, doors (both halves), ladders, trapdoors, skulls, cocoa, piston bases and heads, lily pads and boats) and the block part of `World.getCollidingBoundingBoxes` (scan order, unloaded columns skipped, stone outside the ±30M border)
  - *Notes:*
    - **Golden:** `McCollisionGolden.java` writes every registered block with every metadata value into a real `World`, plus random patches of neighbour-dependent blocks and stacked doors, and records 6245 `getCollidingBoundingBoxes` queries. Box counts and the exact `double` bits of every box, in vanilla order, all match.
    - **Shared bounds:** vanilla blocks keep mutable bounds on the shared block instance. Where a collision box reads bounds another call left behind (chests, anvils, ladders with metadata outside 2..5), the constructor bounds are used, which is what a server that never ray-traces those blocks has.
    - **Not here:** entity boxes in `getCollidingBoundingBoxes` and `Entity.moveEntity` come with entity physics.
- [x] Entity physics and item entity simulation: `mc-world::entity` (`Entity` base state, NBT and watcher objects 0/1), `entity::physics` (`moveEntity` with the sneak edge guard and step-up, `doBlockCollisions` for cobweb, soul sand, cactus and cauldrons, `pushOutOfBlocks`, `handleMaterialAcceleration` with `BlockLiquid.getFlowVector`, `handleLavaMovement`, fire and lava damage), `World.isBlockFullCube`, `entity::item::EntityItem` (gravity, bounce, friction, lava bounce, merging, despawn at 6000, health, NBT `Item`/`Health`/`Age`/`Owner`/`Thrower`, watched stack 10), `entity::list::EntityList` (`loadedEntityList` tick order, the sixteen per-chunk lists and their query order, `spawnEntityInWorld`, `updateEntityWithOptionalForce` with the 32-block loaded check and chunk moves, chunk load/unload)
  - *Notes:*
    - **Golden:** `McEntityItemGolden.java` ticks 36 real `EntityItem`s with `World.updateEntities` for 300 ticks: merging (equal stacks, sub-types, tags, the 64 limit, a second wave), stone/ice/packed ice/soul sand friction, a water channel with every flow level and falling water, a still pool, lava, fire, burning items put out by cauldrons, cactus, cobweb, items stuck in stone, a slab, stairs and a solid box, the void, despawning and a throw across chunk borders. Every entity's position, motion, flags, age, pickup delay, stack size, health, fire, tick count and fall distance after every tick, the sounds, and the final `writeToNBTOptional` (plus reading it back) match. `McCollisionGolden` also checks `isBlockFullCube` for every block and metadata value.
    - **Vanilla quirks kept:** an item entity without a stack (unknown item in a save) acts as one stone and is never removed for it; the first tick in fire only sets `fire` to 1 for a fresh entity; changing the watched stack in place (pickup) is not sent until the next `setEntityItemStack`.
    - **Not ported here:** entity boxes in `getCollidingBoundingBoxes` (boats, minecarts), the walking branch of `moveEntity` (no walking entity is ported), pressure plates, tripwires and portals reacting to entities, rain in `isWet` (weather is not simulated), achievements on pickup. Next to a comparator a cauldron leaves a burning entity alone, because comparators are not ported. For blocks that keep the bounds a previous call left (fences), `isBlockFullCube` uses the bounds the block's own collision check leaves.
- [x] Item entities in the server: `World` holds the `EntityList` and ticks it after the block updates; ids come from one `Entity.nextEntityID` counter with the players; `EntityTracker` entries for items (range `min(64, viewDistance*16-16)`, frequency 20, velocity updates: `S0E` + `S1C` + `S12` on sight, moves, `S12` on velocity change, metadata, the per-player `destroyedItemsNetCache` flushed as `S13` before chunk sends); Q / ctrl-Q (`dropOneItem`) and creative drops (`func_146097_a`: eye height, look direction, the player's `rand` spread, 40-tick pickup delay, thrower); pickup in `onUpdateEntity` (`EntityItem.onCollideWithPlayer`: owner rule, `InventoryPlayer.addItemStackToInventory`, `random.pop`, `S0D` to the item's watchers, inventory resync); chunk `Entities` load and save (item entities join the world with their chunk; a chunk that has held entities is saved with every world save, as `hasEntities` does)
  - *Notes:*
    - **Golden:** `McWorldInventoryGolden` now also runs a script of `addItemStackToInventory` / `decrStackSize` calls (stacking, sub-types, tags, damaged and unbreakable tools, full inventories, creative, negative and zero sizes) on a real `InventoryPlayer`.
    - **e2e:** a player throws stone with Q, the other sees `S0E`/`S1C`/`S12`, walks onto it after the pickup delay and gets `S0D`, the stone and `S13`; a ctrl-Q stack survives a server restart.
    - **Deviations:** entity kinds that are not ported are kept as raw NBT in their chunk and written back after the item entities, so the order of a chunk's `Entities` list can change; item entries are updated after the player entries (vanilla updates them in `HashSet` order); achievements and the drop statistic are not ported.
- [x] Torches, ladders and block drops: `Block.dropBlockAsItem` (`quantityDropped` / `getItemDropped` / `damageDropped` per behaviour, the `rand.nextFloat()` chance draw, the 0.7 spread, `doTileDrops`), recorded by edits as `edit::BlockDrop` and spawned by the server as item entities with a 10-tick pickup delay; `BlockTorch` (placement on solid tops, fences, glass, walls and the sides of normal cubes, `onBlockAdded` facing, dropping when the support goes, `isBlockNormalCubeDefault`) and `BlockLadder` (placement, facing, dropping); water washing blocks away drops them (`func_149813_h`). Edits refuse when a block that does not stop movement nearby overrides drop hooks that are not ported
  - *Notes:*
    - **Golden:** `McWorldLightGolden` places torches on stone, glass, a fence, a wall, both slab halves and upside-down stairs, on wall sides and on a torch (refused), ladders from each side and from the top, then removes their supports and lets water wash two torches away. The snapshots and every dropped stack's position (`spawnEntityInWorld` recorded in the generator) match vanilla.
    - **e2e:** breaking the ground under a placed torch drops a torch item for the client; the building test places and breaks a torch.
    - **Not ported here:** the redstone torch (redstone), random ticks (a torch with metadata 0 only fixes itself when placed or when a neighbour changes).
- [x] Doors: `ItemDoor.onItemUse` / `placeDoorBlock` (top face only, facing from the yaw, hinge from the normal cubes and doors beside it, no entity check, no place sound) and `BlockDoor` (`getFullMetadata`, right-click opening of wooden doors with the 1003 effect for everyone but the player, iron doors consuming the click, both halves breaking together, the drop of the lower half, `onBlockHarvested` in creative). `harvest_block` takes the creative flag; edits record `playAuxSFXAtEntity` as `edit::AuxEffect`
  - *Notes:*
    - **Golden:** `McWorldLightGolden` places wooden and iron doors at four yaws, next to a wall and next to another door, refuses a side click, a slab below and a blocked top, opens and closes through both halves, clicks an iron door, and breaks upper and lower halves in survival and creative and the ground under a door. Snapshots, return values, drops and the 1003 effects (`IWorldAccess.playAuxSFX`) match vanilla.
    - **Redstone:** a door also opens with redstone power. Redstone is not ported, so a door with a block that can provide power within three blocks refuses to react (`BlockBehavior::refuse_reaction`), and edits that would make it react are refused; without one, `isBlockIndirectlyGettingPowered` is false, as vanilla computes it. A unit test covers the refusal.
    - **e2e:** one player places a wooden door, the other opens it with an empty hand; the first sees the effect and the open door.
- [x] Falling blocks: `BlockFalling` for sand (with its variant as the dropped damage) and gravel (flint chance), scheduled every 2 ticks after `onBlockAdded` / a neighbour change, falling as `EntityFallingBlock` when every chunk within 32 blocks is loaded and instantly otherwise; `EntityFallingBlock` (no base entity tick, the block removed on its first tick, landing through `canPlaceEntityOnSide` and `canFallBelow`, dropping itself as an item when it cannot land, the 100/600-tick limits, NBT `Tile`/`TileID`/`Data`/`Time`/`DropItem`/`HurtEntities`/`FallHurt*`); the world entity list holds several kinds (`WorldEntity`); the tracker spawns falling blocks with `S0E` type 70 (`block | metadata << 16`), range 160; chunks save and load them
  - *Notes:*
    - **Golden:** `McWorldLightGolden` now ticks its world's entities with `World.updateEntities`. Sand, red sand and gravel fall onto a roof, onto ice, as a stack of three, onto a torch (dropping as an item), into water, after the block under them is broken, and instantly where the 32-block neighbourhood is not loaded. Every spawn position, drop and snapshot matches vanilla.
    - **Checks:** a falling block's scheduled update is deferred (`BlockBehavior::refuse_tick`) when removing it or placing it where it lands would need behaviour that is not ported. Should the world change while it falls, it gives up before removing its block, or waits in the air instead of landing.
    - **Not ported here:** anvils and dragon eggs; falling blocks that hurt entities (anvils) or carry tile-entity data stay raw NBT in their chunk.
    - **e2e:** breaking the stone under placed sand shows the falling block (`S0E` 70) and the landed sand.
- [x] Plants: `BlockBush` (ground check on placement and on neighbour changes, `checkAndDropBlock` dropping the plant and clearing it with flag 2) for flowers (variant kept), saplings (type kept), tall grass and ferns (seeds 1 in 8, `quantityDroppedWithBonus`), dead bushes (sand, clay, dirt; no drop) and mushrooms (mycelium, podzol, or a full block below light 13 via `getFullBlockLightValue`; spreading in `updateTick`). Water now washes plants away with their drops
  - *Notes:*
    - **Golden:** `McWorldLightGolden` places every plant on grass, dirt, sand, clay, mycelium, podzol and stone (refusals included), removes their ground, runs 400 random-tick `updateTick`s on two mushrooms (new `update_tick` op), and lets water wash a row of plants away. Snapshots and every drop (flowers and saplings with their variant, seeds from tall grass) match vanilla.
    - **Not ported here:** random ticks themselves (the World simulation item), so plants only react to their neighbours for now; a sapling's growth into a tree (world generation); bone meal; shears.
- [ ] Port the remaining block behaviours behind `edit::Unsupported` (trapdoors, falling blocks, plants, snow, redstone, tile-entity blocks, `onBlockActivated` of the rest), lifting the refusals one block class at a time; many need scheduled ticks and dropped items first
- [x] Random ticks: `mc-world::random_tick` (`WorldServer.func_147456_g`: the active chunk set in Java `HashSet` iteration order with the table size kept across ticks, `ambientTickCountdown` and the cave ambience, `enqueueRelightChecks` and the chunk light tick, the lightning roll, water freezing via `isBlockFreezableNaturally`, three random ticks per section with randomly ticking blocks), `mc-world::biome` (the `BiomeGenBase` table from `McWorldBiomes.java`, `getFloatTemperature` with the temperature noise) and `mc-world::worldgen::noise` (`NoiseGeneratorSimplex`, `NoiseGeneratorPerlin`). Place sounds now come from the edits (`ItemBlock` / `ItemSlab`), as in vanilla
  - *Notes:*
    - **Golden:** `McWorldLightGolden` runs 1200 passes of a copy of `WorldServer.func_147456_g` on its world (the light check, cave ambience and freezing are vanilla's own code) with a player in chunk (0, 0) and an ice-plains chunk; snapshots, drops and all 214 sounds (place sounds and lava fizz included) match. `McWorldBiomes` checks 400 `getFloatTemperature` samples.
    - **Ported random ticks:** torches, flowers, saplings' ground check is in `BlockBush` (their growth is world generation), tall grass, dead bushes, mushrooms (spreading) and flowing water and lava. Blocks whose random `updateTick` is not ported (cocoa, saplings...) are skipped; the golden copy skips the same classes.
    - **Not ported here:** weather (no rain, so no lightning, snow layers or cauldrons filling); freezing in chunks whose biome is not generated yet (biome byte 255); `HashMap` bins that turn into trees (8+ chunks in one bucket) could visit chunks in another order.
- [x] Random-tick blocks, first batch: grass and mycelium (dying to dirt under opaque blocks in the dark, spreading onto plain dirt in the light), ice (melting into water), snow blocks and snow layers (melting; layers also drop when their support goes), leaves (decay through the 32x32x32 distance grid shared per block, sapling and apple drops with their chances); `World.getBlockLightValue` with neighbour brightness and `skylightSubtracted` from the time of day (`calculateSkylightSubtracted`)
  - *Notes:*
    - **Golden:** `McWorldLightGolden` checks `calculateSkylightSubtracted` at 960 times of day, runs these blocks' `updateTick` by day and by night (grass, mycelium, dirt, leaves with and without a log, ice, a snow block and a snow layer by glowstone), and its random-tick passes now tick them too. Mutations of grass spreading and dying, leaf decay, and ice and snow melting are all caught.
    - **Deviation:** a random tick whose reaction could reach an unloaded chunk is skipped (vanilla loads the chunk). Around players this only happens at the edge of the view distance.
    - **Not ported here:** snow-layer placement (`ItemSnow` stacking), survival harvesting of ice (water) and of snow and leaves with shears.
- [x] Farming: hoes (`ItemHoe` on grass and dirt with air above, tool wear with Unbreaking and `random.break` for survival players), farmland (wet from water within 4 blocks at its level or one up, drying out, turning to dirt when dry and unplanted or covered by a solid block, drops dirt), wheat, carrots and potatoes (`ItemSeeds` / `ItemSeedFood` on farmland, growth by light above the crop and the farmland around, seed and crop drops, poisonous potatoes), cactus (on sand, breaking with the 2001 effect when anything solid is beside it) and sugar cane (`ItemReed`, on grass, dirt or sand by water), both growing three high
  - *Notes:*
    - **Golden:** `McWorldLightGolden` hoes, plants and ticks a field by water and a dry plot, harvests grown crops, covers farmland, grows and breaks cactus and sugar cane on a real `World`; its random-tick passes now tick these blocks. Mutations of the wet check, drying, the planted check, the growth rate, the height cap, cactus breaking and the sugar cane water check are all caught.
    - **Not ported here:** trampling (`onFallenUpon` needs falling living entities), cactus contact damage (needs health), bone meal, stems (melons and pumpkins), rain wetting farmland (no weather yet).
- [x] Stems, melons and vines: pumpkin and melon stems (planted from their seeds on farmland, growing like crops, then setting a pumpkin or melon on a free side over farmland, dirt or grass, dropping seeds by age), melon blocks (three to seven slices, nine at most with fortune), vines (placed on the face of a solid block through `canPlaceBlockOnSide`, losing faces and falling with the ones hanging on them when their block goes, spreading up, down, sideways and round corners on random ticks)
  - *Notes:*
    - **Golden:** `McWorldLightGolden` plants and grows both stems by water, drops a melon with fortune 0, 3 and 10 (`dropBlockAsItem`), places vines on a wall, a pillar, a corner and under a ceiling, spreads them for many ticks and knocks their blocks away. Mutations of the fruit side, the seed drops, the melon cap, every vine spread branch, the crowding check and the face recheck are all caught.
    - **Fix:** the unported-behaviour check of a cactus or sugar cane column recursed between the column's blocks and overflowed the stack beside a column two or more high; columns are now walked once (`check_reactions`), with a unit test.
    - **Not ported here:** shears on vines (`harvestBlock`, survival), bone meal on stems.
- [x] Fire: `BlockFire` (the encouragement / flammability table, ageing, burning out, spreading up to four blocks up, burning blocks away, forever on netherrack, damper in humid biomes, faster at higher difficulty, the `doFireTick` rule), still lava setting fire around it, flint and steel and fire charges (`fire.ignite` with `Item.itemRand`, wear or use-up), nether portal frames recognised (`BlockPortal.Size`)
  - *Notes:*
    - **Golden:** `McWorldLightGolden` lights fires with both items, burns a house of planks, leaves, wool and logs on plains and in a jungle at three difficulties, ages fires beside a log and on netherrack, lets still lava set fire, and checks seven portal frames against `BlockPortal.Size`. Mutations of the table, the odds, humidity, difficulty, ageing, burning out, netherrack, the spread height and age, the portal checks and lava's walk are all caught. An e2e test lights a fire with flint and steel.
    - **Refused, not ported:** fire that would light TNT (`EntityTNTPrimed`) or a nether portal waits; no weather, so rain never puts fire out. Fire does not hurt players yet (no health).
    - **Change:** checking the reactions of a cactus, sugar cane or vine column, or of a fire going out, now only checks that the neighbours' reactions are ported, not what they set off in turn (fires and columns checking each other looped).
- [x] Ray tracing and buckets: `World.rayTraceBlocks` (`mc_world::raytrace`: the block walk, `canStopRayTrace`, `collisionRayTrace` with every class's selection bounds, the eight stair octants), `Item.getMovingObjectPositionFromPlayer`, `ItemBucket` (taking still water and lava, a stack of buckets filling one, pouring water and lava, washing away non-solid blocks, the Nether fizz), and `tryUseItem` for C08 with direction 255
  - *Notes:*
    - **Golden:** `McRayTraceGolden` traces about 22,000 rays through every block and metadata value, neighbour-dependent patches with liquids, doors, walls, fences, panes and vines, with every flag combination, against `World.rayTraceBlocks`. `McWorldLightGolden` runs `ItemBucket.onItemRightClick` for nine shots (sources, flowing water, the ground, tall grass, a wall, the sky, the edge of the reach). Mutations of the bounds, the stair octants, the liquid and gate checks, the miss result, the eye height, the reach and the bucket's targets are all caught. An e2e test pours and takes water with C08 direction 255.
    - **Refused, not ported:** a ray through a block whose vanilla bounds depend on an earlier call (a brewing stand or end portal frame after any collision check, a ladder, button or piston with impossible metadata), a nether portal (its bounds update writes metadata) or a moving piston (tile entity). The other items' `onItemRightClick` (bows, food, potions, boats...) are not ported yet.
- [x] Redstone power sources: `World` power queries (`getBlockPowerInput`, `getIndirectPowerLevelTo`, `isBlockIndirectlyGettingPowered`), levers (wall, floor and ceiling placement with the player's facing, flipping, dropping with their block), stone and wooden buttons (pressed for 20 / 30 ticks, a pressed wooden button let out by any entity but an arrow), redstone torches (going out on a powered block, powering the block above, burning out after eight toggles in 60 ticks with the fizz and its smoke's random draws, relit by a random tick), blocks of redstone, and doors opened and closed by power
  - *Notes:*
    - **Golden:** `McWorldLightGolden` places levers, buttons and torches on walls, floors and ceilings (and where they cannot go), flips and presses them, lets buttons come out, chains two torches, burns a torch out with twenty lever flips, relights it, opens iron doors with a lever, a torch, a block of redstone and a lever on a block next to a door's upper half, and breaks switches and their blocks. Mutations of the burnout count, window and random draws, the button delays, torch strong power, the power queries, lever facing, break notifications, the button's inherited metadata and the door's upper-half check are all caught. An e2e test places and flips a lever.
    - **Refused, not ported:** anything that would read power from a block whose power output is not ported (redstone dust, repeaters, comparators, pressure plates, tripwire hooks, detector rails, daylight sensors, trapped chests) within two blocks. A torch's "no power toward the block it is on" only shows through dust or comparators; it is ported but not observable yet.
    - **Infrastructure:** `BlockBehavior::{weak_power, strong_power, refuse_break, refuse_activate, on_entity_collided}`, `BlockWorld::{total_time, torch_toggles, check_notify}`; the server keeps the torch toggle list per world (in memory, like vanilla) and checks `refuse_activate` before a right click.
- [x] Redstone dust: `BlockRedstoneWire` (power from 15 down by one per block, up and down steps, the `canProvidePower` switch while it reads the power around it, powering the block it lies on and what it points into, dropping when its ground goes, on glowstone), the notification order of its `HashSet<ChunkPosition>` (Java 8 `HashMap` bucket order, table kept across updates), and `ItemRedstone` (on air next to the clicked face or in place of a thin snow layer, no sound)
  - *Notes:*
    - **Golden:** `McWorldLightGolden` lays dust from a lever and a torch, up a step and down, in three branches into iron and wooden doors (one door flapping open and shut during a single update, as in vanilla), on glowstone and over snow, on a block with a torch on its side, cuts it, breaks its ground, and closes opened wooden doors two blocks from a single wire in the set's iteration order. Mutations of the decrement, the hash spreading, the `canProvidePower` switch, the top-side power and glowstone are caught. Equivalent in 1.7.10 and so not observable: the set's growth (it is drained after every wire, never past seven entries), the source-height checks of `func_150175_a` (always called with the wire itself as source), the early return at 15, and repeater directions.
    - **Refusal:** a change to a wire network (placing, breaking or a neighbour change) checks every wire it can reach (up to 1024) and every block within two of them; repeaters and comparators are read for their facing but their own power output is not ported, so dust near them is refused.
- [x] Repeaters: `BlockRedstoneRepeater` / `BlockRedstoneDiode` (placed facing away from the player through `ItemReed`, now with `onBlockPlacedBy`; delays of 1 to 4 redstone ticks set by right clicks; input from behind with dust's level; locked by a powered repeater or comparator beside it; strong output into the block in front; scheduled updates with priorities -1, -2 and -3; dropping without ground; notifications when a powered one is broken)
  - *Notes:*
    - **Infrastructure:** `scheduleBlockUpdateWithPriority`, `isBlockTickScheduledThisTick` (the remaining entries of the running tick; the probe takes an entry id like vanilla's `new NextTickListEntry`), `notifyBlockOfNeighborChange`, `notifyBlocksOfNeighborChange` with a side left out, and `onBlockDestroyedByPlayer` after a player removes a block.
    - **Golden:** `McWorldLightGolden` builds repeater lines to doors, locks from both orientations, a lock switching in the same tick as its repeater, two levers flipped in one tick (the powered repeater's -2 update goes first), a pulse shorter than the delay, a repeater placed onto a powered input, one on glass, one losing its ground and a powered one broken, with a snapshot after every tick. Mutations of the delays, locks, the -2 priority, the turn-off schedule, placement facing and scheduling, output side, dust input and support are caught. Not observable in these scenes: the -3 priority (the repeaters are scheduled in that order anyway), the this-tick probe, the left-out side of the front notification (it is the repeater itself) and the extra notifications of a broken powered repeater.
    - **Refused, not ported:** comparators (their power output and tile entity) within two blocks of a repeater's reactions.
- [x] Trap doors and fence gates: `BlockTrapDoor` (on the side of an opaque full block, glowstone, a slab or stairs, high or low by the click, opened by hand and by power, dropping when its block goes) and `BlockFenceGate` (on a solid block, facing the placer, opening away from the player who opens it, opened and closed by power); `onBlockActivated` now gets the player's look, and items without their own `onItemUse` (sticks...) just do nothing
  - *Notes:*
    - **Golden:** `McWorldLightGolden` hangs trap doors on all four faces of a wall (low and high), on a slab, stairs and glowstone and not on glass or a top face, opens them by hand and with a lever, breaks their walls (also next to a powered lever), places gates at 0, 50, 90 and 180 degrees, not above a torch, opens them from both sides and with a lever. Mutations of the supports, facing, the high half, the power reactions, opening away from the player and the gate's ground are all caught.
    - **Not ported here:** pressure plates (they count entities on them: needs entity queries in the world view, items and falling blocks during entity physics and players), tripwire, comparators.
- [x] Pressure plates and entity queries: `BlockPressurePlate` (wooden: any entity; stone: living entities, i.e. players) and `BlockPressurePlateWeighted` (gold 15, iron 150: power from the entity count), on solid tops and fences, pressed by `onEntityCollidedWithBlock`, checked again after 20 / 10 ticks, clicks, power to the block below and around; `getEntitiesWithinAABB` through the world view's entity boxes (items and falling blocks as they move during the entity update, players from the server), and players' `doBlockCollisions` after each move packet (plates and wooden buttons)
  - *Notes:*
    - **Golden:** `McWorldLightGolden` now spawns real resting items (`spawn_item`, rand seeded per item) on a platform over chunk (0, 0), the only place entities update in its 5x5 world: wooden, stone (ignores items), gold and iron plates, a door beside the wooden plate, items merging on a gold plate, items despawning (plates come back up), a plate on a fence and on glass, a plate losing its fence; a snapshot every tick. Mutations of the sensitivity, the weighted formula and maximum, the sensitive box, tick rates, sounds, the re-check and the fence support are caught. An e2e test presses a plate by walking onto it.
    - **Deviation:** a player standing still on a plate placed under them presses it only once they move (vanilla's players also run block collisions on their own tick).
- [x] Pistons: block events (`addBlockEvent` with `WorldServer`'s two lists, run at the end of the world tick, `S24PacketBlockAction` to players within 64), `TileEntityPiston` (in its chunk, ticking after the entities, saved as `Piston` NBT, landing after two half steps, pushing items and falling blocks with `moveEntity`), `BlockPistonBase` (normal and sticky: facing from the placer incl. up and down when close, quasi-connectivity, twelve-block limit, destroyable blocks dropped, obsidian and tile-entity blocks immovable, sticky pull incl. catching a block still moving), `BlockPistonExtension` (the head: drops its piston when broken, removes it in creative) and `BlockPistonMoving` (collision box from the tile entity); `ItemPiston` (metadata 7); block tile entities are allowed where the behaviour models them
  - *Notes:*
    - **Golden:** `McProtocolGolden` gains `S24`. `McWorldLightGolden` now queues block events like `WorldServer` (`runBlockEvents` between scheduled updates and entities), compares the events sent and item positions (`checkItems`), and runs a piston scene on a platform over chunk (0, 0): pushing two blocks and an item, a sticky pull, thirteen blocks, obsidian, a torch destroyed, a downward piston placed from below, quasi-connectivity on a later neighbour change, a head broken by a player, a snapshot every tick. Mutations of the push limit, obsidian, destroyable blocks, the sticky pull, facing, quasi-connectivity, sounds, the tile entity's speed and the push distance are caught. Not observable here: the landing push (the item is already carried ahead). An e2e test flips a piston with a lever and sees `S24`.
    - **Refused / not ported:** pushing or pulling a block whose collision box while moving is not ported (slabs, stairs, fences, panes, walls...: their bounds depend on state); pushing players (their position is the client's).
- [x] Survival digging: `ItemInWorldManager`'s dig progress (`onBlockClicked` with the block's own hook, `updateBlockRemoving` once per tick in `EntityPlayerMP.onUpdate`, `blockRemoving` breaking at 70 % or waiting until due, `cancelDestroyingBlock`) as `mc_world::dig::DigState`; `S25PacketBlockBreakAnim` to the other players within 32 blocks; `getPlayerRelativeBlockHardness` / `getBreakSpeed` (tool speed, efficiency, in water without aqua affinity, off the ground) and `canHarvestBlock` with the tool classes (`ItemPickaxe` tiers, `ItemAxe`, `ItemSpade`, `ItemSword`, `ItemShears`; tool materials in the item table as `ITEM_TOOLS`); survival `tryHarvestBlock`: `onBlockDestroyed` wear (`damageItem` with unbreaking, the tool breaking with `random.break` to the others), `harvestBlock` with exhaustion, silk touch (`canSilkHarvest`, `createStackedBlock` of every class) and fortune, and the overrides of leaves, tall grass, dead bushes and vines (shears), ice (water left behind) and snow layers (snowballs); adventure exemption with the held tool; `foodExhaustionLevel` loaded and saved
  - *Notes:*
    - **Golden:** `McProtocolGolden` gains `S25`. `McWorldItems` writes `ITEM_TOOLS`, `McWorldBlocks` the `canSilkHarvest` / `createStackedBlock` overrides. `McWorldLightGolden` has a second, survival player (the miner) and a digging scene: the break speed and harvest rule of 22 blocks under 16 tools, in the air and with the eyes in or just above water (with and without aqua affinity), then harvests with their drops, tool damage, exhaustion and the world afterwards (a tool breaking, unbreaking, fortune, silk touch, shears, snow layers, ice leaving water). Mutations of efficiency, water, ground, the 30/100 divisor, tool materials, sword and shears speeds and wear, harvest tiers, eye height, exhaustion, silk touch, fortune and unbreaking are caught. `DigState` has unit tests for its timing; an e2e test digs grass by hand in survival (finished early, broken when due, cracks seen by the other player, dirt dropped).
    - **Refused / not ported:** blocks whose drops are not ported yet (ores: they drop experience; see the drops item below) and the `onBlockClicked` of note blocks, redstone ore, cake and dragon eggs; potion effects (haste, mining fatigue) and statistics. Exhaustion is only stored until food is ported.
- [x] Drops of the block classes whose only behaviour is what they drop: `BlockStone` (cobblestone), `BlockObsidian`, `BlockClay` (four clay balls), `BlockBookshelf` (three books), `BlockWeb` (string), `BlockDirt` (dirt for podzol), `BlockWood` / `BlockColored` / `BlockSandStone` / `BlockStoneBrick` / `BlockWall` (their metadata), `BlockGlass` / `BlockStainedGlass` / `BlockPackedIce` (nothing), `BlockGlowstone` (two to four dust, fortune up to four) and `BlockHugeMushroom` (up to two mushrooms)
  - *Notes:*
    - **Golden:** the digging scene of `McWorldLightGolden` harvests each of them with the right tool (glowstone with and without fortune, seven of each huge mushroom). Mutations of every rule are caught.
    - **Not ported:** carpets and redstone lamps (their other hooks are not ported, so they are refused anyway), ores and redstone ore (experience orbs come with experience).
- [ ] Port `World` simulation (reading `BlockFastProps` in $O(1)$), the remaining random-tick behaviours ( cocoa, fire, still lava's fire, saplings' trees), `SpawnerAnimals`, `Village*`, `Scoreboard`, structure generation and decoration for superflat features (`village`, `decoration`, `lake`, `dungeon`)
- [ ] Pass `GenLayer` and `Bootstrap` golden tests

### Stage B6: `mc-server` (Full — `[[04_Modules/Server_Runtime_and_Modding]]`)
- [ ] Implement `eula.txt` check, `server-icon.png` (`64x64`), `WorldServer` (dim `0, -1, 1`), `ChunkProviderServer` (`unloadQueuedChunks` cap `100`), `WorldManager`, `Teleporter`
- [ ] Implement full `ServerConfigurationManager`, `PlayerManager` (spiral loader, 5 chunks/tick bulk send, 1/2-63/64+ block batching), `ItemInWorldManager`
- [x] Handle `C09HeldItemChange` (hotbar range check + warning) and `C10CreativeInventoryAction` (creative only; vanilla slot/size/item checks; `itemDropThreshold` +20 per drop, decays by 1 per network tick); login sends `S09` with the saved selection, then `S30` + cursor `S2F` + changed slots (`addSelfToInternalCraftingInventory`); `detectAndSendChanges` runs every tick before chunk sending; `Inventory`/`SelectedItemSlot` load from and save to `playerdata`
  - *Notes:*
    - **Deviations:**
      - A creative drop (`slot < 0`) is thrown like vanilla's `dropPlayerItemWithRandomChoice` and gets the creative despawn age (4800).
      - A creative action into the crafting grid (slots 1..=4) is refused and the slot is re-sent empty. Vanilla stores the item and computes a recipe. A vanilla client never sends this, because the creative screen hides the grid.
      - `markPlayerActive` has no effect yet: there is no idle kick.
      - Equipment is not broadcast (`S04`), because other players are not tracked yet.
    - **Tests:** an e2e test covers creative placement echo, rejected stacks, C09, relog and the saved file.
- [x] Handle `C07PlayerDigging`, `C08PlayerBlockPlacement` and `C0BEntityAction` (sneaking) for building
  - *What is ported:*
    - **Breaking:** creative breaking via `onBlockClicked` -> `extinguishFire` (`S28` 1004) / `tryHarvestBlock`. The sword rule applies, others get the `S28` 2001 effect, and the breaker gets `S23`.
    - **Placing:** `ItemBlock` placement in every game mode. Creative restores the stack; otherwise the stack shrinks and an emptied slot is cleared. The place sound (`S29`) goes to players within 16 blocks.
    - **Checks:** the 6-block dig reach and 8-block place reach (`hasMoved`), `max-build-height` (rounded to 16, clamped 64..256) with the red `build.tooHigh` message, and spawn protection (`DedicatedServer.isBlockProtected`: no ops, op, or size <= 0 disables it).
    - **Vanilla resyncs:** both `S23` after a placement attempt, the `S23` after digging status 1/2, and the quantity-only inventory sync with the `S2F` when the client's stack differs. Q/ctrl-Q drop removes items from the selected slot.
    - **Block updates:** `PlayerInstance` batching once per tick sends `S23` for one change, `S22` for 2..63, and a non-continuous `S21` of the touched sections for 64. They go only to players that already have the chunk.
  - *Deviations:*
    - Survival and adventure digging is ported in its own item below.
    - Items with their own `onItemUse` / `onItemRightClick`, and blocks with `onBlockActivated` (unless sneaking with an item), do nothing.
    - Statistics (`objectUseStats`, `dropStat`) are not counted.
    - Updates go to every loaded chunk, not only `func_150802_k` chunks, matching how chunks are sent before population exists.
  - *Tests:* `mc-world::edit` unit tests, and an e2e test with two clients covering place, refused torch, break with the effect, and the batched update for the other player.
- [ ] Implement full `NetHandlerPlayServer` (all 24 `C*` packets, stance/speed/fly/reach anti-cheat, transaction resync, `MC|*` handlers) & `RConConsoleSource`
- [ ] Implement `CommandHandler`, `PlayerSelector` (`@p/@a/@r`), and all vanilla server commands
- [ ] Run full E2E integration test with an unmodified **Minecraft 1.7.10** client (`protocol = 5`) across gameplay, persistence, and mod hook smoke tests!
