//! Sign-in of a connection: which login it uses, and the own password it keeps.
//!
//! The pure rules (the first choice, the inherited credential and its label, what a save does to
//! the own password) are at the top and tested below. The keychain is never touched here on the
//! UI thread: `SavedPasswordCheck` reads it on a thread, and the launcher starts the writes and
//! removals (`launcher::credential_jobs`).

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread;

use egui::Context;
use ferrolink_core::model::{ConnectionId, ConnectionSettings, FolderId, Profile, ProfileId};
use ferrolink_core::store::Store;
use ferrolink_secrets::{Credentials, SecretError, SecretKey, SecretStore};
use secrecy::SecretString;
use zeroize::Zeroize;

/// The entry of the Sign-in drop-down that stores the own login.
pub const OWN_LOGIN: &str = "Own login";

/// The note of an inherited login that no folder gives.
pub const ASK_AT_SIGN_IN: &str = "ask at sign-in";

/// The sentence under the Sign-in drop-down when a save removes the own saved password.
pub const REMOVED_NOTE: &str = "The password saved for this connection is removed when you save.";

/// The error when a typed password has no user name to go with it.
pub const NEEDS_USER: &str = "Enter a user name for the password.";

/// Hint of the password field when a password is saved: the saved one stays.
pub const UNCHANGED_HINT: &str = "Unchanged";

/// Folders followed when looking for a default credential; the same limit as the store uses.
const MAX_FOLDER_DEPTH: usize = 32;

/// The login a connection uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// Whatever the folders or the defaults give.
    Inherit,
    /// The credential with this id.
    Credential(ProfileId),
    /// The connection's own user name, domain and password.
    Own,
}

/// What a save does to the own password of a connection.
#[derive(Debug)]
pub enum OwnSecret {
    /// Nothing changes in the keychain.
    Keep,
    /// Store these credentials as the connection's own password.
    Write(Credentials),
    /// Remove the connection's own password.
    Remove,
}

/// The keychain work one save of a connection needs. Built when the form saves.
#[derive(Debug)]
pub struct SecretPlan {
    /// The connection the password belongs to.
    pub id: ConnectionId,
    /// What to do with its own password.
    pub own: OwnSecret,
}

/// Whether the connection names its own user name or domain.
fn names_own_user(settings: &ConnectionSettings) -> bool {
    settings.username.is_some() || settings.domain.is_some()
}

/// The choice a connection starts with: Own login when it names its own user or has a saved
/// own password (`saved` is `Some(true)`), else its credential, else Inherit.
pub fn initial_choice(
    settings: &ConnectionSettings,
    profile: Option<ProfileId>,
    saved: Option<bool>,
) -> Choice {
    if names_own_user(settings) || saved == Some(true) {
        Choice::Own
    } else {
        profile.map_or(Choice::Inherit, Choice::Credential)
    }
}

/// The name of a credential, or a fixed text when it no longer exists.
pub fn credential_name(store: &Store, id: ProfileId) -> String {
    store
        .profiles()
        .iter()
        .find(|p| p.id == id)
        .map_or_else(|| "Unknown credential".to_owned(), |p| p.name.clone())
}

/// The default credential that the folders give, nearest first, with the name of the folder that
/// sets it. A folder that names its own user and has no default stops the walk.
pub fn default_from_folders(store: &Store, start: Option<FolderId>) -> Option<(String, ProfileId)> {
    let mut visited: Vec<FolderId> = Vec::new();
    let mut next = start;
    while let Some(id) = next {
        if visited.len() >= MAX_FOLDER_DEPTH || visited.contains(&id) {
            break;
        }
        visited.push(id);
        let folder = store.folder(id)?;
        let exists = |p: &ProfileId| store.profiles().iter().any(|x| x.id == *p);
        if let Some(profile) = folder.profile.filter(exists) {
            return Some((folder.name.clone(), profile));
        }
        if names_own_user(&folder.settings) {
            break;
        }
        next = folder.parent;
    }
    None
}

/// The first entry of the Sign-in drop-down: what an inherited login would be.
pub fn inherit_label(store: &Store, folder: Option<FolderId>) -> String {
    match default_from_folders(store, folder) {
        Some((folder_name, id)) => format!(
            "Inherit ({} from folder {folder_name})",
            credential_name(store, id)
        ),
        None => format!("Inherit ({ASK_AT_SIGN_IN})"),
    }
}

/// The muted note under the folder's Default credential when it is Inherit: what the parent
/// folders give, or nothing.
pub fn folder_hint(store: &Store, parent: Option<FolderId>) -> Option<String> {
    default_from_folders(store, parent).map(|(folder_name, id)| {
        format!("From folder {folder_name}: {}", credential_name(store, id))
    })
}

/// The check answer for a saved password: `None` while it runs, `Some(None)` when the keychain
/// could not answer, else whether a password is saved.
type Answer = Option<Option<bool>>;

/// Looks up whether a connection has its own saved password, on a background thread.
pub struct SavedPasswordCheck {
    receiver: Receiver<Result<bool, SecretError>>,
}

impl SavedPasswordCheck {
    /// Starts the lookup for connection `id`. `None` when no thread could be started.
    pub fn start(secrets: Arc<dyn SecretStore>, ctx: Context, id: ConnectionId) -> Option<Self> {
        let (sender, receiver) = mpsc::channel();
        thread::Builder::new()
            .name("ferrolink-saved-check".to_owned())
            .spawn(move || {
                let result = secrets
                    .get(&SecretKey::Connection(id))
                    .map(|found| found.is_some());
                if let Err(err) = &result {
                    tracing::warn!(error = %err, "could not read the saved password state");
                }
                // The receiver lives in the form; it is gone only when the form closed.
                let _ = sender.send(result);
                ctx.request_repaint();
            })
            .ok()?;
        Some(Self { receiver })
    }

    /// The answer, once it is there.
    pub fn poll(&self) -> Answer {
        match self.receiver.try_recv() {
            Ok(Ok(saved)) => Some(Some(saved)),
            Ok(Err(_)) => Some(None),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(None),
        }
    }
}

/// The sign-in part of the connection form: the choice, the typed own password and the saved
/// state of the own password.
pub struct SignIn {
    choice: Choice,
    /// The choice the form opened with (after the automatic changes); the user's changes are
    /// measured against it.
    baseline: Choice,
    /// Whether the user has picked a choice; a late check answer does not overwrite it.
    chosen: bool,
    /// Whether the connection has its own saved password: `None` until the check answers.
    saved: Option<bool>,
    check: Option<SavedPasswordCheck>,
    /// The own password as typed; zeroized after a save and when the form goes.
    password: String,
}

impl Drop for SignIn {
    fn drop(&mut self) {
        self.password.zeroize();
    }
}

impl SignIn {
    /// The sign-in state of a connection with these settings and credential.
    pub fn new(settings: &ConnectionSettings, profile: Option<ProfileId>) -> Self {
        let choice = initial_choice(settings, profile, None);
        Self {
            choice,
            baseline: choice,
            chosen: false,
            saved: None,
            check: None,
            password: String::new(),
        }
    }

    /// Hands over the running check of the saved password.
    pub fn set_check(&mut self, check: Option<SavedPasswordCheck>) {
        self.check = check;
    }

    /// Takes the check answer when it is there. A saved password that is found moves a choice
    /// the user has not made to Own login.
    pub fn poll(&mut self) {
        let Some(answer) = self.check.as_ref().and_then(SavedPasswordCheck::poll) else {
            return;
        };
        self.check = None;
        self.saved = answer;
        if answer == Some(true) && !self.chosen && self.choice != Choice::Own {
            self.choice = Choice::Own;
            self.baseline = Choice::Own;
        }
    }

    /// The choice now.
    pub fn choice(&self) -> Choice {
        self.choice
    }

    /// Sets the choice the user picked.
    pub fn pick(&mut self, choice: Choice) {
        if choice != self.choice {
            self.choice = choice;
            self.chosen = true;
        }
    }

    /// The credential the connection is given now (None for Inherit and Own login).
    pub fn profile(&self) -> Option<ProfileId> {
        match self.choice {
            Choice::Credential(id) => Some(id),
            Choice::Inherit | Choice::Own => None,
        }
    }

    /// Whether the choice is Own login.
    pub fn is_own(&self) -> bool {
        self.choice == Choice::Own
    }

    /// Whether the connection has its own saved password (`None` while unknown).
    pub fn saved(&self) -> Option<bool> {
        self.saved
    }

    /// Whether the sentence about the removed password shows.
    pub fn removal_note(&self) -> bool {
        !self.is_own() && self.saved == Some(true)
    }

    /// The hint of the password field.
    pub fn password_hint(&self) -> &'static str {
        if self.saved == Some(true) {
            UNCHANGED_HINT
        } else {
            ""
        }
    }

    /// The password field's text.
    pub(crate) fn password_mut(&mut self) -> &mut String {
        &mut self.password
    }

    /// Whether the choice or the typed password differs from what the form opened with.
    pub fn changed(&self) -> bool {
        self.choice != self.baseline || !self.password.is_empty()
    }

    /// A credential that the store no longer has falls back to Inherit (not a change).
    pub fn drop_missing(&mut self, profiles: &[Profile]) {
        let gone = |id: &ProfileId| !profiles.iter().any(|p| p.id == *id);
        if let Choice::Credential(id) = self.choice {
            if gone(&id) {
                self.choice = Choice::Inherit;
                if self.baseline == Choice::Credential(id) {
                    self.baseline = Choice::Inherit;
                }
            }
        }
    }

    /// Clears the own user name and domain unless the choice is Own login.
    pub fn clear_login(&self, settings: &mut ConnectionSettings) {
        if !self.is_own() {
            settings.username = None;
            settings.domain = None;
        }
    }

    /// What a save does to the own password. With no keychain (public mode) nothing happens. A
    /// typed password moves into the returned credentials and the field is zeroized; a typed
    /// password without a user name is refused and the field keeps it.
    pub fn own_secret(
        &mut self,
        username: &str,
        domain: Option<&str>,
        keychain: bool,
    ) -> Result<OwnSecret, String> {
        if !keychain {
            return Ok(OwnSecret::Keep);
        }
        if !self.is_own() {
            // Only a password the check found is removed; an unknown state removes nothing.
            return Ok(if self.saved == Some(true) {
                OwnSecret::Remove
            } else {
                OwnSecret::Keep
            });
        }
        if self.password.is_empty() {
            return Ok(OwnSecret::Keep);
        }
        let creds =
            Credentials::from_input(username, domain, SecretString::from(self.password.as_str()));
        if creds.username.is_empty() {
            return Err(NEEDS_USER.to_owned());
        }
        self.password.zeroize();
        Ok(OwnSecret::Write(creds))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrolink_core::model::Folder;
    use ferrolink_core::store::StorePaths;
    use ferrolink_secrets::MemoryStore;
    use secrecy::ExposeSecret;
    use uuid::Uuid;

    fn pid(n: u128) -> ProfileId {
        Uuid::from_u128(n)
    }

    fn profile(n: u128, name: &str) -> Profile {
        Profile {
            id: pid(n),
            name: name.to_owned(),
            settings: ConnectionSettings::default(),
            notes: String::new(),
        }
    }

    fn own_user() -> ConnectionSettings {
        ConnectionSettings {
            username: Some("bob".to_owned()),
            ..Default::default()
        }
    }

    /// A store with the credential "Admins" and the folder "Datacenter" that sets it.
    fn store_with_default(dir: &std::path::Path, default: bool) -> Store {
        let mut store = Store::open(StorePaths::in_dir(dir)).expect("open temp store");
        store
            .upsert_profile(profile(1, "Admins"))
            .expect("save credential");
        let folder = Folder {
            id: Uuid::from_u128(10),
            name: "Datacenter".to_owned(),
            parent: None,
            settings: ConnectionSettings::default(),
            profile: default.then(|| pid(1)),
        };
        store.upsert_folder(folder).expect("save folder");
        store
    }

    #[test]
    fn initial_choice_covers_the_four_cases() {
        let none = ConnectionSettings::default();
        assert_eq!(initial_choice(&own_user(), Some(pid(1)), None), Choice::Own);
        assert_eq!(initial_choice(&none, None, Some(true)), Choice::Own);
        assert_eq!(
            initial_choice(&none, Some(pid(1)), Some(false)),
            Choice::Credential(pid(1))
        );
        assert_eq!(initial_choice(&none, None, None), Choice::Inherit);
    }

    #[test]
    fn inherit_label_names_the_credential_and_folder() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = store_with_default(dir.path(), true);
        let folder = Some(Uuid::from_u128(10));
        assert_eq!(
            inherit_label(&store, folder),
            "Inherit (Admins from folder Datacenter)"
        );
        assert_eq!(
            folder_hint(&store, folder).as_deref(),
            Some("From folder Datacenter: Admins")
        );
        assert_eq!(inherit_label(&store, None), "Inherit (ask at sign-in)");
    }

    #[test]
    fn folder_without_default_gives_no_hint() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = store_with_default(dir.path(), false);
        let folder = Some(Uuid::from_u128(10));
        assert_eq!(inherit_label(&store, folder), "Inherit (ask at sign-in)");
        assert_eq!(folder_hint(&store, folder), None);
    }

    #[test]
    fn own_password_is_removed_only_when_the_check_found_one() {
        let mut found = SignIn::new(&ConnectionSettings::default(), None);
        found.saved = Some(true);
        found.pick(Choice::Inherit);
        assert!(matches!(
            found.own_secret("", None, true),
            Ok(OwnSecret::Remove)
        ));
        let mut unknown = SignIn::new(&ConnectionSettings::default(), None);
        unknown.pick(Choice::Inherit);
        assert!(matches!(
            unknown.own_secret("", None, true),
            Ok(OwnSecret::Keep)
        ));
        let mut failed = SignIn::new(&ConnectionSettings::default(), None);
        failed.saved = None;
        failed.pick(Choice::Own);
        assert!(matches!(
            failed.own_secret("", None, true),
            Ok(OwnSecret::Keep)
        ));
    }

    #[test]
    fn no_keychain_means_no_plan() {
        let mut sign_in = SignIn::new(&ConnectionSettings::default(), None);
        sign_in.saved = Some(true);
        sign_in.pick(Choice::Inherit);
        assert!(matches!(
            sign_in.own_secret("", None, false),
            Ok(OwnSecret::Keep)
        ));
    }

    #[test]
    fn empty_own_password_keeps_the_stored_one() {
        let mut sign_in = SignIn::new(&own_user(), None);
        assert!(matches!(
            sign_in.own_secret("bob", None, true),
            Ok(OwnSecret::Keep)
        ));
    }

    #[test]
    fn typed_password_is_written_with_its_user_and_wiped() {
        let mut sign_in = SignIn::new(&own_user(), None);
        sign_in.password_mut().push_str("pw-1");
        let Ok(OwnSecret::Write(creds)) = sign_in.own_secret("CORP\\bob", None, true) else {
            panic!("a typed password is written");
        };
        assert_eq!(creds.username, "bob");
        assert_eq!(creds.domain.as_deref(), Some("CORP"));
        assert_eq!(creds.password.expose_secret(), "pw-1");
        assert!(sign_in.password.is_empty(), "the typed text was not wiped");
    }

    #[test]
    fn typed_password_without_user_name_is_refused_and_kept() {
        let mut sign_in = SignIn::new(&ConnectionSettings::default(), None);
        sign_in.pick(Choice::Own);
        sign_in.password_mut().push_str("pw-2");
        assert_eq!(sign_in.own_secret("", None, true).unwrap_err(), NEEDS_USER);
        assert_eq!(sign_in.password, "pw-2", "the typed text must stay");
    }

    #[test]
    fn choice_and_typed_password_count_as_changes() {
        let mut sign_in = SignIn::new(&ConnectionSettings::default(), Some(pid(1)));
        assert!(!sign_in.changed());
        sign_in.pick(Choice::Inherit);
        assert!(sign_in.changed());
        sign_in.pick(Choice::Credential(pid(1)));
        assert!(!sign_in.changed());
        sign_in.password_mut().push('x');
        assert!(sign_in.changed());
    }

    #[test]
    fn clear_login_drops_own_user_unless_own() {
        let sign_in = SignIn::new(&ConnectionSettings::default(), Some(pid(1)));
        let mut settings = own_user();
        sign_in.clear_login(&mut settings);
        assert_eq!(settings.username, None);
        let own = SignIn::new(&own_user(), None);
        let mut kept = own_user();
        own.clear_login(&mut kept);
        assert_eq!(kept.username.as_deref(), Some("bob"));
    }

    #[test]
    fn missing_credential_falls_back_to_inherit() {
        let mut sign_in = SignIn::new(&ConnectionSettings::default(), Some(pid(4)));
        sign_in.drop_missing(&[profile(1, "Admins")]);
        assert_eq!(sign_in.choice(), Choice::Inherit);
        assert!(!sign_in.changed());
    }

    #[test]
    fn check_answer_switches_an_unchosen_choice_to_own() {
        let mut sign_in = SignIn::new(&ConnectionSettings::default(), Some(pid(1)));
        sign_in.set_check(Some(answered(Ok(true))));
        wait_for_answer(&mut sign_in);
        assert_eq!(sign_in.choice(), Choice::Own);
        assert_eq!(sign_in.saved(), Some(true));
        assert!(!sign_in.changed(), "the automatic switch is no change");
    }

    #[test]
    fn check_answer_does_not_overwrite_a_choice_of_the_user() {
        let mut sign_in = SignIn::new(&ConnectionSettings::default(), Some(pid(1)));
        sign_in.pick(Choice::Inherit);
        sign_in.set_check(Some(answered(Ok(true))));
        wait_for_answer(&mut sign_in);
        assert_eq!(sign_in.choice(), Choice::Inherit);
        assert!(sign_in.removal_note());
    }

    /// A check whose answer is already sent.
    fn answered(result: Result<bool, SecretError>) -> SavedPasswordCheck {
        let (sender, receiver) = mpsc::channel();
        sender.send(result).expect("send answer");
        SavedPasswordCheck { receiver }
    }

    /// Polls until the check answered (the answer is already there, so it is at once).
    fn wait_for_answer(sign_in: &mut SignIn) {
        for _ in 0..100 {
            sign_in.poll();
            if sign_in.check.is_none() {
                return;
            }
        }
        panic!("the check did not answer");
    }

    /// A store that cannot read the keychain.
    struct BrokenSecrets;

    impl SecretStore for BrokenSecrets {
        fn get(&self, _key: &SecretKey) -> Result<Option<Credentials>, SecretError> {
            Err(SecretError::Unavailable("test".to_owned()))
        }
        fn set(&self, _key: &SecretKey, _creds: &Credentials) -> Result<(), SecretError> {
            Ok(())
        }
        fn delete(&self, _key: &SecretKey) -> Result<(), SecretError> {
            Ok(())
        }
    }

    fn run_check(secrets: Arc<dyn SecretStore>, id: ConnectionId) -> Option<Option<bool>> {
        let check = SavedPasswordCheck::start(secrets, Context::default(), id).expect("thread");
        for _ in 0..500 {
            let answer = check.poll();
            if answer.is_some() {
                return answer;
            }
            thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("the check did not answer");
    }

    #[test]
    fn saved_password_check_reports_found_missing_and_failed() {
        let id = Uuid::from_u128(77);
        let memory = Arc::new(MemoryStore::default());
        assert_eq!(run_check(memory.clone(), id), Some(Some(false)));
        memory
            .set(
                &SecretKey::Connection(id),
                &Credentials::from_input("bob", None, SecretString::from("pw")),
            )
            .expect("store test secret");
        assert_eq!(run_check(memory, id), Some(Some(true)));
        assert_eq!(run_check(Arc::new(BrokenSecrets), id), Some(None));
    }
}
