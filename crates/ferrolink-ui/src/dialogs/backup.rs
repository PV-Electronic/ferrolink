//! The "Backup and Restore" dialog.
//!
//! The file dialog, the keychain, the key derivation and the file itself are all used on a
//! background thread; only the store is changed on the UI thread. One job runs at a time, and
//! the dialog stays open until it has answered.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread;

use egui::{Button, Context, Id, Spinner, TextEdit, Ui};
use ferrolink_core::store::Store;
use ferrolink_import::backup::{
    self, BackupError, Contents, CredentialData, Opened, SecretsWritten, MIN_PASSWORD,
};
use ferrolink_secrets::SecretStore;
use secrecy::SecretString;
use zeroize::Zeroize;

use crate::widgets::{
    clear_undo_history, dialog, dialog_title, forget_field, muted_label, primary_button,
};

const WIDTH: f32 = 460.0;
const PASSWORD_CAPACITY: usize = 256;
const NO_THREAD: &str = "No thread is available.";

/// Which half of the dialog is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Mode {
    #[default]
    Backup,
    Restore,
}

/// A password field's text; wiped when it is taken or dropped.
struct Typed(String);

impl Default for Typed {
    fn default() -> Self {
        Self(String::with_capacity(PASSWORD_CAPACITY))
    }
}

impl Typed {
    fn take(&mut self) -> SecretString {
        let secret = SecretString::from(self.0.as_str().to_owned());
        self.0.zeroize();
        secret
    }
}

impl Drop for Typed {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

/// What a background job answers.
enum Answer {
    /// The file dialog was closed without a choice.
    Cancelled,
    /// A backup was written; the sentence says what is in it.
    Saved(String),
    /// A file to restore from was read.
    Loaded(PathBuf, Box<Opened>),
    /// The credentials were decrypted.
    Unlocked(Box<CredentialData>),
    /// The passwords of a restore were stored.
    Stored(SecretsWritten),
    /// The job failed; the sentence is for the user.
    Failed(String),
}

/// The file chosen for a restore and what of it is wanted.
struct Source {
    file: String,
    opened: Opened,
    connections: bool,
    credentials: bool,
}

/// The dialog's state.
pub struct BackupDialog {
    secrets: Arc<dyn SecretStore>,
    mode: Mode,
    contents: Contents,
    password: Typed,
    repeat: Typed,
    source: Option<Source>,
    replace: bool,
    job: Option<Receiver<Answer>>,
    /// The result of the last step.
    message: Option<String>,
    /// What the store change wrote, kept until the passwords are stored.
    restored: String,
}

impl fmt::Debug for BackupDialog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BackupDialog")
            .field("mode", &self.mode)
            .field("busy", &self.job.is_some())
            .finish_non_exhaustive()
    }
}

fn password_id() -> Id {
    Id::unique("backup-password")
}

fn repeat_id() -> Id {
    Id::unique("backup-repeat")
}

/// "1 connection", "2 connections".
fn count(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// Writes the whole file or leaves the old one.
fn write_file(path: &Path, text: &str) -> std::io::Result<()> {
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    fs::write(&temp, text)?;
    fs::rename(&temp, path).inspect_err(|_| {
        let _ = fs::remove_file(&temp);
    })
}

/// The name proposed for a new backup.
fn file_name() -> String {
    format!(
        "ferrolink-{}.{}",
        chrono::Local::now().format("%Y-%m-%d"),
        backup::EXTENSION
    )
}

impl BackupDialog {
    /// A dialog that reads and writes passwords in `secrets`.
    pub fn new(secrets: Arc<dyn SecretStore>) -> Self {
        Self {
            secrets,
            mode: Mode::default(),
            contents: Contents::default(),
            password: Typed::default(),
            repeat: Typed::default(),
            source: None,
            replace: false,
            job: None,
            message: None,
            restored: String::new(),
        }
    }

    /// Draws the dialog; returns false once it should close.
    pub fn show(&mut self, ctx: &Context, store: &mut Store) -> bool {
        self.poll(ctx, store);
        let modal = dialog(ctx, Id::unique("backup-dialog")).show(ctx, |ui| self.body(ui, store));
        let close = (modal.should_close() || modal.inner) && self.job.is_none();
        if close {
            forget_field(ctx, password_id());
            forget_field(ctx, repeat_id());
        }
        !close
    }

    /// Runs `work` on a thread and keeps the channel for its answer.
    fn start(&mut self, ctx: &Context, work: impl FnOnce() -> Answer + Send + 'static) {
        let (sender, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        let spawned = thread::Builder::new()
            .name("ferrolink-backup".to_owned())
            .spawn(move || {
                let _ = sender.send(work());
                ctx.request_repaint();
            });
        match spawned {
            Ok(_) => {
                self.job = Some(receiver);
                self.message = None;
            }
            Err(_) => self.message = Some(NO_THREAD.to_owned()),
        }
    }

    /// Takes the answer of the running job, if it is there.
    fn poll(&mut self, ctx: &Context, store: &mut Store) {
        let Some(job) = self.job.as_ref() else {
            return;
        };
        let answer = match job.try_recv() {
            Ok(answer) => answer,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Answer::Failed("The task stopped.".to_owned()),
        };
        self.job = None;
        match answer {
            Answer::Cancelled => {}
            Answer::Saved(sentence) => self.message = Some(sentence),
            Answer::Loaded(path, opened) => {
                self.source = Some(Source {
                    file: path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    connections: opened.connections.is_some(),
                    credentials: opened.has_credentials(),
                    opened: *opened,
                });
            }
            Answer::Unlocked(credentials) => self.apply(ctx, store, Some(*credentials)),
            Answer::Stored(done) => {
                let mut sentence = format!(
                    "Restored {}. Stored {}.",
                    self.restored,
                    count(done.written, "password")
                );
                if done.kept > 0 {
                    sentence.push_str(&format!(" Kept {} already saved.", done.kept));
                }
                if done.missing > 0 {
                    sentence.push_str(&format!(
                        " Skipped {} without a connection on this computer.",
                        done.missing
                    ));
                }
                self.message = Some(sentence);
                self.source = None;
            }
            Answer::Failed(sentence) => self.message = Some(sentence),
        }
    }

    /// Asks where to save and writes the backup.
    fn save(&mut self, ctx: &Context, store: &Store) {
        let contents = self.contents;
        let password = contents.credentials().then(|| self.password.take());
        self.repeat.0.zeroize();
        clear_undo_history(ctx, password_id());
        clear_undo_history(ctx, repeat_id());
        let snapshot = backup::snapshot(store);
        let secrets = Arc::clone(&self.secrets);
        let picked = rfd::AsyncFileDialog::new()
            .add_filter("FerroLink backup", &[backup::EXTENSION])
            .set_file_name(file_name())
            .save_file();
        self.start(ctx, move || {
            let Some(file) = pollster::block_on(picked) else {
                return Answer::Cancelled;
            };
            let created =
                match backup::create(snapshot, contents, password.as_ref(), secrets.as_ref()) {
                    Ok(created) => created,
                    Err(err) => return Answer::Failed(err.to_string()),
                };
            if let Err(err) = write_file(file.path(), &created.text) {
                return Answer::Failed(format!("The file could not be written: {err}"));
            }
            let mut parts = Vec::new();
            if contents.connections() {
                parts.push(count(created.connections, "connection"));
            }
            if contents.credentials() {
                parts.push(count(created.profiles, "credential"));
                parts.push(count(created.passwords, "password"));
            }
            Answer::Saved(format!("Saved: {}.", parts.join(", ")))
        });
    }

    /// Asks for a backup file and reads it.
    fn choose(&mut self, ctx: &Context) {
        self.source = None;
        let picked = rfd::AsyncFileDialog::new()
            .add_filter("FerroLink backup", &[backup::EXTENSION])
            .pick_file();
        self.start(ctx, move || {
            let Some(file) = pollster::block_on(picked) else {
                return Answer::Cancelled;
            };
            let path = file.path().to_path_buf();
            match fs::read_to_string(&path) {
                Ok(text) => match Opened::parse(&text) {
                    Ok(opened) => Answer::Loaded(path, Box::new(opened)),
                    Err(err) => Answer::Failed(err.to_string()),
                },
                Err(err) => Answer::Failed(format!("The file could not be read: {err}")),
            }
        });
    }

    /// The Restore button: decrypts first when credentials are wanted.
    fn restore(&mut self, ctx: &Context, store: &mut Store) {
        let Some(source) = self.source.as_ref() else {
            return;
        };
        if !source.credentials {
            self.apply(ctx, store, None);
            return;
        }
        let password = self.password.take();
        clear_undo_history(ctx, password_id());
        // The dialog keeps the file; the thread needs its own copy of the encrypted part.
        let opened = source.opened.clone();
        self.start(ctx, move || match opened.open_credentials(&password) {
            Ok(credentials) => Answer::Unlocked(Box::new(credentials)),
            Err(err) => Answer::Failed(err.to_string()),
        });
    }

    /// Changes the store and then stores the passwords.
    fn apply(&mut self, ctx: &Context, store: &mut Store, credentials: Option<CredentialData>) {
        let Some(source) = self.source.as_ref() else {
            return;
        };
        let connections = source
            .connections
            .then(|| source.opened.connections.clone())
            .flatten();
        let change = backup::store_change(connections, credentials.as_ref(), self.replace);
        let done = match store.restore(change) {
            Ok(done) => done,
            Err(err) => {
                tracing::warn!(error = %err, "could not restore into the store");
                self.message = Some(format!("Could not restore: {err}"));
                return;
            }
        };
        let mut parts = Vec::new();
        if source.connections {
            parts.push(count(done.connections, "connection"));
            parts.push(count(done.folders, "folder"));
        }
        if credentials.is_some() {
            parts.push(count(done.profiles, "credential"));
        }
        self.restored = parts.join(", ");
        let Some(credentials) = credentials else {
            self.message = Some(format!("Restored {}.", self.restored));
            self.source = None;
            return;
        };
        let owners = backup::owners(store);
        let replace = self.replace;
        let secrets = Arc::clone(&self.secrets);
        self.start(ctx, move || {
            let written: Result<SecretsWritten, BackupError> =
                backup::write_secrets(&credentials, &owners, replace, secrets.as_ref());
            match written {
                Ok(done) => Answer::Stored(done),
                Err(err) => Answer::Failed(err.to_string()),
            }
        });
    }

    /// Returns true when Close was pressed.
    fn body(&mut self, ui: &mut Ui, store: &mut Store) -> bool {
        ui.set_width(WIDTH.min(ui.ctx().content_rect().width() - 80.0));
        dialog_title(ui, "Backup and Restore");
        let idle = self.job.is_none();
        ui.add_enabled_ui(idle, |ui| {
            ui.horizontal(|ui| {
                for (mode, label) in [(Mode::Backup, "Back up"), (Mode::Restore, "Restore")] {
                    if ui.selectable_value(&mut self.mode, mode, label).changed() {
                        self.password.0.zeroize();
                        self.repeat.0.zeroize();
                        self.message = None;
                    }
                }
            });
            ui.separator();
            match self.mode {
                Mode::Backup => self.backup_part(ui, store),
                Mode::Restore => self.restore_part(ui, store),
            }
        });
        if let Some(message) = &self.message {
            ui.add_space(6.0);
            ui.label(message);
        }
        ui.add_space(8.0);
        let mut close = false;
        ui.horizontal(|ui| {
            close = ui.add_enabled(idle, Button::new("Close")).clicked();
            if !idle {
                ui.add(Spinner::new());
                muted_label(ui, "Working\u{2026}");
            }
        });
        close
    }

    fn backup_part(&mut self, ui: &mut Ui, store: &Store) {
        ui.radio_value(
            &mut self.contents,
            Contents::Connections,
            "Connections only",
        );
        ui.radio_value(
            &mut self.contents,
            Contents::Credentials,
            "Credentials only",
        );
        ui.radio_value(
            &mut self.contents,
            Contents::Both,
            "Connections and credentials",
        );
        ui.add_space(6.0);
        let mut ready = true;
        if self.contents.credentials() {
            password_field(ui, "Backup password:", password_id(), &mut self.password);
            password_field(ui, "Repeat password:", repeat_id(), &mut self.repeat);
            muted_label(
                ui,
                &format!(
                    "Credentials are encrypted. At least {MIN_PASSWORD} characters; \
                     without the password they cannot be restored."
                ),
            );
            ready =
                self.password.0.chars().count() >= MIN_PASSWORD && self.password.0 == self.repeat.0;
        }
        if self.contents.connections() {
            muted_label(ui, "Host and user names of connections stay readable.");
        }
        ui.add_space(8.0);
        ui.add_enabled_ui(ready, |ui| {
            if primary_button(ui, "Save Backup\u{2026}").clicked() {
                self.save(ui.ctx(), store);
            }
        });
    }

    fn restore_part(&mut self, ui: &mut Ui, store: &mut Store) {
        if ui.button("Choose File\u{2026}").clicked() {
            self.choose(ui.ctx());
        }
        let Some(source) = self.source.as_mut() else {
            return;
        };
        ui.add_space(6.0);
        ui.label(&source.file);
        let present = source.opened.connections.as_ref();
        if let Some(data) = present {
            let label = format!(
                "Connections ({})",
                count(data.connections.len(), "connection")
            );
            ui.checkbox(&mut source.connections, label);
        }
        if source.opened.has_credentials() {
            ui.checkbox(&mut source.credentials, "Credentials (encrypted)");
        }
        ui.checkbox(&mut self.replace, "Replace entries that already exist");
        let wanted = source.connections || source.credentials;
        let needs_password = source.credentials;
        if needs_password {
            password_field(ui, "Backup password:", password_id(), &mut self.password);
        }
        ui.add_space(8.0);
        let ready = wanted && !(needs_password && self.password.0.is_empty());
        ui.add_enabled_ui(ready, |ui| {
            if primary_button(ui, "Restore").clicked() {
                self.restore(ui.ctx(), store);
            }
        });
    }
}

fn password_field(ui: &mut Ui, label: &str, id: Id, value: &mut Typed) {
    ui.horizontal(|ui| {
        let label = ui.label(label);
        ui.add(TextEdit::singleline(&mut value.0).password(true).id(id))
            .labelled_by(label.id);
    });
}

#[cfg(test)]
mod tests {
    use ferrolink_core::model::Connection;
    use ferrolink_core::store::StorePaths;
    use ferrolink_secrets::MemoryStore;

    use super::*;

    #[test]
    fn a_restore_without_credentials_changes_the_store_and_says_so() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut source = Store::open(StorePaths::in_dir(&dir.path().join("a"))).expect("store");
        source
            .upsert_connection(Connection::new("alpha.example"))
            .expect("save");
        let secrets = MemoryStore::default();
        let created = backup::create(
            backup::snapshot(&source),
            Contents::Connections,
            None,
            &secrets,
        )
        .expect("create");
        let path = dir.path().join("x.flbackup");
        write_file(&path, &created.text).expect("write");
        let opened = Opened::parse(&fs::read_to_string(&path).expect("read")).expect("parse");

        let ctx = Context::default();
        let mut store = Store::open(StorePaths::in_dir(&dir.path().join("b"))).expect("store");
        let mut dialog = BackupDialog::new(Arc::new(MemoryStore::default()));
        dialog.source = Some(Source {
            file: "x.flbackup".to_owned(),
            connections: true,
            credentials: false,
            opened,
        });
        dialog.restore(&ctx, &mut store);
        assert_eq!(store.connections().len(), 1);
        assert_eq!(
            dialog.message.as_deref(),
            Some("Restored 1 connection, 0 folders.")
        );
    }

    #[test]
    fn counts_are_singular_and_plural() {
        assert_eq!(count(1, "password"), "1 password");
        assert_eq!(count(2, "password"), "2 passwords");
    }
}
