//! Headless client for Standard RDP Security. Environment: S8_HOST, S8_PORT (3389), S8_USER,
//! S8_PASSWORD, S8_DOMAIN, S8_METHODS (hex, default 0b), S8_SECONDS (20), S8_OUT (prefix for
//! PPM screenshots), S8_FLOOD (type "yes" and send this many mouse moves), S8_RESIZE (WxH).
//! Never set RUST_LOG=trace with a real password.

use std::net::SocketAddr;
use std::time::Duration;

use anyhow::Context as _;
use ironrdp_connector::connection_activation::ConnectionActivationState;
use ironrdp_connector::{
    BitmapConfig, ClientConnector, Config, ConnectionOutcome, Credentials, DesktopSize,
};
use ironrdp_core::WriteBuf;
use ironrdp_displaycontrol::client::DisplayControlClient;
use ironrdp_dvc::DrdynvcClient;
use ironrdp_graphics::image_processing::PixelFormat;
use ironrdp_input::{Database, MousePosition, Operation, Scancode};
use ironrdp_pdu::gcc;
use ironrdp_pdu::rdp::capability_sets::{
    client_codecs_capabilities, MajorPlatformType, RailSupportLevel,
};
use ironrdp_pdu::rdp::client_info::{PerformanceFlags, TimezoneInfo};
use ironrdp_session::image::DecodedImage;
use ironrdp_session::{ActiveStage, ActiveStageBuilder, ActiveStageOutput};
use ironrdp_tokio::{
    single_sequence_step_read, FramedWrite as _, NetworkClient, TokioFramed,
};
use s8_rdpsec::filter::ALL_METHODS;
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

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// `Config` derives `Debug` with the password: never log it.
fn config() -> anyhow::Result<Config> {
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
        enable_tls: false,
        enable_credssp: false,
        enable_standard_rdp_security: true,
        credentials: Credentials::UsernamePassword {
            username: var("S8_USER").context("S8_USER")?,
            password: var("S8_PASSWORD").context("S8_PASSWORD")?,
        },
        domain: var("S8_DOMAIN"),
        client_build: 0,
        client_name: "ferrolink".to_owned(),
        keyboard_type: gcc::KeyboardType::IBM_ENHANCED,
        keyboard_subtype: 0,
        keyboard_functional_keys_count: 12,
        keyboard_layout: 0x0409,
        connection_type: gcc::ConnectionType::Lan,
        ime_file_name: String::new(),
        bitmap: Some(BitmapConfig {
            lossy_compression: true,
            color_depth: 32,
            codecs: client_codecs_capabilities(&[]).map_err(anyhow::Error::msg)?,
        }),
        dig_product_id: String::new(),
        client_dir: "C:\\Windows\\System32\\mstscax.dll".to_owned(),
        alternate_shell: String::new(),
        work_dir: String::new(),
        remote_application_mode: false,
        rail_support_level: RailSupportLevel::empty(),
        platform: MajorPlatformType::UNIX,
        hardware_id: None,
        request_data: None,
        autologon: true,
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

fn save_ppm(suffix: &str, image: &DecodedImage) -> anyhow::Result<()> {
    let Some(prefix) = var("S8_OUT") else {
        return Ok(());
    };
    let mut data = format!("P6\n{} {}\n255\n", image.width(), image.height()).into_bytes();
    for pixel in image.data().as_chunks::<4>().0 {
        data.extend_from_slice(&pixel[..3]);
    }
    std::fs::write(format!("{prefix}-{suffix}.ppm"), data)?;
    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    let host = var("S8_HOST").context("S8_HOST")?;
    let port: u16 = var("S8_PORT").map_or(Ok(3389), |p| p.parse())?;
    let methods = var("S8_METHODS").map_or(Ok(ALL_METHODS), |m| u32::from_str_radix(&m, 16))?;
    let seconds: u64 = var("S8_SECONDS").map_or(Ok(20), |v| v.parse())?;
    let flood: u32 = var("S8_FLOOD").map_or(Ok(0), |v| v.parse())?;

    let tcp = TcpStream::connect((host.as_str(), port))
        .await
        .context("tcp")?;
    tcp.set_nodelay(true)?;
    let client_addr: SocketAddr = tcp.local_addr()?;
    // S8_RAW=1: no filter at all (only valid against a server at crypt_level=none); proves that
    // a failure is not caused by the filter.
    if var("S8_RAW").is_some() {
        let mut connector = ClientConnector::new(config()?, client_addr)
            .with_static_channel(DrdynvcClient::new().with_dynamic_channel(DisplayControlClient::new(|_| Ok(Vec::new()))));
        let mut framed = TokioFramed::new(tcp);
        let should_upgrade = ironrdp_tokio::connect_begin(&mut framed, &mut connector).await.context("x224")?;
        let upgraded = ironrdp_tokio::mark_as_upgraded(should_upgrade, &mut connector);
        let outcome = ironrdp_tokio::connect_finalize(upgraded, connector, &mut framed, &mut NoNetwork, host.as_str().into(), Vec::new(), None)
            .await.context("connect")?;
        let ConnectionOutcome::Connected(result) = outcome else { anyhow::bail!("redirected") };
        return run(result, framed, None, seconds, flood).await;
    }
    let wrapped = s8_rdpsec::stream::wrap(tcp, methods);
    let state = wrapped.state.clone();
    let pump = wrapped.pump;

    let display = DisplayControlClient::new(|_| Ok(Vec::new()));
    let connector = ClientConnector::new(config()?, client_addr)
        .with_static_channel(DrdynvcClient::new().with_dynamic_channel(display));

    let session = async move {
        let mut connector = connector;
        let mut framed = TokioFramed::new(wrapped.stream);
        let should_upgrade = ironrdp_tokio::connect_begin(&mut framed, &mut connector)
            .await
            .context("x224")?;
        // No TLS: the "upgrade" is a no-op for Standard RDP Security.
        let upgraded = ironrdp_tokio::mark_as_upgraded(should_upgrade, &mut connector);
        let outcome = ironrdp_tokio::connect_finalize(
            upgraded,
            connector,
            &mut framed,
            &mut NoNetwork,
            host.as_str().into(),
            Vec::new(),
            None,
        )
        .await
        .context("connect")?;
        let ConnectionOutcome::Connected(result) = outcome else {
            anyhow::bail!("redirected");
        };
        run(result, framed, Some(state.clone()), seconds, flood).await?;
        let info = state.lock().map_err(|_| anyhow::anyhow!("poisoned"))?.info();
        println!(
            "security: method {:#04x}, level {}, x509 {}, packets sent {}, received {}",
            info.method, info.level, info.x509, info.sent, info.received
        );
        anyhow::Ok(())
    };
    let result = session.await;
    if pump.is_finished() {
        if let Ok(Err(error)) = pump.await {
            println!("security layer: {error}");
        }
    }
    result
}

async fn run<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + Sync>(
    result: ironrdp_connector::ConnectionResult,
    mut framed: TokioFramed<S>,
    state: Option<std::sync::Arc<std::sync::Mutex<s8_rdpsec::filter::LegacySecurity>>>,
    seconds: u64,
    flood: u32,
) -> anyhow::Result<()> {
    let size = result.desktop_size;
    println!("connected, desktop {}x{}", size.width, size.height);
    let mut image = DecodedImage::new(PixelFormat::RgbA32, size.width, size.height);
    let activation = result.activation_factory;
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
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    let mut ticks = 0_u64;
    let (mut updates, mut moves) = (0_u64, 0_u32);
    let resize = var("S8_RESIZE")
        .and_then(|v| v.split_once('x').map(|(w, h)| (w.parse(), h.parse())));
    let mut resized = false;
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
                if ticks == 40 {
                    save_ppm("start", &image)?;
                }
                let mut outputs = Vec::new();
                if ticks == 50 && flood > 0 {
                    // "yes\n" keeps the terminal scrolling: thousands of server packets.
                    for code in [0x15_u8, 0x12, 0x1F, 0x1C] {
                        let key = Scancode::from_u8(false, code);
                        let events = input.apply([Operation::KeyPressed(key), Operation::KeyReleased(key)]);
                        outputs.extend(stage.process_fastpath_input(&mut image, &events)
                            .map_err(|e| anyhow::anyhow!("input: {}", e.report()))?);
                    }
                }
                if ticks > 55 && moves < flood {
                    for _ in 0..200.min(flood - moves) {
                        moves += 1;
                        let at = MousePosition { x: 100 + (moves % 500) as u16, y: 600 };
                        let events = input.apply([Operation::MouseMove(at)]);
                        outputs.extend(stage.process_fastpath_input(&mut image, &events)
                            .map_err(|e| anyhow::anyhow!("input: {}", e.report()))?);
                    }
                }
                if let Some((Ok(w), Ok(h))) = &resize {
                    if !resized && ticks % 20 == 0 && ticks >= 80 && stage.display_control_ready() == Some(true) {
                        if let Some(frame) = stage.encode_resize(*w, *h, Some(100), None) {
                            println!("request resize {w}x{h}");
                            outputs.push(ActiveStageOutput::ResponseFrame(
                                frame.map_err(|e| anyhow::anyhow!("resize: {}", e.report()))?,
                            ));
                        }
                    }
                }
                if ticks == seconds * 10 {
                    save_ppm("end", &image)?;
                    outputs.extend(stage.graceful_shutdown()
                        .map_err(|e| anyhow::anyhow!("shutdown: {}", e.report()))?);
                }
                outputs
            }
        };
        for output in outputs {
            match output {
                ActiveStageOutput::ResponseFrame(frame) => framed.write_all(&frame).await?,
                ActiveStageOutput::GraphicsUpdate(_) => updates += 1,
                ActiveStageOutput::DeactivateAll => {
                    let mut sequence = activation.create();
                    let mut buf = WriteBuf::new();
                    loop {
                        let written =
                            single_sequence_step_read(&mut framed, &mut sequence, &mut buf).await?;
                        if written.size().is_some() {
                            framed.write_all(buf.filled()).await?;
                        }
                        if let ConnectionActivationState::Finalized {
                            desktop_size,
                            share_id,
                            enable_server_pointer,
                            pointer_software_rendering,
                            static_channel_chunk_size,
                            ..
                        } = sequence.connection_activation_state()
                        {
                            stage.reactivate(
                                sequence.io_channel_id(),
                                sequence.user_channel_id(),
                                share_id,
                                enable_server_pointer,
                                pointer_software_rendering,
                                static_channel_chunk_size,
                            );
                            image = DecodedImage::new(
                                PixelFormat::RgbA32,
                                desktop_size.width,
                                desktop_size.height,
                            );
                            resized = true;
                            println!("reactivated, desktop {}x{}", desktop_size.width, desktop_size.height);
                            break;
                        }
                    }
                }
                ActiveStageOutput::Terminate(reason) => {
                    anyhow::bail!("server ended the session: {}", reason.description());
                }
                _ => {}
            }
        }
        if ticks >= seconds * 10 {
            let received = match &state {
                Some(state) => state.lock().map_err(|_| anyhow::anyhow!("poisoned"))?.info().received,
                None => 0,
            };
            println!("graphics updates {updates}, mouse moves {moves}, received {received}");
            return Ok(());
        }
    }
}
