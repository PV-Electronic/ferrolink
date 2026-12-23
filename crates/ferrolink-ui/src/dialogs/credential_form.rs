//! Credential form: the dialog that adds a credential or edits one.
//!
//! The rules (what is required, what a save writes, which keychain work it needs first) are pure
//! functions at the top of this file and are tested below. The password is typed into a `String`
//! only: on submit it is copied into a `SecretString` and the field is zeroized, as in the sign-in
//! prompt. The password is never shown: an edit leaves the field empty, with "Unchanged" as hint.

use egui::{Context, Grid, Id, Key, Modifiers, TextEdit, Ui};
use ferrolink_core::model::{ConnectionSettings, Profile, ProfileId};
use ferrolink_core::store::Store;
use ferrolink_secrets::Credentials;
use secrecy::SecretString;
use uuid::Uuid;
use zeroize::Zeroize;

use super::connection_form::{close_step, dialog_buttons, CloseStep, DialogAction};
use crate::launcher::credential_jobs::Work;
use crate::widgets::{clear_undo_history, dialog, dialog_title, forget_field, inline_bar, BarKind};

/// Width of the dialog in points.
const DIALOG_WIDTH: f32 = 460.0;

/// Width of the single-line fields in points.
const FIELD_WIDTH: f32 = 280.0;

/// Hint of the password field of an edit: the stored password stays.
const UNCHANGED_HINT: &str = "Unchanged";

/// Identity of the text fields, so that Enter can tell which field has the keyboard.
const NAME_FIELD: &str = "credential-name";
const NOTES_FIELD: &str = "credential-notes";
const PASSWORD_FIELD: &str = "credential-password";

/// The text the user typed, except the password.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fields {
    /// Display name.
    pub name: String,
    /// User name, as typed (may carry `DOMAIN\` or `@domain`).
    pub user: String,
    /// Domain, as typed.
    pub domain: String,
    /// Free-form notes.
    pub notes: String,
}

/// What the rules look at when a form is saved.
pub struct Entry<'a> {
    /// The name as typed.
    pub name: &'a str,
    /// The user name after `Credentials::from_input` split off a domain.
    pub username: &'a str,
    /// Whether a password was typed.
    pub password_typed: bool,
    /// Whether the credential is new (a new one needs a password).
    pub is_new: bool,
}

/// What a valid form saves: the credential, and the keychain work to do first, if any.
pub struct Submit {
    /// The credential as the store should hold it.
    pub profile: Profile,
    /// The keychain change; `None` when only the store changes.
    pub work: Option<Work>,
}

/// The form's answer once the user has chosen.
pub enum FormStep {
    /// Closed without saving.
    Cancel,
    /// Save: the window runs the keychain work and then the store write.
    Submit(Box<Submit>),
}

/// The rules a save must meet. Returns the messages; an empty list means the save may go on.
pub fn validate(entry: &Entry, profiles: &[Profile], own: Option<ProfileId>) -> Vec<String> {
    let mut errors = Vec::new();
    let name = entry.name.trim();
    if name.is_empty() {
        errors.push("Enter a name.".to_owned());
    } else if name_taken(profiles, name, own) {
        errors.push("A credential with this name exists already.".to_owned());
    }
    if entry.username.trim().is_empty() {
        errors.push("Enter a user name.".to_owned());
    }
    if entry.is_new && !entry.password_typed {
        errors.push("Enter the password.".to_owned());
    }
    errors
}

/// Whether another credential already has this name, ignoring case.
fn name_taken(profiles: &[Profile], name: &str, own: Option<ProfileId>) -> bool {
    let wanted = name.to_lowercase();
    profiles
        .iter()
        .any(|p| Some(p.id) != own && p.name.trim().to_lowercase() == wanted)
}

/// The credential a valid form saves. `creds` holds the user name and domain split from the
/// input; its password is the typed one, or empty when none was typed. Only the user name and
/// domain of `settings` change; the other settings of a stored credential are kept.
pub fn plan_save(
    stored: Option<&Profile>,
    fields: &Fields,
    creds: Credentials,
    typed: bool,
) -> Submit {
    let id = stored.map_or_else(Uuid::new_v4, |p| p.id);
    let mut profile = stored.cloned().unwrap_or_else(|| Profile {
        id,
        name: String::new(),
        settings: ConnectionSettings::default(),
        notes: String::new(),
    });
    profile.name = fields.name.trim().to_owned();
    profile.notes = fields.notes.clone();
    let identity_changed = stored.is_some_and(|p| {
        p.settings.username.as_deref() != Some(creds.username.as_str())
            || p.settings.domain != creds.domain
    });
    profile.settings.username = Some(creds.username.clone());
    profile.settings.domain = creds.domain.clone();
    let work = if typed {
        Some(Work::Write { id, creds })
    } else if identity_changed {
        Some(Work::Retitle {
            id,
            username: creds.username,
            domain: creds.domain,
        })
    } else {
        None
    };
    Submit { profile, work }
}

/// The dialog that adds or edits one credential. Create it with `new` or `edit`, then call
/// `show` every frame until it returns a step.
pub struct CredentialForm {
    /// The credential as stored; `None` for a new one.
    stored: Option<Profile>,
    fields: Fields,
    /// The fields when the form opened; a difference is an unsaved change.
    initial: Fields,
    password: String,
    errors: Vec<String>,
    /// Set while the keychain works: nothing can be changed until it answers.
    saving: bool,
    /// The credential the keychain reply will store.
    pending: Option<Profile>,
    focus_name: bool,
    /// Whether the "Discard your changes?" question is showing.
    asking: bool,
}

impl Default for CredentialForm {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for CredentialForm {
    fn drop(&mut self) {
        self.password.zeroize();
    }
}

impl CredentialForm {
    /// An empty form for a new credential.
    pub fn new() -> Self {
        Self::with(None, Fields::default())
    }

    /// A form that edits `profile`. The password field stays empty.
    pub fn edit(profile: &Profile) -> Self {
        let fields = Fields {
            name: profile.name.clone(),
            user: profile.settings.username.clone().unwrap_or_default(),
            domain: profile.settings.domain.clone().unwrap_or_default(),
            notes: profile.notes.clone(),
        };
        Self::with(Some(profile.clone()), fields)
    }

    fn with(stored: Option<Profile>, fields: Fields) -> Self {
        Self {
            stored,
            initial: fields.clone(),
            fields,
            password: String::new(),
            errors: Vec::new(),
            saving: false,
            pending: None,
            focus_name: true,
            asking: false,
        }
    }

    /// Whether the form adds a credential.
    pub fn is_new(&self) -> bool {
        self.stored.is_none()
    }

    /// Whether a keychain reply is awaited.
    pub fn saving(&self) -> bool {
        self.saving
    }

    /// Marks the form as saving `profile`; the reply stores it.
    pub fn begin_save(&mut self, profile: Profile) {
        self.errors.clear();
        self.saving = true;
        self.pending = Some(profile);
    }

    /// Ends the wait and returns the credential the reply should store.
    pub fn take_pending(&mut self) -> Option<Profile> {
        self.saving = false;
        self.pending.take()
    }

    /// Ends the wait with an error message in the form.
    pub fn fail(&mut self, message: String) {
        self.saving = false;
        self.pending = None;
        self.errors = vec![message];
    }

    /// Draws the form. Returns the step once the user has chosen one.
    pub fn show(&mut self, ctx: &Context, store: &Store) -> Option<FormStep> {
        let modal = dialog(ctx, Id::unique("credential-form")).show(ctx, |ui| self.body(ui, store));
        let closing = modal.should_close();
        if let Some(step) = modal.inner {
            forget_field(ctx, password_id());
            return Some(step);
        }
        if !closing || self.saving {
            return None;
        }
        match close_step(self.changed(), self.asking) {
            CloseStep::Close => {
                forget_field(ctx, password_id());
                Some(FormStep::Cancel)
            }
            CloseStep::Ask => {
                self.asking = true;
                None
            }
            CloseStep::KeepEditing => {
                self.asking = false;
                None
            }
        }
    }

    /// Whether the fields or the password differ from what the form opened with.
    fn changed(&self) -> bool {
        self.fields != self.initial || !self.password.is_empty()
    }

    fn title(&self) -> &'static str {
        if self.is_new() {
            "New credential"
        } else {
            "Edit credential"
        }
    }

    fn body(&mut self, ui: &mut Ui, store: &Store) -> Option<FormStep> {
        let enter = self.take_enter(ui);
        ui.set_width(DIALOG_WIDTH.min(ui.ctx().content_rect().width() - 80.0));
        dialog_title(ui, self.title());
        if !self.errors.is_empty() {
            inline_bar(ui, BarKind::Error, &self.errors.join("; "), &[]);
        }
        self.fields_ui(ui);
        // egui keeps an undo history for the password field; it must not keep the password.
        clear_undo_history(ui.ctx(), password_id());
        if let Some(step) = self.discard_question(ui) {
            return Some(step);
        }
        let action = self.buttons(ui);
        let action = if enter {
            Some(DialogAction::Save)
        } else {
            action
        };
        action.and_then(|action| self.act(action, store))
    }

    /// Enter saves, unless the notes field has the keyboard (Enter is a new line there) or the
    /// form is saving. While the question shows, Enter answers it and does not save.
    fn take_enter(&mut self, ui: &Ui) -> bool {
        let focused = ui.ctx().memory(|m| m.focused());
        let on_notes = focused == Some(Id::unique(NOTES_FIELD));
        let pressed = !on_notes
            && ui
                .ctx()
                .input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
        if self.saving {
            return false;
        }
        if !self.asking {
            return pressed;
        }
        if pressed {
            self.asking = false;
        }
        false
    }

    /// The question about unsaved changes, drawn above the buttons while it shows.
    fn discard_question(&mut self, ui: &mut Ui) -> Option<FormStep> {
        if !self.asking {
            return None;
        }
        match inline_bar(
            ui,
            BarKind::Warning,
            "Discard your changes?",
            &["Keep editing", "Discard changes"],
        ) {
            Some(0) => {
                self.asking = false;
                None
            }
            Some(_) => Some(FormStep::Cancel),
            None => None,
        }
    }

    /// The button row. Greyed while the keychain works.
    fn buttons(&mut self, ui: &mut Ui) -> Option<DialogAction> {
        let mut action = None;
        let saving = self.saving;
        ui.add_enabled_ui(!saving, |ui| {
            action = dialog_buttons(
                ui,
                &[DialogAction::Cancel, DialogAction::Save],
                DialogAction::Save,
            );
        });
        action
    }

    fn act(&mut self, action: DialogAction, store: &Store) -> Option<FormStep> {
        match action {
            DialogAction::Save => self.save_step(store),
            _ => Some(FormStep::Cancel),
        }
    }

    /// Checks the form. Errors stay in the form; a valid one becomes a step.
    fn save_step(&mut self, store: &Store) -> Option<FormStep> {
        match self.prepare(store) {
            Ok(submit) => Some(FormStep::Submit(Box::new(submit))),
            Err(errors) => {
                self.errors = errors;
                None
            }
        }
    }

    /// Validates the fields and builds what a save writes. The typed password moves into the
    /// returned credentials and the field is zeroized; on errors the field keeps the text.
    pub(crate) fn prepare(&mut self, store: &Store) -> Result<Submit, Vec<String>> {
        let identity = Credentials::from_input(
            &self.fields.user,
            Some(self.fields.domain.as_str()),
            SecretString::from(String::new()),
        );
        let typed = !self.password.is_empty();
        let entry = Entry {
            name: &self.fields.name,
            username: &identity.username,
            password_typed: typed,
            is_new: self.is_new(),
        };
        let errors = validate(&entry, store.profiles(), self.stored.as_ref().map(|p| p.id));
        if !errors.is_empty() {
            return Err(errors);
        }
        let password = SecretString::from(self.password.as_str());
        self.password.zeroize();
        let creds = Credentials {
            username: identity.username,
            domain: identity.domain,
            password,
        };
        Ok(plan_save(self.stored.as_ref(), &self.fields, creds, typed))
    }

    /// The name, user name, domain, password and notes.
    fn fields_ui(&mut self, ui: &mut Ui) {
        Grid::new("credential-fields")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label("Name");
                let name = ui.add(
                    TextEdit::singleline(&mut self.fields.name)
                        .id(Id::unique(NAME_FIELD))
                        .desired_width(FIELD_WIDTH),
                );
                if self.focus_name {
                    name.request_focus();
                    self.focus_name = false;
                }
                ui.end_row();
                ui.label("User name");
                ui.add(TextEdit::singleline(&mut self.fields.user).desired_width(FIELD_WIDTH));
                ui.end_row();
                ui.label("Domain");
                ui.add(
                    TextEdit::singleline(&mut self.fields.domain)
                        .hint_text("optional")
                        .desired_width(FIELD_WIDTH),
                );
                ui.end_row();
                ui.label("Password");
                let hint = if self.is_new() { "" } else { UNCHANGED_HINT };
                ui.add(
                    TextEdit::singleline(&mut self.password)
                        .id(password_id())
                        .password(true)
                        .hint_text(hint)
                        .desired_width(FIELD_WIDTH),
                );
                ui.end_row();
            });
        ui.add_space(6.0);
        ui.label("Notes");
        ui.add(
            TextEdit::multiline(&mut self.fields.notes)
                .id(Id::unique(NOTES_FIELD))
                .desired_rows(4)
                .desired_width(f32::INFINITY),
        );
    }
}

#[cfg(test)]
impl CredentialForm {
    /// Types a name, user name and password into the form (tests only).
    pub(crate) fn fill(&mut self, name: &str, user: &str, password: &str) {
        self.fields.name = name.to_owned();
        self.fields.user = user.to_owned();
        self.password = password.to_owned();
    }

    /// The messages of the form on one line (tests only).
    pub(crate) fn errors_text(&self) -> String {
        self.errors.join("; ")
    }
}

/// The identity of the password field.
fn password_id() -> Id {
    Id::unique(PASSWORD_FIELD)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launcher::credential_jobs::run_work;
    use egui::text_edit::TextEditState;
    use ferrolink_core::store::StorePaths;
    use ferrolink_secrets::{MemoryStore, SecretKey, SecretStore};
    use secrecy::ExposeSecret;

    fn profile(id: u128, name: &str, user: Option<&str>, domain: Option<&str>) -> Profile {
        Profile {
            id: ProfileId::from_u128(id),
            name: name.to_owned(),
            settings: ConnectionSettings {
                username: user.map(str::to_owned),
                domain: domain.map(str::to_owned),
                ..ConnectionSettings::default()
            },
            notes: String::new(),
        }
    }

    fn fields(name: &str, user: &str, domain: &str) -> Fields {
        Fields {
            name: name.to_owned(),
            user: user.to_owned(),
            domain: domain.to_owned(),
            notes: String::new(),
        }
    }

    /// A store in a temporary folder that holds `profiles`.
    fn store_with(dir: &std::path::Path, profiles: Vec<Profile>) -> Store {
        let mut store = Store::open(StorePaths::in_dir(dir)).expect("open temp store");
        for p in profiles {
            store.upsert_profile(p).expect("save temp profile");
        }
        store
    }

    fn entry<'a>(name: &'a str, username: &'a str, typed: bool, is_new: bool) -> Entry<'a> {
        Entry {
            name,
            username,
            password_typed: typed,
            is_new,
        }
    }

    #[test]
    fn missing_name_is_rejected() {
        let errors = validate(&entry("  ", "alice", true, true), &[], None);
        assert_eq!(errors, ["Enter a name."]);
    }

    #[test]
    fn duplicate_name_ignores_case() {
        let existing = [profile(1, "Admins", Some("a"), None)];
        let errors = validate(&entry("admins", "alice", true, true), &existing, None);
        assert_eq!(errors, ["A credential with this name exists already."]);
        // Editing the same credential keeps its own name.
        let own = validate(
            &entry("ADMINS", "alice", false, false),
            &existing,
            Some(ProfileId::from_u128(1)),
        );
        assert!(own.is_empty(), "own name refused: {own:?}");
    }

    #[test]
    fn missing_user_name_is_rejected() {
        let errors = validate(&entry("Ops", "  ", true, true), &[], None);
        assert_eq!(errors, ["Enter a user name."]);
    }

    #[test]
    fn new_credential_needs_password() {
        let errors = validate(&entry("Ops", "alice", false, true), &[], None);
        assert_eq!(errors, ["Enter the password."]);
        let edit = validate(&entry("Ops", "alice", false, false), &[], None);
        assert!(edit.is_empty(), "an edit needs no password: {edit:?}");
    }

    #[test]
    fn plan_save_writes_identity_into_settings_and_keeps_other_settings() {
        let mut stored = profile(2, "Old", Some("old"), None);
        stored.settings.port = Some(3390);
        let creds = Credentials::from_input("CORP\\alice", None, SecretString::from(String::new()));
        let submit = plan_save(
            Some(&stored),
            &fields("Ops", "CORP\\alice", ""),
            creds,
            false,
        );
        assert_eq!(submit.profile.settings.username.as_deref(), Some("alice"));
        assert_eq!(submit.profile.settings.domain.as_deref(), Some("CORP"));
        assert_eq!(submit.profile.settings.port, Some(3390));
        assert_eq!(submit.profile.name, "Ops");
    }

    #[test]
    fn edit_with_empty_password_keeps_stored_password() {
        let dir = tempfile::tempdir().expect("temp dir");
        let stored = profile(3, "Ops", Some("alice"), Some("CORP"));
        let store = store_with(dir.path(), vec![stored.clone()]);
        let mut form = CredentialForm::edit(&stored);
        form.fields.notes = "new note".to_owned();
        let submit = form.prepare(&store).expect("valid edit");
        assert!(submit.work.is_none(), "an edit without password wrote one");
        assert_eq!(submit.profile.notes, "new note");
    }

    #[test]
    fn user_name_change_keeps_password() {
        let secrets = MemoryStore::default();
        let id = ProfileId::from_u128(4);
        let stored = profile(4, "Ops", Some("alice"), Some("CORP"));
        let dir = tempfile::tempdir().expect("temp dir");
        let store = store_with(dir.path(), vec![stored.clone()]);
        let kept = Credentials::from_input(
            "CORP\\alice",
            None,
            SecretString::from("kept-pw".to_owned()),
        );
        secrets.set(&SecretKey::Profile(id), &kept).expect("seed");
        let mut form = CredentialForm::edit(&stored);
        form.fields.user = "CORP\\bob".to_owned();
        let submit = form.prepare(&store).expect("valid edit");
        assert_eq!(submit.profile.settings.username.as_deref(), Some("bob"));
        let work = submit.work.expect("a user name change needs keychain work");
        assert!(run_work(&secrets, work).is_ok());
        let after = secrets
            .get(&SecretKey::Profile(id))
            .expect("read")
            .expect("present");
        assert_eq!(after.username, "bob");
        assert_eq!(after.domain.as_deref(), Some("CORP"));
        assert_eq!(after.password.expose_secret(), "kept-pw");
    }

    /// The texts egui's undo history of the password field still holds.
    fn undo_history_texts(ctx: &Context) -> Vec<String> {
        let Some(state) = TextEditState::load(ctx, password_id()) else {
            return Vec::new();
        };
        let mut undoer = state.undoer();
        let current = (
            egui::text::CCursorRange::one(egui::text::CCursor::new(0)),
            String::new(),
        );
        let mut texts = Vec::new();
        for _ in 0..100 {
            match undoer.undo(&current) {
                Some((_, text)) => texts.push(text.clone()),
                None => break,
            }
        }
        texts
    }

    /// One frame at `time` seconds with `events`.
    fn frame_at(
        ctx: &Context,
        form: &mut CredentialForm,
        store: &Store,
        events: Vec<egui::Event>,
        time: f64,
    ) {
        let input = egui::RawInput {
            events,
            time: Some(time),
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 900.0),
            )),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            form.show(ui.ctx(), store);
        });
        output.textures_delta.clear();
    }

    #[test]
    fn password_field_leaves_no_undo_history() {
        const SECRET: &str = "typed-secret-credential";
        let dir = tempfile::tempdir().expect("temp dir");
        let store = store_with(dir.path(), Vec::new());
        let ctx = Context::default();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        let mut form = CredentialForm::new();
        frame_at(&ctx, &mut form, &store, Vec::new(), 10.0);
        ctx.memory_mut(|m| m.request_focus(password_id()));
        frame_at(
            &ctx,
            &mut form,
            &store,
            vec![egui::Event::Text(SECRET.to_owned())],
            20.0,
        );
        for time in [30.0, 40.0, 50.0, 60.0] {
            frame_at(&ctx, &mut form, &store, Vec::new(), time);
        }
        assert_eq!(form.password, SECRET, "the text did not reach the field");
        assert!(
            undo_history_texts(&ctx)
                .iter()
                .all(|text| !text.contains(SECRET)),
            "the undo history holds the password"
        );
    }
}
