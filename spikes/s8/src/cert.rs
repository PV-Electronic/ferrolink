//! Server certificate (MS-RDPBCGR 2.2.1.4.3.1) and client random encryption (5.3.4.1).
//!
//! Neither certificate form is verified: the proprietary one is signed with a key that the
//! specification publishes, and an X.509 chain here comes from a Terminal Services licensing CA
//! the client does not trust. Standard RDP Security does not authenticate the server.

use num_bigint::BigUint;
use x509_parser::prelude::FromDer as _;

use crate::Error;

/// Smallest accepted modulus in bytes (the 512-bit keys of the proprietary certificate).
const MIN_MODULUS: usize = 64;
const MAX_MODULUS: usize = 1024;

/// Big-endian, no leading zeros.
pub struct PublicKey {
    modulus: BigUint,
    exponent: BigUint,
}

impl PublicKey {
    fn new(modulus: BigUint, exponent: BigUint) -> Result<Self, Error> {
        let len = modulus.bits().div_ceil(8) as usize;
        if !(MIN_MODULUS..=MAX_MODULUS).contains(&len) {
            return Err(Error::Certificate("modulus size"));
        }
        if exponent < BigUint::from(3_u8) {
            return Err(Error::Certificate("public exponent"));
        }
        Ok(Self { modulus, exponent })
    }

    /// Raw RSA on the little-endian client random; the result is little-endian, modulus length
    /// plus 8 zero bytes.
    pub fn encrypt(&self, client_random: &[u8; 32]) -> Vec<u8> {
        let mut out = BigUint::from_bytes_le(client_random)
            .modpow(&self.exponent, &self.modulus)
            .to_bytes_le();
        out.resize(self.modulus.bits().div_ceil(8) as usize + 8, 0);
        out
    }
}

fn u32_at(data: &[u8], at: usize) -> Result<u32, Error> {
    let bytes = data.get(at..at + 4).ok_or(Error::Malformed("certificate"))?;
    Ok(u32::from_le_bytes(
        bytes.try_into().map_err(|_| Error::Malformed("certificate"))?,
    ))
}

/// Parses `serverCertificate` of TS_UD_SC_SEC1.
pub fn public_key(cert: &[u8]) -> Result<PublicKey, Error> {
    match u32_at(cert, 0)? & 0x7fff_ffff {
        1 => proprietary(cert),
        2 => x509_chain(cert),
        _ => Err(Error::Certificate("unknown version")),
    }
}

fn proprietary(cert: &[u8]) -> Result<PublicKey, Error> {
    // version, sigAlg, keyAlg, then blob type (u16) + blob length (u16), then RSA_PUBLIC_KEY.
    const KEY: usize = 16;
    let magic = cert.get(KEY..KEY + 4).ok_or(Error::Malformed("certificate"))?;
    if magic != b"RSA1" {
        return Err(Error::Certificate("no RSA1 key"));
    }
    let keylen = u32_at(cert, KEY + 4)? as usize;
    let bitlen = u32_at(cert, KEY + 8)? as usize;
    let exponent = u32_at(cert, KEY + 16)?;
    let len = bitlen / 8;
    if keylen != len + 8 {
        return Err(Error::Certificate("inconsistent key length"));
    }
    let modulus = cert
        .get(KEY + 20..KEY + 20 + len)
        .ok_or(Error::Malformed("certificate"))?;
    PublicKey::new(BigUint::from_bytes_le(modulus), BigUint::from(exponent))
}

fn x509_chain(cert: &[u8]) -> Result<PublicKey, Error> {
    let count = u32_at(cert, 4)?;
    if !(1..=16).contains(&count) {
        return Err(Error::Certificate("chain length"));
    }
    let mut at = 8;
    let mut leaf: &[u8] = &[];
    for _ in 0..count {
        let len = u32_at(cert, at)? as usize;
        at += 4;
        leaf = cert
            .get(at..at.saturating_add(len))
            .ok_or(Error::Malformed("certificate chain"))?;
        at += len;
    }
    let (_, x509) = x509_parser::parse_x509_certificate(leaf)
        .map_err(|_| Error::Certificate("X.509 parse"))?;
    // Read the bit string directly: Terminal Services certificates can name a signature
    // algorithm OID as the key algorithm, which OID-based dispatch rejects.
    let (_, key) = x509_parser::public_key::RSAPublicKey::from_der(
        &x509.public_key().subject_public_key.data,
    )
    .map_err(|_| Error::Certificate("X.509 public key"))?;
    PublicKey::new(
        BigUint::from_bytes_be(key.modulus),
        BigUint::from_bytes_be(key.exponent),
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn bytes(hex: &str) -> Vec<u8> {
        let hex: String = hex.split_whitespace().collect();
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect()
    }

    // MS-RDPBCGR 4.8, "Java code to encrypt and decrypt a sample client random" (little-endian).
    const MODULUS: &str = "
        37a870fe9ab9a854cb9879447ab9eb3806ea26a147ea19705df352887021b59e
        50b4e1f51ad82d514d1aad797c8946b0cc667402d8285d9dd7cafc600f38f9b3";
    const PRIVATE: &str = "
        c107e7d4d3388d36f59e8b960d5565082825a32ec768d644852d32f672a89bba
        5e8282f05c0ceb6b126aa74515ce41e003e5e66ddffd58610b07a47bb3f37194";

    pub(crate) fn spec_certificate() -> Vec<u8> {
        let mut cert = Vec::new();
        for v in [1_u32, 1, 1] {
            cert.extend(v.to_le_bytes());
        }
        cert.extend([0x06, 0x00, 0x5c, 0x00]);
        cert.extend(b"RSA1");
        for v in [72_u32, 512, 63, 0x0001_0001] {
            cert.extend(v.to_le_bytes());
        }
        cert.extend(bytes(MODULUS));
        cert.extend([0; 8]);
        cert
    }

    #[test]
    fn spec_rsa_example_round_trips() {
        let mut random = [0_u8; 32];
        random[0] = 0xff;
        random[1] = 0xee;
        random[31] = 0xff;
        let key = public_key(&spec_certificate()).unwrap();
        let encrypted = key.encrypt(&random);
        assert_eq!(encrypted.len(), 72);
        assert_eq!(encrypted[64..], [0; 8]);
        let d = BigUint::from_bytes_le(&bytes(PRIVATE));
        let n = BigUint::from_bytes_le(&bytes(MODULUS));
        let plain = BigUint::from_bytes_le(&encrypted[..64]).modpow(&d, &n);
        assert_eq!(plain, BigUint::from_bytes_le(&random));
    }

    #[test]
    fn x509_chain_takes_the_last_certificate() {
        let ca: &[u8] = include_bytes!("../testdata/ca.der");
        let leaf: &[u8] = include_bytes!("../testdata/leaf.der");
        let mut cert = Vec::new();
        cert.extend(0x8000_0002_u32.to_le_bytes());
        cert.extend(2_u32.to_le_bytes());
        for der in [ca, leaf] {
            cert.extend((der.len() as u32).to_le_bytes());
            cert.extend(der);
        }
        cert.extend([0; 16]);
        let key = public_key(&cert).unwrap();
        // The leaf has a 1024-bit key, the CA a 2048-bit key.
        assert_eq!(key.modulus.bits(), 1024);
    }

    #[test]
    fn truncated_certificates_are_refused() {
        let cert = spec_certificate();
        for len in 0..cert.len() - 8 {
            assert!(public_key(&cert[..len]).is_err(), "length {len}");
        }
    }
}
