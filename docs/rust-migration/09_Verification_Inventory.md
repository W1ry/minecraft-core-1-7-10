# Verification Inventory

## Automated (run by `cargo test --workspace`)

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
  - `McPotionGolden` -> `mc-world/tests/golden`: `isPotionIngredient`/`getPotionEffect`, `checkFlag`/`isFlagSet`, `applyIngredient` for all `0..=32767` x all 13 ingredients, and `getPotionEffects` for all `0..=32767`.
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
  - a torch dropping when its block is broken, a door placed and opened, sand falling, a fire lit with flint and steel, water poured and taken with buckets, a lily pad put on poured water, a sunflower placed and broken by its top, a flower pot filled, seen (`S35`) and kept across a restart, a hungry player eating cake, a record played in a jukebox and ejected, a bed placed and broken by its head, a sign placed (`S36` editor), written (`C12`), seen by another player (`S33`) and kept across a restart, a cauldron filled with a water bucket and emptied into a water bottle by a survival player, a dragon egg right-clicked and seen teleporting by another player, an item stored in one ender chest and found in another and again after a relog (with `S24` lid events seen by another player), an enchanting table opened (`S2D` type 4), receiving `S31` levels, and enchanting a diamond pickaxe (`C11`) for a survival player, a lever placed and flipped, powered dust beside it, a pressure plate pressed by walking onto it, a piston flipped by a lever, grass dug by hand in survival, diamond ore mined for experience, a chest placed, opened (`S2D`), stored into, closed with `S24` lid events seen by another player, and persisted across restart, a furnace smelting iron ore with coal (`S31` progress, XP, and resuming mid-smelt across restart), a player burning in lava, drowning underwater, and two survival players hitting each other with `pvp=true`/`pvp=false`, a dispenser filled through its window (`S2D` type 3) and fired by a lever with the item and the 1000/2000 effects seen by another player, a dropper feeding a chest, and a brewing stand opened (`S2D` type 5), loaded with water bottle and nether wart, sending `S31` progress, and brewing an awkward potion after 400 ticks.
- **`mc-network/tests/connection.rs`**: transport, encryption, status.
- **`mc-server/tests/crate_dag.rs`**: fails on any forbidden crate dependency (dev-dependencies included).
- `cargo clippy --workspace --all-targets -- -D warnings` as part of the Definition of Done (see `CLAUDE.md` §4). There is no CI; run both locally.
