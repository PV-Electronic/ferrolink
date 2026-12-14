//! Standard RDP Security against a real server: xrdp with `security_layer=rdp` in a container.
//! Ignored by default; run `spikes/s8/xrdp/run-tests.sh` (starts the container with throwaway
//! credentials, runs these tests for crypt_level none, low, medium and high, stops it).
//!
//! Environment: FERROLINK_XRDP_HOST, FERROLINK_XRDP_PORT, FERROLINK_XRDP_USER,
//! FERROLINK_XRDP_PASSWORD, FERROLINK_XRDP_EXPECT_BITS (0, 40, 56 or 128: what the server must
//! have chosen; 0 means the server encrypts nothing).

use std::net::SocketAddr;
use std::time::Duration;

use anyhow::Context as _;
use ferrolink_transport::rdpsec::{self, Options};
use ironrdp_connector::{
    BitmapConfig, ClientConnector, Config, ConnectionOutcome, Credentials, DesktopSize,
};
use ironrdp_graphics::image_processing::PixelFormat;
use ironrdp_input::{Database, MousePosition, Operation, Scancode};
use ironrdp_session::image::DecodedImage;
use ironrdp_session::{ActiveStage, ActiveStageBuilder, ActiveStageOutput};
use ironrdp_tokio::{FramedWrite as _, NetworkClient, TokioFramed};
use tokio::net::TcpStream;

struct NoNetwork;

impl NetworkClient for NoNetwork {
    async fn send(
        &mut self,
        _request: &ironrdp_connector::sspi::generator::NetworkRequest,
    ) -> ironrdp_connector::ConnectorResult<Vec<u8>> {
        Err(ironrdp_connector::general_err!("no network client"))
    }
}

fn var(name: &str) -> anyhow::Result<String> {
    std::env::var(name).with_context(|| format!("{name} is not set"))
}

/// `Config` derives `Debug` with the password: never format it.
fn config(legacy: bool) -> anyhow::Result<Config> {
    Ok(Config {
        desktop_size: DesktopSize {
            width: 1280,
            height: 720,
        },
        monitor_layout: None,
        desktop_scale_factor: 100,
        desktop_physical_size: None,
        desktop_orientation: None,
        device_scale_factor: Some(100),
        monitor_extended_layout: None,
        relative_mouse_input: false,
        enable_tls: !legacy,
        enable_credssp: !legacy,
        enable_standard_rdp_security: legacy,
        credentials: Credentials::UsernamePassword {
            username: var("FERROLINK_XRDP_USER")?,
            password: var("FERROLINK_XRDP_PASSWORD")?,
        },
        domain: None,
        client_build: 0,
        client_name: "ferrolink".to_owned(),
        keyboard_type: ironrdp_pdu::gcc::KeyboardType::IBM_ENHANCED,
        keyboard_subtype: 0,
        keyboard_functional_keys_count: 12,
        keyboard_layout: 0x0409,
        connection_type: ironrdp_pdu::gcc::ConnectionType::Lan,
        ime_file_name: String::new(),
        bitmap: Some(BitmapConfig {
            lossy_compression: true,
            color_depth: 32,
            codecs: ironrdp_pdu::rdp::capability_sets::client_codecs_capabilities(&[])
                .map_err(anyhow::Error::msg)?,
        }),
        dig_product_id: String::new(),
        client_dir: "C:\\Windows\\System32\\mstscax.dll".to_owned(),
        alternate_shell: String::new(),
        work_dir: String::new(),
        remote_application_mode: false,
        rail_support_level: ironrdp_pdu::rdp::capability_sets::RailSupportLevel::empty(),
        platform: ironrdp_pdu::rdp::capability_sets::MajorPlatformType::UNIX,
        hardware_id: None,
        request_data: None,
        autologon: true,
        enable_audio_playback: false,
        enable_audio_capture: false,
        performance_flags: ironrdp_pdu::rdp::client_info::PerformanceFlags::default(),
        license_cache: None,
        timezone_info: ironrdp_pdu::rdp::client_info::TimezoneInfo::default(),
        compression_type: None,
        enable_server_pointer: true,
        pointer_software_rendering: false,
        multitransport_flags: None,
        support_dyn_vc_gfx_protocol: false,
    })
}

async fn tcp() -> anyhow::Result<(TcpStream, SocketAddr)> {
    let host = var("FERROLINK_XRDP_HOST")?;
    let port: u16 = var("FERROLINK_XRDP_PORT")?.parse()?;
    let stream = TcpStream::connect((host.as_str(), port))
        .await
        .context("tcp")?;
    stream.set_nodelay(true)?;
    let addr = stream.local_addr()?;
    Ok((stream, addr))
}

/// Connects through the security layer, types into a terminal and floods mouse moves so that
/// every direction passes at least two key updates, then checks the counters.
#[tokio::test]
#[ignore = "needs lab server"]
async fn legacy_session_reaches_the_desktop_and_survives_key_updates() -> anyhow::Result<()> {
    let expect_bits: u16 = var("FERROLINK_XRDP_EXPECT_BITS")?.parse()?;
    let (tcp, addr) = tcp().await?;
    let wrapped = rdpsec::wrap(
        tcp,
        Options {
            allow_no_encryption: expect_bits == 0,
            ..Options::default()
        },
    );
    let handle = wrapped.handle.clone();
    let mut connector = ClientConnector::new(config(true)?, addr);
    let mut framed = TokioFramed::new(wrapped.stream);
    let result = async {
        let upgrade = ironrdp_tokio::connect_begin(&mut framed, &mut connector)
            .await
            .context("x224")?;
        let upgraded = ironrdp_tokio::mark_as_upgraded(upgrade, &mut connector);
        let outcome = ironrdp_tokio::connect_finalize(
            upgraded,
            connector,
            &mut framed,
            &mut NoNetwork,
            var("FERROLINK_XRDP_HOST")?.as_str().into(),
            Vec::new(),
            None,
        )
        .await
        .context("connect")?;
        let ConnectionOutcome::Connected(result) = outcome else {
            anyhow::bail!("redirected");
        };
        flood(result, &mut framed, &handle, expect_bits != 0).await
    }
    .await;
    if let Err(error) = &result {
        // IronRDP only sees an end of stream; the real reason is in the handle.
        eprintln!("security layer says: {:?}", handle.failure());
        eprintln!("session error: {error:#}");
    }
    result?;
    let info = handle.info();
    eprintln!(
        "method {:#x} level {} sent {} received {}",
        info.method, info.level, info.sent, info.received
    );
    assert_eq!(info.key_bits(), expect_bits);
    if expect_bits != 0 {
        assert!(info.sent > 2 * 4096, "client packets: {}", info.sent);
        // At level low the server does not encrypt, so it has nothing to count.
        if info.level >= 2 {
            assert!(info.received > 4096, "server packets: {}", info.received);
        }
    }
    assert_eq!(handle.failure(), None);
    Ok(())
}

async fn flood<S>(
    result: ironrdp_connector::ConnectionResult,
    framed: &mut TokioFramed<S>,
    handle: &rdpsec::LegacyHandle,
    count_server_packets: bool,
) -> anyhow::Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + Sync,
{
    let size = result.desktop_size;
    let mut image = DecodedImage::new(PixelFormat::RgbA32, size.width, size.height);
    let mut stage: ActiveStage = ActiveStageBuilder {
        static_channels: result.static_channels,
        user_channel_id: result.user_channel_id,
        io_channel_id: result.io_channel_id,
        message_channel_id: result.message_channel_id,
        share_id: result.share_id,
        compression_type: result.compression_type,
        enable_server_pointer: result.enable_server_pointer,
        pointer_software_rendering: result.pointer_software_rendering,
    }
    .build();
    let mut input = Database::new();
    let mut tick = tokio::time::interval(Duration::from_millis(50));
    let (mut ticks, mut moves, mut updates) = (0_u32, 0_u32, 0_u32);
    const MOVES: u32 = 9000;
    loop {
        let outputs = tokio::select! {
            pdu = framed.read_pdu() => {
                let at = framed.last_read_at();
                let (action, frame) = pdu.context("read")?;
                stage.process(&mut image, action, &frame, at)
                    .map_err(|e| anyhow::anyhow!("protocol: {}", e.report()))?
            }
            _ = tick.tick() => {
                ticks += 1;
                let mut outputs = Vec::new();
                if ticks == 100 {
                    // Type "yes" and Enter into the terminal: `yes` prints without end, so the
                    // server sends thousands of packets and its key changes too.
                    for code in [0x15_u8, 0x12, 0x1F, 0x1C] {
                        let key = Scancode::from_u8(false, code);
                        let events = input.apply([Operation::KeyPressed(key), Operation::KeyReleased(key)]);
                        outputs.extend(stage.process_fastpath_input(&mut image, &events)
                            .map_err(|e| anyhow::anyhow!("input: {}", e.report()))?);
                    }
                }
                if ticks > 110 && moves < MOVES {
                    for _ in 0..200.min(MOVES - moves) {
                        moves += 1;
                        let at = MousePosition { x: 100 + (moves % 500) as u16, y: 600 };
                        let events = input.apply([Operation::MouseMove(at)]);
                        outputs.extend(stage.process_fastpath_input(&mut image, &events)
                            .map_err(|e| anyhow::anyhow!("input: {}", e.report()))?);
                    }
                }
                // At level 2 and above the server's packets are counted; wait for its key update.
                let server_done = !count_server_packets
                    || handle.info().level < 2
                    || handle.info().received > 4200;
                anyhow::ensure!(ticks < 2400, "timeout after {} server packets", handle.info().received);
                if moves >= MOVES && ticks > 110 + MOVES / 200 + 20 && server_done {
                    anyhow::ensure!(updates > 0, "no graphics update arrived");
                    return Ok(());
                }
                outputs
            }
        };
        for output in outputs {
            match output {
                ActiveStageOutput::ResponseFrame(frame) => framed.write_all(&frame).await?,
                ActiveStageOutput::GraphicsUpdate(_) => updates += 1,
                ActiveStageOutput::Terminate(reason) => {
                    anyhow::bail!("server ended the session: {}", reason.description());
                }
                _ => {}
            }
        }
    }
}

/// What T-020 relies on: the probe recognises a server that only has Standard RDP Security.
#[tokio::test]
#[ignore = "needs lab server"]
async fn probe_recognises_a_standard_security_server() -> anyhow::Result<()> {
    let (mut tcp, _) = tcp().await?;
    let choice = rdpsec::probe(&mut tcp).await?;
    eprintln!("probe says {choice:?}");
    assert_eq!(choice, rdpsec::ServerChoice::StandardOnly);
    Ok(())
}
