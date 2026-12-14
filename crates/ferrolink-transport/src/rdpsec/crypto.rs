//! RC4 and MD5, the two primitives of Standard RDP Security that the workspace has no crate for.
//!
//! Both are broken for any new use; they exist here only because the protocol (MS-RDPBCGR 5.3)
//! demands them. Key material is zeroed on drop.

use zeroize::Zeroize;

/// RC4 stream cipher (the keystream is XORed, so encrypting and decrypting are the same call).
pub(crate) struct Rc4 {
    s: [u8; 256],
    i: u8,
    j: u8,
}

impl Rc4 {
    /// Key schedule. An empty key yields a cipher with the identity permutation as state: callers
    /// in this module never pass one.
    pub(crate) fn new(key: &[u8]) -> Self {
        let mut s = [0_u8; 256];
        for (slot, value) in s.iter_mut().zip(0..=255_u8) {
            *slot = value;
        }
        let mut j = 0_u8;
        if !key.is_empty() {
            for (i, k) in (0..256_usize).zip(key.iter().cycle()) {
                j = j.wrapping_add(s[i]).wrapping_add(*k);
                s.swap(i, usize::from(j));
            }
        }
        Self { s, i: 0, j: 0 }
    }

    /// XORs the keystream into `data`.
    pub(crate) fn apply(&mut self, data: &mut [u8]) {
        for byte in data {
            self.i = self.i.wrapping_add(1);
            self.j = self.j.wrapping_add(self.s[usize::from(self.i)]);
            self.s.swap(usize::from(self.i), usize::from(self.j));
            let k = self.s[usize::from(self.i)].wrapping_add(self.s[usize::from(self.j)]);
            *byte ^= self.s[usize::from(k)];
        }
    }
}

impl Drop for Rc4 {
    fn drop(&mut self) {
        self.s.zeroize();
        self.i = 0;
        self.j = 0;
    }
}

const MD5_S: [u32; 64] = [
    7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9,
    14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15,
    21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
];

/// `floor(2^32 * abs(sin(i + 1)))` as a table, so that no floating point is involved.
const MD5_K: [u32; 64] = [
    0xd76a_a478,
    0xe8c7_b756,
    0x2420_70db,
    0xc1bd_ceee,
    0xf57c_0faf,
    0x4787_c62a,
    0xa830_4613,
    0xfd46_9501,
    0x6980_98d8,
    0x8b44_f7af,
    0xffff_5bb1,
    0x895c_d7be,
    0x6b90_1122,
    0xfd98_7193,
    0xa679_438e,
    0x49b4_0821,
    0xf61e_2562,
    0xc040_b340,
    0x265e_5a51,
    0xe9b6_c7aa,
    0xd62f_105d,
    0x0244_1453,
    0xd8a1_e681,
    0xe7d3_fbc8,
    0x21e1_cde6,
    0xc337_07d6,
    0xf4d5_0d87,
    0x455a_14ed,
    0xa9e3_e905,
    0xfcef_a3f8,
    0x676f_02d9,
    0x8d2a_4c8a,
    0xfffa_3942,
    0x8771_f681,
    0x6d9d_6122,
    0xfde5_380c,
    0xa4be_ea44,
    0x4bde_cfa9,
    0xf6bb_4b60,
    0xbebf_bc70,
    0x289b_7ec6,
    0xeaa1_27fa,
    0xd4ef_3085,
    0x0488_1d05,
    0xd9d4_d039,
    0xe6db_99e5,
    0x1fa2_7cf8,
    0xc4ac_5665,
    0xf429_2244,
    0x432a_ff97,
    0xab94_23a7,
    0xfc93_a039,
    0x655b_59c3,
    0x8f0c_cc92,
    0xffef_f47d,
    0x8584_5dd1,
    0x6fa8_7e4f,
    0xfe2c_e6e0,
    0xa301_4314,
    0x4e08_11a1,
    0xf753_7e82,
    0xbd3a_f235,
    0x2ad7_d2bb,
    0xeb86_d391,
];

/// MD5 of the concatenation of `parts` (RFC 1321).
pub(crate) fn md5(parts: &[&[u8]]) -> [u8; 16] {
    let mut hasher = Md5::new();
    for part in parts {
        hasher.update(part);
    }
    hasher.finish()
}

struct Md5 {
    state: [u32; 4],
    block: [u8; 64],
    fill: usize,
    total: u64,
}

impl Md5 {
    fn new() -> Self {
        Self {
            state: [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476],
            block: [0; 64],
            fill: 0,
            total: 0,
        }
    }

    fn update(&mut self, bytes: &[u8]) {
        self.total = self.total.wrapping_add(bytes.len() as u64);
        self.push(bytes);
    }

    fn push(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.block[self.fill] = b;
            self.fill += 1;
            if self.fill == 64 {
                md5_block(&mut self.state, &self.block);
                self.fill = 0;
            }
        }
    }

    fn finish(mut self) -> [u8; 16] {
        let bits = self.total.wrapping_mul(8);
        self.push(&[0x80]);
        while self.fill != 56 {
            self.push(&[0]);
        }
        self.push(&bits.to_le_bytes());
        let mut out = [0_u8; 16];
        for (chunk, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(self.state) {
            *chunk = word.to_le_bytes();
        }
        self.block.zeroize();
        out
    }
}

fn md5_block(state: &mut [u32; 4], block: &[u8; 64]) {
    let mut m = [0_u32; 16];
    for (word, bytes) in m.iter_mut().zip(block.as_chunks::<4>().0) {
        *word = u32::from_le_bytes(*bytes);
    }
    let [mut a, mut b, mut c, mut d] = *state;
    for (i, (&shift, &k)) in MD5_S.iter().zip(MD5_K.iter()).enumerate() {
        let (f, g) = match i / 16 {
            0 => ((b & c) | (!b & d), i),
            1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
            2 => (b ^ c ^ d, (3 * i + 5) % 16),
            _ => (c ^ (b | !d), (7 * i) % 16),
        };
        let rotated = a
            .wrapping_add(f)
            .wrapping_add(k)
            .wrapping_add(m[g])
            .rotate_left(shift);
        a = d;
        d = c;
        c = b;
        b = b.wrapping_add(rotated);
    }
    state[0] = state[0].wrapping_add(a);
    state[1] = state[1].wrapping_add(b);
    state[2] = state[2].wrapping_add(c);
    state[3] = state[3].wrapping_add(d);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn rc4_known_answers() {
        // Test vectors from RFC 6229 style published examples (Wikipedia).
        let mut data = *b"Plaintext";
        Rc4::new(b"Key").apply(&mut data);
        assert_eq!(hex(&data), "bbf316e8d940af0ad3");
        let mut data = *b"pedia";
        Rc4::new(b"Wiki").apply(&mut data);
        assert_eq!(hex(&data), "1021bf0420");
        let mut data = *b"Attack at dawn";
        Rc4::new(b"Secret").apply(&mut data);
        assert_eq!(hex(&data), "45a01f645fc35b383552544b9bf5");
    }

    #[test]
    fn rc4_is_its_own_inverse_and_streams() {
        let mut a = *b"0123456789abcdef0123456789abcdef";
        let original = a;
        let (first, second) = a.split_at_mut(7);
        let mut enc = Rc4::new(b"k3y");
        enc.apply(first);
        enc.apply(second);
        Rc4::new(b"k3y").apply(&mut a);
        assert_eq!(a, original);
    }

    #[test]
    fn rc4_empty_key_does_not_panic() {
        let mut data = [1, 2, 3];
        Rc4::new(&[]).apply(&mut data);
    }

    #[test]
    fn md5_rfc1321_vectors() {
        let cases: [(&[u8], &str); 7] = [
            (b"", "d41d8cd98f00b204e9800998ecf8427e"),
            (b"a", "0cc175b9c0f1b6a831c399e269772661"),
            (b"abc", "900150983cd24fb0d6963f7d28e17f72"),
            (b"message digest", "f96b697d7cb7938d525a2f31aaf161d0"),
            (
                b"abcdefghijklmnopqrstuvwxyz",
                "c3fcd3d76192e4007dfb496cca67e13b",
            ),
            (
                b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789",
                "d174ab98d277d9f5a5611c2c9f419d9f",
            ),
            (
                b"12345678901234567890123456789012345678901234567890123456789012345678901234567890",
                "57edf4a22be3c955ac49da2e2107b67a",
            ),
        ];
        for (input, expected) in cases {
            assert_eq!(hex(&md5(&[input])), expected);
            // Splitting the input into parts must not change the digest.
            let (a, b) = input.split_at(input.len() / 2);
            assert_eq!(hex(&md5(&[a, b])), expected);
        }
    }

    #[test]
    fn md5_block_boundaries() {
        // 55, 56, 63, 64 and 65 bytes straddle the padding cases.
        let expected = [
            (55_usize, "ef1772b6dff9a122358552954ad0df65"),
            (56, "3b0c8ac703f828b04c6c197006d17218"),
            (63, "b06521f39153d618550606be297466d5"),
            (64, "014842d480b571495a4a0363793f7367"),
            (65, "c743a45e0d2e6a95cb859adae0248435"),
        ];
        for (len, digest) in expected {
            let data = vec![b'a'; len];
            assert_eq!(hex(&md5(&[&data])), digest, "length {len}");
        }
    }
}
