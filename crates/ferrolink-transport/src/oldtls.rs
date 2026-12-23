//! TLS 1.2 through the system's TLS library (Schannel, Secure Transport, OpenSSL), for servers
//! that only have CBC cipher suites, such as old Windows Server versions.
//!
//! The library does not judge the certificate here; it still checks the server's handshake
//! signature. The certificate then goes through the same pin and platform check as the rustls
//! path, so the rules for asking the user are identical. Only the leaf certificate is available,
//! so a chain that needs intermediates the system cannot find is shown to the user.

use std::sync::Arc;

use ferrolink_core::model::CertPin;
use rustls::client::danger::ServerCertVerifier;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};

use crate::api::{OlderTlsStream, PinState, TlsInfo, TransportError};

fn error(error: impl std::fmt::Display) -> TransportError {
    TransportError::Tls(error.to_string())
}

pub(crate) async fn connect(
    host: &str,
    tcp: tokio::net::TcpStream,
    pin: Option<CertPin>,
) -> Result<(OlderTlsStream, Arc<PinState>, TlsInfo), TransportError> {
    let connector = native_tls::TlsConnector::builder()
        .min_protocol_version(Some(native_tls::Protocol::Tlsv12))
        .max_protocol_version(Some(native_tls::Protocol::Tlsv12))
        .danger_accept_invalid_certs(true)
        .danger_accept_invalid_hostnames(true)
        .build()
        .map_err(error)?;
    let tls = tokio_native_tls::TlsConnector::from(connector)
        .connect(host, tcp)
        .await
        .map_err(error)?;
    let der = tls
        .get_ref()
        .peer_certificate()
        .map_err(error)?
        .ok_or_else(|| error("the server showed no certificate"))?
        .to_der()
        .map_err(error)?;
    let state = Arc::new(PinState::default());
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier = crate::tls::pin_verifier(pin, provider, Arc::clone(&state))?;
    let name = ServerName::try_from(host.to_owned()).map_err(error)?;
    verifier
        .verify_server_cert(&CertificateDer::from(der), &[], &name, &[], UnixTime::now())
        .map_err(error)?;
    let info = TlsInfo {
        version: "TLSv1.2".to_owned(),
        cipher_suite: "chosen by the operating system".to_owned(),
        older: true,
        ..TlsInfo::default()
    };
    Ok((tls, state, info))
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use sha2::{Digest, Sha256};
    use tokio::net::{TcpListener, TcpStream};
    use tokio_rustls::TlsAcceptor;

    use super::*;
    use crate::api::CertCheck;
    use crate::testutil::{server_config, Server, TestCert};

    /// Connects to a TLS 1.2 server showing `cert`; returns what the check recorded.
    async fn check(cert: &TestCert, pin: Option<CertPin>) -> CertCheck {
        let server = Server {
            versions: vec![&rustls::version::TLS12],
            kx_groups: vec![rustls::crypto::aws_lc_rs::kx_group::SECP256R1],
        };
        let acceptor = TlsAcceptor::from(server_config(cert, server));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let serve = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            acceptor.accept(socket).await
        });
        let tcp = TcpStream::connect(addr).await.unwrap();
        let (_tls, state, info) = connect("127.0.0.1", tcp, pin).await.unwrap();
        serve.await.unwrap().unwrap();
        assert!(info.older);
        state.outcome().unwrap().1
    }

    fn pin(sha256_hex: String) -> Option<CertPin> {
        Some(CertPin {
            sha256_hex,
            subject: "test".to_owned(),
            first_seen: Utc::now(),
        })
    }

    #[tokio::test]
    async fn older_tls_asks_about_an_unknown_certificate() {
        let cert = TestCert::self_signed("rdp.test");
        assert_eq!(check(&cert, None).await, CertCheck::Untrusted);
    }

    #[tokio::test]
    async fn older_tls_follows_the_pin() {
        let cert = TestCert::self_signed("rdp.test");
        let right = hex::encode(Sha256::digest(cert.der.as_ref()));
        assert_eq!(check(&cert, pin(right)).await, CertCheck::PinMatched);
        assert_eq!(
            check(&cert, pin("00".repeat(32))).await,
            CertCheck::Untrusted
        );
    }
}
