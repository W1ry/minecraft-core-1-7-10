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
import net.minecraft.entity.Entity;
import net.minecraft.entity.EnumCreatureType;
import net.minecraft.init.Bootstrap;
import net.minecraft.profiler.Profiler;
import net.minecraft.util.IProgressUpdate;
import net.minecraft.world.ChunkPosition;
import net.minecraft.world.EnumSkyBlock;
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
    static Method relightBlock, propagate;
    static Field gapUpdated, queuedChecks;

    static void op(String name, int... args) {
        int[] a = Arrays.copyOf(args, 9);
        StringBuilder s = new StringBuilder("    (\"" + name + "\", [");
        for (int i = 0; i < 9; i++) s.append(i == 0 ? "" : ", ").append(a[i]);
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
        for (int cx = -2; cx <= 2; cx++)
            for (int cz = -2; cz <= 2; cz++)
                world.provider().chunks.put(Provider.key(cx, cz), new Chunk(world, cx, cz));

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

        for (int cx = -1; cx <= 1; cx++) for (int cz = -1; cz <= 1; cz++) setPopulated(cx, cz);
        for (int cx = -1; cx <= 1; cx++) for (int cz = -1; cz <= 1; cz++) tick(cx, cz);
        snapshot();

        StringBuilder out = new StringBuilder();
        out.append("// Generated by tools/golden-java/McWorldLightGolden.java from the vanilla 1.7.10\n");
        out.append("// World/Chunk lighting code. Do not edit.\n\n");
        out.append("/// The script: operation name and up to 9 integer arguments.\n");
        out.append("pub const OPS: &[(&str, [i32; 9])] = &[\n").append(ops).append("];\n\n");
        out.append("/// Per snapshot, the state hash of chunks (-2..=2) x (-2..=2), x-major.\n");
        out.append("pub const SNAPSHOTS: &[[u64; 25]] = &[\n").append(snaps).append("];\n");
        Files.write(new File(args[0]).toPath(), out.toString().getBytes(StandardCharsets.UTF_8));
        System.out.println("wrote " + args[0] + " (" + snapshotCount + " snapshots)");
    }
}
