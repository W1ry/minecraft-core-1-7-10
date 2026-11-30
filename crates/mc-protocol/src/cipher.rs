//! `NettyEncryptingEncoder` / `NettyEncryptingDecoder`: the AES-128/CFB8
//! stream applied to every byte after `C01PacketEncryptionResponse`.
//!
//! CFB8 is a byte-oriented stream mode, so each direction keeps one running
//! cipher state for the whole connection and transforms bytes in place as
//! they cross the socket, independently of frame boundaries.

use bytes::BytesMut;
use mc_core::crypto::{Aes128Cfb8Decryptor, Aes128Cfb8Encryptor, SHARED_SECRET_LEN};

/// Outbound half: encrypts bytes in place before they are written.
#[derive(Debug)]
pub struct StreamEncryptor(Aes128Cfb8Encryptor);

/// Inbound half: decrypts bytes in place as they are read.
#[derive(Debug)]
pub struct StreamDecryptor(Aes128Cfb8Decryptor);

impl StreamEncryptor {
    /// Key and IV are both the 16-byte shared secret.
    #[must_use]
    pub fn new(shared_secret: &[u8; SHARED_SECRET_LEN]) -> Self {
        Self(Aes128Cfb8Encryptor::new(shared_secret))
    }

    /// Encrypts `buf` in place, continuing the stream.
    pub fn encrypt(&mut self, buf: &mut [u8]) {
        self.0.encrypt(buf);
    }
}

impl StreamDecryptor {
    /// Key and IV are both the 16-byte shared secret.
    #[must_use]
    pub fn new(shared_secret: &[u8; SHARED_SECRET_LEN]) -> Self {
        Self(Aes128Cfb8Decryptor::new(shared_secret))
    }

    /// Decrypts `buf` in place, continuing the stream.
    pub fn decrypt(&mut self, buf: &mut [u8]) {
        self.0.decrypt(buf);
    }

    /// Decrypts the bytes of `buf` from `start` onwards: the slice a socket
    /// read just appended to the connection's receive buffer.
    pub fn decrypt_tail(&mut self, buf: &mut BytesMut, start: usize) {
        self.0.decrypt(&mut buf[start..]);
    }
}

/// Builds the encryptor/decryptor pair for a freshly negotiated secret.
#[must_use]
pub fn stream_pair(shared_secret: &[u8; SHARED_SECRET_LEN]) -> (StreamEncryptor, StreamDecryptor) {
    (
        StreamEncryptor::new(shared_secret),
        StreamDecryptor::new(shared_secret),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunking_does_not_change_the_stream() {
        let key = *b"0123456789abcdef";
        let plain: Vec<u8> = (0..=255u8).cycle().take(1000).collect();

        let mut whole = plain.clone();
        StreamEncryptor::new(&key).encrypt(&mut whole);

        let mut chunked = plain.clone();
        let mut enc = StreamEncryptor::new(&key);
        let mut pos = 0;
        for size in [1, 2, 3, 15, 16, 17, 100, 333].iter().cycle() {
            if pos >= chunked.len() {
                break;
            }
            let end = (pos + size).min(chunked.len());
            enc.encrypt(&mut chunked[pos..end]);
            pos = end;
        }
        assert_eq!(whole, chunked);

        let mut buf = BytesMut::from(&whole[..10]);
        let mut dec = StreamDecryptor::new(&key);
        dec.decrypt_tail(&mut buf, 0);
        let start = buf.len();
        buf.extend_from_slice(&whole[10..]);
        dec.decrypt_tail(&mut buf, start);
        assert_eq!(&buf[..], &plain[..]);
    }
}
