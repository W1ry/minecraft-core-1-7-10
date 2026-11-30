//! Saving off the tick thread: a worker that writes `playerdata/<uuid>.dat`
//! and `level.dat` through [`SaveHandler`], with a read-through cache of
//! queued player writes so a player who logs out and straight back in never
//! reads a stale file.

use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use mc_core::nbt::NbtCompound;
use mc_storage::{SaveHandler, WorldInfo};
use rustc_hash::FxHashMap;
use tracing::warn;
use uuid::Uuid;

enum Job {
    Player(Uuid, Box<NbtCompound>),
    Level(Box<WorldInfo>),
}

type Pending = Arc<Mutex<FxHashMap<Uuid, NbtCompound>>>;

/// Background save worker.
pub struct SaveWorker {
    handler: Arc<SaveHandler>,
    tx: Option<mpsc::Sender<Job>>,
    pending: Pending,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for SaveWorker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SaveWorker")
            .field("handler", &self.handler)
            .finish_non_exhaustive()
    }
}

impl SaveWorker {
    /// Starts the worker thread (`File IO Thread`).
    pub fn start(handler: Arc<SaveHandler>) -> std::io::Result<Self> {
        let (tx, rx) = mpsc::channel::<Job>();
        let pending: Pending = Arc::default();
        let worker_handler = Arc::clone(&handler);
        let worker_pending = Arc::clone(&pending);
        let thread = std::thread::Builder::new()
            .name("File IO Thread".into())
            .spawn(move || {
                for job in rx {
                    match job {
                        Job::Player(id, data) => {
                            if let Err(e) = worker_handler.write_player_data(id, &data) {
                                warn!("Failed to save player data for {id}: {e}");
                            }
                            let mut p = worker_pending
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner);
                            // Only drop the cache entry if no newer save was queued.
                            if p.get(&id) == Some(&data) {
                                p.remove(&id);
                            }
                        }
                        Job::Level(mut info) => {
                            if let Err(e) = worker_handler.save_world_info(&mut info) {
                                warn!("{e}");
                            }
                        }
                    }
                }
            })?;
        Ok(Self {
            handler,
            tx: Some(tx),
            pending,
            thread: Some(thread),
        })
    }

    /// Queues `writePlayerData`.
    pub fn save_player(&self, id: Uuid, data: NbtCompound) {
        self.pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, data.clone());
        if let Some(tx) = &self.tx {
            let _ = tx.send(Job::Player(id, Box::new(data)));
        }
    }

    /// `readPlayerData`, seeing queued writes first.
    #[must_use]
    pub fn read_player(&self, id: Uuid) -> Option<NbtCompound> {
        let queued = self
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&id)
            .cloned();
        queued.or_else(|| self.handler.read_player_data(id))
    }

    /// Queues `saveWorldInfo`.
    pub fn save_level(&self, info: WorldInfo) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Job::Level(Box::new(info)));
        }
    }

    /// Writes everything still queued and stops the worker.
    pub fn flush(&mut self) {
        self.tx = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for SaveWorker {
    fn drop(&mut self) {
        self.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_writes_are_visible_before_they_land() {
        let dir = std::env::temp_dir().join(format!("mc-worker-{}", std::process::id()));
        let handler = Arc::new(SaveHandler::open(&dir, "world").unwrap());
        let mut worker = SaveWorker::start(Arc::clone(&handler)).unwrap();
        let id = Uuid::from_u128(1);
        let mut c = NbtCompound::new();
        for level in 0..50 {
            c.set_int("XpLevel", level);
            worker.save_player(id, c.clone());
            assert_eq!(worker.read_player(id).unwrap().get_int("XpLevel"), level);
        }
        worker.flush();
        assert_eq!(handler.read_player_data(id).unwrap().get_int("XpLevel"), 49);
        assert!(worker.pending.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
