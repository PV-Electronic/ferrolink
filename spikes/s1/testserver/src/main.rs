//! NLA (CredSSP) test target for spike S1, built on `ironrdp-server`. It is NOT a Windows server:
//! it only proves our client's protocol path. Environment: S1_BIND (127.0.0.1:13390),
//! S1_USER, S1_PASSWORD.

use std::num::{NonZeroU16, NonZeroUsize};
use std::sync::Arc;

use ironrdp_server::tokio_rustls::rustls;
use ironrdp_server::tokio_rustls::TlsAcceptor;
use ironrdp_server::{
    BitmapUpdate, Credentials, DesktopSize, DisplayUpdate, KeyboardEvent, MouseEvent, PixelFormat,
    RdpServer, RdpServerDisplay, RdpServerDisplayUpdates, RdpServerInputHandler,
};
use tokio::sync::mpsc;

struct Input;

impl RdpServerInputHandler for Input {
    // The kind of event only: key codes and characters are what the user typed.
    fn keyboard(&mut self, event: KeyboardEvent) {
        let kind = match event {
            KeyboardEvent::Pressed { .. } => "pressed",
            KeyboardEvent::Released { .. } => "released",
            KeyboardEvent::UnicodePressed(_) => "unicode pressed",
            KeyboardEvent::UnicodeReleased(_) => "unicode released",
            KeyboardEvent::Synchronize(_) => "synchronize",
        };
        println!("server keyboard {kind}");
    }

    fn mouse(&mut self, _event: MouseEvent) {
        println!("server mouse event");
    }
}

struct Display {
    size: DesktopSize,
    sender: Option<mpsc::UnboundedSender<DisplayUpdate>>,
}

struct Updates(mpsc::UnboundedReceiver<DisplayUpdate>);

/// A full frame: blue with a white square.
fn frame(size: DesktopSize) -> Option<DisplayUpdate> {
    let width = NonZeroU16::new(size.width)?;
    let height = NonZeroU16::new(size.height)?;
    let mut data = Vec::new();
    for y in 0..size.height {
        for x in 0..size.width {
            let inside = (100..300).contains(&x) && (100..300).contains(&y);
            // BgrA32 byte order.
            data.extend_from_slice(if inside {
                &[255, 255, 255, 255]
            } else {
                &[160, 90, 30, 255]
            });
        }
    }
    Some(DisplayUpdate::Bitmap(BitmapUpdate {
        x: 0,
        y: 0,
        width,
        height,
        format: PixelFormat::BgrA32,
        data: data.into(),
        stride: NonZeroUsize::new(usize::from(size.width) * 4)?,
    }))
}

#[async_trait::async_trait]
impl RdpServerDisplayUpdates for Updates {
    async fn next_update(&mut self) -> anyhow::Result<Option<DisplayUpdate>> {
        Ok(self.0.recv().await)
    }
}

#[async_trait::async_trait]
impl RdpServerDisplay for Display {
    async fn size(&mut self) -> DesktopSize {
        self.size
    }

    async fn request_initial_size(&mut self, client_size: DesktopSize) -> DesktopSize {
        println!("server initial size {client_size:?}");
        self.size = client_size;
        client_size
    }

    async fn updates(&mut self) -> anyhow::Result<Box<dyn RdpServerDisplayUpdates>> {
        let (tx, rx) = mpsc::unbounded_channel();
        if let Some(update) = frame(self.size) {
            let _ = tx.send(update);
        }
        self.sender = Some(tx);
        Ok(Box::new(Updates(rx)))
    }

    fn request_layout(&mut self, layout: ironrdp_displaycontrol::pdu::DisplayControlMonitorLayout) {
        let Some(monitor) = layout.monitors().first() else {
            return;
        };
        let (width, height) = monitor.dimensions();
        println!(
            "server layout {width}x{height} desktop scale {:?} device scale {:?}",
            monitor.desktop_scale_factor(),
            monitor.device_scale_factor()
        );
        let size = DesktopSize {
            width: width as u16,
            height: height as u16,
        };
        self.size = size;
        if let Some(sender) = &self.sender {
            // Triggers Deactivate-All and reactivation with the new size.
            let _ = sender.send(DisplayUpdate::Resize(size));
        }
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    let bind: std::net::SocketAddr = std::env::var("S1_BIND")
        .unwrap_or_else(|_| "127.0.0.1:13390".into())
        .parse()?;
    let username = std::env::var("S1_USER")?;
    let password = std::env::var("S1_PASSWORD")?;

    let identity = rcgen::generate_simple_self_signed(vec!["s1-testserver".to_owned()])?;
    let cert = identity.cert.der().clone();
    let key = rustls::pki_types::PrivateKeyDer::try_from(identity.signing_key.serialize_der())
        .map_err(anyhow::Error::msg)?;
    // SubjectPublicKey bytes, what CredSSP binds to.
    let public_key = rcgen::PublicKeyData::der_bytes(&identity.signing_key).to_vec();
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()?
    .with_no_client_auth()
    .with_single_cert(vec![cert], key)?;

    let mut server = RdpServer::builder()
        .with_addr(bind)
        .with_hybrid(TlsAcceptor::from(Arc::new(config)), public_key)
        .with_input_handler(Input)
        .with_display_handler(Display {
            size: DesktopSize {
                width: 1280,
                height: 720,
            },
            sender: None,
        })
        .with_honor_client_desktop_size(true)
        .build();
    server.set_credentials(Some(Credentials {
        username,
        password,
        domain: None,
    }));
    println!("listening on {bind}");
    server.run().await.map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(())
}
