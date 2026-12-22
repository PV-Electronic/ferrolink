//! What the launcher does in response to user input: connect, edit, delete, undo and so on.
//!
//! Widgets only collect `Action` values while they draw; `Launcher::apply` runs them after the
//! drawing, so that no widget borrows the launcher while it changes.

use std::path::PathBuf;

use egui::Context;
use ferrolink_core::model::{Connection, ConnectionId, ConnectionSettings, ResolvedSettings};
use ferrolink_core::store::Store;
use uuid::Uuid;

use super::app::Launcher;
use super::spawn::{file_args, spawn_args, spawn_process, LaunchTarget, DEFAULT_PORT};
use crate::dialogs::about::AboutPage;
use crate::dialogs::connection_form::{parse_host, store_overrides, ConnectionForm};
use crate::dialogs::defaults_page::DefaultsPage;
use crate::handoff;
use crate::widgets::ToastId;

/// Most removed connections kept for Undo.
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
    /// Open the connection form for a new connection.
    New,
    /// Show the About page.
    About,
    /// Open the defaults page.
    Settings,
}

impl Launcher {
    /// Runs one action.
    pub(super) fn apply(&mut self, ctx: &Context, action: Action) {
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
            Action::Edit(_) if self.dialog_open() => {}
            Action::Edit(id) => self.open_edit(id),
            Action::Duplicate(id) => self.duplicate(id),
            Action::CopyHost(host) => ctx.copy_text(host),
            Action::Delete(id) => self.delete(id),
            Action::ForgetPassword(id) => self.forget_password(id),
            Action::ToggleFavorite(id) => self.toggle_favorite(id),
            // One dialog at a time: two dialogs share field ids, which egui rejects.
            Action::New | Action::Settings | Action::About if self.dialog_open() => {}
            Action::About => self.about = Some(AboutPage::default()),
            Action::New => {
                self.form = Some(ConnectionForm::new_with_defaults(&self.store.defaults()));
            }
            Action::FavoriteHost { host, port } => {
                let mut conn = Connection::new(&host);
                conn.settings.port = (port != DEFAULT_PORT).then_some(port);
                conn.favorite = true;
                self.write(conn);
            }
            Action::EditHost { .. } if self.dialog_open() => {}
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

    /// Whether the connection form or the defaults page is open.
    fn dialog_open(&self) -> bool {
        self.form.is_some() || self.defaults.is_some() || self.about.is_some()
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

    /// Host (lower case) and port of a target: what makes it "the same server".
    fn server_key(&self, target: &LaunchTarget) -> Option<(String, u16)> {
        let (host, port) = match target {
            LaunchTarget::Saved(id) => {
                let conn = self.store.get(*id)?;
                (conn.host.clone(), conn.settings.port)
            }
            LaunchTarget::Host(input) => (input.host.clone(), input.port),
        };
        Some((host.to_lowercase(), port.unwrap_or(DEFAULT_PORT)))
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
            self.form = Some(ConnectionForm::edit(conn));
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
                let toast = self
                    .toasts
                    .push(format!("Deleted {}", conn.name), Some("Undo"));
                self.undo.push((toast, conn));
                if self.undo.len() > UNDO_LIMIT {
                    // Pushed out of Undo: its passwords go now.
                    let (_, oldest) = self.undo.remove(0);
                    self.purge_secrets(oldest.id);
                }
            }
            Err(err) => {
                tracing::warn!(error = %err, "could not delete the connection");
                self.toasts.push(format!("Could not delete: {err}"), None);
            }
        }
    }

    /// Puts back the connection a delete toast removed.
    pub(super) fn undo_delete(&mut self, toast: ToastId) {
        if let Some(pos) = self.undo.iter().position(|(id, _)| *id == toast) {
            let (_, conn) = self.undo.remove(pos);
            self.write(conn);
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
    use super::super::secrets::{purge_keys, EXIT_WAIT};
    use super::*;
    use egui::RawInput;
    use ferrolink_core::store::StorePaths;
    use ferrolink_secrets::{Credentials, MemoryStore, SecretKey, SecretStore};
    use std::path::PathBuf;
    use std::sync::Arc;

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
}
