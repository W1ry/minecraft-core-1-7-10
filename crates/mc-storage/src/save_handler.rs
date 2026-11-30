//! `SaveHandler` / `AnvilSaveHandler`: the world directory, `session.lock`,
//! `level.dat` rotation and `playerdata/<uuid>.dat`.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use mc_core::nbt::{self, NbtCompound, NbtError};
use tracing::warn;
use uuid::Uuid;

use crate::world_info::{ANVIL_SAVE_VERSION, WorldInfo};

/// Storage errors.
#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    /// `MinecraftException` from `checkSessionLock`.
    #[error("{0}")]
    SessionLock(&'static str),
    /// File or NBT failure.
    #[error(transparent)]
    Nbt(#[from] NbtError),
}

impl From<io::Error> for SaveError {
    fn from(e: io::Error) -> Self {
        Self::Nbt(NbtError::Io(e))
    }
}

/// One world's save directory.
#[derive(Debug)]
pub struct SaveHandler {
    world_dir: PathBuf,
    players_dir: PathBuf,
    initialization_time: i64,
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

impl SaveHandler {
    /// `new AnvilSaveHandler(universe, levelName, true)`: creates the world,
    /// `data/` and `playerdata/` directories and claims `session.lock`.
    pub fn open(universe: &Path, level_name: &str) -> Result<Self, SaveError> {
        let world_dir = universe.join(level_name);
        fs::create_dir_all(&world_dir)?;
        fs::create_dir_all(world_dir.join("data"))?;
        let players_dir = world_dir.join("playerdata");
        fs::create_dir_all(&players_dir)?;
        let handler = Self {
            world_dir,
            players_dir,
            initialization_time: now_millis(),
        };
        handler.set_session_lock()?;
        Ok(handler)
    }

    /// The world directory (region files live in `region/` below it).
    #[must_use]
    pub fn world_dir(&self) -> &Path {
        &self.world_dir
    }

    fn set_session_lock(&self) -> Result<(), SaveError> {
        let mut f = File::create(self.world_dir.join("session.lock"))?;
        f.write_all(&self.initialization_time.to_be_bytes())?;
        Ok(())
    }

    /// `checkSessionLock`: another server that opened the world later owns it.
    pub fn check_session_lock(&self) -> Result<(), SaveError> {
        let mut buf = [0u8; 8];
        File::open(self.world_dir.join("session.lock"))
            .and_then(|mut f| f.read_exact(&mut buf))
            .map_err(|_| SaveError::SessionLock("Failed to check session lock, aborting"))?;
        if i64::from_be_bytes(buf) == self.initialization_time {
            Ok(())
        } else {
            Err(SaveError::SessionLock(
                "The save is being accessed from another location, aborting",
            ))
        }
    }

    /// `loadWorldInfo`: `level.dat`, falling back to `level.dat_old`.
    ///
    /// `Ok(None)` means neither file exists (a new world). If files exist
    /// but none can be read, this returns the last error instead of `None`:
    /// vanilla would create a new world and rotate the damaged files away,
    /// losing the backup.
    pub fn load_world_info(&self) -> Result<Option<WorldInfo>, SaveError> {
        let mut last_error = None;
        for name in ["level.dat", "level.dat_old"] {
            let path = self.world_dir.join(name);
            if !path.exists() {
                continue;
            }
            let result = File::open(&path)
                .map_err(NbtError::from)
                .and_then(nbt::read_compressed)
                .and_then(|root| WorldInfo::from_nbt(root.get_compound("Data")?));
            match result {
                Ok(info) => return Ok(Some(info)),
                Err(e) => {
                    warn!("Failed to read {}: {e}", path.display());
                    last_error = Some(e);
                }
            }
        }
        match last_error {
            Some(e) => Err(e.into()),
            None => Ok(None),
        }
    }

    /// `AnvilSaveHandler.saveWorldInfoWithPlayer`: checks the session lock,
    /// stamps version 19133, writes `level.dat_new` and rotates it into
    /// place, keeping the previous file as `level.dat_old`.
    pub fn save_world_info(&self, info: &mut WorldInfo) -> Result<(), SaveError> {
        self.check_session_lock()?;
        info.save_version = ANVIL_SAVE_VERSION;
        let mut root = NbtCompound::new();
        root.set_compound("Data", info.to_nbt());
        let new = self.world_dir.join("level.dat_new");
        let old = self.world_dir.join("level.dat_old");
        let cur = self.world_dir.join("level.dat");
        {
            let mut f = File::create(&new)?;
            nbt::write_compressed(&root, &mut f)?;
            f.sync_all()?;
        }
        if old.exists() {
            fs::remove_file(&old)?;
        }
        if cur.exists() {
            fs::rename(&cur, &old)?;
        }
        fs::rename(&new, &cur)?;
        Ok(())
    }

    fn player_file(&self, id: Uuid, suffix: &str) -> PathBuf {
        self.players_dir
            .join(format!("{}{suffix}", id.hyphenated()))
    }

    /// `readPlayerData`: `playerdata/<uuid>.dat`, `None` if absent or unreadable.
    #[must_use]
    pub fn read_player_data(&self, id: Uuid) -> Option<NbtCompound> {
        let path = self.player_file(id, ".dat");
        if !path.is_file() {
            return None;
        }
        match File::open(&path)
            .map_err(NbtError::from)
            .and_then(nbt::read_compressed)
        {
            Ok(c) => Some(c),
            Err(e) => {
                warn!("Failed to load player data for {id}: {e}");
                None
            }
        }
    }

    /// `writePlayerData`: `<uuid>.dat.tmp`, then replaces `<uuid>.dat`.
    pub fn write_player_data(&self, id: Uuid, data: &NbtCompound) -> Result<(), SaveError> {
        let tmp = self.player_file(id, ".dat.tmp");
        let dat = self.player_file(id, ".dat");
        {
            let mut f = File::create(&tmp)?;
            nbt::write_compressed(data, &mut f)?;
            f.sync_all()?;
        }
        // rename replaces the target atomically where the platform allows.
        fs::rename(&tmp, &dat)?;
        Ok(())
    }

    /// `getAvailablePlayerDat`: ids of every saved player.
    #[must_use]
    pub fn available_player_data(&self) -> Vec<String> {
        fs::read_dir(&self.players_dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                name.strip_suffix(".dat").map(str::to_owned)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn universe() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mc-save-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn level_dat_rotation_and_fallback() {
        let u = universe();
        let h = SaveHandler::open(&u, "world").unwrap();
        assert!(h.load_world_info().unwrap().is_none());
        let mut info = WorldInfo::new("world", 1, 0, true, false, "flat", "");
        h.save_world_info(&mut info).unwrap();
        info.total_time = 99;
        h.save_world_info(&mut info).unwrap();
        let dir = u.join("world");
        assert!(dir.join("level.dat").exists() && dir.join("level.dat_old").exists());
        assert!(!dir.join("level.dat_new").exists());
        let loaded = h.load_world_info().unwrap().unwrap();
        assert_eq!(loaded.total_time, 99);
        assert_eq!(loaded.save_version, ANVIL_SAVE_VERSION);
        // A corrupt level.dat falls back to level.dat_old.
        fs::write(dir.join("level.dat"), b"garbage").unwrap();
        assert_eq!(h.load_world_info().unwrap().unwrap().total_time, 0);
        // Both damaged: an error, not a fresh world.
        fs::write(dir.join("level.dat_old"), b"garbage").unwrap();
        assert!(h.load_world_info().is_err());
    }

    #[test]
    fn session_lock_detects_a_second_server() {
        let u = universe();
        let first = SaveHandler::open(&u, "world").unwrap();
        first.check_session_lock().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let second = SaveHandler::open(&u, "world").unwrap();
        second.check_session_lock().unwrap();
        let mut info = WorldInfo::new("world", 1, 0, true, false, "flat", "");
        assert!(matches!(
            first.save_world_info(&mut info),
            Err(SaveError::SessionLock(m)) if m.contains("another location")
        ));
    }

    #[test]
    fn player_data_round_trip() {
        let u = universe();
        let h = SaveHandler::open(&u, "world").unwrap();
        let id = Uuid::from_u128(7);
        assert!(h.read_player_data(id).is_none());
        let mut c = NbtCompound::new();
        c.set_int("XpLevel", 30);
        h.write_player_data(id, &c).unwrap();
        c.set_int("XpLevel", 31);
        h.write_player_data(id, &c).unwrap();
        assert_eq!(h.read_player_data(id), Some(c));
        assert_eq!(h.available_player_data(), vec![id.hyphenated().to_string()]);
    }
}
