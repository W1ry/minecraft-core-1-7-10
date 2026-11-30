---
tags: [protocol, contracts, network, cli, config, mojanga-auth, rust-migration]
status: ready
layer: interface
module: mc-protocol
---

# 03 — External Contracts

Linked from [[00_Index]]. Related: [[04_Modules/Protocol_and_Codec]], [[04_Modules/Network_Transport]].

---

## 1. Wire Framing & Transport Contracts (`mc-protocol`, `mc-network`)

- **Protocol Version:** `5` (Minecraft `1.7.10`)
- **Default TCP Port:** `25565` (`IP_TOS = 24`, `ReadTimeout = 30s`)
- **Packet Framing (`MessageSerializer2` / `MessageDeserializer2`):**
  ```text
  [ length: VarInt (1..=3 bytes, max 2,097,151 bytes) ] [ packet_id: VarInt ] [ payload: bytes ]
  ```
  - Framing headers wider than 3 bytes MUST fail with `CorruptedFrameException("length wider than 21-bit")`.
  - No packet compression (threshold compression was added in 1.8, **not** present in 1.7.10!).
- **Encryption (`NettyEncryptingDecoder` / `NettyEncryptingEncoder`):**
  - Enabled immediately after receiving `C01PacketEncryptionResponse` (before sending `S02PacketLoginSuccess`!).
  - Cipher: **`AES/CFB8/NoPadding`** with 128-bit key and **16-byte IV equal to the shared secret key itself**.
  - Continuous byte stream across packets (CFB8 shifts 1 byte per feedback step).
- **Primitive Encodings (`PacketBuffer`):**
  - `VarInt`: standard LEB128 32-bit unsigned shift (`>>>= 7`), max 5 bytes.
  - `String`: `byte_len: VarInt` + UTF-8 bytes. Decoder checks `0 <= byte_len <= max_chars * 4` AND `utf8_char_len <= max_chars`. Encoder caps UTF-8 byte length at `32767`.
  - `NBTTagCompound`: `len: i16` (`< 0` => `None`), followed by GZIP-compressed NBT bytes (max `2,097,152` bytes decompressed).
  - `ItemStack`: `item_id: i16` (`< 0` => `None`); if `>= 0`: `count: i8`, `damage: i16`, `nbt: Option<NBTTagCompound>` (sender writes `nbt` only if `isDamageable() || getShareTag()`, else `-1`).
  - `Position` / `Angles`: `1.7.10` does **not** pack `(x, y, z)` into an `i64` (that started in 1.8); coordinates are `i32` / `u8` / `i16` / `f64`, and fixed-point entity positions are `floor(pos * 32.0)` (`i32`), rotations are `(byte)(deg * 256.0 / 360.0)`, velocities are `clamp(vel, -3.9, 3.9) * 8000.0` (`i16`).

---

## 2. Legacy Server List Ping (`0xFE`, `PingResponseHandler`)

Handled before VarInt framing if the first byte on a new TCP connection is `0xFE` (`254`):
1. **`0xFE` (0 remaining bytes — `< 1.3.x`):**
   Reply `0xFF` + `len: i16` (UTF-16BE char count) + UTF-16BE string:
   `"<motd>§<online>§<max>"`, then close connection.
2. **`0xFE 0x01` (1 remaining byte — `1.4–1.5.x`):**
   Reply `0xFF` + `len: i16` + UTF-16BE string:
   `"§1\0<127>\0<1.7.10>\0<motd>\0<online>\0<max>"`, then close.
3. **`0xFE 0x01 0xFA` + `"MC|PingHost"` (`1.6.x`):**
   Exact validation: `short(11)` + UTF-16BE `"MC|PingHost"` + `rest_len: u16` + `proto: u8 (>= 73)` + `host_len: i16` + UTF-16BE host + `port: i32 (<= 65535)`, `3 + host_bytes + 4 == rest_len`, `readableBytes == 0`.
   Reply same `"§1\0127\01.7.10\0..."` format.
If any check fails or first byte != `0xFE`, reset reader index, remove `legacy_query` from pipeline, and pass bytes to normal VarInt framing!

---

## 3. Connection State Machine & Complete Packet Catalog (99 Wire Packets)

```mermaid
stateDiagram-v2
    [*] --> HANDSHAKING: TCP Accept (state = -1)
    HANDSHAKING --> STATUS: C00Handshake(requestedState = 1)
    HANDSHAKING --> LOGIN: C00Handshake(requestedState = 2)
    STATUS --> STATUS: C00ServerQuery -> S00ServerInfo / C01Ping -> S01Pong
    STATUS --> [*]: Disconnect
    LOGIN --> LOGIN: C00LoginStart -> [S01EncryptionRequest -> C01EncryptionResponse] -> S02LoginSuccess
    LOGIN --> [*]: S00Disconnect / Auth Fail / Timeout (600 ticks)
    LOGIN --> PLAY: After S02LoginSuccess (state = 0)
    PLAY --> [*]: S40Disconnect / ReadTimeout (30s) / EOF
```

### 3.1 Handshaking (`state = -1`)
| ID | Dir | Packet | Wire Fields |
| :---: | :---: | :--- | :--- |
| `0x00` | C→S | `C00Handshake` | `protocolVersion: VarInt`, `ip: String(255)`, `port: u16`, `requestedState: VarInt` (`1`=Status, `2`=Login) |

### 3.2 Status (`state = 1`)
| ID | Dir | Packet | Wire Fields |
| :---: | :---: | :--- | :--- |
| `0x00` | C→S | `C00PacketServerQuery` | *(empty)* |
| `0x01` | C→S | `C01PacketPing` | `clientTime: i64` |
| `0x00` | S→C | `S00PacketServerInfo` | `json: String(32767)` (`ServerStatusResponse`) |
| `0x01` | S→C | `S01PacketPong` | `clientTime: i64` |

**`S00PacketServerInfo` JSON Example (`ServerStatusResponse`):**
```json
{
  "description": { "text": "Mod Coder Pack" },
  "players": {
    "max": 10,
    "online": 1,
    "sample": [{ "id": "550e8400-e29b-41d4-a716-446655440000", "name": "Steve" }]
  },
  "version": { "name": "1.7.10", "protocol": 5 },
  "favicon": "data:image/png;base64,..."
}
```

### 3.3 Login (`state = 2`)
| ID | Dir | Packet | Wire Fields |
| :---: | :---: | :--- | :--- |
| `0x00` | C→S | `C00PacketLoginStart` | `username: String(16)` |
| `0x01` | C→S | `C01PacketEncryptionResponse` | `sharedSecret: Blob(u16 len + bytes)`, `verifyToken: Blob(u16 len + bytes)` (RSA-encrypted) |
| `0x00` | S→C | `S00PacketDisconnect` | `reason: String(32767)` (`IChatComponent` JSON) |
| `0x01` | S→C | `S01PacketEncryptionRequest` | `serverId: String(20)` (`""`), `publicKey: Blob(u16 len + X.509 DER)`, `verifyToken: Blob(u16 len + 4 bytes)` |
| `0x02` | S→C | `S02PacketLoginSuccess` | `uuid: String(36)` (hyphenated), `username: String(16)` |

### 3.4 Play — Serverbound (`state = 0`, C→S, `0x00..0x17`)
| ID | Class | Wire Fields |
| :---: | :--- | :--- |
| `0x00` | `C00PacketKeepAlive` | `key: i32` |
| `0x01` | `C01PacketChatMessage` | `message: String(100)` |
| `0x02` | `C02PacketUseEntity` | `entityId: i32`, `action: i8` (`0`=Interact, `1`=Attack) |
| `0x03` | `C03PacketPlayer` | `onGround: bool` (`u8 != 0`) |
| `0x04` | `C04PacketPlayerPosition` | `x: f64`, `y: f64`, `stance: f64`, `z: f64`, `onGround: bool` |
| `0x05` | `C05PacketPlayerLook` | `yaw: f32`, `pitch: f32`, `onGround: bool` |
| `0x06` | `C06PacketPlayerPosLook` | `x: f64`, `y: f64`, `stance: f64`, `z: f64`, `yaw: f32`, `pitch: f32`, `onGround: bool` |
| `0x07` | `C07PacketPlayerDigging` | `status: u8`, `x: i32`, `y: u8`, `z: i32`, `face: u8` |
| `0x08` | `C08PacketPlayerBlockPlacement` | `x: i32`, `y: u8`, `z: i32`, `direction: u8`, `heldItem: ItemStack`, `cursorX: u8 (/16.0)`, `cursorY: u8 (/16.0)`, `cursorZ: u8 (/16.0)` |
| `0x09` | `C09PacketHeldItemChange` | `slotId: i16` (`0..8`) |
| `0x0A` | `C0APacketAnimation` | `entityId: i32`, `type: i8` (`1`=swing arm) |
| `0x0B` | `C0BPacketEntityAction` | `entityId: i32`, `action: i8` (`1`=sneak, `2`=unsneak, `3`=leave bed, `4`=sprint, `5`=unsprint, `6`=horse jump), `auxData: i32` |
| `0x0C` | `C0CPacketInput` | `strafeSpeed: f32`, `forwardSpeed: f32`, `jumping: bool`, `sneaking: bool` |
| `0x0D` | `C0DPacketCloseWindow` | `windowId: i8` |
| `0x0E` | `C0EPacketClickWindow` | `windowId: i8`, `slotId: i16`, `button: i8`, `actionNumber: i16`, `mode: i8`, `clickedItem: ItemStack` |
| `0x0F` | `C0FPacketConfirmTransaction` | `windowId: i8`, `uid: i16`, `accepted: bool` |
| `0x10` | `C10PacketCreativeInventoryAction` | `slotId: i16`, `stack: ItemStack` |
| `0x11` | `C11PacketEnchantItem` | `windowId: i8`, `button: i8` |
| `0x12` | `C12PacketUpdateSign` | `x: i32`, `y: i16`, `z: i32`, `lines: [String(15); 4]` |
| `0x13` | `C13PacketPlayerAbilities` | `flags: i8` (`1`=invuln, `2`=flying, `4`=mayfly, `8`=creative), `flySpeed: f32`, `walkSpeed: f32` |
| `0x14` | `C14PacketTabComplete` | `message: String(32767)` |
| `0x15` | `C15PacketClientSettings` | `lang: String(7)`, `view: i8`, `chatVisibility: i8`, `enableColors: bool`, `difficulty: i8`, `showCape: bool` |
| `0x16` | `C16PacketClientStatus` | `status: i8` (`0`=RESPAWN, `1`=REQUEST_STATS, `2`=OPEN_INVENTORY_ACHIEVEMENT) |
| `0x17` | `C17PacketCustomPayload` | `channel: String(20)`, `length: i16`, `data: [u8; length]` (if `0 < length < 32767`) |

### 3.5 Play — Clientbound (`state = 0`, S→C, `0x00..0x40`)
| ID | Class | Wire Fields |
| :---: | :--- | :--- |
| `0x00` | `S00PacketKeepAlive` | `keepAliveId: i32` |
| `0x01` | `S01PacketJoinGame` | `entityId: i32`, `gamemode: u8` (`\|= 8` if hardcore), `dimension: i8`, `difficulty: u8`, `maxPlayers: u8`, `levelType: String(16)` |
| `0x02` | `S02PacketChat` | `chatComponent: String(32767)` (JSON) |
| `0x03` | `S03PacketTimeUpdate` | `totalWorldTime: i64`, `worldTime: i64` (negative if `doDaylightCycle=false` — exact formula `-worldTime`, `0` -> `-1` in `S03PacketTimeUpdate`) |
| `0x04` | `S04PacketEntityEquipment` | `entityId: i32`, `slot: i16` (`0`=held, `1..4`=armor), `item: ItemStack` |
| `0x05` | `S05PacketSpawnPosition` | `x: i32`, `y: i32`, `z: i32` |
| `0x06` | `S06PacketUpdateHealth` | `health: f32`, `food: i16`, `saturation: f32` |
| `0x07` | `S07PacketRespawn` | `dimension: i32`, `difficulty: u8`, `gamemode: u8`, `levelType: String(16)` |
| `0x08` | `S08PacketPlayerPosLook` | `x: f64`, `y: f64` *(eye-height `posY + 1.62`!)*, `z: f64`, `yaw: f32`, `pitch: f32`, `onGround: bool` |
| `0x09` | `S09PacketHeldItemChange` | `slot: i8` |
| `0x0A` | `S0APacketUseBed` | `entityId: i32`, `x: i32`, `y: i8`, `z: i32` |
| `0x0B` | `S0BPacketAnimation` | `entityId: VarInt`, `animation: u8` |
| `0x0C` | `S0CPacketSpawnPlayer` | `entityId: VarInt`, `uuid: String(36)`, `name: String(16)`, `propCount: VarInt`, `props: [(String, String, String)]`, `x: i32`, `y: i32`, `z: i32`, `yaw: i8`, `pitch: i8`, `currentItem: i16`, `metadata: DataWatcher` |
| `0x0D` | `S0DPacketCollectItem` | `collectedEntityId: i32`, `collectorEntityId: i32` |
| `0x0E` | `S0EPacketSpawnObject` | `entityId: VarInt`, `type: i8`, `x: i32`, `y: i32`, `z: i32`, `pitch: i8`, `yaw: i8`, `data: i32`; if `data > 0`: `vx: i16`, `vy: i16`, `vz: i16` |
| `0x0F` | `S0FPacketSpawnMob` | `entityId: VarInt`, `type: u8`, `x: i32`, `y: i32`, `z: i32`, `yaw: i8`, `pitch: i8`, `headPitch: i8`, `vx: i16`, `vy: i16`, `vz: i16`, `metadata: DataWatcher` |
| `0x10` | `S10PacketSpawnPainting` | `entityId: VarInt`, `title: String(13)`, `x: i32`, `y: i32`, `z: i32`, `direction: i32` |
| `0x11` | `S11PacketSpawnExperienceOrb` | `entityId: VarInt`, `x: i32`, `y: i32`, `z: i32`, `count: i16` |
| `0x12` | `S12PacketEntityVelocity` | `entityId: i32`, `vx: i16`, `vy: i16`, `vz: i16` |
| `0x13` | `S13PacketDestroyEntities` | `count: i8`, `entityIds: [i32; count]` |
| `0x14` | `S14PacketEntity` | `entityId: i32` |
| `0x15` | `S15PacketEntityRelMove` | `entityId: i32`, `dx: i8`, `dy: i8`, `dz: i8` |
| `0x16` | `S16PacketEntityLook` | `entityId: i32`, `yaw: i8`, `pitch: i8` |
| `0x17` | `S17PacketEntityLookMove` | `entityId: i32`, `dx: i8`, `dy: i8`, `dz: i8`, `yaw: i8`, `pitch: i8` |
| `0x18` | `S18PacketEntityTeleport` | `entityId: i32`, `x: i32`, `y: i32`, `z: i32`, `yaw: i8`, `pitch: i8` |
| `0x19` | `S19PacketEntityHeadLook` | `entityId: i32`, `headYaw: i8` |
| `0x1A` | `S19PacketEntityStatus` | `entityId: i32`, `status: i8` |
| `0x1B` | `S1BPacketEntityAttach` | `entityId: i32`, `vehicleId: i32`, `leash: u8` |
| `0x1C` | `S1CPacketEntityMetadata` | `entityId: i32`, `metadata: DataWatcher` |
| `0x1D` | `S1DPacketEntityEffect` | `entityId: i32`, `effectId: i8`, `amplifier: i8`, `duration: i16` |
| `0x1E` | `S1EPacketRemoveEntityEffect` | `entityId: i32`, `effectId: u8` |
| `0x1F` | `S1FPacketSetExperience` | `experienceBar: f32`, `level: i16`, `totalExperience: i16` |
| `0x20` | `S20PacketEntityProperties` | `entityId: i32`, `count: i32`, `[{ key: String(64), value: f64, modCount: i16, mods: [(uuidMost: i64, uuidLeast: i64, amount: f64, op: i8)] }]` |
| `0x21` | `S21PacketChunkData` | `chunkX: i32`, `chunkZ: i32`, `groundUpContinuous: bool`, `primaryBitMask: u16`, `addBitMask: u16`, `compressedLen: i32`, `zlibData: [u8]` |
| `0x22` | `S22PacketMultiBlockChange` | `chunkX: i32`, `chunkZ: i32`, `recordCount: u16`, `dataSize: i32` (`recordCount * 4`), `records: [u32]` (`(x&15)<<28 \| (z&15)<<24 \| (y&255)<<16 \| (blockId<<4) \| meta`) |
| `0x23` | `S23PacketBlockChange` | `x: i32`, `y: u8`, `z: i32`, `blockId: VarInt`, `metadata: u8` |
| `0x24` | `S24PacketBlockAction` | `x: i32`, `y: i16`, `z: i32`, `byte1: u8`, `byte2: u8`, `blockId: VarInt` (`& 4095`) |
| `0x25` | `S25PacketBlockBreakAnim` | `breakerEntityId: VarInt`, `x: i32`, `y: i32`, `z: i32`, `destroyStage: u8` |
| `0x26` | `S26PacketMapChunkBulk` | `chunkCount: i16`, `compressedLen: i32`, `skyLightSent: bool`, `zlibData: [u8]`, `meta: [(cx: i32, cz: i32, primaryMask: u16, addMask: u16); chunkCount]` |
| `0x27` | `S27PacketExplosion` | `x: f32`, `y: f32`, `z: f32`, `radius: f32`, `count: i32`, `offsets: [(dx: i8, dy: i8, dz: i8); count]`, `motionX: f32`, `motionY: f32`, `motionZ: f32` |
| `0x28` | `S28PacketEffect` | `effectId: i32`, `x: i32`, `y: u8`, `z: i32`, `data: i32`, `disableRelativeVolume: bool` |
| `0x29` | `S29PacketSoundEffect` | `soundName: String(256)`, `x: i32 (*8)`, `y: i32 (*8)`, `z: i32 (*8)`, `volume: f32`, `pitch: u8 (*63.0)` |
| `0x2A` | `S2APacketParticles` | `name: String(64)`, `x: f32`, `y: f32`, `z: f32`, `offX: f32`, `offY: f32`, `offZ: f32`, `speed: f32`, `count: i32` |
| `0x2B` | `S2BPacketChangeGameState` | `reason: u8`, `value: f32` |
| `0x2C` | `S2CPacketSpawnGlobalEntity` | `entityId: VarInt`, `type: i8` (`1`=lightning), `x: i32`, `y: i32`, `z: i32` |
| `0x2D` | `S2DPacketOpenWindow` | `windowId: u8`, `invType: u8`, `title: String(32)`, `slots: u8`, `useProvidedTitle: bool`, `[entityId: i32 if invType == 11]` |
| `0x2E` | `S2EPacketCloseWindow` | `windowId: u8` |
| `0x2F` | `S2FPacketSetSlot` | `windowId: i8`, `slot: i16`, `item: ItemStack` |
| `0x30` | `S30PacketWindowItems` | `windowId: u8`, `count: i16`, `items: [ItemStack; count]` |
| `0x31` | `S31PacketWindowProperty` | `windowId: u8`, `property: i16`, `value: i16` |
| `0x32` | `S32PacketConfirmTransaction` | `windowId: u8`, `actionNumber: i16`, `accepted: bool` |
| `0x33` | `S33PacketUpdateSign` | `x: i32`, `y: i16`, `z: i32`, `lines: [String(15); 4]` |
| `0x34` | `S34PacketMaps` | `mapId: VarInt`, `len: u16`, `data: [u8; len]` |
| `0x35` | `S35PacketUpdateTileEntity` | `x: i32`, `y: i16`, `z: i32`, `action: u8`, `nbt: NBTTagCompound` |
| `0x36` | `S36PacketSignEditorOpen` | `x: i32`, `y: i32`, `z: i32` |
| `0x37` | `S37PacketStatistics` | `count: VarInt`, `[(statId: String(32767), val: VarInt); count]` |
| `0x38` | `S38PacketPlayerListItem` | `playerName: String(16)`, `online: bool`, `ping: i16` |
| `0x39` | `S39PacketPlayerAbilities` | `flags: i8`, `flySpeed: f32`, `walkSpeed: f32` |
| `0x3A` | `S3APacketTabComplete` | `count: VarInt`, `matches: [String(32767); count]` |
| `0x3B` | `S3BPacketScoreboardObjective` | `name: String(16)`, `value: String(32)`, `mode: i8` (`0`=create, `1`=remove, `2`=update) |
| `0x3C` | `S3CPacketUpdateScore` | `itemName: String(16)`, `mode: i8` (`0`=update, `1`=remove); if `mode != 1`: `scoreName: String(16)`, `value: i32` |
| `0x3D` | `S3DPacketDisplayScoreboard` | `position: i8` (`0`=list, `1`=sidebar, `2`=belowName), `scoreName: String(16)` |
| `0x3E` | `S3EPacketTeams` | `name: String(16)`, `mode: i8`; if `0\|2`: `displayName: String(32)`, `prefix: String(16)`, `suffix: String(16)`, `friendlyFire: i8`; if `0\|3\|4`: `count: i16`, `players: [String(40); count]` |
| `0x3F` | `S3FPacketCustomPayload` | `channel: String(20)`, `len: u16`, `data: [u8; len]` |
| `0x40` | `S40PacketDisconnect` | `reason: String(32767)` (`IChatComponent` JSON) |

---

## 4. `server.properties` & CLI Contract

Defaults observed in `c:\Users\User\Desktop\1710\jars\server.properties` and `MinecraftServer`:

| Key | Default | Type |
| :--- | :--- | :--- |
| `server-port` | `25565` | `u16` |
| `server-ip` | `""` | `String` |
| `online-mode` | `true` (MCP dev file sets `false`) | `bool` |
| `max-players` | `20` (MCP dev file `10`) | `u32` |
| `view-distance` | `10` (clamped `3..=15` in `PlayerManager`) | `u8` |
| `level-name` | `"world"` | `String` |
| `level-seed` | `""` (parsed as `i64` or `String.hashCode()`) | `String` |
| `level-type` | `"DEFAULT"` (`DEFAULT`, `FLAT`, `LARGEBIOMES`, `AMPLIFIED`, `DEFAULT_1_1`) | `String` |
| `generator-settings` | `""` | `String` |
| `gamemode` | `0` | `u8` |
| `difficulty` | `1` (`0`..`3`) | `u8` |
| `hardcore` | `false` | `bool` |
| `pvp` | `true` | `bool` |
| `allow-nether` | `true` | `bool` |
| `allow-flight` | `false` | `bool` |
| `spawn-animals`, `spawn-npcs`, `spawn-monsters` | `true` | `bool` |
| `generate-structures` | `true` | `bool` |
| `spawn-protection` | `16` | `i32` |
| `max-build-height` | `256` | `i32` |
| `white-list` | `false` | `bool` |
| `motd` | `"A Minecraft Server"` | `String` |
| `enable-query`, `enable-rcon`, `snooper-enabled` | `false` / `true` | `bool` |

---

## 5. Third-Party Integration: Mojang Yggdrasil Auth & Vanilla `MC|*` Channels

- **Session Verification (`NetHandlerLoginServer`):**
  - `GET https://sessionserver.mojang.com/session/minecraft/hasJoined?username=<name>&serverId=<sha1_hex>`
  - Returns `200 OK` JSON `{ "id": "<32-hex-uuid>", "name": "<case-exact-name>", "properties": [{ "name": "textures", "value": "...", "signature": "..." }] }` or `204 No Content`.
- **Vanilla Plugin Channels (`NetHandlerPlayServer.processVanilla250Packet`):**
  - `MC|Brand` (S→C on join & C→S from client): UTF-8 brand string (e.g. `"vanilla"`).
  - `MC|BEdit`, `MC|BSign`: serialized `ItemStack` (writable/written book validation).
  - `MC|TrSel`: `i32` villager trade index.
  - `MC|AdvCdm`: `mode: i8` (`0`=block `x,y,z: i32`, `1`=minecart `entityId: i32`), `command: String`.
  - `MC|Beacon`: `primary: i32`, `secondary: i32`.
  - `MC|ItemName`: raw UTF-8 string filtered by `ChatAllowedCharacters` (`len <= 30`) for anvil rename.
  - `MC|TrList`: S→C villager trade recipe list (`MerchantRecipeList.writeRecipiesToStream`).
