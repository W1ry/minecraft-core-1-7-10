//! `net.minecraft.nbt.CompressedStreamTools`: GZIP and plain NBT streams/files.

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use flate2::read::MultiGzDecoder;
use flate2::{Compression, GzBuilder};

use super::NbtCompound;
use super::io::{NbtError, NbtSizeTracker, read_root, write_root};

/// GZIP header `OS` byte written by `java.util.zip.GZIPOutputStream` (`0`).
const JAVA_GZIP_OS: u8 = 0;

fn gzip_writer<W: Write>(w: W) -> flate2::write::GzEncoder<W> {
    GzBuilder::new()
        .operating_system(JAVA_GZIP_OS)
        .write(w, Compression::default())
}

/// `readCompressed(InputStream)`: GZIP-compressed root compound, no size limit.
pub fn read_compressed<R: Read>(r: R) -> Result<NbtCompound, NbtError> {
    let mut reader = BufReader::new(MultiGzDecoder::new(r));
    read_root(&mut reader, &mut NbtSizeTracker::infinite())
}

/// `writeCompressed(NBTTagCompound, OutputStream)`.
pub fn write_compressed<W: Write>(compound: &NbtCompound, w: W) -> Result<(), NbtError> {
    let mut gz = gzip_writer(BufWriter::new(w));
    write_root(&mut gz, compound)?;
    gz.finish()?.flush()?;
    Ok(())
}

/// `decompress(byte[], NBTSizeTracker)`: GZIP bytes (e.g. from a packet) with
/// an explicit size limit.
pub fn decompress(bytes: &[u8], tracker: &mut NbtSizeTracker) -> Result<NbtCompound, NbtError> {
    let mut reader = BufReader::new(MultiGzDecoder::new(bytes));
    read_root(&mut reader, tracker)
}

/// `compress(NBTTagCompound)`: GZIP bytes.
pub fn compress(compound: &NbtCompound) -> Result<Vec<u8>, NbtError> {
    let mut gz = gzip_writer(Vec::new());
    write_root(&mut gz, compound)?;
    Ok(gz.finish()?)
}

/// `read(DataInputStream)`: uncompressed root compound, no size limit.
pub fn read<R: Read>(r: R) -> Result<NbtCompound, NbtError> {
    read_with_tracker(r, &mut NbtSizeTracker::infinite())
}

/// `func_152456_a(DataInput, NBTSizeTracker)`: uncompressed with a limit.
pub fn read_with_tracker<R: Read>(
    r: R,
    tracker: &mut NbtSizeTracker,
) -> Result<NbtCompound, NbtError> {
    read_root(&mut BufReader::new(r), tracker)
}

/// `write(NBTTagCompound, DataOutput)`: uncompressed.
pub fn write<W: Write>(compound: &NbtCompound, w: W) -> Result<(), NbtError> {
    let mut w = BufWriter::new(w);
    write_root(&mut w, compound)?;
    w.flush()?;
    Ok(())
}

/// `write(NBTTagCompound, File)`: uncompressed file.
pub fn write_file(compound: &NbtCompound, path: &Path) -> Result<(), NbtError> {
    write(compound, File::create(path)?)
}

/// `read(File)`: uncompressed file; `Ok(None)` when the file does not exist.
pub fn read_file(path: &Path) -> Result<Option<NbtCompound>, NbtError> {
    match File::open(path) {
        Ok(f) => read(f).map(Some),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// `safeWrite(NBTTagCompound, File)`: writes `<path>_tmp`, removes the old
/// file, then renames the temporary file into place.
pub fn safe_write(compound: &NbtCompound, path: &Path) -> Result<(), NbtError> {
    let mut tmp = PathBuf::from(path.as_os_str());
    tmp.as_mut_os_string().push("_tmp");
    if tmp.exists() {
        fs::remove_file(&tmp)?;
    }
    write_file(compound, &tmp)?;
    if path.exists() {
        fs::remove_file(path)?;
    }
    if path.exists() {
        return Err(io::Error::other(format!("Failed to delete {}", path.display())).into());
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> NbtCompound {
        let mut c = NbtCompound::new();
        c.set_string("name", "Steve");
        c.set_int("x", 1);
        c
    }

    #[test]
    fn gzip_round_trip_and_java_header() {
        let bytes = compress(&sample()).expect("compress");
        assert_eq!(
            &bytes[..10],
            &[0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, JAVA_GZIP_OS]
        );
        let back = decompress(&bytes, &mut NbtSizeTracker::new(2_097_152)).expect("decompress");
        assert_eq!(back, sample());
        assert_eq!(read_compressed(bytes.as_slice()).expect("read"), sample());

        let mut streamed = Vec::new();
        write_compressed(&sample(), &mut streamed).expect("write");
        assert_eq!(
            read_compressed(streamed.as_slice()).expect("read"),
            sample()
        );
    }

    #[test]
    fn decompress_honours_tracker_limit() {
        let mut c = NbtCompound::new();
        c.set_byte_array("big", vec![0; 4096]);
        let bytes = compress(&c).expect("compress");
        assert!(matches!(
            decompress(&bytes, &mut NbtSizeTracker::new(1024)),
            Err(NbtError::TooBig { .. })
        ));
    }

    #[test]
    fn file_helpers() {
        let dir = std::env::temp_dir().join(format!("mc-core-nbt-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("level.dat");
        assert!(read_file(&path).expect("missing is ok").is_none());
        safe_write(&sample(), &path).expect("first write");
        let mut updated = sample();
        updated.set_int("x", 2);
        safe_write(&updated, &path).expect("overwrite");
        assert_eq!(read_file(&path).expect("read"), Some(updated));
        assert!(!dir.join("level.dat_tmp").exists());

        let mut plain = Vec::new();
        write(&sample(), &mut plain).expect("write");
        assert_eq!(read(plain.as_slice()).expect("read"), sample());
        fs::remove_dir_all(&dir).expect("cleanup");
    }
}
