//! Command lines of the session processes the launcher starts, and the process start itself.
//!
//! The argument builders are pure and tested. `spawn_process` is the only place that starts a
//! process; it reaps the child in a background thread so that no zombie is left on Unix.

use std::ffi::OsString;
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use ferrolink_core::model::ConnectionId;
use ferrolink_secrets::Credentials;
use zeroize::Zeroizing;

use crate::dialogs::connection_form::HostInput;
use crate::handoff::{self, HANDOFF_VAR};
use crate::session_state::{SessionState, REPORT_VAR};

/// Port of a connection that does not name one.
pub const DEFAULT_PORT: u16 = 3389;

/// What a session process opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchTarget {
    /// A saved connection, by id (`--session <id>`).
    Saved(ConnectionId),
    /// A host that is not saved yet (`/v:<host>`). The session saves it after a good connect.
    Host(HostInput),
}

/// Arguments of a session process. `admin` adds `--admin`; `config` adds `--config <dir>`.
pub fn spawn_args(target: &LaunchTarget, admin: bool, config: Option<&Path>) -> Vec<OsString> {
    let mut args: Vec<OsString> = match target {
        LaunchTarget::Saved(id) => vec!["--session".into(), id.to_string().into()],
        LaunchTarget::Host(host) => vec![format!("/v:{}", host_arg(host)).into()],
    };
    if admin {
        args.push("--admin".into());
    }
    push_config(&mut args, config);
    args
}

/// Arguments of a session process that opens a .rdp file the OS handed to the launcher.
pub fn file_args(path: &Path, config: Option<&Path>) -> Vec<OsString> {
    let mut args = vec![path.as_os_str().to_owned()];
    push_config(&mut args, config);
    args
}

/// The value after `/v:`: the host, or `host:port`. IPv6 hosts with a port use brackets.
pub fn host_arg(host: &HostInput) -> String {
    match host.port {
        None => host.host.clone(),
        Some(port) if host.host.contains(':') => format!("[{}]:{port}", host.host),
        Some(port) => format!("{}:{port}", host.host),
    }
}

/// The directory to pass with `--config`: `Some` only when the store is not in the default
/// directory (or the default directory is unknown).
pub fn config_override(dir: &Path, default_dir: Option<&Path>) -> Option<PathBuf> {
    if default_dir == Some(dir) {
        None
    } else {
        Some(dir.to_path_buf())
    }
}

fn push_config(args: &mut Vec<OsString>, config: Option<&Path>) {
    if let Some(dir) = config {
        args.push("--config".into());
        args.push(dir.as_os_str().to_owned());
    }
}

/// A session process that was started.
#[derive(Debug, Clone)]
pub struct SessionProcess {
    /// Process id, to bring its window to the front.
    pub pid: u32,
    running: Arc<AtomicBool>,
    state: Arc<AtomicU8>,
    credentials: Arc<Mutex<Option<(ConnectionId, Credentials)>>>,
}

impl SessionProcess {
    /// Whether the process has not ended yet.
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    /// The credentials the session reported, once.
    pub(crate) fn take_credentials(&self) -> Option<(ConnectionId, Credentials)> {
        self.credentials.lock().ok()?.take()
    }

    /// What the session last reported.
    pub(crate) fn state(&self) -> SessionState {
        SessionState::from_u8(self.state.load(Ordering::SeqCst))
    }
}

/// Starts `exe` with `args`, stdin and stderr closed. A background thread reads the state the
/// session reports on stdout and waits for the child; `changed` runs on every change.
pub fn spawn_process(
    exe: &Path,
    args: &[OsString],
    handed: Option<&str>,
    changed: impl Fn() + Send + 'static,
) -> std::io::Result<SessionProcess> {
    let mut command = Command::new(exe);
    command
        .args(args)
        .stdin(Stdio::null())
        .env(REPORT_VAR, "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if handed.is_some() {
        command.env(HANDOFF_VAR, "1").stdin(Stdio::piped());
    } else {
        command.env_remove(HANDOFF_VAR);
    }
    let mut child = command.spawn()?;
    if let (Some(line), Some(mut input)) = (handed, child.stdin.take()) {
        // A session that ended already asks for the password itself next time.
        let _ = writeln!(input, "{line}");
    }
    let process = SessionProcess {
        pid: child.id(),
        running: Arc::new(AtomicBool::new(true)),
        state: Arc::default(),
        credentials: Arc::default(),
    };
    let running = Arc::clone(&process.running);
    let state = Arc::clone(&process.state);
    let credentials = Arc::clone(&process.credentials);
    let output = child.stdout.take();
    std::thread::spawn(move || {
        let lines = output
            .into_iter()
            .flat_map(|out| BufReader::new(out).lines().map_while(Result::ok));
        for line in lines {
            let line = Zeroizing::new(line);
            if let Some(reported) = SessionState::from_line(&line) {
                state.store(reported as u8, Ordering::SeqCst);
            } else if let Some(working) = handoff::decode(&line) {
                if let Ok(mut slot) = credentials.lock() {
                    *slot = Some(working);
                }
            } else {
                continue;
            }
            changed();
        }
        let _ = child.wait();
        running.store(false, Ordering::SeqCst);
        changed();
    });
    Ok(process)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(name: &str, port: Option<u16>) -> HostInput {
        HostInput {
            host: name.to_owned(),
            port,
        }
    }

    #[test]
    fn spawn_args_for_saved_and_admin() {
        let id = ConnectionId::from_u128(42);
        let target = LaunchTarget::Saved(id);
        let dir = PathBuf::from("/tmp/ferro-test-config");
        let plain = spawn_args(&target, false, None);
        assert_eq!(
            plain,
            vec![OsString::from("--session"), id.to_string().into()]
        );
        let admin = spawn_args(&target, true, None);
        assert_eq!(admin.last(), Some(&OsString::from("--admin")));
        assert_eq!(admin.len(), 3);
        let with_dir = spawn_args(&target, true, Some(&dir));
        assert_eq!(
            with_dir[3..],
            [OsString::from("--config"), dir.as_os_str().to_owned()]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_process_is_running_until_it_ends() {
        let process = spawn_process(Path::new("/bin/sleep"), &["0.3".into()], None, || {})
            .expect("start sleep");
        assert!(process.is_running());
        for _ in 0..500 {
            if !process.is_running() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(!process.is_running());
    }

    #[cfg(unix)]
    #[test]
    fn the_reported_state_is_read() {
        let process = spawn_process(
            Path::new("/bin/sh"),
            &[
                "-c".into(),
                "read line; echo \"$line\"; echo connected; sleep 0.5".into(),
            ],
            Some("credentials 00000000-0000-0000-0000-000000000007 x75 - x70"),
            || {},
        )
        .expect("start sh");
        for _ in 0..500 {
            if process.state() == SessionState::Connected {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(process.state(), SessionState::Connected);
        let (id, creds) = process.take_credentials().expect("handed back");
        assert_eq!(id, ConnectionId::from_u128(7));
        assert_eq!(creds.username, "u");
        assert!(process.take_credentials().is_none());
    }

    #[test]
    fn unsaved_host_spawns_v_arg() {
        let plain = spawn_args(
            &LaunchTarget::Host(host("test-host.example", None)),
            false,
            None,
        );
        assert_eq!(plain, vec![OsString::from("/v:test-host.example")]);
        let port = spawn_args(
            &LaunchTarget::Host(host("test-host.example", Some(3390))),
            false,
            None,
        );
        assert_eq!(port, vec![OsString::from("/v:test-host.example:3390")]);
        let v6 = spawn_args(
            &LaunchTarget::Host(host("2001:db8::1", Some(3390))),
            false,
            None,
        );
        assert_eq!(v6, vec![OsString::from("/v:[2001:db8::1]:3390")]);
        let v6_bare = spawn_args(&LaunchTarget::Host(host("::1", None)), false, None);
        assert_eq!(v6_bare, vec![OsString::from("/v:::1")]);
    }

    #[test]
    fn config_arg_only_outside_default_dir() {
        let default = Path::new("/home/u/.config/FerroLink");
        assert_eq!(config_override(default, Some(default)), None);
        assert_eq!(
            config_override(Path::new("/srv/other"), Some(default)),
            Some(PathBuf::from("/srv/other"))
        );
        assert_eq!(config_override(default, None), Some(PathBuf::from(default)));
    }

    #[test]
    fn file_args_pass_the_path_first() {
        let args = file_args(Path::new("/tmp/a.rdp"), None);
        assert_eq!(args, vec![OsString::from("/tmp/a.rdp")]);
    }
}
