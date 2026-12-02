---
tags: [module, mc-protocol, codec, packets, fsm, rust-migration]
status: ready
layer: protocol
module: mc-protocol
---

# Module: `mc-protocol` (`Protocol_and_Codec`)

Linked from [[00_Index]]. Related: [[03_External_Contracts]], [[04_Modules/Core_and_NBT]], [[04_Modules/Network_Transport]].

---

## 1. Responsibilities & Interfaces

`mc-protocol` (**113 Java files** mapped) owns pure, zero-IO protocol framing, encryption stream transform, state machine validation, and binary/JSON serialization for all **99 wire packet types** of Minecraft `1.7.10` (protocol version `5`).

```rust
pub trait PacketCodec {
    fn decode_frame(
        state: ConnectionState,
        direction: PacketDirection,
        src: &mut BytesMut,
    ) -> Result<Option<Packet>, ProtocolError>;

    fn encode_frame(
        packet: &Packet,
        dst: &mut BytesMut,
    ) -> Result<(), ProtocolError>;
}
```

---

## 2. Pipeline & State Machine (`EnumConnectionState`, `MessageDeserializer*`, `MessageSerializer*`)

```mermaid
flowchart LR
    Raw["TCP Bytes"] --> Dec["AesCfb8 Decryptor<br/>(if encrypted)"]
    Dec --> Legacy["Legacy 0xFE Ping Check<br/>(first byte only)"]
    Legacy -->|"not 0xFE"| Split["VarInt Frame Splitter<br/>(max 3 bytes / 2MiB - 1)"]
    Split --> PktDec["Packet Decoder<br/>(VarInt ID + State BiMap)"]
    PktDec --> Out["Typed Packet Enum"]
```

### Framing & Edge Cases
1. **`MessageDeserializer2` (Splitter):**
   - Marks reader index, reads up to `3` bytes for VarInt length.
   - If incomplete, resets reader index and waits for more bytes.
   - If 3rd byte still has MSB `0x80` set -> error `"length wider than 21-bit"` (max payload `2,097,151` bytes).
   - Waits until `readable_bytes >= length`, then slices exact `length` bytes.
2. **`MessageDeserializer` (Decoder):**
   - Reads `packet_id: VarInt` from the framed slice.
   - Looks up packet constructor in `attrKeyReceivable` (`ConnectionState` + `isClient=false` -> Serverbound map).
   - Unknown ID -> `IOException("Bad packet id " + id)`.
   - After `readPacketData(buf)`, checks `buf.readableBytes() > 0` -> if trailing unread bytes remain, throws `IOException("Packet was larger than I expected, found X bytes extra whilst reading packet Y")`!
3. **`MessageSerializer2` (Prepender):**
   - Rejects payloads where `getVarIntSize(len) > 3` (`len > 2_097_151`).

### Priority Packets (`hasPriority() == true`)
Checked in `NetworkManager.channelRead0` (`NetworkManager.java:107`). Priority packets bypass `receivedPacketsQueue` and execute immediately on arrival:
- `C00Handshake` (transition state immediately on Netty thread so subsequent packets decode in `STATUS`/`LOGIN`!)
- `C00PacketServerQuery`, `C01PacketPing`
- `C00PacketKeepAlive` (play)
- `S00PacketDisconnect` (login) / `S40PacketDisconnect` / `S00PacketKeepAlive` / `S02PacketLoginSuccess` (client-side)
- **Not** priority (vanilla does not override `hasPriority()`): `C00PacketLoginStart`, `C01PacketEncryptionResponse`, `S01PacketEncryptionRequest` — they are queued and handled by `NetHandlerLoginServer` on the tick.

> [!warning] Rust Migration Note
> Notice **why** `C00Handshake` has `hasPriority() == true`: if `C00Handshake` were queued for the 20 TPS tick loop while `C00PacketLoginStart` arrived in the same TCP `read()`, the decoder would still be in `HANDSHAKING` state and reject `C00PacketLoginStart`! In Rust, the **network IO task itself** must run the `HANDSHAKING -> STATUS / LOGIN` state transition synchronously inside the read loop before decoding the next frame in the buffer!

---

## 3. Non-Obvious Packet Serialization Quirks

1. **`S21PacketChunkData` & `S26PacketMapChunkBulk` (Fast Zlib + Dirty Cache + `rayon` Offload):**
   - Uncompressed chunk payload order per included section (`primaryBitMask` bit `i` set):
     1. All `Blocks` LSB (`4096` bytes × `N` sections)
     2. All `Data` metadata nibbles (`2048` bytes × `N` sections)
     3. All `BlockLight` nibbles (`2048` bytes × `N` sections)
     4. All `SkyLight` nibbles (`2048` bytes × `N` sections — **omitted completely** if `!skyLightSent` i.e. Nether/End!)
     5. All `Add` MSB nibbles (`2048` bytes × `M` sections where `addBitMask` bit `i` is set)
     6. `Biomes` (`256` bytes — **included only** if `groundUpContinuous == true`, and always included in `S26`)
   - **Fast Zlib Compression:** Use `libdeflater` or `zlib-rs` (never slow pure-Rust `flate2` defaults) producing standard zlib-wrapped output (`0x78 ...`).
   - **Dirty-Flag Compressed Cache & `rayon` Offload:** Cache the serialized & zlib-compressed `bytes::Bytes` payload on each `Chunk`. Re-serialize and compress **only** when a block, light, or biome in that chunk is marked dirty; offload serialization + compression onto a `rayon` worker pool off the 20 TPS tick thread, and clone the cheap ref-counted `bytes::Bytes` directly to joining/moving players.
   - **Zero-Alloc Packet Framing:** Reuse per-connection `bytes::BytesMut` buffers in `encode_frame` / `decode_frame` instead of allocating a new `Vec<u8>` per packet.
   - Empty chunk (`primaryBitMask == 0`, `groundUpContinuous == true`) is valid and acts as **chunk unload** signal on the 1.7.10 client!
2. **`S22PacketMultiBlockChange`:**
   - Each record is a `32-bit` big-endian integer:
     `((x & 15) << 28) | ((z & 15) << 24) | ((y & 255) << 16) | ((blockId & 4095) << 4) | (meta & 15)`
   - Total `dataSize = recordCount * 4`.
3. **`S03PacketTimeUpdate`:**
   - `worldTime` is negated (`-worldTime`, or `-1` if `worldTime == 0`) when `doDaylightCycle` gamerule is `false` so the vanilla client stops interpolating sun/moon movement!
4. **`S08PacketPlayerPosLook` (Server → Client):**
   - `y` on the wire in 1.7.10 is **eye level** (`feetY + 1.6200000047683716`), NOT feet Y! (Changed in 1.8, critical for 1.7.10 parity — see `NetHandlerPlayServer.setPlayerLocation:392`).
5. **`C08PacketPlayerBlockPlacement`:**
   - `direction == 255` (`0xFF`) means right-clicking in air (use item / eat / bow / potion), with `(x=-1, y=255, z=-1)`.
   - `facingX/Y/Z` are transmitted as `u8` (`0..=16`) representing `floor(offset * 16.0)`.
6. **`DataWatcher` (`S0C`, `S0F`, `S1C`):**
   - Header byte per entry: `((type_id & 0x07) << 5) | (index & 0x1F)`. Terminated by `0x7F` (`127`).
   - Types: `0=i8`, `1=i16`, `2=i32`, `3=f32`, `4=String(32767)`, `5=ItemStack`, `6=(i32, i32, i32)` (`ChunkCoordinates`).
7. **`S29PacketSoundEffect` & `S0E`/`S0F`/`S18` Fixed-Point:**
   - Sound coordinates are `(i32)(pos * 8.0)`; pitch is `(u8)(pitch * 63.0)`.
   - Entity coordinates in `S0C`/`S0E`/`S0F`/`S11`/`S18` are `MathHelper.floor_double(pos * 32.0)`.
   - Entity velocities in `S0E`/`S0F`/`S12` are `(i16)(clamp(v, -3.9, 3.9) * 8000.0)`.
   - Entity angles are `(i8)((yaw * 256.0F) / 360.0F)`.

Full wire tables for all 99 packets are in [[03_External_Contracts#3-connection-state-machine--complete-packet-catalog-99-wire-packets]].
