//! Runs the mode chosen on the command line and maps each outcome to an exit code.

use std::sync::Arc;

use ferrolink_cli::{ConnectArgs, LaunchMode};
use ferrolink_core::model::DisplayMode;
use ferrolink_core::store::Store;
use ferrolink_secrets::{default_store, MemoryStore, SecretStore};
use ferrolink_ui::{
    list_monitors, run_edit_dialog, run_launcher, run_session_window, LauncherDeps,
    SessionWindowDeps,
};
use tracing::Level;

use crate::connect;
use crate::logging;

/// Runs `mode` and returns the process exit code.
pub fn run(mode: LaunchMode, store: Store) -> i32 {
    match mode {
        LaunchMode::Launcher => launcher(store),
        LaunchMode::Connect(args) => connect_session(store, &args),
        LaunchMode::Edit(path) => match run_edit_dialog(store, path) {
            Ok(()) => 0,
            Err(err) => fail(&format!("{err:#}")),
        },
        LaunchMode::ListMonitors => list(),
        // Help and version are printed before the store is opened.
        LaunchMode::Help(_) | LaunchMode::Version => 0,
    }
}

fn launcher(store: Store) -> i32 {
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(err) => return fail(&format!("cannot find the program path: {err}")),
    };
    let deps = LauncherDeps {
        store,
        secrets: secrets(false),
        exe,
    };
    match run_launcher(deps) {
        Ok(()) => 0,
        Err(err) => fail(&format!("{err:#}")),
    }
}

fn connect_session(store: Store, args: &ConnectArgs) -> i32 {
    let (connection, warnings) = match connect::connection_for(&store, args) {
        Ok(found) => found,
        Err(failure) => {
            logging::report(Level::ERROR, &failure.message);
            return failure.exit;
        }
    };
    for warning in &warnings {
        logging::report(Level::WARN, warning);
    }
    let settings = store.resolve(&connection);
    let start_fullscreen = settings.display == DisplayMode::Fullscreen;
    let deps = SessionWindowDeps {
        store,
        secrets: secrets(args.public_mode),
        connection,
        settings,
        public_mode: args.public_mode,
        start_fullscreen,
    };
    match run_session_window(deps) {
        Ok(code) => code,
        Err(err) => fail(&format!("{err:#}")),
    }
}

/// Prints the monitor list like mstsc `/l`: id, primary marker, geometry and scale.
fn list() -> i32 {
    match list_monitors() {
        Ok(monitors) => {
            for monitor in monitors {
                let primary = if monitor.primary { " (primary)" } else { "" };
                println!(
                    "{}: {}{primary} {}x{} at {},{} scale {}",
                    monitor.id,
                    monitor.name,
                    monitor.width,
                    monitor.height,
                    monitor.x,
                    monitor.y,
                    monitor.scale
                );
            }
            0
        }
        Err(err) => fail(&format!("cannot list monitors: {err:#}")),
    }
}

/// Credentials go to the keychain, or to memory in `/public` mode.
fn secrets(public: bool) -> Arc<dyn SecretStore> {
    if public {
        Arc::new(MemoryStore::default())
    } else {
        Arc::from(default_store())
    }
}

fn fail(message: &str) -> i32 {
    logging::report(Level::ERROR, message);
    1
}
