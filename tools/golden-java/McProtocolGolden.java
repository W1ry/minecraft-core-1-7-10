// Golden-vector generator for the `mc-protocol` crate.
//
// Compiled against the decompiled vanilla 1.7.10 sources (MCP 9.08). Every
// expected byte sequence comes from the original PacketBuffer, frame
// splitter/prepender, packet classes and PingResponseHandler running on a
// real JVM. Writes Rust source to the path given as the first argument:
//
//   crates/mc-protocol/tests/golden/vectors.rs
//
// See tools/golden-java/README.md for the build/run commands.

import java.io.*;
import java.lang.reflect.*;
import java.nio.charset.StandardCharsets;
import java.security.PublicKey;
import java.util.*;
import java.util.zip.Deflater;
import javax.crypto.Cipher;
import javax.crypto.spec.SecretKeySpec;

import com.mojang.authlib.GameProfile;
import io.netty.buffer.ByteBuf;
import io.netty.buffer.Unpooled;
import io.netty.channel.ChannelHandlerContext;

import net.minecraft.entity.player.EntityPlayer;
import net.minecraft.init.Blocks;
import net.minecraft.init.Bootstrap;
import net.minecraft.init.Items;
import net.minecraft.item.Item;
import net.minecraft.item.ItemStack;
import net.minecraft.nbt.*;
import net.minecraft.network.*;
import net.minecraft.network.handshake.client.C00Handshake;
import net.minecraft.network.login.client.*;
import net.minecraft.network.login.server.*;
import net.minecraft.network.play.client.*;
import net.minecraft.network.play.server.*;
import net.minecraft.network.status.client.*;
import net.minecraft.network.status.server.*;
import net.minecraft.util.*;
import net.minecraft.world.EnumDifficulty;
import net.minecraft.world.WorldSettings;
import net.minecraft.world.WorldType;

public class McProtocolGolden {
    private static final StringBuilder out = new StringBuilder();

    static void line(String s) { out.append(s).append('\n'); }

    static String hex(byte[] b) {
        StringBuilder s = new StringBuilder();
        for (byte x : b) s.append(String.format("%02x", x & 0xff));
        return s.toString();
    }

    static byte[] bytes(ByteBuf b) {
        byte[] r = new byte[b.readableBytes()];
        b.getBytes(b.readerIndex(), r);
        return r;
    }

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

    static final long FNV_OFFSET = 0xcbf29ce484222325L;
    static final long FNV_PRIME = 0x100000001b3L;

    static long fnv(byte[] bytes) {
        long h = FNV_OFFSET;
        for (byte b : bytes) { h ^= (b & 0xff); h *= FNV_PRIME; }
        return h;
    }

    static void set(Object o, String field, Object v) throws Exception {
        Class<?> c = o.getClass();
        while (c != null) {
            try {
                Field f = c.getDeclaredField(field);
                f.setAccessible(true);
                f.set(o, v);
                return;
            } catch (NoSuchFieldException e) {
                c = c.getSuperclass();
            }
        }
        throw new NoSuchFieldException(field);
    }

    // ---------- PacketBuffer primitives ----------

    static void varInts() {
        line("/// (value, encoded hex, getVarIntSize)");
        line("pub const VAR_INTS: &[(i32, &str, usize)] = &[");
        int[] values = {0, 1, 127, 128, 255, 300, 16383, 16384, 25565, 2097151, 2097152,
            268435455, 268435456, Integer.MAX_VALUE, -1, -128, Integer.MIN_VALUE};
        for (int v : values) {
            PacketBuffer pb = new PacketBuffer(Unpooled.buffer());
            pb.writeVarIntToBuffer(v);
            line("    (" + v + ", \"" + hex(bytes(pb)) + "\", " + PacketBuffer.getVarIntSize(v) + "),");
        }
        line("];");

        line("/// (input hex, Ok(value) | Err(message or \"underflow\"))");
        line("pub const VAR_INT_READS: &[(&str, Result<i32, &str>)] = &[");
        String[] inputs = {"00", "7f", "8001", "ffffffff0f", "ffffffff7f", "8080808001", "808080808001", "8080", ""};
        for (String in : inputs) {
            PacketBuffer pb = new PacketBuffer(Unpooled.wrappedBuffer(unhex(in)));
            String res;
            try {
                res = "Ok(" + pb.readVarIntFromBuffer() + ")";
            } catch (IndexOutOfBoundsException e) {
                res = "Err(\"underflow\")";
            } catch (RuntimeException e) {
                res = "Err(" + rs(e.getMessage()) + ")";
            }
            line("    (\"" + in + "\", " + res + "),");
        }
        line("];");
    }

    static byte[] unhex(String s) {
        byte[] r = new byte[s.length() / 2];
        for (int i = 0; i < r.length; i++) r[i] = (byte) Integer.parseInt(s.substring(i * 2, i * 2 + 2), 16);
        return r;
    }

    static void strings() throws Exception {
        line("/// (string, writeStringToBuffer hex)");
        line("pub const STRING_WRITES: &[(&str, &str)] = &[");
        String[] values = {"", "localhost", "héllo ☃", "😀 emoji", "§aColour"};
        for (String v : values) {
            PacketBuffer pb = new PacketBuffer(Unpooled.buffer());
            pb.writeStringToBuffer(v);
            line("    (" + rs(v) + ", \"" + hex(bytes(pb)) + "\"),");
        }
        line("];");

        line("/// (input hex, max, Ok(string) | Err(message or \"underflow\"))");
        line("pub const STRING_READS: &[(&str, i32, Result<&str, &str>)] = &[");
        Object[][] cases = {
            {"03616263", 16}, {"41", 16}, {"10" + "61".repeat(16), 16}, {"11" + "61".repeat(17), 16},
            {"ff", 16}, {"0fffffffff0f", 16}, {"04f09f9880", 1}, {"04f09f9880", 2}, {"03c328ff", 16},
            {"05616263", 16}, {"03eda080", 16}, {"02c0af", 16},
            // Malformed UTF-8 edge cases: replacement must follow the JDK decoder exactly.
            {"02c341", 16}, {"01c3", 16}, {"01e0", 16}, {"02e0a0", 16}, {"0261e0", 16}, {"03e08080", 16},
            {"03e0a080", 16}, {"04e0a04142", 16}, {"04f0908080", 16}, {"04f0808080", 16}, {"04f4908080", 16},
            {"04f5808080", 16}, {"03f09080", 16}, {"02f090", 16}, {"01f0", 16}, {"02f041", 16}, {"03f09041", 16},
            {"04f0904142", 16}, {"0380e2ff", 16}, {"03edbfbf", 16}, {"03ef bfbf".replace(" ", ""), 16},
            {"04f8888080", 16}, {"02e141", 16}, {"03e1804142".substring(0, 8), 16},
        };
        for (Object[] c : cases) {
            String in = (String) c[0];
            int max = (Integer) c[1];
            PacketBuffer pb = new PacketBuffer(Unpooled.wrappedBuffer(unhex(in)));
            String res;
            try {
                res = "Ok(" + rs(pb.readStringFromBuffer(max)) + ")";
            } catch (IOException e) {
                res = "Err(" + rs(e.getMessage()) + ")";
            } catch (IndexOutOfBoundsException e) {
                res = "Err(\"underflow\")";
            } catch (RuntimeException e) {
                res = "Err(" + rs(e.getMessage()) + ")";
            }
            line("    (\"" + in + "\", " + max + ", " + res + "),");
        }
        line("];");

        PacketBuffer pb = new PacketBuffer(Unpooled.buffer());
        String err;
        try {
            char[] big = new char[16384];
            Arrays.fill(big, 'é');
            pb.writeStringToBuffer(new String(big));
            err = "none";
        } catch (IOException e) {
            err = e.getMessage();
        }
        line("/// writeStringToBuffer of 16384 x U+00E9 (32768 UTF-8 bytes).");
        line("pub const STRING_TOO_BIG: &str = " + rs(err) + ";");
    }

    // ---------- framing ----------

    static void frames() throws Exception {
        Method decode = MessageDeserializer2.class.getDeclaredMethod("decode", ChannelHandlerContext.class, ByteBuf.class, List.class);
        decode.setAccessible(true);
        line("/// (input hex, frames hex joined by ',', unconsumed hex) or Err(message)");
        line("pub const FRAME_SPLITS: &[(&str, Result<(&str, &str), &str>)] = &[");
        String[] inputs = {"0301020300", "03010203", "00", "", "80", "8080", "808080", "80808001", "ff7f", "8100aa",
            "0101" + "02aabb" + "0100", "ffff7f00"};
        for (String in : inputs) {
            ByteBuf buf = Unpooled.wrappedBuffer(unhex(in));
            List<Object> list = new ArrayList<>();
            String res;
            try {
                while (buf.isReadable()) {
                    int size = list.size();
                    int before = buf.readerIndex();
                    decode.invoke(new MessageDeserializer2(), null, buf, list);
                    if (list.size() == size && buf.readerIndex() == before) break;
                }
                StringBuilder frames = new StringBuilder();
                for (int i = 0; i < list.size(); i++) {
                    if (i > 0) frames.append(',');
                    frames.append(hex(bytes((ByteBuf) list.get(i))));
                }
                res = "Ok((\"" + frames + "\", \"" + hex(bytes(buf)) + "\"))";
            } catch (InvocationTargetException e) {
                res = "Err(" + rs(e.getCause().getMessage()) + ")";
            }
            line("    (\"" + in + "\", " + res + "),");
        }
        line("];");

        Method encode = MessageSerializer2.class.getDeclaredMethod("encode", ChannelHandlerContext.class, ByteBuf.class, ByteBuf.class);
        encode.setAccessible(true);
        line("/// (payload length, prepended header hex) or Err(message)");
        line("pub const FRAME_PREPENDS: &[(usize, Result<&str, &str>)] = &[");
        for (int len : new int[] {0, 1, 127, 128, 16384, 2097151, 2097152}) {
            ByteBuf dst = Unpooled.buffer();
            String res;
            try {
                encode.invoke(new MessageSerializer2(), null, Unpooled.wrappedBuffer(new byte[len]), dst);
                byte[] all = bytes(dst);
                res = "Ok(\"" + hex(Arrays.copyOf(all, all.length - len)) + "\")";
            } catch (InvocationTargetException e) {
                res = "Err(" + rs(e.getCause().getMessage()) + ")";
            }
            line("    (" + len + ", " + res + "),");
        }
        line("];");
    }

    // ---------- packets ----------

    static final List<String> packetLines = new ArrayList<>();

    static void packet(String name, EnumConnectionState state, boolean clientbound, Packet p) throws IOException {
        Map<?, ?> ids = (clientbound ? state.func_150755_b() : state.func_150753_a()).inverse();
        Integer id = (Integer) ids.get(p.getClass());
        PacketBuffer pb = new PacketBuffer(Unpooled.buffer());
        p.writePacketData(pb);
        packetLines.add("    PacketCase { name: \"" + name + "\", state: " + state.getId() + ", clientbound: " + clientbound
            + ", id: " + id + ", body: \"" + hex(bytes(pb)) + "\" },");
    }

    static void packets() throws Exception {
        EnumConnectionState H = EnumConnectionState.HANDSHAKING, S = EnumConnectionState.STATUS,
            L = EnumConnectionState.LOGIN, P = EnumConnectionState.PLAY;

        packet("handshake", H, false, new C00Handshake(5, "localhost", 25565, EnumConnectionState.LOGIN));

        packet("server_query", S, false, new C00PacketServerQuery());
        packet("ping", S, false, new C01PacketPing(1234567890123L));
        ServerStatusResponse status = new ServerStatusResponse();
        IChatComponent motd = new ChatComponentText("A <Minecraft> Server");
        motd.getChatStyle().setColor(EnumChatFormatting.GOLD);
        status.setServerDescription(motd);
        ServerStatusResponse.PlayerCountData players = new ServerStatusResponse.PlayerCountData(20, 1);
        players.setPlayers(new GameProfile[] {new GameProfile(UUID.fromString("069a79f4-44e9-4726-a5be-fca90e38aaf5"), "Notch")});
        status.setPlayerCountData(players);
        status.setProtocolVersionInfo(new ServerStatusResponse.MinecraftProtocolVersionIdentifier("1.7.10", 5));
        status.setFavicon("data:image/png;base64,AA==");
        packet("server_info", S, true, new S00PacketServerInfo(status));
        packet("pong", S, true, new S01PacketPong(1234567890123L));

        packet("login_start", L, false, new C00PacketLoginStart(new GameProfile(null, "Notch")));
        C01PacketEncryptionResponse resp = new C01PacketEncryptionResponse();
        set(resp, "field_149302_a", new byte[] {1, 2, 3});
        set(resp, "field_149301_b", new byte[] {4, 5, 6, 7});
        packet("encryption_response", L, false, resp);
        IChatComponent kick = new ChatComponentText("Kicked");
        kick.getChatStyle().setColor(EnumChatFormatting.RED);
        packet("login_disconnect", L, true, new S00PacketDisconnect(kick));
        PublicKey key = new PublicKey() {
            public String getAlgorithm() { return "RSA"; }
            public String getFormat() { return "X.509"; }
            public byte[] getEncoded() { return new byte[] {0x30, 0x03, 0x02, 0x01, 0x05}; }
        };
        packet("encryption_request", L, true, new S01PacketEncryptionRequest("", key, new byte[] {9, 8, 7, 6}));
        packet("login_success", L, true,
            new S02PacketLoginSuccess(new GameProfile(UUID.fromString("069a79f4-44e9-4726-a5be-fca90e38aaf5"), "Notch")));

        packet("c00_keep_alive", P, false, new C00PacketKeepAlive(-559038737));
        packet("c01_chat", P, false, new C01PacketChatMessage("/say héllo ☃"));
        C02PacketUseEntity use = new C02PacketUseEntity();
        set(use, "entityId", 42);
        set(use, "action", C02PacketUseEntity.Action.ATTACK);
        packet("c02_use_entity", P, false, use);
        packet("c03_player", P, false, new C03PacketPlayer(true));
        packet("c04_position", P, false, new C03PacketPlayer.C04PacketPlayerPosition(1.5, 64.0, 65.62, -3.25, false));
        packet("c05_look", P, false, new C03PacketPlayer.C05PacketPlayerLook(90.5F, -12.25F, true));
        packet("c06_pos_look", P, false, new C03PacketPlayer.C06PacketPlayerPosLook(-100.125, 70.0, 71.62, 2e6, 359.9F, 89.0F, true));
        packet("c07_digging", P, false, new C07PacketPlayerDigging(2, 10, 64, -20, 1));
        packet("c08_place_empty", P, false, new C08PacketPlayerBlockPlacement(-1, 255, -1, 255, null, 0.5F, 1.0F, 0.0F));
        packet("c08_place_stone", P, false, new C08PacketPlayerBlockPlacement(3, 63, -7, 1, new ItemStack(Blocks.stone, 64, 0), 0.9375F, 0.3F, 0.03F));
        packet("c09_held_item", P, false, new C09PacketHeldItemChange(3));
        C0APacketAnimation anim = new C0APacketAnimation();
        set(anim, "id", 42);
        set(anim, "type", 1);
        packet("c0a_animation", P, false, anim);
        C0BPacketEntityAction act = new C0BPacketEntityAction();
        set(act, "field_149517_a", 42);
        set(act, "field_149515_b", 4);
        set(act, "field_149516_c", 0);
        packet("c0b_entity_action", P, false, act);
        packet("c0c_input", P, false, new C0CPacketInput(0.98F, -0.5F, true, false));
        packet("c0d_close_window", P, false, new C0DPacketCloseWindow(5));
        packet("c0e_click_window", P, false, new C0EPacketClickWindow(0, 36, 1, 0, null, (short) 7));
        packet("c0f_confirm", P, false, new C0FPacketConfirmTransaction(0, (short) 7, true));
        packet("c11_enchant", P, false, new C11PacketEnchantItem(1, 2));
        packet("c12_sign", P, false, new C12PacketUpdateSign(1, 64, -1, new String[] {"a", "b", "", "§lZ"}));
        C13PacketPlayerAbilities abil = new C13PacketPlayerAbilities();
        abil.setFlying(true);
        abil.setAllowFlying(true);
        abil.setFlySpeed(0.05F);
        abil.setWalkSpeed(0.1F);
        packet("c13_abilities", P, false, abil);
        packet("c14_tab_complete", P, false, new C14PacketTabComplete("/he"));
        packet("c15_settings", P, false, new C15PacketClientSettings("en_US", 2, EntityPlayer.EnumChatVisibility.SYSTEM, true, EnumDifficulty.HARD, false));
        packet("c16_status", P, false, new C16PacketClientStatus(C16PacketClientStatus.EnumState.REQUEST_STATS));
        packet("c17_payload", P, false, new C17PacketCustomPayload("MC|Brand", "vanilla".getBytes(StandardCharsets.UTF_8)));

        packet("s00_keep_alive", P, true, new S00PacketKeepAlive(7));
        packet("s01_join_game", P, true, new S01PacketJoinGame(17, WorldSettings.GameType.CREATIVE, true, 0, EnumDifficulty.NORMAL, 20, WorldType.FLAT));
        packet("s01_join_game_survival", P, true, new S01PacketJoinGame(1, WorldSettings.GameType.SURVIVAL, false, -1, EnumDifficulty.PEACEFUL, 8, WorldType.DEFAULT));
        packet("s02_chat", P, true, new S02PacketChat(new ChatComponentText("hi")));
        packet("s03_time_frozen", P, true, new S03PacketTimeUpdate(1000L, 6000L, false));
        packet("s03_time_zero_frozen", P, true, new S03PacketTimeUpdate(5L, 0L, false));
        packet("s03_time_running", P, true, new S03PacketTimeUpdate(24000L, 18000L, true));
        packet("s05_spawn", P, true, new S05PacketSpawnPosition(0, 64, 0));
        packet("s07_respawn", P, true, new S07PacketRespawn(-1, net.minecraft.world.EnumDifficulty.HARD,
            net.minecraft.world.WorldType.FLAT, net.minecraft.world.WorldSettings.GameType.ADVENTURE));
        S19PacketEntityStatus entityStatus = new S19PacketEntityStatus();
        set(entityStatus, "field_149164_a", -42);
        set(entityStatus, "field_149163_b", (byte) 2);
        packet("s19_entity_status", P, true, entityStatus);
        packet("s06_health", P, true, new S06PacketUpdateHealth(20.0F, 20, 5.0F));
        packet("s09_held_item", P, true, new S09PacketHeldItemChange(3));
        packet("s1f_experience", P, true, new S1FPacketSetExperience(0.5F, 1234, 17));
        packet("s08_pos_look", P, true, new S08PacketPlayerPosLook(0.5, 64.0 + (double) 1.62F, 0.5, 0.0F, 0.0F, false));
        net.minecraft.world.chunk.Chunk s22chunk = new net.minecraft.world.chunk.Chunk((net.minecraft.world.World) null, -3, 7);
        net.minecraft.world.chunk.storage.ExtendedBlockStorage s22sec = new net.minecraft.world.chunk.storage.ExtendedBlockStorage(64, true);
        s22sec.setExtBlockID(1, 2, 3, Blocks.wool);
        s22sec.setExtBlockMetadata(1, 2, 3, 14);
        s22sec.setExtBlockID(15, 15, 0, Blocks.stone);
        s22chunk.getBlockStorageArray()[4] = s22sec;
        packet("s22_multi_block", P, true, new S22PacketMultiBlockChange(3,
            new short[] {(short) (1 << 12 | 3 << 8 | 66), (short) (15 << 12 | 0 << 8 | 79), (short) (5 << 12 | 5 << 8 | 200)}, s22chunk));
        S23PacketBlockChange s23 = new S23PacketBlockChange();
        set(s23, "field_148887_a", -1234567);
        set(s23, "field_148885_b", 200);
        set(s23, "field_148886_c", 89);
        set(s23, "field_148883_d", Blocks.wool);
        set(s23, "field_148884_e", 14);
        packet("s23_block_change", P, true, s23);
        packet("s24_block_action", P, true, new S24PacketBlockAction(-1234567, 200, 89, Blocks.sticky_piston, 1, 5));
        packet("s33_update_sign", P, true, new S33PacketUpdateSign(-1234567, 200, 89, new String[] {"Hello", "", "§cRed", "fifteen chars!!"}));
        packet("s35_update_tile_entity_empty", P, true, new S35PacketUpdateTileEntity(-1234567, 200, 89, 5, null));
        packet("s36_sign_editor_open", P, true, new S36PacketSignEditorOpen(-1234567, 200, 89));
        packet("s25_block_break_anim", P, true, new S25PacketBlockBreakAnim(1234567, -30000000, 255, 89, -1));
        packet("s28_effect", P, true, new S28PacketEffect(2001, -5, 300, 7, 1 + (3 << 12), false));
        packet("s29_sound", P, true, new S29PacketSoundEffect("dig.stone", (double) (-10.0F + 0.5F), (double) (64.0F + 0.5F), 3.5, 1.0F, 0.8F * 0.8F));
        packet("s29_sound_clamped", P, true, new S29PacketSoundEffect("random.pop", 1e10, -0.1, 0.0, 0.2F, 9.0F));
        // Entity packets.
        packet("s04_equipment", P, true, new S04PacketEntityEquipment(5, 0, new ItemStack(Items.diamond_sword, 1, 7)));
        packet("s04_equipment_empty", P, true, new S04PacketEntityEquipment(-2, 4, null));
        S0BPacketAnimation s0b = new S0BPacketAnimation();
        set(s0b, "entityId", 300);
        set(s0b, "type", 0);
        packet("s0b_animation", P, true, s0b);
        packet("s0d_collect", P, true, new S0DPacketCollectItem(77, -3));
        net.minecraft.entity.item.EntityItem ei = new net.minecraft.entity.item.EntityItem(null, -12.34, 70.5, 1000.99);
        ei.setEntityId(42);
        ei.motionX = 0.1234;
        ei.motionY = -4.5;
        ei.motionZ = 3.95;
        ei.rotationYaw = 123.4F;
        ei.rotationPitch = -45.6F;
        packet("s0e_spawn_object", P, true, new S0EPacketSpawnObject(ei, 2, 1));
        packet("s0e_spawn_object_no_data", P, true, new S0EPacketSpawnObject(ei, 60, 0));
        net.minecraft.entity.item.EntityXPOrb orb = new net.minecraft.entity.item.EntityXPOrb(null, -12.34, 70.5, 1000.99, 1237);
        orb.setEntityId(42);
        packet("s11_spawn_xp_orb", P, true, new S11PacketSpawnExperienceOrb(orb));
        packet("s12_velocity", P, true, new S12PacketEntityVelocity(42, -0.051, 9.0, -1.0E-5));
        packet("s13_destroy", P, true, new S13PacketDestroyEntities(3, -7, 1000000));
        packet("s14_entity", P, true, new S14PacketEntity(42));
        packet("s15_rel_move", P, true, new S14PacketEntity.S15PacketEntityRelMove(42, (byte) 3, (byte) -128, (byte) 127));
        packet("s16_look", P, true, new S14PacketEntity.S16PacketEntityLook(42, (byte) -64, (byte) 10));
        packet("s17_look_move", P, true, new S14PacketEntity.S17PacketEntityLookMove(42, (byte) 1, (byte) 2, (byte) -3, (byte) 64, (byte) -10));
        packet("s18_teleport", P, true, new S18PacketEntityTeleport(42, -320, 2176, 16, (byte) 32, (byte) -5));
        S19PacketEntityHeadLook s19 = new S19PacketEntityHeadLook();
        set(s19, "field_149384_a", 42);
        set(s19, "field_149383_b", (byte) -100);
        packet("s19_head_look", P, true, s19);
        net.minecraft.entity.DataWatcher dw = new net.minecraft.entity.DataWatcher(null);
        dw.addObject(0, Byte.valueOf((byte) 2));
        dw.addObject(1, Short.valueOf((short) 300));
        dw.addObject(6, Float.valueOf(20.0F));
        dw.addObject(16, Byte.valueOf((byte) 0));
        dw.addObject(17, Float.valueOf(0.0F));
        dw.addObject(18, Integer.valueOf(-5));
        dw.addObject(10, "Name");
        dw.addObject(12, new ItemStack(Blocks.stone, 3, 1));
        dw.addObject(20, new ChunkCoordinates(1, -2, 3));
        packet("s1c_metadata", P, true, new S1CPacketEntityMetadata(42, dw, true));
        net.minecraft.entity.ai.attributes.ServersideAttributeMap attrs = new net.minecraft.entity.ai.attributes.ServersideAttributeMap();
        net.minecraft.entity.ai.attributes.IAttributeInstance health = attrs.registerAttribute(net.minecraft.entity.SharedMonsterAttributes.maxHealth);
        net.minecraft.entity.ai.attributes.IAttributeInstance speed = attrs.registerAttribute(net.minecraft.entity.SharedMonsterAttributes.movementSpeed);
        speed.setBaseValue(0.10000000149011612D);
        speed.applyModifier(new net.minecraft.entity.ai.attributes.AttributeModifier(
            UUID.fromString("662A6B8D-DA3E-4C1C-8813-96EA6097278D"), "Sprinting speed boost", 0.30000001192092896D, 2));
        packet("s20_properties", P, true, new S20PacketEntityProperties(42, Arrays.asList(health, speed)));
        S0CPacketSpawnPlayer s0c = new S0CPacketSpawnPlayer();
        GameProfile s0cProfile = new GameProfile(UUID.fromString("069a79f4-44e9-4726-a5be-fca90e38aaf5"), "Notch");
        s0cProfile.getProperties().put("textures", new com.mojang.authlib.properties.Property("textures", "dmFsdWU=", "c2ln"));
        set(s0c, "field_148957_a", 300);
        set(s0c, "field_148955_b", s0cProfile);
        set(s0c, "field_148956_c", -16);
        set(s0c, "field_148953_d", 128);
        set(s0c, "field_148954_e", 1000);
        set(s0c, "field_148951_f", (byte) -90);
        set(s0c, "field_148952_g", (byte) 20);
        set(s0c, "field_148959_h", 276);
        set(s0c, "field_148960_i", dw);
        packet("s0c_spawn_player", P, true, s0c);
        packet("s2d_open_window_workbench", P, true, new S2DPacketOpenWindow(1, 1, "Crafting", 9, true));
        packet("s2d_open_window_horse", P, true, new S2DPacketOpenWindow(2, 11, "Horse", 17, false, 42));
        packet("s2e_close_window", P, true, new S2EPacketCloseWindow(1));
        packet("s2f_set_slot_empty", P, true, new S2FPacketSetSlot(-1, -1, null));
        packet("s2f_set_slot", P, true, new S2FPacketSetSlot(0, 36, new ItemStack(Blocks.stone, 64, 0)));
        packet("s30_window_items", P, true, new S30PacketWindowItems(0, Arrays.asList(
            null, new ItemStack(Items.diamond_sword, 1, 12), null, new ItemStack(Blocks.wool, 3, 14), new ItemStack(Items.apple, -2, 0))));
        packet("s31_window_property", P, true, new S31PacketWindowProperty(2, 1, 1600));
        packet("s38_player_list", P, true, new S38PacketPlayerListItem("Notch", true, 42));
        S39PacketPlayerAbilities sab = new S39PacketPlayerAbilities();
        sab.setInvulnerable(true);
        sab.setAllowFlying(true);
        sab.setCreativeMode(true);
        sab.setFlySpeed(0.05F);
        sab.setWalkSpeed(0.1F);
        packet("s39_abilities", P, true, sab);
        packet("s3f_payload", P, true, new S3FPacketCustomPayload("MC|Brand", "vanilla".getBytes(StandardCharsets.UTF_8)));
        packet("s40_disconnect", P, true, new S40PacketDisconnect(new ChatComponentTranslation("disconnect.timeout", new Object[0])));

        line("pub struct PacketCase { pub name: &'static str, pub state: i32, pub clientbound: bool, pub id: i32, pub body: &'static str }");
        line("pub const PACKETS: &[PacketCase] = &[");
        for (String l : packetLines) line(l);
        line("];");
    }

    // ---------- packets whose payload is compared indirectly ----------

    static byte[] chunkPayload(int len, int salt) {
        byte[] d = new byte[len];
        for (int i = 0; i < len; i++) d[i] = (byte) ((i * 31 + salt) ^ (i >>> 9));
        return d;
    }

    static byte[] deflate(byte[] data) {
        Deflater d = new Deflater(-1);
        d.setInput(data);
        d.finish();
        byte[] buf = new byte[data.length + 1024];
        int n = d.deflate(buf);
        d.end();
        return Arrays.copyOf(buf, n);
    }

    static void chunkPackets() throws Exception {
        // S21: one section with sky light, ground-up continuous (10496 bytes).
        byte[] raw = chunkPayload(4096 + 2048 * 3 + 256, 7);
        byte[] z = deflate(raw);
        S21PacketChunkData s21 = new S21PacketChunkData();
        set(s21, "field_149284_a", -3);
        set(s21, "field_149282_b", 12);
        set(s21, "field_149279_g", true);
        set(s21, "field_149283_c", 0b1);
        set(s21, "field_149280_d", 0);
        set(s21, "field_149281_e", z);
        set(s21, "field_149285_h", z.length);
        PacketBuffer pb = new PacketBuffer(Unpooled.buffer());
        s21.writePacketData(pb);
        byte[] body = bytes(pb);
        S21PacketChunkData back = new S21PacketChunkData();
        back.readPacketData(new PacketBuffer(Unpooled.wrappedBuffer(body)));
        byte[] inflated = back.func_149272_d();
        line("/// S21 body, the client-side inflated buffer length and its FNV-1a hash.");
        line("pub const S21_BODY: &str = \"" + hex(body) + "\";");
        line("pub const S21_INFLATED: (usize, u64) = (" + inflated.length + ", 0x" + Long.toHexString(fnv(inflated)) + "_u64);");

        // S26: two full chunks, sky light, the second with an Add array.
        byte[] c1 = chunkPayload(4096 + 2048 * 3 + 256, 1);
        byte[] c2 = chunkPayload((4096 + 2048 * 3) * 2 + 2048 + 256, 2);
        byte[] all = new byte[c1.length + c2.length];
        System.arraycopy(c1, 0, all, 0, c1.length);
        System.arraycopy(c2, 0, all, c1.length, c2.length);
        byte[] z2 = deflate(all);
        S26PacketMapChunkBulk s26 = new S26PacketMapChunkBulk();
        set(s26, "field_149266_a", new int[] {0, 1});
        set(s26, "field_149264_b", new int[] {0, -1});
        set(s26, "field_149265_c", new int[] {0x0001, 0x0300});
        set(s26, "field_149262_d", new int[] {0, 0x0200});
        set(s26, "field_149263_e", z2);
        set(s26, "field_149261_g", z2.length);
        set(s26, "field_149267_h", true);
        pb = new PacketBuffer(Unpooled.buffer());
        s26.writePacketData(pb);
        body = bytes(pb);
        S26PacketMapChunkBulk back26 = new S26PacketMapChunkBulk();
        back26.readPacketData(new PacketBuffer(Unpooled.wrappedBuffer(body)));
        line("/// S26 body and the client-side per-chunk slices (length, FNV-1a).");
        line("pub const S26_BODY: &str = \"" + hex(body) + "\";");
        line("pub const S26_CHUNKS: &[(usize, u64)] = &[");
        for (int i = 0; i < back26.func_149254_d(); i++) {
            byte[] c = back26.func_149256_c(i);
            line("    (" + c.length + ", 0x" + Long.toHexString(fnv(c)) + "_u64),");
        }
        line("];");

        // Creative-inventory action with a tagged, damageable item (decode only:
        // the GZIP deflate stream is implementation-specific).
        ItemStack sword = new ItemStack(Items.diamond_sword, 1, 5);
        NBTTagCompound tag = new NBTTagCompound();
        NBTTagList ench = new NBTTagList();
        NBTTagCompound e = new NBTTagCompound();
        e.setShort("id", (short) 16);
        e.setShort("lvl", (short) 5);
        ench.appendTag(e);
        tag.setTag("ench", ench);
        sword.setTagCompound(tag);
        pb = new PacketBuffer(Unpooled.buffer());
        new C10PacketCreativeInventoryAction(36, sword).writePacketData(pb);
        line("/// C10 with a diamond sword (276, damage 5) carrying ench [{id:16,lvl:5}].");
        line("pub const C10_SWORD_BODY: &str = \"" + hex(bytes(pb)) + "\";");
        // S35 with a flower pot's NBT (decode only, as above).
        NBTTagCompound pot = new NBTTagCompound();
        net.minecraft.tileentity.TileEntityFlowerPot potTile = new net.minecraft.tileentity.TileEntityFlowerPot(Item.getItemFromBlock(Blocks.sapling), 3);
        potTile.xCoord = 12; potTile.yCoord = 64; potTile.zCoord = -7;
        potTile.writeToNBT(pot);
        pb = new PacketBuffer(Unpooled.buffer());
        new S35PacketUpdateTileEntity(12, 64, -7, 5, pot).writePacketData(pb);
        line("/// S35 for a flower pot at (12, 64, -7) holding a jungle sapling (6, data 3).");
        line("pub const S35_FLOWER_POT_BODY: &str = \"" + hex(bytes(pb)) + "\";");
    }

    // ---------- decoder outcomes ----------

    static String outcome(EnumConnectionState st, byte[] frame) {
        PacketBuffer pb = new PacketBuffer(Unpooled.wrappedBuffer(frame));
        try {
            int id = pb.readVarIntFromBuffer();
            Packet p = Packet.generatePacket(st.func_150753_a(), id);
            if (p == null) return "Err(Io(" + rs("Bad packet id " + id) + "))";
            p.readPacketData(pb);
            if (pb.readableBytes() > 0)
                return "Err(Io(" + rs("Packet was larger than I expected, found " + pb.readableBytes()
                    + " bytes extra whilst reading packet " + id) + "))";
            return "Ok(())";
        } catch (IOException e) {
            return "Err(Io(" + rs(e.getMessage()) + "))";
        } catch (RuntimeException e) {
            return "Err(Runtime(" + rs(e.getClass().getSimpleName()) + "))";
        }
    }

    static void decodeOutcomes() {
        Object[][] cases = {
            {EnumConnectionState.HANDSHAKING, "01"},
            {EnumConnectionState.HANDSHAKING, "0005fd07"},
            {EnumConnectionState.STATUS, "02"},
            {EnumConnectionState.STATUS, "0000"},
            {EnumConnectionState.LOGIN, "0011" + "61".repeat(17)},
            {EnumConnectionState.LOGIN, "01ffff"},
            {EnumConnectionState.PLAY, "00deadbeef"},
            {EnumConnectionState.PLAY, "00deadbeef00"},
            {EnumConnectionState.PLAY, "0165" + "61".repeat(101)},
            {EnumConnectionState.PLAY, "020000002aff"},
            {EnumConnectionState.PLAY, "020000002afe"},
            {EnumConnectionState.PLAY, "020000002a03"},
            {EnumConnectionState.PLAY, "0302"},
            {EnumConnectionState.PLAY, "080000000140"},
            {EnumConnectionState.PLAY, "1505656e5f555302ff0102" + "00"},
            {EnumConnectionState.PLAY, "1505656e5f5553020001ff00"},
            {EnumConnectionState.PLAY, "16fd"},
            {EnumConnectionState.PLAY, "16fc"},
            {EnumConnectionState.PLAY, "1701610000"},
            {EnumConnectionState.PLAY, "17016100007a"},
            {EnumConnectionState.PLAY, "170161ffff"},
            {EnumConnectionState.PLAY, "1701617fff"},
            {EnumConnectionState.PLAY, "18"},
            {EnumConnectionState.PLAY, "ffffffff0f"},
        };
        line("pub enum Outcome { Io(&'static str), Runtime(&'static str) }");
        line("use Outcome::{Io, Runtime};");
        line("/// (state id, serverbound frame hex, outcome of MessageDeserializer)");
        line("pub const DECODE_OUTCOMES: &[(i32, &str, Result<(), Outcome>)] = &[");
        for (Object[] c : cases) {
            EnumConnectionState st = (EnumConnectionState) c[0];
            String frame = (String) c[1];
            line("    (" + st.getId() + ", \"" + frame + "\", " + outcome(st, unhex(frame)) + "),");
        }
        line("];");
    }

    // ---------- legacy ping, AES stream ----------

    static void legacy() throws Exception {
        PingResponseHandler h = new PingResponseHandler(null);
        Method m = PingResponseHandler.class.getDeclaredMethod("getStringBuffer", String.class);
        m.setAccessible(true);
        String motd = "A §cMinecraft Server";
        String pre13 = String.format("%s§%d§%d", motd, 3, 20);
        String v16 = String.format("§1\u0000%d\u0000%s\u0000%s\u0000%d\u0000%d", 127, "1.7.10", motd, 3, 20);
        line("/// Legacy ping replies for motd " + rs(motd).replace("\\", "\\\\") + ", 3/20 players.");
        line("pub const LEGACY_MOTD: &str = " + rs(motd) + ";");
        line("pub const LEGACY_PRE13: &str = \"" + hex(bytes((ByteBuf) m.invoke(h, pre13))) + "\";");
        line("pub const LEGACY_V14: &str = \"" + hex(bytes((ByteBuf) m.invoke(h, v16))) + "\";");
    }

    static void aes() throws Exception {
        byte[] key = "0123456789abcdef".getBytes(StandardCharsets.US_ASCII);
        Cipher c = CryptManager.func_151229_a(1, new SecretKeySpec(key, "AES"));
        byte[] plain = new byte[100];
        for (int i = 0; i < plain.length; i++) plain[i] = (byte) (i * 7 + 3);
        byte[] first = c.update(plain, 0, 37);
        byte[] second = c.update(plain, 37, 63);
        byte[] all = new byte[100];
        System.arraycopy(first, 0, all, 0, first.length);
        System.arraycopy(second, 0, all, first.length, second.length);
        line("/// AES/CFB8 (key = IV = \"0123456789abcdef\") of bytes i*7+3, fed in 37 + 63 byte updates.");
        line("pub const AES_STREAM: &str = \"" + hex(all) + "\";");
    }

    public static void main(String[] args) throws Exception {
        Bootstrap.register();
        line("// @generated by tools/golden-java/McProtocolGolden.java from the vanilla 1.7.10 classes.");
        line("// Do not edit by hand; see tools/golden-java/README.md.");
        line("#![allow(dead_code, clippy::unreadable_literal, clippy::type_complexity)]");
        line("");
        varInts();
        strings();
        frames();
        packets();
        chunkPackets();
        decodeOutcomes();
        legacy();
        aes();
        try (Writer w = new OutputStreamWriter(new FileOutputStream(args[0]), StandardCharsets.UTF_8)) {
            w.write(out.toString());
        }
    }
}
