//! UI entry points used by the binary (Contract C9). Each function only calls into a module.

use std::path::PathBuf;
use std::sync::Arc;

use ferrolink_core::model::{Connection, ResolvedSettings};
use ferrolink_core::store::Store;
use ferrolink_secrets::SecretStore;

/// Dependencies of the launcher.
pub struct LauncherDeps {
    /// Connection store.
    pub store: Store,
    /// Credential store.
    pub secrets: Arc<dyn SecretStore>,
    /// Path of the running binary, used to spawn sessions.
    pub exe: PathBuf,
}

/// Runs the eframe launcher; blocks until it is closed.
pub fn run_launcher(deps: LauncherDeps) -> anyhow::Result<()> {
    crate::launcher::run(deps)
}

/// Dependencies of a session window.
pub struct SessionWindowDeps {
    /// Connection store.
    pub store: Store,
    /// Credential store.
    pub secrets: Arc<dyn SecretStore>,
    /// Connection to open.
    pub connection: Connection,
    /// Resolved settings.
    pub settings: ResolvedSettings,
    /// `/public`: nothing is persisted.
    pub public_mode: bool,
    /// Start in full screen.
    pub start_fullscreen: bool,
}

/// Runs a winit event loop with one session window; returns the process exit code
/// (see 00-overview §4).
pub fn run_session_window(deps: SessionWindowDeps) -> anyhow::Result<i32> {
    crate::session::run_window(deps)
}

/// The `/edit` dialog.
pub fn run_edit_dialog(store: Store, rdp_path: PathBuf) -> anyhow::Result<()> {
    crate::dialogs::edit_rdp::run(store, rdp_path)
}

/// The `/l` monitor list.
pub fn list_monitors() -> anyhow::Result<Vec<MonitorInfo>> {
    crate::monitors::list()
}

/// One local monitor.
#[derive(Debug, Clone)]
pub struct MonitorInfo {
    /// Index in enumeration order.
    pub id: u32,
    /// Monitor name.
    pub name: String,
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width in px.
    pub width: u32,
    /// Height in px.
    pub height: u32,
    /// OS scale factor.
    pub scale: f32,
    /// Whether this is the primary monitor.
    pub primary: bool,
}
