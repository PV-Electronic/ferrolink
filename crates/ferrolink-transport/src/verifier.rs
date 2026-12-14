//! Owned by T-016: certificate verifier that records what it saw.
//!
//! [`PinVerifier`] accepts every certificate chain on purpose (RDP servers usually present
//! self-signed certificates and the user decides). Callers MUST check
//! [`PinState::outcome`](crate::PinState::outcome) after the handshake and before sending
//! credentials. The handshake signature is always checked, so the peer must hold the private key
//! of the certificate it shows.
//!
//! The handshake fails when the certificate cannot be parsed, when its signature over the
//! handshake is wrong, or when the verifier is used a second time.

use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError, DigitallySignedStruct, Error, SignatureScheme};
use sha2::{Digest, Sha256};
use x509_parser::certificate::X509Certificate;

use crate::api::{CertCheck, PinState, PresentedCert, TransportError};

/// Records the certificate and the result of platform and pin checks; see the module header.
#[derive(Debug)]
pub(crate) struct PinVerifier {
    /// Decides `ChainValid`.
    pub(crate) platform: Arc<dyn ServerCertVerifier>,
    /// Supplies the signature algorithms.
    pub(crate) provider: Arc<CryptoProvider>,
    /// Pinned SHA-256 of the leaf DER, lowercase hex.
    pub(crate) pin_sha256_hex: Option<String>,
    /// Receives the result.
    pub(crate) state: Arc<PinState>,
}

/// A pin as lowercase hex without separators, so that "AB:CD…" from a certificate viewer
/// matches the lowercase hex the verifier computes.
fn normalize_pin(pin: &str) -> String {
    pin.chars()
        .filter(|c| !matches!(c, ':' | ' ' | '-'))
        .collect::<String>()
        .to_ascii_lowercase()
}

impl PinVerifier {
    /// A pin always decides: a certificate that differs from it is `Untrusted` even when the
    /// platform trusts it (owner decision 2026-12-14), so the user is warned about the change.
    fn check(&self, chain_valid: bool, sha256_hex: &str) -> CertCheck {
        match self.pin_sha256_hex.as_deref().map(normalize_pin) {
            Some(pin) if pin == sha256_hex => CertCheck::PinMatched,
            Some(_) => CertCheck::Untrusted,
            None if chain_valid => CertCheck::ChainValid,
            None => CertCheck::Untrusted,
        }
    }

    /// Stores the first result. A second one is an error, so that a result can never be replaced
    /// by the one of another connection.
    fn record(&self, cert: PresentedCert, check: CertCheck) -> Result<(), Error> {
        let mut seen = self.state.seen.lock();
        if seen.is_some() {
            return Err(Error::General(
                "a tls client config serves one handshake only".into(),
            ));
        }
        tracing::debug!(sha256 = %cert.sha256_hex, ?check, "server certificate checked");
        *seen = Some((cert, check));
        Ok(())
    }
}

/// Parses a DER certificate and refuses trailing bytes.
fn parse(der: &[u8]) -> Option<X509Certificate<'_>> {
    match x509_parser::parse_x509_certificate(der) {
        Ok(([], cert)) => Some(cert),
        _ => None,
    }
}

/// The content of the `subjectPublicKey` BIT STRING.
pub(crate) fn public_key(der: &[u8]) -> Result<Vec<u8>, TransportError> {
    let cert =
        parse(der).ok_or_else(|| TransportError::Tls("invalid server certificate".to_owned()))?;
    Ok(cert.public_key().subject_public_key.data.to_vec())
}

impl ServerCertVerifier for PinVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let der = end_entity.as_ref();
        let parsed = parse(der).ok_or(Error::InvalidCertificate(CertificateError::BadEncoding))?;
        let platform = self.platform.verify_server_cert(
            end_entity,
            intermediates,
            server_name,
            ocsp_response,
            now,
        );
        if let Err(error) = &platform {
            tracing::debug!(%error, "platform verification failed");
        }
        let sha256_hex = hex::encode(Sha256::digest(der));
        let check = self.check(platform.is_ok(), &sha256_hex);
        let cert = PresentedCert {
            der: der.to_vec(),
            sha256_hex,
            subject: parsed.subject().to_string(),
            issuer: parsed.issuer().to_string(),
            not_after: parsed.validity().not_after.to_string(),
            chain_valid: platform.is_ok(),
        };
        self.record(cert, check)?;
        // Accept: the session decides from the record before it sends credentials.
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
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
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use ferrolink_core::model::{CertPin, PqPolicy};
    use rcgen::PublicKeyData;
    use rustls::client::WebPkiServerVerifier;
    use rustls::RootCertStore;

    use super::*;
    use crate::api::{server_public_key, tls_client_config};
    use crate::testutil::{handshake, rustls_error, server_config, Server, TestCert};

    fn pin(sha256_hex: &str) -> Option<CertPin> {
        Some(CertPin {
            sha256_hex: sha256_hex.to_owned(),
            subject: "test".to_owned(),
            first_seen: Utc::now(),
        })
    }

    fn sha256(cert: &TestCert) -> String {
        hex::encode(Sha256::digest(cert.der.as_ref()))
    }

    /// Handshake with the public client config; returns the record.
    async fn outcome(cert: &TestCert, pinned: Option<CertPin>) -> (PresentedCert, CertCheck) {
        let (config, state) = tls_client_config(pinned, PqPolicy::Prefer).unwrap();
        handshake(config, server_config(cert, Server::default()))
            .await
            .unwrap();
        state.outcome().unwrap()
    }

    #[tokio::test]
    async fn verifier_self_signed_records_untrusted() {
        let cert = TestCert::self_signed("rdp.test");
        let (seen, check) = outcome(&cert, None).await;
        assert_eq!(check, CertCheck::Untrusted);
        assert!(!seen.chain_valid);
    }

    #[tokio::test]
    async fn verifier_pin_match_records_pinmatched() {
        let cert = TestCert::self_signed("rdp.test");
        let (_, check) = outcome(&cert, pin(&sha256(&cert))).await;
        assert_eq!(check, CertCheck::PinMatched);
    }

    #[tokio::test]
    async fn verifier_changed_certificate_records_untrusted() {
        let old = TestCert::self_signed("rdp.test");
        let new = TestCert::self_signed("rdp.test");
        let (_, check) = outcome(&new, pin(&sha256(&old))).await;
        assert_eq!(check, CertCheck::Untrusted);
        let (_, check) = outcome(&new, pin("")).await;
        assert_eq!(check, CertCheck::Untrusted);
    }

    #[tokio::test]
    async fn verifier_records_fingerprint_and_subject() {
        let cert = TestCert::self_signed("rdp.test");
        let (seen, _) = outcome(&cert, None).await;
        assert_eq!(seen.der, cert.der.as_ref());
        assert_eq!(seen.sha256_hex, sha256(&cert));
        assert_eq!(seen.sha256_hex.len(), 64);
        assert_eq!(seen.subject, "CN=rdp.test");
        assert_eq!(seen.issuer, "CN=rdp.test");
        assert!(seen.not_after.contains("2099"), "{}", seen.not_after);
    }

    #[tokio::test]
    async fn verifier_chain_valid_records_chainvalid() {
        let (ca, cert) = TestCert::ca_signed("localhost");
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let mut roots = RootCertStore::empty();
        roots.add(ca).unwrap();
        let platform =
            WebPkiServerVerifier::builder_with_provider(Arc::new(roots), Arc::clone(&provider))
                .build()
                .unwrap();
        let state = Arc::new(PinState::default());
        let verifier = PinVerifier {
            platform,
            provider: Arc::clone(&provider),
            pin_sha256_hex: None,
            state: Arc::clone(&state),
        };
        let config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(verifier))
            .with_no_client_auth();
        handshake(Arc::new(config), server_config(&cert, Server::default()))
            .await
            .unwrap();
        let (seen, check) = state.outcome().unwrap();
        assert_eq!(check, CertCheck::ChainValid);
        assert!(seen.chain_valid);
        assert_eq!(seen.issuer, "CN=test ca");
    }

    async fn assert_wrong_signature_fails(version: &'static rustls::SupportedProtocolVersion) {
        let mut cert = TestCert::self_signed("rdp.test");
        // The server shows this certificate but signs with a different key.
        cert.key = TestCert::self_signed("other.test").key;
        let (config, _state) = tls_client_config(None, PqPolicy::Prefer).unwrap();
        let server = Server {
            versions: vec![version],
            ..Server::default()
        };
        let error = handshake(config, server_config(&cert, server))
            .await
            .unwrap_err();
        assert!(
            matches!(
                rustls_error(&error),
                Some(Error::InvalidCertificate(CertificateError::BadSignature))
            ),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn verifier_rejects_wrong_signature_tls13() {
        assert_wrong_signature_fails(&rustls::version::TLS13).await;
    }

    #[tokio::test]
    async fn verifier_rejects_wrong_signature_tls12() {
        assert_wrong_signature_fails(&rustls::version::TLS12).await;
    }

    #[tokio::test]
    async fn verifier_rejects_unparseable_certificate() {
        let good = TestCert::self_signed("rdp.test");
        let mut trailing = good.der.to_vec();
        trailing.push(0);
        for der in [b"not a certificate".to_vec(), trailing] {
            let mut cert = TestCert::self_signed("rdp.test");
            cert.der = CertificateDer::from(der);
            let (config, state) = tls_client_config(None, PqPolicy::Prefer).unwrap();
            let error = handshake(config, server_config(&cert, Server::default()))
                .await
                .unwrap_err();
            assert!(
                matches!(
                    rustls_error(&error),
                    Some(Error::InvalidCertificate(CertificateError::BadEncoding))
                ),
                "{error:?}"
            );
            assert!(state.outcome().is_none());
        }
    }

    /// A verifier whose platform check trusts `ca`, with an optional pin.
    fn ca_verifier(
        ca: CertificateDer<'static>,
        pin: Option<String>,
    ) -> (Arc<rustls::ClientConfig>, Arc<PinState>) {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let mut roots = RootCertStore::empty();
        roots.add(ca).unwrap();
        let platform =
            WebPkiServerVerifier::builder_with_provider(Arc::new(roots), Arc::clone(&provider))
                .build()
                .unwrap();
        let state = Arc::new(PinState::default());
        let verifier = PinVerifier {
            platform,
            provider: Arc::clone(&provider),
            pin_sha256_hex: pin,
            state: Arc::clone(&state),
        };
        let config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(verifier))
            .with_no_client_auth();
        (Arc::new(config), state)
    }

    #[tokio::test]
    async fn verifier_changed_pin_is_untrusted_even_if_system_trusts_it() {
        let (ca, cert) = TestCert::ca_signed("localhost");
        let old = TestCert::self_signed("localhost");
        let (config, state) = ca_verifier(ca, Some(sha256(&old)));
        handshake(config, server_config(&cert, Server::default()))
            .await
            .unwrap();
        let (seen, check) = state.outcome().unwrap();
        assert_eq!(check, CertCheck::Untrusted);
        assert!(
            seen.chain_valid,
            "the dialog must be able to say the system trusts it"
        );
    }

    #[tokio::test]
    async fn verifier_matching_pin_wins_over_chain() {
        let (ca, cert) = TestCert::ca_signed("localhost");
        let (config, state) = ca_verifier(ca, Some(sha256(&cert)));
        handshake(config, server_config(&cert, Server::default()))
            .await
            .unwrap();
        assert_eq!(state.outcome().unwrap().1, CertCheck::PinMatched);
    }

    #[tokio::test]
    async fn verifier_pin_in_viewer_format_matches() {
        let cert = TestCert::self_signed("rdp.test");
        let hex = sha256(&cert).to_ascii_uppercase();
        let bytes: Vec<&str> = (0..hex.len()).step_by(2).map(|i| &hex[i..i + 2]).collect();
        let (_, check) = outcome(&cert, pin(&bytes.join(":"))).await;
        assert_eq!(check, CertCheck::PinMatched);
    }

    #[tokio::test]
    async fn verifier_refuses_second_handshake() {
        let first = TestCert::self_signed("rdp.test");
        let second = TestCert::self_signed("rdp.test");
        let (config, state) = tls_client_config(pin(&sha256(&first)), PqPolicy::Prefer).unwrap();
        handshake(
            Arc::clone(&config),
            server_config(&first, Server::default()),
        )
        .await
        .unwrap();
        let result = handshake(config, server_config(&second, Server::default())).await;
        assert!(result.is_err());
        let (seen, check) = state.outcome().unwrap();
        assert_eq!(seen.sha256_hex, sha256(&first));
        assert_eq!(check, CertCheck::PinMatched);
    }

    #[test]
    fn server_public_key_is_subject_public_key_bits() {
        let cert = TestCert::self_signed("rdp.test");
        let key = server_public_key(cert.der.as_ref()).unwrap();
        assert_eq!(key, cert.key_pair.der_bytes());
    }

    #[test]
    fn server_public_key_rejects_invalid_certificate() {
        let cert = TestCert::self_signed("rdp.test");
        let mut trailing = cert.der.to_vec();
        trailing.push(0);
        let truncated = &cert.der.as_ref()[..cert.der.len() - 1];
        for der in [&[][..], b"junk", &trailing, truncated] {
            let result = server_public_key(der);
            assert!(matches!(result, Err(TransportError::Tls(_))), "{result:?}");
        }
    }
}
