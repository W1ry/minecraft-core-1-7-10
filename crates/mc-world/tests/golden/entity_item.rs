//! Item entity parity: replays the scene recorded by
//! `tools/golden-java/McEntityItemGolden.java` (real `EntityItem`s ticked
//! by `World.updateEntities`) and compares every entity's state after each
//! tick, the sounds played and the final `writeToNBTOptional` output.

use mc_core::JavaRandom;
use mc_core::nbt::{NbtCompound, NbtSizeTracker, read_root};
use mc_world::block::lookup::RegistryLookup;
use mc_world::entity::item::EntityItem;
use mc_world::entity::list::EntityList;
use mc_world::entity::{Entity, WorldEntity};
use mc_world::{BlockRegistry, Chunk, ItemRegistry, ItemStack, LightQueue, Lighting};

use super::Chunks;
use super::entity_item_vectors::{FILLS, FINAL_NBT, HASHES, ORBS, PUTS, SOUNDS, SPAWNS};
use mc_world::entity::xp::EntityXpOrb;

fn fnv(h: &mut u64, v: u64, bytes: u32) {
    for i in (0..bytes).rev() {
        *h ^= (v >> (i * 8)) & 0xff;
        *h = h.wrapping_mul(0x0100_0000_01b3);
    }
}

fn state(list: &EntityList) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &id in list.ids() {
        if let Some(WorldEntity::XpOrb(o)) = list.get(id) {
            let b = &o.base;
            fnv(&mut h, id as u32 as u64, 4);
            for d in [
                b.pos[0],
                b.pos[1],
                b.pos[2],
                b.motion[0],
                b.motion[1],
                b.motion[2],
            ] {
                fnv(&mut h, d.to_bits(), 8);
            }
            let flags = u64::from(b.on_ground)
                | u64::from(b.dead) << 1
                | u64::from(b.no_clip) << 2
                | u64::from(b.collided_horizontally) << 3;
            fnv(&mut h, flags, 1);
            for v in [
                o.age,
                o.pickup_delay,
                o.value,
                o.health,
                b.fire,
                b.ticks_existed,
                o.color,
            ] {
                fnv(&mut h, v as u32 as u64, 4);
            }
            fnv(&mut h, u64::from(b.fall_distance.to_bits()), 4);
            continue;
        }
        let e = list.get_item(id).expect("loaded");
        let b = &e.base;
        fnv(&mut h, id as u32 as u64, 4);
        for d in [
            b.pos[0],
            b.pos[1],
            b.pos[2],
            b.motion[0],
            b.motion[1],
            b.motion[2],
        ] {
            fnv(&mut h, d.to_bits(), 8);
        }
        let flags = u64::from(b.on_ground)
            | u64::from(b.dead) << 1
            | u64::from(b.no_clip) << 2
            | u64::from(b.collided_horizontally) << 3;
        fnv(&mut h, flags, 1);
        for v in [
            e.age,
            e.pickup_delay,
            e.stack().size,
            e.health,
            b.fire,
            b.ticks_existed,
        ] {
            fnv(&mut h, v as u32 as u64, 4);
        }
        fnv(&mut h, u64::from(b.fall_distance.to_bits()), 4);
    }
    h
}

fn spawn(list: &mut EntityList, view: &Lighting<'_, Chunks>, items: &ItemRegistry, i: usize) {
    let (_, pos, motion, item, count, damage, tag_k, age, delay) = SPAWNS[i];
    let seed = 1000 + i as i64;
    let base = Entity::new(i as i32, JavaRandom::new(seed), (seed, -seed), 0);
    let mut e = EntityItem::empty(base);
    let [x, y, z] = pos.map(f64::from_bits);
    e.base.set_position(x, y, z);
    e.base.yaw = 10.0 * i as f32;
    e.base.motion = motion.map(f64::from_bits);
    e.age = age;
    e.pickup_delay = delay;
    let mut stack = ItemStack::new(item, count, damage);
    if tag_k >= 0 {
        let mut tag = NbtCompound::default();
        tag.set_int("k", tag_k);
        stack.tag = Some(tag);
    }
    e.set_stack(Some(stack), items);
    assert!(list.spawn(view, WorldEntity::Item(e)), "spawn {i}");
}

fn spawn_orb(list: &mut EntityList, view: &Lighting<'_, Chunks>, k: usize) {
    let (_, i, pos, motion, value, age) = ORBS[k];
    let seed = 1000 + i as i64;
    let base = Entity::new(i as i32, JavaRandom::new(seed), (seed, -seed), 0);
    let [x, y, z] = pos.map(f64::from_bits);
    let mut e = EntityXpOrb::new(base, x, y, z, value, &mut JavaRandom::new(0));
    e.base.yaw = 10.0 * (i % 36) as f32;
    e.base.motion = motion.map(f64::from_bits);
    e.age = age;
    assert!(list.spawn(view, WorldEntity::XpOrb(e)), "orb {i}");
}

#[test]
fn item_entities_match_vanilla() {
    let blocks = BlockRegistry::vanilla();
    let items = ItemRegistry::vanilla();
    let lookup = RegistryLookup(&blocks);
    let mut chunks = Chunks::default();
    for cx in -3..=8 {
        for cz in -3..=8 {
            chunks.0.insert((cx, cz), Chunk::new(cx, cz));
        }
    }
    let mut raw = |x: i32, y: i32, z: i32, id: u16, meta: u8| {
        let c = chunks.0.get_mut(&(x >> 4, z >> 4)).expect("scene chunk");
        c.set_block_raw(
            &lookup,
            true,
            (x & 15) as usize,
            y,
            (z & 15) as usize,
            id,
            meta,
        );
    };
    for &(x0, y0, z0, x1, y1, z1, id, meta) in FILLS {
        for x in x0..=x1 {
            for y in y0..=y1 {
                for z in z0..=z1 {
                    raw(x, y, z, id, meta);
                }
            }
        }
    }
    for &(x, y, z, id, meta) in PUTS {
        raw(x, y, z, id, meta);
    }

    let mut queue = LightQueue::default();
    let mut view = Lighting::new(&mut chunks, &blocks, true, &mut queue);
    let mut list = EntityList::new();
    let mut sounds = Vec::new();
    let mut next = 0;
    let mut next_orb = 0;
    for (t, &want) in HASHES.iter().enumerate() {
        while next < SPAWNS.len() && SPAWNS[next].0 as usize == t {
            spawn(&mut list, &view, &items, next);
            next += 1;
        }
        while next_orb < ORBS.len() && ORBS[next_orb].0 as usize == t {
            // The player comes with the orbs.
            view.players = vec![(5000, [20.5, 5.0, 60.5])];
            spawn_orb(&mut list, &view, next_orb);
            next_orb += 1;
        }
        list.update(&mut view, &items);
        for s in std::mem::take(&mut view.sounds) {
            sounds.push((t + 1, s));
        }
        assert_eq!(state(&list), want, "entity state after tick {}", t + 1);
    }

    assert_eq!(sounds.len(), SOUNDS.len(), "sounds: {sounds:?}");
    for ((t, s), &(wt, name, pos, volume, pitch)) in sounds.iter().zip(SOUNDS) {
        assert_eq!(*t, wt as usize);
        assert_eq!(s.name, name);
        assert_eq!([s.pos.0, s.pos.1, s.pos.2].map(f64::to_bits), pos);
        assert_eq!((s.volume.to_bits(), s.pitch.to_bits()), (volume, pitch));
    }

    let saved: Vec<(usize, NbtCompound)> = list
        .ids()
        .iter()
        .filter_map(|&id| list.get(id)?.to_nbt().map(|n| (id as usize, n)))
        .collect();
    assert_eq!(saved.len(), FINAL_NBT.len());
    for ((i, nbt), &(wi, hex)) in saved.iter().zip(FINAL_NBT) {
        assert_eq!(*i, wi);
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|k| u8::from_str_radix(&hex[k..k + 2], 16).expect("hex"))
            .collect();
        let java = read_root(&mut bytes.as_slice(), &mut NbtSizeTracker::infinite()).expect("nbt");
        assert_eq!(nbt, &java, "NBT of entity {i}");
        // Reading it back gives the same entity.
        let seed = 1000 + *i as i64;
        let base = Entity::new(*i as i32, JavaRandom::new(seed), (0, 0), 0);
        let back = if ORBS.iter().any(|o| o.1 == *i) {
            WorldEntity::XpOrb(EntityXpOrb::from_nbt(base, &java))
        } else {
            WorldEntity::Item(EntityItem::from_nbt(base, &java, &items))
        };
        assert_eq!(
            back.to_nbt().as_ref(),
            Some(&java),
            "NBT round trip of entity {i}"
        );
    }
}
