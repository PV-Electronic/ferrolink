//! Owned by T-013: .rdp file parsing, writing and mapping (Contract C3).

use std::collections::BTreeMap;
use std::path::Path;

use crate::model::{
    ClipboardMode, ColorDepth, Connection, ConnectionSettings, DisplayMode, Gateway,
    ResolvedSettings,
};

/// Parsed content of a .rdp file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RdpFile {
    /// Ordered entries as found: (name, type char 's'|'i'|'b', raw value).
    pub entries: Vec<(String, char, String)>,
    /// Lines that could not be parsed are skipped and described here (never a hard error).
    pub warnings: Vec<String>,
}

/// Errors of .rdp handling.
#[derive(Debug, thiserror::Error)]
pub enum RdpFileError {
    /// File system failure.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    /// A line is not `name:type:value`.
    #[error("invalid line {line}: {text}")]
    InvalidLine { line: usize, text: String },
    /// The file names no server.
    #[error("missing full address")]
    NoAddress,
}

/// Keys that this module maps to connection fields or drops. They never go to `extra_rdp`.
const MAPPED_KEYS: &[&str] = &[
    "full address",
    "server port",
    "username",
    "domain",
    "administrative session",
    "connect to console",
    "screen mode id",
    "desktopwidth",
    "desktopheight",
    "smart sizing",
    "dynamic resolution",
    "session bpp",
    "redirectclipboard",
    "prompt for credentials",
    "desktopscalefactor",
    "gatewayhostname",
    "gatewayusagemethod",
    "promptcredentialonce",
    "password 51",
];

/// Keys whose signature is invalid after any edit; dropped on export.
const SIGNATURE_KEYS: &[&str] = &["signature", "signscope"];

const DEFAULT_RDP_PORT: u16 = 3389;
const DEFAULT_GATEWAY_PORT: u16 = 443;
const GATEWAY_WARNING: &str = "RD Gateway settings are kept, but FerroLink does not use them yet.";
const NLA_WARNING: &str = "this file disables server authentication or NLA; FerroLink always uses NLA and verifies the certificate";
const PASSWORD_WARNING: &str = "stored mstsc passwords are Windows-only and were not imported";

impl RdpFile {
    /// Parses UTF-16LE (with or without BOM) or UTF-8.
    pub fn parse(bytes: &[u8]) -> Result<Self, RdpFileError> {
        let text = decode_text(bytes);
        let mut file = Self::default();
        for (index, raw) in text.split('\n').enumerate() {
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }
            match parse_line(line) {
                Ok(entry) => file.entries.push(entry),
                Err(reason) => file
                    .warnings
                    .push(format!("line {}: skipped, {reason}", index + 1)),
            }
        }
        Ok(file)
    }

    /// Reads and parses a file.
    pub fn read(path: &Path) -> Result<Self, RdpFileError> {
        let bytes = std::fs::read(path)?;
        Self::parse(&bytes)
    }

    /// BOM + CRLF, as mstsc writes.
    pub fn to_utf16le_bytes(&self) -> Vec<u8> {
        let mut text = String::from('\u{FEFF}');
        for (name, ty, value) in &self.entries {
            text.push_str(&one_line(name));
            text.push(':');
            text.push(*ty);
            text.push(':');
            text.push_str(&one_line(value));
            text.push_str("\r\n");
        }
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    /// Writes the file.
    pub fn write(&self, path: &Path) -> Result<(), RdpFileError> {
        std::fs::write(path, self.to_utf16le_bytes())?;
        Ok(())
    }

    /// Value of an entry, case-insensitive name.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(n, _, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, _, value)| value.as_str())
    }

    /// Replaces or appends an entry.
    pub fn set(&mut self, name: &str, ty: char, value: &str) {
        match self
            .entries
            .iter_mut()
            .find(|(n, _, _)| n.eq_ignore_ascii_case(name))
        {
            Some(entry) => {
                entry.1 = ty;
                entry.2 = value.to_string();
            }
            None => self.entries.push((name.to_string(), ty, value.to_string())),
        }
    }
}

/// A connection created from a .rdp file.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedRdp {
    /// The connection.
    pub connection: Connection,
    /// Things that were ignored or changed.
    pub warnings: Vec<String>,
}

/// Maps a .rdp file to a connection.
pub fn to_connection(file: &RdpFile) -> Result<ImportedRdp, RdpFileError> {
    let mut warnings = file.warnings.clone();
    let (host, address_port_text) = full_address(file)?;
    let port = match port_value(address_port_text, "full address port", &mut warnings) {
        Some(port) => Some(port),
        None => port_value(file.get("server port"), "server port", &mut warnings),
    };
    let (username, domain) = identity(file);
    let settings = ConnectionSettings {
        port,
        username,
        domain,
        admin_session: admin_session(file),
        display: display(file, &mut warnings),
        color_depth: color_depth(file, &mut warnings),
        remote_scale_percent: remote_scale(file, &mut warnings),
        smart_sizing: flag(file, "smart sizing"),
        clipboard: clipboard(file),
        prompt_for_credentials: flag(file, "prompt for credentials"),
        gateway: gateway(file, &mut warnings),
        ..Default::default()
    };
    security_warnings(file, &mut warnings);
    let mut connection = Connection::new(&host);
    connection.settings = settings;
    connection.extra_rdp = extra_entries(file);
    Ok(ImportedRdp {
        connection,
        warnings,
    })
}

/// Builds a .rdp file for a connection.
pub fn from_connection(conn: &Connection, resolved: &ResolvedSettings) -> RdpFile {
    let mut file = RdpFile::default();
    file.set(
        "full address",
        's',
        &host_port(&conn.host, resolved.port, DEFAULT_RDP_PORT),
    );
    file.set("screen mode id", 'i', screen_mode(&resolved.display));
    if let DisplayMode::Fixed { width, height } = resolved.display {
        file.set("desktopwidth", 'i', &width.to_string());
        file.set("desktopheight", 'i', &height.to_string());
    }
    let fit = resolved.display == DisplayMode::FitWindow;
    file.set("dynamic resolution", 'i', bool_str(fit));
    file.set("session bpp", 'i', color_depth_str(resolved.color_depth));
    file.set(
        "administrative session",
        'i',
        bool_str(resolved.admin_session),
    );
    file.set("redirectclipboard", 'i', clipboard_str(resolved.clipboard));
    file.set(
        "prompt for credentials",
        'i',
        bool_str(resolved.prompt_for_credentials),
    );
    file.set("smart sizing", 'i', bool_str(resolved.smart_sizing));
    if let Some(percent) = resolved.remote_scale_percent {
        file.set("desktopscalefactor", 'i', &percent.to_string());
    }
    write_identity(&mut file, resolved);
    write_gateway(&mut file, &resolved.gateway);
    append_extra(&mut file, &conn.extra_rdp);
    file
}

/// Decodes the file bytes: UTF-16LE when a BOM or a NUL byte in the first four bytes says so,
/// otherwise UTF-8 without its BOM.
fn decode_text(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return decode_utf16le(rest);
    }
    if bytes.iter().take(4).any(|&b| b == 0) {
        return decode_utf16le(bytes);
    }
    let body = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    String::from_utf8_lossy(body).into_owned()
}

fn decode_utf16le(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks(2)
        .filter(|pair| pair.len() == 2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    String::from_utf16_lossy(&units)
}

/// Parses one `name:type:value` line. The reason is returned for the warning; the line
/// text is not echoed because it may hold secrets.
fn parse_line(line: &str) -> Result<(String, char, String), &'static str> {
    let mut parts = line.splitn(3, ':');
    let (Some(name), Some(ty), Some(value)) = (parts.next(), parts.next(), parts.next()) else {
        return Err("not a name:type:value entry");
    };
    let name = name.trim();
    if name.is_empty() {
        return Err("empty name");
    }
    let ty = match ty {
        "s" => 's',
        "i" => 'i',
        "b" => 'b',
        _ => return Err("unknown value type"),
    };
    Ok((name.to_string(), ty, value.to_string()))
}

/// Replaces CR and LF with a space, so that no name or value can start a new entry on export.
fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c == '\r' || c == '\n' { ' ' } else { c })
        .collect()
}

/// Parses a port. Absent text gives None silently; a value that is not a port in 1..=65535
/// gives None with a fixed warning (the raw value is never echoed).
fn port_value(text: Option<&str>, what: &str, warnings: &mut Vec<String>) -> Option<u16> {
    let text = text?;
    match text.trim().parse::<u16>() {
        Ok(port) if port != 0 => Some(port),
        _ => {
            warnings.push(format!("{what} ignored: not a valid port"));
            None
        }
    }
}

fn is_mapped(name: &str) -> bool {
    MAPPED_KEYS
        .iter()
        .any(|k| k.eq_ignore_ascii_case(name.trim()))
}

fn non_empty(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|v| !v.is_empty())
}

/// True when the trimmed value of `name` equals `expected`.
fn value_is(file: &RdpFile, name: &str, expected: &str) -> bool {
    file.get(name).map(str::trim) == Some(expected)
}

/// Some(true/false) when the key is present, None when absent (inherit).
fn flag(file: &RdpFile, name: &str) -> Option<bool> {
    file.get(name).map(|v| v.trim() == "1")
}

/// Splits `host`, `host:port`, `[v6]:port` or a bare IPv6 address. The port is returned as
/// raw text (None when absent); the caller parses it with `port_value`.
fn split_host_port(value: &str) -> (String, Option<&str>) {
    if let Some(rest) = value.strip_prefix('[') {
        return match rest.split_once(']') {
            Some((host, after)) => (host.to_string(), after.strip_prefix(':')),
            None => (value.to_string(), None),
        };
    }
    if value.matches(':').count() > 1 {
        return (value.to_string(), None);
    }
    match value.split_once(':') {
        Some((host, port)) => (host.to_string(), Some(port)),
        None => (value.to_string(), None),
    }
}

/// Host and raw port text of `full address`; the file must name a host.
fn full_address(file: &RdpFile) -> Result<(String, Option<&str>), RdpFileError> {
    let value = non_empty(file.get("full address")).ok_or(RdpFileError::NoAddress)?;
    let (host, port) = split_host_port(value);
    if host.is_empty() {
        return Err(RdpFileError::NoAddress);
    }
    Ok((host, port))
}

/// Username and domain. `domain:s:` wins over a `DOMAIN\user` split of `username`.
fn identity(file: &RdpFile) -> (Option<String>, Option<String>) {
    let raw_user = non_empty(file.get("username"));
    let (split_domain, user) = match raw_user.and_then(|u| u.split_once('\\')) {
        Some((domain, user)) => (non_empty(Some(domain)), non_empty(Some(user))),
        None => (None, raw_user),
    };
    let domain = non_empty(file.get("domain")).or(split_domain);
    (user.map(str::to_string), domain.map(str::to_string))
}

/// `administrative session` or `connect to console` set to 1 means an admin session.
fn admin_session(file: &RdpFile) -> Option<bool> {
    let values: Vec<bool> = ["administrative session", "connect to console"]
        .iter()
        .filter_map(|key| file.get(key))
        .map(|v| v.trim() == "1")
        .collect();
    if values.is_empty() {
        None
    } else {
        Some(values.contains(&true))
    }
}

/// Width and height from `desktopwidth` and `desktopheight`, when both are valid and non-zero.
fn fixed_size(file: &RdpFile) -> Option<(u16, u16)> {
    let width: u16 = file.get("desktopwidth")?.trim().parse().ok()?;
    let height: u16 = file.get("desktopheight")?.trim().parse().ok()?;
    (width > 0 && height > 0).then_some((width, height))
}

/// Display mode from `screen mode id`, `desktopwidth/height` and `dynamic resolution`.
fn display(file: &RdpFile, warnings: &mut Vec<String>) -> Option<DisplayMode> {
    let screen_mode = file.get("screen mode id").map(str::trim);
    if screen_mode == Some("2") {
        return Some(DisplayMode::Fullscreen);
    }
    let dynamic = value_is(file, "dynamic resolution", "1");
    let windowed = screen_mode == Some("1") || (screen_mode.is_none() && dynamic);
    if !windowed {
        return None;
    }
    match fixed_size(file) {
        Some((width, height)) => {
            if dynamic {
                warnings.push("dynamic resolution ignored because a fixed size is set".to_string());
            }
            Some(DisplayMode::Fixed { width, height })
        }
        None => Some(DisplayMode::FitWindow),
    }
}

fn color_depth(file: &RdpFile, warnings: &mut Vec<String>) -> Option<ColorDepth> {
    let raw = non_empty(file.get("session bpp"))?;
    match raw {
        "15" | "16" => Some(ColorDepth::Bpp16),
        "24" | "32" => Some(ColorDepth::Bpp32),
        other => {
            // Echo the value only when it is a number; any other text stays out of warnings.
            match other.parse::<u32>() {
                Ok(bits) => warnings.push(format!("session bpp {bits} not supported, using 32")),
                Err(_) => warnings.push("session bpp not supported, using 32".to_string()),
            }
            Some(ColorDepth::Bpp32)
        }
    }
}

/// Clipboard from `redirectclipboard`: 0 off, 1 text.
fn clipboard(file: &RdpFile) -> Option<ClipboardMode> {
    match file.get("redirectclipboard").map(str::trim) {
        Some("0") => Some(ClipboardMode::Off),
        Some("1") => Some(ClipboardMode::Text),
        _ => None,
    }
}

/// Remote scale from `desktopscalefactor`, rounded to steps of 25 in 100..=200.
fn remote_scale(file: &RdpFile, warnings: &mut Vec<String>) -> Option<u16> {
    let raw = file.get("desktopscalefactor")?;
    let value = raw
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|v| (100..=200).contains(v));
    if value.is_none() {
        warnings.push("desktopscalefactor outside 100..=200 ignored".to_string());
    }
    value.map(|v| (v + 12) / 25 * 25)
}

/// RD Gateway from `gatewayhostname` with usage method 1 or 2. Other values are ignored.
fn gateway(file: &RdpFile, warnings: &mut Vec<String>) -> Option<Gateway> {
    let value = non_empty(file.get("gatewayhostname"))?;
    if !matches!(
        file.get("gatewayusagemethod").map(str::trim),
        Some("1" | "2")
    ) {
        warnings.push("RD Gateway ignored: usage method not supported".to_string());
        return None;
    }
    let (host, port_text) = split_host_port(value);
    if host.is_empty() {
        warnings.push("RD Gateway ignored: no host".to_string());
        return None;
    }
    warnings.push(GATEWAY_WARNING.to_string());
    let port = port_value(port_text, "RD Gateway port", warnings);
    Some(Gateway::RdGateway {
        host,
        port: port.unwrap_or(DEFAULT_GATEWAY_PORT),
        use_target_credentials: value_is(file, "promptcredentialonce", "1"),
    })
}

fn security_warnings(file: &RdpFile, warnings: &mut Vec<String>) {
    let weakened =
        value_is(file, "authentication level", "0") || value_is(file, "enablecredsspsupport", "0");
    if weakened {
        warnings.push(NLA_WARNING.to_string());
    }
    if file.get("password 51").is_some() {
        warnings.push(PASSWORD_WARNING.to_string());
    }
}

/// Entries that are not mapped, keyed `name:type`, kept for round-trip export.
fn extra_entries(file: &RdpFile) -> BTreeMap<String, String> {
    file.entries
        .iter()
        .filter(|(name, _, _)| !is_mapped(name))
        .map(|(name, ty, value)| (format!("{name}:{ty}"), value.clone()))
        .collect()
}

fn bool_str(value: bool) -> &'static str {
    if value {
        "1"
    } else {
        "0"
    }
}

fn screen_mode(display: &DisplayMode) -> &'static str {
    match display {
        DisplayMode::Fullscreen => "2",
        DisplayMode::FitWindow | DisplayMode::Fixed { .. } => "1",
    }
}

fn color_depth_str(depth: ColorDepth) -> &'static str {
    match depth {
        ColorDepth::Bpp16 => "16",
        ColorDepth::Bpp32 => "32",
    }
}

fn clipboard_str(mode: ClipboardMode) -> &'static str {
    match mode {
        ClipboardMode::Off => "0",
        ClipboardMode::Text | ClipboardMode::TextAndFiles => "1",
    }
}

/// `host` or `host:port` (IPv6 in brackets when a port follows); the port is omitted when
/// it equals `default`.
fn host_port(host: &str, port: u16, default: u16) -> String {
    if port == default {
        host.to_string()
    } else if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// `DOMAIN\user` when both are set; a lone domain is written as `domain`.
fn write_identity(file: &mut RdpFile, resolved: &ResolvedSettings) {
    match (&resolved.username, &resolved.domain) {
        (Some(user), Some(domain)) if !domain.is_empty() => {
            file.set("username", 's', &format!("{domain}\\{user}"));
        }
        (Some(user), _) => file.set("username", 's', user),
        (None, Some(domain)) => file.set("domain", 's', domain),
        (None, None) => {}
    }
}

fn write_gateway(file: &mut RdpFile, gateway: &Gateway) {
    if let Gateway::RdGateway {
        host,
        port,
        use_target_credentials,
    } = gateway
    {
        file.set(
            "gatewayhostname",
            's',
            &host_port(host, *port, DEFAULT_GATEWAY_PORT),
        );
        file.set("gatewayusagemethod", 'i', "1");
        file.set(
            "promptcredentialonce",
            'i',
            bool_str(*use_target_credentials),
        );
    }
}

/// Appends unmapped entries unchanged, except the signature keys (invalid after any edit).
fn append_extra(file: &mut RdpFile, extra: &BTreeMap<String, String>) {
    for (key, value) in extra {
        let Some((name, ty)) = key.rsplit_once(':') else {
            continue;
        };
        if is_mapped(name) || SIGNATURE_KEYS.iter().any(|k| k.eq_ignore_ascii_case(name)) {
            continue;
        }
        let mut chars = ty.chars();
        let (Some(ty), None) = (chars.next(), chars.next()) else {
            continue;
        };
        if !matches!(ty, 's' | 'i' | 'b') {
            continue;
        }
        file.entries.push((name.to_string(), ty, value.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const BASIC: &[u8] = include_bytes!("../tests/fixtures/rdp/basic_utf8.rdp");
    const MSTSC_UTF16: &[u8] = include_bytes!("../tests/fixtures/rdp/mstsc_utf16.rdp");
    const IPV6: &[u8] = include_bytes!("../tests/fixtures/rdp/ipv6.rdp");
    const GATEWAY: &[u8] = include_bytes!("../tests/fixtures/rdp/gateway.rdp");
    const ADMIN_FULLSCREEN: &[u8] = include_bytes!("../tests/fixtures/rdp/admin_fullscreen.rdp");
    const UNKNOWN_KEYS: &[u8] = include_bytes!("../tests/fixtures/rdp/unknown_keys.rdp");

    fn parsed(bytes: &[u8]) -> RdpFile {
        RdpFile::parse(bytes).expect("parse never fails")
    }

    fn imported(text: &str) -> ImportedRdp {
        to_connection(&parsed(text.as_bytes())).expect("address present")
    }

    fn from_fixture(bytes: &[u8]) -> ImportedRdp {
        to_connection(&parsed(bytes)).expect("address present")
    }

    fn has_warning(warnings: &[String], needle: &str) -> bool {
        warnings.iter().any(|w| w.contains(needle))
    }

    #[test]
    fn parse_utf8() {
        let file = parsed(BASIC);
        assert_eq!(file.entries.len(), 6);
        assert_eq!(file.get("full address"), Some("srv01.corp.local"));
        assert_eq!(file.get("FULL ADDRESS"), Some("srv01.corp.local"));
        assert_eq!(file.get("username"), Some("CORP\\admin"));
        assert_eq!(file.get("session bpp"), Some("32"));
        assert!(file.warnings.is_empty());
        let mut with_bom = vec![0xEF, 0xBB, 0xBF];
        with_bom.extend_from_slice(BASIC);
        assert_eq!(parsed(&with_bom), file, "UTF-8 BOM is stripped");
    }

    #[test]
    fn parse_utf16_bom() {
        let file = parsed(MSTSC_UTF16);
        assert_eq!(file.get("full address"), Some("srv01.corp.local"));
        assert_eq!(file.get("redirectclipboard"), Some("1"));
        assert_eq!(file.entries.len(), 7);
        assert!(file.warnings.is_empty());
        let without_bom = parsed(&MSTSC_UTF16[2..]);
        assert_eq!(
            without_bom, file,
            "UTF-16LE without BOM is detected by NUL bytes"
        );
    }

    #[test]
    fn parse_value_with_colons() {
        let file = parsed(b"full address:s:b:c:d\r\n");
        assert_eq!(file.get("full address"), Some("b:c:d"));
        let ipv6 = parsed(IPV6);
        assert_eq!(ipv6.get("full address"), Some("[fe80::1]:3390"));
    }

    #[test]
    fn address_host_port() {
        let conn = imported("full address:s:srv01:3390\r\n").connection;
        assert_eq!(conn.host, "srv01");
        assert_eq!(conn.settings.port, Some(3390));
        assert_eq!(conn.name, "srv01");
    }

    #[test]
    fn address_ipv6_bracketed() {
        let conn = from_fixture(IPV6).connection;
        assert_eq!(conn.host, "fe80::1");
        assert_eq!(conn.settings.port, Some(3390));
    }

    #[test]
    fn address_ipv6_bare() {
        let conn = imported("full address:s:fe80::1\n").connection;
        assert_eq!(conn.host, "fe80::1");
        assert_eq!(conn.settings.port, None);
    }

    #[test]
    fn username_with_domain_split() {
        let conn = from_fixture(BASIC).connection;
        assert_eq!(conn.settings.username.as_deref(), Some("admin"));
        assert_eq!(conn.settings.domain.as_deref(), Some("CORP"));
        let won = imported("full address:s:x\nusername:s:A\\B\ndomain:s:X\n").connection;
        assert_eq!(won.settings.domain.as_deref(), Some("X"), "domain key wins");
        assert_eq!(won.settings.username.as_deref(), Some("B"));
    }

    #[test]
    fn admin_from_connect_to_console() {
        let console = imported("full address:s:a\nconnect to console:i:1\n").connection;
        assert_eq!(console.settings.admin_session, Some(true));
        let admin = from_fixture(ADMIN_FULLSCREEN).connection;
        assert_eq!(admin.settings.admin_session, Some(true));
        let absent = from_fixture(BASIC).connection;
        assert_eq!(absent.settings.admin_session, None, "absent key inherits");
    }

    #[test]
    fn fixed_size_and_fullscreen() {
        let fixed = from_fixture(BASIC).connection;
        assert_eq!(
            fixed.settings.display,
            Some(DisplayMode::Fixed {
                width: 1280,
                height: 720
            })
        );
        assert_eq!(fixed.settings.color_depth, Some(ColorDepth::Bpp32));
        let full = from_fixture(ADMIN_FULLSCREEN).connection;
        assert_eq!(full.settings.display, Some(DisplayMode::Fullscreen));
        let fit = imported("full address:s:a\nscreen mode id:i:1\n").connection;
        assert_eq!(fit.settings.display, Some(DisplayMode::FitWindow));
    }

    #[test]
    fn dynamic_resolution_wins() {
        let conn = imported("full address:s:a\ndynamic resolution:i:1\n").connection;
        assert_eq!(conn.settings.display, Some(DisplayMode::FitWindow));
    }

    #[test]
    fn password_blob_dropped_with_warning() {
        let result = from_fixture(ADMIN_FULLSCREEN);
        assert!(has_warning(&result.warnings, PASSWORD_WARNING));
        assert!(
            !result
                .connection
                .extra_rdp
                .keys()
                .any(|k| k.starts_with("password 51")),
            "the blob is not kept"
        );
    }

    #[test]
    fn gateway_mapped_with_warning() {
        let result = from_fixture(GATEWAY);
        assert_eq!(
            result.connection.settings.gateway,
            Some(Gateway::RdGateway {
                host: "gw.corp.local".into(),
                port: 8443,
                use_target_credentials: true,
            })
        );
        assert!(has_warning(
            &result.warnings,
            "RD Gateway settings are kept, but FerroLink does not use them yet."
        ));
        assert_eq!(
            result
                .connection
                .extra_rdp
                .get("gatewaycredentialssource:i")
                .map(String::as_str),
            Some("0"),
            "gatewaycredentialssource stays unchanged in extra_rdp"
        );
    }

    #[test]
    fn gateway_port_parsed() {
        let default_port =
            imported("full address:s:a\ngatewayhostname:s:gw.example\ngatewayusagemethod:i:2\n");
        assert_eq!(
            default_port.connection.settings.gateway,
            Some(Gateway::RdGateway {
                host: "gw.example".into(),
                port: 443,
                use_target_credentials: false,
            })
        );
        let bracketed = imported(
            "full address:s:a\ngatewayhostname:s:[fe80::2]:4443\ngatewayusagemethod:i:1\n",
        );
        assert_eq!(
            bracketed.connection.settings.gateway,
            Some(Gateway::RdGateway {
                host: "fe80::2".into(),
                port: 4443,
                use_target_credentials: false,
            })
        );
    }

    #[test]
    fn dynamic_resolution_with_fixed_keeps_fixed() {
        let result = imported(
            "full address:s:a\nscreen mode id:i:1\ndesktopwidth:i:1920\ndesktopheight:i:1080\ndynamic resolution:i:1\n",
        );
        assert_eq!(
            result.connection.settings.display,
            Some(DisplayMode::Fixed {
                width: 1920,
                height: 1080
            })
        );
        assert!(has_warning(
            &result.warnings,
            "dynamic resolution ignored because a fixed size is set"
        ));
    }

    #[test]
    fn invalid_line_skipped_with_warning() {
        let file = parsed(UNKNOWN_KEYS);
        assert_eq!(file.warnings.len(), 1);
        assert!(has_warning(&file.warnings, "line 6: skipped"));
        let result = to_connection(&file).expect("address");
        assert_eq!(result.connection.host, "srv03");
        assert!(has_warning(&result.warnings, "line 6: skipped"));
        let bad_type = parsed(b"full address:s:a\nname:x:1\n");
        assert_eq!(bad_type.entries.len(), 1);
        assert_eq!(bad_type.warnings.len(), 1);
    }

    #[test]
    fn signature_dropped_on_export() {
        let result = from_fixture(UNKNOWN_KEYS);
        assert!(result.connection.extra_rdp.contains_key("signature:s"));
        let exported = from_connection(
            &result.connection,
            &ResolvedSettings::microsoft_rdp_direct(),
        );
        assert_eq!(exported.get("signature"), None);
        assert_eq!(exported.get("signscope"), None);
        assert_eq!(exported.get("audiocapturemode"), Some("1"));
    }

    #[test]
    fn nla_disabled_warning() {
        let result = imported("full address:s:a\nauthentication level:i:0\n");
        assert!(has_warning(
            &result.warnings,
            "disables server authentication or NLA"
        ));
        let credssp = imported("full address:s:a\nenablecredsspsupport:i:0\n");
        assert!(has_warning(
            &credssp.warnings,
            "disables server authentication or NLA"
        ));
    }

    #[test]
    fn roundtrip_keeps_unknown_keys() {
        let first = from_fixture(UNKNOWN_KEYS);
        let file = from_connection(&first.connection, &ResolvedSettings::microsoft_rdp_direct());
        assert_eq!(file.get("camerastoredirect"), Some("*"));
        assert_eq!(file.get("audiocapturemode"), Some("1"));
        let second = to_connection(&file).expect("address");
        let mut expected = first.connection.extra_rdp.clone();
        expected.remove("signature:s");
        expected.remove("signscope:s");
        assert_eq!(second.connection.extra_rdp, expected);
        assert_eq!(second.connection.host, "srv03");
    }

    #[test]
    fn write_is_utf16le_with_bom_crlf() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("out.rdp");
        let mut file = RdpFile::default();
        file.set("full address", 's', "srv01.corp.local");
        file.set("session bpp", 'i', "32");
        file.write(&path).expect("write");
        let bytes = std::fs::read(&path).expect("read back");
        assert_eq!(&bytes[..2], &[0xFF, 0xFE], "BOM");
        let units: Vec<u16> = bytes[2..]
            .chunks(2)
            .filter(|pair| pair.len() == 2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        let text = String::from_utf16(&units).expect("valid UTF-16");
        assert_eq!(
            text,
            "full address:s:srv01.corp.local\r\nsession bpp:i:32\r\n"
        );
        assert_eq!(RdpFile::read(&path).expect("read"), file);
    }

    #[test]
    fn missing_address_errors() {
        let no_key = parsed(b"username:s:admin\n");
        assert!(matches!(
            to_connection(&no_key),
            Err(RdpFileError::NoAddress)
        ));
        let empty = parsed(b"full address:s:\n");
        assert!(matches!(
            to_connection(&empty),
            Err(RdpFileError::NoAddress)
        ));
    }

    #[test]
    fn session_bpp_and_clipboard_mapping() {
        let bpp16 =
            imported("full address:s:a\nsession bpp:i:16\nredirectclipboard:i:0\n").connection;
        assert_eq!(bpp16.settings.color_depth, Some(ColorDepth::Bpp16));
        assert_eq!(bpp16.settings.clipboard, Some(ClipboardMode::Off));
        let odd = imported("full address:s:a\nsession bpp:i:8\n");
        assert_eq!(odd.connection.settings.color_depth, Some(ColorDepth::Bpp32));
        assert!(has_warning(&odd.warnings, "session bpp 8 not supported"));
    }

    #[test]
    fn scale_rounds_to_steps_of_25() {
        let conn = imported("full address:s:a\ndesktopscalefactor:i:113\n").connection;
        assert_eq!(conn.settings.remote_scale_percent, Some(125));
        let out = imported("full address:s:a\ndesktopscalefactor:i:300\n");
        assert_eq!(out.connection.settings.remote_scale_percent, None);
        assert!(has_warning(&out.warnings, "desktopscalefactor outside"));
    }

    #[test]
    fn export_writes_mapped_keys_and_identity() {
        let mut conn = Connection::new("10.0.0.5");
        conn.extra_rdp
            .insert("negotiate security layer:i".into(), "1".into());
        let resolved = ResolvedSettings {
            port: 3390,
            username: Some("admin".into()),
            domain: Some("CORP".into()),
            admin_session: true,
            display: DisplayMode::Fixed {
                width: 1280,
                height: 720,
            },
            ..ResolvedSettings::microsoft_rdp_direct()
        };
        let file = from_connection(&conn, &resolved);
        assert_eq!(file.get("full address"), Some("10.0.0.5:3390"));
        assert_eq!(file.get("username"), Some("CORP\\admin"));
        assert_eq!(file.get("screen mode id"), Some("1"));
        assert_eq!(file.get("desktopwidth"), Some("1280"));
        assert_eq!(file.get("administrative session"), Some("1"));
        assert_eq!(file.get("negotiate security layer"), Some("1"));
    }

    #[test]
    fn write_strips_line_breaks_from_values() {
        let mut conn = Connection::new("srv01.corp.local");
        conn.extra_rdp
            .insert("alternate shell:s".into(), "cmd\r\nusername:s:evil".into());
        conn.extra_rdp
            .insert("a\r\nusername:s:evil:s".into(), "x".into());
        let resolved = ResolvedSettings {
            username: Some("admin\r\nusername:s:evil".into()),
            ..ResolvedSettings::microsoft_rdp_direct()
        };
        let bytes = from_connection(&conn, &resolved).to_utf16le_bytes();
        let back = parsed(&bytes);
        assert!(
            back.warnings.is_empty(),
            "no injected line: {:?}",
            back.warnings
        );
        let usernames = back
            .entries
            .iter()
            .filter(|(name, _, _)| name.eq_ignore_ascii_case("username"))
            .count();
        assert_eq!(usernames, 1, "only the real username entry");
        assert_eq!(back.get("alternate shell"), Some("cmd  username:s:evil"));
        let text = String::from_utf16_lossy(
            &bytes[2..]
                .chunks(2)
                .filter(|pair| pair.len() == 2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .collect::<Vec<u16>>(),
        );
        assert!(!text.contains("\r\nusername:s:evil"));
    }

    #[test]
    fn bad_line_warning_does_not_echo_value() {
        let file = parsed(b"full address:s:a\npassword 51:x:SECRETVALUE\nfoo:SECRETVALUE\n");
        assert_eq!(file.warnings.len(), 2);
        assert!(file.warnings.iter().all(|w| !w.contains("SECRETVALUE")));
        let result = to_connection(&file).expect("address");
        assert!(result.warnings.iter().all(|w| !w.contains("SECRETVALUE")));
    }

    #[test]
    fn port_zero_and_bad_port_warn() {
        let zero = imported("full address:s:srv01:0\n");
        assert_eq!(zero.connection.settings.port, None);
        assert!(has_warning(&zero.warnings, "full address port ignored"));
        let bad = imported("full address:s:srv01:SECRETPORT\n");
        assert_eq!(bad.connection.settings.port, None);
        assert!(has_warning(&bad.warnings, "full address port ignored"));
        assert!(!bad.warnings.iter().any(|w| w.contains("SECRETPORT")));
        let fallback = imported("full address:s:srv01:0\nserver port:i:3390\n");
        assert_eq!(fallback.connection.settings.port, Some(3390));
        let server_zero = imported("full address:s:srv01\nserver port:i:0\n");
        assert_eq!(server_zero.connection.settings.port, None);
        assert!(has_warning(&server_zero.warnings, "server port ignored"));
    }

    #[test]
    fn session_bpp_warning_does_not_echo_text() {
        let text = imported("full address:s:a\nsession bpp:s:SECRETBPP\n");
        assert_eq!(
            text.connection.settings.color_depth,
            Some(ColorDepth::Bpp32)
        );
        assert!(has_warning(&text.warnings, "session bpp not supported"));
        assert!(!text.warnings.iter().any(|w| w.contains("SECRETBPP")));
    }

    proptest! {
        #[test]
        fn parse_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
            let parsed = RdpFile::parse(&bytes);
            prop_assert!(parsed.is_ok());
            let file = parsed.expect("checked above");
            let _ = to_connection(&file);
            let _ = RdpFile::parse(&file.to_utf16le_bytes());
        }
    }
}
