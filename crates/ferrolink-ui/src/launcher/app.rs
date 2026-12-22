//! The launcher's state, its frame loop and the dialogs it opens.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{CentralPanel, Context, ScrollArea, Ui};
use ferrolink_core::model::{Connection, ConnectionId};
use ferrolink_core::store::{Store, StorePaths, Theme};

use super::actions::Action;
use super::lists;
use super::lists::OpenStates;
use super::quick::{self, QuickState};
use super::secrets::SecretJobs;
use super::spawn::SessionProcess;
use super::spawn::{config_override, LaunchTarget};
use super::status_bar::{self, StatusInfo};
use crate::dialogs::about::AboutPage;
use crate::dialogs::connection_form::{ConnectionForm, FormOutcome};
use crate::dialogs::defaults_page::{DefaultsOutcome, DefaultsPage};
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
    pub(super) toasts: ToastQueue,
    /// Removed connections, keyed by the toast that offers to bring them back.
    pub(super) undo: Vec<(ToastId, Connection)>,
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
            toasts: ToastQueue::default(),
            undo: Vec::new(),
            applied_theme,
            last_poll: Instant::now(),
            was_focused: false,
            checks: Vec::new(),
            sessions: HashMap::new(),
            ctx: ctx.clone(),
            credentials: HashMap::new(),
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

    /// The quick connect field, the favorites and the recent connections.
    fn body(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        quick::show(ui, &mut self.quick, &self.store, actions);
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let open = self.open_states();
                section_header(ui, "Favorites");
                lists::favorites(ui, &self.store, &open, self.selected, actions);
                section_header(ui, "Recent");
                lists::recents(ui, &self.store, &open, actions);
                section_header(ui, "All connections");
                lists::all_connections(ui, &self.store, &open, self.selected, actions);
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

    /// Draws the connection form and the defaults page while they are open.
    fn dialogs(&mut self, ctx: &Context, actions: &mut Vec<Action>) {
        self.form_dialog(ctx, actions);
        self.defaults_dialog(ctx);
        if self.about.as_mut().is_some_and(|page| !page.show(ctx)) {
            self.about = None;
        }
    }

    fn form_dialog(&mut self, ctx: &Context, actions: &mut Vec<Action>) {
        let Some(form) = self.form.as_mut() else {
            return;
        };
        let defaults = self.store.defaults();
        let outcome = form.show(ctx, &defaults);
        let open = form.open;
        if !open {
            self.form = None;
        }
        match outcome {
            Some(FormOutcome::Save(conn)) => {
                // The user name may have changed.
                self.credentials.remove(&conn.id);
                self.check_host(ctx, &conn.host);
                self.write(conn);
            }
            Some(FormOutcome::SaveAndConnect(conn)) => {
                let id = conn.id;
                self.credentials.remove(&id);
                if self.write(conn) {
                    actions.push(Action::Connect {
                        target: LaunchTarget::Saved(id),
                        admin: false,
                    });
                }
            }
            Some(FormOutcome::Cancel) | None => {}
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
        for process in self.sessions.values() {
            if let Some((id, creds)) = process.take_credentials() {
                self.credentials.insert(id, creds);
            }
        }
        // Files the OS handed over (macOS "open documents") arrive while the loop runs.
        let files = os_integration::take_opened_files();
        self.open_files(files);
        let (new_connection, settings, about) = crate::platform::take_menu_requests();
        if new_connection {
            self.apply(ctx, Action::New);
        }
        if settings {
            self.apply(ctx, Action::Settings);
        }
        if about {
            self.apply(ctx, Action::About);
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
        status_bar::show(ui, StatusInfo::from_store(&self.store), &mut actions);
        CentralPanel::default().show(ui, |ui| self.body(ui, &mut actions));
        self.dialogs(&ctx, &mut actions);
        if let Some(ToastAction::Undo(toast)) = self.toasts.show(&ctx) {
            self.undo_delete(toast);
        }
        for action in actions {
            self.apply(&ctx, action);
        }
    }
}
