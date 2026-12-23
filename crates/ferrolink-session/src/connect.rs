//! Owned by T-020: connection sequence up to the active stage.
//!
//! Order of events, and what leaves the machine when:
//!
//! 1. TCP, then the X.224 Connection Request. It carries the user name in clear text (the
//!    `mstshash` routing cookie, as `mstsc` does) but no password, hash or token.
//! 2. TLS with our verifier ([`ferrolink_transport::tls_client_config`]). The handshake succeeds
//!    for any certificate; the verifier only records what it saw.
//! 3. The certificate decision. Untrusted certificates, and any certificate that differs from a
//!    pin, go to the user. Only after a positive answer does CredSSP start.
//! 4. CredSSP and the rest of the connection sequence.
//!
//! A server that offers only Standard RDP Security ends the session with
//! `LegacySecurityRequired` unless `SessionConfig::legacy_security` is set; then (and only then)
//! the connection is repeated through [`ferrolink_transport::rdpsec`]. A host is never
//! remembered as "legacy": the answer can be forged on the network, so every connect decides
//! again.
//!
//! `ironrdp_connector::Config` and `Credentials` derive `Debug` with the password in clear text:
//! nothing in this module formats them.

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use ferrolink_core::model::{CertPin, ColorDepth, PqPolicy};
use ferrolink_transport::rdpsec::{self, LegacyHandle, ServerChoice};
use ferrolink_transport::{
    connect_older_tls, connect_tcp, map_handshake_error, server_public_key, tls_client_config,
    tls_info, CertCheck, PinState, PresentedCert, TlsInfo, TransportError, TrustDecision,
};
use ironrdp_cliprdr::backend::CliprdrBackend;
use ironrdp_connector::{
    BitmapConfig, ClientConnector, Config, ConnectionOutcome, ConnectionResult, ConnectorError,
    ConnectorErrorKind, Credentials, DesktopSize,
};
use ironrdp_displaycontrol::pdu::{DeviceScaleFactor, MonitorLayoutEntry};
use ironrdp_pdu::gcc;
use ironrdp_pdu::rdp::capability_sets::{
    client_codecs_capabilities, BitmapCodecs, MajorPlatformType, RailSupportLevel,
};
use ironrdp_pdu::rdp::client_info::{PerformanceFlags, TimezoneInfo};
use ironrdp_tokio::{MovableTokioFramed as TokioFramed, NetworkClient};
use rustls::pki_types::ServerName;
use secrecy::ExposeSecret as _;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};
use tokio::task::JoinHandle;

use crate::api::{DisconnectReason, SecurityInfo, SessionCommand, SessionConfig, SessionEvent};
use crate::clipboard::{self, ClipEvent};
use crate::engine::Emitter;

/// Timeout of the name lookup and of each TCP connect attempt.
const TCP_TIMEOUT: Duration = Duration::from_secs(10);
/// `PROTOCOL_SSL | PROTOCOL_HYBRID | PROTOCOL_HYBRID_EX` without plain TLS: the NLA bits.
const NLA_PROTOCOLS: u32 = 0x02 | 0x08;

/// What the active stage reads and writes: the TLS stream or the legacy security pipe.
pub(crate) trait Io: AsyncRead + AsyncWrite + Unpin + Send + Sync {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send + Sync> Io for T {}

/// The stream of an established session.
pub(crate) type BoxStream = Box<dyn Io>;
/// The framed stream of an established session.
pub(crate) type Framed = TokioFramed<BoxStream>;

/// Commands received while connecting. Only `Disconnect` and `CertDecision` matter then; the
/// last `Resize` is kept, because the window may have changed while the server was slow.
pub(crate) struct Commands {
    /// Commands from the UI.
    pub(crate) rx: UnboundedReceiver<SessionCommand>,
    /// Latest `Resize` seen before the session became active.
    pub(crate) early_resize: Option<(u16, u16, u16)>,
}

/// A finished connection sequence.
pub(crate) struct Established {
    /// IronRDP's result (channels, desktop size, activation factory).
    pub(crate) result: ConnectionResult,
    /// The framed stream.
    pub(crate) framed: Framed,
    /// What the UI shows as the security state.
    pub(crate) security: SecurityInfo,
    /// Events of the clipboard backend.
    pub(crate) clip_rx: UnboundedReceiver<ClipEvent>,
    /// Set on the legacy path: the reason for a failure that IronRDP only sees as end of stream.
    pub(crate) legacy: Option<LegacyHandle>,
    /// Set on the legacy path: the task that runs the security layer.
    pub(crate) pump: Option<JoinHandle<Result<(), rdpsec::Error>>>,
}

/// Runs `fut`, but ends early (with `Err(User)`) when the UI disconnects or goes away.
async fn guard<T>(
    cmds: &mut Commands,
    fut: impl Future<Output = T>,
) -> Result<T, DisconnectReason> {
    tokio::pin!(fut);
    loop {
        tokio::select! {
            value = &mut fut => return Ok(value),
            command = cmds.rx.recv() => match command {
                None | Some(SessionCommand::Disconnect) => return Err(DisconnectReason::User),
                Some(command) => cmds.note(command),
            },
        }
    }
}

impl Commands {
    /// Keeps a `Resize`, drops everything else (input has no target yet).
    fn note(&mut self, command: SessionCommand) {
        if let SessionCommand::Resize {
            width,
            height,
            scale_percent,
        } = command
        {
            self.early_resize = Some((width, height, scale_percent));
        }
    }
}

/// Which security the connector is set up for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Security {
    /// TLS, and CredSSP when the server selects it.
    Tls,
    /// Standard RDP Security through `rdpsec`.
    Legacy,
}

/// Result of the secure attempt.
enum Attempt {
    Done(Box<Established>),
    /// The server offers only Standard RDP Security and the caller allows it.
    UseLegacy,
}

/// The whole connection sequence.
pub(crate) async fn connect(
    cfg: Arc<SessionConfig>,
    cmds: &mut Commands,
    out: Emitter,
) -> Result<Established, DisconnectReason> {
    out.emit(SessionEvent::Stage("dns"));
    out.emit(SessionEvent::Stage("tcp"));
    let tcp = tcp(Arc::clone(&cfg), cmds).await?;
    match secure(Arc::clone(&cfg), cmds, out.clone(), tcp).await? {
        Attempt::Done(established) => Ok(*established),
        Attempt::UseLegacy => legacy(cfg, cmds, out).await,
    }
}

async fn tcp(cfg: Arc<SessionConfig>, cmds: &mut Commands) -> Result<TcpStream, DisconnectReason> {
    guard(cmds, connect_tcp(&cfg.host, cfg.port, TCP_TIMEOUT))
        .await?
        .map_err(transport_reason)
}

/// TLS (and CredSSP) path.
async fn secure(
    cfg: Arc<SessionConfig>,
    cmds: &mut Commands,
    out: Emitter,
    tcp: TcpStream,
) -> Result<Attempt, DisconnectReason> {
    let local = tcp.local_addr().map_err(io_reason)?;
    let (clip_tx, clip_rx) = unbounded_channel();
    let mut connector = new_connector(
        &cfg,
        Security::Tls,
        local,
        clipboard::backend(&cfg, clip_tx),
    )?;

    let mut framed = TokioFramed::new(tcp);
    let begin = guard(
        cmds,
        ironrdp_tokio::connect_begin(&mut framed, &mut connector),
    )
    .await?;
    let should_upgrade = match begin {
        Ok(upgrade) => upgrade,
        Err(error) => {
            let (reason, probeable) = classify(&error);
            return match negotiation_failed(Arc::clone(&cfg), cmds, reason, probeable).await {
                Ok(()) => Ok(Attempt::UseLegacy),
                Err(reason) => Err(reason),
            };
        }
    };
    let (tcp, leftover) = framed.into_inner();
    if !leftover.is_empty() {
        return Err(DisconnectReason::Protocol(
            "unexpected data before the tls handshake".to_owned(),
        ));
    }

    out.emit(SessionEvent::Stage("tls"));
    let (tls, pin_state, info) = handshake(Arc::clone(&cfg), cmds, tcp).await?;

    // Nothing with a password, hash or token has been sent so far.
    let cert =
        decide_certificate(Arc::clone(&cfg), cmds, out.clone(), pin_state, info.clone()).await?;
    let public_key = server_public_key(&cert.der).map_err(transport_reason)?;

    let _upgraded = ironrdp_tokio::mark_as_upgraded(should_upgrade, &mut connector);
    let nla = connector.should_perform_credssp();
    out.emit(SessionEvent::Stage(if nla { "nla" } else { "licensing" }));
    let mut framed: Framed = TokioFramed::new(tls);
    let mut network = NoNetwork;
    let finalize = crate::finalize::connect_finalize(
        connector,
        &mut framed,
        &mut network,
        cfg.host.as_str().into(),
        public_key,
    );
    let outcome = guard(cmds, finalize)
        .await?
        .map_err(|e| map_connector(&e))?;
    let result = connected(outcome)?;
    let security = SecurityInfo {
        tls: info,
        nla,
        auth: if nla { "NTLM" } else { "none" }.to_owned(),
        legacy: None,
    };
    Ok(Attempt::Done(Box::new(Established {
        result,
        framed,
        security,
        clip_rx,
        legacy: None,
        pump: None,
    })))
}

/// The TLS handshake, with rustls or, for a connection with older encryption switched on, with
/// the system's TLS library.
async fn handshake(
    cfg: Arc<SessionConfig>,
    cmds: &mut Commands,
    tcp: TcpStream,
) -> Result<(BoxStream, Arc<PinState>, TlsInfo), DisconnectReason> {
    if cfg.older_tls {
        tracing::warn!("older tls encryption is allowed for this connection");
        let attempt = connect_older_tls(&cfg.host, tcp, cfg.cert_pin.clone());
        let (tls, pin_state, info) = guard(cmds, attempt).await?.map_err(transport_reason)?;
        return Ok((Box::new(tls), pin_state, info));
    }
    let policy = cfg.settings.pq_policy;
    let (tls_config, pin_state) =
        tls_client_config(cfg.cert_pin.clone(), policy).map_err(transport_reason)?;
    let name = ServerName::try_from(cfg.host.clone())
        .map_err(|_| DisconnectReason::Protocol("invalid server name".to_owned()))?;
    let connecting = tokio_rustls::TlsConnector::from(tls_config).connect(name, tcp);
    let tls = guard(cmds, connecting)
        .await?
        .map_err(|e| transport_reason(map_handshake_error(&e, policy)))?;
    let info = tls_info(tls.get_ref().1);
    Ok((Box::new(tls), pin_state, info))
}

/// Reads the verifier's record, applies the post-quantum policy and asks the user when needed.
/// Returns the presented certificate once the connection may continue.
async fn decide_certificate(
    cfg: Arc<SessionConfig>,
    cmds: &mut Commands,
    out: Emitter,
    pin_state: Arc<PinState>,
    info: TlsInfo,
) -> Result<PresentedCert, DisconnectReason> {
    let Some((cert, check)) = pin_state.outcome() else {
        return Err(DisconnectReason::Protocol(
            "the certificate check did not run".to_owned(),
        ));
    };
    if cfg.settings.pq_policy == PqPolicy::Require && !info.pq_hybrid {
        return Err(DisconnectReason::PqRequired);
    }
    tracing::info!(?check, hash = %cert.sha256_hex, "server certificate checked");
    if effective_check(cfg.cert_pin.as_ref(), &cert, check) != CertCheck::Untrusted {
        return Ok(cert);
    }
    out.emit(SessionEvent::TrustRequired {
        cert: cert.clone(),
        old_pin: cfg.cert_pin.clone(),
    });
    // No timeout on our side: the user may take as long as needed.
    loop {
        match cmds.rx.recv().await {
            None | Some(SessionCommand::Disconnect) => return Err(DisconnectReason::User),
            Some(SessionCommand::CertDecision(TrustDecision::Reject)) => {
                return Err(DisconnectReason::CertRejected);
            }
            Some(SessionCommand::CertDecision(TrustDecision::TrustOnce)) => return Ok(cert),
            Some(SessionCommand::CertDecision(TrustDecision::TrustAndPin)) => {
                out.emit(SessionEvent::CertificatePinned(CertPin {
                    sha256_hex: cert.sha256_hex.clone(),
                    subject: cert.subject.clone(),
                    first_seen: chrono::Utc::now(),
                }));
                return Ok(cert);
            }
            Some(other) => cmds.note(other),
        }
    }
}

/// The verifier's verdict, with the pin compared again here: a certificate that differs from
/// the pin always goes to the user, even when the system trusts it (owner decision 2026-12-14).
pub(crate) fn effective_check(
    pin: Option<&CertPin>,
    cert: &PresentedCert,
    check: CertCheck,
) -> CertCheck {
    let Some(pin) = pin else {
        return check;
    };
    let wanted: String = pin
        .sha256_hex
        .chars()
        .filter(|c| *c != ':')
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if wanted == cert.sha256_hex {
        CertCheck::PinMatched
    } else {
        CertCheck::Untrusted
    }
}

/// The reason for a failed X.224 negotiation, and whether a probe may tell more: only
/// negotiation and reason errors can mean "server offers only Standard RDP Security".
fn classify(error: &ConnectorError) -> (DisconnectReason, bool) {
    let probeable = matches!(
        error.kind(),
        ConnectorErrorKind::Negotiation(_) | ConnectorErrorKind::Reason(_)
    );
    (map_connector(error), probeable)
}

/// The X.224 negotiation failed. Finds out, on a throwaway socket, whether the server only
/// offers Standard RDP Security (never from IronRDP's error text). `Ok(())` means "go legacy":
/// only when the caller allowed it.
async fn negotiation_failed(
    cfg: Arc<SessionConfig>,
    cmds: &mut Commands,
    reason: DisconnectReason,
    probeable: bool,
) -> Result<(), DisconnectReason> {
    if !probeable {
        return Err(reason);
    }
    let probe = async {
        let mut socket = connect_tcp(&cfg.host, cfg.port, TCP_TIMEOUT).await.ok()?;
        rdpsec::probe(&mut socket).await.ok()
    };
    match guard(cmds, probe).await? {
        Some(ServerChoice::StandardOnly) if cfg.legacy_security => Ok(()),
        Some(ServerChoice::StandardOnly) => Err(DisconnectReason::LegacySecurityRequired),
        Some(ServerChoice::External(protocol))
            if cfg.require_nla && protocol & NLA_PROTOCOLS == 0 =>
        {
            Err(DisconnectReason::Protocol(
                "the server does not offer network level authentication".to_owned(),
            ))
        }
        _ => Err(reason),
    }
}

/// Standard RDP Security through the `rdpsec` filter. Only reached when the caller set
/// `legacy_security` (after the user confirmed the warning for this connect).
async fn legacy(
    cfg: Arc<SessionConfig>,
    cmds: &mut Commands,
    out: Emitter,
) -> Result<Established, DisconnectReason> {
    tracing::warn!("server offers only standard rdp security; using the legacy security layer");
    out.emit(SessionEvent::Stage("tcp"));
    let tcp = tcp(Arc::clone(&cfg), cmds).await?;
    let local = tcp.local_addr().map_err(io_reason)?;
    let wrapped = rdpsec::wrap(tcp, rdpsec::Options::default());
    let handle = wrapped.handle.clone();
    let mut pump = wrapped.pump;
    let attempt = legacy_sequence(cfg, cmds, out, wrapped.stream, local, handle.clone()).await;
    match attempt {
        Ok(mut established) => {
            established.pump = Some(pump);
            Ok(established)
        }
        Err(reason) => {
            // Give the pump a moment to record why it stopped, then stop it.
            let _ = tokio::time::timeout(Duration::from_millis(200), &mut pump).await;
            pump.abort();
            Err(with_legacy_failure(reason, &handle))
        }
    }
}

async fn legacy_sequence(
    cfg: Arc<SessionConfig>,
    cmds: &mut Commands,
    out: Emitter,
    stream: tokio::io::DuplexStream,
    local: SocketAddr,
    handle: LegacyHandle,
) -> Result<Established, DisconnectReason> {
    let (clip_tx, clip_rx) = unbounded_channel();
    let mut connector = new_connector(
        &cfg,
        Security::Legacy,
        local,
        clipboard::backend(&cfg, clip_tx),
    )?;
    let boxed: BoxStream = Box::new(stream);
    let mut framed: Framed = TokioFramed::new(boxed);
    let begin = guard(
        cmds,
        ironrdp_tokio::connect_begin(&mut framed, &mut connector),
    )
    .await?;
    let should_upgrade = begin.map_err(|e| map_connector(&e))?;
    let _upgraded = ironrdp_tokio::mark_as_upgraded(should_upgrade, &mut connector);
    out.emit(SessionEvent::Stage("licensing"));
    // There is no server key to bind to: the legacy layer has no CredSSP.
    let mut network = NoNetwork;
    let finalize = crate::finalize::connect_finalize(
        connector,
        &mut framed,
        &mut network,
        cfg.host.as_str().into(),
        Vec::new(),
    );
    let outcome = guard(cmds, finalize)
        .await?
        .map_err(|e| map_connector(&e))?;
    let result = connected(outcome)?;
    let security = SecurityInfo {
        tls: TlsInfo::default(),
        nla: false,
        auth: "none".to_owned(),
        legacy: Some(handle.info()),
    };
    Ok(Established {
        result,
        framed,
        security,
        clip_rx,
        legacy: Some(handle),
        pump: None,
    })
}

fn connected(outcome: ConnectionOutcome) -> Result<ConnectionResult, DisconnectReason> {
    match outcome {
        ConnectionOutcome::Connected(result) => Ok(result),
        ConnectionOutcome::Redirected(_) => Err(DisconnectReason::Protocol(
            "server redirection is not supported".to_owned(),
        )),
    }
}

/// Builds the connector with all channels attached and the admin session flag applied.
fn new_connector(
    cfg: &SessionConfig,
    security: Security,
    local: SocketAddr,
    clipboard: Option<Box<dyn CliprdrBackend>>,
) -> Result<ClientConnector, DisconnectReason> {
    let config = connector_config(cfg, security)?;
    let connector =
        crate::channels::register_all(cfg, ClientConnector::new(config, local), clipboard);
    Ok(if cfg.settings.admin_session {
        // `/admin`: ask for redirected session 0 (the console session).
        connector.with_cluster_data(gcc::ClientClusterData {
            flags: gcc::RedirectionFlags::REDIRECTION_SUPPORTED
                | gcc::RedirectionFlags::REDIRECTED_SESSION_FIELD_VALID,
            redirection_version: gcc::RedirectionVersion::V4,
            redirected_session_id: 0,
        })
    } else {
        connector
    })
}

/// The connector configuration. Every field is listed: `Config` has no `Default`. Security
/// comes only from `SessionConfig` and `ResolvedSettings`, never from `.rdp` extra keys.
fn connector_config(cfg: &SessionConfig, security: Security) -> Result<Config, DisconnectReason> {
    let depth = match cfg.settings.color_depth {
        ColorDepth::Bpp16 => 16,
        ColorDepth::Bpp32 => 32,
    };
    // RemoteFX is 32-bit only; a server that picks it would ignore the 16-bit request.
    let codecs = if depth == 16 {
        BitmapCodecs(Vec::new())
    } else {
        client_codecs_capabilities(&[]).map_err(|e| DisconnectReason::Protocol(e.to_string()))?
    };
    let (width, height) = MonitorLayoutEntry::adjust_display_size(
        u32::from(cfg.initial_size.0),
        u32::from(cfg.initial_size.1),
    );
    let scale = u32::from(cfg.scale_percent);
    let legacy = security == Security::Legacy;
    let domain = cfg
        .credentials
        .domain
        .clone()
        .or_else(|| cfg.settings.domain.clone());
    Ok(Config {
        desktop_size: DesktopSize {
            width: u16::try_from(width).unwrap_or(cfg.initial_size.0),
            height: u16::try_from(height).unwrap_or(cfg.initial_size.1),
        },
        monitor_layout: None,
        desktop_scale_factor: scale,
        desktop_physical_size: None,
        desktop_orientation: None,
        device_scale_factor: Some(DeviceScaleFactor::from_desktop_scale_factor(scale).value()),
        monitor_extended_layout: None,
        relative_mouse_input: false,
        enable_tls: !legacy && !cfg.require_nla,
        enable_credssp: !legacy,
        enable_standard_rdp_security: legacy,
        credentials: Credentials::UsernamePassword {
            username: cfg.credentials.username.clone(),
            password: cfg.credentials.password.expose_secret().to_owned(),
        },
        domain,
        client_build: 0,
        client_name: cfg.client_name.chars().take(15).collect(),
        keyboard_type: gcc::KeyboardType::IBM_ENHANCED,
        keyboard_subtype: 0,
        keyboard_functional_keys_count: 12,
        keyboard_layout: cfg.keyboard_layout,
        connection_type: gcc::ConnectionType::Lan,
        ime_file_name: String::new(),
        bitmap: Some(BitmapConfig {
            lossy_compression: true,
            color_depth: depth,
            codecs,
        }),
        dig_product_id: String::new(),
        client_dir: "C:\\Windows\\System32\\mstscax.dll".to_owned(),
        alternate_shell: String::new(),
        work_dir: String::new(),
        remote_application_mode: false,
        rail_support_level: RailSupportLevel::empty(),
        platform: platform(),
        hardware_id: None,
        // `None` still sends the user name in the X.224 cookie (see the module docs).
        request_data: None,
        // Without NLA the server would show its own login screen unless we ask for auto logon.
        autologon: legacy || !cfg.require_nla,
        enable_audio_playback: false,
        enable_audio_capture: false,
        performance_flags: PerformanceFlags::default(),
        license_cache: None,
        timezone_info: TimezoneInfo::default(),
        compression_type: None,
        enable_server_pointer: true,
        pointer_software_rendering: false,
        multitransport_flags: None,
        support_dyn_vc_gfx_protocol: false,
    })
}

fn platform() -> MajorPlatformType {
    if cfg!(target_os = "windows") {
        MajorPlatformType::WINDOWS
    } else if cfg!(target_os = "macos") {
        MajorPlatformType::MACINTOSH
    } else {
        MajorPlatformType::UNIX
    }
}

/// NTLM needs no network round trips; Kerberos (1.0) would use a real network client.
struct NoNetwork;

impl NetworkClient for NoNetwork {
    async fn send(
        &mut self,
        _request: &ironrdp_connector::sspi::generator::NetworkRequest,
    ) -> ironrdp_connector::ConnectorResult<Vec<u8>> {
        Err(ironrdp_connector::general_err!(
            "network requests are not supported (NTLM only)"
        ))
    }
}

/// Whether an `io::Error` is anywhere in the source chain.
fn has_io_source(error: &(dyn std::error::Error + 'static)) -> bool {
    let mut current = Some(error);
    while let Some(e) = current {
        if e.is::<io::Error>() {
            return true;
        }
        current = e.source();
    }
    false
}

/// Maps a connector error to the reason shown to the user.
pub(crate) fn map_connector(error: &ConnectorError) -> DisconnectReason {
    let text = error.report().to_string();
    match error.kind() {
        ConnectorErrorKind::Credssp(_) | ConnectorErrorKind::AccessDenied => {
            DisconnectReason::AuthFailed(text)
        }
        _ if has_io_source(error) => DisconnectReason::Network(text),
        _ => DisconnectReason::Protocol(text),
    }
}

/// Maps a transport error to the reason shown to the user.
pub(crate) fn transport_reason(error: TransportError) -> DisconnectReason {
    match error {
        TransportError::CertRejected => DisconnectReason::CertRejected,
        TransportError::PqRequired => DisconnectReason::PqRequired,
        TransportError::Tls(_) => DisconnectReason::Protocol(error.to_string()),
        other => DisconnectReason::Network(other.to_string()),
    }
}

fn io_reason(error: io::Error) -> DisconnectReason {
    DisconnectReason::Network(error.to_string())
}

/// Replaces a generic network or protocol failure by the reason the legacy layer recorded.
pub(crate) fn with_legacy_failure(
    reason: DisconnectReason,
    handle: &LegacyHandle,
) -> DisconnectReason {
    match (&reason, handle.failure()) {
        (DisconnectReason::Network(_) | DisconnectReason::Protocol(_), Some(failure)) => {
            match failure {
                rdpsec::Error::Io(_) => DisconnectReason::Network(failure.to_string()),
                other => DisconnectReason::Protocol(other.to_string()),
            }
        }
        _ => reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cert(hash: &str) -> PresentedCert {
        PresentedCert {
            der: Vec::new(),
            sha256_hex: hash.to_owned(),
            subject: "s".to_owned(),
            issuer: "i".to_owned(),
            not_after: "n".to_owned(),
            chain_valid: true,
        }
    }

    fn pin(hash: &str) -> CertPin {
        CertPin {
            sha256_hex: hash.to_owned(),
            subject: "s".to_owned(),
            first_seen: chrono::Utc::now(),
        }
    }

    #[test]
    fn no_pin_keeps_the_verifier_verdict() {
        let c = cert("ab");
        assert_eq!(
            effective_check(None, &c, CertCheck::ChainValid),
            CertCheck::ChainValid
        );
        assert_eq!(
            effective_check(None, &c, CertCheck::Untrusted),
            CertCheck::Untrusted
        );
    }

    #[test]
    fn pinned_but_different_certificate_asks_even_if_trusted() {
        let c = cert("ab");
        assert_eq!(
            effective_check(Some(&pin("cd")), &c, CertCheck::ChainValid),
            CertCheck::Untrusted
        );
    }

    #[test]
    fn matching_pin_does_not_ask_even_with_separators_and_case() {
        let c = cert("abcd");
        assert_eq!(
            effective_check(Some(&pin("AB:CD")), &c, CertCheck::Untrusted),
            CertCheck::PinMatched
        );
    }

    #[test]
    fn transport_errors_map_to_reasons() {
        assert_eq!(
            transport_reason(TransportError::CertRejected),
            DisconnectReason::CertRejected
        );
        assert_eq!(
            transport_reason(TransportError::PqRequired),
            DisconnectReason::PqRequired
        );
        assert!(matches!(
            transport_reason(TransportError::Refused("h".to_owned())),
            DisconnectReason::Network(_)
        ));
    }
}
