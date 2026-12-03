//! Chunk I/O off the tick thread (`ThreadedFileIOBase` + `AnvilChunkLoader`).
//!
//! One worker owns the region files. Loads read the region record (or a
//! save still queued for that chunk), convert it into a world [`Chunk`] and,
//! when there is none or it is unreadable, generate the chunk instead, so the
//! tick thread only ever receives finished chunks. Saves are write-behind:
//! the newest queued record per chunk is visible to loads until written.

use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use mc_storage::{ChunkBlob, RegionFileCache, SaveHandler};
use mc_world::block::lookup::RegistryLookup;
use mc_world::chunk::ChunkExtras;
use mc_world::worldgen::flat::FlatGenerator;
use mc_world::{BlockRegistry, Chunk, ItemRegistry};
use rustc_hash::FxHashMap;
use tracing::{error, warn};

use crate::world::ChunkPos;

/// `Chunk` -> `ChunkBlob` (`writeChunkToNBT`), at world time `total_time`.
#[must_use]
pub fn chunk_to_blob(chunk: &Chunk, total_time: i64) -> ChunkBlob {
    ChunkBlob {
        x: chunk.x,
        z: chunk.z,
        last_update: total_time,
        height_map: Some(Box::new(*chunk.height_map())),
        terrain_populated: chunk.terrain_populated,
        light_populated: chunk.light_populated,
        inhabited_time: chunk.inhabited_time,
        sections: Box::new(chunk.sections().clone()),
        biomes: Some(Box::new(*chunk.biomes())),
        entities: chunk.extras.entities.clone(),
        tile_entities: {
            // The raw tile entities, then the pistons and chests.
            let mut list = chunk.extras.tile_entities.clone();
            let mut keys: Vec<_> = chunk.pistons.keys().copied().collect();
            keys.sort_unstable();
            for k in keys {
                let t = &chunk.pistons[&k];
                let (x, y, z) = (
                    chunk.x * 16 + i32::from(k & 15),
                    i32::from(k >> 8),
                    chunk.z * 16 + i32::from((k >> 4) & 15),
                );
                list.push(t.to_nbt(x, y, z));
            }
            let mut chest_keys: Vec<_> = chunk.chests.keys().copied().collect();
            chest_keys.sort_unstable();
            for k in chest_keys {
                let t = &chunk.chests[&k];
                let (x, y, z) = (
                    chunk.x * 16 + i32::from(k & 15),
                    i32::from(k >> 8),
                    chunk.z * 16 + i32::from((k >> 4) & 15),
                );
                list.push(t.to_nbt(x, y, z));
            }
            let mut furnace_keys: Vec<_> = chunk.furnaces.keys().copied().collect();
            furnace_keys.sort_unstable();
            for k in furnace_keys {
                let t = &chunk.furnaces[&k];
                let (x, y, z) = (
                    chunk.x * 16 + i32::from(k & 15),
                    i32::from(k >> 8),
                    chunk.z * 16 + i32::from((k >> 4) & 15),
                );
                list.push(t.to_nbt(x, y, z));
            }
            let mut brewing_keys: Vec<_> = chunk.brewing_stands.keys().copied().collect();
            brewing_keys.sort_unstable();
            for k in brewing_keys {
                let t = &chunk.brewing_stands[&k];
                let (x, y, z) = (
                    chunk.x * 16 + i32::from(k & 15),
                    i32::from(k >> 8),
                    chunk.z * 16 + i32::from((k >> 4) & 15),
                );
                list.push(t.to_nbt(x, y, z));
            }
            let mut comparator_keys: Vec<_> = chunk.comparators.keys().copied().collect();
            comparator_keys.sort_unstable();
            for k in comparator_keys {
                let t = &chunk.comparators[&k];
                let (x, y, z) = (
                    chunk.x * 16 + i32::from(k & 15),
                    i32::from(k >> 8),
                    chunk.z * 16 + i32::from((k >> 4) & 15),
                );
                list.push(t.to_nbt(x, y, z));
            }
            let mut dl_keys: Vec<_> = chunk.daylight_detectors.keys().copied().collect();
            dl_keys.sort_unstable();
            for k in dl_keys {
                let t = &chunk.daylight_detectors[&k];
                let (x, y, z) = (
                    chunk.x * 16 + i32::from(k & 15),
                    i32::from(k >> 8),
                    chunk.z * 16 + i32::from((k >> 4) & 15),
                );
                list.push(t.to_nbt(x, y, z));
            }
            let mut jukebox_keys: Vec<_> = chunk.jukeboxes.keys().copied().collect();
            jukebox_keys.sort_unstable();
            for k in jukebox_keys {
                let t = &chunk.jukeboxes[&k];
                let (x, y, z) = (
                    chunk.x * 16 + i32::from(k & 15),
                    i32::from(k >> 8),
                    chunk.z * 16 + i32::from((k >> 4) & 15),
                );
                list.push(t.to_nbt(x, y, z));
            }
            let mut enchant_keys: Vec<_> = chunk.enchant_tables.keys().copied().collect();
            enchant_keys.sort_unstable();
            for k in enchant_keys {
                let t = &chunk.enchant_tables[&k];
                let (x, y, z) = (
                    chunk.x * 16 + i32::from(k & 15),
                    i32::from(k >> 8),
                    chunk.z * 16 + i32::from((k >> 4) & 15),
                );
                list.push(t.to_nbt(x, y, z));
            }
            let mut pot_keys: Vec<_> = chunk.flower_pots.keys().copied().collect();
            pot_keys.sort_unstable();
            for k in pot_keys {
                let t = &chunk.flower_pots[&k];
                let (x, y, z) = (
                    chunk.x * 16 + i32::from(k & 15),
                    i32::from(k >> 8),
                    chunk.z * 16 + i32::from((k >> 4) & 15),
                );
                list.push(t.to_nbt(x, y, z));
            }
            let mut sign_keys: Vec<_> = chunk.signs.keys().copied().collect();
            sign_keys.sort_unstable();
            for k in sign_keys {
                let t = &chunk.signs[&k];
                let (x, y, z) = (
                    chunk.x * 16 + i32::from(k & 15),
                    i32::from(k >> 8),
                    chunk.z * 16 + i32::from((k >> 4) & 15),
                );
                list.push(t.to_nbt(x, y, z));
            }
            let mut ender_keys: Vec<_> = chunk.ender_chests.keys().copied().collect();
            ender_keys.sort_unstable();
            for k in ender_keys {
                let t = &chunk.ender_chests[&k];
                let (x, y, z) = (
                    chunk.x * 16 + i32::from(k & 15),
                    i32::from(k >> 8),
                    chunk.z * 16 + i32::from((k >> 4) & 15),
                );
                list.push(t.to_nbt(x, y, z));
            }
            let mut note_keys: Vec<_> = chunk.notes.keys().copied().collect();
            note_keys.sort_unstable();
            for k in note_keys {
                let t = &chunk.notes[&k];
                let (x, y, z) = (
                    chunk.x * 16 + i32::from(k & 15),
                    i32::from(k >> 8),
                    chunk.z * 16 + i32::from((k >> 4) & 15),
                );
                list.push(t.to_nbt(x, y, z));
            }
            let mut dispenser_keys: Vec<_> = chunk.dispensers.keys().copied().collect();
            dispenser_keys.sort_unstable();
            for k in dispenser_keys {
                let t = &chunk.dispensers[&k];
                let (x, y, z) = (
                    chunk.x * 16 + i32::from(k & 15),
                    i32::from(k >> 8),
                    chunk.z * 16 + i32::from((k >> 4) & 15),
                );
                list.push(t.to_nbt(x, y, z));
            }
            list
        },
        tile_ticks: chunk.extras.tile_ticks.clone(),
    }
}

/// `ChunkBlob` -> `Chunk` (`readChunkFromNBT`). A missing height map is
/// recomputed (vanilla would fail on it later).
#[must_use]
pub fn blob_to_chunk(blob: ChunkBlob, blocks: &BlockRegistry, items: &ItemRegistry) -> Chunk {
    let mut chunk = Chunk::new(blob.x, blob.z);
    chunk.set_sections(blob.sections);
    if let Some(biomes) = blob.biomes {
        *chunk.biomes_mut() = *biomes;
    }
    match blob.height_map {
        Some(h) => chunk.set_height_map(h),
        None => chunk.generate_height_map(blocks),
    }
    chunk.terrain_populated = blob.terrain_populated;
    chunk.light_populated = blob.light_populated;
    chunk.inhabited_time = blob.inhabited_time;
    // Piston, chest, and furnace tile entities are modelled; the others stay raw.
    let furnace_recipes = mc_world::crafting::FurnaceRecipes::vanilla();
    let mut raw = Vec::new();
    for t in blob.tile_entities {
        if let Some(((x, y, z), piston)) = mc_world::tile::PistonTile::from_nbt(&t) {
            chunk
                .pistons
                .insert(mc_world::tile::local_key(x, y, z), piston);
        } else if let Some(((x, y, z), chest)) = mc_world::tile::ChestTile::from_nbt(&t, items) {
            chunk
                .chests
                .insert(mc_world::tile::local_key(x, y, z), chest);
        } else if let Some(((x, y, z), furnace)) =
            mc_world::tile::FurnaceTile::from_nbt(&t, items, blocks, &furnace_recipes)
        {
            chunk
                .furnaces
                .insert(mc_world::tile::local_key(x, y, z), furnace);
        } else if let Some(((x, y, z), stand)) =
            mc_world::tile::BrewingStandTile::from_nbt(&t, items)
        {
            chunk
                .brewing_stands
                .insert(mc_world::tile::local_key(x, y, z), stand);
        } else if let Some(((x, y, z), comp)) = mc_world::tile::ComparatorTile::from_nbt(&t) {
            chunk
                .comparators
                .insert(mc_world::tile::local_key(x, y, z), comp);
        } else if let Some(((x, y, z), dl)) = mc_world::tile::DaylightDetectorTile::from_nbt(&t) {
            chunk
                .daylight_detectors
                .insert(mc_world::tile::local_key(x, y, z), dl);
        } else if let Some(((x, y, z), note)) = mc_world::tile::NoteTile::from_nbt(&t) {
            chunk.notes.insert(mc_world::tile::local_key(x, y, z), note);
        } else if let Some(((x, y, z), jukebox)) = mc_world::tile::JukeboxTile::from_nbt(&t, items)
        {
            chunk
                .jukeboxes
                .insert(mc_world::tile::local_key(x, y, z), jukebox);
        } else if let Some(((x, y, z), enchant)) = mc_world::tile::EnchantTableTile::from_nbt(&t) {
            chunk
                .enchant_tables
                .insert(mc_world::tile::local_key(x, y, z), enchant);
        } else if let Some(((x, y, z), pot)) = mc_world::tile::FlowerPotTile::from_nbt(&t, items) {
            chunk
                .flower_pots
                .insert(mc_world::tile::local_key(x, y, z), pot);
        } else if let Some(((x, y, z), sign)) = mc_world::tile::SignTile::from_nbt(&t) {
            chunk.signs.insert(mc_world::tile::local_key(x, y, z), sign);
        } else if let Some(((x, y, z), dispenser)) =
            mc_world::tile::DispenserTile::from_nbt(&t, items)
        {
            chunk
                .dispensers
                .insert(mc_world::tile::local_key(x, y, z), dispenser);
        } else if let Some(((x, y, z), ender)) = mc_world::tile::EnderChestTile::from_nbt(&t) {
            chunk
                .ender_chests
                .insert(mc_world::tile::local_key(x, y, z), ender);
        } else {
            raw.push(t);
        }
    }
    chunk.extras = ChunkExtras {
        entities: blob.entities,
        tile_entities: raw,
        tile_ticks: blob.tile_ticks,
    };
    chunk.modified = false;
    chunk
}

enum Job {
    Load(ChunkPos),
    Save(ChunkPos, u64),
}

/// A loaded or generated chunk handed back to the tick thread.
#[derive(Debug)]
pub struct Loaded {
    /// Position.
    pub pos: ChunkPos,
    /// The chunk.
    pub chunk: Chunk,
    /// It did not exist on disk and was generated.
    pub generated: bool,
    /// The record on disk could not be read; a generated chunk stands in
    /// for it but must not overwrite it unless gameplay changes the chunk.
    pub replaced_unreadable: bool,
}

type Pending = Arc<Mutex<FxHashMap<ChunkPos, (u64, Arc<ChunkBlob>)>>>;

/// The chunk I/O worker.
pub struct ChunkIo {
    tx: Option<mpsc::Sender<Job>>,
    done: mpsc::Receiver<Loaded>,
    pending: Pending,
    next_seq: u64,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for ChunkIo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChunkIo").finish_non_exhaustive()
    }
}

/// Everything the worker needs to load or generate chunks.
#[derive(Debug)]
pub struct ChunkSource {
    /// World directory (`region/` lives below it).
    pub world_dir: PathBuf,
    /// Session lock owner.
    pub save_handler: Arc<SaveHandler>,
    /// Block properties (reference counts, height maps).
    pub blocks: Arc<BlockRegistry>,
    /// Item registry (chest NBT).
    pub items: Arc<ItemRegistry>,
    /// Terrain generator for missing chunks.
    pub generator: FlatGenerator,
    /// Overworld has sky light.
    pub has_sky: bool,
}

impl ChunkIo {
    /// Starts the worker.
    pub fn start(source: ChunkSource) -> std::io::Result<Self> {
        let (tx, rx) = mpsc::channel::<Job>();
        let (done_tx, done) = mpsc::channel();
        let pending: Pending = Arc::default();
        let worker_pending = Arc::clone(&pending);
        let thread = std::thread::Builder::new()
            .name("Chunk IO Thread".into())
            .spawn(move || worker(source, &rx, &done_tx, &worker_pending))?;
        Ok(Self {
            tx: Some(tx),
            done,
            pending,
            next_seq: 0,
            thread: Some(thread),
        })
    }

    /// Requests chunk `pos`; it arrives later through [`Self::poll`].
    pub fn request_load(&self, pos: ChunkPos) {
        if let Some(tx) = &self.tx
            && tx.send(Job::Load(pos)).is_err()
        {
            error!("The chunk IO thread is not running; chunk {pos:?} cannot load");
        }
    }

    /// `saveChunk`: queues a snapshot (replacing an older queued one). The
    /// NBT is built and compressed on the worker.
    pub fn save(&mut self, pos: ChunkPos, record: ChunkBlob) {
        self.next_seq += 1;
        let seq = self.next_seq;
        self.pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(pos, (seq, Arc::new(record)));

        if let Some(tx) = &self.tx
            && tx.send(Job::Save(pos, seq)).is_err()
        {
            error!("The chunk IO thread is not running; chunk {pos:?} was not saved");
        }
    }

    /// Chunks finished since the last call.
    pub fn poll(&self) -> impl Iterator<Item = Loaded> + '_ {
        self.done.try_iter()
    }

    /// `saveExtraData`: writes everything queued and stops the worker.
    pub fn flush(&mut self) {
        self.tx = None;
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            error!("The chunk IO thread panicked; queued chunk saves may be lost");
        }
    }
}

impl Drop for ChunkIo {
    fn drop(&mut self) {
        self.flush();
    }
}

fn worker(
    source: ChunkSource,
    rx: &mpsc::Receiver<Job>,
    done: &mpsc::Sender<Loaded>,
    pending: &Pending,
) {
    let mut regions = RegionFileCache::new();
    let lookup = RegistryLookup(&source.blocks);
    for job in rx {
        match job {
            Job::Load(pos) => {
                let queued = pending
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .get(&pos)
                    .map(|(_, r)| Arc::clone(r));
                let mut unreadable = false;
                let record = match queued {
                    // A save still queued is the newest state: use it directly.
                    Some(blob) => Err(blob),
                    None => Ok(regions.read_chunk_nbt(&source.world_dir, pos.0, pos.1)),
                };
                let loaded = match record {
                    Err(blob) => Some(blob_to_chunk(
                        (*blob).clone(),
                        &source.blocks,
                        &source.items,
                    )),
                    Ok(record) => match record {
                        Ok(Some(nbt)) => {
                            match ChunkBlob::from_nbt(&nbt, pos.0, pos.1, source.has_sky, &lookup) {
                                Ok(l) => {
                                    if let Some((x, z)) = l.relocated_from {
                                        error!(
                                            "Chunk file at {},{} is in the wrong location; relocating. (Expected {}, {}, got {x}, {z})",
                                            pos.0, pos.1, pos.0, pos.1
                                        );
                                    }
                                    Some(blob_to_chunk(l.blob, &source.blocks, &source.items))
                                }
                                Err(e) => {
                                    error!("{e}");
                                    unreadable = true;
                                    None
                                }
                            }
                        }
                        Ok(None) => None,
                        Err(e) => {
                            error!("Couldn't load chunk {pos:?}: {e}");
                            unreadable = true;
                            None
                        }
                    },
                };
                let (chunk, generated) = match loaded {
                    Some(c) => (c, false),
                    None => {
                        let mut c = source.generator.provide_chunk(
                            pos.0,
                            pos.1,
                            &source.blocks,
                            source.has_sky,
                        );
                        // Vanilla would save this generated chunk over the
                        // unreadable record; keep the record unless gameplay
                        // changes the chunk.
                        if unreadable {
                            c.modified = false;
                        }
                        (c, true)
                    }
                };
                if done
                    .send(Loaded {
                        pos,
                        chunk,
                        generated,
                        replaced_unreadable: unreadable,
                    })
                    .is_err()
                {
                    return;
                }
            }
            Job::Save(pos, seq) => {
                let blob = pending
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .get(&pos)
                    .filter(|(s, _)| *s == seq)
                    .map(|(_, r)| Arc::clone(r));
                // A newer save for this chunk is queued behind this job.
                let Some(blob) = blob else { continue };
                let record = blob.to_nbt(source.has_sky);
                if let Err(e) = source.save_handler.check_session_lock() {
                    warn!("Couldn't save chunk {pos:?}: {e}");
                } else if let Err(e) =
                    regions.write_chunk_nbt(&source.world_dir, pos.0, pos.1, &record)
                {
                    warn!("Couldn't save chunk {pos:?}: {e}");
                }
                let mut p = pending.lock().unwrap_or_else(PoisonError::into_inner);
                if p.get(&pos).is_some_and(|(s, _)| *s == seq) {
                    p.remove(&pos);
                }
            }
        }
    }
    regions.clear();
}
