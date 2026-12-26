//! Login methods of RFB: Apple Diffie-Hellman (security type 30) and the VNC challenge (type 2).

use aes::cipher::{Array, BlockCipherEncrypt, KeyInit};
use des::Des;
use md5::{Digest, Md5};
use num_bigint::BigUint;
use zeroize::Zeroize;

use crate::error::{protocol, VncError};

/// Largest user name or password of the Apple login, in bytes.
pub(crate) const APPLE_FIELD_MAX: usize = 63;
const APPLE_BLOCK: usize = 128;
const FIELD: usize = 64;

/// The client's answer to the Apple exchange.
pub(crate) struct AppleAnswer {
    /// The encrypted credentials, 128 bytes.
    pub(crate) encrypted: Vec<u8>,
    /// The client's public key, left-padded to the key length.
    pub(crate) public: Vec<u8>,
}

/// Computes the Apple login answer. `private` and `random` must be random in production; tests
/// pass fixed values.
pub(crate) fn apple_answer(
    private: &[u8],
    random: &[u8; APPLE_BLOCK],
    generator: u16,
    prime: &[u8],
    server_public: &[u8],
    username: &str,
    password: &str,
) -> Result<AppleAnswer, VncError> {
    let key_len = prime.len();
    let p = BigUint::from_bytes_be(prime);
    let g = BigUint::from(generator);
    let peer = BigUint::from_bytes_be(server_public);
    let p_minus_one = &p - BigUint::from(1u8);
    if p < BigUint::from(3u8) || g < BigUint::from(2u8) {
        return Err(protocol("server sent invalid Diffie-Hellman parameters"));
    }
    if peer <= BigUint::from(1u8) || peer >= p_minus_one {
        return Err(protocol("server sent an invalid Diffie-Hellman public key"));
    }
    let secret = BigUint::from_bytes_be(private);
    let mut shared = pad_to(&peer.modpow(&secret, &p), key_len)?;
    let public = pad_to(&g.modpow(&secret, &p), key_len)?;
    let mut key: [u8; 16] = Md5::digest(&shared).into();
    let mut plain = *random;
    let result =
        fill_fields(&mut plain, username, password).and_then(|()| encrypt_ecb(&key, &mut plain));
    shared.zeroize();
    key.zeroize();
    let encrypted = plain.to_vec();
    plain.zeroize();
    result?;
    Ok(AppleAnswer { encrypted, public })
}

/// Answers the VNC challenge: DES-ECB of the 16-byte challenge with the password as key.
pub(crate) fn des_response(password: &[u8], challenge: &[u8; 16]) -> [u8; 16] {
    let mut key = [0u8; 8];
    for (slot, byte) in key.iter_mut().zip(password) {
        // VNC uses the key bytes with their bit order reversed.
        *slot = byte.reverse_bits();
    }
    let cipher = Des::new(&Array::from(key));
    let mut out = *challenge;
    for chunk in out.as_chunks_mut::<8>().0.iter_mut() {
        let mut block_bytes = [0u8; 8];
        block_bytes.copy_from_slice(chunk);
        let mut block = Array::from(block_bytes);
        cipher.encrypt_block(&mut block);
        let encrypted: [u8; 8] = block.into();
        chunk.copy_from_slice(&encrypted);
    }
    key.zeroize();
    out
}

fn pad_to(value: &BigUint, len: usize) -> Result<Vec<u8>, VncError> {
    let bytes = value.to_bytes_be();
    if bytes.len() > len {
        return Err(protocol("Diffie-Hellman value is longer than the key"));
    }
    let mut out = vec![0u8; len - bytes.len()];
    out.extend_from_slice(&bytes);
    Ok(out)
}

fn fill_fields(
    plain: &mut [u8; APPLE_BLOCK],
    username: &str,
    password: &str,
) -> Result<(), VncError> {
    let (user_field, pass_field) = plain.split_at_mut(FIELD);
    write_field(user_field, username, "user name")?;
    write_field(pass_field, password, "password")
}

/// Writes `value` NUL-terminated at the start of `field`. The rest of the field keeps its random
/// bytes.
fn write_field(field: &mut [u8], value: &str, what: &str) -> Result<(), VncError> {
    let bytes = value.as_bytes();
    if bytes.len() > APPLE_FIELD_MAX {
        return Err(VncError::Auth(format!(
            "the {what} is longer than {APPLE_FIELD_MAX} bytes"
        )));
    }
    if let Some(dst) = field.get_mut(..bytes.len()) {
        dst.copy_from_slice(bytes);
    }
    if let Some(nul) = field.get_mut(bytes.len()) {
        *nul = 0;
    }
    Ok(())
}

fn encrypt_ecb(key: &[u8; 16], data: &mut [u8]) -> Result<(), VncError> {
    let cipher = aes::Aes128::new(&Array::from(*key));
    for chunk in data.as_chunks_mut::<16>().0.iter_mut() {
        let mut block_bytes = [0u8; 16];
        block_bytes.copy_from_slice(chunk);
        let mut block = Array::from(block_bytes);
        cipher.encrypt_block(&mut block);
        let encrypted: [u8; 16] = block.into();
        chunk.copy_from_slice(&encrypted);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn des_known_answer() {
        // Fixed vector, verified with OpenSSL (`openssl enc -des-ecb -nopad`, legacy provider)
        // using the key "password" with every byte's bits reversed (0e86ceceeef64e26) and the
        // challenge 00 01 .. 0f.
        let challenge: [u8; 16] = std::array::from_fn(|i| u8::try_from(i).unwrap_or(0));
        let expected = [
            0xb8, 0x66, 0x92, 0x41, 0x25, 0xc8, 0xee, 0xbb, 0x9d, 0xeb, 0xc1, 0xdb, 0x61, 0xc5,
            0x38, 0xe2,
        ];
        assert_eq!(des_response(b"password", &challenge), expected);
    }

    #[test]
    fn des_key_is_first_eight_bytes_only() {
        let challenge = [7u8; 16];
        assert_eq!(
            des_response(b"abcdefgh", &challenge),
            des_response(b"abcdefghXYZ", &challenge)
        );
    }

    #[test]
    fn apple_rejects_bad_parameters() {
        let prime = vec![0xFFu8; 64];
        let random = [0u8; APPLE_BLOCK];
        let bad_public = vec![0u8; 64];
        let result = apple_answer(&[1; 64], &random, 2, &prime, &bad_public, "u", "p");
        assert!(matches!(result, Err(VncError::Protocol(_))));
        let long = "x".repeat(64);
        let result = apple_answer(&[1; 64], &random, 2, &prime, &[2; 64], &long, "p");
        assert!(result.is_err());
    }
}
