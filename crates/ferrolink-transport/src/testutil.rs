//! Test certificates and an in-memory TLS server.

use std::io;
use std::sync::Arc;

use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair};
use rustls::crypto::SupportedKxGroup;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::{CertifiedKey, SigningKey};
use rustls::{ClientConfig, ServerConfig, SupportedProtocolVersion};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_rustls::{TlsAcceptor, TlsConnector};

/// A certificate with its key; tests may swap parts to build a broken server.
pub(crate) struct TestCert {
    pub(crate) der: CertificateDer<'static>,
    pub(crate) key: Arc<dyn SigningKey>,
    pub(crate) key_pair: KeyPair,
}

fn params(name: &str) -> CertificateParams {
    let mut params = CertificateParams::new(vec![name.to_owned()]).unwrap();
    params.distinguished_name = rcgen::DistinguishedName::new();
    params.distinguished_name.push(DnType::CommonName, name);
    params.not_after = rcgen::date_time_ymd(2099, 1, 1);
    params
}

fn signing_key(key_pair: &KeyPair) -> Arc<dyn SigningKey> {
    let der = PrivateKeyDer::from(PrivatePkcs8KeyDer::from(key_pair.serialize_der()));
    rustls::crypto::aws_lc_rs::default_provider()
        .key_provider
        .load_private_key(der)
        .unwrap()
}

impl TestCert {
    fn new(der: CertificateDer<'static>, key_pair: KeyPair) -> Self {
        Self {
            der,
            key: signing_key(&key_pair),
            key_pair,
        }
    }

    pub(crate) fn self_signed(name: &str) -> Self {
        let key_pair = KeyPair::generate().unwrap();
        let cert = params(name).self_signed(&key_pair).unwrap();
        Self::new(cert.der().clone(), key_pair)
    }

    /// Returns a CA certificate and a leaf it signed.
    pub(crate) fn ca_signed(name: &str) -> (CertificateDer<'static>, Self) {
        let ca_key = KeyPair::generate().unwrap();
        let mut ca = params("test ca");
        ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let ca_der = ca.self_signed(&ca_key).unwrap().der().clone();
        let issuer = Issuer::new(ca, ca_key);
        let key_pair = KeyPair::generate().unwrap();
        let leaf = params(name).signed_by(&key_pair, &issuer).unwrap();
        (ca_der, Self::new(leaf.der().clone(), key_pair))
    }
}

/// What the test server offers.
pub(crate) struct Server {
    pub(crate) versions: Vec<&'static SupportedProtocolVersion>,
    pub(crate) kx_groups: Vec<&'static dyn SupportedKxGroup>,
}

impl Default for Server {
    fn default() -> Self {
        Self {
            versions: vec![&rustls::version::TLS13, &rustls::version::TLS12],
            kx_groups: rustls::crypto::aws_lc_rs::default_provider().kx_groups,
        }
    }
}

/// Serves the certificate without checking that it belongs to the key.
#[derive(Debug)]
struct Fixed(Arc<CertifiedKey>);

impl ResolvesServerCert for Fixed {
    fn resolve(&self, _hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        Some(Arc::clone(&self.0))
    }
}

pub(crate) fn server_config(cert: &TestCert, server: Server) -> Arc<ServerConfig> {
    let mut provider = rustls::crypto::aws_lc_rs::default_provider();
    provider.kx_groups = server.kx_groups;
    let certified = CertifiedKey::new(vec![cert.der.clone()], Arc::clone(&cert.key));
    let config = ServerConfig::builder_with_provider(Arc::new(provider))
        .with_protocol_versions(&server.versions)
        .unwrap()
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(Fixed(Arc::new(certified))));
    Arc::new(config)
}

/// One handshake and one byte from the server (so that session tickets are read).
pub(crate) async fn handshake(
    client: Arc<ClientConfig>,
    server: Arc<ServerConfig>,
) -> io::Result<tokio_rustls::client::TlsStream<tokio::io::DuplexStream>> {
    let (client_io, server_io) = tokio::io::duplex(64 * 1024);
    let server = tokio::spawn(async move {
        let mut tls = TlsAcceptor::from(server).accept(server_io).await?;
        tls.write_all(b"x").await?;
        tls.flush().await?;
        io::Result::Ok(tls)
    });
    let name = ServerName::try_from("localhost").unwrap();
    let mut tls = TlsConnector::from(client).connect(name, client_io).await?;
    let mut byte = [0];
    tls.read_exact(&mut byte).await?;
    server.await.unwrap()?;
    Ok(tls)
}

/// The rustls error inside a handshake failure.
pub(crate) fn rustls_error(error: &io::Error) -> Option<&rustls::Error> {
    error.get_ref()?.downcast_ref()
}
