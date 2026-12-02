---
tags: [module, mc-server, mc-mod-api, commands, play-handler, modding, rust-migration]
status: ready
layer: application
module: mc-server
---

# Module: `mc-server` & `mc-mod-api` (`Server_Runtime_and_Modding`)

Linked from [[00_Index]]. Related: [[01_Architecture_and_Stack]], [[03_External_Contracts]], [[04_Modules/Network_Transport]], [[04_Modules/World_Simulation_and_Gen]].

---

## 1. Responsibilities & Dependencies

`mc-server` (**82 Java files** mapped) + `mc-mod-api` (new modding extension layer) orchestrate the standalone headless server:
- `runtime`: `MinecraftServer` 20 TPS loop, standalone CLI + `server.properties` loader, `DemoWorldServer`/`DemoWorldManager` rules, `IUpdatePlayerListBox`.
- `world_host`: `WorldServer`, `WorldServerMulti` (shared `WorldInfo` via `DerivedWorldInfo` for Nether `-1` and End `1`), `WorldManager` (`IWorldAccess` -> packet broadcast bridge), `Teleporter` (Nether portal frame creation & 128-block search + coordinate scaling `×8` / `÷8`), `ChunkProviderServer`, `ServerScoreboard`.
- `player_mgmt`: `ServerConfigurationManager` (join/respawn/dimension-change/ban/op/whitelist checks), `PlayerManager` (spiral chunk loading + dirty block batching), `ItemInWorldManager` (block break progress, Creative instant-break, Adventure rules), `LowerStringMap`.
- `net_play`: `NetHandlerPlayServer` (all 24 serverbound PLAY packets, anti-cheat checks, `MC|*` payload dispatch).
- `commands`: `CommandHandler`, `ServerCommandManager`, `CommandBase`, `@p/@a/@r` target selector parser (`PlayerSelector`), and all 58+ server commands.
- `mc-mod-api`: future modding boundary (open registries, cancellable `EventBus`, `CustomPayload` channel router, `ExtraDataMap`).

---

## 2. Player Join, Chunk Streaming & Respawn (`ServerConfigurationManager`, `PlayerManager`)

### 2.1 Player Join Sequence (`ServerConfigurationManager.initializeConnectionToPlayer`, lines 99–174)
1. Lookup/update `PlayerProfileCache` (`usercache.json`); check if username changed (`renamed` chat message).
2. Read `playerdata/<uuid>.dat` (sets `dimension`, inventory, health, XP, potion effects, `Riding`).
3. Send initial PLAY packets in exact order:
   1. `S01PacketJoinGame` (`entityId`, `gamemode` with `| 8` if hardcore, `dimension`, `difficulty`, `maxPlayers`, `levelType`)
   2. `S3FPacketCustomPayload("MC|Brand", "vanilla".as_bytes())` (or mod-loader brand!)
   3. `S05PacketSpawnPosition(spawnX, spawnY, spawnZ)`
   4. `S39PacketPlayerAbilities`
   5. `S09PacketHeldItemChange(currentItem)`
   6. `StatisticsFile` achievements/stats sync (`S37PacketStatistics`)
   7. `ServerScoreboard` teams (`S3EPacketTeams`) & display objectives (`S3BPacketScoreboardObjective`, `S3DPacketDisplayScoreboard`, `S3CPacketUpdateScore`)
   8. Broadcast join message (`multiplayer.player.joined`, yellow) + `S38PacketPlayerListItem(name, true, ping)` to all players + existing players to newcomer
   9. `S08PacketPlayerPosLook(x, y + 1.62, z, yaw, pitch, false)`
   10. `S03PacketTimeUpdate` & weather (`S2BPacketChangeGameState(1 or 2)` if raining)
   11. Active `S1DPacketEntityEffect` packets + `S30PacketWindowItems` (`inventoryContainer`)
   12. Hydrate `Riding` vehicle if present in player NBT.

### 2.2 `PlayerManager`, Dirty Chunk Cache & Parallel `EntityTracker` (`PlayerManager.java`, `EntityTracker.java`)
- `view-distance` clamped `3..=15` (default `10`).
- **Spiral loading (`filterChunkLoadQueue`):** orders `loadedChunks` queue outward in a square spiral from player's current chunk `(cx, cz)`.
- **Dirty-Flag Compressed Chunk Cache & `rayon` Offload:** Each `Chunk` caches its serialized & `libdeflater`/`zlib-rs`-compressed `bytes::Bytes` payload. When any block, light, or biome changes, the chunk's dirty flag invalidates the cache; `rayon` workers re-serialize/compress off the 20 TPS tick thread, and `PlayerManager` clones the cached `bytes::Bytes` directly to joining/moving players (`S26PacketMapChunkBulk` / `S21PacketChunkData`, up to `5` chunks/tick).
- **Parallel Read-Only `EntityTracker` Pass:** Use `rayon` + `glam` SIMD distance checks over a read-only snapshot of entity positions and player watch sets to compute visibility enter/leave and movement deltas in parallel, then emit `S0C`..`S1C` packets **sequentially in deterministic order** on the tick thread.
- **Dirty block batching (`PlayerInstance.onUpdate`):**
  - `0` changes -> no-op.
  - `1` change -> `S23PacketBlockChange` (+ `S35PacketUpdateTileEntity` if tile entity).
  - `2..63` changes -> `S22PacketMultiBlockChange` (+ `S35` for each tile entity).
  - `>= 64` changes -> full `S21PacketChunkData(chunk, false, flagsOfChangedSections)` (+ `S35` for tile entities in changed sections).
- **View-distance movement threshold (`updateMountedMovingPlayer`):** only recalculates watched chunks when `(managedPosX - posX)^2 + (managedPosZ - posZ)^2 >= 64.0` (`8` blocks moved).

---

## 3. `NetHandlerPlayServer` Validation & Anti-Cheat (`NetHandlerPlayServer.java`)

- **Movement (`processPlayer`):**
  - First tick after teleport (`!hasMoved`): ignores movement until client sends packet matching `(lastPosX, lastPosY, lastPosZ)` within `0.01` squared Y delta; re-sends `S08PacketPlayerPosLook` every `20` ticks if stalled.
  - Rejects `|x| > 3.2E7` or `|z| > 3.2E7` (`"Illegal position"`).
  - Stance check (when `!isPlayerSleeping()`): `stance - y` must be in `[0.1, 1.65]` (`"Illegal stance"`).
  - Speed cap: `min(|dx|, |motionX|)^2 + ... > 100.0` snaps player back via `setPlayerLocation`.
  - `"moved wrongly!"`: `diffSq > 0.0625` (non-creative, non-sleeping) or colliding with solid blocks -> teleports back.
  - **Anti-fly:** if `!allow-flight && !creative && !checkBlockCollision(bb.expand(0.0625).addCoord(0, -0.55, 0))` and `dy >= -0.03125`, increments `floatingTickCount`; if `> 80` ticks (`4s`), kicks `"Flying is not enabled on this server"`.
- **Digging & Placement Reach:**
  - `C07PacketPlayerDigging` (`status 0,1,2`): rejects if distance squared from `(posX, posY + 1.5, posZ)` to `(x+0.5, y+0.5, z+0.5)` `> 36.0` (`6.0` blocks) or `y >= buildLimit`.
  - `C08PacketPlayerBlockPlacement`: rejects if `distanceSq >= 64.0` (`8.0` blocks), or `y >= buildLimit - 1` when `direction == 1`. Always sends `S23PacketBlockChange` for target block and neighbor block in `direction` to prevent client ghost blocks!
- **Spam & Drop Rate Limits:**
  - `chatSpamThresholdCount += 20` per chat message (`-1` per tick); if `> 200`, kicks `"disconnect.spam"`.
  - `itemDropThreshold += 20` per `Q` drop (`-1` per tick); if `>= 200`, kicks `"Drop items too fast"` (`"You are dropping items too fast!?"` / `"disconnect.spam"`).

---

## 4. Command Engine (`net/minecraft/command/*`)

- `CommandHandler` parses `/cmd arg1 arg2...`, matches command name or alias, checks `canCommandSenderUseCommand(sender)` (`op` permission levels `0..=4`, `CommandBlock` level `2`, Console level `4`), and supports `PlayerSelector` (`@p`, `@a`, `@r` with `[x=,y=,z=,r=,rm=,m=,c=,l=,lm=,score_X=,score_X_min=,team=,name=]`).
- **64 command files** cover all vanilla commands: `time`, `gamemode`, `difficulty`, `defaultgamemode`, `kill`, `toggledownfall`, `weather`, `xp`, `tp`, `give`, `effect`, `enchant`, `me`, `seed`, `help`, `debug`, `tell`, `say`, `spawnpoint`, `setworldspawn`, `gamerule`, `clear`, `testfor`, `spreadplayers`, `playsound`, `scoreboard`, `achievement`, `summon`, `setblock`, `testforblock`, `tellraw`, `op`, `deop`, `stop`, `save-all`, `save-off`, `save-on`, `ban-ip`, `pardon-ip`, `ban`, `banlist`, `pardon`, `kick`, `list`, `whitelist`, `setidletimeout`, `netstat`.

---

## 5. Future Modding Architecture (`mc-mod-api`)

Design `mc-mod-api` cleanly so mods (Forge-style or Rust dynamic/WASM/native plugins) plug in without rewriting `mc-server` or `mc-world`:

```rust
pub trait ModPlugin: Send + Sync {
    fn id(&self) -> &str;
    fn register_content(&self, reg: &mut ContentRegistrar);
    fn register_hooks(&self, bus: &mut EventBus);
    fn register_channels(&self, router: &mut CustomPayloadRouter);
}
```

1. **Dynamic Registries + Hot-Path Fast Table (`registries.rs`):**
   - Mods call `reg.register_block("mymod:custom_ore", fast_props, behavior)` -> assigned next free numeric ID (`>= 176`, up to `4095`), appended both to the cold `Vec<Arc<dyn BlockBehavior>>` + `RegistryNamespaced` map (persisted in `level.dat` / mod ID-map tag) **and** to the flat cache-friendly `Vec<BlockFastProps>` (`is_solid`, `is_opaque`, `light_opacity`, `light_value`, `hardness`, `blocks_movement`, `is_liquid`, `tick_randomly`).
   - Core physics, lighting, and chunk loops read `BlockFastProps` in $O(1)$ without vtable indirection; `dyn BlockBehavior` is invoked only on cold/event paths (interact, break/place, redstone neighbor updates, dispenser logic).
2. **Cancellable `EventBus` (`events.rs`):**
   - Typed synchronous hooks fired inside `ItemInWorldManager`, `WorldServer`, `NetHandlerPlayServer`, `ServerConfigurationManager`:
     - `BlockBreakEvent` (cancellable, overrides drops/XP)
     - `BlockPlaceEvent` / `PlayerInteractEvent` (cancellable)
     - `EntitySpawnEvent` / `EntityDamageEvent` (cancellable, modifies amount)
     - `ServerChatEvent` (cancellable, mutates `IChatComponent`)
     - `PlayerLoginEvent` / `PlayerJoinEvent` / `PlayerQuitEvent`
     - `ServerTickEvent` (`Pre` / `Post`) & `WorldTickEvent`
3. **`CustomPayloadRouter` (`payload.rs`):**
   - Vanilla channels (`MC|Brand`, `MC|BEdit`, `MC|BSign`, `MC|TrSel`, `MC|AdvCdm`, `MC|Beacon`, `MC|ItemName`) register on startup; mods register custom channels (e.g., `"FML|HS"`, `"FML"`, `"MyMod"`) on `C17PacketCustomPayload` / `S3FPacketCustomPayload`.
4. **Capabilities (`capabilities.rs`):**
   - `ExtraDataMap` on `EntityCommon`, `TileEntity`, `Chunk`, and `WorldServer` serialized automatically under a `"ForgeData"` / `"ModData"` `NBTTagCompound` in Anvil saves.

> [!warning] Rust Migration Note
> Vanilla 1.7.10 Java uses `Class<?>` maps (`EntityList.stringToClassMapping`, `TileEntity.nameToClassMap`) and `instanceof` checks everywhere (`if (entity instanceof EntityPlayerMP)`). In Rust, **never** depend on `std::any::TypeId` for serialization or network dispatch: give every `BlockBehavior`, `ItemBehavior`, `TileEntity`, and `EntityKind` an explicit `ResourceLocation` key and capability/trait methods (`as_player()`, `as_container()`, etc.) so modded types work uniformly alongside vanilla ones.
