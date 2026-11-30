//! `WorldInfo`: the `Data` compound of `level.dat`.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use mc_core::nbt::{NbtCompound, NbtError, Tag, tag_id};

/// `AnvilSaveConverter` format version written into `level.dat`.
pub const ANVIL_SAVE_VERSION: i32 = 19133;

/// `WorldType` names in id order and their generator versions.
const WORLD_TYPES: [(&str, i32); 5] = [
    ("default", 1),
    ("flat", 0),
    ("largeBiomes", 0),
    ("amplified", 0),
    ("default_1_1", 0),
];

/// `WorldType.parseWorldType`, `None` for unknown names.
#[must_use]
pub fn parse_world_type(name: &str) -> Option<&'static str> {
    WORLD_TYPES
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(n, _)| *n)
}

fn generator_version(world_type: &str) -> i32 {
    WORLD_TYPES
        .iter()
        .find(|(n, _)| *n == world_type)
        .map_or(0, |(_, v)| *v)
}

/// `GameRules`: string values kept in key order (`TreeMap`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameRules(pub BTreeMap<String, String>);

impl Default for GameRules {
    fn default() -> Self {
        let mut rules = BTreeMap::new();
        for (k, v) in [
            ("doFireTick", "true"),
            ("mobGriefing", "true"),
            ("keepInventory", "false"),
            ("doMobSpawning", "true"),
            ("doMobLoot", "true"),
            ("doTileDrops", "true"),
            ("commandBlockOutput", "true"),
            ("naturalRegeneration", "true"),
            ("doDaylightCycle", "true"),
        ] {
            rules.insert(k.to_owned(), v.to_owned());
        }
        Self(rules)
    }
}

impl GameRules {
    /// `getGameRuleBooleanValue`: `Boolean.parseBoolean`, false when absent.
    #[must_use]
    pub fn get_bool(&self, key: &str) -> bool {
        self.0
            .get(key)
            .is_some_and(|v| v.eq_ignore_ascii_case("true"))
    }

    /// `setOrCreateGameRule`.
    pub fn set(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.0.insert(key.into(), value.into());
    }
}

/// `WorldInfo`.
#[derive(Debug, Clone, PartialEq)]
pub struct WorldInfo {
    /// `RandomSeed`.
    pub random_seed: i64,
    /// Terrain type name (`generatorName`, canonical spelling).
    pub terrain_type: &'static str,
    /// `generatorOptions` (superflat preset etc.).
    pub generator_options: String,
    /// `GameType` id.
    pub game_type: i32,
    /// `MapFeatures` (generate structures).
    pub map_features: bool,
    /// `SpawnX`.
    pub spawn_x: i32,
    /// `SpawnY`.
    pub spawn_y: i32,
    /// `SpawnZ`.
    pub spawn_z: i32,
    /// `Time` (total world time).
    pub total_time: i64,
    /// `DayTime` (time of day).
    pub world_time: i64,
    /// `LastPlayed` as read (rewritten with the current time on save).
    pub last_played: i64,
    /// `SizeOnDisk`.
    pub size_on_disk: i64,
    /// `LevelName`.
    pub level_name: String,
    /// `version`.
    pub save_version: i32,
    /// `rainTime`.
    pub rain_time: i32,
    /// `raining`.
    pub raining: bool,
    /// `thunderTime`.
    pub thunder_time: i32,
    /// `thundering`.
    pub thundering: bool,
    /// `hardcore`.
    pub hardcore: bool,
    /// `allowCommands`.
    pub allow_commands: bool,
    /// `initialized` (spawn point chosen).
    pub initialized: bool,
    /// `GameRules`.
    pub game_rules: GameRules,
    /// `Player` (single-player host data; dedicated servers never write it).
    pub player: Option<NbtCompound>,
}

impl WorldInfo {
    /// `new WorldInfo(WorldSettings, name)`: a world that has not been
    /// initialised yet (no spawn point).
    #[must_use]
    pub fn new(
        level_name: impl Into<String>,
        random_seed: i64,
        game_type: i32,
        map_features: bool,
        hardcore: bool,
        terrain_type: &'static str,
        generator_options: impl Into<String>,
    ) -> Self {
        Self {
            random_seed,
            terrain_type,
            generator_options: generator_options.into(),
            game_type,
            map_features,
            spawn_x: 0,
            spawn_y: 0,
            spawn_z: 0,
            total_time: 0,
            world_time: 0,
            last_played: 0,
            size_on_disk: 0,
            level_name: level_name.into(),
            save_version: 0,
            rain_time: 0,
            raining: false,
            thunder_time: 0,
            thundering: false,
            hardcore,
            allow_commands: false,
            initialized: false,
            game_rules: GameRules::default(),
            player: None,
        }
    }

    /// `new WorldInfo(NBTTagCompound)`.
    pub fn from_nbt(nbt: &NbtCompound) -> Result<Self, NbtError> {
        let mut terrain_type = "default";
        let mut generator_options = String::new();
        if nbt.has_key_of_type("generatorName", tag_id::STRING) {
            terrain_type = match parse_world_type(&nbt.get_string("generatorName")) {
                None => "default",
                Some("default") => {
                    // DEFAULT is versioned: generator version 0 means the
                    // pre-1.1 terrain (DEFAULT_1_1).
                    let version = if nbt.has_key_of_type("generatorVersion", tag_id::ANY_NUMERIC) {
                        nbt.get_int("generatorVersion")
                    } else {
                        0
                    };
                    if version == 0 {
                        "default_1_1"
                    } else {
                        "default"
                    }
                }
                Some(other) => other,
            };
            if nbt.has_key_of_type("generatorOptions", tag_id::STRING) {
                generator_options = nbt.get_string("generatorOptions");
            }
        }
        let game_type = nbt.get_int("GameType");
        let total_time = nbt.get_long("Time");
        let mut game_rules = GameRules::default();
        if nbt.has_key_of_type("GameRules", tag_id::COMPOUND) {
            for (k, _) in nbt.get_compound("GameRules")?.iter() {
                let value = nbt.get_compound("GameRules")?.get_string(k);
                game_rules.set(k.clone(), value);
            }
        }
        let player = if nbt.has_key_of_type("Player", tag_id::COMPOUND) {
            Some(nbt.get_compound("Player")?.clone())
        } else {
            None
        };
        Ok(Self {
            random_seed: nbt.get_long("RandomSeed"),
            terrain_type,
            generator_options,
            game_type,
            map_features: !nbt.has_key_of_type("MapFeatures", tag_id::ANY_NUMERIC)
                || nbt.get_bool("MapFeatures"),
            spawn_x: nbt.get_int("SpawnX"),
            spawn_y: nbt.get_int("SpawnY"),
            spawn_z: nbt.get_int("SpawnZ"),
            total_time,
            world_time: if nbt.has_key_of_type("DayTime", tag_id::ANY_NUMERIC) {
                nbt.get_long("DayTime")
            } else {
                total_time
            },
            last_played: nbt.get_long("LastPlayed"),
            size_on_disk: nbt.get_long("SizeOnDisk"),
            level_name: nbt.get_string("LevelName"),
            save_version: nbt.get_int("version"),
            rain_time: nbt.get_int("rainTime"),
            raining: nbt.get_bool("raining"),
            thunder_time: nbt.get_int("thunderTime"),
            thundering: nbt.get_bool("thundering"),
            hardcore: nbt.get_bool("hardcore"),
            initialized: !nbt.has_key_of_type("initialized", tag_id::ANY_NUMERIC)
                || nbt.get_bool("initialized"),
            allow_commands: if nbt.has_key_of_type("allowCommands", tag_id::ANY_NUMERIC) {
                nbt.get_bool("allowCommands")
            } else {
                game_type == 1
            },
            game_rules,
            player,
        })
    }

    /// `updateTagCompound`: the `Data` compound, with `LastPlayed` set to `now_millis`.
    #[must_use]
    pub fn to_nbt_at(&self, now_millis: i64) -> NbtCompound {
        let mut c = NbtCompound::new();
        c.set_long("RandomSeed", self.random_seed);
        c.set_string("generatorName", self.terrain_type);
        c.set_int("generatorVersion", generator_version(self.terrain_type));
        c.set_string("generatorOptions", self.generator_options.clone());
        c.set_int("GameType", self.game_type);
        c.set_bool("MapFeatures", self.map_features);
        c.set_int("SpawnX", self.spawn_x);
        c.set_int("SpawnY", self.spawn_y);
        c.set_int("SpawnZ", self.spawn_z);
        c.set_long("Time", self.total_time);
        c.set_long("DayTime", self.world_time);
        c.set_long("SizeOnDisk", self.size_on_disk);
        c.set_long("LastPlayed", now_millis);
        c.set_string("LevelName", self.level_name.clone());
        c.set_int("version", self.save_version);
        c.set_int("rainTime", self.rain_time);
        c.set_bool("raining", self.raining);
        c.set_int("thunderTime", self.thunder_time);
        c.set_bool("thundering", self.thundering);
        c.set_bool("hardcore", self.hardcore);
        c.set_bool("allowCommands", self.allow_commands);
        c.set_bool("initialized", self.initialized);
        let mut rules = NbtCompound::new();
        for (k, v) in &self.game_rules.0 {
            rules.set_string(k.clone(), v.clone());
        }
        c.set_compound("GameRules", rules);
        if let Some(player) = &self.player {
            c.insert("Player", Tag::Compound(player.clone()));
        }
        c
    }

    /// [`Self::to_nbt_at`] with the current wall-clock time.
    #[must_use]
    pub fn to_nbt(&self) -> NbtCompound {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        self.to_nbt_at(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_for_missing_keys() {
        let info = WorldInfo::from_nbt(&NbtCompound::new()).unwrap();
        assert_eq!(info.terrain_type, "default");
        assert!(info.map_features && info.initialized && !info.allow_commands);
        assert_eq!(info.game_rules, GameRules::default());
    }

    #[test]
    fn versioned_default_and_round_trip() {
        let mut nbt = NbtCompound::new();
        nbt.set_string("generatorName", "DEFAULT");
        assert_eq!(
            WorldInfo::from_nbt(&nbt).unwrap().terrain_type,
            "default_1_1"
        );
        nbt.set_int("generatorVersion", 1);
        assert_eq!(WorldInfo::from_nbt(&nbt).unwrap().terrain_type, "default");

        let mut info = WorldInfo::new("world", -42, 1, false, true, "flat", "2;7,2x3,2;1;");
        info.save_version = ANVIL_SAVE_VERSION;
        info.game_rules.set("doDaylightCycle", "false");
        let back = WorldInfo::from_nbt(&info.to_nbt_at(5)).unwrap();
        assert_eq!(back.last_played, 5);
        assert_eq!(
            WorldInfo {
                last_played: 0,
                ..back
            },
            info
        );
        assert!(!info.game_rules.get_bool("doDaylightCycle"));
    }
}
