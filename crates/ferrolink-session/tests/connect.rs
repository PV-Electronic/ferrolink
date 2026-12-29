//! Connection sequence tests against local fake servers. No real RDP server is needed except
//! for `connect_xrdp`, which is ignored (see `docs/testing/lab.md`).
//!
//! The fake server answers the X.224 request first (as a real one does), then runs a TLS
//! handshake with a self-signed certificate and records every byte it receives afterwards: a
//! password, hash or token must never be among them before the user decided.

use std::sync::Arc;
use std::time::Duration;

use ferrolink_core::model::{CertPin, ResolvedSettings};
use ferrolink_secrets::Credentials;
use ferrolink_session::{
    spawn_session, DisconnectReason, SessionCommand, SessionConfig, SessionEvent, SessionHandle,
};
use ferrolink_transport::TrustDecision;
use rcgen::{CertificateParams, DnType, KeyPair};
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use secrecy::SecretString;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;

const WAIT: Duration = Duration::from_secs(15);

fn config(port: u16, pin: Option<CertPin>, legacy_security: bool) -> SessionConfig {
    SessionConfig {
        host: "127.0.0.1".to_owned(),
        port,
        settings: ResolvedSettings::microsoft_rdp_direct(),
        credentials: Credentials::from_input(
            "tester",
            None,
            SecretString::from("test-password-4711".to_owned()),
        ),
        cert_pin: pin,
        client_name: "ferrolink-test".to_owned(),
        initial_size: (1280, 720),
        scale_percent: 100,
        keyboard_layout: 0x0409,
        wake_ui: Arc::new(|| {}),
        require_nla: true,
        legacy_security,
        older_tls: false,
        protocol: ferrolink_core::model::Protocol::Rdp,
    }
}

fn start(cfg: SessionConfig) -> SessionHandle {
    spawn_session(cfg, &tokio::runtime::Handle::current())
}

/// The next event, or a panic after `WAIT`.
async fn next(handle: &SessionHandle) -> SessionEvent {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        if let Ok(event) = handle.events.try_recv() {
            return event;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "no event within {WAIT:?}"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Skips `Stage` events and returns the first other one.
async fn next_non_stage(handle: &SessionHandle) -> SessionEvent {
    loop {
        let event = next(handle).await;
        if !matches!(event, SessionEvent::Stage(_)) {
            return event;
        }
    }
}

async fn expect_disconnect(handle: &SessionHandle) -> DisconnectReason {
    loop {
        if let SessionEvent::Disconnected(reason) = next(handle).await {
            return reason;
        }
    }
}

/// Reads one TPKT frame (the X.224 Connection Request).
async fn read_tpkt(socket: &mut TcpStream) -> Vec<u8> {
    let mut header = [0_u8; 4];
    socket.read_exact(&mut header).await.expect("tpkt header");
    assert_eq!(header[0], 3, "tpkt version");
    let len = usize::from(u16::from_be_bytes([header[2], header[3]]));
    let mut frame = header.to_vec();
    frame.resize(len, 0);
    socket.read_exact(&mut frame[4..]).await.expect("tpkt body");
    frame
}

/// X.224 Connection Confirm that selects `protocol` (0 = Standard RDP Security, 2 = CredSSP).
async fn confirm(socket: &mut TcpStream, protocol: u32) {
    let mut cc = vec![3, 0, 0, 19, 14, 0xd0, 0, 0, 0, 0, 0, 2, 0, 8, 0];
    cc.extend(protocol.to_le_bytes());
    socket.write_all(&cc).await.expect("confirm");
}

struct TestCert {
    der: rustls::pki_types::CertificateDer<'static>,
    key: PrivateKeyDer<'static>,
}

fn self_signed() -> TestCert {
    let key_pair = KeyPair::generate().expect("key");
    let mut params = CertificateParams::new(vec!["127.0.0.1".to_owned()]).expect("params");
    params.distinguished_name = rcgen::DistinguishedName::new();
    params
        .distinguished_name
        .push(DnType::CommonName, "ferrolink test server");
    let cert = params.self_signed(&key_pair).expect("cert");
    TestCert {
        der: cert.der().clone(),
        key: PrivateKeyDer::from(PrivatePkcs8KeyDer::from(key_pair.serialize_der())),
    }
}

fn acceptor(cert: &TestCert) -> TlsAcceptor {
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .expect("versions")
    .with_no_client_auth()
    .with_single_cert(vec![cert.der.clone()], cert.key.clone_key())
    .expect("server config");
    TlsAcceptor::from(Arc::new(config))
}

/// A fake server for one connection: X.224, TLS, then collects what the client sends for
/// `listen` and returns the number of bytes.
async fn serve_tls_once(listener: TcpListener, cert: TestCert, listen: Duration) -> usize {
    let (mut socket, _) = listener.accept().await.expect("accept");
    read_tpkt(&mut socket).await;
    confirm(&mut socket, 2).await;
    let mut tls = acceptor(&cert).accept(socket).await.expect("tls");
    let mut total = 0;
    let mut buf = [0_u8; 4096];
    let end = tokio::time::Instant::now() + listen;
    while let Ok(read) = tokio::time::timeout_at(end, tls.read(&mut buf)).await {
        match read {
            Ok(0) | Err(_) => break,
            Ok(n) => total += n,
        }
    }
    total
}

async fn bind() -> (TcpListener, u16) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().expect("addr").port();
    (listener, port)
}

fn pin_of(hash: &str) -> CertPin {
    CertPin {
        sha256_hex: hash.to_owned(),
        subject: "pinned".to_owned(),
        first_seen: chrono::Utc::now(),
    }
}

#[tokio::test]
async fn tcp_refused_emits_network_disconnect() {
    let (listener, port) = bind().await;
    drop(listener);
    let handle = start(config(port, None, false));
    assert!(matches!(
        expect_disconnect(&handle).await,
        DisconnectReason::Network(_)
    ));
}

#[tokio::test]
async fn disconnect_command_ends_task() {
    // A server that accepts and hangs up: the session ends by itself.
    let (listener, port) = bind().await;
    let server = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.expect("accept");
        drop(socket);
    });
    let handle = start(config(port, None, false));
    let reason = expect_disconnect(&handle).await;
    assert!(
        matches!(
            reason,
            DisconnectReason::Network(_) | DisconnectReason::ServerClosed(_)
        ),
        "unexpected reason"
    );
    server.await.expect("server");

    // A server that stays silent: the Disconnect command ends the session.
    let (listener, port) = bind().await;
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        read_tpkt(&mut socket).await;
        // Never answers; ends when the client closes.
        let mut rest = Vec::new();
        let _ = socket.read_to_end(&mut rest).await;
    });
    let handle = start(config(port, None, false));
    assert!(matches!(next(&handle).await, SessionEvent::Stage("dns")));
    handle
        .commands
        .send(SessionCommand::Disconnect)
        .expect("send");
    assert_eq!(expect_disconnect(&handle).await, DisconnectReason::User);
    tokio::time::timeout(WAIT, server)
        .await
        .expect("socket closed")
        .expect("server");
}

#[tokio::test]
async fn untrusted_cert_waits_for_decision() {
    let (listener, port) = bind().await;
    let server = tokio::spawn(serve_tls_once(
        listener,
        self_signed(),
        Duration::from_secs(3),
    ));
    let handle = start(config(port, None, false));
    let SessionEvent::TrustRequired { cert, old_pin } = next_non_stage(&handle).await else {
        panic!("expected TrustRequired");
    };
    assert!(old_pin.is_none());
    assert_eq!(cert.sha256_hex.len(), 64);
    // The session waits: nothing happens while the user thinks.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(handle.events.try_recv().is_err());
    // Other commands are ignored while waiting.
    handle
        .commands
        .send(SessionCommand::ClipboardLocalText("x".to_owned()))
        .expect("send");
    handle
        .commands
        .send(SessionCommand::CertDecision(TrustDecision::Reject))
        .expect("send");
    assert_eq!(
        expect_disconnect(&handle).await,
        DisconnectReason::CertRejected
    );
    // Not one byte (no CredSSP, no password) reached the server after the handshake.
    assert_eq!(server.await.expect("server"), 0);
}

#[tokio::test]
async fn disconnect_while_waiting_for_the_certificate_decision() {
    let (listener, port) = bind().await;
    let server = tokio::spawn(serve_tls_once(
        listener,
        self_signed(),
        Duration::from_secs(3),
    ));
    let handle = start(config(port, None, false));
    assert!(matches!(
        next_non_stage(&handle).await,
        SessionEvent::TrustRequired { .. }
    ));
    handle
        .commands
        .send(SessionCommand::Disconnect)
        .expect("send");
    assert_eq!(expect_disconnect(&handle).await, DisconnectReason::User);
    assert_eq!(server.await.expect("server"), 0);
}

#[tokio::test]
async fn trust_and_pin_emits_certificate_pinned_then_credssp_starts() {
    let (listener, port) = bind().await;
    let server = tokio::spawn(serve_tls_once(
        listener,
        self_signed(),
        Duration::from_secs(5),
    ));
    let handle = start(config(port, None, false));
    let SessionEvent::TrustRequired { cert, .. } = next_non_stage(&handle).await else {
        panic!("expected TrustRequired");
    };
    handle
        .commands
        .send(SessionCommand::CertDecision(TrustDecision::TrustAndPin))
        .expect("send");
    let SessionEvent::CertificatePinned(pin) = next_non_stage(&handle).await else {
        panic!("expected CertificatePinned");
    };
    assert_eq!(pin.sha256_hex, cert.sha256_hex);
    handle
        .commands
        .send(SessionCommand::Disconnect)
        .expect("send");
    assert_eq!(expect_disconnect(&handle).await, DisconnectReason::User);
    // After the decision the client started CredSSP.
    assert!(server.await.expect("server") > 0);
}

/// Connects once without pin to learn the fingerprint of `cert`.
async fn fingerprint(cert: TestCert) -> (String, TestCert) {
    let (listener, port) = bind().await;
    let again = TestCert {
        der: cert.der.clone(),
        key: cert.key.clone_key(),
    };
    let server = tokio::spawn(serve_tls_once(listener, cert, Duration::from_secs(2)));
    let handle = start(config(port, None, false));
    let SessionEvent::TrustRequired { cert, .. } = next_non_stage(&handle).await else {
        panic!("expected TrustRequired");
    };
    handle
        .commands
        .send(SessionCommand::CertDecision(TrustDecision::Reject))
        .expect("send");
    expect_disconnect(&handle).await;
    server.await.expect("server");
    (cert.sha256_hex, again)
}

#[tokio::test]
async fn pinned_certificate_that_differs_asks_with_old_pin_and_reject_aborts() {
    let (listener, port) = bind().await;
    let server = tokio::spawn(serve_tls_once(
        listener,
        self_signed(),
        Duration::from_secs(3),
    ));
    let old = pin_of(&"ab".repeat(32));
    let handle = start(config(port, Some(old.clone()), false));
    let SessionEvent::TrustRequired { old_pin, .. } = next_non_stage(&handle).await else {
        panic!("expected TrustRequired");
    };
    assert_eq!(old_pin, Some(old));
    handle
        .commands
        .send(SessionCommand::CertDecision(TrustDecision::Reject))
        .expect("send");
    assert_eq!(
        expect_disconnect(&handle).await,
        DisconnectReason::CertRejected
    );
    assert_eq!(server.await.expect("server"), 0);
}

#[tokio::test]
async fn pinned_certificate_that_matches_does_not_ask() {
    let (hash, cert) = fingerprint(self_signed()).await;
    let (listener, port) = bind().await;
    let server = tokio::spawn(serve_tls_once(listener, cert, Duration::from_secs(5)));
    let handle = start(config(port, Some(pin_of(&hash)), false));
    // No TrustRequired: the client goes on to CredSSP, which the server sees as bytes.
    loop {
        match next(&handle).await {
            SessionEvent::TrustRequired { .. } => panic!("a matching pin must not ask"),
            SessionEvent::Stage("nla") => break,
            _ => {}
        }
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    handle
        .commands
        .send(SessionCommand::Disconnect)
        .expect("send");
    assert_eq!(expect_disconnect(&handle).await, DisconnectReason::User);
    assert!(server.await.expect("server") > 0);
}

#[tokio::test]
async fn standard_security_only_server_ends_with_legacy_security_required() {
    let (listener, port) = bind().await;
    // Two connections: the real attempt and the probe. The first must receive nothing but the
    // X.224 request.
    let server = tokio::spawn(async move {
        let (mut first, _) = listener.accept().await.expect("accept");
        read_tpkt(&mut first).await;
        confirm(&mut first, 0).await;
        let (mut second, _) = listener.accept().await.expect("accept probe");
        read_tpkt(&mut second).await;
        confirm(&mut second, 0).await;
        let mut rest = Vec::new();
        let _ = first.read_to_end(&mut rest).await;
        rest.len()
    });
    let handle = start(config(port, None, false));
    assert_eq!(
        expect_disconnect(&handle).await,
        DisconnectReason::LegacySecurityRequired
    );
    assert_eq!(server.await.expect("server"), 0);
}

/// With `legacy_security` set the same server is not refused: after the probe the client opens a
/// third connection and starts the Standard RDP Security sequence (the MCS Connect Initial follows
/// the X.224 confirm), and it never reports `LegacySecurityRequired`.
#[tokio::test]
async fn legacy_security_switch_connects_to_a_standard_security_only_server() {
    let (listener, port) = bind().await;
    let server = tokio::spawn(async move {
        // 1: the secure attempt, 2: the probe, 3: the legacy attempt.
        let (mut first, _) = listener.accept().await.expect("accept");
        read_tpkt(&mut first).await;
        confirm(&mut first, 0).await;
        let (mut second, _) = listener.accept().await.expect("accept probe");
        read_tpkt(&mut second).await;
        confirm(&mut second, 0).await;
        let (mut third, _) = listener.accept().await.expect("accept legacy");
        read_tpkt(&mut third).await;
        confirm(&mut third, 0).await;
        // The next frame is the client's MCS Connect Initial; the sequence has started.
        let next_frame = read_tpkt(&mut third).await;
        next_frame.len()
    });
    let handle = start(config(port, None, true));
    let mut stages = Vec::new();
    let reason = loop {
        match next(&handle).await {
            SessionEvent::Stage(stage) => stages.push(stage),
            SessionEvent::Disconnected(reason) => break reason,
            _ => {}
        }
    };
    assert_ne!(reason, DisconnectReason::LegacySecurityRequired);
    assert!(
        stages.contains(&"licensing"),
        "the legacy sequence did not start: {stages:?}"
    );
    assert!(server.await.expect("server") > 4, "no MCS frame arrived");
}

/// Needs the xrdp container from `docs/testing/lab.md`:
/// `FERROLINK_XRDP_HOST`, `FERROLINK_XRDP_PORT`, `FERROLINK_XRDP_USER`, `FERROLINK_XRDP_PASSWORD`.
/// Skips (passes with a message) when one of them is missing.
#[tokio::test]
#[ignore = "needs lab server"]
async fn connect_xrdp() {
    let (Ok(host), Ok(port), Ok(user), Ok(password)) = (
        std::env::var("FERROLINK_XRDP_HOST"),
        std::env::var("FERROLINK_XRDP_PORT"),
        std::env::var("FERROLINK_XRDP_USER"),
        std::env::var("FERROLINK_XRDP_PASSWORD"),
    ) else {
        eprintln!("skipped: FERROLINK_XRDP_HOST, _PORT, _USER and _PASSWORD must be set");
        return;
    };
    let mut cfg = config(port.parse().expect("port"), None, false);
    cfg.host = host;
    cfg.credentials = Credentials::from_input(&user, None, SecretString::from(password));
    // xrdp has no NLA: it speaks TLS only.
    cfg.require_nla = false;
    let handle = start(cfg);
    let mut connected = false;
    let mut frames = 0;
    while frames == 0 {
        match next(&handle).await {
            SessionEvent::TrustRequired { .. } => handle
                .commands
                .send(SessionCommand::CertDecision(TrustDecision::TrustOnce))
                .expect("send"),
            SessionEvent::Connected { width, height, .. } => {
                assert!(width > 0 && height > 0);
                connected = true;
            }
            SessionEvent::FrameUpdated { dirty } => {
                assert!(connected && !dirty.is_empty());
                frames += 1;
            }
            SessionEvent::Disconnected(reason) => panic!("disconnected: {reason:?}"),
            _ => {}
        }
    }
    {
        let fb = handle.framebuffer.lock();
        assert!(fb.pixels.iter().any(|b| *b != 0), "framebuffer is empty");
    }
    handle
        .commands
        .send(SessionCommand::Disconnect)
        .expect("send");
    assert_eq!(expect_disconnect(&handle).await, DisconnectReason::User);
}
