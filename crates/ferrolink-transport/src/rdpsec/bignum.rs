//! Just enough big-number arithmetic for one RSA public-key operation (MS-RDPBCGR 5.3.4.1).
//!
//! `modpow` works on odd moduli with Montgomery multiplication. The operands are public except
//! the base (the client random); the multiplications touch every limb regardless of the value,
//! and the exponent is public, so timing reveals nothing useful.

use super::Error;

/// Largest modulus accepted, in 32-bit limbs (8192 bits).
const MAX_LIMBS: usize = 256;

/// Little-endian limbs without leading (high) zero limbs.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Big(Vec<u32>);

impl Big {
    /// From big-endian bytes (X.509 integers).
    pub(crate) fn from_be(bytes: &[u8]) -> Self {
        let mut limbs: Vec<u32> = bytes
            .rchunks(4)
            .map(|c| c.iter().fold(0_u32, |acc, b| (acc << 8) | u32::from(*b)))
            .collect();
        trim(&mut limbs);
        Self(limbs)
    }

    /// From little-endian bytes (the RDP wire format).
    pub(crate) fn from_le(bytes: &[u8]) -> Self {
        let mut limbs: Vec<u32> = bytes
            .chunks(4)
            .map(|c| {
                c.iter()
                    .rev()
                    .fold(0_u32, |acc, b| (acc << 8) | u32::from(*b))
            })
            .collect();
        trim(&mut limbs);
        Self(limbs)
    }

    /// Little-endian bytes, zero padded (or cut, if it does not fit) to exactly `len` bytes.
    pub(crate) fn to_le(&self, len: usize) -> Vec<u8> {
        let mut out: Vec<u8> = self.0.iter().flat_map(|l| l.to_le_bytes()).collect();
        out.resize(len, 0);
        out
    }

    /// Number of significant bits; 0 for zero.
    pub(crate) fn bits(&self) -> usize {
        match self.0.last() {
            None => 0,
            Some(top) => self.0.len().saturating_mul(32) - top.leading_zeros() as usize,
        }
    }

    fn is_odd(&self) -> bool {
        self.0.first().is_some_and(|l| l & 1 == 1)
    }

    /// `self < other`.
    fn lt(&self, other: &Self) -> bool {
        cmp(&self.0, &other.0) == std::cmp::Ordering::Less
    }

    /// `self ^ exponent mod modulus`. The modulus must be odd, at least 3 and at most 8192 bits,
    /// the exponent at least 1, and `self` smaller than the modulus.
    pub(crate) fn modpow(&self, exponent: u64, modulus: &Self) -> Result<Self, Error> {
        if exponent == 0 {
            return Err(Error::Certificate("rsa operand"));
        }
        let bits = (0..64 - exponent.leading_zeros())
            .rev()
            .map(|bit| (exponent >> bit) & 1 == 1);
        self.pow_bits(bits, modulus)
    }

    /// Like [`Self::modpow`] with an exponent of any size; the tests play the server with it.
    #[cfg(test)]
    pub(crate) fn modpow_big(&self, exponent: &Self, modulus: &Self) -> Result<Self, Error> {
        let top = exponent.bits();
        let bits = (0..top).rev().map(|bit| {
            exponent
                .0
                .get(bit / 32)
                .is_some_and(|limb| (limb >> (bit % 32)) & 1 == 1)
        });
        self.pow_bits(bits, modulus)
    }

    /// Square and multiply over `bits`, most significant first.
    fn pow_bits(&self, bits: impl Iterator<Item = bool>, modulus: &Self) -> Result<Self, Error> {
        let k = modulus.0.len();
        if !modulus.is_odd() || modulus.bits() < 2 || k > MAX_LIMBS {
            return Err(Error::Certificate("modulus"));
        }
        if !self.lt(modulus) {
            return Err(Error::Certificate("rsa operand"));
        }
        let ctx = Montgomery::new(&modulus.0);
        let mut base = self.0.clone();
        base.resize(k, 0);
        let base = ctx.mul(&base, &ctx.r2);
        let mut acc = ctx.r.clone();
        for bit in bits {
            acc = ctx.mul(&acc, &acc);
            if bit {
                acc = ctx.mul(&acc, &base);
            }
        }
        let mut one = vec![0_u32; k];
        one[0] = 1;
        let mut out = ctx.mul(&acc, &one);
        trim(&mut out);
        Ok(Self(out))
    }
}

fn trim(limbs: &mut Vec<u32>) {
    while limbs.last() == Some(&0) {
        limbs.pop();
    }
}

/// Compares equal-length or trimmed little-endian numbers.
fn cmp(a: &[u32], b: &[u32]) -> std::cmp::Ordering {
    let (la, lb) = (significant(a), significant(b));
    la.cmp(&lb).then_with(|| {
        a.iter()
            .take(la)
            .rev()
            .zip(b.iter().take(lb).rev())
            .map(|(x, y)| x.cmp(y))
            .find(|o| o.is_ne())
            .unwrap_or(std::cmp::Ordering::Equal)
    })
}

fn significant(a: &[u32]) -> usize {
    a.iter().rposition(|l| *l != 0).map_or(0, |p| p + 1)
}

struct Montgomery<'a> {
    n: &'a [u32],
    /// `-n^-1 mod 2^32`.
    n0: u32,
    /// `R mod n`, `R = 2^(32 k)`.
    r: Vec<u32>,
    /// `R^2 mod n`.
    r2: Vec<u32>,
}

impl<'a> Montgomery<'a> {
    /// `n` is odd, at least 2 bits and has a non-zero top limb.
    fn new(n: &'a [u32]) -> Self {
        let k = n.len();
        // Newton iteration for the inverse of an odd number mod 2^32.
        let mut inv = n[0];
        for _ in 0..5 {
            inv = inv.wrapping_mul(2_u32.wrapping_sub(n[0].wrapping_mul(inv)));
        }
        let mut x = vec![0_u32; k];
        x[0] = 1;
        let mut r = Vec::new();
        for step in 1..=64 * k {
            double_mod(&mut x, n);
            if step == 32 * k {
                r = x.clone();
            }
        }
        Self {
            n,
            n0: inv.wrapping_neg(),
            r,
            r2: x,
        }
    }

    /// Montgomery product `a * b / R mod n` of two numbers below `n`, each `k` limbs.
    fn mul(&self, a: &[u32], b: &[u32]) -> Vec<u32> {
        let k = self.n.len();
        let mut t = vec![0_u32; k + 2];
        for &bi in b.iter().take(k) {
            let mut carry = 0_u64;
            for (tj, &aj) in t.iter_mut().zip(a.iter()).take(k) {
                let sum = u64::from(*tj) + u64::from(aj) * u64::from(bi) + carry;
                *tj = sum as u32;
                carry = sum >> 32;
            }
            let sum = u64::from(t[k]) + carry;
            t[k] = sum as u32;
            t[k + 1] = (sum >> 32) as u32;

            let m = t[0].wrapping_mul(self.n0);
            let mut carry = (u64::from(t[0]) + u64::from(m) * u64::from(self.n[0])) >> 32;
            for j in 1..k {
                let sum = u64::from(t[j]) + u64::from(m) * u64::from(self.n[j]) + carry;
                t[j - 1] = sum as u32;
                carry = sum >> 32;
            }
            let sum = u64::from(t[k]) + carry;
            t[k - 1] = sum as u32;
            t[k] = t[k + 1].wrapping_add((sum >> 32) as u32);
        }
        let overflow = t[k] != 0;
        t.truncate(k);
        if overflow || cmp(&t, self.n) != std::cmp::Ordering::Less {
            sub_in_place(&mut t, self.n);
        }
        t
    }
}

/// `x = 2x mod n` for `x < n`.
fn double_mod(x: &mut [u32], n: &[u32]) {
    let mut carry = 0_u32;
    for limb in x.iter_mut() {
        let next = *limb >> 31;
        *limb = (*limb << 1) | carry;
        carry = next;
    }
    if carry != 0 || cmp(x, n) != std::cmp::Ordering::Less {
        sub_in_place(x, n);
    }
}

/// `a -= b` modulo `2^(32 len)`.
fn sub_in_place(a: &mut [u32], b: &[u32]) {
    let mut borrow = 0_i64;
    for (i, limb) in a.iter_mut().enumerate() {
        let sub = i64::from(*limb) - i64::from(b.get(i).copied().unwrap_or(0)) - borrow;
        *limb = sub as u32;
        borrow = i64::from(sub < 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_be(s: &str) -> Vec<u8> {
        let s = if s.len() % 2 == 1 {
            format!("0{s}")
        } else {
            s.to_owned()
        };
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("test vector"))
            .collect()
    }

    #[test]
    fn matches_python_pow() {
        let vectors = include_str!("testdata/modpow_vectors.txt");
        let mut count = 0;
        for line in vectors
            .lines()
            .filter(|l| !l.starts_with('#') && !l.is_empty())
        {
            let f: Vec<&str> = line.split(' ').collect();
            let n = Big::from_be(&hex_be(f[0]));
            let e: u64 = f[1].parse().expect("exponent");
            let b = Big::from_be(&hex_be(f[2]));
            let expected = Big::from_be(&hex_be(f[3]));
            assert_eq!(b.modpow(e, &n).expect("modpow"), expected, "vector {count}");
            count += 1;
        }
        assert_eq!(count, 7);
    }

    #[test]
    fn rejects_bad_operands() {
        let odd = Big::from_be(&[0xff, 0xff, 0xff, 0xfb]);
        let even = Big::from_be(&[0xff, 0xff, 0xff, 0xfa]);
        let two = Big::from_be(&[2]);
        assert!(two.modpow(3, &even).is_err());
        assert!(two.modpow(0, &odd).is_err());
        assert!(Big::from_be(&[]).modpow(3, &Big::from_be(&[])).is_err());
        assert!(Big::from_be(&[1]).modpow(3, &Big::from_be(&[1])).is_err());
        // base not below the modulus
        assert!(odd.modpow(3, &odd).is_err());
        // oversized modulus
        let mut huge = vec![0xff_u8; 1100];
        huge[1099] = 0xfb;
        assert!(two.modpow(3, &Big::from_be(&huge)).is_err());
        assert_eq!(two.modpow(3, &odd).expect("small"), Big::from_be(&[8]));
    }

    #[test]
    fn byte_conversions() {
        let n = Big::from_le(&[1, 2, 3, 4, 5, 0, 0]);
        assert_eq!(n, Big::from_be(&[5, 4, 3, 2, 1]));
        assert_eq!(n.bits(), 35);
        assert_eq!(n.to_le(7), [1, 2, 3, 4, 5, 0, 0]);
        assert_eq!(n.to_le(3), [1, 2, 3]);
        assert_eq!(Big::from_le(&[]).bits(), 0);
    }
}
