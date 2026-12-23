//! Owned by V-013: decryption of mRemoteNG values (AES-256-GCM, PBKDF2-HMAC-SHA1 keys).
//!
//! Value layout after base64 decoding: salt (16 bytes), nonce (16 bytes), ciphertext and tag
//! (16 bytes). The salt is also the associated data. The key is derived from the password
//! bytes (one byte per character, U+0000 to U+00FF) with the file's iteration count.

use std::thread;

use aes_gcm::aead::consts::U16;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::aes::Aes256;
use aes_gcm::{AesGcm, Nonce};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use secrecy::{ExposeSecret, SecretString};
use zeroize::Zeroizing;

/// Password that mRemoteNG uses for files without a master password.
pub(super) const DEFAULT_PASSWORD: &str = "mR3m";

const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 16;
const TAG_LEN: usize = 16;
const KEY_LEN: usize = 32;
/// Shortest value that can hold a salt, a nonce and a tag.
const MIN_LEN: usize = SALT_LEN + NONCE_LEN + TAG_LEN;
/// From this many values on, derivations run on several threads.
const PARALLEL_FROM: usize = 16;

type Gcm = AesGcm<Aes256, U16>;

/// Why a value could not be opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OpenError {
    /// The text is not base64 or is too short to hold salt, nonce and tag.
    Malformed,
    /// The authentication tag does not match: wrong password or changed data.
    Rejected,
}

/// Key derivation and decryption with one password and one iteration count.
pub(super) struct Cipher {
    password: Zeroizing<Vec<u8>>,
    iterations: u32,
}

impl Cipher {
    /// Builds the cipher; `None` when a password character is outside U+0000 to U+00FF,
    /// because mRemoteNG cannot derive a key from such a password either.
    pub(super) fn new(password: &str, iterations: u32) -> Option<Self> {
        let bytes: Vec<u8> = password
            .chars()
            .map(|c| u8::try_from(u32::from(c)).ok())
            .collect::<Option<Vec<u8>>>()?;
        Some(Self {
            password: Zeroizing::new(bytes),
            iterations,
        })
    }

    /// Builds the cipher for an optional secret password, the default password when absent.
    pub(super) fn for_password(password: Option<&SecretString>, iterations: u32) -> Option<Self> {
        match password
            .map(|p| p.expose_secret())
            .filter(|p| !p.is_empty())
        {
            Some(text) => Self::new(text, iterations),
            None => Self::new(DEFAULT_PASSWORD, iterations),
        }
    }

    /// Decrypts one base64 value; the plain bytes are wiped when dropped.
    pub(super) fn open(&self, value: &str) -> Result<Zeroizing<Vec<u8>>, OpenError> {
        let raw = STANDARD
            .decode(value.trim())
            .map_err(|_| OpenError::Malformed)?;
        if raw.len() < MIN_LEN {
            return Err(OpenError::Malformed);
        }
        let (salt, rest) = raw.split_at(SALT_LEN);
        let (nonce, body) = rest.split_at(NONCE_LEN);
        let key = self.derive(salt);
        let cipher = Gcm::new_from_slice(&key[..]).map_err(|_| OpenError::Malformed)?;
        let nonce: [u8; NONCE_LEN] = nonce.try_into().map_err(|_| OpenError::Malformed)?;
        let payload = Payload {
            msg: body,
            aad: salt,
        };
        cipher
            .decrypt(&Nonce::<U16>::from(nonce), payload)
            .map(Zeroizing::new)
            .map_err(|_| OpenError::Rejected)
    }

    /// Opens many values; each result is `None` when that value does not open.
    pub(super) fn open_all(&self, values: &[&str]) -> Vec<Option<Zeroizing<Vec<u8>>>> {
        let mut out: Vec<Option<Zeroizing<Vec<u8>>>> = values.iter().map(|_| None).collect();
        let threads = thread::available_parallelism()
            .map_or(1, usize::from)
            .min(values.len())
            .max(1);
        if values.len() < PARALLEL_FROM || threads == 1 {
            for (slot, value) in out.iter_mut().zip(values) {
                *slot = self.open(value).ok();
            }
            return out;
        }
        let per_thread = values.len().div_ceil(threads);
        thread::scope(|scope| {
            for (inputs, slots) in values.chunks(per_thread).zip(out.chunks_mut(per_thread)) {
                scope.spawn(move || {
                    for (value, slot) in inputs.iter().zip(slots.iter_mut()) {
                        *slot = self.open(value).ok();
                    }
                });
            }
        });
        out
    }

    /// PBKDF2-HMAC-SHA1 with a 256-bit output; the key is wiped when dropped.
    fn derive(&self, salt: &[u8]) -> Zeroizing<[u8; KEY_LEN]> {
        let mut key = Zeroizing::new([0u8; KEY_LEN]);
        pbkdf2::pbkdf2_hmac::<sha1::Sha1>(&self.password, salt, self.iterations, &mut key[..]);
        key
    }
}

/// Turns decrypted bytes into a secret string; `None` when they are not UTF-8.
pub(super) fn to_secret(plain: &[u8]) -> Option<SecretString> {
    std::str::from_utf8(plain)
        .ok()
        .map(|text| SecretString::from(text.to_owned()))
}
