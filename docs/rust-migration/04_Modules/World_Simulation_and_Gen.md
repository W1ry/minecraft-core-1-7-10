---
tags: [module, mc-world, entities, ai, worldgen, lighting, biomes, rust-migration]
status: ready
layer: domain
module: mc-world
---

# Module: `mc-world` — Entities, World Tick & Generation (`World_Simulation_and_Gen`)

Linked from [[00_Index]]. Related: [[04_Modules/World_Blocks_and_Items]], [[04_Modules/Storage_and_Anvil]], [[04_Modules/Server_Runtime_and_Modding]].

---

## 1. Responsibilities & Dependencies

Covers **339 Java files** across `mc-world::{entities, world_sim, worldgen, village, scoreboard, stats}`:
- `entities` (174 files): `Entity`, `EntityLivingBase`, `EntityLiving`, `EntityPlayer`, `EntityTracker`/`EntityTrackerEntry` rules, `53` AI task classes (`EntityAITasks`), `8` attribute modifiers (`SharedMonsterAttributes`), `5` pathfinding classes (`PathNavigate`, `PathFinder`), `DamageSource`/`CombatTracker`, `FoodStats`, `DataWatcher`.
- `world_sim` (23 files): `World`, `Chunk`, `EmptyChunk`, `WorldProvider*` (`0`=Overworld, `-1`=Nether, `1`=End), `Explosion`, `SpawnerAnimals`, `GameRules`, `NextTickListEntry`.
- `worldgen` (118 files): `24` `BiomeGen*` biomes (`0..=39` + mutated `+128` variants), `21` `GenLayer*` layers, `16` chunk/noise generators (`ChunkProviderGenerate`, `ChunkProviderHell`, `ChunkProviderEnd`, `ChunkProviderFlat`, `NoiseGeneratorOctaves`, `NoiseGeneratorPerlin`, `MapGenCaves`, `MapGenRavine`), `41` `WorldGen*` features, `17` `MapGenStructure*` (`Village`, `Stronghold`, `Mineshaft`, `ScatteredFeature`, `NetherBridge`).
- `village` (6 files), `scoreboard` (9 files), `stats` (9 files).

---

## 2. Entity Simulation, AI & Physics

### 2.1 Tick & Physics Pipeline (`Entity`, `EntityLivingBase`, `World.updateEntities`)
1. **Per-Tick Entity Update Order (`World.updateEntities`):**
   - Process `weatherEffects` (`EntityLightningBolt`).
   - Update `loadedEntityList` in order (skipping ridden entities; riders are ticked recursively from their mount inside `updateEntityWithOptionalForce`!).
   - Clean up dead entities (`isDead == true`) -> `Chunk.removeEntityAtIndex`, notify `IWorldAccess.onEntityDestroy`.
   - Tick `loadedTileEntityList` (`TileEntity.updateEntity()`), removing invalidated ones (`tileEntityInvalid`).
2. **AABB Movement & Collision (`Entity.moveEntity(dx, dy, dz)`):**
   - Sneaking edge clamp (on ground, `EntityPlayer`, `dy <= 0`): step back `dx`/`dz` by `0.05` if no supporting bounding box below.
   - Resolve `dy` against `World.getCollidingBoundingBoxes`, then `dx`, then `dz`.
   - **Step-up (`stepHeight`, `0.5` for player, `1.0` for horses):** if horizontal collision occurred and `onGround` (or in water with `stepHeight > 0`), re-simulate `(dx, stepHeight, dz)` and pick whichever yields greater horizontal distance `dx*dx + dz*dz`.
   - Set `onGround = prev_dy != dy && prev_dy < 0.0`.
   - Fall damage trigger when `onGround` and `fallDistance > 3.0`: `ceil(fallDistance - 3.0 - jumpBoostAmplifier)`.
3. **Entity AI (`EntityAITasks`):**
   - Tasks registered with `(priority: i32, task: EntityAIBase)` and `mutexBits: i32`.
   - Every tick (`isEntityAlive`): tasks execute if `!areTasksCompatible` conflict is clear and `shouldExecute()` / `continueExecuting()` returns `true` (note `targetTasks` vs `tasks`, `tickRate = 3` throttle on `canUse` checks when inactive).
4. **Food & Exhaustion (`FoodStats.java`):**
   - `foodLevel` (`0..=20`), `foodSaturationLevel` (`0.0..=20.0`), `foodExhaustionLevel` (`0.0..=4.0`).
   - When `exhaustion > 4.0`: `exhaustion -= 4.0`; if `saturation > 0.0`, `saturation = max(0.0, saturation - 1.0)`, else `foodLevel = max(0, foodLevel - 1)`.
   - Natural regen (`naturalRegeneration` gamerule): if `difficulty != PEACEFUL && foodLevel >= 18 && shouldHeal()`: every `80` ticks (`4s`), `heal(1.0)` and `addExhaustion(3.0)`.
   - Starvation: if `foodLevel <= 0`: every `80` ticks, `attackEntityFrom(DamageSource::starve, 1.0)` down to `10.0` (Easy), `1.0` (Normal), or `0.0` (Hard).

### 2.2 `DataWatcher` Indexes (`Entity`, `EntityLivingBase`, `EntityPlayer`)
- `Entity`:
  - `0` (`i8`): status bitflags (`0`=onFire, `1`=sneaking, `3`=sprinting, `4`=eating, `5`=invisible)
  - `1` (`i16`): `air` (`300` max)
- `EntityLivingBase`:
  - `6` (`f32`): `health`
  - `7` (`i32`): potion effect color
  - `8` (`i8`): potion ambient flag
  - `9` (`i8`): arrows stuck in body
- `EntityPlayer`:
  - `16` (`i8`): hide cape flag
  - `17` (`f32`): absorption hearts
  - `18` (`i32`): score

> [!warning] Rust Migration Note
> Java's `Entity` -> `EntityLivingBase` -> `EntityLiving` -> `EntityCreature` -> `EntityAgeable` -> `EntityAnimal` -> `EntityWolf` is a 7-level inheritance tree with `virtual` method overrides and cyclic `entity.worldObj` + `entity.ridingEntity` / `riddenByEntity` pointers.
> In Rust:
> - **Data-Oriented Entity Storage (ECS / SoA):** Avoid deep OOP pointer-chasing. Use a lightweight ECS (`hecs` / `bevy_ecs`) or Structure-of-Arrays (SoA) layout for hot components (`Position`, `Velocity`, `AABB`, `Health`, `Rotation`) while keeping clean trait/behavior dispatch (`EntityBehavior` + `ExtraDataMap`) for entity-specific AI and mod extensibility.
> - **Stack Math & SIMD Broadphase:** Use `#[derive(Copy, Clone)]` stack structs (`AxisAlignedBB`, `Vec3`, `BlockPos`) with zero heap allocation, `glam` SIMD broadphase for bulk AABB/distance sweeps, and **exact vanilla `MathHelper::SIN_TABLE` + `f32` rounding** for movement physics so the 1.7.10 client never desyncs.
> - **Parallel Read-Only AI / Pathfinding:** Mob A* pathfinding (`PathNavigate` / `PathFinder`) can run in parallel via `rayon` over read-only chunk/block snapshots, then commit resulting paths sequentially in deterministic entity-ID order.
> - Pass `world: &mut World` into tick functions and store `riding: Option<EntityId>` / `ridden_by: Option<EntityId>` as IDs, never `Rc<RefCell<Entity>>`.

---

## 3. World Tick, Lighting & Random Block Ticks (`World.java`, `WorldServer.java`, `Chunk.java`)

### 3.1 `WorldServer.tick()` Execution Order
1. `super.tick()` -> weather (`updateWeather`), village/siege ticks, chunk/entity lists.
2. Check `areAllPlayersAsleep()` -> if true and `doDaylightCycle`, advance `worldTime` to next morning (`(t + 24000) - (t + 24000) % 24000`), wake all players, reset rain/thunder.
3. `SpawnerAnimals.findChunksForSpawning` (animal spawns only every `400` ticks: `totalTime % 400 == 0`; checks `8`-chunk radius around players, `24.0` block no-spawn radius around players/spawn).
4. `ChunkProviderServer.unloadQueuedChunks()` (max `100` chunks unloaded per tick!).
5. Increment `TotalTime` (`+1`), and `DayTime` (`+1` if `doDaylightCycle`).
6. `tickUpdates(false)` — executes up to **`1000`** scheduled `NextTickListEntry` entries whose `scheduledTime <= totalTime` (ordered by `(scheduledTime, priority, tickEntryID)`).
7. `func_147456_g()` (`tickBlocksAndAmbiance`):
   - Iterates active player chunks (`activeChunkSet`), updates thunderstorm lightning (`rand.nextInt(100000) == 0`), ice/snow freezing (`rand.nextInt(16) == 0`), and picks **`3` random blocks per `16x16x16` section per tick** (`updateLCG = updateLCG * 3 + 1013904223`, exact LCG!) for `randomTick` (crop growth, leaf decay, grass spread, fire).
8. `PlayerManager.updatePlayerInstances()` (flushes dirty chunks/block changes to clients).
9. `VillageCollection.tick()` + `VillageSiege.tick()`.
10. `Teleporter.removeStalePortalLocations(totalTime)` (removes cached portal coords unused for `> 600` ticks).
11. `func_147488_Z()` — drains `ServerBlockEventList` (note blocks, pistons, chests) and broadcasts `S24PacketBlockAction` within `64.0` blocks.

### 3.2 Iterative Lighting Engine (`World.updateLightByType` -> Starlight-Style)
- Vanilla 1.7.10 uses recursive BFS flood-fill over a fixed `lightUpdateBlockList: [i32; 32768]` array (max radius `17` blocks) computing `SkyLight` (`15` above heightmap, attenuated by `BlockFastProps::light_opacity`) and `BlockLight` (torches `14`, lava/glowstone/fire `15`).
- **Rust Optimization (Starlight-style iterative propagation):** Replace recursive BFS with an **iterative Starlight-style queue** using a pre-allocated ring buffer / `VecDeque<u64>` where each `u64` bit-packs `(x, y, z, light_level, direction_mask)` to maximize L1/L2 CPU cache hits and avoid stack overflow or heap churn, while reading `light_opacity` / `light_value` in $O(1)$ from `Vec<BlockFastProps>`.

---

## 4. World Generation & Deterministic `GenLayer` Pipeline (`worldgen/`)

> [!important] Off-Tick Worldgen & Exact PRNG Parity
> Run `ChunkProviderGenerate` / `GenLayer` / structure placement **asynchronously off the 20 TPS tick thread** (`rayon` worker pool) and insert finished chunks into `ChunkProviderServer` deterministically. **Never** replace `JavaRandom` (48-bit LCG) with `StdRng`—biome, cave, and structure seeds must match vanilla 1.7.10 1-to-1.

### 4.1 `GenLayer.initializeAllBiomeGenerators(seed, worldType)` (`GenLayer.java:18-91`)
Exact pipeline (do not reorder!):
1. `GenLayerIsland(1)` -> `FuzzyZoom(2000)` -> `AddIsland(1)` -> `Zoom(2001)` -> `AddIsland(2)` -> `AddIsland(50)` -> `AddIsland(70)` -> `RemoveTooMuchOcean(2)` -> `AddSnow(2)` -> `AddIsland(3)`
2. Climate edges: `Edge(2, COOL_WARM)` -> `Edge(2, HEAT_ICE)` -> `Edge(3, SPECIAL)`
3. `Zoom(2002)` -> `Zoom(2003)` -> `AddIsland(4)` -> `AddMushroomIsland(5)` -> `DeepOcean(4)` -> `Zoom::magnify(1000, 0)`
4. Branch A (Rivers): `magnify(1000, 0)` -> `RiverInit(100)` -> `magnify(1000, 2)` -> `magnify(1000, biomeSize)` -> `River(1)` -> `Smooth(1000)`
5. Branch B (Biomes): `GenLayerBiome(200, worldType)` -> `magnify(1000, 2)` -> `BiomeEdge(1000)` -> `Hills(1000, riverInit)` -> `RareBiome(1001)` -> loop `biomeSize` (`4` for `DEFAULT`, `6` for `LARGE_BIOMES`): `Zoom(1000+i)` (`i==0 -> AddIsland(3)`, `i==1 -> Shore(1000)`) -> `Smooth(1000)`
6. Merge: `GenLayerRiverMix(100, biomes, rivers)` -> `GenLayerVoronoiZoom(10)` (4x zoom to block-level `1:1` biomes; `RiverMix` is `1:4` chunk-gen biomes!).

### 4.2 `GenLayer` LCG Seed Mixing
- Constructor: `baseSeed = mix(baseSeed, arg)` × 3 using `MM = 6364136223846793005i64`, `AA = 1442695040888963407i64` (`wrapping_mul` / `wrapping_add` in Rust `i64`!).
- `initChunkSeed(x, z)`: mixes `worldGenSeed` with `x` and `z` twice (`x, z, x, z`).
- `nextInt(bound)`: `let mut r = ((self.chunk_seed >> 24) % (bound as i64)) as i32; if r < 0 { r += bound; }`.

### 4.3 `ChunkProviderGenerate` (Overworld Terrain)
- `NoiseGeneratorOctaves` (16, 16, 8, 4, 10, 16 octaves) + `NoiseGeneratorPerlin` (4 octaves surface depth) + `BiomeGenBase` `minHeight`/`maxHeight` parabolic weight blending over `5x5` biome neighborhood (`parabolicField[25]`).
- Sea level `y = 63` (water blocks at `y < 63`), bedrock at `y = 0..4` (`y == 0` solid bedrock, `1..4` random).
- Carvers: `MapGenCaves`, `MapGenRavine`.
- Structures (`MapGenStructure`): `Stronghold` (`3` per world in ring `640..1152` blocks from origin in 1.7.10!), `Village`, `Mineshaft`, `ScatteredFeature` (Desert/Jungle temples, Witch huts).
