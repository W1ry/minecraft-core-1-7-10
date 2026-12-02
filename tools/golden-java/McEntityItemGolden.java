// Golden-vector generator for item entities: real EntityItems in a real
// World (in-memory chunks), ticked with World.updateEntities. Covers
// gravity and bouncing, friction (stone, ice, packed ice, soul sand),
// merging (equal stacks, sub-types, tags, the stack limit), water currents,
// lava, fire and a cauldron putting it out, cactus, cobweb, items stuck in
// blocks (pushOutOfBlocks), the void and despawning; and experience orbs
// (gravity, bounce, ice, water, lava, flying to a player within eight
// blocks, despawning). Writes Rust source to
// args[0]:
//
//   crates/mc-world/tests/golden/entity_item_vectors.rs
//
// See tools/golden-java/README.md for the build/run commands.

import java.io.*;
import java.lang.reflect.Field;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.*;

import net.minecraft.block.Block;
import net.minecraft.entity.Entity;
import net.minecraft.entity.EnumCreatureType;
import net.minecraft.entity.item.EntityItem;
import net.minecraft.entity.player.EntityPlayer;
import net.minecraft.init.Bootstrap;
import net.minecraft.item.Item;
import net.minecraft.item.ItemStack;
import net.minecraft.nbt.CompressedStreamTools;
import net.minecraft.nbt.NBTTagCompound;
import net.minecraft.profiler.Profiler;
import net.minecraft.util.IProgressUpdate;
import net.minecraft.world.ChunkPosition;
import net.minecraft.world.IWorldAccess;
import net.minecraft.world.World;
import net.minecraft.world.WorldProvider;
import net.minecraft.world.WorldSettings;
import net.minecraft.world.WorldType;
import net.minecraft.world.chunk.Chunk;
import net.minecraft.world.chunk.EmptyChunk;
import net.minecraft.world.chunk.IChunkProvider;
import net.minecraft.world.chunk.storage.ExtendedBlockStorage;
import net.minecraft.world.storage.SaveHandlerMP;

public class McEntityItemGolden {
    static final StringBuilder fills = new StringBuilder();
    static final StringBuilder puts = new StringBuilder();
    static final StringBuilder spawns = new StringBuilder();
    static final StringBuilder hashes = new StringBuilder();
    static final StringBuilder sounds = new StringBuilder();
    static final StringBuilder finals = new StringBuilder();
    static final StringBuilder orbs = new StringBuilder();
    static int tick = 0;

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
        }
        protected IChunkProvider createChunkProvider() { return new Provider(this); }
        protected int getRenderDistanceChunks() { return 10; }
        public Entity getEntityByID(int id) { return null; }
        Provider provider() { return (Provider) this.chunkProvider; }
    }

    static TestWorld world;
    static final Map<Entity, Integer> index = new IdentityHashMap<>();
    static Field randField, fireField, uuidField, healthField, orbHealthField;

    static void raw(int x, int y, int z, int id, int meta) {
        Chunk c = world.provider().chunks.get(Provider.key(x >> 4, z >> 4));
        ExtendedBlockStorage[] a = c.getBlockStorageArray();
        if (a[y >> 4] == null) a[y >> 4] = new ExtendedBlockStorage(y >> 4 << 4, true);
        a[y >> 4].setExtBlockID(x & 15, y & 15, z & 15, Block.getBlockById(id));
        a[y >> 4].setExtBlockMetadata(x & 15, y & 15, z & 15, meta);
    }

    static void fill(int x0, int y0, int z0, int x1, int y1, int z1, int id, int meta) {
        for (int x = x0; x <= x1; x++)
            for (int y = y0; y <= y1; y++)
                for (int z = z0; z <= z1; z++) raw(x, y, z, id, meta);
        fills.append("    (").append(x0).append(", ").append(y0).append(", ").append(z0).append(", ").append(x1)
            .append(", ").append(y1).append(", ").append(z1).append(", ").append(id).append(", ").append(meta).append("),\n");
    }

    static void put(int x, int y, int z, int id, int meta) {
        raw(x, y, z, id, meta);
        puts.append("    (").append(x).append(", ").append(y).append(", ").append(z).append(", ")
            .append(id).append(", ").append(meta).append("),\n");
    }

    static String hex(double d) { return "0x" + Long.toHexString(Double.doubleToRawLongBits(d)); }
    static String hexf(float f) { return "0x" + Integer.toHexString(Float.floatToRawIntBits(f)); }

    /** Spawns an item with a fixed motion, yaw, seed and fields. tagK < 0: no tag. */
    static void spawn(double x, double y, double z, double mx, double my, double mz, int item, int count, int damage,
                      int tagK, int age, int delay) throws Exception {
        int i = index.size();
        ItemStack stack = new ItemStack(Item.getItemById(item), count, damage);
        if (tagK >= 0) {
            NBTTagCompound t = new NBTTagCompound();
            t.setInteger("k", tagK);
            stack.setTagCompound(t);
        }
        EntityItem e = new EntityItem(world, x, y, z, stack);
        e.motionX = mx;
        e.motionY = my;
        e.motionZ = mz;
        e.rotationYaw = 10.0F * (i % 36);
        e.age = age;
        e.delayBeforeCanPickup = delay;
        long seed = 1000L + i;
        ((Random) randField.get(e)).setSeed(seed);
        uuidField.set(e, new UUID(seed, -seed));
        index.put(e, i);
        if (!world.spawnEntityInWorld(e)) throw new IllegalStateException("spawn " + i);
        spawns.append("    (").append(tick).append(", [").append(hex(x)).append(", ").append(hex(y)).append(", ").append(hex(z))
            .append("], [").append(hex(mx)).append(", ").append(hex(my)).append(", ").append(hex(mz)).append("], ")
            .append(item).append(", ").append(count).append(", ").append(damage).append(", ").append(tagK).append(", ")
            .append(age).append(", ").append(delay).append("),\n");
    }

    /** Spawns an experience orb with entity id = its index, a fixed motion,
     *  yaw, seed and age. */
    static void orb(double x, double y, double z, double mx, double my, double mz, int value, int age) throws Exception {
        int i = index.size();
        net.minecraft.entity.item.EntityXPOrb e = new net.minecraft.entity.item.EntityXPOrb(world, x, y, z, value);
        e.setEntityId(i);
        e.motionX = mx;
        e.motionY = my;
        e.motionZ = mz;
        e.rotationYaw = 10.0F * (i % 36);
        e.xpOrbAge = age;
        long seed = 1000L + i;
        ((Random) randField.get(e)).setSeed(seed);
        uuidField.set(e, new UUID(seed, -seed));
        index.put(e, i);
        if (!world.spawnEntityInWorld(e)) throw new IllegalStateException("orb " + i);
        orbs.append("    (").append(tick).append(", ").append(i).append(", [").append(hex(x)).append(", ").append(hex(y))
            .append(", ").append(hex(z)).append("], [").append(hex(mx)).append(", ").append(hex(my)).append(", ")
            .append(hex(mz)).append("], ").append(value).append(", ").append(age).append("),\n");
    }

    static long fnv(long h, long v, int bytes) {
        for (int i = bytes - 1; i >= 0; i--) { h ^= (v >>> (i * 8)) & 0xff; h *= 0x100000001b3L; }
        return h;
    }

    static long state() throws Exception {
        long h = 0xcbf29ce484222325L;
        for (Object o : world.loadedEntityList) {
            if (o instanceof net.minecraft.entity.item.EntityXPOrb) {
                net.minecraft.entity.item.EntityXPOrb e = (net.minecraft.entity.item.EntityXPOrb) o;
                h = fnv(h, index.get(e), 4);
                for (double d : new double[] {e.posX, e.posY, e.posZ, e.motionX, e.motionY, e.motionZ})
                    h = fnv(h, Double.doubleToRawLongBits(d), 8);
                h = fnv(h, (e.onGround ? 1 : 0) | (e.isDead ? 2 : 0) | (e.noClip ? 4 : 0) | (e.isCollidedHorizontally ? 8 : 0), 1);
                h = fnv(h, e.xpOrbAge, 4);
                h = fnv(h, e.field_70532_c, 4);
                h = fnv(h, e.getXpValue(), 4);
                h = fnv(h, orbHealthField.getInt(e), 4);
                h = fnv(h, fireField.getInt(e), 4);
                h = fnv(h, e.ticksExisted, 4);
                h = fnv(h, e.xpColor, 4);
                h = fnv(h, Float.floatToRawIntBits(e.fallDistance), 4);
                continue;
            }
            EntityItem e = (EntityItem) o;
            h = fnv(h, index.get(e), 4);
            for (double d : new double[] {e.posX, e.posY, e.posZ, e.motionX, e.motionY, e.motionZ})
                h = fnv(h, Double.doubleToRawLongBits(d), 8);
            h = fnv(h, (e.onGround ? 1 : 0) | (e.isDead ? 2 : 0) | (e.noClip ? 4 : 0) | (e.isCollidedHorizontally ? 8 : 0), 1);
            h = fnv(h, e.age, 4);
            h = fnv(h, e.delayBeforeCanPickup, 4);
            h = fnv(h, e.getEntityItem().stackSize, 4);
            h = fnv(h, healthField.getInt(e), 4);
            h = fnv(h, fireField.getInt(e), 4);
            h = fnv(h, e.ticksExisted, 4);
            h = fnv(h, Float.floatToRawIntBits(e.fallDistance), 4);
        }
        return h;
    }

    static void run(int n) throws Exception {
        for (int i = 0; i < n; i++) {
            tick++;
            world.updateEntities();
            hashes.append("    0x").append(Long.toHexString(state())).append(",\n");
        }
    }

    public static void main(String[] args) throws Exception {
        Bootstrap.register();
        world = new TestWorld();
        randField = Entity.class.getDeclaredField("rand");
        fireField = Entity.class.getDeclaredField("fire");
        uuidField = Entity.class.getDeclaredField("entityUniqueID");
        healthField = EntityItem.class.getDeclaredField("health");
        orbHealthField = net.minecraft.entity.item.EntityXPOrb.class.getDeclaredField("xpOrbHealth");
        for (Field f : new Field[] {randField, fireField, uuidField, healthField, orbHealthField}) f.setAccessible(true);
        world.addWorldAccess(new IWorldAccess() {
            public void markBlockForUpdate(int x, int y, int z) {}
            public void markBlockForRenderUpdate(int x, int y, int z) {}
            public void markBlockRangeForRenderUpdate(int a, int b, int c, int d, int e, int f) {}
            public void playSound(String name, double x, double y, double z, float volume, float pitch) {
                sounds.append("    (").append(tick).append(", \"").append(name).append("\", [").append(hex(x)).append(", ")
                    .append(hex(y)).append(", ").append(hex(z)).append("], ").append(hexf(volume)).append(", ")
                    .append(hexf(pitch)).append("),\n");
            }
            public void playSoundToNearExcept(EntityPlayer p, String n, double x, double y, double z, float v, float pi) {}
            public void spawnParticle(String n, double a, double b, double c, double d, double e, double f) {}
            public void onEntityCreate(Entity e) {}
            public void onEntityDestroy(Entity e) {}
            public void playRecord(String n, int x, int y, int z) {}
            public void broadcastSound(int a, int b, int c, int d, int e) {}
            public void playAuxSFX(EntityPlayer p, int a, int b, int c, int d, int e) {}
            public void destroyBlockPartially(int a, int b, int c, int d, int e) {}
            public void onStaticEntitiesChanged() {}
        });
        for (int cx = -3; cx <= 8; cx++)
            for (int cz = -3; cz <= 8; cz++)
                world.provider().chunks.put(Provider.key(cx, cz), new Chunk(world, cx, cz));

        // Stone floor, top at y = 5.
        fill(0, 4, 0, 95, 4, 95, 1, 0);
        // Ice and packed ice lanes.
        fill(12, 4, 2, 40, 4, 2, 79, 0);
        fill(12, 4, 4, 40, 4, 4, 174, 0);
        // Water channel along x at z = 10 (levels 0..7, then falling water).
        fill(40, 5, 9, 49, 5, 9, 1, 0);
        fill(40, 5, 11, 49, 5, 11, 1, 0);
        put(39, 5, 10, 1, 0);
        for (int i = 0; i < 8; i++) put(40 + i, 5, 10, 8, i);
        put(48, 5, 10, 8, 8);
        put(49, 5, 10, 1, 0);
        // A still pool.
        fill(40, 5, 14, 44, 5, 16, 9, 0);
        // Lava.
        put(55, 5, 10, 11, 0);
        // Fire above the floor and a full cauldron beside it.
        put(35, 6, 30, 51, 0);
        put(36, 5, 30, 118, 3);
        put(35, 6, 34, 51, 0);
        put(36, 5, 34, 118, 2);
        // Fire right above cauldrons: an item falling through catches fire
        // and lands in the water.
        put(46, 6, 30, 51, 0);
        put(46, 5, 30, 118, 3);
        put(50, 6, 30, 51, 0);
        put(50, 5, 30, 118, 1);
        // Cactus, cobweb, soul sand.
        put(60, 5, 2, 81, 0);
        put(64, 5, 2, 30, 0);
        put(64, 6, 2, 30, 0);
        fill(68, 4, 2, 72, 4, 2, 88, 0);
        // Blocks to get stuck in: stone, a slab, stairs.
        put(10, 5, 20, 1, 0);
        put(14, 5, 20, 44, 0);
        put(18, 5, 20, 53, 0);
        fill(22, 5, 19, 24, 7, 21, 1, 0);
        // A hole to the void.
        put(75, 4, 75, 0, 0);

        // Merging: equal stacks, sub-types, the stack limit, tags.
        spawn(2.5, 6.0, 2.5, 0.0, 0.2, 0.0, 3, 1, 0, -1, 0, 10);
        spawn(2.7, 6.0, 2.6, 0.02, 0.2, 0.0, 3, 1, 0, -1, 0, 10);
        spawn(3.0, 6.0, 2.4, -0.03, 0.2, 0.01, 3, 2, 0, -1, 0, 10);
        spawn(5.5, 6.0, 5.5, 0.0, 0.0, 0.0, 35, 1, 1, -1, 0, 0);
        spawn(5.6, 6.0, 5.6, 0.0, 0.0, 0.0, 35, 1, 2, -1, 0, 0);
        spawn(8.5, 6.0, 8.5, 0.0, 0.0, 0.0, 4, 40, 0, -1, 0, 0);
        spawn(8.6, 6.0, 8.5, 0.0, 0.0, 0.0, 4, 40, 0, -1, 0, 0);
        spawn(8.5, 6.0, 8.7, 0.0, 0.0, 0.0, 4, 20, 0, -1, 100, 40);
        spawn(2.5, 6.0, 6.5, 0.0, 0.0, 0.0, 3, 1, 0, 7, 0, 0);
        spawn(2.6, 6.0, 6.6, 0.0, 0.0, 0.0, 3, 1, 0, 7, 0, 0);
        spawn(2.7, 6.0, 6.5, 0.0, 0.0, 0.0, 3, 1, 0, 8, 0, 0);
        spawn(2.6, 6.0, 6.4, 0.0, 0.0, 0.0, 3, 1, 0, -1, 0, 0);
        // Friction: stone, ice, packed ice, soul sand.
        spawn(12.5, 5.2, 0.5, 0.4, 0.0, 0.0, 264, 1, 0, -1, 0, 0);
        spawn(12.5, 5.2, 2.5, 0.4, 0.0, 0.0, 264, 1, 0, -1, 0, 0);
        spawn(12.5, 5.2, 4.5, 0.4, 0.0, 0.0, 264, 1, 0, -1, 0, 0);
        spawn(68.5, 5.2, 2.5, 0.3, 0.0, 0.0, 264, 1, 0, -1, 0, 0);
        // Water.
        spawn(40.5, 6.0, 10.5, 0.0, 0.0, 0.0, 280, 1, 0, -1, 0, 0);
        spawn(44.5, 7.0, 10.5, 0.0, 0.0, 0.0, 280, 1, 0, -1, 0, 0);
        spawn(42.5, 6.5, 15.5, 0.0, 0.0, 0.0, 280, 1, 0, -1, 0, 0);
        // Lava, fire then cauldrons.
        spawn(55.5, 6.5, 10.5, 0.0, 0.0, 0.0, 280, 1, 0, -1, 0, 0);
        spawn(35.5, 6.3, 30.5, 0.2, 0.15, 0.0, 280, 1, 0, -1, 0, 0);
        spawn(35.5, 6.3, 34.5, 0.15, 0.2, 0.0, 280, 1, 0, -1, 0, 0);
        spawn(46.5, 9.0, 30.5, 0.0, -0.9, 0.0, 280, 1, 0, -1, 0, 0);
        spawn(50.5, 8.6, 30.5, 0.0, -0.7, 0.0, 280, 1, 0, -1, 0, 0);
        // Cactus, cobweb.
        spawn(59.3, 5.5, 2.5, 0.2, 0.0, 0.0, 280, 1, 0, -1, 0, 0);
        spawn(64.5, 7.5, 2.5, 0.0, 0.0, 0.0, 280, 1, 0, -1, 0, 0);
        // Stuck in blocks.
        spawn(10.2, 5.5, 20.5, 0.0, 0.0, 0.0, 280, 1, 0, -1, 0, 0);
        spawn(14.5, 5.3, 20.5, 0.0, 0.0, 0.0, 280, 1, 0, -1, 0, 0);
        spawn(18.5, 5.3, 20.7, 0.0, 0.0, 0.0, 280, 1, 0, -1, 0, 0);
        spawn(23.5, 6.5, 20.5, 0.0, 0.0, 0.0, 280, 1, 0, -1, 0, 0);
        spawn(5.5, 4.5, 20.5, 0.0, 0.0, 0.0, 280, 1, 0, -1, 0, 0);
        // The void and despawning.
        spawn(75.5, 6.0, 75.5, 0.0, 0.0, 0.0, 280, 1, 0, -1, 0, 0);
        spawn(80.5, 6.0, 80.5, 0.0, 0.0, 0.0, 280, 1, 0, -1, 5990, 0);
        // Thrown across chunk borders.
        spawn(15.8, 7.0, 47.8, 0.35, 0.3, 0.35, 280, 1, 0, -1, 0, 0);
        run(60);
        // A second wave lands on the first.
        spawn(2.6, 8.0, 2.5, 0.0, 0.0, 0.0, 3, 5, 0, -1, 0, 0);
        spawn(8.5, 8.0, 8.5, 0.0, 0.0, 0.0, 4, 10, 0, -1, 0, 0);
        // A player (not ticked) for the orbs to fly to.
        EntityPlayer steve = new EntityPlayer(world, new com.mojang.authlib.GameProfile(new UUID(1L, 2L), "Steve")) {
            public void addChatMessage(net.minecraft.util.IChatComponent message) {}
            public boolean canCommandSenderUseCommand(int level, String command) { return false; }
            public net.minecraft.util.ChunkCoordinates getCommandSenderPosition() { return new net.minecraft.util.ChunkCoordinates(0, 0, 0); }
            public float getEyeHeight() { return 1.62F; }
        };
        steve.yOffset = 0.0F;
        steve.setPosition(20.5, 5.0, 60.5);
        world.playerEntities.add(steve);
        // Orbs: bouncing, sliding on ice, in water and lava, near the player
        // and out of its reach, stuck in stone, despawning.
        orb(30.5, 7.0, 50.5, 0.0, 0.0, 0.0, 3, 0);
        orb(12.5, 5.3, 2.5, 0.3, 0.1, 0.0, 7, 0);
        orb(41.5, 6.0, 10.5, 0.0, 0.0, 0.0, 1, 0);
        orb(55.5, 5.3, 10.5, 0.0, 0.0, 0.0, 17, 0);
        orb(24.5, 6.0, 60.5, 0.0, 0.1, 0.05, 37, 0);
        orb(27.0, 5.5, 63.0, -0.05, 0.0, 0.0, 2, 0);
        orb(36.5, 6.0, 60.5, 0.0, 0.0, 0.0, 73, 0);
        orb(10.4, 5.4, 20.5, 0.0, 0.0, 0.0, 1, 0);
        orb(80.5, 6.0, 82.5, 0.0, 0.0, 0.0, 1, 5995);
        run(240);

        for (Object o : world.loadedEntityList) {
            Entity e = (Entity) o;
            NBTTagCompound nbt = new NBTTagCompound();
            if (!e.writeToNBTOptional(nbt)) continue;
            ByteArrayOutputStream bytes = new ByteArrayOutputStream();
            CompressedStreamTools.write(nbt, new DataOutputStream(bytes));
            StringBuilder hexBytes = new StringBuilder();
            for (byte b : bytes.toByteArray()) hexBytes.append(String.format("%02x", b & 0xff));
            finals.append("    (").append(index.get(e)).append(", \"").append(hexBytes).append("\"),\n");
        }

        StringBuilder out = new StringBuilder();
        out.append("// Generated by tools/golden-java/McEntityItemGolden.java from the vanilla 1.7.10\n");
        out.append("// EntityItem and World.updateEntities. Do not edit.\n\n");
        out.append("/// Block fills: (x0, y0, z0, x1, y1, z1, id, metadata), then single blocks.\n");
        out.append("pub const FILLS: &[(i32, i32, i32, i32, i32, i32, u16, u8)] = &[\n").append(fills).append("];\n\n");
        out.append("pub const PUTS: &[(i32, i32, i32, u16, u8)] = &[\n").append(puts).append("];\n\n");
        out.append("/// Spawns: (tick, position bits, motion bits, item, count, damage, tag k (-1: none), age, pickup delay).\n");
        out.append("/// Entity `i` has yaw `10 * i`, seed `1000 + i` and UUID `(seed, -seed)`.\n");
        out.append("pub const SPAWNS: &[(u32, [u64; 3], [u64; 3], u16, i32, i32, i32, i32, i32)] = &[\n").append(spawns).append("];\n\n");
        out.append("/// FNV-1a hash of every loaded entity's state after each tick.\n");
        out.append("pub const HASHES: &[u64] = &[\n").append(hashes).append("];\n\n");
        out.append("/// Sounds: (tick, name, position bits, volume bits, pitch bits).\n");
        out.append("pub const SOUNDS: &[(u32, &str, [u64; 3], u32, u32)] = &[\n").append(sounds).append("];\n\n");
        out.append("/// Experience orbs: (tick, index = entity id, position bits, motion bits, value, age); seed `1000 + index`.\n");
        out.append("/// A player stands at (20.5, 5, 60.5) from tick 60.\n");
        out.append("pub const ORBS: &[(u32, usize, [u64; 3], [u64; 3], i32, i32)] = &[\n").append(orbs).append("];\n\n");
        out.append("/// writeToNBTOptional of the entities left at the end: (spawn index, NBT bytes in hex).\n");
        out.append("pub const FINAL_NBT: &[(usize, &str)] = &[\n").append(finals).append("];\n");
        Files.write(new File(args[0]).toPath(), out.toString().getBytes(StandardCharsets.UTF_8));
        System.out.println("wrote " + args[0] + " (" + index.size() + " entities, " + tick + " ticks)");
    }
}
