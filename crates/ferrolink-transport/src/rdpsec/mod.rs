//! Standard RDP Security (RC4) for servers that offer nothing else (MS-RDPBCGR 5.3).
//!
//! **This is the weak, legacy protection of RDP.** The server's key is not authenticated, the
//! cipher is RC4 with keys derived through MD5 and SHA-1, and the user name can leave in the
//! clear. Anyone on the network path may read or change the session, including the password.
//! The caller must have the user's explicit, per-connection consent before using this module
//! (settings `legacy_security`, a warning dialog), and must never fall back to it silently.
//!
//! The module is a filter between the socket and IronRDP, which only understands servers with
//! `ENCRYPTION_LEVEL_NONE`: see [`wrap`]. It is implemented from Microsoft's open specification;
//! no code from FreeRDP, rdesktop or IronRDP pull request 2105 was used.
//!
//! Supported: 40, 56 and 128 bit RC4, levels low, client compatible and high, proprietary and
//! X.509 server certificates, key updates every 4096 packets, slow-path and fast-path PDUs.
//! Refused with an [`Error`]: FIPS, methods the client did not offer, unencrypted data where
//! encryption is required, MAC failures, malformed frames, and (unless
//! [`Options::allow_no_encryption`]) servers that encrypt nothing.
//!
//! Logging: only counters and the negotiated method and level. Keys, randoms, decrypted
//! payloads, credentials and input are never formatted; no type here implements `Debug` with
//! key material.

mod bignum;
mod cert;
mod crypto;
mod filter;
mod frame;
mod keys;
mod negotiate;
mod stream;

pub use negotiate::{classify_confirm, probe, probe_request, ServerChoice};
pub use stream::{wrap, LegacyHandle, Wrapped};

/// The security layer failed or the server asked for something that is refused.
///
/// No variant carries key material or packet contents.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// A frame or structure could not be parsed.
    #[error("malformed {0}")]
    Malformed(&'static str),
    /// The server chose something that is not implemented or not offered (FIPS, unknown method).
    #[error("unsupported: {0}")]
    Unsupported(&'static str),
    /// The server's certificate or public key was refused.
    #[error("server certificate: {0}")]
    Certificate(&'static str),
    /// A server packet failed its integrity check. `packet` counts from 0.
    #[error("integrity check failed on server packet {packet}")]
    Mac {
        /// Index of the packet, counted per direction since the start of the session.
        packet: u32,
    },
    /// The server sent data without encryption where encryption is required.
    #[error("the server sent unencrypted data")]
    Unencrypted,
    /// The server offers no encryption at all and the caller did not allow that.
    #[error("the server offers no encryption at all")]
    NoEncryption,
    /// The connection ended in the middle of a frame.
    #[error("the connection closed in the middle of a frame")]
    Truncated,
    /// The operating system's random number source failed.
    #[error("no random number source")]
    Random,
    /// Socket error.
    #[error("i/o error: {0:?}")]
    Io(std::io::ErrorKind),
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.kind())
    }
}

/// Policy for one legacy connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// `encryptionMethods` to advertise: any of 0x01 (40 bit), 0x08 (56 bit), 0x02 (128 bit).
    /// A server that selects something else is refused.
    pub methods: u32,
    /// Accept a server whose security level is none: nothing is encrypted, the password
    /// travels in the clear. Off by default.
    pub allow_no_encryption: bool,
    /// Remove the `Cookie: mstshash=<user>` routing cookie from the X.224 request, so the user
    /// name does not leave in the clear. On by default; turn off only for a connection broker
    /// that routes by cookie.
    pub strip_cookie: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            methods: 0x01 | 0x08 | 0x02,
            allow_no_encryption: false,
            strip_cookie: true,
        }
    }
}

/// What was negotiated. Contains no key material.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Info {
    /// `encryptionMethod` the server selected: 0x01, 0x02, 0x08, or 0 for none.
    pub method: u32,
    /// `encryptionLevel`: 0 none, 1 low, 2 client compatible, 3 high.
    pub level: u32,
    /// The server sent an X.509 certificate chain instead of the proprietary certificate.
    pub x509: bool,
    /// Packets encrypted so far, client to server.
    pub sent: u32,
    /// Packets decrypted so far, server to client.
    pub received: u32,
}

impl Info {
    /// RC4 key size in bits (40, 56 or 128), or 0 when nothing is encrypted.
    pub fn key_bits(&self) -> u16 {
        match self.method {
            0x01 => 40,
            0x08 => 56,
            0x02 => 128,
            _ => 0,
        }
    }
}

/// Drives the filter with arbitrary bytes. For the fuzz target (feature `fuzzing`): it must
/// never panic, whatever `data` holds. Not part of the product build.
#[cfg(feature = "fuzzing")]
#[doc(hidden)]
pub fn fuzz_frames(data: &[u8]) {
    filter::fuzz(data);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_carry_no_payload() {
        // Display text is fixed; no variant can hold bytes.
        assert_eq!(
            Error::Mac { packet: 3 }.to_string(),
            "integrity check failed on server packet 3"
        );
        assert_eq!(Info::default().key_bits(), 0);
    }
}
