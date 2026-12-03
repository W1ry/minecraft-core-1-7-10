// Golden-vector generator for the player inventory (`InventoryPlayer` NBT,
// `ContainerPlayer` layout and the S30/S2F packets its listener receives).
// Writes Rust source to args[0]:
//
//   crates/mc-server/tests/inventory_golden/vectors.rs
//
// (The test lives in mc-server because it needs both mc-world and the
// mc-protocol packet codecs.)
//
// See tools/golden-java/README.md for the build/run commands.

import java.io.*;
import java.lang.reflect.Field;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.*;

import com.mojang.authlib.GameProfile;
import io.netty.buffer.ByteBuf;
import io.netty.buffer.Unpooled;
import net.minecraft.entity.Entity;
import net.minecraft.entity.EnumCreatureType;
import net.minecraft.entity.player.EntityPlayer;
import net.minecraft.entity.player.InventoryPlayer;
import net.minecraft.init.Blocks;
import net.minecraft.init.Bootstrap;
import net.minecraft.init.Items;
import net.minecraft.inventory.Container;
import net.minecraft.inventory.ICrafting;
import net.minecraft.inventory.Slot;
import net.minecraft.inventory.SlotCrafting;
import net.minecraft.item.Item;
import net.minecraft.item.ItemStack;
import net.minecraft.nbt.*;
import net.minecraft.network.Packet;
import net.minecraft.network.PacketBuffer;
import net.minecraft.network.play.server.S2FPacketSetSlot;
import net.minecraft.network.play.server.S30PacketWindowItems;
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
import net.minecraft.world.storage.SaveHandlerMP;

public class McWorldInventoryGolden {
    static final StringBuilder out = new StringBuilder();

    static void line(String s) { out.append(s).append('\n'); }

    static String hex(byte[] b) {
        StringBuilder s = new StringBuilder();
        for (byte x : b) s.append(String.format("%02x", x & 0xff));
        return s.toString();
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
        TestWorld() {
            super(new SaveHandlerMP(), "golden",
                new WorldSettings(0L, WorldSettings.GameType.SURVIVAL, false, false, WorldType.FLAT),
                (WorldProvider) null, new Profiler());
        }
        protected IChunkProvider createChunkProvider() { return new Provider(this); }
        protected int getRenderDistanceChunks() { return 10; }
        public Entity getEntityByID(int id) { return null; }
    }

    static byte[] rawNbt(NBTTagCompound c) throws IOException {
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        CompressedStreamTools.write(c, new DataOutputStream(bytes));
        return bytes.toByteArray();
    }

    static String body(Packet p) throws IOException {
        PacketBuffer pb = new PacketBuffer(Unpooled.buffer());
        p.writePacketData(pb);
        byte[] b = new byte[pb.readableBytes()];
        pb.readBytes(b);
        return hex(b);
    }

    static NBTTagCompound stack(int slot, int id, int count, int damage) {
        NBTTagCompound c = new NBTTagCompound();
        c.setByte("Slot", (byte) slot);
        c.setShort("id", (short) id);
        c.setByte("Count", (byte) count);
        c.setShort("Damage", (short) damage);
        return c;
    }

    /** Records what EntityPlayerMP would send for each listener call. */
    static class Recorder implements ICrafting {
        final List<String> packets = new ArrayList<>();
        public void updateCraftingInventory(Container c, List items) {
            try {
                packets.add("(\"s30\", \"" + body(new S30PacketWindowItems(c.windowId, items)) + "\")");
                packets.add("(\"s2f\", \"" + body(new S2FPacketSetSlot(-1, -1, null)) + "\")");
            } catch (IOException e) { throw new RuntimeException(e); }
        }
        public void sendSlotContents(Container c, int slot, ItemStack stack) {
            if (c.getSlot(slot) instanceof SlotCrafting) return;
            try {
                packets.add("(\"s2f\", \"" + body(new S2FPacketSetSlot(c.windowId, slot, stack)) + "\")");
            } catch (IOException e) { throw new RuntimeException(e); }
        }
        public void sendProgressBarUpdate(Container c, int a, int b) {}
    }

    public static void main(String[] args) throws Exception {
        Bootstrap.register();
        World world = new TestWorld();
        EntityPlayer player = new EntityPlayer(world, new GameProfile(UUID.fromString("069a79f4-44e9-4726-a5be-fca90e38aaf5"), "Notch")) {
            public void addChatMessage(IChatComponent message) {}
            public boolean canCommandSenderUseCommand(int level, String command) { return false; }
            public ChunkCoordinates getCommandSenderPosition() { return new ChunkCoordinates(0, 0, 0); }
        };

        // Inventory NBT with edge cases: tagged stacks, an unknown id, an
        // item-less block id, negative damage, zero/negative counts, slots
        // past the main inventory, armor slots, a duplicate slot, a
        // non-compound tag and an out-of-range selection.
        NBTTagList list = new NBTTagList();
        NBTTagCompound sword = stack(0, 276, 1, 25);
        NBTTagCompound tag = new NBTTagCompound();
        NBTTagCompound display = new NBTTagCompound();
        display.setString("Name", "Blade");
        tag.setTag("display", display);
        sword.setTag("tag", tag);
        list.appendTag(sword);
        list.appendTag(stack(1, 1, 64, 0));
        list.appendTag(stack(2, 5000, 1, 0));
        list.appendTag(stack(3, 26, 1, 0));
        list.appendTag(stack(4, 35, 3, -4));
        list.appendTag(stack(5, 4, 0, 0));
        list.appendTag(stack(6, 4, -5, 0));
        list.appendTag(stack(8, 260, 1, 0));
        list.appendTag(stack(8, 262, 12, 0));
        list.appendTag(stack(20, 50, 7, 0));
        list.appendTag(stack(35, 17, 64, 2));
        list.appendTag(stack(36, 1, 1, 0));
        list.appendTag(stack(99, 1, 1, 0));
        list.appendTag(stack(100, 301, 1, 3));
        list.appendTag(stack(103, 86, 1, 0));
        list.appendTag(stack(104, 1, 1, 0));
        NBTTagCompound weird = stack(9, 3, 2, 1);
        weird.setInteger("tag", 5);
        list.appendTag(weird);
        list.appendTag(stack(-128, 1, 1, 0));
        NBTTagCompound input = new NBTTagCompound();
        input.setTag("Inventory", list);
        input.setInteger("SelectedItemSlot", 12);

        InventoryPlayer inv = player.inventory;
        inv.readFromNBT(input.getTagList("Inventory", 10));
        inv.currentItem = input.getInteger("SelectedItemSlot");
        NBTTagCompound output = new NBTTagCompound();
        output.setTag("Inventory", inv.writeToNBT(new NBTTagList()));
        output.setInteger("SelectedItemSlot", inv.currentItem);

        line("// Generated by tools/golden-java/McWorldInventoryGolden.java from the vanilla");
        line("// 1.7.10 InventoryPlayer / ContainerPlayer code. Do not edit.");
        line("");
        line("/// Player compound with `Inventory` + `SelectedItemSlot` (raw root NBT).");
        line("pub const INPUT_NBT: &str = \"" + hex(rawNbt(input)) + "\";");
        line("/// The same keys after `readFromNBT` + `writeToNBT`.");
        line("pub const OUTPUT_NBT: &str = \"" + hex(rawNbt(output)) + "\";");

        // InventoryEnderChest.loadInventoryFromNBT / saveInventoryToNBT (the
        // player's EnderItems): earlier contents cleared, Slot & 255, slots
        // past 26 skipped, an unknown item emptying its slot, a stack over
        // 64 cut down, negative counts and damage, a tagged stack.
        net.minecraft.inventory.InventoryEnderChest ender = player.getInventoryEnderChest();
        ender.setInventorySlotContents(0, new ItemStack(Item.getItemById(4), 5, 0));
        ender.setInventorySlotContents(20, new ItemStack(Item.getItemById(1), 1, 0));
        NBTTagList el = new NBTTagList();
        NBTTagCompound pick = stack(3, 278, 1, 12);
        NBTTagCompound ptag = new NBTTagCompound();
        NBTTagCompound pdisplay = new NBTTagCompound();
        pdisplay.setString("Name", "Digger");
        ptag.setTag("display", pdisplay);
        pick.setTag("tag", ptag);
        el.appendTag(pick);
        el.appendTag(stack(0, 1, 64, 0));
        el.appendTag(stack(26, 264, 3, 0));
        el.appendTag(stack(27, 1, 1, 0));
        el.appendTag(stack(-128, 1, 1, 0));
        el.appendTag(stack(-1, 1, 1, 0));
        el.appendTag(stack(5, 4, 100, 0));
        el.appendTag(stack(6, 4, -5, 0));
        el.appendTag(stack(7, 35, 3, -4));
        el.appendTag(stack(8, 1, 1, 0));
        el.appendTag(stack(8, 5000, 1, 0));
        el.appendTag(stack(9, 26, 1, 0));
        el.appendTag(stack(10, 1, 2, 0));
        el.appendTag(stack(10, 17, 7, 1));
        NBTTagCompound enderIn = new NBTTagCompound();
        enderIn.setTag("EnderItems", el);
        ender.loadInventoryFromNBT(enderIn.getTagList("EnderItems", 10));
        NBTTagCompound enderOut = new NBTTagCompound();
        enderOut.setTag("EnderItems", ender.saveInventoryToNBT());
        line("/// Player compound with `EnderItems` (raw root NBT), read into an");
        line("/// `InventoryEnderChest` holding 5 cobblestone in slot 0 and stone in 20.");
        line("pub const ENDER_INPUT_NBT: &str = \"" + hex(rawNbt(enderIn)) + "\";");
        line("/// `EnderItems` after `loadInventoryFromNBT` + `saveInventoryToNBT`.");
        line("pub const ENDER_OUTPUT_NBT: &str = \"" + hex(rawNbt(enderOut)) + "\";");

        // Window layout: inventory index per ContainerPlayer slot (-1 = crafting).
        Field slotIndex = Slot.class.getDeclaredField("slotIndex");
        slotIndex.setAccessible(true);
        StringBuilder layout = new StringBuilder();
        Container container = player.inventoryContainer;
        for (int i = 0; i < container.inventorySlots.size(); i++) {
            Slot s = container.getSlot(i);
            layout.append(i == 0 ? "" : ", ").append(s.inventory == inv ? slotIndex.getInt(s) : -1);
        }
        line("/// `ContainerPlayer` slot -> `InventoryPlayer` index (-1 = crafting grid/result).");
        line("pub const LAYOUT: &[i32] = &[" + layout + "];");

        // The listener: login sync, then edits made through putStackInSlot.
        Recorder r = new Recorder();
        container.onCraftGuiOpened(r);
        int login = r.packets.size();
        container.putStackInSlot(36, new ItemStack(Blocks.glass, 16));
        container.putStackInSlot(5, new ItemStack(Items.apple, 2));
        container.putStackInSlot(10, null);
        container.putStackInSlot(9, new ItemStack(Blocks.dirt, 2, 1));
        container.putStackInSlot(44, new ItemStack(Blocks.stone, 64));
        container.putStackInSlot(44, new ItemStack(Blocks.stone, 64));
        container.detectAndSendChanges();
        container.detectAndSendChanges();
        line("/// Packets at login (`onCraftGuiOpened`), then after the edits.");
        line("pub const LOGIN_PACKETS: usize = " + login + ";");
        line("pub const PACKETS: &[(&str, &str)] = &[");
        for (String p : r.packets) line("    " + p + ",");
        line("];");

        // addItemStackToInventory / decrStackSize on a fresh inventory.
        EntityPlayer jeb = new EntityPlayer(world, new GameProfile(UUID.fromString("853c80ef-3c37-49fd-aa49-938b674adae6"), "jeb_")) {
            public void addChatMessage(IChatComponent message) {}
            public boolean canCommandSenderUseCommand(int level, String command) { return false; }
            public ChunkCoordinates getCommandSenderPosition() { return new ChunkCoordinates(0, 0, 0); }
        };
        InventoryPlayer inv2 = jeb.inventory;
        Object[][] script = {
            {"add", 3, 10, 0, -1, false},
            {"add", 3, 60, 0, -1, false},
            {"add", 276, 1, 5, -1, false},
            {"add", 276, 1, 0, -1, false},
            {"set", 6, 35, 7, 2},
            {"add", 35, 5, 3, -1, false},
            {"add", 35, 60, 2, -1, false},
            {"add", 3, 3, 0, 1, false},
            {"add", 3, 70, 0, 1, false},
            {"add", 3, 0, 0, -1, false},
            {"add", 3, -3, 0, -1, false},
            {"add", 276, 1, 9, -2, false},
            {"add", 5000, 1, 0, -1, false},
            {"decr", 0, 1},
            {"decr", 1, 100},
            {"decr", 39, 1},
            {"set", 38, 302, 1, 0},
            {"decr", 38, 1},
            {"fill", 4, 64},
            {"set", 20, 4, 60, 0},
            {"add", 4, 10, 0, -1, false},
            {"add", 4, 10, 0, -1, false},
            {"add", 1, 5, 0, -1, false},
            {"add", 1, 5, 0, -1, true},
            {"add", 276, 1, 5, -1, false},
            {"add", 276, 1, 5, -1, true},
        };
        line("/// Inventory script: (op, a, b, c, d, creative). `add`: item, count, damage,");
        line("/// tag (-1 none, -2 Unbreakable, else {k: d}); `set`: slot, item, count, damage;");
        line("/// `decr`: slot, count; `fill`: every main slot with (item a, count b).");
        line("pub const INVENTORY_OPS: &[(&str, i32, i32, i32, i32, bool)] = &[");
        StringBuilder results = new StringBuilder();
        for (Object[] op : script) {
            String kind = (String) op[0];
            int a = (Integer) op[1], b = (Integer) op[2];
            int c = op.length > 3 ? (Integer) op[3] : 0, d = op.length > 4 ? (Integer) op[4] : 0;
            boolean creative = op.length > 5 && (Boolean) op[5];
            line("    (\"" + kind + "\", " + a + ", " + b + ", " + c + ", " + d + ", " + creative + "),");
            boolean result = false;
            int left = 0;
            jeb.capabilities.isCreativeMode = creative;
            if (kind.equals("add")) {
                Item item = Item.getItemById(a);
                ItemStack st = item == null ? new ItemStack((Item) null, b, c) : new ItemStack(item, b, c);
                if (d >= 0) {
                    NBTTagCompound t = new NBTTagCompound();
                    t.setInteger("k", d);
                    st.setTagCompound(t);
                } else if (d == -2) {
                    NBTTagCompound t = new NBTTagCompound();
                    t.setBoolean("Unbreakable", true);
                    st.setTagCompound(t);
                }
                result = inv2.addItemStackToInventory(st);
                left = st.stackSize;
            } else if (kind.equals("set")) {
                inv2.setInventorySlotContents(a, new ItemStack(Item.getItemById(b), c, d));
            } else if (kind.equals("decr")) {
                ItemStack got = inv2.decrStackSize(a, b);
                result = got != null;
                left = got == null ? 0 : got.stackSize;
            } else if (kind.equals("fill")) {
                for (int i = 0; i < inv2.mainInventory.length; i++) inv2.mainInventory[i] = new ItemStack(Item.getItemById(a), b, 0);
            }
            NBTTagCompound snap = new NBTTagCompound();
            snap.setTag("Inventory", inv2.writeToNBT(new NBTTagList()));
            results.append("    (" + result + ", " + left + ", \"" + hex(rawNbt(snap)) + "\"),\n");
        }
        line("];");
        line("/// After each op: (returned true / a stack, its size left, `Inventory` NBT).");
        line("pub const INVENTORY_RESULTS: &[(bool, i32, &str)] = &[");
        out.append(results);
        line("];");

        Files.write(new File(args[0]).toPath(), out.toString().getBytes(StandardCharsets.UTF_8));
        System.out.println("wrote " + args[0] + " (" + r.packets.size() + " packets)");
    }
}
