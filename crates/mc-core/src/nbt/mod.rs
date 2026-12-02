//! Binary NBT (`net.minecraft.nbt.*`).
//!
//! [`Tag`] mirrors the twelve `NBTBase` subclasses; [`NbtCompound`] and
//! [`NbtList`] reproduce the lenient Java getters (missing or mistyped keys
//! return defaults instead of failing). Compounds keep insertion order, so a
//! read-then-write round trip reproduces the input bytes exactly.
//!
//! Parity note: Java's `NBTTagCompound` is backed by a `HashMap`, so vanilla
//! writes compound entries in hash order. Readers never depend on entry
//! order, so files and packets written here are fully compatible; only
//! byte-for-byte equality with a vanilla-*written* compound differs.

mod compressed;
mod io;
pub mod mutf8;

pub use compressed::{
    compress, decompress, read, read_compressed, read_file, read_with_tracker, safe_write, write,
    write_compressed, write_file,
};
pub use io::{NETWORK_NBT_LIMIT, NbtError, NbtSizeTracker, read_root, write_root};

use std::fmt;

use indexmap::IndexMap;
use rustc_hash::FxBuildHasher;

use crate::java_fmt::{double_to_string, float_to_string};
use crate::math::{floor_double, floor_float};

/// Tag type ids (`NBTBase.getId()`).
pub mod tag_id {
    pub const END: u8 = 0;
    pub const BYTE: u8 = 1;
    pub const SHORT: u8 = 2;
    pub const INT: u8 = 3;
    pub const LONG: u8 = 4;
    pub const FLOAT: u8 = 5;
    pub const DOUBLE: u8 = 6;
    pub const BYTE_ARRAY: u8 = 7;
    pub const STRING: u8 = 8;
    pub const LIST: u8 = 9;
    pub const COMPOUND: u8 = 10;
    pub const INT_ARRAY: u8 = 11;
    /// Wildcard accepted by `NBTTagCompound.hasKey(key, 99)`: any numeric tag.
    pub const ANY_NUMERIC: u8 = 99;
}

/// `NBTBase.NBT_TYPES`: names used in crash reports.
pub const NBT_TYPES: [&str; 12] = [
    "END", "BYTE", "SHORT", "INT", "LONG", "FLOAT", "DOUBLE", "BYTE[]", "STRING", "LIST",
    "COMPOUND", "INT[]",
];

/// One NBT value.
#[derive(Debug, Clone, PartialEq)]
pub enum Tag {
    /// `NBTTagEnd` (only meaningful inside lists of element type 0).
    End,
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    /// Raw bytes; Java's signed `byte[]` reinterpreted as `u8`.
    ByteArray(Vec<u8>),
    String(String),
    List(NbtList),
    Compound(NbtCompound),
    IntArray(Vec<i32>),
}

impl Tag {
    /// `getId()`.
    pub fn id(&self) -> u8 {
        match self {
            Tag::End => tag_id::END,
            Tag::Byte(_) => tag_id::BYTE,
            Tag::Short(_) => tag_id::SHORT,
            Tag::Int(_) => tag_id::INT,
            Tag::Long(_) => tag_id::LONG,
            Tag::Float(_) => tag_id::FLOAT,
            Tag::Double(_) => tag_id::DOUBLE,
            Tag::ByteArray(_) => tag_id::BYTE_ARRAY,
            Tag::String(_) => tag_id::STRING,
            Tag::List(_) => tag_id::LIST,
            Tag::Compound(_) => tag_id::COMPOUND,
            Tag::IntArray(_) => tag_id::INT_ARRAY,
        }
    }

    /// `true` for `NBTPrimitive` subclasses (byte through double).
    pub fn is_primitive(&self) -> bool {
        (tag_id::BYTE..=tag_id::DOUBLE).contains(&self.id())
    }

    /// `NBTPrimitive.getLong()`; `None` for non-primitive tags.
    pub fn as_long(&self) -> Option<i64> {
        Some(match *self {
            Tag::Byte(v) => v as i64,
            Tag::Short(v) => v as i64,
            Tag::Int(v) => v as i64,
            Tag::Long(v) => v,
            Tag::Float(v) => v as i64,
            Tag::Double(v) => v.floor() as i64,
            _ => return None,
        })
    }

    /// `NBTPrimitive.getInt()` (floats and doubles are floored).
    pub fn as_int(&self) -> Option<i32> {
        Some(match *self {
            Tag::Byte(v) => v as i32,
            Tag::Short(v) => v as i32,
            Tag::Int(v) => v,
            Tag::Long(v) => v as i32,
            Tag::Float(v) => floor_float(v),
            Tag::Double(v) => floor_double(v),
            _ => return None,
        })
    }

    /// `NBTPrimitive.getShort()` (low 16 bits of the integer value).
    pub fn as_short(&self) -> Option<i16> {
        Some(match *self {
            Tag::Byte(v) => v as i16,
            Tag::Short(v) => v,
            Tag::Long(v) => v as i16,
            _ => self.as_int()? as i16,
        })
    }

    /// `NBTPrimitive.getByte()` (low 8 bits of the integer value).
    pub fn as_byte(&self) -> Option<i8> {
        Some(match *self {
            Tag::Byte(v) => v,
            Tag::Long(v) => v as i8,
            _ => self.as_int()? as i8,
        })
    }

    /// `NBTPrimitive.getDouble()`.
    pub fn as_double(&self) -> Option<f64> {
        Some(match *self {
            Tag::Byte(v) => v as f64,
            Tag::Short(v) => v as f64,
            Tag::Int(v) => v as f64,
            Tag::Long(v) => v as f64,
            Tag::Float(v) => v as f64,
            Tag::Double(v) => v,
            _ => return None,
        })
    }

    /// `NBTPrimitive.getFloat()`.
    pub fn as_float(&self) -> Option<f32> {
        Some(match *self {
            Tag::Byte(v) => v as f32,
            Tag::Short(v) => v as f32,
            Tag::Int(v) => v as f32,
            Tag::Long(v) => v as f32,
            Tag::Float(v) => v,
            Tag::Double(v) => v as f32,
            _ => return None,
        })
    }

    /// `NBTBase.getString()`: the raw text for string tags, `toString()`
    /// for everything else.
    pub fn get_string(&self) -> String {
        match self {
            Tag::String(s) => s.clone(),
            other => other.to_string(),
        }
    }
}

/// `NBTBase.toString()` formats (`1b`, `2s`, `3`, `4L`, `5.0f`, `6.0d`,
/// `[N bytes]`, `"text"`, `[0:a,1:b,]`, `{k:v,}`, `[1,2,]`).
impl fmt::Display for Tag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Tag::End => f.write_str("END"),
            Tag::Byte(v) => write!(f, "{v}b"),
            Tag::Short(v) => write!(f, "{v}s"),
            Tag::Int(v) => write!(f, "{v}"),
            Tag::Long(v) => write!(f, "{v}L"),
            Tag::Float(v) => write!(f, "{}f", float_to_string(*v)),
            Tag::Double(v) => write!(f, "{}d", double_to_string(*v)),
            Tag::ByteArray(v) => write!(f, "[{} bytes]", v.len()),
            Tag::String(s) => write!(f, "\"{s}\""),
            Tag::List(l) => l.fmt(f),
            Tag::Compound(c) => c.fmt(f),
            Tag::IntArray(v) => {
                f.write_str("[")?;
                for i in v {
                    write!(f, "{i},")?;
                }
                f.write_str("]")
            }
        }
    }
}

/// `NBTTagList`: homogeneous list remembering its element type.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NbtList {
    tag_type: u8,
    tags: Vec<Tag>,
}

static EMPTY_LIST: NbtList = NbtList {
    tag_type: tag_id::END,
    tags: Vec::new(),
};

impl NbtList {
    /// An empty list with element type `END`.
    pub const fn new() -> Self {
        Self {
            tag_type: tag_id::END,
            tags: Vec::new(),
        }
    }

    /// Builds a list from raw parts, as read from the wire (the element type
    /// byte is kept verbatim even when the list is empty).
    pub(crate) fn from_raw(tag_type: u8, tags: Vec<Tag>) -> Self {
        Self { tag_type, tags }
    }

    /// `getTagType()`: the element type id.
    pub fn tag_type(&self) -> u8 {
        self.tag_type
    }

    /// The element type written by `write()`: the first element's id, or
    /// `END` for an empty list.
    pub fn write_type(&self) -> u8 {
        self.tags.first().map_or(tag_id::END, Tag::id)
    }

    /// `tagCount()`.
    pub fn len(&self) -> usize {
        self.tags.len()
    }

    /// `true` when the list has no elements.
    pub fn is_empty(&self) -> bool {
        self.tags.is_empty()
    }

    /// Elements in order.
    pub fn iter(&self) -> std::slice::Iter<'_, Tag> {
        self.tags.iter()
    }

    /// Element at `index`.
    pub fn get(&self, index: usize) -> Option<&Tag> {
        self.tags.get(index)
    }

    /// `appendTag(tag)`. Java prints a warning and ignores a tag whose type
    /// differs from the list's; here that case returns `false`.
    pub fn push(&mut self, tag: Tag) -> bool {
        if self.tag_type == tag_id::END {
            self.tag_type = tag.id();
        } else if self.tag_type != tag.id() {
            return false;
        }
        self.tags.push(tag);
        true
    }

    /// `setTag(index, tag)`. Returns `false` (Java: warning) when the index is
    /// out of bounds or the type does not match.
    pub fn set(&mut self, index: usize, tag: Tag) -> bool {
        if index >= self.tags.len() {
            return false;
        }
        if self.tag_type == tag_id::END {
            self.tag_type = tag.id();
        } else if self.tag_type != tag.id() {
            return false;
        }
        self.tags[index] = tag;
        true
    }

    /// `removeTag(index)`.
    pub fn remove(&mut self, index: usize) -> Option<Tag> {
        (index < self.tags.len()).then(|| self.tags.remove(index))
    }

    /// `getCompoundTagAt(index)`: an empty compound when absent or mistyped.
    pub fn get_compound_at(&self, index: usize) -> &NbtCompound {
        match self.tags.get(index) {
            Some(Tag::Compound(c)) => c,
            _ => NbtCompound::empty(),
        }
    }

    /// `getIntArrayAt(index)`.
    pub fn get_int_array_at(&self, index: usize) -> &[i32] {
        match self.tags.get(index) {
            Some(Tag::IntArray(v)) => v,
            _ => &[],
        }
    }

    /// `getDoubleAt(index)`.
    pub fn get_double_at(&self, index: usize) -> f64 {
        match self.tags.get(index) {
            Some(Tag::Double(v)) => *v,
            _ => 0.0,
        }
    }

    /// `getFloatAt(index)`.
    pub fn get_float_at(&self, index: usize) -> f32 {
        match self.tags.get(index) {
            Some(Tag::Float(v)) => *v,
            _ => 0.0,
        }
    }

    /// `getStringTagAt(index)`: string tags give their text, other tags
    /// their `toString()`, out-of-range gives `""`.
    pub fn get_string_at(&self, index: usize) -> String {
        self.tags
            .get(index)
            .map_or_else(String::new, Tag::get_string)
    }
}

impl<'a> IntoIterator for &'a NbtList {
    type Item = &'a Tag;
    type IntoIter = std::slice::Iter<'a, Tag>;
    fn into_iter(self) -> Self::IntoIter {
        self.tags.iter()
    }
}

impl fmt::Display for NbtList {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[")?;
        for (i, tag) in self.tags.iter().enumerate() {
            write!(f, "{i}:{tag},")?;
        }
        f.write_str("]")
    }
}

/// `NBTTagCompound`: string-keyed tags in insertion order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NbtCompound {
    map: IndexMap<String, Tag, FxBuildHasher>,
}

static EMPTY_COMPOUND: NbtCompound = NbtCompound {
    map: IndexMap::with_hasher(FxBuildHasher),
};

impl NbtCompound {
    /// An empty compound.
    pub const fn new() -> Self {
        Self {
            map: IndexMap::with_hasher(FxBuildHasher),
        }
    }

    /// A shared empty compound (returned by lenient getters).
    pub fn empty() -> &'static NbtCompound {
        &EMPTY_COMPOUND
    }

    /// Number of entries.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// `hasNoTags()`.
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// `(key, tag)` pairs in insertion order.
    pub fn iter(&self) -> indexmap::map::Iter<'_, String, Tag> {
        self.map.iter()
    }

    /// `getKeySet()`.
    pub fn keys(&self) -> indexmap::map::Keys<'_, String, Tag> {
        self.map.keys()
    }

    /// `setTag(key, tag)`: replaces an existing value in place.
    pub fn insert(&mut self, key: impl Into<String>, tag: Tag) {
        self.map.insert(key.into(), tag);
    }

    /// `getTag(key)`.
    pub fn get(&self, key: &str) -> Option<&Tag> {
        self.map.get(key)
    }

    /// Mutable access to an entry.
    pub fn get_mut(&mut self, key: &str) -> Option<&mut Tag> {
        self.map.get_mut(key)
    }

    /// `removeTag(key)` (keeps the order of the remaining entries).
    pub fn remove(&mut self, key: &str) -> Option<Tag> {
        self.map.shift_remove(key)
    }

    /// `getTagId(key)`: `0` when absent.
    pub fn tag_id(&self, key: &str) -> u8 {
        self.map.get(key).map_or(tag_id::END, Tag::id)
    }

    /// `hasKey(key)`.
    pub fn contains_key(&self, key: &str) -> bool {
        self.map.contains_key(key)
    }

    /// `hasKey(key, type)`: `type == 99` matches any numeric tag.
    pub fn has_key_of_type(&self, key: &str, ty: u8) -> bool {
        let id = self.tag_id(key);
        id == ty || (ty == tag_id::ANY_NUMERIC && (tag_id::BYTE..=tag_id::DOUBLE).contains(&id))
    }

    pub fn set_byte(&mut self, key: impl Into<String>, v: i8) {
        self.insert(key, Tag::Byte(v));
    }
    pub fn set_short(&mut self, key: impl Into<String>, v: i16) {
        self.insert(key, Tag::Short(v));
    }
    pub fn set_int(&mut self, key: impl Into<String>, v: i32) {
        self.insert(key, Tag::Int(v));
    }
    pub fn set_long(&mut self, key: impl Into<String>, v: i64) {
        self.insert(key, Tag::Long(v));
    }
    pub fn set_float(&mut self, key: impl Into<String>, v: f32) {
        self.insert(key, Tag::Float(v));
    }
    pub fn set_double(&mut self, key: impl Into<String>, v: f64) {
        self.insert(key, Tag::Double(v));
    }
    pub fn set_string(&mut self, key: impl Into<String>, v: impl Into<String>) {
        self.insert(key, Tag::String(v.into()));
    }
    pub fn set_byte_array(&mut self, key: impl Into<String>, v: Vec<u8>) {
        self.insert(key, Tag::ByteArray(v));
    }
    pub fn set_int_array(&mut self, key: impl Into<String>, v: Vec<i32>) {
        self.insert(key, Tag::IntArray(v));
    }
    pub fn set_compound(&mut self, key: impl Into<String>, v: NbtCompound) {
        self.insert(key, Tag::Compound(v));
    }
    pub fn set_list(&mut self, key: impl Into<String>, v: NbtList) {
        self.insert(key, Tag::List(v));
    }
    /// `setBoolean`: stored as a byte `0`/`1`.
    pub fn set_bool(&mut self, key: impl Into<String>, v: bool) {
        self.insert(key, Tag::Byte(v as i8));
    }

    /// `getByte(key)`: `0` when absent or not numeric.
    pub fn get_byte(&self, key: &str) -> i8 {
        self.get(key).and_then(Tag::as_byte).unwrap_or(0)
    }
    /// `getShort(key)`.
    pub fn get_short(&self, key: &str) -> i16 {
        self.get(key).and_then(Tag::as_short).unwrap_or(0)
    }
    /// `getInteger(key)`.
    pub fn get_int(&self, key: &str) -> i32 {
        self.get(key).and_then(Tag::as_int).unwrap_or(0)
    }
    /// `getLong(key)`.
    pub fn get_long(&self, key: &str) -> i64 {
        self.get(key).and_then(Tag::as_long).unwrap_or(0)
    }
    /// `getFloat(key)`.
    pub fn get_float(&self, key: &str) -> f32 {
        self.get(key).and_then(Tag::as_float).unwrap_or(0.0)
    }
    /// `getDouble(key)`.
    pub fn get_double(&self, key: &str) -> f64 {
        self.get(key).and_then(Tag::as_double).unwrap_or(0.0)
    }
    /// `getBoolean(key)`: `getByte(key) != 0`.
    pub fn get_bool(&self, key: &str) -> bool {
        self.get_byte(key) != 0
    }

    /// `getString(key)`: `""` when absent; non-string tags give their
    /// `toString()`.
    pub fn get_string(&self, key: &str) -> String {
        self.get(key).map_or_else(String::new, Tag::get_string)
    }

    /// `getByteArray(key)`: empty when absent; `Err` when the tag has another
    /// type (Java throws a `ReportedException` "Reading NBT data").
    pub fn get_byte_array(&self, key: &str) -> Result<&[u8], NbtError> {
        match self.get(key) {
            None => Ok(&[]),
            Some(Tag::ByteArray(v)) => Ok(v),
            Some(other) => Err(NbtError::corrupt_tag(key, other.id(), tag_id::BYTE_ARRAY)),
        }
    }

    /// `getIntArray(key)`: empty when absent; `Err` on a type mismatch.
    pub fn get_int_array(&self, key: &str) -> Result<&[i32], NbtError> {
        match self.get(key) {
            None => Ok(&[]),
            Some(Tag::IntArray(v)) => Ok(v),
            Some(other) => Err(NbtError::corrupt_tag(key, other.id(), tag_id::INT_ARRAY)),
        }
    }

    /// `getCompoundTag(key)`: empty when absent; `Err` on a type mismatch.
    pub fn get_compound(&self, key: &str) -> Result<&NbtCompound, NbtError> {
        match self.get(key) {
            None => Ok(Self::empty()),
            Some(Tag::Compound(c)) => Ok(c),
            Some(other) => Err(NbtError::corrupt_tag(key, other.id(), tag_id::COMPOUND)),
        }
    }

    /// `getTagList(key, type)`: empty unless the key holds a list that is
    /// either empty or has element type `ty`.
    pub fn get_list(&self, key: &str, ty: u8) -> &NbtList {
        match self.get(key) {
            Some(Tag::List(l)) if l.is_empty() || l.tag_type() == ty => l,
            _ => &EMPTY_LIST,
        }
    }
}

impl<'a> IntoIterator for &'a NbtCompound {
    type Item = (&'a String, &'a Tag);
    type IntoIter = indexmap::map::Iter<'a, String, Tag>;
    fn into_iter(self) -> Self::IntoIter {
        self.map.iter()
    }
}

impl fmt::Display for NbtCompound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("{")?;
        for (k, v) in &self.map {
            write!(f, "{k}:{v},")?;
        }
        f.write_str("}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primitive_conversions_match_java() {
        assert_eq!(Tag::Int(0x1234_5678).as_short(), Some(0x5678));
        assert_eq!(Tag::Int(0x1ff).as_byte(), Some(-1));
        assert_eq!(Tag::Short(0x180).as_byte(), Some(-128));
        assert_eq!(Tag::Float(-1.5).as_int(), Some(-2));
        assert_eq!(
            Tag::Float(-1.5).as_long(),
            Some(-1),
            "(long) float truncates"
        );
        assert_eq!(Tag::Double(-1.5).as_long(), Some(-2), "(long) Math.floor");
        assert_eq!(Tag::Double(300.7).as_byte(), Some(44));
        assert_eq!(Tag::Long(0x1_0000_0005).as_int(), Some(5));
        assert_eq!(Tag::String("x".into()).as_int(), None);
    }

    #[test]
    fn compound_getters_are_lenient() {
        let mut c = NbtCompound::new();
        c.set_int("i", 300);
        c.set_string("s", "text");
        c.set_float("f", 2.5);
        assert_eq!(c.get_byte("i"), 44);
        assert_eq!(c.get_int("missing"), 0);
        assert_eq!(c.get_int("s"), 0);
        assert_eq!(c.get_string("i"), "300");
        assert_eq!(c.get_string("f"), "2.5f");
        assert_eq!(c.get_string("s"), "text");
        assert!(c.has_key_of_type("f", tag_id::ANY_NUMERIC));
        assert!(!c.has_key_of_type("s", tag_id::ANY_NUMERIC));
        assert!(
            c.get_compound("missing")
                .expect("absent is fine")
                .is_empty()
        );
        assert!(c.get_compound("i").is_err());
        assert!(c.get_list("i", tag_id::INT).is_empty());
    }

    #[test]
    fn list_enforces_element_type() {
        let mut l = NbtList::new();
        assert!(l.push(Tag::Int(1)));
        assert!(!l.push(Tag::Byte(1)));
        assert_eq!((l.len(), l.tag_type()), (1, tag_id::INT));
        assert!(!l.set(5, Tag::Int(2)));
        assert_eq!(l.get_string_at(0), "1");
        assert_eq!(l.get_compound_at(0), NbtCompound::empty());
        let mut c = NbtCompound::new();
        c.set_list("l", l);
        assert_eq!(c.get_list("l", tag_id::INT).len(), 1);
        assert!(c.get_list("l", tag_id::STRING).is_empty());
    }

    #[test]
    fn to_string_formats() {
        let mut inner = NbtList::new();
        inner.push(Tag::Short(3));
        let mut c = NbtCompound::new();
        c.set_byte("b", 1);
        c.set_long("l", 4);
        c.set_double("d", 6.0);
        c.set_byte_array("a", vec![1, 2]);
        c.set_list("x", inner);
        c.set_int_array("i", vec![1, 2]);
        assert_eq!(
            c.to_string(),
            "{b:1b,l:4L,d:6.0d,a:[2 bytes],x:[0:3s,],i:[1,2,],}"
        );
    }

    #[test]
    fn equality_ignores_entry_order() {
        let mut a = NbtCompound::new();
        a.set_int("x", 1);
        a.set_int("y", 2);
        let mut b = NbtCompound::new();
        b.set_int("y", 2);
        b.set_int("x", 1);
        assert_eq!(a, b);
    }
}
