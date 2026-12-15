//! T-031: a synthetic canary password never reaches the log files, stderr, the store or
//! export files under a temporary `--config` folder, nor a panic message.
//!
//! The canary is a fixed synthetic string, never a real credential. The binary has no way to
//! type a password without a display, so the credential path runs in-process through the session
//! controller with the fake session (`ferrolink_ui::session::testing`). The binary itself is run
//! for the start-up and connect-error paths that need no window.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use assert_cmd::Command;
use ferrolink_core::model::Connection;
use ferrolink_core::rdpfile;
use ferrolink_core::store::{Store, StorePaths};
use ferrolink_secrets::{Credentials, MemoryStore, SecretStore};
use ferrolink_session::api::{DisconnectReason, SessionEvent};
use ferrolink_transport::api::TlsInfo;
use ferrolink_ui::api::SessionWindowDeps;
use ferrolink_ui::session::controller::Controller;
use ferrolink_ui::session::save_bar::SaveChoice;
use ferrolink_ui::session::testing::FakeSession;
use secrecy::{ExposeSecret, SecretString};

/// Synthetic password. Distinctive so that any leak is easy to find.
const CANARY: &str = "S3cr3t-Canary-91f2";
/// Synthetic user name.
const CANARY_USER: &str = "canary-user-5a1c";
/// Synthetic host; the `.invalid` top-level domain is reserved and never resolves.
const CANARY_HOST: &str = "canary-host.invalid";

/// The byte patterns the canary can appear as: UTF-8 and UTF-16LE.
fn needles() -> [Vec<u8>; 2] {
    let utf16: Vec<u8> = CANARY.encode_utf16().flat_map(u16::to_le_bytes).collect();
    [CANARY.as_bytes().to_vec(), utf16]
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

/// Fails the test when `bytes` holds the canary in either encoding.
fn assert_no_canary(label: &str, bytes: &[u8]) {
    for needle in needles() {
        assert!(
            !contains(bytes, &needle),
            "the synthetic password was written to {label}"
        );
    }
}

/// Every file below `dir`, recursively.
fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return found;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files_under(&path));
        } else {
            found.push(path);
        }
    }
    found
}

/// A log writer that appends to a file and can be cloned for `tracing`.
#[derive(Clone)]
struct FileWriter(Arc<Mutex<fs::File>>);

impl io::Write for FileWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        match self.0.lock() {
            Ok(mut file) => io::Write::write(&mut *file, data),
            Err(_) => Err(io::Error::other("log file lock poisoned")),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self.0.lock() {
            Ok(mut file) => io::Write::flush(&mut *file),
            Err(_) => Err(io::Error::other("log file lock poisoned")),
        }
    }
}

/// Runs the binary with `--config <dir>` and the given arguments; returns its stderr.
fn run_binary(config: &Path, args: &[&str]) -> (i32, String, String) {
    let output = Command::cargo_bin("ferrolink")
        .expect("binary is built")
        .arg("--config")
        .arg(config)
        .args(args)
        .output()
        .expect("binary runs");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// The binary paths that need no window: help and a connect to a saved name that does not
/// exist. The canary is never given to the binary.
fn exercise_binary(config: &Path) -> Vec<(String, String)> {
    let mut captured = Vec::new();
    let (code, stdout, stderr) = run_binary(config, &["/?"]);
    assert_eq!(code, 0, "help exits 0");
    captured.push(("stdout of /?".to_owned(), stdout));
    captured.push(("stderr of /?".to_owned(), stderr));

    let (code, stdout, stderr) = run_binary(config, &["--open", "no-such-saved-name"]);
    assert_eq!(code, 2, "an unknown saved name exits 2");
    captured.push(("stdout of --open".to_owned(), stdout));
    captured.push(("stderr of --open".to_owned(), stderr));
    captured
}

/// Drives the controller through: prompt, failed sign-in, second sign-in, success, save, and
/// an export. Returns the synthetic password as seen by the fake engine (to prove the flow ran).
fn exercise_controller(config: &Path, log: &Arc<Mutex<fs::File>>) -> bool {
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer({
            let log = Arc::clone(log);
            move || FileWriter(Arc::clone(&log))
        })
        .finish();

    tracing::subscriber::with_default(subscriber, || {
        let store = Store::open(StorePaths::in_dir(config)).expect("store opens");
        let mut connection = Connection::new(CANARY_HOST);
        connection.settings.username = Some(CANARY_USER.to_owned());
        let settings = store.resolve(&connection);
        let export_settings = settings.clone();
        let secrets: Arc<dyn SecretStore> = Arc::new(MemoryStore::default());
        let fake = FakeSession::default();
        let deps = SessionWindowDeps {
            store,
            secrets: Arc::clone(&secrets),
            connection: connection.clone(),
            settings,
            public_mode: false,
            start_fullscreen: false,
        };
        let mut ctrl = Controller::new(deps, Box::new(fake.clone()));
        let typed =
            || Credentials::from_input(CANARY_USER, None, SecretString::from(CANARY.to_owned()));

        // Prompt, then a failed sign-in.
        ctrl.on_resize((1280, 720), 1.0);
        ctrl.submit_credentials(typed());
        fake.push(SessionEvent::Disconnected(DisconnectReason::AuthFailed(
            String::new(),
        )));
        ctrl.pump();

        // Second attempt succeeds, then the save bar answer.
        ctrl.submit_credentials(typed());
        fake.push(SessionEvent::Connected {
            security: ferrolink_session::api::SecurityInfo {
                tls: TlsInfo::default(),
                nla: true,
                auth: "NTLM".to_owned(),
                legacy: None,
            },
            width: 1280,
            height: 720,
        });
        ctrl.pump();
        ctrl.on_save_choice(SaveChoice::Save);

        // The session ends; the program finishes.
        fake.push(SessionEvent::Disconnected(DisconnectReason::User));
        ctrl.pump();
        ctrl.finish();
        drop(ctrl);

        // The .rdp export of the same connection.
        let file = rdpfile::from_connection(&connection, &export_settings);
        file.write(&config.join("export-check.rdp"))
            .expect("export writes");

        let seen = fake
            .with_last_config(|config| config.credentials.password.expose_secret() == CANARY)
            .unwrap_or(false);
        let saved_in_secrets = secrets
            .get(&ferrolink_secrets::SecretKey::Connection(connection.id))
            .ok()
            .flatten()
            .is_some();
        seen && saved_in_secrets
    })
}

#[test]
fn canary_never_written() {
    let config = tempfile::tempdir().expect("tempdir");
    let config = config.path();
    let logs = config.join("logs");
    fs::create_dir_all(&logs).expect("logs folder");
    let log_path = logs.join("ferrolink-controller-test.log");
    let log = Arc::new(Mutex::new(fs::File::create(&log_path).expect("log file")));

    // Any panic during the controller path is recorded here instead of printed.
    let panics: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let previous_hook = std::panic::take_hook();
    {
        let panics = Arc::clone(&panics);
        std::panic::set_hook(Box::new(move |info| {
            if let Ok(mut list) = panics.lock() {
                list.push(info.to_string());
            }
        }));
    }
    let flow = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        exercise_controller(config, &log)
    }));
    std::panic::set_hook(previous_hook);

    let flow_ran = flow.expect("the controller path does not panic");
    assert!(
        flow_ran,
        "the synthetic password reached the engine and the secret store"
    );
    for text in panics.lock().expect("panic list").iter() {
        assert_no_canary("a panic message", text.as_bytes());
    }

    let captured = exercise_binary(config);
    for (label, text) in &captured {
        assert_no_canary(label, text.as_bytes());
    }

    // The controller log must hold real records, or the scan below proves nothing.
    let controller_log = fs::read(&log_path).expect("log readable");
    assert!(
        contains(&controller_log, b"session connected"),
        "the controller wrote its records to the log"
    );

    for path in files_under(config) {
        let bytes = fs::read(&path).expect("file readable");
        assert_no_canary(&path.display().to_string(), &bytes);
    }
}
