# Golden-vector generators

| Generator | Output | Covers |
|---|---|---|
| `McCoreGolden.java` | `crates/mc-core/tests/golden/vectors.rs` | Random, math, NBT, chat, crypto |
| `McProtocolGolden.java` | `crates/mc-protocol/tests/golden/vectors.rs` | VarInt, strings, frame splitter/prepender, packet bytes (incl. entity packets S04/S0B/S0C/S13..S19/S1C/S20 and S11/S22/S23/S24/S25/S28/S29/S2D/S2E/S2F/S30/S31/S33/S35/S36), decoder errors, chunk packets, legacy ping, AES stream |
| `McStorageGolden.java` | `crates/mc-storage/tests/golden/vectors.rs` | `NibbleArray`, `ExtendedBlockStorage` reference counts, `RegionFile` sector allocator (byte-exact file), reading a vanilla-written chunk |
| `McWorldLightGolden.java` | `crates/mc-world/tests/golden/vectors.rs` | lighting engine, `World.setBlock`, block behaviours, scheduled updates and liquids (`ItemStack.tryPlaceItemIntoWorld` by a player, `removeBlock`), survival digging (break speed and harvests by a second player), environmental damage (fire, lava, in-wall, drowning + respiration, cactus) and PvP (`attackTargetEntityWithCurrentItem`), chests, furnaces, brewing stands (`TileEntityBrewingStand.updateEntity`, bottle metadata, comparator output, breaking with contents, `"Cauldron"` NBT), flower pots, jukeboxes, dispensers and droppers (with their tile entity NBT; the tile's and the block's own `Random` seeded by reflection), signs (with `TileEntitySign` NBT, `processUpdateSign`'s line check and `ChatAllowedCharacters`), cauldrons (with the generator player's inventory and held stack tags), dragon eggs (teleports with a seeded `World.rand`, checked with `block_is`), ender chests (the generator player's `displayGUIChest` records the inventory it is given and opens a real `ContainerChest`; `isUseableByPlayer`; `TileEntityEnderChest` NBT): a script run on a real `World` (5x5 in-memory chunks, marked loaded), with per-chunk hashes of block ids, metadata, height maps, light arrays and lighting flags |
| `McWorldItems.java` | `crates/mc-world/src/item/vanilla.rs` (source data, not a test) | the registered item table: stack limit, durability, subtypes, tag sharing, placed block, armor type, container item, overridden behaviour hooks, tool materials (`ITEM_TOOLS`), attack damage (`ITEM_ATTACK_DAMAGE`) |
| `McWorldInventoryGolden.java` | `crates/mc-server/tests/inventory_golden/vectors.rs` | `InventoryPlayer` NBT edge cases, `InventoryEnderChest` NBT (`EnderItems`) edge cases, the `ContainerPlayer` slot layout, and the S30/S2F packets its listener receives |
| `McEntityGolden.java` | `crates/mc-server/tests/entity_golden/vectors.rs` | `S0C`/`S1C`/`S20` built from a real `EntityPlayer` (watcher order, first-change quirk, sprint modifier) and `multiplyBy32AndRound` for every size class |
| `McWorldRecipes.java` | `crates/mc-world/src/crafting/vanilla.rs` (source data, not a test) | every vanilla crafting recipe in `CraftingManager` order |
| `McWorldFurnaceRecipes.java` | `crates/mc-world/src/crafting/furnace_vanilla.rs` (source data, not a test) | every vanilla `FurnaceRecipes` smelting recipe + XP and `TileEntityFurnace.getItemBurnTime` fuel table |
| `McCraftingGolden.java` | `crates/mc-world/tests/golden/crafting_vectors.rs` | `findMatchingRecipe` over many grids (shaped, mirrored, shapeless, repair, the special recipes), `ContainerPlayer.slotClick` sequences, `ContainerWorkbench.slotClick` + `onContainerClosed` sequences, `ContainerChest.slotClick` + `onContainerClosed` sequences (single & double chests), `ContainerFurnace.slotClick` + `onContainerClosed` sequences, `ContainerDispenser.slotClick` + `onContainerClosed` sequences, and `ContainerBrewingStand.slotClick` + `onContainerClosed` sequences on real containers |
| `McEnchantGolden.java` | `crates/mc-world/tests/golden/enchant_vectors.rs` | all 24 enchantments' bounds, `canApplyTogether` (24x24), `canApply` (24x315), `calcItemStackEnchantability` + `buildEnchantmentList` across all enchantable items and `0..=15` bookshelves, `TileEntityEnchantmentTable` NBT, bookshelf layouts, and `ContainerEnchantment` replay |
| `McPotionGolden.java` | `crates/mc-world/tests/golden/potion_vectors.rs` | `isPotionIngredient`/`getPotionEffect`, `checkFlag`/`isFlagSet`, `applyIngredient` for all `0..=32767` x all 13 ingredients, and `getPotionEffects` for all `0..=32767` |
| `McWorldBlocks.java` | `crates/mc-world/src/block/vanilla.rs` (source data, not a test) | the registered block table: properties, materials, sounds, item forms, overridden behaviour hooks |

`McCoreGolden.java` produces the expected values for the `mc-core` parity tests. It is compiled against the
decompiled vanilla 1.7.10 sources, so every value comes from the original
classes (`MathHelper`, `NBT*`, `CompressedStreamTools`, `IChatComponent`,
`CryptManager`, …) running on a real JVM. The Rust tests never compare against
hand-written expectations.

## Requirements

- JDK 17+ (vectors were generated on Eclipse Adoptium 21.0.13.1; number
  formatting follows the JDK 19+ `Double.toString` specification).
- The MCP 9.08 workspace from `CLAUDE.md` §4 (`C:\Users\User\Desktop\1710`):
  decompiled sources in `src/minecraft` and the libraries in `jars/libraries`.
- `assets/minecraft/lang/en_US.lang` extracted from `jars/versions/1.7.10/1.7.10.jar`
  (`StringTranslate` loads it during static initialisation).

## Regenerating (Git Bash)

```sh
MCP=/c/Users/User/Desktop/1710
OUT=$(cygpath -m "$(mktemp -d)")   # Windows-style path the JVM can read
CP="$(find $MCP/jars/libraries -name '*.jar' | xargs -n1 cygpath -m | tr '\n' ';')"
(cd "$OUT" && unzip -q "$MCP/jars/versions/1.7.10/1.7.10.jar" 'assets/minecraft/lang/en_US.lang')
javac -nowarn -encoding UTF-8 -cp "$CP" -sourcepath "$(cygpath -m $MCP/src/minecraft)" \
      -d "$OUT/classes" tools/golden-java/McCoreGolden.java
java -cp "$OUT/classes;$OUT;$CP" McCoreGolden crates/mc-core/tests/golden/vectors.rs
cargo test -p mc-core --test golden

# mc-protocol (same $OUT/$CP; Bootstrap.register() needs the full class graph)
javac -nowarn -encoding UTF-8 -cp "$CP" -sourcepath "$(cygpath -m $MCP/src/minecraft)"       -d "$OUT/classes" tools/golden-java/McProtocolGolden.java
java -cp "$OUT/classes;$OUT;$CP" McProtocolGolden crates/mc-protocol/tests/golden/vectors.rs
cargo test -p mc-protocol --test golden

# mc-storage
javac -nowarn -encoding UTF-8 -cp "$CP" -sourcepath "$(cygpath -m $MCP/src/minecraft)"       -d "$OUT/classes" tools/golden-java/McStorageGolden.java
java -cp "$OUT/classes;$OUT;$CP" McStorageGolden crates/mc-storage/tests/golden/vectors.rs
cargo test -p mc-storage --test golden

# mc-world block table
javac -nowarn -encoding UTF-8 -cp "$CP" -sourcepath "$(cygpath -m $MCP/src/minecraft)" \
      -d "$OUT/classes" tools/golden-java/McWorldBlocks.java
java -cp "$OUT/classes;$OUT;$CP" McWorldBlocks crates/mc-world/src/block/vanilla.rs
cargo test -p mc-world

# mc-world item table
javac -nowarn -encoding UTF-8 -cp "$CP" -sourcepath "$(cygpath -m $MCP/src/minecraft)"       -d "$OUT/classes" tools/golden-java/McWorldItems.java
java -cp "$OUT/classes;$OUT;$CP" McWorldItems crates/mc-world/src/item/vanilla.rs

# inventory (test in mc-server: it needs the protocol codecs)
javac -nowarn -encoding UTF-8 -cp "$CP" -sourcepath "$(cygpath -m $MCP/src/minecraft)"       -d "$OUT/classes" tools/golden-java/McWorldInventoryGolden.java
java -cp "$OUT/classes;$OUT;$CP" McWorldInventoryGolden crates/mc-server/tests/inventory_golden/vectors.rs
cargo test -p mc-server --test inventory_golden

# player entity packets (test in mc-server)
javac -nowarn -encoding UTF-8 -cp "$CP" -sourcepath "$(cygpath -m $MCP/src/minecraft)" \
      -d "$OUT/classes" tools/golden-java/McEntityGolden.java
java -cp "$OUT/classes;$OUT;$CP" McEntityGolden crates/mc-server/tests/entity_golden/vectors.rs
cargo test -p mc-server --test entity_golden

# mc-world lighting
javac -nowarn -encoding UTF-8 -cp "$CP" -sourcepath "$(cygpath -m $MCP/src/minecraft)"       -d "$OUT/classes" tools/golden-java/McWorldLightGolden.java
java -cp "$OUT/classes;$OUT;$CP" McWorldLightGolden crates/mc-world/tests/golden/vectors.rs
cargo test -p mc-world --test golden

# mc-world collision boxes (World.getCollidingBoundingBoxes)
javac -nowarn -encoding UTF-8 -cp "$CP" -sourcepath "$(cygpath -m $MCP/src/minecraft)"       -d "$OUT/classes" tools/golden-java/McCollisionGolden.java
java -cp "$OUT/classes;$OUT;$CP" McCollisionGolden crates/mc-world/tests/golden/collision_vectors.rs
cargo test -p mc-world --test golden collision

# mc-world ray tracing (World.rayTraceBlocks over every block and metadata)
javac -nowarn -encoding UTF-8 -cp "$CP" -sourcepath "$(cygpath -m $MCP/src/minecraft)"       -d "$OUT/classes" tools/golden-java/McRayTraceGolden.java
java -cp "$OUT/classes;$OUT;$CP" McRayTraceGolden crates/mc-world/tests/golden/raytrace_vectors.rs
cargo test -p mc-world --test golden raytrace

# mc-world biomes (table + getFloatTemperature samples)
javac -nowarn -encoding UTF-8 -cp "$CP" -sourcepath "$(cygpath -m $MCP/src/minecraft)"       -d "$OUT/classes" tools/golden-java/McWorldBiomes.java
java -cp "$OUT/classes;$OUT;$CP" McWorldBiomes crates/mc-world/src/biome/vanilla.rs crates/mc-world/tests/golden/biome_vectors.rs
cargo test -p mc-world --test golden biome

# mc-world item entities (EntityItem, World.updateEntities)
javac -nowarn -encoding UTF-8 -cp "$CP" -sourcepath "$(cygpath -m $MCP/src/minecraft)"       -d "$OUT/classes" tools/golden-java/McEntityItemGolden.java
java -cp "$OUT/classes;$OUT;$CP" McEntityItemGolden crates/mc-world/tests/golden/entity_item_vectors.rs
cargo test -p mc-world --test golden entity_item

# mc-world enchantments & ContainerEnchantment
javac -nowarn -encoding UTF-8 -cp "$CP" -sourcepath "$(cygpath -m $MCP/src/minecraft)" \
      -d "$OUT/classes" tools/golden-java/McEnchantGolden.java
java -cp "$OUT/classes;$OUT;$CP" McEnchantGolden crates/mc-world/tests/golden/enchant_vectors.rs
cargo test -p mc-world --test golden enchant

# mc-world PotionHelper
javac -nowarn -encoding UTF-8 -cp "$CP" -sourcepath "$(cygpath -m $MCP/src/minecraft)" \
      -d "$OUT/classes" tools/golden-java/McPotionGolden.java
java -cp "$OUT/classes;$OUT;$CP" McPotionGolden crates/mc-world/tests/golden/potion_vectors.rs
cargo test -p mc-world --test golden potion
```

`javac` prints deprecation/unchecked notes for the vanilla sources; they are
expected. On Linux/macOS use `:` as the classpath separator and drop `cygpath`.

## Notes

- `javac -sourcepath` compiles only the vanilla classes the generator reaches
  (roughly the NBT, chat, math and crypto packages plus their dependencies).
- The RSA vectors use a freshly generated key pair and random PKCS#1 padding, so
  those constants change on every run; the test only requires that Rust decrypts
  Java's ciphertext and re-encodes Java's public key byte-for-byte.
- `McProtocolGolden` is fully deterministic. Packets whose constructors need a
  live world or entity (`S21`, `S26`, `C02`, `C0A`, `C0B`, `C01EncryptionResponse`)
  are built with the no-arg constructor and their fields set by reflection.
  Tagged item stacks are compared by decoding only, because the GZIP deflate
  stream differs between zlib implementations.
- Everything else is deterministic, so a regeneration that changes any other
  constant indicates a behaviour difference in the reference sources or JDK.
