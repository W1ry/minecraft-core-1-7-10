//! Binary NBT reader/writer (`NBTBase.read/write`, `CompressedStreamTools.func_152456_a`).

use std::io::{self, Read, Write};

use super::mutf8::{read_utf, write_utf};
use super::{NBT_TYPES, NbtCompound, NbtList, Tag, tag_id};

/// `PacketBuffer.readNBTTagCompoundFromBuffer` limit: `new NBTSizeTracker(2097152L)`.
pub const NETWORK_NBT_LIMIT: i64 = 2_097_152;

/// Maximum nesting depth accepted by `NBTTagCompound.read` / `NBTTagList.read`.
const MAX_DEPTH: u32 = 512;

/// Errors raised while reading or writing NBT.
#[derive(Debug, thiserror::Error)]
pub enum NbtError {
    /// Underlying I/O failure, including truncated input and malformed
    /// modified UTF-8 (`UTFDataFormatException`).
    #[error("NBT I/O error: {0}")]
    Io(#[from] io::Error),
    /// `NBTSizeTracker` limit exceeded.
    #[error(
        "Tried to read NBT tag that was too big; tried to allocate: {read}bytes where max allowed: {allowed}"
    )]
    TooBig { read: i64, allowed: i64 },
    /// Compound/list nesting deeper than 512.
    #[error("Tried to read NBT tag with too high complexity, depth > 512")]
    TooDeep,
    /// A type id outside `0..=11` (Java: `NullPointerException`).
    #[error("Unknown NBT tag type {0}")]
    UnknownTagType(u8),
    /// The root tag is not a compound.
    #[error("Root tag must be a named compound tag")]
    RootNotCompound,
    /// Negative array length (Java: `NegativeArraySizeException`).
    #[error("Negative NBT array length {0}")]
    NegativeLength(i32),
    /// Typed getter found a tag of another type (Java: `ReportedException`
    /// "Reading NBT data" / "Corrupt NBT tag").
    #[error("Corrupt NBT tag \"{key}\": found {found}, expected {expected}")]
    CorruptTag {
        key: String,
        found: &'static str,
        expected: &'static str,
    },
}

impl NbtError {
    pub(crate) fn corrupt_tag(key: &str, found: u8, expected: u8) -> Self {
        let name = |id: u8| NBT_TYPES.get(id as usize).copied().unwrap_or("UNKNOWN");
        NbtError::CorruptTag {
            key: key.to_owned(),
            found: name(found),
            expected: name(expected),
        }
    }
}

/// `NBTSizeTracker`: accounts for `bits / 8` bytes per `addSpaceRead(bits)`.
#[derive(Debug, Clone)]
pub struct NbtSizeTracker {
    allowed: i64,
    read: i64,
    infinite: bool,
}

impl NbtSizeTracker {
    /// `new NBTSizeTracker(limit)` (limit in bytes).
    pub fn new(limit: i64) -> Self {
        Self {
            allowed: limit,
            read: 0,
            infinite: false,
        }
    }

    /// `NBTSizeTracker.INFINITE`: never fails (used for files).
    pub fn infinite() -> Self {
        Self {
            allowed: 0,
            read: 0,
            infinite: true,
        }
    }

    /// `addSpaceRead(bits)`: adds `bits / 8` and fails once the total exceeds
    /// the limit.
    pub fn add_space_read(&mut self, bits: i64) -> Result<(), NbtError> {
        if self.infinite {
            return Ok(());
        }
        self.read = self.read.wrapping_add(bits / 8);
        if self.read > self.allowed {
            return Err(NbtError::TooBig {
                read: self.read,
                allowed: self.allowed,
            });
        }
        Ok(())
    }

    /// Bytes accounted so far.
    pub fn space_read(&self) -> i64 {
        self.read
    }
}

/// Reads a named root tag and requires it to be a compound
/// (`CompressedStreamTools.func_152456_a`). The root name is discarded.
pub fn read_root<R: Read + ?Sized>(
    r: &mut R,
    tracker: &mut NbtSizeTracker,
) -> Result<NbtCompound, NbtError> {
    let ty = read_u8(r)?;
    if ty == tag_id::END {
        return Err(NbtError::RootNotCompound);
    }
    read_utf(r)?;
    match read_payload(r, ty, 0, tracker)? {
        Tag::Compound(c) => Ok(c),
        _ => Err(NbtError::RootNotCompound),
    }
}

/// Writes `compound` as a root tag with an empty name (`CompressedStreamTools.writeTag`).
pub fn write_root<W: Write + ?Sized>(w: &mut W, compound: &NbtCompound) -> Result<(), NbtError> {
    w.write_all(&[tag_id::COMPOUND])?;
    write_utf(w, "")?;
    write_compound(w, compound)
}

/// A container being filled by the iterative reader.
enum Frame {
    Compound {
        compound: NbtCompound,
        /// Key of the child container currently being read.
        pending_key: Option<String>,
        depth: u32,
    },
    List {
        elem_type: u8,
        remaining: i32,
        tags: Vec<Tag>,
        depth: u32,
    },
}

/// Opens a compound or list at `depth`, performing Java's entry checks in
/// order: depth limit, then (lists only) `addSpaceRead(8)` and the header.
fn open_frame<R: Read + ?Sized>(
    r: &mut R,
    ty: u8,
    depth: u32,
    tracker: &mut NbtSizeTracker,
) -> Result<Frame, NbtError> {
    if depth > MAX_DEPTH {
        return Err(NbtError::TooDeep);
    }
    if ty == tag_id::COMPOUND {
        return Ok(Frame::Compound {
            compound: NbtCompound::new(),
            pending_key: None,
            depth,
        });
    }
    tracker.add_space_read(8)?;
    let elem_type = read_u8(r)?;
    let count = i32::from_be_bytes(read_array(r)?);
    Ok(Frame::List {
        elem_type,
        remaining: count.max(0),
        tags: Vec::new(),
        depth,
    })
}

fn is_container(ty: u8) -> bool {
    ty == tag_id::COMPOUND || ty == tag_id::LIST
}

/// Reads the payload of a tag of type `ty` at nesting `depth`.
///
/// Containers are read with an explicit stack rather than recursion, so the
/// full 512-level nesting that vanilla accepts cannot overflow the thread
/// stack of a network worker.
fn read_payload<R: Read + ?Sized>(
    r: &mut R,
    ty: u8,
    depth: u32,
    tracker: &mut NbtSizeTracker,
) -> Result<Tag, NbtError> {
    if !is_container(ty) {
        return read_leaf(r, ty, tracker);
    }
    let mut stack = vec![open_frame(r, ty, depth, tracker)?];
    loop {
        let top = stack
            .last_mut()
            .expect("stack is non-empty inside the loop");
        // Either read the next child (pushing a frame for containers) or
        // finish the current container.
        let finished: Tag = match top {
            Frame::Compound {
                compound,
                pending_key,
                depth,
            } => {
                let entry_type = read_u8(r)?;
                if entry_type == tag_id::END {
                    Tag::Compound(std::mem::take(compound))
                } else {
                    let key = read_utf(r)?;
                    tracker.add_space_read(16 * key.utf16_len as i64)?;
                    if entry_type > tag_id::INT_ARRAY {
                        return Err(NbtError::UnknownTagType(entry_type));
                    }
                    if is_container(entry_type) {
                        *pending_key = Some(key.text);
                        let child_depth = *depth + 1;
                        let frame = open_frame(r, entry_type, child_depth, tracker)?;
                        stack.push(frame);
                    } else {
                        let value = read_leaf(r, entry_type, tracker)?;
                        compound.insert(key.text, value);
                    }
                    continue;
                }
            }
            Frame::List {
                elem_type,
                remaining,
                tags,
                depth,
            } => {
                if *remaining == 0 {
                    Tag::List(NbtList::from_raw(*elem_type, std::mem::take(tags)))
                } else {
                    *remaining -= 1;
                    let elem_type = *elem_type;
                    if elem_type > tag_id::INT_ARRAY {
                        return Err(NbtError::UnknownTagType(elem_type));
                    }
                    if is_container(elem_type) {
                        let child_depth = *depth + 1;
                        let frame = open_frame(r, elem_type, child_depth, tracker)?;
                        stack.push(frame);
                    } else {
                        tags.push(read_leaf(r, elem_type, tracker)?);
                    }
                    continue;
                }
            }
        };
        stack.pop();
        match stack.last_mut() {
            None => return Ok(finished),
            Some(Frame::Compound {
                compound,
                pending_key,
                ..
            }) => {
                let key = pending_key
                    .take()
                    .expect("a child container always records its key");
                compound.insert(key, finished);
            }
            Some(Frame::List { tags, .. }) => tags.push(finished),
        }
    }
}

/// Reads a non-container payload.
fn read_leaf<R: Read + ?Sized>(
    r: &mut R,
    ty: u8,
    tracker: &mut NbtSizeTracker,
) -> Result<Tag, NbtError> {
    Ok(match ty {
        tag_id::END => Tag::End,
        tag_id::BYTE => {
            tracker.add_space_read(8)?;
            Tag::Byte(read_u8(r)? as i8)
        }
        tag_id::SHORT => {
            tracker.add_space_read(16)?;
            Tag::Short(i16::from_be_bytes(read_array(r)?))
        }
        tag_id::INT => {
            tracker.add_space_read(32)?;
            Tag::Int(i32::from_be_bytes(read_array(r)?))
        }
        tag_id::LONG => {
            tracker.add_space_read(64)?;
            Tag::Long(i64::from_be_bytes(read_array(r)?))
        }
        tag_id::FLOAT => {
            tracker.add_space_read(32)?;
            Tag::Float(f32::from_be_bytes(read_array(r)?))
        }
        tag_id::DOUBLE => {
            tracker.add_space_read(64)?;
            Tag::Double(f64::from_be_bytes(read_array(r)?))
        }
        tag_id::BYTE_ARRAY => {
            let len = i32::from_be_bytes(read_array(r)?);
            // Java computes `8 * len` in 32-bit arithmetic before widening.
            tracker.add_space_read(8_i32.wrapping_mul(len) as i64)?;
            Tag::ByteArray(read_bytes(r, len)?)
        }
        tag_id::STRING => {
            let s = read_utf(r)?;
            tracker.add_space_read(16 * s.utf16_len as i64)?;
            Tag::String(s.text)
        }
        tag_id::INT_ARRAY => {
            let len = i32::from_be_bytes(read_array(r)?);
            tracker.add_space_read(32_i32.wrapping_mul(len) as i64)?;
            if len < 0 {
                return Err(NbtError::NegativeLength(len));
            }
            let bytes = read_exact_len(r, len as u64 * 4)?;
            Tag::IntArray(
                bytes
                    .chunks_exact(4)
                    .map(|c| i32::from_be_bytes([c[0], c[1], c[2], c[3]]))
                    .collect(),
            )
        }
        other => return Err(NbtError::UnknownTagType(other)),
    })
}

fn read_u8<R: Read + ?Sized>(r: &mut R) -> Result<u8, NbtError> {
    Ok(read_array::<R, 1>(r)?[0])
}

fn read_array<R: Read + ?Sized, const N: usize>(r: &mut R) -> Result<[u8; N], NbtError> {
    let mut buf = [0_u8; N];
    r.read_exact(&mut buf)?;
    Ok(buf)
}

/// Reads exactly `len` bytes without trusting `len` for the up-front
/// allocation (the buffer grows only as data actually arrives).
fn read_bytes<R: Read + ?Sized>(r: &mut R, len: i32) -> Result<Vec<u8>, NbtError> {
    if len < 0 {
        return Err(NbtError::NegativeLength(len));
    }
    read_exact_len(r, len as u64)
}

fn read_exact_len<R: Read + ?Sized>(r: &mut R, len: u64) -> Result<Vec<u8>, NbtError> {
    let mut buf = Vec::with_capacity(len.min(64 * 1024) as usize);
    r.take(len).read_to_end(&mut buf)?;
    if buf.len() as u64 != len {
        return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
    }
    Ok(buf)
}

fn write_payload<W: Write + ?Sized>(w: &mut W, tag: &Tag) -> Result<(), NbtError> {
    match tag {
        Tag::End => {}
        Tag::Byte(v) => w.write_all(&v.to_be_bytes())?,
        Tag::Short(v) => w.write_all(&v.to_be_bytes())?,
        Tag::Int(v) => w.write_all(&v.to_be_bytes())?,
        Tag::Long(v) => w.write_all(&v.to_be_bytes())?,
        Tag::Float(v) => w.write_all(&v.to_be_bytes())?,
        Tag::Double(v) => w.write_all(&v.to_be_bytes())?,
        Tag::ByteArray(v) => {
            w.write_all(&array_len(v.len())?.to_be_bytes())?;
            w.write_all(v)?;
        }
        Tag::String(s) => write_utf(w, s)?,
        Tag::List(list) => {
            w.write_all(&[list.write_type()])?;
            w.write_all(&array_len(list.len())?.to_be_bytes())?;
            for t in list {
                write_payload(w, t)?;
            }
        }
        Tag::Compound(c) => write_compound(w, c)?,
        Tag::IntArray(v) => {
            w.write_all(&array_len(v.len())?.to_be_bytes())?;
            let mut buf = Vec::with_capacity(v.len() * 4);
            for i in v {
                buf.extend_from_slice(&i.to_be_bytes());
            }
            w.write_all(&buf)?;
        }
    }
    Ok(())
}

fn write_compound<W: Write + ?Sized>(w: &mut W, c: &NbtCompound) -> Result<(), NbtError> {
    for (key, tag) in c {
        w.write_all(&[tag.id()])?;
        if tag.id() != tag_id::END {
            write_utf(w, key)?;
            write_payload(w, tag)?;
        }
    }
    w.write_all(&[tag_id::END])?;
    Ok(())
}

fn array_len(len: usize) -> Result<i32, NbtError> {
    i32::try_from(len).map_err(|_| {
        NbtError::Io(io::Error::new(
            io::ErrorKind::InvalidInput,
            "NBT array longer than i32::MAX",
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(c: &NbtCompound) -> NbtCompound {
        let mut buf = Vec::new();
        write_root(&mut buf, c).expect("write");
        read_root(&mut buf.as_slice(), &mut NbtSizeTracker::infinite()).expect("read")
    }

    #[test]
    fn golden_size_tracker_quirk() {
        let mut ok = NbtSizeTracker::new(NETWORK_NBT_LIMIT);
        assert!(ok.add_space_read(16_777_216).is_ok());
        let mut too_big = NbtSizeTracker::new(NETWORK_NBT_LIMIT);
        assert!(matches!(
            too_big.add_space_read(16_777_224),
            Err(NbtError::TooBig {
                read: 2_097_153,
                allowed: 2_097_152
            })
        ));
        assert!(NbtSizeTracker::infinite().add_space_read(i64::MAX).is_ok());
    }

    #[test]
    fn simple_compound_bytes() {
        let mut c = NbtCompound::new();
        c.set_short("s", 0x0102);
        let mut buf = Vec::new();
        write_root(&mut buf, &c).expect("write");
        assert_eq!(
            buf,
            [0x0a, 0x00, 0x00, 0x02, 0x00, 0x01, b's', 0x01, 0x02, 0x00]
        );
    }

    #[test]
    fn all_tag_types_round_trip() {
        let mut list = NbtList::new();
        list.push(Tag::String("a".into()));
        list.push(Tag::String("§b".into()));
        let mut nested = NbtCompound::new();
        nested.set_double("d", -0.5);
        let mut c = NbtCompound::new();
        c.set_byte("b", -1);
        c.set_short("s", -2);
        c.set_int("i", -3);
        c.set_long("l", i64::MIN);
        c.set_float("f", 1.5);
        c.set_double("d", f64::MAX);
        c.set_byte_array("ba", vec![0, 255, 7]);
        c.set_string("str", "\0日😀");
        c.set_list("list", list);
        c.set_compound("c", nested);
        c.set_int_array("ia", vec![i32::MIN, 0, i32::MAX]);
        c.set_list("empty", NbtList::new());
        let back = roundtrip(&c);
        assert_eq!(back, c);
        assert_eq!(
            back.keys().cloned().collect::<Vec<_>>(),
            c.keys().cloned().collect::<Vec<_>>()
        );
    }

    #[test]
    fn rejects_bad_roots_and_types() {
        let mut t = NbtSizeTracker::infinite();
        assert!(matches!(
            read_root(&mut &[0u8][..], &mut t),
            Err(NbtError::RootNotCompound)
        ));
        assert!(matches!(
            read_root(&mut &[3u8, 0, 0, 0, 0, 0, 1][..], &mut t),
            Err(NbtError::RootNotCompound)
        ));
        assert!(matches!(
            read_root(&mut &[12u8, 0, 0][..], &mut t),
            Err(NbtError::UnknownTagType(12))
        ));
        // Compound entry with unknown type 12.
        assert!(matches!(
            read_root(&mut &[10u8, 0, 0, 12, 0, 1, b'k'][..], &mut t),
            Err(NbtError::UnknownTagType(12))
        ));
    }

    #[test]
    fn negative_and_truncated_arrays_fail_without_huge_allocation() {
        let mut t = NbtSizeTracker::infinite();
        let neg = [10u8, 0, 0, 7, 0, 1, b'a', 0xff, 0xff, 0xff, 0xff];
        assert!(matches!(
            read_root(&mut &neg[..], &mut t),
            Err(NbtError::NegativeLength(-1))
        ));
        let huge = [10u8, 0, 0, 7, 0, 1, b'a', 0x7f, 0xff, 0xff, 0xff, 1, 2];
        assert!(matches!(
            read_root(&mut &huge[..], &mut t),
            Err(NbtError::Io(_))
        ));
        let huge_ints = [10u8, 0, 0, 11, 0, 1, b'a', 0x7f, 0xff, 0xff, 0xff, 1, 2];
        assert!(matches!(
            read_root(&mut &huge_ints[..], &mut t),
            Err(NbtError::Io(_))
        ));
    }

    #[test]
    fn list_of_end_tags_and_negative_count() {
        let mut t = NbtSizeTracker::infinite();
        // List "l": element type END, count 3 -> three End tags, no payload bytes.
        let data = [10u8, 0, 0, 9, 0, 1, b'l', 0, 0, 0, 0, 3, 0];
        let c = read_root(&mut &data[..], &mut t).expect("valid");
        assert_eq!(c.get_list("l", tag_id::END).len(), 3);
        // Negative count reads as an empty list that remembers its type.
        let data = [10u8, 0, 0, 9, 0, 1, b'l', 3, 0xff, 0xff, 0xff, 0xff, 0];
        let c = read_root(&mut &data[..], &mut t).expect("valid");
        match c.get("l") {
            Some(Tag::List(l)) => assert_eq!((l.len(), l.tag_type()), (0, tag_id::INT)),
            other => panic!("expected list, got {other:?}"),
        }
    }

    #[test]
    fn depth_limit() {
        // Root compound (depth 0) wrapping 513 nested compounds named "".
        let mut data = vec![10u8, 0, 0];
        for _ in 0..513 {
            data.extend_from_slice(&[10, 0, 0]);
        }
        data.extend(std::iter::repeat_n(0u8, 514));
        let mut t = NbtSizeTracker::infinite();
        assert!(matches!(
            read_root(&mut data.as_slice(), &mut t),
            Err(NbtError::TooDeep)
        ));
        // 512 nested compounds are still accepted.
        let mut data = vec![10u8, 0, 0];
        for _ in 0..512 {
            data.extend_from_slice(&[10, 0, 0]);
        }
        data.extend(std::iter::repeat_n(0u8, 513));
        let deep = read_root(&mut data.as_slice(), &mut t).expect("512 levels are allowed");
        // Writing, comparing, cloning and dropping the deepest legal tree
        // must not overflow the stack either.
        let mut out = Vec::new();
        write_root(&mut out, &deep).expect("write");
        assert_eq!(out, data);
        assert_eq!(deep.clone(), deep);
        // Lists count toward depth the same way.
        let mut lists = vec![10u8, 0, 0, 9, 0, 1, b'l'];
        for _ in 0..511 {
            lists.extend_from_slice(&[9, 0, 0, 0, 1]);
        }
        lists.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        assert!(read_root(&mut lists.as_slice(), &mut t).is_ok());
    }

    #[test]
    fn tracker_counts_keys_and_strings_in_utf16_units() {
        // {"ab": "日😀"} => key 2 units * 16 bits, string 3 units * 16 bits.
        let mut c = NbtCompound::new();
        c.set_string("ab", "日😀");
        let mut buf = Vec::new();
        write_root(&mut buf, &c).expect("write");
        let mut t = NbtSizeTracker::new(NETWORK_NBT_LIMIT);
        read_root(&mut buf.as_slice(), &mut t).expect("read");
        assert_eq!(t.space_read(), (2 * 16 + 3 * 16) / 8);
    }
}
