//! Owned by T-016: rustls client configuration and handshake error mapping.
//!
//! The configuration built here accepts any certificate chain. Callers MUST check
//! [`PinState::outcome`](crate::PinState::outcome) after the handshake and before sending
//! credentials.

use std::io;
use std::sync::Arc;

use ferrolink_core::model::{CertPin, PqPolicy};
use rustls::client::danger::ServerCertVerifier;
use rustls::client::Resumption;
use rustls::crypto::{CryptoProvider, SupportedKxGroup};
use rustls::{AlertDescription, ProtocolVersion, SupportedProtocolVersion};

use crate::api::{PinState, TlsInfo, TransportError};
use crate::verifier::PinVerifier;

fn is_hybrid(name: &str) -> bool {
    name.contains("MLKEM")
}

fn group_name(group: &dyn SupportedKxGroup) -> String {
    format!("{:?}", group.name())
}

/// The aws-lc-rs provider with the key exchange groups `policy` allows. `Prefer` keeps the
/// provider's order, which has the hybrid group first.
fn provider(policy: PqPolicy) -> CryptoProvider {
    let mut provider = rustls::crypto::aws_lc_rs::default_provider();
    match policy {
        PqPolicy::Off => provider
            .kx_groups
            .retain(|group| !is_hybrid(&group_name(*group))),
        PqPolicy::Prefer => {}
        PqPolicy::Require => provider
            .kx_groups
            .retain(|group| is_hybrid(&group_name(*group))),
    }
    provider
}

/// Hybrid groups exist only in TLS 1.3, so `Require` does not offer TLS 1.2.
fn versions(policy: PqPolicy) -> &'static [&'static SupportedProtocolVersion] {
    static TLS13_ONLY: &[&SupportedProtocolVersion] = &[&rustls::version::TLS13];
    static BOTH: &[&SupportedProtocolVersion] = &[&rustls::version::TLS13, &rustls::version::TLS12];
    match policy {
        PqPolicy::Require => TLS13_ONLY,
        PqPolicy::Off | PqPolicy::Prefer => BOTH,
    }
}

fn tls_error(error: rustls::Error) -> TransportError {
    TransportError::Tls(error.to_string())
}

/// The certificate check that records into `state`, shared by both TLS libraries.
pub(crate) fn pin_verifier(
    pin: Option<CertPin>,
    provider: Arc<CryptoProvider>,
    state: Arc<PinState>,
) -> Result<PinVerifier, TransportError> {
    let platform: Arc<dyn ServerCertVerifier> = Arc::new(
        rustls_platform_verifier::Verifier::new(Arc::clone(&provider)).map_err(tls_error)?,
    );
    Ok(PinVerifier {
        platform,
        provider,
        pin_sha256_hex: pin.map(|pin| pin.sha256_hex),
        state,
    })
}

/// Builds a configuration for one handshake and the record the verifier writes.
pub(crate) fn client_config(
    pin: Option<CertPin>,
    policy: PqPolicy,
) -> Result<(Arc<rustls::ClientConfig>, Arc<PinState>), TransportError> {
    let provider = Arc::new(provider(policy));
    let groups: Vec<String> = provider.kx_groups.iter().map(|g| group_name(*g)).collect();
    tracing::debug!(?policy, ?groups, "offered key exchange groups");
    let state = Arc::new(PinState::default());
    let verifier = pin_verifier(pin, Arc::clone(&provider), Arc::clone(&state))?;
    let mut config = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(versions(policy))
        .map_err(tls_error)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    // A resumed handshake would skip the verifier, and CredSSP needs the certificate.
    config.resumption = Resumption::disabled();
    Ok((Arc::new(config), state))
}

/// Negotiated parameters; fields are empty while the handshake has not agreed on them.
pub(crate) fn info(conn: &rustls::ClientConnection) -> TlsInfo {
    let version = match conn.protocol_version() {
        Some(ProtocolVersion::TLSv1_3) => "TLSv1.3".to_owned(),
        Some(ProtocolVersion::TLSv1_2) => "TLSv1.2".to_owned(),
        Some(other) => format!("{other:?}"),
        None => String::new(),
    };
    let cipher_suite = conn
        .negotiated_cipher_suite()
        .map(|suite| format!("{:?}", suite.suite()))
        .unwrap_or_default();
    let kx_group = conn
        .negotiated_key_exchange_group()
        .map(group_name)
        .unwrap_or_default();
    let pq_hybrid = is_hybrid(&kx_group);
    TlsInfo {
        version,
        cipher_suite,
        kx_group,
        pq_hybrid,
        older: false,
    }
}

/// Whether the failure means that no hybrid key exchange was possible.
fn no_common_parameters(error: &rustls::Error) -> bool {
    matches!(
        error,
        rustls::Error::PeerIncompatible(_)
            | rustls::Error::AlertReceived(
                AlertDescription::HandshakeFailure | AlertDescription::ProtocolVersion
            )
    )
}

/// Whether the server broke off the handshake. A server with no cipher suite in common with us
/// answers with an alert or, as Windows does, just resets the connection.
fn server_ended(error: &io::Error, cause: Option<&rustls::Error>) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::BrokenPipe
            | io::ErrorKind::UnexpectedEof
    ) || matches!(
        cause,
        Some(rustls::Error::AlertReceived(
            AlertDescription::HandshakeFailure
        ))
    )
}

/// Maps a failed handshake to a `TransportError`.
pub(crate) fn map_error(error: &io::Error, policy: PqPolicy) -> TransportError {
    let cause = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>());
    match cause {
        Some(cause) if policy == PqPolicy::Require && no_common_parameters(cause) => {
            TransportError::PqRequired
        }
        // The UI knows this prefix and explains it.
        _ if server_ended(error, cause) => {
            TransportError::Tls(format!("server ended the handshake: {error}"))
        }
        _ => TransportError::Tls(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use rustls::crypto::aws_lc_rs::kx_group;

    use super::*;
    use crate::api::{map_handshake_error, tls_client_config, tls_info};
    use crate::testutil::{handshake, server_config, Server, TestCert};

    fn offered(policy: PqPolicy) -> Vec<String> {
        let (config, _state) = tls_client_config(None, policy).unwrap();
        let groups = &config.crypto_provider().kx_groups;
        groups.iter().map(|g| group_name(*g)).collect()
    }

    fn classic_server() -> Server {
        Server {
            kx_groups: vec![kx_group::X25519, kx_group::SECP256R1, kx_group::SECP384R1],
            ..Server::default()
        }
    }

    async fn connect(policy: PqPolicy, server: Server) -> io::Result<TlsInfo> {
        let cert = TestCert::self_signed("rdp.test");
        let (config, _state) = tls_client_config(None, policy).unwrap();
        let tls = handshake(config, server_config(&cert, server)).await?;
        Ok(tls_info(tls.get_ref().1))
    }

    #[test]
    fn pq_require_has_only_hybrid_groups() {
        let groups = offered(PqPolicy::Require);
        assert!(!groups.is_empty());
        assert!(groups.iter().all(|g| is_hybrid(g)), "{groups:?}");
    }

    #[test]
    fn pq_off_has_no_hybrid_groups() {
        let groups = offered(PqPolicy::Off);
        assert!(!groups.is_empty());
        assert!(!groups.iter().any(|g| is_hybrid(g)), "{groups:?}");
    }

    #[test]
    fn pq_prefer_offers_hybrid_first() {
        let groups = offered(PqPolicy::Prefer);
        assert!(is_hybrid(&groups[0]), "{groups:?}");
        assert!(groups.iter().any(|g| !is_hybrid(g)), "{groups:?}");
    }

    #[tokio::test]
    async fn pq_require_handshake_failure_maps_pqrequired() {
        let error = connect(PqPolicy::Require, classic_server())
            .await
            .unwrap_err();
        let mapped = map_handshake_error(&error, PqPolicy::Require);
        assert!(
            matches!(mapped, TransportError::PqRequired),
            "{mapped:?} {error:?}"
        );
    }

    #[tokio::test]
    async fn pq_require_refuses_tls12_server() {
        let server = Server {
            versions: vec![&rustls::version::TLS12],
            ..classic_server()
        };
        let error = connect(PqPolicy::Require, server).await.unwrap_err();
        let mapped = map_handshake_error(&error, PqPolicy::Require);
        assert!(
            matches!(mapped, TransportError::PqRequired),
            "{mapped:?} {error:?}"
        );
    }

    #[test]
    fn map_handshake_error_keeps_other_failures_as_tls() {
        let failure = rustls::Error::AlertReceived(AlertDescription::HandshakeFailure);
        let failure = io::Error::new(io::ErrorKind::InvalidData, failure);
        for policy in [PqPolicy::Off, PqPolicy::Prefer] {
            let mapped = map_handshake_error(&failure, policy);
            assert!(matches!(mapped, TransportError::Tls(_)), "{mapped:?}");
        }
        let other = rustls::Error::AlertReceived(AlertDescription::InternalError);
        let other = io::Error::new(io::ErrorKind::InvalidData, other);
        let reset = io::Error::from(io::ErrorKind::ConnectionReset);
        for error in [other, reset] {
            let mapped = map_handshake_error(&error, PqPolicy::Require);
            assert!(matches!(mapped, TransportError::Tls(_)), "{mapped:?}");
        }
    }

    #[test]
    fn a_handshake_the_server_ends_is_marked() {
        let alert = rustls::Error::AlertReceived(AlertDescription::HandshakeFailure);
        let alert = io::Error::new(io::ErrorKind::InvalidData, alert);
        let reset = io::Error::from(io::ErrorKind::ConnectionReset);
        let eof = io::Error::from(io::ErrorKind::UnexpectedEof);
        for error in [alert, reset, eof] {
            let mapped = map_handshake_error(&error, PqPolicy::Prefer).to_string();
            assert!(
                mapped.starts_with("tls: server ended the handshake: "),
                "{mapped}"
            );
        }
        let other = io::Error::other("something else");
        let mapped = map_handshake_error(&other, PqPolicy::Prefer).to_string();
        assert_eq!(mapped, "tls: something else");
    }

    #[tokio::test]
    async fn tls_info_reports_hybrid_group() {
        let info = connect(PqPolicy::Require, Server::default()).await.unwrap();
        assert_eq!(info.version, "TLSv1.3");
        assert!(info.cipher_suite.starts_with("TLS13_"), "{info:?}");
        assert_eq!(info.kx_group, "X25519MLKEM768");
        assert!(info.pq_hybrid);
    }

    #[tokio::test]
    async fn tls_info_reports_classic_tls12() {
        let server = Server {
            versions: vec![&rustls::version::TLS12],
            ..classic_server()
        };
        let info = connect(PqPolicy::Prefer, server).await.unwrap();
        assert_eq!(info.version, "TLSv1.2");
        assert!(!info.kx_group.is_empty(), "{info:?}");
        assert!(!info.pq_hybrid);
    }

    #[tokio::test]
    async fn tls_resumption_is_disabled() {
        let cert = TestCert::self_signed("rdp.test");
        let server = server_config(&cert, Server::default());
        let (config, _state) = tls_client_config(None, PqPolicy::Prefer).unwrap();
        handshake(Arc::clone(&config), Arc::clone(&server))
            .await
            .unwrap();
        // A resumed handshake would skip the verifier and succeed; a full one reaches it and
        // is refused because the config was used before.
        assert!(handshake(config, server).await.is_err());
    }
}
