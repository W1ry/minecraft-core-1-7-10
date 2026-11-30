//! `NibbleArray`: 4-bit values packed two per byte (even index = low nibble).

/// Packed 4-bit array addressed by `(x, y, z)` with a configurable depth.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NibbleArray {
    data: Box<[u8]>,
    depth_bits: u32,
}

/// Bytes in a 16x16x16 section's nibble array.
pub const SECTION_NIBBLE_BYTES: usize = 2048;

impl NibbleArray {
    /// `new NibbleArray(size, depthBits)`: `size` nibbles, zeroed.
    #[must_use]
    pub fn new(size: usize, depth_bits: u32) -> Self {
        Self {
            data: vec![0; size >> 1].into_boxed_slice(),
            depth_bits,
        }
    }

    /// A zeroed 16x16x16 section array (`new NibbleArray(4096, 4)`).
    #[must_use]
    pub fn section() -> Self {
        Self::new(4096, 4)
    }

    /// `new NibbleArray(data, depthBits)`: wraps existing bytes.
    #[must_use]
    pub fn from_bytes(data: impl Into<Box<[u8]>>, depth_bits: u32) -> Self {
        Self {
            data: data.into(),
            depth_bits,
        }
    }

    fn index(&self, x: usize, y: usize, z: usize) -> usize {
        (y << (self.depth_bits + 4)) | (z << self.depth_bits) | x
    }

    /// `get(x, y, z)`.
    #[must_use]
    pub fn get(&self, x: usize, y: usize, z: usize) -> u8 {
        let i = self.index(x, y, z);
        let byte = self.data[i >> 1];
        if i & 1 == 0 { byte & 0x0F } else { byte >> 4 }
    }

    /// `set(x, y, z, value)`: only the low 4 bits of `value` are stored.
    pub fn set(&mut self, x: usize, y: usize, z: usize, value: u8) {
        let i = self.index(x, y, z);
        let byte = &mut self.data[i >> 1];
        *byte = if i & 1 == 0 {
            (*byte & 0xF0) | (value & 0x0F)
        } else {
            (*byte & 0x0F) | ((value & 0x0F) << 4)
        };
    }

    /// Sets every nibble to `value`.
    pub fn fill(&mut self, value: u8) {
        let v = value & 0x0F;
        self.data.fill(v | (v << 4));
    }

    /// The packed bytes (`data`).
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.data
    }

    /// Mutable packed bytes.
    pub fn as_bytes_mut(&mut self) -> &mut [u8] {
        &mut self.data
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packing_order() {
        let mut n = NibbleArray::section();
        n.set(0, 0, 0, 0xA);
        n.set(1, 0, 0, 0x5);
        n.set(0, 1, 0, 0xFF);
        assert_eq!(n.as_bytes()[0], 0x5A);
        assert_eq!(
            n.as_bytes()[128],
            0x0F,
            "y=1 starts at nibble 256 = byte 128"
        );
        assert_eq!(
            (n.get(0, 0, 0), n.get(1, 0, 0), n.get(0, 1, 0)),
            (0xA, 0x5, 0xF)
        );
        n.fill(3);
        assert!(n.as_bytes().iter().all(|&b| b == 0x33));
    }
}
