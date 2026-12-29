//! Owned by T-029: session state machine.
//!
//! The `Controller` decides what happens to a session: whether to ask for credentials, when to
//! start the engine, how to answer certificate questions, what to persist after a connect and
//! which exit code the process ends with. It has no egui and no winit in it: the outside world
//! is the [`Ports`] trait (the engine, the window, the clipboard), so the whole flow runs in
//! tests against `testing::FakeSession`.
//!
//! Phases: `Starting -> NeedCredentials -> Connecting -> CertPrompt -> Connected ->
//! Disconnected` (a failed sign-in goes back to `NeedCredentials`; a server that offers only
//! Standard RDP Security passes through `LegacyPrompt`).
//!
//! Secrets: the controller keeps the credentials of the current connection in memory (a
//! `SecretString` inside `Credentials`) for the save bar and for reconnects. Nothing here logs
//! credentials, clipboard text, key codes or IronRDP types; log lines carry variant names only.

use super::cert_dialog::printable;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ferrolink_core::display;
use ferrolink_core::model::{
    CertPin, ClipboardMode, ConnectResult, Connection, DisplayMode, ProfileId, Protocol,
    RecentEntry, ResolvedSettings,
};
use ferrolink_core::store::{PanelState, Store};
use ferrolink_secrets::{Credentials, SecretKey, SecretStore};
use ferrolink_session::api::{
    DisconnectReason, InputEvent, MouseButton, Rect, SecurityInfo, SessionCommand, SessionConfig,
    SessionEvent,
};
use ferrolink_transport::{PresentedCert, TrustDecision};

use super::keymap;
use super::overlay::{ToolbarAction, ToolbarInfo};
use super::save_bar::{CredentialOffer, SaveChoice};
use super::vnc_start::is_loopback;
use crate::api::SessionWindowDeps;

/// How often the local clipboard is read while the window has focus.
pub const CLIPBOARD_POLL: Duration = Duration::from_millis(500);
/// Longest `client_name` the protocol allows, in characters.
const CLIENT_NAME_MAX: usize = 15;
/// Events handled per `pump` call, so a flood of frames cannot starve the window.
const PUMP_LIMIT: usize = 1024;
/// Shown above the prompt when stored credentials failed.
pub const SAVED_REJECTED: &str = "Saved credentials were rejected";
/// Shown above the prompt when typed credentials failed.
pub const TYPED_REJECTED: &str = "Sign-in failed. Check the user name, domain and password";
/// Error bar text when the password could not be written to the keychain.
pub const SAVE_FAILED: &str = "Could not save the password. You will be asked again next time.";
/// Error bar text when the "never save for this host" choice could not be written.
pub const NEVER_SAVE_FAILED: &str = "Could not remember your choice for this server.";

/// What the controller is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Waiting for the window to report its size.
    Starting,
    /// The credential prompt is open.
    NeedCredentials,
    /// The engine is connecting.
    Connecting,
    /// The certificate dialog is open; the engine waits for the answer.
    CertPrompt,
    /// The Standard RDP Security warning is open.
    LegacyPrompt,
    /// The "not encrypted" warning for a VNC connection is open; nothing has been sent yet.
    VncPrompt,
    /// The session is up.
    Connected,
    /// The session ended; a bar explains why, or the window is closing.
    Disconnected,
}

/// A change the controller asks of the window, applied on the event loop thread.
#[derive(Debug, Clone, PartialEq)]
pub enum WindowOp {
    /// Rectangles of the framebuffer that changed.
    Dirty(Vec<Rect>),
    /// The remote desktop has this size.
    RemoteSize(u16, u16),
    /// Remote pointer image.
    Cursor {
        /// Width in px.
        width: u16,
        /// Height in px.
        height: u16,
        /// Hotspot in px.
        hotspot: (u16, u16),
        /// RGBA pixels.
        rgba: Vec<u8>,
    },
    /// Hide the local pointer.
    HideCursor,
    /// Show the system arrow.
    DefaultCursor,
    /// Smart sizing on or off.
    SmartSizing(bool),
    /// Toggle full screen.
    ToggleFullscreen,
    /// Window title. The window cannot change its title yet (see the T-029 hand-off), so the
    /// live ports ignore this.
    Title(String),
    /// Draw another frame.
    Repaint,
    /// Close the window and end the program.
    Close,
}

/// The controller's view of the outside world.
pub trait Ports {
    /// Starts a session with `config`; replaces a previous one.
    fn start(&mut self, config: SessionConfig);
    /// Sends a command to the running session. Ignored when there is none.
    fn send(&mut self, command: SessionCommand);
    /// The next event of the running session, if one is waiting.
    fn try_event(&mut self) -> Option<SessionEvent>;
    /// Changes the window.
    fn window(&mut self, op: WindowOp);
    /// A closure the session calls after each event push; wakes the window.
    fn waker(&self) -> Arc<dyn Fn() + Send + Sync>;
    /// The text on the local clipboard, if any.
    fn clipboard_get(&mut self) -> Option<String>;
    /// Puts text on the local clipboard.
    fn clipboard_set(&mut self, text: String);
    /// Called once when the program ends: wait briefly for the session to say goodbye.
    fn finish(&mut self) {}
}

/// Window size and scale as the window reports them.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Client {
    logical: (u32, u32),
    scale: f32,
}

/// Where the credentials of the connection came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredSource {
    /// Typed in the prompt.
    Prompted,
    /// Read from the secret store.
    Stored,
}

/// An explanation shown in the bar after a session ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// What happened.
    pub text: String,
    /// Whether the "Reconnect" button is offered.
    pub can_reconnect: bool,
}

/// Remembers which keys and mouse buttons were forwarded as pressed, so they can be released
/// when the window stops forwarding input (an egui text field takes the keyboard, a dialog
/// opens, the window loses focus). A release that egui swallowed would leave the key stuck on
/// the server.
#[derive(Debug, Default)]
pub struct PressTracker {
    keys: Vec<(u16, bool)>,
    chars: Vec<char>,
    buttons: Vec<MouseButton>,
}

impl PressTracker {
    /// Records the presses and releases in `events`.
    pub fn track(&mut self, events: &[InputEvent]) {
        for event in events {
            match event {
                InputEvent::Key {
                    scancode,
                    extended,
                    down,
                } => toggle(&mut self.keys, (*scancode, *extended), *down),
                InputEvent::Unicode { ch, down } => toggle(&mut self.chars, *ch, *down),
                InputEvent::MouseButton { button, down, .. } => {
                    toggle(&mut self.buttons, *button, *down);
                }
                InputEvent::ReleaseAllKeys => self.clear(),
                _ => {}
            }
        }
    }

    /// Whether something is held.
    pub fn any(&self) -> bool {
        !(self.keys.is_empty() && self.chars.is_empty() && self.buttons.is_empty())
    }

    /// Forgets everything (the server was told to release it).
    pub fn clear(&mut self) {
        self.keys.clear();
        self.chars.clear();
        self.buttons.clear();
    }
}

fn toggle<T: PartialEq>(held: &mut Vec<T>, item: T, down: bool) {
    held.retain(|h| *h != item);
    if down {
        held.push(item);
    }
}

/// Exit code for the way a session ended (00-overview section 4). `connected` says whether the
/// session was up before it ended: a server that closes a running session is a normal end.
pub fn exit_code(reason: &DisconnectReason, connected: bool) -> i32 {
    match reason {
        DisconnectReason::User | DisconnectReason::Logoff => 0,
        DisconnectReason::ServerClosed(_) if connected => 0,
        DisconnectReason::AuthFailed(_) => 3,
        DisconnectReason::CertRejected => 6,
        DisconnectReason::ServerClosed(_)
        | DisconnectReason::Network(_)
        | DisconnectReason::PqRequired
        | DisconnectReason::Protocol(_)
        | DisconnectReason::LegacySecurityRequired => 4,
    }
}

/// Longest technical detail shown and logged.
const DETAIL_MAX: usize = 300;

/// The text of the bar shown for a reason of a session of `protocol`; `None` when the window
/// just closes.
pub fn describe(reason: &DisconnectReason, protocol: Protocol) -> Option<String> {
    let text = match reason {
        DisconnectReason::User | DisconnectReason::Logoff | DisconnectReason::CertRejected => {
            return None
        }
        DisconnectReason::ServerClosed(_) => "The server closed the connection",
        DisconnectReason::Network(detail) if detail.starts_with("dns lookup failed") => {
            "The host name was not found. Check the spelling, DNS or VPN"
        }
        DisconnectReason::Network(_) => "The connection was lost or could not be made",
        DisconnectReason::AuthFailed(_) if protocol == Protocol::Vnc => {
            "Sign-in failed. Check the account name and password of the Mac, and that Screen \
             Sharing on the Mac allows this account."
        }
        DisconnectReason::AuthFailed(_) => "Sign-in failed",
        DisconnectReason::PqRequired => {
            "The server does not support the post-quantum key exchange this connection requires"
        }
        DisconnectReason::Protocol(detail)
            if detail.starts_with("tls: server ended the handshake") =>
        {
            "The server ended the connection while encryption was being set up. Usually it \
             supports only older encryption. You can edit the connection and turn on \
             \"Allow older TLS encryption\". Your password was not sent"
        }
        DisconnectReason::Protocol(detail) if detail.starts_with("tls: ") => {
            "The secure (TLS) connection could not be set up. Your password was not sent"
        }
        DisconnectReason::Protocol(_) => "The server sent data FerroLink could not process",
        DisconnectReason::LegacySecurityRequired => {
            "This server offers only Standard RDP Security. Edit the connection, turn \
             on \"Allow old, insecure RDP security\" (in quick connect, \
             tick the box under the field), then connect again"
        }
    };
    Some(match error_detail(reason) {
        Some(detail) => format!("{text}\nDetails: {detail}"),
        None => text.to_owned(),
    })
}

/// The technical cause, for the error bar and the log: one printable line of limited length.
/// It comes from the network and protocol libraries or the server and never holds a password.
fn error_detail(reason: &DisconnectReason) -> Option<String> {
    let detail = match reason {
        DisconnectReason::ServerClosed(detail)
        | DisconnectReason::Network(detail)
        | DisconnectReason::AuthFailed(detail)
        | DisconnectReason::Protocol(detail) => detail,
        _ => return None,
    };
    let mut line: String = printable(detail).trim().chars().take(DETAIL_MAX).collect();
    if line.len() < printable(detail).trim().len() {
        line.push('\u{2026}');
    }
    (!line.is_empty()).then_some(line)
}

/// A variant name for logs (the payloads may hold server text).
fn reason_name(reason: &DisconnectReason) -> &'static str {
    match reason {
        DisconnectReason::User => "user",
        DisconnectReason::Logoff => "logoff",
        DisconnectReason::ServerClosed(_) => "server_closed",
        DisconnectReason::Network(_) => "network",
        DisconnectReason::AuthFailed(_) => "auth_failed",
        DisconnectReason::CertRejected => "cert_rejected",
        DisconnectReason::PqRequired => "pq_required",
        DisconnectReason::Protocol(_) => "protocol",
        DisconnectReason::LegacySecurityRequired => "legacy_security_required",
    }
}

/// The local host name cut to the 15 characters the protocol allows.
pub fn client_name_from(host: &str) -> String {
    let name: String = host.trim().chars().take(CLIENT_NAME_MAX).collect();
    if name.is_empty() {
        "FerroLink".to_owned()
    } else {
        name
    }
}

/// Window title for a connection: `name: host (info)`. `info` is the security of the session
/// once known; an admin session adds "admin".
pub fn window_title(name: &str, host: &str, info: Option<&str>, admin: bool) -> String {
    let mut parts: Vec<&str> = info.into_iter().collect();
    if admin {
        parts.push("admin");
    }
    let detail = if parts.is_empty() {
        String::new()
    } else {
        format!(" ({})", parts.join(", "))
    };
    if host.trim().is_empty() || host == name {
        format!("{name}{detail}")
    } else {
        format!("{name}: {host}{detail}")
    }
}

/// Equal ignoring ASCII case; a missing text equals an empty one.
fn same_text(a: Option<&str>, b: Option<&str>) -> bool {
    a.unwrap_or("").eq_ignore_ascii_case(b.unwrap_or(""))
}

fn hash_text(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// The session controller. See the module docs.
pub struct Controller {
    ports: Box<dyn Ports>,
    store: Store,
    secrets: Arc<dyn SecretStore>,
    connection: Connection,
    settings: ResolvedSettings,
    public_mode: bool,
    start_fullscreen: bool,

    phase: Phase,
    client: Option<Client>,
    scale_percent: u16,
    smart: bool,
    smart_sent: Option<bool>,
    clipboard_on: bool,
    resize_available: bool,
    last_resize: Option<((u16, u16), u16)>,

    creds: Option<Credentials>,
    source: CredSource,
    prompt_error: Option<String>,
    prompt_prefill: (String, String),
    prompt_serial: u32,
    pending_trust: Option<(PresentedCert, Option<CertPin>)>,
    pending_pin: Option<CertPin>,
    legacy_confirmed: bool,
    /// The VNC "not encrypted" warning was accepted for this window.
    vnc_confirmed: bool,
    save_offer: bool,
    /// The shared credential whose password was refused last; cleared by an attempt that does
    /// not concern it.
    refused_profile: Option<ProfileId>,
    /// The shared credential the current stored login came from, if any.
    attempt_profile: Option<ProfileId>,
    /// The update offer shown with the save bar; only set while `save_offer` is.
    update_offer: Option<CredentialOffer>,
    notice: Option<Notice>,
    save_error: Option<String>,

    stage: &'static str,
    security: Option<SecurityInfo>,
    rtt: Option<Duration>,
    session_up: bool,
    exit: i32,
    tracker: PressTracker,
    last_poll: Option<Instant>,
    last_clip: Option<u64>,
}

impl Controller {
    /// A controller for one connection. Nothing starts until the window reports its size
    /// (`on_resize`).
    pub fn new(deps: SessionWindowDeps, ports: Box<dyn Ports>) -> Self {
        let SessionWindowDeps {
            store,
            secrets,
            connection,
            settings,
            public_mode,
            start_fullscreen,
        } = deps;
        let fixed = matches!(settings.display, DisplayMode::Fixed { .. });
        Self {
            ports,
            store,
            secrets,
            smart: settings.smart_sizing || fixed,
            smart_sent: None,
            clipboard_on: settings.clipboard != ClipboardMode::Off,
            connection,
            settings,
            public_mode,
            start_fullscreen,
            phase: Phase::Starting,
            client: None,
            scale_percent: 100,
            resize_available: false,
            last_resize: None,
            creds: None,
            source: CredSource::Prompted,
            prompt_error: None,
            prompt_prefill: (String::new(), String::new()),
            prompt_serial: 0,
            pending_trust: None,
            pending_pin: None,
            legacy_confirmed: false,
            vnc_confirmed: false,
            save_offer: false,
            refused_profile: None,
            attempt_profile: None,
            update_offer: None,
            notice: None,
            save_error: None,
            stage: "",
            security: None,
            rtt: None,
            session_up: false,
            exit: 0,
            tracker: PressTracker::default(),
            last_poll: None,
            last_clip: None,
        }
    }

    // ----- read access for the overlay -----

    /// Current phase.
    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// The exit code the process should end with.
    pub fn exit_code(&self) -> i32 {
        self.exit
    }

    /// The connection being opened.
    pub fn connection(&self) -> &Connection {
        &self.connection
    }

    /// The store, for tests and the hand-off checks.
    pub fn store(&self) -> &Store {
        &self.store
    }

    /// What the launcher may keep for the next session of this connection: the credentials
    /// that just worked. `None` in public mode and when the user wants to be asked.
    pub fn handoff(&self) -> Option<(ferrolink_core::model::ConnectionId, Credentials)> {
        if self.public_mode
            || self.settings.prompt_for_credentials
            || self.phase != Phase::Connected
        {
            return None;
        }
        let creds = self.creds.clone()?;
        Some((self.connection.id, creds))
    }

    /// Window title for the current phase.
    pub fn title(&self) -> String {
        if self.phase == Phase::Disconnected {
            return format!("Disconnected \u{2014} {}", self.connection.name);
        }
        let info = self.security.as_ref().map(|s| self.badge_for(s).0);
        window_title(
            &self.connection.name,
            &self.connection.host,
            info.as_deref(),
            self.settings.admin_session,
        )
    }

    /// Badge text and colour for a running session; VNC is never shown as secure.
    pub fn badge_for(&self, security: &SecurityInfo) -> (String, crate::widgets::BadgeKind) {
        if self.is_vnc() {
            return crate::session::overlay::vnc_badge();
        }
        crate::session::overlay::security_badge(security)
    }

    /// Error text for the credential prompt.
    pub fn prompt_error(&self) -> Option<&str> {
        self.prompt_error.as_deref()
    }

    /// User name and domain to pre-fill the prompt with.
    pub fn prompt_prefill(&self) -> (&str, &str) {
        (&self.prompt_prefill.0, &self.prompt_prefill.1)
    }

    /// Counts how often the prompt was opened; the overlay builds a fresh prompt when it changes.
    pub fn prompt_serial(&self) -> u32 {
        self.prompt_serial
    }

    /// The certificate the dialog is about.
    pub fn trust_request(&self) -> Option<(&PresentedCert, Option<&CertPin>)> {
        self.pending_trust
            .as_ref()
            .map(|(cert, pin)| (cert, pin.as_ref()))
    }

    /// Whether the save bar is shown.
    pub fn save_offer(&self) -> bool {
        self.save_offer
    }

    /// The shared credential the save bar offers to update, if it is shown in place of the
    /// plain save offer.
    pub fn credential_offer(&self) -> Option<&CredentialOffer> {
        self.update_offer.as_ref()
    }

    /// Where the credentials of this connection came from.
    pub fn cred_source(&self) -> CredSource {
        self.source
    }

    /// The bar explaining why the session ended.
    pub fn notice(&self) -> Option<&Notice> {
        self.notice.as_ref()
    }

    /// The error bar for a failed save, until the user closes it.
    pub fn save_error(&self) -> Option<&str> {
        self.save_error.as_deref()
    }

    /// The "Close" button of the save error bar.
    pub fn dismiss_save_error(&mut self) {
        self.save_error = None;
    }

    /// The action panel as stored; `None` in public mode, where nothing is read or written.
    pub fn panel_state(&self) -> Option<PanelState> {
        (!self.public_mode).then(|| self.store.state().session_panel)
    }

    /// Stores the action panel if it differs from the stored state. Returns whether it wrote.
    /// Public mode writes nothing; a failed write is only logged.
    pub fn save_panel(&mut self, panel: PanelState) -> bool {
        if self.public_mode || self.store.state().session_panel == panel {
            return false;
        }
        match self.store.set_session_panel(panel) {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!(%error, "could not save the action panel");
                false
            }
        }
    }

    /// Smart sizing changes the picture only when the server can resize and the size is not
    /// fixed (`effective_smart` ignores the switch in the other cases).
    pub fn smart_available(&self) -> bool {
        self.resize_available && !matches!(self.settings.display, DisplayMode::Fixed { .. })
    }

    /// The zoom buttons work when the server can change the screen size.
    pub fn zoom_available(&self) -> bool {
        self.resize_available
    }

    /// Security of the running session.
    pub fn security(&self) -> Option<&SecurityInfo> {
        self.security.as_ref()
    }

    /// The connection step, for the status line while connecting.
    pub fn stage(&self) -> &'static str {
        self.stage
    }

    /// Whether the window should draw the image scaled to fit. Until the server supports
    /// resizing (and for a fixed size) the image is always scaled.
    pub fn effective_smart(&self) -> bool {
        self.smart
            || !self.resize_available
            || matches!(self.settings.display, DisplayMode::Fixed { .. })
    }

    /// What the toolbar shows.
    pub fn toolbar_info(&self, fullscreen: bool) -> ToolbarInfo {
        ToolbarInfo {
            security: self.security.clone(),
            rtt: self.rtt,
            clipboard_on: self.clipboard_on,
            fullscreen,
            smart_sizing: self.effective_smart(),
            scale_percent: self.scale_percent,
            smart_available: self.smart_available(),
            zoom_available: self.zoom_available(),
            vnc: self.is_vnc(),
        }
    }

    /// Whether clipboard text should be polled now (connected and sharing).
    pub fn wants_clipboard_poll(&self) -> bool {
        self.phase == Phase::Connected && self.clipboard_on
    }

    // ----- window callbacks -----

    /// The window reported its client size (logical px) and scale factor.
    pub fn on_resize(&mut self, logical: (u32, u32), scale: f32) {
        let first = self.client.is_none();
        self.client = Some(Client { logical, scale });
        if first {
            self.scale_percent = self
                .settings
                .remote_scale_percent
                .unwrap_or_else(|| display::default_remote_scale(scale));
            if self.start_fullscreen {
                self.ports.window(WindowOp::ToggleFullscreen);
            }
            self.begin();
        } else {
            self.send_resize_if_needed();
        }
    }

    /// Keyboard and mouse input from the window. Only a connected session takes input.
    pub fn on_input(&mut self, events: Vec<InputEvent>) {
        if self.phase != Phase::Connected {
            return;
        }
        self.tracker.track(&events);
        self.ports.send(SessionCommand::Input(events));
    }

    /// The window lost focus: nothing may stay pressed on the server.
    pub fn on_focus_lost(&mut self) {
        if self.phase == Phase::Connected {
            self.release_all();
        }
    }

    /// Releases every key and button the server may still think is down. Call it when the
    /// window stops forwarding input (an egui text field has the keyboard, a dialog opened):
    /// the release events the window drops then would leave keys stuck.
    pub fn release_held(&mut self) {
        if self.phase == Phase::Connected && self.tracker.any() {
            self.release_all();
        }
    }

    fn release_all(&mut self) {
        self.tracker.clear();
        self.ports
            .send(SessionCommand::Input(vec![InputEvent::ReleaseAllKeys]));
    }

    /// The window was closed: end the session politely. The exit code stays as it is.
    pub fn on_close(&mut self) {
        if self.session_running() {
            self.ports.send(SessionCommand::Disconnect);
        }
    }

    /// The "Close" button of the session-ended bar, and Cancel or Esc while connecting.
    pub fn request_close(&mut self) {
        self.ports.window(WindowOp::Close);
    }

    /// Called as the program ends.
    pub fn finish(&mut self) {
        self.on_close();
        self.ports.finish();
    }

    fn session_running(&self) -> bool {
        matches!(
            self.phase,
            Phase::Connecting | Phase::CertPrompt | Phase::Connected
        )
    }

    // ----- starting -----

    fn begin(&mut self) {
        if self.vnc_warning_pending() {
            self.open_vnc_warning();
            return;
        }
        // A new attempt has refused nothing yet; a refusal sets the marker again.
        self.refused_profile = None;
        if let Some((creds, profile)) = self.stored_credentials() {
            self.creds = Some(creds);
            self.source = CredSource::Stored;
            self.attempt_profile = profile;
            self.connect();
        } else {
            self.prompt_prefill = (
                self.settings.username.clone().unwrap_or_default(),
                self.settings.domain.clone().unwrap_or_default(),
            );
            self.open_prompt(None);
        }
    }

    fn open_prompt(&mut self, error: Option<&str>) {
        self.creds = None;
        self.prompt_error = error.map(str::to_owned);
        self.prompt_serial = self.prompt_serial.wrapping_add(1);
        self.phase = Phase::NeedCredentials;
        self.ports.window(WindowOp::Repaint);
    }

    /// Stored credentials are used if and only if the connection does not ask for them and
    /// this is not a public computer. The connection's own saved password wins; otherwise the
    /// credential the store resolves for it (its own, else the nearest folder's default). The
    /// shared credential is returned with the password, `None` for the connection's own.
    fn stored_credentials(&self) -> Option<(Credentials, Option<ProfileId>)> {
        if self.settings.prompt_for_credentials || self.public_mode {
            return None;
        }
        let mut keys = vec![(SecretKey::Connection(self.connection.id), None)];
        if let Some(profile) = self.store.login_for(&self.connection) {
            keys.push((SecretKey::Profile(profile), Some(profile)));
        }
        for (key, owner) in keys {
            match self.secrets.get(&key) {
                Ok(Some(found)) if !found.username.is_empty() => return Some((found, owner)),
                Ok(_) => {}
                Err(_) => tracing::warn!("the credential store could not be read"),
            }
        }
        None
    }

    fn connect(&mut self) {
        let (Some(client), Some(creds)) = (self.client, self.creds.clone()) else {
            return;
        };
        if self.vnc_warning_pending() {
            self.open_vnc_warning();
            return;
        }
        let config = self.build_config(creds, client);
        self.last_resize = Some((config.initial_size, config.scale_percent));
        self.phase = Phase::Connecting;
        self.session_up = false;
        // A new attempt has no outcome yet: a cancel now exits with 0.
        self.exit = 0;
        self.stage = "";
        self.security = None;
        self.rtt = None;
        self.notice = None;
        self.resize_available = false;
        self.smart_sent = None;
        self.pending_trust = None;
        self.sync_smart();
        self.ports.start(config);
        let title = self.title();
        self.ports.window(WindowOp::Title(title));
    }

    /// The protocol of this connection.
    pub fn protocol(&self) -> Protocol {
        self.connection.protocol
    }

    /// True for a VNC connection.
    pub fn is_vnc(&self) -> bool {
        self.protocol() == Protocol::Vnc
    }

    /// The TCP port of this session: the VNC port for VNC, else the resolved RDP port.
    fn server_port(&self) -> u16 {
        if self.is_vnc() {
            self.connection.vnc_port()
        } else {
            self.settings.port
        }
    }

    /// True when a VNC connection must show the warning before anything is sent: the connection
    /// does not switch it off and the host is not this computer (an SSH tunnel to localhost).
    fn vnc_warning_pending(&self) -> bool {
        self.is_vnc()
            && !self.vnc_confirmed
            && !self.connection.vnc_without_warning
            && !is_loopback(&self.connection.host)
    }

    fn open_vnc_warning(&mut self) {
        self.phase = Phase::VncPrompt;
        self.ports.window(WindowOp::Repaint);
    }

    /// The "not encrypted" warning was answered (`true` = connect anyway). Cancel starts nothing.
    pub fn decide_vnc(&mut self, connect_anyway: bool) {
        if self.phase != Phase::VncPrompt {
            return;
        }
        if !connect_anyway {
            self.phase = Phase::Disconnected;
            self.ports.window(WindowOp::Close);
            return;
        }
        self.vnc_confirmed = true;
        if self.creds.is_some() {
            self.connect();
        } else {
            self.begin();
        }
    }

    fn build_config(&self, credentials: Credentials, client: Client) -> SessionConfig {
        SessionConfig {
            host: self.connection.host.clone(),
            port: self.server_port(),
            protocol: self.protocol(),
            settings: self.settings.clone(),
            credentials,
            cert_pin: self.connection.cert_pin.clone(),
            client_name: client_name_from(&gethostname::gethostname().to_string_lossy()),
            initial_size: self.desired_size(client),
            scale_percent: self.scale_percent,
            keyboard_layout: self
                .settings
                .keyboard_layout
                .unwrap_or_else(keymap::keyboard_layout_klid),
            wake_ui: self.ports.waker(),
            require_nla: true,
            // The owner's decision: the switch saved on this connection is the consent, without
            // a warning. Only the connection itself counts, never a default, a profile or a
            // .rdp file. Without it the warning dialog decides for one attempt.
            legacy_security: self.legacy_confirmed
                || self.connection.settings.legacy_security == Some(true),
            // Like legacy security, only the connection's own switch counts.
            older_tls: self.connection.settings.older_tls == Some(true),
        }
    }

    fn desired_size(&self, client: Client) -> (u16, u16) {
        match self.settings.display {
            DisplayMode::Fixed { width, height } => (width, height),
            _ => display::remote_size(client.logical, client.scale),
        }
    }

    // ----- answers from the user -----

    /// The credential prompt was submitted.
    pub fn submit_credentials(&mut self, creds: Credentials) {
        if self.phase != Phase::NeedCredentials {
            return;
        }
        // A typed sign-in for another user or domain is not about the refused credential.
        if self
            .refused_profile
            .is_some_and(|id| !self.matches_profile(id, &creds))
        {
            self.refused_profile = None;
        }
        self.creds = Some(creds);
        self.source = CredSource::Prompted;
        self.prompt_error = None;
        self.connect();
    }

    /// The credential prompt was cancelled: the window closes. The exit code stays 3 when a
    /// sign-in had failed before.
    pub fn cancel_prompt(&mut self) {
        if self.phase == Phase::NeedCredentials {
            self.phase = Phase::Disconnected;
            self.ports.window(WindowOp::Close);
        }
    }

    /// The certificate dialog was answered.
    pub fn decide_trust(&mut self, decision: TrustDecision) {
        if self.phase != Phase::CertPrompt {
            return;
        }
        self.pending_trust = None;
        self.phase = Phase::Connecting;
        self.ports.send(SessionCommand::CertDecision(decision));
    }

    /// The Standard RDP Security warning was answered (`true` = connect anyway).
    pub fn decide_legacy(&mut self, connect_anyway: bool) {
        if self.phase != Phase::LegacyPrompt {
            return;
        }
        if connect_anyway {
            self.legacy_confirmed = true;
            self.connect();
        } else {
            self.phase = Phase::Disconnected;
            self.ports.window(WindowOp::Close);
        }
    }

    /// The "Reconnect" button.
    pub fn reconnect(&mut self) {
        if self.phase != Phase::Disconnected {
            return;
        }
        self.legacy_confirmed = false;
        if self.creds.is_some() {
            self.connect();
        } else {
            self.begin();
        }
    }

    /// An answer in the save bar.
    pub fn on_save_choice(&mut self, choice: SaveChoice) {
        if !self.save_offer {
            return;
        }
        self.save_offer = false;
        let offer = self.update_offer.take();
        match choice {
            SaveChoice::UpdateCredential => {
                if let Some(offer) = offer {
                    self.store_creds(SecretKey::Profile(offer.id));
                }
            }
            SaveChoice::Save => self.store_creds(SecretKey::Connection(self.connection.id)),
            SaveChoice::NotNow => {}
            SaveChoice::NeverForHost => {
                if let Err(error) = self.store.add_never_save_host(&self.connection.host) {
                    tracing::warn!(%error, "could not remember the never-save choice");
                    self.save_error = Some(NEVER_SAVE_FAILED.to_owned());
                }
            }
        }
    }

    /// Writes the typed credentials under `key`. A failure is shown in the error bar.
    fn store_creds(&mut self, key: SecretKey) {
        let Some(creds) = &self.creds else { return };
        if self.secrets.set(&key, creds).is_err() {
            tracing::warn!("the credentials could not be saved");
            self.save_error = Some(SAVE_FAILED.to_owned());
        }
    }

    /// A toolbar button.
    pub fn on_toolbar(&mut self, action: ToolbarAction) {
        match action {
            ToolbarAction::CtrlAltDel => self.ports.send(SessionCommand::SendCtrlAltDel),
            ToolbarAction::ToggleClipboard => self.toggle_clipboard(),
            ToolbarAction::ToggleFullscreen => self.ports.window(WindowOp::ToggleFullscreen),
            ToolbarAction::ToggleSmartSizing => {
                if self.smart_available() {
                    self.smart = !self.effective_smart();
                    self.sync_smart();
                }
            }
            ToolbarAction::ScaleUp => self.change_scale(true),
            ToolbarAction::ScaleDown => self.change_scale(false),
            ToolbarAction::Disconnect => self.ports.send(SessionCommand::Disconnect),
            // The overlay opens the details window itself.
            ToolbarAction::ShowSecurityDetails => {}
        }
    }

    fn change_scale(&mut self, up: bool) {
        if !self.resize_available {
            return;
        }
        self.scale_percent = display::next_scale(self.scale_percent, up);
        self.send_resize_if_needed();
    }

    fn toggle_clipboard(&mut self) {
        self.clipboard_on = !self.clipboard_on;
        self.ports
            .send(SessionCommand::SetClipboardEnabled(self.clipboard_on));
        if self.clipboard_on {
            // Text copied while sharing was off is announced now: the engine only announces on
            // a local change (T-021 follow-up; works with the current engine).
            self.last_clip = None;
            self.announce_clipboard();
        }
    }

    // ----- window state sent out -----

    fn sync_smart(&mut self) {
        let smart = self.effective_smart();
        if self.smart_sent != Some(smart) {
            self.smart_sent = Some(smart);
            self.ports.window(WindowOp::SmartSizing(smart));
        }
    }

    fn send_resize_if_needed(&mut self) {
        let Some(client) = self.client else { return };
        // VNC has no resize request: the image is always scaled to the window.
        if self.phase != Phase::Connected || !self.resize_available || self.is_vnc() {
            return;
        }
        let want = (self.desired_size(client), self.scale_percent);
        if self.last_resize == Some(want) {
            return;
        }
        self.last_resize = Some(want);
        self.ports.send(SessionCommand::Resize {
            width: want.0 .0,
            height: want.0 .1,
            scale_percent: want.1,
        });
    }

    // ----- clipboard -----

    /// Reads the local clipboard at most every `CLIPBOARD_POLL` while `focused` and sends a
    /// change to the server.
    pub fn poll_clipboard(&mut self, now: Instant, focused: bool) {
        if !focused || !self.wants_clipboard_poll() {
            return;
        }
        if self
            .last_poll
            .is_some_and(|at| now.duration_since(at) < CLIPBOARD_POLL)
        {
            return;
        }
        self.last_poll = Some(now);
        self.announce_clipboard();
    }

    /// Sends the local text if it differs from what was sent last.
    fn announce_clipboard(&mut self) {
        let Some(text) = self.ports.clipboard_get().filter(|t| !t.is_empty()) else {
            return;
        };
        let hash = hash_text(&text);
        if self.last_clip == Some(hash) {
            return;
        }
        self.last_clip = Some(hash);
        self.ports.send(SessionCommand::ClipboardLocalText(text));
    }

    // ----- events from the engine -----

    /// Handles every waiting event of the engine.
    pub fn pump(&mut self) {
        for _ in 0..PUMP_LIMIT {
            let Some(event) = self.ports.try_event() else {
                return;
            };
            self.on_event(event);
        }
        self.ports.window(WindowOp::Repaint);
    }

    /// Handles one engine event.
    pub fn on_event(&mut self, event: SessionEvent) {
        match event {
            SessionEvent::Stage(stage) => self.stage = stage,
            SessionEvent::TrustRequired { cert, old_pin } => {
                self.pending_trust = Some((cert, old_pin));
                self.phase = Phase::CertPrompt;
                self.ports.window(WindowOp::Repaint);
            }
            SessionEvent::CertificatePinned(pin) => {
                // Used at once for a reconnect; written to the store after the connect.
                self.connection.cert_pin = Some(pin.clone());
                self.pending_pin = Some(pin);
            }
            SessionEvent::Connected {
                security,
                width,
                height,
            } => self.on_connected(security, (width, height)),
            SessionEvent::FrameUpdated { dirty } => self.ports.window(WindowOp::Dirty(dirty)),
            SessionEvent::Resized { width, height } => {
                self.ports.window(WindowOp::RemoteSize(width, height));
            }
            SessionEvent::ResizeAvailable => {
                self.resize_available = true;
                self.sync_smart();
                self.send_resize_if_needed();
            }
            SessionEvent::PointerShape {
                width,
                height,
                hotspot,
                rgba,
            } => self.ports.window(WindowOp::Cursor {
                width,
                height,
                hotspot,
                rgba,
            }),
            SessionEvent::PointerHidden => self.ports.window(WindowOp::HideCursor),
            SessionEvent::PointerDefault => self.ports.window(WindowOp::DefaultCursor),
            SessionEvent::RemoteClipboardText(text) => self.on_remote_text(text),
            SessionEvent::Rtt(rtt) => self.rtt = Some(rtt),
            SessionEvent::Disconnected(reason) => self.on_disconnected(reason),
        }
    }

    fn on_remote_text(&mut self, text: String) {
        if !self.clipboard_on {
            return;
        }
        // What we put there must not travel back as a "local change".
        self.last_clip = Some(hash_text(&text));
        self.ports.clipboard_set(text);
    }

    fn on_connected(&mut self, security: SecurityInfo, size: (u16, u16)) {
        tracing::info!("session connected");
        self.phase = Phase::Connected;
        self.session_up = true;
        self.exit = 0;
        self.security = Some(security);
        if self.is_vnc() && self.clipboard_on {
            // VNC starts with the clipboard off; the setting of the connection decides.
            self.ports.send(SessionCommand::SetClipboardEnabled(true));
        }
        self.last_clip = None;
        self.last_poll = None;
        self.notice = None;
        self.pending_trust = None;
        self.ports.window(WindowOp::RemoteSize(size.0, size.1));
        self.sync_smart();
        self.persist_after_connect();
        self.save_offer = self.should_offer_save();
        self.update_offer = if self.save_offer {
            self.update_offer_for()
        } else {
            None
        };
        let title = self.title();
        self.ports.window(WindowOp::Title(title));
    }

    fn should_offer_save(&self) -> bool {
        if self.public_mode || self.source != CredSource::Prompted || self.creds.is_none() {
            return false;
        }
        let host = &self.connection.host;
        !self
            .store
            .state()
            .never_save_hosts
            .iter()
            .any(|h| h.eq_ignore_ascii_case(host))
    }

    /// The shared credential to offer an update for: the one whose password was refused, when
    /// the typed user name and domain match it and it still exists.
    fn update_offer_for(&self) -> Option<CredentialOffer> {
        let id = self.refused_profile?;
        let creds = self.creds.as_ref()?;
        if self.source != CredSource::Prompted || !self.matches_profile(id, creds) {
            return None;
        }
        let profile = self.store.profiles().iter().find(|p| p.id == id)?;
        let usage = self.store.profile_usage(id);
        Some(CredentialOffer {
            id,
            name: profile.name.clone(),
            folders: usage.folders,
            connections: usage.connections,
        })
    }

    /// Whether the credential `id` exists and its user name and domain are those of `creds`,
    /// ignoring ASCII case.
    fn matches_profile(&self, id: ProfileId, creds: &Credentials) -> bool {
        let Some(profile) = self.store.profiles().iter().find(|p| p.id == id) else {
            return false;
        };
        same_text(profile.settings.username.as_deref(), Some(&creds.username))
            && same_text(profile.settings.domain.as_deref(), creds.domain.as_deref())
    }

    /// Saves a new host, applies the certificate pin and records the connect, in that order:
    /// the pin needs the connection to exist.
    fn persist_after_connect(&mut self) {
        if self.public_mode {
            self.pending_pin = None;
            return;
        }
        let id = self.connection.id;
        if self.store.get(id).is_none() {
            if let Err(error) = self.store.upsert_connection(self.connection.clone()) {
                tracing::warn!(%error, "could not save the connection");
            }
        }
        if let Some(pin) = self.pending_pin.take() {
            if let Err(error) = self.store.set_cert_pin(id, Some(pin)) {
                tracing::warn!(%error, "could not store the certificate pin");
            }
        }
        self.record(ConnectResult::Connected);
    }

    fn record(&mut self, result: ConnectResult) {
        if self.public_mode {
            return;
        }
        let known = self.store.get(self.connection.id).is_some();
        let entry = RecentEntry {
            connection_id: known.then_some(self.connection.id),
            host: self.connection.host.clone(),
            port: self.server_port(),
            at: chrono::Utc::now(),
            result,
        };
        if let Err(error) = self.store.record_recent(entry) {
            tracing::warn!(%error, "could not record the connection");
        }
    }

    fn on_disconnected(&mut self, reason: DisconnectReason) {
        match error_detail(&reason) {
            Some(detail) => tracing::warn!(
                reason = reason_name(&reason),
                protocol = ?self.protocol(),
                host = %self.connection.host,
                port = self.server_port(),
                detail = %detail,
                "session ended"
            ),
            None => tracing::info!(reason = reason_name(&reason), "session ended"),
        }
        let was_up = self.session_up;
        self.session_up = false;
        self.security = None;
        self.rtt = None;
        self.save_offer = false;
        self.update_offer = None;
        self.pending_trust = None;
        self.tracker.clear();
        self.exit = exit_code(&reason, was_up);
        match &reason {
            DisconnectReason::AuthFailed(_) => {
                self.record(ConnectResult::AuthFailed);
                self.reprompt();
            }
            DisconnectReason::LegacySecurityRequired => {
                self.phase = Phase::LegacyPrompt;
                self.ports.window(WindowOp::Repaint);
            }
            DisconnectReason::CertRejected => {
                self.record(ConnectResult::CertRejected);
                self.finish_session(&reason);
            }
            DisconnectReason::User | DisconnectReason::Logoff => self.finish_session(&reason),
            _ => {
                if !was_up {
                    self.record(ConnectResult::NetworkError);
                }
                self.finish_session(&reason);
            }
        }
    }

    /// Shows the prompt again after a rejected sign-in.
    fn reprompt(&mut self) {
        let stored = self.source == CredSource::Stored;
        if stored {
            // The stored login was refused: remember the shared credential it came from, if any.
            self.refused_profile = self.attempt_profile;
        }
        if let Some(creds) = &self.creds {
            self.prompt_prefill = (
                creds.username.clone(),
                creds.domain.clone().unwrap_or_default(),
            );
        }
        let text = if stored {
            SAVED_REJECTED
        } else {
            TYPED_REJECTED
        };
        self.open_prompt(Some(text));
        // What is typed next replaces the stored password: offer to save it on success.
        self.source = CredSource::Prompted;
    }

    fn finish_session(&mut self, reason: &DisconnectReason) {
        self.phase = Phase::Disconnected;
        match describe(reason, self.protocol()) {
            Some(text) => {
                self.notice = Some(Notice {
                    text,
                    can_reconnect: !matches!(reason, DisconnectReason::LegacySecurityRequired),
                });
                let title = self.title();
                self.ports.window(WindowOp::Title(title));
                self.ports.window(WindowOp::Repaint);
            }
            None => self.ports.window(WindowOp::Close),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn legacy_server_asks_even_without_the_switch_and_connects_once_when_allowed() {
        let mut r = rig(Opts {
            stored: true,
            ..Opts::default()
        });
        assert_eq!(r.fake.started(), 1);
        assert_eq!(r.fake.with_last_config(|c| c.legacy_security), Some(false));
        r.event(SessionEvent::Disconnected(
            DisconnectReason::LegacySecurityRequired,
        ));
        assert_eq!(r.ctrl.phase(), Phase::LegacyPrompt);
        r.ctrl.decide_legacy(true);
        assert_eq!(r.fake.started(), 2);
        assert_eq!(r.fake.with_last_config(|c| c.legacy_security), Some(true));
        // Not remembered: the saved settings still have the switch off.
        assert!(!r.ctrl.settings.legacy_security);
    }

    #[test]
    fn cancelling_the_legacy_warning_does_not_connect() {
        let mut r = rig(Opts {
            stored: true,
            ..Opts::default()
        });
        r.event(SessionEvent::Disconnected(
            DisconnectReason::LegacySecurityRequired,
        ));
        r.ctrl.decide_legacy(false);
        assert_eq!(r.fake.started(), 1);
    }

    #[test]
    fn the_saved_switch_allows_legacy_security_without_a_warning() {
        let mut r = rig(Opts {
            stored: true,
            ..Opts::default()
        });
        r.ctrl.connection.settings.legacy_security = Some(true);
        r.event(SessionEvent::Disconnected(DisconnectReason::Network(
            "gone".to_owned(),
        )));
        r.ctrl.reconnect();
        assert_eq!(r.fake.with_last_config(|c| c.legacy_security), Some(true));
    }

    #[test]
    fn legacy_error_names_the_real_switch_label() {
        let text =
            describe(&DisconnectReason::LegacySecurityRequired, Protocol::Rdp).expect("text");
        assert!(
            text.contains(crate::dialogs::connection_form::LEGACY_SWITCH),
            "{text}"
        );
    }

    use super::*;
    use crate::session::testing::FakeSession;
    use ferrolink_core::model::{ConnectionSettings, Folder, Profile};
    use ferrolink_core::store::StorePaths;
    use ferrolink_secrets::{MemoryStore, SecretError};
    use ferrolink_session::api::SessionCommand as Cmd;
    use ferrolink_transport::TlsInfo;
    use secrecy::SecretString;

    #[derive(Default, Clone, Copy)]
    struct Opts {
        prompt_flag: bool,
        public: bool,
        stored: bool,
        saved: bool,
        never_save: bool,
        /// The saved connection already has a pin (the one from `old_pin()`).
        old_pin: bool,
        /// The connection uses a profile; its secret is stored under the profile key.
        profile: bool,
        /// The connection has no credential of its own; its folder's default credential
        /// (stored under the profile key) is used.
        folder: bool,
        /// Keyboard layout chosen for the resolved settings; `None` follows the system.
        layout: Option<u32>,
        /// The keychain refuses every write, as a locked keychain does.
        failing_keychain: bool,
        /// The connection is a VNC connection.
        vnc: bool,
        /// The VNC connection switches the "not encrypted" warning off.
        vnc_flag: bool,
        /// The connection's host is the loopback name `localhost`.
        loopback: bool,
    }

    /// A keychain whose writes fail. Reads find nothing.
    struct FailingKeychain;

    impl SecretStore for FailingKeychain {
        fn get(&self, _key: &SecretKey) -> Result<Option<Credentials>, SecretError> {
            Ok(None)
        }
        fn set(&self, _key: &SecretKey, _creds: &Credentials) -> Result<(), SecretError> {
            Err(SecretError::Backend("locked".to_owned()))
        }
        fn delete(&self, _key: &SecretKey) -> Result<(), SecretError> {
            Ok(())
        }
    }

    struct Rig {
        ctrl: Controller,
        fake: FakeSession,
        secrets: Arc<MemoryStore>,
        id: uuid::Uuid,
        _dir: tempfile::TempDir,
    }

    fn creds(user: &str, password: &str) -> Credentials {
        Credentials::from_input(user, None, SecretString::from(password.to_owned()))
    }

    fn rig(o: Opts) -> Rig {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = Store::open(StorePaths::in_dir(dir.path())).expect("store");
        let host = if o.loopback { "localhost" } else { "srv01.lan" };
        let mut connection = Connection::new(host);
        if o.vnc {
            connection.protocol = Protocol::Vnc;
        }
        connection.vnc_without_warning = o.vnc_flag;
        let id = connection.id;
        let profile_id = uuid::Uuid::new_v4();
        if o.profile {
            connection.profile = Some(profile_id);
        }
        if o.profile || o.folder {
            let profile = Profile {
                id: profile_id,
                name: "Team".to_owned(),
                settings: ConnectionSettings {
                    username: Some("profile-user".to_owned()),
                    domain: Some("LAB".to_owned()),
                    ..ConnectionSettings::default()
                },
                notes: String::new(),
            };
            store.upsert_profile(profile).expect("profile");
        }
        if o.folder {
            let folder = Folder {
                id: uuid::Uuid::new_v4(),
                name: "Servers".to_owned(),
                parent: None,
                settings: ConnectionSettings::default(),
                profile: Some(profile_id),
            };
            connection.folder = Some(folder.id);
            store.upsert_folder(folder).expect("folder");
        }
        if o.old_pin {
            connection.cert_pin = Some(old_pin());
        }
        if o.saved {
            store.upsert_connection(connection.clone()).expect("upsert");
        }
        if o.never_save {
            store.add_never_save_host("srv01.lan").expect("never");
        }
        let mut settings = ResolvedSettings::microsoft_rdp_direct();
        settings.prompt_for_credentials = o.prompt_flag;
        settings.keyboard_layout = o.layout;
        settings.username = Some("prefilled".to_owned());
        let secrets = Arc::new(MemoryStore::default());
        if o.stored {
            secrets
                .set(&SecretKey::Connection(id), &creds("alice", "stored"))
                .expect("set");
        }
        if o.profile || o.folder {
            secrets
                .set(&SecretKey::Profile(profile_id), &creds("profile-user", "p"))
                .expect("set profile");
        }
        let deps_secrets: Arc<dyn SecretStore> = if o.failing_keychain {
            Arc::new(FailingKeychain)
        } else {
            secrets.clone()
        };
        let fake = FakeSession::default();
        let deps = SessionWindowDeps {
            store,
            secrets: deps_secrets,
            connection,
            settings,
            public_mode: o.public,
            start_fullscreen: false,
        };
        let mut ctrl = Controller::new(deps, Box::new(fake.clone()));
        ctrl.on_resize((1280, 720), 1.0);
        Rig {
            ctrl,
            fake,
            secrets,
            id,
            _dir: dir,
        }
    }

    /// Typed credentials with a domain.
    fn typed(user: &str, domain: Option<&str>, password: &str) -> Credentials {
        Credentials::from_input(user, domain, SecretString::from(password.to_owned()))
    }

    /// A shared credential is refused at sign-in, then the user types `user` and `domain` with
    /// the password "new" and that sign-in succeeds.
    fn after_refused_shared(user: &str, domain: Option<&str>) -> Rig {
        let mut r = rig(Opts {
            profile: true,
            ..Opts::default()
        });
        r.event(SessionEvent::Disconnected(DisconnectReason::AuthFailed(
            String::new(),
        )));
        r.ctrl.submit_credentials(typed(user, domain, "new"));
        r.event(connected());
        r
    }

    fn connected() -> SessionEvent {
        SessionEvent::Connected {
            security: SecurityInfo {
                tls: TlsInfo::default(),
                nla: true,
                auth: "NTLM".to_owned(),
                legacy: None,
            },
            width: 1280,
            height: 720,
        }
    }

    fn pin() -> CertPin {
        CertPin {
            sha256_hex: "ab".repeat(32),
            subject: "CN=srv01".to_owned(),
            first_seen: chrono::Utc::now(),
        }
    }

    /// A pin that differs from the certificate `cert()` presents.
    fn old_pin() -> CertPin {
        CertPin {
            sha256_hex: "cd".repeat(32),
            subject: "CN=srv01-old".to_owned(),
            first_seen: chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("a fixed time"),
        }
    }

    fn cert() -> PresentedCert {
        PresentedCert {
            der: vec![1, 2, 3],
            sha256_hex: "ab".repeat(32),
            subject: "CN=srv01".to_owned(),
            issuer: "CN=srv01".to_owned(),
            not_after: "2030-01-01".to_owned(),
            chain_valid: false,
        }
    }

    impl Rig {
        fn event(&mut self, event: SessionEvent) {
            self.fake.push(event);
            self.ctrl.pump();
        }

        /// Prompt, submit typed credentials, connect.
        fn connect_typed(&mut self) {
            self.ctrl.submit_credentials(creds("bob", "typed"));
            self.event(connected());
        }
    }

    #[test]
    fn prompt_when_no_stored_creds() {
        let r = rig(Opts::default());
        assert_eq!(r.ctrl.phase(), Phase::NeedCredentials);
        assert_eq!(r.fake.started(), 0);
        assert_eq!(r.ctrl.prompt_prefill().0, "prefilled");
    }

    #[test]
    fn prompt_flag_forces_prompt() {
        let r = rig(Opts {
            prompt_flag: true,
            stored: true,
            ..Opts::default()
        });
        assert_eq!(r.ctrl.phase(), Phase::NeedCredentials);
        assert_eq!(r.fake.started(), 0);
    }

    #[test]
    fn chosen_keyboard_layout_is_sent() {
        let r = rig(Opts {
            stored: true,
            layout: Some(0x100C),
            ..Opts::default()
        });
        assert_eq!(r.fake.with_last_config(|c| c.keyboard_layout), Some(0x100C));
    }

    #[test]
    fn stored_creds_used_without_prompt() {
        let r = rig(Opts {
            stored: true,
            ..Opts::default()
        });
        assert_eq!(r.ctrl.phase(), Phase::Connecting);
        assert_eq!(r.fake.started(), 1);
        let ok = r.fake.with_last_config(|c| {
            c.credentials.username == "alice"
                && c.require_nla
                && !c.legacy_security
                && c.host == "srv01.lan"
                && c.initial_size == (1280, 720)
                && c.scale_percent == 100
                && c.keyboard_layout == keymap::keyboard_layout_klid()
                && c.client_name.chars().count() <= 15
        });
        assert_eq!(ok, Some(true));
    }

    #[test]
    fn update_offered_after_refused_shared_credential_with_same_user() {
        let r = after_refused_shared("PROFILE-user", Some("lab"));
        assert!(r.ctrl.save_offer());
        let offer = r.ctrl.credential_offer().expect("update offered");
        assert_eq!(offer.name, "Team");
        // The connection itself is saved on connect and uses the credential.
        assert_eq!((offer.folders, offer.connections), (0, 1));
    }

    #[test]
    fn update_not_offered_for_other_user_or_domain() {
        let other_user = after_refused_shared("bob", Some("LAB"));
        assert!(other_user.ctrl.save_offer());
        assert!(other_user.ctrl.credential_offer().is_none());
        let other_domain = after_refused_shared("profile-user", None);
        assert!(other_domain.ctrl.save_offer());
        assert!(other_domain.ctrl.credential_offer().is_none());
    }

    #[test]
    fn update_not_offered_when_the_refused_password_was_the_connections_own() {
        let mut r = rig(Opts {
            profile: true,
            stored: true,
            ..Opts::default()
        });
        r.event(SessionEvent::Disconnected(DisconnectReason::AuthFailed(
            String::new(),
        )));
        r.ctrl
            .submit_credentials(typed("profile-user", Some("LAB"), "new"));
        r.event(connected());
        assert!(r.ctrl.save_offer());
        assert!(r.ctrl.credential_offer().is_none());
    }

    #[test]
    fn update_not_offered_in_public_mode() {
        let mut r = rig(Opts {
            profile: true,
            public: true,
            ..Opts::default()
        });
        r.ctrl
            .submit_credentials(typed("profile-user", Some("LAB"), "new"));
        r.event(connected());
        assert!(!r.ctrl.save_offer());
        assert!(r.ctrl.credential_offer().is_none());
    }

    #[test]
    fn unrelated_attempt_clears_the_refused_shared_credential() {
        let mut r = rig(Opts {
            profile: true,
            ..Opts::default()
        });
        r.event(SessionEvent::Disconnected(DisconnectReason::AuthFailed(
            String::new(),
        )));
        // Another user is typed and refused: the marker goes.
        r.ctrl.submit_credentials(typed("bob", Some("LAB"), "x"));
        r.event(SessionEvent::Disconnected(DisconnectReason::AuthFailed(
            String::new(),
        )));
        r.ctrl
            .submit_credentials(typed("profile-user", Some("LAB"), "new"));
        r.event(connected());
        assert!(r.ctrl.save_offer());
        assert!(r.ctrl.credential_offer().is_none());
    }

    #[test]
    fn update_credential_writes_only_the_profile_key() {
        use secrecy::ExposeSecret;
        let mut r = after_refused_shared("profile-user", Some("LAB"));
        let profile = r
            .ctrl
            .store()
            .profiles()
            .first()
            .map(|p| p.id)
            .expect("profile");
        r.ctrl.on_save_choice(SaveChoice::UpdateCredential);
        assert!(!r.ctrl.save_offer());
        assert!(r.ctrl.credential_offer().is_none());
        let updated = r.secrets.get(&SecretKey::Profile(profile)).expect("get");
        assert_eq!(
            updated.map(|c| c.password.expose_secret().to_owned()),
            Some("new".to_owned())
        );
        let connection = r.secrets.get(&SecretKey::Connection(r.id)).expect("get");
        assert!(connection.is_none());
        assert_eq!(r.ctrl.save_error(), None);
    }

    #[test]
    fn save_for_this_connection_only_writes_only_the_connection_key() {
        use secrecy::ExposeSecret;
        let mut r = after_refused_shared("profile-user", Some("LAB"));
        let profile = r
            .ctrl
            .store()
            .profiles()
            .first()
            .map(|p| p.id)
            .expect("profile");
        r.ctrl.on_save_choice(SaveChoice::Save);
        let connection = r.secrets.get(&SecretKey::Connection(r.id)).expect("get");
        assert_eq!(
            connection.map(|c| c.password.expose_secret().to_owned()),
            Some("new".to_owned())
        );
        let shared = r.secrets.get(&SecretKey::Profile(profile)).expect("get");
        assert_eq!(
            shared.map(|c| c.password.expose_secret().to_owned()),
            Some("p".to_owned()),
            "the shared password is unchanged"
        );
    }

    #[test]
    fn not_now_writes_nothing() {
        use secrecy::ExposeSecret;
        let mut r = after_refused_shared("profile-user", Some("LAB"));
        let profile = r
            .ctrl
            .store()
            .profiles()
            .first()
            .map(|p| p.id)
            .expect("profile");
        r.ctrl.on_save_choice(SaveChoice::NotNow);
        assert!(!r.ctrl.save_offer());
        assert!(r.ctrl.credential_offer().is_none());
        let shared = r.secrets.get(&SecretKey::Profile(profile)).expect("get");
        assert_eq!(
            shared.map(|c| c.password.expose_secret().to_owned()),
            Some("p".to_owned())
        );
        assert!(r
            .secrets
            .get(&SecretKey::Connection(r.id))
            .expect("get")
            .is_none());
    }

    #[test]
    fn save_bar_after_success_only() {
        let mut r = rig(Opts::default());
        r.ctrl.submit_credentials(creds("bob", "typed"));
        assert!(!r.ctrl.save_offer());
        r.event(SessionEvent::Stage("tcp"));
        assert!(!r.ctrl.save_offer());
        r.event(connected());
        assert!(r.ctrl.save_offer());
        r.ctrl.on_save_choice(SaveChoice::Save);
        assert!(!r.ctrl.save_offer());
        let saved = r.secrets.get(&SecretKey::Connection(r.id)).expect("get");
        assert_eq!(saved.map(|c| c.username), Some("bob".to_owned()));
    }

    #[test]
    fn never_save_respected() {
        let mut r = rig(Opts {
            never_save: true,
            ..Opts::default()
        });
        r.connect_typed();
        assert!(!r.ctrl.save_offer());

        let mut r = rig(Opts::default());
        r.connect_typed();
        assert!(r.ctrl.save_offer());
        r.ctrl.on_save_choice(SaveChoice::NeverForHost);
        assert!(r
            .ctrl
            .store()
            .state()
            .never_save_hosts
            .iter()
            .any(|h| h == "srv01.lan"));
    }

    #[test]
    fn public_mode_persists_nothing() {
        let mut r = rig(Opts {
            public: true,
            stored: true,
            ..Opts::default()
        });
        // Stored credentials are ignored on a public computer.
        assert_eq!(r.ctrl.phase(), Phase::NeedCredentials);
        r.ctrl.submit_credentials(creds("bob", "typed"));
        r.event(SessionEvent::CertificatePinned(pin()));
        r.event(connected());
        assert!(!r.ctrl.save_offer());
        assert!(r.ctrl.store().connections().is_empty());
        assert!(r.ctrl.store().state().recents.is_empty());
        let stored = r.secrets.get(&SecretKey::Connection(r.id)).expect("get");
        assert_eq!(stored.map(|c| c.username), Some("alice".to_owned()));
        assert!(r.ctrl.store().get(r.id).is_none());
    }

    #[test]
    fn auth_failed_with_stored_creds_reprompts() {
        let mut r = rig(Opts {
            stored: true,
            ..Opts::default()
        });
        r.event(SessionEvent::Disconnected(DisconnectReason::AuthFailed(
            String::new(),
        )));
        assert_eq!(r.ctrl.phase(), Phase::NeedCredentials);
        assert_eq!(r.ctrl.prompt_error(), Some(SAVED_REJECTED));
        assert_eq!(r.ctrl.prompt_prefill().0, "alice");
        assert_eq!(r.ctrl.exit_code(), 3);
        assert_eq!(r.fake.started(), 1);
        // The new password connects, and the save bar offers to replace the stored one.
        r.ctrl.submit_credentials(creds("alice", "new"));
        assert_eq!(r.fake.started(), 2);
        r.event(connected());
        assert!(r.ctrl.save_offer());
        assert_eq!(r.ctrl.exit_code(), 0);
    }

    #[test]
    fn exit_codes_by_reason() {
        let cases = [
            (DisconnectReason::User, true, 0),
            (DisconnectReason::Logoff, true, 0),
            (DisconnectReason::ServerClosed(String::new()), true, 0),
            (DisconnectReason::ServerClosed(String::new()), false, 4),
            (DisconnectReason::AuthFailed(String::new()), false, 3),
            (DisconnectReason::Network(String::new()), false, 4),
            (DisconnectReason::Protocol(String::new()), true, 4),
            (DisconnectReason::PqRequired, false, 4),
            (DisconnectReason::LegacySecurityRequired, false, 4),
            (DisconnectReason::CertRejected, false, 6),
        ];
        for (reason, up, code) in &cases {
            assert_eq!(exit_code(reason, *up), *code, "{reason:?}");
        }
        // Through the controller: a refused connection, and a rejected certificate.
        let mut r = rig(Opts::default());
        r.ctrl.submit_credentials(creds("bob", "typed"));
        r.event(SessionEvent::Disconnected(DisconnectReason::Network(
            String::new(),
        )));
        assert_eq!(r.ctrl.exit_code(), 4);
        assert_eq!(r.ctrl.phase(), Phase::Disconnected);
        assert!(r.ctrl.notice().is_some_and(|n| n.can_reconnect));
        let mut r = rig(Opts::default());
        r.ctrl.submit_credentials(creds("bob", "typed"));
        r.event(SessionEvent::Disconnected(DisconnectReason::CertRejected));
        assert_eq!(r.ctrl.exit_code(), 6);
        assert!(r.fake.take_ops().contains(&WindowOp::Close));
    }

    #[test]
    fn unsaved_host_saved_after_connect() {
        let mut r = rig(Opts::default());
        r.ctrl.submit_credentials(creds("bob", "typed"));
        assert!(r.ctrl.store().get(r.id).is_none());
        r.event(connected());
        let saved = r.ctrl.store().get(r.id);
        assert_eq!(saved.map(|c| c.host.as_str()), Some("srv01.lan"));
        let recents = &r.ctrl.store().state().recents;
        assert_eq!(recents.len(), 1);
        assert_eq!(recents[0].result, ConnectResult::Connected);
        assert_eq!(recents[0].connection_id, Some(r.id));
    }

    #[test]
    fn pin_applied_after_upsert() {
        let mut r = rig(Opts::default());
        r.ctrl.submit_credentials(creds("bob", "typed"));
        let new_pin = pin();
        r.event(SessionEvent::CertificatePinned(new_pin.clone()));
        // Not stored before the connect succeeded.
        assert!(r.ctrl.store().get(r.id).is_none());
        r.event(connected());
        let stored = r.ctrl.store().get(r.id).and_then(|c| c.cert_pin.clone());
        assert_eq!(stored, Some(new_pin));
    }

    #[test]
    fn trust_required_sends_decision() {
        let mut r = rig(Opts {
            stored: true,
            ..Opts::default()
        });
        r.event(SessionEvent::TrustRequired {
            cert: cert(),
            old_pin: Some(pin()),
        });
        assert_eq!(r.ctrl.phase(), Phase::CertPrompt);
        assert!(r.ctrl.trust_request().is_some_and(|(_, old)| old.is_some()));
        r.ctrl.decide_trust(TrustDecision::TrustAndPin);
        let commands = r.fake.take_commands();
        assert_eq!(commands.len(), 1);
        assert!(matches!(
            commands[0],
            Cmd::CertDecision(TrustDecision::TrustAndPin)
        ));
        assert_eq!(r.ctrl.phase(), Phase::Connecting);
    }

    fn stored_pin(r: &Rig) -> Option<CertPin> {
        r.ctrl.store().get(r.id).and_then(|c| c.cert_pin.clone())
    }

    #[test]
    fn trust_and_remember_replaces_the_pin_of_a_saved_connection() {
        let mut r = rig(Opts {
            saved: true,
            stored: true,
            old_pin: true,
            ..Opts::default()
        });
        assert_eq!(stored_pin(&r), Some(old_pin()));
        r.event(SessionEvent::TrustRequired {
            cert: cert(),
            old_pin: Some(old_pin()),
        });
        r.ctrl.decide_trust(TrustDecision::TrustAndPin);
        // The engine reports the new pin for "trust and remember"; it is stored after the connect.
        let new_pin = pin();
        r.event(SessionEvent::CertificatePinned(new_pin.clone()));
        assert_eq!(
            stored_pin(&r),
            Some(old_pin()),
            "not stored before the connect"
        );
        r.event(connected());
        assert_eq!(stored_pin(&r), Some(new_pin));
    }

    #[test]
    fn connect_once_keeps_the_saved_pin() {
        let mut r = rig(Opts {
            saved: true,
            stored: true,
            old_pin: true,
            ..Opts::default()
        });
        r.event(SessionEvent::TrustRequired {
            cert: cert(),
            old_pin: Some(old_pin()),
        });
        r.ctrl.decide_trust(TrustDecision::TrustOnce);
        // "Connect once" emits no CertificatePinned event.
        r.event(connected());
        assert_eq!(stored_pin(&r), Some(old_pin()));
    }

    #[test]
    fn profile_credentials_are_used_when_the_connection_has_none() {
        let r = rig(Opts {
            profile: true,
            ..Opts::default()
        });
        assert_eq!(r.ctrl.phase(), Phase::Connecting);
        let user = r.fake.with_last_config(|c| c.credentials.username.clone());
        assert_eq!(user.as_deref(), Some("profile-user"));
    }

    #[test]
    fn folder_credential_is_used_when_the_connection_has_none() {
        let r = rig(Opts {
            folder: true,
            ..Opts::default()
        });
        assert_eq!(r.ctrl.phase(), Phase::Connecting);
        let user = r.fake.with_last_config(|c| c.credentials.username.clone());
        assert_eq!(user.as_deref(), Some("profile-user"));
    }

    #[test]
    fn own_saved_password_wins_over_the_folder_credential() {
        let r = rig(Opts {
            folder: true,
            stored: true,
            ..Opts::default()
        });
        let user = r.fake.with_last_config(|c| c.credentials.username.clone());
        assert_eq!(user.as_deref(), Some("alice"));
    }

    #[test]
    fn always_prompt_and_public_mode_use_no_folder_credential() {
        let prompt = rig(Opts {
            folder: true,
            prompt_flag: true,
            ..Opts::default()
        });
        assert_eq!(prompt.ctrl.phase(), Phase::NeedCredentials);
        let public = rig(Opts {
            folder: true,
            public: true,
            ..Opts::default()
        });
        assert_eq!(public.ctrl.phase(), Phase::NeedCredentials);
    }

    #[test]
    fn connection_credentials_win_over_the_profile() {
        let r = rig(Opts {
            profile: true,
            stored: true,
            ..Opts::default()
        });
        let user = r.fake.with_last_config(|c| c.credentials.username.clone());
        assert_eq!(user.as_deref(), Some("alice"));
    }

    #[test]
    fn held_keys_are_released_when_egui_takes_the_keyboard() {
        let mut r = rig(Opts::default());
        r.connect_typed();
        r.fake.take_commands();
        r.ctrl.release_held();
        assert!(r.fake.take_commands().is_empty());
        r.ctrl.on_input(vec![InputEvent::Key {
            scancode: 0x1E,
            extended: false,
            down: true,
        }]);
        r.ctrl.release_held();
        let commands = r.fake.take_commands();
        assert_eq!(commands.len(), 2);
        assert!(matches!(&commands[1], Cmd::Input(e) if e == &[InputEvent::ReleaseAllKeys]));
        // Released keys are not released twice.
        r.ctrl.release_held();
        assert!(r.fake.take_commands().is_empty());
    }

    #[test]
    fn press_tracker_follows_presses_and_releases() {
        let mut t = PressTracker::default();
        let key = |down| InputEvent::Key {
            scancode: 0x1E,
            extended: false,
            down,
        };
        t.track(&[key(true)]);
        assert!(t.any());
        t.track(&[key(false)]);
        assert!(!t.any());
        t.track(&[key(true), InputEvent::ReleaseAllKeys]);
        assert!(!t.any());
    }

    #[test]
    fn reenabling_the_clipboard_announces_the_local_text() {
        let mut r = rig(Opts::default());
        r.connect_typed();
        r.fake.set_clipboard(Some("hello"));
        r.fake.take_commands();
        r.ctrl.on_toolbar(ToolbarAction::ToggleClipboard);
        r.ctrl.on_toolbar(ToolbarAction::ToggleClipboard);
        let commands = r.fake.take_commands();
        assert!(matches!(commands[0], Cmd::SetClipboardEnabled(false)));
        assert!(matches!(commands[1], Cmd::SetClipboardEnabled(true)));
        assert!(matches!(&commands[2], Cmd::ClipboardLocalText(t) if t == "hello"));
        // Polling does not send the same text again, and rate-limits itself.
        let now = Instant::now();
        r.ctrl.poll_clipboard(now, true);
        assert!(r.fake.take_commands().is_empty());
        r.fake.set_clipboard(Some("changed"));
        r.ctrl
            .poll_clipboard(now + Duration::from_millis(100), true);
        r.ctrl
            .poll_clipboard(now + Duration::from_millis(600), true);
        let commands = r.fake.take_commands();
        assert_eq!(commands.len(), 1);
        assert!(matches!(&commands[0], Cmd::ClipboardLocalText(t) if t == "changed"));
    }

    #[test]
    fn tls_failures_are_not_reported_as_bad_server_data() {
        let ended = DisconnectReason::Protocol("tls: server ended the handshake: reset".to_owned());
        let text = describe(&ended, Protocol::Rdp).expect("text");
        assert!(text.contains("only older encryption"), "{text}");
        assert!(text.contains("Details: tls: "), "{text}");
        let other = DisconnectReason::Protocol("tls: bad certificate".to_owned());
        let text = describe(&other, Protocol::Rdp).expect("text");
        assert!(text.starts_with("The secure (TLS) connection"), "{text}");
    }

    #[test]
    fn vnc_sign_in_failure_says_what_to_check() {
        let failed =
            DisconnectReason::AuthFailed("Authentication or authorization failure".to_owned());
        let text = describe(&failed, Protocol::Vnc).expect("text");
        assert!(
            text.starts_with("Sign-in failed. Check the account name and password of the Mac"),
            "{text}"
        );
        assert!(
            text.contains("Screen Sharing on the Mac allows this account."),
            "{text}"
        );
        assert!(
            text.ends_with("Details: Authentication or authorization failure"),
            "{text}"
        );
        let rdp = describe(&failed, Protocol::Rdp).expect("text");
        assert_eq!(
            rdp,
            "Sign-in failed\nDetails: Authentication or authorization failure"
        );
    }

    #[test]
    fn errors_name_their_cause() {
        let dns = DisconnectReason::Network("dns lookup failed for nohost.example".to_owned());
        let text = describe(&dns, Protocol::Rdp).expect("text");
        assert!(text.starts_with("The host name was not found"), "{text}");
        assert!(
            text.ends_with("Details: dns lookup failed for nohost.example"),
            "{text}"
        );

        let long = DisconnectReason::Protocol(format!("a\nb{}", "x".repeat(400)));
        let detail = error_detail(&long).expect("detail");
        assert!(detail.starts_with("a b"), "{detail}");
        assert_eq!(detail.chars().count(), DETAIL_MAX + 1);
        assert_eq!(describe(&DisconnectReason::User, Protocol::Rdp), None);
    }

    #[test]
    fn names_and_titles() {
        assert_eq!(
            client_name_from("a-very-long-host-name.local"),
            "a-very-long-hos"
        );
        assert_eq!(client_name_from(""), "FerroLink");
        assert_eq!(
            window_title("srv", "h.example", None, false),
            "srv: h.example"
        );
        assert_eq!(
            window_title(
                "srv01",
                "srv01.example",
                Some("Standard RDP security"),
                false
            ),
            "srv01: srv01.example (Standard RDP security)"
        );
        assert_eq!(
            window_title("srv", "h.example", Some("TLS 1.3"), true),
            "srv: h.example (TLS 1.3, admin)"
        );
        assert_eq!(
            window_title("h.example", "h.example", None, false),
            "h.example"
        );
    }

    #[test]
    fn failed_password_save_is_shown() {
        let mut r = rig(Opts {
            failing_keychain: true,
            ..Opts::default()
        });
        r.connect_typed();
        assert!(r.ctrl.save_offer());
        r.ctrl.on_save_choice(SaveChoice::Save);
        assert_eq!(r.ctrl.save_error(), Some(SAVE_FAILED));
        assert_eq!(r.ctrl.phase(), Phase::Connected, "the session goes on");
    }

    #[test]
    fn save_error_can_be_dismissed() {
        let mut r = rig(Opts {
            failing_keychain: true,
            ..Opts::default()
        });
        r.connect_typed();
        r.ctrl.on_save_choice(SaveChoice::Save);
        assert!(r.ctrl.save_error().is_some());
        r.ctrl.dismiss_save_error();
        assert_eq!(r.ctrl.save_error(), None);
        assert_eq!(r.ctrl.phase(), Phase::Connected);
    }

    #[test]
    fn failed_never_save_is_shown() {
        let mut r = rig(Opts::default());
        r.connect_typed();
        // The store can no longer be written: its folder is gone.
        std::fs::remove_dir_all(r._dir.path()).expect("remove the store folder");
        r.ctrl.on_save_choice(SaveChoice::NeverForHost);
        assert_eq!(r.ctrl.save_error(), Some(NEVER_SAVE_FAILED));
        assert_eq!(r.ctrl.phase(), Phase::Connected);
    }

    #[test]
    fn panel_is_saved_only_on_change() {
        let mut r = rig(Opts::default());
        let panel = PanelState {
            hidden: true,
            pos: Some((0.25, 80.0)),
        };
        assert!(r.ctrl.save_panel(panel), "the first save writes");
        assert!(
            !r.ctrl.save_panel(panel),
            "the same state is not written again"
        );
        assert_eq!(r.ctrl.panel_state(), Some(panel));
        // Only a toggle or the end of a drag asks for a save.
        let mut bar = crate::session::overlay::Toolbar::default();
        bar.restore(panel);
        assert!(!bar.take_save_request(), "restoring is not a change");
        bar.toggle_panel();
        assert!(bar.take_save_request());
        assert!(!bar.take_save_request());
    }

    #[test]
    fn public_session_never_writes_the_panel() {
        let mut r = rig(Opts {
            public: true,
            ..Opts::default()
        });
        assert_eq!(r.ctrl.panel_state(), None);
        let panel = PanelState {
            hidden: true,
            pos: Some((0.5, 10.0)),
        };
        assert!(!r.ctrl.save_panel(panel));
        let reopened = Store::open(StorePaths::in_dir(r._dir.path())).expect("store");
        assert_eq!(reopened.state().session_panel, PanelState::default());
    }

    #[test]
    fn smart_and_zoom_availability() {
        let mut r = rig(Opts::default());
        let info = r.ctrl.toolbar_info(false);
        assert!(!info.smart_available && !info.zoom_available);
        r.event(SessionEvent::ResizeAvailable);
        let info = r.ctrl.toolbar_info(false);
        assert!(info.smart_available && info.zoom_available);
        r.ctrl.settings.display = DisplayMode::Fixed {
            width: 800,
            height: 600,
        };
        let info = r.ctrl.toolbar_info(false);
        assert!(!info.smart_available, "a fixed size has nothing to scale");
        assert!(info.zoom_available);
    }

    #[test]
    fn cancel_while_connecting_disconnects_and_exits_zero() {
        let mut r = rig(Opts {
            stored: true,
            ..Opts::default()
        });
        // An earlier sign-in failed (exit 3); the next attempt is cancelled while connecting.
        r.event(SessionEvent::Disconnected(DisconnectReason::AuthFailed(
            String::new(),
        )));
        assert_eq!(r.ctrl.exit_code(), 3);
        r.ctrl.submit_credentials(creds("alice", "retry"));
        assert_eq!(r.ctrl.phase(), Phase::Connecting);
        r.fake.take_commands();
        r.ctrl.request_close();
        assert!(r.fake.take_ops().contains(&WindowOp::Close));
        // The event loop ends and the program calls `finish`: the session is told to stop.
        r.ctrl.finish();
        let commands = r.fake.take_commands();
        assert!(commands.iter().any(|c| matches!(c, Cmd::Disconnect)));
        assert_eq!(r.ctrl.exit_code(), 0);
    }

    /// One frame of the overlay with Escape pressed. Returns whether Escape is still pending
    /// afterwards, that is, whether nothing took it.
    fn escape_frame(ctx: &egui::Context, overlay: &mut super::super::Overlay) -> bool {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            events: vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let mut pending = false;
        let mut output = ctx.run_ui(input, |ui| {
            overlay.draw(ui.ctx());
            pending = ui.input(|i| i.key_pressed(egui::Key::Escape));
        });
        // No painter here: the textures of this frame are not needed.
        output.textures_delta.clear();
        pending
    }

    /// An overlay over `slot` with nothing open.
    fn overlay_over(slot: &super::super::Slot) -> super::super::Overlay {
        use std::{cell::RefCell, rc::Rc};
        let framebuffer = ferrolink_session::api::Framebuffer {
            width: 0,
            height: 0,
            pixels: Vec::new(),
        };
        super::super::Overlay {
            slot: Rc::clone(slot),
            shared: Rc::new(RefCell::new(super::super::Shared {
                framebuffer: Arc::new(parking_lot::Mutex::new(framebuffer)),
                dirty: Vec::new(),
            })),
            toolbar: crate::session::overlay::Toolbar::default(),
            prompt: None,
            dialog: None,
            show_details: false,
            report_state: false,
            reported: crate::session_state::SessionState::default(),
        }
    }

    #[test]
    fn esc_goes_to_the_server_when_connected() {
        use std::{cell::RefCell, rc::Rc};
        let Rig {
            ctrl, fake, _dir, ..
        } = rig(Opts {
            stored: true,
            ..Opts::default()
        });
        let slot: super::super::Slot = Rc::new(RefCell::new(Some(ctrl)));
        let mut overlay = overlay_over(&slot);
        let ctx = egui::Context::default();
        // Connecting: Esc is taken and asks the window to close.
        assert!(
            !escape_frame(&ctx, &mut overlay),
            "Esc not taken while connecting"
        );
        assert!(fake.take_ops().contains(&WindowOp::Close));
        // Connected: Esc is left alone, so the window sends it to the remote computer.
        fake.push(connected());
        assert!(
            escape_frame(&ctx, &mut overlay),
            "Esc taken while connected"
        );
        assert!(!fake.take_ops().contains(&WindowOp::Close));
    }

    #[test]
    fn vnc_warning_comes_before_anything_is_sent() {
        let r = rig(Opts {
            vnc: true,
            stored: true,
            ..Opts::default()
        });
        assert_eq!(r.ctrl.phase(), Phase::VncPrompt);
        assert_eq!(r.fake.started(), 0);
        assert!(r.fake.take_commands().is_empty());
    }

    #[test]
    fn vnc_warning_is_skipped_for_loopback_and_with_the_switch() {
        let local = rig(Opts {
            vnc: true,
            stored: true,
            loopback: true,
            ..Opts::default()
        });
        assert_eq!(local.fake.started(), 1);
        let switched = rig(Opts {
            vnc: true,
            stored: true,
            vnc_flag: true,
            ..Opts::default()
        });
        assert_eq!(switched.fake.started(), 1);
    }

    #[test]
    fn cancelling_the_vnc_warning_starts_nothing() {
        let mut r = rig(Opts {
            vnc: true,
            stored: true,
            ..Opts::default()
        });
        r.ctrl.decide_vnc(false);
        assert_eq!(r.fake.started(), 0);
        assert_eq!(r.ctrl.phase(), Phase::Disconnected);
    }

    #[test]
    fn the_port_of_a_session_follows_its_protocol() {
        let vnc = rig(Opts {
            vnc: true,
            stored: true,
            ..Opts::default()
        });
        assert_eq!(vnc.ctrl.server_port(), 5900);
        let rdp = rig(Opts {
            stored: true,
            ..Opts::default()
        });
        assert_eq!(rdp.ctrl.server_port(), 3389);
    }

    #[test]
    fn accepting_the_vnc_warning_starts_a_vnc_session_on_port_5900() {
        let mut r = rig(Opts {
            vnc: true,
            stored: true,
            ..Opts::default()
        });
        r.ctrl.decide_vnc(true);
        assert_eq!(r.fake.started(), 1);
        assert_eq!(r.fake.with_last_config(|c| c.protocol), Some(Protocol::Vnc));
        assert_eq!(r.fake.with_last_config(|c| c.port), Some(5900));
    }

    #[test]
    fn a_vnc_session_never_sends_a_resize() {
        let mut r = rig(Opts {
            vnc: true,
            vnc_flag: true,
            stored: true,
            ..Opts::default()
        });
        r.fake.push(SessionEvent::ResizeAvailable);
        r.event(connected());
        r.fake.take_commands();
        r.ctrl.on_resize((1000, 700), 1.0);
        assert!(r
            .fake
            .take_commands()
            .iter()
            .all(|c| !matches!(c, Cmd::Resize { .. })));
    }

    #[test]
    fn a_vnc_session_turns_the_clipboard_on_once_connected() {
        let mut r = rig(Opts {
            vnc: true,
            vnc_flag: true,
            stored: true,
            ..Opts::default()
        });
        r.fake.take_commands();
        r.event(connected());
        let commands = r.fake.take_commands();
        assert!(commands
            .iter()
            .any(|c| matches!(c, Cmd::SetClipboardEnabled(true))));
    }

    #[test]
    fn a_vnc_session_is_never_shown_as_secure() {
        let r = rig(Opts {
            vnc: true,
            vnc_flag: true,
            stored: true,
            ..Opts::default()
        });
        let security = SecurityInfo {
            tls: TlsInfo::default(),
            nla: false,
            auth: "VNC".to_owned(),
            legacy: None,
        };
        let (text, kind) = r.ctrl.badge_for(&security);
        assert_eq!(text, "Not encrypted");
        assert_eq!(kind, crate::widgets::BadgeKind::Warning);
    }
}
