//! The FerroLink binary: argument parsing, store and logging start-up, and exit codes.
//!
//! `run` returns the exit code and `main` calls `process::exit` only after `run` has returned,
//! so the log worker guard is dropped (and flushed) first.

#![forbid(unsafe_code)]

mod connect;
mod dispatch;
mod logging;
mod panic;

use ferrolink_cli::LaunchMode;
use ferrolink_core::store::{Store, StorePaths};
use tracing::Level;

fn main() {
    let code = guard_panics(run);
    std::process::exit(code);
}

/// Runs `f` and maps a panic to exit code 1 (internal error). The panic hook has already logged
/// the location; the payload is never printed.
fn guard_panics<F: FnOnce() -> i32 + std::panic::UnwindSafe>(f: F) -> i32 {
    std::panic::catch_unwind(f).unwrap_or(1)
}

/// Parses the command line, runs the chosen mode and returns the process exit code.
///
/// Logging starts before anything that can fail (parsing, opening the store), so every error is
/// written to the log file. Help and version print and exit without a log file.
fn run() -> i32 {
    panic::install();
    let env_level = std::env::var("FERROLINK_LOG").ok();
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let request = match ferrolink_cli::parse(args.iter().cloned()) {
        Ok(request) => request,
        Err(err) => {
            let _log = logging::start(
                &logging::logs_dirs(config_from_args(&args).as_deref(), false),
                None,
                env_level.as_deref(),
                "",
                false,
                false,
            );
            logging::report(Level::ERROR, &err.to_string());
            eprintln!("Run 'ferrolink /?' for help.");
            return err.exit_code();
        }
    };
    match &request.mode {
        LaunchMode::Help(text) => {
            print!("{text}");
            return 0;
        }
        LaunchMode::Version => {
            println!("ferrolink {}", env!("CARGO_PKG_VERSION"));
            return 0;
        }
        _ => {}
    }
    let public_mode = matches!(&request.mode, LaunchMode::Connect(args) if args.public_mode);
    let paths = match request.config_dir.as_deref() {
        Some(dir) => Ok(StorePaths::in_dir(dir)),
        None => StorePaths::beside_executable(),
    };
    let store = open_store(paths, public_mode);
    let settings_level = store
        .as_ref()
        .map(|store| store.settings().log_level.clone())
        .unwrap_or_default();
    let logs = logging::logs_dirs(request.config_dir.as_deref(), request.debug);
    let _log = logging::start(
        &logs,
        request.log_level.as_deref(),
        env_level.as_deref(),
        &settings_level,
        public_mode,
        request.debug || cfg!(debug_assertions),
    );
    tracing::debug!(
        version = env!("CARGO_PKG_VERSION"),
        mode = mode_name(&request.mode),
        debug = request.debug,
        public = public_mode,
        config = ?request.config_dir,
        logs = ?logs,
        "startup"
    );
    if let Ok(store) = &store {
        tracing::debug!(
            dir = %store.paths().dir.display(),
            connections = store.connections().len(),
            read_only = public_mode,
            "store opened"
        );
    }
    for warning in &request.warnings {
        logging::report(Level::WARN, warning);
    }
    let store = match store {
        Ok(store) => store,
        Err(message) => {
            logging::report(Level::ERROR, &message);
            return 1;
        }
    };
    dispatch::run(request.mode, store)
}

/// The `--config <dir>` (or `--config=<dir>`) value in the raw arguments, for the parse-error
/// branch where the parser has not returned a request. Same name matching as the parser.
fn config_from_args(args: &[std::ffi::OsString]) -> Option<std::path::PathBuf> {
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let Some(text) = arg.to_str() else {
            continue;
        };
        let Some(body) = text.strip_prefix("--") else {
            continue;
        };
        let (name, inline) = match body.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (body, None),
        };
        if !name.eq_ignore_ascii_case("config") {
            continue;
        }
        return match inline {
            Some(value) => Some(std::path::PathBuf::from(value)),
            None => rest.next().map(std::path::PathBuf::from),
        };
    }
    None
}

/// The name of a mode, for the debug log.
fn mode_name(mode: &LaunchMode) -> &'static str {
    match mode {
        LaunchMode::Launcher => "launcher",
        LaunchMode::Connect(_) => "connect",
        LaunchMode::Edit(_) => "edit",
        LaunchMode::ListMonitors => "list-monitors",
        LaunchMode::Help(_) => "help",
        LaunchMode::Version => "version",
    }
}

/// Opens the store read-only in `/public` mode and read-write otherwise.
fn open_store(
    paths: Result<StorePaths, ferrolink_core::store::StoreError>,
    public: bool,
) -> Result<Store, String> {
    let paths = paths.map_err(|err| format!("cannot find the config directory: {err}"))?;
    let opened = if public {
        Store::open_read_only(paths)
    } else {
        Store::open(paths)
    };
    opened.map_err(|err| format!("cannot open the store: {err}"))
}

#[cfg(test)]
mod tests {
    use super::{config_from_args, guard_panics};
    use std::ffi::OsString;
    use std::path::PathBuf;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn config_is_read_from_raw_arguments() {
        assert_eq!(
            config_from_args(&args(&["/bogus", "--config", "/tmp/cfg"])),
            Some(PathBuf::from("/tmp/cfg"))
        );
        assert_eq!(
            config_from_args(&args(&["--CONFIG=/tmp/inline"])),
            Some(PathBuf::from("/tmp/inline"))
        );
        assert_eq!(config_from_args(&args(&["/bogus"])), None);
        assert_eq!(config_from_args(&args(&["--config"])), None);
    }

    #[test]
    fn panic_maps_to_exit_1() {
        assert_eq!(guard_panics(|| panic!("test panic")), 1);
        assert_eq!(guard_panics(|| 7), 7);
    }
}
