//! "Open SSH Terminal": the system's `ssh` in the platform's own terminal, which provides the
//! keyboard handling and fonts. FerroLink passes no password: `ssh` asks for it, or uses a key.
//!
//! Host and user come from saved or imported data and a terminal may read its command line again,
//! so both are checked and no shell ever sees them unquoted.

use std::io;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread;

use egui::Context;
use ferrolink_core::model::{Connection, ConnectionId, Protocol};
use ferrolink_core::store::Store;
use ferrolink_secrets::{Credentials, SecretError, SecretKey, SecretStore};

/// Toast text when no terminal could be started.
pub const NO_TERMINAL: &str = "Could not open a terminal for SSH";

/// What `ssh` is asked to connect to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub host: String,
    pub port: u16,
    pub user: Option<String>,
}

/// A saved login read for SSH: its user name and domain. The password is never kept here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Login {
    pub username: String,
    pub domain: Option<String>,
}

impl Login {
    /// The user name and domain of saved credentials; the password is left behind.
    pub fn from_credentials(creds: &Credentials) -> Self {
        Self {
            username: creds.username.clone(),
            domain: creds.domain.clone(),
        }
    }
}

/// Reads the own saved login of connection `id`, `None` when it has none.
pub fn read_login(
    secrets: &dyn SecretStore,
    id: ConnectionId,
) -> Result<Option<Login>, SecretError> {
    Ok(secrets
        .get(&SecretKey::Connection(id))?
        .as_ref()
        .map(Login::from_credentials))
}

/// A read of the own saved login on a thread, so that the keychain never blocks the UI.
pub struct OwnLoginLookup {
    receiver: Receiver<Option<Login>>,
}

impl OwnLoginLookup {
    /// Starts the read for connection `id`. `None` when no thread could be started.
    pub fn start(secrets: Arc<dyn SecretStore>, ctx: Context, id: ConnectionId) -> Option<Self> {
        let (sender, receiver) = mpsc::channel();
        thread::Builder::new()
            .name("ferrolink-ssh-login".to_owned())
            .spawn(move || {
                let login = read_login(secrets.as_ref(), id).unwrap_or_else(|err| {
                    tracing::warn!(error = %err, "could not read the saved login for ssh");
                    None
                });
                // The receiver lives in the launcher; it is gone only after exit.
                let _ = sender.send(login);
                ctx.request_repaint();
            })
            .ok()?;
        Some(Self { receiver })
    }

    /// The answer, once it is there. A read that ended without an answer counts as no login.
    pub fn poll(&self) -> Option<Option<Login>> {
        match self.receiver.try_recv() {
            Ok(login) => Some(login),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(None),
        }
    }
}

/// A user name as ssh gets it: VNC ignores the domain, RDP keeps `DOMAIN\user`.
fn qualified(protocol: Protocol, username: &str, domain: Option<&str>) -> Option<String> {
    let user = username.trim();
    if user.is_empty() {
        return None;
    }
    match domain {
        Some(domain)
            if protocol == Protocol::Rdp && !domain.trim().is_empty() && domain.trim() != "." =>
        {
            Some(format!("{domain}\\{username}"))
        }
        _ => Some(username.to_owned()),
    }
}

/// The SSH target of a connection. The user is the connection's SSH user, else the user of its
/// shared credential or settings, else the user of its own saved login (`own`).
pub fn target(store: &Store, conn: &Connection, own: Option<&Login>) -> Target {
    let protocol = conn.protocol;
    let resolved = store.resolve(conn);
    let shared = store
        .login_for(conn)
        .and_then(|id| store.profiles().iter().find(|p| p.id == id))
        .map(|p| (p.settings.username.clone(), p.settings.domain.clone()))
        .filter(|(user, _)| user.is_some())
        .unwrap_or((resolved.username, resolved.domain));
    let (shared_user, shared_domain) = shared;
    let shared = shared_user.and_then(|user| qualified(protocol, &user, shared_domain.as_deref()));
    let own = own.and_then(|login| qualified(protocol, &login.username, login.domain.as_deref()));
    let user = resolved
        .ssh_username
        .filter(|u| !u.trim().is_empty())
        .or(shared)
        .or(own);
    Target {
        host: conn.host.trim().to_owned(),
        port: resolved.ssh_port,
        user,
    }
}

/// The arguments of `ssh`, or what is wrong with the target.
pub fn ssh_args(target: &Target) -> Result<Vec<String>, &'static str> {
    let host = target
        .host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(&target.host);
    let host_ok = !host.is_empty()
        && !host.starts_with('-')
        && host
            .chars()
            .all(|c| c.is_alphanumeric() || ".-_:%".contains(c));
    if !host_ok {
        return Err("This host name cannot be used with SSH");
    }
    let mut args = vec!["-p".to_owned(), target.port.to_string()];
    if let Some(user) = &target.user {
        // ';' separates commands for Windows Terminal; a quote would end its quoting.
        if user.starts_with('-') || user.chars().any(|c| c.is_control() || ";\"".contains(c)) {
            return Err("This user name cannot be used with SSH");
        }
        args.extend(["-l".to_owned(), user.clone()]);
    }
    // Nothing after "--" is read as an option.
    args.extend(["--".to_owned(), host.to_owned()]);
    Ok(args)
}

/// Linux terminals, in the order tried, with what goes before the command.
const LINUX_TERMINALS: [(&str, &[&str]); 11] = [
    ("xdg-terminal-exec", &[]),
    ("x-terminal-emulator", &["-e"]),
    ("gnome-terminal", &["--"]),
    ("ptyxis", &["--"]),
    ("konsole", &["-e"]),
    ("xfce4-terminal", &["-x"]),
    ("kitty", &[]),
    ("alacritty", &["-e"]),
    ("wezterm", &["start", "--"]),
    ("foot", &[]),
    ("xterm", &["-e"]),
];

/// The command lines to try on Linux: `$TERMINAL` first, then the known terminals.
fn linux_commands(preferred: Option<&str>, args: &[String]) -> Vec<(String, Vec<String>)> {
    preferred
        .filter(|p| !p.trim().is_empty())
        .map(|p| (p, &["-e"][..]))
        .into_iter()
        .chain(LINUX_TERMINALS)
        .map(|(program, before)| {
            let mut line: Vec<String> = before.iter().map(|s| (*s).to_owned()).collect();
            line.push("ssh".to_owned());
            line.extend_from_slice(args);
            (program.to_owned(), line)
        })
        .collect()
}

/// The Windows Terminal command line: a new tab in the window named "ferrolink".
fn windows_terminal_args(title: &str, ssh: &str, args: &[String]) -> Vec<String> {
    let title: String = title
        .chars()
        .filter(|c| !c.is_control() && !";\"".contains(*c))
        .collect();
    let mut line: Vec<String> = ["-w", "ferrolink", "new-tab", "--title", &title, ssh]
        .map(str::to_owned)
        .into();
    line.extend_from_slice(args);
    line
}

/// The macOS `.command` script, which the user's terminal runs. It removes itself first.
fn macos_script(args: &[String]) -> String {
    let quoted: Vec<String> = args
        .iter()
        .map(|a| format!("'{}'", a.replace('\'', r"'\''")))
        .collect();
    format!(
        "#!/bin/sh\nrm -f -- \"$0\"\nexec ssh {}\n",
        quoted.join(" ")
    )
}

/// Windows' own OpenSSH client, else whatever `ssh` is on the path.
fn windows_ssh() -> String {
    std::env::var_os("SystemRoot")
        .map(|root| PathBuf::from(root).join(r"System32\OpenSSH\ssh.exe"))
        .filter(|path| path.is_file())
        .map_or_else(|| "ssh.exe".to_owned(), |p| p.display().to_string())
}

fn spawn(program: &str, args: &[String]) -> io::Result<()> {
    Command::new(program).args(args).spawn().map(drop)
}

#[cfg(windows)]
fn spawn_console(program: &str, args: &[String]) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_CONSOLE: u32 = 0x10;
    Command::new(program)
        .args(args)
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .map(drop)
}

#[cfg(not(windows))]
fn spawn_console(program: &str, args: &[String]) -> io::Result<()> {
    spawn(program, args)
}

fn open_macos(args: &[String]) -> io::Result<()> {
    use std::io::Write;
    let path = std::env::temp_dir().join(format!("ferrolink-ssh-{}.command", uuid::Uuid::new_v4()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o700);
    options
        .open(&path)?
        .write_all(macos_script(args).as_bytes())?;
    spawn("open", &[path.display().to_string()])
}

/// Opens the platform's terminal with `ssh` for this target. `title` names the tab.
pub fn open(title: &str, target: &Target) -> Result<(), &'static str> {
    let args = ssh_args(target)?;
    let opened = if cfg!(windows) {
        let ssh = windows_ssh();
        // Windows Terminal when installed, else the classic console.
        spawn("wt.exe", &windows_terminal_args(title, &ssh, &args))
            .or_else(|_| spawn_console(&ssh, &args))
    } else if cfg!(target_os = "macos") {
        open_macos(&args)
    } else {
        let preferred = std::env::var("TERMINAL").ok();
        linux_commands(preferred.as_deref(), &args)
            .iter()
            .find_map(|(program, line)| spawn(program, line).ok())
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
    };
    opened.map_err(|error| {
        tracing::warn!(%error, "could not open a terminal for ssh");
        NO_TERMINAL
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to(host: &str, user: Option<&str>) -> Target {
        Target {
            host: host.to_owned(),
            port: 22,
            user: user.map(str::to_owned),
        }
    }

    #[test]
    fn arguments_put_the_host_after_the_options() {
        let args = ssh_args(&to("[fe80::1]", Some(r"LAB\admin"))).unwrap();
        assert_eq!(args, ["-p", "22", "-l", r"LAB\admin", "--", "fe80::1"]);
    }

    #[test]
    fn hosts_and_users_that_could_add_commands_are_refused() {
        for host in ["-oProxyCommand=calc", "a b", "a;calc", "a&b", "$(x)", ""] {
            assert!(ssh_args(&to(host, None)).is_err(), "{host:?}");
        }
        for user in ["-oX", "a;calc", "a\"b", "a\nb"] {
            assert!(ssh_args(&to("srv", Some(user))).is_err(), "{user:?}");
        }
    }

    #[test]
    fn each_platform_gets_its_command() {
        let args = ssh_args(&to("srv", Some("o'neil"))).unwrap();
        let wt = windows_terminal_args("web;01", "ssh.exe", &args);
        assert_eq!(
            &wt[..6],
            ["-w", "ferrolink", "new-tab", "--title", "web01", "ssh.exe"]
        );
        assert!(macos_script(&args).ends_with("exec ssh '-p' '22' '-l' 'o'\\''neil' '--' 'srv'\n"));
        let linux = linux_commands(Some("myterm"), &args);
        assert_eq!(linux[0].0, "myterm");
        assert_eq!(linux[0].1[..2], ["-e", "ssh"]);
        assert_eq!(linux.len(), LINUX_TERMINALS.len() + 1);
    }

    #[test]
    fn the_ssh_user_wins_over_the_login_and_the_domain_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(ferrolink_core::store::StorePaths::in_dir(dir.path())).unwrap();
        let mut conn = Connection::new("srv");
        conn.settings.username = Some("admin".to_owned());
        conn.settings.domain = Some("LAB".to_owned());
        assert_eq!(
            target(&store, &conn, None).user.as_deref(),
            Some(r"LAB\admin")
        );
        assert_eq!(target(&store, &conn, None).port, 22);
        conn.settings.ssh_username = Some("root".to_owned());
        conn.settings.ssh_port = Some(2222);
        assert_eq!(target(&store, &conn, None).user.as_deref(), Some("root"));
        assert_eq!(target(&store, &conn, None).port, 2222);
    }

    fn own(user: &str, domain: Option<&str>) -> Login {
        Login {
            username: user.to_owned(),
            domain: domain.map(str::to_owned),
        }
    }

    fn store_in(dir: &std::path::Path) -> Store {
        Store::open(ferrolink_core::store::StorePaths::in_dir(dir)).unwrap()
    }

    #[test]
    fn ssh_user_then_shared_then_own_login() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = store_in(dir.path());
        let profile = ferrolink_core::model::Profile {
            id: uuid::Uuid::from_u128(7),
            name: "shared".to_owned(),
            settings: ferrolink_core::model::ConnectionSettings {
                username: Some("shared-user".to_owned()),
                ..Default::default()
            },
            notes: String::new(),
        };
        store.upsert_profile(profile).unwrap();
        let mut conn = Connection::new("srv");
        conn.settings.ssh_username = Some("root".to_owned());
        let login = own("own-user", None);
        assert_eq!(
            target(&store, &conn, Some(&login)).user.as_deref(),
            Some("root")
        );
        conn.settings.ssh_username = None;
        conn.profile = Some(uuid::Uuid::from_u128(7));
        assert_eq!(
            target(&store, &conn, Some(&login)).user.as_deref(),
            Some("shared-user")
        );
        conn.profile = None;
        assert_eq!(
            target(&store, &conn, Some(&login)).user.as_deref(),
            Some("own-user")
        );
    }

    #[test]
    fn vnc_own_login_gives_dash_l_and_no_login_gives_none() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path());
        let mut conn = Connection::new("mac.local");
        conn.protocol = Protocol::Vnc;
        let with_login = target(&store, &conn, Some(&own("Pascal Groner", None)));
        let args = ssh_args(&with_login).unwrap();
        assert_eq!(args, ["-p", "22", "-l", "Pascal Groner", "--", "mac.local"]);
        let without = target(&store, &conn, None);
        assert_eq!(without.user, None);
        let args = ssh_args(&without).unwrap();
        assert!(!args.iter().any(|a| a == "-l"));
    }

    #[test]
    fn vnc_ignores_the_domain_and_rdp_keeps_it() {
        let dir = tempfile::tempdir().unwrap();
        let store = store_in(dir.path());
        let mut conn = Connection::new("srv");
        let login = own("admin", Some("LAB"));
        conn.protocol = Protocol::Vnc;
        assert_eq!(
            target(&store, &conn, Some(&login)).user.as_deref(),
            Some("admin")
        );
        conn.protocol = Protocol::Rdp;
        assert_eq!(
            target(&store, &conn, Some(&login)).user.as_deref(),
            Some(r"LAB\admin")
        );
    }

    #[test]
    fn read_login_takes_the_name_from_the_own_secret() {
        use ferrolink_secrets::MemoryStore;
        use secrecy::SecretString;
        let memory = MemoryStore::default();
        let id = uuid::Uuid::from_u128(9);
        assert_eq!(read_login(&memory, id).unwrap(), None);
        let creds = Credentials {
            username: "Pascal Groner".to_owned(),
            domain: None,
            password: SecretString::from("not-a-real-password".to_owned()),
        };
        memory.set(&SecretKey::Connection(id), &creds).unwrap();
        let login = read_login(&memory, id).unwrap().unwrap();
        assert_eq!(login, own("Pascal Groner", None));
    }
}
