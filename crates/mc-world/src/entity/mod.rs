//! Entities: the `Entity` base state with its physics ([`physics`]), the
//! kinds ported so far ([`item::EntityItem`]) and the world's entity list
//! with the per-chunk lists vanilla queries ([`list::EntityList`]).
//!
//! Players are still modelled by the server crate; they take part here only
//! through the queries it runs on the list (item pickup).

pub mod falling;
pub mod item;
pub mod list;
pub mod physics;
pub mod xp;

use mc_core::JavaRandom;
use mc_core::data_watcher::{DataWatcher, WatchedValue};
use mc_core::math::{AxisAlignedBB, EntitySize};
use mc_core::nbt::{NbtCompound, NbtList, Tag, tag_id};

/// An entity's box for block queries (pressure plates).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EntityBox {
    /// Entity id.
    pub id: i32,
    /// `boundingBox`.
    pub bb: AxisAlignedBB,
    /// An `EntityLivingBase` (players; mobs are not ported).
    pub living: bool,
}

/// A non-player entity of a ported kind.
#[derive(Debug, Clone)]
pub enum WorldEntity {
    /// `EntityItem`.
    Item(item::EntityItem),
    /// `EntityFallingBlock`.
    FallingBlock(falling::EntityFallingBlock),
    /// `EntityXPOrb`.
    XpOrb(xp::EntityXpOrb),
}

impl WorldEntity {
    /// The `Entity` part.
    #[must_use]
    pub fn base(&self) -> &Entity {
        match self {
            Self::Item(e) => &e.base,
            Self::FallingBlock(e) => &e.base,
            Self::XpOrb(e) => &e.base,
        }
    }

    /// The `Entity` part, mutably.
    pub fn base_mut(&mut self) -> &mut Entity {
        match self {
            Self::Item(e) => &mut e.base,
            Self::FallingBlock(e) => &mut e.base,
            Self::XpOrb(e) => &mut e.base,
        }
    }

    /// `writeToNBTOptional`: `None` for a dead entity.
    #[must_use]
    pub fn to_nbt(&self) -> Option<NbtCompound> {
        match self {
            Self::Item(e) => e.to_nbt(),
            Self::FallingBlock(e) => e.to_nbt(),
            Self::XpOrb(e) => e.to_nbt(),
        }
    }
}

/// `DamageSource`s the ported entities take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DamageSource {
    /// `inFire` (standing in fire or lava).
    InFire,
    /// `onFire` (burning).
    OnFire,
    /// `lava`.
    Lava,
    /// `cactus`.
    Cactus,
}

/// `Entity`'s fields that the ported entities use.
#[derive(Debug, Clone)]
pub struct Entity {
    /// `entityId`.
    pub id: i32,
    /// `posX`, `posY`, `posZ`.
    pub pos: [f64; 3],
    /// `prevPosX` ...
    pub prev_pos: [f64; 3],
    /// `lastTickPosX` ...
    pub last_tick_pos: [f64; 3],
    /// `motionX` ...
    pub motion: [f64; 3],
    /// `rotationYaw`.
    pub yaw: f32,
    /// `rotationPitch`.
    pub pitch: f32,
    /// `prevRotationYaw`.
    pub prev_yaw: f32,
    /// `prevRotationPitch`.
    pub prev_pitch: f32,
    /// `boundingBox`.
    pub bb: AxisAlignedBB,
    /// `width`.
    pub width: f32,
    /// `height`.
    pub height: f32,
    /// `yOffset`.
    pub y_offset: f32,
    /// `ySize` (`yOffset2`).
    pub y_offset2: f32,
    /// `stepHeight`.
    pub step_height: f32,
    /// `myEntitySize`.
    pub size: EntitySize,
    /// `onGround`.
    pub on_ground: bool,
    /// `isCollidedHorizontally`.
    pub collided_horizontally: bool,
    /// `isCollidedVertically`.
    pub collided_vertically: bool,
    /// `isCollided`.
    pub collided: bool,
    /// `velocityChanged` (`setBeenAttacked`): the tracker sends `S12`.
    pub velocity_changed: bool,
    /// `noClip`.
    pub no_clip: bool,
    /// `isInWeb`.
    pub in_web: bool,
    /// `inWater`.
    pub in_water: bool,
    /// `isImmuneToFire`.
    pub immune_to_fire: bool,
    /// `fallDistance`.
    pub fall_distance: f32,
    /// `fire` (ticks left burning; negative: fire resistance).
    pub fire: i32,
    /// `fireResistance`.
    pub fire_resistance: i32,
    /// `ticksExisted`.
    pub ticks_existed: i32,
    /// `firstUpdate`.
    pub first_update: bool,
    /// `isDead`.
    pub dead: bool,
    /// `invulnerable`.
    pub invulnerable: bool,
    /// `dimension`.
    pub dimension: i32,
    /// `portalCounter`.
    pub portal_counter: i32,
    /// `timeUntilPortal`.
    pub time_until_portal: i32,
    /// `entityUniqueID` (most, least significant bits).
    pub uuid: (i64, i64),
    /// The entity's own `rand`.
    pub rand: JavaRandom,
    /// `dataWatcher` (0: flags, 1: air, then the subclass's objects).
    pub watcher: DataWatcher,
    /// `addedToChunk`.
    pub added_to_chunk: bool,
    /// `chunkCoordX`, `chunkCoordY` (the list index), `chunkCoordZ`.
    pub chunk_coord: (i32, i32, i32),
}

impl Entity {
    /// `new Entity(world)`: width 0.6, height 1.8, at the origin, with the
    /// flags (0) and air (1) objects watched.
    #[must_use]
    pub fn new(id: i32, rand: JavaRandom, uuid: (i64, i64), dimension: i32) -> Self {
        let mut watcher = DataWatcher::new();
        watcher
            .add(0, WatchedValue::Byte(0))
            .expect("a new watcher is empty");
        watcher
            .add(1, WatchedValue::Short(300))
            .expect("a new watcher has no object 1");
        let mut e = Self {
            id,
            pos: [0.0; 3],
            prev_pos: [0.0; 3],
            last_tick_pos: [0.0; 3],
            motion: [0.0; 3],
            yaw: 0.0,
            pitch: 0.0,
            prev_yaw: 0.0,
            prev_pitch: 0.0,
            bb: AxisAlignedBB::new(0.0, 0.0, 0.0, 0.0, 0.0, 0.0),
            width: 0.6,
            height: 1.8,
            y_offset: 0.0,
            y_offset2: 0.0,
            step_height: 0.0,
            size: EntitySize::Size2,
            on_ground: false,
            collided_horizontally: false,
            collided_vertically: false,
            collided: false,
            velocity_changed: false,
            no_clip: false,
            in_web: false,
            in_water: false,
            immune_to_fire: false,
            fall_distance: 0.0,
            fire: 0,
            fire_resistance: 1,
            ticks_existed: 0,
            first_update: true,
            dead: false,
            invulnerable: false,
            dimension,
            portal_counter: 0,
            time_until_portal: 0,
            uuid,
            rand,
            watcher,
            added_to_chunk: false,
            chunk_coord: (0, 0, 0),
        };
        e.set_position(0.0, 0.0, 0.0);
        e
    }

    /// `setSize(width, height)` (the entity has not been updated yet, so
    /// a wider box is not pushed out of walls).
    pub fn set_size(&mut self, width: f32, height: f32) {
        if width != self.width || height != self.height {
            self.width = width;
            self.height = height;
            self.bb.max_x = self.bb.min_x + f64::from(self.width);
            self.bb.max_z = self.bb.min_z + f64::from(self.width);
            self.bb.max_y = self.bb.min_y + f64::from(self.height);
        }
        self.size = EntitySize::from_width(width);
    }

    /// `setPosition(x, y, z)`: the position and the box around it.
    pub fn set_position(&mut self, x: f64, y: f64, z: f64) {
        self.pos = [x, y, z];
        let half = f64::from(self.width / 2.0);
        let min_y = y - f64::from(self.y_offset) + f64::from(self.y_offset2);
        self.bb = AxisAlignedBB::new(
            x - half,
            min_y,
            z - half,
            x + half,
            min_y + f64::from(self.height),
            z + half,
        );
    }

    /// `setRotation(yaw, pitch)`.
    pub fn set_rotation(&mut self, yaw: f32, pitch: f32) {
        self.yaw = yaw % 360.0;
        self.pitch = pitch % 360.0;
    }

    /// `setDead()`.
    pub fn set_dead(&mut self) {
        self.dead = true;
    }

    /// `isEntityAlive()`.
    #[must_use]
    pub fn is_alive(&self) -> bool {
        !self.dead
    }

    /// `isBurning()` (server side: `fire > 0`).
    #[must_use]
    pub fn is_burning(&self) -> bool {
        self.fire > 0
    }

    /// `setFire(seconds)` (`EnchantmentProtection` only shortens it for
    /// living entities wearing armour).
    pub fn set_fire(&mut self, seconds: i32) {
        let ticks = seconds * 20;
        if self.fire < ticks {
            self.fire = ticks;
        }
    }

    /// `setInWeb()`.
    pub fn set_in_web(&mut self) {
        self.in_web = true;
        self.fall_distance = 0.0;
    }

    /// `setFlag(flag, set)` on watched object 0.
    pub fn set_flag(&mut self, flag: u8, set: bool) {
        let old = match self.watcher.get(0) {
            Some(WatchedValue::Byte(b)) => *b,
            _ => 0,
        };
        let bit = 1i8 << flag;
        let new = if set { old | bit } else { old & !bit };
        self.watcher.update(0, WatchedValue::Byte(new));
    }

    /// `getAir()`.
    #[must_use]
    pub fn air(&self) -> i16 {
        match self.watcher.get(1) {
            Some(WatchedValue::Short(a)) => *a,
            _ => 0,
        }
    }

    /// `Entity.writeToNBT` (before the subclass's fields).
    pub fn write_nbt(&self, nbt: &mut NbtCompound) {
        nbt.set_list(
            "Pos",
            double_list(&[
                self.pos[0],
                self.pos[1] + f64::from(self.y_offset2),
                self.pos[2],
            ]),
        );
        nbt.set_list("Motion", double_list(&self.motion));
        let mut rotation = NbtList::default();
        rotation.push(Tag::Float(self.yaw));
        rotation.push(Tag::Float(self.pitch));
        nbt.set_list("Rotation", rotation);
        nbt.set_float("FallDistance", self.fall_distance);
        nbt.set_short("Fire", self.fire as i16);
        nbt.set_short("Air", self.air());
        nbt.set_bool("OnGround", self.on_ground);
        nbt.set_int("Dimension", self.dimension);
        nbt.set_bool("Invulnerable", self.invulnerable);
        nbt.set_int("PortalCooldown", self.time_until_portal);
        nbt.set_long("UUIDMost", self.uuid.0);
        nbt.set_long("UUIDLeast", self.uuid.1);
    }

    /// `Entity.readFromNBT` up to `readEntityFromNBT` (the subclass reads
    /// its own fields, then calls [`Self::finish_read_nbt`]).
    pub fn read_nbt(&mut self, nbt: &NbtCompound) {
        let pos = nbt.get_list("Pos", tag_id::DOUBLE);
        let motion = nbt.get_list("Motion", tag_id::DOUBLE);
        let rotation = nbt.get_list("Rotation", tag_id::FLOAT);
        for (i, m) in self.motion.iter_mut().enumerate() {
            *m = motion.get_double_at(i);
            if m.abs() > 10.0 {
                *m = 0.0;
            }
        }
        for i in 0..3 {
            let v = pos.get_double_at(i);
            self.pos[i] = v;
            self.prev_pos[i] = v;
            self.last_tick_pos[i] = v;
        }
        self.yaw = rotation.get_float_at(0);
        self.prev_yaw = self.yaw;
        self.pitch = rotation.get_float_at(1);
        self.prev_pitch = self.pitch;
        self.fall_distance = nbt.get_float("FallDistance");
        self.fire = i32::from(nbt.get_short("Fire"));
        self.watcher
            .update(1, WatchedValue::Short(nbt.get_short("Air")));
        self.on_ground = nbt.get_bool("OnGround");
        self.dimension = nbt.get_int("Dimension");
        self.invulnerable = nbt.get_bool("Invulnerable");
        self.time_until_portal = nbt.get_int("PortalCooldown");
        if nbt.has_key_of_type("UUIDMost", tag_id::LONG)
            && nbt.has_key_of_type("UUIDLeast", tag_id::LONG)
        {
            self.uuid = (nbt.get_long("UUIDMost"), nbt.get_long("UUIDLeast"));
        }
        let [x, y, z] = self.pos;
        self.set_position(x, y, z);
        self.set_rotation(self.yaw, self.pitch);
    }

    /// The end of `readFromNBT`: `shouldSetPosAfterLoading`.
    pub fn finish_read_nbt(&mut self) {
        let [x, y, z] = self.pos;
        self.set_position(x, y, z);
    }
}

fn double_list(values: &[f64]) -> NbtList {
    let mut list = NbtList::default();
    for &v in values {
        list.push(Tag::Double(v));
    }
    list
}
