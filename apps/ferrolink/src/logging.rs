//! Log setup: level precedence, the key-logging caps (spike S1, question 7), the per-process log
//! file (folders chosen by [`logs_dirs`]) and the seven-day pruning.

use std::fs::{self, File, OpenOptions};
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use chrono::{Local, NaiveDate};
use ferrolink_core::store::program_home;
use tracing::{Level, Metadata};
use tracing_appender::non_blocking::{NonBlocking, WorkerGuard};
use tracing_subscriber::filter::{filter_fn, EnvFilter};
use tracing_subscriber::fmt::{self, MakeWriter};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// Level used when neither the command line, the environment nor the settings name one.
const DEFAULT_LEVEL: &str = "info";
/// Appended after the user's filter, so they replace any `winit=` or `egui_winit=` directive the
/// user wrote. `rustls_platform_verifier` logs every self-signed certificate at error level. The
/// graphics crates (`naga`, `wgpu*`) and `mdns_sd` flood `--debug` logs, so they stay at warn.
const CAPS: &str = "winit=warn,egui_winit=warn,rustls_platform_verifier=off,naga=warn,wgpu_core=warn,wgpu_hal=warn,wgpu=warn,mdns_sd=warn";
/// Crates whose own messages can contain typed keys.
const KEY_LOGGERS: [&str; 2] = ["winit", "egui_winit"];
/// Log files older than this are deleted at start-up.
const RETENTION: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// True when the stderr layer is installed, so `report` must not print a second copy.
static STDERR_LOGGING: AtomicBool = AtomicBool::new(false);

/// Keeps the log writer alive; dropping it flushes the file.
pub struct LogGuard {
    _workers: Vec<WorkerGuard>,
}

/// Picks the filter text: command line, then `FERROLINK_LOG`, then the settings, then `info`.
pub fn level_for(cli: Option<&str>, env: Option<&str>, settings: &str) -> String {
    [cli, env, Some(settings)]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|text| !text.is_empty())
        .unwrap_or(DEFAULT_LEVEL)
        .to_owned()
}

/// The folders for log files.
///
/// - `--config <dir>`: `<dir>/logs` only (tests and development).
/// - Production build (release), no `--config`: the operating system's log folder for
///   applications: `%ProgramData%\FerroLink\logs` on Windows, `~/Library/Logs/FerroLink` on macOS.
///   Other systems keep `logs` beside the program.
/// - Development build (debug) or `/debug`: `logs` beside the program. With `/debug` in a release
///   build the system folder is written too, so the same record is in both places.
///
/// The same record goes to every folder listed. `None` entries are left out.
pub fn logs_dirs(config_dir: Option<&Path>, debug: bool) -> Vec<PathBuf> {
    if let Some(dir) = config_dir {
        return vec![dir.join("logs")];
    }
    let mut dirs: Vec<PathBuf> = Vec::new();
    if !cfg!(debug_assertions) {
        dirs.extend(production_logs_dir());
    }
    if cfg!(debug_assertions) || debug {
        dirs.extend(beside_program());
    }
    dirs.dedup();
    dirs
}

/// `logs` beside the program file.
fn beside_program() -> Option<PathBuf> {
    program_home().map(|dir| dir.join("logs"))
}

/// The production log folder of the operating system (see [`logs_dirs`]).
#[cfg(windows)]
fn production_logs_dir() -> Option<PathBuf> {
    let base = std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    Some(base.join("FerroLink").join("logs"))
}

/// The production log folder of the operating system (see [`logs_dirs`]).
#[cfg(target_os = "macos")]
fn production_logs_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Logs/FerroLink"))
}

/// The production log folder of the operating system (see [`logs_dirs`]).
#[cfg(not(any(windows, target_os = "macos")))]
fn production_logs_dir() -> Option<PathBuf> {
    beside_program()
}

/// Starts logging for this process. `settings` is the level from the settings file, used when
/// neither the command line nor `FERROLINK_LOG` names one. With `debug` the default level is
/// `debug` instead of the settings level. In `public` mode nothing is written to
/// disk: no log directory, no pruning and no file; records go to stderr only. A log directory that
/// cannot be used is reported and logging continues on stderr only.
pub fn start(
    logs_dirs: &[PathBuf],
    cli: Option<&str>,
    env: Option<&str>,
    settings: &str,
    public: bool,
    debug: bool,
) -> LogGuard {
    let settings = if debug { "debug" } else { settings };
    let level = level_for(cli, env, settings);
    if public {
        init(&level, Vec::new(), true);
        return LogGuard {
            _workers: Vec::new(),
        };
    }
    let mut writers = Vec::new();
    let mut guards = Vec::new();
    let mut problems = Vec::new();
    if logs_dirs.is_empty() {
        problems.push("log file unavailable: the program path is unknown".to_owned());
    }
    for dir in logs_dirs {
        match prepare_log_file(dir, SystemTime::now()) {
            Ok(file) => {
                let (writer, guard) = tracing_appender::non_blocking(file);
                writers.push(writer);
                guards.push(guard);
            }
            Err(err) => problems.push(format!("log file unavailable in {}: {err}", dir.display())),
        }
    }
    init(&level, writers, std::io::stderr().is_terminal());
    for message in problems {
        report(Level::WARN, &message);
    }
    LogGuard { _workers: guards }
}

/// Reports a message to the log and, when no stderr layer prints it, to stderr.
pub fn report(level: Level, message: &str) {
    match level {
        Level::ERROR => tracing::error!("{message}"),
        Level::WARN => tracing::warn!("{message}"),
        _ => tracing::info!("{message}"),
    }
    if !STDERR_LOGGING.load(Ordering::SeqCst) {
        let prefix = if level == Level::WARN {
            "warning"
        } else {
            "ferrolink"
        };
        eprintln!("{prefix}: {message}");
    }
}

/// The filter for the user's directives with the caps appended.
pub fn env_filter(user: &str) -> EnvFilter {
    let user = user.trim();
    let user = if user.is_empty() { DEFAULT_LEVEL } else { user };
    EnvFilter::builder().parse_lossy(format!("{user},{CAPS}"))
}

/// Drops every record from `winit` and `egui_winit` above `warn`, whatever a more specific
/// directive asks for. Typed keys reach these crates' own logs at trace level.
pub fn allowed(meta: &Metadata<'_>) -> bool {
    let target = meta.target();
    let logs_keys = KEY_LOGGERS.iter().any(|name| {
        target
            .strip_prefix(name)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
    });
    !logs_keys || *meta.level() <= Level::WARN
}

/// The file name of this process's log.
pub fn log_file_name(date: NaiveDate, pid: u32) -> String {
    format!("ferrolink-{}-{pid}.log", date.format("%Y-%m-%d"))
}

/// Deletes `ferrolink-*.log` files in `dir` last modified more than `max_age` before `now`.
pub fn prune_old_logs(dir: &Path, now: SystemTime, max_age: Duration) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !(name.starts_with("ferrolink-") && name.ends_with(".log")) {
            continue;
        }
        if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
            continue;
        }
        let Ok(modified) = entry.metadata().and_then(|meta| meta.modified()) else {
            continue;
        };
        if now.duration_since(modified).is_ok_and(|age| age > max_age) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Creates the logs directory, prunes old files and opens this process's log file for append.
fn prepare_log_file(logs_dir: &Path, now: SystemTime) -> io::Result<File> {
    fs::create_dir_all(logs_dir)?;
    prune_old_logs(logs_dir, now, RETENTION);
    let name = log_file_name(Local::now().date_naive(), std::process::id());
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(logs_dir.join(name))
}

/// Installs the global subscriber: the filter, the caps, an optional file and an optional stderr.
fn init(level: &str, files: Vec<NonBlocking>, to_stderr: bool) {
    let file_layer =
        (!files.is_empty()).then(|| fmt::layer().with_ansi(false).with_writer(Fanout(files)));
    let stderr_layer = to_stderr.then(|| fmt::layer().with_writer(io::stderr));
    STDERR_LOGGING.store(to_stderr, Ordering::SeqCst);
    let _ = tracing_subscriber::registry()
        .with(env_filter(level))
        .with(filter_fn(allowed))
        .with(file_layer)
        .with(stderr_layer)
        .try_init();
}

/// Writes every record to each of the log folders, so the same line lands beside the program and
/// in the operating system's folder.
#[derive(Clone)]
struct Fanout(Vec<NonBlocking>);

impl io::Write for Fanout {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        for writer in &mut self.0 {
            writer.write_all(data)?;
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        for writer in &mut self.0 {
            writer.flush()?;
        }
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Fanout {
    type Writer = Fanout;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use std::time::UNIX_EPOCH;

    /// A writer whose bytes the test can read back.
    #[derive(Clone, Default)]
    struct SharedBuf(Arc<Mutex<Vec<u8>>>);

    impl io::Write for SharedBuf {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            if let Ok(mut bytes) = self.0.lock() {
                bytes.extend_from_slice(data);
            }
            Ok(data.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl SharedBuf {
        fn text(&self) -> String {
            let bytes = self.0.lock().map(|bytes| bytes.clone()).unwrap_or_default();
            String::from_utf8_lossy(&bytes).into_owned()
        }
    }

    /// The same layers as `init`, writing into `buf`.
    fn test_subscriber(level: &str, buf: SharedBuf) -> impl tracing::Subscriber + Send + Sync {
        tracing_subscriber::registry()
            .with(env_filter(level))
            .with(filter_fn(allowed))
            .with(
                fmt::layer()
                    .with_ansi(false)
                    .with_writer(move || buf.clone()),
            )
    }

    /// Emits records a typed key could appear in, through `tracing` and through `log`.
    fn emit_key_like_records() {
        tracing::trace!(target: "egui_winit", "KEY_TRACE_EGUI");
        tracing::debug!(target: "egui_winit::event", "KEY_DEBUG_EGUI");
        tracing::trace!(target: "winit::platform_impl", "KEY_TRACE_PLATFORM");
        tracing::trace!(target: "winit", "KEY_TRACE_WINIT");
        tracing::trace_span!(target: "egui_winit", "KEY_SPAN").in_scope(|| {
            tracing::trace!(target: "egui_winit", "KEY_IN_SPAN");
        });
        tracing::error!(target: "rustls_platform_verifier", "RUSTLS_ERROR");
        let record = log::Record::builder()
            .args(format_args!("KEY_LOG_RECORD"))
            .level(log::Level::Trace)
            .target("egui_winit")
            .build();
        log::Log::log(&tracing_log::LogTracer::new(), &record);
    }

    #[test]
    fn graphics_and_discovery_libraries_log_only_warnings() {
        for level in ["debug", "trace"] {
            let buf = SharedBuf::default();
            let subscriber = test_subscriber(level, buf.clone());
            tracing::subscriber::with_default(subscriber, || {
                tracing::debug!(target: "ferrolink", "APP_DEBUG");
                tracing::debug!(target: "naga::front::wgsl", "NAGA_DEBUG");
                tracing::debug!(target: "wgpu_core::device", "WGPU_CORE_DEBUG");
                tracing::trace!(target: "wgpu_hal::vulkan", "WGPU_HAL_TRACE");
                tracing::debug!(target: "wgpu", "WGPU_DEBUG");
                tracing::debug!(target: "mdns_sd::service_daemon", "MDNS_DEBUG");
                tracing::warn!(target: "wgpu_hal::vulkan", "WGPU_HAL_WARN_KEPT");
                tracing::warn!(target: "mdns_sd", "MDNS_WARN_KEPT");
            });
            let text = buf.text();
            assert!(text.contains("APP_DEBUG"), "{level}: app debug must pass");
            assert!(
                text.contains("WGPU_HAL_WARN_KEPT"),
                "{level}: warn must pass"
            );
            assert!(text.contains("MDNS_WARN_KEPT"), "{level}: warn must pass");
            for marker in [
                "NAGA_DEBUG",
                "WGPU_CORE_DEBUG",
                "WGPU_HAL_TRACE",
                "WGPU_DEBUG",
                "MDNS_DEBUG",
            ] {
                assert!(!text.contains(marker), "{level}: {marker} was logged");
            }
        }
    }

    #[test]
    fn user_filter_cannot_enable_key_logging() {
        for level in [
            "trace",
            "trace,egui_winit=trace",
            "info,winit::platform_impl=trace",
            "info,egui_winit=debug,winit=trace",
        ] {
            let buf = SharedBuf::default();
            let subscriber = test_subscriber(level, buf.clone());
            tracing::subscriber::with_default(subscriber, || {
                tracing::info!(target: "ferrolink", "APP_INFO");
                tracing::warn!(target: "winit", "WARN_KEPT");
                emit_key_like_records();
            });
            let text = buf.text();
            assert!(text.contains("APP_INFO"), "{level}: app records must pass");
            assert!(
                text.contains("WARN_KEPT"),
                "{level}: warn records must pass"
            );
            for marker in [
                "KEY_TRACE_EGUI",
                "KEY_DEBUG_EGUI",
                "KEY_TRACE_PLATFORM",
                "KEY_TRACE_WINIT",
                "KEY_IN_SPAN",
                "KEY_LOG_RECORD",
                "RUSTLS_ERROR",
            ] {
                assert!(!text.contains(marker), "{level}: {marker} was logged");
            }
        }
    }

    #[test]
    fn level_precedence_is_cli_env_settings_default() {
        assert_eq!(level_for(Some("debug"), Some("warn"), "error"), "debug");
        assert_eq!(level_for(None, Some("warn"), "error"), "warn");
        assert_eq!(level_for(Some(" "), None, "error"), "error");
        assert_eq!(level_for(None, None, ""), "info");
    }

    #[test]
    fn config_override_puts_logs_in_the_config_folder() {
        let dir = Path::new("/somewhere/else");
        assert_eq!(logs_dirs(Some(dir), false), vec![dir.join("logs")]);
    }

    #[test]
    fn development_builds_keep_logs_beside_the_program() {
        if cfg!(debug_assertions) {
            let dirs = logs_dirs(None, true);
            assert_eq!(
                dirs.last().map(|dir| dir.as_path()),
                beside_program().as_deref()
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn production_logs_live_in_programdata() {
        let path = production_logs_dir().expect("a ProgramData folder is named");
        assert!(path.ends_with(r"FerroLink\logs"), "{}", path.display());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn production_logs_use_the_macos_logs_folder() {
        let path = production_logs_dir().expect("HOME is set");
        assert!(
            path.ends_with("Library/Logs/FerroLink"),
            "{}",
            path.display()
        );
    }

    #[test]
    fn log_file_name_has_date_and_pid() {
        let date = NaiveDate::from_ymd_opt(2026, 3, 7).expect("valid date");
        assert_eq!(log_file_name(date, 4242), "ferrolink-2026-03-07-4242.log");
    }

    #[test]
    fn prune_keeps_recent_and_foreign_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let now = UNIX_EPOCH + Duration::from_secs(2_000_000_000);
        let old = now - RETENTION - Duration::from_secs(60);
        for (name, when) in [
            ("ferrolink-old.log", old),
            ("ferrolink-new.log", now),
            ("notes.txt", old),
        ] {
            let file = File::create(dir.path().join(name)).expect("create");
            file.set_modified(when).expect("set mtime");
        }
        prune_old_logs(dir.path(), now, RETENTION);
        assert!(!dir.path().join("ferrolink-old.log").exists());
        assert!(dir.path().join("ferrolink-new.log").exists());
        assert!(dir.path().join("notes.txt").exists());
    }
}
