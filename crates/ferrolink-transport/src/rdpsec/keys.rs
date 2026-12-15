//! Session key derivation (MS-RDPBCGR 5.3.5.1), MAC (5.3.6.1, 5.3.6.1.1) and key update
//! (5.3.7.1) for the non-FIPS methods.
//!
//! Nothing here implements `Debug` and every key is zeroed on drop.

use sha1::{Digest as _, Sha1};
use zeroize::Zeroize;

use super::crypto::{md5, Rc4};

/// Packets per session key (5.3.7.1).
pub(crate) const UPDATE_INTERVAL: u32 = 4096;

const PAD1: [u8; 40] = [0x36; 40];
const PAD2: [u8; 48] = [0x5c; 48];

/// The `encryptionMethod` values of TS_UD_SC_SEC1 that are implemented.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Strength {
    /// ENCRYPTION_METHOD_40BIT (0x01).
    Bits40,
    /// ENCRYPTION_METHOD_56BIT (0x08).
    Bits56,
    /// ENCRYPTION_METHOD_128BIT (0x02).
    Bits128,
}

impl Strength {
    /// `None` for FIPS (0x10), zero, combinations and unknown bits.
    pub(crate) fn from_method(method: u32) -> Option<Self> {
        match method {
            0x01 => Some(Self::Bits40),
            0x08 => Some(Self::Bits56),
            0x02 => Some(Self::Bits128),
            _ => None,
        }
    }

    /// RC4 and MAC key length in bytes.
    fn key_len(self) -> usize {
        match self {
            Self::Bits40 | Self::Bits56 => 8,
            Self::Bits128 => 16,
        }
    }

    /// Overwrites the first bytes of a 40/56-bit key with the fixed salt (5.3.5.1).
    fn salt(self, key: &mut [u8; 16]) {
        const SALT: [u8; 3] = [0xd1, 0x26, 0x9e];
        let n = match self {
            Self::Bits40 => 3,
            Self::Bits56 => 1,
            Self::Bits128 => 0,
        };
        key[..n].copy_from_slice(&SALT[..n]);
    }
}

fn sha(parts: &[&[u8]]) -> [u8; 20] {
    let mut h = Sha1::new();
    for part in parts {
        h.update(part);
    }
    h.finalize().into()
}

/// One direction: current key, RC4 state and counters.
pub(crate) struct Direction {
    strength: Strength,
    initial: [u8; 16],
    current: [u8; 16],
    rc4: Rc4,
    since_update: u32,
    total: u32,
}

impl Direction {
    fn new(strength: Strength, mut key: [u8; 16]) -> Self {
        strength.salt(&mut key);
        let rc4 = Rc4::new(&key[..strength.key_len()]);
        Self {
            strength,
            initial: key,
            current: key,
            rc4,
            since_update: 0,
            total: 0,
        }
    }

    /// Packets processed so far (the "encryption count" of the salted MAC).
    pub(crate) fn total(&self) -> u32 {
        self.total
    }

    /// Encrypts or decrypts one packet in place; the key is replaced before the packet that
    /// follows each full interval of 4096.
    pub(crate) fn apply(&mut self, data: &mut [u8]) {
        if self.since_update >= UPDATE_INTERVAL {
            self.update();
        }
        self.rc4.apply(data);
        self.since_update = self.since_update.saturating_add(1);
        self.total = self.total.wrapping_add(1);
    }

    fn update(&mut self) {
        let n = self.strength.key_len();
        let mut shac = sha(&[&self.initial[..n], &PAD1, &self.current[..n]]);
        let mut temp = md5(&[&self.initial[..n], &PAD2, &shac]);
        let mut next = temp;
        Rc4::new(&temp[..n]).apply(&mut next[..n]);
        self.strength.salt(&mut next);
        self.current = next;
        self.rc4 = Rc4::new(&next[..n]);
        self.since_update = 0;
        shac.zeroize();
        temp.zeroize();
        next.zeroize();
    }
}

impl Drop for Direction {
    fn drop(&mut self) {
        self.initial.zeroize();
        self.current.zeroize();
    }
}

/// The client's keys: MAC key plus one encryption state per direction.
pub(crate) struct SessionKeys {
    mac: [u8; 16],
    strength: Strength,
    /// Client to server.
    pub(crate) encrypt: Direction,
    /// Server to client.
    pub(crate) decrypt: Direction,
}

impl SessionKeys {
    /// Derives the keys from the two 32-byte randoms.
    pub(crate) fn new(
        strength: Strength,
        client_random: &[u8; 32],
        server_random: &[u8; 32],
    ) -> Self {
        let (mut mac, mut server_encrypt, mut server_decrypt) =
            key_blob(client_random, server_random);
        strength.salt(&mut mac);
        // The client encrypts with the key the server decrypts with, and the other way round.
        let keys = Self {
            mac,
            strength,
            encrypt: Direction::new(strength, server_decrypt),
            decrypt: Direction::new(strength, server_encrypt),
        };
        mac.zeroize();
        server_encrypt.zeroize();
        server_decrypt.zeroize();
        keys
    }

    /// The server's view of the same session; the tests and the fuzz harness play the server.
    #[cfg(any(test, feature = "fuzzing"))]
    pub(crate) fn server_role(
        strength: Strength,
        client_random: &[u8; 32],
        server_random: &[u8; 32],
    ) -> Self {
        let mut keys = Self::new(strength, client_random, server_random);
        std::mem::swap(&mut keys.encrypt, &mut keys.decrypt);
        keys
    }

    /// MAC over the plaintext. `count` is `Some` for the salted variant (SEC_SECURE_CHECKSUM).
    pub(crate) fn mac(&self, data: &[u8], count: Option<u32>) -> [u8; 8] {
        let key = &self.mac[..self.strength.key_len()];
        // Frames are at most 64 KiB, so the length always fits; the cast cannot truncate.
        let len = u32::try_from(data.len()).unwrap_or(u32::MAX).to_le_bytes();
        let count = count.map(u32::to_le_bytes);
        let count: &[u8] = count.as_ref().map_or(&[], |c| c.as_slice());
        let shac = sha(&[key, &PAD1, &len, data, count]);
        let full = md5(&[key, &PAD2, &shac]);
        std::array::from_fn(|i| full[i])
    }
}

impl Drop for SessionKeys {
    fn drop(&mut self) {
        self.mac.zeroize();
    }
}

/// MACKey128 and the two FinalHash keys in the server's naming, before salting.
fn key_blob(client: &[u8; 32], server: &[u8; 32]) -> ([u8; 16], [u8; 16], [u8; 16]) {
    let salted = |secret: &[u8], i: &[u8]| md5(&[secret, &sha(&[i, secret, client, server])]);
    let blob = |secret: &[u8], labels: [&[u8]; 3]| -> [u8; 48] {
        let mut out = [0; 48];
        for (chunk, label) in out.as_chunks_mut::<16>().0.iter_mut().zip(labels) {
            *chunk = salted(secret, label);
        }
        out
    };
    let mut pre_master = [0; 48];
    pre_master[..24].copy_from_slice(&client[..24]);
    pre_master[24..].copy_from_slice(&server[..24]);
    let mut master = blob(&pre_master, [b"A", b"BB", b"CCC"]);
    let mut keys = blob(&master, [b"X", b"YY", b"ZZZ"]);
    let part = |at: usize| -> [u8; 16] { std::array::from_fn(|i| keys[at + i]) };
    let final_hash = |k: [u8; 16]| md5(&[&k, client, server]);
    let result = (part(0), final_hash(part(16)), final_hash(part(32)));
    pre_master.zeroize();
    master.zeroize();
    keys.zeroize();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn strength_accepts_only_the_three_plain_methods() {
        assert_eq!(Strength::from_method(1), Some(Strength::Bits40));
        assert_eq!(Strength::from_method(2), Some(Strength::Bits128));
        assert_eq!(Strength::from_method(8), Some(Strength::Bits56));
        for method in [0, 3, 4, 0x0b, 0x10, 0x11, 0x8000_0000, u32::MAX] {
            assert_eq!(Strength::from_method(method), None, "{method:#x}");
        }
    }

    #[test]
    fn key_derivation_matches_an_independent_implementation() {
        // The vectors come from a separate Python implementation of 5.3.5.1, 5.3.6.1 and 5.3.7.1
        // (hashlib MD5 and SHA-1, own RC4) for client random [1; 32] and server random [2; 32].
        // The derivation also interoperates with xrdp (docs/handoff/T-035.md).
        let (mac, server_encrypt, server_decrypt) = key_blob(&[1; 32], &[2; 32]);
        assert_eq!(hex(&mac), "46813842e4042ea30e593aeb9127beea");
        assert_eq!(hex(&server_encrypt), "30e874e93c7d2073197adab47f96f7e7");
        assert_eq!(hex(&server_decrypt), "fc986b2bea46244354e16c46064379a4");
        // strength, MAC of "abc", salted MAC (count 7), keystream, keystream after the update
        let cases = [
            (
                Strength::Bits128,
                "8cd128ba102557d0",
                "2756c6395d5eb1db",
                "bec3b68bd73816f8",
                "0e80b353074d9437",
            ),
            (
                Strength::Bits40,
                "2a0ef8b0a6a98c6d",
                "42c17b4f201631d7",
                "e067371821750383",
                "2e931439bd1ae0d9",
            ),
            (
                Strength::Bits56,
                "65174bc3f464f31d",
                "5868714d5fc943c8",
                "7338743818c7ed4e",
                "b637723458b04303",
            ),
        ];
        for (strength, mac_abc, salted, stream, after_update) in cases {
            let mut keys = SessionKeys::new(strength, &[1; 32], &[2; 32]);
            assert_eq!(hex(&keys.mac(b"abc", None)), mac_abc, "{strength:?}");
            assert_eq!(hex(&keys.mac(b"abc", Some(7))), salted, "{strength:?}");
            let mut first = [0_u8; 8];
            keys.encrypt.apply(&mut first);
            assert_eq!(hex(&first), stream, "{strength:?}");
            for _ in 1..UPDATE_INTERVAL {
                keys.encrypt.apply(&mut [0]);
            }
            let mut next = [0_u8; 8];
            keys.encrypt.apply(&mut next);
            assert_eq!(hex(&next), after_update, "{strength:?}");
        }
    }

    #[test]
    fn salts_reduce_keys() {
        let (c, s) = ([1; 32], [2; 32]);
        let k40 = SessionKeys::new(Strength::Bits40, &c, &s);
        assert_eq!(k40.mac[..3], [0xd1, 0x26, 0x9e]);
        assert_eq!(k40.encrypt.current[..3], [0xd1, 0x26, 0x9e]);
        assert_eq!(k40.decrypt.current[..3], [0xd1, 0x26, 0x9e]);
        let k56 = SessionKeys::new(Strength::Bits56, &c, &s);
        assert_eq!(k56.mac[0], 0xd1);
        assert_eq!(k56.mac[1..8], key_blob(&c, &s).0[1..8]);
        let k128 = SessionKeys::new(Strength::Bits128, &c, &s);
        assert_eq!(k128.mac, key_blob(&c, &s).0);
    }

    #[test]
    fn client_and_server_agree_across_key_updates() {
        for strength in [Strength::Bits40, Strength::Bits56, Strength::Bits128] {
            let (c, s) = ([7; 32], [9; 32]);
            let mut client = SessionKeys::new(strength, &c, &s);
            let mut server = SessionKeys::server_role(strength, &c, &s);
            let first = client.encrypt.current;
            for i in 0..2 * UPDATE_INTERVAL + 3 {
                let mut data = i.to_le_bytes();
                client.encrypt.apply(&mut data);
                server.decrypt.apply(&mut data);
                assert_eq!(data, i.to_le_bytes(), "{strength:?} packet {i}");
                let mut back = i.to_le_bytes();
                server.encrypt.apply(&mut back);
                client.decrypt.apply(&mut back);
                assert_eq!(back, i.to_le_bytes(), "{strength:?} reply {i}");
            }
            assert_ne!(client.encrypt.current, first);
            assert_eq!(client.encrypt.total(), 2 * UPDATE_INTERVAL + 3);
            assert_eq!(client.mac(b"x", None), server.mac(b"x", None));
        }
    }

    #[test]
    fn key_changes_exactly_after_4096_packets() {
        let mut client = SessionKeys::new(Strength::Bits128, &[3; 32], &[4; 32]);
        let first = client.encrypt.current;
        for _ in 0..UPDATE_INTERVAL {
            client.encrypt.apply(&mut [0]);
            assert_eq!(client.encrypt.current, first);
        }
        client.encrypt.apply(&mut [0]);
        assert_ne!(client.encrypt.current, first);
    }

    #[test]
    fn mac_depends_on_data_length_and_counter() {
        let keys = SessionKeys::new(Strength::Bits128, &[5; 32], &[6; 32]);
        let plain = keys.mac(b"abc", None);
        assert_ne!(plain, keys.mac(b"abd", None));
        assert_ne!(plain, keys.mac(b"abcd", None));
        assert_ne!(plain, keys.mac(b"abc", Some(0)));
        assert_ne!(keys.mac(b"abc", Some(0)), keys.mac(b"abc", Some(1)));
        assert_eq!(plain, keys.mac(b"abc", None));
    }
}
