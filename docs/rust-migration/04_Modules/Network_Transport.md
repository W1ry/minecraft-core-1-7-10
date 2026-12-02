---
tags: [module, mc-network, tcp, auth, rcon, rust-migration]
status: ready
layer: network
module: mc-network
---

# Module: `mc-network` (`Network_Transport`)

Linked from [[00_Index]]. Related: [[03_External_Contracts]], [[04_Modules/Protocol_and_Codec]], [[04_Modules/Server_Runtime_and_Modding]].

---

## 1. Responsibilities & Dependencies

`mc-network` (**8 Java files** mapped: `NetworkManager`, `NetworkSystem`, `NetworkStatistics`, `HttpUtil`, `RConConsoleSource`, `NetHandlerHandshakeTCP`, `NetHandlerStatusServer`, `NetHandlerLoginServer`) owns:
- TCP listener binding (`NetworkSystem.addLanEndpoint`), socket options (`IP_TOS = 24`, `TCP_NODELAY = false`), and `30s` read timeout.
- Per-connection async IO loop (decoupled from `mc-world` and `mc-server`).
- Pre-PLAY state handlers:
  - `HANDSHAKING` (`NetHandlerHandshakeTCP`)
  - `STATUS` (`NetHandlerStatusServer` + `PingResponseHandler` for legacy `0xFE`)
  - `LOGIN` (`NetHandlerLoginServer` + RSA/AES handshake + Mojang `hasJoined` verification)
- Outbound/inbound packet channels handed off to `mc-server::net_play` once `S02PacketLoginSuccess` completes.
- `HttpUtil` (HTTP GET/POST helper for snooper/auth) & `RConConsoleSource` buffer.

---

## 2. Authentication & Login Flow (`NetHandlerLoginServer.java`)

```mermaid
sequenceDiagram
    participant C as Client
    participant N as mc-network (Login Task)
    participant M as Mojang SessionServer

    C->>N: C00Handshake(proto=5, state=2)
    N->>N: State -> LOGIN
    C->>N: C00PacketLoginStart(username)
    alt online-mode == true
        N->>N: Gen 4-byte random verifyToken
        N->>C: S01PacketEncryptionRequest("", pubKeyDER, verifyToken)
        C->>N: C01PacketEncryptionResponse(encSecret, encToken)
        N->>N: RSA decrypt secret & token; verify token == verifyToken
        N->>N: Enable AES/CFB8/NoPadding on socket read & write halves
        N->>M: GET /session/minecraft/hasJoined?username=...&serverId=<sha1>
        M-->>N: 200 JSON GameProfile (UUID + name + textures properties)
    else online-mode == false
        N->>N: UUID = MD5("OfflinePlayer:" + username)
    end
    N->>N: Check ban / ip-ban / whitelist / max-players via AdmissionGuard trait
    N->>C: S02PacketLoginSuccess(uuid_str, username)
    N->>N: State -> PLAY; hand PlaySessionHandle to mc-server
```

### Exact Login & Timeout Rules (`NetHandlerLoginServer`)
1. **Protocol Version Check (`NetHandlerHandshakeTCP.processHandshake`):**
   - `protocolVersion > 5`: send `S00PacketDisconnect("Outdated server! I'm still on 1.7.10")` and close.
   - `protocolVersion < 5`: send `S00PacketDisconnect("Outdated client! Please use 1.7.10")` and close.
   - `protocolVersion == 5`: transition to `LOGIN`.
2. **Login Timeout:**
   - `connectionTimer` increments every server tick (`50ms`); if `connectionTimer++ == 600` (`30 seconds`), disconnect with `"Took too long to log in"`.
3. **Encryption Activation Order:**
   - Verify decrypted `verifyToken` matches the 4 random bytes (`"Invalid nonce!"` on mismatch).
   - Enable `AES/CFB8` decryptor and encryptor **immediately** after `C01PacketEncryptionResponse`, BEFORE sending `S02PacketLoginSuccess` (so `S02` is sent encrypted!).
4. **Offline Profile UUID:**
   - `UUID.nameUUIDFromBytes(("OfflinePlayer:" + username).getBytes(UTF_8))` (standard UUID v3 MD5).
5. **Mojang `hasJoined` Failure:**
   - On dedicated server (`!isSinglePlayer()`): HTTP failure/unavailable -> disconnect `"Authentication servers are down. Please try again later, sorry!"`; null profile -> `"Failed to verify username!"`.

---

## 3. Transport & Channel Backpressure (`NetworkManager`, `NetworkSystem`)

- **Per-tick Packet Drain Cap (`NetworkManager.processReceivedPackets`, line 205):**
  - Drains at most **`1001`** packets per connection per tick (`for (int i = 1000; !queue.isEmpty() && i >= 0; --i)`).
- **Error Handling (`NetworkSystem.networkTick`, lines 162–191):**
  - If handling a packet throws an exception on a TCP connection: log warning, send `S40PacketDisconnect("Internal server error")`, flush & close channel, disable further reads.
- **KeepAlive Watchdog (`NetHandlerPlayServer`):**
  - Every `> 40` ticks (`~2.05s`), server sends `S00PacketKeepAlive(keepAliveId = (int)currentTimeMillis)`.
  - Client ping is smoothed exponentially: `player.ping = (player.ping * 3 + rtt_ms) / 4`.
  - Underlying socket `ReadTimeoutHandler(30)` disconnects silent peers after `30s`.

> [!warning] Rust Migration Note
> Java's `NetworkManager` holds `receivedPacketsQueue` + `outboundPacketsQueue` and switches `EnumConnectionState` mid-stream while calling `setAutoRead(false)` during transition. In Rust:
> - **Zero-Allocation I/O:** Pre-allocate and reuse two `bytes::BytesMut` buffers (`read_buf`, `write_buf`) inside each Tokio connection task instead of allocating per packet; write compressed chunk `bytes::Bytes` slices directly into `write_buf`.
> - Keep state (`Handshaking`/`Status`/`Login`/`Play`) inside the per-connection Tokio task. Once `S02PacketLoginSuccess` is flushed, send a `NewPlayerSession { profile, rx, tx, remote_addr }` message over a channel to `mc-server` and let the Tokio task stay purely in `PLAY` mode until EOF or `Disconnect` command.
> - Use `tokio::select!` on `(socket_read, outbound_rx)` with a `30s` `tokio::time::sleep` read-deadline reset on every received byte; offload Mojang `hasJoined` HTTP calls onto Tokio without stalling the 20 TPS loop.
