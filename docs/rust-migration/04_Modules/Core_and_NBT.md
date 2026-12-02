---
tags: [module, mc-core, nbt, math, crypto, chat, rust-migration]
status: ready
layer: core
module: mc-core
---

# Module: `mc-core` (`Core_and_NBT`)

Linked from [[00_Index]]. Related: [[02_Data_Models_and_Storage]], [[04_Modules/Protocol_and_Codec]], [[04_Modules/Storage_and_Anvil]].

---

## 1. Responsibilities & Dependencies

`mc-core` is the zero-internal-dependency foundation crate (**69 Java files** mapped). It provides:
- Deterministic `JavaRandom` (48-bit LCG) and `MathHelper` (`65536`-entry `SIN_TABLE`, `floor_double`, `bucketInt`, `AxisAlignedBB`, `Vec3`, `MovingObjectPosition`, `EnumFacing`/`Facing`/`Direction`, `WeightedRandom`).
- Dynamic string-keyed & numeric-ID registries (`RegistryNamespaced`, `RegistryNamespacedDefaultedByKey`, `ObjectIntIdentityMap`, `IntHashMap`, `LongHashMap`).
- Complete binary + SNBT (JSON-like string) NBT parser/writer with `NBTSizeTracker` & `GZIP` compression (`net/minecraft/nbt/*`).
- Rich text `IChatComponent` (`text`, `translate`, `with`, `extra`, `ChatStyle`, `ClickEvent`, `HoverEvent`, `EnumChatFormatting`, `ChatAllowedCharacters`).
- RSA-1024, AES-128 (`AES/CFB8/NoPadding`), and Mojang SHA-1 server hash (`CryptManager`).
- `Profiler`, `CrashReport`, `CrashReportCategory`, `IProgressUpdate`.

---

## 2. Exact Algorithms & Invariants

### 2.1 `MathHelper`, Stack Math & `JavaRandom` (`net/minecraft/util/MathHelper.java`)
- **Stack-Allocated Geometry (`#[derive(Copy, Clone)]`):**
  `AxisAlignedBB`, `Vec3`, `BlockPos`, and `ChunkCoordinates` **MUST** be stack-allocated `Copy` value types—never allocate them on the heap or emulate Java's `Vec3Pool` object pool during collision/raycasting.
- **SIMD Broadphase (`glam`):**
  Use `glam` (`Vec3A` / SIMD-friendly ops) for bulk distance checks in `EntityTracker` and AABB broadphase sweeps, while **strictly preserving** vanilla `SIN_TABLE` and `f32` rounding for player/entity movement physics so unmodified 1.7.10 clients never desync.
- **`SIN_TABLE` (`[f32; 65536]`):**
  `SIN_TABLE[i] = ((i as f64) * std::f64::consts::PI * 2.0 / 65536.0).sin() as f32` for `i in 0..65536`.
  - `sin(x: f32) -> f32`: `SIN_TABLE[((x * 10430.378_f32) as i32 as usize) & 65535]`
  - `cos(x: f32) -> f32`: `SIN_TABLE[((x * 10430.378_f32 + 16384.0_f32) as i32 as usize) & 65535]`
- **`floor_double(x: f64) -> i32`:** `let i = x as i32; if x < (i as f64) { i - 1 } else { i }` (note: handles negative values without `f64::floor` edge differences inside integer range).
- **`bucketInt(val: i32, bucket: i32) -> i32`:** `if val < 0 { -((-val - 1) / bucket) - 1 } else { val / bucket }`.
- **`ChunkCoordIntPair::chunkXZ2Int(cx: i32, cz: i32) -> i64`:** `(cx as u32 as i64) | ((cz as u32 as i64) << 32)` (note: `PlayerManager` uses a *different* packed key: `(cx as i64 + 2147483647) | ((cz as i64 + 2147483647) << 32)`!).
- **`JavaRandom` (48-bit LCG):**
  Must replicate `java.util.Random` bit-for-bit for worldgen, mob spawns, enchantment tables, and loot (**never** substitute `rand::StdRng` where parity matters):
  - Multiplier `0x5DEECE66D`, addend `0xB`, mask `(1u64 << 48) - 1`.
  - `setSeed(s)`: `(s as u64 ^ 0x5DEECE66D) & MASK`.
  - `next(bits)`: advance `seed = (seed.wrapping_mul(0x5DEECE66D).wrapping_add(0xB)) & MASK; (seed >> (48 - bits)) as i32`.
  - `nextInt(bound)` (power-of-two special case `((bound as i64 * next(31) as i64) >> 31) as i32`, else rejection loop `bits - val + (n - 1) < 0`).

### 2.2 Registries & Fast HashMaps (`RegistryNamespaced`, `ObjectIntIdentityMap`)
- **Fast HashMaps:** Use `FxHashMap` (`rustc-hash`) or `AHashMap` (`ahash`) instead of `std::collections::HashMap` (`SipHash`) for all integer and coordinate keys (`ChunkCoordIntPair`, `EntityId`, `BlockId`, `IntHashMap`, `LongHashMap`).
- `RegistryNamespaced` holds:
  1. `FxHashMap<ResourceLocation, T>` (or `String` -> `T` — note `RegistryNamespaced.ensureNamespaced` prepends `"minecraft:"` if `name` has no `:`!).
  2. `ObjectIntIdentityMap` (bi-directional `Id <-> Entry` mapping using `IdentityHashMap` / `Vec` in Java).
- `RegistryNamespacedDefaultedByKey`: stores `defaultObjectKey` (e.g., `"air"` for blocks) and returns the default when lookup fails.

> [!warning] Rust Migration Note
> Java's `ObjectIntIdentityMap` uses `IdentityHashMap` (pointer equality) on `Block`/`Item` singletons. In Rust, assign each registered `Block` / `Item` an immutable `RawId(u16)` + `ResourceLocation` at registration time (`mc-mod-api` / `mc-world::bootstrap`) and store `Arc<dyn BlockBehavior>` or slot indices in a `Vec<Entry>` + `HashMap<ResourceLocation, RawId>` so lookups are `O(1)` and mod-extensible.

### 2.3 NBT & `JsonToNBT` (`net/minecraft/nbt/*`)
- Binary layout documented in [[02_Data_Models_and_Storage#1-nbt-binary--json-format-netminecraftnbt]].
- **`NBTSizeTracker` quirk:** `addSpaceRead(size)` adds `size / 8` bytes (`NBTTagString` passes `16 * utf8_len` or `8 * utf8_len + 288` bits; `NBTTagCompound` passes `384` + key length bits). Replicate exact byte/bit tracking or enforce `2_097_152` byte cap on network NBT payloads.
- **`JsonToNBT` (used by `/give`, `/summon`, `/setblock`, `/testforblock`):**
  - Parses Minecraft 1.7.10 SNBT syntax: `{id:"minecraft:stone",Count:1b,Damage:0s,tag:{display:{Name:"Foo"}}}`, typed numeric suffixes (`b`/`B` = byte, `s`/`S` = short, `l`/`L` = long, `f`/`F` = float, `d`/`D` = double), unquoted keys, and comma-separated `[0,1,2]` (`NBTTagIntArray` if all ints, else `NBTTagList`).
  - Depth limit: `512`.

### 2.4 Rich Text `IChatComponent` (`net/minecraft/util/IChatComponent.java`, `ChatStyle.java`)
- JSON union representation:
  - Plain JSON string `"hello"` -> `ChatComponentText("hello")`.
  - JSON array `[a, b]` -> `a.appendSibling(b)`.
  - JSON object: `{ "text": "..." }` OR `{ "translate": "key", "with": [...] }`, optional `"extra": [...]`, plus flattened `ChatStyle` keys (`color`, `bold`, `italic`, `underlined`, `strikethrough`, `obfuscated`, `clickEvent: {action, value}`, `hoverEvent: {action, value}`).
- `ChatAllowedCharacters.isAllowedCharacter(c)`: `c != 167 ('§') && c >= ' ' && c != 127`.
- **Legacy `§` formatting codes:** `0-9`, `a-f`, `k-o`, `r`.

### 2.5 `CryptManager` (`net/minecraft/util/CryptManager.java`)
- `generateKeyPair()`: RSA **1024-bit** keypair; public key serialized as X.509 `SubjectPublicKeyInfo` DER (`publicKey.getEncoded()`).
- `decryptSharedKey(privateKey, encrypted)`: RSA `PKCS1Padding` (`Cipher.getInstance("RSA")`), returns 16-byte AES-128 key.
- `func_151229_a(mode, secretKey)`: `AES/CFB8/NoPadding` with `IV = secretKey.getEncoded()` (the 16-byte key itself).
- `getServerIdHash(serverId, publicKey, secretKey)`:
  - Concatenate `serverId.as_bytes()` (ISO-8859-1) + `secretKey` (16 bytes) + `publicKey_DER`.
  - Compute SHA-1 (20 bytes).
  - Format using Java `new BigInteger(digest).toString(16)` (signed two's-complement hex: if bit 159 is `1`, negate 20-byte two's-complement value, prepend `'-'`, format lowercase hex with no leading zeros!).

> [!warning] Rust Migration Note
> Standard `hex::encode(sha1)` produces **unsigned** 40-char hex and breaks Mojang auth ~50% of the time! Use `num_bigint::BigInt::from_signed_bytes_be(&sha1_digest).to_str_radix(16)` to match Java's `BigInteger(byte[]).toString(16)` 1-to-1.
