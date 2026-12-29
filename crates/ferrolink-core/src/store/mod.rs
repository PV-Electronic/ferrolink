//! Owned by T-011: store files, locking, atomic writes and reload (Contract C2).

mod folders;
mod io;
mod lock;
mod restore;
pub mod state;

use std::fs;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub use self::folders::{DeleteFolderMode, DeletedFolder};
use self::io::FileStamp;
use self::lock::WriteLock;
pub use self::restore::{Restore, Restored};
use crate::model::{
    self, CertPin, Connection, ConnectionId, ConnectionSettings, Folder, FolderId, Profile,
    ProfileId, RecentEntry, ResolvedSettings,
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

/// The folder that holds the program file, or `None` when the program path is unknown.
pub fn executable_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()?
        .parent()
        .map(Path::to_path_buf)
}

/// The folder that holds `config` (and, for development, `logs`): the program folder, except for
/// a macOS app bundle. A bundle is replaced as a whole on update and its signature covers its
/// content, so nothing may be written inside it. There a `config` folder beside the bundle wins
/// (a portable copy), else `~/Library/Application Support/FerroLink` (owner decision 2026-12-17).
pub fn program_home() -> Option<PathBuf> {
    let exe_dir = executable_dir()?;
    if !cfg!(target_os = "macos") {
        return Some(exe_dir);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    home_for(&exe_dir, home.as_deref())
}

/// [`program_home`] for a program in `exe_dir`; `None` for a bundle when there is no home folder.
fn home_for(exe_dir: &Path, user_home: Option<&Path>) -> Option<PathBuf> {
    let Some(bundle) = bundle_of(exe_dir) else {
        return Some(exe_dir.to_path_buf());
    };
    match bundle.parent() {
        Some(beside) if beside.join("config").is_dir() => Some(beside.to_path_buf()),
        _ => user_home.map(|home| home.join("Library/Application Support/FerroLink")),
    }
}

/// The `.app` folder when `exe_dir` is its `Contents/MacOS`.
fn bundle_of(exe_dir: &Path) -> Option<&Path> {
    let contents = exe_dir.parent()?;
    let bundle = contents.parent()?;
    let is_bundle = exe_dir.file_name()? == "MacOS"
        && contents.file_name()? == "Contents"
        && bundle.extension()? == "app";
    is_bundle.then_some(bundle)
}

impl StorePaths {
    /// Paths in `config` beside the program file, so copying the program folder copies the
    /// settings with it. For a macOS app bundle see [`program_home`].
    pub fn beside_executable() -> Result<Self, StoreError> {
        let dir = program_home().ok_or(StoreError::NoConfigDir)?;
        Ok(Self::in_dir(&dir.join("config")))
    }

    /// Paths inside the given directory.
    pub fn in_dir(dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
            connections: dir.join("connections.toml"),
            settings: dir.join("settings.toml"),
            state: dir.join("state.toml"),
            lock: dir.join("ferrolink.lock"),
        }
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
    /// How the user left the session's action panel.
    pub session_panel: PanelState,
    /// Folders expanded in the connection tree (1.0), no duplicates.
    pub expanded_folders: Vec<FolderId>,
}

/// Position and visibility of the session's action panel. Kept in `state.toml`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelState {
    /// True when the user hid the panel.
    pub hidden: bool,
    /// Top centre of the panel: x as a fraction (0 to 1) of the window width, y in points.
    pub pos: Option<(f32, f32)>,
}

/// Errors of the store.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// File system failure.
    #[error("io error at {path}: {source}")]
    Io {
        /// File or directory that failed.
        path: PathBuf,
        /// Underlying error.
        source: std::io::Error,
    },
    /// A file could not be parsed.
    #[error("parse error in {path}: {message}")]
    Parse {
        /// File that failed to parse.
        path: PathBuf,
        /// What went wrong.
        message: String,
    },
    /// The file was written by a newer version.
    #[error("unsupported schema version {0}")]
    Schema(u32),
    /// No config directory could be determined.
    #[error("no config directory for this user")]
    NoConfigDir,
    /// Unknown connection id.
    #[error("connection not found: {0}")]
    NotFound(ConnectionId),
    /// A value breaks a rule; the message is a sentence for the user.
    #[error("{0}")]
    Invalid(String),
    /// Unknown folder id.
    #[error("folder not found: {0}")]
    FolderNotFound(FolderId),
    /// Unknown credential (profile) id.
    #[error("credential not found: {0}")]
    ProfileNotFound(ProfileId),
}

/// How many folders and connections name one credential directly.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProfileUsage {
    /// Folders whose default credential it is.
    pub folders: usize,
    /// Connections assigned to it.
    pub connections: usize,
}

/// A store file: its content type and the checks applied when it is read or written.
trait Document: Serialize + DeserializeOwned + Default + Clone {
    /// Checks content just read from disk.
    fn check(&mut self) -> Result<(), StoreError> {
        Ok(())
    }

    /// Brings content into the form that is written to disk.
    fn prepare_write(&mut self) {}
}

impl Document for ConnectionsFile {
    /// A missing or zero schema version is version 1; a newer one is refused.
    fn check(&mut self) -> Result<(), StoreError> {
        match self.schema_version {
            0 => self.schema_version = 1,
            1 => {}
            newer => return Err(StoreError::Schema(newer)),
        }
        Ok(())
    }

    fn prepare_write(&mut self) {
        self.schema_version = 1;
    }
}

impl Document for AppSettings {}

impl Document for StateFile {}

/// One store file as held in memory, with the stamp of the bytes it was read from.
struct Doc<T> {
    path: PathBuf,
    value: T,
    stamp: FileStamp,
}

impl<T: Document> Doc<T> {
    /// Reads the file; a missing file gives the default content.
    fn load(path: PathBuf) -> Result<Self, StoreError> {
        let (mut value, stamp) = io::read_toml::<T>(&path)?;
        value.check()?;
        Ok(Self { path, value, stamp })
    }

    /// Re-reads the file. Returns the new content if its bytes differ from the stored stamp.
    fn reloaded(&self) -> Result<Option<Self>, StoreError> {
        let bytes = io::read_bytes(&self.path)?;
        let stamp = FileStamp::of(&bytes);
        if stamp == self.stamp {
            return Ok(None);
        }
        let mut value: T = io::parse_toml(&self.path, &bytes)?;
        value.check()?;
        Ok(Some(Self {
            path: self.path.clone(),
            value,
            stamp,
        }))
    }
}

/// Read-modify-write of one store file: lock, re-read from disk, apply `f`, write atomically,
/// then update memory. In read-only mode `f` only changes memory.
///
/// `f` runs under the lock and must not do anything slow. If `f` fails nothing is written.
fn mutate<T: Document, R>(
    doc: &mut Doc<T>,
    lock_path: &Path,
    read_only: bool,
    f: impl FnOnce(&mut T) -> Result<R, StoreError>,
) -> Result<R, StoreError> {
    if read_only {
        // Work on a copy: memory changes only when the whole change is valid.
        let mut copy = doc.value.clone();
        let result = f(&mut copy)?;
        doc.value = copy;
        return Ok(result);
    }
    let _lock = WriteLock::acquire(lock_path)?;
    let (mut value, _) = io::read_toml::<T>(&doc.path)?;
    value.check()?;
    let result = f(&mut value)?;
    value.prepare_write();
    doc.stamp = io::write_toml_atomic(&doc.path, &value)?;
    doc.value = value;
    Ok(result)
}

/// Creates the file with its default content if it does not exist yet.
fn create_if_missing<T: Document>(path: &Path) -> Result<(), StoreError> {
    if path.exists() {
        return Ok(());
    }
    let mut value = T::default();
    value.prepare_write();
    io::write_toml_atomic(path, &value)?;
    Ok(())
}

/// Removes the profile and every reference to it in one file.
fn remove_profile(file: &mut ConnectionsFile, id: ProfileId) -> Result<(), StoreError> {
    let pos = file
        .profiles
        .iter()
        .position(|p| p.id == id)
        .ok_or(StoreError::ProfileNotFound(id))?;
    file.profiles.remove(pos);
    for conn in file
        .connections
        .iter_mut()
        .filter(|c| c.profile == Some(id))
    {
        conn.profile = None;
    }
    for folder in file.folders.iter_mut().filter(|f| f.profile == Some(id)) {
        folder.profile = None;
    }
    Ok(())
}

/// Replaces the first item for which `same` holds, or appends `item`.
fn put<T>(items: &mut Vec<T>, item: T, same: impl Fn(&T) -> bool) {
    match items.iter().position(same) {
        Some(pos) => items[pos] = item,
        None => items.push(item),
    }
}

/// Lowercase, trimmed form used for matching.
fn normalize(text: &str) -> String {
    text.trim().to_lowercase()
}

/// Rank of a connection for a normalized query: 0 exact, 1 prefix, 2 substring, 3 a tag
/// contains the query (tags rank last, so they never beat a name or host).
fn match_rank(conn: &Connection, query: &str) -> Option<u8> {
    let name = conn.name.to_lowercase();
    let host = conn.host.to_lowercase();
    let fields = [name.as_str(), host.as_str()];
    if fields.contains(&query) {
        Some(0)
    } else if fields.iter().any(|f| f.starts_with(query)) {
        Some(1)
    } else if fields.iter().any(|f| f.contains(query)) {
        Some(2)
    } else if conn.tags.iter().any(|t| t.to_lowercase().contains(query)) {
        Some(3)
    } else {
        None
    }
}

/// The preset with the given overrides on top. Uses the resolution order of
/// `model::resolve` with a connection that has no folder or profile.
fn defaults_from(overrides: ConnectionSettings) -> ResolvedSettings {
    let mut blank = Connection::new("");
    blank.settings = overrides;
    model::resolve(&blank, &[], &[], &ResolvedSettings::microsoft_rdp_direct())
}

/// Handle to the on-disk connection list, settings and state.
pub struct Store {
    paths: StorePaths,
    read_only: bool,
    connections: Doc<ConnectionsFile>,
    settings: Doc<AppSettings>,
    state: Doc<StateFile>,
}

impl Store {
    /// Opens the store, creating the directory and files if missing.
    pub fn open(paths: StorePaths) -> Result<Self, StoreError> {
        fs::create_dir_all(&paths.dir).map_err(|e| io::io_err(&paths.dir, e))?;
        let all_present =
            paths.connections.exists() && paths.settings.exists() && paths.state.exists();
        if !all_present {
            let _lock = WriteLock::acquire(&paths.lock)?;
            create_if_missing::<ConnectionsFile>(&paths.connections)?;
            create_if_missing::<AppSettings>(&paths.settings)?;
            create_if_missing::<StateFile>(&paths.state)?;
        }
        Self::load(paths, false)
    }

    /// Opens the store for `/public` mode: writes become no-ops.
    pub fn open_read_only(paths: StorePaths) -> Result<Self, StoreError> {
        Self::load(paths, true)
    }

    /// Whether the store was opened for `/public` mode, where writes only change memory.
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// Reads the three files. Missing files count as their defaults.
    fn load(paths: StorePaths, read_only: bool) -> Result<Self, StoreError> {
        let connections = Doc::load(paths.connections.clone())?;
        let settings = Doc::load(paths.settings.clone())?;
        let state = Doc::load(paths.state.clone())?;
        Ok(Self {
            paths,
            read_only,
            connections,
            settings,
            state,
        })
    }

    /// Locations of the files.
    pub fn paths(&self) -> &StorePaths {
        &self.paths
    }

    /// All saved connections.
    pub fn connections(&self) -> &[Connection] {
        &self.connections.value.connections
    }

    /// All profiles.
    pub fn profiles(&self) -> &[Profile] {
        &self.connections.value.profiles
    }

    /// All folders.
    pub fn folders(&self) -> &[Folder] {
        &self.connections.value.folders
    }

    /// Connection by id.
    pub fn get(&self, id: ConnectionId) -> Option<&Connection> {
        self.connections().iter().find(|c| c.id == id)
    }

    /// Case-insensitive match on name or host, best first.
    ///
    /// Exact matches come first, then prefixes, then substrings, then tag substrings; ties are
    /// ordered by name (case-insensitive), then by id. A query `tag:x` returns the connections
    /// with a tag that starts with `x` (every tagged connection for `tag:` alone), by name.
    pub fn find(&self, query: &str) -> Vec<&Connection> {
        let query = normalize(query);
        if let Some(prefix) = query.strip_prefix("tag:") {
            return self.tagged_connections(prefix.trim());
        }
        let mut hits: Vec<(u8, &Connection)> = self
            .connections()
            .iter()
            .filter_map(|c| match_rank(c, &query).map(|rank| (rank, c)))
            .collect();
        hits.sort_by(|(ra, a), (rb, b)| {
            ra.cmp(rb)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                .then_with(|| a.id.cmp(&b.id))
        });
        hits.into_iter().map(|(_, c)| c).collect()
    }

    /// Exact match on name or host, case-insensitive. The first match in file order wins.
    pub fn find_exact(&self, name_or_host: &str) -> Option<&Connection> {
        let query = normalize(name_or_host);
        if query.is_empty() {
            return None;
        }
        self.connections()
            .iter()
            .find(|c| c.name.to_lowercase() == query || c.host.to_lowercase() == query)
    }

    /// The overrides of the file, `None` when none were ever saved.
    pub fn default_overrides(&self) -> Option<ConnectionSettings> {
        self.connections.value.defaults.clone()
    }

    /// Preset plus the overrides from the file.
    pub fn defaults(&self) -> ResolvedSettings {
        let overrides = self.connections.value.defaults.clone().unwrap_or_default();
        defaults_from(overrides)
    }

    /// Effective settings of a connection.
    /// The TCP port a connection talks to: the VNC port for a VNC connection (its own port or
    /// 5900), else the resolved RDP port.
    pub fn server_port(&self, conn: &Connection) -> u16 {
        match conn.protocol {
            model::Protocol::Vnc => conn.vnc_port(),
            model::Protocol::Rdp => self.resolve(conn).port,
        }
    }

    /// Resolved settings of a connection (see `model::resolve`).
    pub fn resolve(&self, conn: &Connection) -> ResolvedSettings {
        model::resolve(
            conn,
            &self.connections.value.folders,
            &self.connections.value.profiles,
            &self.defaults(),
        )
    }

    /// Application settings.
    pub fn settings(&self) -> &AppSettings {
        &self.settings.value
    }

    /// Recents, favorites order and never-save hosts.
    pub fn state(&self) -> &StateFile {
        &self.state.value
    }

    // Every mutating call: lock → re-read file from disk → apply → write temp → fsync → rename →
    // unlock, then refresh the in-memory copy. Safe across processes.

    fn mutate_connections<R>(
        &mut self,
        f: impl FnOnce(&mut ConnectionsFile) -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        mutate(&mut self.connections, &self.paths.lock, self.read_only, f)
    }

    fn mutate_settings<R>(
        &mut self,
        f: impl FnOnce(&mut AppSettings) -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        mutate(&mut self.settings, &self.paths.lock, self.read_only, f)
    }

    fn mutate_state<R>(
        &mut self,
        f: impl FnOnce(&mut StateFile) -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        mutate(&mut self.state, &self.paths.lock, self.read_only, f)
    }

    /// Inserts or replaces a connection.
    pub fn upsert_connection(&mut self, conn: Connection) -> Result<(), StoreError> {
        let id = conn.id;
        self.mutate_connections(|file| {
            put(&mut file.connections, conn, |c| c.id == id);
            Ok(())
        })
    }

    /// Removes a connection and returns it.
    pub fn delete_connection(&mut self, id: ConnectionId) -> Result<Connection, StoreError> {
        self.mutate_connections(|file| {
            let pos = file
                .connections
                .iter()
                .position(|c| c.id == id)
                .ok_or(StoreError::NotFound(id))?;
            Ok(file.connections.remove(pos))
        })
    }

    /// Replaces the default overrides.
    pub fn set_default_overrides(
        &mut self,
        overrides: ConnectionSettings,
    ) -> Result<(), StoreError> {
        self.mutate_connections(|file| {
            file.defaults = Some(overrides);
            Ok(())
        })
    }

    /// Inserts or replaces a profile.
    pub fn upsert_profile(&mut self, profile: Profile) -> Result<(), StoreError> {
        let id = profile.id;
        self.mutate_connections(|file| {
            put(&mut file.profiles, profile, |p| p.id == id);
            Ok(())
        })
    }

    /// Removes a profile (credential) and unassigns it from every connection and folder, in one
    /// write. The keychain entry is not touched; the caller deletes the secret.
    pub fn delete_profile(&mut self, id: ProfileId) -> Result<(), StoreError> {
        self.mutate_connections(|file| remove_profile(file, id))
    }

    /// Adds `profiles`, assigns them to connections and folders, and removes the own user name
    /// and domain of those, all in one write. Ids that no longer exist are skipped.
    pub fn assign_credentials(
        &mut self,
        profiles: Vec<Profile>,
        connections: Vec<(ConnectionId, ProfileId)>,
        folders: Vec<(FolderId, ProfileId)>,
    ) -> Result<(), StoreError> {
        self.mutate_connections(|file| {
            for profile in profiles {
                let id = profile.id;
                put(&mut file.profiles, profile, |p| p.id == id);
            }
            for (id, profile) in connections {
                if let Some(c) = file.connections.iter_mut().find(|c| c.id == id) {
                    c.profile = Some(profile);
                    c.settings.username = None;
                    c.settings.domain = None;
                }
            }
            for (id, profile) in folders {
                if let Some(f) = file.folders.iter_mut().find(|f| f.id == id) {
                    f.profile = Some(profile);
                    f.settings.username = None;
                    f.settings.domain = None;
                }
            }
            Ok(())
        })
    }

    /// How many folders and connections name the profile directly.
    pub fn profile_usage(&self, id: ProfileId) -> ProfileUsage {
        ProfileUsage {
            folders: self
                .folders()
                .iter()
                .filter(|f| f.profile == Some(id))
                .count(),
            connections: self
                .connections()
                .iter()
                .filter(|c| c.profile == Some(id))
                .count(),
        }
    }

    /// The credential a connection logs in with when it has no saved password of its own:
    /// its own credential, else the nearest folder's default (see `model::login_profile`).
    pub fn login_for(&self, conn: &Connection) -> Option<ProfileId> {
        model::login_profile(conn, self.folders(), self.profiles())
    }

    /// Replaces the application settings.
    pub fn set_app_settings(&mut self, s: AppSettings) -> Result<(), StoreError> {
        self.mutate_settings(|current| {
            *current = s;
            Ok(())
        })
    }

    /// Adds a recent entry.
    pub fn record_recent(&mut self, entry: RecentEntry) -> Result<(), StoreError> {
        self.mutate_state(|st| {
            state::push_recent(st, entry);
            Ok(())
        })
    }

    /// Removes one recent entry (matched by connection id, host and port).
    pub fn remove_recent(
        &mut self,
        connection_id: Option<ConnectionId>,
        host: &str,
        port: u16,
    ) -> Result<(), StoreError> {
        self.mutate_state(|st| {
            state::remove_recent(st, connection_id, host, port);
            Ok(())
        })
    }

    /// Empties the recent list.
    pub fn clear_recents(&mut self) -> Result<(), StoreError> {
        self.mutate_state(|st| {
            st.recents.clear();
            Ok(())
        })
    }

    /// Replaces the favorites order.
    pub fn set_favorites_order(&mut self, order: Vec<ConnectionId>) -> Result<(), StoreError> {
        self.mutate_state(|st| {
            st.favorites_order = order;
            Ok(())
        })
    }

    /// Never offer to save credentials for this host.
    pub fn add_never_save_host(&mut self, host: &str) -> Result<(), StoreError> {
        self.mutate_state(|st| {
            state::add_never_save(st, host);
            Ok(())
        })
    }

    /// Remembers how the session's action panel was left.
    pub fn set_session_panel(&mut self, panel: PanelState) -> Result<(), StoreError> {
        self.mutate_state(|st| {
            st.session_panel = panel;
            Ok(())
        })
    }

    /// Sets or clears the certificate pin of a connection.
    pub fn set_cert_pin(
        &mut self,
        id: ConnectionId,
        pin: Option<CertPin>,
    ) -> Result<(), StoreError> {
        self.mutate_connections(|file| {
            let conn = file
                .connections
                .iter_mut()
                .find(|c| c.id == id)
                .ok_or(StoreError::NotFound(id))?;
            conn.cert_pin = pin;
            Ok(())
        })
    }

    /// Re-reads files whose mtime or size changed since the last read. Returns true if anything
    /// changed.
    ///
    /// Every file is read and checked before any of them is replaced, so an error leaves the
    /// in-memory copy unchanged.
    pub fn reload_if_changed(&mut self) -> Result<bool, StoreError> {
        let connections = self.connections.reloaded()?;
        let settings = self.settings.reloaded()?;
        let state = self.state.reloaded()?;
        let changed = connections.is_some() || settings.is_some() || state.is_some();
        if let Some(doc) = connections {
            self.connections = doc;
        }
        if let Some(doc) = settings {
            self.settings = doc;
        }
        if let Some(doc) = state {
            self.state = doc;
        }
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use chrono::{TimeZone, Utc};
    use uuid::Uuid;

    use super::*;
    use crate::model::{ConnectResult, DisplayMode};

    /// Paths of a store in a not yet created subdirectory of `dir`.
    fn paths_in(dir: &Path) -> StorePaths {
        StorePaths::in_dir(&dir.join("store"))
    }

    fn conn(name: &str, host: &str) -> Connection {
        let mut c = Connection::new(host);
        c.name = name.to_owned();
        c
    }

    fn recent(id: ConnectionId) -> RecentEntry {
        RecentEntry {
            connection_id: Some(id),
            host: "alpha.example".to_owned(),
            port: 3389,
            at: Utc
                .with_ymd_and_hms(2026, 1, 2, 3, 4, 5)
                .single()
                .expect("valid date"),
            result: ConnectResult::Connected,
        }
    }

    #[test]
    fn open_creates_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = paths_in(dir.path());
        let store = Store::open(paths.clone()).expect("open");

        assert!(paths.connections.is_file());
        assert!(paths.settings.is_file());
        assert!(paths.state.is_file());
        assert!(store.connections().is_empty());
        assert_eq!(store.settings(), &AppSettings::default());
        let written = fs::read_to_string(&paths.connections).expect("read connections");
        assert!(written.contains("schema_version = 1"), "{written}");
    }

    #[test]
    fn read_only_does_not_create_dir() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = paths_in(dir.path());
        let store = Store::open_read_only(paths.clone()).expect("open read only");

        assert!(!paths.dir.exists());
        assert!(store.connections().is_empty());
        assert_eq!(store.defaults(), ResolvedSettings::microsoft_rdp_direct());
    }

    #[test]
    fn upsert_then_reopen_persists() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = paths_in(dir.path());
        let mut store = Store::open(paths.clone()).expect("open");

        let mut c = conn("Alpha", "alpha.example");
        c.favorite = true;
        c.settings.port = Some(3390);
        c.settings.display = Some(DisplayMode::Fixed {
            width: 1280,
            height: 720,
        });
        let id = c.id;
        store.upsert_connection(c.clone()).expect("upsert");
        store
            .set_default_overrides(ConnectionSettings {
                username: Some("admin".to_owned()),
                ..ConnectionSettings::default()
            })
            .expect("defaults");
        store.record_recent(recent(id)).expect("recent");
        store
            .set_app_settings(AppSettings {
                theme: crate::store::Theme::Dark,
                ..AppSettings::default()
            })
            .expect("settings");
        store
            .add_never_save_host("Alpha.Example")
            .expect("never save");
        drop(store);

        let again = Store::open(paths).expect("reopen");
        assert_eq!(again.get(id), Some(&c));
        assert_eq!(again.defaults().username.as_deref(), Some("admin"));
        assert_eq!(again.defaults().port, 3389);
        assert_eq!(again.resolve(&c).port, 3390);
        assert_eq!(again.state().recents.len(), 1);
        assert_eq!(again.state().recents[0].connection_id, Some(id));
        assert_eq!(
            again.state().never_save_hosts,
            vec!["alpha.example".to_owned()]
        );
        assert_eq!(again.settings().theme, crate::store::Theme::Dark);
    }

    #[test]
    fn session_panel_survives_reopen() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = paths_in(dir.path());
        let mut store = Store::open(paths.clone()).expect("open");
        let id = Uuid::new_v4();
        store.record_recent(recent(id)).expect("recent");
        store
            .add_never_save_host("Alpha.Example")
            .expect("never save");
        let panel = PanelState {
            hidden: true,
            pos: Some((0.25, 40.5)),
        };
        store.set_session_panel(panel).expect("panel");
        drop(store);

        let again = Store::open(paths).expect("reopen");
        assert_eq!(again.state().session_panel, panel);
        assert_eq!(again.state().recents.len(), 1);
        assert_eq!(
            again.state().never_save_hosts,
            vec!["alpha.example".to_owned()]
        );
    }

    #[test]
    fn old_state_file_without_a_panel_loads() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = paths_in(dir.path());
        fs::create_dir_all(&paths.dir).expect("dir");
        fs::write(
            &paths.state,
            "never_save_hosts = [\"alpha.example\"]\n\n[[recents]]\nhost = \"alpha.example\"\nport = 3389\nat = \"2026-01-02T03:04:05Z\"\nresult = \"connected\"\n",
        )
        .expect("write");
        let store = Store::open(paths).expect("open old file");
        assert_eq!(store.state().session_panel, PanelState::default());
        assert!(!store.state().session_panel.hidden);
        assert_eq!(store.state().recents.len(), 1);
        assert_eq!(
            store.state().never_save_hosts,
            vec!["alpha.example".to_owned()]
        );
    }

    #[test]
    fn keyboard_layout_survives_reopen() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = paths_in(dir.path());
        let mut store = Store::open(paths.clone()).expect("open");
        let mut c = conn("Alpha", "alpha.example");
        c.settings.keyboard_layout = Some(0x0807);
        let id = c.id;
        store.upsert_connection(c).expect("upsert");
        store
            .set_default_overrides(ConnectionSettings {
                keyboard_layout: Some(0x040C),
                ..ConnectionSettings::default()
            })
            .expect("defaults");
        drop(store);

        let again = Store::open(paths).expect("reopen");
        assert_eq!(
            again.get(id).and_then(|c| c.settings.keyboard_layout),
            Some(0x0807)
        );
        assert_eq!(again.defaults().keyboard_layout, Some(0x040C));
    }

    #[test]
    fn delete_returns_removed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = Store::open(paths_in(dir.path())).expect("open");
        let c = conn("Beta", "beta.example");
        let id = c.id;
        store.upsert_connection(c.clone()).expect("upsert");

        let removed = store.delete_connection(id).expect("delete");
        assert_eq!(removed, c);
        assert!(store.get(id).is_none());
        assert!(store.connections().is_empty());
    }

    #[test]
    fn delete_missing_is_not_found() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = Store::open(paths_in(dir.path())).expect("open");
        let missing = Uuid::from_u128(7);

        let err = store
            .delete_connection(missing)
            .expect_err("nothing to delete");
        assert!(matches!(err, StoreError::NotFound(id) if id == missing));
    }

    #[test]
    fn reload_detects_external_change() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = paths_in(dir.path());
        let mut first = Store::open(paths.clone()).expect("open first");
        let mut second = Store::open(paths).expect("open second");

        let c = conn("Gamma", "gamma.example");
        let id = c.id;
        second
            .upsert_connection(c)
            .expect("upsert in second handle");
        assert!(first.get(id).is_none());

        assert!(first.reload_if_changed().expect("reload"));
        assert!(first.get(id).is_some());
        assert!(!first.reload_if_changed().expect("second reload"));
    }

    #[test]
    fn read_only_never_writes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = paths_in(dir.path());
        let mut writable = Store::open(paths.clone()).expect("open");
        let kept = conn("Kept", "kept.example");
        let kept_id = kept.id;
        writable.upsert_connection(kept).expect("seed");

        let files = [&paths.connections, &paths.settings, &paths.state];
        let before: Vec<(Vec<u8>, std::time::SystemTime)> = files
            .iter()
            .map(|p| {
                (
                    fs::read(p).expect("read"),
                    fs::metadata(p).expect("meta").modified().expect("mtime"),
                )
            })
            .collect();

        let mut read_only = Store::open_read_only(paths.clone()).expect("open read only");
        let added = conn("Delta", "delta.example");
        let added_id = added.id;
        read_only
            .upsert_connection(added)
            .expect("upsert is a no-op");
        read_only
            .delete_connection(kept_id)
            .expect("delete is a no-op");
        read_only
            .set_app_settings(AppSettings {
                theme: crate::store::Theme::Light,
                ..AppSettings::default()
            })
            .expect("settings no-op");
        read_only
            .record_recent(recent(added_id))
            .expect("recent no-op");
        read_only
            .add_never_save_host("delta.example")
            .expect("never save no-op");

        // Memory follows the calls, the disk does not.
        assert!(read_only.get(added_id).is_some());
        assert!(read_only.get(kept_id).is_none());
        assert_eq!(read_only.settings().theme, crate::store::Theme::Light);

        for (path, (bytes, mtime)) in files.iter().zip(before) {
            assert_eq!(fs::read(path).expect("read"), bytes, "{}", path.display());
            let now = fs::metadata(path).expect("meta").modified().expect("mtime");
            assert_eq!(now, mtime, "{}", path.display());
        }
        let reopened = Store::open(paths).expect("reopen");
        assert!(reopened.get(kept_id).is_some());
        assert!(reopened.get(added_id).is_none());
    }

    #[test]
    fn rejects_future_schema() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = paths_in(dir.path());
        fs::create_dir_all(&paths.dir).expect("create dir");
        fs::write(&paths.connections, "schema_version = 2\n").expect("write");

        assert!(matches!(
            Store::open(paths.clone()),
            Err(StoreError::Schema(2))
        ));
        assert!(matches!(
            Store::open_read_only(paths.clone()),
            Err(StoreError::Schema(2))
        ));

        // Version 1 and a missing version are accepted.
        fs::write(&paths.connections, "schema_version = 1\n").expect("write");
        assert!(Store::open(paths.clone()).is_ok());
        fs::write(&paths.connections, "# no version\n").expect("write");
        assert!(Store::open(paths).is_ok());
    }

    #[test]
    fn find_ranks_exact_then_prefix() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = Store::open(paths_in(dir.path())).expect("open");
        store
            .upsert_connection(conn("zz-alpha", "10.0.0.1"))
            .expect("a");
        store
            .upsert_connection(conn("alphabet", "b.example"))
            .expect("b");
        store
            .upsert_connection(conn("Alpha", "a.example"))
            .expect("c");
        store.upsert_connection(conn("other", "alpha")).expect("d");

        let names: Vec<&str> = store
            .find("ALPHA")
            .iter()
            .map(|c| c.name.as_str())
            .collect();
        assert_eq!(names, ["Alpha", "other", "alphabet", "zz-alpha"]);

        let exact = store.find_exact("alpha").map(|c| c.name.as_str());
        assert_eq!(exact, Some("Alpha"));
        assert!(store.find_exact("alph").is_none());
        assert!(store.find_exact("  ").is_none());
    }

    #[test]
    fn defaults_are_preset_plus_overrides() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = Store::open(paths_in(dir.path())).expect("open");
        assert_eq!(store.defaults(), ResolvedSettings::microsoft_rdp_direct());

        store
            .set_default_overrides(ConnectionSettings {
                port: Some(3390),
                ..ConnectionSettings::default()
            })
            .expect("defaults");
        let defaults = store.defaults();
        assert_eq!(defaults.port, 3390);
        assert_eq!(
            defaults.ssh_port,
            ResolvedSettings::microsoft_rdp_direct().ssh_port
        );
    }

    #[test]
    fn vnc_port_ignores_folder_and_default_ports() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store =
            crate::store::Store::open(crate::store::StorePaths::in_dir(dir.path())).expect("store");
        let folder = crate::model::Folder {
            id: uuid::Uuid::new_v4(),
            name: "Servers".to_owned(),
            parent: None,
            settings: crate::model::ConnectionSettings {
                port: Some(3390),
                ..Default::default()
            },
            profile: None,
        };
        let folder_id = folder.id;
        store.upsert_folder(folder).expect("folder");
        let mut vnc = conn("mac", "mac.example");
        vnc.protocol = crate::model::Protocol::Vnc;
        vnc.folder = Some(folder_id);
        assert_eq!(store.server_port(&vnc), 5900);
        vnc.settings.port = Some(5901);
        assert_eq!(store.server_port(&vnc), 5901);
        let mut rdp = conn("rdp", "rdp.example");
        rdp.folder = Some(folder_id);
        assert_eq!(
            store.server_port(&rdp),
            3390,
            "RDP still follows the folder"
        );
    }
}

#[cfg(test)]
mod profile_tests {
    use std::fs;
    use std::path::Path;

    use uuid::Uuid;

    use super::*;

    fn paths_in(dir: &Path) -> StorePaths {
        StorePaths::in_dir(&dir.join("store"))
    }

    fn profile(name: &str) -> Profile {
        Profile {
            id: Uuid::new_v4(),
            name: name.to_owned(),
            settings: ConnectionSettings::default(),
            notes: String::new(),
        }
    }

    fn folder(name: &str, parent: Option<FolderId>, profile: Option<ProfileId>) -> Folder {
        Folder {
            id: Uuid::new_v4(),
            name: name.to_owned(),
            parent,
            settings: ConnectionSettings::default(),
            profile,
        }
    }

    #[test]
    fn delete_profile_unassigns_everywhere_and_survives_reload() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = paths_in(dir.path());
        let mut store = Store::open(paths.clone()).expect("open");
        let doomed = profile("Doomed");
        let kept = profile("Kept");
        let f = folder("Servers", None, Some(doomed.id));
        let mut c = Connection::new("alpha.example");
        c.profile = Some(doomed.id);
        c.folder = Some(f.id);
        let mut other = Connection::new("beta.example");
        other.profile = Some(kept.id);
        store.upsert_profile(doomed.clone()).expect("p1");
        store.upsert_profile(kept.clone()).expect("p2");
        store.upsert_folder(f.clone()).expect("folder");
        store.upsert_connection(c.clone()).expect("c");
        store.upsert_connection(other.clone()).expect("c2");

        store.delete_profile(doomed.id).expect("delete");
        assert!(store.profiles().iter().all(|p| p.id != doomed.id));
        assert_eq!(store.get(c.id).and_then(|c| c.profile), None);
        assert_eq!(store.folder(f.id).and_then(|f| f.profile), None);
        assert_eq!(store.get(other.id).and_then(|c| c.profile), Some(kept.id));
        drop(store);

        let again = Store::open(paths).expect("reopen");
        assert!(again.profiles().iter().all(|p| p.id != doomed.id));
        assert_eq!(again.get(c.id).and_then(|c| c.profile), None);
        assert_eq!(again.folder(f.id).and_then(|f| f.profile), None);
        assert_eq!(again.profiles().len(), 1);
    }

    #[test]
    fn delete_profile_missing_is_not_found() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = Store::open(paths_in(dir.path())).expect("open");
        let missing = Uuid::from_u128(9);
        assert!(matches!(
            store.delete_profile(missing),
            Err(StoreError::ProfileNotFound(id)) if id == missing
        ));
    }

    #[test]
    fn profile_usage_counts_direct_references() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = Store::open(paths_in(dir.path())).expect("open");
        let p = profile("Admins");
        store.upsert_profile(p.clone()).expect("profile");
        assert_eq!(store.profile_usage(p.id), ProfileUsage::default());
        let f = folder("Servers", None, Some(p.id));
        store.upsert_folder(f.clone()).expect("folder");
        for host in ["a.example", "b.example"] {
            let mut c = Connection::new(host);
            c.profile = Some(p.id);
            store.upsert_connection(c).expect("conn");
        }
        let usage = store.profile_usage(p.id);
        assert_eq!(
            usage,
            ProfileUsage {
                folders: 1,
                connections: 2
            }
        );
    }

    #[test]
    fn login_for_skips_dangling_ids_and_follows_folders() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = Store::open(paths_in(dir.path())).expect("open");
        let p = profile("Team");
        store.upsert_profile(p.clone()).expect("profile");
        let f = folder("Servers", None, Some(p.id));
        store.upsert_folder(f.clone()).expect("folder");
        let mut c = Connection::new("gamma.example");
        c.folder = Some(f.id);
        c.profile = Some(Uuid::from_u128(77));
        assert_eq!(store.login_for(&c), Some(p.id));
        c.settings.username = Some("someone".to_owned());
        assert_eq!(store.login_for(&c), None);
    }

    #[test]
    fn connections_toml_without_notes_loads() {
        let dir = tempfile::tempdir().expect("tempdir");
        let paths = paths_in(dir.path());
        fs::create_dir_all(&paths.dir).expect("dir");
        fs::write(
            &paths.connections,
            "schema_version = 1\n\n[[profiles]]\nid = \"00000000-0000-0000-0000-000000000005\"\nname = \"Old\"\n\n[profiles.settings]\nusername = \"old-user\"\n",
        )
        .expect("write");
        let store = Store::open(paths).expect("open old file");
        assert_eq!(store.profiles().len(), 1);
        assert_eq!(store.profiles()[0].notes, "");
        assert_eq!(
            store.profiles()[0].settings.username.as_deref(),
            Some("old-user")
        );
    }
}

#[cfg(test)]
mod home_tests {
    use super::*;

    #[test]
    fn a_plain_program_keeps_its_files_beside_it() {
        let dir = Path::new("/opt/ferrolink");
        assert_eq!(home_for(dir, None).as_deref(), Some(dir));
    }

    #[test]
    fn an_app_bundle_never_writes_inside_itself() {
        let folder = tempfile::tempdir().expect("tempdir");
        let exe_dir = folder.path().join("FerroLink.app/Contents/MacOS");
        let user = Path::new("/Users/someone");
        assert_eq!(
            home_for(&exe_dir, Some(user)),
            Some(user.join("Library/Application Support/FerroLink"))
        );
        std::fs::create_dir(folder.path().join("config")).expect("config");
        assert_eq!(
            home_for(&exe_dir, Some(user)).as_deref(),
            Some(folder.path())
        );
    }
}
