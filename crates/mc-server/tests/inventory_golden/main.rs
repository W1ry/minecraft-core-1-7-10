//! Inventory parity against `tools/golden-java/McWorldInventoryGolden.java`:
//! `InventoryPlayer` NBT, the `ContainerPlayer` layout, and the S30/S2F
//! packets its listener receives at login and after edits. Packets are
//! compared decoded, because tagged stacks carry GZIP data whose bytes
//! depend on the zlib implementation.

use bytes::{Bytes, BytesMut};
use mc_core::nbt::{NbtCompound, NbtSizeTracker, read_root, write_root};
use mc_protocol::PacketBody;
use mc_protocol::packets::play::clientbound::{SetSlot, WindowItems};
use mc_world::inventory::{EnderInventory, PLAYER_WINDOW_SLOTS, PlayerSlot, player_window_slot};
use mc_world::{ItemRegistry, ItemStack, PlayerInventory, PlayerWindow};

#[rustfmt::skip]
mod vectors;

use vectors as v;

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn nbt(hex: &str) -> NbtCompound {
    read_root(&mut unhex(hex).as_slice(), &mut NbtSizeTracker::infinite()).unwrap()
}

use mc_server::inventory::wire_stack as wire;

fn loaded() -> (PlayerInventory, ItemRegistry) {
    let items = ItemRegistry::vanilla();
    let mut inv = PlayerInventory::default();
    inv.read_player_nbt(&nbt(v::INPUT_NBT), &items);
    (inv, items)
}

#[test]
fn inventory_nbt_matches_vanilla() {
    let (inv, _) = loaded();
    let mut out = NbtCompound::new();
    inv.write_player_nbt(&mut out);
    // Java writes compounds in HashMap order, so compare the trees
    // (compound equality ignores key order; list order is compared).
    assert_eq!(out, nbt(v::OUTPUT_NBT));
    let mut bytes = Vec::new();
    write_root(&mut bytes, &out).unwrap();
    assert_eq!(nbt(&hex(&bytes)), out, "round trip");
}

#[test]
fn ender_items_nbt_matches_vanilla() {
    let items = ItemRegistry::vanilla();
    let mut ender = EnderInventory::default();
    ender.set(0, Some(ItemStack::new(4, 5, 0)));
    ender.set(20, Some(ItemStack::new(1, 1, 0)));
    ender.read_player_nbt(&nbt(v::ENDER_INPUT_NBT), &items);
    let mut out = NbtCompound::new();
    ender.write_player_nbt(&mut out);
    assert_eq!(out, nbt(v::ENDER_OUTPUT_NBT));
    // EntityPlayer.readEntityFromNBT reads EnderItems only when it is a list.
    let mut not_list = NbtCompound::new();
    not_list.set_int("EnderItems", 3);
    let before = ender.clone();
    ender.read_player_nbt(&not_list, &items);
    assert_eq!(ender, before);
}

#[test]
fn window_layout_matches_container_player() {
    assert_eq!(v::LAYOUT.len(), PLAYER_WINDOW_SLOTS);
    for (slot, &index) in v::LAYOUT.iter().enumerate() {
        let expected = if index < 0 {
            None
        } else {
            Some(PlayerSlot::Inventory(index as usize))
        };
        let got = match player_window_slot(slot).unwrap() {
            PlayerSlot::Inventory(i) => Some(PlayerSlot::Inventory(i)),
            PlayerSlot::CraftResult | PlayerSlot::CraftMatrix(_) | PlayerSlot::Chest(_) => None,
        };
        assert_eq!(got, expected, "slot {slot}");
    }
}

#[test]
fn listener_packets_match_vanilla() {
    let (mut inv, items) = loaded();
    let recipes = mc_world::CraftingManager::vanilla();
    let ctx = mc_world::CraftingContext::default();
    let mut window = PlayerWindow::default();
    let mut packets: Vec<(&str, Vec<u8>)> = Vec::new();
    let push_slot =
        |packets: &mut Vec<(&str, Vec<u8>)>, window_id, slot, stack: Option<&ItemStack>| {
            let mut b = BytesMut::new();
            SetSlot {
                window_id,
                slot,
                stack: wire(stack, &items),
            }
            .encode(&mut b)
            .unwrap();
            packets.push(("s2f", b.to_vec()));
        };

    // onCraftGuiOpened: S30 + cursor, then detectAndSendChanges.
    let mut b = BytesMut::new();
    WindowItems {
        window_id: 0,
        stacks: window
            .contents(&inv)
            .iter()
            .map(|s| wire(s.as_ref(), &items))
            .collect(),
    }
    .encode(&mut b)
    .unwrap();
    packets.push(("s30", b.to_vec()));
    push_slot(&mut packets, -1, -1, inv.cursor.as_ref());
    for (slot, stack) in window.detect_changes(&inv) {
        push_slot(&mut packets, 0, slot, stack.as_ref());
    }
    assert_eq!(packets.len(), v::LOGIN_PACKETS);

    let mut put = |inv: &mut PlayerInventory, slot, stack| {
        assert!(window.put(inv, slot, stack, &items, &recipes, &ctx));
    };
    put(&mut inv, 36, Some(ItemStack::new(20, 16, 0)));
    put(&mut inv, 5, Some(ItemStack::new(260, 2, 0)));
    put(&mut inv, 10, None);
    put(&mut inv, 9, Some(ItemStack::new(3, 2, 1)));
    put(&mut inv, 44, Some(ItemStack::new(1, 64, 0)));
    put(&mut inv, 44, Some(ItemStack::new(1, 64, 0)));
    for _ in 0..2 {
        for (slot, stack) in window.detect_changes(&inv) {
            push_slot(&mut packets, 0, slot, stack.as_ref());
        }
    }

    assert_eq!(packets.len(), v::PACKETS.len());
    for (i, ((kind, ours), (jkind, java))) in packets.iter().zip(v::PACKETS).enumerate() {
        assert_eq!(kind, jkind, "packet {i}");
        let java = Bytes::from(unhex(java));
        let ours = Bytes::from(ours.clone());
        if *kind == "s30" {
            assert_eq!(
                WindowItems::decode(&mut mc_protocol::PacketReader::new(ours)).unwrap(),
                WindowItems::decode(&mut mc_protocol::PacketReader::new(java)).unwrap(),
                "packet {i}"
            );
        } else {
            assert_eq!(
                SetSlot::decode(&mut mc_protocol::PacketReader::new(ours)).unwrap(),
                SetSlot::decode(&mut mc_protocol::PacketReader::new(java)).unwrap(),
                "packet {i}"
            );
        }
    }
}

#[test]
fn adding_and_taking_stacks_matches_vanilla() {
    let items = ItemRegistry::vanilla();
    let mut inv = PlayerInventory::default();
    assert_eq!(v::INVENTORY_OPS.len(), v::INVENTORY_RESULTS.len());
    for (i, (&(op, a, b, c, d, creative), &(want, want_left, want_nbt))) in v::INVENTORY_OPS
        .iter()
        .zip(v::INVENTORY_RESULTS)
        .enumerate()
    {
        let (mut result, mut left) = (false, 0);
        match op {
            "add" => {
                let mut stack = ItemStack::new(a as u16, b, c);
                if d >= 0 {
                    let mut t = NbtCompound::new();
                    t.set_int("k", d);
                    stack.tag = Some(t);
                } else if d == -2 {
                    let mut t = NbtCompound::new();
                    t.set_bool("Unbreakable", true);
                    stack.tag = Some(t);
                }
                result = inv.add_item_stack(&mut stack, &items, creative);
                left = stack.size;
            }
            "set" => inv.set(a as usize, Some(ItemStack::new(b as u16, c, d))),
            "decr" => {
                let got = inv.decr_stack_size(a as usize, b);
                result = got.is_some();
                left = got.map_or(0, |s| s.size);
            }
            "fill" => {
                for slot in &mut inv.main {
                    *slot = Some(ItemStack::new(a as u16, b, 0));
                }
            }
            _ => unreachable!("unknown op {op}"),
        }
        assert_eq!((result, left), (want, want_left), "op {i} {op}");
        let mut snap = NbtCompound::new();
        snap.set_list("Inventory", inv.write_nbt());
        assert_eq!(snap, nbt(want_nbt), "inventory after op {i} {op}");
    }
}
