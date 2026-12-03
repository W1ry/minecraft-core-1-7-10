// Golden-vector generator for the `mc-world` lighting engine. Runs a fixed
// script of block edits and light operations on a real vanilla `World` (a
// 5x5 grid of chunks held by an in-memory chunk provider) and writes the
// script plus the expected per-chunk light state to args[0]:
//
//   crates/mc-world/tests/golden/vectors.rs
//
// See tools/golden-java/README.md for the build/run commands.

import java.io.*;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.*;

import net.minecraft.block.Block;
import net.minecraft.block.BlockChest;
import net.minecraft.block.BlockFurnace;
import net.minecraft.entity.Entity;
import net.minecraft.entity.EnumCreatureType;
import net.minecraft.entity.player.EntityPlayer;
import net.minecraft.item.Item;
import net.minecraft.item.ItemStack;
import net.minecraft.nbt.CompressedStreamTools;
import net.minecraft.nbt.NBTTagCompound;
import net.minecraft.tileentity.TileEntityChest;
import net.minecraft.tileentity.TileEntityComparator;
import net.minecraft.tileentity.TileEntityDaylightDetector;
import net.minecraft.tileentity.TileEntityFurnace;
import net.minecraft.tileentity.TileEntityNote;
import net.minecraft.util.ChunkCoordinates;
import net.minecraft.util.IChatComponent;
import net.minecraft.init.Bootstrap;
import net.minecraft.profiler.Profiler;
import net.minecraft.util.IProgressUpdate;
import net.minecraft.world.ChunkPosition;
import net.minecraft.world.EnumSkyBlock;
import net.minecraft.world.NextTickListEntry;
import net.minecraft.world.World;
import net.minecraft.world.WorldProvider;
import net.minecraft.world.WorldSettings;
import net.minecraft.world.WorldType;
import net.minecraft.world.chunk.Chunk;
import net.minecraft.world.chunk.EmptyChunk;
import net.minecraft.world.chunk.IChunkProvider;
import net.minecraft.world.chunk.storage.ExtendedBlockStorage;
import net.minecraft.world.storage.SaveHandlerMP;

public class McWorldLightGolden {
    static final StringBuilder ops = new StringBuilder();
    static final StringBuilder snaps = new StringBuilder();
    static int snapshotCount = 0;
    static String chestNbtHex = "";
    static String furnaceNbtHex = "";

    static class Provider implements IChunkProvider {
        final World world;
        final Map<Long, Chunk> chunks = new HashMap<>();

        Provider(World world) { this.world = world; }

        static long key(int x, int z) { return ((long) x << 32) ^ (z & 0xffffffffL); }

        public boolean chunkExists(int x, int z) { return chunks.containsKey(key(x, z)); }
        public Chunk provideChunk(int x, int z) {
            Chunk c = chunks.get(key(x, z));
            return c != null ? c : new EmptyChunk(world, x, z);
        }
        public Chunk loadChunk(int x, int z) { return provideChunk(x, z); }
        public void populate(IChunkProvider p, int x, int z) {}
        public boolean saveChunks(boolean all, IProgressUpdate progress) { return true; }
        public boolean unloadQueuedChunks() { return false; }
        public boolean canSave() { return false; }
        public String makeString() { return "golden"; }
        public List getPossibleCreatures(EnumCreatureType t, int x, int y, int z) { return null; }
        public ChunkPosition findClosestStructure(World w, String s, int x, int y, int z) { return null; }
        public int getLoadedChunkCount() { return chunks.size(); }
        public void recreateStructures(int x, int z) {}
        public void saveExtraData() {}
    }

    static class TestWorld extends World {
        TestWorld() {
            super(new SaveHandlerMP(), "golden",
                new WorldSettings(0L, WorldSettings.GameType.SURVIVAL, false, false, WorldType.FLAT),
                (WorldProvider) null, new Profiler());
            this.difficultySetting = net.minecraft.world.EnumDifficulty.NORMAL;
        }
        protected IChunkProvider createChunkProvider() { return new Provider(this); }
        protected int getRenderDistanceChunks() { return renderDistance; }
        int renderDistance = 10;

        int skylight() { return this.skylightSubtracted; }

        /** WorldServer.field_147490_S and blockEventCacheIndex. */
        final List<net.minecraft.block.BlockEventData>[] blockEvents = new List[] {new ArrayList(), new ArrayList()};
        int blockEventIndex = 0;

        /** WorldServer.addBlockEvent: queued (not run at once as in World). */
        public void addBlockEvent(int x, int y, int z, Block b, int id, int param) {
            net.minecraft.block.BlockEventData e = new net.minecraft.block.BlockEventData(x, y, z, b, id, param);
            for (Object o : blockEvents[blockEventIndex]) if (o.equals(e)) return;
            blockEvents[blockEventIndex].add(e);
        }

        /** WorldServer.func_147488_Z; the events sent (S24) are recorded. */
        void runBlockEvents() {
            while (!blockEvents[blockEventIndex].isEmpty()) {
                int cur = blockEventIndex;
                blockEventIndex ^= 1;
                for (Object o : blockEvents[cur]) {
                    net.minecraft.block.BlockEventData e = (net.minecraft.block.BlockEventData) o;
                    Block b = getBlock(e.func_151340_a(), e.func_151342_b(), e.func_151341_c());
                    if (b == e.getBlock() && b.onBlockEventReceived(this, e.func_151340_a(), e.func_151342_b(), e.func_151341_c(), e.getEventID(), e.getEventParameter()))
                        op("block_action", e.func_151340_a(), e.func_151342_b(), e.func_151341_c(), Block.getIdFromBlock(b), e.getEventID(), e.getEventParameter());
                }
                blockEvents[cur].clear();
            }
        }

        void setTimeOfDay(long t) {
            this.worldInfo.setWorldTime(t);
            this.skylightSubtracted = this.calculateSkylightSubtracted(1.0F);
        }

        /** Block classes whose updateTick the port runs on a random tick;
         *  the others are skipped there, and so here. */
        static final Set<String> PORTED_RANDOM_TICKS = new HashSet<>(Arrays.asList(
            "BlockTorch", "BlockFlower", "BlockTallGrass", "BlockDeadBush", "BlockMushroom", "BlockDynamicLiquid",
            "BlockGrass", "BlockMycelium", "BlockIce", "BlockSnowBlock", "BlockSnow", "BlockOldLeaf", "BlockNewLeaf",
            "BlockFarmland", "BlockCrops", "BlockCarrot", "BlockPotato", "BlockCactus", "BlockReed",
            "BlockStem", "BlockVine", "BlockFire", "BlockStaticLiquid", "BlockRedstoneTorch", "BlockRedstoneOre"));

        void setLcg(int lcg, int countdown) throws Exception {
            this.updateLCG = lcg;
            Field f = World.class.getDeclaredField("ambientTickCountdown");
            f.setAccessible(true);
            f.setInt(this, countdown);
        }

        /** WorldServer.func_147456_g (minus weather, which never happens
         *  here) on this World. */
        void randomTicks() {
            super.func_147456_g();
            Iterator it = this.activeChunkSet.iterator();
            while (it.hasNext()) {
                net.minecraft.world.ChunkCoordIntPair p = (net.minecraft.world.ChunkCoordIntPair) it.next();
                int bx = p.chunkXPos * 16, bz = p.chunkZPos * 16;
                Chunk c = this.getChunkFromChunkCoords(p.chunkXPos, p.chunkZPos);
                this.func_147467_a(bx, bz, c);
                c.func_150804_b(false);
                if (this.rand.nextInt(100000) == 0 && this.isRaining() && this.isThundering()) {
                    throw new IllegalStateException("no weather here");
                }
                if (this.rand.nextInt(16) == 0) {
                    this.updateLCG = this.updateLCG * 3 + 1013904223;
                    int r = this.updateLCG >> 2;
                    int x = r & 15, z = r >> 8 & 15;
                    int top = this.getPrecipitationHeight(x + bx, z + bz);
                    if (this.isBlockFreezableNaturally(x + bx, top - 1, z + bz)) {
                        this.setBlock(x + bx, top - 1, z + bz, net.minecraft.init.Blocks.ice);
                    }
                }
                ExtendedBlockStorage[] sections = c.getBlockStorageArray();
                for (int i = 0; i < sections.length; i++) {
                    ExtendedBlockStorage s = sections[i];
                    if (s != null && s.getNeedsRandomTick()) {
                        for (int k = 0; k < 3; k++) {
                            this.updateLCG = this.updateLCG * 3 + 1013904223;
                            int r = this.updateLCG >> 2;
                            int x = r & 15, z = r >> 8 & 15, y = r >> 16 & 15;
                            Block b = s.getBlockByExtId(x, y, z);
                            if (b.getTickRandomly() && PORTED_RANDOM_TICKS.contains(b.getClass().getSimpleName())) {
                                b.updateTick(this, x + bx, y + s.getYLocation(), z + bz, this.rand);
                            }
                        }
                    }
                }
            }
        }

        // WorldServer's scheduled updates (World only has empty stubs).
        final TreeSet<NextTickListEntry> tree = new TreeSet<>();
        final Set<NextTickListEntry> hash = new HashSet<>();
        final List<NextTickListEntry> thisTick = new ArrayList<>();

        public void scheduleBlockUpdate(int x, int y, int z, Block b, int delay) {
            scheduleBlockUpdateWithPriority(x, y, z, b, delay, 0);
        }

        public void scheduleBlockUpdateWithPriority(int x, int y, int z, Block b, int delay, int priority) {
            NextTickListEntry e = new NextTickListEntry(x, y, z, b);
            if (checkChunksExist(x, y, z, x, y, z)) {
                if (b.getMaterial() != net.minecraft.block.material.Material.air) {
                    e.setScheduledTime((long) delay + worldInfo.getWorldTotalTime());
                    e.setPriority(priority);
                }
                if (!hash.contains(e)) {
                    hash.add(e);
                    tree.add(e);
                }
            }
        }

        public void func_147446_b(int x, int y, int z, Block b, int delay, int priority) {
            NextTickListEntry e = new NextTickListEntry(x, y, z, b);
            e.setPriority(priority);
            if (b.getMaterial() != net.minecraft.block.material.Material.air) {
                e.setScheduledTime((long) delay + worldInfo.getWorldTotalTime());
            }
            if (!hash.contains(e)) {
                hash.add(e);
                tree.add(e);
            }
        }

        public boolean tickUpdates(boolean all) {
            int n = Math.min(tree.size(), 1000);
            for (int i = 0; i < n; i++) {
                NextTickListEntry e = tree.first();
                if (!all && e.scheduledTime > worldInfo.getWorldTotalTime()) break;
                tree.remove(e);
                hash.remove(e);
                thisTick.add(e);
            }
            Iterator<NextTickListEntry> it = thisTick.iterator();
            while (it.hasNext()) {
                NextTickListEntry e = it.next();
                it.remove();
                if (checkChunksExist(e.xCoord, e.yCoord, e.zCoord, e.xCoord, e.yCoord, e.zCoord)) {
                    Block b = getBlock(e.xCoord, e.yCoord, e.zCoord);
                    if (b.getMaterial() != net.minecraft.block.material.Material.air && Block.isEqualTo(b, e.func_151351_a())) {
                        b.updateTick(this, e.xCoord, e.yCoord, e.zCoord, rand);
                    }
                } else {
                    scheduleBlockUpdate(e.xCoord, e.yCoord, e.zCoord, e.func_151351_a(), 0);
                }
            }
            thisTick.clear();
            return !tree.isEmpty();
        }
        public Entity getEntityByID(int id) { return null; }
        Provider provider() { return (Provider) this.chunkProvider; }

        /** Records the item entities blocks drop (they are not added, so
         *  their random motion stays out of the world) and the falling
         *  blocks (which are added and ticked). */
        public boolean spawnEntityInWorld(Entity e) {
            if (e instanceof net.minecraft.entity.item.EntityFallingBlock) {
                net.minecraft.entity.item.EntityFallingBlock f = (net.minecraft.entity.item.EntityFallingBlock) e;
                long x = Double.doubleToRawLongBits(e.posX), y = Double.doubleToRawLongBits(e.posY),
                    z = Double.doubleToRawLongBits(e.posZ);
                op("falling", (int) (x >>> 32), (int) x, (int) (y >>> 32), (int) y, (int) (z >>> 32), (int) z,
                    Block.getIdFromBlock(f.getBlock()), f.metadata);
                return super.spawnEntityInWorld(e);
            }
            if (e instanceof net.minecraft.entity.item.EntityXPOrb) {
                long x = Double.doubleToRawLongBits(e.posX), y = Double.doubleToRawLongBits(e.posY),
                    z = Double.doubleToRawLongBits(e.posZ);
                op("xp", (int) (x >>> 32), (int) x, (int) (y >>> 32), (int) y, (int) (z >>> 32), (int) z,
                    ((net.minecraft.entity.item.EntityXPOrb) e).getXpValue());
                return true;
            }
            if (realItems) return super.spawnEntityInWorld(e);
            if (e instanceof net.minecraft.entity.item.EntityItem) {
                net.minecraft.entity.item.EntityItem item = (net.minecraft.entity.item.EntityItem) e;
                ItemStack s = item.getEntityItem();
                long x = Double.doubleToRawLongBits(e.posX), y = Double.doubleToRawLongBits(e.posY),
                    z = Double.doubleToRawLongBits(e.posZ);
                op("drop", (int) (x >>> 32), (int) x, (int) (y >>> 32), (int) y, (int) (z >>> 32), (int) z,
                    Item.getIdFromItem(s.getItem()), s.stackSize, s.getMetadata(), item.delayBeforeCanPickup);
                if (item.delayBeforeCanPickup == 0 && !randomMotionDrops) {
                    long mx = Double.doubleToRawLongBits(e.motionX), my = Double.doubleToRawLongBits(e.motionY),
                        mz = Double.doubleToRawLongBits(e.motionZ);
                    op("drop_motion", (int) (mx >>> 32), (int) mx, (int) (my >>> 32), (int) my, (int) (mz >>> 32), (int) mz);
                }
                return true;
            }
            return super.spawnEntityInWorld(e);
        }
    }

    static TestWorld world;
    /** spawnItem's own items join the world (block drops are only recorded). */
    static boolean realItems = false;
    /** The recorded drops come with EntityItem's Math.random motion
     *  (BlockCauldron's water bottle): their motion is not recorded. */
    static boolean randomMotionDrops = false;
    static int spawnedItems = 0;
    static Method relightBlock, propagate;
    static Field gapUpdated, queuedChecks;

    static void op(String name, int... args) {
        int[] a = Arrays.copyOf(args, 12);
        StringBuilder s = new StringBuilder("    (\"" + name + "\", [");
        for (int i = 0; i < 12; i++) s.append(i == 0 ? "" : ", ").append(a[i]);
        ops.append(s).append("]),\n");
    }

    static Chunk chunk(int cx, int cz) {
        Chunk c = world.provider().chunks.get(Provider.key(cx, cz));
        if (c == null) throw new IllegalStateException("chunk " + cx + "," + cz + " not loaded");
        return c;
    }

    static void fill(int x1, int y1, int z1, int x2, int y2, int z2, int id, int meta) {
        op("fill", x1, y1, z1, x2, y2, z2, id, meta);
        Block b = Block.getBlockById(id);
        for (int x = x1; x <= x2; x++)
            for (int y = y1; y <= y2; y++)
                for (int z = z1; z <= z2; z++) {
                    ExtendedBlockStorage[] a = chunk(x >> 4, z >> 4).getBlockStorageArray();
                    if (a[y >> 4] == null) a[y >> 4] = new ExtendedBlockStorage(y >> 4 << 4, true);
                    a[y >> 4].setExtBlockID(x & 15, y & 15, z & 15, b);
                    a[y >> 4].setExtBlockMetadata(x & 15, y & 15, z & 15, meta);
                    // No tile entity is left behind (Chunk.removeTileEntity).
                    chunk(x >> 4, z >> 4).removeTileEntity(x & 15, y, z & 15);
                }
    }

    static void genSky(int cx, int cz) {
        op("gen_sky", cx, cz);
        chunk(cx, cz).generateSkylightMap();
    }

    static void updateAll(int x, int y, int z) {
        boolean r = world.updateAllLightTypes(x, y, z);
        op("update_all", x, y, z, r ? 1 : 0);
    }

    static void update(boolean sky, int x, int y, int z) {
        boolean r = world.updateLightByType(sky ? EnumSkyBlock.Sky : EnumSkyBlock.Block, x, y, z);
        op(sky ? "update_sky" : "update_block", x, y, z, r ? 1 : 0);
    }

    static void setBlock(int x, int y, int z, int id, int meta) {
        boolean r = world.setBlock(x, y, z, Block.getBlockById(id), meta, 3);
        op("set_block", x, y, z, id, meta, r ? 1 : 0);
    }

    static EntityPlayer player;

    static int bits(float f) { return Float.floatToRawIntBits(f); }

    /** ItemStack.tryPlaceItemIntoWorld with a fresh 64-stack; hit in 1/16 block. */
    static void use(int item, int damage, int x, int y, int z, int side, int hx, int hy, int hz, float yaw) {
        ItemStack stack = new ItemStack(Item.getItemById(item), 64, damage);
        player.rotationYaw = yaw;
        boolean r = stack.tryPlaceItemIntoWorld(player, world, x, y, z, side, hx / 16.0F, hy / 16.0F, hz / 16.0F);
        op("use", item, damage, x, y, z, side, hx, hy, hz, bits(yaw), r ? 1 : 0, stack.stackSize);
    }

    /** Sets World.updateLCG and ambientTickCountdown. */
    static void seedWorld(int lcg, int countdown) throws Exception {
        op("seed_world", lcg, countdown);
        world.setLcg(lcg, countdown);
    }

    /** Sets the time of day and World.skylightSubtracted from it. */
    static void timeOfDay(long t) {
        world.setTimeOfDay(t);
        op("skylight", (int) t, world.skylight());
    }

    /** Fills chunk (cx, cz)'s biome bytes with one biome. */
    static void biome(int cx, int cz, int id) {
        op("biome", cx, cz, id);
        Arrays.fill(chunk(cx, cz).getBiomeArray(), (byte) id);
    }

    /** n random-tick passes with the player standing at (x + 0.5, y, z + 0.5)
     *  and a render distance of 1, so every chunk a reaction can reach is
     *  loaded. */
    static void randomTicks(int x, int y, int z, int n) {
        op("random_ticks", x, y, z, n);
        player.setPosition(x + 0.5, y, z + 0.5);
        if (!world.playerEntities.contains(player)) world.playerEntities.add(player);
        world.renderDistance = 1;
        for (int i = 0; i < n; i++) world.randomTicks();
        world.renderDistance = 10;
    }

    /** Block.updateTick (the random tick) n times with World.rand. */
    static void updateTick(int x, int y, int z, int n) {
        op("update_tick", x, y, z, n);
        Block b = world.getBlock(x, y, z);
        if (!b.getTickRandomly()) return;
        for (int i = 0; i < n; i++) b.updateTick(world, x, y, z, world.rand);
    }

    /** Block.onBlockActivated by the player (side 1, hit in the middle). */
    static void activate(int x, int y, int z) {
        boolean r = world.getBlock(x, y, z).onBlockActivated(world, x, y, z, player, 1, 0.5F, 0.5F, 0.5F);
        op("activate", x, y, z, r ? 1 : 0);
    }

    /** Block.onBlockActivated by the player holding a stack of (item,
     *  damage, size), in creative mode or not: whether it was used and the
     *  held stack after (item -1 when none is left). */
    static void activateHolding(int x, int y, int z, int item, int damage, int size, boolean creative) {
        activateHolding(x, y, z, item, damage, size, creative, false, 0);
    }

    /** activateHolding with a display.color tag on the stack when dyed;
     *  then a held_tag op: whether the stack after has a tag (-1: no
     *  stack), a display compound, a display.color, its value and the
     *  display compound's key count. */
    static void activateHolding(int x, int y, int z, int item, int damage, int size, boolean creative,
            boolean dyed, int color) {
        player.capabilities.isCreativeMode = creative;
        player.capabilities.disableDamage = creative;
        player.inventory.currentItem = 0;
        ItemStack held = new ItemStack(Item.getItemById(item), size, damage);
        if (dyed) {
            NBTTagCompound tag = new NBTTagCompound();
            NBTTagCompound display = new NBTTagCompound();
            display.setInteger("color", color);
            tag.setTag("display", display);
            held.setTagCompound(tag);
        }
        player.inventory.mainInventory[0] = held;
        boolean r = world.getBlock(x, y, z).onBlockActivated(world, x, y, z, player, 1, 0.5F, 0.5F, 0.5F);
        ItemStack after = player.inventory.getCurrentItem();
        op("activate_holding", x, y, z, item, damage, size, creative ? 1 : 0, r ? 1 : 0,
            after == null ? -1 : Item.getIdFromItem(after.getItem()), after == null ? 0 : after.stackSize,
            dyed ? 1 : 0, color);
        if (dyed) {
            if (after == null) {
                op("held_tag", -1);
            } else if (!after.hasTagCompound()) {
                op("held_tag", 0);
            } else {
                NBTTagCompound t = after.getTagCompound();
                boolean hasDisplay = t.hasKey("display", 10);
                NBTTagCompound d = t.getCompoundTag("display");
                op("held_tag", 1, hasDisplay ? 1 : 0, d.hasKey("color", 3) ? 1 : 0, d.getInteger("color"),
                    d.getKeySet().size());
            }
        }
        player.inventory.mainInventory[0] = null;
        player.capabilities.isCreativeMode = false;
        player.capabilities.disableDamage = false;
    }

    /** Fills the player's main inventory slots 1..35 with stacks of item
     *  (0: empties them). */
    static void invFill(int item, int size) {
        op("inv_fill", item, size);
        for (int i = 1; i < 36; i++) {
            player.inventory.mainInventory[i] = item == 0 ? null : new ItemStack(Item.getItemById(item), size, 0);
        }
    }

    /** The player's main inventory slot: item (-1: empty), damage, size. */
    static void invIs(int slot) {
        ItemStack s = player.inventory.mainInventory[slot];
        op("inv_is", slot, s == null ? -1 : Item.getIdFromItem(s.getItem()), s == null ? 0 : s.getMetadata(),
            s == null ? 0 : s.stackSize);
    }

    /** Sets the player's food level and saturation. */
    static void foodSet(int level, float saturation) throws Exception {
        op("food_set", level, bits(saturation));
        foodField("foodLevel").setInt(player.getFoodStats(), level);
        foodField("foodSaturationLevel").setFloat(player.getFoodStats(), saturation);
    }

    /** The player's food level and saturation. */
    static void foodIs() throws Exception {
        op("food_is", player.getFoodStats().getFoodLevel(),
            bits(foodField("foodSaturationLevel").getFloat(player.getFoodStats())));
    }

    /** The flower pot tile entity's item id (-1 for none) and data, or -2
     *  when there is no flower pot tile entity. */
    static void pot(int x, int y, int z) {
        net.minecraft.tileentity.TileEntity t = world.getTileEntity(x, y, z);
        if (t instanceof net.minecraft.tileentity.TileEntityFlowerPot) {
            net.minecraft.tileentity.TileEntityFlowerPot f = (net.minecraft.tileentity.TileEntityFlowerPot) t;
            op("pot", x, y, z, f.getFlowerPotItem() == null ? -1 : Item.getIdFromItem(f.getFlowerPotItem()),
                f.getFlowerPotData());
        } else {
            op("pot", x, y, z, -2, 0);
        }
    }

    /** Where the one dragon egg in the loaded chunks is (null: none);
     *  checked by the replay as a `block_is` op. */
    static int[] findEgg() {
        int[] found = null;
        for (int x = -32; x < 48; x++)
            for (int z = -32; z < 48; z++)
                for (int y = 0; y < 256; y++)
                    if (Block.getIdFromBlock(world.getBlock(x, y, z)) == 122) {
                        if (found != null) throw new IllegalStateException("two dragon eggs");
                        found = new int[] {x, y, z};
                    }
        if (found != null) op("block_is", found[0], found[1], found[2], 122, world.getBlockMetadata(found[0], found[1], found[2]));
        System.err.println("dragon egg at " + (found == null ? "none" : found[0] + "," + found[1] + "," + found[2]));
        return found;
    }

    /** The sign tile entity in the chunk's map (no getTileEntity, which
     *  would create one): 1 when editable, 0 when not, -2 when none. */
    static void sign(int x, int y, int z) {
        Object t = chunk(x >> 4, z >> 4).chunkTileEntityMap.get(new ChunkPosition(x & 15, y, z & 15));
        int r = -2;
        if (t instanceof net.minecraft.tileentity.TileEntitySign) {
            r = ((net.minecraft.tileentity.TileEntitySign) t).getIsEditable() ? 1 : 0;
        }
        op("sign", x, y, z, r);
    }

    /** A Rust string literal of s (Unicode escapes outside printable ASCII). */
    static String rustStr(String s) {
        StringBuilder b = new StringBuilder("\"");
        for (int i = 0; i < s.length(); ) {
            int cp = s.codePointAt(i);
            i += Character.charCount(cp);
            if (cp >= 32 && cp < 127 && cp != '"' && cp != '\\') b.append((char) cp);
            else b.append("\\u{").append(Integer.toHexString(cp)).append("}");
        }
        return b.append("\"").toString();
    }

    static String nbtHex(NBTTagCompound tag) throws IOException {
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        CompressedStreamTools.write(tag, new DataOutputStream(bytes));
        StringBuilder hex = new StringBuilder();
        for (byte b : bytes.toByteArray()) hex.append(String.format("%02x", b & 0xff));
        return hex.toString();
    }

    /** Block.onBlockClicked by the player. */
    static void clickBlock(int x, int y, int z) {
        world.getBlock(x, y, z).onBlockClicked(world, x, y, z, player);
        op("click_block", x, y, z);
    }

    /** Block.onEntityWalking by the player. */
    static void walkBlock(int x, int y, int z) {
        world.getBlock(x, y, z).onEntityWalking(world, x, y, z, player);
        op("walk_block", x, y, z);
    }

    /** ItemInWorldManager.removeBlock. */
    static void harvest(int x, int y, int z) {
        harvest(x, y, z, false);
    }

    /** ItemBucket.onItemRightClick by a survival player standing at (x, y,
     *  z) and looking along (yaw, pitch), with an EntityPlayerMP's yOffset
     *  of 0: the stack it gives back. */
    static void bucket(int item, int size, double x, double y, double z, float yaw, float pitch) {
        float yOffset = player.yOffset;
        player.yOffset = 0.0F;
        player.setPositionAndRotation(x, y, z, yaw, pitch);
        player.capabilities.isCreativeMode = false;
        ItemStack s = new ItemStack(Item.getItemById(item), size, 0);
        ItemStack r = s.getItem().onItemRightClick(s, world, player);
        player.yOffset = yOffset;
        op("bucket", item, size, (int) Math.round(x * 16), (int) Math.round(y * 16), (int) Math.round(z * 16),
            Float.floatToRawIntBits(yaw), Float.floatToRawIntBits(pitch), Item.getIdFromItem(r.getItem()), r.stackSize);
    }

    /** A real item entity at rest at (x, y, z) in sixteenths, with the
     *  given age and its rand seeded 7000 + n. */
    static void spawnItem(int x16, int y16, int z16, int item, int count, int age) throws Exception {
        int n = spawnedItems++;
        op("spawn_item", x16, y16, z16, item, count, age, n);
        net.minecraft.entity.item.EntityItem e = new net.minecraft.entity.item.EntityItem(world,
            x16 / 16.0, y16 / 16.0, z16 / 16.0, new ItemStack(Item.getItemById(item), count, 0));
        e.motionX = 0.0;
        e.motionY = 0.0;
        e.motionZ = 0.0;
        e.rotationYaw = 0.0F;
        e.age = age;
        e.delayBeforeCanPickup = 0;
        Field rf = net.minecraft.entity.Entity.class.getDeclaredField("rand");
        rf.setAccessible(true);
        ((java.util.Random) rf.get(e)).setSeed(7000L + n);
        realItems = true;
        world.spawnEntityInWorld(e);
        realItems = false;
    }

    /** The player stands at (x, y, z) in sixteenths with an
     *  EntityPlayerMP's yOffset of 0 (piston facing reads it). */
    static void stand(int x16, int y16, int z16) {
        op("stand", x16, y16, z16);
        player.yOffset = 0.0F;
        player.setPosition(x16 / 16.0, y16 / 16.0, z16 / 16.0);
    }

    /** Every item entity's position, in loadedEntityList order. */
    static void checkItems() {
        op("items");
        for (Object o : world.loadedEntityList) {
            if (!(o instanceof net.minecraft.entity.item.EntityItem)) continue;
            net.minecraft.entity.Entity e = (net.minecraft.entity.Entity) o;
            long x = Double.doubleToRawLongBits(e.posX), y = Double.doubleToRawLongBits(e.posY), z = Double.doubleToRawLongBits(e.posZ);
            op("item_pos", (int) (x >>> 32), (int) x, (int) (y >>> 32), (int) y, (int) (z >>> 32), (int) z);
        }
    }

    /** World.difficultySetting. */
    static void difficulty(int d) {
        op("difficulty", d);
        world.difficultySetting = net.minecraft.world.EnumDifficulty.getDifficultyEnum(d);
    }

    /** Seeds Item.itemRand (shared by every item). */
    static void itemRand(long s) throws Exception {
        op("item_rand", (int) s);
        Field f = net.minecraft.item.Item.class.getDeclaredField("itemRand");
        f.setAccessible(true);
        ((java.util.Random) f.get(null)).setSeed(s);
    }

    /** Whether fire at (x, y, z) would light a nether portal: an empty
     *  BlockPortal.Size along either axis. */
    static void portal(int x, int y, int z) throws Exception {
        boolean found = false;
        Field e = net.minecraft.block.BlockPortal.Size.class.getDeclaredField("field_150864_e");
        e.setAccessible(true);
        for (int axis = 1; axis <= 2; axis++) {
            net.minecraft.block.BlockPortal.Size s = new net.minecraft.block.BlockPortal.Size(world, x, y, z, axis);
            if (s.func_150860_b() && e.getInt(s) == 0) found = true;
        }
        op("portal", x, y, z, found ? 1 : 0);
    }

    /** Block.dropBlockAsItem(world, x, y, z, metadata, fortune); the block stays. */
    static void dropBlock(int x, int y, int z, int fortune) {
        op("drop_block", x, y, z, fortune);
        world.getBlock(x, y, z).dropBlockAsItem(world, x, y, z, world.getBlockMetadata(x, y, z), fortune);
    }

    /** ItemInWorldManager.removeBlock by a player in creative or survival mode. */
    static void harvest(int x, int y, int z, boolean creative) {
        player.capabilities.isCreativeMode = creative;
        Block b = world.getBlock(x, y, z);
        int meta = world.getBlockMetadata(x, y, z);
        b.onBlockHarvested(world, x, y, z, meta, player);
        boolean r = world.setBlockToAir(x, y, z);
        if (r) b.onBlockDestroyedByPlayer(world, x, y, z, meta);
        op("harvest", x, y, z, r ? 1 : 0, creative ? 1 : 0);
        player.capabilities.isCreativeMode = false;
    }

    /** A second, survival player for digging, with an EntityPlayerMP's eye
     *  height (1.62) and yOffset (0); never added to the world. */
    static EntityPlayer miner;
    static EntityPlayer attacker;
    static ItemStack prevAttackerHeld;

    /** The miner stands at (x, y, z) in sixteenths, on the ground or not. */
    static void minerAt(int x16, int y16, int z16, boolean ground) {
        op("miner", x16, y16, z16, ground ? 1 : 0);
        miner.yOffset = 0.0F;
        miner.setPosition(x16 / 16.0, y16 / 16.0, z16 / 16.0);
        miner.onGround = ground;
    }

    /** The miner holds item (0: nothing) with a damage and up to two
     *  enchantments, wears a diamond helmet with aqua affinity level aqua
     *  (0: no helmet), and its rand is seeded with seed. */
    static void hold(int item, int damage, int e1, int l1, int e2, int l2, int aqua, int seed) {
        op("hold", item, damage, e1, l1, e2, l2, aqua, seed);
        ItemStack s = null;
        if (item != 0) {
            s = new ItemStack(Item.getItemById(item), 1, damage);
            if (e1 != 0) s.addEnchantment(net.minecraft.enchantment.Enchantment.enchantmentsList[e1], l1);
            if (e2 != 0) s.addEnchantment(net.minecraft.enchantment.Enchantment.enchantmentsList[e2], l2);
        }
        miner.inventory.currentItem = 0;
        miner.inventory.mainInventory[0] = s;
        ItemStack helmet = null;
        if (aqua != 0) {
            helmet = new ItemStack(Item.getItemById(310));
            helmet.addEnchantment(net.minecraft.enchantment.Enchantment.aquaAffinity, aqua);
        }
        miner.inventory.armorInventory[3] = helmet;
        miner.getRNG().setSeed(seed);
    }

    /** Block.getPlayerRelativeBlockHardness and canHarvestBlock for the miner. */
    static void digSpeed(int x, int y, int z) {
        Block b = world.getBlock(x, y, z);
        op("dig_speed", x, y, z, bits(b.getPlayerRelativeBlockHardness(miner, world, x, y, z)),
            miner.canHarvestBlock(b) ? 1 : 0);
    }

    /** ItemInWorldManager.tryHarvestBlock by the survival miner after the
     *  break effect: removeBlock, the held tool's wear, harvestBlock. The
     *  op records whether the block went, the held damage (-1: nothing
     *  left) and the exhaustion added. */
    static void playerHarvest(int x, int y, int z) throws Exception {
        Field f = net.minecraft.util.FoodStats.class.getDeclaredField("foodExhaustionLevel");
        f.setAccessible(true);
        f.setFloat(miner.getFoodStats(), 0.0F);
        Block b = world.getBlock(x, y, z);
        int meta = world.getBlockMetadata(x, y, z);
        b.onBlockHarvested(world, x, y, z, meta, miner);
        boolean r = world.setBlockToAir(x, y, z);
        if (r) b.onBlockDestroyedByPlayer(world, x, y, z, meta);
        ItemStack s = miner.getCurrentEquippedItem();
        boolean can = miner.canHarvestBlock(b);
        if (s != null) {
            s.onBlockDestroyed(world, b, x, y, z, miner);
            if (s.stackSize == 0) miner.destroyCurrentEquippedItem();
        }
        if (r && can) b.harvestBlock(world, miner, x, y, z, meta);
        ItemStack after = miner.getCurrentEquippedItem();
        op("player_harvest", x, y, z, r ? 1 : 0, after == null ? -1 : after.getMetadata(),
            bits(f.getFloat(miner.getFoodStats())));
    }

    static final net.minecraft.util.DamageSource[] SOURCES = {
        net.minecraft.util.DamageSource.inFire, net.minecraft.util.DamageSource.onFire,
        net.minecraft.util.DamageSource.lava, net.minecraft.util.DamageSource.inWall,
        net.minecraft.util.DamageSource.drown, net.minecraft.util.DamageSource.starve,
        net.minecraft.util.DamageSource.cactus, net.minecraft.util.DamageSource.fall,
        net.minecraft.util.DamageSource.outOfWorld, net.minecraft.util.DamageSource.generic,
    };

    static Field foodField(String name) throws Exception {
        Field f = net.minecraft.util.FoodStats.class.getDeclaredField(name);
        f.setAccessible(true);
        return f;
    }

    /** Armour piece slot (0 boots .. 3 helmet): item (0: none), damage, an enchantment. */
    static void armor(int slot, int item, int damage, int ench, int lvl) {
        op("armor", slot, item, damage, ench, lvl);
        ItemStack s = null;
        if (item != 0) {
            s = new ItemStack(Item.getItemById(item), 1, damage);
            if (ench >= 0) s.addEnchantment(net.minecraft.enchantment.Enchantment.enchantmentsList[ench], lvl);
        }
        miner.inventory.armorInventory[slot] = s;
    }

    /** The miner's health, absorption and food; no hurt resistance; the
     *  player, enchantment and world rands seeded. */
    static void health(float health, float absorption, int food, float sat, float exh, int timer, int seed) throws Exception {
        op("health", bits(health), bits(absorption), food, bits(sat), bits(exh), timer, seed);
        miner.setHealth(health);
        miner.setAbsorptionAmount(absorption);
        net.minecraft.util.FoodStats f = miner.getFoodStats();
        foodField("foodLevel").setInt(f, food);
        foodField("foodSaturationLevel").setFloat(f, sat);
        foodField("foodExhaustionLevel").setFloat(f, exh);
        foodField("foodTimer").setInt(f, timer);
        miner.hurtResistantTime = 0;
        Field last = net.minecraft.entity.EntityLivingBase.class.getDeclaredField("lastDamage");
        last.setAccessible(true);
        last.setFloat(miner, 0.0F);
        miner.getRNG().setSeed(seed);
        Field er = net.minecraft.enchantment.EnchantmentHelper.class.getDeclaredField("enchantmentRand");
        er.setAccessible(true);
        ((Random) er.get(null)).setSeed(seed + 1);
        world.rand.setSeed(seed + 2);
    }

    /** The miner's state after a step: health, absorption, hurt resistance,
     *  food, saturation, exhaustion, timer, armour damages (-1: none). */
    static void healthState(String name, int result) throws Exception {
        net.minecraft.util.FoodStats f = miner.getFoodStats();
        int[] armor = new int[4];
        for (int i = 0; i < 4; i++) {
            ItemStack s = miner.inventory.armorInventory[i];
            armor[i] = s == null ? -1 : s.getMetadata();
        }
        op(name, result, bits(miner.getHealth()), bits(miner.getAbsorptionAmount()), miner.hurtResistantTime,
            f.getFoodLevel(), bits(f.getSaturationLevel()), bits(foodField("foodExhaustionLevel").getFloat(f)),
            foodField("foodTimer").getInt(f), armor[0], armor[1], armor[2], armor[3]);
    }

    /** EntityPlayer.attackEntityFrom(source, amount). */
    static void hurt(int source, float amount) throws Exception {
        op("hurt", source, bits(amount));
        boolean r = miner.attackEntityFrom(SOURCES[source], amount);
        healthState("hurt_state", r ? 1 : 0);
    }

    /** EntityPlayerMP.onUpdate's hurtResistantTime countdown, n ticks. */
    static void resist(int n) {
        op("resist", n);
        for (int i = 0; i < n; i++) if (miner.hurtResistantTime > 0) --miner.hurtResistantTime;
    }

    /** FoodStats.onUpdate, n times. */
    static void foodTicks(int n) throws Exception {
        op("food_ticks", n);
        for (int i = 0; i < n; i++) miner.getFoodStats().onUpdate(miner);
        healthState("food_state", 0);
    }

    static int getFire(net.minecraft.entity.Entity e) throws Exception {
        Field f = net.minecraft.entity.Entity.class.getDeclaredField("fire");
        f.setAccessible(true);
        return f.getInt(e);
    }

    static void setFireField(net.minecraft.entity.Entity e, int v) throws Exception {
        Field f = net.minecraft.entity.Entity.class.getDeclaredField("fire");
        f.setAccessible(true);
        f.setInt(e, v);
    }

    static void setInWater(net.minecraft.entity.Entity e, boolean v) throws Exception {
        Field f = net.minecraft.entity.Entity.class.getDeclaredField("inWater");
        f.setAccessible(true);
        f.setBoolean(e, v);
    }

    static void envReset(int fire, int air, float fallDist, int seed) throws Exception {
        op("env_reset", fire, air, bits(fallDist), seed);
        setFireField(miner, fire);
        miner.setAir(air);
        miner.fallDistance = fallDist;
        miner.getRNG().setSeed(seed);
    }

    static void envTicks(int n) throws Exception {
        op("env_ticks", n);
        for (int i = 0; i < n; i++) {
            miner.moveEntity(0.0, 0.0, 0.0);
            miner.onEntityUpdate();
        }
        op("env_state", bits(miner.getHealth()), miner.hurtResistantTime, getFire(miner),
            miner.getAir(), miner.isBurning() ? 1 : 0, miner.isInWater() ? 1 : 0, bits(miner.fallDistance));
    }

    static void attackerAt(int x16, int y16, int z16, float yaw, boolean ground, float fallDist, boolean sprinting) {
        op("attacker", x16, y16, z16, bits(yaw), ground ? 1 : 0, bits(fallDist), sprinting ? 1 : 0);
        attacker.yOffset = 0.0F;
        attacker.setPosition(x16 / 16.0, y16 / 16.0, z16 / 16.0);
        attacker.rotationYaw = yaw;
        attacker.onGround = ground;
        attacker.fallDistance = fallDist;
        attacker.setSprinting(sprinting);
    }

    static void attackerHold(int item, int damage, int e1, int l1, int e2, int l2, int named) {
        op("attacker_hold", item, damage, e1, l1, e2, l2, named);
        if (prevAttackerHeld != null) {
            attacker.getAttributeMap().removeAttributeModifiers(prevAttackerHeld.getAttributeModifiers());
        }
        ItemStack s = null;
        if (item != 0) {
            s = new ItemStack(Item.getItemById(item), 1, damage);
            if (e1 != 0) s.addEnchantment(net.minecraft.enchantment.Enchantment.enchantmentsList[e1], l1);
            if (e2 != 0) s.addEnchantment(net.minecraft.enchantment.Enchantment.enchantmentsList[e2], l2);
            if (named != 0) s.setStackDisplayName("Excalibur");
            attacker.getAttributeMap().applyAttributeModifiers(s.getAttributeModifiers());
        }
        prevAttackerHeld = s;
        attacker.inventory.currentItem = 0;
        attacker.inventory.mainInventory[0] = s;
    }

    static long fnv64(String s) {
        long h = 0xcbf29ce484222325L;
        for (int i = 0; i < s.length(); i++) {
            h ^= s.charAt(i) & 0xff;
            h *= 0x100000001b3L;
        }
        return h;
    }

    static String lastDeathSig = "";

    static void emitDeath() {
        long dh = fnv64(lastDeathSig);
        op("pvp_death", (int) dh, (int) (dh >>> 32));
    }

    static void recordDeath(net.minecraft.entity.player.EntityPlayer p) {
        net.minecraft.util.ChatComponentTranslation death =
            (net.minecraft.util.ChatComponentTranslation) p.getCombatTracker().func_151521_b();
        StringBuilder sig = new StringBuilder(death.getKey());
        for (Object arg : death.getFormatArgs()) {
            sig.append('|').append(arg instanceof IChatComponent ? ((IChatComponent) arg).getUnformattedText() : String.valueOf(arg));
        }
        lastDeathSig = sig.toString();
    }

    static void pvpHit(boolean creativeTarget) throws Exception {
        op("pvp_hit", creativeTarget ? 1 : 0);
        miner.capabilities.disableDamage = creativeTarget;
        miner.motionX = 0.0;
        miner.motionY = 0.0;
        miner.motionZ = 0.0;
        foodField("foodExhaustionLevel").setFloat(attacker.getFoodStats(), 0.0F);
        attacker.attackTargetEntityWithCurrentItem(miner);
        miner.capabilities.disableDamage = false;
        ItemStack held = attacker.getCurrentEquippedItem();
        op("pvp_state", bits(miner.getHealth()), miner.hurtResistantTime, getFire(miner),
            bits(foodField("foodExhaustionLevel").getFloat(attacker.getFoodStats())),
            held == null ? -1 : held.getMetadata(),
            attacker.isSprinting() ? 1 : 0);
        if (miner.getHealth() > 0.0F) {
            long mx = Double.doubleToRawLongBits(miner.motionX);
            long my = Double.doubleToRawLongBits(miner.motionY);
            long mz = Double.doubleToRawLongBits(miner.motionZ);
            op("pvp_motion", (int) mx, (int) (mx >>> 32), (int) my, (int) (my >>> 32), (int) mz, (int) (mz >>> 32));
        } else {
            emitDeath();
        }
    }

    static void seed(long s) {
        op("seed", (int) s);
        world.rand.setSeed(s);
    }

    static void seedChest(int s) throws Exception {
        seed(s);
        Field f = BlockChest.class.getDeclaredField("rand");
        f.setAccessible(true);
        ((Random) f.get(Block.getBlockById(54))).setSeed(s);
        ((Random) f.get(Block.getBlockById(146))).setSeed(s);
    }

    static void chestPut(int x, int y, int z, int slot, int item, int count, int dmg) {
        op("chest_put", x, y, z, slot, item, count, dmg);
        TileEntityChest te = (TileEntityChest) world.getTileEntity(x, y, z);
        te.setInventorySlotContents(slot, new ItemStack(Item.getItemById(item), count, dmg));
    }

    /** TileEntityComparator.getOutputSignal. */
    static void comparatorOut(int x, int y, int z) {
        op("comparator_out", x, y, z, ((TileEntityComparator) world.getTileEntity(x, y, z)).getOutputSignal());
    }

    static void chestOpen(int x, int y, int z) {
        op("chest_open", x, y, z);
        ((TileEntityChest) world.getTileEntity(x, y, z)).openChest();
    }

    static void chestClose(int x, int y, int z) {
        op("chest_close", x, y, z);
        ((TileEntityChest) world.getTileEntity(x, y, z)).closeChest();
    }

    static void seedFurnace(int s) throws Exception {
        seed(s);
        Field f = BlockFurnace.class.getDeclaredField("field_149933_a");
        f.setAccessible(true);
        ((Random) f.get(Block.getBlockById(61))).setSeed(s);
        ((Random) f.get(Block.getBlockById(62))).setSeed(s);
    }

    static void furnacePut(int x, int y, int z, int slot, int item, int count, int dmg) {
        op("furnace_put", x, y, z, slot, item, count, dmg);
        TileEntityFurnace te = (TileEntityFurnace) world.getTileEntity(x, y, z);
        te.setInventorySlotContents(slot, new ItemStack(Item.getItemById(item), count, dmg));
    }

    /** Seeds BlockDispenser.field_149942_b of block id (23 or 158). */
    static void seedDispenserBlock(int id, int s) throws Exception {
        op("seed_dispenser_block", id, s);
        Field f = net.minecraft.block.BlockDispenser.class.getDeclaredField("field_149942_b");
        f.setAccessible(true);
        ((Random) f.get(Block.getBlockById(id))).setSeed(s);
    }

    /** Seeds the dispenser tile entity's own field_146021_j. */
    static void seedDispenser(int x, int y, int z, int s) throws Exception {
        op("seed_dispenser", x, y, z, s);
        Field f = net.minecraft.tileentity.TileEntityDispenser.class.getDeclaredField("field_146021_j");
        f.setAccessible(true);
        ((Random) f.get(world.getTileEntity(x, y, z))).setSeed(s);
    }

    /** Seeds BlockHopper.field_149922_a. */
    static void seedHopperBlock(int s) throws Exception {
        op("seed_hopper_block", 154, s);
        Field f = net.minecraft.block.BlockHopper.class.getDeclaredField("field_149922_a");
        f.setAccessible(true);
        ((Random) f.get(Block.getBlockById(154))).setSeed(s);
    }

    /** setInventorySlotContents on a hopper (which does not mark itself
     *  dirty), then markDirty (comparators hear of it). */
    static void hopperPut(int x, int y, int z, int slot, int item, int count, int dmg) {
        op("hopper_put", x, y, z, slot, item, count, dmg);
        net.minecraft.tileentity.TileEntityHopper te = (net.minecraft.tileentity.TileEntityHopper) world.getTileEntity(x, y, z);
        te.setInventorySlotContents(slot, new ItemStack(Item.getItemById(item), count, dmg));
        te.markDirty();
    }

    /** TileEntityHopper.transferCooldown. */
    static void hopperCooldown(int x, int y, int z) throws Exception {
        Field f = net.minecraft.tileentity.TileEntityHopper.class.getDeclaredField("transferCooldown");
        f.setAccessible(true);
        op("hopper_cooldown", x, y, z, f.getInt(world.getTileEntity(x, y, z)));
    }

    static void dispenserPut(int x, int y, int z, int slot, int item, int count, int dmg) {
        op("dispenser_put", x, y, z, slot, item, count, dmg);
        ((net.minecraft.tileentity.TileEntityDispenser) world.getTileEntity(x, y, z))
            .setInventorySlotContents(slot, new ItemStack(Item.getItemById(item), count, dmg));
    }

    static long fnvInt(long h, int v) {
        for (int s = 24; s >= 0; s -= 8) {
            h ^= (v >> s) & 0xff;
            h *= 0x100000001b3L;
        }
        return h;
    }

    /** A hash of the tile entity inventory at (x, y, z): its size, every
     *  slot (id, count, damage) and its custom name. */
    static void invHash(int x, int y, int z) {
        net.minecraft.inventory.IInventory inv = (net.minecraft.inventory.IInventory) world.getTileEntity(x, y, z);
        long h = 0xcbf29ce484222325L;
        h = fnvInt(h, inv.getSizeInventory());
        for (int i = 0; i < inv.getSizeInventory(); i++) {
            ItemStack s = inv.getStackInSlot(i);
            h = fnvInt(h, i);
            if (s == null) {
                h = fnvInt(h, -1);
            } else {
                h = fnvInt(h, Item.getIdFromItem(s.getItem()));
                h = fnvInt(h, s.stackSize);
                h = fnvInt(h, s.getMetadata());
            }
        }
        if (inv.isCustomInventoryName()) {
            String n = inv.getInventoryName();
            for (int i = 0; i < n.length(); i++) h = fnvInt(h, n.charAt(i));
        } else {
            h = fnvInt(h, -2);
        }
        op("inv_hash", x, y, z, (int) h, (int) (h >>> 32));
    }

    /** use() with a stack named "Trap Box". */
    static void useNamed(int item, int damage, int x, int y, int z, int side, int hx, int hy, int hz, float yaw) {
        ItemStack stack = new ItemStack(Item.getItemById(item), 64, damage);
        stack.setStackDisplayName("Trap Box");
        player.rotationYaw = yaw;
        boolean r = stack.tryPlaceItemIntoWorld(player, world, x, y, z, side, hx / 16.0F, hy / 16.0F, hz / 16.0F);
        op("use_named", item, damage, x, y, z, side, hx, hy, hz, bits(yaw), r ? 1 : 0, stack.stackSize);
    }

    static void ticks(int n) {
        op("ticks", n);
        for (int i = 0; i < n; i++) {
            world.getWorldInfo().incrementTotalWorldTime(world.getWorldInfo().getWorldTotalTime() + 1L);
            world.tickUpdates(false);
            world.runBlockEvents();
            world.updateEntities();
        }
    }

    static void populate(int cx, int cz) {
        op("populate", cx, cz);
        chunk(cx, cz).func_150809_p();
    }

    static void relight(int cx, int cz, int x, int y, int z) throws Exception {
        op("relight", cx, cz, x, y, z);
        relightBlock.invoke(chunk(cx, cz), x, y, z);
    }

    static void occlude(int cx, int cz, int x, int z) throws Exception {
        op("occlude", cx, cz, x, z);
        propagate.invoke(chunk(cx, cz), x, z);
    }

    static void tick(int cx, int cz) {
        op("tick", cx, cz);
        chunk(cx, cz).func_150804_b(false);
    }

    static void enqueue(int cx, int cz, int times) {
        op("enqueue", cx, cz, times);
        for (int i = 0; i < times; i++) chunk(cx, cz).enqueueRelightChecks();
    }

    static void resetRelight(int cx, int cz) {
        op("reset_relight", cx, cz);
        chunk(cx, cz).resetRelightChecks();
    }

    static void setPopulated(int cx, int cz) {
        op("set_populated", cx, cz);
        chunk(cx, cz).isTerrainPopulated = true;
    }

    // --- snapshot hashing (mirrored in crates/mc-world/tests/golden/main.rs)

    static long h;
    static void mix(int b) { h ^= (b & 0xff); h *= 0x100000001b3L; }
    static void mixInt(int v) { mix(v >> 24); mix(v >> 16); mix(v >> 8); mix(v); }
    static void mixBytes(byte[] b) { for (byte x : b) mix(x); }

    static long chunkHash(Chunk c) throws Exception {
        h = 0xcbf29ce484222325L;
        for (int v : c.heightMap) mixInt(v);
        mixInt(c.heightMapMinimum);
        ExtendedBlockStorage[] a = c.getBlockStorageArray();
        for (int i = 0; i < 16; i++) {
            if (a[i] == null) { mix(0); continue; }
            mix(1);
            mixBytes(a[i].getBlockLSBArray());
            mixBytes(a[i].getMetadataArray().data);
            mixBytes(a[i].getBlocklightArray().data);
            mixBytes(a[i].getSkylightArray().data);
        }
        mix(c.isTerrainPopulated ? 1 : 0);
        mix(c.isLightPopulated ? 1 : 0);
        mix(gapUpdated.getBoolean(c) ? 1 : 0);
        mix(c.field_150815_m ? 1 : 0);
        mixInt(queuedChecks.getInt(c));
        for (boolean b : c.updateSkylightColumns) mix(b ? 1 : 0);
        return h;
    }

    static void snapshot() throws Exception {
        op("snapshot", snapshotCount++);
        snaps.append("    [");
        boolean first = true;
        for (int cx = -2; cx <= 2; cx++)
            for (int cz = -2; cz <= 2; cz++) {
                snaps.append(first ? "" : ", ").append("0x").append(Long.toHexString(chunkHash(chunk(cx, cz)))).append("_u64");
                first = false;
            }
        snaps.append("],\n");
    }

    public static void main(String[] args) throws Exception {
        Bootstrap.register();
        relightBlock = Chunk.class.getDeclaredMethod("relightBlock", int.class, int.class, int.class);
        relightBlock.setAccessible(true);
        propagate = Chunk.class.getDeclaredMethod("propagateSkylightOcclusion", int.class, int.class);
        propagate.setAccessible(true);
        gapUpdated = Chunk.class.getDeclaredField("isGapLightingUpdated");
        gapUpdated.setAccessible(true);
        queuedChecks = Chunk.class.getDeclaredField("queuedLightChecks");
        queuedChecks.setAccessible(true);

        world = new TestWorld();
        op("skylight", (int) world.getWorldInfo().getWorldTime(), world.skylight());
        for (int t = 0; t < 24000; t += 25) {
            world.getWorldInfo().setWorldTime(t);
            op("skylight_check", t, world.calculateSkylightSubtracted(1.0F));
        }
        world.getWorldInfo().setWorldTime(0);
        world.addWorldAccess(new net.minecraft.world.IWorldAccess() {
            public void markBlockForUpdate(int x, int y, int z) {}
            public void markBlockForRenderUpdate(int x, int y, int z) {}
            public void markBlockRangeForRenderUpdate(int a, int b, int c, int d, int e, int f) {}
            public void playSound(String n, double x, double y, double z, float v, float p) {
                long a = Double.doubleToRawLongBits(x), b = Double.doubleToRawLongBits(y), c = Double.doubleToRawLongBits(z);
                op("sound_" + n.replace('.', '_'), (int) (a >>> 32), (int) a, (int) (b >>> 32), (int) b,
                    (int) (c >>> 32), (int) c, Float.floatToRawIntBits(v), Float.floatToRawIntBits(p));
            }
            public void playSoundToNearExcept(EntityPlayer p, String n, double x, double y, double z, float v, float pi) {}
            public void spawnParticle(String n, double a, double b, double c, double d, double e, double f) {}
            public void onEntityCreate(Entity e) {}
            public void onEntityDestroy(Entity e) {}
            public void playRecord(String n, int x, int y, int z) {}
            public void broadcastSound(int a, int b, int c, int d, int e) {}
            public void playAuxSFX(EntityPlayer p, int id, int x, int y, int z, int data) {
                op("aux", id, x, y, z, data, p != null ? 1 : 0);
            }
            public void destroyBlockPartially(int a, int b, int c, int d, int e) {}
            public void onStaticEntitiesChanged() {}
        });
        player = new EntityPlayer(world, new com.mojang.authlib.GameProfile(UUID.fromString("069a79f4-44e9-4726-a5be-fca90e38aaf5"), "Notch")) {
            public void addChatMessage(IChatComponent message) {}
            public boolean canCommandSenderUseCommand(int level, String command) { return false; }
            public ChunkCoordinates getCommandSenderPosition() { return new ChunkCoordinates(0, 0, 0); }
        };
        // Far away and not spawned in the world: never in the way.
        player.setLocationAndAngles(1000.5, 100.0, 1000.5, 0.0F, 0.0F);
        miner = new EntityPlayer(world, new com.mojang.authlib.GameProfile(UUID.fromString("853c80ef-3c37-49fd-aa49-938b674adae6"), "jeb_")) {
            public void addChatMessage(IChatComponent message) {}
            public boolean canCommandSenderUseCommand(int level, String command) { return false; }
            public ChunkCoordinates getCommandSenderPosition() { return new ChunkCoordinates(0, 0, 0); }
            public float getEyeHeight() { return 1.62F; }
            public void onDeath(net.minecraft.util.DamageSource s) {
                recordDeath(this);
                super.onDeath(s);
            }
        };
        attacker = new EntityPlayer(world, new com.mojang.authlib.GameProfile(UUID.fromString("069a79f4-44e9-4726-a5be-fca90e38aaf5"), "Steve")) {
            public void addChatMessage(IChatComponent message) {}
            public boolean canCommandSenderUseCommand(int level, String command) { return false; }
            public ChunkCoordinates getCommandSenderPosition() { return new ChunkCoordinates(0, 0, 0); }
            public float getEyeHeight() { return 1.62F; }
        };
        for (int cx = -2; cx <= 2; cx++)
            for (int cz = -2; cz <= 2; cz++) {
                // Loaded like a server's chunks: removeTileEntity only acts
                // on loaded chunks.
                Chunk c = new Chunk(world, cx, cz);
                c.isChunkLoaded = true;
                world.provider().chunks.put(Provider.key(cx, cz), c);
            }

        // Superflat-like ground.
        fill(-32, 0, -32, 47, 0, 47, 7, 0);
        fill(-32, 1, -32, 47, 3, 47, 3, 0);
        fill(-32, 4, -32, 47, 4, 47, 2, 0);
        for (int cx = -2; cx <= 2; cx++) for (int cz = -2; cz <= 2; cz++) genSky(cx, cz);
        snapshot();

        // A stone hill above y = 63 with a cave, a roofed area, glass,
        // water, ice and leaves.
        fill(-16, 5, -16, -1, 80, -1, 1, 0);
        fill(-12, 20, -12, -4, 26, -4, 0, 0);
        fill(-3, 40, -10, -1, 42, -8, 0, 0);
        fill(2, 10, 2, 12, 10, 12, 1, 0);
        fill(2, 5, 2, 2, 9, 2, 1, 0);
        fill(12, 5, 2, 12, 9, 2, 1, 0);
        fill(2, 5, 12, 2, 9, 12, 1, 0);
        fill(12, 5, 12, 12, 9, 12, 1, 0);
        fill(14, 5, 0, 14, 12, 15, 20, 0);
        fill(0, 5, 14, 13, 6, 15, 9, 0);
        fill(4, 11, 4, 6, 11, 6, 79, 0);
        fill(20, 5, 20, 24, 14, 24, 18, 0);
        fill(-20, 5, 8, -18, 30, 10, 1, 0);
        for (int cx = -2; cx <= 2; cx++) for (int cz = -2; cz <= 2; cz++) genSky(cx, cz);
        snapshot();

        populate(0, 0);
        populate(-1, -1);
        populate(1, 1);
        populate(-1, 0);
        snapshot();

        // Light sources.
        fill(5, 5, 5, 5, 5, 5, 89, 0);
        updateAll(5, 5, 5);
        fill(9, 5, 9, 9, 5, 9, 50, 5);
        updateAll(9, 5, 9);
        fill(-8, 20, -8, -8, 20, -8, 50, 5);
        updateAll(-8, 20, -8);
        fill(-6, 22, -10, -6, 22, -10, 11, 0);
        updateAll(-6, 22, -10);
        fill(16, 4, 16, 16, 4, 16, 89, 0);
        updateAll(16, 4, 16);
        fill(-2, 41, -9, -2, 41, -9, 91, 0);
        updateAll(-2, 41, -9);
        snapshot();

        // Darkening: remove the glowstone and a torch.
        fill(5, 5, 5, 5, 5, 5, 0, 0);
        updateAll(5, 5, 5);
        fill(-8, 20, -8, -8, 20, -8, 0, 0);
        updateAll(-8, 20, -8);
        snapshot();

        // Height-map changes as setBlock makes them.
        fill(30, 20, 30, 30, 20, 30, 1, 0);
        relight(1, 1, 14, 21, 14);
        occlude(1, 1, 14, 14);
        for (int x = 6; x <= 8; x++)
            for (int z = 2; z <= 12; z++) {
                fill(x, 10, z, x, 10, z, 0, 0);
                relight(0, 0, x, 10, z);
                occlude(0, 0, x, z);
            }
        fill(-19, 30, 9, -19, 30, 9, 0, 0);
        relight(-2, 0, 13, 30, 9);
        occlude(-2, 0, 13, 9);
        tick(0, 0);
        tick(1, 1);
        tick(-2, 0);
        tick(-1, 0);
        snapshot();

        update(true, 7, 9, 7);
        update(false, 9, 6, 9);
        update(true, -30, 5, -30);
        updateAll(-30, 5, -30);
        updateAll(40, 300, 40);
        updateAll(0, -20, 0);
        enqueue(0, 0, 10);
        resetRelight(0, 0);
        resetRelight(-1, -1);
        resetRelight(1, 0);
        enqueue(0, 0, 520);
        enqueue(-1, -1, 520);
        enqueue(1, 0, 100);
        snapshot();

        // World.setBlock with blocks whose callbacks are all defaults.
        setBlock(3, 5, 3, 1, 0);
        setBlock(3, 6, 3, 1, 0);
        setBlock(3, 6, 3, 1, 0);
        setBlock(3, 7, 3, 35, 20);
        setBlock(3, 7, 3, 35, 4);
        setBlock(4, 5, 3, 20, 0);
        setBlock(20, 100, 20, 1, 0);
        setBlock(21, 120, 20, 89, 0);
        setBlock(22, 40, 22, 89, 0);
        setBlock(21, 120, 20, 0, 0);
        setBlock(3, 6, 3, 0, 0);
        setBlock(3, 5, 3, 0, 0);
        setBlock(30, 4, 30, 0, 0);
        setBlock(-10, 0, -10, 0, 0);
        setBlock(-10, 80, -10, 0, 0);
        setBlock(-11, 80, -10, 0, 0);
        setBlock(5, 300, 5, 1, 0);
        setBlock(5, -1, 5, 1, 0);
        setBlock(5, 200, 5, 0, 0);
        snapshot();

        // Block behaviours: items placed with tryPlaceItemIntoWorld by a
        // player, and blocks removed as ItemInWorldManager.removeBlock does.
        // Chunk (1, -1) holds only the ground so far.
        int gy = 4;
        // Logs, hay and quartz pillars along the clicked axis.
        use(17, 0, 18, gy, -14, 1, 8, 16, 8, 0.0F);
        use(17, 1, 18, gy + 1, -14, 4, 0, 8, 8, 0.0F);
        use(17, 2, 18, gy + 1, -14, 5, 16, 8, 8, 0.0F);
        use(17, 3, 18, gy + 1, -14, 2, 8, 8, 0, 0.0F);
        use(162, 1, 18, gy + 1, -14, 3, 8, 8, 16, 0.0F);
        use(170, 0, 20, gy, -14, 1, 8, 16, 8, 0.0F);
        use(170, 0, 20, gy + 1, -14, 2, 8, 8, 0, 0.0F);
        use(155, 2, 22, gy, -14, 1, 8, 16, 8, 0.0F);
        use(155, 2, 22, gy + 1, -14, 4, 0, 8, 8, 0.0F);
        use(155, 2, 22, gy + 1, -14, 3, 8, 8, 16, 0.0F);
        use(155, 1, 22, gy + 1, -14, 5, 16, 8, 8, 0.0F);
        snapshot();

        // Stairs: facing from the yaw, upside down from the click.
        float[] yaws = {0.0F, 90.0F, 180.0F, 270.0F, -45.0F, 405.0F, 44.9F, -135.1F};
        for (int i = 0; i < yaws.length; i++) use(53, 0, 17 + i, gy, -11, 1, 8, 16, 8, yaws[i]);
        use(1, 0, 17, gy, -9, 1, 8, 16, 8, 0.0F);
        use(1, 0, 17, gy + 1, -9, 1, 8, 16, 8, 0.0F);
        use(1, 0, 17, gy + 2, -9, 1, 8, 16, 8, 0.0F);
        use(1, 0, 17, gy + 3, -9, 1, 8, 16, 8, 0.0F);
        use(67, 0, 17, gy + 3, -9, 5, 16, 12, 8, 30.0F);
        use(67, 0, 17, gy + 3, -9, 3, 8, 4, 16, 200.0F);
        use(108, 0, 17, gy + 2, -9, 4, 0, 8, 8, 100.0F);
        use(156, 0, 17, gy + 1, -9, 2, 8, 9, 0, 300.0F);
        use(156, 0, 17, gy + 1, -9, 5, 16, 7, 8, 300.0F);
        snapshot();

        // Slabs: bottom, top, and merging into double slabs.
        use(44, 0, 17, gy, -6, 1, 8, 16, 8, 0.0F);
        use(44, 0, 17, gy + 1, -6, 1, 8, 8, 8, 0.0F);
        use(44, 3, 18, gy, -6, 1, 8, 16, 8, 0.0F);
        use(44, 0, 18, gy + 1, -6, 1, 8, 8, 8, 0.0F);
        use(44, 5, 19, gy, -6, 1, 8, 16, 8, 0.0F);
        use(44, 5, 19, gy + 1, -6, 5, 16, 12, 8, 0.0F);
        use(44, 5, 20, gy + 1, -6, 0, 8, 0, 8, 0.0F);
        use(126, 2, 21, gy, -6, 1, 8, 16, 8, 0.0F);
        use(126, 2, 20, gy + 1, -6, 5, 16, 8, 8, 0.0F);
        use(126, 2, 22, gy, -6, 1, 8, 16, 8, 0.0F);
        use(126, 2, 21, gy + 1, -6, 5, 16, 8, 8, 0.0F);
        use(43, 7, 23, gy, -6, 1, 8, 16, 8, 0.0F);
        use(125, 4, 24, gy, -6, 1, 8, 16, 8, 0.0F);
        snapshot();

        // Pumpkins: facing from the yaw; only on solid tops.
        for (int i = 0; i < 4; i++) use(86, 0, 17 + i, gy, -3, 1, 8, 16, 8, 45.0F + 90.0F * i);
        use(91, 0, 21, gy, -3, 1, 8, 16, 8, 10.0F);
        use(20, 0, 22, gy, -3, 1, 8, 16, 8, 0.0F);
        use(86, 0, 22, gy + 1, -3, 1, 8, 16, 8, 0.0F);
        use(44, 0, 23, gy, -3, 1, 8, 16, 8, 0.0F);
        use(86, 0, 23, gy + 1, -3, 1, 8, 16, 8, 0.0F);
        use(44, 0, 24, gy + 1, -3, 1, 8, 12, 8, 0.0F);
        use(86, 0, 24, gy + 1, -3, 1, 8, 16, 8, 0.0F);
        use(53, 0, 25, gy, -3, 0, 8, 0, 8, 0.0F);
        use(1, 0, 25, gy, -2, 1, 8, 16, 8, 0.0F);
        use(1, 0, 25, gy + 1, -2, 1, 8, 16, 8, 0.0F);
        use(53, 0, 25, gy + 2, -2, 2, 8, 12, 0, 0.0F);
        use(86, 0, 25, gy + 2, -3, 1, 8, 16, 8, 0.0F);
        snapshot();

        // Fences, panes, leaves.
        use(85, 0, 27, gy, -14, 1, 8, 16, 8, 0.0F);
        use(85, 0, 28, gy, -14, 1, 8, 16, 8, 0.0F);
        use(113, 0, 27, gy + 1, -14, 1, 8, 16, 8, 0.0F);
        use(102, 0, 27, gy, -12, 1, 8, 16, 8, 0.0F);
        use(101, 0, 28, gy, -12, 1, 8, 16, 8, 0.0F);
        use(160, 5, 29, gy, -12, 1, 8, 16, 8, 0.0F);
        use(18, 2, 27, gy, -10, 1, 8, 16, 8, 0.0F);
        use(161, 1, 28, gy, -10, 1, 8, 16, 8, 0.0F);
        fill(26, 5, -8, 30, 7, -4, 18, 1);
        fill(28, 5, -6, 28, 9, -6, 17, 0);
        snapshot();

        // Harvesting: logs and leaves flag the leaves around for decay.
        harvest(28, 7, -6);
        harvest(27, 6, -5);
        harvest(28, gy + 1, -10);
        harvest(17, gy + 1, -11);
        harvest(17, gy + 1, -6);
        harvest(23, gy + 1, -6);
        harvest(17, gy + 1, -3);
        harvest(27, gy + 1, -14);
        harvest(18, gy + 1, -14);
        harvest(30, gy + 1, -14);
        snapshot();
        // Scheduled updates: water and lava in chunk (1, 0).
        seed(4242);
        setBlock(24, 5, 8, 8, 0);
        ticks(60);
        snapshot();
        setBlock(19, 5, 3, 10, 0);
        ticks(200);
        snapshot();
        setBlock(24, 5, 8, 1, 0);
        ticks(100);
        snapshot();
        setBlock(28, 4, 12, 0, 0);
        setBlock(28, 3, 12, 0, 0);
        setBlock(27, 5, 12, 8, 0);
        ticks(60);
        snapshot();
        setBlock(30, 5, 6, 9, 0);
        setBlock(31, 5, 6, 9, 0);
        ticks(10);
        setBlock(30, 5, 5, 1, 0);
        setBlock(22, 6, 6, 11, 0);
        setBlock(22, 5, 5, 8, 0);
        ticks(150);
        snapshot();

        // Torches and ladders, and the items they drop (chunk (2, 2)).
        seed(777);
        fill(34, 5, 34, 34, 7, 41, 1, 0);
        fill(36, 5, 34, 36, 5, 34, 20, 0);
        fill(38, 5, 34, 38, 5, 34, 85, 0);
        fill(40, 5, 34, 40, 5, 34, 139, 0);
        fill(42, 5, 34, 42, 5, 34, 44, 0);
        fill(44, 5, 34, 44, 5, 34, 44, 8);
        fill(46, 5, 34, 46, 5, 34, 53, 4);
        for (int x = 36; x <= 46; x += 2) use(50, 0, x, 5, 34, 1, 8, 16, 8, 0.0F);
        use(50, 0, 34, 6, 36, 5, 16, 8, 8, 0.0F);
        use(50, 0, 34, 7, 37, 5, 16, 8, 8, 0.0F);
        use(50, 0, 35, 4, 39, 1, 8, 16, 8, 0.0F);
        use(50, 0, 36, 6, 34, 1, 8, 16, 8, 0.0F);
        use(50, 0, 37, 4, 44, 2, 8, 8, 0, 0.0F);
        use(65, 0, 34, 5, 38, 5, 16, 8, 8, 0.0F);
        use(65, 0, 34, 6, 38, 5, 16, 8, 8, 0.0F);
        use(65, 0, 35, 4, 40, 1, 8, 16, 8, 0.0F);
        use(65, 0, 35, 4, 41, 4, 0, 8, 8, 0.0F);
        use(65, 0, 45, 4, 45, 1, 8, 16, 8, 0.0F);
        use(65, 0, 34, 5, 41, 3, 8, 8, 16, 0.0F);
        snapshot();
        // Their supports go: they drop as items.
        harvest(36, 5, 34);
        harvest(38, 5, 34);
        harvest(42, 5, 34);
        harvest(44, 5, 34);
        harvest(34, 6, 36);
        harvest(34, 5, 38);
        setBlock(34, 5, 40, 0, 0);
        setBlock(34, 6, 38, 1, 0);
        setBlock(46, 5, 34, 4, 0);
        snapshot();
        // Water washes a torch away.
        fill(38, 5, 38, 43, 5, 38, 1, 0);
        fill(38, 5, 43, 43, 5, 43, 1, 0);
        fill(38, 5, 39, 38, 5, 42, 1, 0);
        fill(43, 5, 39, 43, 5, 42, 1, 0);
        use(50, 0, 40, 4, 40, 1, 8, 16, 8, 0.0F);
        use(50, 0, 41, 4, 41, 1, 8, 16, 8, 0.0F);
        setBlock(40, 5, 41, 8, 0);
        ticks(12);
        snapshot();

        // Doors (chunk (2, 1)): hinges, facings, refusals, opening, breaking.
        seed(888);
        fill(34, 5, 18, 34, 6, 18, 1, 0);
        use(324, 0, 35, 4, 18, 1, 8, 16, 8, 0.0F);
        use(324, 0, 36, 4, 18, 1, 8, 16, 8, 0.0F);
        use(330, 0, 38, 4, 18, 1, 8, 16, 8, 90.0F);
        use(330, 0, 40, 4, 18, 1, 8, 16, 8, 180.0F);
        use(324, 0, 42, 4, 18, 1, 8, 16, 8, 270.0F);
        use(324, 0, 44, 4, 18, 2, 8, 8, 0, 0.0F);
        fill(44, 5, 20, 44, 5, 20, 44, 0);
        use(324, 0, 44, 5, 20, 1, 8, 16, 8, 0.0F);
        fill(46, 6, 22, 46, 6, 22, 1, 0);
        use(324, 0, 46, 4, 22, 1, 8, 16, 8, 0.0F);
        use(324, 0, 38, 4, 24, 1, 8, 16, 8, -45.0F);
        fill(40, 5, 26, 40, 6, 26, 1, 0);
        use(324, 0, 41, 4, 26, 1, 8, 16, 8, 0.0F);
        snapshot();
        activate(35, 5, 18);
        activate(35, 6, 18);
        activate(36, 6, 18);
        activate(38, 5, 18);
        activate(42, 5, 18);
        snapshot();
        harvest(35, 6, 18);
        harvest(36, 6, 18, true);
        harvest(40, 4, 18);
        harvest(42, 5, 18);
        harvest(38, 6, 24, true);
        harvest(41, 5, 26, true);
        snapshot();

        // Falling sand and gravel on the roof in chunk (0, 0) (every chunk
        // within 32 blocks is loaded, so they fall as entities), onto a
        // torch, into water, after their support goes; an instant fall where
        // the neighbourhood is not loaded.
        seed(999);
        setBlock(8, 20, 8, 12, 0);
        setBlock(9, 20, 8, 12, 1);
        setBlock(10, 22, 8, 13, 0);
        setBlock(8, 30, 10, 12, 0);
        setBlock(8, 31, 10, 12, 0);
        setBlock(8, 32, 10, 13, 0);
        setBlock(5, 25, 5, 12, 0);
        use(50, 0, 11, 10, 11, 1, 8, 16, 8, 0.0F);
        setBlock(11, 16, 11, 13, 0);
        setBlock(8, 9, 14, 12, 0);
        setBlock(7, 11, 3, 12, 0);
        setBlock(44, 20, 44, 12, 0);
        ticks(60);
        snapshot();
        harvest(8, 10, 8);
        ticks(40);
        snapshot();

        // Plants (chunk (1, -2)): flowers, saplings, tall grass and ferns
        // on grass and dirt, dead bushes on sand, clay and dirt, mushrooms
        // on mycelium and podzol; losing their ground; mushrooms spreading;
        // water washing them away.
        seed(4321);
        fill(18, 4, -28, 30, 4, -28, 12, 0);
        fill(18, 4, -26, 30, 4, -26, 172, 0);
        fill(18, 4, -24, 30, 4, -24, 110, 0);
        fill(18, 4, -22, 30, 4, -22, 3, 2);
        fill(18, 4, -20, 30, 4, -20, 1, 0);
        fill(18, 4, -18, 30, 4, -18, 3, 0);
        use(37, 0, 18, 4, -30, 1, 8, 16, 8, 0.0F);
        use(38, 3, 19, 4, -30, 1, 8, 16, 8, 0.0F);
        use(38, 8, 20, 4, -30, 1, 8, 16, 8, 0.0F);
        use(6, 0, 21, 4, -30, 1, 8, 16, 8, 0.0F);
        use(6, 13, 22, 4, -30, 1, 8, 16, 8, 0.0F);
        use(31, 1, 23, 4, -30, 1, 8, 16, 8, 0.0F);
        use(31, 2, 24, 4, -30, 1, 8, 16, 8, 0.0F);
        use(32, 0, 25, 4, -30, 1, 8, 16, 8, 0.0F);
        use(39, 0, 26, 4, -30, 1, 8, 16, 8, 0.0F);
        use(37, 0, 18, 5, -30, 1, 8, 16, 8, 0.0F);
        use(32, 0, 18, 4, -28, 1, 8, 16, 8, 0.0F);
        use(37, 0, 19, 4, -28, 1, 8, 16, 8, 0.0F);
        use(6, 0, 20, 4, -28, 1, 8, 16, 8, 0.0F);
        use(32, 0, 18, 4, -26, 1, 8, 16, 8, 0.0F);
        use(39, 0, 18, 4, -24, 1, 8, 16, 8, 0.0F);
        use(40, 0, 19, 4, -24, 1, 8, 16, 8, 0.0F);
        use(37, 0, 20, 4, -24, 1, 8, 16, 8, 0.0F);
        use(40, 0, 18, 4, -22, 1, 8, 16, 8, 0.0F);
        use(31, 1, 19, 4, -22, 1, 8, 16, 8, 0.0F);
        use(39, 0, 18, 4, -20, 1, 8, 16, 8, 0.0F);
        use(37, 0, 18, 4, -18, 1, 8, 16, 8, 0.0F);
        use(32, 0, 19, 4, -18, 1, 8, 16, 8, 0.0F);
        use(37, 0, 23, 5, -30, 1, 8, 16, 8, 0.0F);
        snapshot();
        for (int x = 18; x <= 24; x++) harvest(x, 4, -30);
        harvest(18, 4, -28);
        setBlock(18, 4, -24, 1, 0);
        setBlock(19, 4, -22, 2, 0);
        snapshot();
        updateTick(19, 5, -24, 400);
        updateTick(18, 5, -22, 400);
        snapshot();
        fill(20, 5, -19, 26, 5, -19, 1, 0);
        fill(20, 5, -17, 26, 5, -17, 1, 0);
        fill(20, 5, -18, 20, 5, -18, 1, 0);
        fill(26, 5, -18, 26, 5, -18, 1, 0);
        use(31, 1, 21, 4, -18, 1, 8, 16, 8, 0.0F);
        use(31, 2, 22, 4, -18, 1, 8, 16, 8, 0.0F);
        use(38, 1, 23, 4, -18, 1, 8, 16, 8, 0.0F);
        use(6, 2, 24, 4, -18, 1, 8, 16, 8, 0.0F);
        setBlock(25, 5, -18, 8, 0);
        ticks(40);
        snapshot();

        // Grass and mycelium spreading and dying, ice and snow melting by
        // block light, leaves decaying (chunk (2, -2)), by day and by night.
        seed(5150);
        fill(34, 4, -30, 46, 4, -20, 3, 0);
        fill(38, 4, -26, 38, 4, -26, 2, 0);
        fill(42, 4, -26, 42, 4, -26, 110, 0);
        fill(36, 5, -22, 36, 5, -22, 1, 0);
        fill(35, 4, -22, 35, 4, -22, 2, 0);
        fill(35, 5, -22, 35, 5, -22, 1, 0);
        // Ice and snow next to glowstone, where light can spread.
        fill(-10, 5, 20, -10, 5, 20, 79, 0);
        fill(-9, 5, 20, -9, 5, 20, 89, 0);
        fill(-10, 5, 22, -10, 5, 22, 80, 0);
        fill(-9, 5, 22, -9, 5, 22, 89, 0);
        fill(-10, 5, 24, -10, 5, 24, 78, 2);
        fill(-9, 5, 24, -9, 5, 24, 89, 0);
        fill(-12, 5, 26, -12, 5, 26, 79, 0);
        for (int x = -11; x <= -8; x++) for (int z = 19; z <= 27; z++) update(false, x, 5, z);
        for (int x = 34; x <= 46; x++) for (int z = -30; z <= -20; z++) {
            update(false, x, 5, z);
            update(true, x, 5, z);
        }
        fill(36, 6, -30, 40, 8, -28, 18, 8);
        fill(41, 6, -30, 43, 8, -28, 161, 9);
        fill(38, 6, -29, 38, 6, -29, 17, 0);
        timeOfDay(6000);
        for (int x = 34; x <= 46; x++) for (int z = -30; z <= -20; z++) updateTick(x, 4, z, 6);
        updateTick(-10, 5, 20, 1);
        updateTick(-10, 5, 22, 1);
        updateTick(-10, 5, 24, 1);
        updateTick(-12, 5, 26, 1);
        for (int x = 36; x <= 43; x++) for (int y = 6; y <= 8; y++) for (int z = -30; z <= -28; z++) updateTick(x, y, z, 1);
        snapshot();
        timeOfDay(18000);
        for (int x = 34; x <= 46; x++) for (int z = -30; z <= -20; z++) updateTick(x, 4, z, 3);
        harvest(38, 6, -29);
        for (int x = 36; x <= 43; x++) for (int y = 6; y <= 8; y++) for (int z = -30; z <= -28; z++) updateTick(x, y, z, 1);
        snapshot();
        timeOfDay(1000);

        // Farming (chunk (-1, 2)): hoeing, planting, wet and dry farmland,
        // crops growing and dropping, cactus and sugar cane growing and
        // breaking.
        seed(6060);
        setBlock(-8, 4, 34, 9, 0);
        use(290, 0, -10, 4, 34, 1, 8, 16, 8, 0.0F);
        use(290, 0, -9, 4, 34, 1, 8, 16, 8, 0.0F);
        use(290, 0, -7, 4, 34, 1, 8, 16, 8, 0.0F);
        use(290, 0, -6, 4, 34, 1, 8, 16, 8, 0.0F);
        use(290, 0, -9, 4, 35, 1, 8, 16, 8, 0.0F);
        use(290, 0, -11, 4, 32, 1, 8, 16, 8, 0.0F);
        use(290, 0, -2, 4, 40, 1, 8, 16, 8, 0.0F);
        use(290, 0, -10, 4, 36, 0, 8, 0, 8, 0.0F);
        setBlock(-4, 5, 34, 1, 0);
        use(290, 0, -4, 4, 34, 1, 8, 16, 8, 0.0F);
        use(295, 0, -10, 4, 34, 1, 8, 16, 8, 0.0F);
        use(391, 0, -9, 4, 34, 1, 8, 16, 8, 0.0F);
        use(392, 0, -7, 4, 34, 1, 8, 16, 8, 0.0F);
        use(295, 0, -6, 4, 34, 1, 8, 16, 8, 0.0F);
        use(295, 0, -9, 4, 35, 1, 8, 16, 8, 0.0F);
        use(295, 0, -12, 4, 34, 1, 8, 16, 8, 0.0F);
        use(295, 0, -10, 4, 34, 2, 8, 8, 0, 0.0F);
        for (int x = -11; x <= -2; x++) for (int z = 32; z <= 40; z++) updateTick(x, 4, z, 1);
        for (int x = -10; x <= -6; x++) for (int z = 34; z <= 35; z++) updateTick(x, 5, z, 300);
        snapshot();
        harvest(-10, 4, 34);
        harvest(-9, 4, 34);
        harvest(-7, 4, 34);
        harvest(-6, 4, 34);
        setBlock(-11, 5, 32, 1, 0);
        for (int x = -11; x <= -2; x++) for (int z = 32; z <= 40; z++) updateTick(x, 4, z, 8);
        snapshot();
        setBlock(2, 5, 32, 9, 0);
        use(290, 0, 1, 4, 36, 1, 8, 16, 8, 0.0F);
        use(290, 0, 1, 4, 37, 1, 8, 16, 8, 0.0F);
        use(295, 0, 1, 4, 37, 1, 8, 16, 8, 0.0F);
        updateTick(1, 4, 36, 1);
        updateTick(1, 4, 37, 1);
        setBlock(2, 5, 32, 0, 0);
        updateTick(1, 4, 36, 4);
        snapshot();
        updateTick(1, 4, 36, 5);
        updateTick(1, 4, 37, 9);
        fill(-14, 4, 38, -12, 4, 38, 12, 0);
        use(81, 0, -14, 4, 38, 1, 8, 16, 8, 0.0F);
        use(81, 0, -13, 4, 38, 1, 8, 16, 8, 0.0F);
        use(81, 0, -12, 4, 38, 1, 8, 16, 8, 0.0F);
        updateTick(-14, 5, 38, 60);
        updateTick(-14, 6, 38, 60);
        updateTick(-14, 7, 38, 20);
        updateTick(-12, 5, 38, 20);
        setBlock(-13, 6, 38, 1, 0);
        fill(-8, 4, 30, -8, 4, 30, 12, 0);
        setBlock(-8, 4, 31, 9, 0);
        use(338, 0, -8, 4, 30, 1, 8, 16, 8, 0.0F);
        use(338, 0, -6, 4, 30, 1, 8, 16, 8, 0.0F);
        use(338, 0, -8, 5, 30, 1, 8, 16, 8, 0.0F);
        updateTick(-8, 5, 30, 40);
        updateTick(-8, 6, 30, 40);
        setBlock(-8, 4, 31, 1, 0);
        updateTick(-8, 5, 30, 1);
        snapshot();

        // Stems, melons and vines (chunk (-2, 1)): pumpkin and melon stems
        // growing their fruit, a melon's drops, vines spreading over a wall
        // and under a ceiling, and falling off when their block goes.
        seed(7070);
        setBlock(-24, 4, 24, 9, 0);
        use(290, 0, -25, 4, 24, 1, 8, 16, 8, 0.0F);
        use(290, 0, -23, 4, 24, 1, 8, 16, 8, 0.0F);
        use(290, 0, -24, 4, 25, 1, 8, 16, 8, 0.0F);
        use(361, 0, -25, 4, 24, 1, 8, 16, 8, 0.0F);
        use(362, 0, -23, 4, 24, 1, 8, 16, 8, 0.0F);
        use(361, 0, -22, 4, 20, 1, 8, 16, 8, 0.0F);
        use(362, 0, -24, 4, 25, 1, 8, 16, 8, 0.0F);
        for (int x = -25; x <= -23; x++) for (int z = 24; z <= 25; z++) updateTick(x, 4, z, 1);
        updateTick(-25, 5, 24, 400);
        updateTick(-23, 5, 24, 400);
        updateTick(-24, 5, 25, 400);
        snapshot();
        harvest(-25, 4, 24);
        dropBlock(-22, 5, 24, 0);
        dropBlock(-22, 5, 24, 3);
        dropBlock(-23, 5, 24, 0);
        for (int x = -26; x <= -21; x++) for (int z = 22; z <= 26; z++) {
            if (world.getBlock(x, 5, z) == net.minecraft.init.Blocks.melon_block) for (int i = 0; i < 12; i++) dropBlock(x, 5, z, i < 6 ? 3 : 10);
        }
        snapshot();
        fill(-28, 5, 17, -28, 9, 23, 1, 0);
        fill(-26, 9, 26, -24, 9, 28, 1, 0);
        fill(-20, 5, 18, -20, 12, 18, 1, 0);
        fill(-20, 5, 28, -20, 12, 28, 1, 0);
        fill(-19, 5, 27, -19, 12, 27, 1, 0);
        use(106, 0, -28, 8, 20, 5, 16, 8, 8, 0.0F);
        use(106, 0, -28, 6, 18, 5, 16, 8, 8, 0.0F);
        use(106, 0, -28, 9, 20, 1, 8, 16, 8, 0.0F);
        use(106, 0, -25, 9, 27, 0, 8, 0, 8, 0.0F);
        use(106, 0, -20, 9, 18, 5, 16, 8, 8, 0.0F);
        use(106, 0, -20, 9, 28, 5, 16, 8, 8, 0.0F);
        setBlock(-25, 8, 27, 106, 0);
        setBlock(-24, 8, 27, 106, 4);
        for (int i = 0; i < 25; i++) {
            for (int x = -27; x <= -17; x++) for (int y = 5; y <= 13; y++) for (int z = 16; z <= 30; z++) updateTick(x, y, z, 1);
        }
        snapshot();
        fill(-23, 18, 18, -23, 24, 18, 1, 0);
        fill(-22, 18, 17, -22, 24, 17, 1, 0);
        use(106, 0, -23, 22, 18, 5, 16, 8, 8, 0.0F);
        updateTick(-22, 22, 18, 200);
        updateTick(-22, 21, 18, 100);
        fill(-27, 17, 18, -27, 20, 18, 1, 0);
        fill(-26, 17, 17, -26, 20, 17, 1, 0);
        setBlock(-26, 19, 18, 106, 15);
        updateTick(-26, 19, 18, 2);
        snapshot();
        setBlock(-28, 8, 20, 0, 0);
        setBlock(-28, 6, 18, 0, 0);
        setBlock(-25, 9, 27, 0, 0);
        snapshot();

        // Fire (chunks (-1, -2) and (0, -2), the second a jungle): flint and
        // steel and fire charges, fire spreading through planks, leaves,
        // wool and logs and burning them away, burning out, burning forever
        // on netherrack, still lava setting fire, nether portal frames, at
        // three difficulties.
        seed(8080);
        itemRand(8181);
        player.capabilities.isCreativeMode = false;
        biome(-1, -2, 1);
        biome(0, -2, 21);
        use(259, 0, -10, 4, -24, 1, 8, 16, 8, 0.0F);
        use(385, 0, -12, 4, -27, 1, 8, 16, 8, 0.0F);
        use(259, 0, -10, 4, -24, 1, 8, 16, 8, 0.0F);
        use(259, 0, -10, 4, -22, 0, 8, 0, 8, 0.0F);
        fill(-6, 5, -26, -2, 5, -22, 5, 0);
        fill(-6, 6, -26, -2, 6, -22, 18, 4);
        fill(-4, 7, -25, -3, 7, -23, 35, 3);
        fill(-5, 5, -20, -5, 8, -20, 17, 0);
        setBlock(-4, 8, -24, 51, 0);
        setBlock(-12, 4, -20, 87, 0);
        setBlock(-12, 5, -20, 51, 0);
        fill(2, 5, -26, 6, 5, -22, 5, 0);
        fill(2, 6, -26, 6, 6, -22, 18, 4);
        setBlock(4, 7, -24, 51, 0);
        setBlock(10, 4, -25, 11, 0);
        setBlock(11, 5, -25, 5, 0);
        setBlock(10, 6, -24, 5, 0);
        setBlock(9, 5, -26, 35, 0);
        updateTick(10, 4, -25, 80);
        fill(-8, 5, -18, -8, 10, -18, 35, 0);
        setBlock(-9, 5, -18, 51, 0);
        fill(-14, 5, -24, -14, 7, -24, 17, 0);
        setBlock(-13, 5, -24, 51, 0);
        updateTick(-13, 5, -24, 200);
        fill(-11, 5, -20, -11, 9, -20, 35, 0);
        fill(-12, 6, -20, -12, 9, -20, 35, 0);
        updateTick(-12, 5, -20, 300);
        snapshot();
        ticks(300);
        snapshot();
        difficulty(3);
        ticks(300);
        difficulty(0);
        ticks(200);
        snapshot();
        fill(9, 5, -19, 10, 5, -19, 49, 0);
        fill(9, 9, -19, 10, 9, -19, 49, 0);
        fill(8, 6, -19, 8, 8, -19, 49, 0);
        fill(11, 6, -19, 11, 8, -19, 49, 0);
        fill(9, 5, -17, 10, 5, -17, 49, 0);
        fill(9, 9, -17, 9, 9, -17, 49, 0);
        fill(8, 6, -17, 8, 8, -17, 49, 0);
        fill(11, 6, -17, 11, 8, -17, 49, 0);
        fill(13, 5, -20, 13, 5, -19, 49, 0);
        fill(13, 9, -20, 13, 9, -19, 49, 0);
        fill(13, 6, -21, 13, 8, -21, 49, 0);
        fill(13, 6, -18, 13, 8, -18, 49, 0);
        portal(9, 6, -19);
        portal(10, 8, -19);
        portal(9, 7, -18);
        portal(9, 6, -17);
        portal(13, 6, -20);
        portal(13, 8, -19);
        portal(12, 6, -20);
        difficulty(2);

        // Buckets (chunk (-2, -1)): taking water and lava sources (a stack
        // of two buckets, flowing water passed over), pouring water and
        // lava onto the ground, against a wall and onto tall grass (washed
        // away), into a pit, and at the sky.
        seed(9090);
        setBlock(-24, 4, -8, 9, 0);
        setBlock(-23, 4, -8, 8, 3);
        setBlock(-21, 4, -8, 11, 0);
        setBlock(-24, 5, -10, 31, 1);
        fill(-22, 5, -5, -22, 7, -4, 1, 0);
        bucket(325, 2, -26.5, 5.0, -7.5, -90.0F, 28.0F);
        bucket(325, 1, -26.5, 5.0, -7.5, -90.0F, 22.0F);
        bucket(325, 1, -23.5, 5.0, -7.5, -90.0F, 28.0F);
        bucket(325, 1, -23.5, 5.0, -7.5, -90.0F, 28.0F);
        bucket(326, 1, -26.5, 5.0, -7.5, -90.0F, 28.0F);
        bucket(326, 1, -26.5, 5.0, -7.5, -123.69F, 24.2F);
        bucket(327, 1, -21.5, 5.0, -2.5, 180.0F, 10.0F);
        bucket(326, 1, -26.5, 5.0, -7.5, -90.0F, -60.0F);
        bucket(326, 1, -26.5, 5.0, -12.5, 0.0F, 30.0F);
        // At the edge of the reach, and a hair inside the source block's edge.
        setBlock(-20, 4, -13, 9, 0);
        bucket(325, 1, -24.5, 5.0, -12.5, -90.0F, 19.68F);
        snapshot();

        // Levers, buttons and redstone torches (chunk (-2, 2)): placing them
        // on walls, floors and ceilings, switching them, buttons coming
        // out, a torch on a powered block going out and burning out, iron
        // and wooden doors on levers and a block of redstone, and switches
        // dropping with their block.
        seed(1111);
        fill(-26, 5, 40, -22, 7, 40, 1, 0);
        use(69, 0, -26, 6, 40, 3, 8, 8, 16, 0.0F);
        use(69, 0, -26, 4, 38, 1, 8, 16, 8, 0.0F);
        use(69, 0, -27, 4, 38, 1, 8, 16, 8, 90.0F);
        setBlock(-24, 8, 37, 1, 0);
        use(69, 0, -24, 8, 37, 0, 8, 0, 8, 0.0F);
        use(69, 0, -23, 8, 37, 0, 8, 0, 8, 0.0F);
        use(77, 0, -24, 6, 40, 3, 8, 8, 16, 0.0F);
        use(143, 0, -22, 6, 40, 3, 8, 8, 16, 0.0F);
        use(77, 0, -21, 4, 36, 1, 8, 16, 8, 0.0F);
        use(77, 0, -23, 7, 40, 1, 8, 16, 8, 0.0F);
        setBlock(-20, 5, 42, 1, 0);
        use(69, 0, -20, 5, 42, 4, 0, 8, 8, 0.0F);
        setBlock(-20, 7, 42, 1, 0);
        use(76, 0, -20, 7, 42, 5, 16, 8, 8, 0.0F);
        use(76, 0, -20, 5, 42, 1, 8, 16, 8, 0.0F);
        use(76, 0, -26, 7, 40, 2, 8, 8, 0, 0.0F);
        setBlock(-25, 6, 41, 0, 8);
        use(77, 0, -25, 6, 40, 3, 8, 8, 16, 0.0F);
        ticks(4);
        snapshot();
        setBlock(-20, 6, 38, 1, 0);
        use(330, 0, -21, 4, 38, 1, 8, 16, 8, 0.0F);
        use(69, 0, -20, 6, 38, 1, 8, 16, 8, 0.0F);
        activate(-20, 7, 38);
        activate(-21, 5, 42);
        ticks(4);
        snapshot();
        activate(-26, 6, 41);
        activate(-26, 6, 41);
        activate(-24, 6, 41);
        activate(-24, 6, 41);
        activate(-22, 6, 41);
        ticks(25);
        snapshot();
        ticks(10);
        for (int i = 0; i < 20; i++) { activate(-21, 5, 42); ticks(2); }
        snapshot();
        ticks(70);
        updateTick(-20, 6, 42, 1);
        ticks(4);
        snapshot();
        use(330, 0, -28, 4, 44, 1, 8, 16, 8, 0.0F);
        use(69, 0, -27, 4, 44, 1, 8, 16, 8, 0.0F);
        activate(-27, 5, 44);
        activate(-27, 5, 44);
        activate(-27, 5, 44);
        use(324, 0, -24, 4, 44, 1, 8, 16, 8, 0.0F);
        activate(-24, 5, 44);
        setBlock(-23, 5, 44, 152, 0);
        use(330, 0, -30, 4, 37, 1, 8, 16, 8, 0.0F);
        use(76, 0, -30, 4, 38, 1, 8, 16, 8, 0.0F);
        setBlock(-30, 5, 41, 1, 0);
        use(330, 0, -30, 4, 42, 1, 8, 16, 8, 0.0F);
        use(69, 0, -30, 5, 41, 2, 8, 8, 0, 0.0F);
        activate(-30, 5, 40);
        snapshot();
        harvest(-30, 5, 38);
        harvest(-30, 5, 40);
        harvest(-27, 5, 44);
        activate(-26, 6, 41);
        setBlock(-26, 6, 40, 0, 0);
        setBlock(-24, 8, 37, 0, 0);
        setBlock(-20, 5, 42, 0, 0);
        ticks(10);
        snapshot();

        // Redstone dust (chunks (0, 1) and (0, 2)): laid from a lever,
        // stepping up a block and back down, branching into an iron door,
        // fed by a torch, on glowstone and in place of a snow layer, into a
        // block with a torch on it; cut, its ground broken, switched on and
        // off.
        seed(2222);
        use(69, 0, 4, 4, 28, 1, 8, 16, 8, 0.0F);
        for (int x = 5; x <= 12; x++) use(331, 0, x, 4, 28, 1, 8, 16, 8, 0.0F);
        setBlock(13, 5, 28, 1, 0);
        use(331, 0, 13, 5, 28, 1, 8, 16, 8, 0.0F);
        use(331, 0, 14, 4, 28, 1, 8, 16, 8, 0.0F);
        use(76, 0, 13, 5, 28, 2, 8, 8, 0, 0.0F);
        use(331, 0, 11, 4, 29, 1, 8, 16, 8, 0.0F);
        use(331, 0, 11, 4, 30, 1, 8, 16, 8, 0.0F);
        use(330, 0, 11, 4, 31, 1, 8, 16, 8, 0.0F);
        use(331, 0, 5, 4, 29, 1, 8, 16, 8, 0.0F);
        use(331, 0, 5, 4, 30, 1, 8, 16, 8, 0.0F);
        use(324, 0, 5, 4, 31, 1, 8, 16, 8, 0.0F);
        use(331, 0, 8, 4, 29, 1, 8, 16, 8, 0.0F);
        use(331, 0, 8, 4, 30, 1, 8, 16, 8, 0.0F);
        use(330, 0, 8, 4, 31, 1, 8, 16, 8, 0.0F);
        use(76, 0, 4, 4, 33, 1, 8, 16, 8, 0.0F);
        for (int x = 5; x <= 8; x++) use(331, 0, x, 4, 33, 1, 8, 16, 8, 0.0F);
        setBlock(10, 4, 33, 89, 0);
        use(331, 0, 10, 4, 33, 1, 8, 16, 8, 0.0F);
        setBlock(11, 5, 33, 78, 0);
        use(331, 0, 11, 5, 33, 1, 8, 16, 8, 0.0F);
        use(331, 0, 12, 4, 33, 1, 8, 16, 8, 0.0F);
        setBlock(15, 5, 25, 1, 0);
        setBlock(16, 5, 25, 1, 0);
        use(331, 0, 15, 5, 25, 1, 8, 16, 8, 0.0F);
        use(69, 0, 16, 5, 25, 1, 8, 16, 8, 0.0F);
        use(76, 0, 15, 5, 25, 2, 8, 8, 0, 0.0F);
        activate(16, 6, 25);
        setBlock(9, 5, 35, 1, 0);
        use(331, 0, 9, 4, 33, 1, 8, 16, 8, 0.0F);
        use(331, 0, 9, 4, 34, 1, 8, 16, 8, 0.0F);
        use(76, 0, 9, 5, 35, 3, 8, 8, 16, 0.0F);
        ticks(4);
        snapshot();
        activate(4, 5, 28);
        ticks(4);
        snapshot();
        harvest(9, 5, 28);
        ticks(4);
        snapshot();
        use(331, 0, 9, 4, 28, 1, 8, 16, 8, 0.0F);
        setBlock(6, 4, 28, 0, 0);
        activate(4, 5, 28);
        ticks(4);
        harvest(4, 5, 33);
        ticks(4);
        snapshot();

        // The order a wire tells its neighbours in (its HashSet of
        // positions): open wooden doors two blocks from a single wire close
        // one by one as a lever switches it.
        for (int round = 0; round < 3; round++) {
            int cx = -24 + round * 4, cz = -25;
            use(331, 0, cx, 4, cz, 1, 8, 16, 8, 0.0F);
            use(69, 0, cx, 4, cz + 1, 1, 8, 16, 8, 0.0F);
            use(324, 0, cx - 2, 4, cz, 1, 8, 16, 8, 0.0F);
            use(324, 0, cx + 2, 4, cz, 1, 8, 16, 8, 0.0F);
            use(324, 0, cx, 4, cz - 2, 1, 8, 16, 8, 0.0F);
            for (int on = 0; on < 2; on++) {
                activate(cx - 2, 5, cz);
                activate(cx + 2, 5, cz);
                activate(cx, 5, cz - 2);
                activate(cx, 5, cz + 1);
            }
        }
        snapshot();

        // Repeaters (chunks (0, -1)): placed facing away from the player,
        // delays set by right clicks, a line from a lever through dust and
        // two repeaters to an iron door, repeaters locked from either side,
        // a lock and its repeater switching in the same tick, two levers
        // flipped in one tick (update priorities), a pulse shorter than the
        // delay, one placed onto a powered input, one on glass (not placed),
        // one losing its ground, and a powered one broken. A snapshot after
        // every tick.
        seed(3333);
        use(69, 0, 0, 4, -12, 1, 8, 16, 8, 0.0F);
        use(331, 0, 1, 4, -12, 1, 8, 16, 8, 0.0F);
        use(356, 0, 2, 4, -12, 1, 8, 16, 8, -90.0F);
        use(331, 0, 3, 4, -12, 1, 8, 16, 8, 0.0F);
        use(331, 0, 4, 4, -12, 1, 8, 16, 8, 0.0F);
        use(356, 0, 5, 4, -12, 1, 8, 16, 8, -90.0F);
        activate(5, 5, -12);
        activate(5, 5, -12);
        activate(5, 5, -12);
        use(330, 0, 6, 4, -12, 1, 8, 16, 8, -90.0F);
        use(69, 0, 0, 4, -9, 1, 8, 16, 8, 0.0F);
        use(331, 0, 1, 4, -9, 1, 8, 16, 8, 0.0F);
        use(356, 0, 2, 4, -9, 1, 8, 16, 8, -90.0F);
        use(331, 0, 3, 4, -9, 1, 8, 16, 8, 0.0F);
        use(356, 0, 2, 4, -8, 1, 8, 16, 8, 180.0F);
        use(331, 0, 2, 4, -7, 1, 8, 16, 8, 0.0F);
        use(69, 0, 2, 4, -6, 1, 8, 16, 8, 0.0F);
        use(331, 0, 1, 4, -8, 1, 8, 16, 8, 0.0F);
        use(331, 0, 1, 4, -7, 1, 8, 16, 8, 0.0F);
        use(69, 0, 0, 4, -7, 1, 8, 16, 8, 0.0F);
        use(356, 0, 6, 4, -8, 1, 8, 16, 8, 180.0F);
        use(331, 0, 6, 4, -7, 1, 8, 16, 8, 0.0F);
        use(69, 0, 6, 4, -6, 1, 8, 16, 8, 0.0F);
        use(356, 0, 7, 4, -8, 1, 8, 16, 8, 90.0F);
        use(331, 0, 8, 4, -8, 1, 8, 16, 8, 0.0F);
        use(69, 0, 9, 4, -8, 1, 8, 16, 8, 0.0F);
        use(69, 0, 10, 4, -14, 1, 8, 16, 8, 0.0F);
        use(356, 0, 11, 4, -14, 1, 8, 16, 8, -90.0F);
        use(330, 0, 12, 4, -14, 1, 8, 16, 8, -90.0F);
        use(69, 0, 10, 4, -11, 1, 8, 16, 8, 0.0F);
        use(356, 0, 11, 4, -11, 1, 8, 16, 8, -90.0F);
        use(330, 0, 12, 4, -11, 1, 8, 16, 8, -90.0F);
        setBlock(8, 4, -14, 20, 0);
        use(356, 0, 8, 4, -14, 1, 8, 16, 8, 0.0F);
        snapshot();
        activate(0, 5, -12);
        for (int i = 0; i < 16; i++) { ticks(1); snapshot(); }
        activate(0, 5, -12);
        for (int i = 0; i < 16; i++) { ticks(1); snapshot(); }
        activate(0, 5, -12);
        activate(0, 5, -12);
        for (int i = 0; i < 12; i++) { ticks(1); snapshot(); }
        activate(2, 5, -6);
        for (int i = 0; i < 6; i++) { ticks(1); snapshot(); }
        activate(0, 5, -9);
        for (int i = 0; i < 6; i++) { ticks(1); snapshot(); }
        activate(2, 5, -6);
        for (int i = 0; i < 6; i++) { ticks(1); snapshot(); }
        activate(0, 5, -9);
        for (int i = 0; i < 6; i++) { ticks(1); snapshot(); }
        activate(0, 5, -7);
        for (int i = 0; i < 6; i++) { ticks(1); snapshot(); }
        activate(9, 5, -8);
        for (int i = 0; i < 6; i++) { ticks(1); snapshot(); }
        activate(6, 5, -6);
        for (int i = 0; i < 6; i++) { ticks(1); snapshot(); }
        activate(10, 5, -14);
        for (int i = 0; i < 6; i++) { ticks(1); snapshot(); }
        activate(10, 5, -11);
        activate(10, 5, -14);
        for (int i = 0; i < 6; i++) { ticks(1); snapshot(); }
        activate(10, 5, -16);
        use(69, 0, 0, 4, -15, 1, 8, 16, 8, 0.0F);
        activate(0, 5, -15);
        use(356, 0, 1, 4, -15, 1, 8, 16, 8, -90.0F);
        for (int i = 0; i < 4; i++) { ticks(1); snapshot(); }
        activate(0, 5, -12);
        ticks(16);
        harvest(5, 5, -12);
        ticks(6);
        setBlock(2, 4, -12, 0, 0);
        ticks(6);
        snapshot();

        // Trap doors and fence gates (chunk (-1, 0)): trap doors on the four
        // faces of a wall (low and high), on a slab, stairs and glowstone,
        // not on glass; opened by hand and by a lever; dropping when their
        // block goes (also next to a powered lever). Fence gates facing the
        // player, opening away from the player who opens them, not on a
        // snow layer, opened and closed by a lever.
        seed(4444);
        fill(-14, 5, 4, -8, 6, 4, 1, 0);
        use(96, 0, -14, 5, 4, 3, 8, 4, 16, 0.0F);
        use(96, 0, -13, 5, 4, 3, 8, 12, 16, 0.0F);
        use(96, 0, -11, 5, 4, 2, 8, 8, 0, 0.0F);
        use(96, 0, -8, 5, 4, 5, 16, 8, 8, 0.0F);
        use(96, 0, -14, 6, 4, 4, 0, 8, 8, 0.0F);
        use(96, 0, -11, 6, 4, 1, 8, 16, 8, 0.0F);
        setBlock(-10, 5, 8, 20, 0);
        use(96, 0, -10, 5, 8, 3, 8, 8, 16, 0.0F);
        setBlock(-8, 5, 8, 44, 0);
        use(96, 0, -8, 5, 8, 3, 8, 4, 16, 0.0F);
        setBlock(-6, 5, 8, 53, 0);
        use(96, 0, -6, 5, 8, 3, 8, 4, 16, 0.0F);
        setBlock(-12, 5, 8, 89, 0);
        use(96, 0, -12, 5, 8, 3, 8, 4, 16, 0.0F);
        use(69, 0, -12, 5, 4, 3, 8, 8, 16, 0.0F);
        activate(-14, 5, 5);
        activate(-14, 5, 5);
        activate(-14, 5, 5);
        activate(-12, 5, 5);
        snapshot();
        activate(-12, 5, 5);
        activate(-12, 5, 5);
        setBlock(-13, 5, 4, 0, 0);
        setBlock(-8, 5, 4, 0, 0);
        snapshot();
        use(107, 0, -10, 4, 1, 1, 8, 16, 8, 0.0F);
        use(107, 0, -8, 4, 1, 1, 8, 16, 8, 90.0F);
        setBlock(-6, 5, 1, 78, 0);
        use(107, 0, -6, 5, 1, 1, 8, 16, 8, 0.0F);
        use(107, 0, -12, 4, 2, 1, 8, 16, 8, 50.0F);
        setBlock(-4, 5, 2, 50, 5);
        use(107, 0, -4, 5, 2, 1, 8, 16, 8, 0.0F);
        use(280, 0, -12, 4, 1, 1, 8, 16, 8, 130.0F);
        activate(-12, 5, 2);
        use(280, 0, -12, 4, 1, 1, 8, 16, 8, 180.0F);
        activate(-10, 5, 1);
        activate(-10, 5, 1);
        use(280, 0, -12, 4, 1, 1, 8, 16, 8, 0.0F);
        activate(-10, 5, 1);
        use(280, 0, -12, 4, 1, 1, 8, 16, 8, 270.0F);
        activate(-8, 5, 1);
        use(69, 0, -8, 4, 2, 1, 8, 16, 8, 0.0F);
        activate(-8, 5, 2);
        activate(-8, 5, 2);
        activate(-8, 5, 2);
        snapshot();

        // Pressure plates (on a platform at y 40 over chunk (0, 0), the only
        // place entities are updated in this 5x5 world): wooden, stone,
        // gold and iron plates under resting items (the stone one ignores
        // them), a door beside the wooden plate, items merging on a gold
        // plate, items despawning (the plates come back up), a plate on a
        // fence and one on glass (not placed), a plate losing its fence.
        seed(5555);
        fill(1, 40, 1, 12, 40, 12, 1, 0);
        use(72, 0, 2, 40, 2, 1, 8, 16, 8, 0.0F);
        use(330, 0, 3, 40, 2, 1, 8, 16, 8, 0.0F);
        use(70, 0, 5, 40, 2, 1, 8, 16, 8, 0.0F);
        use(330, 0, 6, 40, 2, 1, 8, 16, 8, 0.0F);
        use(147, 0, 8, 40, 2, 1, 8, 16, 8, 0.0F);
        use(148, 0, 10, 40, 2, 1, 8, 16, 8, 0.0F);
        setBlock(11, 41, 5, 85, 0);
        use(72, 0, 11, 41, 5, 1, 8, 16, 8, 0.0F);
        setBlock(11, 41, 8, 20, 0);
        use(72, 0, 11, 41, 8, 1, 8, 16, 8, 0.0F);
        use(147, 0, 3, 40, 7, 1, 8, 16, 8, 0.0F);
        spawnItem(2 * 16 + 8, 41 * 16 + 4, 2 * 16 + 8, 1, 1, 5960);
        spawnItem(5 * 16 + 8, 41 * 16 + 4, 2 * 16 + 8, 1, 1, 0);
        spawnItem(8 * 16 + 5, 41 * 16 + 4, 2 * 16 + 5, 4, 1, 0);
        spawnItem(8 * 16 + 11, 41 * 16 + 4, 2 * 16 + 11, 4, 1, 0);
        spawnItem(8 * 16 + 8, 41 * 16 + 4, 2 * 16 + 8, 3, 1, 5980);
        spawnItem(10 * 16 + 8, 41 * 16 + 4, 2 * 16 + 8, 1, 2, 0);
        spawnItem(11 * 16 + 8, 42 * 16 + 4, 5 * 16 + 8, 12, 1, 0);
        spawnItem(3 * 16 + 4, 41 * 16 + 4, 7 * 16 + 4, 2, 1, 0);
        spawnItem(3 * 16 + 12, 41 * 16 + 4, 7 * 16 + 12, 2, 1, 0);
        for (int i = 0; i < 80; i++) { ticks(1); snapshot(); }
        setBlock(11, 41, 5, 0, 0);
        for (int i = 0; i < 4; i++) { ticks(1); snapshot(); }
        fill(1, 40, 1, 12, 42, 12, 0, 0);
        ticks(2);

        // Pistons (on a platform at y 50 over chunk (0, 0)): a piston pushing
        // two blocks and an item and retracting, a sticky piston pulling its
        // block back, thirteen blocks (too many), a torch in the way
        // (destroyed), a piston placed facing down from below it pushing
        // the platform, one powered only from beside the block above it
        // (moving on a later neighbour change), and a head broken by a
        // player. A snapshot every tick while they move.
        seed(6666);
        fill(1, 50, 1, 14, 50, 14, 1, 0);
        stand(0, 51 * 16, 200 * 16);
        use(33, 0, 2, 50, 2, 1, 8, 16, 8, 90.0F);
        use(1, 0, 3, 50, 2, 1, 8, 16, 8, 90.0F);
        use(1, 0, 4, 50, 2, 1, 8, 16, 8, 90.0F);
        use(69, 0, 2, 50, 1, 1, 8, 16, 8, 0.0F);
        use(29, 0, 2, 50, 5, 1, 8, 16, 8, 90.0F);
        use(1, 0, 3, 50, 5, 1, 8, 16, 8, 90.0F);
        use(69, 0, 2, 50, 4, 1, 8, 16, 8, 0.0F);
        use(33, 0, 1, 50, 8, 1, 8, 16, 8, 90.0F);
        fill(2, 51, 8, 14, 51, 8, 4, 0);
        use(69, 0, 1, 50, 7, 1, 8, 16, 8, 0.0F);
        use(33, 0, 2, 50, 11, 1, 8, 16, 8, 90.0F);
        use(50, 0, 3, 50, 11, 1, 8, 16, 8, 0.0F);
        use(69, 0, 2, 50, 10, 1, 8, 16, 8, 0.0F);
        stand(12 * 16 + 8, 47 * 16, 12 * 16 + 8);
        use(33, 0, 12, 50, 12, 1, 8, 16, 8, 0.0F);
        stand(0, 51 * 16, 200 * 16);
        use(69, 0, 13, 50, 12, 1, 8, 16, 8, 0.0F);
        use(33, 0, 6, 50, 12, 1, 8, 16, 8, 90.0F);
        setBlock(8, 52, 12, 1, 0);
        use(69, 0, 8, 52, 12, 4, 0, 8, 8, 0.0F);
        spawnItem(5 * 16 + 8, 51 * 16 + 4, 2 * 16 + 8, 4, 1, 0);
        use(33, 0, 9, 50, 3, 1, 8, 16, 8, 90.0F);
        setBlock(10, 51, 3, 49, 0);
        use(69, 0, 9, 50, 4, 1, 8, 16, 8, 0.0F);
        ticks(2);
        snapshot();
        activate(2, 51, 1);
        activate(2, 51, 4);
        activate(1, 51, 7);
        activate(2, 51, 10);
        activate(13, 51, 12);
        activate(7, 52, 12);
        activate(9, 51, 4);
        for (int i = 0; i < 6; i++) { ticks(1); snapshot(); }
        setBlock(6, 51, 13, 1, 0);
        for (int i = 0; i < 6; i++) { ticks(1); snapshot(); }
        checkItems();
        activate(2, 51, 1);
        activate(2, 51, 4);
        for (int i = 0; i < 6; i++) { ticks(1); snapshot(); }
        harvest(13, 51, 12);
        harvest(7, 51, 12);
        for (int i = 0; i < 4; i++) { ticks(1); snapshot(); }
        fill(1, 49, 1, 14, 53, 14, 0, 0);
        ticks(4);

        // Survival digging on a stone floor over chunk (0, 0): the break
        // speed of blocks by hand, with tools (efficiency, the wrong tier),
        // in the air and with the eyes in water (aqua affinity); then
        // harvests: no drop without the right tool, tool wear and a tool
        // breaking, unbreaking, fortune, silk touch, shears, snow layers and
        // the water ice leaves.
        fill(1, 49, 1, 14, 49, 14, 1, 0);
        fill(2, 50, 2, 2, 50, 2, 3, 0);
        fill(4, 50, 2, 4, 50, 2, 1, 0);
        fill(6, 50, 2, 6, 50, 2, 4, 0);
        fill(8, 50, 2, 8, 50, 2, 49, 0);
        fill(10, 50, 2, 10, 50, 2, 17, 1);
        fill(12, 50, 2, 12, 50, 2, 30, 0);
        fill(14, 50, 2, 14, 50, 2, 35, 3);
        fill(2, 50, 4, 2, 50, 4, 2, 0);
        fill(4, 50, 4, 4, 50, 4, 13, 0);
        fill(6, 50, 4, 6, 50, 4, 78, 2);
        fill(8, 50, 4, 8, 50, 4, 79, 0);
        fill(10, 50, 4, 10, 50, 4, 7, 0);
        fill(12, 50, 4, 12, 50, 4, 18, 0);
        fill(14, 50, 4, 14, 50, 4, 20, 0);
        fill(2, 50, 6, 14, 50, 6, 2, 0);
        fill(4, 50, 6, 4, 50, 6, 3, 0);
        fill(2, 51, 6, 2, 51, 6, 31, 1);
        fill(4, 51, 6, 4, 51, 6, 32, 0);
        fill(6, 51, 6, 6, 51, 6, 31, 2);
        fill(8, 51, 7, 8, 51, 7, 1, 0);
        fill(8, 51, 6, 8, 51, 6, 106, 1);
        fill(2, 50, 8, 14, 50, 8, 4, 0);
        fill(2, 50, 12, 2, 50, 12, 15, 0);
        fill(4, 50, 12, 4, 50, 12, 56, 0);
        fill(6, 50, 12, 6, 50, 12, 73, 0);
        fill(8, 50, 12, 8, 50, 12, 87, 0);
        fill(1, 51, 10, 1, 51, 10, 9, 0);
        fill(4, 50, 10, 14, 50, 10, 4, 0);
        fill(10, 50, 12, 10, 50, 12, 13, 0);
        fill(12, 50, 12, 12, 50, 12, 13, 0);
        fill(14, 50, 12, 14, 50, 12, 13, 0);
        fill(10, 50, 14, 10, 50, 14, 18, 1);
        // Blocks whose only behaviour is what they drop.
        int[][] plain = {
            {2, 14, 1, 0}, {4, 14, 3, 2}, {6, 14, 5, 3}, {8, 14, 35, 5},
            {2, 1, 24, 1}, {4, 1, 98, 2}, {6, 1, 139, 1}, {8, 1, 20, 0}, {10, 1, 95, 4}, {12, 1, 174, 0}, {14, 1, 49, 0},
            {2, 3, 82, 0}, {4, 3, 47, 0}, {6, 3, 89, 0}, {8, 3, 89, 0}, {10, 3, 30, 0}, {12, 3, 99, 14}, {14, 3, 100, 5},
        };
        for (int[] b : plain) fill(b[0], 50, b[1], b[0], 50, b[1], b[2], b[3]);
        for (int x = 2; x <= 14; x += 2) {
            fill(x, 50, 11, x, 50, 11, 99, 14);
            fill(x, 50, 13, x, 50, 13, 100, 14);
        }
        int[][] targets = {
            {2, 50, 2}, {4, 50, 2}, {6, 50, 2}, {8, 50, 2}, {10, 50, 2}, {12, 50, 2}, {14, 50, 2},
            {2, 50, 4}, {4, 50, 4}, {6, 50, 4}, {8, 50, 4}, {10, 50, 4}, {12, 50, 4}, {14, 50, 4},
            {2, 51, 6}, {4, 51, 6}, {8, 51, 6}, {2, 50, 12}, {4, 50, 12}, {6, 50, 12}, {8, 50, 12},
            {1, 51, 10},
        };
        // (item, damage, enchantment, level): hand, pickaxes, axes,
        // shovels, swords, shears, a hoe, a stick.
        int[][] tools = {
            {0, 0, 0, 0}, {270, 0, 0, 0}, {274, 0, 32, 3}, {257, 0, 0, 0}, {278, 0, 32, 5}, {285, 0, 0, 0},
            {271, 0, 0, 0}, {279, 0, 32, 1}, {269, 0, 0, 0}, {277, 0, 0, 0}, {268, 0, 0, 0}, {276, 0, 32, 2},
            {359, 0, 0, 0}, {359, 0, 32, 4}, {290, 0, 0, 0}, {280, 0, 32, 3},
        };
        minerAt(8 * 16, 50 * 16, 9 * 16, true);
        for (int[] t : tools) {
            hold(t[0], t[1], t[2], t[3], 0, 0, 0, 0);
            for (int[] p : targets) digSpeed(p[0], p[1], p[2]);
        }
        hold(278, 0, 0, 0, 0, 0, 0, 0);
        minerAt(8 * 16, 50 * 16 + 4, 9 * 16, false);
        for (int[] p : targets) digSpeed(p[0], p[1], p[2]);
        // Eyes in the water at (1, 51, 10), without and with aqua affinity.
        minerAt(24, 50 * 16, 10 * 16 + 8, true);
        digSpeed(2, 50, 12);
        digSpeed(4, 50, 2);
        hold(278, 0, 0, 0, 0, 0, 1, 0);
        digSpeed(2, 50, 12);
        digSpeed(4, 50, 2);
        hold(0, 0, 0, 0, 0, 0, 0, 0);
        digSpeed(4, 50, 2);
        // Eyes just above the water surface.
        minerAt(24, 50 * 16 + 6, 10 * 16 + 8, true);
        digSpeed(4, 50, 2);
        minerAt(24, 50 * 16 + 8, 10 * 16 + 8, true);
        digSpeed(4, 50, 2);

        minerAt(8 * 16, 50 * 16, 9 * 16, true);
        hold(0, 0, 0, 0, 0, 0, 0, 0);
        playerHarvest(6, 50, 2);
        playerHarvest(2, 50, 4);
        playerHarvest(6, 51, 6);
        playerHarvest(12, 50, 4);
        hold(270, 59, 0, 0, 0, 0, 0, 0);
        playerHarvest(2, 50, 8);
        hold(278, 0, 34, 1, 0, 0, 0, 3);
        for (int x = 4; x <= 12; x += 2) playerHarvest(x, 50, 8);
        hold(277, 0, 35, 3, 0, 0, 0, 0);
        playerHarvest(4, 50, 4);
        playerHarvest(6, 50, 4);
        hold(278, 0, 33, 1, 0, 0, 0, 0);
        playerHarvest(14, 50, 4);
        playerHarvest(12, 50, 6);
        playerHarvest(10, 50, 2);
        hold(359, 0, 0, 0, 0, 0, 0, 0);
        playerHarvest(2, 51, 6);
        playerHarvest(4, 51, 6);
        playerHarvest(8, 51, 6);
        hold(271, 0, 35, 2, 0, 0, 0, 0);
        playerHarvest(6, 50, 6);
        hold(278, 0, 34, 3, 0, 0, 0, 11);
        for (int x = 4; x <= 12; x++) playerHarvest(x, 50, 10);
        hold(276, 0, 0, 0, 0, 0, 0, 0);
        playerHarvest(14, 50, 10);
        hold(277, 0, 35, 3, 0, 0, 0, 0);
        playerHarvest(10, 50, 12);
        playerHarvest(12, 50, 12);
        playerHarvest(14, 50, 12);
        hold(359, 0, 0, 0, 0, 0, 0, 0);
        playerHarvest(10, 50, 14);
        hold(278, 0, 0, 0, 0, 0, 0, 0);
        for (int[] b : new int[][] {{2, 14}, {2, 1}, {4, 1}, {6, 1}, {8, 1}, {10, 1}, {12, 1}, {14, 1}, {6, 3}}) playerHarvest(b[0], 50, b[1]);
        hold(278, 0, 35, 3, 0, 0, 0, 0);
        playerHarvest(8, 50, 3);
        hold(277, 0, 0, 0, 0, 0, 0, 0);
        playerHarvest(4, 50, 14);
        playerHarvest(2, 50, 3);
        hold(279, 0, 0, 0, 0, 0, 0, 0);
        playerHarvest(6, 50, 14);
        playerHarvest(4, 50, 3);
        hold(276, 0, 0, 0, 0, 0, 0, 0);
        playerHarvest(10, 50, 3);
        hold(0, 0, 0, 0, 0, 0, 0, 0);
        for (int[] b : new int[][] {{8, 14}, {12, 3}, {14, 3}}) playerHarvest(b[0], 50, b[1]);
        for (int x = 2; x <= 14; x += 2) {
            playerHarvest(x, 50, 11);
            playerHarvest(x, 50, 13);
        }
        snapshot();
        // Ores: their drops and experience orbs, with fortune, silk touch
        // and a pickaxe too weak for diamonds.
        fill(1, 50, 1, 14, 53, 14, 0, 0);
        int[] ores = {16, 56, 21, 129, 153, 15, 14};
        for (int i = 0; i < ores.length; i++) {
            fill(2 + 2 * i, 50, 2, 2 + 2 * i, 50, 2, ores[i], 0);
            fill(2 + 2 * i, 50, 4, 2 + 2 * i, 50, 4, ores[i], 0);
            fill(2 + 2 * i, 50, 6, 2 + 2 * i, 50, 6, ores[i], 0);
        }
        hold(278, 0, 0, 0, 0, 0, 0, 0);
        for (int i = 0; i < ores.length; i++) playerHarvest(2 + 2 * i, 50, 2);
        hold(278, 0, 35, 3, 0, 0, 0, 0);
        for (int i = 0; i < ores.length; i++) playerHarvest(2 + 2 * i, 50, 4);
        hold(278, 0, 33, 1, 0, 0, 0, 0);
        playerHarvest(2, 50, 6);
        playerHarvest(4, 50, 6);
        hold(270, 0, 0, 0, 0, 0, 0, 0);
        playerHarvest(6, 50, 6);
        playerHarvest(8, 50, 6);
        snapshot();
        // Health: armour (with protection, fire protection and feather
        // falling), absorption, hurt resistance, sources that bypass armour,
        // creative-only sources, armour breaking; then food: hunger from
        // exhaustion, regeneration, starvation by difficulty.
        armor(0, 313, 0, 2, 4);
        armor(1, 312, 0, 0, 3);
        armor(2, 303, 0, -1, 0);
        armor(3, 298, 54, 1, 2);
        health(20.0F, 4.0F, 20, 5.0F, 0.0F, 0, 5);
        hurt(9, 3.0F);
        hurt(6, 6.0F);
        hurt(6, 2.0F);
        hurt(6, 8.0F);
        resist(9);
        hurt(2, 4.0F);
        resist(20);
        hurt(7, 6.0F);
        resist(20);
        hurt(0, 3.0F);
        resist(20);
        hurt(4, 2.0F);
        resist(20);
        hurt(5, 1.0F);
        resist(20);
        hurt(8, 4.0F);
        resist(20);
        hurt(6, 0.0F);
        hurt(6, 12.0F);
        resist(12);
        hurt(6, 1.0F);
        for (int s = 0; s < 4; s++) armor(s, 0, 0, -1, 0);
        health(15.0F, 0.0F, 20, 2.0F, 3.5F, 70, 9);
        foodTicks(1);
        hurt(9, 0.5F);
        foodTicks(9);
        foodTicks(80);
        foodTicks(200);
        health(12.0F, 0.0F, 17, 0.0F, 39.0F, 0, 9);
        foodTicks(10);
        health(12.0F, 0.0F, 17, 0.0F, 0.0F, 0, 9);
        foodTicks(5);
        for (int d = 0; d < 4; d++) {
            difficulty(d);
            health(12.0F, 0.0F, 0, 0.0F, 4.5F, 79, 9);
            foodTicks(1);
            health(12.0F, 0.0F, 10, 0.0F, 4.5F, 0, 9);
            foodTicks(1);
            health(1.5F, 0.0F, 0, 0.0F, 0.0F, 79, 9);
            foodTicks(1);
            health(10.5F, 0.0F, 0, 0.0F, 0.0F, 79, 9);
            foodTicks(1);
        }
        difficulty(2);

        // Ice by hand on its own: water is left on the stone below.
        fill(1, 50, 1, 14, 53, 14, 0, 0);
        fill(8, 50, 8, 8, 50, 8, 79, 0);
        hold(0, 0, 0, 0, 0, 0, 0, 0);
        playerHarvest(8, 50, 8);
        snapshot();
        for (int i = 0; i < 3; i++) { ticks(5); snapshot(); }
        fill(1, 49, 1, 14, 53, 14, 0, 0);
        ticks(4);

        // Random ticks (WorldServer.func_147456_g) around a player in
        // chunk (0, 0): the active chunks in HashSet order, the light check,
        // cave ambience, water freezing in a cold biome, and the random
        // ticks of the ported blocks (the plants above among them).
        seed(2024);
        seedWorld(123456789, 0);
        biome(0, 0, 12);
        randomTicks(8, 6, 8, 600);
        snapshot();
        seedWorld(-987654321, 3);
        randomTicks(8, 30, 8, 600);
        ticks(20);
        snapshot();

        for (int cx = -1; cx <= 1; cx++) for (int cz = -1; cz <= 1; cz++) setPopulated(cx, cz);
        for (int cx = -1; cx <= 1; cx++) for (int cz = -1; cz <= 1; cz++) tick(cx, cz);
        snapshot();

        // Chests: single & double chest placement, facings, 3rd-chest refusal,
        // lid block events & sounds, trapped chest power, and breakBlock drops.
        fill(1, 50, 1, 14, 58, 14, 0, 0);
        fill(1, 49, 1, 14, 49, 14, 1, 0); // stone floor
        // Single chests in all 4 facings (yaws 0, 90, 180, 270)
        use(54, 0, 2, 49, 2, 1, 8, 16, 8, 0.0f);
        use(54, 0, 4, 49, 2, 1, 8, 16, 8, 90.0f);
        use(54, 0, 6, 49, 2, 1, 8, 16, 8, 180.0f);
        use(54, 0, 8, 49, 2, 1, 8, 16, 8, 270.0f);
        // initMetadata next to an opaque stone wall and in open space
        fill(11, 50, 2, 11, 50, 2, 1, 0);
        setBlock(11, 50, 3, 54, 0);
        setBlock(13, 50, 3, 54, 0);
        // Double chest X-aligned (facing 2) and refuse 3rd chest in a row + L-shape
        use(54, 0, 3, 49, 5, 1, 8, 16, 8, 0.0f);
        use(54, 0, 4, 49, 5, 1, 8, 16, 8, 0.0f);
        use(54, 0, 5, 49, 5, 1, 8, 16, 8, 0.0f); // refused (3rd in row)
        use(54, 0, 3, 49, 6, 1, 8, 16, 8, 0.0f); // refused (adjacent to double chest)
        // Double chest Z-aligned (facing 5) and refuse 3rd chest
        use(54, 0, 7, 49, 5, 1, 8, 16, 8, 90.0f);
        use(54, 0, 7, 49, 6, 1, 8, 16, 8, 90.0f);
        use(54, 0, 7, 49, 7, 1, 8, 16, 8, 90.0f); // refused
        // Corner between two single chests (count == 2, neither is double yet)
        use(54, 0, 11, 49, 5, 1, 8, 16, 8, 0.0f);
        use(54, 0, 12, 49, 6, 1, 8, 16, 8, 0.0f);
        use(54, 0, 11, 49, 6, 1, 8, 16, 8, 0.0f); // refused (count > 1)
        snapshot();

        // Lid block events and open/close sounds
        seed(123456L);
        chestOpen(2, 50, 2);
        ticks(12);
        chestOpen(2, 50, 2);
        ticks(2);
        chestClose(2, 50, 2);
        ticks(2);
        chestClose(2, 50, 2);
        ticks(12);
        // Double chests: only the -x / -z half plays the sounds (from the
        // middle of the pair); opening the other half alone stays silent.
        for (int[] c : new int[][] {{4, 50, 5}, {3, 50, 5}, {7, 50, 6}, {7, 50, 5}}) {
            chestOpen(c[0], c[1], c[2]);
            ticks(12);
            chestClose(c[0], c[1], c[2]);
            ticks(12);
        }

        // Trapped chest weak/strong power (dust beside it and below a stone block)
        use(146, 0, 10, 49, 10, 1, 8, 16, 8, 0.0f);
        use(331, 0, 11, 49, 10, 1, 8, 16, 8, 0.0f); // redstone dust beside
        fill(10, 48, 10, 10, 48, 10, 0, 0);
        fill(10, 47, 10, 10, 47, 10, 1, 0);
        use(331, 0, 10, 47, 10, 1, 8, 16, 8, 0.0f); // redstone dust below stone (strong power down)
        chestOpen(10, 50, 10);
        ticks(2);
        snapshot();
        chestOpen(10, 50, 10);
        ticks(2);
        snapshot();
        chestClose(10, 50, 10);
        chestClose(10, 50, 10);
        ticks(2);
        snapshot();

        // Breaking a chest with contents: random stack splitting, position, motion
        chestPut(2, 50, 2, 0, 4, 64, 0);   // 64 cobblestone
        chestPut(2, 50, 2, 5, 5, 15, 2);   // 15 birch planks
        chestPut(2, 50, 2, 26, 267, 1, 10); // damaged iron sword
        seedChest(987654321);
        harvest(2, 50, 2);
        snapshot();

        // Vanilla-written TileEntityChest NBT round-trip vector
        TileEntityChest nbtChest = new TileEntityChest(0);
        nbtChest.xCoord = 12; nbtChest.yCoord = 64; nbtChest.zCoord = -5;
        nbtChest.setCustomName("Vault");
        nbtChest.setInventorySlotContents(0, new ItemStack(Item.getItemById(4), 64, 0));
        nbtChest.setInventorySlotContents(13, new ItemStack(Item.getItemById(264), 3, 0));
        nbtChest.setInventorySlotContents(26, new ItemStack(Item.getItemById(267), 1, 15));
        NBTTagCompound tag = new NBTTagCompound();
        nbtChest.writeToNBT(tag);
        ByteArrayOutputStream nbtBytes = new ByteArrayOutputStream();
        CompressedStreamTools.write(tag, new DataOutputStream(nbtBytes));
        StringBuilder hex = new StringBuilder();
        for (byte b : nbtBytes.toByteArray()) hex.append(String.format("%02x", b & 0xff));
        chestNbtHex = hex.toString();

        // Furnaces: placement facings, default facing next to walls, smelting ores & food,
        // fuel running out, lava bucket leaving empty bucket, lit/unlit switching, breaking.
        fill(1, 61, 1, 14, 65, 14, 0, 0);
        fill(1, 60, 1, 14, 60, 14, 1, 0);
        use(61, 0, 2, 60, 2, 1, 8, 16, 8, 0.0f);
        use(61, 0, 4, 60, 2, 1, 8, 16, 8, 90.0f);
        use(61, 0, 6, 60, 2, 1, 8, 16, 8, 180.0f);
        use(61, 0, 8, 60, 2, 1, 8, 16, 8, 270.0f);
        // Default facing (func_149930_e) next to a stone wall and in open space
        fill(11, 61, 2, 11, 61, 2, 1, 0);
        setBlock(11, 61, 3, 61, 0);
        setBlock(13, 61, 3, 61, 0);
        snapshot();

        // Smelt 2 iron_ore with 1 plank (300 ticks burn): lights on tick 1, smelts 1 at tick 200,
        // runs out of fuel at tick 300 and switches back to unlit furnace.
        seed(777777L);
        furnacePut(2, 61, 2, 0, 15, 2, 0);
        furnacePut(2, 61, 2, 1, 5, 1, 0);
        ticks(1);
        snapshot();
        ticks(199);
        snapshot();
        ticks(101);
        snapshot();

        // Smelt 1 porkchop (319) with 1 lava_bucket (327 -> leaves empty bucket 325 in slot 1)
        furnacePut(4, 61, 2, 0, 319, 1, 0);
        furnacePut(4, 61, 2, 1, 327, 1, 0);
        ticks(1);
        snapshot();
        ticks(199);
        snapshot();

        // Smelt 1 iron_ore at (6,61,2) for 199 ticks (not smelted yet at tick 199)
        furnacePut(6, 61, 2, 0, 15, 1, 0);
        furnacePut(6, 61, 2, 1, 5, 1, 0);
        ticks(199);
        seedFurnace(222222);
        harvest(6, 61, 2);

        // Break both furnaces with contents, then harvest an empty lit_furnace with a pickaxe (drops 61)
        seedFurnace(1234567);
        harvest(2, 61, 2);
        seedFurnace(7654321);
        harvest(4, 61, 2);
        setBlock(10, 61, 3, 62, 0);
        seed(7654321);
        hold(257, 0, 0, 0, 0, 0, 0, 7654321);
        playerHarvest(10, 61, 3);
        snapshot();

        // Vanilla-written TileEntityFurnace NBT round-trip vector
        TileEntityFurnace nbtFurnace = new TileEntityFurnace();
        nbtFurnace.xCoord = 5; nbtFurnace.yCoord = 65; nbtFurnace.zCoord = -3;
        nbtFurnace.setCustomInventoryName("Forge");
        nbtFurnace.furnaceBurnTime = 1200;
        nbtFurnace.furnaceCookTime = 75;
        nbtFurnace.setInventorySlotContents(0, new ItemStack(Item.getItemById(15), 12, 0));
        nbtFurnace.setInventorySlotContents(1, new ItemStack(Item.getItemById(263), 4, 0));
        nbtFurnace.setInventorySlotContents(2, new ItemStack(Item.getItemById(265), 3, 0));
        NBTTagCompound ftag = new NBTTagCompound();
        nbtFurnace.writeToNBT(ftag);
        ByteArrayOutputStream fnbtBytes = new ByteArrayOutputStream();
        CompressedStreamTools.write(ftag, new DataOutputStream(fnbtBytes));
        StringBuilder fhex = new StringBuilder();
        for (byte b : fnbtBytes.toByteArray()) fhex.append(String.format("%02x", b & 0xff));
        furnaceNbtHex = fhex.toString();

        // Environment damage (fire, lava, inWall, drowning + respiration, cactus) and PvP.
        world.getGameRules().setOrCreateGameRule("keepInventory", "true");
        fill(1, 49, 1, 14, 56, 14, 0, 0);
        fill(1, 49, 1, 14, 49, 14, 1, 0);
        for (int s = 0; s < 4; s++) armor(s, 0, 0, -1, 0);
        // Fire block at (4, 50, 4): 25 ticks -> inFire 1, then fire reaches 0 -> setFire(8) -> 160 ticks, onFire at 160, 140.
        setBlock(4, 50, 4, 51, 0);
        minerAt(4 * 16 + 8, 50 * 16, 4 * 16 + 8, true);
        health(20.0F, 0.0F, 20, 5.0F, 0.0F, 0, 11);
        envReset(-20, 300, 0.0F, 11);
        envTicks(1);
        envTicks(19);
        envTicks(1);
        envTicks(21);
        // Fire Protection IV reduces setFire(8) from 160 to 64.
        armor(2, 311, 0, 1, 4);
        minerAt(4 * 16 + 8, 50 * 16, 4 * 16 + 8, true);
        envReset(-1, 300, 0.0F, 11);
        envTicks(1);
        armor(2, 0, 0, -1, 0);
        // Water at (6, 50, 4) extinguishes fire.
        setBlock(6, 50, 4, 9, 0);
        minerAt(6 * 16 + 8, 50 * 16, 4 * 16 + 8, true);
        envTicks(1);
        // Lava at (8, 50, 4): lava 4, 15s fire (300), fallDistance *= 0.5.
        setBlock(8, 50, 4, 11, 0);
        minerAt(8 * 16 + 8, 50 * 16, 4 * 16 + 8, false);
        health(20.0F, 0.0F, 20, 5.0F, 0.0F, 0, 12);
        envReset(-20, 300, 6.0F, 12);
        envTicks(1);
        // InWall: stone at (10, 51, 4).
        setBlock(10, 51, 4, 1, 0);
        minerAt(10 * 16 + 8, 50 * 16, 4 * 16 + 8, true);
        health(20.0F, 0.0F, 20, 5.0F, 0.0F, 0, 13);
        envReset(-20, 300, 0.0F, 13);
        envTicks(1);
        // Drowning: 2-high water at (6, 50..51, 6), 320 ticks -> air -20 -> 0 + drown 2, then Respiration III.
        setBlock(6, 50, 6, 9, 0);
        setBlock(6, 51, 6, 9, 0);
        minerAt(6 * 16 + 8, 50 * 16, 6 * 16 + 8, true);
        health(20.0F, 0.0F, 20, 5.0F, 0.0F, 0, 14);
        envReset(-20, 300, 0.0F, 14);
        envTicks(320);
        envTicks(1);
        armor(3, 310, 0, 5, 3);
        envReset(-20, 300, 0.0F, 15);
        envTicks(40);
        armor(3, 0, 0, -1, 0);
        // Air refills out of water.
        minerAt(2 * 16 + 8, 50 * 16, 2 * 16 + 8, true);
        envTicks(1);
        // Cactus at (12, 50, 4).
        setBlock(12, 49, 4, 12, 0);
        setBlock(12, 50, 4, 81, 0);
        minerAt(12 * 16 + 8, 50 * 16, 4 * 16 + 8, true);
        health(20.0F, 0.0F, 20, 5.0F, 0.0F, 0, 16);
        envReset(-20, 300, 0.0F, 16);
        envTicks(1);

        // PvP: attacker hits miner.
        minerAt(2 * 16 + 8, 50 * 16, 2 * 16 + 8, true);
        envReset(-20, 300, 0.0F, 20);
        // 1. Bare fist, no sprint.
        health(20.0F, 0.0F, 20, 5.0F, 0.0F, 0, 20);
        attackerAt(2 * 16, 50 * 16, 2 * 16, 45.0F, true, 0.0F, false);
        attackerHold(0, 0, 0, 0, 0, 0, 0);
        pvpHit(false);
        // 2. Diamond sword (+7) + Sharpness II (+2.5) + crit (1.5x base) + Knockback I + sprinting + Fire Aspect II.
        resist(20);
        attackerAt(2 * 16, 50 * 16 + 4, 2 * 16, 90.0F, false, 1.5F, true);
        attackerHold(276, 0, 16, 2, 19, 1, 0);
        pvpHit(false);
        // 3. Fire Aspect extinguish on creative target.
        resist(20);
        envReset(-20, 300, 0.0F, 21);
        attackerHold(276, 0, 20, 2, 0, 0, 0);
        pvpHit(true);
        // 4. Fire Aspect on survival target -> setFire(8) = 160 ticks, plus sword wear 1.
        health(20.0F, 0.0F, 20, 5.0F, 0.0F, 0, 21);
        pvpHit(false);
        // 4b. Named sword kill -> death.attack.player.item.
        resist(20);
        attackerHold(276, 0, 16, 5, 0, 0, 1);
        pvpHit(false);
        // 5. Pickaxe wear = 2, then a deadly fall: the lethal fall's own
        //    record clears the log first (the player is no longer alive),
        //    so vanilla says death.fell.accident.generic, never .assist.
        health(20.0F, 0.0F, 20, 5.0F, 0.0F, 0, 22);
        envReset(-20, 300, 0.0F, 22);
        attackerHold(278, 0, 0, 0, 0, 0, 0);
        pvpHit(false);
        resist(20);
        envReset(-20, 300, 6.0F, 22);
        hurt(7, 20.0F);
        emitDeath();
        // A fall over five blocks that does not kill, then a player's hit
        // that does not kill either (no death message).
        miner.setHealth(0.0F);
        miner.getCombatTracker().func_94549_h();
        health(20.0F, 0.0F, 20, 5.0F, 0.0F, 0, 23);
        envReset(-20, 300, 6.0F, 23);
        hurt(7, 10.0F);
        resist(20);
        attackerHold(0, 0, 0, 0, 0, 0, 0);
        pvpHit(false);
        // A player's hit that does not kill, then a deadly fall from over
        // five blocks: again an accident (see above).
        health(20.0F, 0.0F, 20, 5.0F, 0.0F, 0, 24);
        envReset(-20, 300, 0.0F, 24);
        attackerHold(268, 0, 0, 0, 0, 0, 0);
        pvpHit(false);
        resist(20);
        envReset(-20, 300, 7.0F, 24);
        hurt(7, 30.0F);
        emitDeath();

        // === Remaining redstone blocks ===
        // 1. BlockRedstoneComparator + TileEntityComparator
        fill(1, 49, 1, 14, 56, 14, 0, 0);
        fill(1, 49, 1, 14, 49, 14, 1, 0);
        // Comparator at (5, 50, 5) facing +Z (yaw 0 -> facing +Z), dust at (5, 50, 6..7), lever at (5, 50, 3) on stone (5, 50, 4).
        setBlock(5, 50, 4, 1, 0);
        use(404, 0, 5, 49, 5, 1, 8, 16, 8, 0.0F);
        setBlock(5, 50, 6, 55, 0);
        setBlock(5, 50, 7, 55, 0);
        setBlock(5, 50, 3, 69, 4); // lever on north face of (5,50,4)
        ticks(4);
        snapshot();
        activate(5, 50, 3); // lever on -> input 15 -> comparator outputs 15
        ticks(4);
        snapshot();
        // Side input: wire at (6, 50, 5) powered to 14 by lever at (7, 50, 5), rear input reduced to 13 via dust at (5, 50, 4).
        setBlock(5, 50, 4, 55, 0);
        setBlock(5, 50, 3, 55, 0);
        setBlock(5, 50, 2, 1, 0);
        setBlock(5, 50, 1, 69, 4);
        activate(5, 50, 1); // rear dust at (5,50,4) is 13
        setBlock(6, 50, 5, 55, 0);
        setBlock(7, 50, 5, 1, 0);
        setBlock(8, 50, 5, 69, 1);
        activate(8, 50, 5); // side input = 14 > rear 13 -> compare mode turns off!
        ticks(4);
        snapshot();
        // Toggle to subtract mode (right-click -> 0.55F), rear=13, side=14 -> 0; turn off side -> 13.
        activate(5, 50, 5);
        ticks(4);
        snapshot();
        activate(8, 50, 5); // side off
        ticks(4);
        snapshot();
        // Side = 10 via dust line: (6,50,5) <- (7,50,5) <- ... lever at (12,50,5)
        setBlock(8, 50, 5, 55, 0);
        setBlock(9, 50, 5, 55, 0);
        setBlock(10, 50, 5, 55, 0);
        setBlock(11, 50, 5, 1, 0);
        setBlock(12, 50, 5, 69, 1);
        activate(12, 50, 5); // side = 10, rear = 13 -> subtract output = 3!
        ticks(4);
        snapshot();
        // Toggle back to compare mode (0.5F): rear=13 >= side=10 -> outputs 13.
        activate(5, 50, 5);
        ticks(4);
        snapshot();
        // Equal rear and side inputs (14 and 14) keep a compare-mode
        // comparator on; in subtract mode a side input above the rear one
        // gives 0, not a negative signal.
        fill(1, 50, 1, 14, 52, 14, 0, 0);
        use(404, 0, 5, 49, 10, 1, 8, 16, 8, 0.0F);
        setBlock(5, 50, 11, 55, 0);
        setBlock(5, 50, 9, 55, 0);
        setBlock(5, 50, 8, 55, 0);
        setBlock(5, 50, 7, 152, 0);
        setBlock(6, 50, 10, 55, 0);
        setBlock(7, 50, 10, 55, 0);
        setBlock(8, 50, 10, 152, 0);
        ticks(4);
        comparatorOut(5, 50, 10);
        snapshot();
        setBlock(7, 50, 10, 152, 0);
        activate(5, 50, 10);
        ticks(4);
        comparatorOut(5, 50, 10);
        snapshot();
        // Chest behind comparator: chest at (5, 50, 4), comparator at (5, 50, 5), dust at (5, 50, 6).
        fill(1, 50, 1, 14, 52, 14, 0, 0);
        use(54, 0, 5, 49, 4, 1, 8, 16, 8, 0.0F);
        use(404, 0, 5, 49, 5, 1, 8, 16, 8, 0.0F);
        setBlock(5, 50, 6, 55, 0);
        chestPut(5, 50, 4, 0, 1, 64, 0);
        ticks(4);
        snapshot();
        // Double chest + stone block between chest and comparator.
        fill(4, 50, 3, 6, 50, 6, 0, 0);
        use(54, 0, 5, 49, 3, 1, 8, 16, 8, 0.0F);
        use(54, 0, 4, 49, 3, 1, 8, 16, 8, 0.0F);
        setBlock(5, 50, 4, 1, 0);
        use(404, 0, 5, 49, 5, 1, 8, 16, 8, 0.0F);
        setBlock(5, 50, 6, 55, 0);
        chestPut(5, 50, 3, 0, 1, 64, 0);
        ticks(4);
        snapshot();
        // Furnace behind comparator at fresh spot (9, 50, 4..6).
        use(61, 0, 9, 49, 4, 1, 8, 16, 8, 0.0F);
        use(404, 0, 9, 49, 5, 1, 8, 16, 8, 0.0F);
        setBlock(9, 50, 6, 55, 0);
        furnacePut(9, 50, 4, 0, 15, 64, 0);
        ticks(4);
        snapshot();
        // Repeater locked by powered comparator beside it + priority -1 into another diode.
        fill(1, 50, 1, 14, 52, 14, 0, 0);
        use(356, 0, 5, 49, 5, 1, 8, 16, 8, 0.0F); // repeater facing +Z
        use(404, 0, 4, 49, 5, 1, 8, 16, 8, -90.0F); // comparator facing +X into repeater's side
        setBlock(3, 50, 5, 152, 0); // redstone block behind comparator
        setBlock(5, 50, 4, 152, 0); // redstone block behind repeater
        ticks(4);
        snapshot();
        // Break ground under comparator.
        setBlock(4, 49, 5, 0, 0);
        ticks(2);
        snapshot();

        // 2. BlockRedstoneLight (lamp)
        fill(1, 49, 1, 14, 56, 14, 0, 0);
        fill(1, 49, 1, 14, 49, 14, 1, 0);
        setBlock(5, 50, 5, 123, 0);
        setBlock(6, 50, 5, 1, 0);
        setBlock(7, 50, 5, 69, 1);
        activate(7, 50, 5); // turns lamp on immediately
        snapshot();
        activate(7, 50, 5); // turns lever off -> 4-tick delay!
        ticks(3);
        snapshot(); // still lit after 3 ticks
        ticks(1);
        snapshot(); // turns off on tick 4!
        // Place unlit lamp next to powered lever, and lit lamp unpowered.
        activate(7, 50, 5);
        setBlock(5, 50, 5, 0, 0);
        setBlock(5, 50, 5, 123, 0); // onBlockAdded turns it on
        snapshot();
        setBlock(8, 50, 8, 124, 0); // unpowered lit lamp -> 4 ticks to turn off
        ticks(4);
        snapshot();
        // Harvest lit lamp in survival -> drops unlit lamp (123).
        minerAt(5 * 16 + 8, 50 * 16, 5 * 16 + 8, true);
        hold(278, 0, 0, 0, 0, 0, 0, 101);
        playerHarvest(5, 50, 5);
        snapshot();

        // 3. BlockRedstoneOre
        fill(1, 49, 1, 14, 56, 14, 0, 0);
        fill(1, 49, 1, 14, 49, 14, 1, 0);
        setBlock(5, 50, 5, 73, 0);
        clickBlock(5, 50, 5); // lights up + consumes 18 rand floats
        snapshot();
        randomTicks(5, 50, 5, 5); // turns back off
        snapshot();
        walkBlock(5, 50, 5); // lights up on walk
        snapshot();
        randomTicks(5, 50, 5, 5);
        activate(5, 50, 5); // lights up on right-click
        snapshot();
        // Harvest: iron pickaxe (no fortune), diamond pickaxe Fortune III, Silk Touch.
        setBlock(6, 50, 5, 73, 0);
        setBlock(7, 50, 5, 73, 0);
        hold(257, 0, 0, 0, 0, 0, 0, 102);
        playerHarvest(5, 50, 5);
        hold(278, 0, 35, 3, 0, 0, 0, 103);
        playerHarvest(6, 50, 5);
        hold(278, 0, 33, 1, 0, 0, 0, 104);
        playerHarvest(7, 50, 5);
        snapshot();

        // 4. BlockDaylightDetector + TileEntityDaylightDetector (at 10, 60, 10)
        fill(9, 59, 9, 14, 66, 14, 0, 0);
        fill(9, 59, 9, 14, 59, 14, 1, 0);
        setBlock(10, 60, 10, 151, 0);
        setBlock(10, 60, 11, 55, 0);
        timeOfDay(6000); // noon
        ticks((int) (20 - (world.getTotalWorldTime() % 20)));
        snapshot();
        timeOfDay(1000); // morning
        ticks(20);
        snapshot();
        timeOfDay(18000); // midnight
        ticks(20);
        snapshot();
        // Around sunrise and sunset the angle's pull towards noon decides
        // the level.
        for (long t : new long[] {23000, 23500, 500, 3000, 9000, 11500, 12500, 13000}) {
            timeOfDay(t);
            ticks(20);
            snapshot();
        }
        timeOfDay(6000);
        setBlock(10, 62, 10, 1, 0); // shade above
        ticks(20);
        snapshot();
        timeOfDay(6000);

        // 5. BlockTripWireHook + BlockTripWire (at 5, 63, 3..7)
        fill(1, 62, 1, 14, 66, 14, 0, 0);
        fill(1, 62, 1, 14, 62, 14, 1, 0);
        setBlock(5, 63, 3, 1, 0);
        setBlock(5, 63, 7, 1, 0);
        use(131, 0, 5, 63, 3, 3, 8, 8, 16, 0.0F); // hook at (5,63,4) facing +Z
        use(131, 0, 5, 63, 7, 2, 8, 8, 0, 0.0F);  // hook at (5,63,6) facing -Z
        use(287, 0, 5, 62, 5, 1, 8, 16, 8, 0.0F); // tripwire at (5,63,5)
        setBlock(4, 63, 4, 55, 0);
        ticks(2);
        snapshot();
        // Spawn item on tripwire -> triggers hooks + dust!
        spawnItem(5 * 16 + 8, 63 * 16 + 2, 5 * 16 + 8, 1, 1, 5990);
        ticks(2);
        snapshot();
        // Item despawns -> wire & hooks turn off after 10 ticks (a
        // snapshot every tick shows when).
        for (int i = 0; i < 20; i++) { ticks(1); snapshot(); }
        // Player stands on tripwire -> triggers; moves away -> turns off.
        stand(5 * 16 + 8, 63 * 16, 5 * 16 + 8);
        ticks(2);
        snapshot();
        stand(0, 0, 0);
        for (int i = 0; i < 14; i++) { ticks(1); snapshot(); }
        // Shears harvest disarms wire without triggering hooks.
        hold(359, 0, 0, 0, 0, 0, 0, 105);
        playerHarvest(5, 63, 5);
        ticks(2);
        snapshot();

        // 6. BlockNote + TileEntityNote (at 10, 63, 10)
        setBlock(10, 63, 10, 25, 0); // over stone -> bd (1)
        activate(10, 63, 10); // pitch 1, S24 + note.bd
        clickBlock(10, 63, 10); // left-click plays pitch 1 without cycling
        setBlock(11, 63, 10, 1, 0);
        setBlock(12, 63, 10, 69, 1);
        activate(12, 63, 10); // rising edge -> plays pitch 1
        activate(12, 63, 10); // falling edge -> silent
        setBlock(10, 62, 10, 12, 0); // sand -> snare (2)
        activate(10, 63, 10); // pitch 2
        setBlock(10, 62, 10, 20, 0); // glass -> hat (3)
        activate(10, 63, 10); // pitch 3
        setBlock(10, 62, 10, 5, 0); // planks -> bassattack (4)
        activate(10, 63, 10); // pitch 4
        setBlock(10, 62, 10, 2, 0); // grass -> harp (0)
        activate(10, 63, 10); // pitch 5
        setBlock(10, 64, 10, 1, 0); // block above -> silent
        activate(10, 63, 10); // pitch 6, silent
        setBlock(10, 64, 10, 0, 0);
        // Twenty more clicks: the pitch wraps from 24 back to 0.
        for (int i = 0; i < 20; i++) activate(10, 63, 10);
        ticks(2);
        snapshot();

        // Nether wart on soul sand (planting, refused on stone, growth on
        // random ticks, harvests with and without fortune, popping off
        // when its soul sand goes) and carpets (colours, popping off,
        // carpet on carpet).
        fill(1, 70, 1, 14, 76, 14, 0, 0);
        fill(1, 70, 1, 14, 70, 14, 88, 0);
        fill(6, 70, 2, 6, 70, 2, 1, 0);
        use(372, 0, 2, 70, 2, 1, 8, 16, 8, 0.0F);
        use(372, 0, 4, 70, 2, 1, 8, 16, 8, 0.0F);
        use(372, 0, 6, 70, 2, 1, 8, 16, 8, 0.0F);
        use(372, 0, 8, 70, 2, 1, 8, 16, 8, 0.0F);
        seed(4242);
        updateTick(2, 71, 2, 60);
        updateTick(4, 71, 2, 60);
        snapshot();
        hold(0, 0, 0, 0, 0, 0, 0, 0);
        playerHarvest(2, 71, 2);
        hold(278, 0, 35, 3, 0, 0, 0, 0);
        playerHarvest(4, 71, 2);
        playerHarvest(8, 71, 2);
        use(372, 0, 10, 70, 2, 1, 8, 16, 8, 0.0F);
        updateTick(10, 71, 2, 3);
        setBlock(10, 70, 2, 0, 0);
        use(171, 5, 8, 70, 8, 1, 8, 16, 8, 0.0F);
        use(171, 0, 9, 70, 8, 1, 8, 16, 8, 0.0F);
        use(171, 2, 9, 71, 8, 1, 8, 16, 8, 0.0F);
        setBlock(8, 70, 8, 0, 0);
        // A wart whose soul sand turns into stone pops off; a carpet
        // clicked onto the side of a block over air is refused.
        use(372, 0, 12, 70, 2, 1, 8, 16, 8, 0.0F);
        setBlock(12, 70, 2, 1, 0);
        fill(12, 72, 8, 12, 72, 8, 1, 0);
        use(171, 0, 12, 72, 8, 5, 16, 8, 8, 0.0F);
        ticks(2);
        snapshot();
        fill(1, 70, 1, 14, 76, 14, 0, 0);

        // Cocoa on jungle logs: placed on each side (not on top, not on
        // oak), growing on random ticks, harvested, and dropping when its
        // log goes.
        fill(1, 70, 1, 14, 76, 14, 0, 0);
        fill(1, 70, 1, 14, 70, 14, 1, 0);
        fill(5, 71, 5, 5, 72, 5, 17, 3);
        fill(8, 71, 5, 8, 71, 5, 17, 0);
        use(351, 3, 5, 71, 5, 2, 8, 8, 0, 0.0F);
        use(351, 3, 5, 71, 5, 3, 8, 8, 16, 0.0F);
        use(351, 3, 5, 71, 5, 4, 0, 8, 8, 0.0F);
        use(351, 3, 5, 71, 5, 5, 16, 8, 8, 0.0F);
        use(351, 3, 5, 72, 5, 1, 8, 16, 8, 0.0F);
        use(351, 3, 8, 71, 5, 2, 8, 8, 0, 0.0F);
        use(351, 3, 5, 72, 5, 2, 8, 8, 0, 0.0F);
        seed(77);
        updateTick(5, 71, 4, 40);
        updateTick(5, 71, 6, 3);
        snapshot();
        // Tick by tick: when each stage comes.
        for (int i = 0; i < 12; i++) {
            updateTick(4, 71, 5, 1);
            updateTick(6, 71, 5, 1);
            snapshot();
        }
        hold(0, 0, 0, 0, 0, 0, 0, 0);
        playerHarvest(5, 71, 4);
        playerHarvest(5, 71, 6);
        setBlock(5, 72, 5, 0, 0);
        // The jungle log turned into oak: the pods left on it drop.
        setBlock(5, 71, 5, 17, 0);
        ticks(2);
        snapshot();
        fill(1, 70, 1, 14, 76, 14, 0, 0);

        // Lily pads from ItemLilyPad.onItemRightClick looking down: on
        // still water, not on the pad itself, on flowing water with
        // metadata 0 but not 2; a pad whose water starts flowing drops.
        fill(1, 70, 1, 14, 76, 14, 0, 0);
        fill(1, 70, 1, 14, 70, 14, 1, 0);
        fill(3, 71, 3, 5, 71, 5, 9, 0);
        fill(8, 71, 4, 8, 71, 4, 8, 0);
        fill(10, 71, 4, 10, 71, 4, 8, 2);
        bucket(111, 5, 4.5, 73.0, 4.5, 0.0F, 90.0F);
        bucket(111, 5, 4.5, 73.0, 4.5, 0.0F, 90.0F);
        bucket(111, 5, 8.5, 73.0, 4.5, 0.0F, 90.0F);
        bucket(111, 5, 10.5, 73.0, 4.5, 0.0F, 90.0F);
        bucket(111, 5, 3.5, 73.0, 3.5, 0.0F, 90.0F);
        // Fire over still water: the look passes through it, the water is
        // hit, and the pad needs air above.
        fill(12, 71, 4, 12, 71, 4, 9, 0);
        fill(12, 72, 4, 12, 72, 4, 51, 0);
        bucket(111, 5, 12.5, 73.5, 4.5, 0.0F, 90.0F);
        setBlock(3, 71, 3, 8, 3);
        ticks(2);
        snapshot();
        fill(1, 70, 1, 14, 76, 14, 0, 0);

        // Double plants: all six types placed with different yaws (refused
        // under a block and on stone), each half broken in survival and
        // creative, harvested by hand and with shears, and dropping when
        // the ground or the other half goes.
        fill(1, 70, 1, 14, 76, 14, 0, 0);
        fill(1, 70, 1, 14, 70, 14, 2, 0);
        for (int t = 0; t < 6; t++) use(175, t, 2 + t, 70, 3, 1, 8, 16, 8, t * 67.0F - 100.0F);
        fill(9, 72, 3, 9, 72, 3, 1, 0);
        use(175, 0, 9, 70, 3, 1, 8, 16, 8, 0.0F);
        fill(11, 70, 3, 11, 70, 3, 1, 0);
        use(175, 0, 11, 70, 3, 1, 8, 16, 8, 0.0F);
        // Placed by clicking the side of the ground block below the spot.
        use(175, 4, 12, 70, 4, 1, 8, 16, 8, 0.0F);
        snapshot();
        harvest(2, 71, 3, false);
        harvest(3, 72, 3, false);
        harvest(4, 72, 3, false);
        harvest(5, 71, 3, true);
        harvest(6, 72, 3, true);
        harvest(7, 71, 3, false);
        ticks(2);
        snapshot();
        for (int t = 0; t < 6; t++) {
            use(175, t, 2 + t, 70, 6, 1, 8, 16, 8, 0.0F);
            use(175, t, 2 + t, 70, 8, 1, 8, 16, 8, 0.0F);
            use(175, t, 2 + t, 70, 10, 1, 8, 16, 8, 0.0F);
        }
        minerAt(8 * 16, 71 * 16, 12 * 16, true);
        hold(359, 0, 0, 0, 0, 0, 0, 5);
        for (int t = 0; t < 6; t++) playerHarvest(2 + t, 71, 6);
        for (int t = 0; t < 6; t++) playerHarvest(2 + t, 72, 8);
        hold(0, 0, 0, 0, 0, 0, 0, 6);
        for (int t = 0; t < 3; t++) playerHarvest(2 + t, 71, 10);
        for (int t = 3; t < 6; t++) playerHarvest(2 + t, 72, 10);
        ticks(2);
        snapshot();
        // The ground or the other half removed.
        for (int t = 0; t < 6; t++) {
            use(175, t, 2 + t, 70, 12, 1, 8, 16, 8, 0.0F);
            use(175, t, 2 + t, 70, 13, 1, 8, 16, 8, 0.0F);
        }
        for (int t = 0; t < 6; t++) setBlock(2 + t, 70, 12, 1, 0);
        snapshot();
        for (int t = 0; t < 6; t++) setBlock(2 + t, 72, 13, 0, 0);
        // A lone upper half and a lower half without its top, ticked.
        setBlock(10, 71, 12, 175, 8);
        setBlock(10, 71, 13, 175, 1);
        seed(31);
        updateTick(10, 71, 12, 1);
        updateTick(10, 71, 13, 1);
        ticks(2);
        snapshot();
        fill(1, 70, 1, 14, 76, 14, 0, 0);

        // Flower pots: placed (only on solid tops), filled by right-clicks
        // with each kind of plant (and refusing the others, a second plant,
        // non-block items), set with each metadata, broken in survival and
        // creative, and dropping when the block below goes.
        fill(1, 70, 1, 14, 76, 14, 0, 0);
        fill(1, 70, 1, 14, 70, 14, 1, 0);
        use(390, 0, 2, 70, 2, 1, 8, 16, 8, 0.0F);
        fill(4, 71, 2, 4, 71, 2, 20, 0);
        use(390, 0, 4, 71, 2, 1, 8, 16, 8, 0.0F);
        fill(6, 71, 2, 6, 71, 2, 44, 8);
        use(390, 0, 6, 71, 2, 1, 8, 16, 8, 0.0F);
        pot(2, 71, 2);
        pot(4, 72, 2);
        pot(6, 72, 2);
        int[][] plants = {
            {38, 5, 3, 0}, {6, 3, 2, 0}, {31, 2, 1, 0}, {31, 1, 4, 0}, {81, 0, 1, 0}, {1, 0, 5, 0},
            {295, 0, 5, 0}, {37, 0, 3, 1}, {175, 1, 1, 0}, {39, 0, 1, 0}, {40, 0, 1, 0}, {32, 0, 1, 0},
        };
        for (int i = 0; i < plants.length; i++) {
            use(390, 0, 1 + i, 70, 4, 1, 8, 16, 8, 0.0F);
            activateHolding(1 + i, 71, 4, plants[i][0], plants[i][1], plants[i][2], plants[i][3] == 1);
            pot(1 + i, 71, 4);
        }
        activateHolding(1, 71, 4, 37, 0, 1, false);
        activateHolding(1, 71, 4, 38, 2, 1, false);
        pot(1, 71, 4);
        snapshot();
        for (int m = 0; m < 16; m++) {
            setBlock(m < 14 ? 1 + m : m - 13, 71, m < 14 ? 7 : 9, 140, m);
            pot(m < 14 ? 1 + m : m - 13, 71, m < 14 ? 7 : 9);
        }
        snapshot();
        // Breaking: survival removeBlock drops the plant, creative does
        // not, a full survival harvest gives the pot too, and a pot whose
        // ground goes drops both.
        harvest(1, 71, 4, false);
        harvest(2, 71, 4, true);
        hold(0, 0, 0, 0, 0, 0, 0, 3);
        minerAt(8 * 16, 71 * 16, 10 * 16, true);
        playerHarvest(3, 71, 4);
        playerHarvest(4, 71, 4);
        setBlock(5, 70, 4, 0, 0);
        setBlock(6, 70, 4, 20, 0);
        // A pot replaced by a pot: breakBlock drops the old plant.
        setBlock(2, 71, 7, 140, 9);
        pot(2, 71, 7);
        ticks(2);
        snapshot();
        fill(1, 70, 1, 14, 76, 14, 0, 0);
        ticks(2);
        snapshot();

        // A dragon egg teleported next to an unsupported sand block: the egg
        // is set with flag 2, so the sand is not told and stays up. The
        // target is found ahead by replaying func_150019_m's draws on a
        // Random with the same seed; stone holds the egg there.
        {
            fill(1, 196, 1, 14, 204, 14, 0, 0);
            fill(8, 200, 8, 8, 200, 8, 122, 0);
            java.util.Random r = new java.util.Random(4242);
            int[] t = null;
            for (int i = 0; i < 1000 && t == null; i++) {
                int tx = 8 + r.nextInt(16) - r.nextInt(16);
                int ty = 200 + r.nextInt(8) - r.nextInt(8);
                int tz = 8 + r.nextInt(16) - r.nextInt(16);
                if (world.getBlock(tx, ty, tz).getMaterial() == net.minecraft.block.material.Material.air) t = new int[] {tx, ty, tz};
            }
            fill(t[0], t[1] - 1, t[2], t[0], t[1] - 1, t[2], 1, 0);
            fill(t[0] + 1, t[1], t[2], t[0] + 1, t[1], t[2], 12, 0);
            seed(4242);
            activate(8, 200, 8);
            ticks(10);
            snapshot();
            fill(t[0], t[1] - 1, t[2], t[0] + 1, t[1], t[2], 0, 0);
            fill(-32, 190, -32, 47, 210, 47, 0, 0);
        }

        // Dragon eggs (BlockDragonEgg) with a seeded World.rand, high above
        // the other scenes: teleported by right-clicks and left-clicks over
        // a stone floor with a stone box and a wall around (spots that are
        // not air make the search try again), keeping their metadata,
        // falling where they land in the air (as entities, or instantly
        // where the neighbourhood is not loaded); staying when all 1000
        // tries hit stone or cobwebs; lost when the spot found is above the world.
        fill(-32, 136, -32, 47, 175, 47, 0, 0);
        fill(-32, 142, -32, 47, 149, 47, 1, 0);
        fill(2, 150, 2, 6, 154, 6, 1, 0);
        fill(-4, 150, 10, 12, 152, 12, 1, 0);
        fill(-12, 150, -8, -8, 150, -2, 9, 0);
        seed(2024);
        setBlock(4, 150, 4, 122, 3);
        ticks(6);
        activate(4, 150, 4);
        int[] egg = findEgg();
        snapshot();
        for (int i = 0; i < 5; i++) {
            ticks(40);
            egg = findEgg();
            if (i % 2 == 0) activate(egg[0], egg[1], egg[2]);
            else clickBlock(egg[0], egg[1], egg[2]);
            findEgg();
            snapshot();
        }
        ticks(40);
        findEgg();
        snapshot();
        fill(-32, 136, -32, 47, 175, 47, 0, 0);
        fill(-12, 136, -12, 20, 142, 20, 1, 0);
        fill(-12, 143, -12, 20, 152, 20, 30, 0);
        seed(2);
        setBlock(4, 144, 4, 122, 7);
        activate(4, 144, 4);
        clickBlock(4, 144, 4);
        findEgg();
        ticks(6);
        // With the cobwebs gone and still water on the floor, the next
        // teleport draws from the random after those 2 x 1000 tries; the
        // egg set with flag 2 leaves the water beside it still.
        fill(-12, 143, -12, 20, 152, 20, 0, 0);
        fill(-12, 143, -12, 20, 143, 20, 9, 0);
        setBlock(4, 144, 4, 122, 7);
        activate(4, 144, 4);
        findEgg();
        ticks(40);
        egg = findEgg();
        snapshot();
        setBlock(egg[0], egg[1], egg[2], 0, 0);
        fill(-12, 136, -12, 20, 152, 20, 0, 0);
        fill(-12, 244, -12, 20, 255, 20, 1, 0);
        setBlock(4, 251, 4, 122, 0);
        activate(4, 251, 4);
        findEgg();
        ticks(6);
        snapshot();
        fill(-12, 244, -12, 20, 255, 20, 0, 0);

        // Falling dragon eggs (as entities with metadata 0 where every chunk
        // within 32 blocks is loaded): onto the ground, through water to its
        // floor, onto a torch (dropped as an item), once the block under it
        // goes; and instantly (metadata 0, flag 2: the still water beside
        // it stays still) where the neighbourhood is not loaded.
        fill(-16, 142, -16, 31, 149, 31, 1, 0);
        fill(9, 150, 4, 11, 151, 6, 9, 0);
        setBlock(4, 150, 12, 50, 5);
        fill(21, 150, 20, 21, 150, 20, 9, 0);
        seed(5150);
        setBlock(4, 156, 4, 122, 5);
        setBlock(10, 156, 5, 122, 0);
        setBlock(4, 155, 12, 122, 0);
        setBlock(20, 156, 20, 122, 5);
        setBlock(44, 155, 44, 122, 0);
        setBlock(13, 150, 13, 1, 0);
        setBlock(13, 151, 13, 122, 0);
        ticks(5);
        snapshot();
        setBlock(13, 150, 13, 0, 0);
        ticks(60);
        snapshot();
        fill(-32, 136, -32, 47, 175, 47, 0, 0);
        ticks(10);
        snapshot();

        // Cake: placed only on solid materials, eaten slice by slice by
        // right-clicks and hits while hungry (not when full, not in
        // creative), the sixth slice removing it; it pops off (with no
        // drop) when its ground goes.
        fill(1, 70, 1, 14, 76, 14, 0, 0);
        fill(1, 70, 1, 14, 70, 14, 1, 0);
        fill(4, 71, 2, 4, 71, 2, 20, 0);
        fill(6, 71, 2, 6, 71, 2, 18, 0);
        fill(8, 71, 2, 8, 71, 2, 54, 2);
        fill(10, 71, 2, 10, 71, 2, 171, 3);
        use(354, 0, 10, 71, 2, 1, 8, 16, 8, 0.0F);
        use(354, 0, 2, 70, 2, 1, 8, 16, 8, 0.0F);
        use(354, 0, 4, 71, 2, 1, 8, 16, 8, 0.0F);
        use(354, 0, 6, 71, 2, 1, 8, 16, 8, 0.0F);
        use(354, 0, 8, 71, 2, 1, 8, 16, 8, 0.0F);
        foodSet(20, 5.0F);
        activateHolding(2, 71, 2, 1, 0, 1, false);
        foodIs();
        foodSet(3, 1.5F);
        for (int i = 0; i < 4; i++) {
            activateHolding(2, 71, 2, 1, 0, 1, false);
            foodIs();
        }
        clickBlock(2, 71, 2);
        foodIs();
        activateHolding(2, 71, 2, 1, 0, 1, true);
        foodIs();
        clickBlock(2, 71, 2);
        foodIs();
        foodSet(19, 19.0F);
        clickBlock(4, 72, 2);
        foodIs();
        foodSet(14, 0.0F);
        activateHolding(4, 72, 2, 1, 0, 1, false);
        foodIs();
        snapshot();
        setBlock(4, 71, 2, 0, 0);
        setBlock(8, 71, 2, 171, 0);
        ticks(2);
        snapshot();
        foodSet(20, 5.0F);
        fill(1, 70, 1, 14, 76, 14, 0, 0);

        // Jukeboxes: records put in by ItemRecord.onItemUse (refused on a
        // full jukebox and on other blocks), a comparator behind one
        // reading the record's number, records ejected by a right-click,
        // by the jukebox being replaced, and by a survival harvest.
        fill(1, 70, 1, 14, 76, 14, 0, 0);
        fill(1, 70, 1, 14, 70, 14, 1, 0);
        setBlock(5, 71, 4, 84, 0);
        use(404, 0, 5, 70, 5, 1, 8, 16, 8, 0.0F);
        setBlock(5, 71, 6, 55, 0);
        setBlock(8, 71, 4, 84, 0);
        seed(91);
        activate(5, 71, 4);
        use(2258, 0, 5, 71, 4, 1, 8, 16, 8, 0.0F);
        use(2260, 0, 5, 71, 4, 1, 8, 16, 8, 0.0F);
        use(2259, 0, 1, 70, 1, 1, 8, 16, 8, 0.0F);
        use(2266, 0, 8, 71, 4, 1, 8, 16, 8, 0.0F);
        ticks(4);
        comparatorOut(5, 71, 5);
        snapshot();
        activate(5, 71, 4);
        activate(5, 71, 4);
        ticks(4);
        comparatorOut(5, 71, 5);
        snapshot();
        setBlock(8, 71, 4, 0, 0);
        use(2256, 0, 5, 71, 4, 1, 8, 16, 8, 0.0F);
        ticks(4);
        comparatorOut(5, 71, 5);
        hold(0, 0, 0, 0, 0, 0, 0, 4);
        minerAt(7 * 16, 71 * 16, 7 * 16, true);
        playerHarvest(5, 71, 4);
        ticks(4);
        comparatorOut(5, 71, 5);
        // Beds: placed in all four facings (yaws at the rounding edges),
        // refused from the side or below, on a blocked foot or head spot
        // and without a solid top under either half; each half broken by
        // hand in survival, removed in survival and creative, replaced, and
        // the ground under a half taken away.
        fill(1, 70, 1, 14, 76, 14, 0, 0);
        fill(1, 70, 1, 14, 70, 14, 1, 0);
        // Tall grass on stone beyond the fourth head pops off when the head
        // notifies it.
        fill(12, 71, 2, 12, 71, 2, 31, 1);
        use(355, 0, 2, 70, 2, 1, 8, 16, 8, 0.0F);
        use(355, 0, 5, 70, 2, 1, 8, 16, 8, 90.0F);
        use(355, 0, 8, 70, 3, 1, 8, 16, 8, 180.0F);
        use(355, 0, 10, 70, 2, 1, 3, 16, 12, 270.0F);
        use(355, 0, 2, 70, 5, 1, 8, 16, 8, 44.9F);
        use(355, 0, 5, 70, 5, 1, 8, 16, 8, 45.1F);
        use(355, 0, 8, 70, 6, 1, 8, 16, 8, -100.0F);
        use(355, 0, 12, 70, 6, 1, 8, 16, 8, 500.0F);
        snapshot();
        // Refusals.
        use(355, 0, 2, 70, 8, 2, 8, 8, 0, 0.0F);
        use(355, 0, 2, 70, 8, 0, 8, 0, 8, 0.0F);
        use(355, 0, 2, 70, 8, 5, 16, 8, 8, 0.0F);
        fill(4, 71, 8, 4, 71, 8, 31, 1);
        use(355, 0, 4, 70, 8, 1, 8, 16, 8, 0.0F);
        fill(6, 71, 9, 6, 71, 9, 20, 0);
        use(355, 0, 6, 70, 8, 1, 8, 16, 8, 0.0F);
        fill(8, 70, 9, 8, 70, 9, 0, 0);
        use(355, 0, 8, 70, 8, 1, 8, 16, 8, 0.0F);
        fill(10, 70, 9, 10, 70, 9, 20, 0);
        use(355, 0, 10, 70, 8, 1, 8, 16, 8, 0.0F);
        fill(12, 70, 8, 12, 70, 8, 44, 0);
        use(355, 0, 12, 70, 8, 1, 8, 16, 8, 0.0F);
        fill(12, 70, 11, 12, 70, 11, 44, 8);
        use(355, 0, 12, 70, 11, 1, 8, 16, 8, 0.0F);
        fill(2, 70, 12, 2, 70, 12, 44, 0);
        use(355, 0, 2, 70, 11, 1, 8, 16, 8, 0.0F);
        snapshot();
        // Breaking: survival digging of the head and of the foot, plain
        // removal of a head in survival, creative removal of either half.
        minerAt(7 * 16, 71 * 16, 12 * 16, true);
        hold(0, 0, 0, 0, 0, 0, 0, 7);
        playerHarvest(2, 71, 3);
        playerHarvest(5, 71, 2);
        harvest(8, 71, 2, false);
        harvest(11, 71, 2, true);
        harvest(2, 71, 5, true);
        // A creative foot with another bed's foot behind it: only its own
        // head goes.
        use(355, 0, 6, 70, 11, 1, 8, 16, 8, 180.0F);
        use(355, 0, 6, 70, 12, 1, 8, 16, 8, 0.0F);
        harvest(6, 71, 12, true);
        // A creative lone head with stone where its foot would be.
        setBlock(8, 71, 11, 1, 0);
        setBlock(8, 71, 12, 26, 8);
        harvest(8, 71, 12, true);
        ticks(2);
        snapshot();
        // A head replaced by stone, a head replaced by an occupied head
        // and then its foot set to air, a head set to air, the ground under
        // a foot and a head taken away (beds do not check it), and a lone
        // occupied foot and a lone head notified.
        setBlock(4, 71, 5, 1, 0);
        setBlock(9, 71, 6, 26, 15);
        setBlock(8, 71, 6, 0, 0);
        setBlock(12, 71, 12, 0, 0);
        setBlock(12, 70, 6, 0, 0);
        setBlock(12, 70, 5, 0, 0);
        setBlock(2, 71, 13, 26, 4);
        setBlock(4, 71, 13, 26, 9);
        setBlock(2, 72, 13, 1, 0);
        setBlock(4, 72, 13, 1, 0);
        ticks(2);
        snapshot();
        fill(1, 70, 1, 14, 76, 14, 0, 0);
        // Signs: standing signs facing each of the sixteen rotations, wall
        // signs on each side (on glass, on another sign), the refusals
        // (from below, on non-solid blocks, into a block, the stack used
        // even above the world), and dropping when the support goes.
        fill(1, 90, 1, 14, 96, 14, 0, 0);
        fill(1, 90, 1, 14, 90, 14, 1, 0);
        float[] signYaws = {0.0F, 11.249992F, 11.25F, 33.75F, 45.0F, 90.0F, 135.0F, 180.0F, 202.5F, -90.0F, -22.5F,
            -168.75F, 348.75F, 359.0F, 720.0F, -1000.0F};
        for (int i = 0; i < signYaws.length; i++) {
            use(323, 0, i < 14 ? 1 + i : i - 13, 90, i < 14 ? 2 : 13, 1, 8, 16, 8, signYaws[i]);
            sign(i < 14 ? 1 + i : i - 13, 91, i < 14 ? 2 : 13);
        }
        use(323, 0, 1, 90, 4, 0, 8, 0, 8, 0.0F);
        fill(2, 91, 4, 2, 91, 4, 31, 1);
        use(323, 0, 2, 91, 4, 1, 8, 16, 8, 0.0F);
        use(323, 0, 2, 92, 4, 1, 8, 16, 8, 0.0F);
        fill(3, 91, 4, 3, 91, 4, 1, 0);
        use(323, 0, 3, 90, 4, 1, 8, 16, 8, 0.0F);
        fill(4, 91, 4, 4, 91, 4, 31, 1);
        use(323, 0, 4, 90, 4, 1, 8, 16, 8, 0.0F);
        sign(4, 91, 4);
        fill(5, 91, 4, 5, 91, 4, 50, 5);
        use(323, 0, 5, 91, 4, 2, 8, 8, 0, 0.0F);
        fill(8, 91, 8, 8, 91, 8, 1, 0);
        for (int side = 2; side <= 5; side++) use(323, 0, 8, 91, 8, side, 8, 8, 8, 0.0F);
        sign(8, 91, 7);
        sign(8, 91, 9);
        sign(7, 91, 8);
        sign(9, 91, 8);
        fill(11, 91, 8, 11, 91, 8, 20, 0);
        use(323, 0, 11, 91, 8, 2, 8, 8, 0, 0.0F);
        use(323, 0, 1, 91, 2, 3, 8, 8, 16, 0.0F);
        sign(1, 91, 3);
        fill(12, 255, 12, 12, 255, 12, 1, 0);
        use(323, 0, 12, 255, 12, 1, 8, 16, 8, 0.0F);
        fill(12, 255, 12, 12, 255, 12, 0, 0);
        snapshot();
        // The support goes: the pillar under four wall signs, a standing
        // sign's ground, glass under one (stays), tall grass under one,
        // a carpet for the glass behind a wall sign, the sign holding a
        // wall sign; a wall sign without a facing drops on any neighbour
        // change, one with stone behind it stays.
        setBlock(8, 91, 8, 0, 0);
        sign(8, 91, 7);
        setBlock(5, 90, 2, 0, 0);
        setBlock(6, 90, 2, 20, 0);
        setBlock(7, 90, 2, 31, 1);
        setBlock(11, 91, 8, 171, 0);
        sign(11, 91, 7);
        setBlock(1, 91, 2, 0, 0);
        sign(1, 91, 3);
        fill(13, 91, 6, 13, 91, 7, 1, 0);
        setBlock(13, 91, 5, 68, 2);
        setBlock(12, 91, 6, 68, 0);
        setBlock(13, 92, 5, 1, 0);
        setBlock(12, 92, 6, 1, 0);
        sign(13, 91, 5);
        sign(12, 91, 6);
        snapshot();
        // A sign replaced by a sign gets a new tile entity; survival and
        // creative breaking.
        setBlock(2, 91, 2, 63, 9);
        sign(2, 91, 2);
        harvest(3, 91, 2, false);
        harvest(9, 91, 2, true);
        hold(0, 0, 0, 0, 0, 0, 0, 3);
        minerAt(8 * 16, 91 * 16, 10 * 16, true);
        playerHarvest(10, 91, 2);
        sign(10, 91, 2);
        ticks(2);
        snapshot();
        fill(1, 90, 1, 14, 96, 14, 0, 0);
        ticks(2);
        snapshot();

        // Dispensers and droppers. Placement: onBlockPlacedBy facing the
        // four yaws and up/down when the player stands close, a named
        // dropper; onBlockAdded (func_149938_m) facing away from full blocks.
        fill(1, 100, 1, 14, 107, 14, 0, 0);
        fill(1, 100, 1, 14, 100, 14, 1, 0);
        // The tile entities fill took out leave the ticking list first
        // (World.updateEntities would take a new one at their spot out of
        // its chunk).
        ticks(1);
        stand(1000 * 16 + 8, 100 * 16, 1000 * 16 + 8);
        use(23, 0, 2, 100, 2, 1, 8, 16, 8, 0.0F);
        use(23, 0, 4, 100, 2, 1, 8, 16, 8, 90.0F);
        use(23, 0, 6, 100, 2, 1, 8, 16, 8, 180.0F);
        use(23, 0, 8, 100, 2, 1, 8, 16, 8, 270.0F);
        stand(10 * 16 + 8, 103 * 16, 3 * 16 + 8);
        use(23, 0, 10, 100, 2, 1, 8, 16, 8, 0.0F);
        stand(12 * 16 + 8, 98 * 16, 3 * 16 + 8);
        use(23, 0, 12, 100, 2, 1, 8, 16, 8, 0.0F);
        stand(1000 * 16 + 8, 100 * 16, 1000 * 16 + 8);
        useNamed(158, 0, 14, 100, 2, 1, 8, 16, 8, 45.0F);
        invHash(14, 101, 2);
        setBlock(2, 101, 5, 23, 0);
        fill(5, 101, 6, 5, 101, 6, 1, 0);
        setBlock(5, 101, 5, 23, 0);
        fill(7, 101, 5, 7, 101, 5, 1, 0);
        setBlock(8, 101, 5, 23, 0);
        fill(12, 101, 5, 12, 101, 5, 1, 0);
        fill(11, 101, 4, 11, 101, 4, 1, 0);
        setBlock(11, 101, 5, 158, 0);
        fill(14, 101, 4, 14, 101, 4, 1, 0);
        fill(14, 101, 6, 14, 101, 6, 1, 0);
        setBlock(14, 101, 5, 23, 0);
        // A slab (rock, but not a full block) does not count.
        fill(7, 101, 12, 7, 101, 12, 44, 0);
        setBlock(8, 101, 12, 23, 0);
        // Up from just over two blocks below the eyes (1.82 above the feet).
        stand(4 * 16 + 8, 101 * 16 + 5, 13 * 16);
        use(23, 0, 4, 100, 12, 1, 8, 16, 8, 0.0F);
        stand(1000 * 16 + 8, 100 * 16, 1000 * 16 + 8);
        snapshot();
        // Plain items dispensed in all six facings (a random slot by the
        // tile's own Random), powered by a redstone block behind.
        int[] dispXs = {2, 4, 6, 8, 10, 12};
        for (int i = 0; i < 6; i++) {
            dispenserPut(dispXs[i], 101, 2, 0, 4, 2, 0);
            dispenserPut(dispXs[i], 101, 2, 4, 3, 1, 0);
            dispenserPut(dispXs[i], 101, 2, 8, 5, 3, 2);
            seedDispenser(dispXs[i], 101, 2, 500 + i);
        }
        seed(4242);
        for (int x : dispXs) setBlock(x, 101, 3, 152, 0);
        // tickRate 4: they fire on the fourth tick.
        ticks(4);
        for (int x : dispXs) invHash(x, 101, 2);
        snapshot();
        // Only a rising edge triggers: power taken away and given back
        // again dispenses again; a neighbour change while powered does not.
        setBlock(2, 101, 3, 0, 0);
        setBlock(4, 101, 1, 1, 0);
        ticks(5);
        setBlock(2, 101, 3, 152, 0);
        ticks(5);
        invHash(2, 101, 2);
        invHash(4, 101, 2);
        snapshot();
        // A lever (flipped off and on again), a redstone torch, power one
        // block up (noticed on a later neighbour change), an empty dispenser
        // (1001), and a comparator behind one; then breaking it with its
        // contents.
        use(23, 0, 2, 100, 9, 1, 8, 16, 8, 0.0F);
        use(23, 0, 5, 100, 9, 1, 8, 16, 8, 0.0F);
        use(23, 0, 8, 100, 9, 1, 8, 16, 8, 0.0F);
        use(23, 0, 11, 100, 9, 1, 8, 16, 8, 0.0F);
        dispenserPut(2, 101, 9, 3, 4, 5, 0);
        dispenserPut(5, 101, 9, 7, 3, 2, 0);
        dispenserPut(8, 101, 9, 1, 12, 4, 1);
        seedDispenser(2, 101, 9, 510);
        seedDispenser(5, 101, 9, 511);
        seedDispenser(8, 101, 9, 512);
        seed(4343);
        use(69, 0, 2, 100, 10, 1, 8, 16, 8, 0.0F);
        activate(2, 101, 10);
        ticks(5);
        setBlock(1, 101, 9, 1, 0);
        ticks(5);
        activate(2, 101, 10);
        ticks(2);
        activate(2, 101, 10);
        ticks(5);
        use(76, 0, 5, 100, 10, 1, 8, 16, 8, 0.0F);
        ticks(5);
        setBlock(9, 102, 9, 152, 0);
        ticks(5);
        setBlock(7, 101, 9, 1, 0);
        ticks(5);
        setBlock(11, 101, 10, 152, 0);
        ticks(5);
        invHash(2, 101, 9);
        invHash(5, 101, 9);
        invHash(8, 101, 9);
        invHash(11, 101, 9);
        use(23, 0, 13, 100, 12, 1, 8, 16, 8, 0.0F);
        use(404, 0, 13, 100, 13, 1, 8, 16, 8, 0.0F);
        dispenserPut(13, 101, 12, 0, 4, 64, 0);
        dispenserPut(13, 101, 12, 1, 4, 17, 0);
        dispenserPut(13, 101, 12, 5, 267, 1, 30);
        ticks(4);
        comparatorOut(13, 101, 13);
        seedDispenserBlock(23, 99);
        harvest(13, 101, 12);
        ticks(4);
        comparatorOut(13, 101, 13);
        // A full dispenser behind a comparator (15) dispensing one item
        // tells it (14).
        use(23, 0, 2, 100, 13, 1, 8, 16, 8, 0.0F);
        use(404, 0, 2, 100, 14, 1, 8, 16, 8, 0.0F);
        for (int i = 0; i < 9; i++) dispenserPut(2, 101, 13, i, 4, 64, 0);
        seedDispenser(2, 101, 13, 513);
        ticks(4);
        comparatorOut(2, 101, 14);
        seed(4346);
        setBlock(1, 101, 13, 152, 0);
        ticks(5);
        ticks(4);
        comparatorOut(2, 101, 14);
        // A comparator reading a dispenser through a stone block hears of
        // it breaking only through updateNeighborsAboutBlockChange.
        use(23, 0, 10, 100, 12, 1, 8, 16, 8, 0.0F);
        fill(10, 101, 13, 10, 101, 13, 1, 0);
        use(404, 0, 10, 100, 14, 1, 8, 16, 8, 0.0F);
        dispenserPut(10, 101, 12, 0, 4, 64, 0);
        ticks(4);
        comparatorOut(10, 101, 14);
        seedDispenserBlock(23, 98);
        harvest(10, 101, 12);
        ticks(4);
        comparatorOut(10, 101, 14);
        snapshot();
        // Droppers: into a chest (a comparator behind it), into a double
        // chest whose upper half is full, past a chest blocked from above
        // (dropped into the world instead), into a furnace from the top
        // (input), a side (fuel only) and the bottom (fuel only), into a
        // full dropper (the item stays) and a dropper with room (merging,
        // then the next free slot), an empty dropper (1001), an arrow
        // dropped (droppers have no special behaviours), and breaking two
        // droppers with their contents.
        fill(1, 101, 1, 14, 107, 14, 0, 0);
        ticks(1);
        stand(1000 * 16 + 8, 100 * 16, 1000 * 16 + 8);
        use(158, 0, 2, 100, 2, 1, 8, 16, 8, 90.0F);
        setBlock(3, 101, 2, 54, 0);
        use(404, 0, 3, 100, 3, 1, 8, 16, 8, 0.0F);
        // Nearly full: the merges (no new stack) still tell the comparator.
        for (int i = 1; i < 27; i++) chestPut(3, 101, 2, i, 4, 64, 0);
        chestPut(3, 101, 2, 0, 4, 62, 0);
        dispenserPut(2, 101, 2, 0, 4, 3, 0);
        seedDispenser(2, 101, 2, 600);
        setBlock(2, 101, 1, 152, 0);
        ticks(5);
        setBlock(2, 101, 1, 0, 0);
        setBlock(2, 101, 1, 152, 0);
        ticks(5);
        invHash(2, 101, 2);
        invHash(3, 101, 2);
        ticks(3);
        comparatorOut(3, 101, 3);
        use(158, 0, 5, 100, 2, 1, 8, 16, 8, 90.0F);
        setBlock(6, 101, 2, 54, 0);
        setBlock(7, 101, 2, 54, 0);
        // The upper half first (its last slot), then the lower half.
        for (int i = 0; i < 26; i++) chestPut(6, 101, 2, i, 4, 64, 0);
        dispenserPut(5, 101, 2, 2, 3, 2, 0);
        seedDispenser(5, 101, 2, 601);
        setBlock(5, 101, 1, 152, 0);
        ticks(5);
        invHash(6, 101, 2);
        chestPut(6, 101, 2, 26, 4, 64, 0);
        setBlock(5, 101, 1, 0, 0);
        setBlock(5, 101, 1, 152, 0);
        ticks(5);
        invHash(5, 101, 2);
        invHash(6, 101, 2);
        invHash(7, 101, 2);
        use(158, 0, 9, 100, 2, 1, 8, 16, 8, 90.0F);
        setBlock(10, 101, 2, 54, 0);
        setBlock(10, 102, 2, 1, 0);
        dispenserPut(9, 101, 2, 0, 3, 1, 0);
        seedDispenser(9, 101, 2, 602);
        seed(4344);
        setBlock(9, 101, 1, 152, 0);
        ticks(5);
        invHash(9, 101, 2);
        invHash(10, 101, 2);
        setBlock(2, 101, 6, 61, 0);
        stand(2 * 16 + 8, 99 * 16, 6 * 16 + 8);
        use(158, 0, 2, 101, 6, 1, 8, 16, 8, 0.0F);
        stand(1000 * 16 + 8, 100 * 16, 1000 * 16 + 8);
        dispenserPut(2, 102, 6, 0, 15, 1, 0);
        dispenserPut(2, 102, 6, 1, 263, 1, 0);
        seedDispenser(2, 102, 6, 603);
        use(158, 0, 5, 100, 6, 1, 8, 16, 8, 90.0F);
        setBlock(6, 101, 6, 61, 0);
        dispenserPut(5, 101, 6, 0, 4, 2, 0);
        dispenserPut(5, 101, 6, 1, 263, 2, 0);
        seedDispenser(5, 101, 6, 604);
        stand(10 * 16 + 8, 103 * 16, 6 * 16 + 8);
        use(158, 0, 10, 100, 6, 1, 8, 16, 8, 0.0F);
        stand(1000 * 16 + 8, 100 * 16, 1000 * 16 + 8);
        setBlock(10, 102, 6, 61, 0);
        dispenserPut(10, 101, 6, 0, 5, 2, 0);
        dispenserPut(10, 101, 6, 1, 3, 1, 0);
        seedDispenser(10, 101, 6, 605);
        for (int pulse = 0; pulse < 3; pulse++) {
            setBlock(3, 102, 6, 152, 0);
            setBlock(5, 101, 7, 152, 0);
            setBlock(11, 101, 6, 152, 0);
            ticks(5);
            setBlock(3, 102, 6, 0, 0);
            setBlock(5, 101, 7, 0, 0);
            setBlock(11, 101, 6, 0, 0);
            ticks(1);
        }
        invHash(2, 102, 6);
        invHash(2, 101, 6);
        invHash(5, 101, 6);
        invHash(6, 101, 6);
        invHash(10, 101, 6);
        invHash(10, 102, 6);
        use(158, 0, 2, 100, 10, 1, 8, 16, 8, 90.0F);
        setBlock(3, 101, 10, 158, 0);
        for (int i = 0; i < 9; i++) dispenserPut(3, 101, 10, i, 4, 64, 0);
        dispenserPut(2, 101, 10, 0, 4, 5, 0);
        seedDispenser(2, 101, 10, 606);
        setBlock(2, 101, 11, 152, 0);
        ticks(5);
        invHash(2, 101, 10);
        invHash(3, 101, 10);
        use(158, 0, 6, 100, 10, 1, 8, 16, 8, 90.0F);
        setBlock(7, 101, 10, 158, 0);
        dispenserPut(7, 101, 10, 0, 4, 63, 0);
        dispenserPut(7, 101, 10, 1, 3, 1, 0);
        dispenserPut(6, 101, 10, 0, 4, 3, 0);
        seedDispenser(6, 101, 10, 607);
        setBlock(6, 101, 11, 152, 0);
        ticks(5);
        setBlock(6, 101, 11, 0, 0);
        setBlock(6, 101, 11, 152, 0);
        ticks(5);
        invHash(6, 101, 10);
        invHash(7, 101, 10);
        setBlock(10, 101, 10, 158, 0);
        setBlock(10, 101, 11, 152, 0);
        ticks(5);
        use(158, 0, 12, 100, 13, 1, 8, 16, 8, 0.0F);
        dispenserPut(12, 101, 13, 4, 262, 16, 0);
        seedDispenser(12, 101, 13, 608);
        seed(4345);
        setBlock(13, 101, 13, 152, 0);
        ticks(5);
        invHash(12, 101, 13);
        // Planks of another kind (damage) do not merge.
        use(158, 0, 6, 100, 13, 1, 8, 16, 8, 90.0F);
        setBlock(7, 101, 13, 158, 0);
        dispenserPut(7, 101, 13, 0, 5, 10, 1);
        dispenserPut(6, 101, 13, 0, 5, 2, 0);
        seedDispenser(6, 101, 13, 609);
        setBlock(6, 101, 14, 152, 0);
        ticks(5);
        invHash(6, 101, 13);
        invHash(7, 101, 13);
        seedDispenserBlock(158, 77);
        harvest(2, 101, 10);
        seedDispenserBlock(158, 78);
        harvest(3, 101, 10);
        ticks(5);
        snapshot();
        fill(1, 100, 1, 14, 107, 14, 0, 0);
        ticks(2);
        snapshot();

        // Cauldrons: placed by ItemReed; water buckets fill them (an empty
        // bucket back in survival), glass bottles (single and stacks,
        // survival and creative) take a level as a water bottle into the
        // inventory or, with a full inventory, as an item entity above;
        // leather armour (dyed or not) loses its colour and a level, other
        // items and empty levels do nothing; a comparator behind one reads
        // the level; a burning player standing in the water is put out
        // for a level (not when above the water line or not burning); a
        // pickaxe harvest and dropBlockAsItem drop the cauldron item, a
        // bare hand drops nothing.
        fill(1, 70, 1, 14, 76, 14, 0, 0);
        fill(1, 70, 1, 14, 70, 14, 1, 0);
        invFill(0, 0);
        use(380, 0, 5, 70, 4, 1, 8, 16, 8, 0.0F);
        use(404, 0, 5, 70, 5, 1, 8, 16, 8, 0.0F);
        setBlock(5, 71, 6, 55, 0);
        use(380, 0, 9, 70, 4, 1, 8, 16, 8, 0.0F);
        use(380, 0, 11, 70, 4, 1, 8, 16, 8, 0.0F);
        use(380, 0, 10, 70, 4, 1, 8, 16, 8, 0.0F);
        activateHolding(5, 71, 4, 374, 0, 1, false);
        activateHolding(5, 71, 4, 1, 0, 1, false);
        activate(5, 71, 4);
        activateHolding(5, 71, 4, 326, 0, 1, false);
        ticks(4);
        comparatorOut(5, 71, 5);
        snapshot();
        activateHolding(5, 71, 4, 326, 0, 1, false);
        activateHolding(5, 71, 4, 326, 0, 1, true);
        activateHolding(5, 71, 4, 374, 0, 16, false);
        invIs(1);
        ticks(4);
        comparatorOut(5, 71, 5);
        activateHolding(5, 71, 4, 374, 0, 1, false);
        invIs(1);
        invIs(2);
        activateHolding(5, 71, 4, 374, 0, 5, true);
        invIs(3);
        ticks(4);
        comparatorOut(5, 71, 5);
        activateHolding(5, 71, 4, 374, 0, 5, false);
        activateHolding(5, 71, 4, 326, 0, 1, true);
        invFill(1, 64);
        randomMotionDrops = true;
        activateHolding(5, 71, 4, 374, 0, 5, false);
        randomMotionDrops = false;
        invIs(1);
        invIs(35);
        invFill(0, 0);
        activateHolding(5, 71, 4, 299, 0, 1, false, true, 0x123456);
        activateHolding(5, 71, 4, 301, 0, 1, false);
        activateHolding(5, 71, 4, 298, 0, 1, true, true, 0xabcdef);
        activateHolding(5, 71, 4, 300, 0, 1, false, true, 7);
        activateHolding(5, 71, 4, 307, 0, 1, false);
        activateHolding(5, 71, 4, 326, 0, 1, false);
        activateHolding(5, 71, 4, 307, 0, 1, false);
        activateHolding(5, 71, 4, 311, 0, 1, false, true, 9);
        activateHolding(5, 71, 4, 298, 0, 1, true, true, 0xabcdef);
        ticks(4);
        comparatorOut(5, 71, 5);
        snapshot();
        activateHolding(9, 71, 4, 326, 0, 1, true);
        activateHolding(9, 71, 4, 374, 0, 1, true);
        activateHolding(11, 71, 4, 326, 0, 1, true);
        activateHolding(10, 71, 4, 326, 0, 1, true);
        health(20.0F, 0.0F, 20, 5.0F, 0.0F, 0, 3);
        envReset(0, 300, 0.0F, 3);
        minerAt(5 * 16 + 8, 71 * 16 + 5, 4 * 16 + 8, true);
        envTicks(1);
        envReset(100, 300, 0.0F, 3);
        envTicks(1);
        ticks(4);
        comparatorOut(5, 71, 5);
        envReset(100, 300, 0.0F, 3);
        envTicks(1);
        envReset(100, 300, 0.0F, 3);
        envTicks(1);
        minerAt(9 * 16 + 8, 71 * 16 + 14, 4 * 16 + 8, true);
        envReset(100, 300, 0.0F, 3);
        envTicks(1);
        minerAt(9 * 16 + 8, 71 * 16 + 12, 4 * 16 + 8, true);
        envReset(100, 300, 0.0F, 3);
        envTicks(1);
        minerAt(11 * 16 + 8, 71 * 16 + 14, 4 * 16 + 8, true);
        envReset(100, 300, 0.0F, 3);
        envTicks(1);
        envTicks(1);
        minerAt(10 * 16, 71 * 16 + 5, 4 * 16 + 8, true);
        envReset(100, 300, 0.0F, 3);
        envTicks(1);
        snapshot();
        hold(257, 0, 0, 0, 0, 0, 0, 4);
        minerAt(7 * 16, 71 * 16, 7 * 16, true);
        playerHarvest(5, 71, 4);
        hold(0, 0, 0, 0, 0, 0, 0, 4);
        playerHarvest(9, 71, 4);
        dropBlock(11, 71, 4, 0);
        setBlock(11, 71, 4, 0, 0);
        setBlock(10, 71, 4, 0, 0);
        ticks(4);
        comparatorOut(5, 71, 5);
        snapshot();
        fill(1, 70, 1, 14, 76, 14, 0, 0);
        envReset(0, 300, 0.0F, 3);
        ticks(2);
        snapshot();

        // Hoppers. Placement: facing the opposite of the clicked side (never
        // up: a click on a block's bottom points down), a named hopper, and
        // one placed next to power (off: bit 8), switched on again.
        fill(1, 120, 1, 14, 135, 14, 0, 0);
        fill(1, 120, 1, 14, 120, 14, 1, 0);
        fill(1, 130, 1, 14, 130, 14, 1, 0);
        ticks(1);
        stand(1000 * 16 + 8, 100 * 16, 1000 * 16 + 8);
        use(154, 0, 2, 120, 2, 1, 8, 16, 8, 0.0F);
        fill(4, 122, 2, 4, 122, 2, 1, 0);
        use(154, 0, 4, 122, 2, 0, 8, 0, 8, 0.0F);
        fill(6, 121, 3, 6, 121, 3, 1, 0);
        use(154, 0, 6, 121, 3, 2, 8, 8, 0, 0.0F);
        fill(8, 121, 3, 8, 121, 3, 1, 0);
        use(154, 0, 8, 121, 3, 3, 8, 8, 16, 0.0F);
        fill(10, 121, 3, 10, 121, 3, 1, 0);
        use(154, 0, 10, 121, 3, 4, 0, 8, 8, 0.0F);
        fill(12, 121, 3, 12, 121, 3, 1, 0);
        use(154, 0, 12, 121, 3, 5, 16, 8, 8, 0.0F);
        useNamed(154, 0, 2, 120, 6, 1, 8, 16, 8, 0.0F);
        invHash(2, 121, 6);
        setBlock(5, 121, 6, 152, 0);
        use(154, 0, 4, 120, 6, 1, 8, 16, 8, 0.0F);
        snapshot();
        setBlock(5, 121, 6, 0, 0);
        snapshot();
        // Chains: A -> B -> C (down) -> a chest below, and three hoppers
        // stacked (each pulls from the one above while that one pushes into
        // it) ending in a chest: an item every 8 ticks, the cooldown set
        // by whoever filled a hopper, ticking in list order.
        setBlock(2, 121, 9, 154, 5);
        setBlock(3, 121, 9, 154, 5);
        setBlock(4, 121, 9, 154, 0);
        setBlock(4, 120, 9, 54, 0);
        setBlock(7, 124, 9, 154, 0);
        setBlock(7, 123, 9, 154, 0);
        setBlock(7, 122, 9, 154, 5);
        setBlock(8, 122, 9, 54, 0);
        hopperPut(2, 121, 9, 0, 4, 3, 0);
        hopperPut(2, 121, 9, 2, 3, 1, 0);
        hopperPut(7, 124, 9, 0, 4, 2, 0);
        hopperPut(7, 124, 9, 1, 3, 2, 0);
        for (int t = 0; t < 40; t++) {
            ticks(1);
            int[][] chain = {{2, 121, 9}, {3, 121, 9}, {4, 121, 9}, {7, 124, 9}, {7, 123, 9}, {7, 122, 9}};
            for (int[] h : chain) {
                invHash(h[0], h[1], h[2]);
                hopperCooldown(h[0], h[1], h[2]);
            }
        }
        invHash(4, 120, 9);
        invHash(8, 122, 9);
        // Pulling from above: a chest, a double chest (its upper half, at
        // x - 1, first), a furnace (the output, never the input nor coal in
        // the fuel slot), a furnace with a bucket in its fuel slot, and one
        // with both (the output first).
        setBlock(2, 122, 12, 54, 0);
        chestPut(2, 122, 12, 5, 4, 2, 0);
        chestPut(2, 122, 12, 20, 3, 1, 0);
        setBlock(2, 121, 12, 154, 4);
        setBlock(5, 122, 12, 54, 0);
        setBlock(6, 122, 12, 54, 0);
        chestPut(6, 122, 12, 3, 4, 1, 0);
        chestPut(5, 122, 12, 10, 3, 1, 0);
        setBlock(6, 121, 12, 154, 0);
        setBlock(9, 122, 12, 61, 0);
        furnacePut(9, 122, 12, 0, 3, 1, 0);
        furnacePut(9, 122, 12, 1, 263, 1, 0);
        furnacePut(9, 122, 12, 2, 265, 2, 0);
        setBlock(9, 121, 12, 154, 0);
        setBlock(11, 122, 12, 61, 0);
        furnacePut(11, 122, 12, 0, 3, 1, 0);
        furnacePut(11, 122, 12, 1, 325, 1, 0);
        setBlock(11, 121, 12, 154, 0);
        setBlock(13, 122, 12, 61, 0);
        furnacePut(13, 122, 12, 1, 325, 1, 0);
        furnacePut(13, 122, 12, 2, 265, 1, 0);
        setBlock(13, 121, 12, 154, 0);
        fill(13, 121, 13, 13, 121, 13, 1, 0);
        use(404, 0, 13, 121, 13, 1, 8, 16, 8, 0.0F);
        // A hopper with room for nothing in the chest above it (every slot
        // holds 63 dirt): the cobblestone taken out goes back.
        setBlock(4, 126, 12, 54, 0);
        chestPut(4, 126, 12, 0, 4, 5, 0);
        setBlock(4, 125, 12, 154, 0);
        for (int i = 0; i < 5; i++) hopperPut(4, 125, 12, i, 3, 63, 0);
        // Pushing into furnaces: from above into the input, from a side
        // into the fuel slot only (cobblestone stays, coal goes).
        setBlock(2, 124, 14, 61, 0);
        setBlock(2, 125, 14, 154, 0);
        hopperPut(2, 125, 14, 0, 15, 2, 0);
        setBlock(5, 124, 14, 61, 0);
        setBlock(6, 124, 14, 154, 4);
        hopperPut(6, 124, 14, 0, 4, 1, 0);
        hopperPut(6, 124, 14, 1, 263, 2, 0);
        // Full targets: a chest holding a sword in every slot (full by each
        // item's own limit), a furnace whose fuel slot is full, a chest
        // blocked from above (no inventory), and a full hopper under a chest
        // (it pulls nothing). A powered hopper moves nothing.
        setBlock(9, 124, 14, 54, 0);
        for (int i = 0; i < 27; i++) chestPut(9, 124, 14, i, 276, 1, 0);
        setBlock(10, 124, 14, 154, 4);
        hopperPut(10, 124, 14, 0, 3, 1, 0);
        setBlock(12, 124, 12, 61, 0);
        furnacePut(12, 124, 12, 1, 263, 64, 0);
        setBlock(13, 124, 12, 154, 4);
        hopperPut(13, 124, 12, 0, 263, 1, 0);
        setBlock(12, 123, 14, 54, 0);
        setBlock(12, 124, 14, 1, 0);
        setBlock(13, 123, 14, 154, 4);
        hopperPut(13, 123, 14, 0, 3, 1, 0);
        setBlock(13, 126, 9, 54, 0);
        chestPut(13, 126, 9, 0, 3, 5, 0);
        setBlock(13, 125, 9, 154, 0);
        for (int i = 0; i < 5; i++) hopperPut(13, 125, 9, i, 4, 64, 0);
        setBlock(11, 126, 9, 54, 0);
        chestPut(11, 126, 9, 0, 3, 5, 0);
        setBlock(11, 125, 9, 154, 0);
        setBlock(10, 125, 9, 152, 0);
        hopperPut(11, 125, 9, 0, 4, 1, 0);
        ticks(1);
        comparatorOut(13, 122, 13);
        ticks(8);
        invHash(13, 122, 12);
        comparatorOut(13, 122, 13);
        ticks(31);
        comparatorOut(13, 122, 13);
        int[][] pulls = {{2, 122, 12}, {2, 121, 12}, {5, 122, 12}, {6, 122, 12}, {6, 121, 12}, {9, 122, 12},
            {9, 121, 12}, {11, 122, 12}, {11, 121, 12}, {2, 124, 14}, {2, 125, 14}, {5, 124, 14},
            {6, 124, 14}, {9, 124, 14}, {10, 124, 14}, {12, 124, 12}, {13, 124, 12}, {12, 123, 14},
            {13, 123, 14}, {13, 126, 9}, {13, 125, 9}, {11, 126, 9}, {11, 125, 9}, {13, 122, 12},
            {13, 121, 12}, {4, 126, 12}, {4, 125, 12}};
        for (int[] p : pulls) invHash(p[0], p[1], p[2]);
        // Unpowered, it moves again.
        setBlock(10, 125, 9, 0, 0);
        ticks(9);
        invHash(11, 126, 9);
        invHash(11, 125, 9);
        snapshot();
        // A dropper filling a hopper (which then waits 8 ticks) that empties
        // into a chest below.
        use(158, 0, 10, 120, 6, 1, 8, 16, 8, 90.0F);
        setBlock(11, 121, 6, 154, 0);
        setBlock(11, 120, 6, 54, 0);
        dispenserPut(10, 121, 6, 0, 4, 2, 0);
        seedDispenser(10, 121, 6, 700);
        setBlock(10, 121, 7, 152, 0);
        for (int t = 0; t < 14; t++) {
            ticks(1);
            invHash(11, 121, 6);
            hopperCooldown(11, 121, 6);
        }
        setBlock(10, 121, 7, 0, 0);
        setBlock(10, 121, 7, 152, 0);
        for (int t = 0; t < 14; t++) {
            ticks(1);
            invHash(11, 121, 6);
            hopperCooldown(11, 121, 6);
        }
        invHash(10, 121, 6);
        invHash(11, 120, 6);
        // Item entities lying in the block above: a whole stack taken, part
        // of a stack taken (the rest stays on the ground), one on a powered
        // hopper (it falls into the bowl, out of reach even once the power
        // goes), one falling from above, and one on the border of two
        // hoppers (the first in the ticking list takes it, the other does
        // not see the dead entity).
        setBlock(2, 131, 11, 154, 0);
        setBlock(5, 131, 11, 154, 0);
        hopperPut(5, 131, 11, 0, 4, 60, 0);
        for (int i = 1; i < 5; i++) hopperPut(5, 131, 11, i, 3, 64, 0);
        setBlock(9, 131, 12, 152, 0);
        setBlock(9, 131, 11, 154, 0);
        setBlock(12, 131, 11, 154, 0);
        spawnItem(2 * 16 + 8, 132 * 16 + 4, 11 * 16 + 8, 4, 3, 0);
        spawnItem(5 * 16 + 8, 132 * 16 + 4, 11 * 16 + 8, 4, 10, 0);
        spawnItem(9 * 16 + 8, 132 * 16 + 4, 11 * 16 + 8, 4, 2, 0);
        spawnItem(12 * 16 + 8, 134 * 16, 11 * 16 + 8, 3, 1, 0);
        setBlock(2, 131, 13, 154, 0);
        setBlock(3, 131, 13, 154, 0);
        spawnItem(3 * 16, 132 * 16 + 4, 13 * 16 + 8, 12, 2, 0);
        setBlock(6, 131, 13, 154, 0);
        hopperPut(6, 131, 13, 0, 332, 10, 0);
        for (int i = 1; i < 5; i++) hopperPut(6, 131, 13, i, 3, 64, 0);
        spawnItem(6 * 16 + 8, 132 * 16 + 4, 13 * 16 + 8, 332, 10, 0);
        for (int t = 0; t < 12; t++) {
            ticks(1);
            invHash(2, 131, 11);
            invHash(5, 131, 11);
            invHash(9, 131, 11);
            invHash(12, 131, 11);
            invHash(2, 131, 13);
            invHash(3, 131, 13);
            invHash(6, 131, 13);
            checkItems();
        }
        setBlock(9, 131, 12, 0, 0);
        ticks(10);
        invHash(9, 131, 11);
        checkItems();
        // Comparators: a hopper's fullness, a hopper emptying into a chest,
        // one read through a stone block; breaking hoppers with their
        // contents (the block's own Random) and an empty one.
        setBlock(3, 131, 3, 154, 0);
        use(404, 0, 3, 130, 4, 1, 8, 16, 8, 0.0F);
        hopperPut(3, 131, 3, 0, 4, 64, 0);
        hopperPut(3, 131, 3, 1, 4, 17, 0);
        hopperPut(3, 131, 3, 2, 267, 1, 30);
        ticks(4);
        comparatorOut(3, 131, 4);
        setBlock(6, 131, 3, 154, 5);
        setBlock(7, 131, 3, 54, 0);
        use(404, 0, 6, 130, 4, 1, 8, 16, 8, 0.0F);
        hopperPut(6, 131, 3, 0, 267, 1, 0);
        hopperPut(6, 131, 3, 1, 4, 1, 0);
        for (int t = 0; t < 20; t++) {
            ticks(1);
            comparatorOut(6, 131, 4);
        }
        setBlock(10, 131, 3, 154, 0);
        fill(10, 131, 4, 10, 131, 4, 1, 0);
        use(404, 0, 10, 130, 5, 1, 8, 16, 8, 0.0F);
        hopperPut(10, 131, 3, 0, 4, 64, 0);
        ticks(4);
        comparatorOut(10, 131, 5);
        seedHopperBlock(99);
        harvest(3, 131, 3);
        ticks(4);
        comparatorOut(3, 131, 4);
        seedHopperBlock(98);
        harvest(10, 131, 3);
        ticks(4);
        comparatorOut(10, 131, 5);
        seedHopperBlock(97);
        harvest(2, 131, 11);
        harvest(12, 131, 11);
        snapshot();
        fill(1, 120, 1, 14, 135, 14, 0, 0);
        ticks(2);
        snapshot();

        // NBT round trips for TileEntityComparator, TileEntityDaylightDetector, TileEntityNote.
        TileEntityComparator nbtComp = new TileEntityComparator();
        nbtComp.xCoord = 3; nbtComp.yCoord = 64; nbtComp.zCoord = -2;
        nbtComp.setOutputSignal(9);
        NBTTagCompound ctag = new NBTTagCompound();
        nbtComp.writeToNBT(ctag);
        ByteArrayOutputStream cnbtBytes = new ByteArrayOutputStream();
        CompressedStreamTools.write(ctag, new DataOutputStream(cnbtBytes));
        StringBuilder chex2 = new StringBuilder();
        for (byte b : cnbtBytes.toByteArray()) chex2.append(String.format("%02x", b & 0xff));
        String comparatorNbtHex = chex2.toString();

        TileEntityDaylightDetector nbtDl = new TileEntityDaylightDetector();
        nbtDl.xCoord = 7; nbtDl.yCoord = 70; nbtDl.zCoord = 11;
        NBTTagCompound dtag = new NBTTagCompound();
        nbtDl.writeToNBT(dtag);
        ByteArrayOutputStream dnbtBytes = new ByteArrayOutputStream();
        CompressedStreamTools.write(dtag, new DataOutputStream(dnbtBytes));
        StringBuilder dhex = new StringBuilder();
        for (byte b : dnbtBytes.toByteArray()) dhex.append(String.format("%02x", b & 0xff));
        String daylightNbtHex = dhex.toString();

        TileEntityNote nbtNote = new TileEntityNote();
        nbtNote.xCoord = -4; nbtNote.yCoord = 65; nbtNote.zCoord = 8;
        nbtNote.note = 17;
        NBTTagCompound ntag = new NBTTagCompound();
        nbtNote.writeToNBT(ntag);
        ByteArrayOutputStream nnbtBytes = new ByteArrayOutputStream();
        CompressedStreamTools.write(ntag, new DataOutputStream(nnbtBytes));
        StringBuilder nhex = new StringBuilder();
        for (byte b : nnbtBytes.toByteArray()) nhex.append(String.format("%02x", b & 0xff));
        String noteNbtHex = nhex.toString();

        String[] jukeboxNbtHex = new String[3];
        {
            net.minecraft.block.BlockJukebox.TileEntityJukebox jb = new net.minecraft.block.BlockJukebox.TileEntityJukebox();
            jb.xCoord = 12; jb.yCoord = 70; jb.zCoord = -3;
            jb.func_145857_a(new ItemStack(Item.getItemById(2262), 1, 0));
            NBTTagCompound full = new NBTTagCompound();
            jb.writeToNBT(full);
            NBTTagCompound legacy = new NBTTagCompound();
            legacy.setString("id", "RecordPlayer");
            legacy.setInteger("x", 12); legacy.setInteger("y", 70); legacy.setInteger("z", -3);
            legacy.setInteger("Record", 2263);
            net.minecraft.block.BlockJukebox.TileEntityJukebox jl = new net.minecraft.block.BlockJukebox.TileEntityJukebox();
            jl.readFromNBT(legacy);
            NBTTagCompound rewritten = new NBTTagCompound();
            jl.writeToNBT(rewritten);
            NBTTagCompound[] tags = {full, legacy, rewritten};
            for (int i = 0; i < 3; i++) {
                ByteArrayOutputStream jbytes = new ByteArrayOutputStream();
                CompressedStreamTools.write(tags[i], new DataOutputStream(jbytes));
                StringBuilder jhex = new StringBuilder();
                for (byte b : jbytes.toByteArray()) jhex.append(String.format("%02x", b & 0xff));
                jukeboxNbtHex[i] = jhex.toString();
            }
        }
        // TileEntityDispenser / TileEntityDropper NBT: a named dispenser, a
        // dropper, and a dropper tag with an empty CustomName read and
        // written again (an empty name is still a custom one).
        String[] dispenserNbtHex = new String[4];
        boolean dispenserEmptyNameCustom;
        {
            net.minecraft.tileentity.TileEntityDispenser d = new net.minecraft.tileentity.TileEntityDispenser();
            d.xCoord = 4; d.yCoord = 80; d.zCoord = -7;
            d.func_146018_a("Trap Box");
            d.setInventorySlotContents(0, new ItemStack(Item.getItemById(4), 64, 0));
            d.setInventorySlotContents(4, new ItemStack(Item.getItemById(262), 16, 0));
            d.setInventorySlotContents(8, new ItemStack(Item.getItemById(373), 1, 16385));
            NBTTagCompound t0 = new NBTTagCompound();
            d.writeToNBT(t0);
            net.minecraft.tileentity.TileEntityDropper r = new net.minecraft.tileentity.TileEntityDropper();
            r.xCoord = -1; r.yCoord = 5; r.zCoord = 300;
            r.setInventorySlotContents(3, new ItemStack(Item.getItemById(5), 7, 2));
            NBTTagCompound t1 = new NBTTagCompound();
            r.writeToNBT(t1);
            NBTTagCompound in = new NBTTagCompound();
            in.setString("id", "Dropper");
            in.setInteger("x", 1); in.setInteger("y", 2); in.setInteger("z", 3);
            in.setString("CustomName", "");
            in.setTag("Items", new net.minecraft.nbt.NBTTagList());
            net.minecraft.tileentity.TileEntityDropper r2 = new net.minecraft.tileentity.TileEntityDropper();
            r2.readFromNBT(in);
            NBTTagCompound t3 = new NBTTagCompound();
            r2.writeToNBT(t3);
            dispenserEmptyNameCustom = r2.isCustomInventoryName();
            dispenserNbtHex[0] = nbtHex(t0);
            dispenserNbtHex[1] = nbtHex(t1);
            dispenserNbtHex[2] = nbtHex(in);
            dispenserNbtHex[3] = nbtHex(t3);
        }
        // TileEntityHopper NBT: a named hopper with items and a cooldown, a
        // new hopper (cooldown -1), and a tag with an empty CustomName and no
        // TransferCooldown read and written again (an empty name is not a
        // custom one, so it is not written back).
        String[] hopperNbtHex = new String[4];
        boolean hopperEmptyNameCustom;
        {
            net.minecraft.tileentity.TileEntityHopper h = new net.minecraft.tileentity.TileEntityHopper();
            h.xCoord = 4; h.yCoord = 80; h.zCoord = -7;
            h.func_145886_a("Trap Box");
            h.setInventorySlotContents(0, new ItemStack(Item.getItemById(4), 64, 0));
            h.setInventorySlotContents(4, new ItemStack(Item.getItemById(262), 16, 0));
            h.setTransferCooldown(5);
            NBTTagCompound t0 = new NBTTagCompound();
            h.writeToNBT(t0);
            net.minecraft.tileentity.TileEntityHopper n = new net.minecraft.tileentity.TileEntityHopper();
            n.xCoord = -1; n.yCoord = 5; n.zCoord = 300;
            NBTTagCompound t1 = new NBTTagCompound();
            n.writeToNBT(t1);
            NBTTagCompound in = new NBTTagCompound();
            in.setString("id", "Hopper");
            in.setInteger("x", 1); in.setInteger("y", 2); in.setInteger("z", 3);
            in.setString("CustomName", "");
            net.minecraft.nbt.NBTTagList items = new net.minecraft.nbt.NBTTagList();
            NBTTagCompound dirt = new NBTTagCompound();
            dirt.setByte("Slot", (byte) 2);
            new ItemStack(Item.getItemById(3), 3, 0).writeToNBT(dirt);
            items.appendTag(dirt);
            in.setTag("Items", items);
            net.minecraft.tileentity.TileEntityHopper h2 = new net.minecraft.tileentity.TileEntityHopper();
            h2.readFromNBT(in);
            NBTTagCompound t3 = new NBTTagCompound();
            h2.writeToNBT(t3);
            hopperEmptyNameCustom = h2.isCustomInventoryName();
            hopperNbtHex[0] = nbtHex(t0);
            hopperNbtHex[1] = nbtHex(t1);
            hopperNbtHex[2] = nbtHex(in);
            hopperNbtHex[3] = nbtHex(t3);
        }
        String[] potNbtHex = new String[2];
        for (int i = 0; i < 2; i++) {
            net.minecraft.tileentity.TileEntityFlowerPot nbtPot = i == 0
                ? new net.minecraft.tileentity.TileEntityFlowerPot(Item.getItemFromBlock(net.minecraft.init.Blocks.red_flower), 5)
                : new net.minecraft.tileentity.TileEntityFlowerPot(null, 0);
            nbtPot.xCoord = -9; nbtPot.yCoord = 66; nbtPot.zCoord = 30;
            NBTTagCompound ptag = new NBTTagCompound();
            nbtPot.writeToNBT(ptag);
            ByteArrayOutputStream pnbtBytes = new ByteArrayOutputStream();
            CompressedStreamTools.write(ptag, new DataOutputStream(pnbtBytes));
            StringBuilder phex = new StringBuilder();
            for (byte b : pnbtBytes.toByteArray()) phex.append(String.format("%02x", b & 0xff));
            potNbtHex[i] = phex.toString();
        }

        // TileEntitySign NBT: written by a sign; and read from a tag with
        // long lines, a missing line and an int line, then written again.
        net.minecraft.tileentity.TileEntitySign nbtSign = new net.minecraft.tileentity.TileEntitySign();
        nbtSign.xCoord = -9; nbtSign.yCoord = 66; nbtSign.zCoord = 30;
        nbtSign.signText = new String[] {"Hello", "\u00a7cRed \u00a7lbold", "\u041f\u0440\u0438\u0432\u0435\u0442 \u2603", "\ud83d\ude00 smile"};
        NBTTagCompound stag = new NBTTagCompound();
        nbtSign.writeToNBT(stag);
        String signWrittenHex = nbtHex(stag);
        NBTTagCompound sin = new NBTTagCompound();
        sin.setString("id", "Sign");
        sin.setInteger("x", 100); sin.setInteger("y", 3); sin.setInteger("z", -200);
        sin.setString("Text1", "0123456789abcdefghij");
        sin.setString("Text2", "\u00a7a\u00a7b\u00a7c\u00a7d\u00a7e\u00a7f\u00a70\u00a71\u00a72");
        sin.setInteger("Text4", 12);
        String signInHex = nbtHex(sin);
        net.minecraft.tileentity.TileEntitySign readSign = new net.minecraft.tileentity.TileEntitySign();
        readSign.readFromNBT(sin);
        NBTTagCompound sout = new NBTTagCompound();
        readSign.writeToNBT(sout);
        String signOutHex = nbtHex(sout);
        String readEditable = readSign.getIsEditable() ? "true" : "false";

        // processUpdateSign's line check, and ChatAllowedCharacters over
        // every char.
        String[] signLines = {"", "Hello", "\u00a7cRed", "tab\there", "del\u007f", "nul\u0000", "~`|\\\"<>*?:/",
            "0123456789abcde", "0123456789abcdef", "\ud83d\ude00\ud83d\ude00\ud83d\ude00\ud83d\ude00\ud83d\ude00\ud83d\ude00\ud83d\ude00",
            "\ud83d\ude00\ud83d\ude00\ud83d\ude00\ud83d\ude00\ud83d\ude00\ud83d\ude00\ud83d\ude00\ud83d\ude00",
            "\u041f\u0440\u0438\u0432\u0435\u0442 \u2603", "\u00a0nbsp", "a\u00a7", "\u001f"};
        StringBuilder lineVecs = new StringBuilder();
        for (String line : signLines) {
            boolean ok = true;
            if (line.length() > 15) ok = false;
            else for (int i = 0; i < line.length(); i++)
                if (!net.minecraft.util.ChatAllowedCharacters.isAllowedCharacter(line.charAt(i))) ok = false;
            lineVecs.append("    (").append(rustStr(line)).append(", ").append(rustStr(ok ? line : "!?")).append("),\n");
        }
        StringBuilder refused = new StringBuilder();
        for (int c = 0; c < 65536; c++)
            if (!net.minecraft.util.ChatAllowedCharacters.isAllowedCharacter((char) c)) refused.append(c).append(", ");

        StringBuilder out = new StringBuilder();
        out.append("// Generated by tools/golden-java/McWorldLightGolden.java from the vanilla 1.7.10\n");
        out.append("// World/Chunk lighting code. Do not edit.\n\n");
        out.append("/// The script: operation name and up to 12 integer arguments.\n");
        out.append("pub const OPS: &[(&str, [i32; 12])] = &[\n").append(ops).append("];\n\n");
        out.append("/// Per snapshot, the state hash of chunks (-2..=2) x (-2..=2), x-major.\n");
        out.append("pub const SNAPSHOTS: &[[u64; 25]] = &[\n").append(snaps).append("];\n\n");
        out.append("/// Vanilla-written `TileEntityChest` NBT (uncompressed).\n");
        out.append("pub const CHEST_NBT_HEX: &str = \"").append(chestNbtHex).append("\";\n");
        out.append("/// Vanilla-written `TileEntityFurnace` NBT (uncompressed).\n");
        out.append("pub const FURNACE_NBT_HEX: &str = \"").append(furnaceNbtHex).append("\";\n");
        out.append("/// Vanilla-written `TileEntityComparator` NBT (uncompressed).\n");
        out.append("pub const COMPARATOR_NBT_HEX: &str = \"").append(comparatorNbtHex).append("\";\n");
        out.append("/// Vanilla-written `TileEntityDaylightDetector` NBT (uncompressed).\n");
        out.append("pub const DAYLIGHT_NBT_HEX: &str = \"").append(daylightNbtHex).append("\";\n");
        out.append("/// Vanilla-written `TileEntityNote` NBT (uncompressed).\n");
        out.append("pub const NOTE_NBT_HEX: &str = \"").append(noteNbtHex).append("\";\n");
        out.append("/// Vanilla-written `TileEntityJukebox` NBT (uncompressed): with record 2262, a legacy Record-only tag (2263), and that tag read and written again.\n");
        out.append("pub const JUKEBOX_NBT_HEX: [&str; 3] = [\"").append(jukeboxNbtHex[0]).append("\", \"").append(jukeboxNbtHex[1]).append("\", \"").append(jukeboxNbtHex[2]).append("\"];\n");
        out.append("/// Vanilla-written `TileEntityDispenser` / `TileEntityDropper` NBT (uncompressed): a named dispenser, a dropper,\n");
        out.append("/// a dropper tag with an empty `CustomName`, and that tag read and written again.\n");
        out.append("pub const DISPENSER_NBT_HEX: [&str; 4] = [\"").append(dispenserNbtHex[0]).append("\", \"").append(dispenserNbtHex[1])
            .append("\", \"").append(dispenserNbtHex[2]).append("\", \"").append(dispenserNbtHex[3]).append("\"];\n");
        out.append("pub const DISPENSER_EMPTY_NAME_CUSTOM: bool = ").append(dispenserEmptyNameCustom ? "true" : "false").append(";\n");
        out.append("/// Vanilla-written `TileEntityHopper` NBT (uncompressed): a named hopper with a cooldown, a new hopper,\n");
        out.append("/// a tag with an empty `CustomName` and no `TransferCooldown`, and that tag read and written again.\n");
        out.append("pub const HOPPER_NBT_HEX: [&str; 4] = [\"").append(hopperNbtHex[0]).append("\", \"").append(hopperNbtHex[1])
            .append("\", \"").append(hopperNbtHex[2]).append("\", \"").append(hopperNbtHex[3]).append("\"];\n");
        out.append("pub const HOPPER_EMPTY_NAME_CUSTOM: bool = ").append(hopperEmptyNameCustom ? "true" : "false").append(";\n");
        out.append("/// Vanilla-written `TileEntityFlowerPot` NBT (uncompressed): a red flower 5, then an empty pot.\n");
        out.append("pub const FLOWER_POT_NBT_HEX: [&str; 2] = [\"").append(potNbtHex[0]).append("\", \"").append(potNbtHex[1]).append("\"];\n");
        out.append("/// Vanilla-written `TileEntitySign` NBT (uncompressed): a sign's own, then a tag read by\n");
        out.append("/// `readFromNBT` and that sign's `writeToNBT` (and whether it is still editable).\n");
        out.append("pub const SIGN_NBT_HEX: [&str; 3] = [\"").append(signWrittenHex).append("\", \"").append(signInHex)
            .append("\", \"").append(signOutHex).append("\"];\n");
        out.append("pub const SIGN_READ_EDITABLE: bool = ").append(readEditable).append(";\n");
        out.append("/// `processUpdateSign`'s line check: a line and what the sign takes.\n");
        out.append("pub const SIGN_LINES: &[(&str, &str)] = &[\n").append(lineVecs).append("];\n");
        out.append("/// The chars `ChatAllowedCharacters.isAllowedCharacter` refuses.\n");
        out.append("pub const CHAT_REFUSED_CHARS: &[u16] = &[").append(refused).append("];\n");
        Files.write(new File(args[0]).toPath(), out.toString().getBytes(StandardCharsets.UTF_8));
        System.out.println("wrote " + args[0] + " (" + snapshotCount + " snapshots)");
    }
}
