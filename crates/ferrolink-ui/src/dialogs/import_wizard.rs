//! The import wizard: the dialog "Import connections" with three steps (source, preview, result).
//!
//! Reading a file and saving passwords run on background threads. The store write runs on the
//! UI thread, as every other store write does, but it never writes a password: the wizard takes
//! the credentials out of the plan first, and after the write it saves only the passwords of
//! connections that are new in the store. A password typed for a file lives in a `String` only
//! while it is typed; it is moved into a `SecretString` and the field is zeroized.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use egui::{
    Align, Button, CollapsingHeader, ComboBox, Context, Grid, Id, Key, Label, Layout, Modifiers,
    RichText, ScrollArea, Spinner, TextEdit, TextStyle, Ui,
};
use ferrolink_core::model::{Connection, ConnectionId, Folder, FolderId, ProfileId};
use ferrolink_core::store::Store;
use ferrolink_import::{
    apply_import, plan_import, ImportError, ImportOptions, ImportPlan, ImportSource, ImportSummary,
};
use ferrolink_secrets::{Credentials, SecretKey, SecretStore};
use secrecy::SecretString;
use zeroize::Zeroize;

use super::connection_form::dialog_scroll_height;
use super::folder_form::parent_choices;
use crate::theme::palette;
use crate::theme::{metrics, Platform};
use crate::widgets::{
    clear_undo_history, dialog, dialog_title, follow_focus, forget_field, inline_bar, muted_label,
    primary_button, BarKind,
};

/// Width of the dialog content in points; with the padding it fits a 560 point window.
const DIALOG_WIDTH: f32 = 480.0;
/// Time a reading may take before the spinner shows.
const SPINNER_DELAY: Duration = Duration::from_millis(300);
/// Height of the preview tree in points; longer trees scroll.
const TREE_HEIGHT: f32 = 140.0;
/// Notes are open when there are at most this many.
const NOTES_OPEN_UP_TO: usize = 3;
/// Indent of one level of the preview tree, in points.
const INDENT: f32 = 16.0;
/// Title of the dialog.
const TITLE: &str = "Import connections";
/// Text above the password field of a protected file.
const PROTECTED_TEXT: &str = "This file is protected with a password.";
/// Error text after a wrong password.
const WRONG_PASSWORD_TEXT: &str = "This password does not open the file.";
/// Text when the file holds no connection.
const EMPTY_TEXT: &str = "This file has no Remote Desktop connections.";
/// Muted line under the check box that saves passwords.
const STORED_TEXT: &str = "They are stored in the password store of your computer.";
/// Text next to the spinner while a file is read.
const READ_TEXT: &str = "Reading the file\u{2026}";
/// Error text when the reading thread could not start.
const THREAD_TEXT: &str = "The file could not be read: no thread is available.";
/// Identity of the password field, so that Enter can tell when it has the keyboard.
const PASSWORD_FIELD: &str = "import-wizard-password";
/// Capacity of the typed password, so that typing does not copy it into a larger buffer.
const PASSWORD_CAPACITY: usize = 256;
/// Indent levels drawn in the preview tree; deeper rows keep this indent.
const MAX_INDENT_LEVELS: usize = 8;
/// Share of the row width that the host column takes.
const HOST_SHARE: f32 = 0.4;

/// The identity of the password field.
fn password_id() -> Id {
    Id::unique(PASSWORD_FIELD)
}

/// The kinds of source the wizard reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SourceKind {
    /// An mRemoteNG `confCons.xml`.
    #[default]
    MRemoteNg,
    /// A Remote Desktop Connection Manager `.rdg` file.
    RdcMan,
    /// One or more `.rdp` files.
    RdpFiles,
}

impl SourceKind {
    /// The three kinds, in the order of the choices.
    const ALL: [SourceKind; 3] = [Self::MRemoteNg, Self::RdcMan, Self::RdpFiles];

    /// Text of the choice.
    fn label(self) -> &'static str {
        match self {
            Self::MRemoteNg => "mRemoteNG (confCons.xml)",
            Self::RdcMan => "Remote Desktop Connection Manager (.rdg)",
            Self::RdpFiles => ".rdp files",
        }
    }

    /// One line that says what the choice reads.
    fn explanation(self) -> &'static str {
        match self {
            Self::MRemoteNg => "The connections and folders of an mRemoteNG file.",
            Self::RdcMan => "The servers and groups of a Remote Desktop Connection Manager file.",
            Self::RdpFiles => "One connection for each .rdp file you choose.",
        }
    }

    /// Text of the button that opens the file dialog; it carries the ellipsis.
    fn button(self) -> &'static str {
        if self.many() {
            "Choose files\u{2026}"
        } else {
            "Choose file\u{2026}"
        }
    }

    /// Whether the file dialog accepts several files.
    fn many(self) -> bool {
        self == Self::RdpFiles
    }

    /// Name and extensions of the file filter.
    fn filter(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Self::MRemoteNg => ("mRemoteNG connections", &["xml"]),
            Self::RdcMan => ("Remote Desktop Connection Manager files", &["rdg"]),
            Self::RdpFiles => ("Remote Desktop files", &["rdp"]),
        }
    }
}

/// The file dialog of the operating system. The real one is `SystemChooser`; tests use a fake.
pub trait FileChooser: Send + Sync {
    /// Opens the dialog for `kind` and returns where the chosen paths arrive (empty when the
    /// user cancels). Called on the UI thread.
    fn choose(&self, kind: SourceKind) -> Receiver<Vec<PathBuf>>;
}

/// The file dialog of the operating system, started on the UI thread.
struct SystemChooser {
    /// Asked to repaint when the answer arrives.
    ctx: Context,
}

/// A file answer that can be awaited on another thread.
type Answer = Pin<Box<dyn Future<Output = Vec<PathBuf>> + Send>>;

impl FileChooser for SystemChooser {
    fn choose(&self, kind: SourceKind) -> Receiver<Vec<PathBuf>> {
        let (name, extensions) = kind.filter();
        let dialog = rfd::AsyncFileDialog::new().add_filter(name, extensions);
        // The dialog is created on the UI thread; only the wait for the answer runs elsewhere.
        let answer: Answer = if kind.many() {
            let picked = dialog.pick_files();
            Box::pin(async move {
                picked
                    .await
                    .unwrap_or_default()
                    .iter()
                    .map(|file| file.path().to_path_buf())
                    .collect::<Vec<PathBuf>>()
            })
        } else {
            let picked = dialog.pick_file();
            Box::pin(async move {
                picked
                    .await
                    .map(|file| vec![file.path().to_path_buf()])
                    .unwrap_or_default()
            })
        };
        let (tx, rx) = mpsc::channel();
        let ctx = self.ctx.clone();
        let spawned = thread::Builder::new()
            .name("ferrolink-import-dialog".to_owned())
            .spawn(move || {
                let paths = pollster::block_on(answer);
                // The receiver is gone when the wizard was closed: the answer is then ignored.
                let _ = tx.send(paths);
                ctx.request_repaint();
            });
        if spawned.is_err() {
            tracing::warn!("could not start the thread of the file dialog");
        }
        rx
    }
}

/// Reads a source into a plan. The program uses `plan_import`; tests use a fake.
type Reader = Arc<dyn Fn(&ImportSource) -> Result<ImportPlan, ImportError> + Send + Sync>;

/// What the wizard reports when it closes.
#[derive(Debug)]
pub enum WizardOutcome {
    /// Closed before anything was written.
    Cancel,
    /// The import was written; the summary counts what was written.
    Done(ImportSummary),
}

/// The wizard. Create it with `new`, then call `show` every frame until it returns an outcome.
pub struct ImportWizard {
    /// Whether the dialog is showing.
    pub open: bool,
    ctx: Context,
    secrets: Arc<dyn SecretStore>,
    reader: Reader,
    chooser: Arc<dyn FileChooser>,
    kind: SourceKind,
    files: Vec<PathBuf>,
    /// The password as typed; empty except while the password field holds text.
    password: String,
    /// Whether the password field takes the focus on the next frame.
    focus_password: bool,
    /// Whether the first source choice takes the focus on the next frame.
    focus_source: bool,
    /// Ids of the source choices, as drawn in the last frame.
    radio_ids: Vec<Id>,
    /// The control whose focus was followed by the scroll area last frame.
    followed: Option<Id>,
    stage: Stage,
    /// Error of the source step, shown above the buttons.
    error: Option<String>,
    /// The password job while it runs: how many were asked for, and where its report arrives.
    passwords: Option<(usize, Receiver<PasswordReport>)>,
    /// Folder the finished import went into; `None` for the top level or before any import.
    /// Kept after the dialog closes, so that the launcher can show the folder.
    written_under: Option<FolderId>,
    /// Report of a password job that ended after the dialog closed, until it is taken.
    late_report: Option<PasswordReport>,
}

impl Drop for ImportWizard {
    /// Zeroizes the typed password and forgets the password field's state.
    fn drop(&mut self) {
        self.clear_password();
    }
}

/// Where the wizard is.
enum Stage {
    /// Waiting for the user to choose a file.
    Choose,
    /// The file dialog is open.
    Picking(Receiver<Vec<PathBuf>>),
    /// A file is being read.
    Reading {
        /// Where the plan arrives.
        answer: Receiver<Result<ImportPlan, ImportError>>,
        /// When the reading started; the spinner waits for `SPINNER_DELAY`.
        started: Instant,
        /// Whether this reading was tried with a password.
        with_password: bool,
    },
    /// The file needs its master password; `wrong` after a try.
    Password { wrong: bool },
    /// The plan, ready to import.
    Preview(Box<Preview>),
    /// The import is written; passwords may still be saving.
    Result(Box<Finished>),
}

/// The plan and the choices of the preview step.
struct Preview {
    /// The plan as read, with its credentials.
    plan: ImportPlan,
    /// The tree rows, built once.
    rows: Vec<PreviewRow>,
    /// The folders the import can go into, "No folder" first.
    choices: Vec<(Option<FolderId>, String)>,
    /// The folder that receives the import; `None` for the top level.
    under: Option<FolderId>,
    /// Whether connections that already exist are left out.
    skip_existing: bool,
    /// Whether the passwords of the file are saved.
    save_passwords: bool,
    /// Error of the last import attempt.
    error: Option<String>,
}

impl Preview {
    /// The preview of `plan` with the default options: top level, skip existing, no passwords.
    fn new(plan: ImportPlan, choices: Vec<(Option<FolderId>, String)>) -> Self {
        let rows = tree_rows(&plan.folders, &plan.connections);
        Self {
            plan,
            rows,
            choices,
            under: None,
            skip_existing: true,
            save_passwords: false,
            error: None,
        }
    }

    /// Whether an option differs from its default.
    fn changed(&self) -> bool {
        self.under.is_some() || !self.skip_existing || self.save_passwords
    }

    /// "42 connections in 6 folders".
    fn counts_text(&self) -> String {
        let connections = count_text(self.plan.connections.len(), "connection", "connections");
        let text = match self.plan.folders.len() {
            0 => connections,
            folders => format!(
                "{connections} in {}",
                count_text(folders, "folder", "folders")
            ),
        };
        match self.plan.profiles.len() {
            0 => text,
            n => format!("{text}, {}", count_text(n, "credential", "credentials")),
        }
    }
}

/// One row of the read-only preview tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewRow {
    /// Number of folders above the row.
    pub depth: usize,
    /// Name of the folder or connection.
    pub name: String,
    /// Host of a connection; `None` for a folder.
    pub host: Option<String>,
}

/// The result step: the summary, and the passwords once they are saved.
struct Finished {
    /// What the import wrote.
    summary: ImportSummary,
    /// Passwords asked for by the import; 0 when none.
    saving: usize,
    /// The password report, once the job has ended.
    report: Option<PasswordReport>,
}

/// Counts of the password job.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct PasswordReport {
    /// Passwords written.
    saved: usize,
    /// Passwords that could not be written.
    failed: usize,
}

/// A button of the button row.
struct ButtonSpec {
    /// What the button does.
    action: Action,
    /// Text of the button.
    text: String,
    /// Whether it is the filled default button.
    primary: bool,
    /// Whether it can be pressed.
    enabled: bool,
}

/// What a button or Enter asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    /// Close without writing.
    Cancel,
    /// Open the file dialog.
    Choose,
    /// Read the file with the typed password.
    Open,
    /// Back to the source step.
    Back,
    /// Write the import.
    Import,
    /// Close after the import.
    Done,
}

impl ImportWizard {
    /// A wizard that reads files with the program's readers and file dialog; `secrets` receives
    /// the passwords of an import.
    pub fn new(ctx: &Context, secrets: Arc<dyn SecretStore>) -> Self {
        let chooser = Arc::new(SystemChooser { ctx: ctx.clone() });
        let reader: Reader = Arc::new(|source: &ImportSource| plan_import(source));
        Self::with_parts(ctx, secrets, reader, chooser)
    }

    /// A wizard with the given reader and file dialog.
    fn with_parts(
        ctx: &Context,
        secrets: Arc<dyn SecretStore>,
        reader: Reader,
        chooser: Arc<dyn FileChooser>,
    ) -> Self {
        Self {
            open: true,
            ctx: ctx.clone(),
            secrets,
            reader,
            chooser,
            kind: SourceKind::default(),
            files: Vec::new(),
            password: String::with_capacity(PASSWORD_CAPACITY),
            focus_password: false,
            focus_source: true,
            radio_ids: Vec::new(),
            followed: None,
            stage: Stage::Choose,
            error: None,
            passwords: None,
            written_under: None,
            late_report: None,
        }
    }

    /// Whether a password is being saved. The launcher keeps the wizard alive until this is false,
    /// calling `poll` every frame and `wait` on exit.
    pub fn is_busy(&self) -> bool {
        self.passwords.is_some()
    }

    /// Takes the report of the password job when it has ended. Call it every frame, also while
    /// the dialog is closed; `is_busy` turns false after this has taken the report.
    pub fn poll(&mut self) {
        let report = match &self.passwords {
            Some((count, receiver)) => match receiver.try_recv() {
                Ok(report) => report,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => PasswordReport {
                    saved: 0,
                    failed: *count,
                },
            },
            None => return,
        };
        self.record_report(report);
    }

    /// Waits up to `timeout` for the password job, then takes its report. Used on exit.
    pub fn wait(&mut self, timeout: Duration) {
        let report = match &self.passwords {
            Some((count, receiver)) => match receiver.recv_timeout(timeout) {
                Ok(report) => report,
                Err(RecvTimeoutError::Timeout) => return,
                Err(RecvTimeoutError::Disconnected) => PasswordReport {
                    saved: 0,
                    failed: *count,
                },
            },
            None => return,
        };
        self.record_report(report);
    }

    /// Draws the dialog and returns the outcome once the user has chosen one.
    pub fn show(&mut self, ctx: &Context, store: &mut Store) -> Option<WizardOutcome> {
        if !self.open {
            return None;
        }
        self.advance(store);
        let modal = dialog(ctx, Id::unique("import-wizard")).show(ctx, |ui| self.body(ui, store));
        // A drop-down open at the start of the frame takes Esc and the outside click.
        let requested = modal.should_close() && !modal.any_popup_open;
        let outcome = modal
            .inner
            .or_else(|| if requested { self.on_escape() } else { None });
        if outcome.is_some() {
            self.open = false;
        }
        outcome
    }

    /// Esc or an outside click: kept open while something was typed or changed, otherwise closes.
    fn on_escape(&mut self) -> Option<WizardOutcome> {
        if self.dirty() {
            return None;
        }
        Some(self.close())
    }

    /// Whether closing now would lose something the user typed or changed.
    fn dirty(&self) -> bool {
        !self.password.is_empty()
            || matches!(&self.stage, Stage::Preview(preview) if preview.changed())
    }

    /// Closes: the result step ends with `Done`, every other step with `Cancel`.
    fn close(&mut self) -> WizardOutcome {
        let outcome = match &self.stage {
            Stage::Result(finished) => WizardOutcome::Done(finished.summary.clone()),
            _ => WizardOutcome::Cancel,
        };
        self.reset();
        outcome
    }

    /// Forgets the typed password, the files and the stage. A password job goes on.
    fn reset(&mut self) {
        self.clear_password();
        self.files.clear();
        self.error = None;
        self.stage = Stage::Choose;
        self.focus_source = true;
    }

    /// Zeroizes the typed password and forgets the password field's state, its undo history
    /// included.
    fn clear_password(&mut self) {
        self.password.zeroize();
        forget_field(&self.ctx, password_id());
    }

    /// Takes the results of the background jobs that ended since the last frame.
    fn advance(&mut self, store: &Store) {
        self.poll_picker();
        self.poll_reader(store);
        self.poll_passwords();
    }

    /// Starts reading the chosen file when the file dialog has answered.
    fn poll_picker(&mut self) {
        let received = match &self.stage {
            Stage::Picking(answer) => answer.try_recv(),
            _ => return,
        };
        match received {
            Ok(paths) if !paths.is_empty() => {
                self.files = paths;
                self.start_read(None);
            }
            Ok(_) | Err(TryRecvError::Disconnected) => self.stage = Stage::Choose,
            Err(TryRecvError::Empty) => {}
        }
    }

    /// Moves to the preview, the password question or the error, when the reading has ended.
    fn poll_reader(&mut self, store: &Store) {
        let (received, with_password) = match &self.stage {
            Stage::Reading {
                answer,
                with_password,
                ..
            } => (answer.try_recv(), *with_password),
            _ => return,
        };
        match received {
            Ok(Ok(plan)) => {
                let choices = parent_choices(store, &HashSet::new());
                self.stage = Stage::Preview(Box::new(Preview::new(plan, choices)));
            }
            Ok(Err(ImportError::WrongPassword)) => {
                self.focus_password = true;
                self.stage = Stage::Password {
                    wrong: with_password,
                };
            }
            Ok(Err(err)) => self.fail_read(err.to_string()),
            Err(TryRecvError::Disconnected) => self.fail_read(THREAD_TEXT.to_owned()),
            Err(TryRecvError::Empty) => {}
        }
    }

    /// Back to the source step with the error of a file that could not be read.
    fn fail_read(&mut self, text: String) {
        self.error = Some(text);
        self.stage = Stage::Choose;
    }

    /// Takes the password report when the job has ended.
    fn poll_passwords(&mut self) {
        self.poll();
    }

    /// Stores the report of the password job in the result step, when it is showing.
    fn record_report(&mut self, report: PasswordReport) {
        self.passwords = None;
        if let Stage::Result(finished) = &mut self.stage {
            finished.summary.passwords = report.saved;
            finished.report = Some(report);
        } else {
            // The dialog closed first: the launcher takes the report with `take_late_failures`.
            self.late_report = Some(report);
        }
    }

    /// The folder the finished import went into, `None` for the top level. The launcher reads it
    /// after the dialog reports `Done`.
    pub fn target(&self) -> Option<FolderId> {
        self.written_under
    }

    /// The sentence about passwords that could not be saved after the dialog closed. Some once,
    /// when the password job ended after the close and at least one password failed.
    pub fn take_late_failures(&mut self) -> Option<String> {
        let report = self.late_report.take()?;
        failure_sentence(report.failed)
    }

    /// Reads the chosen files on a thread. `password` is for a protected mRemoteNG file.
    fn start_read(&mut self, password: Option<SecretString>) {
        let with_password = password.is_some();
        let source = self.source(password);
        let (tx, rx) = mpsc::channel();
        let reader = Arc::clone(&self.reader);
        let ctx = self.ctx.clone();
        let spawned = thread::Builder::new()
            .name("ferrolink-import-read".to_owned())
            .spawn(move || {
                let plan = reader(&source);
                drop(source);
                // The receiver is gone when the wizard was closed: the result is then ignored.
                let _ = tx.send(plan);
                ctx.request_repaint();
            });
        if spawned.is_ok() {
            self.error = None;
            self.stage = Stage::Reading {
                answer: rx,
                started: Instant::now(),
                with_password,
            };
        } else {
            tracing::warn!("could not start the reading thread");
            self.fail_read(THREAD_TEXT.to_owned());
        }
    }

    /// The import source for the chosen files.
    fn source(&self, password: Option<SecretString>) -> ImportSource {
        let first = self.files.first().cloned().unwrap_or_default();
        match self.kind {
            SourceKind::MRemoteNg => ImportSource::MRemoteNg {
                path: first,
                password,
            },
            SourceKind::RdcMan => ImportSource::RdcMan { path: first },
            SourceKind::RdpFiles => ImportSource::RdpFiles(self.files.clone()),
        }
    }

    /// Copies the typed password into a `SecretString`, then zeroizes the field in place. It is
    /// copied, not moved: `SecretString::from(String)` shrinks the buffer, which may reallocate
    /// and leave the old bytes unwiped.
    fn take_password(&mut self) -> SecretString {
        let secret = SecretString::from(self.password.as_str());
        self.password.zeroize();
        forget_field(&self.ctx, password_id());
        secret
    }

    /// The typed password's buffer keeps its capacity after the password was taken.
    #[cfg(test)]
    fn password_capacity(&self) -> usize {
        self.password.capacity()
    }

    /// Whether Enter is for the wizard this frame: nothing has the keyboard, or the password does.
    fn take_enter(&self, ctx: &Context) -> bool {
        let focused = ctx.memory(|m| m.focused());
        let typing = focused.is_none_or(|id| id == password_id() || self.radio_ids.contains(&id));
        typing && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter))
    }

    /// The body: title, the scrolling content, and the button row, which stays in view.
    fn body(&mut self, ui: &mut Ui, store: &mut Store) -> Option<WizardOutcome> {
        let enter = self.take_enter(ui.ctx());
        ui.set_width(DIALOG_WIDTH.min(ui.ctx().content_rect().width() - 80.0));
        dialog_title(ui, TITLE);
        if let Some(text) = self.error_text().map(str::to_owned) {
            inline_bar(ui, BarKind::Error, &text, &[]);
            ui.add_space(8.0);
        }
        let max = dialog_scroll_height(ui.ctx());
        ScrollArea::vertical()
            .max_height(max)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                self.content(ui);
                follow_focus(ui, &mut self.followed);
            });
        let clicked = self.buttons(ui);
        let action = if enter {
            self.primary_action().or(clicked)
        } else {
            clicked
        };
        action.and_then(|action| self.perform(action, store))
    }

    /// Does what a button asks for. Returns the outcome when the wizard closes.
    fn perform(&mut self, action: Action, store: &mut Store) -> Option<WizardOutcome> {
        match action {
            Action::Cancel => {
                self.reset();
                Some(WizardOutcome::Cancel)
            }
            Action::Done => Some(self.close()),
            Action::Choose => {
                self.stage = Stage::Picking(self.chooser.choose(self.kind));
                None
            }
            Action::Open => {
                let password = self.take_password();
                self.start_read(Some(password));
                None
            }
            Action::Back => {
                self.clear_password();
                self.error = None;
                self.stage = Stage::Choose;
                self.focus_source = true;
                None
            }
            Action::Import => {
                self.import(store);
                None
            }
        }
    }

    /// Writes the plan of the preview. Nothing is written for an empty plan; an error stays in
    /// the preview, which keeps the plan.
    fn import(&mut self, store: &mut Store) {
        let Stage::Preview(mut preview) = std::mem::replace(&mut self.stage, Stage::Choose) else {
            return;
        };
        if preview.plan.connections.is_empty() {
            self.stage = Stage::Preview(preview);
            return;
        }
        let under = preview.under;
        match self.write(store, &preview) {
            Ok((summary, saving)) => {
                self.written_under = under;
                self.stage = Stage::Result(Box::new(Finished {
                    summary,
                    saving,
                    report: None,
                }));
            }
            Err(err) => {
                preview.error = Some(err.to_string());
                self.stage = Stage::Preview(preview);
            }
        }
    }

    /// Writes the connections and folders, then starts the password job for the new ones.
    /// Returns the summary and the number of passwords asked for.
    fn write(
        &mut self,
        store: &mut Store,
        preview: &Preview,
    ) -> Result<(ImportSummary, usize), ImportError> {
        store.reload_if_changed()?;
        let before: HashSet<ConnectionId> = store.connections().iter().map(|c| c.id).collect();
        let mut plan = preview.plan.clone();
        let credentials = std::mem::take(&mut plan.credentials);
        let profile_passwords = plan.profile_passwords.clone();
        let profiles_before: HashSet<ProfileId> = store.profiles().iter().map(|p| p.id).collect();
        let options = ImportOptions {
            under: preview.under,
            save_passwords: false,
            skip_existing: preview.skip_existing,
        };
        let summary = apply_import(plan, store, self.secrets.as_ref(), &options)?;
        let writes = if preview.save_passwords {
            new_passwords(
                &before,
                &profiles_before,
                store,
                credentials,
                profile_passwords,
            )
        } else {
            Vec::new()
        };
        let saving = writes.len();
        if saving > 0 {
            self.start_password_job(writes);
        }
        Ok((summary, saving))
    }

    /// Saves the passwords on a thread; the report arrives in `poll_passwords`.
    fn start_password_job(&mut self, writes: Vec<(SecretKey, Credentials)>) {
        let count = writes.len();
        let (tx, rx) = mpsc::channel();
        let secrets = Arc::clone(&self.secrets);
        let ctx = self.ctx.clone();
        let spawned = thread::Builder::new()
            .name("ferrolink-import-passwords".to_owned())
            .spawn(move || {
                let report = save_passwords(secrets.as_ref(), &writes);
                drop(writes);
                let _ = tx.send(report);
                ctx.request_repaint();
            });
        if spawned.is_ok() {
            self.passwords = Some((count, rx));
        } else {
            tracing::warn!("could not start the password thread");
            let (failed_tx, failed_rx) = mpsc::channel();
            let _ = failed_tx.send(PasswordReport {
                saved: 0,
                failed: count,
            });
            self.passwords = Some((count, failed_rx));
        }
    }

    /// The error text of the current step, if any.
    fn error_text(&self) -> Option<&str> {
        match &self.stage {
            Stage::Preview(preview) => preview.error.as_deref(),
            _ => self.error.as_deref(),
        }
    }

    /// The content of the current step.
    fn content(&mut self, ui: &mut Ui) {
        let shows_file = matches!(
            self.stage,
            Stage::Password { .. } | Stage::Reading { .. } | Stage::Preview(_)
        );
        if let Some(text) = file_text(&self.files).filter(|_| shows_file) {
            muted_label(ui, &text);
            ui.add_space(4.0);
        }
        match &mut self.stage {
            Stage::Preview(preview) => draw_preview(ui, preview),
            Stage::Result(finished) => draw_result(ui, finished),
            Stage::Password { wrong } => {
                let wrong = *wrong;
                self.password_step(ui, wrong);
            }
            Stage::Reading { started, .. } => {
                let elapsed = started.elapsed();
                if elapsed >= SPINNER_DELAY {
                    ui.horizontal(|ui| {
                        ui.add(Spinner::new());
                        ui.label(READ_TEXT);
                    });
                } else {
                    ui.ctx().request_repaint_after(SPINNER_DELAY - elapsed);
                }
            }
            Stage::Choose | Stage::Picking(_) => self.source_choice(ui),
        }
    }

    /// The three source choices, each with its line of explanation.
    fn source_choice(&mut self, ui: &mut Ui) {
        let enabled = matches!(self.stage, Stage::Choose);
        let focus = enabled && std::mem::take(&mut self.focus_source);
        self.radio_ids.clear();
        ui.add_enabled_ui(enabled, |ui| {
            for (index, kind) in SourceKind::ALL.into_iter().enumerate() {
                let response = ui.radio_value(&mut self.kind, kind, kind.label());
                if index == 0 && focus {
                    response.request_focus();
                }
                self.radio_ids.push(response.id);
                muted_label(ui, kind.explanation());
                ui.add_space(4.0);
            }
        });
    }

    /// The password question of a protected file.
    fn password_step(&mut self, ui: &mut Ui, wrong: bool) {
        ui.label(PROTECTED_TEXT);
        if wrong {
            inline_bar(ui, BarKind::Error, WRONG_PASSWORD_TEXT, &[]);
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label("Password");
            let field = ui.add(
                TextEdit::singleline(&mut self.password)
                    .id(password_id())
                    .password(true)
                    .desired_width(f32::INFINITY),
            );
            ui.ctx()
                .accesskit_node_builder(field.id, |node| node.set_label("Password"));
            if self.focus_password {
                field.request_focus();
                self.focus_password = false;
            }
        });
        // egui keeps an undo history of the field; the password must not stay in it.
        clear_undo_history(ui.ctx(), password_id());
    }

    /// The button row: Back on the left, Cancel and the default button on the right.
    fn buttons(&self, ui: &mut Ui) -> Option<Action> {
        let (left, mut right) = self.button_plan();
        if Platform::current() == Platform::Windows {
            right.reverse();
        }
        let height = metrics(Platform::current()).control_height;
        let mut clicked = None;
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), height),
            Layout::left_to_right(Align::Center),
            |ui| {
                if let Some(button) = &left {
                    clicked = clicked.or(draw_button(ui, button));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    for button in right.iter().rev() {
                        clicked = clicked.or(draw_button(ui, button));
                    }
                });
            },
        );
        clicked
    }

    /// The buttons of the current step, in macOS and Linux order (left, right).
    fn button_plan(&self) -> (Option<ButtonSpec>, Vec<ButtonSpec>) {
        let cancel = button(Action::Cancel, "Cancel", false, true);
        match &self.stage {
            Stage::Choose => (
                None,
                vec![
                    cancel,
                    button(Action::Choose, self.kind.button(), true, true),
                ],
            ),
            Stage::Picking(_) | Stage::Reading { .. } => (None, vec![cancel]),
            Stage::Password { .. } => (
                Some(button(Action::Back, "Back", false, true)),
                vec![
                    cancel,
                    button(Action::Open, "Open", true, !self.password.is_empty()),
                ],
            ),
            Stage::Preview(preview) => {
                let connections = preview.plan.connections.len();
                let import = format!(
                    "Import {}",
                    count_text(connections, "connection", "connections")
                );
                (
                    Some(button(Action::Back, "Back", false, true)),
                    vec![
                        cancel,
                        button(Action::Import, &import, true, connections > 0),
                    ],
                )
            }
            Stage::Result(_) => (None, vec![button(Action::Done, "Done", true, true)]),
        }
    }

    /// The action of the filled default button, when it can be pressed.
    fn primary_action(&self) -> Option<Action> {
        let (_, right) = self.button_plan();
        right
            .into_iter()
            .find(|button| button.primary && button.enabled)
            .map(|button| button.action)
    }

    /// The name of the current step, for Debug output.
    fn stage_name(&self) -> &'static str {
        match self.stage {
            Stage::Choose => "choose",
            Stage::Picking(_) => "picking",
            Stage::Reading { .. } => "reading",
            Stage::Password { .. } => "password",
            Stage::Preview(_) => "preview",
            Stage::Result(_) => "result",
        }
    }
}

impl fmt::Debug for ImportWizard {
    /// Shows the step and whether the dialog is open, never the password or the file content.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImportWizard")
            .field("open", &self.open)
            .field("stage", &self.stage_name())
            .field("password", &"<redacted>")
            .finish()
    }
}

/// A button of the button row.
fn button(action: Action, text: &str, primary: bool, enabled: bool) -> ButtonSpec {
    ButtonSpec {
        action,
        text: text.to_owned(),
        primary,
        enabled,
    }
}

/// Draws one button and returns its action when it was clicked.
fn draw_button(ui: &mut Ui, button: &ButtonSpec) -> Option<Action> {
    let response = if button.primary && button.enabled {
        primary_button(ui, &button.text)
    } else {
        ui.add_enabled(button.enabled, Button::new(button.text.as_str()))
    };
    response.clicked().then_some(button.action)
}

/// The preview step: the counts, the tree, the notes and the options.
fn draw_preview(ui: &mut Ui, preview: &mut Preview) {
    if preview.plan.connections.is_empty() {
        ui.label(EMPTY_TEXT);
    } else {
        ui.label(preview.counts_text());
        draw_tree(ui, &preview.rows);
    }
    draw_notes(ui, &preview.plan.warnings);
    draw_options(ui, preview);
}

/// The options of the import: the folder, the skip, and the passwords when there are some.
fn draw_options(ui: &mut Ui, preview: &mut Preview) {
    let spacing = metrics(Platform::current()).item_spacing;
    let Preview {
        plan,
        choices,
        under,
        skip_existing,
        save_passwords,
        ..
    } = preview;
    let selected = choices
        .iter()
        .find(|(id, _)| id == under)
        .map_or("No folder".to_owned(), |(_, path)| path.clone());
    Grid::new("import-options")
        .num_columns(2)
        .spacing(spacing)
        .show(ui, |ui| {
            ui.label("Import into");
            ComboBox::from_id_salt("import-into")
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    for (id, path) in choices.iter() {
                        ui.selectable_value(under, *id, path.as_str());
                    }
                });
            ui.end_row();
        });
    ui.checkbox(skip_existing, "Skip connections that already exist");
    let passwords = plan_password_count(plan);
    if passwords > 0 {
        let label = format!(
            "Save the {} from the file",
            count_text(passwords, "password", "passwords")
        );
        ui.checkbox(save_passwords, label);
        muted_label(ui, STORED_TEXT);
    }
}

/// The notes of the plan, as a collapsible list titled "N notes".
fn draw_notes(ui: &mut Ui, notes: &[String]) {
    if notes.is_empty() {
        return;
    }
    CollapsingHeader::new(count_text(notes.len(), "note", "notes"))
        .default_open(notes.len() <= NOTES_OPEN_UP_TO)
        .show(ui, |ui| {
            for note in notes {
                ui.label(note.as_str());
            }
        });
}

/// The read-only tree. Only the rows inside the visible part are drawn.
fn draw_tree(ui: &mut Ui, rows: &[PreviewRow]) {
    let row_height = ui.text_style_height(&TextStyle::Body);
    ScrollArea::vertical()
        .id_salt("import-tree")
        .max_height(TREE_HEIGHT)
        .auto_shrink([false, true])
        .show_rows(ui, row_height, rows.len(), |ui, range| {
            for row in &rows[range] {
                draw_row(ui, row, row_height);
            }
        });
}

/// One row: the indent (capped at `MAX_INDENT_LEVELS`), the name and the host. Both texts are
/// cut short with an ellipsis when the dialog is too narrow for them.
fn draw_row(ui: &mut Ui, row: &PreviewRow, height: f32) {
    let indent = row.depth.min(MAX_INDENT_LEVELS) as f32 * INDENT;
    let width = (ui.available_width() - indent).max(0.0);
    let host_width = if row.host.is_some() {
        width * HOST_SHARE
    } else {
        0.0
    };
    ui.horizontal(|ui| {
        ui.add_space(indent);
        let name = RichText::new(row.name.as_str());
        let name = if row.host.is_some() {
            name
        } else {
            name.strong()
        };
        ui.allocate_ui_with_layout(
            egui::vec2(width - host_width, height),
            Layout::left_to_right(Align::Center),
            |ui| ui.add(Label::new(name).truncate()),
        );
        if let Some(host) = &row.host {
            let colour = palette(ui.visuals().dark_mode).muted;
            ui.allocate_ui_with_layout(
                egui::vec2(host_width, height),
                Layout::left_to_right(Align::Center),
                |ui| ui.add(Label::new(RichText::new(host.as_str()).color(colour)).truncate()),
            );
        }
    });
}

/// The file the user chose: its name without the folder, or the number of files.
fn file_text(files: &[PathBuf]) -> Option<String> {
    match files {
        [] => None,
        [one] => {
            let name = one
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            Some(format!("File: {name}"))
        }
        many => Some(count_text(many.len(), "file", "files")),
    }
}

/// The result step: the summary, the notes, and the passwords.
fn draw_result(ui: &mut Ui, finished: &Finished) {
    ui.label(summary_text(&finished.summary));
    draw_notes(ui, &finished.summary.warnings);
    if finished.saving == 0 {
        return;
    }
    match finished.report {
        None => {
            ui.horizontal(|ui| {
                ui.add(Spinner::new());
                ui.label(format!(
                    "Saving {}\u{2026}",
                    count_text(finished.saving, "password", "passwords")
                ));
            });
        }
        Some(report) => {
            for line in password_lines(report) {
                ui.label(line);
            }
        }
    }
}

/// The tree rows of a plan: folders and connections under their parents, sorted by name. A
/// folder or connection whose parent is missing is shown at the top level; a folder is shown
/// once.
fn tree_rows(folders: &[Folder], connections: &[Connection]) -> Vec<PreviewRow> {
    let live: HashSet<FolderId> = folders.iter().map(|f| f.id).collect();
    let mut sub: HashMap<Option<FolderId>, Vec<&Folder>> = HashMap::new();
    for folder in folders {
        let parent = folder.parent.filter(|p| live.contains(p));
        sub.entry(parent).or_default().push(folder);
    }
    let mut conns: HashMap<Option<FolderId>, Vec<&Connection>> = HashMap::new();
    for conn in connections {
        let folder = conn.folder.filter(|f| live.contains(f));
        conns.entry(folder).or_default().push(conn);
    }
    for list in sub.values_mut() {
        list.sort_by_cached_key(|f| (f.name.to_lowercase(), f.id));
    }
    for list in conns.values_mut() {
        list.sort_by_cached_key(|c| (c.name.to_lowercase(), c.id));
    }
    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    push_level(None, 0, &sub, &conns, &mut seen, &mut rows);
    rows
}

/// Appends the sub-folders and connections of `parent`, each sub-folder with its own content.
fn push_level(
    parent: Option<FolderId>,
    depth: usize,
    sub: &HashMap<Option<FolderId>, Vec<&Folder>>,
    conns: &HashMap<Option<FolderId>, Vec<&Connection>>,
    seen: &mut HashSet<FolderId>,
    rows: &mut Vec<PreviewRow>,
) {
    for folder in sub.get(&parent).into_iter().flatten() {
        if !seen.insert(folder.id) {
            continue;
        }
        rows.push(PreviewRow {
            depth,
            name: folder.name.clone(),
            host: None,
        });
        push_level(Some(folder.id), depth + 1, sub, conns, seen, rows);
    }
    for conn in conns.get(&parent).into_iter().flatten() {
        rows.push(PreviewRow {
            depth,
            name: conn.name.clone(),
            host: Some(conn.host.clone()),
        });
    }
}

/// "1 connection" or "42 connections": the singular for one, the plural otherwise.
fn count_text(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

/// The summary of a written import, one or two sentences.
fn summary_text(summary: &ImportSummary) -> String {
    let mut text = format!(
        "Imported {}",
        count_text(summary.connections, "connection", "connections")
    );
    if summary.folders > 0 {
        text.push_str(&format!(
            " and {}",
            count_text(summary.folders, "folder", "folders")
        ));
    }
    text.push('.');
    if summary.credentials > 0 {
        text.push_str(&format!(
            " {} created.",
            count_text(summary.credentials, "credential", "credentials")
        ));
    }
    let skipped = summary.skipped_existing;
    if skipped == 1 {
        text.push_str(" 1 already existed and was skipped.");
    } else if skipped > 1 {
        text.push_str(&format!(" {skipped} already existed and were skipped."));
    }
    text
}

/// The sentence about passwords that could not be saved; `None` when none failed.
fn failure_sentence(failed: usize) -> Option<String> {
    match failed {
        0 => None,
        1 => Some(
            "1 password could not be saved. FerroLink will ask for it when you connect.".to_owned(),
        ),
        n => Some(format!(
            "{n} passwords could not be saved. FerroLink will ask for them when you connect."
        )),
    }
}

/// The lines about the passwords of the import.
fn password_lines(report: PasswordReport) -> Vec<String> {
    let mut lines = Vec::new();
    if report.saved > 0 {
        lines.push(format!(
            "{} saved.",
            count_text(report.saved, "password", "passwords")
        ));
    }
    lines.extend(failure_sentence(report.failed));
    if lines.is_empty() {
        lines.push("No passwords were saved.".to_owned());
    }
    lines
}

/// The passwords of a plan that the "Save the passwords" box covers: connections and profiles.
fn plan_password_count(plan: &ImportPlan) -> usize {
    plan.credentials.len() + plan.profile_passwords.len()
}

/// The passwords of the new connections and of the new credentials (profiles) in the store: an
/// id that existed before is left out, so an existing password is never replaced.
fn new_passwords(
    before: &HashSet<ConnectionId>,
    profiles_before: &HashSet<ProfileId>,
    store: &Store,
    connections: Vec<(ConnectionId, Credentials)>,
    profiles: Vec<(ProfileId, Credentials)>,
) -> Vec<(SecretKey, Credentials)> {
    let connection_writes = connections
        .into_iter()
        .filter(|(id, _)| !before.contains(id) && store.get(*id).is_some())
        .map(|(id, creds)| (SecretKey::Connection(id), creds));
    let profile_writes = profiles
        .into_iter()
        .filter(|(id, _)| {
            !profiles_before.contains(id) && store.profiles().iter().any(|p| p.id == *id)
        })
        .map(|(id, creds)| (SecretKey::Profile(id), creds));
    connection_writes.chain(profile_writes).collect()
}

/// Saves the passwords. A connection or profile that already has a password keeps it. Returns
/// the counts.
fn save_passwords(
    secrets: &dyn SecretStore,
    writes: &[(SecretKey, Credentials)],
) -> PasswordReport {
    let mut report = PasswordReport::default();
    for (key, credentials) in writes {
        match secrets.get(key) {
            Ok(Some(_)) => continue,
            Ok(None) => {}
            Err(_) => {
                report.failed += 1;
                continue;
            }
        }
        match secrets.set(key, credentials) {
            Ok(()) => report.saved += 1,
            Err(_) => {
                tracing::warn!("a password could not be saved during import");
                report.failed += 1;
            }
        }
    }
    report
}

/// The sender of a test password job: `finish` ends the job with these counts. Dropping it
/// without `finish` ends the job as failed for every password, as a lost thread does.
#[cfg(test)]
pub(crate) struct JobGate(mpsc::Sender<PasswordReport>);

#[cfg(test)]
impl JobGate {
    /// Ends the job: `saved` passwords written, `failed` not.
    pub(crate) fn finish(self, saved: usize, failed: usize) {
        let _ = self.0.send(PasswordReport { saved, failed });
    }
}

#[cfg(test)]
impl ImportWizard {
    /// A wizard whose password job for `count` passwords runs until the gate finishes it.
    pub(crate) fn with_password_job_for_test(ctx: &Context, count: usize) -> (Self, JobGate) {
        let mut wizard = Self::new(ctx, Arc::new(ferrolink_secrets::MemoryStore::default()));
        let (tx, rx) = mpsc::channel();
        wizard.passwords = Some((count, rx));
        (wizard, JobGate(tx))
    }

    /// A wizard on the result step of an import into `under`, with its Done button.
    pub(crate) fn finished_for_test(ctx: &Context, under: Option<FolderId>) -> Self {
        let mut wizard = Self::new(ctx, Arc::new(ferrolink_secrets::MemoryStore::default()));
        wizard.stage = Stage::Result(Box::new(Finished {
            summary: ImportSummary::default(),
            saving: 0,
            report: None,
        }));
        wizard.written_under = under;
        wizard
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::text::{CCursor, CCursorRange};
    use egui::text_edit::TextEditState;
    use ferrolink_core::store::{StorePaths, Theme};
    use ferrolink_secrets::MemoryStore;
    use secrecy::ExposeSecret;
    use std::sync::Mutex;

    /// A file dialog that answers with `paths` at once.
    struct FakeChooser(Vec<PathBuf>);

    impl FileChooser for FakeChooser {
        fn choose(&self, _kind: SourceKind) -> Receiver<Vec<PathBuf>> {
            let (tx, rx) = mpsc::channel();
            let _ = tx.send(self.0.clone());
            rx
        }
    }

    /// The password the fake mRemoteNG file opens with.
    const FILE_PASSWORD: &str = "test-only-pass";

    /// A reader for a protected file: it opens only with `FILE_PASSWORD`, and returns `plan`.
    fn protected_reader(plan: ImportPlan) -> Reader {
        let plan = Arc::new(plan);
        Arc::new(move |source: &ImportSource| match source {
            ImportSource::MRemoteNg {
                password: Some(pw), ..
            } if pw.expose_secret() == FILE_PASSWORD => Ok((*plan).clone()),
            ImportSource::MRemoteNg { .. } => Err(ImportError::WrongPassword),
            _ => Ok((*plan).clone()),
        })
    }

    /// A reader that returns `plan` for every file.
    fn plain_reader(plan: ImportPlan) -> Reader {
        let plan = Arc::new(plan);
        Arc::new(move |_: &ImportSource| Ok((*plan).clone()))
    }

    fn test_context() -> Context {
        let ctx = Context::default();
        crate::theme::apply(&ctx, Theme::Light);
        ctx
    }

    fn folder(id: u128, name: &str, parent: Option<u128>) -> Folder {
        Folder {
            id: FolderId::from_u128(id),
            name: name.to_owned(),
            parent: parent.map(FolderId::from_u128),
            settings: Default::default(),
            profile: None,
        }
    }

    fn conn(id: u128, name: &str, host: &str, folder: Option<u128>) -> Connection {
        let mut conn = Connection::new(host);
        conn.id = ConnectionId::from_u128(id);
        conn.name = name.to_owned();
        conn.folder = folder.map(FolderId::from_u128);
        conn
    }

    fn creds(password: &str) -> Credentials {
        Credentials::from_input("alice", None, SecretString::from(password.to_owned()))
    }

    /// A plan with the given folders and connections; `secret` holds the credentials by id.
    fn plan_with(
        folders: Vec<Folder>,
        connections: Vec<Connection>,
        secret: &[u128],
    ) -> ImportPlan {
        let credentials = secret
            .iter()
            .map(|id| (ConnectionId::from_u128(*id), creds(FILE_PASSWORD)))
            .collect();
        ImportPlan {
            folders,
            connections,
            credentials,
            warnings: Vec::new(),
            ..ImportPlan::default()
        }
    }

    fn empty_store(dir: &std::path::Path) -> Store {
        Store::open(StorePaths::in_dir(dir)).expect("open temp store")
    }

    fn wizard_with(
        ctx: &Context,
        secrets: Arc<dyn SecretStore>,
        reader: Reader,
        files: Vec<PathBuf>,
    ) -> ImportWizard {
        ImportWizard::with_parts(ctx, secrets, reader, Arc::new(FakeChooser(files)))
    }

    /// One egui frame with `events`; returns the outcome of the wizard.
    fn frame(
        ctx: &Context,
        wizard: &mut ImportWizard,
        store: &mut Store,
        events: Vec<egui::Event>,
    ) -> Option<WizardOutcome> {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(560.0, 480.0),
            )),
            events,
            ..Default::default()
        };
        let mut outcome = None;
        let mut output = ctx.run_ui(input, |ui| outcome = wizard.show(ui.ctx(), store));
        output.textures_delta.clear();
        outcome
    }

    /// Frames until `done` holds, so that the background jobs have answered.
    fn drive_until(
        ctx: &Context,
        wizard: &mut ImportWizard,
        store: &mut Store,
        done: impl Fn(&ImportWizard) -> bool,
    ) {
        let start = Instant::now();
        while !done(wizard) {
            assert!(start.elapsed() < Duration::from_secs(10), "timed out");
            frame(ctx, wizard, store, Vec::new());
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn is_stage(wizard: &ImportWizard, name: &str) -> bool {
        wizard.stage_name() == name
    }

    /// A store with one connection that already exists.
    fn store_with_existing(dir: &std::path::Path) -> Store {
        let mut store = empty_store(dir);
        store
            .import_batch(
                Vec::new(),
                vec![conn(1, "old", "old.example.com", None)],
                Vec::new(),
            )
            .expect("save the existing connection");
        store
    }

    /// Chooses a file and waits for the preview.
    fn open_preview(ctx: &Context, wizard: &mut ImportWizard, store: &mut Store) {
        wizard.perform(Action::Choose, store);
        drive_until(ctx, wizard, store, |w| is_stage(w, "preview"));
    }

    #[test]
    fn preview_counts_and_tree() {
        let plan = plan_with(
            vec![folder(1, "Ops", None), folder(2, "web", Some(1))],
            vec![
                conn(10, "zeta", "z.example.com", None),
                conn(11, "front", "f.example.com", Some(2)),
                conn(12, "alpha", "a.example.com", Some(1)),
            ],
            &[],
        );
        let preview = Preview::new(plan.clone(), Vec::new());
        assert_eq!(preview.counts_text(), "3 connections in 2 folders");
        let tree = tree_rows(&plan.folders, &plan.connections);
        let rows: Vec<(usize, &str, Option<&str>)> = tree
            .iter()
            .map(|r| (r.depth, r.name.as_str(), r.host.as_deref()))
            .collect();
        assert_eq!(
            rows,
            [
                (0, "Ops", None),
                (1, "web", None),
                (2, "front", Some("f.example.com")),
                (1, "alpha", Some("a.example.com")),
                (0, "zeta", Some("z.example.com")),
            ]
        );
    }

    #[test]
    fn singular_and_plural_texts() {
        assert_eq!(count_text(1, "connection", "connections"), "1 connection");
        assert_eq!(count_text(0, "connection", "connections"), "0 connections");
        assert_eq!(count_text(2, "folder", "folders"), "2 folders");
        assert_eq!(count_text(1, "note", "notes"), "1 note");
        assert_eq!(count_text(3, "note", "notes"), "3 notes");
        let one = ImportSummary {
            folders: 1,
            connections: 1,
            skipped_existing: 1,
            ..Default::default()
        };
        assert_eq!(
            summary_text(&one),
            "Imported 1 connection and 1 folder. 1 already existed and was skipped."
        );
        let many = ImportSummary {
            folders: 6,
            connections: 42,
            skipped_existing: 3,
            ..Default::default()
        };
        assert_eq!(
            summary_text(&many),
            "Imported 42 connections and 6 folders. 3 already existed and were skipped."
        );
        let none_folders = ImportSummary {
            connections: 2,
            ..Default::default()
        };
        assert_eq!(summary_text(&none_folders), "Imported 2 connections.");
        assert_eq!(
            password_lines(PasswordReport {
                saved: 1,
                failed: 0
            }),
            ["1 password saved."]
        );
        assert_eq!(
            password_lines(PasswordReport {
                saved: 12,
                failed: 2
            }),
            [
                "12 passwords saved.",
                "2 passwords could not be saved. FerroLink will ask for them when you connect.",
            ]
        );
        assert_eq!(
            password_lines(PasswordReport {
                saved: 0,
                failed: 1
            }),
            ["1 password could not be saved. FerroLink will ask for it when you connect."]
        );
        assert_eq!(
            format!(
                "Save the {} from the file",
                count_text(1, "password", "passwords")
            ),
            "Save the 1 password from the file"
        );
    }

    #[test]
    fn wrong_password_asks_again() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = empty_store(dir.path());
        let ctx = test_context();
        let plan = plan_with(
            Vec::new(),
            vec![conn(10, "srv", "s.example.com", None)],
            &[],
        );
        let mut wizard = wizard_with(
            &ctx,
            Arc::new(MemoryStore::default()),
            protected_reader(plan),
            vec![PathBuf::from("/tmp/example-confCons.xml")],
        );
        wizard.perform(Action::Choose, &mut store);
        drive_until(&ctx, &mut wizard, &mut store, |w| is_stage(w, "password"));
        assert!(matches!(wizard.stage, Stage::Password { wrong: false }));
        wizard.password = "not-the-password".to_owned();
        wizard.perform(Action::Open, &mut store);
        drive_until(&ctx, &mut wizard, &mut store, |w| {
            matches!(w.stage, Stage::Password { wrong: true })
        });
        assert!(
            wizard.password.is_empty(),
            "the typed password stayed in the field"
        );
        wizard.password = FILE_PASSWORD.to_owned();
        wizard.perform(Action::Open, &mut store);
        drive_until(&ctx, &mut wizard, &mut store, |w| is_stage(w, "preview"));
        assert!(store.connections().is_empty(), "reading wrote to the store");
    }

    #[test]
    fn password_is_cleared() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = empty_store(dir.path());
        let ctx = test_context();
        let plan = plan_with(
            Vec::new(),
            vec![conn(10, "srv", "s.example.com", None)],
            &[],
        );
        let mut wizard = wizard_with(
            &ctx,
            Arc::new(MemoryStore::default()),
            protected_reader(plan),
            vec![PathBuf::from("/tmp/example-confCons.xml")],
        );
        wizard.perform(Action::Choose, &mut store);
        drive_until(&ctx, &mut wizard, &mut store, |w| is_stage(w, "password"));
        wizard.password = FILE_PASSWORD.to_owned();
        let secret = wizard.take_password();
        assert_eq!(secret.expose_secret(), FILE_PASSWORD);
        assert!(wizard.password.is_empty(), "the field kept the password");
        wizard.password = "typed-and-cancelled".to_owned();
        assert!(matches!(
            wizard.perform(Action::Cancel, &mut store),
            Some(WizardOutcome::Cancel)
        ));
        assert!(
            wizard.password.is_empty(),
            "the field kept the password after Cancel"
        );
    }

    #[test]
    fn late_result_after_cancel_is_ignored() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = empty_store(dir.path());
        let ctx = test_context();
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let gate = Mutex::new(gate_rx);
        let plan = plan_with(
            Vec::new(),
            vec![conn(10, "srv", "s.example.com", None)],
            &[],
        );
        let plan = Arc::new(plan);
        let reader: Reader = Arc::new(move |_: &ImportSource| {
            let _ = gate.lock().map(|rx| rx.recv());
            Ok((*plan).clone())
        });
        let mut wizard = wizard_with(
            &ctx,
            Arc::new(MemoryStore::default()),
            reader,
            vec![PathBuf::from("/tmp/example.xml")],
        );
        wizard.perform(Action::Choose, &mut store);
        drive_until(&ctx, &mut wizard, &mut store, |w| is_stage(w, "reading"));
        let outcome = wizard.perform(Action::Cancel, &mut store);
        assert!(matches!(outcome, Some(WizardOutcome::Cancel)));
        let _ = gate_tx.send(());
        thread::sleep(Duration::from_millis(50));
        wizard.open = true;
        for _ in 0..3 {
            frame(&ctx, &mut wizard, &mut store, Vec::new());
        }
        assert!(is_stage(&wizard, "choose"), "the late plan was shown");
        assert!(store.connections().is_empty(), "the late plan was written");
    }

    #[test]
    fn passwords_off_by_default_and_not_written() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = empty_store(dir.path());
        let ctx = test_context();
        let secrets = Arc::new(MemoryStore::default());
        let plan = plan_with(
            Vec::new(),
            vec![conn(10, "srv", "s.example.com", None)],
            &[10],
        );
        let mut wizard = wizard_with(
            &ctx,
            secrets.clone(),
            plain_reader(plan),
            vec![PathBuf::from("/tmp/example.rdp")],
        );
        open_preview(&ctx, &mut wizard, &mut store);
        let Stage::Preview(preview) = &wizard.stage else {
            panic!("no preview");
        };
        assert!(!preview.save_passwords, "passwords are on by default");
        wizard.perform(Action::Import, &mut store);
        drive_until(&ctx, &mut wizard, &mut store, |w| is_stage(w, "result"));
        assert!(!wizard.is_busy());
        assert_eq!(store.connections().len(), 1);
        assert!(secrets
            .get(&SecretKey::Connection(ConnectionId::from_u128(10)))
            .expect("read secret")
            .is_none());
    }

    #[test]
    fn passwords_written_only_for_new_connections() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = store_with_existing(dir.path());
        let ctx = test_context();
        let secrets = Arc::new(MemoryStore::default());
        let plan = plan_with(
            Vec::new(),
            vec![conn(20, "fresh", "f.example.com", None)],
            &[20],
        );
        let mut wizard = wizard_with(
            &ctx,
            secrets.clone(),
            plain_reader(plan),
            vec![PathBuf::from("/tmp/example.rdp")],
        );
        open_preview(&ctx, &mut wizard, &mut store);
        if let Stage::Preview(preview) = &mut wizard.stage {
            preview.save_passwords = true;
        }
        wizard.perform(Action::Import, &mut store);
        drive_until(&ctx, &mut wizard, &mut store, |w| !w.is_busy());
        let stored = secrets
            .get(&SecretKey::Connection(ConnectionId::from_u128(20)))
            .expect("read secret");
        assert!(stored.is_some(), "the new connection got no password");
        let old = secrets
            .get(&SecretKey::Connection(ConnectionId::from_u128(1)))
            .expect("read secret");
        assert!(old.is_none(), "an existing connection got a password");
    }

    #[test]
    fn existing_password_is_never_overwritten() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = store_with_existing(dir.path());
        let ctx = test_context();
        let secrets = Arc::new(MemoryStore::default());
        let kept = SecretKey::Connection(ConnectionId::from_u128(1));
        secrets.set(&kept, &creds("keep-this")).expect("set secret");
        // The same id as the existing connection, without skipping: apply gives it a new id.
        let plan = plan_with(
            Vec::new(),
            vec![conn(1, "again", "old.example.com", None)],
            &[1],
        );
        let mut wizard = wizard_with(
            &ctx,
            secrets.clone(),
            plain_reader(plan),
            vec![PathBuf::from("/tmp/example.rdp")],
        );
        open_preview(&ctx, &mut wizard, &mut store);
        if let Stage::Preview(preview) = &mut wizard.stage {
            preview.save_passwords = true;
            preview.skip_existing = false;
        }
        wizard.perform(Action::Import, &mut store);
        drive_until(&ctx, &mut wizard, &mut store, |w| !w.is_busy());
        assert_eq!(store.connections().len(), 2);
        let still = secrets
            .get(&kept)
            .expect("read secret")
            .expect("the secret was deleted");
        assert_eq!(still.password.expose_secret(), "keep-this");

        // A secret already stored under the id of a new connection is kept as well.
        let dir2 = tempfile::tempdir().expect("temp dir");
        let mut store2 = empty_store(dir2.path());
        let secrets2 = Arc::new(MemoryStore::default());
        let orphan = SecretKey::Connection(ConnectionId::from_u128(30));
        secrets2.set(&orphan, &creds("orphan")).expect("set secret");
        let plan2 = plan_with(
            Vec::new(),
            vec![conn(30, "new", "n.example.com", None)],
            &[30],
        );
        let mut wizard2 = wizard_with(
            &ctx,
            secrets2.clone(),
            plain_reader(plan2),
            vec![PathBuf::from("/tmp/example.rdp")],
        );
        open_preview(&ctx, &mut wizard2, &mut store2);
        if let Stage::Preview(preview) = &mut wizard2.stage {
            preview.save_passwords = true;
        }
        wizard2.perform(Action::Import, &mut store2);
        drive_until(&ctx, &mut wizard2, &mut store2, |w| !w.is_busy());
        let kept2 = secrets2
            .get(&orphan)
            .expect("read secret")
            .expect("the secret was deleted");
        assert_eq!(kept2.password.expose_secret(), "orphan");
    }

    #[test]
    fn store_error_keeps_the_preview() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = empty_store(dir.path());
        let ctx = test_context();
        let plan = plan_with(
            Vec::new(),
            vec![conn(10, "srv", "s.example.com", None)],
            &[],
        );
        let mut wizard = wizard_with(
            &ctx,
            Arc::new(MemoryStore::default()),
            plain_reader(plan),
            vec![PathBuf::from("/tmp/example.rdp")],
        );
        open_preview(&ctx, &mut wizard, &mut store);
        if let Stage::Preview(preview) = &mut wizard.stage {
            // A folder that does not exist makes the store refuse the import.
            preview.under = Some(FolderId::from_u128(99));
        }
        wizard.perform(Action::Import, &mut store);
        let Stage::Preview(preview) = &wizard.stage else {
            panic!("the preview was lost");
        };
        assert!(preview.error.is_some(), "no error bar");
        assert_eq!(preview.plan.connections.len(), 1, "the plan was lost");
        assert!(store.connections().is_empty(), "a connection was written");
    }

    #[test]
    fn empty_plan_cannot_import() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = empty_store(dir.path());
        let ctx = test_context();
        let plan = plan_with(Vec::new(), Vec::new(), &[]);
        let mut wizard = wizard_with(
            &ctx,
            Arc::new(MemoryStore::default()),
            plain_reader(plan),
            vec![PathBuf::from("/tmp/empty.rdp")],
        );
        open_preview(&ctx, &mut wizard, &mut store);
        assert_eq!(wizard.primary_action(), None, "the import is possible");
        wizard.perform(Action::Import, &mut store);
        assert!(is_stage(&wizard, "preview"));
        assert!(store.connections().is_empty());
        assert!(store.folders().is_empty());
    }

    #[test]
    fn cancel_writes_nothing() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = empty_store(dir.path());
        let ctx = test_context();
        let secrets = Arc::new(MemoryStore::default());
        let plan = plan_with(
            vec![folder(1, "Ops", None)],
            vec![conn(10, "srv", "s.example.com", Some(1))],
            &[10],
        );
        let mut wizard = wizard_with(
            &ctx,
            secrets.clone(),
            plain_reader(plan),
            vec![PathBuf::from("/tmp/example.rdp")],
        );
        open_preview(&ctx, &mut wizard, &mut store);
        if let Stage::Preview(preview) = &mut wizard.stage {
            preview.save_passwords = true;
        }
        let outcome = wizard.perform(Action::Cancel, &mut store);
        assert!(matches!(outcome, Some(WizardOutcome::Cancel)));
        assert!(store.connections().is_empty());
        assert!(store.folders().is_empty());
        assert!(!wizard.is_busy());
        assert!(secrets
            .get(&SecretKey::Connection(ConnectionId::from_u128(10)))
            .expect("read secret")
            .is_none());
    }

    #[test]
    fn debug_and_errors_hold_no_secrets() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = empty_store(dir.path());
        let ctx = test_context();
        let plan = plan_with(
            Vec::new(),
            vec![conn(10, "srv", "s.example.com", None)],
            &[],
        );
        let mut wizard = wizard_with(
            &ctx,
            Arc::new(MemoryStore::default()),
            protected_reader(plan),
            vec![PathBuf::from("/tmp/example-confCons.xml")],
        );
        wizard.perform(Action::Choose, &mut store);
        drive_until(&ctx, &mut wizard, &mut store, |w| is_stage(w, "password"));
        wizard.password = "wrong-typed-secret".to_owned();
        assert!(!format!("{wizard:?}").contains("wrong-typed-secret"));
        wizard.perform(Action::Open, &mut store);
        drive_until(&ctx, &mut wizard, &mut store, |w| {
            matches!(w.stage, Stage::Password { wrong: true })
        });
        let shown = format!("{wizard:?}");
        assert!(!shown.contains("wrong-typed-secret"));
        assert!(!shown.contains(FILE_PASSWORD));
        let error = ImportError::WrongPassword.to_string();
        assert!(!error.contains(FILE_PASSWORD));
        assert!(!format!("{:?}", creds(FILE_PASSWORD)).contains(FILE_PASSWORD));
    }

    /// Draws `wizard` in a 560 x 480 window, twice, and returns the bounds of its buttons. The
    /// content between the title and the buttons scrolls, so only the buttons must be in view.
    fn bounds_in(
        ctx: &Context,
        wizard: &mut ImportWizard,
        store: &mut Store,
    ) -> Vec<egui::accesskit::Rect> {
        ctx.enable_accesskit();
        let mut rects = Vec::new();
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(560.0, 480.0),
                )),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                wizard.show(ui.ctx(), store);
            });
            output.textures_delta.clear();
            if let Some(update) = output.platform_output.accesskit_update {
                rects = update
                    .nodes
                    .iter()
                    .filter(|(_, node)| node.role() == egui::accesskit::Role::Button)
                    .filter_map(|(_, node)| node.bounds())
                    .collect();
            }
        }
        rects
    }

    #[test]
    fn wizard_fits_the_smallest_window() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = empty_store(dir.path());
        let ctx = test_context();
        let mut notes = Vec::new();
        for n in 0..6 {
            notes.push(format!(
                "Note {n}: a sentence that tells the user what was skipped."
            ));
        }
        let mut plan = plan_with(
            vec![folder(1, "Ops", None)],
            (0..40)
                .map(|n| conn(100 + n, &format!("srv{n}"), "s.example.com", Some(1)))
                .collect(),
            &[100],
        );
        plan.warnings = notes.clone();
        let mut wizard = wizard_with(
            &ctx,
            Arc::new(MemoryStore::default()),
            plain_reader(plan.clone()),
            vec![PathBuf::from("/tmp/example.rdp")],
        );
        let mut checked = Vec::new();
        wizard.stage = Stage::Choose;
        checked.push(bounds_in(&ctx, &mut wizard, &mut store));
        wizard.stage = Stage::Password { wrong: true };
        wizard.error = Some("The file could not be read.".to_owned());
        checked.push(bounds_in(&ctx, &mut wizard, &mut store));
        let mut preview = Preview::new(plan.clone(), vec![(None, "No folder".to_owned())]);
        preview.error = Some("The store refused the import: folder not found.".to_owned());
        wizard.stage = Stage::Preview(Box::new(preview));
        checked.push(bounds_in(&ctx, &mut wizard, &mut store));
        let mut empty_plan = plan_with(Vec::new(), Vec::new(), &[]);
        empty_plan.warnings = notes;
        wizard.stage = Stage::Preview(Box::new(Preview::new(empty_plan, Vec::new())));
        checked.push(bounds_in(&ctx, &mut wizard, &mut store));
        wizard.stage = Stage::Result(Box::new(Finished {
            summary: ImportSummary {
                connections: 40,
                folders: 1,
                ..Default::default()
            },
            saving: 0,
            report: None,
        }));
        checked.push(bounds_in(&ctx, &mut wizard, &mut store));
        for (step, rects) in checked.iter().enumerate() {
            assert!(!rects.is_empty(), "step {step} has no button");
            for rect in rects {
                assert!(
                    rect.x0 >= -1.0 && rect.y0 >= -1.0 && rect.x1 <= 561.0 && rect.y1 <= 481.0,
                    "step {step}: a button leaves the 560 x 480 window: {rect:?}"
                );
            }
        }
    }

    #[test]
    fn two_thousand_rows_draw_fast() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = empty_store(dir.path());
        let ctx = test_context();
        let folders: Vec<Folder> = (0..50u128)
            .map(|n| folder(n + 1, &format!("folder {n:02}"), None))
            .collect();
        let connections: Vec<Connection> = (0..2000u128)
            .map(|n| {
                conn(
                    1000 + n,
                    &format!("srv{n:04}"),
                    &format!("srv{n:04}.example.com"),
                    Some(n % 50 + 1),
                )
            })
            .collect();
        let plan = ImportPlan {
            folders,
            connections,
            ..Default::default()
        };
        let start = Instant::now();
        let rows = tree_rows(&plan.folders, &plan.connections);
        assert_eq!(rows.len(), 2050);
        assert!(
            start.elapsed() < Duration::from_millis(100),
            "the tree took {:?}",
            start.elapsed()
        );
        let mut wizard = wizard_with(
            &ctx,
            Arc::new(MemoryStore::default()),
            plain_reader(ImportPlan::default()),
            Vec::new(),
        );
        wizard.stage = Stage::Preview(Box::new(Preview::new(plan, Vec::new())));
        let mut best = Duration::MAX;
        for _ in 0..3 {
            let start = Instant::now();
            frame(&ctx, &mut wizard, &mut store, Vec::new());
            best = best.min(start.elapsed());
        }
        assert!(best < Duration::from_millis(500), "a frame took {best:?}");
    }

    /// The texts egui's undo history of the password field still holds.
    fn undo_history_texts(ctx: &Context, id: Id) -> Vec<String> {
        let Some(state) = TextEditState::load(ctx, id) else {
            return Vec::new();
        };
        let mut undoer = state.undoer();
        let current = (CCursorRange::one(CCursor::new(0)), String::new());
        let mut texts = Vec::new();
        for _ in 0..100 {
            match undoer.undo(&current) {
                Some((_, text)) => texts.push(text.clone()),
                None => break,
            }
        }
        texts
    }

    /// One frame at `time` seconds with `events`. egui saves undo states as time passes, so the
    /// undo test needs real timestamps.
    fn frame_at(
        ctx: &Context,
        wizard: &mut ImportWizard,
        store: &mut Store,
        events: Vec<egui::Event>,
        time: f64,
    ) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(560.0, 480.0),
            )),
            events,
            time: Some(time),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            wizard.show(ui.ctx(), store);
        });
        output.textures_delta.clear();
    }

    /// A widget of the last frame: its role, name, value and bounds.
    struct Drawn {
        role: egui::accesskit::Role,
        label: Option<String>,
        value: Option<String>,
        rect: egui::accesskit::Rect,
    }

    /// Draws `wizard` twice in a 560 x 480 window and returns every widget with bounds.
    fn drawn_in(ctx: &Context, wizard: &mut ImportWizard, store: &mut Store) -> Vec<Drawn> {
        ctx.enable_accesskit();
        let mut drawn = Vec::new();
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(560.0, 480.0),
                )),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                wizard.show(ui.ctx(), store);
            });
            output.textures_delta.clear();
            if let Some(update) = output.platform_output.accesskit_update {
                drawn = update
                    .nodes
                    .iter()
                    .filter_map(|(_, node)| {
                        Some(Drawn {
                            role: node.role(),
                            label: node.label().map(str::to_owned),
                            value: node.value().map(str::to_owned),
                            rect: node.bounds()?,
                        })
                    })
                    .collect();
            }
        }
        drawn
    }

    #[test]
    fn typed_password_leaves_no_undo_history() {
        const SECRET: &str = "typed-secret-42";
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = empty_store(dir.path());
        let ctx = test_context();
        let plan = plan_with(
            Vec::new(),
            vec![conn(10, "srv", "s.example.com", None)],
            &[],
        );
        let mut wizard = wizard_with(
            &ctx,
            Arc::new(MemoryStore::default()),
            protected_reader(plan),
            vec![PathBuf::from("/tmp/example-confCons.xml")],
        );
        wizard.perform(Action::Choose, &mut store);
        drive_until(&ctx, &mut wizard, &mut store, |w| is_stage(w, "password"));
        frame_at(&ctx, &mut wizard, &mut store, Vec::new(), 10.0);
        frame_at(
            &ctx,
            &mut wizard,
            &mut store,
            vec![egui::Event::Text(SECRET.to_owned())],
            20.0,
        );
        for time in [30.0, 40.0, 50.0, 60.0] {
            frame_at(&ctx, &mut wizard, &mut store, Vec::new(), time);
        }
        assert_eq!(wizard.password, SECRET, "the text did not reach the field");
        // Control: a plain password field with the same events does keep the text in its undo
        // history, so an empty history below is the work of the scrub, not of the input.
        let control = Context::default();
        let control_id = Id::unique("import-wizard-undo-control");
        let mut control_text = String::new();
        control.memory_mut(|m| m.request_focus(control_id));
        for (time, events) in [
            (10.0, Vec::new()),
            (20.0, vec![egui::Event::Text(SECRET.to_owned())]),
            (30.0, Vec::new()),
            (40.0, Vec::new()),
            (50.0, Vec::new()),
            (60.0, Vec::new()),
        ] {
            let input = egui::RawInput {
                events,
                time: Some(time),
                ..Default::default()
            };
            let mut output = control.run_ui(input, |ui| {
                ui.add(
                    TextEdit::singleline(&mut control_text)
                        .id(control_id)
                        .password(true),
                );
            });
            output.textures_delta.clear();
        }
        assert!(
            undo_history_texts(&control, control_id)
                .iter()
                .any(|text| text.contains(SECRET)),
            "the control field kept no undo history: the test would not catch a leak"
        );
        let undone = undo_history_texts(&ctx, password_id());
        assert!(
            undone.iter().all(|text| !text.contains(SECRET)),
            "the undo history holds the password"
        );
        wizard.perform(Action::Open, &mut store);
        assert!(
            TextEditState::load(&ctx, password_id()).is_none(),
            "the field state was kept after the password was taken"
        );
        assert!(wizard.password.is_empty(), "the field kept the password");
        assert!(
            wizard.password_capacity() >= PASSWORD_CAPACITY,
            "the field lost its capacity: {}",
            wizard.password_capacity()
        );
    }

    #[test]
    fn back_clears_password_and_wrong_state() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = empty_store(dir.path());
        let ctx = test_context();
        let plan = plan_with(
            Vec::new(),
            vec![conn(10, "srv", "s.example.com", None)],
            &[],
        );
        let mut wizard = wizard_with(
            &ctx,
            Arc::new(MemoryStore::default()),
            protected_reader(plan),
            vec![PathBuf::from("/tmp/example-confCons.xml")],
        );
        wizard.perform(Action::Choose, &mut store);
        drive_until(&ctx, &mut wizard, &mut store, |w| is_stage(w, "password"));
        frame(&ctx, &mut wizard, &mut store, Vec::new());
        frame(
            &ctx,
            &mut wizard,
            &mut store,
            vec![egui::Event::Text("typed-then-back".to_owned())],
        );
        assert!(!wizard.password.is_empty());
        let outcome = wizard.perform(Action::Back, &mut store);
        assert!(outcome.is_none(), "Back closed the dialog");
        assert!(
            is_stage(&wizard, "choose"),
            "Back did not return to the source step"
        );
        assert!(wizard.password.is_empty(), "Back kept the typed password");
        assert!(
            TextEditState::load(&ctx, password_id()).is_none(),
            "Back kept the field state"
        );
    }

    #[test]
    fn first_source_choice_has_the_focus() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = empty_store(dir.path());
        let ctx = test_context();
        let mut wizard = wizard_with(
            &ctx,
            Arc::new(MemoryStore::default()),
            plain_reader(ImportPlan::default()),
            Vec::new(),
        );
        for _ in 0..3 {
            frame(&ctx, &mut wizard, &mut store, Vec::new());
        }
        let focused = ctx.memory(|m| m.focused());
        assert!(focused.is_some(), "nothing has the focus");
        assert_eq!(focused, wizard.radio_ids.first().copied());
    }

    #[test]
    fn wait_and_poll_take_the_report_of_a_closed_dialog() {
        let ctx = test_context();
        let mut wizard = wizard_with(
            &ctx,
            Arc::new(MemoryStore::default()),
            plain_reader(ImportPlan::default()),
            Vec::new(),
        );
        // A job that has not ended: wait gives up after its timeout and the job stays busy.
        let (tx, rx) = mpsc::channel();
        wizard.passwords = Some((2, rx));
        wizard.stage = Stage::Result(Box::new(Finished {
            summary: ImportSummary::default(),
            saving: 2,
            report: None,
        }));
        wizard.wait(Duration::from_millis(10));
        assert!(wizard.is_busy(), "wait returned before the job ended");
        // The job ends while the dialog is closed; poll takes its report.
        wizard.open = false;
        tx.send(PasswordReport {
            saved: 2,
            failed: 0,
        })
        .expect("send report");
        wizard.poll();
        assert!(!wizard.is_busy(), "poll did not take the report");
        match &wizard.stage {
            Stage::Result(finished) => {
                assert_eq!(finished.summary.passwords, 2);
                assert_eq!(
                    finished.report,
                    Some(PasswordReport {
                        saved: 2,
                        failed: 0
                    })
                );
            }
            _ => panic!("the result step was lost"),
        }
        // A job whose thread vanished counts every password as failed.
        let (tx, rx) = mpsc::channel::<PasswordReport>();
        drop(tx);
        wizard.passwords = Some((3, rx));
        wizard.wait(Duration::from_secs(5));
        assert!(!wizard.is_busy());
    }

    #[test]
    fn counts_leave_out_zero_folders() {
        let two = plan_with(
            Vec::new(),
            vec![
                conn(10, "a", "a.example.com", None),
                conn(11, "b", "b.example.com", None),
            ],
            &[],
        );
        assert_eq!(Preview::new(two, Vec::new()).counts_text(), "2 connections");
        let one = plan_with(
            vec![folder(1, "Ops", None)],
            vec![conn(10, "a", "a.example.com", Some(1))],
            &[],
        );
        assert_eq!(
            Preview::new(one, Vec::new()).counts_text(),
            "1 connection in 1 folder"
        );
    }

    #[test]
    fn file_names_leave_out_the_folder() {
        let one = [PathBuf::from("/Users/example/exports/confCons.xml")];
        assert_eq!(file_text(&one).as_deref(), Some("File: confCons.xml"));
        let many: Vec<PathBuf> = (0..12)
            .map(|n| PathBuf::from(format!("/x/{n}.rdp")))
            .collect();
        assert_eq!(file_text(&many).as_deref(), Some("12 files"));
        assert_eq!(file_text(&[]), None);
    }

    #[test]
    fn long_names_stay_inside_the_window() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = empty_store(dir.path());
        let ctx = test_context();
        let long = "n".repeat(240);
        let host = "h".repeat(240);
        // Twelve levels of folders: deeper than the indent cap.
        let folders: Vec<Folder> = (1..=12u128)
            .map(|n| {
                folder(
                    n,
                    &format!("{long}{n}"),
                    if n == 1 { None } else { Some(n - 1) },
                )
            })
            .collect();
        let plan = plan_with(folders, vec![conn(100, &long, &host, Some(12))], &[]);
        let mut wizard = wizard_with(
            &ctx,
            Arc::new(MemoryStore::default()),
            plain_reader(ImportPlan::default()),
            Vec::new(),
        );
        wizard.stage = Stage::Preview(Box::new(Preview::new(plan, Vec::new())));
        // The folder rows are open in the tree only when they are reached; check the labels.
        let drawn = drawn_in(&ctx, &mut wizard, &mut store);
        let labels: Vec<&Drawn> = drawn
            .iter()
            .filter(|d| d.role == egui::accesskit::Role::Label)
            .collect();
        assert!(!labels.is_empty(), "the preview drew no label");
        for label in labels {
            assert!(
                label.rect.x0 >= -1.0 && label.rect.x1 <= 561.0,
                "a label is wider than the window: {:?}",
                label.rect
            );
        }
    }

    #[test]
    fn error_bar_is_above_the_buttons() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = empty_store(dir.path());
        let ctx = test_context();
        let plan = plan_with(
            Vec::new(),
            (0..30)
                .map(|n| conn(100 + n, &format!("srv{n}"), "s.example.com", None))
                .collect(),
            &[],
        );
        let mut preview = Preview::new(plan, Vec::new());
        preview.error = Some("The store refused the import: folder not found.".to_owned());
        let mut wizard = wizard_with(
            &ctx,
            Arc::new(MemoryStore::default()),
            plain_reader(ImportPlan::default()),
            Vec::new(),
        );
        wizard.stage = Stage::Preview(Box::new(preview));
        let drawn = drawn_in(&ctx, &mut wizard, &mut store);
        let bar = drawn
            .iter()
            .find(|d| d.value.as_deref().is_some_and(|v| v.starts_with("Error:")))
            .expect("no error bar");
        let cancel = drawn
            .iter()
            .find(|d| d.label.as_deref() == Some("Cancel"))
            .expect("no Cancel button");
        assert!(
            bar.rect.y1 <= cancel.rect.y0,
            "the error bar is below the buttons"
        );
        assert!(bar.rect.y1 <= 480.0, "the error bar is out of the window");
    }

    #[test]
    fn late_report_is_taken_once_and_only_with_failures() {
        let ctx = Context::default();
        let (mut wizard, gate) = ImportWizard::with_password_job_for_test(&ctx, 2);
        wizard.open = false;
        gate.finish(0, 2);
        wizard.poll();
        assert_eq!(
            wizard.take_late_failures().as_deref(),
            Some("2 passwords could not be saved. FerroLink will ask for them when you connect.")
        );
        assert_eq!(wizard.take_late_failures(), None, "the sentence came twice");

        let (mut silent, gate) = ImportWizard::with_password_job_for_test(&ctx, 1);
        silent.open = false;
        gate.finish(1, 0);
        silent.poll();
        assert_eq!(silent.take_late_failures(), None, "no failure, no sentence");
    }

    /// A credentials profile with a fixed id, for the count tests.
    fn profile(id: u128, name: &str) -> ferrolink_core::model::Profile {
        ferrolink_core::model::Profile {
            id: ferrolink_core::model::ProfileId::from_u128(id),
            name: name.to_owned(),
            settings: Default::default(),
            notes: String::new(),
        }
    }

    #[test]
    fn credentials_are_counted_in_the_preview() {
        let mut plan = plan_with(
            vec![folder(1, "Lab", None)],
            vec![conn(2, "a", "a", Some(1))],
            &[],
        );
        assert_eq!(
            Preview::new(plan.clone(), Vec::new()).counts_text(),
            "1 connection in 1 folder"
        );
        plan.profiles = vec![profile(7, "Admins")];
        assert_eq!(
            Preview::new(plan.clone(), Vec::new()).counts_text(),
            "1 connection in 1 folder, 1 credential"
        );
        plan.profiles.push(profile(8, "Ops"));
        assert!(Preview::new(plan, Vec::new())
            .counts_text()
            .ends_with(", 2 credentials"));
    }

    #[test]
    fn the_password_box_counts_connection_and_profile_passwords() {
        let mut plan = plan_with(Vec::new(), Vec::new(), &[]);
        assert_eq!(plan_password_count(&plan), 0, "no box without passwords");
        plan.profile_passwords = vec![(ferrolink_core::model::ProfileId::from_u128(7), creds("p"))];
        assert_eq!(plan_password_count(&plan), 1);
        plan.credentials = vec![(ConnectionId::from_u128(3), creds("c"))];
        assert_eq!(plan_password_count(&plan), 2);
    }

    #[test]
    fn credentials_created_are_in_the_result() {
        let one = ImportSummary {
            connections: 1,
            credentials: 1,
            ..Default::default()
        };
        assert_eq!(
            summary_text(&one),
            "Imported 1 connection. 1 credential created."
        );
        let many = ImportSummary {
            connections: 2,
            credentials: 3,
            ..Default::default()
        };
        assert_eq!(
            summary_text(&many),
            "Imported 2 connections. 3 credentials created."
        );
    }

    #[test]
    fn new_passwords_leave_out_ids_that_existed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = empty_store(dir.path());
        let old_conn = ConnectionId::from_u128(1);
        let new_conn = ConnectionId::from_u128(2);
        let old_profile = ferrolink_core::model::ProfileId::from_u128(5);
        let new_profile = ferrolink_core::model::ProfileId::from_u128(6);
        store
            .import_batch(
                Vec::new(),
                vec![
                    conn(1, "old", "old.example.com", None),
                    conn(2, "new", "new.example.com", None),
                ],
                vec![profile(6, "New"), profile(5, "Old")],
            )
            .expect("batch");
        let before: HashSet<ConnectionId> = HashSet::from([old_conn]);
        let profiles_before: HashSet<ProfileId> = HashSet::from([old_profile]);
        let writes = new_passwords(
            &before,
            &profiles_before,
            &store,
            vec![(old_conn, creds("x")), (new_conn, creds("y"))],
            vec![(old_profile, creds("x")), (new_profile, creds("z"))],
        );
        let keys: Vec<SecretKey> = writes.into_iter().map(|(k, _)| k).collect();
        assert_eq!(
            keys,
            vec![
                SecretKey::Connection(new_conn),
                SecretKey::Profile(new_profile)
            ]
        );
    }
}
