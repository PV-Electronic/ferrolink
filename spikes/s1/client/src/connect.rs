//! Questions 1, 2, 6, 10: TCP, X.224, our TLS, the certificate decision, CredSSP and finalize.

use std::future::Future;
use std::net::SocketAddr;

use anyhow::{bail, Context as _};
use ironrdp_cliprdr::backend::CliprdrBackend;
use ironrdp_connector::{
    BitmapConfig, ClientConnector, Config, ConnectionOutcome, ConnectionResult, Credentials,
    DesktopSize,
};
use ironrdp_displaycontrol::pdu::DeviceScaleFactor;
use ironrdp_pdu::gcc;
use ironrdp_pdu::rdp::capability_sets::{
    client_codecs_capabilities, BitmapCodecs, MajorPlatformType, RailSupportLevel,
};
use ironrdp_pdu::rdp::client_info::{PerformanceFlags, TimezoneInfo};
use ironrdp_tokio::{NetworkClient, TokioFramed};
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;

use crate::{channels, tls};

/// The stream the active stage runs on.
pub type Framed = TokioFramed<TlsStream<TcpStream>>;

/// What the caller wants (stands in for `SessionConfig`).
pub struct Settings {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: String,
    pub domain: Option<String>,
    pub width: u16,
    pub height: u16,
    pub scale_percent: u32,
    pub color_depth: u32,
    pub keyboard_layout: u32,
    pub admin_session: bool,
    /// true: offer only NLA. false: also accept TLS-only servers (xrdp).
    pub require_nla: bool,
    pub cert_pin: Option<String>,
}

/// NTLM needs no network round trips; Kerberos (task S6) would use `ReqwestNetworkClient`.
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

/// Connector config. Every field is listed: `Config` has no `Default`.
///
/// `Config` and `Credentials` derive `Debug` with the password in plain text: never log them.
pub fn connector_config(s: &Settings) -> anyhow::Result<Config> {
    // RemoteFX is 32-bit only; a server that picks it would ignore the 16-bit request.
    let codecs = if s.color_depth == 16 {
        BitmapCodecs(Vec::new())
    } else {
        client_codecs_capabilities(&[]).map_err(anyhow::Error::msg)?
    };
    Ok(Config {
        desktop_size: DesktopSize {
            width: s.width,
            height: s.height,
        },
        monitor_layout: None,
        desktop_scale_factor: s.scale_percent,
        desktop_physical_size: None,
        desktop_orientation: None,
        device_scale_factor: Some(device_scale_factor(s.scale_percent)),
        monitor_extended_layout: None,
        relative_mouse_input: false,
        enable_tls: !s.require_nla,
        enable_credssp: true,
        enable_standard_rdp_security: false,
        credentials: Credentials::UsernamePassword {
            username: s.username.clone(),
            password: s.password.clone(),
        },
        domain: s.domain.clone(),
        client_build: 0,
        client_name: "ferrolink".to_owned(),
        keyboard_type: gcc::KeyboardType::IBM_ENHANCED,
        keyboard_subtype: 0,
        keyboard_functional_keys_count: 12,
        keyboard_layout: s.keyboard_layout,
        connection_type: gcc::ConnectionType::Lan,
        ime_file_name: String::new(),
        bitmap: Some(BitmapConfig {
            lossy_compression: true,
            color_depth: s.color_depth,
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
        // `None` still sends the user name: the connector then builds the X.224 `mstshash`
        // cookie from the credentials, in clear text, before TLS (see the notes, question 10).
        request_data: None,
        // Without NLA the server would show its login screen unless we ask for auto logon.
        autologon: !s.require_nla,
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

/// Question 12: DeviceScaleFactor accepts only 100, 140 or 180. Same mapping as IronRDP's
/// display control encoder, so connect and resize agree.
pub fn device_scale_factor(desktop_scale_percent: u32) -> u32 {
    DeviceScaleFactor::from_desktop_scale_factor(desktop_scale_percent).value()
}

/// Connects. `confirm` is awaited only for an untrusted certificate, before CredSSP.
pub async fn connect<F, Fut>(
    s: &Settings,
    clipboard: Option<Box<dyn CliprdrBackend>>,
    confirm: F,
) -> anyhow::Result<(ConnectionResult, Framed)>
where
    F: FnOnce(String) -> Fut,
    Fut: Future<Output = bool>,
{
    let tcp = TcpStream::connect((s.host.as_str(), s.port))
        .await
        .context("tcp")?;
    tcp.set_nodelay(true)?;
    let client_addr: SocketAddr = tcp.local_addr()?;

    let connector = ClientConnector::new(connector_config(s)?, client_addr);
    let mut connector = channels::register_all(s, connector, clipboard);
    if s.admin_session {
        // `/admin`: ask for redirected session 0 (the console session).
        connector = connector.with_cluster_data(gcc::ClientClusterData {
            flags: gcc::RedirectionFlags::REDIRECTION_SUPPORTED
                | gcc::RedirectionFlags::REDIRECTED_SESSION_FIELD_VALID,
            redirection_version: gcc::RedirectionVersion::V4,
            redirected_session_id: 0,
        });
    }

    let mut framed = TokioFramed::new(tcp);
    let should_upgrade = ironrdp_tokio::connect_begin(&mut framed, &mut connector)
        .await
        .context("x224 negotiation")?;
    let (tcp, leftover) = framed.into_inner();
    anyhow::ensure!(
        leftover.is_empty(),
        "unexpected data before the TLS handshake"
    );

    let (tls_config, pin_state) = tls::tls_client_config(s.cert_pin.clone())?;
    let (stream, server_public_key) = tls::upgrade(tcp, &s.host, tls_config)
        .await
        .context("tls")?;
    let (version, suite, group) = tls::describe(stream.get_ref().1);
    tracing::info!(%version, %suite, %group, "tls established");

    let (hash, check) = pin_state.outcome().context("verifier did not run")?;
    tracing::info!(%hash, ?check, "certificate checked");
    if check == tls::CertCheck::Untrusted && !confirm(hash).await {
        bail!("certificate rejected");
    }

    let upgraded = ironrdp_tokio::mark_as_upgraded(should_upgrade, &mut connector);
    let mut framed = TokioFramed::new(stream);
    let outcome = ironrdp_tokio::connect_finalize(
        upgraded,
        connector,
        &mut framed,
        &mut NoNetwork,
        s.host.as_str().into(),
        server_public_key,
        None,
    )
    .await
    .context("credssp/finalize")?;
    match outcome {
        ConnectionOutcome::Connected(result) => Ok((result, framed)),
        ConnectionOutcome::Redirected(_) => bail!("server redirection is not supported"),
    }
}
