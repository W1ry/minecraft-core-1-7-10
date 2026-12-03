# CLAUDE.md — Minecraft 1.7.10 Headless Core Rewrite (Rust)

From-scratch Rust rewrite of the Minecraft 1.7.10 server core (protocol `5`, version `"1.7.10"`) with 1-to-1 vanilla parity, full wire/save compatibility, and mod extension points.
Single source of truth: `docs/rust-migration/00_Index.md`.
Original MCP v9.08 Java source: `c:\Users\User\Desktop\1710\src\minecraft\net\minecraft\` (`server.properties` in `...\jars\`).

## 1. Non-Negotiable Rules
1. **Headless Only:** No rendering, OpenGL, shaders, particles, client audio, GUI screens, Twitch, Realms, or client hooks (`IIconRegister`, `SideOnly`).
2. **100% Vanilla 1.7.10 Parity:**
   - Wire: VarInt (<=3 bytes), big-endian, `AES/CFB8/NoPadding`, Mojang Yggdrasil SHA-1 hex (`BigInteger.toString(16)`), GZIP NBT in packets, `DataWatcher` bit-packed headers, `S21`/`S26` zlib layout.
   - Storage: Anvil `.mca`, `level.dat`, `playerdata/<uuid>.dat`, `ops`/`whitelist`/`banned-*`/`usercache.json`.
   - Sim: 20 TPS (50ms/tick, 2000ms catch-up clamp), exact 65536-entry `MathHelper::SIN_TABLE` + `f32` rounding, exact 48-bit `JavaRandom` LCG & `GenLayer` LCG (never `StdRng`).
3. **Mod-Ready & Fast Hot Path:** No closed `enum BlockId`/`ItemId` matches in core loops. Use dynamic string+numeric registries (`mc-core::collections` + `mc-mod-api`), flat `Vec<BlockFastProps>` indexed by `u16` `BlockId` for O(1) hot-path reads, `dyn BlockBehavior` only on cold/event paths.
4. **Strict Acyclic Crates:** `mc-network` -/> `mc-world`/`mc-server`; `mc-storage` -/> `mc-world` impls (use DTOs + NBT); `mc-world` -/> sockets/files/`sleep`. Enforced by `crate_dag.rs`.
5. **Rust Performance:** `tokio` + reusable `BytesMut`; off-tick `rayon` chunk compression (`libdeflater`/`zlib-rs`) with dirty-cached `Bytes`; lazy `Option<Box<ChunkSection>>`; stack `Copy` math (`AxisAlignedBB`, `Vec3`, `BlockPos`); `FxHashMap`/`AHashMap`; iterative lighting engine; off-tick `.mca` I/O & worldgen.

## 2. Workspace Crates
- `crates/mc-core` — math, `JavaRandom`, registries, NBT, `IChatComponent`, crypto.
- `crates/mc-protocol` — VarInt framing, FSM, `DataWatcher`, all 99 wire packets.
- `crates/mc-network` — Tokio TCP, encryption, Mojang `hasJoined`, RCON.
- `crates/mc-storage` — Anvil `.mca`, `level.dat`, `playerdata`, JSON lists.
- `crates/mc-world` — blocks/items/TEs, containers, entities/AI, world tick/lighting, worldgen.
- `crates/mc-mod-api` — registry traits, `EventBus`, `CustomPayload`, `ExtraDataMap`.
- `crates/mc-server` — 20 TPS loop, `WorldServer`, `PlayerManager`, `NetHandlerPlayServer`, commands.

## 3. Workflow & Anti-Stub Rules
- **Zero Silent Stubs:** Never leave `todo!()`, `unimplemented!()`, or placeholders. Unported callbacks must return `mc_world::edit::Unsupported`. Split oversized tasks in the checklist instead of truncating.
- **One Focused Sub-Module per Session:** Read `docs/rust-migration/06_Migration_Checklist.md` for current order and the relevant `04_Modules/<Module>.md` (check every `> [!warning] Rust Migration Note`) before coding.
- **On-Demand Docs (read only when needed):**
  - Test & golden vector inventory: `docs/rust-migration/09_Verification_Inventory.md`
  - Manual client QA & known limitations: `docs/rust-migration/08_Manual_QA.md`
- **Bug Reports:** Ask for steps taken, observed behavior, and server `ERROR`/`WARN`/crash output.

## 4. Check Cycle & Definition of Done
- **Intermediate steps:** Fast checks only — `cargo check` and targeted `cargo test -p <crate> <test_name>`. Do NOT run `clippy -D warnings` or write redundant unit tests for simple wrappers already covered by golden/e2e tests.
- **Before final commit (run once):**
  1. `cargo test --workspace` (golden vectors, unit, e2e, `crate_dag.rs`).
  2. `cargo clippy --workspace --all-targets -- -D warnings`.
  3. Check off items in `docs/rust-migration/06_Migration_Checklist.md`.
  4. Log any vanilla quirks in `docs/rust-migration/07_Vanilla_Quirks.md` (kept/fixed).

## 5. Offloading Work & Review to Antigravity
Delegate heavy work to the `antigravity` CLI to save Claude Code quota — not only read-only review but also working mode. Recommended for: analysing large parts of the Java 1.7.10 sources, planning complex merges, generating boilerplate and mechanical edits, drafting a whole checklist step, and reviews.
- **Working mode:** run it in its own git worktree (`git worktree add ../ag-<task> -b ag-<task> <base>`) with `--mode accept-edits`, a brief written to a file (`-p "$(cat brief.md)"`), and `--print-timeout` large enough for the task. Tell it to follow this file, not to commit or push, and to report files changed, golden coverage, mutations and test/clippy results.
- **Before merging its work:** verify it like any other change — read the diff against the Java source, check for stubs and for a mutation left applied after an interrupted run, run your own mutation checks on its rules and extend the goldens until each is caught, then the Definition of Done (§4). Commit on its branch, then merge.
- **Review:** run it read-only when explicitly requested or when closing a major milestone (worldgen, mobs, etc.):
```bash
git diff <milestone-base>..HEAD -- . ':!**/vectors.rs' > .tmp_review.diff
antigravity --mode plan --print-timeout 900s -p "Review .tmp_review.diff against docs/rust-migration/ for Minecraft 1.7.10 (protocol 5) 1-to-1 parity, wire-format bugs, panics on untrusted input, and Rust performance issues. Do not modify files. List only concrete CRITICAL and WARNING issues with file:line."
rm .tmp_review.diff
```
Verify every finding against code + Java source before acting; fix all confirmed CRITICALs. If unavailable/quota exhausted, do the work or self-review in Claude Code and note it in the report.

## 6. Token & Context Discipline
- Never read large files whole; use `Grep` + targeted line ranges.
- Delegate all MCP Java source and `docs/rust-migration/` lookups to `java-reader` (Haiku).
- Delegate `cargo check` / targeted `cargo test -p` runs to `test-runner` (Haiku) so raw logs stay out of main context.
- Max 1–2 parallel subagents at a time; never spawn Opus subagents.
- Keep responses terse (facts, file:line, next step — no code recaps). Stop and ask after 2 failed attempts on the same error.
