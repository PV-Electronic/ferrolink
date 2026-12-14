//! Owned by T-011: store files, locking, atomic writes and reload (Contract C2).

mod io;
mod lock;
pub mod state;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::{
    CertPin, Connection, ConnectionId, ConnectionSettings, Folder, Profile, RecentEntry,
    ResolvedSettings,
};

/// Locations of the files of one store.
#[derive(Debug, Clone)]
pub struct StorePaths {
    /// Config directory.
    pub dir: PathBuf,
    /// `dir/connections.toml`.
    pub connections: PathBuf,
    /// `dir/settings.toml`.
    pub settings: PathBuf,
    /// `dir/state.toml`.
    pub state: PathBuf,
    /// `dir/ferrolink.lock`.
    pub lock: PathBuf,
}

impl StorePaths {
    /// Paths in the user's config directory (`directories::ProjectDirs`
    /// "dev", "FerroLink", "FerroLink").
    pub fn default_for_user() -> Result<Self, StoreError> {
        todo!()
    }

    /// Paths inside the given directory.
    pub fn in_dir(_dir: &Path) -> Self {
        todo!()
    }
}

/// UI theme.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    /// Follow the operating system.
    #[default]
    System,
    /// Light theme.
    Light,
    /// Dark theme.
    Dark,
}

/// When system shortcuts are sent to the remote session.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyboardGrab {
    /// Only in full screen.
    #[default]
    FullscreenOnly,
    /// Always while the window has focus.
    Always,
    /// Never.
    Never,
}

/// Where new sessions open.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenSessionsIn {
    /// One window per session.
    #[default]
    Window,
    /// Tabbed workspace (1.0).
    Tab,
}

/// Content of `connections.toml`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConnectionsFile {
    /// Schema version, MVP = 1.
    pub schema_version: u32,
    /// Overrides on top of `ResolvedSettings::microsoft_rdp_direct()`.
    pub defaults: Option<ConnectionSettings>,
    /// Profiles.
    pub profiles: Vec<Profile>,
    /// Folders (1.0).
    pub folders: Vec<Folder>,
    /// Saved connections.
    pub connections: Vec<Connection>,
}

/// Content of `settings.toml`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// UI theme.
    pub theme: Theme,
    /// Keyboard grab policy.
    pub keyboard_grab: KeyboardGrab,
    /// Log level, empty = "info".
    pub log_level: String,
    /// Where new sessions open.
    pub open_sessions_in: OpenSessionsIn,
}

/// Content of `state.toml`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StateFile {
    /// Newest first, max 50.
    pub recents: Vec<RecentEntry>,
    /// Display order of favorites.
    pub favorites_order: Vec<ConnectionId>,
    /// Lowercase host names for which credentials are never saved.
    pub never_save_hosts: Vec<String>,
}

/// Errors of the store.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// File system failure.
    #[error("io error at {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// A file could not be parsed.
    #[error("parse error in {path}: {message}")]
    Parse { path: PathBuf, message: String },
    /// The file was written by a newer version.
    #[error("unsupported schema version {0}")]
    Schema(u32),
    /// No config directory could be determined.
    #[error("no config directory for this user")]
    NoConfigDir,
    /// Unknown connection id.
    #[error("connection not found: {0}")]
    NotFound(ConnectionId),
}

/// Handle to the on-disk connection list, settings and state.
pub struct Store {
    _private: (),
}

impl Store {
    /// Opens the store, creating the directory and files if missing.
    pub fn open(_paths: StorePaths) -> Result<Self, StoreError> {
        todo!()
    }

    /// Opens the store for `/public` mode: writes become no-ops.
    pub fn open_read_only(_paths: StorePaths) -> Result<Self, StoreError> {
        todo!()
    }

    /// Locations of the files.
    pub fn paths(&self) -> &StorePaths {
        todo!()
    }

    /// All saved connections.
    pub fn connections(&self) -> &[Connection] {
        todo!()
    }

    /// All profiles.
    pub fn profiles(&self) -> &[Profile] {
        todo!()
    }

    /// All folders.
    pub fn folders(&self) -> &[Folder] {
        todo!()
    }

    /// Connection by id.
    pub fn get(&self, _id: ConnectionId) -> Option<&Connection> {
        todo!()
    }

    /// Case-insensitive match on name or host, best first.
    pub fn find(&self, _query: &str) -> Vec<&Connection> {
        todo!()
    }

    /// Exact match on name or host.
    pub fn find_exact(&self, _name_or_host: &str) -> Option<&Connection> {
        todo!()
    }

    /// Preset plus the overrides from the file.
    pub fn defaults(&self) -> ResolvedSettings {
        todo!()
    }

    /// Effective settings of a connection.
    pub fn resolve(&self, _conn: &Connection) -> ResolvedSettings {
        todo!()
    }

    /// Application settings.
    pub fn settings(&self) -> &AppSettings {
        todo!()
    }

    /// Recents, favorites order and never-save hosts.
    pub fn state(&self) -> &StateFile {
        todo!()
    }

    // Every mutating call: lock → re-read file from disk → apply → write temp → fsync → rename →
    // unlock, then refresh the in-memory copy. Safe across processes.

    /// Inserts or replaces a connection.
    pub fn upsert_connection(&mut self, _conn: Connection) -> Result<(), StoreError> {
        todo!()
    }

    /// Removes a connection and returns it.
    pub fn delete_connection(&mut self, _id: ConnectionId) -> Result<Connection, StoreError> {
        todo!()
    }

    /// Replaces the default overrides.
    pub fn set_default_overrides(
        &mut self,
        _overrides: ConnectionSettings,
    ) -> Result<(), StoreError> {
        todo!()
    }

    /// Inserts or replaces a profile.
    pub fn upsert_profile(&mut self, _profile: Profile) -> Result<(), StoreError> {
        todo!()
    }

    /// Replaces the application settings.
    pub fn set_app_settings(&mut self, _s: AppSettings) -> Result<(), StoreError> {
        todo!()
    }

    /// Adds a recent entry.
    pub fn record_recent(&mut self, _entry: RecentEntry) -> Result<(), StoreError> {
        todo!()
    }

    /// Replaces the favorites order.
    pub fn set_favorites_order(&mut self, _order: Vec<ConnectionId>) -> Result<(), StoreError> {
        todo!()
    }

    /// Never offer to save credentials for this host.
    pub fn add_never_save_host(&mut self, _host: &str) -> Result<(), StoreError> {
        todo!()
    }

    /// Sets or clears the certificate pin of a connection.
    pub fn set_cert_pin(
        &mut self,
        _id: ConnectionId,
        _pin: Option<CertPin>,
    ) -> Result<(), StoreError> {
        todo!()
    }

    /// Re-reads files whose mtime or size changed since the last read. Returns true if anything
    /// changed.
    pub fn reload_if_changed(&mut self) -> Result<bool, StoreError> {
        todo!()
    }
}
