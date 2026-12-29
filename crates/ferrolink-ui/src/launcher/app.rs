//! The launcher's state, its frame loop and the dialogs it opens.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{CentralPanel, Context, ScrollArea, Ui};
use ferrolink_core::model::{ConnectionId, FolderId};
use ferrolink_core::store::{Store, StorePaths, Theme};

use super::action_bar;
use super::actions::{Action, Removed};
use super::credential_jobs::CredentialJobs;
use super::folder_question::{FolderQuestion, QuestionChoice};
use super::lists;
use super::lists::OpenStates;
use super::quick::{self, QuickState};
use super::secrets::SecretJobs;
use super::spawn::SessionProcess;
use super::spawn::{config_override, LaunchTarget};
use super::ssh_terminal;
use super::status_bar::{self, StatusInfo};
use super::tree;
use crate::dialogs::about::AboutPage;
use crate::dialogs::backup::BackupDialog;
use crate::dialogs::connection_form::{ConnectionForm, FormOutcome};
use crate::dialogs::credentials::{credentials_available, CredentialsWindow};
use crate::dialogs::defaults_page::{DefaultsOutcome, DefaultsPage};
use crate::dialogs::discover::{prefilled_form, Choice, DiscoverDialog};
use crate::dialogs::folder_form::{FolderForm, FolderOutcome};
use crate::dialogs::help::HelpPage;
use crate::dialogs::import_wizard::ImportWizard;
use crate::dialogs::move_dialog::{MoveDialog, MoveOutcome};
use crate::os_integration;
use crate::resolve::HostCheck;
use crate::theme;
use crate::widgets::{section_header, ToastAction, ToastId, ToastQueue};
use ferrolink_secrets::{Credentials, SecretStore};

/// How often the connection files are checked for changes made by another process.
const POLL_INTERVAL: Duration = Duration::from_secs(2);

/// State of the launcher window.
pub struct Launcher {
    pub(super) store: Store,
    pub(super) exe: PathBuf,
    /// Passed as `--config` to every session process when the store is not in the default place.
    pub(super) config_dir: Option<PathBuf>,
    pub(super) quick: QuickState,
    /// The saved connection that Ctrl+E, Ctrl+D and Delete act on.
    pub(super) selected: Option<ConnectionId>,
    pub(super) form: Option<ConnectionForm>,
    pub(super) defaults: Option<DefaultsPage>,
    pub(super) about: Option<AboutPage>,
    /// The Search Network dialog, while it is open.
    pub(super) discover: Option<DiscoverDialog>,
    /// The Help page while it is open.
    pub(super) help: Option<HelpPage>,
    /// The Backup and Restore dialog while it is open.
    pub(super) backup: Option<BackupDialog>,
    /// The folder form (new or edit).
    pub(super) folder_form: Option<FolderForm>,
    /// The dialog that moves a connection to another folder.
    pub(super) move_dialog: Option<MoveDialog>,
    /// The question about deleting a folder with contents.
    pub(super) folder_question: Option<FolderQuestion>,
    pub(super) toasts: ToastQueue,
    /// Removed items, keyed by the toast that offers to bring them back.
    pub(super) undo: Vec<(ToastId, Removed)>,
    applied_theme: Theme,
    last_poll: Instant,
    was_focused: bool,
    /// Host name lookups still to report.
    checks: Vec<HostCheck>,
    /// Session processes by server (host, port).
    pub(super) sessions: HashMap<(String, u16), SessionProcess>,
    /// To repaint when a session changes its state.
    pub(super) ctx: Context,
    /// Credentials that worked, kept in memory for this run of the application.
    pub(super) credentials: HashMap<ConnectionId, Credentials>,
    /// Deletes saved passwords on background threads.
    pub(super) secret_jobs: SecretJobs,
    /// The credentials window, while it is open.
    pub(super) credential_window: Option<CredentialsWindow>,
    /// Saves and removes credential passwords on background threads.
    pub(super) credential_jobs: CredentialJobs,
    /// The import wizard, while it is open or still saving passwords.
    pub(super) import: Option<ImportWizard>,
    /// The store the import wizard saves passwords in: the same one as `secret_jobs`.
    pub(super) import_secrets: Arc<dyn SecretStore>,
    /// Purges that wait until the import wizard has saved its passwords.
    pub(super) deferred_purge: Vec<ConnectionId>,
    /// SSH terminals waiting for the saved login read of their connection.
    pub(super) ssh_lookups: Vec<(ConnectionId, ssh_terminal::OwnLoginLookup)>,
}

impl Launcher {
    /// A launcher over `store`; applies the store's theme to `ctx`.
    pub(super) fn new(
        ctx: &Context,
        store: Store,
        exe: PathBuf,
        secrets: Arc<dyn SecretStore>,
    ) -> Self {
        let applied_theme = store.settings().theme;
        theme::apply(ctx, applied_theme);
        let credential_secrets = Arc::clone(&secrets);
        let default_dir = StorePaths::beside_executable().ok().map(|paths| paths.dir);
        let config_dir = config_override(&store.paths().dir, default_dir.as_deref());
        Self {
            store,
            exe,
            config_dir,
            quick: QuickState {
                focus: true,
                ..QuickState::default()
            },
            selected: None,
            form: None,
            defaults: None,
            about: None,
            discover: None,
            help: None,
            backup: None,
            folder_form: None,
            move_dialog: None,
            folder_question: None,
            toasts: ToastQueue::default(),
            undo: Vec::new(),
            applied_theme,
            last_poll: Instant::now(),
            was_focused: false,
            checks: Vec::new(),
            sessions: HashMap::new(),
            ctx: ctx.clone(),
            credentials: HashMap::new(),
            import: None,
            import_secrets: Arc::clone(&secrets),
            deferred_purge: Vec::new(),
            ssh_lookups: Vec::new(),
            credential_window: None,
            credential_jobs: CredentialJobs::new(credential_secrets, ctx.clone()),
            secret_jobs: SecretJobs::new(secrets, ctx.clone()),
        }
    }

    /// Reloads the files every `POLL_INTERVAL` and applies a changed theme.
    fn poll_store(&mut self, ctx: &Context) {
        // Timers of a covered window may be late: look at once when it comes to the front.
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(false));
        let gained_focus = focused && !std::mem::replace(&mut self.was_focused, focused);
        self.was_focused = focused;
        if !gained_focus && self.last_poll.elapsed() < POLL_INTERVAL {
            return;
        }
        self.last_poll = Instant::now();
        if let Err(err) = self.store.reload_if_changed() {
            tracing::warn!(error = %err, "could not reload the connection files");
        }
        let theme = self.store.settings().theme;
        if theme != self.applied_theme {
            theme::apply(ctx, theme);
            self.applied_theme = theme;
        }
    }

    /// The top action bar, the bottom status bar and the content between them.
    pub(super) fn panels(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let credentials = credentials_available(&self.store);
        action_bar::show(ui, credentials, actions);
        status_bar::show(ui, StatusInfo::from_store(&self.store), actions);
        CentralPanel::default().show(ui, |ui| self.body(ui, actions));
    }

    /// The quick connect field, the favorites and the recent connections.
    fn body(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        quick::show(ui, &mut self.quick, &self.store, actions);
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let open = self.open_states();
                lists::favorites_section(ui, &self.store, &open, self.selected, actions);
                section_header(ui, "Recent");
                lists::recents(ui, &self.store, &open, actions);
                tree::header(ui, actions, self.import_saving());
                tree::section(ui, &self.store, &open, self.selected, actions);
            });
    }

    /// The state of every server with a running session.
    fn open_states(&self) -> OpenStates {
        self.sessions
            .iter()
            .filter(|(_, process)| process.is_running())
            .map(|(server, process)| (server.clone(), process.state()))
            .collect()
    }

    /// Draws the open dialogs; only one is open at a time.
    fn dialogs(&mut self, ctx: &Context, actions: &mut Vec<Action>) {
        self.form_dialog(ctx, actions);
        self.folder_dialog(ctx);
        self.move_dialog_show(ctx);
        self.folder_question_show(ctx);
        self.import_show(ctx);
        self.defaults_dialog(ctx);
        self.credentials_dialog(ctx);
        if self.about.as_mut().is_some_and(|page| !page.show(ctx)) {
            self.about = None;
        }
        self.discover_show(ctx);
        if self.help.as_mut().is_some_and(|page| !page.show(ctx)) {
            self.help = None;
        }
        let store = &mut self.store;
        if self
            .backup
            .as_mut()
            .is_some_and(|dialog| !dialog.show(ctx, store))
        {
            self.backup = None;
        }
    }

    /// Draws the Search Network dialog while it is open. Choosing a computer closes it and opens
    /// the New Connection form filled in for that computer.
    fn discover_show(&mut self, ctx: &Context) {
        let Some(dialog) = self.discover.as_mut() else {
            return;
        };
        match dialog.show(ctx) {
            Choice::Open => {}
            Choice::Close => self.discover = None,
            Choice::Add(host) => {
                self.discover = None;
                let defaults = self.store.defaults();
                self.form = Some(prefilled_form(&defaults, &host));
            }
        }
    }

    fn form_dialog(&mut self, ctx: &Context, actions: &mut Vec<Action>) {
        let Some(form) = self.form.as_mut() else {
            return;
        };
        let outcome = form.show_in_store(ctx, &self.store);
        // The keychain work of a save is taken before the form goes.
        let plan = form.take_secret_plan();
        let open = form.open;
        if !open {
            self.form = None;
        }
        match outcome {
            Some(FormOutcome::Save(conn)) => {
                // The user name may have changed.
                self.credentials.remove(&conn.id);
                self.check_host(ctx, &conn.host);
                let folder = conn.folder;
                if self.write(conn) {
                    self.reveal_folder_of(folder);
                    self.apply_own_secret(plan);
                }
            }
            Some(FormOutcome::SaveAndConnect(conn)) => {
                let id = conn.id;
                self.credentials.remove(&id);
                let folder = conn.folder;
                if self.write(conn) {
                    self.reveal_folder_of(folder);
                    self.apply_own_secret(plan);
                    actions.push(Action::Connect {
                        target: LaunchTarget::Saved(id),
                        admin: false,
                    });
                }
            }
            Some(FormOutcome::Cancel) | None => {}
        }
    }

    /// Draws the folder form while it is open.
    fn folder_dialog(&mut self, ctx: &Context) {
        let Some(form) = self.folder_form.as_mut() else {
            return;
        };
        // Saved or cancelled: either way the dialog closes. The tree is rebuilt from the store
        // on every frame, so a saved folder shows at once.
        let outcome = form.show(ctx, &mut self.store);
        if !form.open {
            self.folder_form = None;
        }
        // A saved folder shows: its parent and the folders above it open.
        if let Some(FolderOutcome::Saved(id)) = outcome {
            if let Some(parent) = self.store.folder(id).and_then(|f| f.parent) {
                self.reveal_folder(parent);
            }
        }
    }

    /// Opens the folder of a saved connection, so that the connection shows.
    fn reveal_folder_of(&mut self, folder: Option<FolderId>) {
        if let Some(folder) = folder {
            self.reveal_folder(folder);
        }
    }

    /// Draws the move dialog and moves the connection when the user chooses a folder.
    fn move_dialog_show(&mut self, ctx: &Context) {
        let Some(dialog) = self.move_dialog.as_mut() else {
            return;
        };
        let outcome = dialog.show(ctx, &self.store);
        if !dialog.open {
            self.move_dialog = None;
        }
        if let Some(MoveOutcome::Move { connection, folder }) = outcome {
            self.move_to(connection, folder);
        }
    }

    /// Draws the question about a folder with contents while it is open. A folder that has
    /// gone from the store closes the question.
    pub(super) fn folder_question_show(&mut self, ctx: &Context) {
        let Some(question) = self.folder_question.as_mut() else {
            return;
        };
        let folder = question.folder;
        let choice = if self.store.folder(folder).is_some() {
            // Another process may have added or removed contents: count again on every frame.
            let (connections, subfolders) = tree::contents(&self.store, folder);
            question.set_counts(connections, subfolders);
            question.show(ctx)
        } else {
            question.open = false;
            Some(QuestionChoice::Cancel)
        };
        if !question.open {
            self.folder_question = None;
        }
        if let Some(choice) = choice {
            self.answer_folder_question(folder, choice);
        }
    }

    /// Draws the credentials window while it is open; it closes when the user closes it.
    fn credentials_dialog(&mut self, ctx: &Context) {
        let Some(window) = self.credential_window.as_mut() else {
            return;
        };
        let open = window.show(
            ctx,
            &mut self.store,
            &mut self.credential_jobs,
            &mut self.toasts,
        );
        if !open {
            self.credential_window = None;
        }
    }

    /// Looks the name up in the background; `poll_checks` reports one that does not exist.
    pub(super) fn check_host(&mut self, ctx: &Context, host: &str) {
        self.checks.push(HostCheck::start(host, ctx));
    }

    fn poll_checks(&mut self) {
        let toasts = &mut self.toasts;
        self.checks.retain_mut(|check| match check.found() {
            Some(true) => false,
            Some(false) => {
                toasts.push(HostCheck::warning(&check.host), None);
                false
            }
            None => true,
        });
    }

    fn defaults_dialog(&mut self, ctx: &Context) {
        let Some(page) = self.defaults.as_mut() else {
            return;
        };
        let outcome = page.show(ctx);
        let open = page.open;
        if !open {
            self.defaults = None;
        }
        if let Some(DefaultsOutcome::Save(settings)) = outcome {
            if let Err(err) = self.store.set_default_overrides(settings) {
                tracing::warn!(error = %err, "could not save the defaults");
                self.toasts.push(format!("Could not save: {err}"), None);
            }
        }
    }
}

impl eframe::App for Launcher {
    fn logic(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.poll_store(ctx);
        self.poll_checks();
        self.sweep_undo();
        self.report_secret_jobs();
        self.report_credential_jobs();
        self.poll_ssh_lookups();
        for process in self.sessions.values() {
            if let Some((id, creds)) = process.take_credentials() {
                self.credentials.insert(id, creds);
            }
        }
        // Files the OS handed over (macOS "open documents") arrive while the loop runs.
        let files = os_integration::take_opened_files();
        self.open_files(files);
        let (new_connection, settings, about, credentials) = crate::platform::take_menu_requests();
        if new_connection {
            self.apply(ctx, Action::New);
        }
        if settings {
            self.apply(ctx, Action::Settings);
        }
        if about {
            self.apply(ctx, Action::About);
        }
        if credentials {
            self.apply(ctx, Action::Credentials);
        }
        for action in self.shortcuts(ctx) {
            self.apply(ctx, action);
        }
        ctx.request_repaint_after(POLL_INTERVAL);
    }

    fn on_exit(&mut self) {
        self.shut_down();
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let mut actions = Vec::new();
        self.panels(ui, &mut actions);
        self.dialogs(&ctx, &mut actions);
        if let Some(ToastAction::Undo(toast)) = self.toasts.show(&ctx) {
            self.undo_delete(toast);
        }
        for action in actions {
            self.apply(&ctx, action);
        }
    }
}
