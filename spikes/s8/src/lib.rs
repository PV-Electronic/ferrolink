//! Spike S8: Standard RDP Security (RC4) as a filter below IronRDP (MS-RDPBCGR 5.3).
//!
//! IronRDP only knows ENCRYPTION_LEVEL_NONE. [`stream::wrap`] sits between the socket and
//! IronRDP, performs the security commencement and the encryption itself, and shows IronRDP a
//! server without encryption.

pub mod cert;
pub mod filter;
pub mod keys;
pub mod stream;

/// No variant carries key material or packet contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A frame or structure could not be parsed.
    Malformed(&'static str),
    /// The server chose something this code does not implement (FIPS, unknown method).
    Unsupported(&'static str),
    /// The server's certificate or public key was refused.
    Certificate(&'static str),
    /// A server packet failed its MAC check. `packet` counts from 0.
    Mac { packet: u32 },
    /// The server sent data without encryption where encryption is required.
    Unencrypted,
    /// Socket error.
    Io(std::io::ErrorKind),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed(what) => write!(f, "malformed {what}"),
            Self::Unsupported(what) => write!(f, "unsupported: {what}"),
            Self::Certificate(what) => write!(f, "server certificate: {what}"),
            Self::Mac { packet } => write!(f, "MAC check failed on server packet {packet}"),
            Self::Unencrypted => f.write_str("unencrypted data from the server"),
            Self::Io(kind) => write!(f, "I/O error: {kind}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.kind())
    }
}
