//! Owned by T-014: the help text printed by `/?`, `-h`, `--help` and `/migrate`.

/// The full help text, every line at most 100 columns wide.
pub(crate) fn help_text() -> String {
    format!("FerroLink {}\n\n{}", env!("CARGO_PKG_VERSION"), BODY)
}

const BODY: &str = r#"Usage:
  ferrolink [options] [<file.rdp>] [<server>[:<port>]]
  ferrolink /v:<server>[:<port>] [/admin] [/f | /w:<n> /h:<n>] [/public] [/prompt]

With no server and no .rdp file the launcher opens. A positional argument that ends in .rdp
opens that file. Any other positional argument is a server, the same as /v:<server>.

mstsc options (case-insensitive, prefix / or -, value after a colon):
  /v:<server>[:<port>]   Server to connect to. IPv6: [addr]:port, or addr without a port.
  /admin, /console       Connect to the admin session.
  /f, /fullscreen        Full screen.
  /w:<n> /h:<n>          Fixed size in pixels. Give both, each at least 200.
  /multimon, /span       Full screen on the current monitor (multi-monitor not supported yet).
  /public                Save nothing: no credentials, recent connections or cache.
  /prompt                Always ask for credentials.
  /edit <file.rdp>       Open the edit dialog for a .rdp file.
  /l                     List the monitors and exit.
  /?, -h, --help         Show this help.
  A bare /h (no value) is help, like -h. /h:<n> is the height; see /w:<n>.

GNU options (--name value or --name=value):
  --user <user>          User name. DOMAIN\user and user@domain are accepted.
  --domain <domain>      Logon domain.
  --size <W>x<H>         Fixed size in pixels. Each at least 200.
  --fullscreen           Full screen.
  --admin, --console     Connect to the admin session.
  --public, --prompt     As the mstsc options above.
  --open <name>          Open a saved connection by its name or host.
  --session <uuid>       Start a session by id (used by the launcher for child processes).
  --config <dir>         Use this configuration directory.
  --log-level <level>    Log level, for example debug or trace.
  /debug, --debug        Debug mode: debug log level, and a log file beside the program.
  --version              Show the version.

Not supported yet (exit code 5):
  /g:<gateway>           RD Gateway arrives in 1.0.
  /restrictedadmin       Needs Kerberos credential delegation; planned later.
  /remoteguard           Not supported yet.
  /shadow:<id>           Not supported yet.
  /control               Not supported yet.
  /noconsentprompt       Not supported yet.

Exit codes:
  0  normal end
  1  internal error
  2  bad arguments
  3  authentication failed
  4  network or TLS failure
  5  unsupported option
  6  certificate rejected
"#;
