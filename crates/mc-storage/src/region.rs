//! Anvil region files (`RegionFile`, `RegionFileCache`).
//!
//! Layout of `r.<rx>.<rz>.mca`: a 4 KiB table of 1024 big-endian
//! `sector << 8 | count` offsets, a 4 KiB table of 1024 modification
//! timestamps (seconds), then 4 KiB sectors. A chunk record is
//! `i32 length (payload + 1)`, `u8 compression (1 = GZIP, 2 = zlib)`,
//! payload. Chunk `(x, z)` (0..32 within the region) is entry `x + z * 32`.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use flate2::Compression;
use flate2::read::{GzDecoder, ZlibDecoder};
use flate2::write::ZlibEncoder;
use mc_core::nbt::{self, NbtCompound, NbtError};
use rustc_hash::FxHashMap;
use tracing::warn;

/// Sector size.
pub const SECTOR_BYTES: usize = 4096;
/// Chunks per region side.
pub const REGION_SIDE: i32 = 32;
/// Chunk records needing this many sectors or more are dropped by vanilla.
pub const MAX_SECTORS_PER_CHUNK: usize = 256;
/// Largest decompressed chunk record accepted when reading.
pub const MAX_DECOMPRESSED_CHUNK: usize = 128 * 1024 * 1024;
/// `RegionFileCache` closes everything once this many files are open.
pub const MAX_OPEN_REGIONS: usize = 256;

/// `RegionFile.emptySector`.
static EMPTY_SECTOR: [u8; SECTOR_BYTES] = [0; SECTOR_BYTES];

/// Result of a chunk write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteOutcome {
    /// The record was stored.
    Written,
    /// The record needs `>= 256` sectors (about 1 MiB); vanilla silently
    /// discards it, and so does this implementation.
    TooLarge,
}

/// One open `.mca` file.
#[derive(Debug)]
pub struct RegionFile {
    path: PathBuf,
    file: File,
    offsets: Box<[i32; 1024]>,
    timestamps: Box<[i32; 1024]>,
    sector_free: Vec<bool>,
}

fn entry(x: i32, z: i32) -> Option<usize> {
    ((0..REGION_SIDE).contains(&x) && (0..REGION_SIDE).contains(&z))
        .then(|| (x + z * REGION_SIDE) as usize)
}

fn now_seconds() -> i32 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i32)
}

impl RegionFile {
    /// Opens or creates `path` (`new RegionFile(file)`).
    ///
    /// A file shorter than one sector gets a fresh 8 KiB header. A length
    /// that is not a multiple of 4 KiB is padded at the end; vanilla writes
    /// those zero bytes at the start of the file instead, overwriting part
    /// of the offset table, which this implementation does not reproduce.
    pub fn open(path: impl Into<PathBuf>) -> io::Result<Self> {
        let path = path.into();
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
        let mut len = file.metadata()?.len();
        if len < SECTOR_BYTES as u64 {
            file.seek(SeekFrom::Start(0))?;
            file.write_all(&[0; 2 * SECTOR_BYTES])?;
            len = len.max(2 * SECTOR_BYTES as u64);
        } else if len < 2 * SECTOR_BYTES as u64 {
            // Header cut short after the offset table (vanilla throws
            // IndexOutOfBounds): keep the offsets, zero the timestamps.
            file.seek(SeekFrom::End(0))?;
            file.write_all(&vec![0; 2 * SECTOR_BYTES - len as usize])?;
            len = 2 * SECTOR_BYTES as u64;
        }
        let rem = len % SECTOR_BYTES as u64;
        if rem != 0 {
            file.seek(SeekFrom::End(0))?;
            file.write_all(&vec![0; SECTOR_BYTES - rem as usize])?;
            len += SECTOR_BYTES as u64 - rem;
        }
        let sectors = (len / SECTOR_BYTES as u64) as usize;
        let mut sector_free = vec![true; sectors];
        sector_free[0] = false;
        sector_free[1] = false;

        let mut header = vec![0u8; 2 * SECTOR_BYTES];
        file.seek(SeekFrom::Start(0))?;
        file.read_exact(&mut header)?;
        let mut offsets = Box::new([0i32; 1024]);
        let mut timestamps = Box::new([0i32; 1024]);
        for i in 0..1024 {
            let o = i32::from_be_bytes(header[i * 4..i * 4 + 4].try_into().expect("4 bytes"));
            offsets[i] = o;
            let t = &header[SECTOR_BYTES + i * 4..SECTOR_BYTES + i * 4 + 4];
            timestamps[i] = i32::from_be_bytes(t.try_into().expect("4 bytes"));
            let (start, count) = (o >> 8, o & 0xFF);
            if o != 0 && start >= 0 && (start + count) as usize <= sector_free.len() {
                for s in start..start + count {
                    sector_free[s as usize] = false;
                }
            }
        }
        Ok(Self {
            path,
            file,
            offsets,
            timestamps,
            sector_free,
        })
    }

    /// The file path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Sectors in the file (header included).
    #[must_use]
    pub fn sector_count(&self) -> usize {
        self.sector_free.len()
    }

    /// Raw `sector << 8 | count` entry for chunk `(x, z)`.
    #[must_use]
    pub fn offset(&self, x: i32, z: i32) -> i32 {
        entry(x, z).map_or(0, |i| self.offsets[i])
    }

    /// Last write time (Unix seconds) of chunk `(x, z)`.
    #[must_use]
    pub fn timestamp(&self, x: i32, z: i32) -> i32 {
        entry(x, z).map_or(0, |i| self.timestamps[i])
    }

    /// `isChunkSaved`.
    #[must_use]
    pub fn is_chunk_saved(&self, x: i32, z: i32) -> bool {
        self.offset(x, z) != 0
    }

    /// `getChunkDataInputStream`, fully decompressed. `Ok(None)` wherever
    /// vanilla returns `null`: out-of-range coordinates, an empty or
    /// implausible entry, or an unknown compression type.
    pub fn read_chunk(&mut self, x: i32, z: i32) -> io::Result<Option<Vec<u8>>> {
        self.read_chunk_limited(x, z, MAX_DECOMPRESSED_CHUNK)
    }

    fn read_chunk_limited(
        &mut self,
        x: i32,
        z: i32,
        max_len: usize,
    ) -> io::Result<Option<Vec<u8>>> {
        let Some(i) = entry(x, z) else {
            return Ok(None);
        };
        let o = self.offsets[i];
        if o == 0 {
            return Ok(None);
        }
        let (start, count) = (o >> 8, o & 0xFF);
        if start < 0 || (start + count) as usize > self.sector_free.len() {
            return Ok(None);
        }
        self.file
            .seek(SeekFrom::Start(start as u64 * SECTOR_BYTES as u64))?;
        let mut head = [0u8; 5];
        if self.file.read_exact(&mut head[..4]).is_err() {
            return Ok(None);
        }
        let len = i32::from_be_bytes([head[0], head[1], head[2], head[3]]);
        if len > SECTOR_BYTES as i32 * count || len <= 0 {
            return Ok(None);
        }
        if self.file.read_exact(&mut head[4..]).is_err() {
            return Ok(None);
        }
        // RandomAccessFile.read(byte[]) may stop at EOF; the rest stays zero.
        let mut payload = vec![0u8; len as usize - 1];
        let mut filled = 0;
        while filled < payload.len() {
            match self.file.read(&mut payload[filled..])? {
                0 => break,
                n => filled += n,
            }
        }
        let mut out = Vec::new();
        // Bounded so a crafted record cannot inflate without limit (vanilla
        // streams it unbounded).
        let limit = max_len as u64 + 1;
        match head[4] {
            1 => GzDecoder::new(&payload[..])
                .take(limit)
                .read_to_end(&mut out)?,
            2 => ZlibDecoder::new(&payload[..])
                .take(limit)
                .read_to_end(&mut out)?,
            _ => return Ok(None),
        };
        if out.len() > max_len {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("chunk ({x}, {z}) inflates beyond {max_len} bytes"),
            ));
        }
        Ok(Some(out))
    }

    /// Reads chunk `(x, z)` as NBT (`CompressedStreamTools.read`).
    pub fn read_chunk_nbt(&mut self, x: i32, z: i32) -> Result<Option<NbtCompound>, NbtError> {
        match self.read_chunk(x, z)? {
            Some(bytes) => Ok(Some(nbt::read(&bytes[..])?)),
            None => Ok(None),
        }
    }

    /// `getChunkDataOutputStream` + close: zlib-compresses `nbt` and stores it.
    pub fn write_chunk_nbt(
        &mut self,
        x: i32,
        z: i32,
        compound: &NbtCompound,
    ) -> Result<WriteOutcome, NbtError> {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        nbt::write(compound, &mut encoder)?;
        let payload = encoder.finish()?;
        Ok(self.write_raw(x, z, &payload)?)
    }

    /// `RegionFile.write(x, z, data, len)`: stores an already zlib-compressed
    /// payload with compression type 2, using vanilla's first-fit sector
    /// allocator, and stamps the current time.
    pub fn write_raw(&mut self, x: i32, z: i32, payload: &[u8]) -> io::Result<WriteOutcome> {
        self.write_raw_at(x, z, payload, now_seconds())
    }

    /// [`Self::write_raw`] with an explicit timestamp.
    pub fn write_raw_at(
        &mut self,
        x: i32,
        z: i32,
        payload: &[u8],
        timestamp: i32,
    ) -> io::Result<WriteOutcome> {
        let Some(i) = entry(x, z) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("chunk ({x}, {z}) is outside the region"),
            ));
        };
        let o = self.offsets[i];
        // An entry outside the data sectors (corrupt header) is treated as
        // absent: nothing is freed and nothing is overwritten in place.
        let (old_start, old_count) = match (usize::try_from(o >> 8), (o & 0xFF) as usize) {
            (Ok(start), count) if start >= 2 && start + count <= self.sector_free.len() => {
                (start, count)
            }
            _ => (0, 0),
        };
        let needed = (payload.len() + 5) / SECTOR_BYTES + 1;
        if needed >= MAX_SECTORS_PER_CHUNK {
            return Ok(WriteOutcome::TooLarge);
        }
        if old_start != 0 && old_count == needed {
            self.write_record(old_start, payload)?;
        } else {
            // Free the old run. Vanilla trusts the entry blindly; corrupt
            // entries pointing into the header or past the end are skipped.
            self.sector_free[old_start..old_start + old_count].fill(true);
            match self.first_fit(needed) {
                Some(start) => {
                    self.sector_free[start..start + needed].fill(false);
                    // Data first, then the header entry that points at it.
                    self.write_record(start, payload)?;
                    self.set_offset(i, ((start as i32) << 8) | needed as i32)?;
                }
                None => {
                    let start = self.sector_free.len();
                    self.file.seek(SeekFrom::End(0))?;
                    for _ in 0..needed {
                        self.file.write_all(&EMPTY_SECTOR)?;
                    }
                    self.sector_free.extend(std::iter::repeat_n(false, needed));
                    self.write_record(start, payload)?;
                    self.set_offset(i, ((start as i32) << 8) | needed as i32)?;
                }
            }
        }
        self.timestamps[i] = timestamp;
        self.file
            .seek(SeekFrom::Start((SECTOR_BYTES + i * 4) as u64))?;
        self.file.write_all(&timestamp.to_be_bytes())?;
        Ok(WriteOutcome::Written)
    }

    /// Vanilla's scan: start at the first free sector and extend a run of
    /// free sectors until it is long enough.
    fn first_fit(&self, needed: usize) -> Option<usize> {
        let first = self.sector_free.iter().position(|&f| f)?;
        let mut start = first;
        let mut run = 0;
        for (s, &free) in self.sector_free.iter().enumerate().skip(first) {
            if run != 0 {
                if free {
                    run += 1;
                } else {
                    run = 0;
                }
            } else if free {
                start = s;
                run = 1;
            }
            if run >= needed {
                return Some(start);
            }
        }
        None
    }

    fn write_record(&mut self, sector: usize, payload: &[u8]) -> io::Result<()> {
        self.file
            .seek(SeekFrom::Start((sector * SECTOR_BYTES) as u64))?;
        let mut head = [0u8; 5];
        head[..4].copy_from_slice(&(payload.len() as i32 + 1).to_be_bytes());
        head[4] = 2;
        self.file.write_all(&head)?;
        self.file.write_all(payload)
    }

    fn set_offset(&mut self, i: usize, value: i32) -> io::Result<()> {
        self.offsets[i] = value;
        self.file.seek(SeekFrom::Start((i * 4) as u64))?;
        self.file.write_all(&value.to_be_bytes())
    }

    /// Flushes OS buffers.
    pub fn sync(&mut self) -> io::Result<()> {
        self.file.sync_data()
    }
}

/// `RegionFileCache`: open region files keyed by path.
#[derive(Debug, Default)]
pub struct RegionFileCache {
    regions: FxHashMap<PathBuf, RegionFile>,
}

/// `region/r.<cx >> 5>.<cz >> 5>.mca` under `world_dir`.
#[must_use]
pub fn region_path(world_dir: &Path, cx: i32, cz: i32) -> PathBuf {
    world_dir
        .join("region")
        .join(format!("r.{}.{}.mca", cx >> 5, cz >> 5))
}

impl RegionFileCache {
    /// An empty cache.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// `createOrLoadRegionFile`: opens (creating `region/`) on first use; at
    /// 256 open files every handle is closed first.
    pub fn region(&mut self, world_dir: &Path, cx: i32, cz: i32) -> io::Result<&mut RegionFile> {
        let path = region_path(world_dir, cx, cz);
        if !self.regions.contains_key(&path) {
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir)?;
            }
            if self.regions.len() >= MAX_OPEN_REGIONS {
                self.clear();
            }
            let region = RegionFile::open(path.clone())?;
            self.regions.insert(path.clone(), region);
        }
        Ok(self.regions.get_mut(&path).expect("inserted above"))
    }

    /// `getChunkInputStream` + `CompressedStreamTools.read` for world chunk `(cx, cz)`.
    pub fn read_chunk_nbt(
        &mut self,
        world_dir: &Path,
        cx: i32,
        cz: i32,
    ) -> Result<Option<NbtCompound>, NbtError> {
        self.region(world_dir, cx, cz)?
            .read_chunk_nbt(cx & 31, cz & 31)
    }

    /// `getChunkOutputStream` + write for world chunk `(cx, cz)`.
    pub fn write_chunk_nbt(
        &mut self,
        world_dir: &Path,
        cx: i32,
        cz: i32,
        compound: &NbtCompound,
    ) -> Result<WriteOutcome, NbtError> {
        let outcome =
            self.region(world_dir, cx, cz)?
                .write_chunk_nbt(cx & 31, cz & 31, compound)?;
        if outcome == WriteOutcome::TooLarge {
            warn!(
                "chunk ({cx}, {cz}) is too large to save (>= 1 MiB compressed); vanilla drops it too"
            );
        }
        Ok(outcome)
    }

    /// `clearRegionFileReferences`: closes every open file.
    pub fn clear(&mut self) {
        for (_, mut region) in self.regions.drain() {
            if let Err(e) = region.sync() {
                warn!("failed to flush {}: {e}", region.path().display());
            }
        }
    }

    /// Number of open region files.
    #[must_use]
    pub fn open_count(&self) -> usize {
        self.regions.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::nbt::Tag;

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mc-region-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn new_file_has_two_header_sectors() {
        let path = temp_path("r.0.0.mca");
        let r = RegionFile::open(&path).unwrap();
        assert_eq!(r.sector_count(), 2);
        assert_eq!(fs::metadata(&path).unwrap().len(), 8192);
    }

    #[test]
    fn allocation_reuse_and_growth() {
        let path = temp_path("r.0.0.mca");
        let mut r = RegionFile::open(&path).unwrap();
        assert_eq!(
            r.write_raw_at(0, 0, &[1; 100], 7).unwrap(),
            WriteOutcome::Written
        );
        assert_eq!(r.offset(0, 0), (2 << 8) | 1);
        r.write_raw_at(1, 0, &[2; 5000], 7).unwrap();
        assert_eq!(r.offset(1, 0), (3 << 8) | 2);
        // Same size: rewritten in place.
        r.write_raw_at(0, 0, &[3; 200], 7).unwrap();
        assert_eq!(r.offset(0, 0), (2 << 8) | 1);
        // Growing chunk 0 frees sector 2 and appends.
        r.write_raw_at(0, 0, &[4; 9000], 7).unwrap();
        assert_eq!(r.offset(0, 0), (5 << 8) | 3);
        // A one-sector chunk takes the freed sector 2 (first fit).
        r.write_raw_at(2, 0, &[5; 10], 7).unwrap();
        assert_eq!(r.offset(2, 0), (2 << 8) | 1);
        assert_eq!(r.sector_count(), 8);
        assert_eq!(r.timestamp(2, 0), 7);
        // Exactly 255 sectors' worth is refused.
        let huge = vec![0; 255 * SECTOR_BYTES];
        assert_eq!(
            r.write_raw_at(3, 0, &huge, 7).unwrap(),
            WriteOutcome::TooLarge
        );
        assert!(!r.is_chunk_saved(3, 0));
        assert!(r.write_raw_at(32, 0, &[0], 7).is_err());

        // Reopen: the allocation table is rebuilt from the offsets.
        drop(r);
        let r = RegionFile::open(&path).unwrap();
        assert_eq!(r.offset(0, 0), (5 << 8) | 3);
        assert_eq!(
            r.sector_free,
            vec![false, false, false, false, false, false, false, false]
        );
    }

    #[test]
    fn nbt_round_trip_and_unaligned_file() {
        let path = temp_path("r.-1.2.mca");
        let mut compound = NbtCompound::new();
        let mut level = NbtCompound::new();
        level.insert("xPos", Tag::Int(-5));
        compound.insert("Level", Tag::Compound(level));
        {
            let mut r = RegionFile::open(&path).unwrap();
            r.write_chunk_nbt(27, 1, &compound).unwrap();
            assert_eq!(r.read_chunk_nbt(27, 1).unwrap(), Some(compound.clone()));
            assert_eq!(r.read_chunk_nbt(0, 0).unwrap(), None);
        }
        // Append a stray byte: the file is padded at the end, data survives.
        OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(&[9])
            .unwrap();
        let mut r = RegionFile::open(&path).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().len() % SECTOR_BYTES as u64, 0);
        assert_eq!(r.read_chunk_nbt(27, 1).unwrap(), Some(compound));
    }

    #[test]
    fn corrupt_headers_do_not_panic() {
        // A file holding only the offset table.
        let path = temp_path("r.0.0.mca");
        let mut table = vec![0u8; SECTOR_BYTES];
        table[..4].copy_from_slice(&(-256i32).to_be_bytes()); // negative start
        table[4..8].copy_from_slice(&((1 << 8) | 1i32).to_be_bytes()); // the timestamp table
        table[8..12].copy_from_slice(&((900 << 8) | 1i32).to_be_bytes()); // past EOF
        fs::write(&path, &table).unwrap();
        let mut r = RegionFile::open(&path).unwrap();
        assert_eq!(r.sector_count(), 2);
        assert_eq!(fs::metadata(&path).unwrap().len(), 2 * SECTOR_BYTES as u64);
        for x in 0..3 {
            assert_eq!(r.read_chunk(x, 0).unwrap(), None);
            r.write_raw_at(x, 0, &[1, 2, 3], 1).unwrap();
        }
        assert_eq!(
            [r.offset(0, 0), r.offset(1, 0), r.offset(2, 0)],
            [(2 << 8) | 1, (3 << 8) | 1, (4 << 8) | 1]
        );
        assert_eq!(r.timestamp(0, 0), 1, "timestamp table intact");
    }

    #[test]
    fn decompression_is_bounded() {
        let path = temp_path("r.0.0.mca");
        let mut r = RegionFile::open(&path).unwrap();
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::best());
        enc.write_all(&vec![0u8; 2 << 20]).unwrap();
        let bomb = enc.finish().unwrap();
        r.write_raw_at(0, 0, &bomb, 0).unwrap();
        assert!(r.read_chunk_limited(0, 0, 1 << 20).is_err());
        assert_eq!(
            r.read_chunk_limited(0, 0, 2 << 20)
                .unwrap()
                .map(|v| v.len()),
            Some(2 << 20)
        );
    }

    #[test]
    fn cache_paths_and_eviction() {
        let dir = temp_path("world");
        assert_eq!(
            region_path(&dir, -1, 33),
            dir.join("region").join("r.-1.1.mca")
        );
        let mut cache = RegionFileCache::new();
        for i in 0..MAX_OPEN_REGIONS as i32 {
            cache.region(&dir, i * 32, 0).unwrap();
        }
        assert_eq!(cache.open_count(), MAX_OPEN_REGIONS);
        cache.region(&dir, -32, 0).unwrap();
        assert_eq!(cache.open_count(), 1, "everything is closed at the cap");
        let mut c = NbtCompound::new();
        c.insert("a", Tag::Byte(1));
        cache.write_chunk_nbt(&dir, -33, 70, &c).unwrap();
        assert_eq!(cache.read_chunk_nbt(&dir, -33, 70).unwrap(), Some(c));
    }
}
