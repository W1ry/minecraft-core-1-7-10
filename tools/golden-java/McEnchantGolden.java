// Generates golden vectors for mc-world::enchant and ContainerEnchantment
// from the vanilla 1.7.10 classes:
//
//   crates/mc-world/tests/golden/enchant_vectors.rs
//
// Covers:
// - weight, max_level, min/max enchantability for all 24 vanilla enchantments
// - canApplyTogether for every pair of the 24 vanilla enchantments
// - canApply for every enchantment x every registered item
// - calcItemStackEnchantability (slots 0..2) and buildEnchantmentList for every
//   item with getItemEnchantability() > 0 (plus non-enchantable controls)
//   across bookshelf counts 0..=15 and multiple seeds
// - TileEntityEnchantmentTable NBT (plain and CustomName)
// - ContainerEnchantment bookshelf layouts (0..15, blocked) and full replay scene
//
// See tools/golden-java/README.md for build/run commands.

import java.io.*;
import java.lang.reflect.*;
import java.nio.charset.StandardCharsets;
import java.util.*;

import com.mojang.authlib.GameProfile;
import net.minecraft.block.Block;
import net.minecraft.enchantment.Enchantment;
import net.minecraft.enchantment.EnchantmentData;
import net.minecraft.enchantment.EnchantmentHelper;
import net.minecraft.entity.Entity;
import net.minecraft.entity.EnumCreatureType;
import net.minecraft.entity.item.EntityItem;
import net.minecraft.entity.player.EntityPlayer;
import net.minecraft.init.Blocks;
import net.minecraft.init.Bootstrap;
import net.minecraft.init.Items;
import net.minecraft.inventory.ContainerEnchantment;
import net.minecraft.inventory.ContainerRepair;
import net.minecraft.item.Item;
import net.minecraft.item.ItemStack;
import net.minecraft.nbt.*;
import net.minecraft.profiler.Profiler;
import net.minecraft.tileentity.TileEntityEnchantmentTable;
import net.minecraft.util.ChunkCoordinates;
import net.minecraft.util.IChatComponent;
import net.minecraft.util.IProgressUpdate;
import net.minecraft.world.ChunkPosition;
import net.minecraft.world.World;
import net.minecraft.world.WorldProvider;
import net.minecraft.world.WorldSettings;
import net.minecraft.world.WorldType;
import net.minecraft.world.chunk.Chunk;
import net.minecraft.world.chunk.IChunkProvider;
import net.minecraft.world.storage.MapData;
import net.minecraft.world.storage.SaveHandlerMP;

public class McEnchantGolden {
    private static final StringBuilder out = new StringBuilder();

    static void line(String s) { out.append(s).append('\n'); }

    static String hex(byte[] b) {
        StringBuilder s = new StringBuilder();
        for (byte x : b) s.append(String.format("%02x", x & 0xff));
        return s.toString();
    }

    static byte[] rawNbt(NBTTagCompound c) throws IOException {
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        CompressedStreamTools.write(c, new DataOutputStream(bytes));
        return bytes.toByteArray();
    }

    static String fmtStack(ItemStack s) throws IOException {
        if (s == null) return "None";
        int id = Item.getIdFromItem(s.getItem());
        String tag = s.hasTagCompound() ? "Some(\"" + hex(rawNbt(s.getTagCompound())) + "\")" : "None";
        return "Some((" + id + ", " + s.stackSize + ", " + s.getMetadata() + ", " + tag + "))";
    }

    static class TestProvider implements IChunkProvider {
        final World world;
        final Map<Long, Chunk> chunks = new HashMap<>();
        TestProvider(World world) { this.world = world; }
        long key(int x, int z) { return ((long) x << 32) | (z & 0xffffffffL); }
        public boolean chunkExists(int x, int z) { return chunks.containsKey(key(x, z)); }
        public Chunk provideChunk(int x, int z) {
            return chunks.computeIfAbsent(key(x, z), k -> new Chunk(world, x, z));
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
        final Map<String, MapData> maps = new HashMap<>();
        TestWorld() {
            super(new SaveHandlerMP(), "golden",
                new WorldSettings(0L, WorldSettings.GameType.SURVIVAL, false, false, WorldType.FLAT),
                (WorldProvider) null, new Profiler());
        }
        protected IChunkProvider createChunkProvider() { return new TestProvider(this); }
        protected int getRenderDistanceChunks() { return 10; }
        public Entity getEntityByID(int id) { return null; }
        public net.minecraft.world.WorldSavedData loadItemData(Class cls, String id) {
            return maps.get(id);
        }
        public void setItemData(String id, net.minecraft.world.WorldSavedData data) {
            if (data instanceof MapData) maps.put(id, (MapData) data);
        }
    }

    static class TestPlayer extends EntityPlayer {
        final List<ItemStack> dropped = new ArrayList<>();
        TestPlayer(World w, String name) {
            super(w, new GameProfile(UUID.nameUUIDFromBytes(name.getBytes(StandardCharsets.UTF_8)), name));
        }
        public void addChatMessage(IChatComponent c) {}
        public boolean canCommandSenderUseCommand(int p, String c) { return false; }
        public ChunkCoordinates getCommandSenderPosition() { return new ChunkCoordinates(0, 64, 0); }
        public EntityItem dropPlayerItemWithRandomChoice(ItemStack stack, boolean unused) {
            if (stack != null) dropped.add(stack.copy());
            return null;
        }
    }

    static void setContainerRand(ContainerEnchantment c, long seed) throws Exception {
        Field f = ContainerEnchantment.class.getDeclaredField("rand");
        f.setAccessible(true);
        f.set(c, new Random(seed));
    }

    public static void main(String[] args) throws Exception {
        Bootstrap.register();

        List<Enchantment> enchs = new ArrayList<>();
        for (Enchantment e : Enchantment.enchantmentsList) {
            if (e != null) enchs.add(e);
        }

        TreeMap<Integer, Item> items = new TreeMap<>();
        for (Object o : Item.itemRegistry) {
            Item item = (Item) o;
            items.put(Item.getIdFromItem(item), item);
        }

        line("// @generated by tools/golden-java/McEnchantGolden.java from the vanilla 1.7.10 classes.");
        line("// Do not edit by hand; see tools/golden-java/README.md.");
        line("#![allow(clippy::unreadable_literal, clippy::too_many_lines, clippy::type_complexity)]");
        line("");

        // 0. Enchantment metadata and min/max enchantability bounds for every level
        line("pub const ENCHANT_BOUNDS: &[(u8, i32, i32, i32, i32, i32)] = &[");
        for (Enchantment e : enchs) {
            for (int lvl = e.getMinLevel(); lvl <= e.getMaxLevel(); lvl++) {
                line("    (" + e.effectId + ", " + e.getWeight() + ", " + e.getMaxLevel()
                    + ", " + lvl + ", " + e.getMinEnchantability(lvl)
                    + ", " + e.getMaxEnchantability(lvl) + "),");
            }
        }
        line("];");
        line("");

        // 1. canApplyTogether for every pair
        line("pub const CAN_APPLY_TOGETHER: &[(u8, u8, bool)] = &[");
        for (Enchantment a : enchs) {
            StringBuilder row = new StringBuilder("    ");
            for (Enchantment b : enchs) {
                row.append("(").append(a.effectId).append(", ").append(b.effectId)
                   .append(", ").append(a.canApplyTogether(b)).append("), ");
            }
            line(row.toString());
        }
        line("];");
        line("");

        // 2. canApply for every enchantment x every registered item
        line("pub const ALL_ITEM_IDS: &[u16] = &[");
        {
            StringBuilder row = new StringBuilder("    ");
            for (int id : items.keySet()) row.append(id).append(", ");
            line(row.toString());
        }
        line("];");
        line("");
        line("pub const CAN_APPLY: &[(u8, &[u16])] = &[");
        for (Enchantment e : enchs) {
            StringBuilder row = new StringBuilder("    (" + e.effectId + ", &[");
            for (Map.Entry<Integer, Item> entry : items.entrySet()) {
                ItemStack stack = new ItemStack(entry.getValue());
                if (e.canApply(stack)) {
                    row.append(entry.getKey()).append(", ");
                }
            }
            row.append("]),");
            line(row.toString());
        }
        line("];");
        line("");

        // 3. calcItemStackEnchantability + buildEnchantmentList
        List<Integer> testItems = new ArrayList<>();
        for (Map.Entry<Integer, Item> entry : items.entrySet()) {
            if (entry.getValue().getItemEnchantability() > 0) {
                testItems.add(entry.getKey());
            }
        }
        testItems.add(Item.getIdFromItem(Items.diamond_hoe));
        testItems.add(Item.getIdFromItem(Items.shears));
        testItems.add(Item.getIdFromItem(Items.apple));

        long[] seeds = { 1L, 42L, 123456789L, 109703L };

        line("/// (item_id, seed, bookshelves, [slot0, slot1, slot2], [list0, list1, list2])");
        line("pub const ENCHANT_CASES: &[(u16, i64, i32, [i32; 3], [&[(u8, i32)]; 3])] = &[");
        for (int itemId : testItems) {
            Item item = items.get(itemId);
            ItemStack stack = new ItemStack(item);
            for (long seed : seeds) {
                for (int shelves = 0; shelves <= 15; shelves++) {
                    Random rand = new Random(seed);
                    int[] levels = new int[3];
                    for (int slot = 0; slot < 3; slot++) {
                        levels[slot] = EnchantmentHelper.calcItemStackEnchantability(rand, slot, shelves, stack);
                    }
                    StringBuilder lists = new StringBuilder("[");
                    for (int slot = 0; slot < 3; slot++) {
                        if (slot > 0) lists.append(", ");
                        lists.append("&[");
                        @SuppressWarnings("unchecked")
                        List<EnchantmentData> list = EnchantmentHelper.buildEnchantmentList(rand, stack, levels[slot]);
                        if (list != null) {
                            for (EnchantmentData d : list) {
                                lists.append("(").append(d.enchantmentobj.effectId)
                                     .append(", ").append(d.enchantmentLevel).append("), ");
                            }
                        }
                        lists.append("]");
                    }
                    lists.append("]");
                    line("    (" + itemId + ", " + seed + "_i64, " + shelves
                        + ", [" + levels[0] + ", " + levels[1] + ", " + levels[2] + "], "
                        + lists + "),");
                }
            }
        }
        line("];");
        line("");

        // 4. TileEntityEnchantmentTable NBT
        {
            TileEntityEnchantmentTable plain = new TileEntityEnchantmentTable();
            plain.xCoord = 8; plain.yCoord = 64; plain.zCoord = 8;
            NBTTagCompound c1 = new NBTTagCompound();
            plain.writeToNBT(c1);

            TileEntityEnchantmentTable named = new TileEntityEnchantmentTable();
            named.xCoord = 8; named.yCoord = 64; named.zCoord = 8;
            named.func_145920_a("Arcane Table");
            NBTTagCompound c2 = new NBTTagCompound();
            named.writeToNBT(c2);

            line("pub const TILE_PLAIN_NBT: &str = \"" + hex(rawNbt(c1)) + "\";");
            line("pub const TILE_NAMED_NBT: &str = \"" + hex(rawNbt(c2)) + "\";");
            line("");
        }

        // 5. Bookshelf layouts for ContainerEnchantment
        {
            int shelfId = Block.getIdFromBlock(Blocks.bookshelf);
            int stoneId = Block.getIdFromBlock(Blocks.stone);
            List<int[]> ring = new ArrayList<>();
            for (int dx = -2; dx <= 2; dx++) {
                for (int dz = -2; dz <= 2; dz++) {
                    if (Math.abs(dx) == 2 || Math.abs(dz) == 2) {
                        ring.add(new int[]{8 + dx, 64, 8 + dz, shelfId});
                        ring.add(new int[]{8 + dx, 65, 8 + dz, shelfId});
                    }
                }
            }

            Object[][] layouts = new Object[][] {
                { "empty", new int[0][] },
                { "four_shelves", new int[][] { {6,64,6,shelfId}, {6,65,6,shelfId}, {10,64,8,shelfId}, {10,65,8,shelfId} } },
                { "blocked_corner", new int[][] { {6,64,6,shelfId}, {6,65,6,shelfId}, {10,64,8,shelfId}, {10,65,8,shelfId}, {7,64,7,stoneId} } },
                { "blocked_upper", new int[][] { {6,64,6,shelfId}, {6,65,6,shelfId}, {10,64,8,shelfId}, {10,65,8,shelfId}, {9,65,8,stoneId} } },
                { "full_ring", ring.toArray(new int[0][]) },
            };

            line("/// (name, &[(x, y, z, block_id)], [lvl0, lvl1, lvl2])");
            line("pub const SHELF_LAYOUTS: &[(&str, &[(i32, i32, i32, u16)], [i32; 3])] = &[");
            for (Object[] layout : layouts) {
                String lname = (String) layout[0];
                int[][] blocks = (int[][]) layout[1];
                TestWorld w = new TestWorld();
                w.setBlock(8, 64, 8, Blocks.enchanting_table, 0, 0);
                StringBuilder bs = new StringBuilder("&[");
                for (int[] b : blocks) {
                    w.setBlock(b[0], b[1], b[2], Block.getBlockById(b[3]), 0, 0);
                    bs.append("(").append(b[0]).append(", ").append(b[1]).append(", ").append(b[2]).append(", ").append(b[3]).append("), ");
                }
                bs.append("]");
                TestPlayer p = new TestPlayer(w, "ShelfTester");
                ContainerEnchantment c = new ContainerEnchantment(p.inventory, w, 8, 64, 8);
                setContainerRand(c, 12345L);
                c.tableInventory.setInventorySlotContents(0, new ItemStack(Items.diamond_pickaxe, 1, 0));
                line("    (\"" + lname + "\", " + bs + ", [" + c.enchantLevels[0] + ", " + c.enchantLevels[1] + ", " + c.enchantLevels[2] + "]),");
            }
            line("];");
            line("");
        }

        // 6. Full ContainerEnchantment replay scene
        {
            TestWorld w = new TestWorld();
            w.setBlock(8, 64, 8, Blocks.enchanting_table, 0, 0);
            for (int dx = -2; dx <= 2; dx++) {
                for (int dz = -2; dz <= 2; dz++) {
                    if (Math.abs(dx) == 2 || Math.abs(dz) == 2) {
                        w.setBlock(8 + dx, 64, 8 + dz, Blocks.bookshelf, 0, 0);
                        w.setBlock(8 + dx, 65, 8 + dz, Blocks.bookshelf, 0, 0);
                    }
                }
            }
            TestPlayer p = new TestPlayer(w, "Enchanter");
            p.inventory.setInventorySlotContents(9, new ItemStack(Items.diamond_pickaxe, 1, 0));
            p.inventory.setInventorySlotContents(10, new ItemStack(Items.iron_chestplate, 1, 0));
            p.inventory.setInventorySlotContents(11, new ItemStack(Items.book, 3, 0));
            p.experienceLevel = 5;

            ContainerEnchantment c = new ContainerEnchantment(p.inventory, w, 8, 64, 8);
            setContainerRand(c, 9999L);

            c.slotClick(1, 0, 1, p);
            int[] lvls1 = c.enchantLevels.clone();

            boolean ref1 = c.enchantItem(p, 2);
            int xpAfterRef = p.experienceLevel;
            ItemStack pickAfterRef = c.tableInventory.getStackInSlot(0).copy();

            p.experienceLevel = 30;
            boolean ok1 = c.enchantItem(p, 2);
            int xpAfterPick = p.experienceLevel;
            ItemStack pickEnchanted = c.tableInventory.getStackInSlot(0).copy();
            int[] lvlsAfterPick = c.enchantLevels.clone();

            c.slotClick(0, 0, 1, p);

            c.slotClick(2, 0, 1, p);
            int[] lvlsChest = c.enchantLevels.clone();
            boolean ok2 = c.enchantItem(p, 1);
            int xpAfterChest = p.experienceLevel;
            ItemStack chestEnchanted = c.tableInventory.getStackInSlot(0).copy();
            c.slotClick(0, 0, 1, p);

            c.slotClick(3, 0, 1, p);
            ItemStack booksLeft = p.inventory.getStackInSlot(11).copy();
            int[] lvlsBook = c.enchantLevels.clone();

            p.experienceLevel = 0;
            p.capabilities.isCreativeMode = true;
            boolean ok3 = c.enchantItem(p, 2);
            ItemStack bookEnchanted = c.tableInventory.getStackInSlot(0).copy();

            // A second book with a container rand whose list has exactly two
            // enchantments: one of the two is left out.
            c.slotClick(0, 0, 1, p);
            c.slotClick(3, 0, 1, p);
            int[] lvlsBook2 = c.enchantLevels.clone();
            long bookSeed = 1;
            while (true) {
                java.util.List l = EnchantmentHelper.buildEnchantmentList(new Random(bookSeed), new ItemStack(Items.book), lvlsBook2[2]);
                if (l != null && l.size() == 2) break;
                bookSeed++;
            }
            setContainerRand(c, bookSeed);
            boolean ok4 = c.enchantItem(p, 2);
            ItemStack book2 = c.tableInventory.getStackInSlot(0).copy();
            // The enchanted pickaxe back on the table is not enchantable:
            // levels 0, and a survival player with 30 levels is refused.
            c.slotClick(0, 0, 1, p);
            int pickSlot = -1;
            for (int i = 1; i < 37; i++) {
                net.minecraft.inventory.Slot sl = (net.minecraft.inventory.Slot) c.inventorySlots.get(i);
                if (sl.getHasStack() && sl.getStack().getItem() == Items.diamond_pickaxe) pickSlot = i;
            }
            c.slotClick(pickSlot, 0, 1, p);
            int[] lvlsRe = c.enchantLevels.clone();
            p.capabilities.isCreativeMode = false;
            p.experienceLevel = 30;
            boolean ok5 = c.enchantItem(p, 2);
            int xpRe = p.experienceLevel;
            ItemStack pickRe = c.tableInventory.getStackInSlot(0).copy();

            c.onContainerClosed(p);
            ItemStack droppedBook = p.dropped.get(0);

            line("pub const SCENE_LVLS_PICK: [i32; 3] = [" + lvls1[0] + ", " + lvls1[1] + ", " + lvls1[2] + "];");
            line("pub const SCENE_REFUSED: bool = " + ref1 + ";");
            line("pub const SCENE_XP_AFTER_REF: i32 = " + xpAfterRef + ";");
            line("pub const SCENE_PICK_AFTER_REF: Option<(u16, i32, i32, Option<&str>)> = " + fmtStack(pickAfterRef) + ";");
            line("pub const SCENE_OK_PICK: bool = " + ok1 + ";");
            line("pub const SCENE_XP_AFTER_PICK: i32 = " + xpAfterPick + ";");
            line("pub const SCENE_PICK_ENCHANTED: Option<(u16, i32, i32, Option<&str>)> = " + fmtStack(pickEnchanted) + ";");
            line("pub const SCENE_LVLS_AFTER_PICK: [i32; 3] = [" + lvlsAfterPick[0] + ", " + lvlsAfterPick[1] + ", " + lvlsAfterPick[2] + "];");
            line("pub const SCENE_LVLS_CHEST: [i32; 3] = [" + lvlsChest[0] + ", " + lvlsChest[1] + ", " + lvlsChest[2] + "];");
            line("pub const SCENE_OK_CHEST: bool = " + ok2 + ";");
            line("pub const SCENE_XP_AFTER_CHEST: i32 = " + xpAfterChest + ";");
            line("pub const SCENE_CHEST_ENCHANTED: Option<(u16, i32, i32, Option<&str>)> = " + fmtStack(chestEnchanted) + ";");
            line("pub const SCENE_BOOKS_LEFT: Option<(u16, i32, i32, Option<&str>)> = " + fmtStack(booksLeft) + ";");
            line("pub const SCENE_LVLS_BOOK: [i32; 3] = [" + lvlsBook[0] + ", " + lvlsBook[1] + ", " + lvlsBook[2] + "];");
            line("pub const SCENE_OK_BOOK: bool = " + ok3 + ";");
            line("pub const SCENE_BOOK_ENCHANTED: Option<(u16, i32, i32, Option<&str>)> = " + fmtStack(bookEnchanted) + ";");
            line("pub const SCENE_DROPPED_BOOK: Option<(u16, i32, i32, Option<&str>)> = " + fmtStack(droppedBook) + ";");
            line("pub const SCENE_LVLS_BOOK2: [i32; 3] = [" + lvlsBook2[0] + ", " + lvlsBook2[1] + ", " + lvlsBook2[2] + "];");
            line("pub const SCENE_BOOK_SEED: i64 = " + bookSeed + ";");
            line("pub const SCENE_OK_BOOK2: bool = " + ok4 + ";");
            line("pub const SCENE_BOOK2: Option<(u16, i32, i32, Option<&str>)> = " + fmtStack(book2) + ";");
            line("pub const SCENE_PICK_SLOT: i32 = " + pickSlot + ";");
            line("pub const SCENE_LVLS_RE: [i32; 3] = [" + lvlsRe[0] + ", " + lvlsRe[1] + ", " + lvlsRe[2] + "];");
            line("pub const SCENE_OK_RE: bool = " + ok5 + ";");
            line("pub const SCENE_XP_RE: i32 = " + xpRe + ";");
            line("pub const SCENE_PICK_RE: Option<(u16, i32, i32, Option<&str>)> = " + fmtStack(pickRe) + ";");
        }

        // 7. ContainerRepair (anvil) replay
        {
            class RepairWorld extends TestWorld {
                final java.util.List<Integer> aux = new java.util.ArrayList<>();
                @Override
                public void playAuxSFX(int id, int x, int y, int z, int data) {
                    aux.add(id);
                }
            }
            RepairWorld rw = new RepairWorld();
            rw.setBlock(8, 64, 8, Blocks.anvil, 1, 0); // facing 1, damage 0
            TestPlayer rp = new TestPlayer(rw, "AnvilTester");

            // Find seeds where player.getRNG().nextFloat() < 0.12F and >= 0.12F
            long hitSeed = 0;
            while (new Random(hitSeed).nextFloat() >= 0.12F) hitSeed++;
            long missSeed = 0;
            while (new Random(missSeed).nextFloat() < 0.12F) missSeed++;

            // Case A: Repair damaged diamond pickaxe (dmg 1000) with 5 diamonds (uses 3)
            ContainerRepair cr = new ContainerRepair(rp.inventory, rw, 8, 64, 8, rp);
            rp.experienceLevel = 30;
            cr.putStackInSlot(0, new ItemStack(Items.diamond_pickaxe, 1, 1000));
            cr.putStackInSlot(1, new ItemStack(Items.diamond, 5, 0));
            int costA = cr.maximumCost;
            ItemStack outA = cr.getSlot(2).getStack() == null ? null : cr.getSlot(2).getStack().copy();

            // Too few levels -> cannot take
            rp.experienceLevel = 1;
            cr.slotClick(2, 0, 0, rp);
            ItemStack cursorTooFew = rp.inventory.getItemStack() == null ? null : rp.inventory.getItemStack().copy();

            // Enough levels + missSeed -> takes output, levels reduced, 3 diamonds used, aux 1021, anvil meta stays 1
            rp.experienceLevel = 30;
            rp.getRNG().setSeed(missSeed);
            cr.slotClick(2, 0, 0, rp);
            ItemStack tookA = rp.inventory.getItemStack() == null ? null : rp.inventory.getItemStack().copy();
            rp.inventory.setItemStack(null);
            ItemStack leftIn1A = cr.getSlot(1).getStack() == null ? null : cr.getSlot(1).getStack().copy();
            int xpAfterA = rp.experienceLevel;
            int metaAfterA = rw.getBlockMetadata(8, 64, 8);
            int auxAfterA = rw.aux.get(rw.aux.size() - 1);

            // Case B: Combine two damaged iron swords with Sharpness 2 + Sharpness 2 (and Unbreaking 1) -> Sharpness 3 + Unbreaking 1 + 12% bonus
            ItemStack sw1 = new ItemStack(Items.iron_sword, 1, 200);
            sw1.addEnchantment(Enchantment.sharpness, 2);
            ItemStack sw2 = new ItemStack(Items.iron_sword, 1, 180);
            sw2.addEnchantment(Enchantment.sharpness, 2);
            sw2.addEnchantment(Enchantment.unbreaking, 1);
            cr.putStackInSlot(0, sw1);
            cr.putStackInSlot(1, sw2);
            int costB = cr.maximumCost;
            ItemStack outB = cr.getSlot(2).getStack() == null ? null : cr.getSlot(2).getStack().copy();

            // Case C: Enchanted tool + Enchanted Book (compatible + incompatible + max level cap)
            ItemStack pickC = new ItemStack(Items.diamond_pickaxe, 1, 0);
            pickC.addEnchantment(Enchantment.efficiency, 5);
            pickC.addEnchantment(Enchantment.fortune, 3);
            ItemStack bookC = new ItemStack(Items.enchanted_book, 1, 0);
            Items.enchanted_book.addEnchantment(bookC, new EnchantmentData(Enchantment.efficiency, 5)); // capped at 5
            Items.enchanted_book.addEnchantment(bookC, new EnchantmentData(Enchantment.silkTouch, 1));  // incompatible with fortune!
            Items.enchanted_book.addEnchantment(bookC, new EnchantmentData(Enchantment.unbreaking, 2)); // compatible
            Items.enchanted_book.addEnchantment(bookC, new EnchantmentData(Enchantment.sharpness, 3));  // cannot apply to pickaxe in survival
            cr.putStackInSlot(0, pickC);
            cr.putStackInSlot(1, bookC);
            int costC = cr.maximumCost;
            ItemStack outC = cr.getSlot(2).getStack() == null ? null : cr.getSlot(2).getStack().copy();

            // Creative mode allows sharpness on pickaxe
            rp.capabilities.isCreativeMode = true;
            cr.updateRepairOutput();
            int costCCreative = cr.maximumCost;
            ItemStack outCCreative = cr.getSlot(2).getStack() == null ? null : cr.getSlot(2).getStack().copy();
            rp.capabilities.isCreativeMode = false;

            // Case D: Book + Book
            ItemStack b1 = new ItemStack(Items.enchanted_book, 1, 0);
            Items.enchanted_book.addEnchantment(b1, new EnchantmentData(Enchantment.sharpness, 3));
            ItemStack b2 = new ItemStack(Items.enchanted_book, 1, 0);
            Items.enchanted_book.addEnchantment(b2, new EnchantmentData(Enchantment.sharpness, 3));
            Items.enchanted_book.addEnchantment(b2, new EnchantmentData(Enchantment.fireAspect, 1));
            cr.putStackInSlot(0, b1);
            cr.putStackInSlot(1, b2);
            int costD = cr.maximumCost;
            ItemStack outD = cr.getSlot(2).getStack() == null ? null : cr.getSlot(2).getStack().copy();

            // Case E: Renaming (damageable vs stackable, same as default name, clearing, and rename-only cap 39)
            cr.putStackInSlot(1, null);
            cr.putStackInSlot(0, new ItemStack(Items.diamond_sword, 1, 0));
            cr.updateItemName("Diamond Sword"); // matches getDisplayName -> no rename!
            int costESame = cr.maximumCost;
            ItemStack outESame = cr.getSlot(2).getStack() == null ? null : cr.getSlot(2).getStack().copy();
            cr.updateItemName("Excalibur");
            int costERename = cr.maximumCost;
            ItemStack outERename = cr.getSlot(2).getStack() == null ? null : cr.getSlot(2).getStack().copy();
            cr.putStackInSlot(0, new ItemStack(Items.apple, 3, 0));
            cr.updateItemName("Snack");
            int costEStack = cr.maximumCost;
            ItemStack outEStack = cr.getSlot(2).getStack() == null ? null : cr.getSlot(2).getStack().copy();
            ItemStack highPenalty = new ItemStack(Items.diamond_sword, 1, 0);
            highPenalty.setRepairCost(35);
            cr.putStackInSlot(0, highPenalty);
            cr.updateItemName("Capped");
            int costECap39 = cr.maximumCost;
            ItemStack outECap39 = cr.getSlot(2).getStack() == null ? null : cr.getSlot(2).getStack().copy();
            // Clearing custom name
            ItemStack namedSword = new ItemStack(Items.diamond_sword, 1, 0);
            namedSword.setStackDisplayName("Old");
            cr.putStackInSlot(0, namedSword);
            cr.updateItemName("");
            int costEClear = cr.maximumCost;
            ItemStack outEClear = cr.getSlot(2).getStack() == null ? null : cr.getSlot(2).getStack().copy();

            // Case F: 40-level limit (Too Expensive) in survival vs creative
            ItemStack expSword = new ItemStack(Items.diamond_sword, 1, 500);
            expSword.setRepairCost(39);
            cr.putStackInSlot(0, expSword);
            cr.putStackInSlot(1, new ItemStack(Items.diamond, 1, 0));
            int costF = cr.maximumCost;
            ItemStack outF = cr.getSlot(2).getStack() == null ? null : cr.getSlot(2).getStack().copy();
            rp.capabilities.isCreativeMode = true;
            cr.updateRepairOutput();
            int costFCreative = cr.maximumCost;
            ItemStack outFCreative = cr.getSlot(2).getStack() == null ? null : cr.getSlot(2).getStack().copy();
            rp.capabilities.isCreativeMode = false;

            // Case G: Anvil damage (0 -> 1) and shatter (2 -> air, aux 1020) with hitSeed
            cr.updateItemName("");
            cr.putStackInSlot(0, new ItemStack(Items.diamond_pickaxe, 1, 100));
            cr.putStackInSlot(1, new ItemStack(Items.diamond, 1, 0));
            rp.experienceLevel = 30;
            rp.getRNG().setSeed(hitSeed);
            cr.slotClick(2, 0, 0, rp);
            rp.inventory.setItemStack(null);
            int metaDamaged = rw.getBlockMetadata(8, 64, 8);
            int auxDamaged = rw.aux.get(rw.aux.size() - 1);

            rw.setBlock(8, 64, 8, Blocks.anvil, 1 | (2 << 2), 0);
            cr.putStackInSlot(0, new ItemStack(Items.diamond_pickaxe, 1, 100));
            cr.putStackInSlot(1, new ItemStack(Items.diamond, 1, 0));
            rp.getRNG().setSeed(hitSeed);
            cr.slotClick(2, 0, 0, rp);
            rp.inventory.setItemStack(null);
            int blockBroken = Block.getIdFromBlock(rw.getBlock(8, 64, 8));
            int auxBroken = rw.aux.get(rw.aux.size() - 1);

            cr.onContainerClosed(rp);

            line("pub const REPAIR_HIT_SEED: i64 = " + hitSeed + ";");
            line("pub const REPAIR_MISS_SEED: i64 = " + missSeed + ";");
            line("pub const REPAIR_COST_A: i32 = " + costA + ";");
            line("pub const REPAIR_OUT_A: Option<(u16, i32, i32, Option<&str>)> = " + fmtStack(outA) + ";");
            line("pub const REPAIR_CURSOR_TOO_FEW: Option<(u16, i32, i32, Option<&str>)> = " + fmtStack(cursorTooFew) + ";");
            line("pub const REPAIR_TOOK_A: Option<(u16, i32, i32, Option<&str>)> = " + fmtStack(tookA) + ";");
            line("pub const REPAIR_LEFT_IN_1_A: Option<(u16, i32, i32, Option<&str>)> = " + fmtStack(leftIn1A) + ";");
            line("pub const REPAIR_XP_AFTER_A: i32 = " + xpAfterA + ";");
            line("pub const REPAIR_META_AFTER_A: i32 = " + metaAfterA + ";");
            line("pub const REPAIR_AUX_AFTER_A: i32 = " + auxAfterA + ";");
            line("pub const REPAIR_COST_B: i32 = " + costB + ";");
            line("pub const REPAIR_OUT_B: Option<(u16, i32, i32, Option<&str>)> = " + fmtStack(outB) + ";");
            line("pub const REPAIR_COST_C: i32 = " + costC + ";");
            line("pub const REPAIR_OUT_C: Option<(u16, i32, i32, Option<&str>)> = " + fmtStack(outC) + ";");
            line("pub const REPAIR_COST_C_CREATIVE: i32 = " + costCCreative + ";");
            line("pub const REPAIR_OUT_C_CREATIVE: Option<(u16, i32, i32, Option<&str>)> = " + fmtStack(outCCreative) + ";");
            line("pub const REPAIR_COST_D: i32 = " + costD + ";");
            line("pub const REPAIR_OUT_D: Option<(u16, i32, i32, Option<&str>)> = " + fmtStack(outD) + ";");
            line("pub const REPAIR_COST_E_SAME: i32 = " + costESame + ";");
            line("pub const REPAIR_OUT_E_SAME: Option<(u16, i32, i32, Option<&str>)> = " + fmtStack(outESame) + ";");
            line("pub const REPAIR_COST_E_RENAME: i32 = " + costERename + ";");
            line("pub const REPAIR_OUT_E_RENAME: Option<(u16, i32, i32, Option<&str>)> = " + fmtStack(outERename) + ";");
            line("pub const REPAIR_COST_E_STACK: i32 = " + costEStack + ";");
            line("pub const REPAIR_OUT_E_STACK: Option<(u16, i32, i32, Option<&str>)> = " + fmtStack(outEStack) + ";");
            line("pub const REPAIR_COST_E_CAP39: i32 = " + costECap39 + ";");
            line("pub const REPAIR_OUT_E_CAP39: Option<(u16, i32, i32, Option<&str>)> = " + fmtStack(outECap39) + ";");
            line("pub const REPAIR_COST_E_CLEAR: i32 = " + costEClear + ";");
            line("pub const REPAIR_OUT_E_CLEAR: Option<(u16, i32, i32, Option<&str>)> = " + fmtStack(outEClear) + ";");
            line("pub const REPAIR_COST_F: i32 = " + costF + ";");
            line("pub const REPAIR_OUT_F: Option<(u16, i32, i32, Option<&str>)> = " + fmtStack(outF) + ";");
            line("pub const REPAIR_COST_F_CREATIVE: i32 = " + costFCreative + ";");
            line("pub const REPAIR_OUT_F_CREATIVE: Option<(u16, i32, i32, Option<&str>)> = " + fmtStack(outFCreative) + ";");
            line("pub const REPAIR_META_DAMAGED: i32 = " + metaDamaged + ";");
            line("pub const REPAIR_AUX_DAMAGED: i32 = " + auxDamaged + ";");
            line("pub const REPAIR_BLOCK_BROKEN: i32 = " + blockBroken + ";");
            line("pub const REPAIR_AUX_BROKEN: i32 = " + auxBroken + ";");
        }

        try (Writer w = new OutputStreamWriter(new FileOutputStream(args[0]), StandardCharsets.UTF_8)) {
            w.write(out.toString());
        }
        System.out.println("wrote enchant vectors (" + testItems.size() + " items) to " + args[0]);
    }
}
