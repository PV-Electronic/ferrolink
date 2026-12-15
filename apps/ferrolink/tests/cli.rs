//! Runs the built binary with `--config <tempdir>` so no test touches the real config directory.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;
use std::time::{Duration, SystemTime};

use assert_cmd::Command;
use predicates::str::contains;

fn ferrolink(config: &Path) -> Command {
    let mut cmd = Command::cargo_bin("ferrolink").expect("binary is built");
    cmd.arg("--config").arg(config);
    cmd
}

fn log_files(config: &Path) -> Vec<PathBuf> {
    let logs = config.join("logs");
    let Ok(entries) = fs::read_dir(logs) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("ferrolink-") && name.ends_with(".log"))
        })
        .collect()
}

#[test]
fn help_exits_0() {
    let dir = tempfile::tempdir().expect("tempdir");
    ferrolink(dir.path())
        .arg("/?")
        .assert()
        .code(0)
        .stdout(contains("FerroLink"));
}

#[test]
fn version_prints() {
    let dir = tempfile::tempdir().expect("tempdir");
    ferrolink(dir.path())
        .arg("--version")
        .assert()
        .code(0)
        .stdout(contains(format!("ferrolink {}", env!("CARGO_PKG_VERSION"))));
}

#[test]
fn unknown_option_exits_2() {
    let dir = tempfile::tempdir().expect("tempdir");
    ferrolink(dir.path())
        .arg("/no-such-option")
        .assert()
        .code(2)
        .stderr(contains("ferrolink: unknown option"))
        .stderr(contains("Run 'ferrolink /?' for help."));
}

#[test]
fn gateway_exits_5() {
    let dir = tempfile::tempdir().expect("tempdir");
    ferrolink(dir.path())
        .args(["/v:server.example.test", "/g:gw.example.test"])
        .assert()
        .code(5);
}

#[test]
fn missing_saved_exits_2() {
    let dir = tempfile::tempdir().expect("tempdir");
    ferrolink(dir.path())
        .args(["--open", "no-such-connection"])
        .assert()
        .code(2)
        .stderr(contains("no saved connection named no-such-connection"));
}

#[test]
fn log_file_created_per_process() {
    let dir = tempfile::tempdir().expect("tempdir");
    ferrolink(dir.path())
        .args(["--open", "no-such-connection"])
        .assert()
        .code(2);
    let files = log_files(dir.path());
    assert_eq!(files.len(), 1, "one process writes one log file: {files:?}");
}

#[test]
fn old_logs_pruned() {
    let dir = tempfile::tempdir().expect("tempdir");
    let logs = dir.path().join("logs");
    fs::create_dir_all(&logs).expect("create logs dir");
    let old = File::create(logs.join("ferrolink-2020-01-01-1.log")).expect("create old log");
    old.set_modified(SystemTime::now() - Duration::from_secs(10 * 24 * 60 * 60))
        .expect("set old mtime");
    let recent = File::create(logs.join("ferrolink-2026-12-14-2.log")).expect("create recent log");
    recent
        .set_modified(SystemTime::now())
        .expect("set recent mtime");
    ferrolink(dir.path())
        .args(["--open", "no-such-connection"])
        .assert()
        .code(2);
    assert!(
        !logs.join("ferrolink-2020-01-01-1.log").exists(),
        "log older than 7 days is pruned"
    );
    assert!(
        logs.join("ferrolink-2026-12-14-2.log").exists(),
        "recent log is kept"
    );
}

#[test]
fn two_instances_two_log_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    let binary = env!("CARGO_BIN_EXE_ferrolink");
    let spawn = || {
        StdCommand::new(binary)
            .arg("--config")
            .arg(dir.path())
            .args(["--open", "no-such-connection"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn ferrolink")
    };
    let mut first = spawn();
    let mut second = spawn();
    assert_eq!(first.wait().expect("wait first").code(), Some(2));
    assert_eq!(second.wait().expect("wait second").code(), Some(2));
    assert_eq!(
        log_files(dir.path()).len(),
        2,
        "each process has its own log file"
    );
}

#[test]
fn public_mode_writes_no_log_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let config = dir.path().join("config");
    ferrolink(&config)
        .args(["/public", "missing.rdp"])
        .assert()
        .code(2)
        .stderr(contains("cannot read missing.rdp"));
    assert!(
        !config.join("logs").exists(),
        "/public must not create the logs directory"
    );
    assert!(
        log_files(&config).is_empty(),
        "/public must not write a log file"
    );
}

#[test]
fn list_monitors_exits_0_or_skips_without_display() {
    let dir = tempfile::tempdir().expect("tempdir");
    let output = ferrolink(dir.path())
        .arg("/l")
        .output()
        .expect("run ferrolink /l");
    if output.status.code() == Some(0) {
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(
            text.lines().all(|line| line.contains(" at ")) || text.is_empty(),
            "each monitor line gives its geometry: {text}"
        );
        return;
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    if stderr.contains("cannot list monitors") {
        eprintln!("skipped: winit could not open an event loop here: {stderr}");
        return;
    }
    panic!("/l failed unexpectedly: {stderr}");
}

#[test]
fn parse_error_with_config_logs_in_config_folder() {
    let dir = tempfile::tempdir().expect("tempdir");
    ferrolink(dir.path())
        .arg("/no-such-option")
        .assert()
        .code(2)
        .stderr(contains("ferrolink: unknown option"));
    let files = log_files(dir.path());
    assert_eq!(
        files.len(),
        1,
        "the parse error is logged under --config: {files:?}"
    );
    let text = fs::read_to_string(&files[0]).expect("read log");
    assert!(
        text.contains("unknown option"),
        "the log holds the parse error: {text}"
    );
}
