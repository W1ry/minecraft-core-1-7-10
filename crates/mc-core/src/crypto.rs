//! `net.minecraft.util.CryptManager`: login encryption primitives.
//!
//! - RSA-1024 key pair; the public key travels as X.509 `SubjectPublicKeyInfo`
//!   DER (`PublicKey.getEncoded()`).
//! - The client's shared secret arrives RSA/PKCS#1 v1.5 encrypted
//!   (`Cipher.getInstance("RSA")`).
//! - The stream cipher is `AES/CFB8/NoPadding` with `IV = key`.
//! - The session server hash is SHA-1 over `serverId (ISO-8859-1) ‖ secret ‖
//!   publicKeyDer`, printed as Java's signed `BigInteger.toString(16)`.

use aes::Aes128;
use cfb8::cipher::inout::InOutBuf;
use cfb8::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use num_bigint::BigInt;
use rand::RngCore;
use rand::rngs::OsRng;
use rsa::pkcs8::{DecodePublicKey, EncodePublicKey};
use rsa::{Pkcs1v15Encrypt, RsaPrivateKey, RsaPublicKey};
use sha1::{Digest, Sha1};

/// RSA modulus size used by `CryptManager.generateKeyPair()`.
pub const RSA_KEY_BITS: usize = 1024;

/// Length of the AES-128 shared secret.
pub const SHARED_SECRET_LEN: usize = 16;

/// Errors from key handling and RSA operations.
#[derive(Debug, thiserror::Error)]
pub enum CryptoError {
    #[error("RSA error: {0}")]
    Rsa(#[from] rsa::Error),
    #[error("public key encoding error: {0}")]
    PublicKeyEncoding(#[from] rsa::pkcs8::spki::Error),
    #[error("shared secret must be {SHARED_SECRET_LEN} bytes, got {0}")]
    SecretLength(usize),
}

/// The server's RSA key pair plus the cached DER encoding of its public key.
#[derive(Clone)]
pub struct ServerKeyPair {
    private: RsaPrivateKey,
    public: RsaPublicKey,
    public_der: Vec<u8>,
}

impl std::fmt::Debug for ServerKeyPair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerKeyPair")
            .field("public_der_len", &self.public_der.len())
            .finish_non_exhaustive()
    }
}

impl ServerKeyPair {
    /// `CryptManager.generateKeyPair()`: a fresh RSA-1024 key pair (e = 65537).
    pub fn generate() -> Result<Self, CryptoError> {
        Self::from_private_key(RsaPrivateKey::new(&mut OsRng, RSA_KEY_BITS)?)
    }

    /// Wraps an existing private key.
    pub fn from_private_key(private: RsaPrivateKey) -> Result<Self, CryptoError> {
        let public = RsaPublicKey::from(&private);
        let public_der = public.to_public_key_der()?.as_bytes().to_vec();
        Ok(Self {
            private,
            public,
            public_der,
        })
    }

    /// `PublicKey.getEncoded()`: X.509 `SubjectPublicKeyInfo` DER.
    pub fn public_key_der(&self) -> &[u8] {
        &self.public_der
    }

    /// The public key.
    pub fn public_key(&self) -> &RsaPublicKey {
        &self.public
    }

    /// `CryptManager.decryptData(privateKey, data)` (PKCS#1 v1.5).
    pub fn decrypt(&self, data: &[u8]) -> Result<Vec<u8>, CryptoError> {
        Ok(self.private.decrypt(Pkcs1v15Encrypt, data)?)
    }

    /// `CryptManager.decryptSharedKey(privateKey, data)`: the decrypted bytes
    /// must form an AES-128 key (Java fails at cipher creation otherwise).
    pub fn decrypt_shared_key(&self, data: &[u8]) -> Result<[u8; SHARED_SECRET_LEN], CryptoError> {
        let plain = self.decrypt(data)?;
        <[u8; SHARED_SECRET_LEN]>::try_from(plain.as_slice())
            .map_err(|_| CryptoError::SecretLength(plain.len()))
    }
}

/// `CryptManager.decodePublicKey(der)`.
pub fn decode_public_key(der: &[u8]) -> Result<RsaPublicKey, CryptoError> {
    Ok(RsaPublicKey::from_public_key_der(der)?)
}

/// `CryptManager.encryptData(publicKey, data)` (PKCS#1 v1.5, random padding).
pub fn encrypt_data(key: &RsaPublicKey, data: &[u8]) -> Result<Vec<u8>, CryptoError> {
    Ok(key.encrypt(&mut OsRng, Pkcs1v15Encrypt, data)?)
}

/// `CryptManager.createNewSharedKey()`: 16 random bytes.
pub fn create_new_shared_key() -> [u8; SHARED_SECRET_LEN] {
    let mut key = [0_u8; SHARED_SECRET_LEN];
    OsRng.fill_bytes(&mut key);
    key
}

/// `CryptManager.getServerIdHash(serverId, publicKey, secretKey)`: raw SHA-1.
///
/// `serverId` is encoded as ISO-8859-1; characters outside Latin-1 become
/// `'?'`, as `String.getBytes("ISO_8859_1")` does.
pub fn server_id_hash(server_id: &str, public_key_der: &[u8], secret: &[u8]) -> [u8; 20] {
    let latin1: Vec<u8> = server_id
        .chars()
        .map(|c| u8::try_from(c as u32).unwrap_or(b'?'))
        .collect();
    let mut sha = Sha1::new();
    sha.update(&latin1);
    sha.update(secret);
    sha.update(public_key_der);
    sha.finalize().into()
}

/// `new BigInteger(bytes).toString(16)`: signed two's-complement hex without
/// leading zeros (negative values get a `-` prefix).
pub fn java_hex_digest(bytes: &[u8]) -> String {
    BigInt::from_signed_bytes_be(bytes).to_str_radix(16)
}

/// The `serverId` hash string sent to `sessionserver.mojang.com/hasJoined`.
pub fn server_hash_hex(server_id: &str, public_key_der: &[u8], secret: &[u8]) -> String {
    java_hex_digest(&server_id_hash(server_id, public_key_der, secret))
}

/// Mojang-style hex SHA-1 of arbitrary data (used by the golden vectors).
pub fn sha1_java_hex(data: &[u8]) -> String {
    java_hex_digest(&Sha1::digest(data))
}

type Cfb8Enc = cfb8::Encryptor<Aes128>;
type Cfb8Dec = cfb8::Decryptor<Aes128>;

/// Streaming `AES/CFB8/NoPadding` encryptor with `IV = key`
/// (`CryptManager.func_151229_a(ENCRYPT_MODE, key)`). State carries across
/// calls, so data may be processed in arbitrary chunks.
pub struct Aes128Cfb8Encryptor(Cfb8Enc);

/// Streaming `AES/CFB8/NoPadding` decryptor with `IV = key`.
pub struct Aes128Cfb8Decryptor(Cfb8Dec);

impl std::fmt::Debug for Aes128Cfb8Encryptor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Aes128Cfb8Encryptor")
    }
}

impl std::fmt::Debug for Aes128Cfb8Decryptor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Aes128Cfb8Decryptor")
    }
}

impl Aes128Cfb8Encryptor {
    pub fn new(key: &[u8; SHARED_SECRET_LEN]) -> Self {
        Self(Cfb8Enc::new(key.into(), key.into()))
    }

    /// Encrypts `buf` in place.
    pub fn encrypt(&mut self, buf: &mut [u8]) {
        let (blocks, tail) = InOutBuf::from(buf).into_chunks();
        debug_assert!(tail.is_empty(), "CFB8 block size is one byte");
        self.0.encrypt_blocks_inout_mut(blocks);
    }
}

impl Aes128Cfb8Decryptor {
    pub fn new(key: &[u8; SHARED_SECRET_LEN]) -> Self {
        Self(Cfb8Dec::new(key.into(), key.into()))
    }

    /// Decrypts `buf` in place.
    pub fn decrypt(&mut self, buf: &mut [u8]) {
        let (blocks, tail) = InOutBuf::from(buf).into_chunks();
        debug_assert!(tail.is_empty(), "CFB8 block size is one byte");
        self.0.decrypt_blocks_inout_mut(blocks);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn golden_mojang_sha1_hex() {
        assert_eq!(
            sha1_java_hex(b"Notch"),
            "4ed1f46bbe04bc756bcb17c0c7ce3e4632f06a48"
        );
        assert_eq!(
            sha1_java_hex(b"jeb_"),
            "-7c9d5b0044c130109a5d7b5fb5c317c02b4e28c1"
        );
        assert_eq!(
            sha1_java_hex(b"simon"),
            "88e16a1019277b15d58faf0541e11910eb756f6"
        );
    }

    #[test]
    fn golden_aes_cfb8_streaming() {
        let key = [0x01_u8; 16];
        let plain = [0x05_u8, 0x00, 0x01, 0x02, 0x03];

        let mut whole = plain;
        Aes128Cfb8Encryptor::new(&key).encrypt(&mut whole);

        let mut chunked = plain;
        let mut enc = Aes128Cfb8Encryptor::new(&key);
        let (a, b) = chunked.split_at_mut(2);
        enc.encrypt(a);
        enc.encrypt(b);
        assert_eq!(chunked, whole);
        assert_ne!(whole, plain);

        let mut dec = Aes128Cfb8Decryptor::new(&key);
        let (a, b) = chunked.split_at_mut(3);
        dec.decrypt(a);
        dec.decrypt(b);
        assert_eq!(chunked, plain);
    }

    #[test]
    fn rsa_round_trip_and_der_shape() {
        let pair = ServerKeyPair::generate().expect("keygen");
        // 1024-bit RSA SubjectPublicKeyInfo DER is 162 bytes.
        assert_eq!(pair.public_key_der().len(), 162);
        let decoded = decode_public_key(pair.public_key_der()).expect("decode");
        assert_eq!(&decoded, pair.public_key());

        let secret = create_new_shared_key();
        let encrypted = encrypt_data(&decoded, &secret).expect("encrypt");
        assert_eq!(encrypted.len(), 128);
        assert_eq!(
            pair.decrypt_shared_key(&encrypted).expect("decrypt"),
            secret
        );

        let short = encrypt_data(&decoded, &[1, 2, 3]).expect("encrypt");
        assert!(matches!(
            pair.decrypt_shared_key(&short),
            Err(CryptoError::SecretLength(3))
        ));
    }

    #[test]
    fn server_id_is_latin1_encoded() {
        let der = [1_u8, 2, 3];
        let secret = [9_u8; 16];
        assert_eq!(server_id_hash("é", &der, &secret), {
            let mut sha = Sha1::new();
            sha.update([0xe9]);
            sha.update(secret);
            sha.update(der);
            <[u8; 20]>::from(sha.finalize())
        });
        assert_eq!(
            server_id_hash("日", &der, &secret),
            server_id_hash("?", &der, &secret)
        );
    }
}
