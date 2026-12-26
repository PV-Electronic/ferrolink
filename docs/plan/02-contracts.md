# 02 — Contracts (frozen public API)

These types and signatures are the boundaries between parallel tasks. T-001 implements them as compiling code with `todo!()` bodies. After T-001 merges they are frozen: changes need a contract-change task (see 01-workflow.md).

Conventions: all public enums are `#[non_exhaustive]` only where noted; all model types derive `Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize` unless they hold secrets. Time is `chrono::DateTime<chrono::Utc>`.

## C1 `ferrolink-core::model` (file `crates/ferrolink-core/src/model.rs`)

```rust
pub type ConnectionId = uuid::Uuid;
pub type ProfileId = uuid::Uuid;
pub type FolderId = uuid::Uuid; // used from 1.0

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DisplayMode {
    FitWindow,
    Fullscreen,
    Fixed { width: u16, height: u16 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorDepth { Bpp16, Bpp32 }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipboardMode { Off, Text, TextAndFiles }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PqPolicy { Off, Prefer, Require }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Gateway {
    Direct, // no gateway or proxy (named Direct so it never reads like Option::None)
    RdGateway { host: String, port: u16, use_target_credentials: bool },
    Socks5 { host: String, port: u16, username: Option<String> },
    HttpConnect { host: String, port: u16, username: Option<String> },
    SshJump { host: String, port: u16, username: String },
}

/// Every field optional: `None` means "inherit".
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConnectionSettings {
    pub port: Option<u16>,
    pub username: Option<String>,
    pub domain: Option<String>,
    pub admin_session: Option<bool>,
    pub display: Option<DisplayMode>,
    pub color_depth: Option<ColorDepth>,
    pub remote_scale_percent: Option<u16>, // 100..=200, step 25; None at Defaults level = "follow local"
    pub smart_sizing: Option<bool>,
    pub clipboard: Option<ClipboardMode>,
    pub prompt_for_credentials: Option<bool>,
    pub gateway: Option<Gateway>,
    pub pq_policy: Option<PqPolicy>,
    pub redirect_folder: Option<std::path::PathBuf>, // 1.0
    pub audio: Option<bool>,                         // 1.0
    pub ssh_port: Option<u16>,                       // 1.0
    pub ssh_username: Option<String>,                // 1.0
    /// T-035: allow Standard RDP Security (RC4) for servers that offer nothing else. `None` inherits;
    /// the preset is off. Not mapped to or from `.rdp` files (T-013): a file must not be able to lower
    /// the security of a connection. `negotiate security layer:i:0` stays in `extra_rdp`; an importer
    /// may show it as a hint.
    pub legacy_security: Option<bool>,
    /// Windows keyboard layout id sent to the server; `None` inherits.
    pub keyboard_layout: Option<u32>,
}

/// Fully resolved values used to start a session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedSettings {
    pub port: u16,
    pub username: Option<String>,
    pub domain: Option<String>,
    pub admin_session: bool,
    pub display: DisplayMode,
    pub color_depth: ColorDepth,
    pub remote_scale_percent: Option<u16>, // None = follow local scale
    pub smart_sizing: bool,
    pub clipboard: ClipboardMode,
    pub prompt_for_credentials: bool,
    pub gateway: Gateway,
    pub pq_policy: PqPolicy,
    pub redirect_folder: Option<std::path::PathBuf>,
    pub audio: bool,
    pub ssh_port: u16,
    pub ssh_username: Option<String>,
    /// T-035: Standard RDP Security is allowed for this connection (the user must still confirm
    /// the warning at every connect). Preset: false.
    pub legacy_security: bool,
    /// Windows keyboard layout id sent to the server; `None` follows the system.
    pub keyboard_layout: Option<u32>,
}

impl ResolvedSettings {
    /// The "Microsoft RDP direct" preset (decision D6).
    pub fn microsoft_rdp_direct() -> Self;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CertPin {
    pub sha256_hex: String, // lowercase hex, 64 chars, of the leaf certificate DER
    pub subject: String,
    pub first_seen: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: ProfileId,
    pub name: String,
    pub settings: ConnectionSettings,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Folder { // 1.0
    pub id: FolderId,
    pub name: String,
    pub parent: Option<FolderId>,
    pub settings: ConnectionSettings,
    pub profile: Option<ProfileId>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Connection {
    pub id: ConnectionId,
    pub name: String,
    pub host: String,              // FQDN, IPv4 or IPv6 (no brackets, no port)
    pub favorite: bool,
    #[serde(default)]
    pub folder: Option<FolderId>,  // 1.0
    #[serde(default)]
    pub profile: Option<ProfileId>,
    #[serde(default)]
    pub tags: Vec<String>,         // 1.0
    #[serde(default)]
    pub settings: ConnectionSettings,
    #[serde(default)]
    pub cert_pin: Option<CertPin>,
    /// Unknown .rdp keys kept for round-trip export, key = "name:type", value = raw value.
    #[serde(default)]
    pub extra_rdp: std::collections::BTreeMap<String, String>,
}

impl Connection {
    /// New connection with a fresh UUID, name = short host name (text before the first '.', unless host is an IP).
    pub fn new(host: &str) -> Self;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectResult { Connected, AuthFailed, NetworkError, CertRejected, Cancelled }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecentEntry {
    pub connection_id: Option<ConnectionId>,
    pub host: String,
    pub port: u16,
    pub at: DateTime<Utc>,
    pub result: ConnectResult,
}

/// Resolution order, first `Some` wins:
/// connection.settings → connection's profile → for each folder from nearest to root:
/// (folder.settings, then folder's profile) → defaults.
/// The same order is used to look up credentials (C-1, C6 additions).
pub fn resolve(
    conn: &Connection,
    folders: &[Folder],
    profiles: &[Profile],
    defaults: &ResolvedSettings,
) -> ResolvedSettings;
```

## C2 `ferrolink-core::store` (file `crates/ferrolink-core/src/store/mod.rs`)

```rust
#[derive(Debug, Clone)]
pub struct StorePaths {
    pub dir: PathBuf,
    pub connections: PathBuf, // dir/connections.toml
    pub settings: PathBuf,    // dir/settings.toml
    pub state: PathBuf,       // dir/state.toml
    pub lock: PathBuf,        // dir/ferrolink.lock
}
impl StorePaths {
    pub fn beside_executable() -> Result<Self, StoreError>; // <program folder>/config (was default_for_user, ProjectDirs; changed by owner request)
    pub fn in_dir(dir: &Path) -> Self;
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme { #[default] System, Light, Dark }

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyboardGrab { #[default] FullscreenOnly, Always, Never }

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenSessionsIn { #[default] Window, Tab } // Tab is 1.0

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConnectionsFile {
    pub schema_version: u32,           // MVP = 1
    pub defaults: Option<ConnectionSettings>, // overrides on top of microsoft_rdp_direct()
    pub profiles: Vec<Profile>,
    pub folders: Vec<Folder>,
    pub connections: Vec<Connection>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub theme: Theme,
    pub keyboard_grab: KeyboardGrab,
    pub log_level: String,            // empty = "info"
    pub open_sessions_in: OpenSessionsIn,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StateFile {
    pub recents: Vec<RecentEntry>,          // newest first, max 50
    pub favorites_order: Vec<ConnectionId>,
    pub never_save_hosts: Vec<String>,      // lowercase host names
    /// How the user left the session's action panel.
    pub session_panel: PanelState,
}

/// Position and visibility of the session's action panel. Kept in `state.toml`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelState {
    /// True when the user hid the panel.
    pub hidden: bool,
    /// Top centre of the panel: x as a fraction (0 to 1) of the window width, y in points.
    pub pos: Option<(f32, f32)>,
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("io error at {path}: {source}")] Io { path: PathBuf, source: std::io::Error },
    #[error("parse error in {path}: {message}")] Parse { path: PathBuf, message: String },
    #[error("unsupported schema version {0}")] Schema(u32),
    #[error("no config directory for this user")] NoConfigDir,
    #[error("connection not found: {0}")] NotFound(ConnectionId),
}

pub struct Store { /* private */ }

impl Store {
    pub fn open(paths: StorePaths) -> Result<Self, StoreError>;          // creates dir/files if missing
    pub fn open_read_only(paths: StorePaths) -> Result<Self, StoreError>; // for /public mode: writes become no-ops
    pub fn paths(&self) -> &StorePaths;
    pub fn connections(&self) -> &[Connection];
    pub fn profiles(&self) -> &[Profile];
    pub fn folders(&self) -> &[Folder];
    pub fn get(&self, id: ConnectionId) -> Option<&Connection>;
    pub fn find(&self, query: &str) -> Vec<&Connection>;      // case-insensitive match on name or host, best first
    pub fn find_exact(&self, name_or_host: &str) -> Option<&Connection>;
    pub fn defaults(&self) -> ResolvedSettings;               // preset + file overrides
    pub fn resolve(&self, conn: &Connection) -> ResolvedSettings;
    pub fn settings(&self) -> &AppSettings;
    pub fn state(&self) -> &StateFile;

    // Every mutating call: lock → re-read file from disk → apply → write temp → fsync → rename → unlock,
    // then refresh the in-memory copy. Safe across processes.
    pub fn upsert_connection(&mut self, conn: Connection) -> Result<(), StoreError>;
    pub fn delete_connection(&mut self, id: ConnectionId) -> Result<Connection, StoreError>;
    pub fn set_default_overrides(&mut self, overrides: ConnectionSettings) -> Result<(), StoreError>;
    pub fn upsert_profile(&mut self, profile: Profile) -> Result<(), StoreError>;
    pub fn set_app_settings(&mut self, s: AppSettings) -> Result<(), StoreError>;
    pub fn record_recent(&mut self, entry: RecentEntry) -> Result<(), StoreError>;
    pub fn set_favorites_order(&mut self, order: Vec<ConnectionId>) -> Result<(), StoreError>;
    pub fn add_never_save_host(&mut self, host: &str) -> Result<(), StoreError>;
    pub fn set_session_panel(&mut self, panel: PanelState) -> Result<(), StoreError>;
    pub fn set_cert_pin(&mut self, id: ConnectionId, pin: Option<CertPin>) -> Result<(), StoreError>;

    /// Re-reads files whose mtime or size changed since the last read. Returns true if anything changed.
    pub fn reload_if_changed(&mut self) -> Result<bool, StoreError>;
}
```

## C3 `ferrolink-core::rdpfile` (file `crates/ferrolink-core/src/rdpfile.rs`)

```rust
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RdpFile {
    /// Ordered entries as found: (name, type char 's'|'i'|'b', raw value).
    pub entries: Vec<(String, char, String)>,
    /// Lines that could not be parsed are skipped and described here (never a hard error).
    pub warnings: Vec<String>,
}
#[derive(Debug, thiserror::Error)]
pub enum RdpFileError {
    #[error("io error: {0}")] Io(#[from] std::io::Error),
    #[error("invalid line {line}: {text}")] InvalidLine { line: usize, text: String },
    #[error("missing full address")] NoAddress,
}
impl RdpFile {
    pub fn parse(bytes: &[u8]) -> Result<Self, RdpFileError>;   // UTF-16LE (with or without BOM) or UTF-8
    pub fn read(path: &Path) -> Result<Self, RdpFileError>;
    pub fn to_utf16le_bytes(&self) -> Vec<u8>;                   // BOM + CRLF, as mstsc writes
    pub fn write(&self, path: &Path) -> Result<(), RdpFileError>;
    pub fn get(&self, name: &str) -> Option<&str>;               // case-insensitive name
    pub fn set(&mut self, name: &str, ty: char, value: &str);
}
pub struct ImportedRdp { pub connection: Connection, pub warnings: Vec<String> }
pub fn to_connection(file: &RdpFile) -> Result<ImportedRdp, RdpFileError>;
pub fn from_connection(conn: &Connection, resolved: &ResolvedSettings) -> RdpFile;
```

## C4 `ferrolink-core::display` (file `crates/ferrolink-core/src/display.rs`)

```rust
pub const PRESETS: [(u16, u16); 5] = [(1920,1080),(1600,900),(1366,768),(1280,720),(1024,576)];
pub const TITLE_BAR: u32 = 32;
pub const MARGIN: u32 = 32;
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorkArea { pub width: u32, pub height: u32, pub scale: f32 } // logical px + OS scale factor
// Units: `initial_client_size` works in LOGICAL px. `remote_size` converts logical → physical.
// `fit_rect` and `client_to_remote` take the client size and points in PHYSICAL px
// (winit's `inner_size()` and `CursorMoved` positions are physical).
pub fn initial_client_size(area: WorkArea) -> (u16, u16);           // logical px
pub fn remote_size(client_logical: (u32, u32), scale: f32) -> (u16, u16); // physical px, width even, clamp 200..=8192
pub fn default_remote_scale(local_scale: f32) -> u16;               // nearest of 100,125,150,175,200
pub fn next_scale(current: u16, up: bool) -> u16;                   // step 25, clamp 100..=200
/// Smart sizing: rectangle (x, y, w, h) in client px where the remote image is drawn, aspect kept, centred.
pub fn fit_rect(remote: (u16, u16), client: (u32, u32)) -> (f32, f32, f32, f32);
/// Map a client-px point back to remote px (for mouse input). None if outside the image.
pub fn client_to_remote(p: (f32, f32), remote: (u16, u16), client: (u32, u32), smart: bool) -> Option<(u16, u16)>;
```

## C5 `ferrolink-cli::api` (file `crates/ferrolink-cli/src/api.rs`)

```rust
#[derive(Debug, Clone, PartialEq)]
pub enum LaunchMode {
    Launcher,
    Connect(ConnectArgs),
    Edit(PathBuf),
    ListMonitors,
    Help(String),   // full help text to print
    Version,
}
#[derive(Debug, Clone, PartialEq)]
pub enum ConnectTarget {
    Host { host: String, port: Option<u16> },
    RdpFile(PathBuf),
    RdpFileWithHost { file: PathBuf, host: String, port: Option<u16> },
    Saved(String),           // --open <name or host of a saved connection>
    SessionId(uuid::Uuid),   // --session <uuid>, used by the launcher for child processes
}
#[derive(Debug, Clone, PartialEq)]
pub struct ConnectArgs {
    pub target: ConnectTarget,
    pub overrides: ConnectionSettings, // admin, display, prompt, username, domain …
    pub public_mode: bool,
}
#[derive(Debug, Clone, PartialEq)]
pub struct LaunchRequest {
    pub mode: LaunchMode,
    pub config_dir: Option<PathBuf>,   // --config <dir>
    pub log_level: Option<String>,
    pub warnings: Vec<String>,         // printed to stderr and logged, e.g. "/multimon not supported yet"
}
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CliError {
    #[error("unknown option {0}")] Unknown(String),
    #[error("option {option} is not supported: {reason}")] Unsupported { option: String, reason: String },
    #[error("invalid value for {option}: {reason}")] Invalid { option: String, reason: String },
}
impl CliError { pub fn exit_code(&self) -> i32; } // Unknown/Invalid → 2, Unsupported → 5
pub fn parse<I, S>(args: I) -> Result<LaunchRequest, CliError>
where I: IntoIterator<Item = S>, S: Into<std::ffi::OsString>; // args WITHOUT the program name
pub fn help_text() -> String;
```

## C6 `ferrolink-secrets::api` (file `crates/ferrolink-secrets/src/api.rs`)

```rust
#[derive(Clone)]
pub struct Credentials {
    pub username: String,
    pub domain: Option<String>,
    pub password: secrecy::SecretString,
}
// Debug implemented manually: password printed as "<redacted>".
impl Credentials {
    /// Accepts "DOMAIN\\user", "user@domain" or "user" (+ separate domain).
    pub fn from_input(user_input: &str, domain: Option<&str>, password: secrecy::SecretString) -> Self;
}
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SecretKey { Connection(ConnectionId), Profile(ProfileId), Gateway(ConnectionId), Ssh(ConnectionId) }
impl SecretKey { pub fn to_account(&self) -> String; } // "conn:<uuid>", "profile:<uuid>", "gw:<uuid>", "ssh:<uuid>"
#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    #[error("secret store unavailable: {0}")] Unavailable(String),
    #[error("secret store error: {0}")] Backend(String),
}
pub trait SecretStore: Send + Sync {
    fn get(&self, key: &SecretKey) -> Result<Option<Credentials>, SecretError>;
    fn set(&self, key: &SecretKey, creds: &Credentials) -> Result<(), SecretError>;
    fn delete(&self, key: &SecretKey) -> Result<(), SecretError>; // Ok if missing
}
pub struct KeyringStore;    // service "dev.ferrolink"; stored value = JSON {username, domain, password}
pub struct MemoryStore { /* private */ } // for tests and /public mode; built with MemoryStore::default()
pub fn default_store() -> Box<dyn SecretStore>; // KeyringStore, or MemoryStore with a logged warning if unavailable
```

## C7 `ferrolink-transport::api` (file `crates/ferrolink-transport/src/api.rs`)

```rust
#[derive(Debug, Clone)]
pub struct PresentedCert { pub der: Vec<u8>, pub sha256_hex: String, pub subject: String, pub issuer: String,
                           pub not_after: String, pub chain_valid: bool }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustDecision { TrustOnce, TrustAndPin, Reject }
/// What the verifier saw. The verifier never blocks on the user: it accepts the handshake and
/// records the check; the session asks the user AFTER the TLS handshake and BEFORE CredSSP sends
/// anything, and closes the connection on Reject.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// ChainValid: platform accepts the chain and no pin is set. PinMatched: equals the pin (compared as
/// lowercase hex without ":" separators). Untrusted: neither, or differs from the pin even if the
/// platform accepts it (owner decision 2026-12-14); `PresentedCert::chain_valid` still says whether it does.
pub enum CertCheck { ChainValid, PinMatched, Untrusted }
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TlsInfo { pub version: String, pub cipher_suite: String, pub kx_group: String, pub pq_hybrid: bool,
                     pub older: bool }
/// Contract change 2026-12-23 (owner decision, docs/notes/old-tls-servers.md): TLS 1.2 with the system's library for
/// connections with `older_tls` on. Same certificate rules as `tls_client_config`. `ConnectionSettings::older_tls:
/// Option<bool>`, `ResolvedSettings::older_tls: bool` and `SessionConfig::older_tls: bool` carry the switch.
pub type OlderTlsStream = tokio_native_tls::TlsStream<tokio::net::TcpStream>;
pub async fn connect_older_tls(host: &str, tcp: tokio::net::TcpStream, pin: Option<CertPin>)
    -> Result<(OlderTlsStream, Arc<PinState>, TlsInfo), TransportError>;
#[derive(Debug, thiserror::Error)]
pub enum TransportError {
    #[error("dns lookup failed for {0}")] Dns(String),
    #[error("connect timeout to {0}")] Timeout(String),
    #[error("connection refused by {0}")] Refused(String),
    #[error("io: {0}")] Io(#[from] std::io::Error),
    #[error("tls: {0}")] Tls(String),
    #[error("certificate rejected")] CertRejected,
    #[error("post-quantum key exchange required but not negotiated")] PqRequired,
}
pub async fn connect_tcp(host: &str, port: u16, timeout: Duration) -> Result<tokio::net::TcpStream, TransportError>;
pub fn tls_client_config(pin: Option<CertPin>, policy: PqPolicy)
    -> Result<(Arc<rustls::ClientConfig>, Arc<PinState>), TransportError>;
/// Records the presented certificate and the check result during the handshake.
pub struct PinState { /* parking_lot::Mutex<Option<(PresentedCert, CertCheck)>> */ }
impl PinState { pub fn outcome(&self) -> Option<(PresentedCert, CertCheck)>; }
pub fn tls_info(conn: &rustls::ClientConnection) -> TlsInfo;
/// SubjectPublicKey bytes of the leaf certificate, as CredSSP binds to them: the content of the
/// `subjectPublicKey` BIT STRING, not the whole SubjectPublicKeyInfo.
pub fn server_public_key(cert_der: &[u8]) -> Result<Vec<u8>, TransportError>;
/// Maps a failed handshake to a TransportError; with PqPolicy::Require a "no shared group"
/// failure becomes `PqRequired`.
pub fn map_handshake_error(err: &std::io::Error, policy: PqPolicy) -> TransportError;
```

### C7b `ferrolink-transport::rdpsec` (T-035, implemented; file `crates/ferrolink-transport/src/rdpsec/`)

Standard RDP Security (RC4) as a filter between the socket and IronRDP. Weak by design: see the module
docs. Used only when `SessionConfig::legacy_security` is true.

```rust
/// Asks a throwaway socket what the server supports: sends an X.224 request offering TLS and CredSSP
/// (no cookie, no user name) and classifies the Connection Confirm. Never sends credentials.
pub async fn probe<S: AsyncRead + AsyncWrite + Unpin>(socket: &mut S) -> Result<ServerChoice, Error>;
pub enum ServerChoice { External(u32), StandardOnly, Refused(u32) }
pub fn classify_confirm(frame: &[u8]) -> Result<ServerChoice, Error>;
/// Starts the security layer on a NEW socket. IronRDP gets `Wrapped::stream`; its Config must have
/// enable_tls=false, enable_credssp=false, enable_standard_rdp_security=true, autologon=true.
pub fn wrap<S: AsyncRead + AsyncWrite + Send + 'static>(socket: S, options: Options) -> Wrapped;
pub struct Wrapped { pub stream: DuplexStream, pub handle: LegacyHandle, pub pump: JoinHandle<Result<(), Error>> }
impl LegacyHandle { pub fn info(&self) -> Info; pub fn failure(&self) -> Option<Error>; }
pub struct Options { pub methods: u32, pub allow_no_encryption: bool, pub strip_cookie: bool } // Default: 40|56|128, false, true
pub struct Info { pub method: u32, pub level: u32, pub x509: bool, pub sent: u32, pub received: u32 } // key_bits()
pub enum Error { Malformed(&'static str), Unsupported(&'static str), Certificate(&'static str),
                 Mac { packet: u32 }, Unencrypted, NoEncryption, Truncated, Random, Io(std::io::ErrorKind) }
```

Flow for T-020 (never silent): connect normally; if the server's answer is `ServerChoice::StandardOnly`
(`probe`, or IronRDP's "server only supports Standard RDP Security" / "server selected STANDARD_RDP_SECURITY")
and `SessionConfig::legacy_security` is false, end with `DisconnectReason::LegacySecurityRequired`;
if true, open a new socket and use `wrap`.

## C8 `ferrolink-session::api` (file `crates/ferrolink-session/src/api.rs`)

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect { pub x: u16, pub y: u16, pub w: u16, pub h: u16 }
/// RGBA8, row-major, width*height*4 bytes. Shared with the UI; UI copies dirty rects to the GPU.
pub struct Framebuffer { pub width: u16, pub height: u16, pub pixels: Vec<u8> }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton { Left, Right, Middle, X1, X2 }
// `Debug` is hand-written and prints the variant name only: the payload is typed input.
#[derive(Clone, PartialEq)]
pub enum InputEvent {
    Key { scancode: u16, extended: bool, down: bool },
    Unicode { ch: char, down: bool },
    MouseMove { x: u16, y: u16 },
    MouseButton { button: MouseButton, down: bool, x: u16, y: u16 },
    Wheel { delta_x: i16, delta_y: i16 }, // in WHEEL_DELTA units (120 per notch)
    ReleaseAllKeys,                        // on focus loss
    Pause,                                 // Pause/Break: needs the E1 prefix, `Key` cannot express it
}
pub enum SessionCommand {
    Input(Vec<InputEvent>),
    Resize { width: u16, height: u16, scale_percent: u16 },
    SendCtrlAltDel,
    ClipboardLocalText(String),          // local clipboard changed
    SetClipboardEnabled(bool),
    CertDecision(TrustDecision),         // answer to SessionEvent::TrustRequired
    Disconnect,
}
#[derive(Debug, Clone, PartialEq)]
pub struct SecurityInfo { pub tls: TlsInfo, pub nla: bool, pub auth: String, // auth: "NTLM" | "Kerberos"
                          /// T-035: Some = session runs on Standard RDP Security (tls default, nla false); the UI shows it as not secure.
                          pub legacy: Option<ferrolink_transport::rdpsec::Info> }
#[derive(Debug, Clone, PartialEq)]
pub enum DisconnectReason { User, Logoff, ServerClosed(String), Network(String), AuthFailed(String),
                            CertRejected, PqRequired, Protocol(String),
                            LegacySecurityRequired /* T-035: server offers only Standard RDP Security and legacy_security was false */ }
pub enum SessionEvent {
    /// As emitted: "dns" then "tcp" (both at the start of the TCP connect), "tls", then "nla"
    /// (CredSSP) or, when TLS is chosen without CredSSP, "licensing" instead of "nla" (the Standard RDP
    /// Security path emits "tcp" and "licensing" too). "capabilities" is declared in the contract but is NOT emitted.
    Stage(&'static str),                 // "dns", "tcp", "tls", "nla", "licensing" ("capabilities" never)
    /// Sent after the TLS handshake when CertCheck == Untrusted; the session waits (no timeout
    /// on our side) for SessionCommand::CertDecision before starting CredSSP.
    // Sent for an untrusted certificate, and whenever a pin exists and the certificate differs from it, even if the system trusts it (owner decision 2026-12-14).
    TrustRequired { cert: PresentedCert, old_pin: Option<CertPin> },
    Connected { security: SecurityInfo, width: u16, height: u16 },
    FrameUpdated { dirty: Vec<Rect> },   // read pixels from SessionHandle::framebuffer
    Resized { width: u16, height: u16 },
    ResizeAvailable,                     // server supports display control; before it: smart sizing
    PointerShape { width: u16, height: u16, hotspot: (u16, u16), rgba: Vec<u8> },
    PointerHidden,
    PointerDefault,
    RemoteClipboardText(String),
    Rtt(std::time::Duration),
    CertificatePinned(CertPin),           // a new pin was accepted; caller stores it
    Disconnected(DisconnectReason),
}
pub struct SessionConfig {
    pub host: String,
    pub port: u16,
    pub settings: ResolvedSettings,
    pub credentials: Credentials,
    pub cert_pin: Option<CertPin>,
    pub client_name: String,             // local hostname truncated to 15 chars
    pub initial_size: (u16, u16),        // physical px
    pub scale_percent: u16,
    pub keyboard_layout: u32,            // Windows KLID, e.g. 0x0409 en-US, 0x0407 de-DE
    pub wake_ui: Arc<dyn Fn() + Send + Sync>, // called after every event push
    pub require_nla: bool,               // the app always sets true; false only for the xrdp test. Overridden by legacy_security == true (see below)
    /// T-035: allow Standard RDP Security. The app sets it only when settings.legacy_security is on AND the
    /// user confirmed the warning for this connect. Never a silent fallback.
    /// Changed by C-2 (wording): when true it overrides `require_nla`: if the server picks Standard RDP
    /// Security only, the session runs on it; `require_nla` is not enforced for that path.
    pub legacy_security: bool,
}
pub struct SessionHandle {
    pub commands: tokio::sync::mpsc::UnboundedSender<SessionCommand>,
    pub events: crossbeam_channel::Receiver<SessionEvent>,
    pub framebuffer: Arc<parking_lot::Mutex<Framebuffer>>,
}
/// Changed by C-2 (wording, documents the implementation): runs the engine on its own thread with its own
/// current-thread tokio runtime. The `rt` handle is ignored; the parameter is kept for signature stability and
/// is named `_rt`. Never blocks.
pub fn spawn_session(cfg: SessionConfig, _rt: &tokio::runtime::Handle) -> SessionHandle;
```

**Never log secrets.** No type that can hold typed keys, clipboard text or credentials derives or
prints `Debug` with its payload. This also covers foreign types: never format IronRDP `Config`,
`Credentials`, `FastPathInputEvent` or `ClipboardMessage`.

### C8b Session internal hook layout (from spike S1; stubs written by C-0)

IronRDP registers static channels (clipboard) and dynamic channels (display control) when the
connector is built, and server-driven reactivation happens inside the active-stage loop. So the
loop owner (T-020) must call every feature from fixed hook points, and later tasks fill bodies only:

| Module | Hooks | Body filled by |
|---|---|---|
| `channels.rs` | `register_all`: one line per feature | T-020 (lines); later tasks add a line only via C-n |
| `input.rs` | `InputState` | T-021 |
| `clipboard.rs` | `ClipEvent`, `ClipAction`, `backend`, `ClipboardState` | T-021 |
| `resize.rs` | `Resizer` | T-021 |
| `engine.rs` | `fn handle_command(..)` dispatches every `SessionCommand` variant to the hooks above | T-020 (complete dispatch) |

```rust
// channels.rs
pub(crate) fn register_all(
    cfg: &SessionConfig,
    builder: ironrdp_connector::ClientConnector,
    clipboard: Option<Box<dyn CliprdrBackend>>, // ironrdp_cliprdr::backend::CliprdrBackend
) -> ironrdp_connector::ClientConnector;

// input.rs (FastPathInputEvent = ironrdp_pdu::input::fast_path::FastPathInputEvent)
#[derive(Default)]
pub(crate) struct InputState(/* ironrdp_input::Database */);
impl InputState {
    pub(crate) fn encode(&mut self, events: Vec<InputEvent>) -> Vec<FastPathInputEvent>;
    pub(crate) fn ctrl_alt_del(&mut self) -> Vec<FastPathInputEvent>;
    pub(crate) fn release_all(&mut self) -> Vec<FastPathInputEvent>;
}

// clipboard.rs (ClipboardMessage, FormatDataRequest from ironrdp_cliprdr). No `Debug` on any.
pub(crate) enum ClipEvent {
    Channel(ClipboardMessage),
    ServerWantsText(FormatDataRequest),
    RemoteText(String),
}
/// What the engine must do with a `ClipEvent`.
pub(crate) enum ClipAction { Nothing, Send(ClipboardMessage), Emit(String) }
pub(crate) fn backend(
    cfg: &SessionConfig,
    events: tokio::sync::mpsc::UnboundedSender<ClipEvent>,
) -> Option<Box<dyn CliprdrBackend>>;
/// `Default`: enabled, no local text.
pub(crate) struct ClipboardState { /* enabled: bool, local: Option<String> */ }
impl ClipboardState {
    pub(crate) fn on_local_text(&mut self, text: String) -> Option<ClipboardMessage>;
    /// Changed by C-2: returns the message that announces the current local text when redirection is turned
    /// on (Some only if enabled and local text exists); None when turned off or there is no text.
    /// The engine sends the returned message like the one from `on_local_text`. Never log the text.
    pub(crate) fn set_enabled(&mut self, enabled: bool) -> Option<ClipboardMessage>;
    pub(crate) fn on_event(&mut self, event: ClipEvent) -> ClipAction;
}

// resize.rs
#[derive(Default)]
pub(crate) struct Resizer { /* T-021 */ }
impl Resizer {
    pub(crate) fn request(&mut self, width: u16, height: u16, scale_percent: u16,
                          now: tokio::time::Instant);
    /// Some((width, height, scale_percent)) = send now. Call only while display control is ready.
    pub(crate) fn poll(&mut self, now: tokio::time::Instant) -> Option<(u16, u16, u16)>;
    pub(crate) fn applied(&mut self, width: u16, height: u16);
}
```

The backend cannot call the clipboard channel itself, so it queues `ClipEvent`s and `engine.rs`
(T-020) must:

- keep the `ClipEvent` receiver in its `select!`: pass each event to `ClipboardState::on_event`,
  then send through `get_svc_processor_mut::<CliprdrClient>()` +
  `process_svc_processor_messages`, or emit `RemoteClipboardText`;
- send what `ClipboardState::on_local_text` and `ClipboardState::set_enabled` return the same way;
- call `Resizer::poll` on a 100 ms tick while display control is ready, and pass the result to
  `ActiveStage::encode_resize`;
- call `Resizer::applied` after connect and after each reactivation;
- emit `SessionEvent::ResizeAvailable` once, when `display_control_ready()` is first `Some(true)`;
- call `CliprdrClient::drive_timeouts` every 5 s.

The stubs have log-only bodies (T-020 keeps them that way; they log the hook name only, never
arguments or results). Each stub module carries `#![expect(dead_code)]`: T-020 removes it from `channels.rs` and
`resize.rs` when it adds the call sites, T-021 from `input.rs` and `clipboard.rs` when it fills the bodies. 1.0 hook points (`auth.rs`, `gateway.rs`, `clipboard_files.rs`, `drive/`,
`audio.rs`) are created the same way by C-1.

## C9 `ferrolink-ui` entry points (file `crates/ferrolink-ui/src/api.rs`)

```rust
pub struct LauncherDeps { pub store: Store, pub secrets: Arc<dyn SecretStore>, pub exe: PathBuf }
pub fn run_launcher(deps: LauncherDeps) -> anyhow::Result<()>;          // eframe app, blocks until closed
pub struct SessionWindowDeps {
    pub store: Store, pub secrets: Arc<dyn SecretStore>,
    pub connection: Connection, pub settings: ResolvedSettings,
    pub public_mode: bool, pub start_fullscreen: bool,
}
/// Runs a winit event loop with one session window; returns the process exit code (see 00-overview §4).
pub fn run_session_window(deps: SessionWindowDeps) -> anyhow::Result<i32>;
pub fn run_edit_dialog(store: Store, rdp_path: PathBuf) -> anyhow::Result<()>; // /edit
pub fn list_monitors() -> anyhow::Result<Vec<MonitorInfo>>;            // /l
// module `os_integration` (macOS "open documents"; T-027 fills `platform/macos.rs`)
/// Call on the main thread before `run_app` / `run_native`; `wake` runs when files arrived.
/// Does nothing off macOS.
pub fn install_open_handler(wake: impl Fn() + Send + Sync + 'static);
/// Returns and clears the files received so far. Never blocks; files arrive only while the
/// event loop runs. Always empty off macOS.
pub fn take_opened_files() -> Vec<PathBuf>;
#[derive(Debug, Clone)] pub struct MonitorInfo { pub id: u32, pub name: String, pub x: i32, pub y: i32,
                                                 pub width: u32, pub height: u32, pub scale: f32, pub primary: bool }
```

## Change 2026-12-16: the per-connection switch is consent (owner decision)

A connection whose own `legacy_security` is `Some(true)` connects to a Standard-RDP-Security-only
server without the warning dialog. Defaults, profiles and .rdp files never count. Without the
switch the warning shows and "Connect anyway" applies to that attempt only. This replaces "the
warning appears on every connect" wherever the plan and review documents say so.

## 1.0, milestone 1: folders, tags, import

Owner decisions (2026-12-22) that replace the C-1 text where they differ:

- `schema_version` stays **1**. Folders, tags and folder ids are already in the v1 format and 0.5.x versions keep them when they write, so a bump would only lock users out of older versions. No migration.
- Expanded folders are stored in `state.toml` (`StateFile::expanded_folders`), not in `settings.toml`.
- No bulk edit in this milestone (`bulk_update` is dropped from C-1 item 1 for now).
- This milestone does not depend on T-033 or on the spikes (S2 to S7). It may run before them.

### C2 additions (`ferrolink-core::store`, file `store/folders.rs`)

```rust
// StoreError gains:
#[error("{0}")] Invalid(String),            // a rule was broken; the text is a sentence for the user
#[error("folder not found: {0}")] FolderNotFound(FolderId),

// StateFile gains (serde default, old files load):
pub expanded_folders: Vec<FolderId>,         // no duplicates; dropped when the folder no longer exists

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteFolderMode { MoveChildrenToParent, DeleteChildren }

#[derive(Debug, Clone)]
pub struct DeletedFolder {
    pub folders: Vec<Folder>,                // removed folders as they were; the deleted folder first
    pub connections: Vec<Connection>,        // removed connections as they were (DeleteChildren only)
    pub moved_folders: Vec<FolderId>,        // sub-folders moved to the parent (MoveChildrenToParent)
    pub moved_connections: Vec<ConnectionId>,// connections moved to the parent (MoveChildrenToParent)
    pub root: FolderId,                      // id of the deleted folder
}

impl Store {
    pub fn folder(&self, id: FolderId) -> Option<&Folder>;
    /// Sorted by name ignoring case, then id. `None` also returns folders that would be hidden
    /// otherwise: a missing parent, and one folder (smallest id) of each parent cycle.
    pub fn child_folders(&self, parent: Option<FolderId>) -> Vec<&Folder>;
    /// Sorted by name then host, ignoring case. `None` also returns connections whose folder does not exist.
    pub fn connections_in(&self, folder: Option<FolderId>) -> Vec<&Connection>;
    /// Name trimmed. Empty name, '/' in the name, missing parent, cycle, or more than 32 levels
    /// (the folder's own subtree included) -> Invalid. Validated on the re-read data; nothing is written on error.
    pub fn upsert_folder(&mut self, folder: Folder) -> Result<(), StoreError>;
    /// MoveChildrenToParent re-parents sub-folders and connections (a loop can make a child the
    /// target itself; it then goes to the top level). DeleteChildren removes the whole subtree.
    /// Survives cycles in the data.
    pub fn delete_folder(&mut self, id: FolderId, mode: DeleteFolderMode) -> Result<DeletedFolder, StoreError>;
    /// Undo in one write. Items whose id exists again are left alone. Moved items go back only
    /// if they still exist and still sit where the delete put them. A folder whose parent is gone
    /// is restored at the top level.
    pub fn restore_folder(&mut self, deleted: DeletedFolder) -> Result<(), StoreError>;
    /// FolderNotFound for an unknown folder (not for `None`), NotFound for an unknown connection.
    pub fn move_connection(&mut self, id: ConnectionId, folder: Option<FolderId>) -> Result<(), StoreError>;
    pub fn set_tags(&mut self, id: ConnectionId, tags: Vec<String>) -> Result<(), StoreError>;
    /// Trim, drop empty, drop duplicates ignoring case (first spelling kept), order kept.
    pub fn clean_tags(tags: impl IntoIterator<Item = String>) -> Vec<String>;
    /// Distinct ignoring case, sorted.
    pub fn all_tags(&self) -> Vec<String>;
    /// "Datacenter/Web"; "" for an unknown folder. Loop-safe.
    pub fn folder_path(&self, id: FolderId) -> String;
    /// Case-insensitive. The last segment is the connection name; a name may contain '/', so the
    /// longest folder match is tried first. A path without a folder matches a top-level connection.
    pub fn find_by_path(&self, path: &str) -> Option<&Connection>;
    /// Folders and connections in one atomic write. Folders are checked like `upsert_folder`
    /// against the resulting tree; a connection must name a folder of the result
    /// (FolderNotFound otherwise); an id listed twice -> Invalid. Replaces items with the same id.
    pub fn import_batch(&mut self, folders: Vec<Folder>, connections: Vec<Connection>) -> Result<(), StoreError>;
    /// Expanding an unknown folder -> FolderNotFound. Collapsing never fails.
    pub fn set_folder_expanded(&mut self, id: FolderId, expanded: bool) -> Result<(), StoreError>;
}
```

`Store::find(query)` changes: a query starting with `tag:` returns the connections with a tag that
starts with the rest (every tagged connection for `tag:` alone), sorted by name. Other queries keep
their order (exact, prefix, substring) and add a tag substring with rank 3, so tags come last.
`find_exact` (used by the CLI `/v:` and `--open` path) does not look at tags, so a tag match
never starts a connection from the command line.

### C11 `ferrolink-import::api` (crate `crates/ferrolink-import`, file `src/api.rs`)

Security rule: an import never sets `legacy_security`, never sets a certificate pin, and never
writes a password unless `ImportOptions::save_passwords` is true.

```rust
#[derive(Debug)]
pub enum ImportSource {
    MRemoteNg { path: PathBuf, password: Option<SecretString> },
    RdcMan { path: PathBuf },
    RdpFiles(Vec<PathBuf>),
}

#[derive(Clone, Default)]
pub struct ImportPlan {
    pub folders: Vec<Folder>,
    pub connections: Vec<Connection>,
    pub credentials: Vec<(ConnectionId, Credentials)>,
    pub profiles: Vec<Profile>,                             // credentials found (.rdg)
    pub profile_passwords: Vec<(ProfileId, Credentials)>,   // saved only with save_passwords
    pub warnings: Vec<String>,
}
// Debug shows counts only.

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("cannot read {path}: {source}")] Io { path: PathBuf, source: std::io::Error },
    #[error("{0}")] Format(String),
    #[error("the master password of the file is wrong")] WrongPassword,
    #[error("the store refused the import: {0}")] Store(#[from] StoreError),
}

#[derive(Debug, Clone, Default)]
pub struct ImportOptions { pub under: Option<FolderId>, pub save_passwords: bool, pub skip_existing: bool }

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportSummary { pub folders: usize, pub connections: usize, pub skipped_existing: usize, pub passwords: usize, pub warnings: Vec<String> }

pub fn plan_import(src: &ImportSource) -> Result<ImportPlan, ImportError>;   // dispatches to mremoteng::plan, rdcman::plan, rdpbatch::plan
pub fn apply_import(plan: ImportPlan, store: &mut Store, secrets: &dyn SecretStore, options: &ImportOptions) -> Result<ImportSummary, ImportError>; // delegates to apply.rs
```

Module stubs (signatures fixed; bodies return `ImportError::Format("not available yet")` until their task is built):
`mremoteng::plan(path: &Path, password: Option<&SecretString>)` (V-013), `rdcman::plan(path: &Path)` (V-014), `rdpbatch::plan(paths: &[PathBuf])` (V-014), `apply::apply(plan, store, secrets, options)` (V-014).

Dependency versions resolved together: `aes-gcm` 0.10.3, `pbkdf2` 0.13.0, `sha1` 0.11.0 (the workspace pins, no change).

## 1.0, credential management (2026-12-23)

`Profile` gains `notes: String` (serde default; schema stays 1). New in `ferrolink-core`:
`model::login_profile`, `Store::login_for`, `Store::delete_profile`, `Store::profile_usage`,
`store::ProfileUsage`, `StoreError::ProfileNotFound`, `Store::is_read_only`. The login order is in
`docs/design/credentials.md`.

Contract change 2026-12-23 (owner approved): `ImportPlan::profiles` and `profile_passwords`, `ImportSummary::credentials`, and `Store::import_batch(folders, connections, profiles)`, all in one write.

## 1.0, backup and restore (2026-12-24)

Additions only. New in `ferrolink-core`: `Store::restore`, `Store::default_overrides`,
`store::Restore`, `store::Restored`. New module `ferrolink_import::backup` (file format version 1:
JSON; connections readable, credentials Argon2id and ChaCha20-Poly1305). New dependencies of
`ferrolink-import`: `argon2`, `chacha20poly1305`, `getrandom`, `serde`, `serde_json`.
