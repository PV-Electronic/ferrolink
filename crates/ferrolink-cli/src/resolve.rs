//! Owned by T-014: turns raw arguments into a `LaunchRequest`. Each token is lexed as GNU
//! (`--name`), mstsc (`/name` or `-name`) or positional, the option table applies it, and the
//! final checks decide how the options combine. The only I/O is the `exists()` check for
//! positional arguments that do not end in `.rdp` and for unknown `/x` tokens that might be a path.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use ferrolink_core::model::{ConnectionSettings, DisplayMode};
use uuid::Uuid;

use crate::api::{CliError, ConnectArgs, ConnectTarget, LaunchMode, LaunchRequest};
use crate::{gnu, help, mstsc};

const MULTIMON_WARNING: &str =
    "multi-monitor is not supported yet; using full screen on the current monitor";
const MIGRATE_MESSAGE: &str = "mstsc /migrate is not supported by FerroLink";
const NEEDS_TARGET: &str = "needs /v:<server> or a .rdp file";

/// Every option FerroLink knows, shared by the mstsc and GNU spellings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Opt {
    Help,
    Version,
    ListMonitors,
    Edit,
    Host,
    Gateway,
    Width,
    Height,
    Admin,
    Fullscreen,
    Multimon,
    Public,
    Prompt,
    RestrictedAdmin,
    RemoteGuard,
    Shadow,
    Control,
    NoConsentPrompt,
    Migrate,
    Size,
    User,
    Domain,
    Config,
    Open,
    Session,
    LogLevel,
    DebugLog,
}

/// Whether an option takes a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Arity {
    Flag,
    Optional,
    Required,
}

impl Opt {
    fn arity(self) -> Arity {
        match self {
            Opt::Host
            | Opt::Width
            | Opt::Height
            | Opt::Edit
            | Opt::Size
            | Opt::User
            | Opt::Domain
            | Opt::Config
            | Opt::Open
            | Opt::Session
            | Opt::LogLevel => Arity::Required,
            Opt::Gateway | Opt::Shadow => Arity::Optional,
            _ => Arity::Flag,
        }
    }

    /// Connection settings: they need a target (a host, a .rdp file, a saved name or a session).
    fn is_connection(self) -> bool {
        matches!(
            self,
            Opt::Admin
                | Opt::Fullscreen
                | Opt::Multimon
                | Opt::Public
                | Opt::Prompt
                | Opt::Width
                | Opt::Height
                | Opt::Size
                | Opt::User
                | Opt::Domain
        )
    }
}

/// Mutable state while the arguments are read.
#[derive(Default)]
struct State {
    help: Option<String>,
    version: bool,
    list_monitors: bool,
    edit: Option<PathBuf>,
    files: Vec<PathBuf>,
    hosts: Vec<(String, Option<u16>)>,
    open: Option<String>,
    session: Option<Uuid>,
    /// The first connection option seen, for the "needs a target" error.
    conn_option: Option<String>,
    overrides: ConnectionSettings,
    fullscreen: bool,
    width: Option<u16>,
    height: Option<u16>,
    size_from_gnu: bool,
    public_mode: bool,
    config_dir: Option<PathBuf>,
    log_level: Option<String>,
    debug: bool,
    warnings: Vec<String>,
}

/// Parses the arguments (without the program name).
pub(crate) fn run(args: &[OsString]) -> Result<LaunchRequest, CliError> {
    let mut state = State::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.to_str() {
            Some(text) => state.token(text, &mut rest)?,
            None => state.positional(arg.as_os_str())?,
        }
    }
    state.finish()
}

impl State {
    /// Handles one UTF-8 token; `rest` yields the following tokens for options that take a value.
    fn token(
        &mut self,
        text: &str,
        rest: &mut std::slice::Iter<'_, OsString>,
    ) -> Result<(), CliError> {
        if text.eq_ignore_ascii_case("-h") || text.eq_ignore_ascii_case("/h") {
            self.set_help();
            return Ok(());
        }
        if let Some(body) = text.strip_prefix("--") {
            let (name, inline) = match body.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (body, None),
            };
            let display = format!("--{name}");
            let opt = gnu::lookup(&name.to_ascii_lowercase())
                .ok_or_else(|| CliError::Unknown(display.clone()))?;
            return self.option(opt, &display, inline, rest, true);
        }
        if text.starts_with('/') || text.starts_with('-') {
            let (prefix, body) = text.split_at(1);
            let (name, inline) = mstsc::split(body);
            let display = format!("{prefix}{name}");
            return match mstsc::lookup(&name.to_ascii_lowercase()) {
                Some(opt) => self.option(opt, &display, inline, rest, false),
                None if is_rdp_or_existing(OsStr::new(text)) => self.positional(OsStr::new(text)),
                None => Err(CliError::Unknown(display)),
            };
        }
        self.positional(OsStr::new(text))
    }

    /// Reads the value (inline or, for GNU and `/edit`, the next token) and applies the option.
    fn option(
        &mut self,
        opt: Opt,
        display: &str,
        inline: Option<&str>,
        rest: &mut std::slice::Iter<'_, OsString>,
        gnu: bool,
    ) -> Result<(), CliError> {
        if opt.arity() == Arity::Flag && inline.is_some() {
            return Err(invalid(display, "takes no value"));
        }
        let takes_next = opt.arity() == Arity::Required && (gnu || opt == Opt::Edit);
        let value = match inline {
            Some(value) => Some(OsString::from(value)),
            None if takes_next => rest.next().cloned(),
            None => None,
        };
        if opt.arity() == Arity::Required && value.is_none() {
            return Err(invalid(display, "value required"));
        }
        self.apply(opt, display, value)
    }

    fn apply(&mut self, opt: Opt, display: &str, value: Option<OsString>) -> Result<(), CliError> {
        if opt.is_connection() && self.conn_option.is_none() {
            self.conn_option = Some(display.to_owned());
        }
        match opt {
            Opt::Help => self.set_help(),
            Opt::Version => self.version = true,
            Opt::ListMonitors => self.list_monitors = true,
            Opt::Migrate => {
                self.help.get_or_insert_with(|| MIGRATE_MESSAGE.to_owned());
            }
            Opt::Gateway
            | Opt::Shadow
            | Opt::RestrictedAdmin
            | Opt::RemoteGuard
            | Opt::Control
            | Opt::NoConsentPrompt => return Err(unsupported(opt, display)),
            Opt::Edit => self.edit = Some(path_value(display, value)?),
            Opt::Config => self.config_dir = Some(path_value(display, value)?),
            Opt::Host => {
                let host = text(display, value)?;
                let target =
                    mstsc::parse_host(&host).map_err(|reason| invalid(display, &reason))?;
                self.hosts.push(target);
            }
            Opt::Open => self.open = Some(text(display, value)?),
            Opt::Session => {
                let id = text(display, value)?;
                let uuid =
                    Uuid::parse_str(&id).map_err(|_| invalid(display, "not a valid uuid"))?;
                self.session = Some(uuid);
            }
            Opt::LogLevel => self.log_level = Some(text(display, value)?),
            Opt::DebugLog => self.debug = true,
            _ => self.apply_connection(opt, display, value)?,
        }
        Ok(())
    }

    fn apply_connection(
        &mut self,
        opt: Opt,
        display: &str,
        value: Option<OsString>,
    ) -> Result<(), CliError> {
        match opt {
            Opt::Admin => self.overrides.admin_session = Some(true),
            Opt::Fullscreen => self.fullscreen = true,
            Opt::Multimon => {
                self.fullscreen = true;
                self.warnings.push(MULTIMON_WARNING.to_owned());
            }
            Opt::Public => self.public_mode = true,
            Opt::Prompt => self.overrides.prompt_for_credentials = Some(true),
            Opt::Width => self.width = Some(dimension(display, value)?),
            Opt::Height => self.height = Some(dimension(display, value)?),
            Opt::Size => {
                let (width, height) = size(display, value)?;
                self.width = Some(width);
                self.height = Some(height);
                self.size_from_gnu = true;
            }
            Opt::User => self.set_user(display, value)?,
            Opt::Domain => self.overrides.domain = Some(text(display, value)?),
            _ => {}
        }
        Ok(())
    }

    /// `DOMAIN\user` or `user@domain` sets the domain too; a plain user name keeps any domain.
    fn set_user(&mut self, display: &str, value: Option<OsString>) -> Result<(), CliError> {
        let raw = text(display, value)?;
        let (user, domain) = match raw.split_once('\\') {
            Some((domain, user)) => (user, Some(domain)),
            None => match raw.rsplit_once('@') {
                Some((user, domain)) => (user, Some(domain)),
                None => (raw.as_str(), None),
            },
        };
        if user.is_empty() {
            return Err(invalid(display, "user name is empty"));
        }
        if domain.is_some_and(str::is_empty) {
            return Err(invalid(display, "domain is empty"));
        }
        self.overrides.username = Some(user.to_owned());
        if let Some(domain) = domain {
            self.overrides.domain = Some(domain.to_owned());
        }
        Ok(())
    }

    fn set_help(&mut self) {
        self.help.get_or_insert_with(help::help_text);
    }

    /// A positional argument: a `.rdp` file (or an existing file) or a server name.
    fn positional(&mut self, arg: &OsStr) -> Result<(), CliError> {
        if is_rdp_or_existing(arg) {
            self.files.push(PathBuf::from(arg));
            return Ok(());
        }
        let Some(text) = arg.to_str() else {
            return Err(invalid(
                &arg.to_string_lossy(),
                "argument is not valid UTF-8",
            ));
        };
        let target = mstsc::parse_host(text).map_err(|reason| invalid(text, &reason))?;
        self.hosts.push(target);
        Ok(())
    }

    fn finish(mut self) -> Result<LaunchRequest, CliError> {
        if let Some(text) = self.help.take() {
            return Ok(self.request(LaunchMode::Help(text)));
        }
        if self.version {
            return Ok(self.request(LaunchMode::Version));
        }
        self.check_targets()?;
        self.check_size()?;
        if self.list_monitors && self.edit.is_some() {
            return Err(invalid("/l", "cannot be combined with /edit"));
        }
        if self.list_monitors || self.edit.is_some() {
            return self.finish_standalone();
        }
        self.finish_connect()
    }

    /// `/l` and `/edit` stand alone: no target and no connection option.
    fn finish_standalone(mut self) -> Result<LaunchRequest, CliError> {
        let (option, mode) = match self.edit.take() {
            Some(file) => ("/edit", LaunchMode::Edit(file)),
            None => ("/l", LaunchMode::ListMonitors),
        };
        if self.has_target() {
            return Err(invalid(
                option,
                "cannot be combined with a host, .rdp file or saved connection",
            ));
        }
        if let Some(conn) = self.conn_option.take() {
            return Err(invalid(&conn, &format!("cannot be combined with {option}")));
        }
        Ok(self.request(mode))
    }

    fn finish_connect(mut self) -> Result<LaunchRequest, CliError> {
        let Some(target) = self.take_target() else {
            if let Some(option) = self.conn_option.take() {
                return Err(invalid(&option, NEEDS_TARGET));
            }
            return Ok(self.request(LaunchMode::Launcher));
        };
        let display = self.resolve_display();
        self.overrides.display = display;
        let args = ConnectArgs {
            target,
            overrides: std::mem::take(&mut self.overrides),
            public_mode: self.public_mode,
        };
        Ok(self.request(LaunchMode::Connect(args)))
    }

    /// Checks which target options were given and that they do not conflict.
    fn check_targets(&self) -> Result<(), CliError> {
        if self.open.is_some() && self.session.is_some() {
            return Err(invalid("--session", "cannot be combined with --open"));
        }
        let saved = match (&self.open, &self.session) {
            (Some(_), _) => Some("--open"),
            (None, Some(_)) => Some("--session"),
            (None, None) => None,
        };
        if let Some(option) = saved {
            if !self.files.is_empty() || !self.hosts.is_empty() {
                return Err(invalid(
                    option,
                    "cannot be combined with a host or .rdp file",
                ));
            }
        }
        if let Some(extra) = self.files.get(1) {
            return Err(invalid(
                &extra.to_string_lossy(),
                "only one .rdp file can be given",
            ));
        }
        if let Some((extra, _)) = self.hosts.get(1) {
            return Err(invalid(extra, "only one server can be given"));
        }
        Ok(())
    }

    /// `/w` and `/h` come together.
    fn check_size(&self) -> Result<(), CliError> {
        match (self.width, self.height) {
            (Some(_), None) => Err(invalid("/w", "/w and /h must be given together")),
            (None, Some(_)) => Err(invalid("/h", "/w and /h must be given together")),
            _ => Ok(()),
        }
    }

    fn has_target(&self) -> bool {
        !self.files.is_empty()
            || !self.hosts.is_empty()
            || self.open.is_some()
            || self.session.is_some()
    }

    /// Takes the one target. Call only after `check_targets`.
    fn take_target(&mut self) -> Option<ConnectTarget> {
        if let Some(name) = self.open.take() {
            return Some(ConnectTarget::Saved(name));
        }
        if let Some(id) = self.session {
            return Some(ConnectTarget::SessionId(id));
        }
        match (self.files.pop(), self.hosts.pop()) {
            (Some(file), Some((host, port))) => {
                Some(ConnectTarget::RdpFileWithHost { file, host, port })
            }
            (Some(file), None) => Some(ConnectTarget::RdpFile(file)),
            (None, Some((host, port))) => Some(ConnectTarget::Host { host, port }),
            (None, None) => None,
        }
    }

    /// Fullscreen wins over a fixed size (with a warning). `/multimon` and `/span` set fullscreen.
    fn resolve_display(&mut self) -> Option<DisplayMode> {
        let size = self.width.zip(self.height);
        if !self.fullscreen {
            return size.map(|(width, height)| DisplayMode::Fixed { width, height });
        }
        if size.is_some() {
            let source = if self.size_from_gnu {
                "--size"
            } else {
                "/w /h"
            };
            self.warnings.push(format!("fullscreen overrides {source}"));
        }
        Some(DisplayMode::Fullscreen)
    }

    fn request(self, mode: LaunchMode) -> LaunchRequest {
        LaunchRequest {
            mode,
            config_dir: self.config_dir,
            log_level: self.log_level,
            debug: self.debug,
            warnings: self.warnings,
        }
    }
}

/// Unsupported options and the reason shown to the user.
fn unsupported(opt: Opt, display: &str) -> CliError {
    let reason = match opt {
        Opt::Gateway => "RD Gateway arrives in 1.0",
        Opt::RestrictedAdmin => {
            "restricted admin needs Kerberos credential delegation; planned later"
        }
        _ => "not supported yet",
    };
    CliError::Unsupported {
        option: display.to_owned(),
        reason: reason.to_owned(),
    }
}

/// A `.rdp` name or an existing file (the only filesystem check in the parser).
/// Directories do not count as files.
fn is_rdp_or_existing(arg: &OsStr) -> bool {
    arg.to_str()
        .is_some_and(|text| text.to_ascii_lowercase().ends_with(".rdp"))
        || Path::new(arg).is_file()
}

fn invalid(option: &str, reason: &str) -> CliError {
    CliError::Invalid {
        option: option.to_owned(),
        reason: reason.to_owned(),
    }
}

/// A required non-empty UTF-8 value.
fn text(display: &str, value: Option<OsString>) -> Result<String, CliError> {
    let value = value.ok_or_else(|| invalid(display, "value required"))?;
    let text = value
        .into_string()
        .map_err(|_| invalid(display, "value is not valid UTF-8"))?;
    if text.is_empty() {
        return Err(invalid(display, "value is empty"));
    }
    Ok(text)
}

fn path_value(display: &str, value: Option<OsString>) -> Result<PathBuf, CliError> {
    value
        .map(PathBuf::from)
        .ok_or_else(|| invalid(display, "value required"))
}

/// A pixel dimension: an integer of at least 200.
fn pixels(display: &str, text: &str) -> Result<u16, CliError> {
    match text.parse::<u16>() {
        Ok(n) if n >= 200 => Ok(n),
        Ok(_) => Err(invalid(display, "must be at least 200 pixels")),
        Err(_) => Err(invalid(display, "expected a number of pixels")),
    }
}

fn dimension(display: &str, value: Option<OsString>) -> Result<u16, CliError> {
    pixels(display, &text(display, value)?)
}

/// `<width>x<height>`, each at least 200.
fn size(display: &str, value: Option<OsString>) -> Result<(u16, u16), CliError> {
    let raw = text(display, value)?;
    let (width, height) = raw
        .split_once(['x', 'X'])
        .ok_or_else(|| invalid(display, "expected <width>x<height>"))?;
    Ok((pixels(display, width)?, pixels(display, height)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_reasons_match_the_spec() {
        let gateway = unsupported(Opt::Gateway, "/g");
        assert_eq!(gateway.exit_code(), 5);
        assert!(gateway.to_string().contains("RD Gateway arrives in 1.0"));
    }

    #[test]
    fn size_rejects_small_and_malformed_values() {
        assert!(size("--size", Some(OsString::from("100x900"))).is_err());
        assert!(size("--size", Some(OsString::from("1280-720"))).is_err());
        assert_eq!(
            size("--size", Some(OsString::from("1280X720"))),
            Ok((1280, 720))
        );
    }
}
