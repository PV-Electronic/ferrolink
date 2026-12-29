//! Owned by T-020 (bodies only): the session contract (C8).

use std::fmt;
use std::sync::Arc;

use ferrolink_core::model::{CertPin, Protocol, ResolvedSettings};
use ferrolink_secrets::Credentials;
use ferrolink_transport::{PresentedCert, TlsInfo, TrustDecision};

/// A rectangle in remote pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    /// Left edge.
    pub x: u16,
    /// Top edge.
    pub y: u16,
    /// Width.
    pub w: u16,
    /// Height.
    pub h: u16,
}

/// RGBA8, row-major, width*height*4 bytes. Shared with the UI; UI copies dirty rects to the GPU.
pub struct Framebuffer {
    /// Width in px.
    pub width: u16,
    /// Height in px.
    pub height: u16,
    /// Pixel data.
    pub pixels: Vec<u8>,
}

/// Mouse buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    /// Primary button.
    Left,
    /// Secondary button.
    Right,
    /// Wheel button.
    Middle,
    /// First side button.
    X1,
    /// Second side button.
    X2,
}

/// Local input forwarded to the server.
///
/// `Debug` prints the variant name only, so that a log can never rebuild typed text.
#[derive(Clone, PartialEq)]
pub enum InputEvent {
    /// Scancode key event.
    Key {
        scancode: u16,
        extended: bool,
        down: bool,
    },
    /// Unicode key event.
    Unicode { ch: char, down: bool },
    /// Pointer movement.
    MouseMove { x: u16, y: u16 },
    /// Button press or release.
    MouseButton {
        button: MouseButton,
        down: bool,
        x: u16,
        y: u16,
    },
    /// In WHEEL_DELTA units (120 per notch).
    Wheel { delta_x: i16, delta_y: i16 },
    /// Sent on focus loss.
    ReleaseAllKeys,
    /// Pause/Break: it needs the E1 prefix, which `Key` cannot express.
    Pause,
}

impl fmt::Debug for InputEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Key { .. } => "Key",
            Self::Unicode { .. } => "Unicode",
            Self::MouseMove { .. } => "MouseMove",
            Self::MouseButton { .. } => "MouseButton",
            Self::Wheel { .. } => "Wheel",
            Self::ReleaseAllKeys => "ReleaseAllKeys",
            Self::Pause => "Pause",
        })
    }
}

/// Commands from the UI to the session task.
pub enum SessionCommand {
    /// Input events in order.
    Input(Vec<InputEvent>),
    /// New remote size and scale.
    Resize {
        width: u16,
        height: u16,
        scale_percent: u16,
    },
    /// Send Ctrl+Alt+Del.
    SendCtrlAltDel,
    /// The local clipboard changed.
    ClipboardLocalText(String),
    /// Turns clipboard redirection on or off.
    SetClipboardEnabled(bool),
    /// Answer to `SessionEvent::TrustRequired`.
    CertDecision(TrustDecision),
    /// End the session.
    Disconnect,
}

/// Security properties of an established session.
#[derive(Debug, Clone, PartialEq)]
pub struct SecurityInfo {
    /// TLS parameters.
    pub tls: TlsInfo,
    /// Whether NLA was used.
    pub nla: bool,
    /// "NTLM" or "Kerberos".
    pub auth: String,
    /// `Some` when the session runs on Standard RDP Security (RC4) instead of TLS: then `tls`
    /// is `TlsInfo::default()` and `nla` is false. The UI must show the session as not secure.
    pub legacy: Option<ferrolink_transport::rdpsec::Info>,
}

/// Why a session ended.
#[derive(Debug, Clone, PartialEq)]
pub enum DisconnectReason {
    /// The user asked for it.
    User,
    /// The remote user logged off.
    Logoff,
    /// The server closed the session.
    ServerClosed(String),
    /// Network failure.
    Network(String),
    /// Authentication failed.
    AuthFailed(String),
    /// The certificate was rejected.
    CertRejected,
    /// Post-quantum policy could not be met.
    PqRequired,
    /// Protocol error.
    Protocol(String),
    /// The server only supports Standard RDP Security and `SessionConfig::legacy_security` was
    /// false. Nothing was sent but the X.224 request. The UI may offer the warning dialog and,
    /// after confirmation, connect again with `legacy_security: true`.
    LegacySecurityRequired,
}

/// Events from the session task to the UI.
pub enum SessionEvent {
    /// "dns", "tcp", "tls", "nla", "licensing", "capabilities".
    Stage(&'static str),
    /// Sent after the TLS handshake when `CertCheck == Untrusted`; the session waits (no timeout
    /// on our side) for `SessionCommand::CertDecision` before starting CredSSP.
    /// Sent for an untrusted certificate, and whenever a pin exists and the certificate differs from it, even if the system trusts it (owner decision 2026-12-14).
    TrustRequired {
        cert: PresentedCert,
        old_pin: Option<CertPin>,
    },
    /// The active stage started.
    Connected {
        security: SecurityInfo,
        width: u16,
        height: u16,
    },
    /// Read the pixels from `SessionHandle::framebuffer`.
    FrameUpdated { dirty: Vec<Rect> },
    /// The remote desktop size changed.
    Resized { width: u16, height: u16 },
    /// The server supports display control; until then the UI uses smart sizing.
    ResizeAvailable,
    /// New remote pointer image.
    PointerShape {
        width: u16,
        height: u16,
        hotspot: (u16, u16),
        rgba: Vec<u8>,
    },
    /// Hide the pointer.
    PointerHidden,
    /// Use the local default pointer.
    PointerDefault,
    /// Text copied on the server.
    RemoteClipboardText(String),
    /// Measured round-trip time.
    Rtt(std::time::Duration),
    /// A new pin was accepted; the caller stores it.
    CertificatePinned(CertPin),
    /// The session ended.
    Disconnected(DisconnectReason),
}

/// Everything needed to start a session.
pub struct SessionConfig {
    /// Server host.
    pub host: String,
    /// Server port.
    pub port: u16,
    /// Resolved settings.
    pub settings: ResolvedSettings,
    /// Logon credentials.
    pub credentials: Credentials,
    /// Pinned certificate.
    pub cert_pin: Option<CertPin>,
    /// Local hostname truncated to 15 chars.
    pub client_name: String,
    /// Physical px.
    pub initial_size: (u16, u16),
    /// Desktop scale factor.
    pub scale_percent: u16,
    /// Windows KLID, e.g. 0x0409 en-US, 0x0407 de-DE.
    pub keyboard_layout: u32,
    /// Called after every event push.
    pub wake_ui: Arc<dyn Fn() + Send + Sync>,
    /// Refuse a server without NLA. The app always sets `true`; only the xrdp test sets `false`.
    pub require_nla: bool,
    /// Allow Standard RDP Security (RC4) when the server offers nothing else. The app sets it
    /// only when `settings.legacy_security` is on AND the user confirmed the warning for this
    /// connect. Default false; a session never falls back to it silently.
    pub legacy_security: bool,
    /// Use the system's TLS library, which also offers older (CBC) encryption. Set only from
    /// the connection's own switch. Default false.
    pub older_tls: bool,
    /// Remote protocol. The RDP engine ignores it; a VNC session is started by `ferrolink-vnc`.
    pub protocol: Protocol,
}

/// The UI's side of a running session.
pub struct SessionHandle {
    /// Commands to the session.
    pub commands: tokio::sync::mpsc::UnboundedSender<SessionCommand>,
    /// Events from the session.
    pub events: crossbeam_channel::Receiver<SessionEvent>,
    /// Current remote image.
    pub framebuffer: Arc<parking_lot::Mutex<Framebuffer>>,
}

/// Starts the session and returns at once. Never blocks.
///
/// The session runs on its own thread with a current-thread Tokio runtime, not on `rt`: the
/// futures of IronRDP's connector and framed reader hold references across `.await` points
/// behind a GAT, and rustc 1.100 cannot prove them `Send` ("implementation of `Send` is not
/// general enough"), so they cannot be spawned with `Handle::spawn`. IronRDP's own client does
/// the same. `rt` is therefore unused; the parameter stays for the contract.
pub fn spawn_session(cfg: SessionConfig, _rt: &tokio::runtime::Handle) -> SessionHandle {
    let (commands, command_rx) = tokio::sync::mpsc::unbounded_channel();
    let (event_tx, events) = crossbeam_channel::unbounded();
    let framebuffer = Arc::new(parking_lot::Mutex::new(Framebuffer::new(
        cfg.initial_size.0,
        cfg.initial_size.1,
    )));
    let out = crate::engine::Emitter::new(event_tx, Arc::clone(&cfg.wake_ui));
    let task_out = out.clone();
    let task_fb = Arc::clone(&framebuffer);
    let started = std::thread::Builder::new()
        .name("ferrolink-session".to_owned())
        .spawn(move || {
            match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => {
                    runtime.block_on(crate::engine::run(cfg, command_rx, task_out, task_fb))
                }
                Err(error) => task_out.emit(SessionEvent::Disconnected(DisconnectReason::Network(
                    format!("cannot start the session runtime: {error}"),
                ))),
            }
        });
    if let Err(error) = started {
        out.emit(SessionEvent::Disconnected(DisconnectReason::Network(
            format!("cannot start the session thread: {error}"),
        )));
    }
    SessionHandle {
        commands,
        events,
        framebuffer,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_event_debug_shows_variant_name_only() {
        let button = InputEvent::MouseButton {
            button: MouseButton::Left,
            down: true,
            x: 4711,
            y: 4712,
        };
        let cases = [
            (
                InputEvent::Key {
                    scancode: 4711,
                    extended: true,
                    down: true,
                },
                "Key",
            ),
            (
                InputEvent::Unicode {
                    ch: 'q',
                    down: true,
                },
                "Unicode",
            ),
            (InputEvent::MouseMove { x: 4711, y: 4712 }, "MouseMove"),
            (button, "MouseButton"),
            (
                InputEvent::Wheel {
                    delta_x: 4711,
                    delta_y: 4712,
                },
                "Wheel",
            ),
            (InputEvent::ReleaseAllKeys, "ReleaseAllKeys"),
            (InputEvent::Pause, "Pause"),
        ];
        for (event, name) in cases {
            assert_eq!(format!("{event:?}"), name);
            assert_eq!(format!("{event:#?}"), name);
        }
    }
}
