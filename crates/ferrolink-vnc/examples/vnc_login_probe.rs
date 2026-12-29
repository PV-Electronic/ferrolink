//! Sign-in probe for a Mac Screen Sharing server (VNC).
//!
//! Run with `cargo run -p ferrolink-vnc --example vnc_login_probe -- <host> <user> [port]`.
//! The password is read from the terminal with echo off and is never printed. The user name and
//! the password are reported as character counts only, so a typo can be spotted.
//! Exit code: 0 when the sign-in worked, 1 otherwise.

#![forbid(unsafe_code)]

use std::io::{self, BufRead, Write};
use std::process::{Command, ExitCode, Stdio};
use std::sync::Arc;
use std::time::Duration;

use ferrolink_session::{SessionCommand, SessionEvent, SessionHandle};
use ferrolink_vnc::{spawn_vnc, KeyMapping, VncConfig};
use secrecy::{ExposeSecret, SecretString};

const DEFAULT_PORT: u16 = 5900;
const EVENT_WAIT: Duration = Duration::from_secs(90);
const USAGE: &str = "usage: vnc_login_probe <host> <user> [port]";

/// Turns terminal echo off while it lives. Echo comes back on drop, on every return path.
struct EchoOff;

impl EchoOff {
    fn new() -> io::Result<Self> {
        stty("-echo")?;
        Ok(Self)
    }
}

impl Drop for EchoOff {
    fn drop(&mut self) {
        // Nothing more can be done if this fails; the probe is ending anyway.
        let _ = stty("echo");
    }
}

fn stty(mode: &str) -> io::Result<()> {
    let status = Command::new("stty")
        .arg(mode)
        .stdin(Stdio::inherit())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "stty {mode} failed; run the probe in a terminal"
        )))
    }
}

/// Reads one line from the terminal without echo.
fn read_password() -> io::Result<SecretString> {
    eprint!("Password: ");
    io::stderr().flush()?;
    let guard = EchoOff::new()?;
    let mut line = String::new();
    let read = io::stdin().lock().read_line(&mut line);
    drop(guard);
    eprintln!();
    read?;
    Ok(SecretString::from(
        line.trim_end_matches(['\r', '\n']).to_owned(),
    ))
}

struct Args {
    host: String,
    user: String,
    port: u16,
}

fn parse_args() -> Result<Args, String> {
    let mut args = std::env::args().skip(1);
    let host = args.next().ok_or_else(|| USAGE.to_owned())?;
    let user = args.next().ok_or_else(|| USAGE.to_owned())?;
    let port = match args.next() {
        Some(text) => text
            .parse()
            .map_err(|_| format!("not a port number: {text}"))?,
        None => DEFAULT_PORT,
    };
    if args.next().is_some() {
        return Err(USAGE.to_owned());
    }
    Ok(Args { host, user, port })
}

/// Prints the session events until the session ends. Disconnects as soon as it is connected.
/// Returns true when the sign-in worked.
fn follow(handle: &SessionHandle) -> bool {
    let mut connected = false;
    loop {
        let event = match handle.events.recv_timeout(EVENT_WAIT) {
            Ok(event) => event,
            Err(error) => {
                println!("No event for {} s: {error}", EVENT_WAIT.as_secs());
                return false;
            }
        };
        match event {
            SessionEvent::Stage(stage) => println!("Stage: {stage}"),
            SessionEvent::Connected {
                security,
                width,
                height,
            } => {
                connected = true;
                println!(
                    "Connected: security.auth = {}, size {width}x{height}",
                    security.auth
                );
                // The session answers with Disconnected, which ends this loop.
                let _ = handle.commands.send(SessionCommand::Disconnect);
            }
            SessionEvent::Disconnected(reason) => {
                println!("Disconnected: {reason:?}");
                return connected;
            }
            _ => {}
        }
    }
}

fn run() -> Result<bool, String> {
    let args = parse_args()?;
    let password = read_password().map_err(|error| format!("cannot read the password: {error}"))?;
    let counts = (
        args.user.chars().count(),
        password.expose_secret().chars().count(),
    );
    let cfg = VncConfig {
        host: args.host.clone(),
        port: args.port,
        username: args.user,
        password,
        keys: KeyMapping::default(),
        shared: true,
        wake_ui: Arc::new(|| {}),
    };
    println!("Probing {}:{} ...", args.host, args.port);
    let handle = spawn_vnc(cfg);
    let ok = follow(&handle);
    println!(
        "User name: {} characters, password: {} characters",
        counts.0, counts.1
    );
    Ok(ok)
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::from(1)
        }
    }
}
