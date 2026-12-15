//! Owned by T-014 (bodies only): the command-line contract (C5).

use std::ffi::OsString;
use std::path::PathBuf;

use ferrolink_core::model::ConnectionSettings;

/// What the process was asked to do.
#[derive(Debug, Clone, PartialEq)]
// The contract (C5) stores `ConnectArgs` unboxed; one value exists per process.
#[allow(clippy::large_enum_variant)]
pub enum LaunchMode {
    /// Open the launcher.
    Launcher,
    /// Start a session.
    Connect(ConnectArgs),
    /// Edit a .rdp file.
    Edit(PathBuf),
    /// Print the monitor list.
    ListMonitors,
    /// Full help text to print.
    Help(String),
    /// Print the version.
    Version,
}

/// What to connect to.
#[derive(Debug, Clone, PartialEq)]
pub enum ConnectTarget {
    /// A host given on the command line.
    Host { host: String, port: Option<u16> },
    /// A .rdp file.
    RdpFile(PathBuf),
    /// A .rdp file whose address is overridden.
    RdpFileWithHost {
        file: PathBuf,
        host: String,
        port: Option<u16>,
    },
    /// `--open <name or host of a saved connection>`.
    Saved(String),
    /// `--session <uuid>`, used by the launcher for child processes.
    SessionId(uuid::Uuid),
}

/// Arguments of a session start.
#[derive(Debug, Clone, PartialEq)]
pub struct ConnectArgs {
    /// What to connect to.
    pub target: ConnectTarget,
    /// Settings from the command line: admin, display, prompt, username, domain …
    pub overrides: ConnectionSettings,
    /// `/public`: nothing is persisted.
    pub public_mode: bool,
}

/// Result of parsing the command line.
#[derive(Debug, Clone, PartialEq)]
pub struct LaunchRequest {
    /// What to do.
    pub mode: LaunchMode,
    /// `--config <dir>`.
    pub config_dir: Option<PathBuf>,
    /// `--log-level`.
    pub log_level: Option<String>,
    /// `/debug` or `--debug`: debug level, and a log file beside the program as well.
    pub debug: bool,
    /// Printed to stderr and logged, e.g. "/multimon not supported yet".
    pub warnings: Vec<String>,
}

/// Command-line errors.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CliError {
    /// Unknown option.
    #[error("unknown option {0}")]
    Unknown(String),
    /// Known option that FerroLink does not support.
    #[error("option {option} is not supported: {reason}")]
    Unsupported { option: String, reason: String },
    /// Bad or missing value.
    #[error("invalid value for {option}: {reason}")]
    Invalid { option: String, reason: String },
}

impl CliError {
    /// Unknown/Invalid → 2, Unsupported → 5.
    pub fn exit_code(&self) -> i32 {
        match self {
            CliError::Unsupported { .. } => 5,
            CliError::Unknown(_) | CliError::Invalid { .. } => 2,
        }
    }
}

/// Parses the arguments WITHOUT the program name.
pub fn parse<I, S>(args: I) -> Result<LaunchRequest, CliError>
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    let args: Vec<OsString> = args.into_iter().map(Into::into).collect();
    crate::resolve::run(&args)
}

/// The full help text.
pub fn help_text() -> String {
    crate::help::help_text()
}
