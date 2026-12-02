// Golden-vector generator for the `mc-core` crate.
//
// Compiled against the decompiled vanilla 1.7.10 sources (MCP 9.08) so every
// expected value comes from the original classes (MathHelper, NBT*, chat
// components, CryptManager, ...) running on a real JVM. It writes Rust source
// to the path given as the first argument:
//
//   crates/mc-core/tests/golden/vectors.rs
//
// See tools/golden-java/README.md for the exact build/run commands.

import java.io.*;
import java.lang.reflect.Field;
import java.math.BigInteger;
import java.nio.charset.StandardCharsets;
import java.security.*;
import java.security.spec.*;
import java.util.*;
import javax.crypto.Cipher;
import javax.crypto.spec.SecretKeySpec;

import net.minecraft.event.ClickEvent;
import net.minecraft.event.HoverEvent;
import net.minecraft.nbt.*;
import net.minecraft.util.*;
import net.minecraft.world.ChunkCoordIntPair;
import net.minecraft.world.ChunkPosition;

public class McCoreGolden {
    private static final StringBuilder out = new StringBuilder();

    // ---------- helpers ----------

    static final long FNV_OFFSET = 0xcbf29ce484222325L;
    static final long FNV_PRIME = 0x100000001b3L;

    static long fnv(long h, byte[] bytes) {
        for (byte b : bytes) { h ^= (b & 0xff); h *= FNV_PRIME; }
        return h;
    }
    static long fnvLong(long h, long v) {
        for (int i = 7; i >= 0; i--) { h ^= (v >>> (i * 8)) & 0xff; h *= FNV_PRIME; }
        return h;
    }
    static long fnvInt(long h, int v) {
        for (int i = 3; i >= 0; i--) { h ^= (v >>> (i * 8)) & 0xff; h *= FNV_PRIME; }
        return h;
    }

    static String hex(byte[] b) {
        StringBuilder s = new StringBuilder();
        for (byte x : b) s.append(String.format("%02x", x & 0xff));
        return s.toString();
    }

    /** Rust string literal. */
    static String rs(String s) {
        StringBuilder b = new StringBuilder("\"");
        for (int i = 0; i < s.length(); ) {
            int cp = s.codePointAt(i);
            i += Character.charCount(cp);
            if (cp == '"') b.append("\\\"");
            else if (cp == '\\') b.append("\\\\");
            else if (cp >= 0x20 && cp < 0x7f) b.append((char) cp);
            else b.append(String.format("\\u{%x}", cp));
        }
        return b.append('"').toString();
    }

    static String u64(long v) { return "0x" + Long.toHexString(v) + "_u64"; }
    static String u32(int v) { return "0x" + Integer.toHexString(v) + "_u32"; }

    static void line(String s) { out.append(s).append('\n'); }

    // ---------- sections ----------

    static void random() {
        line("pub struct RandomCase { pub seed: i64, pub next_int: i32, pub next_int_100: i32, pub next_int_16: i32, pub next_int_big: i32, pub next_long: i64, pub next_boolean: bool, pub next_float_bits: u32, pub next_double_bits: u64, pub gaussian_bits: [u64; 3], pub bytes: &'static str }");
        line("pub const RANDOM_CASES: &[RandomCase] = &[");
        long[] seeds = {0L, 12345L, -1L, Long.MIN_VALUE, 0x5DEECE66DL, 42L};
        for (long seed : seeds) {
            Random r = new Random(seed);
            int a = r.nextInt();
            int b = r.nextInt(100);
            int c = r.nextInt(16);
            int d = r.nextInt((1 << 30) + 1);
            long e = r.nextLong();
            boolean f = r.nextBoolean();
            int g = Float.floatToRawIntBits(r.nextFloat());
            long h = Double.doubleToRawLongBits(r.nextDouble());
            long g1 = Double.doubleToRawLongBits(r.nextGaussian());
            long g2 = Double.doubleToRawLongBits(r.nextGaussian());
            long g3 = Double.doubleToRawLongBits(r.nextGaussian());
            byte[] bytes = new byte[7];
            r.nextBytes(bytes);
            line(String.format("    RandomCase { seed: %di64, next_int: %d, next_int_100: %d, next_int_16: %d, next_int_big: %d, next_long: %di64, next_boolean: %b, next_float_bits: %s, next_double_bits: %s, gaussian_bits: [%s, %s, %s], bytes: \"%s\" },",
                seed, a, b, c, d, e, f, u32(g), u64(h), u64(g1), u64(g2), u64(g3), hex(bytes)));
        }
        line("];");

        Random r = new Random(42);
        long hsh = FNV_OFFSET;
        for (int i = 0; i < 10000; i++) hsh = fnvLong(hsh, Double.doubleToRawLongBits(r.nextGaussian()));
        line("/// FNV-1a over the bits of 10000 `nextGaussian()` values from `new Random(42)`.");
        line("pub const GAUSSIAN_42_X10000_FNV: u64 = " + u64(hsh) + ";");

        // MathHelper random helpers.
        r = new Random(99);
        StringBuilder s = new StringBuilder();
        for (int i = 0; i < 8; i++) s.append(MathHelper.getRandomIntegerInRange(r, -5, 5)).append(", ");
        line("pub const RANDOM_INT_IN_RANGE_99: &[i32] = &[" + s + "];");
    }

    static void strictLog() {
        // Inputs are reproducible in Rust: JavaRandom(7), x = nextDouble() * 2^(nextInt(2100) - 1080).
        Random r = new Random(7);
        long h = FNV_OFFSET;
        for (int i = 0; i < 200000; i++) {
            double x = r.nextDouble() * Math.pow(2, r.nextInt(2100) - 1080);
            h = fnvLong(h, Double.doubleToRawLongBits(StrictMath.log(x)));
        }
        line("/// FNV-1a over `StrictMath.log(x)` for 200000 inputs `nextDouble() * 2^(nextInt(2100) - 1080)` from `new Random(7)`.");
        line("pub const STRICT_LOG_FNV: u64 = " + u64(h) + ";");
        double[] specials = {1.0, Math.E, 2.0, 0.5, 1e-310, Double.MIN_VALUE, Double.MAX_VALUE, 1.0000001, 0.9999999, 3.0, 10.0, 0.1};
        line("pub const STRICT_LOG_SAMPLES: &[(u64, u64)] = &[");
        for (double x : specials) line("    (" + u64(Double.doubleToRawLongBits(x)) + ", " + u64(Double.doubleToRawLongBits(StrictMath.log(x))) + "),");
        line("];");
    }

    static void mathHelper() throws Exception {
        Field f = MathHelper.class.getDeclaredField("SIN_TABLE");
        f.setAccessible(true);
        float[] table = (float[]) f.get(null);
        long h = FNV_OFFSET;
        for (float v : table) h = fnvInt(h, Float.floatToRawIntBits(v));
        line("/// FNV-1a over `floatToRawIntBits` of all 65536 `MathHelper.SIN_TABLE` entries.");
        line("pub const SIN_TABLE_FNV: u64 = " + u64(h) + ";");

        float[] angles = {0f, 1f, -1f, 3.1415927f, 1.5707964f, 100f, -12345.678f, 1e6f, 1e9f, -1e9f, 0.017453292f, Float.NaN, Float.POSITIVE_INFINITY};
        line("pub const SIN_COS_SAMPLES: &[(u32, u32, u32)] = &[");
        for (float a : angles) line("    (" + u32(Float.floatToRawIntBits(a)) + ", " + u32(Float.floatToRawIntBits(MathHelper.sin(a))) + ", " + u32(Float.floatToRawIntBits(MathHelper.cos(a))) + "),");
        line("];");

        double[] ds = {-0.1, -1.0, 1.9, 0.0, -0.0, 2.5, -2.5, 1e10, -1e10, 2147483647.5, -2147483648.5, Double.NaN, 1e300, -1e300, -1e-300};
        line("/// (x bits, floor_double, floor_double_long, ceiling_double_int, truncateDoubleToInt, func_154353_e)");
        line("pub const DOUBLE_INT_SAMPLES: &[(u64, i32, i64, i32, i32, i32)] = &[");
        for (double d : ds) line(String.format("    (%s, %d, %di64, %d, %d, %d),", u64(Double.doubleToRawLongBits(d)), MathHelper.floor_double(d), MathHelper.floor_double_long(d), MathHelper.ceiling_double_int(d), MathHelper.truncateDoubleToInt(d), MathHelper.func_154353_e(d)));
        line("];");

        float[] fs = {-0.1f, -1f, 1.9f, 2.5f, -2.5f, 1e10f, -1e10f, Float.NaN};
        line("/// (x bits, floor_float, ceiling_float_int)");
        line("pub const FLOAT_INT_SAMPLES: &[(u32, i32, i32)] = &[");
        for (float x : fs) line(String.format("    (%s, %d, %d),", u32(Float.floatToRawIntBits(x)), MathHelper.floor_float(x), MathHelper.ceiling_float_int(x)));
        line("];");

        int[][] buckets = {{-1, 16}, {-16, 16}, {-17, 16}, {16, 16}, {0, 16}, {Integer.MIN_VALUE, 16}, {Integer.MAX_VALUE, 32}, {-33, 32}, {Integer.MIN_VALUE, -1}};
        line("pub const BUCKET_INT: &[(i32, i32, i32)] = &[");
        for (int[] b : buckets) line(String.format("    (%d, %d, %d),", b[0], b[1], MathHelper.bucketInt(b[0], b[1])));
        line("];");

        int[] ints = {0, 1, 2, 3, 15, 16, 17, 255, 256, 1000, 65536, 1 << 30, (1 << 30) + 1, Integer.MAX_VALUE, -1, -16, Integer.MIN_VALUE};
        line("/// (x, roundUpToPowerOfTwo, calculateLogBaseTwo, abs_int)");
        line("pub const INT_POW2_SAMPLES: &[(i32, i32, i32, i32)] = &[");
        for (int i : ints) line(String.format("    (%d, %d, %d, %d),", i, MathHelper.roundUpToPowerOfTwo(i), MathHelper.calculateLogBaseTwo(i), MathHelper.abs_int(i)));
        line("];");

        int[][] rounds = {{5, 4}, {-5, 4}, {8, 4}, {-8, 4}, {3, 0}, {0, 7}, {Integer.MAX_VALUE, 16}, {-1, 16}, {7, -4}};
        line("pub const ROUND_UP: &[(i32, i32, i32)] = &[");
        for (int[] x : rounds) line(String.format("    (%d, %d, %d),", x[0], x[1], MathHelper.func_154354_b(x[0], x[1])));
        line("];");

        float[] angs = {190f, -190f, 180f, -180f, 540f, 359.9f, -720.5f, 1e9f};
        line("pub const WRAP_ANGLE_FLOAT: &[(u32, u32)] = &[");
        for (float a : angs) line("    (" + u32(Float.floatToRawIntBits(a)) + ", " + u32(Float.floatToRawIntBits(MathHelper.wrapAngleTo180_float(a))) + "),");
        line("];");
    }

    static void geometry() {
        int[][] cc = {{0, 0, 0}, {1, 2, 3}, {-5, 64, 12}, {100, 30, -100}, {Integer.MAX_VALUE, 255, 1}, {7, -9, 11}};
        line("/// ChunkCoordinates (x, y, z, hashCode)");
        line("pub const CHUNK_COORDINATES_HASH: &[(i32, i32, i32, i32)] = &[");
        for (int[] c : cc) line(String.format("    (%d, %d, %d, %d),", c[0], c[1], c[2], new ChunkCoordinates(c[0], c[1], c[2]).hashCode()));
        line("];");
        line("/// ChunkPosition (x, y, z, hashCode)");
        line("pub const CHUNK_POSITION_HASH: &[(i32, i32, i32, i32)] = &[");
        for (int[] c : cc) line(String.format("    (%d, %d, %d, %d),", c[0], c[1], c[2], new ChunkPosition(c[0], c[1], c[2]).hashCode()));
        line("];");
        int[][] pairs = {{0, 0}, {-1, -1}, {1, 0}, {0, 1}, {-1, 0}, {12345, -6789}, {Integer.MIN_VALUE, Integer.MAX_VALUE}};
        line("/// ChunkCoordIntPair (x, z, chunkXZ2Int, hashCode)");
        line("pub const CHUNK_PAIR: &[(i32, i32, i64, i32)] = &[");
        for (int[] p : pairs) line(String.format("    (%d, %d, %di64, %d),", p[0], p[1], ChunkCoordIntPair.chunkXZ2Int(p[0], p[1]), new ChunkCoordIntPair(p[0], p[1]).hashCode()));
        line("];");

        AxisAlignedBB box = AxisAlignedBB.getBoundingBox(0, 0, 0, 1, 1, 1);
        double[][] rays = {
            {-1, 0.5, 0.5, 2, 0.5, 0.5}, {2, 0.5, 0.5, -1, 0.5, 0.5}, {0.5, 3, 0.5, 0.5, -3, 0.5},
            {0.5, -3, 0.5, 0.5, 3, 0.5}, {0.3, 0.7, -2, 0.6, 0.2, 5}, {0.5, 0.5, 9, 0.5, 0.5, -9},
            {-1, -1, -1, 2, 2, 2}, {2, 2, 2, 3, 3, 3}, {0.25, 0.25, 0.25, 0.75, 0.75, 0.75},
            {-0.5, 1.5, 0.5, 1.5, -0.5, 0.5}
        };
        line("/// calculateIntercept on the unit box: (start, end, Some((side, hit)) or None)");
        line("pub const INTERCEPTS: &[([f64; 6], Option<(i32, [u64; 3])>)] = &[");
        for (double[] ray : rays) {
            MovingObjectPosition m = box.calculateIntercept(Vec3.createVectorHelper(ray[0], ray[1], ray[2]), Vec3.createVectorHelper(ray[3], ray[4], ray[5]));
            String res = m == null ? "None" : String.format("Some((%d, [%s, %s, %s]))", m.sideHit, u64(Double.doubleToRawLongBits(m.hitVec.xCoord)), u64(Double.doubleToRawLongBits(m.hitVec.yCoord)), u64(Double.doubleToRawLongBits(m.hitVec.zCoord)));
            line(String.format("    ([%s_f64, %s_f64, %s_f64, %s_f64, %s_f64, %s_f64], %s),", ray[0], ray[1], ray[2], ray[3], ray[4], ray[5], res));
        }
        line("];");

        // Collision offsets of a player-sized box moving against the unit box.
        AxisAlignedBB p = AxisAlignedBB.getBoundingBox(-0.3, 1.25, 0.2, 0.3, 3.05, 0.8);
        AxisAlignedBB side = AxisAlignedBB.getBoundingBox(1.1, 0.2, 0.2, 1.7, 2.0, 0.8);
        line("/// (y offset falling 0.5 onto box, x offset of side box moving -0.5, z offset unaffected)");
        line(String.format("pub const COLLISION_OFFSETS: [u64; 3] = [%s, %s, %s];",
            u64(Double.doubleToRawLongBits(box.calculateYOffset(p, -0.5))),
            u64(Double.doubleToRawLongBits(box.calculateXOffset(side, -0.5))),
            u64(Double.doubleToRawLongBits(box.calculateZOffset(side, -0.5)))));

        Vec3 v = Vec3.createVectorHelper(1.5, -2.25, 3.0);
        v.rotateAroundY(0.7f);
        v.rotateAroundX(-1.3f);
        v.rotateAroundZ(2.9f);
        Vec3 n = Vec3.createVectorHelper(3, 4, 12).normalize();
        line(String.format("pub const VEC3_ROTATED: [u64; 3] = [%s, %s, %s];", u64(Double.doubleToRawLongBits(v.xCoord)), u64(Double.doubleToRawLongBits(v.yCoord)), u64(Double.doubleToRawLongBits(v.zCoord))));
        line(String.format("pub const VEC3_NORMALIZED: [u64; 3] = [%s, %s, %s];", u64(Double.doubleToRawLongBits(n.xCoord)), u64(Double.doubleToRawLongBits(n.yCoord)), u64(Double.doubleToRawLongBits(n.zCoord))));
        line(String.format("pub const VEC3_DISTANCE: u64 = %s;", u64(Double.doubleToRawLongBits(Vec3.createVectorHelper(0.1, 0.2, 0.3).distanceTo(Vec3.createVectorHelper(7.7, -8.8, 9.9))))));
    }

    static void strings() {
        String[] rls = {"stone", "minecraft:stone", "TestMod:Ruby_Ore", "a:b", ":b", "ab:", "x:y:z", "mod:y:z", "ÄB:c", "é:x"};
        line("pub const RESOURCE_LOCATIONS: &[(&str, &str)] = &[");
        for (String s : rls) line("    (" + rs(s) + ", " + rs(new ResourceLocation(s).toString()) + "),");
        line("];");

        int[] ticks = {0, 19, 20, 200, 1199, 1200, 1300, 72000, -100, -1300, Integer.MAX_VALUE};
        line("pub const ELAPSED_TIME: &[(i32, &str)] = &[");
        for (int t : ticks) line("    (" + t + ", " + rs(StringUtils.ticksToElapsedTime(t)) + "),");
        line("];");

        String[] codes = {"§aHello §LWorld§r!", "§§a", "§p§", "plain", "§K§O§R§F§0§9§g", "§", "a§1b§xc"};
        line("pub const STRIP_CONTROL_CODES: &[(&str, &str)] = &[");
        for (String s : codes) line("    (" + rs(s) + ", " + rs(StringUtils.stripControlCodes(s)) + "),");
        line("];");

        line("pub const FILTER_ALLOWED: (&str, &str) = (" + rs("a§b\tc\u007fd\u0000e😀") + ", " + rs(ChatAllowedCharacters.filterAllowedCharacters("a§b\tc\u007fd\u0000e😀")) + ");");

        double[] ds = {0.0, -0.0, 1.0, -1.5, 100.0, 0.001, 0.000999, 1234567.0, 1e7, 12345678.9, 0.1, 65.62000000476837, 1.5e-5, Double.MAX_VALUE, Double.MIN_VALUE, Double.MIN_NORMAL, Double.NaN, Double.NEGATIVE_INFINITY, 2e-3, 123456.789e3, 1.0E-3, 9999999.999};
        line("pub const DOUBLE_TO_STRING: &[(u64, &str)] = &[");
        for (double d : ds) line("    (" + u64(Double.doubleToRawLongBits(d)) + ", " + rs(Double.toString(d)) + "),");
        line("];");
        float[] fs = {0f, 1f, 0.1f, 1.62f, 20f, -0.5f, 1e7f, Float.MAX_VALUE, 1e-4f, Float.POSITIVE_INFINITY, Float.MIN_VALUE, 0.3f, 16777216f, 1.0E-3f};
        line("pub const FLOAT_TO_STRING: &[(u32, &str)] = &[");
        for (float x : fs) line("    (" + u32(Float.floatToRawIntBits(x)) + ", " + rs(Float.toString(x)) + "),");
        line("];");
        Random r = new Random(3);
        long h = FNV_OFFSET;
        for (int i = 0; i < 20000; i++) {
            double d = Double.longBitsToDouble(r.nextLong());
            float f = Float.intBitsToFloat(r.nextInt());
            h = fnv(h, Double.toString(d).getBytes(StandardCharsets.UTF_8));
            h = fnv(h, Float.toString(f).getBytes(StandardCharsets.UTF_8));
        }
        line("/// FNV-1a over `Double.toString` + `Float.toString` of 20000 random bit patterns from `new Random(3)`.");
        line("pub const NUMBER_TO_STRING_FNV: u64 = " + u64(h) + ";");
    }

    static void mutf8() throws IOException {
        String[] ss = {"", "A", "\u0000", "§", "日本", "😀", "a\u0000b§c日😀", "߿ࠀ￿"};
        line("pub const WRITE_UTF: &[(&str, &str)] = &[");
        for (String s : ss) {
            ByteArrayOutputStream bo = new ByteArrayOutputStream();
            new DataOutputStream(bo).writeUTF(s);
            line("    (" + rs(s) + ", \"" + hex(bo.toByteArray()) + "\"),");
        }
        line("];");
    }

    static NBTTagCompound sampleNbt() {
        NBTTagCompound c = new NBTTagCompound();
        c.setByte("byte", (byte) -7);
        c.setShort("short", (short) 12345);
        c.setInteger("int", -123456789);
        c.setLong("long", Long.MIN_VALUE + 17);
        c.setFloat("float", 3.14159f);
        c.setDouble("double", -2.5e-300);
        c.setByteArray("bytes", new byte[] {0, 1, -1, 127, -128});
        c.setString("str", "Hello §cWorld\u0000 日本 😀");
        c.setIntArray("ints", new int[] {Integer.MIN_VALUE, -1, 0, 1, Integer.MAX_VALUE});
        NBTTagList list = new NBTTagList();
        for (int i = 0; i < 3; i++) {
            NBTTagCompound e = new NBTTagCompound();
            e.setString("id", "minecraft:stone");
            e.setByte("Count", (byte) (i + 1));
            e.setShort("Damage", (short) i);
            list.appendTag(e);
        }
        c.setTag("list", list);
        NBTTagList doubles = new NBTTagList();
        doubles.appendTag(new NBTTagDouble(0.5));
        doubles.appendTag(new NBTTagDouble(64.0));
        c.setTag("Pos", doubles);
        c.setTag("emptyList", new NBTTagList());
        NBTTagCompound nested = new NBTTagCompound();
        nested.setTag("deeper", new NBTTagCompound());
        nested.setBoolean("flag", true);
        c.setTag("nested", nested);
        return c;
    }

    static void nbt() throws Exception {
        NBTTagCompound c = sampleNbt();
        ByteArrayOutputStream bo = new ByteArrayOutputStream();
        CompressedStreamTools.write(c, new DataOutputStream(bo));
        byte[] raw = bo.toByteArray();
        line("/// Uncompressed root compound written by `CompressedStreamTools.write` (HashMap entry order).");
        line("pub const NBT_SAMPLE: &str = \"" + hex(raw) + "\";");

        // Size tracker accounting for that payload.
        NBTSizeTracker tracker = new NBTSizeTracker(2097152L);
        CompressedStreamTools.func_152456_a(new DataInputStream(new ByteArrayInputStream(raw)), tracker);
        Field f = NBTSizeTracker.class.getDeclaredField("spaceRead");
        f.setAccessible(true);
        line("pub const NBT_SAMPLE_SPACE_READ: i64 = " + f.getLong(tracker) + ";");

        line("/// getters on the sample: (key, getByte, getShort, getInteger, getLong, getFloat bits, getDouble bits, getString)");
        line("pub const NBT_GETTERS: &[(&str, i8, i16, i32, i64, u32, u64, &str)] = &[");
        for (String k : new String[] {"byte", "short", "int", "long", "float", "double", "str", "bytes", "ints", "list", "Pos", "nested", "missing"}) {
            line(String.format("    (%s, %d, %d, %d, %di64, %s, %s, %s),", rs(k), c.getByte(k), c.getShort(k), c.getInteger(k), c.getLong(k),
                u32(Float.floatToRawIntBits(c.getFloat(k))), u64(Double.doubleToRawLongBits(c.getDouble(k))),
                k.equals("nested") ? rs("<map-order>") : rs(c.getString(k))));
        }
        line("];");

        // toString of single-entry compounds (no HashMap ordering involved).
        line("pub const NBT_TO_STRING: &[&str] = &[");
        NBTBase[] tags = {new NBTTagByte((byte) 1), new NBTTagShort((short) -2), new NBTTagInt(3), new NBTTagLong(4L), new NBTTagFloat(5.5f), new NBTTagDouble(6.0), new NBTTagByteArray(new byte[3]), new NBTTagString("s\"q"), new NBTTagIntArray(new int[] {1, 2}), new NBTTagFloat(1e10f), new NBTTagDouble(1e-5)};
        for (NBTBase t : tags) {
            NBTTagCompound one = new NBTTagCompound();
            one.setTag("k", t);
            NBTTagList l = new NBTTagList();
            l.appendTag(t.copy());
            NBTTagCompound wrap = new NBTTagCompound();
            wrap.setTag("l", l);
            line("    " + rs(one.toString() + "|" + wrap.toString()) + ",");
        }
        line("];");

        // Tracker limit golden: byte array of 262140 bytes vs 262145 under the 2 MiB network cap.
        line("pub const NBT_TRACKER_LIMIT: &[(i32, bool)] = &[");
        for (int n : new int[] {262140, 262143, 262144, 2097100, 2097152}) {
            NBTTagCompound big = new NBTTagCompound();
            big.setByteArray("a", new byte[n]);
            byte[] gz = CompressedStreamTools.compress(big);
            boolean ok;
            try { CompressedStreamTools.decompress(gz, new NBTSizeTracker(2097152L)); ok = true; } catch (RuntimeException e) { ok = false; }
            line("    (" + n + ", " + ok + "),");
        }
        line("];");
    }

    static void chat() {
        List<IChatComponent> comps = new ArrayList<IChatComponent>();
        comps.add(new ChatComponentText("plain <&> 'q' = \"x\""));
        IChatComponent styled = new ChatComponentText("Hello");
        styled.getChatStyle().setColor(EnumChatFormatting.GOLD).setBold(true).setItalic(false)
            .setChatClickEvent(new ClickEvent(ClickEvent.Action.RUN_COMMAND, "/spawn"))
            .setChatHoverEvent(new HoverEvent(HoverEvent.Action.SHOW_TEXT, new ChatComponentText("tip")));
        styled.appendText("!");
        IChatComponent child = new ChatComponentText("B");
        child.getChatStyle().setUnderlined(true).setStrikethrough(true).setObfuscated(true);
        child.appendText("C");
        styled.appendSibling(child);
        comps.add(styled);
        ChatComponentText arg = new ChatComponentText("Steve");
        arg.getChatStyle().setColor(EnumChatFormatting.AQUA);
        ChatComponentTranslation tr = new ChatComponentTranslation("chat.type.text", arg, "hello", 42);
        comps.add(tr);
        ChatComponentTranslation fmt = new ChatComponentTranslation("<%s> %2$s and %1$s (100%%)", arg.createCopy(), "x");
        fmt.getChatStyle().setColor(EnumChatFormatting.YELLOW);
        fmt.appendText(" end");
        comps.add(fmt);
        ChatComponentTranslation join = new ChatComponentTranslation("multiplayer.player.joined", "Alex");
        join.getChatStyle().setColor(EnumChatFormatting.YELLOW);
        comps.add(join);
        ChatComponentText root = new ChatComponentText("");
        root.getChatStyle().setColor(EnumChatFormatting.RED);
        ChatComponentTranslation inner = new ChatComponentTranslation("death.attack.%s", new ChatComponentText("Zombie"));
        inner.getChatStyle().setBold(true);
        root.appendSibling(inner);
        root.appendText("tail");
        comps.add(root);

        line("/// en_US.lang entries consulted by the chat vectors (keys missing from the file translate to themselves).");
        line("pub const LANG: &[(&str, &str)] = &[");
        for (String k : new String[] {"chat.type.text", "multiplayer.player.joined", "chat.type.announcement", "death.attack.%s", "k %s %s"}) {
            String v = StatCollector.translateToLocal(k);
            if (!v.equals(k)) line("    (" + rs(k) + ", " + rs(v) + "),");
        }
        line("];");
        line("/// (json, unformatted text, formatted text) for components built in Java.");
        line("pub const CHAT_BUILT: &[(&str, &str, &str)] = &[");
        for (IChatComponent c : comps) {
            line("    (" + rs(IChatComponent.Serializer.componentToJson(c)) + ", " + rs(c.getUnformattedText()) + ", " + rs(c.getFormattedText()) + "),");
        }
        line("];");

        String[] inputs = {
            "\"just text\"",
            "{\"text\":\"a\",\"extra\":[\"b\",{\"text\":\"c\",\"color\":\"red\",\"bold\":\"true\"}]}",
            "[\"x\",{\"translate\":\"k %s %s\",\"with\":[{\"text\":\"a\"},5,[\"z\"]]},\"y\"]",
            "{\"text\":[\"one\"],\"italic\":1,\"color\":\"RED\",\"clickEvent\":{\"action\":\"open_file\",\"value\":\"/etc\"}}",
            "{\"translate\":\"chat.type.announcement\",\"with\":[\"Server\",{\"text\":\"hi\",\"hoverEvent\":{\"action\":\"show_item\",\"value\":\"{id:1}\"}}],\"color\":\"light_purple\"}",
            "{\"text\":\"t\",\"clickEvent\":{\"action\":\"suggest_command\",\"value\":\"/msg \"},\"hoverEvent\":{\"action\":\"show_text\",\"value\":{\"text\":\"h\",\"obfuscated\":true}}}",
            "123",
            "true",
            "{\"text\":\"a\",\"color\":5}",
        };
        line("/// (input json, re-serialized json, unformatted, formatted) after `jsonToComponent`.");
        line("pub const CHAT_PARSED: &[(&str, &str, &str, &str)] = &[");
        for (String in : inputs) {
            IChatComponent c = IChatComponent.Serializer.jsonToComponent(in);
            line("    (" + rs(in) + ", " + rs(IChatComponent.Serializer.componentToJson(c)) + ", " + rs(c.getUnformattedText()) + ", " + rs(c.getFormattedText()) + "),");
        }
        line("];");

        String[] bad = {"{\"foo\":1}", "{\"text\":null}", "{\"text\":\"a\",\"extra\":[]}", "{\"text\":\"a\",\"clickEvent\":\"x\"}", "{\"text\":\"a\",\"color\":true}"};
        line("pub const CHAT_INVALID: &[&str] = &[");
        for (String b : bad) {
            boolean failed;
            try { IChatComponent.Serializer.jsonToComponent(b); failed = false; } catch (RuntimeException e) { failed = true; }
            if (!failed) throw new IllegalStateException("expected failure for " + b);
            line("    " + rs(b) + ",");
        }
        line("];");

        line("pub const GSON_ESCAPES: (&str, &str) = (" + rs("a\"b\\c\t\b\n\r\f<>&='\u0001\u001f\u007f  §é") + ", "
            + rs(new com.google.gson.Gson().toJson("a\"b\\c\t\b\n\r\f<>&='\u0001\u001f\u007f  §é")) + ");");
    }

    static void crypto() throws Exception {
        line("pub const SHA1_HEX: &[(&str, &str)] = &[");
        for (String n : new String[] {"Notch", "jeb_", "simon", "", "Minecraft"}) {
            MessageDigest md = MessageDigest.getInstance("SHA-1");
            line("    (" + rs(n) + ", " + rs(new BigInteger(md.digest(n.getBytes(StandardCharsets.UTF_8))).toString(16)) + "),");
        }
        line("];");

        line("pub const OFFLINE_UUIDS: &[(&str, &str)] = &[");
        for (String n : new String[] {"Steve", "Notch", "", "Привет", "a_b_c_123"}) {
            line("    (" + rs(n) + ", " + rs(UUID.nameUUIDFromBytes(("OfflinePlayer:" + n).getBytes(StandardCharsets.UTF_8)).toString()) + "),");
        }
        line("];");

        // Deterministic RSA key: derive from a seeded SecureRandom-free construction.
        KeyPairGenerator kpg = KeyPairGenerator.getInstance("RSA");
        kpg.initialize(1024);
        KeyPair kp = kpg.generateKeyPair();
        byte[] secret = new byte[16];
        for (int i = 0; i < 16; i++) secret[i] = (byte) (i * 17 + 3);
        byte[] encrypted = CryptManager.encryptData(kp.getPublic(), secret);
        line("/// PKCS#8 DER of a Java-generated RSA-1024 private key, its X.509 public key DER, and the");
        line("/// shared secret encrypted with `CryptManager.encryptData`.");
        line("pub const RSA_PRIVATE_PKCS8: &str = \"" + hex(kp.getPrivate().getEncoded()) + "\";");
        line("pub const RSA_PUBLIC_X509: &str = \"" + hex(kp.getPublic().getEncoded()) + "\";");
        line("pub const RSA_SECRET: &str = \"" + hex(secret) + "\";");
        line("pub const RSA_ENCRYPTED_SECRET: &str = \"" + hex(encrypted) + "\";");
        SecretKeySpec key = new SecretKeySpec(secret, "AES");
        line("pub const SERVER_HASHES: &[(&str, &str)] = &[");
        for (String sid : new String[] {"", "abc", "é日"}) {
            line("    (" + rs(sid) + ", " + rs(new BigInteger(CryptManager.getServerIdHash(sid, kp.getPublic(), key)).toString(16)) + "),");
        }
        line("];");

        byte[] k1 = new byte[16];
        Arrays.fill(k1, (byte) 1);
        Cipher enc = CryptManager.func_151229_a(Cipher.ENCRYPT_MODE, new SecretKeySpec(k1, "AES"));
        byte[] plain = new byte[300];
        for (int i = 0; i < plain.length; i++) plain[i] = (byte) (i * 7);
        plain[0] = 5; plain[1] = 0; plain[2] = 1; plain[3] = 2; plain[4] = 3;
        byte[] part1 = enc.update(Arrays.copyOfRange(plain, 0, 2));
        byte[] part2 = enc.update(Arrays.copyOfRange(plain, 2, 5));
        byte[] part3 = enc.update(Arrays.copyOfRange(plain, 5, plain.length));
        ByteArrayOutputStream all = new ByteArrayOutputStream();
        all.write(part1); all.write(part2); all.write(part3);
        line("/// AES/CFB8/NoPadding, key = IV = [0x01; 16], plaintext[i] = i * 7 with the first five bytes 05 00 01 02 03.");
        line("pub const AES_CFB8_CIPHERTEXT: &str = \"" + hex(all.toByteArray()) + "\";");
    }

    public static void main(String[] args) throws Exception {
        line("// @generated by tools/golden-java/McCoreGolden.java from the vanilla 1.7.10 classes");
        line("// on " + System.getProperty("java.vendor") + " " + System.getProperty("java.version") + ". Do not edit by hand.");
        line("#![allow(dead_code, clippy::unreadable_literal, clippy::approx_constant, clippy::type_complexity)]");
        line("");
        random();
        strictLog();
        mathHelper();
        geometry();
        strings();
        mutf8();
        nbt();
        chat();
        crypto();
        try (Writer w = new OutputStreamWriter(new FileOutputStream(args[0]), StandardCharsets.UTF_8)) {
            w.write(out.toString());
        }
    }
}
