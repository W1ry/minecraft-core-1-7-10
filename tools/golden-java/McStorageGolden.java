// Golden-vector generator for the `mc-storage` crate (NibbleArray,
// ExtendedBlockStorage, RegionFile). Writes Rust source to args[0]:
//
//   crates/mc-storage/tests/golden/vectors.rs
//
// See tools/golden-java/README.md for the build/run commands.

import java.io.*;
import java.lang.reflect.Method;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.*;

import net.minecraft.block.Block;
import net.minecraft.init.Blocks;
import net.minecraft.init.Bootstrap;
import net.minecraft.nbt.*;
import net.minecraft.world.chunk.NibbleArray;
import net.minecraft.world.chunk.storage.ExtendedBlockStorage;
import net.minecraft.world.chunk.storage.RegionFile;
import net.minecraft.world.storage.WorldInfo;
import net.minecraft.server.management.*;
import com.google.gson.JsonObject;
import com.mojang.authlib.GameProfile;

public class McStorageGolden {
    private static final StringBuilder out = new StringBuilder();

    static void line(String s) { out.append(s).append('\n'); }

    static String hex(byte[] b) {
        StringBuilder s = new StringBuilder();
        for (byte x : b) s.append(String.format("%02x", x & 0xff));
        return s.toString();
    }

    static long fnv(byte[] bytes) {
        long h = 0xcbf29ce484222325L;
        for (byte b : bytes) { h ^= (b & 0xff); h *= 0x100000001b3L; }
        return h;
    }

    static String u64(long v) { return "0x" + Long.toHexString(v) + "_u64"; }

    static String rs(String s) {
        StringBuilder b = new StringBuilder("\"");
        for (char c : s.toCharArray()) {
            if (c == '"') b.append("\\\"");
            else if (c == '\\') b.append("\\\\");
            else if (c == '\n') b.append("\\n");
            else if (c >= 0x20 && c < 0x7f) b.append(c);
            else b.append(String.format("\\u{%x}", (int) c));
        }
        return b.append('"').toString();
    }

    static String readFile(File f) throws IOException {
        return new String(Files.readAllBytes(f.toPath()), StandardCharsets.UTF_8);
    }

    static void userLists() throws Exception {
        UUID id = UUID.fromString("069a79f4-44e9-4726-a5be-fca90e38aaf5");
        GameProfile notch = new GameProfile(id, "Notch");
        File dir = Files.createTempDirectory("golden-lists").toFile();

        UserListOps ops = new UserListOps(new File(dir, "ops.json"));
        ops.addEntry(new UserListOpsEntry(notch, 4));
        UserListWhitelist wl = new UserListWhitelist(new File(dir, "whitelist.json"));
        wl.addEntry(new UserListWhitelistEntry(notch));
        UserListBans bans = new UserListBans(new File(dir, "banned-players.json"));
        JsonObject b = new JsonObject();
        b.addProperty("uuid", id.toString());
        b.addProperty("name", "Notch");
        b.addProperty("created", "2014-06-25 12:00:00 +0000");
        b.addProperty("source", "Server");
        b.addProperty("expires", "2015-01-02 03:04:05 +0300");
        b.addProperty("reason", "Griefing <spawn> & more");
        bans.addEntry(new UserListBansEntry(b));
        BanList ips = new BanList(new File(dir, "banned-ips.json"));
        JsonObject ip = new JsonObject();
        ip.addProperty("ip", "10.0.0.7");
        ip.addProperty("created", "2014-06-25 12:00:00 +0000");
        ips.addEntry(new IPBanEntry(ip));
        UserListOps empty = new UserListOps(new File(dir, "empty.json"));
        empty.writeChanges();

        line("/// UserList files written by vanilla (TimeZone UTC).");
        line("pub const OPS_JSON: &str = " + rs(readFile(new File(dir, "ops.json"))) + ";");
        line("pub const WHITELIST_JSON: &str = " + rs(readFile(new File(dir, "whitelist.json"))) + ";");
        line("pub const BANNED_PLAYERS_JSON: &str = " + rs(readFile(new File(dir, "banned-players.json"))) + ";");
        line("pub const BANNED_IPS_JSON: &str = " + rs(readFile(new File(dir, "banned-ips.json"))) + ";");
        line("pub const EMPTY_LIST_JSON: &str = " + rs(readFile(new File(dir, "empty.json"))) + ";");

        File cacheFile = new File(dir, "usercache.json");
        PlayerProfileCache cache = new PlayerProfileCache(null, cacheFile);
        Method add = PlayerProfileCache.class.getDeclaredMethod("func_152651_a", GameProfile.class, Date.class);
        add.setAccessible(true);
        java.text.SimpleDateFormat f = new java.text.SimpleDateFormat("yyyy-MM-dd HH:mm:ss Z");
        add.invoke(cache, new GameProfile(UUID.fromString("00000000-0000-0000-0000-000000000001"), "Alpha"), f.parse("2026-02-28 00:00:00 +0000"));
        add.invoke(cache, notch, f.parse("2026-03-01 10:00:00 +0000"));
        add.invoke(cache, new GameProfile(UUID.fromString("00000000-0000-0000-0000-000000000002"), "Beta"), f.parse("2026-03-02 10:00:00 +0000"));
        cache.func_152658_c();
        line("/// usercache.json after adding Alpha, Notch, Beta (most recent first).");
        line("pub const USERCACHE_JSON: &str = " + rs(readFile(cacheFile)) + ";");
    }

    static void nibbles() {
        NibbleArray n = new NibbleArray(4096, 4);
        Random r = new Random(1234L);
        for (int i = 0; i < 5000; i++) {
            n.set(r.nextInt(16), r.nextInt(16), r.nextInt(16), r.nextInt(40));
        }
        byte[] gets = new byte[4096];
        for (int y = 0; y < 16; y++)
            for (int z = 0; z < 16; z++)
                for (int x = 0; x < 16; x++)
                    gets[y << 8 | z << 4 | x] = (byte) n.get(x, y, z);
        line("/// 5000 sets (x, y, z, value = nextInt(40)) from Random(1234): (data FNV, gets FNV).");
        line("pub const NIBBLE_SETS: (u64, u64) = (" + u64(fnv(n.data)) + ", " + u64(fnv(gets)) + ");");
    }

    static void sections() {
        // Block properties for every id the section code can see.
        StringBuilder air = new StringBuilder(), tick = new StringBuilder();
        for (int id = 0; id < 4096; id++) {
            Block b = Block.getBlockById(id);
            air.append(b == Blocks.air ? '1' : '0');
            tick.append(b.getTickRandomly() ? '1' : '0');
        }
        line("/// Per block id 0..4096: '1' if Block.getBlockById(id) == air / getTickRandomly().");
        line("pub const BLOCK_IS_AIR: &str = \"" + air + "\";");
        line("pub const BLOCK_TICKS: &str = \"" + tick + "\";");

        ExtendedBlockStorage s = new ExtendedBlockStorage(32, true);
        Random r = new Random(99L);
        int[] ids = {0, 1, 2, 3, 12, 18, 31, 59, 81, 83, 104, 141, 175};
        StringBuilder counts = new StringBuilder();
        for (int i = 0; i < 3000; i++) {
            int x = r.nextInt(16), y = r.nextInt(16), z = r.nextInt(16);
            int id = ids[r.nextInt(ids.length)];
            s.setExtBlockID(x, y, z, Block.getBlockById(id));
            s.setExtBlockMetadata(x, y, z, r.nextInt(16));
            s.setExtBlocklightValue(x, y, z, r.nextInt(16));
            s.setExtSkylightValue(x, y, z, r.nextInt(16));
            if (i % 500 == 499) {
                counts.append("(").append(blockRef(s)).append(", ").append(tickRef(s)).append("), ");
            }
        }
        line("/// 3000 random (setExtBlockID, metadata, block light, sky light) from Random(99) over ids");
        line("/// " + Arrays.toString(ids) + ": (blockRefCount, tickRefCount) every 500 steps,");
        line("/// then FNV of the LSB, metadata, block light and sky light arrays.");
        line("pub const SECTION_IDS: &[u16] = &" + Arrays.toString(ids) + ";");
        line("pub const SECTION_COUNTS: &[(i32, i32)] = &[" + counts + "];");
        line("pub const SECTION_ARRAYS: [u64; 4] = [" + u64(fnv(s.getBlockLSBArray())) + ", "
            + u64(fnv(s.getMetadataArray().data)) + ", " + u64(fnv(s.getBlocklightArray().data)) + ", "
            + u64(fnv(s.getSkylightArray().data)) + "];");

        // removeInvalidBlocks over raw ids including unregistered ones (air).
        byte[] raw = new byte[4096];
        for (int i = 0; i < 4096; i++) raw[i] = (byte) (i * 7 + 3);
        ExtendedBlockStorage t = new ExtendedBlockStorage(0, false);
        t.setBlockLSBArray(raw);
        t.removeInvalidBlocks();
        line("/// removeInvalidBlocks over LSB bytes (i * 7 + 3): (blockRefCount, tickRefCount).");
        line("pub const RAW_RECOUNT: (i32, i32) = (" + blockRef(t) + ", " + tickRef(t) + ");");
    }

    static int blockRef(ExtendedBlockStorage s) {
        return (Integer) field(s, "blockRefCount");
    }

    static int tickRef(ExtendedBlockStorage s) {
        return (Integer) field(s, "tickRefCount");
    }

    static Object field(Object o, String name) {
        try {
            java.lang.reflect.Field f = o.getClass().getDeclaredField(name);
            f.setAccessible(true);
            return f.get(o);
        } catch (Exception e) {
            throw new RuntimeException(e);
        }
    }

    static void regions() throws Exception {
        File f = File.createTempFile("golden", ".mca");
        f.delete();
        RegionFile region = new RegionFile(f);
        Method write = RegionFile.class.getDeclaredMethod("write", int.class, int.class, byte[].class, int.class);
        write.setAccessible(true);
        Random r = new Random(4242L);
        StringBuilder script = new StringBuilder();
        for (int i = 0; i < 120; i++) {
            int x = r.nextInt(6), z = r.nextInt(3);
            int kind = r.nextInt(10);
            int len = kind < 6 ? r.nextInt(4000) : kind < 9 ? r.nextInt(20000) : 1000000 + r.nextInt(100000);
            byte[] data = new byte[len];
            for (int k = 0; k < len; k++) data[k] = (byte) (k * 31 + i);
            write.invoke(region, x, z, data, len);
            script.append("(").append(x).append(", ").append(z).append(", ").append(len).append("), ");
        }
        region.close();
        byte[] file = Files.readAllBytes(f.toPath());
        int[] offsets = new int[1024];
        DataInputStream in = new DataInputStream(new ByteArrayInputStream(file));
        for (int i = 0; i < 1024; i++) offsets[i] = in.readInt();
        Arrays.fill(file, 4096, 8192, (byte) 0);
        line("/// 120 raw RegionFile.write calls (x, z, len) from Random(4242); payload byte k of call i is");
        line("/// (k * 31 + i). Final offsets of entries 0..96, file length and FNV with timestamps zeroed.");
        line("pub const REGION_SCRIPT: &[(i32, i32, usize)] = &[" + script + "];");
        StringBuilder offs = new StringBuilder();
        for (int i = 0; i < 96; i++) offs.append(offsets[i]).append(", ");
        line("pub const REGION_OFFSETS: &[i32] = &[" + offs + "];");
        line("pub const REGION_FILE: (usize, u64) = (" + file.length + ", " + u64(fnv(file)) + ");");
        f.delete();

        // A real chunk written through getChunkDataOutputStream (Java zlib).
        File g = File.createTempFile("golden-nbt", ".mca");
        g.delete();
        RegionFile nbtRegion = new RegionFile(g);
        NBTTagCompound root = new NBTTagCompound();
        NBTTagCompound level = new NBTTagCompound();
        level.setInteger("xPos", 7);
        level.setInteger("zPos", -3);
        level.setLong("LastUpdate", 123456789L);
        level.setByteArray("Biomes", new byte[256]);
        NBTTagList sections = new NBTTagList();
        NBTTagCompound sec = new NBTTagCompound();
        sec.setByte("Y", (byte) 0);
        byte[] blocks = new byte[4096];
        for (int i = 0; i < 4096; i++) blocks[i] = (byte) (i % 5);
        sec.setByteArray("Blocks", blocks);
        sec.setByteArray("Data", new byte[2048]);
        sections.appendTag(sec);
        level.setTag("Sections", sections);
        root.setTag("Level", level);
        DataOutputStream dos = nbtRegion.getChunkDataOutputStream(7, 29);
        CompressedStreamTools.write(root, dos);
        dos.close();
        nbtRegion.close();
        ByteArrayOutputStream raw = new ByteArrayOutputStream();
        CompressedStreamTools.write(root, new DataOutputStream(raw));
        line("/// Region file containing chunk (7, 29) written by vanilla, and that chunk's raw NBT.");
        line("pub const NBT_REGION_FILE: &str = \"" + hex(Files.readAllBytes(g.toPath())) + "\";");
        line("pub const NBT_CHUNK: &str = \"" + hex(raw.toByteArray()) + "\";");
        g.delete();
    }

    static byte[] nbtBytes(NBTTagCompound c) throws IOException {
        ByteArrayOutputStream b = new ByteArrayOutputStream();
        CompressedStreamTools.write(c, new DataOutputStream(b));
        return b.toByteArray();
    }

    static void worldInfos() throws IOException {
        List<NBTTagCompound> inputs = new ArrayList<>();
        inputs.add(new NBTTagCompound());

        NBTTagCompound legacy = new NBTTagCompound();
        legacy.setString("generatorName", "DEFAULT");
        legacy.setInteger("GameType", 1);
        legacy.setLong("Time", 5000L);
        inputs.add(legacy);

        NBTTagCompound full = new NBTTagCompound();
        full.setLong("RandomSeed", -1234567890123L);
        full.setString("generatorName", "flat");
        full.setInteger("generatorVersion", 0);
        full.setString("generatorOptions", "2;7,2x3,2;1;village");
        full.setInteger("GameType", 2);
        full.setBoolean("MapFeatures", false);
        full.setInteger("SpawnX", -12);
        full.setInteger("SpawnY", 4);
        full.setInteger("SpawnZ", 99);
        full.setLong("Time", 123456L);
        full.setLong("DayTime", 6000L);
        full.setLong("SizeOnDisk", 77L);
        full.setString("LevelName", "world");
        full.setInteger("version", 19133);
        full.setInteger("rainTime", 300);
        full.setBoolean("raining", true);
        full.setInteger("thunderTime", 400);
        full.setBoolean("thundering", false);
        full.setBoolean("hardcore", true);
        full.setBoolean("allowCommands", true);
        full.setBoolean("initialized", false);
        NBTTagCompound rules = new NBTTagCompound();
        rules.setString("doDaylightCycle", "false");
        rules.setString("customRule", "42");
        full.setTag("GameRules", rules);
        NBTTagCompound player = new NBTTagCompound();
        player.setInteger("Dimension", -1);
        full.setTag("Player", player);
        inputs.add(full);

        NBTTagCompound largeBiomes = new NBTTagCompound();
        largeBiomes.setString("generatorName", "LARGEBIOMES");
        largeBiomes.setString("generatorOptions", "ignored-not-read?");
        largeBiomes.setLong("Time", 9L);
        inputs.add(largeBiomes);

        line("/// WorldInfo round trips: (input NBT, new WorldInfo(input).getNBTTagCompound() with LastPlayed = 0).");
        line("pub const WORLD_INFOS: &[(&str, &str)] = &[");
        for (NBTTagCompound in : inputs) {
            NBTTagCompound outTag = new WorldInfo(in).getNBTTagCompound();
            outTag.setLong("LastPlayed", 0L);
            line("    (\"" + hex(nbtBytes(in)) + "\", \"" + hex(nbtBytes(outTag)) + "\"),");
        }
        line("];");
    }

    public static void main(String[] args) throws Exception {
        TimeZone.setDefault(TimeZone.getTimeZone("UTC"));
        Bootstrap.register();
        line("// @generated by tools/golden-java/McStorageGolden.java from the vanilla 1.7.10 classes.");
        line("// Do not edit by hand; see tools/golden-java/README.md.");
        line("#![allow(dead_code, clippy::unreadable_literal)]");
        line("");
        nibbles();
        sections();
        regions();
        worldInfos();
        userLists();
        try (Writer w = new OutputStreamWriter(new FileOutputStream(args[0]), StandardCharsets.UTF_8)) {
            w.write(out.toString());
        }
    }
}
