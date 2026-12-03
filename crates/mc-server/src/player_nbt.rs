//! `EntityPlayerMP.readFromNBT` / `writeToNBT` for the state Phase A models.
//!
//! Loading reads position, rotation, health, food, experience, game mode,
//! flight and the inventory. Saving starts from the previously loaded compound so that
//! everything this server does not simulate yet (attributes,
//! potion effects, bed spawn, riding) survives a round trip
//! unchanged, overwrites the keys it owns, and fills any missing vanilla
//! key with the value a new `EntityPlayerMP` would write.

use mc_core::nbt::{NbtCompound, NbtList, Tag, tag_id};
use mc_protocol::types::GameType;
use mc_world::ItemRegistry;

use crate::player::Player;

/// What `readFromNBT` restored.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoadedState {
    /// Saved feet position (only when finite).
    pub pos: Option<(f64, f64, f64)>,
    /// Saved rotation.
    pub rotation: (f32, f32),
}

fn list_of(tags: impl IntoIterator<Item = Tag>) -> NbtList {
    let mut list = NbtList::default();
    for t in tags {
        list.push(t);
    }
    list
}

impl Player {
    /// `readPlayerDataFromFile` + `readEntityFromNBT` (Phase A subset).
    ///
    /// `default_game_type` is the world's game mode, used when the file has
    /// none or `NOT_SET` (`ItemInWorldManager.initializeGameType`).
    pub fn load_nbt(
        &mut self,
        nbt: &NbtCompound,
        default_game_type: GameType,
        items: &ItemRegistry,
    ) -> LoadedState {
        let pos_list = nbt.get_list("Pos", tag_id::DOUBLE);
        let pos = (pos_list.len() == 3)
            .then(|| {
                (
                    pos_list.get_double_at(0),
                    pos_list.get_double_at(1),
                    pos_list.get_double_at(2),
                )
            })
            .filter(|p| p.0.is_finite() && p.1.is_finite() && p.2.is_finite());
        // Only the overworld exists in Phase A: a player saved in the Nether
        // or the End starts at the overworld spawn instead of at those
        // coordinates.
        let pos = pos.filter(|_| nbt.get_int("Dimension") == 0);
        let rot = nbt.get_list("Rotation", tag_id::FLOAT);
        let rotation = (rot.get_float_at(0), rot.get_float_at(1));
        let rotation = if rotation.0.is_finite() && rotation.1.is_finite() {
            rotation
        } else {
            (0.0, 0.0)
        };
        self.on_ground = nbt.get_bool("OnGround");

        // EntityLivingBase: HealF, else the legacy short Health (setHealth
        // clamps it).
        let l = &mut self.living;
        let health = if nbt.has_key_of_type("HealF", tag_id::ANY_NUMERIC) {
            nbt.get_float("HealF")
        } else if nbt.tag_id("Health") == tag_id::FLOAT {
            nbt.get_float("Health")
        } else if nbt.tag_id("Health") == tag_id::SHORT {
            f32::from(nbt.get_short("Health"))
        } else {
            l.health
        };
        l.set_health(health);
        l.absorption = nbt.get_float("AbsorptionAmount").max(0.0);
        l.hurt_time = i32::from(nbt.get_short("HurtTime"));
        l.death_time = i32::from(nbt.get_short("DeathTime"));
        // FoodStats.readNBT.
        if nbt.has_key_of_type("foodLevel", tag_id::ANY_NUMERIC) {
            l.food.level = nbt.get_int("foodLevel");
            l.food.timer = nbt.get_int("foodTickTimer");
            l.food.saturation = nbt.get_float("foodSaturationLevel");
            l.food.exhaustion = nbt.get_float("foodExhaustionLevel");
        }
        self.fall_distance = nbt.get_float("FallDistance");
        self.fire = i32::from(nbt.get_short("Fire"));
        if nbt.has_key_of_type("Air", tag_id::ANY_NUMERIC) {
            self.air = i32::from(nbt.get_short("Air"));
        }
        self.experience_bar = nbt.get_float("XpP");
        self.experience_level = nbt.get_int("XpLevel");
        self.experience_total = nbt.get_int("XpTotal");

        // EntityPlayerMP: playerGameType (absent or NOT_SET -> world default).
        self.game_type = if nbt.has_key_of_type("playerGameType", tag_id::ANY_NUMERIC) {
            match GameType::from_id(nbt.get_int("playerGameType")) {
                GameType::NotSet => default_game_type,
                g => g,
            }
        } else {
            default_game_type
        };
        if let Ok(abilities) = nbt.get_compound("abilities") {
            self.flying = abilities.get_bool("flying");
        }
        // The watched values: health, absorption, score, fire, air.
        self.entity.set_absorption(self.living.absorption);
        self.entity.set_health(self.living.health);
        self.entity.set_score(nbt.get_int("Score"));
        self.entity.set_burning(self.fire > 0);
        self.entity.set_air(self.air as i16);
        // EntityPlayer: Inventory + SelectedItemSlot.
        self.inventory.read_player_nbt(nbt, items);
        self.ender_inventory.read_player_nbt(nbt, items);
        self.saved = Some(nbt.clone());
        if let Some(p) = pos {
            self.pos = p;
        }
        self.rotation = rotation;
        LoadedState { pos, rotation }
    }

    /// `writeToNBT` for `playerdata/<uuid>.dat`.
    #[must_use]
    pub fn to_nbt(&self) -> NbtCompound {
        let mut c = self.saved.clone().unwrap_or_default();
        let mut default = |key: &str, tag: Tag| {
            if !c.contains_key(key) {
                c.insert(key, tag);
            }
        };
        // Entity
        default("Fire", Tag::Short(0));
        default("Air", Tag::Short(300));
        default("Invulnerable", Tag::Byte(0));
        default("PortalCooldown", Tag::Int(0));
        // EntityLivingBase
        default("AttackTime", Tag::Short(0));
        // EntityPlayer
        default("Inventory", Tag::List(NbtList::default()));
        default("SelectedItemSlot", Tag::Int(0));
        default("Sleeping", Tag::Byte(0));
        default("SleepTimer", Tag::Short(0));
        default("Score", Tag::Int(0));

        c.insert(
            "Pos",
            Tag::List(list_of(
                [self.pos.0, self.pos.1, self.pos.2].map(Tag::Double),
            )),
        );
        if !c.contains_key("Motion") {
            c.insert(
                "Motion",
                Tag::List(list_of([0.0, 0.0, 0.0].map(Tag::Double))),
            );
        }
        c.insert(
            "Rotation",
            Tag::List(list_of([self.rotation.0, self.rotation.1].map(Tag::Float))),
        );
        c.set_bool("OnGround", self.on_ground);
        // Only the overworld exists in Phase A.
        c.set_int("Dimension", 0);
        if let Some(id) = self.profile.id {
            let (most, least) = id.as_u64_pair();
            c.set_long("UUIDMost", most as i64);
            c.set_long("UUIDLeast", least as i64);
        }
        let l = &self.living;
        c.set_float("FallDistance", self.fall_distance);
        c.set_short("Fire", self.fire as i16);
        c.set_short("Air", self.air as i16);
        c.set_float("HealF", l.health);
        c.set_short("Health", l.health.ceil() as i16);
        c.set_short("HurtTime", l.hurt_time as i16);
        c.set_short("DeathTime", l.death_time as i16);
        c.set_float("AbsorptionAmount", l.absorption);
        c.set_float("XpP", self.experience_bar);
        c.set_int("XpLevel", self.experience_level);
        c.set_int("XpTotal", self.experience_total);
        c.set_int("Score", self.entity.score());
        self.inventory.write_player_nbt(&mut c);
        c.set_int("foodLevel", l.food.level);
        c.set_int("foodTickTimer", l.food.timer);
        c.set_float("foodSaturationLevel", l.food.saturation);
        c.set_float("foodExhaustionLevel", l.food.exhaustion);

        let caps = self.abilities();
        let mut abilities = NbtCompound::new();
        abilities.set_bool("invulnerable", caps.invulnerable);
        abilities.set_bool("flying", caps.flying);
        abilities.set_bool("mayfly", caps.allow_flying);
        abilities.set_bool("instabuild", caps.creative_mode);
        abilities.set_bool("mayBuild", self.game_type != GameType::Adventure);
        abilities.set_float("flySpeed", caps.fly_speed);
        abilities.set_float("walkSpeed", caps.walk_speed);
        c.set_compound("abilities", abilities);
        c.set_int("playerGameType", self.game_type.id());
        self.ender_inventory.write_player_nbt(&mut c);
        c
    }
}
