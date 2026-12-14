//! Server certificate (MS-RDPBCGR 2.2.1.4.3.1) and client random encryption (5.3.4.1).
//!
//! Neither certificate form is verified: the proprietary one is signed with a key that the
//! specification publishes, and an X.509 chain here comes from a Terminal Services licensing CA
//! that the client has no reason to trust. Standard RDP Security does not authenticate the
//! server; the warning the user confirms says so.

use x509_parser::prelude::FromDer as _;

use super::bignum::Big;
use super::Error;

/// Smallest accepted modulus in bytes (the 512-bit keys of the proprietary certificate).
const MIN_MODULUS: usize = 64;
/// Largest accepted modulus in bytes (8192 bits).
const MAX_MODULUS: usize = 1024;
/// Most certificates in an X.509 chain.
const MAX_CHAIN: u32 = 16;

/// The RSA public key of the server.
pub(crate) struct PublicKey {
    modulus: Big,
    exponent: u64,
}

impl PublicKey {
    fn new(modulus: Big, exponent: u64) -> Result<Self, Error> {
        let len = modulus.bits().div_ceil(8);
        if !(MIN_MODULUS..=MAX_MODULUS).contains(&len) {
            return Err(Error::Certificate("modulus size"));
        }
        if modulus.to_le(1).first().is_none_or(|low| low & 1 == 0) {
            return Err(Error::Certificate("even modulus"));
        }
        if exponent < 3 {
            return Err(Error::Certificate("public exponent"));
        }
        Ok(Self { modulus, exponent })
    }

    /// Raw RSA on the little-endian client random. The result is little-endian: the modulus
    /// length plus 8 zero bytes.
    pub(crate) fn encrypt(&self, client_random: &[u8; 32]) -> Result<Vec<u8>, Error> {
        let encrypted = Big::from_le(client_random).modpow(self.exponent, &self.modulus)?;
        Ok(encrypted.to_le(self.modulus.bits().div_ceil(8).saturating_add(8)))
    }
}

fn u32_at(data: &[u8], at: usize) -> Result<u32, Error> {
    let end = at.checked_add(4).ok_or(Error::Malformed("certificate"))?;
    match data.get(at..end) {
        Some(&[a, b, c, d]) => Ok(u32::from_le_bytes([a, b, c, d])),
        _ => Err(Error::Malformed("certificate")),
    }
}

/// Parses `serverCertificate` of TS_UD_SC_SEC1.
pub(crate) fn public_key(cert: &[u8]) -> Result<PublicKey, Error> {
    // The top bit of dwVersion marks a temporary key and is not interesting here.
    match u32_at(cert, 0)? & 0x7fff_ffff {
        1 => proprietary(cert),
        2 => x509_chain(cert),
        _ => Err(Error::Certificate("unknown version")),
    }
}

fn proprietary(cert: &[u8]) -> Result<PublicKey, Error> {
    // version, sigAlg, keyAlg, then blob type (u16) + blob length (u16), then RSA_PUBLIC_KEY.
    const KEY: usize = 16;
    let magic = cert
        .get(KEY..KEY + 4)
        .ok_or(Error::Malformed("certificate"))?;
    if magic != b"RSA1" {
        return Err(Error::Certificate("no RSA1 key"));
    }
    let keylen = usize::try_from(u32_at(cert, KEY + 4)?).map_err(|_| Error::Certificate("key"))?;
    let bitlen = usize::try_from(u32_at(cert, KEY + 8)?).map_err(|_| Error::Certificate("key"))?;
    let exponent = u32_at(cert, KEY + 16)?;
    if bitlen > MAX_MODULUS * 8 {
        return Err(Error::Certificate("modulus size"));
    }
    let len = bitlen / 8;
    if keylen != len + 8 {
        return Err(Error::Certificate("inconsistent key length"));
    }
    let modulus = cert
        .get(KEY + 20..KEY + 20 + len)
        .ok_or(Error::Malformed("certificate"))?;
    PublicKey::new(Big::from_le(modulus), u64::from(exponent))
}

fn x509_chain(cert: &[u8]) -> Result<PublicKey, Error> {
    let count = u32_at(cert, 4)?;
    if !(1..=MAX_CHAIN).contains(&count) {
        return Err(Error::Certificate("chain length"));
    }
    let mut at = 8_usize;
    let mut leaf: &[u8] = &[];
    for _ in 0..count {
        let len = usize::try_from(u32_at(cert, at)?).map_err(|_| Error::Certificate("chain"))?;
        at += 4;
        let end = at
            .checked_add(len)
            .ok_or(Error::Malformed("certificate chain"))?;
        leaf = cert
            .get(at..end)
            .ok_or(Error::Malformed("certificate chain"))?;
        at = end;
    }
    let (_, x509) =
        x509_parser::parse_x509_certificate(leaf).map_err(|_| Error::Certificate("X.509 parse"))?;
    // Read the bit string directly: Terminal Services certificates can name a signature
    // algorithm OID as the key algorithm, which OID-based dispatch rejects.
    let (_, key) =
        x509_parser::public_key::RSAPublicKey::from_der(&x509.public_key().subject_public_key.data)
            .map_err(|_| Error::Certificate("X.509 public key"))?;
    let exponent = key
        .exponent
        .iter()
        .skip_while(|b| **b == 0)
        .try_fold(0_u64, |acc, b| {
            acc.checked_mul(256).map(|shifted| shifted | u64::from(*b))
        })
        .ok_or(Error::Certificate("public exponent"))?;
    PublicKey::new(Big::from_be(key.modulus), exponent)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn bytes(hex: &str) -> Vec<u8> {
        let hex: String = hex.split_whitespace().collect();
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("test hex"))
            .collect()
    }

    // MS-RDPBCGR 4.8, "Java code to encrypt and decrypt a sample client random" (little-endian).
    pub(crate) const MODULUS: &str = "
        37a870fe9ab9a854cb9879447ab9eb3806ea26a147ea19705df352887021b59e
        50b4e1f51ad82d514d1aad797c8946b0cc667402d8285d9dd7cafc600f38f9b3";
    /// The private exponent of the same example (little-endian).
    pub(crate) const PRIVATE: &str = "
        c107e7d4d3388d36f59e8b960d5565082825a32ec768d644852d32f672a89bba
        5e8282f05c0ceb6b126aa74515ce41e003e5e66ddffd58610b07a47bb3f37194";

    /// The proprietary certificate of the specification example.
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

    fn chain(certs: &[&[u8]]) -> Vec<u8> {
        let mut cert = Vec::new();
        cert.extend(0x8000_0002_u32.to_le_bytes());
        cert.extend(u32::try_from(certs.len()).expect("small").to_le_bytes());
        for der in certs {
            cert.extend(u32::try_from(der.len()).expect("small").to_le_bytes());
            cert.extend(*der);
        }
        cert.extend([0; 16]);
        cert
    }

    #[test]
    fn spec_rsa_example_encrypts_to_the_known_ciphertext() {
        let mut random = [0_u8; 32];
        random[0] = 0xff;
        random[1] = 0xee;
        random[31] = 0xff;
        let key = public_key(&spec_certificate()).expect("spec certificate");
        let encrypted = key.encrypt(&random).expect("encrypt");
        assert_eq!(encrypted.len(), 72);
        assert_eq!(encrypted[64..], [0; 8]);
        // Computed with Python pow(); the same script checked that decrypting it with the
        // private exponent printed in MS-RDPBCGR 4.8 returns the random.
        let expected = bytes("c0129666be28607bb0b403feda386ab9399d10a276b88b4ce4259a229ee00134d4c13738b7ef500955c5b335179ebd9e45933cd85de67ca9c3702e18f22371090000000000000000");
        assert_eq!(encrypted, expected);
    }

    #[test]
    fn x509_chain_takes_the_last_certificate() {
        let ca: &[u8] = include_bytes!("testdata/ca.der");
        let leaf: &[u8] = include_bytes!("testdata/leaf.der");
        let key = public_key(&chain(&[ca, leaf])).expect("chain");
        // The leaf has a 1024-bit key, the CA a 2048-bit key.
        assert_eq!(key.modulus.bits(), 1024);
        assert_eq!(key.exponent, 65537);
        let encrypted = key.encrypt(&[9; 32]).expect("encrypt");
        assert_eq!(encrypted.len(), 128 + 8);
    }

    #[test]
    fn truncated_certificates_are_refused() {
        let cert = spec_certificate();
        for len in 0..cert.len() - 8 {
            assert!(public_key(&cert[..len]).is_err(), "length {len}");
        }
        let ca: &[u8] = include_bytes!("testdata/ca.der");
        let full = chain(&[ca]);
        for len in 0..full.len() - 16 {
            assert!(public_key(&full[..len]).is_err(), "chain length {len}");
        }
    }

    #[test]
    fn hostile_certificates_are_refused() {
        // unknown version, empty chain, too long a chain, a blob longer than the data
        assert!(public_key(&[7, 0, 0, 0]).is_err());
        assert!(public_key(&chain(&[])).is_err());
        let ca: &[u8] = include_bytes!("testdata/ca.der");
        assert!(public_key(&chain(&[ca; 17])).is_err());
        let mut long = chain(&[ca]);
        long[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(public_key(&long).is_err());
        // not a certificate at all
        assert!(public_key(&chain(&[&[0x30, 0x03, 1, 2, 3]])).is_err());

        let mut cert = spec_certificate();
        // exponent 1, exponent 0, even modulus, inconsistent lengths, huge bit length, no magic
        cert[32..36].copy_from_slice(&1_u32.to_le_bytes());
        assert!(public_key(&cert).is_err());
        cert[32..36].copy_from_slice(&0_u32.to_le_bytes());
        assert!(public_key(&cert).is_err());
        let mut cert = spec_certificate();
        cert[36] &= 0xfe;
        assert!(public_key(&cert).is_err());
        let mut cert = spec_certificate();
        cert[20..24].copy_from_slice(&80_u32.to_le_bytes());
        assert!(public_key(&cert).is_err());
        let mut cert = spec_certificate();
        cert[24..28].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(public_key(&cert).is_err());
        let mut cert = spec_certificate();
        cert[16] = b'X';
        assert!(public_key(&cert).is_err());
        // a 256-bit modulus is too small to be an RSA key for this protocol
        let mut cert = spec_certificate();
        cert[20..24].copy_from_slice(&40_u32.to_le_bytes());
        cert[24..28].copy_from_slice(&256_u32.to_le_bytes());
        assert!(public_key(&cert).is_err());
    }
}
