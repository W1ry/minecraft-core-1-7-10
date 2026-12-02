//! `Entity` physics on the world view: `moveEntity` (sweeping the box
//! through the block collision boxes y, x, z, with the sneak edge guard
//! and step-up), `doBlockCollisions`, `pushOutOfBlocks`, liquid currents
//! (`World.handleMaterialAcceleration` / `BlockLiquid.getFlowVector`), lava
//! and fire checks.
//!
//! Not here yet:
//! - entity boxes in `getCollidingBoundingBoxes` (boats and minecarts, the
//!   only entities with one, are not ported);
//! - the walking branch of `moveEntity` (step sounds, `onEntityWalking`)
//!   that runs for entities whose `canTriggerWalking` is true: no such
//!   entity is ported;
//! - pressure plates, tripwires and portals ignore entities (redstone and
//!   dimensions are not ported);
//! - `isWet` sees no rain: the server does not simulate weather.

use mc_core::math::{AxisAlignedBB, Vec3, floor_double};

use super::{DamageSource, Entity};
use crate::light::{ChunkMap, Lighting};

/// The entity's `attackEntityFrom` (its subclass decides what damage does).
pub type Damage<'a> = &'a mut dyn FnMut(&mut Entity, DamageSource, f32);

/// `BlockLiquid.getLiquidHeightPercent(metadata)`.
#[must_use]
pub fn liquid_height_percent(metadata: i32) -> f32 {
    let m = if metadata >= 8 { 0 } else { metadata };
    (m + 1) as f32 / 9.0
}

/// The integer block ranges `floor(min) .. floor(max + 1)` of a box.
fn block_range(bb: &AxisAlignedBB) -> [i32; 6] {
    [
        floor_double(bb.min_x),
        floor_double(bb.max_x + 1.0),
        floor_double(bb.min_y),
        floor_double(bb.max_y + 1.0),
        floor_double(bb.min_z),
        floor_double(bb.max_z + 1.0),
    ]
}

impl<M: ChunkMap + ?Sized> Lighting<'_, M> {
    fn material_name(&self, x: i32, y: i32, z: i32) -> &'static str {
        let id = self.block_id(x, y, z);
        self.blocks.def(id).map_or("air", |d| d.material.name)
    }

    /// `getCollidingBoundingBoxes(entity, bb)` for the ported entities.
    #[must_use]
    pub fn entity_collisions(&self, bb: &AxisAlignedBB) -> Vec<AxisAlignedBB> {
        self.block_collisions(bb, false)
    }

    /// `Entity.moveEntity(x, y, z)` for an entity that does not trigger
    /// walking (`sneaking_player`: `onGround && isSneaking() && this
    /// instanceof EntityPlayer`).
    #[allow(clippy::too_many_lines, clippy::float_cmp)]
    pub fn move_entity(
        &mut self,
        e: &mut Entity,
        mut x: f64,
        mut y: f64,
        mut z: f64,
        sneaking_player: bool,
        damage: Damage<'_>,
    ) {
        if e.no_clip {
            e.bb.offset(x, y, z);
            e.pos = [
                (e.bb.min_x + e.bb.max_x) / 2.0,
                e.bb.min_y + f64::from(e.y_offset) - f64::from(e.y_offset2),
                (e.bb.min_z + e.bb.max_z) / 2.0,
            ];
            return;
        }
        e.y_offset2 *= 0.4;
        if e.in_web {
            e.in_web = false;
            x *= 0.25;
            y *= 0.050_000_000_745_058_06;
            z *= 0.25;
            e.motion = [0.0; 3];
        }
        let (mut want_x, want_y, mut want_z) = (x, y, z);
        let start = e.bb;
        let sneak = e.on_ground && sneaking_player;
        if sneak {
            let step = 0.05;
            let shrink = |v: f64| {
                if v < step && v >= -step {
                    0.0
                } else if v > 0.0 {
                    v - step
                } else {
                    v + step
                }
            };
            while x != 0.0
                && self
                    .entity_collisions(&e.bb.get_offset_bounding_box(x, -1.0, 0.0))
                    .is_empty()
            {
                x = shrink(x);
                want_x = x;
            }
            while z != 0.0
                && self
                    .entity_collisions(&e.bb.get_offset_bounding_box(0.0, -1.0, z))
                    .is_empty()
            {
                z = shrink(z);
                want_z = z;
            }
            while x != 0.0
                && z != 0.0
                && self
                    .entity_collisions(&e.bb.get_offset_bounding_box(x, -1.0, z))
                    .is_empty()
            {
                x = shrink(x);
                z = shrink(z);
                want_x = x;
                want_z = z;
            }
        }
        // field_70135_K is true for every entity, so its branches that zero
        // the whole move are never taken.
        let mut boxes = self.entity_collisions(&e.bb.add_coord(x, y, z));
        for b in &boxes {
            y = b.calculate_y_offset(&e.bb, y);
        }
        e.bb.offset(0.0, y, 0.0);
        let grounded = e.on_ground || (want_y != y && want_y < 0.0);
        for b in &boxes {
            x = b.calculate_x_offset(&e.bb, x);
        }
        e.bb.offset(x, 0.0, 0.0);
        for b in &boxes {
            z = b.calculate_z_offset(&e.bb, z);
        }
        e.bb.offset(0.0, 0.0, z);

        if e.step_height > 0.0
            && grounded
            && (sneak || e.y_offset2 < 0.05)
            && (want_x != x || want_z != z)
        {
            let (flat_x, flat_y, flat_z) = (x, y, z);
            x = want_x;
            y = f64::from(e.step_height);
            z = want_z;
            let flat_bb = e.bb;
            e.bb = start;
            boxes = self.entity_collisions(&e.bb.add_coord(want_x, y, want_z));
            for b in &boxes {
                y = b.calculate_y_offset(&e.bb, y);
            }
            e.bb.offset(0.0, y, 0.0);
            for b in &boxes {
                x = b.calculate_x_offset(&e.bb, x);
            }
            e.bb.offset(x, 0.0, 0.0);
            for b in &boxes {
                z = b.calculate_z_offset(&e.bb, z);
            }
            e.bb.offset(0.0, 0.0, z);
            y = -f64::from(e.step_height);
            for b in &boxes {
                y = b.calculate_y_offset(&e.bb, y);
            }
            e.bb.offset(0.0, y, 0.0);
            if flat_x * flat_x + flat_z * flat_z >= x * x + z * z {
                x = flat_x;
                y = flat_y;
                z = flat_z;
                e.bb = flat_bb;
            }
        }

        e.pos = [
            (e.bb.min_x + e.bb.max_x) / 2.0,
            e.bb.min_y + f64::from(e.y_offset) - f64::from(e.y_offset2),
            (e.bb.min_z + e.bb.max_z) / 2.0,
        ];
        e.collided_horizontally = want_x != x || want_z != z;
        e.collided_vertically = want_y != y;
        e.on_ground = want_y != y && want_y < 0.0;
        e.collided = e.collided_horizontally || e.collided_vertically;
        // updateFallState; Entity.fall only passes it to a rider.
        if e.on_ground {
            if e.fall_distance > 0.0 {
                e.fall_distance = 0.0;
            }
        } else if y < 0.0 {
            e.fall_distance = (f64::from(e.fall_distance) - y) as f32;
        }
        if want_x != x {
            e.motion[0] = 0.0;
        }
        if want_y != y {
            e.motion[1] = 0.0;
        }
        if want_z != z {
            e.motion[2] = 0.0;
        }

        self.do_block_collisions(e, damage);

        let wet = e.in_water;
        if self.fire_in_bb(&e.bb.contract(0.001, 0.001, 0.001)) {
            // dealFireDamage(1).
            if !e.immune_to_fire {
                damage(e, DamageSource::InFire, 1.0);
            }
            if !wet {
                e.fire += 1;
                if e.fire == 0 {
                    e.set_fire(8);
                }
            }
        } else if e.fire <= 0 {
            e.fire = -e.fire_resistance;
        }
        if wet && e.fire > 0 {
            let pitch = 1.6 + (e.rand.next_float() - e.rand.next_float()) * 0.4;
            self.play_sound_at_entity(e, "random.fizz", 0.7, pitch);
            e.fire = -e.fire_resistance;
        }
    }

    /// `World.playSoundAtEntity(entity, name, volume, pitch)`.
    pub fn play_sound_at_entity(
        &mut self,
        e: &Entity,
        name: &'static str,
        volume: f32,
        pitch: f32,
    ) {
        self.sounds.push(crate::edit::WorldSound {
            name,
            pos: (e.pos[0], e.pos[1] - f64::from(e.y_offset), e.pos[2]),
            volume,
            pitch,
        });
    }

    /// `Entity.doBlockCollisions`: `onEntityCollidedWithBlock` of every
    /// block the box touches.
    pub fn do_block_collisions(&mut self, e: &mut Entity, damage: Damage<'_>) {
        if let Some(b) = self.entity_boxes.iter_mut().find(|b| b.id == e.id) {
            b.bb = e.bb;
        }
        let x0 = floor_double(e.bb.min_x + 0.001);
        let y0 = floor_double(e.bb.min_y + 0.001);
        let z0 = floor_double(e.bb.min_z + 0.001);
        let x1 = floor_double(e.bb.max_x - 0.001);
        let y1 = floor_double(e.bb.max_y - 0.001);
        let z1 = floor_double(e.bb.max_z - 0.001);
        if !self.check_chunks_exist(x0, y0, z0, x1, y1, z1) {
            return;
        }
        for x in x0..=x1 {
            for y in y0..=y1 {
                for z in z0..=z1 {
                    let id = self.block_id(x, y, z);
                    let class = self.blocks.def(id).map_or("BlockAir", |d| d.info.class);
                    match class {
                        "BlockWeb" => e.set_in_web(),
                        "BlockSoulSand" => {
                            e.motion[0] *= 0.4;
                            e.motion[2] *= 0.4;
                        }
                        "BlockCactus" => damage(e, DamageSource::Cactus, 1.0),
                        "BlockCauldron" => self.cauldron_collision(e, x, y, z),
                        _ => {
                            if let Some(b) = self.blocks.behavior(id).cloned()
                                && b.ports("onEntityCollidedWithBlock")
                            {
                                b.on_entity_collided(self, x, y, z);
                            }
                        }
                    }
                }
            }
        }
    }

    /// `BlockCauldron.onEntityCollidedWithBlock`: a burning entity low
    /// enough in a filled cauldron is put out and takes one level of water.
    /// The level change tells adjacent comparators (`updateNeighborsAbout
    /// BlockChange`); comparators are not ported, so next to one the
    /// cauldron leaves the entity burning.
    fn cauldron_collision(&mut self, e: &mut Entity, x: i32, y: i32, z: i32) {
        let level = i32::from(self.block_metadata(x, y, z));
        let surface = y as f32 + (6.0 + (3 * level) as f32) / 16.0;
        if !(e.is_burning() && level > 0 && e.bb.min_y <= f64::from(surface)) {
            return;
        }
        if self.comparator_watches(x, y, z) {
            return;
        }
        e.fire = 0;
        self.set_metadata_with_notify(x, y, z, (level - 1).clamp(0, 3), 2);
    }

    /// Whether `updateNeighborsAboutBlockChange(x, y, z)` reaches a
    /// comparator (beside the block, or behind a normal cube beside it).
    fn comparator_watches(&self, x: i32, y: i32, z: i32) -> bool {
        let is_comparator = |id: u16| {
            self.blocks.id_from_name("unpowered_comparator") == Some(id)
                || self.blocks.id_from_name("powered_comparator") == Some(id)
        };
        [(0, 1), (-1, 0), (0, -1), (1, 0)].iter().any(|&(dx, dz)| {
            let id = self.block_id(x + dx, y, z + dz);
            if is_comparator(id) {
                true
            } else if self.blocks.fast(id).is_normal_cube {
                is_comparator(self.block_id(x + 2 * dx, y, z + 2 * dz))
            } else {
                false
            }
        })
    }

    /// `World.func_147470_e(bb)`: fire or lava inside the box (in loaded
    /// chunks).
    #[must_use]
    pub fn fire_in_bb(&self, bb: &AxisAlignedBB) -> bool {
        let [x0, x1, y0, y1, z0, z1] = block_range(bb);
        if !self.check_chunks_exist(x0, y0, z0, x1, y1, z1) {
            return false;
        }
        let names = ["fire", "flowing_lava", "lava"].map(|n| self.blocks.id_from_name(n));
        for x in x0..x1 {
            for y in y0..y1 {
                for z in z0..z1 {
                    let id = Some(self.block_id(x, y, z));
                    if names.contains(&id) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// `World.isMaterialInBB(bb, material)`.
    #[must_use]
    pub fn is_material_in_bb(&self, bb: &AxisAlignedBB, material: &str) -> bool {
        let [x0, x1, y0, y1, z0, z1] = block_range(bb);
        for x in x0..x1 {
            for y in y0..y1 {
                for z in z0..z1 {
                    if self.material_name(x, y, z) == material {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// `World.handleMaterialAcceleration(bb, material, entity)`: whether
    /// the box reaches into the liquid, pushing the entity along its
    /// current.
    pub fn handle_material_acceleration(
        &self,
        bb: &AxisAlignedBB,
        material: &str,
        e: &mut Entity,
    ) -> bool {
        let [x0, x1, y0, y1, z0, z1] = block_range(bb);
        if !self.check_chunks_exist(x0, y0, z0, x1, y1, z1) {
            return false;
        }
        let mut found = false;
        let mut push = Vec3::new(0.0, 0.0, 0.0);
        for x in x0..x1 {
            for y in y0..y1 {
                for z in z0..z1 {
                    if self.material_name(x, y, z) != material {
                        continue;
                    }
                    let meta = i32::from(self.block_metadata(x, y, z));
                    let surface = f64::from((y + 1) as f32 - liquid_height_percent(meta));
                    if f64::from(y1) >= surface {
                        found = true;
                        let id = self.block_id(x, y, z);
                        let class = self.blocks.def(id).map_or("", |d| d.info.class);
                        // modifyEntityVelocity: only BlockLiquid has one.
                        if matches!(class, "BlockDynamicLiquid" | "BlockStaticLiquid") {
                            let f = self.flow_vector(x, y, z);
                            push = Vec3::new(push.x + f.x, push.y + f.y, push.z + f.z);
                        }
                    }
                }
            }
        }
        // isPushedByWater is true for every ported entity.
        if push.length_vector() > 0.0 {
            let n = push.normalize();
            let k = 0.014;
            e.motion[0] += n.x * k;
            e.motion[1] += n.y * k;
            e.motion[2] += n.z * k;
        }
        found
    }

    /// `handleMaterialAcceleration`'s answer alone, for an entity the
    /// current does not push here (a player: the client moves it).
    #[must_use]
    pub fn reaches_material(&self, bb: &AxisAlignedBB, material: &str) -> bool {
        let [x0, x1, y0, y1, z0, z1] = block_range(bb);
        if !self.check_chunks_exist(x0, y0, z0, x1, y1, z1) {
            return false;
        }
        for x in x0..x1 {
            for y in y0..y1 {
                for z in z0..z1 {
                    if self.material_name(x, y, z) != material {
                        continue;
                    }
                    let meta = i32::from(self.block_metadata(x, y, z));
                    let surface = f64::from((y + 1) as f32 - liquid_height_percent(meta));
                    if f64::from(y1) >= surface {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// `BlockLiquid.getFlowVector(world, x, y, z)` of the liquid there.
    #[must_use]
    pub fn flow_vector(&self, x: i32, y: i32, z: i32) -> Vec3 {
        let material = self.material_name(x, y, z);
        let decay = |x: i32, y: i32, z: i32| -> i32 {
            if self.material_name(x, y, z) == material {
                let m = i32::from(self.block_metadata(x, y, z));
                if m >= 8 { 0 } else { m }
            } else {
                -1
            }
        };
        let own = decay(x, y, z);
        let mut v = Vec3::new(0.0, 0.0, 0.0);
        for (nx, nz) in [(x - 1, z), (x, z - 1), (x + 1, z), (x, z + 1)] {
            let d = decay(nx, y, nz);
            let k = if d < 0 {
                let id = self.block_id(nx, y, nz);
                if self.blocks.fast(id).blocks_movement {
                    continue;
                }
                let below = decay(nx, y - 1, nz);
                if below < 0 {
                    continue;
                }
                below - (own - 8)
            } else {
                d - own
            };
            v = v.add_vector(f64::from((nx - x) * k), 0.0, f64::from((nz - z) * k));
        }
        if self.block_metadata(x, y, z) >= 8 {
            // BlockLiquid.isBlockSolid: another material is solid unless it
            // is ice (the up side never comes up here).
            let solid = |x: i32, y: i32, z: i32| {
                let m = self.material_name(x, y, z);
                m != material && m != "ice" && self.blocks.fast(self.block_id(x, y, z)).is_solid
            };
            let walled = solid(x, y, z - 1)
                || solid(x, y, z + 1)
                || solid(x - 1, y, z)
                || solid(x + 1, y, z)
                || solid(x, y + 1, z - 1)
                || solid(x, y + 1, z + 1)
                || solid(x - 1, y + 1, z)
                || solid(x + 1, y + 1, z);
            if walled {
                v = v.normalize().add_vector(0.0, -6.0, 0.0);
            }
        }
        v.normalize()
    }

    /// `Entity.pushOutOfBlocks(x, y, z)`: an entity stuck in a block gets
    /// a small push towards the nearest open side; returns whether it was
    /// stuck.
    pub fn push_out_of_blocks(&self, e: &mut Entity, x: f64, y: f64, z: f64) -> bool {
        let (bx, by, bz) = (floor_double(x), floor_double(y), floor_double(z));
        let (fx, fy, fz) = (x - f64::from(bx), y - f64::from(by), z - f64::from(bz));
        if self.block_collisions(&e.bb, false).is_empty() && !self.is_block_full_cube(bx, by, bz) {
            return false;
        }
        let open_west = !self.is_block_full_cube(bx - 1, by, bz);
        let open_east = !self.is_block_full_cube(bx + 1, by, bz);
        // The side below is looked at but never chosen.
        let _open_down = !self.is_block_full_cube(bx, by - 1, bz);
        let open_up = !self.is_block_full_cube(bx, by + 1, bz);
        let open_north = !self.is_block_full_cube(bx, by, bz - 1);
        let open_south = !self.is_block_full_cube(bx, by, bz + 1);
        let mut side = 3;
        let mut best = 9999.0;
        if open_west && fx < best {
            best = fx;
            side = 0;
        }
        if open_east && 1.0 - fx < best {
            best = 1.0 - fx;
            side = 1;
        }
        if open_up && 1.0 - fy < best {
            best = 1.0 - fy;
            side = 3;
        }
        if open_north && fz < best {
            best = fz;
            side = 4;
        }
        if open_south && 1.0 - fz < best {
            side = 5;
        }
        let speed = f64::from(e.rand.next_float() * 0.2 + 0.1);
        match side {
            0 => e.motion[0] = -speed,
            1 => e.motion[0] = speed,
            3 => e.motion[1] = speed,
            4 => e.motion[2] = -speed,
            5 => e.motion[2] = speed,
            _ => {}
        }
        true
    }

    /// `Entity.handleLavaMovement()`.
    #[must_use]
    pub fn handle_lava_movement(&self, e: &Entity) -> bool {
        let bb = e.bb.expand(
            -0.100_000_001_490_116_12,
            -0.400_000_005_960_464_5,
            -0.100_000_001_490_116_12,
        );
        self.is_material_in_bb(&bb, "lava")
    }
}
