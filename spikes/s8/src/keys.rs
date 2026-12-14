//! RC4, session key derivation (MS-RDPBCGR 5.3.5.1), MAC (5.3.6.1, 5.3.6.1.1) and key update
//! (5.3.7.1). Non-FIPS only. Nothing here implements `Debug`: it all holds key material.

use md5::{Digest as _, Md5};
use sha1::Sha1;

/// Packets per session key (5.3.7.1).
pub const UPDATE_INTERVAL: u32 = 4096;

const PAD1: [u8; 40] = [0x36; 40];
const PAD2: [u8; 48] = [0x5c; 48];

/// `encryptionMethod` values of TS_UD_SC_SEC1 this code implements.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Strength {
    Bits40,
    Bits56,
    Bits128,
}

impl Strength {
    pub fn from_method(method: u32) -> Option<Self> {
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

    /// Overwrites the first bytes of a 40/56-bit key with the fixed salt (Table 1).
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

pub struct Rc4 {
    s: [u8; 256],
    i: u8,
    j: u8,
}

impl Rc4 {
    /// `key` must not be empty.
    pub fn new(key: &[u8]) -> Self {
        let mut s: [u8; 256] = std::array::from_fn(|i| i as u8);
        let mut j = 0_u8;
        for i in 0..256 {
            j = j.wrapping_add(s[i]).wrapping_add(key[i % key.len()]);
            s.swap(i, usize::from(j));
        }
        Self { s, i: 0, j: 0 }
    }

    pub fn apply(&mut self, data: &mut [u8]) {
        for byte in data {
            self.i = self.i.wrapping_add(1);
            self.j = self.j.wrapping_add(self.s[usize::from(self.i)]);
            self.s.swap(usize::from(self.i), usize::from(self.j));
            let k = self.s[usize::from(self.i)].wrapping_add(self.s[usize::from(self.j)]);
            *byte ^= self.s[usize::from(k)];
        }
    }
}

fn md5(parts: &[&[u8]]) -> [u8; 16] {
    let mut h = Md5::new();
    parts.iter().for_each(|p| h.update(p));
    h.finalize().into()
}

fn sha(parts: &[&[u8]]) -> [u8; 20] {
    let mut h = Sha1::new();
    parts.iter().for_each(|p| h.update(p));
    h.finalize().into()
}

/// One direction: current key, RC4 state and counters.
pub struct Direction {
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
        Self {
            strength,
            initial: key,
            current: key,
            rc4: Rc4::new(&key[..strength.key_len()]),
            since_update: 0,
            total: 0,
        }
    }

    /// Packets processed so far (the "encryption count" of the salted MAC).
    pub fn total(&self) -> u32 {
        self.total
    }

    /// Encrypts or decrypts one packet in place, updating the key after every 4096 packets.
    pub fn apply(&mut self, data: &mut [u8]) {
        if self.since_update == UPDATE_INTERVAL {
            self.update();
        }
        self.rc4.apply(data);
        self.since_update += 1;
        self.total = self.total.wrapping_add(1);
    }

    fn update(&mut self) {
        let n = self.strength.key_len();
        let shac = sha(&[&self.initial[..n], &PAD1, &self.current[..n]]);
        let temp = md5(&[&self.initial[..n], &PAD2, &shac]);
        let mut next = temp;
        Rc4::new(&temp[..n]).apply(&mut next[..n]);
        self.strength.salt(&mut next);
        self.current = next;
        self.rc4 = Rc4::new(&next[..n]);
        self.since_update = 0;
    }
}

/// The client's three keys.
pub struct SessionKeys {
    mac: [u8; 16],
    strength: Strength,
    /// Client to server.
    pub encrypt: Direction,
    /// Server to client.
    pub decrypt: Direction,
}

impl SessionKeys {
    pub fn new(strength: Strength, client_random: &[u8; 32], server_random: &[u8; 32]) -> Self {
        let (mac, server_encrypt, server_decrypt) = key_blob(client_random, server_random);
        let mut mac_key = mac;
        strength.salt(&mut mac_key);
        Self {
            mac: mac_key,
            strength,
            encrypt: Direction::new(strength, server_decrypt),
            decrypt: Direction::new(strength, server_encrypt),
        }
    }

    /// The server's view of the same session, for tests.
    pub fn server_role(
        strength: Strength,
        client_random: &[u8; 32],
        server_random: &[u8; 32],
    ) -> Self {
        let mut keys = Self::new(strength, client_random, server_random);
        std::mem::swap(&mut keys.encrypt, &mut keys.decrypt);
        keys
    }

    /// MAC over the plaintext. `count`: `Some` for the salted variant (SEC_SECURE_CHECKSUM).
    pub fn mac(&self, data: &[u8], count: Option<u32>) -> [u8; 8] {
        let key = &self.mac[..self.strength.key_len()];
        let len = (data.len() as u32).to_le_bytes();
        let count = count.map(u32::to_le_bytes);
        let count: &[u8] = count.as_ref().map_or(&[], |c| c.as_slice());
        let shac = sha(&[key, &PAD1, &len, data, count]);
        let full = md5(&[key, &PAD2, &shac]);
        std::array::from_fn(|i| full[i])
    }
}

/// MACKey128 and the two FinalHash keys, all in the server's naming, before salting.
fn key_blob(client: &[u8; 32], server: &[u8; 32]) -> ([u8; 16], [u8; 16], [u8; 16]) {
    let salted = |secret: &[u8], i: &[u8]| md5(&[secret, &sha(&[i, secret, client, server])]);
    let blob = |secret: &[u8], labels: [&[u8]; 3]| -> [u8; 48] {
        let mut out = [0; 48];
        for (chunk, label) in out.chunks_exact_mut(16).zip(labels) {
            chunk.copy_from_slice(&salted(secret, label));
        }
        out
    };
    let mut pre_master = [0; 48];
    pre_master[..24].copy_from_slice(&client[..24]);
    pre_master[24..].copy_from_slice(&server[..24]);
    let master = blob(&pre_master, [b"A", b"BB", b"CCC"]);
    let keys = blob(&master, [b"X", b"YY", b"ZZZ"]);
    let part = |at: usize| -> [u8; 16] { std::array::from_fn(|i| keys[at + i]) };
    let final_hash = |k: [u8; 16]| md5(&[&k, client, server]);
    (part(0), final_hash(part(16)), final_hash(part(32)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn rc4_known_answer() {
        let mut data = *b"Plaintext";
        Rc4::new(b"Key").apply(&mut data);
        assert_eq!(hex(&data), "bbf316e8d940af0ad3");
    }

    #[test]
    fn salts_reduce_keys() {
        let (c, s) = ([1; 32], [2; 32]);
        let k40 = SessionKeys::new(Strength::Bits40, &c, &s);
        assert_eq!(k40.mac[..3], [0xd1, 0x26, 0x9e]);
        assert_eq!(k40.encrypt.current[..3], [0xd1, 0x26, 0x9e]);
        let k56 = SessionKeys::new(Strength::Bits56, &c, &s);
        assert_eq!(k56.mac[0], 0xd1);
        assert_eq!(k56.mac[1..8], k56_unsalted_mac(&c, &s)[1..8]);
    }

    fn k56_unsalted_mac(c: &[u8; 32], s: &[u8; 32]) -> [u8; 16] {
        key_blob(c, s).0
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
            }
            assert_ne!(client.encrypt.current, first);
            assert_eq!(client.encrypt.total(), 2 * UPDATE_INTERVAL + 3);
        }
    }
}
