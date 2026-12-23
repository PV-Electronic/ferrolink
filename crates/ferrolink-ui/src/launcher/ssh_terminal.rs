//! "Open SSH Terminal": the system's `ssh` in the platform's own terminal, which provides the
//! keyboard handling and fonts. FerroLink passes no password: `ssh` asks for it, or uses a key.
//!
//! Host and user come from saved or imported data and a terminal may read its command line again,
//! so both are checked and no shell ever sees them unquoted.

use std::io;
use std::path::PathBuf;
use std::process::Command;

use ferrolink_core::model::Connection;
use ferrolink_core::store::Store;

/// Toast text when no terminal could be started.
pub const NO_TERMINAL: &str = "Could not open a terminal for SSH";

/// What `ssh` is asked to connect to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub host: String,
    pub port: u16,
    pub user: Option<String>,
}

/// The SSH target of a connection: its SSH user, else the user of its login.
pub fn target(store: &Store, conn: &Connection) -> Target {
    let resolved = store.resolve(conn);
    let login = store
        .login_for(conn)
        .and_then(|id| store.profiles().iter().find(|p| p.id == id))
        .map(|p| (p.settings.username.clone(), p.settings.domain.clone()))
        .filter(|(user, _)| user.is_some())
        .unwrap_or((resolved.username, resolved.domain));
    let user = resolved.ssh_username.or_else(|| match login {
        (Some(user), Some(domain)) if !domain.is_empty() && domain != "." => {
            Some(format!("{domain}\\{user}"))
        }
        (user, _) => user,
    });
    Target {
        host: conn.host.trim().to_owned(),
        port: resolved.ssh_port,
        user: user.filter(|u| !u.trim().is_empty()),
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
        assert_eq!(target(&store, &conn).user.as_deref(), Some(r"LAB\admin"));
        assert_eq!(target(&store, &conn).port, 22);
        conn.settings.ssh_username = Some("root".to_owned());
        conn.settings.ssh_port = Some(2222);
        assert_eq!(target(&store, &conn).user.as_deref(), Some("root"));
        assert_eq!(target(&store, &conn).port, 2222);
    }
}
