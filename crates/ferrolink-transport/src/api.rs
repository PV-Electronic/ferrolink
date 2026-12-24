//! Owned by T-016 (bodies only): the transport contract (C7).

use std::sync::Arc;
use std::time::Duration;

use ferrolink_core::model::{CertPin, PqPolicy};

/// The certificate a server presented.
#[derive(Debug, Clone)]
pub struct PresentedCert {
    /// Leaf certificate, DER.
    pub der: Vec<u8>,
    /// Lowercase hex SHA-256 of the DER.
    pub sha256_hex: String,
    /// Subject.
    pub subject: String,
    /// Issuer.
    pub issuer: String,
    /// Expiry.
    pub not_after: String,
    /// Whether platform verification succeeded.
    pub chain_valid: bool,
}

/// The user's answer to a certificate prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustDecision {
    /// Continue without remembering.
    TrustOnce,
    /// Continue and pin the certificate.
    TrustAndPin,
    /// Close the connection.
    Reject,
}

/// What the verifier saw. The verifier never blocks on the user: it accepts the handshake and
/// records the check; the session asks the user AFTER the TLS handshake and BEFORE CredSSP sends
/// anything, and closes the connection on Reject.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CertCheck {
    /// The platform accepts the chain and no pin is set.
    ChainValid,
    /// The certificate matches the pin.
    PinMatched,
    /// The platform does not accept it, or it differs from the pin: the user must decide.
    Untrusted,
}

/// Negotiated TLS parameters.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TlsInfo {
    /// Protocol version.
    pub version: String,
    /// Cipher suite.
    pub cipher_suite: String,
    /// Key exchange group.
    pub kx_group: String,
    /// Whether the group is a post-quantum hybrid.
    pub pq_hybrid: bool,
    /// The connection was made with older TLS encryption allowed (the system's TLS library).
    pub older: bool,
}

/// Transport failures.
#[derive(Debug, thiserror::Error)]
pub enum TransportError {
    /// Name resolution failed.
    #[error("dns lookup failed for {0}")]
    Dns(String),
    /// Connect timed out.
    #[error("connect timeout to {0}")]
    Timeout(String),
    /// Connection refused.
    #[error("connection refused by {0}")]
    Refused(String),
    /// Other I/O failure.
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    /// TLS failure.
    #[error("tls: {0}")]
    Tls(String),
    /// The certificate was rejected.
    #[error("certificate rejected")]
    CertRejected,
    /// Policy `Require` could not be met.
    #[error("post-quantum key exchange required but not negotiated")]
    PqRequired,
}

/// Resolves the host and connects.
pub async fn connect_tcp(
    host: &str,
    port: u16,
    timeout: Duration,
) -> Result<tokio::net::TcpStream, TransportError> {
    crate::tcp::connect(host, port, timeout).await
}

/// Builds the client configuration and the record of the handshake.
pub fn tls_client_config(
    pin: Option<CertPin>,
    policy: PqPolicy,
) -> Result<(Arc<rustls::ClientConfig>, Arc<PinState>), TransportError> {
    crate::tls::client_config(pin, policy)
}

/// A TLS stream made by the system's TLS library.
pub type OlderTlsStream = tokio_native_tls::TlsStream<tokio::net::TcpStream>;

/// TLS 1.2 with the operating system's TLS library, which also offers CBC cipher suites that
/// rustls does not. Only for connections the user switched this on for; never a fallback.
///
/// Like [`tls_client_config`], the handshake succeeds for any certificate: callers MUST check
/// [`PinState::outcome`] before sending anything.
pub async fn connect_older_tls(
    host: &str,
    tcp: tokio::net::TcpStream,
    pin: Option<CertPin>,
) -> Result<(OlderTlsStream, Arc<PinState>, TlsInfo), TransportError> {
    crate::oldtls::connect(host, tcp, pin).await
}

/// SubjectPublicKey bytes of the leaf certificate, as CredSSP binds to them.
pub fn server_public_key(cert_der: &[u8]) -> Result<Vec<u8>, TransportError> {
    crate::verifier::public_key(cert_der)
}

/// Records the presented certificate and the check result during the handshake.
#[derive(Debug, Default)]
pub struct PinState {
    /// Written by the verifier.
    pub(crate) seen: parking_lot::Mutex<Option<(PresentedCert, CertCheck)>>,
}

impl PinState {
    /// What the verifier recorded, `None` before the handshake.
    pub fn outcome(&self) -> Option<(PresentedCert, CertCheck)> {
        self.seen.lock().clone()
    }
}

/// Negotiated parameters of an established connection.
pub fn tls_info(conn: &rustls::ClientConnection) -> TlsInfo {
    crate::tls::info(conn)
}

/// Maps a failed handshake to a `TransportError`; with `PqPolicy::Require` a "no shared group"
/// failure becomes `PqRequired`.
pub fn map_handshake_error(err: &std::io::Error, policy: PqPolicy) -> TransportError {
    crate::tls::map_error(err, policy)
}
