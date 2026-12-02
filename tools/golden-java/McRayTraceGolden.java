// Golden-vector generator for ray tracing: every registered block with every
// metadata value in its own cell, plus random patches of neighbour-dependent
// blocks and liquids, crossed by rays through World.rayTraceBlocks on a real
// World. Writes Rust source to args[0]:
//
//   crates/mc-world/tests/golden/raytrace_vectors.rs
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
import net.minecraft.util.MovingObjectPosition;
import net.minecraft.util.Vec3;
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

public class McRayTraceGolden {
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

    static final StringBuilder rays = new StringBuilder();
    static int rayCount = 0;

    /** World.rayTraceBlocks(start, end, liquids, ignoreNoBox, returnLast). */
    static void ray(double sx, double sy, double sz, double ex, double ey, double ez,
                    boolean liquids, boolean ignore, boolean last) {
        MovingObjectPosition m = world.rayTraceBlocks(Vec3.createVectorHelper(sx, sy, sz),
            Vec3.createVectorHelper(ex, ey, ez), liquids, ignore, last);
        rays.append("    ([").append(hex(sx)).append(", ").append(hex(sy)).append(", ").append(hex(sz)).append(", ")
            .append(hex(ex)).append(", ").append(hex(ey)).append(", ").append(hex(ez)).append("], ")
            .append(liquids).append(", ").append(ignore).append(", ").append(last).append(", ");
        if (m == null) {
            rays.append("None");
        } else {
            boolean miss = m.typeOfHit != MovingObjectPosition.MovingObjectType.BLOCK;
            rays.append("Some((").append(m.blockX).append(", ").append(m.blockY).append(", ").append(m.blockZ)
                .append(", ").append(m.sideHit).append(", [").append(hex(m.hitVec.xCoord)).append(", ")
                .append(hex(m.hitVec.yCoord)).append(", ").append(hex(m.hitVec.zCoord)).append("], ")
                .append(miss).append("))");
        }
        rays.append("),\n");
        rayCount++;
    }

    /** Six rays through cell (x, y, z) from random points around it, with
     *  every flag combination the items use. */
    static void rayCell(Random r, int x, int y, int z) {
        for (int i = 0; i < 6; i++) {
            double[] s = new double[3];
            int axis = r.nextInt(3);
            for (int a = 0; a < 3; a++) s[a] = 0.5 + (r.nextDouble() - 0.5) * 1.6;
            s[axis] = r.nextBoolean() ? -0.4 - r.nextDouble() * 0.9 : 1.4 + r.nextDouble() * 0.9;
            double tx = r.nextDouble(), ty = r.nextDouble(), tz = r.nextDouble();
            if (i == 0) { tx = 0.5; ty = 0.5; tz = 0.5; }
            double ex = tx + (tx - s[0]) * 1.2, ey = ty + (ty - s[1]) * 1.2, ez = tz + (tz - s[2]) * 1.2;
            boolean liquids = i % 3 == 0, ignore = i % 3 == 1, last = i % 3 == 2;
            ray(x + s[0], y + s[1], z + s[2], x + ex, y + ey, z + ez, liquids, ignore, last);
        }
        // Straight down onto the top face.
        double dx = 0.1 + r.nextDouble() * 0.8, dz = 0.1 + r.nextDouble() * 0.8;
        ray(x + dx, y + 1.7, z + dz, x + dx, y - 0.6, z + dz, true, false, false);
    }

    /** Classes (and metadata) whose bounds the port refuses: they depend on
     *  what an earlier call left in the block. */
    static boolean refused(Block b, int meta) {
        String cls = b.getClass().getSimpleName();
        if (cls.equals("BlockPortal") || cls.equals("BlockPistonMoving") || cls.equals("BlockBrewingStand")
            || cls.equals("BlockEndPortalFrame")) return true;
        if (cls.equals("BlockLadder") && (meta < 2 || meta > 5)) return true;
        if ((cls.equals("BlockButtonStone") || cls.equals("BlockButtonWood")) && ((meta & 7) < 1 || (meta & 7) > 4)) return true;
        if (cls.equals("BlockPistonBase") && (meta & 8) != 0 && (meta & 7) > 5) return true;
        if (cls.equals("BlockPistonExtension") && (meta & 7) > 5) return true;
        return false;
    }

    public static void main(String[] args) throws Exception {
        Bootstrap.register();
        world = new TestWorld();
        Random r = new Random(4242);

        // Every block, every metadata value, each in its own cell.
        List<int[]> cells = new ArrayList<>();
        int row = 0;
        for (int id = 0; id < 4096; id++) {
            Block b = Block.getBlockById(id);
            if (Block.getIdFromBlock(b) != id) continue;
            for (int meta = 0; meta < 16; meta++) {
                if (refused(b, meta)) continue;
                int x = meta * 3, y = 10, z = row * 3;
                put(x, y, z, id, meta);
                cells.add(new int[] {x, y, z});
            }
            row++;
        }
        for (int[] c : cells) rayCell(r, c[0], c[1], c[2]);

        // Random patches of blocks whose bounds depend on their neighbours,
        // with liquids among them, crossed by long rays.
        int[] candidates = {0, 0, 0, 1, 8, 9, 10, 11, 20, 53, 67, 108, 114, 128, 85, 113, 101, 102, 160, 54, 146,
            64, 71, 96, 107, 139, 106, 44, 126, 78, 50, 66};
        for (int seed = 1; seed <= 6; seed++) {
            Random pr = new Random(seed);
            int bx = 100 + seed * 12, bz = 0;
            for (int x = 0; x < 8; x++)
                for (int z = 0; z < 8; z++)
                    for (int y = 20; y < 22; y++) {
                        int id = candidates[pr.nextInt(candidates.length)];
                        int meta = pr.nextInt(16);
                        if (id != 0 && !refused(Block.getBlockById(id), meta)) put(bx + x, y, bz + z, id, meta);
                    }
            for (int x = 0; x < 8; x++)
                for (int z = 0; z < 8; z++) rayCell(r, bx + x, 20 + (x + z) % 2, bz + z);
            for (int i = 0; i < 60; i++) {
                double sx = bx - 1 + r.nextDouble() * 10, sy = 19 + r.nextDouble() * 4, sz = bz - 1 + r.nextDouble() * 10;
                double ex = bx - 1 + r.nextDouble() * 10, ey = 19 + r.nextDouble() * 4, ez = bz - 1 + r.nextDouble() * 10;
                ray(sx, sy, sz, ex, ey, ez, i % 3 == 0, i % 3 == 1, i % 3 == 2);
            }
        }
        // Stacked doors with every lower/upper combination.
        int door = 0;
        for (int lower = 0; lower < 8; lower++)
            for (int upper = 8; upper < 10; upper++) {
                int x = 300 + door * 3;
                put(x, 30, 0, 64, lower);
                put(x, 31, 0, 64, upper);
                rayCell(r, x, 30, 0);
                rayCell(r, x, 31, 0);
                door++;
            }
        // Walls in straight lines (the low middle piece), vines under a
        // block, fences and panes in a row.
        for (int i = 0; i < 3; i++) {
            put(400, 30, i, 139, 0);
            put(404 + i, 30, 0, 139, 1);
            put(410, 30, i, 85, 0);
            put(414 + i, 30, 0, 102, 0);
        }
        rayCell(r, 400, 30, 1);
        rayCell(r, 405, 30, 0);
        rayCell(r, 410, 30, 1);
        rayCell(r, 415, 30, 0);
        for (int i = 0; i < 4; i++) {
            put(420 + i * 3, 31, 0, 1, 0);
            put(420 + i * 3, 30, 0, 106, i == 0 ? 0 : 1 << (i - 1));
            rayCell(r, 420 + i * 3, 30, 0);
            rayCell(r, 420 + i * 3, 30, 0);
        }
        // Edges: axis-aligned rays, a ray ending inside its start block,
        // a ray into unloaded columns, and a NaN.
        ray(0.5, 13.0, 0.5, 0.5, 9.0, 0.5, false, false, false);
        ray(-1.0, 10.5, 0.5, 2.0, 10.5, 0.5, true, false, false);
        ray(0.2, 10.2, 0.2, 0.8, 10.8, 0.8, true, false, true);
        ray(-40.5, 5.0, -40.5, -30.5, 15.0, -38.5, false, true, true);
        ray(Double.NaN, 10.0, 0.0, 1.0, 10.0, 1.0, true, false, false);

        StringBuilder out = new StringBuilder();
        out.append("// Generated by tools/golden-java/McRayTraceGolden.java from the vanilla 1.7.10\n");
        out.append("// ray trace code (World.rayTraceBlocks). Do not edit.\n\n");
        out.append("/// Raw block writes: (x, y, z, id, metadata).\n");
        out.append("pub const BLOCKS: &[(i32, i32, i32, u16, u8)] = &[\n").append(blocks).append("];\n\n");
        out.append("/// Start and end (f64 bits), includeLiquids, ignoreBlockWithoutBoundingBox,\n");
        out.append("/// returnLastUncollidableBlock, and the hit: block, side, hitVec bits, miss.\n");
        out.append("pub const RAYS: &[([u64; 6], bool, bool, bool, Option<(i32, i32, i32, i32, [u64; 3], bool)>)] = &[\n")
            .append(rays).append("];\n");
        Files.write(new File(args[0]).toPath(), out.toString().getBytes(StandardCharsets.UTF_8));
        System.out.println("wrote " + args[0] + " (" + blockCount + " blocks, " + rayCount + " rays)");
    }
}
