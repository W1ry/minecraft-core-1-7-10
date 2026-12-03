// Golden-vector generator for `CraftingManager` and `ContainerPlayer.slotClick`:
//
//   crates/mc-world/tests/golden/crafting_vectors.rs
//
// Runs real `CraftingManager.findMatchingRecipe` and `ContainerPlayer.slotClick`
// on a real `EntityPlayer` in an in-memory `World`.
//
// See tools/golden-java/README.md for the build/run commands.

import java.io.*;
import java.nio.charset.StandardCharsets;
import java.util.*;

import com.mojang.authlib.GameProfile;
import net.minecraft.entity.Entity;
import net.minecraft.entity.EnumCreatureType;
import net.minecraft.entity.item.EntityItem;
import net.minecraft.entity.player.EntityPlayer;
import net.minecraft.init.Blocks;
import net.minecraft.init.Bootstrap;
import net.minecraft.init.Items;
import net.minecraft.inventory.Container;
import net.minecraft.inventory.ContainerChest;
import net.minecraft.inventory.ContainerFurnace;
import net.minecraft.inventory.ContainerPlayer;
import net.minecraft.inventory.ContainerWorkbench;
import net.minecraft.inventory.InventoryBasic;
import net.minecraft.inventory.InventoryCrafting;
import net.minecraft.inventory.InventoryLargeChest;
import net.minecraft.tileentity.TileEntityFurnace;
import net.minecraft.inventory.Slot;
import net.minecraft.item.Item;
import net.minecraft.item.ItemStack;
import net.minecraft.item.crafting.CraftingManager;
import net.minecraft.nbt.*;
import net.minecraft.profiler.Profiler;
import net.minecraft.util.ChunkCoordinates;
import net.minecraft.util.IChatComponent;
import net.minecraft.util.IProgressUpdate;
import net.minecraft.world.ChunkPosition;
import net.minecraft.world.World;
import net.minecraft.world.WorldProvider;
import net.minecraft.world.WorldSettings;
import net.minecraft.world.WorldType;
import net.minecraft.world.chunk.Chunk;
import net.minecraft.world.chunk.EmptyChunk;
import net.minecraft.world.chunk.IChunkProvider;
import net.minecraft.world.storage.MapData;
import net.minecraft.world.storage.SaveHandlerMP;

public class McCraftingGolden {
    static final StringBuilder out = new StringBuilder();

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

    static class Provider implements IChunkProvider {
        final World world;
        Provider(World world) { this.world = world; }
        public boolean chunkExists(int x, int z) { return false; }
        public Chunk provideChunk(int x, int z) { return new EmptyChunk(world, x, z); }
        public Chunk loadChunk(int x, int z) { return provideChunk(x, z); }
        public void populate(IChunkProvider p, int x, int z) {}
        public boolean saveChunks(boolean all, IProgressUpdate progress) { return true; }
        public boolean unloadQueuedChunks() { return false; }
        public boolean canSave() { return false; }
        public String makeString() { return "golden"; }
        public List getPossibleCreatures(EnumCreatureType t, int x, int y, int z) { return null; }
        public ChunkPosition findClosestStructure(World w, String s, int x, int y, int z) { return null; }
        public int getLoadedChunkCount() { return 0; }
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
        protected IChunkProvider createChunkProvider() { return new Provider(this); }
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

    static ItemStack st(Item item, int count, int dmg) { return new ItemStack(item, count, dmg); }
    static ItemStack st(net.minecraft.block.Block block, int count, int dmg) { return new ItemStack(block, count, dmg); }

    static void emitRecipeCase(String name, World w, int width, int height, ItemStack[] grid) throws IOException {
        InventoryCrafting ic = new InventoryCrafting(new Container() {
            public boolean canInteractWith(EntityPlayer p) { return true; }
        }, width, height);
        for (int i = 0; i < grid.length; i++) {
            ic.setInventorySlotContents(i, grid[i] == null ? null : grid[i].copy());
        }
        ItemStack res = CraftingManager.getInstance().findMatchingRecipe(ic, w);
        StringBuilder g = new StringBuilder("&[");
        for (int i = 0; i < grid.length; i++) {
            if (i > 0) g.append(", ");
            g.append(fmtStack(grid[i]));
        }
        g.append("]");
        line("    RecipeCase { name: \"" + name + "\", width: " + width + ", height: " + height
            + ", grid: " + g + ", expected: " + fmtStack(res) + " },");
    }

    static void emitClickStep(Container cp, TestPlayer p, int slotId, int btn, int mode) throws IOException {
        p.dropped.clear();
        ItemStack ret = cp.slotClick(slotId, btn, mode, p);
        StringBuilder slots = new StringBuilder("&[");
        for (int i = 0; i < cp.inventorySlots.size(); i++) {
            if (i > 0) slots.append(", ");
            slots.append(fmtStack(((Slot) cp.inventorySlots.get(i)).getStack()));
        }
        slots.append("]");
        StringBuilder drops = new StringBuilder("&[");
        for (int i = 0; i < p.dropped.size(); i++) {
            if (i > 0) drops.append(", ");
            drops.append(fmtStack(p.dropped.get(i)));
        }
        drops.append("]");
        line("    ClickStep { slot: " + slotId + ", button: " + btn + ", mode: " + mode
            + ", ret: " + fmtStack(ret)
            + ", cursor: " + fmtStack(p.inventory.getItemStack())
            + ", slots: " + slots
            + ", dropped: " + drops + " },");
    }

    public static void main(String[] args) throws Exception {
        Bootstrap.register();
        TestWorld world = new TestWorld();
        MapData m2 = new MapData("map_2"); m2.scale = 2; world.setItemData("map_2", m2);
        MapData m4 = new MapData("map_4"); m4.scale = 4; world.setItemData("map_4", m4);

        line("// @generated by tools/golden-java/McCraftingGolden.java from the vanilla 1.7.10 classes.");
        line("// Do not edit by hand; see tools/golden-java/README.md.");
        line("#![allow(clippy::too_many_lines, clippy::type_complexity)]");
        line("");
        line("pub type RawStack = Option<(u16, i32, i32, Option<&'static str>)>;");
        line("");
        line("pub struct RecipeCase {");
        line("    pub name: &'static str,");
        line("    pub width: usize,");
        line("    pub height: usize,");
        line("    pub grid: &'static [RawStack],");
        line("    pub expected: RawStack,");
        line("}");
        line("");
        line("pub struct ClickStep {");
        line("    pub slot: i32,");
        line("    pub button: i32,");
        line("    pub mode: i32,");
        line("    pub ret: RawStack,");
        line("    pub cursor: RawStack,");
        line("    pub slots: &'static [RawStack],");
        line("    pub dropped: &'static [RawStack],");
        line("}");
        line("");
        line("pub const RECIPE_CASES: &[RecipeCase] = &[");

        // Empty
        emitRecipeCase("empty_2x2", world, 2, 2, new ItemStack[4]);
        emitRecipeCase("empty_3x3", world, 3, 3, new ItemStack[9]);
        // Shaped 1x1, 1x2, 2x2, 3x3, mirrored, wildcard
        emitRecipeCase("oak_planks_2x2", world, 2, 2, new ItemStack[] { null, null, null, st(Blocks.log, 1, 0) });
        emitRecipeCase("birch_planks_2x2", world, 2, 2, new ItemStack[] { st(Blocks.log, 1, 2), null, null, null });
        emitRecipeCase("sticks_offset", world, 2, 2, new ItemStack[] { null, st(Blocks.planks, 1, 3), null, st(Blocks.planks, 1, 1) });
        emitRecipeCase("torches", world, 2, 2, new ItemStack[] { st(Items.coal, 1, 0), null, st(Items.stick, 1, 0), null });
        emitRecipeCase("charcoal_torches", world, 2, 2, new ItemStack[] { st(Items.coal, 1, 1), null, st(Items.stick, 1, 0), null });
        emitRecipeCase("workbench", world, 2, 2, new ItemStack[] { st(Blocks.planks, 1, 0), st(Blocks.planks, 1, 1), st(Blocks.planks, 1, 2), st(Blocks.planks, 1, 3) });
        emitRecipeCase("chest_3x3", world, 3, 3, new ItemStack[] {
            st(Blocks.planks, 1, 0), st(Blocks.planks, 1, 0), st(Blocks.planks, 1, 0),
            st(Blocks.planks, 1, 0), null, st(Blocks.planks, 1, 0),
            st(Blocks.planks, 1, 0), st(Blocks.planks, 1, 0), st(Blocks.planks, 1, 0),
        });
        emitRecipeCase("iron_axe_mirrored", world, 3, 3, new ItemStack[] {
            null, st(Items.iron_ingot, 1, 0), st(Items.iron_ingot, 1, 0),
            null, st(Items.stick, 1, 0), st(Items.iron_ingot, 1, 0),
            null, st(Items.stick, 1, 0), null,
        });
        emitRecipeCase("bow_3x3", world, 3, 3, new ItemStack[] {
            null, st(Items.stick, 1, 0), st(Items.string, 1, 0),
            st(Items.stick, 1, 0), null, st(Items.string, 1, 0),
            null, st(Items.stick, 1, 0), st(Items.string, 1, 0),
        });
        // Shapeless
        emitRecipeCase("flint_and_steel", world, 2, 2, new ItemStack[] { null, st(Items.flint, 1, 0), st(Items.iron_ingot, 1, 0), null });
        emitRecipeCase("bonemeal", world, 2, 2, new ItemStack[] { null, st(Items.bone, 1, 0), null, null });
        emitRecipeCase("mushroom_stew", world, 2, 2, new ItemStack[] { st(Blocks.red_mushroom, 1, 0), st(Items.bowl, 1, 0), null, st(Blocks.brown_mushroom, 1, 0) });
        emitRecipeCase("book_shapeless", world, 2, 2, new ItemStack[] { st(Items.paper, 1, 0), st(Items.paper, 1, 0), st(Items.paper, 1, 0), st(Items.leather, 1, 0) });
        // Repair
        emitRecipeCase("repair_wood_pick", world, 2, 2, new ItemStack[] { st(Items.wooden_pickaxe, 1, 40), null, null, st(Items.wooden_pickaxe, 1, 50) });
        emitRecipeCase("repair_iron_sword_clamp", world, 2, 2, new ItemStack[] { st(Items.iron_sword, 1, 5), st(Items.iron_sword, 1, 5), null, null });
        emitRecipeCase("no_repair_stack2", world, 2, 2, new ItemStack[] { st(Items.wooden_pickaxe, 2, 40), st(Items.wooden_pickaxe, 1, 50), null, null });
        // Armor dyes
        emitRecipeCase("dye_leather_helmet", world, 2, 2, new ItemStack[] { st(Items.leather_helmet, 1, 0), st(Items.dye, 1, 1), null, null });
        ItemStack dyedChest = st(Items.leather_chestplate, 1, 0);
        ((net.minecraft.item.ItemArmor) Items.leather_chestplate).func_82813_b(dyedChest, 0x336699);
        emitRecipeCase("redye_leather_chest", world, 2, 2, new ItemStack[] { dyedChest, st(Items.dye, 1, 11), st(Items.dye, 1, 4), null });
        // Fireworks
        emitRecipeCase("firework_star", world, 3, 3, new ItemStack[] {
            st(Items.gunpowder, 1, 0), st(Items.dye, 1, 1), st(Items.diamond, 1, 0),
            st(Items.glowstone_dust, 1, 0), st(Items.fire_charge, 1, 0), null,
            null, null, null,
        });
        ItemStack star = CraftingManager.getInstance().findMatchingRecipe(new InventoryCrafting(new Container() {
            public boolean canInteractWith(EntityPlayer p) { return true; }
        }, 3, 3) {{
            setInventorySlotContents(0, st(Items.gunpowder, 1, 0));
            setInventorySlotContents(1, st(Items.dye, 1, 1));
        }}, world);
        emitRecipeCase("firework_fade", world, 2, 2, new ItemStack[] { star.copy(), st(Items.dye, 1, 15), null, null });
        emitRecipeCase("firework_rocket_plain", world, 2, 2, new ItemStack[] { st(Items.paper, 1, 0), st(Items.gunpowder, 1, 0), null, null });
        emitRecipeCase("firework_rocket_with_star", world, 2, 2, new ItemStack[] { st(Items.paper, 1, 0), st(Items.gunpowder, 1, 0), st(Items.gunpowder, 1, 0), star.copy() });
        // Map cloning & extending
        ItemStack fmap = st(Items.filled_map, 1, 2);
        fmap.setStackDisplayName("Home");
        emitRecipeCase("map_clone", world, 2, 2, new ItemStack[] { fmap.copy(), st(Items.map, 1, 0), st(Items.map, 1, 0), null });
        emitRecipeCase("map_extend_scale2", world, 3, 3, new ItemStack[] {
            st(Items.paper, 1, 0), st(Items.paper, 1, 0), st(Items.paper, 1, 0),
            st(Items.paper, 1, 0), st(Items.filled_map, 1, 2), st(Items.paper, 1, 0),
            st(Items.paper, 1, 0), st(Items.paper, 1, 0), st(Items.paper, 1, 0),
        });
        emitRecipeCase("map_extend_scale4_no_match", world, 3, 3, new ItemStack[] {
            st(Items.paper, 1, 0), st(Items.paper, 1, 0), st(Items.paper, 1, 0),
            st(Items.paper, 1, 0), st(Items.filled_map, 1, 4), st(Items.paper, 1, 0),
            st(Items.paper, 1, 0), st(Items.paper, 1, 0), st(Items.paper, 1, 0),
        });
        // Book cloning
        ItemStack wbook = st(Items.written_book, 1, 0);
        NBTTagCompound btag = new NBTTagCompound();
        btag.setString("title", "Test");
        btag.setString("author", "Steve");
        wbook.setTagCompound(btag);
        emitRecipeCase("book_clone", world, 2, 2, new ItemStack[] { wbook, st(Items.writable_book, 1, 0), st(Items.writable_book, 1, 0), null });
        // Non-matching
        emitRecipeCase("mismatch", world, 2, 2, new ItemStack[] { st(Blocks.stone, 1, 0), st(Blocks.dirt, 1, 0), null, null });
        line("];");
        line("");

        // Sequence 1: Survival clicks (modes 0, 1, 2, 4, 5, 6, crafting shaped, shapeless, armor dye, repair, shift-craft)
        TestPlayer p1 = new TestPlayer(world, "Crafter");
        ContainerPlayer cp1 = (ContainerPlayer) p1.inventoryContainer;
        p1.inventory.setInventorySlotContents(0, st(Blocks.log, 4, 0));           // slot 36
        p1.inventory.setInventorySlotContents(1, st(Items.bone, 2, 0));          // slot 37
        p1.inventory.setInventorySlotContents(2, st(Items.leather_helmet, 1, 0));// slot 38
        p1.inventory.setInventorySlotContents(3, st(Items.dye, 1, 1));           // slot 39
        p1.inventory.setInventorySlotContents(4, st(Items.wooden_pickaxe, 1, 40));// slot 40
        p1.inventory.setInventorySlotContents(5, st(Items.wooden_pickaxe, 1, 50));// slot 41
        p1.inventory.setInventorySlotContents(9, st(Blocks.stone, 10, 0));       // slot 9
        p1.inventory.setInventorySlotContents(10, st(Blocks.stone, 64, 0));      // slot 10
        p1.inventory.setInventorySlotContents(11, st(Blocks.stone, 5, 0));       // slot 11
        p1.inventory.setInventorySlotContents(12, st(Items.iron_chestplate, 1, 0));// slot 12

        line("pub const SURVIVAL_CLICKS: &[ClickStep] = &[");
        // Mode 0: pick logs (36), right-click 1 into grid (1), left-click remaining to 36
        emitClickStep(cp1, p1, 36, 0, 0);
        emitClickStep(cp1, p1, 1, 1, 0);
        emitClickStep(cp1, p1, 36, 0, 0);
        // Mode 0: take planks from result (0)
        emitClickStep(cp1, p1, 0, 0, 0);
        // Place 1 plank in slot 9? No, put into empty slot 13, then test right-click half
        emitClickStep(cp1, p1, 13, 0, 0);
        emitClickStep(cp1, p1, 13, 1, 0); // pick half (2)
        emitClickStep(cp1, p1, -999, 1, 0); // drop 1
        emitClickStep(cp1, p1, -999, 0, 0); // drop remaining 1
        // Mode 1: shift-click logs from 36 into 9..36, then shift-click back, wait: shift-click 36 -> moves to main
        // Instead, put 3 logs in slot 1 (via 36 -> 1) and shift-click slot 0 until ingredients run out!
        emitClickStep(cp1, p1, 36, 0, 0);
        emitClickStep(cp1, p1, 1, 0, 0);
        emitClickStep(cp1, p1, 0, 0, 1); // shift-craft all 3 logs -> 12 planks!
        // Mode 0 shapeless: bone (37) -> grid (2), take bonemeal (0)
        emitClickStep(cp1, p1, 37, 0, 0);
        emitClickStep(cp1, p1, 2, 1, 0);
        emitClickStep(cp1, p1, 37, 0, 0);
        emitClickStep(cp1, p1, 0, 0, 0);
        emitClickStep(cp1, p1, 14, 0, 0);
        // Mode 0 special recipe: leather helmet (38) + dye (39) -> grid (1, 2) -> take dyed helmet (0) -> armor slot 5!
        emitClickStep(cp1, p1, 38, 0, 0);
        emitClickStep(cp1, p1, 1, 0, 0);
        emitClickStep(cp1, p1, 39, 0, 0);
        emitClickStep(cp1, p1, 2, 0, 0);
        emitClickStep(cp1, p1, 0, 0, 0);
        emitClickStep(cp1, p1, 5, 0, 0); // put dyed helmet into helmet slot 5!
        // Armor rejection: try putting stone (9) into boots slot 8 (must not place)
        emitClickStep(cp1, p1, 9, 0, 0);
        emitClickStep(cp1, p1, 8, 0, 0);
        // Mode 6 double-click collect on empty slot 15 (collects partial stone 11 before full 10!)
        emitClickStep(cp1, p1, 15, 0, 6);
        emitClickStep(cp1, p1, 15, 0, 0); // put stone in 15
        // Mode 5 drag/paint: pick stone (15), drag even split (mode 0) across 16, 17, 18
        emitClickStep(cp1, p1, 15, 0, 0);
        emitClickStep(cp1, p1, -999, 0, 5); // start even drag
        emitClickStep(cp1, p1, 16, 1, 5);
        emitClickStep(cp1, p1, 17, 1, 5);
        emitClickStep(cp1, p1, 18, 1, 5);
        emitClickStep(cp1, p1, -999, 2, 5); // finish
        emitClickStep(cp1, p1, 19, 0, 0); // drop remainder in 19
        // Mode 5 right-drag (1 per slot)
        emitClickStep(cp1, p1, 10, 0, 0);
        emitClickStep(cp1, p1, -999, 4, 5); // start single drag (button 4 = mode 1 << 2 | event 0)
        emitClickStep(cp1, p1, 20, 5, 5);
        emitClickStep(cp1, p1, 21, 5, 5);
        emitClickStep(cp1, p1, -999, 6, 5); // finish
        emitClickStep(cp1, p1, 10, 0, 0);
        // Mode 1 shift-click armor (12 = iron chestplate) -> equips to slot 6!
        emitClickStep(cp1, p1, 12, 0, 1);
        // Mode 2 number keys: swap slot 40 (wood pick) to grid 1 via hotbar 4, and slot 41 via hotbar 5 -> repair!
        emitClickStep(cp1, p1, 1, 4, 2);
        emitClickStep(cp1, p1, 2, 5, 2);
        emitClickStep(cp1, p1, 0, 6, 2); // take repaired pick into hotbar 6!
        // Mode 4 drop Q / Ctrl-Q from slot 16 and 17
        emitClickStep(cp1, p1, 16, 0, 4); // Q (1)
        emitClickStep(cp1, p1, 17, 1, 4); // Ctrl-Q (all)
        line("];");
        line("");

        // Sequence 2: Creative mode (mode 3 middle click) + bucket container item
        CraftingManager.getInstance().getRecipeList().add(new net.minecraft.item.crafting.ShapelessRecipes(st(Items.baked_potato, 1, 0), Arrays.asList(st(Items.water_bucket, 1, 0))));
        TestPlayer p2 = new TestPlayer(world, "BucketTest");
        p2.capabilities.isCreativeMode = true;
        ContainerPlayer cp2 = (ContainerPlayer) p2.inventoryContainer;
        p2.inventory.setInventorySlotContents(0, st(Items.water_bucket, 1, 0)); // slot 36
        p2.inventory.setInventorySlotContents(9, st(Blocks.stone, 3, 0)); // slot 9
        line("pub const CREATIVE_AND_BUCKET_CLICKS: &[ClickStep] = &[");
        emitClickStep(cp2, p2, 36, 2, 3); // middle click copy full stack (1)
        emitClickStep(cp2, p2, 1, 0, 0);  // place water bucket in grid 1
        emitClickStep(cp2, p2, 0, 0, 0);  // craft -> empty bucket returns to inventory!
        emitClickStep(cp2, p2, 22, 0, 0); // place baked potato in 22
        emitClickStep(cp2, p2, 9, 2, 3);  // middle click: a full stack of stone
        emitClickStep(cp2, p2, 23, 0, 0);
        line("];");
        line("");

        // Sequence 3: right-click halves of odd stacks, the helmet slot's
        // limit of one, shift-clicks from the main inventory and of the
        // craft result (it fills from the hotbar end), double-click collect
        // leaving the craft result alone.
        TestPlayer p3 = new TestPlayer(world, "MoreClicks");
        ContainerPlayer cp3 = (ContainerPlayer) p3.inventoryContainer;
        p3.inventory.setInventorySlotContents(0, st(Blocks.log, 3, 0));     // slot 36
        p3.inventory.setInventorySlotContents(2, st(Blocks.log, 2, 0));     // slot 38
        p3.inventory.setInventorySlotContents(9, st(Blocks.stone, 7, 0));   // slot 9
        p3.inventory.setInventorySlotContents(10, st(Blocks.stone, 64, 0)); // slot 10
        p3.inventory.setInventorySlotContents(20, st(Blocks.pumpkin, 5, 0)); // slot 20
        line("pub const MORE_CLICKS: &[ClickStep] = &[");
        emitClickStep(cp3, p3, 9, 1, 0);
        emitClickStep(cp3, p3, 9, 0, 0);
        emitClickStep(cp3, p3, 20, 0, 0);
        emitClickStep(cp3, p3, 5, 0, 0);
        emitClickStep(cp3, p3, 20, 0, 0);
        emitClickStep(cp3, p3, 10, 0, 1);
        emitClickStep(cp3, p3, 36, 0, 0);
        emitClickStep(cp3, p3, 1, 0, 0);
        emitClickStep(cp3, p3, 0, 0, 1);
        emitClickStep(cp3, p3, 38, 0, 0);
        emitClickStep(cp3, p3, 2, 1, 0);
        emitClickStep(cp3, p3, 38, 0, 0);
        emitClickStep(cp3, p3, 44, 0, 0);
        emitClickStep(cp3, p3, 30, 0, 6);
        emitClickStep(cp3, p3, 30, 0, 0);
        line("];");
        line("");

        // Sequence 4: ContainerWorkbench (3x3 grid + result, slots 0..45)
        TestPlayer p4 = new TestPlayer(world, "WorkbenchTest");
        ContainerWorkbench wb = new ContainerWorkbench(p4.inventory, world, 0, 64, 0);
        p4.inventory.setInventorySlotContents(0, st(Blocks.planks, 20, 0)); // slot 37 (hotbar 0)
        p4.inventory.setInventorySlotContents(1, st(Items.stick, 6, 0));    // slot 38 (hotbar 1)
        p4.inventory.setInventorySlotContents(2, st(Items.wheat, 6, 0));    // slot 39 (hotbar 2)
        p4.inventory.setInventorySlotContents(3, st(Items.flint, 1, 0));    // slot 40 (hotbar 3)
        p4.inventory.setInventorySlotContents(4, st(Items.iron_ingot, 1, 0)); // slot 41 (hotbar 4)
        p4.inventory.setInventorySlotContents(9, st(Blocks.stone, 12, 0));  // slot 10 (main 9)
        p4.inventory.setInventorySlotContents(10, st(Blocks.planks, 5, 0)); // slot 11 (main 10)
        p4.inventory.setInventorySlotContents(11, st(Blocks.planks, 64, 0));// slot 12 (main 11)
        line("pub const WORKBENCH_CLICKS: &[ClickStep] = &[");
        // 1. Mirrored 3x3 shaped recipe: wooden axe (planks at 2,3,6; sticks at 5,8)
        emitClickStep(wb, p4, 37, 0, 0); // pick 20 planks
        emitClickStep(wb, p4, 2, 1, 0);
        emitClickStep(wb, p4, 3, 1, 0);
        emitClickStep(wb, p4, 6, 1, 0);
        emitClickStep(wb, p4, 37, 0, 0); // put remaining 17 planks back in 37
        emitClickStep(wb, p4, 38, 0, 0); // pick 6 sticks
        emitClickStep(wb, p4, 5, 1, 0);
        emitClickStep(wb, p4, 8, 1, 0);
        emitClickStep(wb, p4, 38, 0, 0); // put remaining 4 sticks back
        emitClickStep(wb, p4, 0, 0, 0);  // take wooden axe from result!
        emitClickStep(wb, p4, 42, 0, 0); // put axe in hotbar slot 42 (inv 5)
        // 2. Offset 1x3 recipe in bottom row (7, 8, 9): 3 wheat -> bread, shift-click craft!
        emitClickStep(wb, p4, 39, 0, 0); // pick 6 wheat
        emitClickStep(wb, p4, -999, 0, 5); // start even drag
        emitClickStep(wb, p4, 7, 1, 5);
        emitClickStep(wb, p4, 8, 1, 5);
        emitClickStep(wb, p4, 9, 1, 5);
        emitClickStep(wb, p4, -999, 2, 5); // finish drag -> 2 wheat in each of 7,8,9
        emitClickStep(wb, p4, 0, 0, 1);  // shift-click craft all 2 bread!
        // 3. Shapeless recipe in 3x3: flint (40) + iron ingot (41) -> flint and steel
        emitClickStep(wb, p4, 40, 0, 0);
        emitClickStep(wb, p4, 1, 0, 0);
        emitClickStep(wb, p4, 41, 0, 0);
        emitClickStep(wb, p4, 9, 0, 0);
        emitClickStep(wb, p4, 0, 0, 0);  // take flint and steel
        emitClickStep(wb, p4, 43, 0, 0); // put in hotbar 43
        // 4. Shift-click from main inventory (slot 10 = stone) -> goes to hotbar (37..46), NOT grid
        emitClickStep(wb, p4, 10, 0, 1);
        // 5. Shift-click from hotbar (slot 37 = planks) -> goes to main inventory (10..37), NOT grid
        emitClickStep(wb, p4, 37, 0, 1);
        // 6. Drag across result slot 0 + grid slots 1, 2, 3 -> must skip slot 0!
        emitClickStep(wb, p4, 11, 0, 0); // pick 5 planks
        emitClickStep(wb, p4, -999, 0, 5); // start even drag
        emitClickStep(wb, p4, 0, 1, 5);  // drag over result slot 0 (must skip)
        emitClickStep(wb, p4, 1, 1, 5);
        emitClickStep(wb, p4, 2, 1, 5);
        emitClickStep(wb, p4, 3, 1, 5);
        emitClickStep(wb, p4, -999, 2, 5); // finish drag -> 1 in each of 1,2,3; 2 left on cursor
        emitClickStep(wb, p4, 13, 0, 0); // put remaining 2 in slot 13
        // 7. Shift-click from grid slot 2 -> moves to inventory (10..46, forward order)
        emitClickStep(wb, p4, 2, 0, 1);
        // 7b. Shift-click a stick from grid slot 6 (put from hotbar 38) -> merges into 38
        emitClickStep(wb, p4, 38, 0, 0); // pick sticks
        emitClickStep(wb, p4, 6, 1, 0);  // put 1 stick in grid 6
        emitClickStep(wb, p4, 38, 0, 0); // put remaining sticks back in 38
        emitClickStep(wb, p4, 6, 0, 1);  // shift-click stick from grid 6
        // 7c. Shift-click unique item (axe from 42) from grid 6 -> forward puts in main (10..37), not hotbar
        emitClickStep(wb, p4, 42, 0, 0);
        emitClickStep(wb, p4, 6, 0, 0);
        emitClickStep(wb, p4, 6, 0, 1);
        // 7d. Mode 2 number-key swap on occupied grid slot 3 with occupied hotbar 1 (slot 38)
        emitClickStep(wb, p4, 3, 1, 2);
        // 8. Double-click collect planks on empty slot 14 (collects partial before full, skips slot 0)
        emitClickStep(wb, p4, 1, 0, 0);  // pick 1 plank from slot 1
        emitClickStep(wb, p4, 14, 0, 6); // double-click on empty slot 14
        // Leave cursor non-empty AND put something in grid slots 4, 5 for close test
        emitClickStep(wb, p4, 4, 1, 0);  // right-click 1 plank into grid 4
        emitClickStep(wb, p4, 5, 1, 0);  // right-click 1 plank into grid 5
        line("];");
        line("");

        p4.dropped.clear();
        wb.onContainerClosed(p4);
        line("pub const WORKBENCH_CLOSE_DROPS: &[RawStack] = &[");
        for (ItemStack d : p4.dropped) {
            line("    " + fmtStack(d) + ",");
        }
        line("];");
        line("");

        // Sequence 5: ContainerChest (single chest, 27 + 36 = 63 slots)
        TestPlayer p5 = new TestPlayer(world, "SingleChestTest");
        InventoryBasic singleChest = new InventoryBasic("container.chest", false, 27);
        singleChest.setInventorySlotContents(0, st(Blocks.stone, 10, 0));
        singleChest.setInventorySlotContents(1, st(Blocks.planks, 5, 0));
        singleChest.setInventorySlotContents(26, st(Items.diamond, 3, 0));
        p5.inventory.setInventorySlotContents(0, st(Blocks.stone, 12, 0));  // slot 54 (hotbar 0)
        p5.inventory.setInventorySlotContents(1, st(Blocks.dirt, 20, 0));   // slot 55 (hotbar 1)
        p5.inventory.setInventorySlotContents(9, st(Blocks.planks, 7, 0));  // slot 27 (main 9)
        p5.inventory.setInventorySlotContents(10, st(Items.apple, 4, 0));  // slot 28 (main 10)
        ContainerChest cc1 = new ContainerChest(p5.inventory, singleChest);
        line("pub const SINGLE_CHEST_CLICKS: &[ClickStep] = &[");
        // Shift-click from hotbar (55 = dirt) -> chest slot 2 (forward)
        emitClickStep(cc1, p5, 55, 0, 1);
        // Shift-click from main (28 = apple) -> chest slot 3 (forward)
        emitClickStep(cc1, p5, 28, 0, 1);
        // Shift-click from chest (26 = diamond) -> hotbar end (slot 62, reverse!)
        emitClickStep(cc1, p5, 26, 0, 1);
        // Shift-click from chest (0 = stone 10) -> merges into hotbar 0 (slot 54 = stone 12)
        emitClickStep(cc1, p5, 0, 0, 1);
        // Drag-paint (mode 5) across chest slots 4, 5, 6 and player slot 29
        emitClickStep(cc1, p5, 2, 0, 0);   // pick 20 dirt from slot 2
        emitClickStep(cc1, p5, -999, 0, 5); // start left drag
        emitClickStep(cc1, p5, 4, 1, 5);
        emitClickStep(cc1, p5, 5, 1, 5);
        emitClickStep(cc1, p5, 6, 1, 5);
        emitClickStep(cc1, p5, 29, 1, 5);
        emitClickStep(cc1, p5, -999, 2, 5); // end drag
        emitClickStep(cc1, p5, 2, 0, 0);   // put remaining dirt back
        // Double-click (mode 6) collect planks across chest (slot 1) and player (slot 27)
        emitClickStep(cc1, p5, 1, 0, 0);   // pick 5 planks
        emitClickStep(cc1, p5, 10, 0, 6);  // double-click on empty chest slot 10 -> collects from 27 too!
        // Mode 2 hotbar swap on chest slot 3 (apple) with occupied hotbar 0 (stone 22)
        emitClickStep(cc1, p5, 3, 0, 2);
        // Leave cursor non-empty for close test
        line("];");
        line("");

        p5.dropped.clear();
        cc1.onContainerClosed(p5);
        line("pub const SINGLE_CHEST_CLOSE_DROPS: &[RawStack] = &[");
        for (ItemStack d : p5.dropped) {
            line("    " + fmtStack(d) + ",");
        }
        line("];");
        line("");

        // Sequence 6: ContainerChest (double chest, 54 + 36 = 90 slots)
        TestPlayer p6 = new TestPlayer(world, "DoubleChestTest");
        InventoryBasic upperHalf = new InventoryBasic("container.chest", false, 27);
        InventoryBasic lowerHalf = new InventoryBasic("container.chest", false, 27);
        InventoryLargeChest largeChest = new InventoryLargeChest("container.chestDouble", upperHalf, lowerHalf);
        largeChest.setInventorySlotContents(0, st(Blocks.cobblestone, 16, 0));
        largeChest.setInventorySlotContents(30, st(Blocks.cobblestone, 32, 0)); // in lower half!
        largeChest.setInventorySlotContents(53, st(Items.gold_ingot, 8, 0));   // last chest slot
        p6.inventory.setInventorySlotContents(0, st(Blocks.cobblestone, 4, 0)); // slot 81 (hotbar 0)
        p6.inventory.setInventorySlotContents(9, st(Items.iron_ingot, 10, 0)); // slot 54 (main 9)
        ContainerChest cc2 = new ContainerChest(p6.inventory, largeChest);
        line("pub const DOUBLE_CHEST_CLICKS: &[ClickStep] = &[");
        // Shift-click iron from player main (54) -> upper chest slot 1
        emitClickStep(cc2, p6, 54, 0, 1);
        // Shift-click gold from lower chest (53) -> hotbar end (slot 89, reverse!)
        emitClickStep(cc2, p6, 53, 0, 1);
        // Double-click cobble across upper (0), lower (30), and hotbar (81)
        emitClickStep(cc2, p6, 0, 0, 0);
        emitClickStep(cc2, p6, 28, 0, 6);
        emitClickStep(cc2, p6, 28, 0, 0);
        // Mode 2 hotbar swap on lower chest slot 1 (iron) with empty hotbar 2
        emitClickStep(cc2, p6, 1, 2, 2);
        line("];");
        line("");

        // Sequence 7: ContainerFurnace (3 furnace slots + 36 player slots = 39 slots)
        TestPlayer p7 = new TestPlayer(world, "FurnaceTest");
        TileEntityFurnace teFurnace = new TileEntityFurnace();
        teFurnace.setWorldObj(world);
        teFurnace.setInventorySlotContents(2, st(Items.gold_ingot, 3, 0));
        p7.inventory.setInventorySlotContents(0, st(Blocks.iron_ore, 8, 0));   // window slot 30 (smeltable)
        p7.inventory.setInventorySlotContents(1, st(Items.coal, 4, 0));       // window slot 31 (fuel)
        p7.inventory.setInventorySlotContents(9, st(Blocks.cobblestone, 12, 0)); // window slot 3 (smeltable in main)
        p7.inventory.setInventorySlotContents(10, st(Items.stick, 6, 0));     // window slot 4 (fuel in main)
        p7.inventory.setInventorySlotContents(11, st(Items.apple, 5, 0));     // window slot 5 (neither -> moves to hotbar)
        ContainerFurnace cf = new ContainerFurnace(p7.inventory, teFurnace);
        line("pub const FURNACE_CLICKS: &[ClickStep] = &[");
        // Shift-click smeltable iron_ore (30) -> slot 0
        emitClickStep(cf, p7, 30, 0, 1);
        // Shift-click fuel coal (31) -> slot 1
        emitClickStep(cf, p7, 31, 0, 1);
        // Shift-click non-smeltable/non-fuel apple from main (5) -> hotbar (30..39)
        emitClickStep(cf, p7, 5, 0, 1);
        // Shift-click output gold_ingot (2) -> hotbar end (38, reverse!)
        emitClickStep(cf, p7, 2, 0, 1);
        // Shift-click input (0) back to player inventory
        emitClickStep(cf, p7, 0, 0, 1);
        // Shift-click fuel (1) back to player inventory
        emitClickStep(cf, p7, 1, 0, 1);
        // Pick up stick (4) and try to place into output slot 2 (rejected by SlotFurnace.isItemValid)
        emitClickStep(cf, p7, 4, 0, 0);
        emitClickStep(cf, p7, 2, 0, 0);
        // Mode 2 hotbar swap on slot 1 with hotbar 0 (iron_ore)
        emitClickStep(cf, p7, 1, 0, 2);
        // Close with stick still on cursor
        line("];");
        line("");
        p7.dropped.clear();
        cf.onContainerClosed(p7);
        line("pub const FURNACE_CLOSE_DROPS: &[RawStack] = &[");
        for (ItemStack s : p7.dropped) {
            line("    " + fmtStack(s) + ",");
        }
        line("];");
        line("");

        // Sequence 8: ContainerDispenser (9 dispenser slots + 36 player slots = 45 slots)
        TestPlayer p8 = new TestPlayer(world, "DispenserTest");
        net.minecraft.tileentity.TileEntityDispenser teDispenser = new net.minecraft.tileentity.TileEntityDispenser();
        teDispenser.setInventorySlotContents(0, st(Items.arrow, 16, 0));
        teDispenser.setInventorySlotContents(4, st(Blocks.cobblestone, 64, 0));
        teDispenser.setInventorySlotContents(8, st(Items.iron_sword, 1, 7));
        p8.inventory.setInventorySlotContents(0, st(Blocks.cobblestone, 20, 0)); // window slot 36 (hotbar 0)
        p8.inventory.setInventorySlotContents(1, st(Items.arrow, 60, 0));        // window slot 37 (hotbar 1)
        p8.inventory.setInventorySlotContents(9, st(Blocks.dirt, 32, 0));        // window slot 9 (main 9)
        p8.inventory.setInventorySlotContents(35, st(Items.snowball, 3, 0));     // window slot 35 (main 35)
        net.minecraft.inventory.ContainerDispenser cd = new net.minecraft.inventory.ContainerDispenser(p8.inventory, teDispenser);
        line("pub const DISPENSER_CLICKS: &[ClickStep] = &[");
        // Shift-click arrows from the dispenser (0) -> merge into hotbar 37, then the end (44, reverse)
        emitClickStep(cd, p8, 0, 0, 1);
        // Shift-click dirt from main (9) -> first free dispenser slot (1)
        emitClickStep(cd, p8, 9, 0, 1);
        // Shift-click cobblestone from hotbar (36) -> merges nowhere (4 full) then free slot 2
        emitClickStep(cd, p8, 36, 0, 1);
        // Shift-click the sword from the dispenser (8) -> reverse from 44
        emitClickStep(cd, p8, 8, 0, 1);
        // Pick up snowballs and right-click one into slot 6, the rest into 7
        emitClickStep(cd, p8, 35, 0, 0);
        emitClickStep(cd, p8, 6, 1, 0);
        emitClickStep(cd, p8, 7, 0, 0);
        // Number-key swap: dispenser slot 4 with hotbar 3 (empty)
        emitClickStep(cd, p8, 4, 3, 2);
        // Drag cobblestone (from hotbar 3) evenly over dispenser slots 3, 5, 8
        emitClickStep(cd, p8, 39, 0, 0);
        emitClickStep(cd, p8, -999, 0, 5);
        emitClickStep(cd, p8, 3, 1, 5);
        emitClickStep(cd, p8, 5, 1, 5);
        emitClickStep(cd, p8, 8, 1, 5);
        emitClickStep(cd, p8, -999, 2, 5);
        // Double-click collect cobblestone onto empty slot 40 (gathers from the dispenser too)
        emitClickStep(cd, p8, 39, 0, 0);
        emitClickStep(cd, p8, 40, 0, 6);
        // Q-drop one from dispenser slot 1 (mode 4), ctrl-Q the rest of slot 6
        emitClickStep(cd, p8, 1, 0, 4);
        emitClickStep(cd, p8, 6, 1, 4);
        line("];");
        line("");
        p8.dropped.clear();
        cd.onContainerClosed(p8);
        line("pub const DISPENSER_CLOSE_DROPS: &[RawStack] = &[");
        for (ItemStack s : p8.dropped) {
            line("    " + fmtStack(s) + ",");
        }
        line("];");
        line("");
        // Sequence 8b: swords in dispenser slots 0..=7: a shift-click from the
        // player lands in slot 8; then half of it and a sword picked up.
        TestPlayer p9 = new TestPlayer(world, "DispenserFullTest");
        net.minecraft.tileentity.TileEntityDispenser teFull = new net.minecraft.tileentity.TileEntityDispenser();
        for (int i = 0; i < 8; i++) teFull.setInventorySlotContents(i, st(Items.iron_sword, 1, i));
        p9.inventory.setInventorySlotContents(0, st(Blocks.dirt, 32, 0)); // window slot 36
        net.minecraft.inventory.ContainerDispenser cd2 = new net.minecraft.inventory.ContainerDispenser(p9.inventory, teFull);
        line("pub const DISPENSER_FULL_CLICKS: &[ClickStep] = &[");
        emitClickStep(cd2, p9, 36, 0, 1);
        emitClickStep(cd2, p9, 8, 1, 0);
        emitClickStep(cd2, p9, 20, 0, 0);
        emitClickStep(cd2, p9, 3, 0, 0);
        line("];");
        line("");

        // Sequence 9: ContainerHopper (5 hopper slots + 36 player slots = 41 slots)
        TestPlayer p10 = new TestPlayer(world, "HopperTest");
        net.minecraft.tileentity.TileEntityHopper teHopper = new net.minecraft.tileentity.TileEntityHopper();
        teHopper.setInventorySlotContents(0, st(Items.arrow, 16, 0));
        teHopper.setInventorySlotContents(2, st(Blocks.cobblestone, 64, 0));
        teHopper.setInventorySlotContents(4, st(Items.iron_sword, 1, 7));
        p10.inventory.setInventorySlotContents(0, st(Blocks.cobblestone, 20, 0)); // window slot 32 (hotbar 0)
        p10.inventory.setInventorySlotContents(1, st(Items.arrow, 60, 0));        // window slot 33 (hotbar 1)
        p10.inventory.setInventorySlotContents(9, st(Blocks.dirt, 32, 0));        // window slot 5 (main 9)
        p10.inventory.setInventorySlotContents(35, st(Items.snowball, 3, 0));     // window slot 31 (main 35)
        net.minecraft.inventory.ContainerHopper chop = new net.minecraft.inventory.ContainerHopper(p10.inventory, teHopper);
        line("pub const HOPPER_CLICKS: &[ClickStep] = &[");
        // Shift-click arrows from the hopper (0) -> merge into hotbar 33, from the end (40, reverse)
        emitClickStep(chop, p10, 0, 0, 1);
        // Shift-click dirt from main (5) -> first free hopper slot (0)
        emitClickStep(chop, p10, 5, 0, 1);
        // Shift-click cobblestone from the hotbar (32) -> merges nowhere (2 full), then a free slot
        emitClickStep(chop, p10, 32, 0, 1);
        // Shift-click the sword from the hopper (4) -> reverse from 40
        emitClickStep(chop, p10, 4, 0, 1);
        // Pick up snowballs, right-click one into slot 4, try the rest on slot 3
        emitClickStep(chop, p10, 31, 0, 0);
        emitClickStep(chop, p10, 4, 1, 0);
        emitClickStep(chop, p10, 3, 0, 0);
        // Number-key swap: hopper slot 2 with hotbar 3 (empty)
        emitClickStep(chop, p10, 2, 3, 2);
        // Drag cobblestone (from hotbar 3, window 35) evenly over hopper slots 2 and 4 and main 6
        emitClickStep(chop, p10, 35, 0, 0);
        emitClickStep(chop, p10, -999, 0, 5);
        emitClickStep(chop, p10, 2, 1, 5);
        emitClickStep(chop, p10, 4, 1, 5);
        emitClickStep(chop, p10, 6, 1, 5);
        emitClickStep(chop, p10, -999, 2, 5);
        // Double-click collect cobblestone onto empty slot 36 (gathers from the hopper too)
        emitClickStep(chop, p10, 35, 0, 0);
        emitClickStep(chop, p10, 36, 0, 6);
        // Q-drop one from hopper slot 0 (mode 4), ctrl-Q the rest of slot 1
        emitClickStep(chop, p10, 0, 0, 4);
        emitClickStep(chop, p10, 1, 1, 4);
        // Number-key swap of hopper slot 2 with a full hotbar slot (1)
        emitClickStep(chop, p10, 2, 1, 2);
        // Pick something up and keep it on the cursor for the close
        emitClickStep(chop, p10, 33, 0, 0);
        line("];");
        line("");
        p10.dropped.clear();
        chop.onContainerClosed(p10);
        line("pub const HOPPER_CLOSE_DROPS: &[RawStack] = &[");
        for (ItemStack s : p10.dropped) {
            line("    " + fmtStack(s) + ",");
        }
        line("];");
        line("");
        // Sequence 9b: swords in hopper slots 0..=3: a shift-click from the
        // player lands in slot 4; then half of it and a sword picked up.
        TestPlayer p11 = new TestPlayer(world, "HopperFullTest");
        net.minecraft.tileentity.TileEntityHopper teHopperFull = new net.minecraft.tileentity.TileEntityHopper();
        for (int i = 0; i < 4; i++) teHopperFull.setInventorySlotContents(i, st(Items.iron_sword, 1, i));
        p11.inventory.setInventorySlotContents(0, st(Blocks.dirt, 32, 0)); // window slot 32
        net.minecraft.inventory.ContainerHopper chop2 = new net.minecraft.inventory.ContainerHopper(p11.inventory, teHopperFull);
        line("pub const HOPPER_FULL_CLICKS: &[ClickStep] = &[");
        emitClickStep(chop2, p11, 32, 0, 1);
        emitClickStep(chop2, p11, 4, 1, 0);
        emitClickStep(chop2, p11, 20, 0, 0);
        emitClickStep(chop2, p11, 3, 0, 0);
        emitClickStep(chop2, p11, 32, 0, 1);
        line("];");
        line("");

        try (Writer w = new OutputStreamWriter(new FileOutputStream(args[0]), StandardCharsets.UTF_8)) {
            w.write(out.toString());
        }
        System.out.println("wrote crafting golden vectors to " + args[0]);
    }
}
