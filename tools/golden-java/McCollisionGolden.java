// Golden-vector generator for block collision geometry: every registered
// block with every metadata value in its own cell, plus random patches of
// neighbour-dependent blocks, queried with World.getCollidingBoundingBoxes on
// a real World. Writes Rust source to args[0]:
//
//   crates/mc-world/tests/golden/collision_vectors.rs
//
// See tools/golden-java/README.md for the build/run commands.

import java.io.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.*;

import net.minecraft.block.Block;
import net.minecraft.entity.Entity;
import net.minecraft.entity.EnumCreatureType;
import net.minecraft.init.Bootstrap;
import net.minecraft.profiler.Profiler;
import net.minecraft.util.AxisAlignedBB;
import net.minecraft.util.IProgressUpdate;
import net.minecraft.world.ChunkPosition;
import net.minecraft.world.World;
import net.minecraft.world.WorldProvider;
import net.minecraft.world.WorldSettings;
import net.minecraft.world.WorldType;
import net.minecraft.world.chunk.Chunk;
import net.minecraft.world.chunk.EmptyChunk;
import net.minecraft.world.chunk.IChunkProvider;
import net.minecraft.world.chunk.storage.ExtendedBlockStorage;
import net.minecraft.world.storage.SaveHandlerMP;

public class McCollisionGolden {
    static final StringBuilder blocks = new StringBuilder();
    static final StringBuilder queries = new StringBuilder();
    static final StringBuilder fullCubes = new StringBuilder();
    static int blockCount = 0, queryCount = 0;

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

    /** Raw block write (no callbacks), creating chunk and section as needed. */
    static void put(int x, int y, int z, int id, int meta) {
        Provider p = world.provider();
        long k = Provider.key(x >> 4, z >> 4);
        Chunk c = p.chunks.get(k);
        if (c == null) {
            c = new Chunk(world, x >> 4, z >> 4);
            p.chunks.put(k, c);
        }
        ExtendedBlockStorage[] a = c.getBlockStorageArray();
        if (a[y >> 4] == null) a[y >> 4] = new ExtendedBlockStorage(y >> 4 << 4, true);
        a[y >> 4].setExtBlockID(x & 15, y & 15, z & 15, Block.getBlockById(id));
        a[y >> 4].setExtBlockMetadata(x & 15, y & 15, z & 15, meta);
        blocks.append("    (").append(x).append(", ").append(y).append(", ").append(z).append(", ")
            .append(id).append(", ").append(meta).append("),\n");
        blockCount++;
    }

    static String hex(double d) { return "0x" + Long.toHexString(Double.doubleToRawLongBits(d)); }

    static void query(double x0, double y0, double z0, double x1, double y1, double z1) {
        AxisAlignedBB q = AxisAlignedBB.getBoundingBox(x0, y0, z0, x1, y1, z1);
        List list = world.getCollidingBoundingBoxes(null, q);
        long h = 0xcbf29ce484222325L;
        for (Object o : list) {
            AxisAlignedBB b = (AxisAlignedBB) o;
            for (double d : new double[] {b.minX, b.minY, b.minZ, b.maxX, b.maxY, b.maxZ}) {
                long bits = Double.doubleToRawLongBits(d);
                for (int i = 7; i >= 0; i--) { h ^= (bits >>> (i * 8)) & 0xff; h *= 0x100000001b3L; }
            }
        }
        queries.append("    ([").append(hex(x0)).append(", ").append(hex(y0)).append(", ").append(hex(z0)).append(", ")
            .append(hex(x1)).append(", ").append(hex(y1)).append(", ").append(hex(z1)).append("], ")
            .append(list.size()).append(", 0x").append(Long.toHexString(h)).append("),\n");
        queryCount++;
    }

    static void queryCell(int x, int y, int z) {
        query(x - 0.25, y - 0.25, z - 0.25, x + 1.25, y + 1.75, z + 1.25);
        query(x + 0.3, y + 0.3, z + 0.3, x + 0.7, y + 1.6, z + 0.7);
        // isBlockFullCube right after the cell's own collision boxes.
        fullCubes.append("    (").append(x).append(", ").append(y).append(", ").append(z).append(", ")
            .append(world.isBlockFullCube(x, y, z)).append("),\n");
    }

    public static void main(String[] args) throws Exception {
        Bootstrap.register();
        world = new TestWorld();

        // Every block, every metadata value, each in its own cell.
        List<int[]> cells = new ArrayList<>();
        int row = 0;
        for (int id = 0; id < 4096; id++) {
            Block b = Block.getBlockById(id);
            if (Block.getIdFromBlock(b) != id) continue;
            String cls = b.getClass().getSimpleName();
            for (int meta = 0; meta < 16; meta++) {
                // Ladders read bounds left by an earlier call outside 2..5.
                if (cls.equals("BlockLadder") && meta > 5) continue;
                int x = meta * 3, y = 10, z = row * 3;
                put(x, y, z, id, meta);
                cells.add(new int[] {x, y, z});
            }
            row++;
        }
        for (int[] c : cells) queryCell(c[0], c[1], c[2]);

        // Random patches of blocks whose shape depends on their neighbours.
        int[] candidates = {0, 0, 1, 4, 20, 95, 53, 67, 108, 114, 128, 134, 156, 44, 126, 43, 85, 113, 107, 139,
            101, 102, 160, 54, 86, 64, 71, 96, 89};
        for (int seed = 1; seed <= 6; seed++) {
            Random r = new Random(seed);
            int bx = 100 + seed * 12, bz = 0;
            for (int x = 0; x < 8; x++)
                for (int z = 0; z < 8; z++) {
                    int id = candidates[r.nextInt(candidates.length)];
                    int meta = r.nextInt(16);
                    if (id != 0) put(bx + x, 20, bz + z, id, meta);
                }
            for (int x = 0; x < 8; x++)
                for (int z = 0; z < 8; z++) queryCell(bx + x, 20, bz + z);
            query(bx - 0.5, 19.0, bz - 0.5, bx + 8.5, 22.0, bz + 8.5);
        }
        // Stacked doors with every lower/upper combination.
        int door = 0;
        for (int lower = 0; lower < 8; lower++)
            for (int upper = 8; upper < 10; upper++) {
                int x = 300 + door * 3;
                put(x, 30, 0, 64, lower);
                put(x, 31, 0, 64, upper);
                query(x - 0.25, 29.75, -0.25, x + 1.25, 32.5, 1.25);
                door++;
            }
        // Edges: boxes touching faces only, and unloaded columns.
        query(0.0, 11.0, 0.0, 1.0, 12.0, 1.0);
        query(-0.5, 10.0, -0.5, 0.0, 11.0, 0.0);
        query(-40.0, 0.0, -40.0, -39.0, 20.0, -39.0);

        StringBuilder out = new StringBuilder();
        out.append("// Generated by tools/golden-java/McCollisionGolden.java from the vanilla 1.7.10\n");
        out.append("// collision code (World.getCollidingBoundingBoxes). Do not edit.\n\n");
        out.append("/// Raw block writes: (x, y, z, id, metadata).\n");
        out.append("pub const BLOCKS: &[(i32, i32, i32, u16, u8)] = &[\n").append(blocks).append("];\n\n");
        out.append("/// Query box (f64 bits), number of boxes found, FNV-1a hash of their bits.\n");
        out.append("pub const QUERIES: &[([u64; 6], usize, u64)] = &[\n").append(queries).append("];\n\n");
        out.append("/// World.isBlockFullCube after each cell's queries.\n");
        out.append("pub const FULL_CUBES: &[(i32, i32, i32, bool)] = &[\n").append(fullCubes).append("];\n");
        Files.write(new File(args[0]).toPath(), out.toString().getBytes(StandardCharsets.UTF_8));
        System.out.println("wrote " + args[0] + " (" + blockCount + " blocks, " + queryCount + " queries)");
    }
}
