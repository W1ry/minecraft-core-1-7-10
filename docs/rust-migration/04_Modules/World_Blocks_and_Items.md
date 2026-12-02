---
tags: [module, mc-world, blocks, items, tileentities, inventory, crafting, rust-migration]
status: ready
layer: domain
module: mc-world
---

# Module: `mc-world` — Blocks, Items, Recipes & Inventory (`World_Blocks_and_Items`)

Linked from [[00_Index]]. Related: [[04_Modules/World_Simulation_and_Gen]], [[04_Modules/Server_Runtime_and_Modding]].

---

## 1. Responsibilities & Dependencies

Covers **320 Java files** across `mc-world::{bootstrap, blocks, items, inventory}`:
- `Bootstrap`: deterministic static registration sequence (`Blocks`, `BlockFire` flammability, `Items`, `StatList`, `Dispenser` behaviors).
- `blocks` (174 files): `138` `Block*` types (`0..=175`), `6` `Material` / `MapColor` definitions, `22` `TileEntity*` types, `8` `Dispenser` behaviors.
- `items` (115 files): `70` `Item*` types (`256..=422`, `2256..=2267`, plus `ItemBlock` wrappers), `17` crafting/smelting recipe classes, `20` `Enchantment*` classes, `7` `Potion*` classes (`PotionHelper` bit-flag brewing), `CreativeTabs` metadata.
- `inventory` (28 files): `Container*`, `Slot*`, `IInventory`, `ISidedInventory`, `ICrafting`, `InventoryCrafting`, `InventoryEnderChest`, `InventoryMerchant`, `ContainerRepair` (Anvil XP cost & rename).

> [!warning] Rust Migration Note
> Strip **every** `registerIcons`, `IIcon`, `IIconRegister`, `IconFlipped`, and `getIcon` method from `Block*` and `Item*` — they are client-only texture lookups that do not affect server simulation or wire IDs.

---

## 2. Bootstrap & Dynamic Registries (`Bootstrap.java`, `Block.java`, `Item.java`)

### Exact Initialization Order (`Bootstrap.register()`)
1. `Block.registerBlocks()`: populates `Block.blockRegistry` (`RegistryNamespacedDefaultedByKey`, default `"air"` ID `0`) for IDs `0..=175` (note gaps: `165..=169` are unused in 1.7.10!).
2. `BlockFire.func_149843_e()`: populates fire encouragement & flammability tables for planks, logs, leaves, wool, TNT, hay, etc.
3. `Item.registerItems()`:
   - Registers standalone items `256..=408`, `417..=422`, `2256..=2267`.
   - Wraps every registered block (except the 27 technical blocks in `HashSet`: `air`, `brewing_stand`, `bed`, `nether_wart`, `cauldron`, `flower_pot`, `wheat`, `reeds`, `cake`, `skull`, `piston_head`, `piston_extension`, `lit_redstone_ore`, `powered_repeater`, `pumpkin_stem`, `standing_sign`, `powered_comparator`, `tripwire`, `lit_redstone_lamp`, `melon_stem`, `unlit_redstone_torch`, `unpowered_comparator`, `redstone_wire`, `wall_sign`, `unpowered_repeater`, `iron_door`, `wooden_door`) in `ItemBlock` at the exact same integer ID (`Block.getIdFromBlock(b)`).
   - Special `ItemBlock` subclasses (`ItemCloth`, `ItemSlab`, `ItemLeaves`, `ItemPiston`, `ItemColored`, `ItemMultiTexture`, `ItemLilyPad`, `ItemAnvilBlock`, `ItemDoublePlant`, `ItemSnow`).
4. `StatList.func_151178_a()`: initializes craft/mine/use/kill stats.
5. `Bootstrap.registerDispenserBehaviors()`: maps `Items.arrow`, `egg`, `snowball`, `experience_bottle`, `potionitem` (splash vs normal), `spawn_egg`, `firework_rocket`, `fire_charge`, `boat`, `lava_bucket`/`water_bucket`, `bucket`, `flint_and_steel`, `dye` (bonemeal metadata `15`), `Blocks.tnt` in `BlockDispenser.dispenseBehaviorRegistry`.

### Modding Design Rule & Hot-Path Fast Block Table (`mc-mod-api`)
Instead of `static BLOCKS: [Block; 256]` (closed enum or slow per-lookup trait calls), split block storage inside `BlockRegistry` into **two synchronized structures** indexed by `BlockId(u16)` (`0..=4095`, matching Anvil `Blocks` + `Add`):

1. **Hot-Path Flat Properties Table (`Vec<BlockFastProps>`):**
   ```rust
   #[derive(Clone, Copy, Debug)]
   pub struct BlockFastProps {
       pub is_solid: bool,
       pub is_opaque: bool,
       pub light_opacity: u8,     // 0..=255 (255 = opaque)
       pub light_value: u8,       // 0..=15
       pub hardness: f32,         // -1.0 = unbreakable (bedrock, barriers)
       pub blocks_movement: bool, // Material::blocksMovement()
       pub is_liquid: bool,
       pub tick_randomly: bool,   // needsRandomTick
   }
   ```
   - Populated automatically when `register_block(key, fast_props, behavior)` runs (vanilla IDs `0..=175` first; mods append at `>= 176`).
   - **Mandatory rule:** Hot loops—AABB collision/physics, BFS lighting (`updateLightByType`), chunk heightmap / `S21`/`S26` serialization, and 3-per-section random-tick selection—MUST index `fast_props[block_id as usize]` directly in $O(1)$ with **zero** `dyn` vtable dispatch.
2. **Cold-Path Behavior Registry (`Vec<Arc<dyn BlockBehavior>>` + `HashMap<ResourceLocation, u16>`):**
   - Called **only** on cold/event paths: right-click `on_block_activated`, `on_block_placed` / `break_block`, redstone `on_neighbor_block_change`, `update_tick`, and `Dispenser` behaviors.

---

## 3. Core Subsystems & Edge Cases

### 3.1 Blocks, Redstone & TileEntities (`net/minecraft/block/*`, `tileentity/*`)
- **20 Vanilla `TileEntity` String IDs (`TileEntity.java:242-261`):**
  `"Furnace"`, `"Chest"`, `"EnderChest"`, `"RecordPlayer"`, `"Trap"` (`Dispenser`), `"Dropper"`, `"Sign"`, `"MobSpawner"`, `"Music"` (`Note`), `"Piston"`, `"Cauldron"` (**note**: in 1.7.10, `"Cauldron"` is `TileEntityBrewingStand`, NOT cauldron!), `"EnchantTable"`, `"Airportal"` (`EndPortal`), `"Control"` (`CommandBlock`), `"Beacon"`, `"Skull"`, `"DLDetector"` (`DaylightDetector`), `"Hopper"`, `"Comparator"`, `"FlowerPot"`.
- **Piston & Redstone (`BlockRedstoneWire`, `BlockRedstoneRepeater`, `BlockRedstoneComparator`, `BlockPistonBase`):**
  - `BlockRedstoneWire` computes signal decay (`0..=15`) using recursive `calculateCurrentChanges` with `blocksNeedingUpdate` list to guarantee deterministic propagation order without infinite recursion.
  - `BlockPistonBase`: push limit **`12`** blocks (`func_150077_h`), cannot push `obsidian`, `bedrock`, `mob_spawner`, `end_portal*`, `command_block`, extended pistons, or blocks with `TileEntity` (`hasTileEntity`). Uses `Blocks.piston_extension` (`ID 36`) + `TileEntityPiston` during 2-tick extension/retraction.
  - `BlockTNT` / `BlockFire` / `BlockLiquid` (`Flowing` vs `Static`): dynamic liquids schedule delayed ticks (`tickRate`: water = `5`, lava = `30` in Overworld / `10` in Nether).

### 3.2 Crafting, Smelting, Brewing & Enchanting
- **`CraftingManager`:**
  - Exact recipe order matters! Special dynamic recipes (`RecipesArmorDyes`, `RecipeBookCloning`, `RecipesMapCloning`, `RecipesMapExtending`, `RecipeFireworks`) are checked alongside `ShapedRecipes` and `ShapelessRecipes` (`32767` = wildcard damage value).
  - Note: `ContainerWorkbench` calls `onCraftMatrixChanged` and sends `S2FPacketSetSlot` on slot `0` (result slot).
- **`FurnaceRecipes` (`FurnaceRecipes.java`):**
  - Input -> `(output ItemStack, xp: f32)` (e.g., `iron_ore -> iron_ingot (0.7)`, `gold_ore -> gold_ingot (1.0)`, `diamond_ore/emerald_ore -> 1.0`, `cobblestone -> stone (0.1)`, `sand -> glass (0.1)`, `log/log2 -> charcoal (0.15)`).
  - `TileEntityFurnace` cook time: **`200`** ticks (`10s`); fuel burn times (`coal=1600`, `lava_bucket=20000`, `blaze_rod=2400`, `planks=300`, `stick=100`, etc.); sends `S31PacketWindowProperty` (`0`=cookTime, `1`=burnTime, `2`=currentItemBurnTime).
- **`PotionHelper`:**
  - Potion metadata is a **15-bit integer bitmask** evaluated by string expression DSL (`"+0-1-2-3&4-4+13"` etc., `PotionHelper.applyPotionEffects`), where bit `14` (`0x4000`) marks splash potions (`ItemPotion.isSplash`).
- **`Enchantment` (`Enchantment.java` + `EnchantmentHelper.java`):**
  - IDs `0..=7` (armor), `16..=21` (weapon), `32..=35` (tools), `48..=51` (bow), `61..=62` (fishing rod).
  - `ContainerEnchantment` uses `rand` seeded per table/player interaction (`worldSeed` + player) and bookshelf count (`0..=15` in a `5x2x5` ring with `1`-block air gap).

### 3.3 Inventory & Window Synchronization (`net/minecraft/inventory/*`, `NetHandlerPlayServer`)
- **Window IDs:** `0` = player inventory (`ContainerPlayer`); `1..=100` (wrapping `nextWindowId = nextWindowId % 100 + 1`) assigned server-side per `S2DPacketOpenWindow`.
- **`S2DPacketOpenWindow` `inventoryType` IDs:**
  `0`=Chest/Generic, `1`=Workbench, `2`=Furnace, `3`=Dispenser, `4`=Enchantment, `5`=BrewingStand, `6`=Villager(`Merchant`), `7`=Beacon, `8`=Anvil(`Repair`), `9`=Hopper, `10`=Dropper, `11`=Horse (`entityId` appended on wire!).
- **Click Transaction Verification (`C0EPacketClickWindow` -> `S32PacketConfirmTransaction`):**
  - Server runs `openContainer.slotClick(slotId, button, mode, player)` and compares `ItemStack.areItemStacksEqual(packet.clickedItem, serverResult)`.
  - On match: replies `S32PacketConfirmTransaction(windowId, actionNumber, true)`.
  - On mismatch (desync): replies `S32PacketConfirmTransaction(windowId, actionNumber, false)`, sets `player.isChangingQuantityOnly = false`, and re-sends full `S30PacketWindowItems` + cursor `S2FPacketSetSlot(-1, -1, player.inventory.getItemStack())`!

> [!warning] Rust Migration Note
> In Java, `Container` holds direct references to `IInventory` (`TileEntityChest`, `InventoryPlayer`, etc.) and `List<ICrafting>` listeners (`EntityPlayerMP`). In Rust, `Container` should reference inventories via typed handles (`InventoryRef::Player(PlayerId) | InventoryRef::BlockEntity(DimId, BlockPos) | InventoryRef::Entity(EntityId) | InventoryRef::Transient(...)`) and push slot-change deltas to a dirty list flushed to players at the end of `Container.detectAndSendChanges()` every tick.
