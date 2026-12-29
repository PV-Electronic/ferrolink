//! What the launcher does in response to user input: connect, edit, delete, undo and so on.
//!
//! Widgets only collect `Action` values while they draw; `Launcher::apply` runs them after the
//! drawing, so that no widget borrows the launcher while it changes.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use egui::Context;
use ferrolink_core::model::{
    Connection, ConnectionId, ConnectionSettings, FolderId, ResolvedSettings,
};
use ferrolink_core::store::{DeleteFolderMode, DeletedFolder, Store};
use uuid::Uuid;

use super::app::Launcher;
use super::folder_question::{FolderQuestion, QuestionChoice};
use super::spawn::{file_args, spawn_args, spawn_process, LaunchTarget, DEFAULT_PORT};
use super::ssh_terminal;
use crate::dialogs::about::AboutPage;
use crate::dialogs::backup::BackupDialog;
use crate::dialogs::connection_form::{parse_host, store_overrides, ConnectionForm};
use crate::dialogs::credentials::{credentials_available, CredentialsWindow};
use crate::dialogs::defaults_page::DefaultsPage;
use crate::dialogs::discover::DiscoverDialog;
use crate::dialogs::folder_form::FolderForm;
use crate::dialogs::help::{HelpPage, SSH_SETUP_SCRIPT};
use crate::dialogs::move_dialog::MoveDialog;
use crate::handoff;
use crate::widgets::ToastId;

/// Most removed items kept for Undo.
const UNDO_LIMIT: usize = 10;

/// One user request from the launcher.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Start a session for a saved connection or an unsaved host.
    Connect { target: LaunchTarget, admin: bool },
    /// Start a session for text typed in quick connect (checked as a host first).
    ConnectText {
        text: String,
        admin: bool,
        /// Save the host with Standard RDP Security switched on, then connect to that.
        legacy: bool,
    },
    /// Make this saved connection the selection (used by Ctrl+E, Ctrl+D and Delete).
    Select(ConnectionId),
    /// Open the connection form for this saved connection.
    Edit(ConnectionId),
    /// Save a copy of this connection under a new id.
    Duplicate(ConnectionId),
    /// Open `ssh` to this saved connection in the platform's terminal.
    OpenSsh(ConnectionId),
    /// Copy the host name to the clipboard.
    CopyHost(String),
    /// Remove the connection; an Undo toast brings it back.
    Delete(ConnectionId),
    /// Delete the saved password of this connection; its other secrets stay.
    ForgetPassword(ConnectionId),
    /// Flip the favorite flag.
    ToggleFavorite(ConnectionId),
    /// Save a host from the recent list as a favorite connection.
    FavoriteHost { host: String, port: u16 },
    /// Open the connection form, filled in with a host that is not saved yet.
    EditHost { host: String, port: u16 },
    /// Remove one entry from the recent list.
    RemoveRecent {
        connection_id: Option<ConnectionId>,
        host: String,
        port: u16,
    },
    /// Empty the recent list.
    ClearRecents,
    /// Open the connection form for a new connection at the top level.
    New,
    /// Open the connection form for a new connection inside this folder.
    NewIn(FolderId),
    /// Open the folder form for a new folder under `parent` (the top level for `None`).
    NewFolder { parent: Option<FolderId> },
    /// Open the import wizard.
    Import,
    /// Open the folder form for this folder.
    EditFolder(FolderId),
    /// Delete the folder: at once when it is empty, otherwise after a question.
    DeleteFolder(FolderId),
    /// Expand or collapse the folder in the tree.
    ToggleFolder(FolderId),
    /// Open the dialog that moves this connection to another folder.
    MoveTo(ConnectionId),
    /// Show the About page.
    About,
    /// Open the defaults page.
    Settings,
    /// Open the credentials window.
    Credentials,
    /// Open the Help page.
    Help,
    /// Open the Backup and Restore dialog.
    Backup,
    /// Open the Search Network dialog. Nothing is searched until its Search button is pressed.
    SearchNetwork,
    /// Copy the script that sets up an SSH server.
    CopySshScript,
}

impl Action {
    /// Whether the action opens a dialog. Only one dialog is open at a time.
    fn opens_dialog(&self) -> bool {
        matches!(
            self,
            Self::Edit(_)
                | Self::EditHost { .. }
                | Self::New
                | Self::NewIn(_)
                | Self::NewFolder { .. }
                | Self::Import
                | Self::EditFolder(_)
                | Self::DeleteFolder(_)
                | Self::MoveTo(_)
                | Self::About
                | Self::Settings
                | Self::Credentials
                | Self::Help
                | Self::Backup
                | Self::SearchNetwork
        )
    }
}

/// A removed item that Undo can bring back.
#[derive(Debug, Clone)]
pub enum Removed {
    /// A deleted connection, as it was.
    Connection(Box<Connection>),
    /// A deleted folder with what the delete removed or moved.
    Folder(DeletedFolder),
}

impl Removed {
    /// The connections whose saved passwords go when this item is not restored.
    pub fn connection_ids(&self) -> Vec<ConnectionId> {
        match self {
            Self::Connection(conn) => vec![conn.id],
            Self::Folder(deleted) => deleted.connections.iter().map(|c| c.id).collect(),
        }
    }
}

impl Launcher {
    /// Runs one action.
    pub(super) fn apply(&mut self, ctx: &Context, action: Action) {
        // One dialog at a time: two dialogs share field ids, which egui rejects.
        if self.dialog_open() && action.opens_dialog() {
            return;
        }
        match action {
            Action::Connect { target, admin } => {
                if let LaunchTarget::Saved(id) = target {
                    self.selected = Some(id);
                }
                let host = match &target {
                    LaunchTarget::Saved(id) => self.store.get(*id).map(|c| c.host.clone()),
                    LaunchTarget::Host(input) => Some(input.host.clone()),
                };
                if let Some(host) = host {
                    self.check_host(ctx, &host);
                }
                self.launch(&target, admin);
                self.quick.old_server = false;
            }
            Action::ConnectText {
                text,
                admin,
                legacy,
            } => match parse_host(&text) {
                Ok(host) if legacy => {
                    self.connect_old_server(&host, admin);
                    self.quick.old_server = false;
                }
                Ok(host) => {
                    self.launch(&LaunchTarget::Host(host), admin);
                    self.quick.old_server = false;
                }
                // An invalid host handles nothing, so the Standard RDP Security tick stays.
                Err(message) => {
                    self.toasts.push(message, None);
                }
            },
            Action::Select(id) => self.selected = Some(id),
            Action::Edit(id) => self.open_edit(id),
            Action::Duplicate(id) => self.duplicate(id),
            Action::CopyHost(host) => ctx.copy_text(host),
            Action::OpenSsh(id) => self.open_ssh(id),
            Action::Help => self.help = Some(HelpPage::default()),
            Action::Backup => self.open_backup(),
            Action::SearchNetwork => self.discover = Some(DiscoverDialog::new()),
            Action::CopySshScript => {
                ctx.copy_text(SSH_SETUP_SCRIPT.to_owned());
                self.toasts.push(
                    "Script copied: paste it into an administrator PowerShell on the server",
                    None,
                );
            }
            Action::Delete(id) => self.delete(id),
            Action::ForgetPassword(id) => self.forget_password(id),
            Action::ToggleFavorite(id) => self.toggle_favorite(id),
            Action::About => self.about = Some(AboutPage::default()),
            Action::Import => self.open_import(ctx),
            Action::New => self.form = Some(ConnectionForm::new_in_folder(None)),
            Action::NewIn(folder) => self.form = Some(ConnectionForm::new_in_folder(Some(folder))),
            Action::FavoriteHost { host, port } => {
                let mut conn = Connection::new(&host);
                conn.settings.port = (port != DEFAULT_PORT).then_some(port);
                conn.favorite = true;
                self.write(conn);
            }
            Action::EditHost { host, port } => {
                let defaults = self.store.defaults();
                self.form = Some(ConnectionForm::for_host(
                    &defaults,
                    &host,
                    port,
                    DEFAULT_PORT,
                ));
            }
            Action::RemoveRecent {
                connection_id,
                host,
                port,
            } => {
                if let Err(err) = self.store.remove_recent(connection_id, &host, port) {
                    tracing::warn!(error = %err, "could not remove the recent entry");
                    self.toasts.push(format!("Could not remove: {err}"), None);
                }
            }
            Action::ClearRecents => {
                if let Err(err) = self.store.clear_recents() {
                    tracing::warn!(error = %err, "could not clear the recent list");
                    self.toasts.push(format!("Could not clear: {err}"), None);
                }
            }
            Action::Settings => {
                self.defaults = Some(DefaultsPage::new(default_overrides(&self.store)));
            }
            Action::Credentials => self.open_credentials(),
            Action::NewFolder { parent } => self.folder_form = Some(FolderForm::new(parent)),
            Action::EditFolder(id) => self.open_edit_folder(id),
            Action::DeleteFolder(id) => self.request_folder_delete(id),
            Action::ToggleFolder(id) => self.toggle_folder(id),
            Action::MoveTo(id) => self.move_dialog = MoveDialog::new(&self.store, id),
        }
    }

    /// Saves `host` as a connection with Standard RDP Security switched on and connects to it.
    /// The saved switch is the consent, so no warning follows; nothing is remembered
    /// beyond this one saved connection, which the user can edit or delete like any other.
    fn connect_old_server(
        &mut self,
        host: &crate::dialogs::connection_form::HostInput,
        admin: bool,
    ) {
        let mut conn = Connection::new(&host.host);
        conn.settings.port = host.port;
        conn.settings.legacy_security = Some(true);
        let id = conn.id;
        if self.write(conn) {
            self.selected = Some(id);
            self.launch(&LaunchTarget::Saved(id), admin);
        }
    }

    /// Whether a connection, folder or defaults dialog is open.
    pub(super) fn dialog_open(&self) -> bool {
        self.form.is_some()
            || self.defaults.is_some()
            || self.about.is_some()
            || self.help.is_some()
            || self.backup.is_some()
            || self.folder_form.is_some()
            || self.move_dialog.is_some()
            || self.folder_question.is_some()
            || self.import.as_ref().is_some_and(|wizard| wizard.open)
            || self.credential_window.is_some()
            || self.discover.is_some()
    }

    /// Opens the credentials window, unless the store is read-only (public mode).
    fn open_credentials(&mut self) {
        if credentials_available(&self.store) {
            self.credential_window = Some(CredentialsWindow::new());
        }
    }

    /// Opens Backup and Restore, unless the store is read-only (public mode).
    fn open_backup(&mut self) {
        if credentials_available(&self.store) {
            self.backup = Some(BackupDialog::new(Arc::clone(&self.import_secrets)));
        }
    }

    /// Opens the platform's terminal with `ssh` to the connection. When neither the settings nor
    /// a cached login name the user, the saved login is read on a thread first.
    fn open_ssh(&mut self, id: ConnectionId) {
        let Some(conn) = self.store.get(id) else {
            return;
        };
        let cached = self
            .credentials
            .get(&id)
            .map(ssh_terminal::Login::from_credentials);
        let target = ssh_terminal::target(&self.store, conn, cached.as_ref());
        if target.user.is_some() || cached.is_some() {
            self.open_ssh_target(id, &target);
            return;
        }
        let (secrets, ctx) = self.credential_jobs.handles();
        match ssh_terminal::OwnLoginLookup::start(secrets, ctx, id) {
            Some(lookup) => self.ssh_lookups.push((id, lookup)),
            None => self.open_ssh_target(id, &target),
        }
    }

    /// Starts `ssh` for `target`, showing a toast when no terminal opens.
    fn open_ssh_target(&mut self, id: ConnectionId, target: &ssh_terminal::Target) {
        let Some(conn) = self.store.get(id) else {
            return;
        };
        if let Err(message) = ssh_terminal::open(&conn.name, target) {
            self.toasts.push(message, None);
        }
    }

    /// Opens the SSH terminals that waited for a saved login read.
    pub(super) fn poll_ssh_lookups(&mut self) {
        let waiting = std::mem::take(&mut self.ssh_lookups);
        for (id, lookup) in waiting {
            match lookup.poll() {
                None => self.ssh_lookups.push((id, lookup)),
                Some(login) => {
                    let Some(conn) = self.store.get(id) else {
                        continue;
                    };
                    let target = ssh_terminal::target(&self.store, conn, login.as_ref());
                    self.open_ssh_target(id, &target);
                }
            }
        }
    }

    /// Starts one session process. Failures are shown as a toast.
    ///
    /// One window per server: while a session for the same host and port runs, its window is
    /// brought to the front instead.
    pub(super) fn launch(&mut self, target: &LaunchTarget, admin: bool) {
        let server = self.server_key(target);
        let open = server
            .as_ref()
            .and_then(|key| self.sessions.get(key))
            .filter(|process| process.is_running());
        if let Some(process) = open {
            crate::platform::activate_process(process.pid);
            self.toasts.push("This server is already open", None);
            return;
        }
        let args = spawn_args(target, admin, self.config_dir.as_deref());
        let handed = match target {
            LaunchTarget::Saved(id) => self
                .credentials
                .get(id)
                .map(|creds| handoff::encode(*id, creds)),
            LaunchTarget::Host(_) => None,
        };
        let ctx = self.ctx.clone();
        let handed = handed.as_ref().map(|line| line.as_str());
        match spawn_process(&self.exe, &args, handed, move || ctx.request_repaint()) {
            Ok(process) => {
                if let Some(key) = server {
                    self.sessions.insert(key, process);
                }
            }
            Err(err) => {
                tracing::warn!(error = %err, "could not start the session process");
                self.toasts.push("Could not start the session", None);
            }
        }
    }

    /// Host (lower case) and port of a target: what makes it "the same server". A saved
    /// connection without its own port uses the port its folders and the defaults give.
    fn server_key(&self, target: &LaunchTarget) -> Option<(String, u16)> {
        let (host, port) = match target {
            LaunchTarget::Saved(id) => {
                let conn = self.store.get(*id)?;
                (conn.host.as_str(), self.store.server_port(conn))
            }
            LaunchTarget::Host(input) => (input.host.as_str(), input.port.unwrap_or(DEFAULT_PORT)),
        };
        Some((host.to_lowercase(), port))
    }

    /// Starts one process per .rdp file the OS handed over.
    pub(super) fn open_files(&mut self, files: Vec<PathBuf>) {
        for path in files {
            let args = file_args(&path, self.config_dir.as_deref());
            let ctx = self.ctx.clone();
            if let Err(err) = spawn_process(&self.exe, &args, None, move || ctx.request_repaint()) {
                tracing::warn!(error = %err, "could not start the session process");
                self.toasts.push("Could not open the file", None);
            }
        }
    }

    /// Saves a connection. Returns false (and shows a toast) when the store refuses.
    pub(super) fn write(&mut self, conn: Connection) -> bool {
        match self.store.upsert_connection(conn) {
            Ok(()) => true,
            Err(err) => {
                tracing::warn!(error = %err, "could not save the connection");
                self.toasts.push(format!("Could not save: {err}"), None);
                false
            }
        }
    }

    fn open_edit(&mut self, id: ConnectionId) {
        if let Some(conn) = self.store.get(id) {
            let mut form = ConnectionForm::edit(conn);
            // The keychain is asked in the background; public mode never asks it.
            if !self.store.is_read_only() {
                form.set_saved_check(self.credential_jobs.check_saved_password(id));
            }
            self.form = Some(form);
        }
    }

    fn open_edit_folder(&mut self, id: FolderId) {
        if let Some(folder) = self.store.folder(id) {
            self.folder_form = Some(FolderForm::edit(folder));
        }
    }

    /// Expands or collapses a folder. A folder that has gone is left alone.
    fn toggle_folder(&mut self, id: FolderId) {
        let open = self.store.state().expanded_folders.contains(&id);
        if let Err(err) = self.store.set_folder_expanded(id, !open) {
            tracing::warn!(error = %err, "could not change the folder");
            self.toasts.push(format!("Could not change: {err}"), None);
        }
    }

    /// Deletes an empty folder at once; a folder with contents first asks how to delete it.
    fn request_folder_delete(&mut self, id: FolderId) {
        let Some(folder) = self.store.folder(id).cloned() else {
            return;
        };
        let (connections, folders) = super::tree::contents(&self.store, id);
        if connections + folders == 0 {
            self.delete_folder_now(id, DeleteFolderMode::MoveChildrenToParent);
        } else {
            self.folder_question = Some(FolderQuestion::new(&folder, connections, folders));
        }
    }

    /// Runs the answer of the folder question.
    pub(super) fn answer_folder_question(&mut self, id: FolderId, choice: QuestionChoice) {
        let mode = match choice {
            QuestionChoice::Cancel => return,
            QuestionChoice::KeepContents => DeleteFolderMode::MoveChildrenToParent,
            QuestionChoice::DeleteEverything => DeleteFolderMode::DeleteChildren,
        };
        self.delete_folder_now(id, mode);
    }

    /// Removes a folder and offers Undo. Passwords of removed connections wait for Undo.
    pub(super) fn delete_folder_now(&mut self, id: FolderId, mode: DeleteFolderMode) {
        match self.store.delete_folder(id, mode) {
            Ok(deleted) => {
                for conn in &deleted.connections {
                    self.credentials.remove(&conn.id);
                }
                if self
                    .selected
                    .is_some_and(|sel| deleted.connections.iter().any(|c| c.id == sel))
                {
                    self.selected = None;
                }
                let name = deleted
                    .folders
                    .first()
                    .map(|f| f.name.clone())
                    .unwrap_or_default();
                let toast = self
                    .toasts
                    .push(format!("Deleted folder {name}"), Some("Undo"));
                self.undo.push((toast, Removed::Folder(deleted)));
                self.trim_undo();
            }
            Err(err) => {
                tracing::warn!(error = %err, "could not delete the folder");
                self.toasts.push(format!("Could not delete: {err}"), None);
            }
        }
    }

    fn duplicate(&mut self, id: ConnectionId) {
        let Some(original) = self.store.get(id).cloned() else {
            return;
        };
        let copy = Connection {
            id: Uuid::new_v4(),
            name: format!("{} (copy)", original.name),
            ..original
        };
        self.write(copy);
    }

    fn toggle_favorite(&mut self, id: ConnectionId) {
        if let Some(mut conn) = self.store.get(id).cloned() {
            conn.favorite = !conn.favorite;
            self.write(conn);
        }
    }

    /// Removes a connection and offers Undo.
    pub(super) fn delete(&mut self, id: ConnectionId) {
        match self.store.delete_connection(id) {
            Ok(conn) => {
                self.credentials.remove(&id);
                if self.selected == Some(id) {
                    self.selected = None;
                }
                let name = conn.name.clone();
                let toast = self.toasts.push(format!("Deleted {name}"), Some("Undo"));
                self.undo.push((toast, Removed::Connection(Box::new(conn))));
                self.trim_undo();
            }
            Err(err) => {
                tracing::warn!(error = %err, "could not delete the connection");
                self.toasts.push(format!("Could not delete: {err}"), None);
            }
        }
    }

    /// Drops the oldest Undo entries over the limit; their passwords go now.
    fn trim_undo(&mut self) {
        let mut pushed_out = Vec::new();
        while self.undo.len() > UNDO_LIMIT {
            let (_, oldest) = self.undo.remove(0);
            pushed_out.extend(oldest.connection_ids());
        }
        self.purge_secrets(pushed_out);
    }

    /// Puts back what a delete toast removed. When the store refuses, the item is kept: a new
    /// toast offers Undo again, and its passwords stay until that toast ends.
    pub(super) fn undo_delete(&mut self, toast: ToastId) {
        let Some(pos) = self.undo.iter().position(|(id, _)| *id == toast) else {
            return;
        };
        let (_, removed) = self.undo.remove(pos);
        let result = match &removed {
            Removed::Connection(conn) => self.store.upsert_connection((**conn).clone()),
            Removed::Folder(deleted) => self.store.restore_folder(deleted.clone()),
        };
        if let Err(err) = result {
            tracing::warn!(error = %err, "could not undo the delete");
            let again = self
                .toasts
                .push(format!("Could not restore: {err}"), Some("Undo"));
            self.undo.push((again, removed));
        }
    }

    /// Expands a folder and every folder above it, so that a row changed inside it shows.
    pub(super) fn reveal_folder(&mut self, id: FolderId) {
        let mut seen = HashSet::new();
        let mut current = Some(id);
        while let Some(folder) = current {
            if !seen.insert(folder) {
                break;
            }
            let parent = self.store.folder(folder).and_then(|f| f.parent);
            if let Err(err) = self.store.set_folder_expanded(folder, true) {
                tracing::warn!(error = %err, "could not expand the folder");
                break;
            }
            current = parent;
        }
    }

    /// Moves a connection to a folder (the top level for `None`) and shows it there.
    pub(super) fn move_to(&mut self, connection: ConnectionId, folder: Option<FolderId>) {
        match self.store.move_connection(connection, folder) {
            Ok(()) => {
                if let Some(folder) = folder {
                    self.reveal_folder(folder);
                }
            }
            Err(err) => {
                tracing::warn!(error = %err, "could not move the connection");
                self.toasts.push(format!("Could not move: {err}"), None);
            }
        }
    }
}

/// The overrides on top of the preset, as the defaults page edits them. Values equal to the
/// preset are left out, so the page shows only what the file really sets.
pub fn default_overrides(store: &Store) -> ConnectionSettings {
    let mut settings = ConnectionSettings::default();
    store_overrides(
        &store.defaults(),
        &ResolvedSettings::microsoft_rdp_direct(),
        &mut settings,
    );
    settings
}

#[cfg(test)]
mod tests {
    use super::super::folder_question::QuestionChoice;
    use super::super::secrets::{purge_keys, EXIT_WAIT};
    use super::*;
    use crate::dialogs::import_wizard::ImportWizard;
    use egui::RawInput;
    use ferrolink_core::model::Folder;
    use ferrolink_core::store::StorePaths;
    use ferrolink_secrets::{Credentials, MemoryStore, SecretKey, SecretStore};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    /// A launcher over a temp store, and the memory store it uses (kept for the test to read).
    fn launcher_with_secrets(dir: &std::path::Path, ctx: &Context) -> (Launcher, Arc<MemoryStore>) {
        let store = Store::open(StorePaths::in_dir(dir)).expect("open temp store");
        let memory = Arc::new(MemoryStore::default());
        let secrets: Arc<dyn SecretStore> = memory.clone();
        // The program does not exist: starting a session fails with a toast, which is fine here.
        let launcher = Launcher::new(ctx, store, PathBuf::from("/nonexistent/ferrolink"), secrets);
        (launcher, memory)
    }

    fn launcher(dir: &std::path::Path, ctx: &Context) -> Launcher {
        launcher_with_secrets(dir, ctx).0
    }

    /// Test credentials; never a real password.
    fn test_credentials() -> Credentials {
        let password = secrecy::SecretString::from("test-only".to_owned());
        Credentials::from_input("tester", None, password)
    }

    /// Saves a connection with a connection, gateway and SSH secret, and returns its id.
    fn saved_with_secrets(
        launcher: &mut Launcher,
        memory: &MemoryStore,
        name: &str,
    ) -> ConnectionId {
        let mut conn = Connection::new(&format!("{name}.example"));
        conn.name = name.to_owned();
        let id = conn.id;
        launcher
            .store
            .upsert_connection(conn)
            .expect("save temp connection");
        for key in purge_keys(id) {
            memory
                .set(&key, &test_credentials())
                .expect("store test secret");
        }
        id
    }

    fn has_secret(memory: &MemoryStore, key: &SecretKey) -> bool {
        memory.get(key).expect("read test secret").is_some()
    }

    /// Runs one frame at `time` seconds, so that the toasts age as they would in the window.
    fn frame_at(ctx: &Context, launcher: &mut Launcher, time: f64) {
        let input = RawInput {
            time: Some(time),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            let _ = launcher.toasts.show(ui.ctx());
        });
        output.textures_delta.clear();
    }

    #[test]
    fn delete_purges_secrets_after_undo_expires() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let (mut launcher, memory) = launcher_with_secrets(dir.path(), &ctx);
        let id = saved_with_secrets(&mut launcher, &memory, "srv01");
        frame_at(&ctx, &mut launcher, 0.0);
        launcher.apply(&ctx, Action::Delete(id));
        frame_at(&ctx, &mut launcher, 1.0);
        launcher.sweep_undo();
        launcher.secret_jobs.wait(EXIT_WAIT);
        assert!(
            has_secret(&memory, &SecretKey::Connection(id)),
            "purged while Undo was still open"
        );
        // Six seconds of visible time later the toast is gone.
        frame_at(&ctx, &mut launcher, 7.5);
        launcher.sweep_undo();
        launcher.secret_jobs.wait(EXIT_WAIT);
        for key in purge_keys(id) {
            assert!(
                !has_secret(&memory, &key),
                "{key:?} stayed after Undo ended"
            );
        }
    }

    #[test]
    fn undo_keeps_secrets() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let (mut launcher, memory) = launcher_with_secrets(dir.path(), &ctx);
        let id = saved_with_secrets(&mut launcher, &memory, "srv01");
        frame_at(&ctx, &mut launcher, 0.0);
        launcher.apply(&ctx, Action::Delete(id));
        let toast = launcher.undo[0].0;
        launcher.undo_delete(toast);
        assert!(
            launcher.store.get(id).is_some(),
            "Undo did not restore the connection"
        );
        frame_at(&ctx, &mut launcher, 1.0);
        frame_at(&ctx, &mut launcher, 7.5);
        launcher.sweep_undo();
        launcher.secret_jobs.wait(EXIT_WAIT);
        for key in purge_keys(id) {
            assert!(has_secret(&memory, &key), "{key:?} was lost by Undo");
        }
    }

    #[test]
    fn purge_checks_the_files_before_deleting() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let (mut launcher, memory) = launcher_with_secrets(dir.path(), &ctx);
        let id = saved_with_secrets(&mut launcher, &memory, "srv01");
        frame_at(&ctx, &mut launcher, 0.0);
        launcher.apply(&ctx, Action::Delete(id));
        // Another process saves the connection again. The launcher's copy is now out of date.
        let mut other = Store::open(StorePaths::in_dir(dir.path())).expect("open second store");
        let mut again = Connection::new("srv01.example");
        again.id = id;
        again.name = "srv01 again".to_owned();
        other.upsert_connection(again).expect("save again");
        frame_at(&ctx, &mut launcher, 1.0);
        frame_at(&ctx, &mut launcher, 7.5);
        launcher.sweep_undo();
        launcher.secret_jobs.wait(EXIT_WAIT);
        assert!(
            launcher.store.get(id).is_some(),
            "the reload did not see the new save"
        );
        for key in purge_keys(id) {
            assert!(
                has_secret(&memory, &key),
                "{key:?} was purged for a saved connection"
            );
        }
    }

    #[test]
    fn undo_limit_purges_the_oldest() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let (mut launcher, memory) = launcher_with_secrets(dir.path(), &ctx);
        let ids: Vec<ConnectionId> = (0..=UNDO_LIMIT)
            .map(|n| saved_with_secrets(&mut launcher, &memory, &format!("srv{n:02}")))
            .collect();
        for id in &ids {
            launcher.apply(&ctx, Action::Delete(*id));
        }
        launcher.secret_jobs.wait(EXIT_WAIT);
        for key in purge_keys(ids[0]) {
            assert!(
                !has_secret(&memory, &key),
                "the pushed-out entry kept {key:?}"
            );
        }
        for id in &ids[1..] {
            assert!(
                has_secret(&memory, &SecretKey::Connection(*id)),
                "a newer entry was purged"
            );
        }
    }

    #[test]
    fn exit_purges_pending_secrets() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let (mut launcher, memory) = launcher_with_secrets(dir.path(), &ctx);
        let id = saved_with_secrets(&mut launcher, &memory, "srv01");
        launcher.apply(&ctx, Action::Delete(id));
        launcher.shut_down();
        for key in purge_keys(id) {
            assert!(!has_secret(&memory, &key), "{key:?} stayed after exit");
        }
    }

    #[test]
    fn delete_never_purges_profile_secrets() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let (mut launcher, memory) = launcher_with_secrets(dir.path(), &ctx);
        let profile = Uuid::new_v4();
        memory
            .set(&SecretKey::Profile(profile), &test_credentials())
            .expect("store test secret");
        let id = saved_with_secrets(&mut launcher, &memory, "srv01");
        launcher.apply(&ctx, Action::Delete(id));
        launcher.shut_down();
        assert!(
            has_secret(&memory, &SecretKey::Profile(profile)),
            "a profile secret was purged"
        );
    }

    #[test]
    fn forget_password_removes_only_the_connection_secret() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let (mut launcher, memory) = launcher_with_secrets(dir.path(), &ctx);
        let id = saved_with_secrets(&mut launcher, &memory, "srv01");
        let profile = Uuid::new_v4();
        memory
            .set(&SecretKey::Profile(profile), &test_credentials())
            .expect("store test secret");
        launcher.credentials.insert(id, test_credentials());
        launcher.apply(&ctx, Action::ForgetPassword(id));
        launcher.secret_jobs.wait(EXIT_WAIT);
        assert!(
            !has_secret(&memory, &SecretKey::Connection(id)),
            "the password stayed"
        );
        assert!(
            has_secret(&memory, &SecretKey::Gateway(id)),
            "a gateway secret was removed"
        );
        assert!(
            has_secret(&memory, &SecretKey::Ssh(id)),
            "an SSH secret was removed"
        );
        assert!(
            has_secret(&memory, &SecretKey::Profile(profile)),
            "a profile secret was removed"
        );
        assert!(
            !launcher.credentials.contains_key(&id),
            "the copy in memory stayed"
        );
        assert!(
            launcher.store.get(id).is_some(),
            "the connection itself was removed"
        );
    }

    /// A launcher whose session program is a shell script that runs until it is stopped.
    #[cfg(unix)]
    fn launcher_with_fake_session(dir: &std::path::Path, ctx: &Context) -> Launcher {
        let store = Store::open(StorePaths::in_dir(dir)).expect("open temp store");
        let program = dir.join("fake-session.sh");
        std::fs::write(&program, "#!/bin/sh\nexec sleep 60\n").expect("write the script");
        std::fs::set_permissions(
            &program,
            std::os::unix::fs::PermissionsExt::from_mode(0o755),
        )
        .expect("make it executable");
        let secrets: Arc<dyn SecretStore> = Arc::new(MemoryStore::default());
        Launcher::new(ctx, store, program, secrets)
    }

    /// Stops the session processes a test started, and only those.
    #[cfg(unix)]
    fn stop_sessions(launcher: &Launcher) {
        for process in launcher.sessions.values() {
            let _ = std::process::Command::new("kill")
                .arg(process.pid.to_string())
                .status();
        }
    }

    #[test]
    fn insecure_tick_clears_after_connect() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        // The program does not exist, so no session starts; the tick is used up all the same.
        let mut launcher = launcher(dir.path(), &ctx);
        launcher.quick.old_server = true;
        launcher.apply(
            &ctx,
            Action::ConnectText {
                text: "old-srv.example".to_owned(),
                admin: false,
                legacy: true,
            },
        );
        let saved = launcher.store.connections();
        assert_eq!(
            saved[0].settings.legacy_security,
            Some(true),
            "the tick was not applied"
        );
        assert!(
            !launcher.quick.old_server,
            "the tick stayed for the next server"
        );
    }

    #[test]
    fn insecure_tick_clears_after_saved_connect() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let mut launcher = launcher(dir.path(), &ctx);
        let conn = Connection::new("saved.example");
        let id = conn.id;
        launcher
            .store
            .upsert_connection(conn)
            .expect("save temp connection");
        launcher.quick.old_server = true;
        launcher.apply(
            &ctx,
            Action::Connect {
                target: LaunchTarget::Saved(id),
                admin: false,
            },
        );
        assert!(
            !launcher.quick.old_server,
            "the tick stayed after a saved connect"
        );
    }

    #[cfg(unix)]
    #[test]
    fn insecure_tick_clears_when_the_server_is_already_open() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let mut launcher = launcher_with_fake_session(dir.path(), &ctx);
        let host = |text: &str| Action::ConnectText {
            text: text.to_owned(),
            admin: false,
            legacy: false,
        };
        launcher.apply(&ctx, host("open-srv.example"));
        assert_eq!(
            launcher.sessions.len(),
            1,
            "the first connect did not start"
        );
        launcher.quick.old_server = true;
        launcher.apply(&ctx, host("open-srv.example"));
        assert!(
            !launcher.quick.old_server,
            "the tick stayed after an already open server"
        );
        stop_sessions(&launcher);
    }

    #[test]
    fn insecure_tick_kept_on_invalid_host() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let mut launcher = launcher(dir.path(), &ctx);
        launcher.quick.old_server = true;
        launcher.apply(
            &ctx,
            Action::ConnectText {
                text: "not a host".to_owned(),
                admin: false,
                legacy: true,
            },
        );
        assert!(
            launcher.quick.old_server,
            "an invalid host cleared the tick"
        );
        assert!(
            launcher.store.connections().is_empty(),
            "an invalid host was saved"
        );
    }

    #[test]
    fn old_server_option_saves_a_connection_with_the_switch_on() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let mut launcher = launcher(dir.path(), &ctx);
        launcher.apply(
            &ctx,
            Action::ConnectText {
                text: "old-srv.example:3390".to_owned(),
                admin: false,
                legacy: true,
            },
        );
        let saved = launcher.store.connections();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].host, "old-srv.example");
        assert_eq!(saved[0].settings.port, Some(3390));
        assert_eq!(saved[0].settings.legacy_security, Some(true));
    }

    #[test]
    fn a_second_dialog_does_not_open_over_the_first() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let mut launcher = launcher(dir.path(), &ctx);
        launcher.apply(&ctx, Action::New);
        assert!(launcher.form.is_some());
        launcher.apply(&ctx, Action::Settings);
        assert!(launcher.defaults.is_none(), "the defaults page must wait");
        launcher.form = None;
        launcher.apply(&ctx, Action::Settings);
        assert!(launcher.defaults.is_some());
        launcher.apply(&ctx, Action::New);
        assert!(launcher.form.is_none(), "the form must wait");
    }

    #[test]
    fn recent_entries_can_be_removed_one_by_one_or_all() {
        use ferrolink_core::model::{ConnectResult, RecentEntry};
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let mut launcher = launcher(dir.path(), &ctx);
        for host in ["a.example", "b.example"] {
            launcher
                .store
                .record_recent(RecentEntry {
                    connection_id: None,
                    host: host.to_owned(),
                    port: 3389,
                    at: chrono::Utc::now(),
                    result: ConnectResult::Connected,
                })
                .expect("record");
        }
        launcher.apply(
            &ctx,
            Action::RemoveRecent {
                connection_id: None,
                host: "a.example".to_owned(),
                port: 3389,
            },
        );
        assert_eq!(launcher.store.state().recents.len(), 1);
        assert_eq!(launcher.store.state().recents[0].host, "b.example");
        launcher.apply(&ctx, Action::ClearRecents);
        assert!(launcher.store.state().recents.is_empty());
    }

    #[test]
    fn a_recent_host_can_be_made_a_favorite_or_edited() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let mut launcher = launcher(dir.path(), &ctx);
        launcher.apply(
            &ctx,
            Action::FavoriteHost {
                host: "srv.example".to_owned(),
                port: 3389,
            },
        );
        let saved = launcher.store.connections();
        assert_eq!(saved.len(), 1);
        assert!(saved[0].favorite);
        assert_eq!(saved[0].settings.port, None);
        launcher.apply(
            &ctx,
            Action::EditHost {
                host: "other.example".to_owned(),
                port: 3390,
            },
        );
        assert!(launcher.form.is_some());
    }

    #[cfg(unix)]
    #[test]
    fn a_server_gets_only_one_session_process() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        // A script that ignores its arguments and runs until it is stopped. (GNU `yes` exits at
        // once on an option it does not know, which made the test fail on Linux.)
        let mut launcher = launcher_with_fake_session(dir.path(), &ctx);
        let target = |host: &str| {
            LaunchTarget::Host(crate::dialogs::connection_form::HostInput {
                host: host.to_owned(),
                port: None,
            })
        };
        launcher.launch(&target("srv.example"), false);
        let first = launcher.sessions[&("srv.example".to_owned(), 3389)].pid;
        launcher.launch(&target("SRV.example"), false);
        assert_eq!(launcher.sessions.len(), 1);
        assert_eq!(
            launcher.sessions[&("srv.example".to_owned(), 3389)].pid,
            first
        );
        // Only the process this test started is stopped.
        let stopped = std::process::Command::new("kill")
            .arg(first.to_string())
            .status()
            .expect("stop the test process");
        assert!(stopped.success());
    }

    #[test]
    fn plain_quick_connect_saves_nothing() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let mut launcher = launcher(dir.path(), &ctx);
        launcher.apply(
            &ctx,
            Action::ConnectText {
                text: "srv.example".to_owned(),
                admin: false,
                legacy: false,
            },
        );
        assert!(launcher.store.connections().is_empty());
    }

    /// A folder with no contents, saved in the launcher's store.
    fn empty_folder(launcher: &mut Launcher, name: &str) -> FolderId {
        let folder = Folder {
            id: Uuid::new_v4(),
            name: name.to_owned(),
            parent: None,
            settings: ConnectionSettings::default(),
            profile: None,
        };
        let id = folder.id;
        launcher
            .store
            .upsert_folder(folder)
            .expect("save temp folder");
        id
    }

    /// A folder with one connection in it, which has saved secrets. Returns both ids.
    fn folder_with_secret_contents(
        launcher: &mut Launcher,
        memory: &MemoryStore,
    ) -> (FolderId, ConnectionId) {
        let folder = empty_folder(launcher, "Ops");
        let id = saved_with_secrets(launcher, memory, "srv01");
        launcher
            .store
            .move_connection(id, Some(folder))
            .expect("move the connection");
        (folder, id)
    }

    #[test]
    fn delete_empty_folder_has_undo() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let (mut launcher, _memory) = launcher_with_secrets(dir.path(), &ctx);
        let folder = empty_folder(&mut launcher, "Empty");
        frame_at(&ctx, &mut launcher, 0.0);
        launcher.apply(&ctx, Action::DeleteFolder(folder));
        assert!(
            launcher.folder_question.is_none(),
            "an empty folder asked first"
        );
        assert!(launcher.store.folder(folder).is_none(), "the folder stayed");
        assert_eq!(launcher.undo.len(), 1, "no Undo entry");
        let toast = launcher.undo[0].0;
        launcher.undo_delete(toast);
        assert!(
            launcher.store.folder(folder).is_some(),
            "Undo did not restore the folder"
        );
    }

    #[test]
    fn delete_folder_keep_contents_and_undo() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let (mut launcher, memory) = launcher_with_secrets(dir.path(), &ctx);
        let (folder, id) = folder_with_secret_contents(&mut launcher, &memory);
        frame_at(&ctx, &mut launcher, 0.0);
        launcher.apply(&ctx, Action::DeleteFolder(folder));
        assert!(
            launcher.folder_question.is_some(),
            "a folder with contents did not ask"
        );
        launcher.answer_folder_question(folder, QuestionChoice::KeepContents);
        assert!(launcher.store.folder(folder).is_none());
        assert_eq!(launcher.store.get(id).map(|c| c.folder), Some(None));
        let toast = launcher.undo[0].0;
        launcher.undo_delete(toast);
        assert!(
            launcher.store.folder(folder).is_some(),
            "Undo did not restore the folder"
        );
        assert_eq!(launcher.store.get(id).map(|c| c.folder), Some(Some(folder)));
    }

    #[test]
    fn delete_folder_with_contents_purges_passwords_after_undo_only() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let (mut launcher, memory) = launcher_with_secrets(dir.path(), &ctx);
        let (folder, id) = folder_with_secret_contents(&mut launcher, &memory);
        frame_at(&ctx, &mut launcher, 0.0);
        launcher.answer_folder_question(folder, QuestionChoice::DeleteEverything);
        assert!(launcher.store.get(id).is_none(), "the connection stayed");
        launcher.secret_jobs.wait(EXIT_WAIT);
        assert!(
            has_secret(&memory, &SecretKey::Connection(id)),
            "purged while Undo was still open"
        );
        frame_at(&ctx, &mut launcher, 1.0);
        frame_at(&ctx, &mut launcher, 7.5);
        launcher.sweep_undo();
        launcher.secret_jobs.wait(EXIT_WAIT);
        for key in purge_keys(id) {
            assert!(
                !has_secret(&memory, &key),
                "{key:?} stayed after Undo ended"
            );
        }
    }

    #[test]
    fn undo_restores_folder_and_keeps_passwords() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let (mut launcher, memory) = launcher_with_secrets(dir.path(), &ctx);
        let (folder, id) = folder_with_secret_contents(&mut launcher, &memory);
        frame_at(&ctx, &mut launcher, 0.0);
        launcher.answer_folder_question(folder, QuestionChoice::DeleteEverything);
        let toast = launcher.undo[0].0;
        launcher.undo_delete(toast);
        assert!(
            launcher.store.folder(folder).is_some(),
            "the folder was not restored"
        );
        assert_eq!(launcher.store.get(id).map(|c| c.folder), Some(Some(folder)));
        frame_at(&ctx, &mut launcher, 1.0);
        frame_at(&ctx, &mut launcher, 7.5);
        launcher.sweep_undo();
        launcher.secret_jobs.wait(EXIT_WAIT);
        for key in purge_keys(id) {
            assert!(has_secret(&memory, &key), "{key:?} was lost by Undo");
        }
    }

    #[cfg(unix)]
    #[test]
    fn inherited_port_finds_the_open_session() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let mut launcher = launcher_with_fake_session(dir.path(), &ctx);
        let folder = Folder {
            id: Uuid::new_v4(),
            name: "Lab".to_owned(),
            parent: None,
            settings: ConnectionSettings {
                port: Some(3390),
                ..ConnectionSettings::default()
            },
            profile: None,
        };
        let folder_id = folder.id;
        launcher
            .store
            .upsert_folder(folder)
            .expect("save temp folder");
        let mut conn = Connection::new("inherit.example");
        conn.folder = Some(folder_id);
        let id = conn.id;
        launcher
            .store
            .upsert_connection(conn)
            .expect("save temp connection");
        launcher.apply(
            &ctx,
            Action::Connect {
                target: LaunchTarget::Saved(id),
                admin: false,
            },
        );
        assert!(
            launcher
                .sessions
                .contains_key(&("inherit.example".to_owned(), 3390)),
            "the session is not keyed by the folder's port"
        );
        // The same server typed with its port is the open session, not a second one.
        launcher.launch(
            &LaunchTarget::Host(crate::dialogs::connection_form::HostInput {
                host: "inherit.example".to_owned(),
                port: Some(3390),
            }),
            false,
        );
        assert_eq!(launcher.sessions.len(), 1, "a second session started");
        stop_sessions(&launcher);
    }

    #[test]
    fn a_folder_dialog_waits_for_the_open_one() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let mut launcher = launcher(dir.path(), &ctx);
        launcher.apply(&ctx, Action::NewFolder { parent: None });
        assert!(launcher.folder_form.is_some());
        launcher.apply(&ctx, Action::New);
        assert!(launcher.form.is_none(), "the connection form must wait");
        launcher.apply(&ctx, Action::MoveTo(ConnectionId::from_u128(3)));
        assert!(launcher.move_dialog.is_none(), "the move dialog must wait");
    }

    /// Makes the config folder read-only (or writable again): the store cannot write into it.
    #[cfg(unix)]
    fn set_read_only(dir: &std::path::Path, read_only: bool) {
        use std::os::unix::fs::PermissionsExt;
        let mode = if read_only { 0o555 } else { 0o755 };
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode))
            .expect("change the folder mode");
    }

    #[cfg(unix)]
    #[test]
    fn undo_failure_can_be_tried_again() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let (mut launcher, memory) = launcher_with_secrets(dir.path(), &ctx);
        let id = saved_with_secrets(&mut launcher, &memory, "srv01");
        frame_at(&ctx, &mut launcher, 0.0);
        launcher.apply(&ctx, Action::Delete(id));
        assert!(
            launcher.store.get(id).is_none(),
            "the delete did not happen"
        );
        let toast = launcher.undo[0].0;

        // The store cannot write: Undo must keep the item and offer Undo again.
        set_read_only(dir.path(), true);
        launcher.undo_delete(toast);
        set_read_only(dir.path(), false);
        assert!(
            launcher.store.get(id).is_none(),
            "the write should have failed"
        );
        assert_eq!(launcher.undo.len(), 1, "the removed connection was dropped");
        let again = launcher.undo[0].0;
        assert_ne!(again, toast, "the retry needs a toast of its own");
        assert!(
            has_secret(&memory, &SecretKey::Connection(id)),
            "the passwords were purged after a failed Undo"
        );

        launcher.undo_delete(again);
        assert!(
            launcher.store.get(id).is_some(),
            "the retry did not restore it"
        );
        assert!(launcher.undo.is_empty());
    }

    #[test]
    fn move_into_a_collapsed_folder_reveals_it() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let mut launcher = launcher(dir.path(), &ctx);
        let outer = empty_folder(&mut launcher, "Outer");
        let inner = Folder {
            id: Uuid::new_v4(),
            name: "Inner".to_owned(),
            parent: Some(outer),
            settings: ConnectionSettings::default(),
            profile: None,
        };
        let inner_id = inner.id;
        launcher
            .store
            .upsert_folder(inner)
            .expect("save inner folder");
        let conn = Connection::new("srv.example");
        let conn_id = conn.id;
        launcher
            .store
            .upsert_connection(conn)
            .expect("save connection");
        assert!(launcher.store.state().expanded_folders.is_empty());

        launcher.move_to(conn_id, Some(inner_id));
        let expanded = &launcher.store.state().expanded_folders;
        assert!(
            expanded.contains(&inner_id),
            "the target folder stayed closed"
        );
        assert!(expanded.contains(&outer), "the folder above stayed closed");
        assert_eq!(
            launcher.store.get(conn_id).map(|c| c.folder),
            Some(Some(inner_id))
        );
    }

    #[test]
    fn delete_question_counts_follow_the_store() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let mut launcher = launcher(dir.path(), &ctx);
        let folder = empty_folder(&mut launcher, "Ops");
        let first = Connection::new("one.example");
        let first_id = first.id;
        launcher
            .store
            .upsert_connection(first)
            .expect("save connection");
        launcher
            .store
            .move_connection(first_id, Some(folder))
            .expect("move the connection");
        launcher.request_folder_delete(folder);
        let counts = |launcher: &Launcher| launcher.folder_question.as_ref().map(|q| q.counts());
        assert_eq!(counts(&launcher), Some((1, 0)));

        // A connection added while the question is open shows on the next frame.
        let second = Connection::new("two.example");
        let second_id = second.id;
        launcher
            .store
            .upsert_connection(second)
            .expect("save connection");
        launcher
            .store
            .move_connection(second_id, Some(folder))
            .expect("move the connection");
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            launcher.folder_question_show(ui.ctx());
        });
        output.textures_delta.clear();
        assert_eq!(counts(&launcher), Some((2, 0)));
    }

    #[test]
    fn import_button_opens_the_wizard() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let mut launcher = launcher(dir.path(), &ctx);
        launcher.apply(&ctx, Action::Import);
        assert!(launcher.import.is_some(), "Import did not open the wizard");
        assert!(
            launcher.dialog_open(),
            "the wizard does not count as a dialog"
        );
        // One dialog at a time: a second Import does nothing to the open wizard.
        launcher.apply(&ctx, Action::About);
        assert!(
            launcher.about.is_none(),
            "a second dialog opened over the wizard"
        );
    }

    /// One frame of the import wizard with `events`; returns the full output of the frame.
    fn import_frame(
        ctx: &Context,
        launcher: &mut Launcher,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let input = RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(560.0, 480.0),
            )),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| launcher.import_show(ui.ctx()));
        output.textures_delta.clear();
        output
    }

    /// The texts painted in a frame, for checking what the user reads.
    fn painted_text(output: &egui::FullOutput) -> Vec<String> {
        fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for clipped in &output.shapes {
            walk(&clipped.shape, &mut out);
        }
        out
    }

    /// Lays out the wizard's result step, then clicks its Done button.
    fn click_done(ctx: &Context, launcher: &mut Launcher) {
        let mut output = import_frame(ctx, launcher, Vec::new());
        for _ in 0..3 {
            output = import_frame(ctx, launcher, Vec::new());
        }
        let nodes: Vec<_> = output
            .platform_output
            .accesskit_update
            .map(|u| u.nodes)
            .unwrap_or_default();
        let (node, _) = nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Done"))
            .expect("the Done button is in the result step");
        let click = egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
            action: egui::accesskit::Action::Click,
            target_node: *node,
            target_tree: egui::accesskit::TreeId::ROOT,
            data: None,
        });
        import_frame(ctx, launcher, vec![click]);
    }

    #[test]
    fn import_into_a_folder_reveals_it() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut launcher = launcher(dir.path(), &ctx);
        let outer = empty_folder(&mut launcher, "Outer");
        let inner = Folder {
            id: Uuid::new_v4(),
            name: "Inner".to_owned(),
            parent: Some(outer),
            settings: ConnectionSettings::default(),
            profile: None,
        };
        let inner_id = inner.id;
        launcher
            .store
            .upsert_folder(inner)
            .expect("save inner folder");
        let other = empty_folder(&mut launcher, "Other");

        launcher.import = Some(ImportWizard::finished_for_test(&ctx, Some(inner_id)));
        click_done(&ctx, &mut launcher);

        let expanded = &launcher.store.state().expanded_folders;
        assert!(
            expanded.contains(&inner_id),
            "the target folder stayed closed"
        );
        assert!(
            expanded.contains(&outer),
            "the folder above the target stayed closed"
        );
        assert!(
            !expanded.contains(&other),
            "a folder that is not the target opened"
        );
    }

    #[test]
    fn import_to_the_top_level_expands_nothing() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut launcher = launcher(dir.path(), &ctx);
        let _ = empty_folder(&mut launcher, "Existing");
        launcher.import = Some(ImportWizard::finished_for_test(&ctx, None));
        click_done(&ctx, &mut launcher);
        assert!(
            launcher.store.state().expanded_folders.is_empty(),
            "a top-level import opened folders"
        );
    }

    #[test]
    fn late_password_failure_shows_a_toast() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let mut launcher = launcher(dir.path(), &ctx);
        let (mut wizard, gate) = ImportWizard::with_password_job_for_test(&ctx, 2);
        wizard.open = false;
        launcher.import = Some(wizard);
        gate.finish(0, 2);
        import_frame(&ctx, &mut launcher, Vec::new());
        assert!(
            launcher.import.is_none(),
            "the wizard stayed after its job ended"
        );

        let sentence =
            "2 passwords could not be saved. FerroLink will ask for them when you connect.";
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            let _ = launcher.toasts.show(ui.ctx());
        });
        output.textures_delta.clear();
        for _ in 0..2 {
            output = ctx.run_ui(RawInput::default(), |ui| {
                let _ = launcher.toasts.show(ui.ctx());
            });
            output.textures_delta.clear();
        }
        output.textures_delta.clear();
        assert!(
            painted_text(&output).iter().any(|t| t == sentence),
            "the failure is not on screen: {:?}",
            painted_text(&output)
        );
    }

    #[test]
    fn wizard_is_kept_while_saving() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let mut launcher = launcher(dir.path(), &ctx);
        let (mut wizard, gate) = ImportWizard::with_password_job_for_test(&ctx, 1);
        wizard.open = false;
        launcher.import = Some(wizard);
        assert!(
            !launcher.dialog_open(),
            "a closed wizard counts as an open dialog"
        );
        assert!(launcher.import_saving());
        import_frame(&ctx, &mut launcher, Vec::new());
        assert!(
            launcher.import.is_some(),
            "the wizard was dropped while saving"
        );
        gate.finish(1, 0);
        import_frame(&ctx, &mut launcher, Vec::new());
        assert!(
            launcher.import.is_none(),
            "the wizard stayed after its job ended"
        );
    }

    #[test]
    fn exit_waits_for_import_passwords() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let mut launcher = launcher(dir.path(), &ctx);
        let (mut wizard, gate) = ImportWizard::with_password_job_for_test(&ctx, 1);
        wizard.open = false;
        launcher.import = Some(wizard);
        let started = Instant::now();
        let saver = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            gate.finish(1, 0);
        });
        launcher.shut_down();
        saver.join().expect("the saver thread");
        assert!(
            started.elapsed() >= Duration::from_millis(150),
            "exit did not wait for the passwords"
        );
        assert!(
            !launcher.import_saving(),
            "the passwords were not saved before exit"
        );
    }

    #[test]
    fn purge_waits_for_the_import_job() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let (mut launcher, memory) = launcher_with_secrets(dir.path(), &ctx);
        let id = saved_with_secrets(&mut launcher, &memory, "srv01");
        frame_at(&ctx, &mut launcher, 0.0);
        // Deleted right after the import: its password job is still saving.
        let (mut wizard, gate) = ImportWizard::with_password_job_for_test(&ctx, 1);
        wizard.open = false;
        launcher.import = Some(wizard);
        launcher.apply(&ctx, Action::Delete(id));
        launcher.purge_secrets(vec![id]);
        assert!(
            has_secret(&memory, &SecretKey::Connection(id)),
            "the purge ran while the import was saving"
        );
        assert_eq!(launcher.deferred_purge, vec![id], "the purge was not kept");

        gate.finish(1, 0);
        import_frame(&ctx, &mut launcher, Vec::new());
        launcher.secret_jobs.wait(EXIT_WAIT);
        for key in purge_keys(id) {
            assert!(!has_secret(&memory, &key), "{key:?} stayed after the purge");
        }
    }
}
