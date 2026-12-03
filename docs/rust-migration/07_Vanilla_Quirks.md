# 07 — Known Bugs and Quirks in the Vanilla 1.7.10 Code

Bugs, oddities and dead code found in the vanilla 1.7.10 server while porting it. Each entry says what this rewrite does about it.

- **Kept:** reproduced on purpose. A vanilla client or save can observe the difference, so 1-to-1 parity wins over the cleaner behaviour.
- **Fixed:** the vanilla behaviour corrupts data, crashes, or lets untrusted input through. It is replaced, and the deviation is also noted in [[06_Migration_Checklist]].

Add an entry whenever a port turns up a new one. Cite the Java class and method, as in the entries below.

---

## Network and protocol

| Quirk | Where | Status |
|---|---|---|
| `S3F` payloads over 65535 bytes: the length is written as a `short` and truncated, so the client desynchronises. | `S3FPacketCustomPayload` | **Fixed:** such payloads are rejected. |
| `NetHandlerPlayServer.processPlayer` checks `Math.abs(x) > 3.2E7`. That comparison is false for NaN, so NaN and infinite positions get through. | `NetHandlerPlayServer` | **Fixed:** non-finite coordinates kick with "Illegal position". |
| The tracker uses Java `int` arithmetic. A client can send infinite rotations, after which `Math.abs(Integer.MIN_VALUE)` stays negative and the deltas wrap. | `EntityTrackerEntry.updatePlayerList` | **Kept:** wrapping arithmetic, so the same packets come out. |
| The tracker's range check divides first: `(double) (encodedPosX / 32)`. Integer division truncates toward zero, not down. | `EntityTrackerEntry.updatePlayerEntity` | **Kept.** |
| `S0C` truncates the rotation (`(byte) (int) (yaw * 256 / 360)`), while the move packets floor it (`floor_float`). | `S0CPacketSpawnPlayer` vs `EntityTrackerEntry` | **Kept.** |
| `DataWatcher` objects start as *watched*. The first `getChanged` after any update therefore also carries every object never sent that way. | `DataWatcher.addObject` | **Kept.** |
| `DataWatcher` writes objects in `HashMap` iteration order (by bucket), not by id. | `DataWatcher` | **Kept.** |
| `DataWatcher.updateObject` compares with `equals`. `ItemStack` does not override it, so setting any stack always counts as a change. | `DataWatcher` | **Kept.** |
| A stack whose size changes in place (pickup) is not re-sent. The watcher holds the same object, and nothing marks it changed. | `EntityItem.onCollideWithPlayer` | **Kept:** the new size goes out with the next metadata update. |

## Server loop and players

| Quirk | Where | Status |
|---|---|---|
| The 2000 ms catch-up clamp only applies together with the rate-limited "Can't keep up" warning (every 15 s). | `MinecraftServer.run` | **Kept.** |
| A second login reads the player file *before* the old session is saved and removed. The new session can see stale data, and the old session's later save can overwrite the new one. | `ServerConfigurationManager.createPlayerForUser` | **Fixed:** the old session is saved and removed first. |
| `onUpdateEntity` (item pickup and similar) runs at the position from *before* the movement packet applies, so pickup happens one packet late. | `NetHandlerPlayServer.processPlayer` | **Kept.** |
| `InventoryPlayer.decrStackSize` throws `ArrayIndexOutOfBoundsException` for an index past the armour, and so do Q drops with an out-of-range `currentItem` loaded from a save. | `InventoryPlayer` | **Fixed:** the action is ignored instead of crashing. |

## Storage

| Quirk | Where | Status |
|---|---|---|
| When a region file's length is not a multiple of 4 KiB, the padding zeros are written at the *start* of the file, over the offset table. | `RegionFile` constructor | **Fixed:** padding goes at the end. |
| A chunk record stored at the wrong location gets its fix written into the wrong compound. | `AnvilChunkLoader.checkedReadChunkFromNBT` | **Fixed:** the record is relocated properly. |
| Banned IPs keyed by socket text are cut at the first `:`, which breaks IPv6 addresses. | `ServerConfigurationManager` / `BanList` | **Fixed:** the full IP text is the key. |
| A renamed player keeps the old name in the by-id map of the profile cache. | `PlayerProfileCache` | **Fixed:** both maps are updated. |
| An item entity whose stack fails to load (unknown item id) is never removed. `getEntityItem()` substitutes a stone, so the `null` checks in `onUpdate` and `readEntityFromNBT` are dead code. The entity lives on as one stone, and picking it up gives stone. | `EntityItem` | **Kept.** |

## World

| Quirk | Where | Status |
|---|---|---|
| `queuedLightChecks` starts at 4096 and only the Nether generator resets it, so overworld chunks never run the gradual relight. | `Chunk.func_150804_b` | **Kept.** |
| Superflat chunks: the `yBase` offset of the layer list is applied in a way that differs from the preset's meaning. | `ChunkProviderFlat` / `FlatGeneratorInfo` | **Kept:** same terrain and spawn as vanilla for a given seed. |
| Blocks keep their bounds in mutable fields of the *shared* block instance. A collision box or `isBlockFullCube` can read bounds left there by an unrelated block of the same type: chests, anvils, fences, slabs, panes, stairs, hoppers, cauldrons, piston heads, brewing stands, end portal frames, and ladders with metadata outside 2..5. The result depends on call history. | `Block.getCollisionBoundingBoxFromPool` | **Kept where deterministic:** each class uses the bounds its own `addCollisionBoxesToList` leaves (or its constructor bounds), which is what a server that never ray-traces those blocks holds. |
| `BlockEndPortal` has an empty `addCollisionBoxesToList` but full-cube bounds, so `isBlockFullCube` says true for a block you fall through. | `BlockEndPortal` | **Kept.** |
| `updateNeighborsAboutBlockChange` only tells comparators, not repeaters, despite the name of the helper it uses. | `World.updateNeighborsAboutBlockChange` | **Kept.** |
| `pushOutOfBlocks` computes whether the side below is open, but never chooses it. Its starting choice is "up". | `Entity.pushOutOfBlocks` | **Kept.** |
| `field_70135_K` is set to true in the `Entity` constructor and never changed. The branches of `moveEntity` that zero the whole move when it is false are dead code. | `Entity.moveEntity` | Not ported (dead). |
| A fresh entity has `fire = 0`, so its first tick in fire only sets `fire` to 1 instead of setting it alight for 8 seconds. That only happens once `fire` has dropped to -1 after a tick out of fire. | `Entity.moveEntity` | **Kept.** |
| `chunkCoordY` is stored clamped to 0..15 but compared unclamped. An entity below y=0 or above y=255 is removed and re-added to its chunk list every tick, which moves it to the end of the list (and changes merge and pickup order). | `World.updateEntityWithOptionalForce` / `Chunk.addEntity` | **Kept.** |
| `getEntitiesWithinAABB(EntityItem.class, ...)` includes the item itself; `combineItems` relies on its `this == other` check. | `EntityItem.searchForOtherItemsNearby` | **Kept** (same result). |
| `EntityItem.handleWaterMovement` never sets `inWater`, so for items `isWet()` only sees rain. | `EntityItem` | **Kept.** |
| `dropBlockAsItemWithChance` draws `rand.nextFloat()` for every stack even at chance 1, so every drop advances `World.rand` once more than needed. | `Block.dropBlockAsItemWithChance` | **Kept.** |
| `BlockAir` overrides `dropBlockAsItemWithChance` with an empty method, so water flowing into air draws nothing from `World.rand`, while washing any other block away does. | `BlockAir`, `BlockDynamicLiquid.func_149813_h` | **Kept.** |
| A torch's `canPlaceBlockAt` uses `isBlockNormalCubeDefault(..., true)`: next to an unloaded chunk it counts as supported and never drops. | `BlockTorch` | **Kept.** |
| Breaking a door's upper half in creative removes the lower half first (`onBlockHarvested`), which already removes the upper one, so `removeBlock` reports that nothing was removed. | `BlockDoor.onBlockHarvested` | **Kept.** |
| Breaking a door's lower half by hand drops nothing through its neighbour reaction: the upper half only checks the block below and is removed without a drop (survival drops come from `harvestBlock`). | `BlockDoor.onNeighborBlockChange` | **Kept.** |
| `ItemDoor` places a door inside players and mobs: unlike `ItemBlock` it never checks for entities in the way, and it plays no place sound. | `ItemDoor.onItemUse` | **Kept.** |
| `EntityFallingBlock.onUpdate` never calls `super.onUpdate()`: a falling block is not pushed by water, does not burn or count fire down, and is not killed below y = -64 (it drops after 100 ticks outside 1..256 instead). | `EntityFallingBlock` | **Kept.** |
| A falling block loaded from a save keeps `Entity`'s default 0.6 x 1.8 box and `yOffset` 0: only the spawning constructor calls `setSize(0.98, 0.98)`. | `EntityFallingBlock(World)` | **Kept.** |
| A falling block removes its block on its first tick, not when it spawns, so for one tick both exist. | `EntityFallingBlock.onUpdate` | **Kept.** |
| A plant that loses its ground is cleared with flag 2: its neighbours are not told, so a plant on top of it (or anything else around) does not react until something else changes. | `BlockBush.checkAndDropBlock` | **Kept.** |
| A sapling placed with item damage above 7 keeps the high bits in its metadata; it drops `clamp(meta & 7, 0, 5)`. | `BlockSapling.damageDropped` | **Kept.** |
| The random-tick pass visits the active chunks in `HashSet<ChunkCoordIntPair>` order, which depends on the table's size, and the table never shrinks: the order (and so where `updateLCG` lands) depends on how many chunks were ever active at once. | `World.activeChunkSet` | **Kept.** |
| Flowing water and lava are random-ticked as well as scheduled, so they keep moving now and then even with no update pending. | `BlockDynamicLiquid.updateTick` | **Kept.** |
| The lightning roll `rand.nextInt(100000)` runs for every active chunk every tick, even when it is not raining. | `WorldServer.func_147456_g` | **Kept.** |
| `BiomeGenBase.getBiome` checks `id <= biomeList.length` instead of `<`, so id 256 would throw (stored biome bytes never reach it). | `BiomeGenBase.getBiome` | **Kept** (unreachable). |
| The leaf-decay distance grid is one array per leaf block class, shared by every decay check; a check near unloaded chunks skips filling it and decides from what the previous check left there. | `BlockLeaves.field_150128_a` | **Kept.** |
| Leaves replace `dropBlockAsItemWithChance` and ignore the chance argument (and their own `quantityDropped`). | `BlockLeaves.dropBlockAsItemWithChance` | **Kept.** |
| A snow block (opaque) never holds block light above 0, so it only melts if light reaches it some other way; only snow layers melt next to a light. | `BlockSnowBlock.updateTick` | **Kept.** |
| Grass and mycelium spread down to three blocks below themselves but only one above. | `BlockGrass.updateTick` | **Kept.** |
| Crops and stems check the light one block above themselves, not at their own position. | `BlockCrops.updateTick`, `BlockStem.updateTick` | **Kept.** |
| Farmland only sees water at its own level or one above, never below. | `BlockFarmland.func_149821_m` | **Kept.** |
| Sugar cane on top of sugar cane never checks its water; only the bottom block drops when the water goes, and the ones above follow through their own neighbour checks. | `BlockReed.updateTick` | **Kept.** |
| A vine keeps a face whose block is gone as long as the vine above hangs on the same face, so vines can float in the air beside nothing. | `BlockVine.func_150094_e` | **Kept.** |
| Vines spread with flag 2 only: the new vines tell no neighbour, so nothing reacts to vines growing. | `BlockVine.updateTick` | **Kept.** |
| A stem rolls its growth chance even when it is grown and a fruit already sits beside it (the roll just does nothing). | `BlockStem.updateTick` | **Kept.** |
| Acacia and dark oak stairs (and fence gates) are missing from the fire table: they never catch fire. | `BlockFire.func_149843_e` | **Kept.** |
| A fire that finds itself unsupported sets itself to air but carries on with the update: it still schedules a tick for the empty spot and can still spread from it. | `BlockFire.updateTick` | **Kept.** |
| Fire's metadata can be left on the air block where a fire just went out (the update ages the empty spot). | `BlockFire.updateTick` | **Kept.** |
| Selection bounds live in the block singleton: a brewing stand's and an end portal frame's stay at their item-render bounds after the first collision check anywhere, and a ladder, button or piston with impossible metadata keeps the bounds of the last one traced. | `Block.minX..maxZ`, `BlockBrewingStand`, `BlockEndPortalFrame`, `BlockLadder`, `BlockButton` | **Kept** (the port refuses those traces). |
| Powered rails and detector rails decide their selection height from the raw metadata, so a powered ascending rail (8 + 2..5) is traced as a flat rail. | `BlockRailBase.setBlockBoundsBasedOnState` | **Kept.** |
| A stair's `field_150152_N` is set by its first ray trace and never cleared, so its bounds stay at the last octant afterwards. | `BlockStairs.collisionRayTrace` | **Kept** (only the trace reads them). |
| A bucket poured at the air just above the build limit (y = 256) is emptied although nothing is placed. | `ItemBucket.tryPlaceContainedLiquid` | **Kept.** |
| A ray only stops at a still liquid with metadata 0, so the bucket's own metadata check never fails. | `ItemBucket.onItemRightClick` | **Kept.** |
| The redstone torch burnout list is a static map keyed by `World`, kept in memory only and pruned only when some torch updates; only a torch going out records a toggle, so a torch burns out after eight times going out (sixteen flips) within 60 ticks. | `BlockRedstoneTorch.field_150112_b` | **Kept.** |
| A button's placement keeps bit 8 of whatever metadata the air at the spot had, so a button can be placed already pressed (and never scheduled to come out). | `BlockButton.onBlockPlaced` | **Kept.** |
| Any entity touching a pressed wooden button lets it out at once (only arrows hold it in). | `BlockButton.activateButton` | **Kept.** |
| A burnt-out redstone torch only lights again on a random tick or a neighbour change, not on its own schedule. | `BlockRedstoneTorch.updateTick` | **Kept.** |
| A wire being broken runs a power update on its own spot, which writes metadata into the air; `Chunk.func_150807_a` then overwrites it with 0 after `breakBlock`, so only the extra notifications remain. | `BlockRedstoneWire.breakBlock` | **Kept.** |
| The wire's `canProvidePower` is a field of the block singleton, switched off while any wire reads the power around it, so every wire in every world stops providing power for that moment. | `BlockRedstoneWire.field_150181_a` | **Kept.** |
| During one update a door at the end of a wire can open and close several times as the power spreads and settles (one `1003` sound each). | `BlockRedstoneWire.func_150177_e` | **Kept.** |
| `func_150175_a` takes a source position but is only ever called with the wire itself, so its step checks against the source's height are always true. | `BlockRedstoneWire.func_150175_a` | **Kept.** |
| An unpowered repeater's update always switches it on, whatever its input; with no input it then schedules switching off, which stretches a short pulse to the full delay. | `BlockRedstoneDiode.updateTick` | **Kept.** |
| `isBlockTickScheduledThisTick` builds a `NextTickListEntry` to compare, which takes an id from the global counter and so shifts the order of later updates with equal time and priority. | `WorldServer.isBlockTickScheduledThisTick` | **Kept.** |
| A repeater placed by `ItemReed` first runs `onBlockAdded` with metadata 0 (notifying the block north of it) and only then gets its facing in `onBlockPlacedBy`. | `ItemReed.onItemUse` | **Kept.** |
| A trap door that drops because its block went carries on with its update on the now empty spot: next to power it writes metadata 4 into the air and plays the door sound again. | `BlockTrapDoor.onNeighborBlockChange` | **Kept.** |
| A fence gate opened from its back turns round to open away from the player; opened from the front it keeps its facing. | `BlockFenceGate.onBlockActivated` | **Kept.** |
| `getEntitiesWithinAABB` also returns entities already marked dead (merged items) until the entity loop removes them, so they still press plates for the rest of that tick. | `World.getEntitiesWithinAABB` | **Kept.** |
| Entities only update where every chunk within 32 blocks is loaded, so items next to unloaded chunks hang in the air and never reach a plate. | `World.updateEntityWithOptionalForce` | **Kept.** |
| A moving piston head's collision box is whatever bounds the head block last had (full after any collision check, a thin plate after a ray trace); the port uses the full cube. | `BlockPistonMoving.func_149964_a` | **Kept** (full cube). |
| A tile entity landing pushes the entities in its full block 0.25 along the facing, also when a sticky piston pulls the block back. | `TileEntityPiston.updateEntity` | **Kept.** |
| Pistons are powered from around the block above them (quasi-connectivity) but are not told when that power changes; they move on their next neighbour change. | `BlockPistonBase.isIndirectlyPowered` | **Kept.** |
| `World.addBlockEvent` runs the event at once, `WorldServer` queues it to the end of the tick. | `WorldServer.addBlockEvent` | **Kept** (server behaviour). |
| `onBlockClicked` on air still starts a dig with progress 10 (the hardness defaults to 1). | `ItemInWorldManager.onBlockClicked` | **Kept.** |
| A finish packet that comes early is counted from the first click: the block breaks once it would have been done anyway, and the cracks jump straight to 10. | `ItemInWorldManager.blockRemoving` / `updateBlockRemoving` | **Kept.** |
| The efficiency bonus checks `canItemHarvestBlock` only when the speed is at most 1, which never holds inside the `speed > 1` branch, so the full bonus always applies. | `EntityPlayer.getBreakSpeed` | **Kept.** |
| A snow layer's `harvestBlock` sets the spot to air again after `removeBlock` already did, and adds no exhaustion. | `BlockSnow.harvestBlock` | **Kept.** |
| A tool that breaks on the last block still lets that block drop (the harvest check was made before the wear), but loses silk touch and fortune for it. | `ItemInWorldManager.tryHarvestBlock` | **Kept.** |
| Glowstone with a negative fortune level (only from edited NBT) throws in `nextInt(fortune + 1)`; the port gives no bonus instead. | `BlockGlowstone.quantityDroppedWithBonus` | **Fixed** (no crash). |
| An experience orb's bounce (`motionY *= -0.9` on the ground) never does anything: landing has already zeroed `motionY`. | `EntityXPOrb.onUpdate` | **Kept.** |
| An orb keeps flying to a player who logged out (it holds the player object, frozen where it left). | `EntityXPOrb.closestPlayer` | **Fixed** (it looks for another player). |
| Experience orbs are dropped by ores even with `doTileDrops` off. | `Block.dropXpOnBlockBreak` | **Kept.** |
| `sendSlotContents` skips `SlotCrafting` (slot 0) even when `detectAndSendChanges` runs; clients compute the result locally and only receive slot 0 inside `S30` on a resync. | `EntityPlayerMP.sendSlotContents` | **Kept.** |
| `processClickWindow` runs `slotClick` before checking `areItemStacksEqual(clickedItem, ret)`, so a desynced click still mutates the server's window before sending `S32(accepted=false)` + `S30` + `S2F(-1, -1)`. | `NetHandlerPlayServer.processClickWindow` | **Kept.** |
| Cloning a `written_book` with no NBT tag calls `getTagCompound().copy()` and throws `NullPointerException`. | `RecipeBookCloning.getCraftingResult` | **Fixed** (copies `Option<NbtCompound>` safely). |
| `RecipeFireworks` indexes `ItemDye.dyeColors[meta]` without bounds checking; out-of-range dye metadata throws `ArrayIndexOutOfBoundsException`. | `RecipeFireworks.matches` | **Fixed** (no match on out-of-range metadata). |
| `EntityPlayerMP.updateFallState` is empty; only `handleFalling` (driven by client movement packets) counts the fall and triggers `fall` / `onFallenUpon`. | `EntityPlayerMP.updateFallState`, `EntityPlayerMP.handleFalling` | **Kept.** |
| On dedicated servers with `pvp` enabled, fall damage bypasses spawn protection (`field_147101_bU`). | `EntityPlayerMP.attackEntityFrom` | **Kept.** |
| The `showDeathMessages` game rule does not exist in 1.7.10: death messages are always broadcast to all players. | `EntityPlayerMP.onDeath` | **Kept.** |
| A lethal hit is recorded after `setHealth`, and recording first forgets the fight when the player is no longer alive: the death message only sees the killing hit, so `death.fell.assist`, `.finish` and `.killer` never appear. | `EntityPlayer.damageEntity`, `CombatTracker.func_94547_a` | **Kept** (the branches are ported but unreachable). |
| A tripwire hook schedules its own re-check 10 ticks after the wire reports, which only repeats a check that already gave its result. | `BlockTripWireHook.func_150136_a` | **Kept.** |
| `ItemLilyPad.onItemRightClick` checks that the water it hits has metadata 0, but the liquid ray trace only ever stops at liquids with metadata 0, so the check never fails. | `ItemLilyPad.onItemRightClick`, `BlockLiquid.canCollideCheck` | **Kept.** |
| `BlockDoublePlant.harvestBlock` handles shears on an upper half, but a survival player never reaches it: `onBlockHarvested` removes the lower half first, the upper half then removes itself, and `setBlockToAir` on it returns false. | `BlockDoublePlant.onBlockHarvested`, `ItemInWorldManager.removeBlock` | **Kept.** |
| A flower pot filled by a right-click takes the plant's data value as its metadata, which `createNewTileEntity` reads as a different plant (a red tulip, data 4, is a birch sapling there); only the tile entity's `Item`/`Data` say what is in the pot. | `BlockFlowerPot.onBlockActivated`, `createNewTileEntity` | **Kept.** |
| A bed only checks for its other half, never for the ground: it stays floating when the block under either half goes. | `BlockBed.onNeighborBlockChange` | **Kept.** |
| `ItemBed` needs both spots to be air (`isAirBlock`), so unlike block items it cannot replace tall grass, a snow layer or vines, and it plays no place sound. | `ItemBed.onItemUse` | **Kept.** |
| `ItemBed` uses up the bed even when the foot could not be set (only at `y = 256`, which a player cannot reach: clicking the top of a block at `y = 255` is refused first). | `ItemBed.onItemUse`, `NetHandlerPlayServer.processPlayerBlockPlacement` | **Kept.** |
| A sign stays editable after its text arrives: the server never calls `setEditable(false)`, so the player the editor opened for can send `C12` for that sign again and again until the chunk is reloaded (`readFromNBT` makes it non-editable) or the player relogs (a new `EntityPlayerMP`). | `NetHandlerPlayServer.processUpdateSign`, `TileEntitySign` | **Kept.** |
| `ItemSign.onItemUse` takes one sign from the stack even when `setBlock` fails (a sign put on top of a block at `y = 255`); on a server the build-height check in `processPlayerBlockPlacement` stops that click first. | `ItemSign.onItemUse` | **Kept.** |
| `processUpdateSign` refuses `§` in sign text (the line becomes `!?`), so colour codes only reach signs written by other means (NBT); `readFromNBT` cuts longer lines to 15 UTF-16 units, which can split a surrogate pair: Java keeps the lone high surrogate, the Rust port holds it as U+FFFD (the NBT reader's decoding of a lone surrogate). | `NetHandlerPlayServer.processUpdateSign`, `TileEntitySign.readFromNBT` | **Kept** (the lone surrogate is the port's only difference). |
| `processUpdateSign` at a sign block without a tile entity creates a fresh one through `getTileEntity` (editable, no player), then refuses the text with the "non-editable sign" warning. | `World.getTileEntity`, `Chunk.func_150806_e` | **Kept.** |
| A cauldron takes a level for any leather armour piece, dyed or not: `onBlockActivated` never checks `hasColor`, so washing undyed armour only empties the cauldron. | `BlockCauldron.onBlockActivated` | **Kept.** |
| A glass bottle that takes water from a cauldron makes `onBlockActivated` return false, so the click goes on to `tryPlaceItemIntoWorld` with the bottle (which does nothing); with a full inventory the water bottle is spawned with no pickup delay and `Math.random` motion, unlike `dropPlayerItemWithRandomChoice`. | `BlockCauldron.onBlockActivated` | **Kept.** |
| `removeColor` keeps the emptied `display` compound on the armour after taking `color` out. | `ItemArmor.removeColor` | **Kept.** |
| A dragon egg teleported to a spot above or below the world is lost: `getBlock` reads air outside the world, so the search can pick such a spot, `setBlock` fails there, and the old spot is set to air all the same. | `BlockDragonEgg.func_150019_m` | **Kept.** |
| A falling dragon egg loses its metadata (the falling entity is made without it, and the instant fall places metadata 0), while a teleported egg keeps it. | `BlockDragonEgg.func_150018_e` | **Kept.** |
| A survival player who hits a dragon egg starts digging the spot it just left: the dig uses the hardness of the egg read before `onBlockClicked`, so the other players get an `S25` for the empty spot. | `ItemInWorldManager.onBlockClicked` | **Kept.** |
| A dispenser or dropper's custom name counts as custom whenever it is set (`!= null`), so an empty `CustomName` tag gives an empty window title; chests and furnaces want a non-empty name. | `TileEntityDispenser.isCustomInventoryName` | **Kept.** |
| A dropper whose metadata & 7 is 6 or 7 throws (`Facing.offsetsXForSide[6]`) when it fires; a dispenser wraps it (`EnumFacing.getFront` takes it modulo 6). Only corrupt data can give such a facing. | `BlockDropper.func_149941_e` | **Fixed:** the tick is refused and waits instead of crashing. |
| A dropper facing a chest with a solid block on top does not fill it (`BlockChest.func_149951_m` gives no inventory) and drops the item into the world instead. | `TileEntityHopper.func_145893_b` | **Kept.** |
| A dropper that cannot put its item in still rewrites the slot with a copy and calls `markDirty`, waking comparators around it. | `BlockDropper.func_149941_e` | **Kept.** |
| The bone meal dispense behaviour's "worked" flag is one field of the shared behaviour object and is never set back: after one failed bone meal dispense, every later dye or bone meal dispense on the server clicks 1001 instead of 1000. | `Bootstrap` (`Items.dye` behaviour, `field_150838_b`) | **Kept** (bone meal dispensing is not ported yet, so the flag cannot fall yet). |
| `func_146102_a` (dispenser GUI) replaces the open container without closing it, unlike `displayGUIChest`. | `EntityPlayerMP.func_146102_a` | **Kept.** |
| Every ender chest sends block event 1 (`S24`) with its player count every 20 ticks, used or not: `++field_145974_k % 20 * 4 == 0` parses as `(k % 20) * 4 == 0`, so the `* 4` changes nothing. | `TileEntityEnderChest.updateEntity` | **Kept.** |
| Right-clicking an ender chest while an ender chest window is open (only a modified client can) sets the new chest as the inventory's chest before `displayGUIChest` closes the old window: the close counts the player out of the new chest (and forgets it), so the old chest keeps its count and the new one drops to -1 and stays there (the 20-tick event resends it, the lid never opens for one player). | `BlockEnderChest.onBlockActivated`, `EntityPlayerMP.displayGUIChest` | **Kept.** |
| A window closed after its ender chest was broken still queues block event 1 for the removed tile entity; it is dropped unless an ender chest stands there again when the events run, which then takes the old chest's count. | `TileEntityEnderChest.func_145970_b` | **Fixed:** a removed tile entity is not told (the event is not queued). |
| `EnchantmentHelper.mapEnchantmentData` collects the candidates in a `java.util.HashMap` and `WeightedRandom` walks its values in iteration order, so which enchantment a roll picks depends on the JVM's `HashMap` bucket order (Java 7 spreads hashes differently from Java 8+). The port follows Java 8+, which the goldens are generated on. | `EnchantmentHelper.mapEnchantmentData`, `buildEnchantmentList` | **Kept** (Java 8+ order). |
| A torch whose metadata is 0 (no facing) only gets one in `onBlockAdded` and its random tick; a ladder with metadata outside 2..5 drops on the next neighbour change. | `BlockTorch`, `BlockLadder` | **Kept.** |
| Number-key swap (mode 2) on a crafting grid slot (`1..=9` in `ContainerWorkbench` / `1..=4` in `ContainerPlayer`) with an occupied hotbar slot moves the hotbar stack via `addItemStackToInventory` instead of swapping directly, because the grid's inventory is not `InventoryPlayer`. | `Container.slotClick` (mode 2) | **Kept.** |
| `displayGUIWorkbench` sends `S2DPacketOpenWindow` with title `"Crafting"` (`useProvidedTitle = true`) rather than `"container.crafting"`, and overwrites `openContainer` without calling `closeScreen()` first. | `EntityPlayerMP.displayGUIWorkbench` | **Kept.** |
| `BlockChest.breakBlock` spawns `EntityItem`s with `delayBeforeCanPickup = 0` and Gaussian motion rather than `Block.dropBlockAsItem`'s 10-tick pickup delay. | `BlockChest.breakBlock` | **Kept.** |
| `TileEntityChest.updateEntity` resyncs `numPlayersUsing` every 200 ticks (`(ticksSinceSync + x + y + z) % 200 == 0`) without emitting a block event (`S24`). | `TileEntityChest.updateEntity` | **Kept.** |
| `SlotFurnace.onCrafting` only scales XP when `xp < 1.0F`; recipes with `xp >= 1.0F` (including any mod recipe > 1.0) award `1` XP per item. | `SlotFurnace.onCrafting` | **Kept.** |
| `EntityPlayer` sets `fireResistance = 20`, so standing in fire takes 20 ticks before `setFire(8)` triggers (while `inFire` 1 still hurts immediately); `attackTargetEntityWithCurrentItem` sets `fire` to 1s before `attackEntityFrom` and extinguishes on failure only if the target was not already burning. | `EntityPlayer` constructor & `attackTargetEntityWithCurrentItem` | **Kept.** |
| `EnchantmentDurability`, `EnchantmentDigging`, `EnchantmentUntouching`, `EnchantmentLootBonus`, `EnchantmentKnockback`, `EnchantmentFireAspect`, `EnchantmentFishingSpeed`, and `EnchantmentThorns` all compute `getMaxEnchantability(level)` as `super.getMinEnchantability(level) + 50` (`51 + level * 10`) instead of `this.getMinEnchantability(level) + 50`. | `Enchantment*.getMaxEnchantability` | **Kept.** |
| `canApplyTogether` is asymmetric between Silk Touch (33) and Looting (21) / Luck of the Sea (61): `silkTouch.canApplyTogether(looting)` is `true`, whereas `looting.canApplyTogether(silkTouch)` is `false`. | `EnchantmentUntouching.canApplyTogether`, `EnchantmentLootBonus.canApplyTogether` | **Kept.** |
| `Slot.putStack` calls `InventoryBasic.setInventorySlotContents` (which calls `markDirty()`) and then `Slot.onSlotChanged()` (which calls `markDirty()` again), running `ContainerEnchantment.onCraftMatrixChanged` and advancing `ContainerEnchantment.rand` twice per slot placement. | `Slot.putStack`, `ContainerEnchantment.onCraftMatrixChanged` | **Kept.** |
| `EntityPlayerMP.displayGUIEnchantment` sends `S2DPacketOpenWindow` type 4 with `slotCount = 9` even though `ContainerEnchantment` has only 1 table slot. | `EntityPlayerMP.displayGUIEnchantment` | **Kept.** |
| `EntityPlayerMP.displayGUIAnvil` sends `S2DPacketOpenWindow` type 8 with title `"Repairing"`, `slotCount = 9`, `useProvidedTitle = true`, and overwrites `openContainer` without calling `closeScreen()` first. | `EntityPlayerMP.displayGUIAnvil` | **Kept.** |
| `ContainerRepair.updateRepairOutput` caps rename-only cost at 39 even when `RepairCost >= 40`, and subtracts 9 from `RepairCost` when the output has a custom display name before adding 2. | `ContainerRepair.updateRepairOutput` | **Kept.** |
| `BlockFalling.func_149830_m` (instant fall when chunks within 32 blocks are unloaded) places the block with metadata 0, losing an anvil's damage level and facing. | `BlockFalling.func_149830_m` | **Kept.** |
