//! Credentials window: the list of saved credentials and the add, edit and delete actions.
//!
//! The window is one of three views: the list, the credential form, or the delete question. The
//! store is written on the UI thread (as every store write is); the keychain work runs in
//! `launcher::credential_jobs`. The pure texts and rules are at the top and tested below.

use egui::{Align, Context, Grid, Id, Layout, RichText, ScrollArea, Ui};
use ferrolink_core::model::{Profile, ProfileId};
use ferrolink_core::store::{ProfileUsage, Store, StoreError};

use super::connection_form::enter_pressed;
use super::credential_form::{CredentialForm, FormStep, Submit};
use crate::launcher::credential_jobs::{CredentialJobs, Tag, Work, WorkError};
use crate::launcher::secrets::DELETE_FAILED;
use crate::widgets::{
    destructive_button, dialog, dialog_title, muted_label, primary_button, ToastQueue,
};

/// Width of the list in points.
const LIST_WIDTH: f32 = 620.0;

/// Height of the list before it scrolls, in points.
const LIST_HEIGHT: f32 = 300.0;

/// Width of the delete question in points.
const QUESTION_WIDTH: f32 = 400.0;

/// Shown in the list when there is no credential yet.
const EMPTY_TEXT: &str = "No credentials yet. Add one and assign it to a folder or a connection.";

/// Whether the credentials window can open: it writes to the store, so a store opened read-only
/// for `/public` mode does not offer it.
pub fn credentials_available(store: &Store) -> bool {
    !store.is_read_only()
}

/// "DOMAIN\user" when there is a domain, else the user name alone.
pub fn account_text(profile: &Profile) -> String {
    let user = profile.settings.username.as_deref().unwrap_or_default();
    match profile.settings.domain.as_deref() {
        Some(domain) if !domain.is_empty() => format!("{domain}\\{user}"),
        _ => user.to_owned(),
    }
}

/// The first line of the notes, without surrounding space.
pub fn first_line(notes: &str) -> &str {
    notes.lines().next().unwrap_or_default().trim()
}

/// "Not used", or "Used by 2 folders, 1 connection" with the words that follow the counts.
pub fn usage_text(usage: ProfileUsage) -> String {
    if usage.folders == 0 && usage.connections == 0 {
        return "Not used".to_owned();
    }
    format!(
        "Used by {}, {}",
        count_text(usage.folders, "folder", "folders"),
        count_text(usage.connections, "connection", "connections")
    )
}

/// "1 folder", "2 folders".
pub(crate) fn count_text(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

/// The credentials, sorted by name ignoring case.
fn sorted_rows(store: &Store) -> Vec<&Profile> {
    let mut rows: Vec<&Profile> = store.profiles().iter().collect();
    rows.sort_by_cached_key(|p| (p.name.trim().to_lowercase(), p.id));
    rows
}

/// Removes the credential from the store: it is unassigned from every folder and connection.
/// Returns the keychain work that removes its password; the caller starts it.
pub fn remove_credential(store: &mut Store, id: ProfileId) -> Result<Work, StoreError> {
    store.delete_profile(id)?;
    Ok(Work::Remove(id))
}

/// What the user chose in the list.
enum ListChoice {
    Close,
    New,
    Edit(ProfileId),
    Delete(ProfileId),
}

/// The view that is showing.
enum Stage {
    List,
    Form(Box<CredentialForm>),
    Delete(ProfileId),
}

/// The credentials window. Create it with `new`, then call `show` every frame until it returns
/// false.
pub struct CredentialsWindow {
    stage: Stage,
    /// The row the user picked; Edit and Delete act on it.
    selected: Option<ProfileId>,
}

impl Default for CredentialsWindow {
    fn default() -> Self {
        Self::new()
    }
}

impl CredentialsWindow {
    /// The window showing the list.
    pub fn new() -> Self {
        Self {
            stage: Stage::List,
            selected: None,
        }
    }

    /// Draws the current view. Returns false once the window has closed.
    pub fn show(
        &mut self,
        ctx: &Context,
        store: &mut Store,
        jobs: &mut CredentialJobs,
        toasts: &mut ToastQueue,
    ) -> bool {
        match self.stage {
            Stage::Form(_) => {
                self.show_form(ctx, store, jobs);
                true
            }
            Stage::Delete(id) => self.show_delete(ctx, store, jobs, toasts, id),
            Stage::List => self.show_list(ctx, store),
        }
    }

    /// The selected credential, if it still exists.
    fn selected_id(&self, store: &Store) -> Option<ProfileId> {
        self.selected
            .filter(|id| store.profiles().iter().any(|p| p.id == *id))
    }

    fn show_list(&mut self, ctx: &Context, store: &mut Store) -> bool {
        let modal =
            dialog(ctx, Id::unique("credentials-list")).show(ctx, |ui| self.list_body(ui, store));
        let closing = modal.should_close();
        let choice = modal.inner.or_else(|| closing.then_some(ListChoice::Close));
        match choice {
            None => true,
            Some(ListChoice::Close) => false,
            Some(ListChoice::New) => {
                self.stage = Stage::Form(Box::default());
                true
            }
            Some(ListChoice::Edit(id)) => {
                if let Some(profile) = store.profiles().iter().find(|p| p.id == id) {
                    self.stage = Stage::Form(Box::new(CredentialForm::edit(profile)));
                }
                true
            }
            Some(ListChoice::Delete(id)) => {
                self.stage = Stage::Delete(id);
                true
            }
        }
    }

    fn list_body(&mut self, ui: &mut Ui, store: &Store) -> Option<ListChoice> {
        ui.set_width(LIST_WIDTH.min(ui.ctx().content_rect().width() - 80.0));
        dialog_title(ui, "Credentials");
        let rows = sorted_rows(store);
        if rows.is_empty() {
            muted_label(ui, EMPTY_TEXT);
        } else {
            ScrollArea::vertical()
                .max_height(LIST_HEIGHT)
                .auto_shrink([false, true])
                .show(ui, |ui| self.rows_ui(ui, store, &rows));
        }
        ui.add_space(8.0);
        self.buttons(ui, store)
    }

    /// One row per credential: name, account, first line of the notes, usage.
    fn rows_ui(&mut self, ui: &mut Ui, store: &Store, rows: &[&Profile]) {
        Grid::new("credential-rows")
            .num_columns(4)
            .spacing([16.0, 6.0])
            .striped(true)
            .show(ui, |ui| {
                for profile in rows {
                    let selected = self.selected == Some(profile.id);
                    if ui
                        .selectable_label(selected, profile.name.as_str())
                        .clicked()
                    {
                        self.selected = Some(profile.id);
                    }
                    muted_label(ui, &account_text(profile));
                    muted_label(ui, first_line(&profile.notes));
                    muted_label(ui, &usage_text(store.profile_usage(profile.id)));
                    ui.end_row();
                }
            });
    }

    /// New, Edit, Delete on the left; Close on the right. Edit and Delete need a selection.
    fn buttons(&mut self, ui: &mut Ui, store: &Store) -> Option<ListChoice> {
        let selected = self.selected_id(store);
        let mut choice = None;
        ui.horizontal(|ui| {
            if ui.button("New Credential\u{2026}").clicked() {
                choice = Some(ListChoice::New);
            }
            ui.add_enabled_ui(selected.is_some(), |ui| {
                if ui.button("Edit\u{2026}").clicked() {
                    choice = selected.map(ListChoice::Edit);
                }
                if destructive_button(ui, "Delete").clicked() {
                    choice = selected.map(ListChoice::Delete);
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary_button(ui, "Close").clicked() {
                    choice = Some(ListChoice::Close);
                }
            });
        });
        choice
    }

    /// Draws the form and acts on its step.
    fn show_form(&mut self, ctx: &Context, store: &mut Store, jobs: &mut CredentialJobs) {
        let Stage::Form(form) = &mut self.stage else {
            return;
        };
        let step = form.show(ctx, store);
        match step {
            None => {}
            Some(FormStep::Cancel) => self.stage = Stage::List,
            Some(FormStep::Submit(submit)) => self.submit(*submit, store, jobs),
        }
    }

    /// Writes the password first (on a thread) and the store after it; without a keychain
    /// change only the store is written.
    fn submit(&mut self, submit: Submit, store: &mut Store, jobs: &mut CredentialJobs) {
        let Submit { profile, work } = submit;
        match work {
            Some(work) => {
                if let Stage::Form(form) = &mut self.stage {
                    if jobs.start(Tag::Save, work) {
                        form.begin_save(profile);
                    } else {
                        form.fail(
                            "Could not save the password: no thread could be started".to_owned(),
                        );
                    }
                }
            }
            None => {
                let id = profile.id;
                match store.upsert_profile(profile) {
                    Ok(()) => self.close_form(id),
                    Err(err) => self.fail_form(format!("Could not save: {err}")),
                }
            }
        }
    }

    /// Back to the list, with the saved credential selected.
    fn close_form(&mut self, id: ProfileId) {
        self.selected = Some(id);
        self.stage = Stage::List;
    }

    fn fail_form(&mut self, message: String) {
        if let Stage::Form(form) = &mut self.stage {
            form.fail(message);
        }
    }

    /// The keychain answered a save from the form. On success the store gets the credential; a
    /// new credential whose store write fails loses its password again.
    pub fn save_done(
        &mut self,
        result: Result<(), WorkError>,
        store: &mut Store,
        jobs: &mut CredentialJobs,
    ) {
        let Stage::Form(form) = &mut self.stage else {
            return;
        };
        let is_new = form.is_new();
        let Some(profile) = form.take_pending() else {
            return;
        };
        match result {
            Ok(()) => self.store_saved(profile, is_new, store, jobs),
            Err(WorkError::NoStoredPassword) => self.fail_form("Enter the password.".to_owned()),
            Err(WorkError::Secret(err)) => {
                self.fail_form(format!("Could not save the password: {err}"));
            }
        }
    }

    /// Writes the store after the password is saved.
    fn store_saved(
        &mut self,
        profile: Profile,
        is_new: bool,
        store: &mut Store,
        jobs: &mut CredentialJobs,
    ) {
        let id = profile.id;
        match store.upsert_profile(profile) {
            Ok(()) => self.close_form(id),
            Err(err) => {
                if is_new && !jobs.start(Tag::Cleanup, Work::Remove(id)) {
                    tracing::warn!(
                        "could not remove the password of a credential that was not saved"
                    );
                }
                self.fail_form(format!("Could not save: {err}"));
            }
        }
    }

    /// Draws the delete question for `id`; a credential that has gone closes it.
    fn show_delete(
        &mut self,
        ctx: &Context,
        store: &mut Store,
        jobs: &mut CredentialJobs,
        toasts: &mut ToastQueue,
        id: ProfileId,
    ) -> bool {
        let Some(name) = store
            .profiles()
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.name.clone())
        else {
            self.stage = Stage::List;
            return true;
        };
        let usage = store.profile_usage(id);
        let modal = dialog(ctx, Id::unique("credential-delete"))
            .show(ctx, |ui| delete_body(ui, &name, usage));
        let closing = modal.should_close();
        match modal.inner.or_else(|| closing.then_some(false)) {
            None => {}
            Some(false) => self.stage = Stage::List,
            Some(true) => {
                self.delete(id, store, jobs, toasts);
                self.stage = Stage::List;
            }
        }
        true
    }

    /// Removes the credential from the store and its password on a thread.
    fn delete(
        &mut self,
        id: ProfileId,
        store: &mut Store,
        jobs: &mut CredentialJobs,
        toasts: &mut ToastQueue,
    ) {
        match remove_credential(store, id) {
            Ok(work) => {
                if !jobs.start(Tag::Delete, work) {
                    toasts.push(DELETE_FAILED, None);
                }
                if self.selected == Some(id) {
                    self.selected = None;
                }
            }
            Err(err) => {
                tracing::warn!(error = %err, "could not delete the credential");
                toasts.push(format!("Could not delete: {err}"), None);
            }
        }
    }
}

/// The delete question: the name, the usage, and Cancel as the default answer. Returns true for
/// Delete and false for Cancel.
fn delete_body(ui: &mut Ui, name: &str, usage: ProfileUsage) -> Option<bool> {
    let enter = enter_pressed(ui);
    ui.set_width(QUESTION_WIDTH);
    dialog_title(
        ui,
        RichText::new(format!("Delete the credential \u{201c}{name}\u{201d}?")),
    );
    muted_label(ui, &usage_text(usage));
    if usage.folders + usage.connections > 0 {
        muted_label(
            ui,
            "Those folders and connections then inherit their sign-in.",
        );
    }
    ui.add_space(8.0);
    let choice = ui
        .with_layout(Layout::right_to_left(Align::Center), |ui| {
            let mut choice = None;
            if destructive_button(ui, "Delete").clicked() {
                choice = Some(true);
            }
            if ui.button("Cancel").clicked() {
                choice = Some(false);
            }
            choice
        })
        .inner;
    choice.or(enter.then_some(false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launcher::credential_jobs::run_work;
    use ferrolink_core::model::{Connection, Folder, FolderId};
    use ferrolink_core::store::StorePaths;
    use ferrolink_secrets::{Credentials, MemoryStore, SecretKey, SecretStore};
    use secrecy::{ExposeSecret, SecretString};

    fn profile(id: u128, name: &str) -> Profile {
        let mut p = Profile {
            id: ProfileId::from_u128(id),
            name: name.to_owned(),
            settings: Default::default(),
            notes: String::new(),
        };
        p.settings.username = Some("alice".to_owned());
        p.settings.domain = Some("CORP".to_owned());
        p
    }

    fn open_store(dir: &std::path::Path) -> Store {
        Store::open(StorePaths::in_dir(dir)).expect("open temp store")
    }

    #[test]
    fn usage_text_counts_and_plurals() {
        let usage = |folders, connections| ProfileUsage {
            folders,
            connections,
        };
        assert_eq!(usage_text(usage(0, 0)), "Not used");
        assert_eq!(usage_text(usage(1, 1)), "Used by 1 folder, 1 connection");
        assert_eq!(usage_text(usage(2, 0)), "Used by 2 folders, 0 connections");
        assert_eq!(usage_text(usage(0, 3)), "Used by 0 folders, 3 connections");
    }

    #[test]
    fn account_and_notes_texts() {
        let mut p = profile(1, "Ops");
        assert_eq!(account_text(&p), "CORP\\alice");
        p.settings.domain = None;
        assert_eq!(account_text(&p), "alice");
        assert_eq!(first_line("  first \nsecond"), "first");
        assert_eq!(first_line(""), "");
    }

    #[test]
    fn rows_are_sorted_ignoring_case() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = open_store(dir.path());
        store.upsert_profile(profile(1, "beta")).expect("save");
        store.upsert_profile(profile(2, "Alpha")).expect("save");
        let names: Vec<&str> = sorted_rows(&store)
            .iter()
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(names, ["Alpha", "beta"]);
    }

    #[test]
    fn credentials_entry_hidden_in_public_mode() {
        let dir = tempfile::tempdir().expect("temp dir");
        let normal = open_store(dir.path());
        assert!(credentials_available(&normal));
        let public_dir = tempfile::tempdir().expect("temp dir");
        let public = Store::open_read_only(StorePaths::in_dir(public_dir.path()))
            .expect("open read-only store");
        assert!(!credentials_available(&public));
    }

    #[test]
    fn delete_unassigns_and_removes_secret() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = open_store(dir.path());
        let doomed = profile(5, "Doomed");
        store
            .upsert_profile(doomed.clone())
            .expect("save credential");
        let mut conn = Connection::new("host.example");
        conn.profile = Some(doomed.id);
        let conn_id = conn.id;
        store.upsert_connection(conn).expect("save connection");
        let folder = Folder {
            id: FolderId::from_u128(50),
            name: "Office".to_owned(),
            parent: None,
            settings: Default::default(),
            profile: Some(doomed.id),
        };
        store.upsert_folder(folder.clone()).expect("save folder");
        let secrets = MemoryStore::default();
        let creds =
            Credentials::from_input("CORP\\alice", None, SecretString::from("pw".to_owned()));
        secrets
            .set(&SecretKey::Profile(doomed.id), &creds)
            .expect("seed");

        let work = remove_credential(&mut store, doomed.id).expect("delete");
        assert!(run_work(&secrets, work).is_ok());

        assert!(store.profiles().iter().all(|p| p.id != doomed.id));
        assert_eq!(store.get(conn_id).and_then(|c| c.profile), None);
        assert_eq!(store.folder(folder.id).and_then(|f| f.profile), None);
        assert!(secrets
            .get(&SecretKey::Profile(doomed.id))
            .expect("read")
            .is_none());
    }

    #[test]
    fn failing_secret_store_leaves_store_unchanged() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = open_store(dir.path());
        let mut form = CredentialForm::new();
        let submit = form_submit(&mut form, &store, "Ops", "CORP\\alice", "pw-typed");
        let work = submit.work.expect("a new credential writes its password");
        let failing = FailingSecrets;
        let result = run_work(&failing, work);
        assert!(result.is_err());
        let mut window = CredentialsWindow {
            stage: Stage::Form(Box::new(form)),
            selected: None,
        };
        let mut jobs = CredentialJobs::new(std::sync::Arc::new(FailingSecrets), Context::default());
        // Stage the reply: the form is waiting for the keychain.
        if let Stage::Form(form) = &mut window.stage {
            form.begin_save(submit.profile);
        }
        window.save_done(result, &mut store, &mut jobs);
        assert!(store.profiles().is_empty(), "a credential was saved");
        match &window.stage {
            Stage::Form(form) => {
                assert!(form.errors_text().contains("Could not save the password"))
            }
            _ => panic!("the form closed on a keychain error"),
        }
    }

    #[test]
    fn saved_password_then_store_writes_credential() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = open_store(dir.path());
        let secrets = MemoryStore::default();
        let mut form = CredentialForm::new();
        let submit = form_submit(&mut form, &store, "Ops", "CORP\\alice", "pw-typed");
        let id = submit.profile.id;
        let work = submit.work.expect("a new credential writes its password");
        assert!(run_work(&secrets, work).is_ok());
        let mut window = CredentialsWindow {
            stage: Stage::Form(Box::new(form)),
            selected: None,
        };
        if let Stage::Form(form) = &mut window.stage {
            form.begin_save(submit.profile);
        }
        let mut jobs = CredentialJobs::new(
            std::sync::Arc::new(MemoryStore::default()),
            Context::default(),
        );
        window.save_done(Ok(()), &mut store, &mut jobs);
        assert_eq!(store.profiles().len(), 1);
        assert_eq!(store.profiles()[0].name, "Ops");
        assert!(matches!(window.stage, Stage::List));
        assert_eq!(window.selected, Some(id));
        let stored = secrets
            .get(&SecretKey::Profile(id))
            .expect("read")
            .expect("present");
        assert_eq!(stored.username, "alice");
        assert_eq!(stored.password.expose_secret(), "pw-typed");
    }

    #[test]
    fn missing_stored_password_asks_for_it() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = open_store(dir.path());
        let mut form = CredentialForm::new();
        let submit = form_submit(&mut form, &store, "Ops", "CORP\\alice", "pw");
        assert!(matches!(submit.work, Some(Work::Write { .. })));
        let mut window = CredentialsWindow {
            stage: Stage::Form(Box::new(form)),
            selected: None,
        };
        if let Stage::Form(form) = &mut window.stage {
            form.begin_save(submit.profile);
        }
        let mut jobs = CredentialJobs::new(
            std::sync::Arc::new(MemoryStore::default()),
            Context::default(),
        );
        window.save_done(Err(WorkError::NoStoredPassword), &mut store, &mut jobs);
        assert!(store.profiles().is_empty());
        match &window.stage {
            Stage::Form(form) => assert_eq!(form.errors_text(), "Enter the password."),
            _ => panic!("the form closed"),
        }
    }

    /// Fills a new form with a name and user and a typed password, and returns its submit.
    fn form_submit(
        form: &mut CredentialForm,
        store: &Store,
        name: &str,
        user: &str,
        password: &str,
    ) -> Submit {
        form.fill(name, user, password);
        match form.prepare(store) {
            Ok(submit) => submit,
            Err(errors) => panic!("the form is invalid: {errors:?}"),
        }
    }

    /// A keychain that always fails.
    struct FailingSecrets;

    impl SecretStore for FailingSecrets {
        fn get(
            &self,
            _key: &SecretKey,
        ) -> Result<Option<Credentials>, ferrolink_secrets::SecretError> {
            Err(ferrolink_secrets::SecretError::Backend("denied".to_owned()))
        }
        fn set(
            &self,
            _key: &SecretKey,
            _creds: &Credentials,
        ) -> Result<(), ferrolink_secrets::SecretError> {
            Err(ferrolink_secrets::SecretError::Backend("denied".to_owned()))
        }
        fn delete(&self, _key: &SecretKey) -> Result<(), ferrolink_secrets::SecretError> {
            Err(ferrolink_secrets::SecretError::Backend("denied".to_owned()))
        }
    }
}
