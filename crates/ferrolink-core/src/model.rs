//! Owned by T-010: core data model and settings resolution (Contract C1).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Identifier of a saved connection.
pub type ConnectionId = uuid::Uuid;
/// Identifier of a profile.
pub type ProfileId = uuid::Uuid;
/// Identifier of a folder (used from 1.0).
pub type FolderId = uuid::Uuid;

/// How the remote desktop is sized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DisplayMode {
    /// Remote size follows the session window.
    FitWindow,
    /// Full screen on the current monitor.
    Fullscreen,
    /// Fixed remote size.
    Fixed { width: u16, height: u16 },
}

/// Color depth of the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorDepth {
    /// 16 bits per pixel.
    Bpp16,
    /// 32 bits per pixel.
    Bpp32,
}

/// Clipboard redirection mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipboardMode {
    /// No clipboard redirection.
    Off,
    /// Text only.
    Text,
    /// Text and files.
    TextAndFiles,
}

/// Post-quantum key exchange policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PqPolicy {
    /// Classic key exchange only.
    Off,
    /// Offer hybrid groups first.
    Prefer,
    /// Fail unless a hybrid group is negotiated.
    Require,
}

/// Gateway or proxy used to reach the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Gateway {
    /// No gateway or proxy (named Direct so it never reads like `Option::None`).
    Direct,
    /// Remote Desktop Gateway.
    RdGateway {
        host: String,
        port: u16,
        use_target_credentials: bool,
    },
    /// SOCKS5 proxy.
    Socks5 {
        host: String,
        port: u16,
        username: Option<String>,
    },
    /// HTTP CONNECT proxy.
    HttpConnect {
        host: String,
        port: u16,
        username: Option<String>,
    },
    /// SSH jump host.
    SshJump {
        host: String,
        port: u16,
        username: String,
    },
}

/// Every field optional: `None` means "inherit".
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConnectionSettings {
    /// TCP port of the server.
    pub port: Option<u16>,
    /// User name.
    pub username: Option<String>,
    /// Logon domain.
    pub domain: Option<String>,
    /// Admin session (`/admin`).
    pub admin_session: Option<bool>,
    /// Display mode.
    pub display: Option<DisplayMode>,
    /// Color depth.
    pub color_depth: Option<ColorDepth>,
    /// Remote scale, 100..=200 in steps of 25; `None` at Defaults level means "follow local".
    pub remote_scale_percent: Option<u16>,
    /// Scale the remote image to the window.
    pub smart_sizing: Option<bool>,
    /// Clipboard redirection.
    pub clipboard: Option<ClipboardMode>,
    /// Always prompt for credentials.
    pub prompt_for_credentials: Option<bool>,
    /// Gateway or proxy.
    pub gateway: Option<Gateway>,
    /// Post-quantum policy.
    pub pq_policy: Option<PqPolicy>,
    /// Redirected local folder (1.0).
    pub redirect_folder: Option<std::path::PathBuf>,
    /// Audio output (1.0).
    pub audio: Option<bool>,
    /// SSH port (1.0).
    pub ssh_port: Option<u16>,
    /// SSH user name (1.0).
    pub ssh_username: Option<String>,
    /// Allow Standard RDP Security (RC4) for servers that offer nothing else. `None` inherits;
    /// the default is off. Never set by an import or a `.rdp` file without the user's say.
    pub legacy_security: Option<bool>,
    /// Use the system's TLS library, which also offers older (CBC) encryption. `None` is off.
    /// Never set by an import or a `.rdp` file.
    pub older_tls: Option<bool>,
    /// Windows keyboard layout id sent to the server; `None` inherits.
    pub keyboard_layout: Option<u32>,
}

/// Fully resolved values used to start a session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedSettings {
    /// TCP port of the server.
    pub port: u16,
    /// User name.
    pub username: Option<String>,
    /// Logon domain.
    pub domain: Option<String>,
    /// Admin session (`/admin`).
    pub admin_session: bool,
    /// Display mode.
    pub display: DisplayMode,
    /// Color depth.
    pub color_depth: ColorDepth,
    /// Remote scale; `None` means follow the local scale.
    pub remote_scale_percent: Option<u16>,
    /// Scale the remote image to the window.
    pub smart_sizing: bool,
    /// Clipboard redirection.
    pub clipboard: ClipboardMode,
    /// Always prompt for credentials.
    pub prompt_for_credentials: bool,
    /// Gateway or proxy.
    pub gateway: Gateway,
    /// Post-quantum policy.
    pub pq_policy: PqPolicy,
    /// Redirected local folder (1.0).
    pub redirect_folder: Option<std::path::PathBuf>,
    /// Audio output (1.0).
    pub audio: bool,
    /// SSH port (1.0).
    pub ssh_port: u16,
    /// SSH user name (1.0).
    pub ssh_username: Option<String>,
    /// Standard RDP Security (RC4) is allowed for this connection (still needs the user's
    /// confirmation per connect). Default false.
    pub legacy_security: bool,
    /// Older TLS encryption (CBC) is allowed for this connection. Default false.
    pub older_tls: bool,
    /// Windows keyboard layout id sent to the server; `None` follows the system.
    pub keyboard_layout: Option<u32>,
}

impl ResolvedSettings {
    /// The "Microsoft RDP direct" preset (decision D6).
    pub fn microsoft_rdp_direct() -> Self {
        Self {
            port: 3389,
            username: None,
            domain: None,
            admin_session: false,
            display: DisplayMode::FitWindow,
            color_depth: ColorDepth::Bpp32,
            remote_scale_percent: None,
            smart_sizing: false,
            clipboard: ClipboardMode::Text,
            prompt_for_credentials: false,
            gateway: Gateway::Direct,
            pq_policy: PqPolicy::Prefer,
            redirect_folder: None,
            audio: false,
            ssh_port: 22,
            ssh_username: None,
            legacy_security: false,
            older_tls: false,
            keyboard_layout: None,
        }
    }
}

/// A pinned server certificate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CertPin {
    /// Lowercase hex SHA-256 (64 chars) of the leaf certificate DER.
    pub sha256_hex: String,
    /// Certificate subject.
    pub subject: String,
    /// When the certificate was first trusted.
    pub first_seen: DateTime<Utc>,
}

/// A named set of settings shared by connections.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    /// Profile id.
    pub id: ProfileId,
    /// Display name.
    pub name: String,
    /// Settings of this profile.
    pub settings: ConnectionSettings,
    /// Free-form notes about the credential (1.0); never secret.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
}

/// A folder in the connection tree (1.0).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Folder {
    /// Folder id.
    pub id: FolderId,
    /// Display name.
    pub name: String,
    /// Parent folder, `None` at the root.
    pub parent: Option<FolderId>,
    /// Settings inherited by the contents.
    pub settings: ConnectionSettings,
    /// Profile inherited by the contents.
    pub profile: Option<ProfileId>,
}

/// A saved connection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Connection {
    /// Connection id.
    pub id: ConnectionId,
    /// Display name.
    pub name: String,
    /// FQDN, IPv4 or IPv6 (no brackets, no port).
    pub host: String,
    /// Shown in the favorites section.
    pub favorite: bool,
    /// Containing folder (1.0).
    #[serde(default)]
    pub folder: Option<FolderId>,
    /// Assigned profile.
    #[serde(default)]
    pub profile: Option<ProfileId>,
    /// Free-form tags (1.0).
    #[serde(default)]
    pub tags: Vec<String>,
    /// Per-connection overrides.
    #[serde(default)]
    pub settings: ConnectionSettings,
    /// Pinned server certificate.
    #[serde(default)]
    pub cert_pin: Option<CertPin>,
    /// Unknown .rdp keys kept for round-trip export, key = "name:type", value = raw value.
    #[serde(default)]
    pub extra_rdp: std::collections::BTreeMap<String, String>,
    /// Remote protocol of this connection. Never inherited from folders, profiles or defaults.
    #[serde(default, skip_serializing_if = "Protocol::is_default")]
    pub protocol: Protocol,
    /// VNC only: connect without the "not encrypted" warning. Set by the user for this
    /// connection alone; imports and backup restores always reset it to false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub vnc_without_warning: bool,
}

/// Port of a VNC server when the connection names none.
pub const VNC_DEFAULT_PORT: u16 = 5900;

/// Remote protocol of one connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    /// Remote Desktop Protocol (default).
    #[default]
    Rdp,
    /// VNC, as offered by macOS Screen Sharing.
    Vnc,
}

impl Protocol {
    /// True for the default protocol, so that it is not written to files.
    pub fn is_default(&self) -> bool {
        *self == Self::Rdp
    }
}

impl Connection {
    /// New connection with a fresh UUID, name = short host name (text before the first '.',
    /// unless host is an IP).
    pub fn new(host: &str) -> Self {
        let host = host.trim().to_string();
        let name = short_name(&host).to_string();
        Self {
            id: uuid::Uuid::new_v4(),
            name,
            host,
            favorite: false,
            folder: None,
            profile: None,
            tags: Vec::new(),
            settings: ConnectionSettings::default(),
            cert_pin: None,
            extra_rdp: std::collections::BTreeMap::new(),
            protocol: Protocol::Rdp,
            vnc_without_warning: false,
        }
    }

    /// VNC port: the connection's own port, else 5900. Folder, profile and default ports never
    /// apply to VNC.
    pub fn vnc_port(&self) -> u16 {
        self.settings.port.unwrap_or(VNC_DEFAULT_PORT)
    }
}

/// The text before the first '.', unless that would hide what the user typed: IP addresses
/// (also with a port or in brackets) and names whose first label is empty stay whole.
fn short_name(host: &str) -> &str {
    let without_port = match host.rsplit_once(':') {
        Some((addr, port)) if !addr.contains(':') && port.parse::<u16>().is_ok() => addr,
        _ => host,
    };
    let bare = without_port.trim_start_matches('[').trim_end_matches(']');
    if bare.parse::<std::net::IpAddr>().is_ok() || host.parse::<std::net::SocketAddr>().is_ok() {
        return host;
    }
    match without_port.split('.').next() {
        Some(first) if !first.is_empty() => first,
        _ => host,
    }
}

/// Outcome of a connection attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectResult {
    /// The session was established.
    Connected,
    /// Authentication failed.
    AuthFailed,
    /// Network or protocol failure.
    NetworkError,
    /// The server certificate was rejected.
    CertRejected,
    /// The user cancelled.
    Cancelled,
}

/// One entry of the recent connections list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecentEntry {
    /// Saved connection, if any.
    pub connection_id: Option<ConnectionId>,
    /// Host name or address.
    pub host: String,
    /// TCP port.
    pub port: u16,
    /// Time of the attempt.
    pub at: DateTime<Utc>,
    /// Outcome of the attempt.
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
) -> ResolvedSettings {
    let chain = settings_chain(conn, folders, profiles);
    let c = &chain;
    ResolvedSettings {
        port: first_some(c, |s| &s.port).unwrap_or(defaults.port),
        username: first_some(c, |s| &s.username).or_else(|| defaults.username.clone()),
        domain: first_some(c, |s| &s.domain).or_else(|| defaults.domain.clone()),
        admin_session: first_some(c, |s| &s.admin_session).unwrap_or(defaults.admin_session),
        display: first_some(c, |s| &s.display).unwrap_or(defaults.display),
        color_depth: first_some(c, |s| &s.color_depth).unwrap_or(defaults.color_depth),
        remote_scale_percent: first_some(c, |s| &s.remote_scale_percent)
            .or(defaults.remote_scale_percent),
        smart_sizing: first_some(c, |s| &s.smart_sizing).unwrap_or(defaults.smart_sizing),
        clipboard: first_some(c, |s| &s.clipboard).unwrap_or(defaults.clipboard),
        prompt_for_credentials: first_some(c, |s| &s.prompt_for_credentials)
            .unwrap_or(defaults.prompt_for_credentials),
        gateway: first_some(c, |s| &s.gateway).unwrap_or_else(|| defaults.gateway.clone()),
        pq_policy: first_some(c, |s| &s.pq_policy).unwrap_or(defaults.pq_policy),
        redirect_folder: first_some(c, |s| &s.redirect_folder)
            .or_else(|| defaults.redirect_folder.clone()),
        audio: first_some(c, |s| &s.audio).unwrap_or(defaults.audio),
        ssh_port: first_some(c, |s| &s.ssh_port).unwrap_or(defaults.ssh_port),
        ssh_username: first_some(c, |s| &s.ssh_username).or_else(|| defaults.ssh_username.clone()),
        legacy_security: first_some(c, |s| &s.legacy_security).unwrap_or(defaults.legacy_security),
        older_tls: first_some(c, |s| &s.older_tls).unwrap_or(defaults.older_tls),
        keyboard_layout: first_some(c, |s| &s.keyboard_layout).or(defaults.keyboard_layout),
    }
}

/// Upper bound on folder nesting followed by `resolve`.
const MAX_FOLDER_DEPTH: usize = 32;

/// Settings layers in resolution order (first is the strongest). Missing profiles and
/// folders are skipped; folder cycles and chains deeper than `MAX_FOLDER_DEPTH` stop the walk.
fn settings_chain<'a>(
    conn: &'a Connection,
    folders: &'a [Folder],
    profiles: &'a [Profile],
) -> Vec<&'a ConnectionSettings> {
    let profile_settings =
        |id: ProfileId| profiles.iter().find(|p| p.id == id).map(|p| &p.settings);
    let mut chain = vec![&conn.settings];
    chain.extend(conn.profile.and_then(profile_settings));
    let mut visited: Vec<FolderId> = Vec::new();
    let mut next = conn.folder;
    while let Some(id) = next {
        if visited.len() >= MAX_FOLDER_DEPTH || visited.contains(&id) {
            break;
        }
        let Some(folder) = folders.iter().find(|f| f.id == id) else {
            break;
        };
        visited.push(id);
        chain.push(&folder.settings);
        chain.extend(folder.profile.and_then(profile_settings));
        next = folder.parent;
    }
    chain
}

/// The credential a connection logs in with when it has no saved password of its own
/// (steps 2 to 4 of docs/design/credentials.md): the connection's credential, else the nearest
/// folder's default credential. A connection or folder that names its own user does not inherit
/// past itself. Dangling ids are skipped; folder cycles and chains deeper than `MAX_FOLDER_DEPTH`
/// stop the walk.
pub fn login_profile(
    conn: &Connection,
    folders: &[Folder],
    profiles: &[Profile],
) -> Option<ProfileId> {
    let exists = |id: &ProfileId| profiles.iter().any(|p| p.id == *id);
    if let Some(id) = conn.profile.filter(exists) {
        return Some(id);
    }
    if names_user(&conn.settings) {
        return None;
    }
    let mut visited: Vec<FolderId> = Vec::new();
    let mut next = conn.folder;
    while let Some(id) = next {
        if visited.len() >= MAX_FOLDER_DEPTH || visited.contains(&id) {
            break;
        }
        let Some(folder) = folders.iter().find(|f| f.id == id) else {
            break;
        };
        if let Some(id) = folder.profile.filter(exists) {
            return Some(id);
        }
        if names_user(&folder.settings) {
            break;
        }
        visited.push(id);
        next = folder.parent;
    }
    None
}

/// True when the settings name their own user.
fn names_user(settings: &ConnectionSettings) -> bool {
    settings
        .username
        .as_deref()
        .is_some_and(|u| !u.trim().is_empty())
}

/// First `Some` value of one optional field across the layers, cloned.
fn first_some<T: Clone>(
    chain: &[&ConnectionSettings],
    get: impl Fn(&ConnectionSettings) -> &Option<T>,
) -> Option<T> {
    chain.iter().find_map(|s| get(s).clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn profile(name: &str, settings: ConnectionSettings) -> Profile {
        Profile {
            id: uuid::Uuid::new_v4(),
            name: name.to_string(),
            settings,
            notes: String::new(),
        }
    }

    fn folder(
        parent: Option<FolderId>,
        settings: ConnectionSettings,
        profile: Option<ProfileId>,
    ) -> Folder {
        Folder {
            id: uuid::Uuid::new_v4(),
            name: "folder".to_string(),
            parent,
            settings,
            profile,
        }
    }

    fn defaults() -> ResolvedSettings {
        ResolvedSettings::microsoft_rdp_direct()
    }

    #[test]
    fn preset_values() {
        let p = ResolvedSettings::microsoft_rdp_direct();
        assert_eq!(p.port, 3389);
        assert_eq!(p.username, None);
        assert_eq!(p.domain, None);
        assert!(!p.admin_session);
        assert_eq!(p.display, DisplayMode::FitWindow);
        assert_eq!(p.color_depth, ColorDepth::Bpp32);
        assert_eq!(p.remote_scale_percent, None);
        assert!(!p.smart_sizing);
        assert_eq!(p.clipboard, ClipboardMode::Text);
        assert!(!p.prompt_for_credentials);
        assert_eq!(p.gateway, Gateway::Direct);
        assert_eq!(p.pq_policy, PqPolicy::Prefer);
        assert_eq!(p.redirect_folder, None);
        assert!(!p.audio);
        assert_eq!(p.ssh_port, 22);
        assert_eq!(p.ssh_username, None);
    }

    #[test]
    fn new_derives_short_name() {
        let a = Connection::new("  server01.corp.example.com ");
        assert_eq!(a.name, "server01");
        assert_eq!(a.host, "server01.corp.example.com");
        assert!(!a.favorite);
        assert_eq!(a.settings, ConnectionSettings::default());
        let b = Connection::new("localhost");
        assert_eq!(b.name, "localhost");
        assert_ne!(a.id, b.id, "each connection gets a fresh id");
    }

    #[test]
    fn new_ip_keeps_full_name() {
        let c = Connection::new("192.168.1.10");
        assert_eq!(c.name, "192.168.1.10");
        assert_eq!(c.host, "192.168.1.10");
    }

    #[test]
    fn new_ipv6_keeps_full_name() {
        let c = Connection::new("fe80::1");
        assert_eq!(c.name, "fe80::1");
        let d = Connection::new("2001:db8::1");
        assert_eq!(d.name, "2001:db8::1");
        assert_eq!(d.host, "2001:db8::1");
    }

    #[test]
    fn new_name_for_ports_brackets_and_odd_hosts() {
        for (host, name) in [
            ("10.0.0.5:3389", "10.0.0.5:3389"),
            ("[fe80::1]:3389", "[fe80::1]:3389"),
            ("[2001:db8::1]", "[2001:db8::1]"),
            ("srv01.example.com:3390", "srv01"),
            ("srv01:3390", "srv01"),
            (".example", ".example"),
            ("", ""),
        ] {
            assert_eq!(Connection::new(host).name, name, "{host}");
        }
    }

    #[test]
    fn resolve_connection_overrides_defaults() {
        let mut conn = Connection::new("host.example");
        conn.settings.port = Some(4000);
        let mut d = defaults();
        d.port = 3390;
        d.username = Some("default-user".to_string());
        let r = resolve(&conn, &[], &[], &d);
        assert_eq!(r.port, 4000);
        assert_eq!(r.username.as_deref(), Some("default-user"));
    }

    #[test]
    fn legacy_security_is_off_by_default_and_inherits() {
        assert!(!ResolvedSettings::microsoft_rdp_direct().legacy_security);
        assert_eq!(ConnectionSettings::default().legacy_security, None);
        let mut conn = Connection::new("host.example");
        assert!(!resolve(&conn, &[], &[], &defaults()).legacy_security);
        let p = profile(
            "p",
            ConnectionSettings {
                legacy_security: Some(true),
                ..Default::default()
            },
        );
        conn.profile = Some(p.id);
        assert!(resolve(&conn, &[], std::slice::from_ref(&p), &defaults()).legacy_security);
        // an explicit off on the connection beats the profile
        conn.settings.legacy_security = Some(false);
        assert!(!resolve(&conn, &[], &[p], &defaults()).legacy_security);
    }

    #[test]
    fn keyboard_layout_inherits_and_overrides() {
        assert_eq!(
            ResolvedSettings::microsoft_rdp_direct().keyboard_layout,
            None
        );
        assert_eq!(ConnectionSettings::default().keyboard_layout, None);
        let mut conn = Connection::new("host.example");
        assert_eq!(resolve(&conn, &[], &[], &defaults()).keyboard_layout, None);
        let mut d = defaults();
        d.keyboard_layout = Some(0x0407);
        assert_eq!(resolve(&conn, &[], &[], &d).keyboard_layout, Some(0x0407));
        let p = profile(
            "p",
            ConnectionSettings {
                keyboard_layout: Some(0x0807),
                ..Default::default()
            },
        );
        conn.profile = Some(p.id);
        let via_profile = resolve(&conn, &[], std::slice::from_ref(&p), &d);
        assert_eq!(via_profile.keyboard_layout, Some(0x0807));
        // the connection's own choice beats the profile
        conn.settings.keyboard_layout = Some(0x040C);
        assert_eq!(resolve(&conn, &[], &[p], &d).keyboard_layout, Some(0x040C));
    }

    #[test]
    fn resolve_profile_between_connection_and_defaults() {
        let p = profile(
            "p",
            ConnectionSettings {
                port: Some(3390),
                domain: Some("PROFILE".into()),
                ..Default::default()
            },
        );
        let mut conn = Connection::new("host.example");
        conn.profile = Some(p.id);
        conn.settings.domain = Some("CONN".into());
        let r = resolve(&conn, &[], std::slice::from_ref(&p), &defaults());
        assert_eq!(r.port, 3390, "profile beats defaults");
        assert_eq!(
            r.domain.as_deref(),
            Some("CONN"),
            "connection beats profile"
        );
    }

    #[test]
    fn resolve_connection_profile_beats_folder() {
        let p = profile(
            "p",
            ConnectionSettings {
                username: Some("from-profile".into()),
                ..Default::default()
            },
        );
        let f = folder(
            None,
            ConnectionSettings {
                username: Some("from-folder".into()),
                ..Default::default()
            },
            None,
        );
        let mut conn = Connection::new("host.example");
        conn.profile = Some(p.id);
        conn.folder = Some(f.id);
        let r = resolve(
            &conn,
            std::slice::from_ref(&f),
            std::slice::from_ref(&p),
            &defaults(),
        );
        assert_eq!(r.username.as_deref(), Some("from-profile"));
    }

    #[test]
    fn resolve_folder_profile_after_folder_settings() {
        let p = profile(
            "p",
            ConnectionSettings {
                domain: Some("PROFILE".into()),
                ..Default::default()
            },
        );
        let mut conn = Connection::new("host.example");
        conn.folder = Some(uuid::Uuid::nil());
        // Folder with only a profile: the profile's domain applies.
        let f1 = Folder {
            id: uuid::Uuid::nil(),
            ..folder(None, ConnectionSettings::default(), Some(p.id))
        };
        let r1 = resolve(
            &conn,
            std::slice::from_ref(&f1),
            std::slice::from_ref(&p),
            &defaults(),
        );
        assert_eq!(r1.domain.as_deref(), Some("PROFILE"));
        // Folder settings beat the folder's profile.
        let f2 = Folder {
            id: uuid::Uuid::nil(),
            ..folder(
                None,
                ConnectionSettings {
                    domain: Some("FOLDER".into()),
                    ..Default::default()
                },
                Some(p.id),
            )
        };
        let r2 = resolve(
            &conn,
            std::slice::from_ref(&f2),
            std::slice::from_ref(&p),
            &defaults(),
        );
        assert_eq!(r2.domain.as_deref(), Some("FOLDER"));
    }

    #[test]
    fn resolve_folder_chain_nearest_wins() {
        let root = folder(
            None,
            ConnectionSettings {
                port: Some(2000),
                ssh_port: Some(2200),
                ..Default::default()
            },
            None,
        );
        let mid = folder(
            Some(root.id),
            ConnectionSettings {
                port: Some(4000),
                ..Default::default()
            },
            None,
        );
        let leaf = folder(Some(mid.id), ConnectionSettings::default(), None);
        let mut conn = Connection::new("host.example");
        conn.folder = Some(leaf.id);
        let folders = [leaf, mid, root];
        let r = resolve(&conn, &folders, &[], &defaults());
        assert_eq!(r.port, 4000, "nearest folder with a value wins");
        assert_eq!(
            r.ssh_port, 2200,
            "root value used when nearer levels are unset"
        );
    }

    #[test]
    fn resolve_folder_cycle_terminates() {
        let a_id = uuid::Uuid::new_v4();
        let b_id = uuid::Uuid::new_v4();
        let a = Folder {
            id: a_id,
            name: "a".into(),
            parent: Some(b_id),
            settings: ConnectionSettings::default(),
            profile: None,
        };
        let b = Folder {
            id: b_id,
            name: "b".into(),
            parent: Some(a_id),
            settings: ConnectionSettings {
                port: Some(5000),
                ..Default::default()
            },
            profile: None,
        };
        let mut conn = Connection::new("host.example");
        conn.folder = Some(a_id);
        let r = resolve(&conn, &[a, b], &[], &defaults());
        assert_eq!(r.port, 5000);
    }

    #[test]
    fn resolve_missing_profile_ignored() {
        let mut conn = Connection::new("host.example");
        conn.profile = Some(uuid::Uuid::new_v4());
        let mut d = defaults();
        d.port = 3391;
        let r = resolve(&conn, &[], &[], &d);
        assert_eq!(r, d);
    }

    fn named_user(user: &str) -> ConnectionSettings {
        ConnectionSettings {
            username: Some(user.into()),
            ..Default::default()
        }
    }

    #[test]
    fn login_own_assignment_wins_over_folders() {
        let p = profile("own", ConnectionSettings::default());
        let f = folder(
            None,
            ConnectionSettings::default(),
            Some(uuid::Uuid::new_v4()),
        );
        let mut conn = Connection::new("host.example");
        conn.profile = Some(p.id);
        conn.folder = Some(f.id);
        let found = login_profile(&conn, std::slice::from_ref(&f), std::slice::from_ref(&p));
        assert_eq!(found, Some(p.id));
    }

    #[test]
    fn login_own_user_blocks_inheritance() {
        let p = profile("folder", ConnectionSettings::default());
        let f = folder(None, ConnectionSettings::default(), Some(p.id));
        let mut conn = Connection::new("host.example");
        conn.folder = Some(f.id);
        conn.settings = named_user("alice");
        let folders = std::slice::from_ref(&f);
        let profiles = std::slice::from_ref(&p);
        assert_eq!(login_profile(&conn, folders, profiles), None);
        // A blank user name does not count as a named user.
        conn.settings.username = Some("  ".into());
        assert_eq!(login_profile(&conn, folders, profiles), Some(p.id));
    }

    #[test]
    fn login_nearest_folder_credential_wins() {
        let root_p = profile("root", ConnectionSettings::default());
        let leaf_p = profile("leaf", ConnectionSettings::default());
        let root = folder(None, ConnectionSettings::default(), Some(root_p.id));
        let leaf = folder(
            Some(root.id),
            ConnectionSettings::default(),
            Some(leaf_p.id),
        );
        let mut conn = Connection::new("host.example");
        conn.folder = Some(leaf.id);
        let folders = [leaf, root];
        let profiles = [root_p.clone(), leaf_p.clone()];
        assert_eq!(login_profile(&conn, &folders, &profiles), Some(leaf_p.id));
        // Without the leaf's credential the walk reaches the root.
        let folders_no_leaf_p = [
            Folder {
                profile: None,
                ..folders[0].clone()
            },
            folders[1].clone(),
        ];
        assert_eq!(
            login_profile(&conn, &folders_no_leaf_p, &profiles),
            Some(root_p.id)
        );
    }

    #[test]
    fn login_folder_naming_a_user_stops_the_walk() {
        let root_p = profile("root", ConnectionSettings::default());
        let mut mid = folder(None, named_user("bob"), None);
        let root = folder(None, ConnectionSettings::default(), Some(root_p.id));
        mid.parent = Some(root.id);
        let mut conn = Connection::new("host.example");
        conn.folder = Some(mid.id);
        let folders = [mid, root];
        let profiles = [root_p];
        assert_eq!(login_profile(&conn, &folders, &profiles), None);
        // A default credential on that folder is still used.
        let mut with_default = folders[0].clone();
        let mid_p = profile("mid", ConnectionSettings::default());
        with_default.profile = Some(mid_p.id);
        let folders = [with_default, folders[1].clone()];
        let profiles = [profiles[0].clone(), mid_p.clone()];
        assert_eq!(login_profile(&conn, &folders, &profiles), Some(mid_p.id));
    }

    #[test]
    fn login_dangling_ids_are_skipped() {
        let p = profile("real", ConnectionSettings::default());
        let f = folder(None, ConnectionSettings::default(), Some(p.id));
        let mut conn = Connection::new("host.example");
        conn.profile = Some(uuid::Uuid::new_v4());
        conn.folder = Some(f.id);
        let found = login_profile(&conn, std::slice::from_ref(&f), std::slice::from_ref(&p));
        assert_eq!(found, Some(p.id));
        let none = login_profile(&conn, &[], std::slice::from_ref(&p));
        assert_eq!(none, None);
    }

    #[test]
    fn login_folder_cycle_terminates() {
        let a_id = uuid::Uuid::new_v4();
        let b_id = uuid::Uuid::new_v4();
        let a = Folder {
            id: a_id,
            name: "a".into(),
            parent: Some(b_id),
            settings: ConnectionSettings::default(),
            profile: None,
        };
        let b = Folder {
            id: b_id,
            name: "b".into(),
            parent: Some(a_id),
            settings: ConnectionSettings::default(),
            profile: None,
        };
        let mut conn = Connection::new("host.example");
        conn.folder = Some(a_id);
        assert_eq!(login_profile(&conn, &[a, b], &[]), None);
    }

    #[test]
    fn profile_without_notes_loads_from_old_toml() {
        let text = "id = \"00000000-0000-0000-0000-000000000001\"\nname = \"Old\"\n\n[settings]\nusername = \"u\"\n";
        let loaded: Profile = toml::from_str(text).expect("old profile");
        assert_eq!(loaded.notes, "");
        assert_eq!(loaded.settings.username.as_deref(), Some("u"));
    }

    #[test]
    fn serde_roundtrip_connection_toml() {
        let mut conn = Connection::new("gw.example.com");
        conn.favorite = true;
        conn.settings.port = Some(3390);
        conn.settings.display = Some(DisplayMode::Fixed {
            width: 1280,
            height: 720,
        });
        conn.settings.gateway = Some(Gateway::SshJump {
            host: "jump.example.com".into(),
            port: 22,
            username: "jumper".into(),
        });
        conn.cert_pin = Some(CertPin {
            sha256_hex: "ab".repeat(32),
            subject: "CN=gw".into(),
            first_seen: chrono::Utc
                .with_ymd_and_hms(2026, 1, 2, 3, 4, 5)
                .single()
                .expect("valid fixed date"),
        });
        conn.extra_rdp
            .insert("alternate shell:s".into(), "cmd.exe".into());
        let text = toml::to_string(&conn).expect("serialize connection");
        let back: Connection = toml::from_str(&text).expect("parse connection");
        assert_eq!(back, conn);
    }

    #[test]
    fn protocol_defaults_to_rdp_and_is_not_written_when_default() {
        let conn = Connection::new("srv.example.com");
        assert_eq!(conn.protocol, Protocol::Rdp);
        assert!(!conn.vnc_without_warning);
        let text = toml::to_string(&conn).expect("serialise");
        assert!(
            !text.contains("protocol"),
            "default protocol written: {text}"
        );
        assert!(!text.contains("vnc_without_warning"), "{text}");
    }

    #[test]
    fn vnc_protocol_and_warning_switch_round_trip() {
        let mut conn = Connection::new("mac.example.com");
        conn.protocol = Protocol::Vnc;
        conn.vnc_without_warning = true;
        let text = toml::to_string(&conn).expect("serialise");
        assert!(text.contains("protocol = \"vnc\""), "{text}");
        assert!(text.contains("vnc_without_warning = true"), "{text}");
        let back: Connection = toml::from_str(&text).expect("parse");
        assert_eq!(back, conn);
    }

    #[test]
    fn old_connection_file_without_the_new_fields_loads_as_rdp() {
        let text = "id = \"00000000-0000-0000-0000-000000000001\"\nname = \"old\"\n\
                    host = \"old.example.com\"\nfavorite = false\n";
        let conn: Connection = toml::from_str(text).expect("parse old file");
        assert_eq!(conn.protocol, Protocol::Rdp);
        assert!(!conn.vnc_without_warning);
        assert_eq!(conn.host, "old.example.com");
    }

    #[test]
    fn vnc_port_is_the_own_port_else_5900() {
        let mut conn = Connection::new("mac.example.com");
        conn.protocol = Protocol::Vnc;
        assert_eq!(conn.vnc_port(), 5900);
        conn.settings.port = Some(5901);
        assert_eq!(conn.vnc_port(), 5901);
    }
}
