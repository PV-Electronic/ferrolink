//! Question 2: TLS upgrade with our own `rustls::ClientConfig`, certificate recording and the
//! server public key CredSSP needs.

use std::io;
use std::sync::Arc;

use parking_lot::Mutex;
use sha2::{Digest, Sha256};
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;
use tokio_rustls::rustls;
use tokio_rustls::rustls::client::danger::{
    HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier,
};
use tokio_rustls::rustls::crypto::CryptoProvider;
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName, UnixTime};

/// What the verifier saw (subset of contract C7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CertCheck {
    ChainValid,
    PinMatched,
    Untrusted,
}

/// Filled during the handshake.
#[derive(Debug, Default)]
pub struct PinState(Mutex<Option<(String, CertCheck)>>);

impl PinState {
    /// Lowercase SHA-256 of the leaf DER and the check result.
    pub fn outcome(&self) -> Option<(String, CertCheck)> {
        self.0.lock().clone()
    }
}

#[derive(Debug)]
struct PinVerifier {
    platform: Arc<dyn ServerCertVerifier>,
    provider: Arc<CryptoProvider>,
    pin: Option<String>,
    state: Arc<PinState>,
}

impl ServerCertVerifier for PinVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let hash = hex::encode(Sha256::digest(end_entity.as_ref()));
        let chain_ok = self
            .platform
            .verify_server_cert(end_entity, intermediates, server_name, ocsp, now)
            .is_ok();
        let check = if chain_ok {
            CertCheck::ChainValid
        } else if self.pin.as_deref() == Some(hash.as_str()) {
            CertCheck::PinMatched
        } else {
            CertCheck::Untrusted
        };
        *self.state.0.lock() = Some((hash, check));
        // Always accept: the session asks the user BEFORE CredSSP sends anything.
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// Builds the client config with our verifier.
pub fn tls_client_config(
    pin: Option<String>,
) -> Result<(Arc<rustls::ClientConfig>, Arc<PinState>), rustls::Error> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let platform: Arc<dyn ServerCertVerifier> = Arc::new(rustls_platform_verifier::Verifier::new(
        Arc::clone(&provider),
    )?);
    let state = Arc::new(PinState::default());
    let verifier = Arc::new(PinVerifier {
        platform,
        provider: Arc::clone(&provider),
        pin,
        state: Arc::clone(&state),
    });
    let mut config = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    // Same as `ironrdp-tls`: CredSSP must see a full handshake with a certificate every time.
    config.resumption = rustls::client::Resumption::disabled();
    Ok((Arc::new(config), state))
}

/// TLS handshake over the TCP stream that already did the X.224 negotiation.
/// Returns the stream and the server's SubjectPublicKey bytes (what CredSSP binds to).
pub async fn upgrade(
    stream: TcpStream,
    host: &str,
    config: Arc<rustls::ClientConfig>,
) -> io::Result<(TlsStream<TcpStream>, Vec<u8>)> {
    let name = ServerName::try_from(host.to_owned()).map_err(io::Error::other)?;
    let mut tls = tokio_rustls::TlsConnector::from(config)
        .connect(name, stream)
        .await?;
    tokio::io::AsyncWriteExt::flush(&mut tls).await?;
    let der = tls
        .get_ref()
        .1
        .peer_certificates()
        .and_then(|certs| certs.first())
        .ok_or_else(|| io::Error::other("peer certificate is missing"))?;
    let public_key = public_key(der.as_ref())?;
    Ok((tls, public_key))
}

/// The BIT STRING content of subjectPublicKey (identical to `ironrdp_tls::extract_tls_server_public_key`).
pub fn public_key(der: &[u8]) -> io::Result<Vec<u8>> {
    let (_, cert) = x509_parser::parse_x509_certificate(der).map_err(io::Error::other)?;
    Ok(cert.public_key().subject_public_key.data.to_vec())
}

/// Version, cipher suite and key exchange group, for `TlsInfo` (C7).
pub fn describe(conn: &rustls::ClientConnection) -> (String, String, String) {
    (
        format!("{:?}", conn.protocol_version()),
        format!("{:?}", conn.negotiated_cipher_suite().map(|s| s.suite())),
        format!(
            "{:?}",
            conn.negotiated_key_exchange_group().map(|g| g.name())
        ),
    )
}
