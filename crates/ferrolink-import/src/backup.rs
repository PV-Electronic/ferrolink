//! Backup and restore: connections, credentials, or both, in one `.flbackup` file.
//!
//! The file is JSON. Connections are readable text (they hold host and user names, never a
//! password). Credentials (shared credentials and every saved password) are one block encrypted
//! with ChaCha20-Poly1305 under a key derived from the backup password with Argon2id.
//!
//! Reading the keychain and deriving the key are slow: call [`create`], [`open_credentials`] and
//! [`write_secrets`] on a background thread.

use std::collections::HashSet;

use argon2::{Algorithm, Argon2, Params, Version};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use ferrolink_core::model::{Connection, ConnectionId, ConnectionSettings, Folder, Profile};
use ferrolink_core::store::{Restore, Store};
use ferrolink_secrets::{Credentials, SecretError, SecretKey, SecretStore};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::{Zeroize, Zeroizing};

/// File extension of a backup.
pub const EXTENSION: &str = "flbackup";
/// Shortest backup password.
pub const MIN_PASSWORD: usize = 8;

const FORMAT: &str = "ferrolink-backup";
const VERSION: u32 = 1;
/// Argon2id cost for new backups: 64 MiB, 3 passes, 1 lane.
const MEMORY_KIB: u32 = 64 * 1024;
const PASSES: u32 = 3;
const LANES: u32 = 1;
/// Highest cost accepted from a file, so that a crafted file cannot exhaust the computer.
const MAX_MEMORY_KIB: u32 = 1024 * 1024;
const MAX_PASSES: u32 = 10;
const MAX_LANES: u32 = 16;

/// What a backup contains.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Contents {
    /// Connections, folders and defaults.
    Connections,
    /// Shared credentials and saved passwords, encrypted.
    Credentials,
    /// Both.
    #[default]
    Both,
}

impl Contents {
    /// Whether connections belong to it.
    pub fn connections(self) -> bool {
        self != Self::Credentials
    }

    /// Whether credentials belong to it (and so a password is needed).
    pub fn credentials(self) -> bool {
        self != Self::Connections
    }
}

/// Backup and restore failures; each message is a sentence for the user.
#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    /// The file is not a backup of this application.
    #[error("This file is not a FerroLink backup.")]
    NotABackup,
    /// Written by a newer version.
    #[error("This backup was written by a newer version of FerroLink.")]
    Newer,
    /// Wrong password, or the encrypted part was changed.
    #[error("The password does not open this backup, or the file is damaged.")]
    WrongPassword,
    /// The password is too short.
    #[error("Use a password with at least {MIN_PASSWORD} characters.")]
    ShortPassword,
    /// The password store failed.
    #[error("The password store reported an error: {0}")]
    Secrets(#[from] SecretError),
    /// Encryption or encoding failed.
    #[error("The backup could not be written.")]
    Encode,
}

/// The readable part: connections, folders and defaults.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ConnectionData {
    /// Default overrides.
    #[serde(default)]
    pub defaults: Option<ConnectionSettings>,
    /// Folders.
    #[serde(default)]
    pub folders: Vec<Folder>,
    /// Connections.
    #[serde(default)]
    pub connections: Vec<Connection>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Encrypted {
    memory_kib: u32,
    passes: u32,
    lanes: u32,
    salt: String,
    nonce: String,
    data: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct BackupFile {
    format: String,
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    connections: Option<ConnectionData>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    credentials: Option<Encrypted>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Profile,
    Connection,
    Gateway,
    Ssh,
}

impl Kind {
    fn key(self, id: Uuid) -> SecretKey {
        match self {
            Self::Profile => SecretKey::Profile(id),
            Self::Connection => SecretKey::Connection(id),
            Self::Gateway => SecretKey::Gateway(id),
            Self::Ssh => SecretKey::Ssh(id),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Saved {
    kind: Kind,
    id: Uuid,
    username: String,
    domain: Option<String>,
    password: String,
}

impl Drop for Saved {
    fn drop(&mut self) {
        self.password.zeroize();
    }
}

/// The decrypted credential part.
#[derive(Default, Serialize, Deserialize)]
pub struct CredentialData {
    profiles: Vec<Profile>,
    secrets: Vec<Saved>,
}

impl std::fmt::Debug for CredentialData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CredentialData")
            .field("profiles", &self.profiles.len())
            .field("secrets", &self.secrets.len())
            .finish()
    }
}

impl CredentialData {
    /// Number of shared credentials.
    pub fn profiles(&self) -> usize {
        self.profiles.len()
    }

    /// Number of saved passwords.
    pub fn passwords(&self) -> usize {
        self.secrets.len()
    }
}

/// What a backup is made of, taken from the store on the UI thread.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    data: ConnectionData,
    profiles: Vec<Profile>,
}

/// Copies what a backup needs out of the store.
pub fn snapshot(store: &Store) -> Snapshot {
    Snapshot {
        data: ConnectionData {
            defaults: store.default_overrides(),
            folders: store.folders().to_vec(),
            connections: store.connections().to_vec(),
        },
        profiles: store.profiles().to_vec(),
    }
}

/// A finished backup.
#[derive(Debug)]
pub struct Created {
    /// The file content.
    pub text: String,
    /// Connections in it.
    pub connections: usize,
    /// Shared credentials in it.
    pub profiles: usize,
    /// Saved passwords in it.
    pub passwords: usize,
}

/// Builds the backup file. `password` is used when credentials are included.
pub fn create(
    snapshot: Snapshot,
    contents: Contents,
    password: Option<&SecretString>,
    secrets: &dyn SecretStore,
) -> Result<Created, BackupError> {
    let mut created = Created {
        text: String::new(),
        connections: 0,
        profiles: 0,
        passwords: 0,
    };
    let credentials = if contents.credentials() {
        let password = password
            .filter(|p| p.expose_secret().chars().count() >= MIN_PASSWORD)
            .ok_or(BackupError::ShortPassword)?;
        let data = read_secrets(&snapshot, secrets)?;
        created.profiles = data.profiles.len();
        created.passwords = data.secrets.len();
        Some(encrypt(&data, password)?)
    } else {
        None
    };
    let connections = contents.connections().then_some(snapshot.data);
    created.connections = connections.as_ref().map_or(0, |d| d.connections.len());
    let file = BackupFile {
        format: FORMAT.to_owned(),
        version: VERSION,
        connections,
        credentials,
    };
    created.text = serde_json::to_string_pretty(&file).map_err(|_| BackupError::Encode)?;
    Ok(created)
}

/// Every saved password of the credentials and connections. A keychain error stops the backup,
/// so that none is left out without notice.
fn read_secrets(
    snapshot: &Snapshot,
    secrets: &dyn SecretStore,
) -> Result<CredentialData, BackupError> {
    let keys = snapshot
        .profiles
        .iter()
        .map(|p| (Kind::Profile, p.id))
        .chain(snapshot.data.connections.iter().flat_map(|c| {
            [Kind::Connection, Kind::Gateway, Kind::Ssh]
                .into_iter()
                .map(move |kind| (kind, c.id))
        }));
    let mut saved = Vec::new();
    for (kind, id) in keys {
        if let Some(creds) = secrets.get(&kind.key(id))? {
            saved.push(Saved {
                kind,
                id,
                username: creds.username,
                domain: creds.domain,
                password: creds.password.expose_secret().to_owned(),
            });
        }
    }
    Ok(CredentialData {
        profiles: snapshot.profiles.clone(),
        secrets: saved,
    })
}

fn derive(password: &SecretString, salt: &[u8], params: &Encrypted) -> Option<Zeroizing<[u8; 32]>> {
    let cost = Params::new(params.memory_kib, params.passes, params.lanes, Some(32)).ok()?;
    let mut key = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, cost)
        .hash_password_into(password.expose_secret().as_bytes(), salt, key.as_mut())
        .ok()?;
    Some(key)
}

/// Binds the cost settings to the encrypted data.
fn associated(e: &Encrypted) -> Vec<u8> {
    format!(
        "{FORMAT}:{VERSION}:{}:{}:{}:{}",
        e.memory_kib, e.passes, e.lanes, e.salt
    )
    .into_bytes()
}

fn encrypt(data: &CredentialData, password: &SecretString) -> Result<Encrypted, BackupError> {
    let mut salt = [0u8; 16];
    let mut nonce = [0u8; 12];
    getrandom::fill(&mut salt).map_err(|_| BackupError::Encode)?;
    getrandom::fill(&mut nonce).map_err(|_| BackupError::Encode)?;
    let mut out = Encrypted {
        memory_kib: MEMORY_KIB,
        passes: PASSES,
        lanes: LANES,
        salt: BASE64.encode(salt),
        nonce: BASE64.encode(nonce),
        data: String::new(),
    };
    let key = derive(password, &salt, &out).ok_or(BackupError::Encode)?;
    let plain = Zeroizing::new(serde_json::to_vec(data).map_err(|_| BackupError::Encode)?);
    let aad = associated(&out);
    let cipher = ChaCha20Poly1305::new(&Key::from(*key));
    let sealed = cipher
        .encrypt(
            &Nonce::from(nonce),
            Payload {
                msg: &plain,
                aad: &aad,
            },
        )
        .map_err(|_| BackupError::Encode)?;
    out.data = BASE64.encode(sealed);
    Ok(out)
}

/// A backup file that was read but not yet applied.
#[derive(Debug, Clone)]
pub struct Opened {
    /// The readable part, when present.
    pub connections: Option<ConnectionData>,
    credentials: Option<Encrypted>,
}

impl Opened {
    /// Reads the file content. Nothing is decrypted.
    pub fn parse(text: &str) -> Result<Self, BackupError> {
        let text = text.trim_start_matches('\u{feff}');
        let file: BackupFile = serde_json::from_str(text).map_err(|_| BackupError::NotABackup)?;
        if file.format != FORMAT {
            return Err(BackupError::NotABackup);
        }
        if file.version > VERSION {
            return Err(BackupError::Newer);
        }
        Ok(Self {
            connections: file.connections,
            credentials: file.credentials,
        })
    }

    /// Whether the file has an encrypted credential part.
    pub fn has_credentials(&self) -> bool {
        self.credentials.is_some()
    }

    /// Decrypts the credential part.
    pub fn open_credentials(&self, password: &SecretString) -> Result<CredentialData, BackupError> {
        let e = self.credentials.as_ref().ok_or(BackupError::NotABackup)?;
        if e.memory_kib > MAX_MEMORY_KIB || e.passes > MAX_PASSES || e.lanes > MAX_LANES {
            return Err(BackupError::NotABackup);
        }
        let decode = |s: &str| BASE64.decode(s).map_err(|_| BackupError::NotABackup);
        let salt = decode(&e.salt)?;
        let nonce: [u8; 12] = decode(&e.nonce)?
            .try_into()
            .map_err(|_| BackupError::NotABackup)?;
        let sealed = decode(&e.data)?;
        let key = derive(password, &salt, e).ok_or(BackupError::NotABackup)?;
        let cipher = ChaCha20Poly1305::new(&Key::from(*key));
        let plain = Zeroizing::new(
            cipher
                .decrypt(
                    &Nonce::from(nonce),
                    Payload {
                        msg: &sealed,
                        aad: &associated(e),
                    },
                )
                .map_err(|_| BackupError::WrongPassword)?,
        );
        serde_json::from_slice(&plain).map_err(|_| BackupError::NotABackup)
    }
}

/// The store change of a restore; `connections` and `credentials` are what the user chose.
pub fn store_change(
    connections: Option<ConnectionData>,
    credentials: Option<&CredentialData>,
    replace: bool,
) -> Restore {
    let data = connections.unwrap_or_default();
    Restore {
        defaults: data.defaults,
        folders: data.folders,
        // The protocol is kept; the warning switch of a VNC connection never comes from a file.
        connections: data
            .connections
            .into_iter()
            .map(|mut c| {
                c.vnc_without_warning = false;
                c
            })
            .collect(),
        profiles: credentials.map_or_else(Vec::new, |c| c.profiles.clone()),
        replace,
    }
}

/// What became of the passwords of a restore.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SecretsWritten {
    /// Stored.
    pub written: usize,
    /// Already saved on this computer and not replaced.
    pub kept: usize,
    /// Their connection or credential is not on this computer.
    pub missing: usize,
}

/// The ids that exist after the store change, so that no password is stored for nothing.
pub fn owners(store: &Store) -> (HashSet<ConnectionId>, HashSet<Uuid>) {
    (
        store.connections().iter().map(|c| c.id).collect(),
        store.profiles().iter().map(|p| p.id).collect(),
    )
}

/// Stores the passwords. An existing password stays unless `replace` is set.
pub fn write_secrets(
    credentials: &CredentialData,
    owners: &(HashSet<ConnectionId>, HashSet<Uuid>),
    replace: bool,
    secrets: &dyn SecretStore,
) -> Result<SecretsWritten, BackupError> {
    let mut done = SecretsWritten::default();
    for saved in &credentials.secrets {
        let known = match saved.kind {
            Kind::Profile => owners.1.contains(&saved.id),
            _ => owners.0.contains(&saved.id),
        };
        if !known {
            done.missing += 1;
            continue;
        }
        let key = saved.kind.key(saved.id);
        if !replace && secrets.get(&key)?.is_some() {
            done.kept += 1;
            continue;
        }
        let creds = Credentials {
            username: saved.username.clone(),
            domain: saved.domain.clone(),
            password: SecretString::from(saved.password.clone()),
        };
        secrets.set(&key, &creds)?;
        done.written += 1;
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use ferrolink_core::store::StorePaths;
    use ferrolink_secrets::MemoryStore;

    use super::*;

    const PASSWORD: &str = "server-test-pw";

    fn password() -> SecretString {
        SecretString::from("backup-password-1".to_owned())
    }

    fn login(user: &str) -> Credentials {
        Credentials {
            username: user.to_owned(),
            domain: Some("LAB".to_owned()),
            password: SecretString::from(PASSWORD.to_owned()),
        }
    }

    /// A store with one shared credential and one connection with its own password.
    fn source(dir: &std::path::Path, secrets: &MemoryStore) -> Store {
        let mut store = Store::open(StorePaths::in_dir(dir)).expect("store");
        let profile = Profile {
            id: Uuid::new_v4(),
            name: "Lab admin".to_owned(),
            settings: ConnectionSettings::default(),
            notes: String::new(),
        };
        let mut conn = Connection::new("alpha.example");
        conn.profile = Some(profile.id);
        secrets
            .set(&SecretKey::Profile(profile.id), &login("admin"))
            .expect("set");
        secrets
            .set(&SecretKey::Connection(conn.id), &login("local"))
            .expect("set");
        store.upsert_profile(profile).expect("profile");
        store.upsert_connection(conn).expect("connection");
        store
    }

    fn backup(contents: Contents) -> (Created, ConnectionId, Uuid) {
        let dir = tempfile::tempdir().expect("temp dir");
        let secrets = MemoryStore::default();
        let store = source(dir.path(), &secrets);
        let ids = (store.connections()[0].id, store.profiles()[0].id);
        let created =
            create(snapshot(&store), contents, Some(&password()), &secrets).expect("create");
        (created, ids.0, ids.1)
    }

    #[test]
    fn both_round_trips_into_an_empty_store() {
        let (created, conn, profile) = backup(Contents::Both);
        assert_eq!(
            (created.connections, created.profiles, created.passwords),
            (1, 1, 2)
        );
        assert!(!created.text.contains(PASSWORD), "password in clear text");
        assert!(
            !created.text.contains("Lab admin"),
            "credential in clear text"
        );

        let opened = Opened::parse(&created.text).expect("parse");
        let creds = opened.open_credentials(&password()).expect("decrypt");
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = Store::open(StorePaths::in_dir(dir.path())).expect("store");
        let done = store
            .restore(store_change(
                opened.connections.clone(),
                Some(&creds),
                false,
            ))
            .expect("restore");
        assert_eq!((done.connections, done.profiles), (1, 1));
        let secrets = MemoryStore::default();
        let written = write_secrets(&creds, &owners(&store), false, &secrets).expect("secrets");
        assert_eq!(written.written, 2);
        assert_eq!(store.get(conn).and_then(|c| c.profile), Some(profile));
        let got = secrets
            .get(&SecretKey::Profile(profile))
            .expect("get")
            .expect("stored");
        assert_eq!(got.password.expose_secret(), PASSWORD);
        assert_eq!(got.username, "admin");
    }

    #[test]
    fn connections_only_holds_no_credentials() {
        let (created, _, _) = backup(Contents::Connections);
        assert_eq!((created.profiles, created.passwords), (0, 0));
        let opened = Opened::parse(&created.text).expect("parse");
        assert!(!opened.has_credentials());
        assert!(!created.text.contains(PASSWORD));
        assert!(created.text.contains("alpha.example"));
    }

    #[test]
    fn credentials_only_skips_passwords_without_their_connection() {
        let (created, _, _) = backup(Contents::Credentials);
        assert!(!created.text.contains("alpha.example"));
        let opened = Opened::parse(&created.text).expect("parse");
        assert!(opened.connections.is_none());
        let creds = opened.open_credentials(&password()).expect("decrypt");
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = Store::open(StorePaths::in_dir(dir.path())).expect("store");
        store
            .restore(store_change(None, Some(&creds), false))
            .expect("restore");
        let secrets = MemoryStore::default();
        let written = write_secrets(&creds, &owners(&store), false, &secrets).expect("secrets");
        assert_eq!((written.written, written.missing), (1, 1));
    }

    #[test]
    fn existing_entries_stay_unless_replace() {
        let dir = tempfile::tempdir().expect("temp dir");
        let secrets = MemoryStore::default();
        let mut store = source(dir.path(), &secrets);
        let created = create(
            snapshot(&store),
            Contents::Both,
            Some(&password()),
            &secrets,
        )
        .expect("create");
        let opened = Opened::parse(&created.text).expect("parse");
        let creds = opened.open_credentials(&password()).expect("decrypt");
        let mut renamed = store.connections()[0].clone();
        renamed.name = "renamed".to_owned();
        store.upsert_connection(renamed.clone()).expect("rename");

        let kept = store
            .restore(store_change(
                opened.connections.clone(),
                Some(&creds),
                false,
            ))
            .expect("restore");
        assert_eq!(kept.connections, 0);
        assert_eq!(store.connections()[0].name, "renamed");
        let secrets_kept =
            write_secrets(&creds, &owners(&store), false, &secrets).expect("secrets");
        assert_eq!(secrets_kept.kept, 2);

        store
            .restore(store_change(opened.connections.clone(), Some(&creds), true))
            .expect("restore");
        assert_eq!(store.connections()[0].name, "alpha");
        assert_eq!(store.connections().len(), 1);
    }

    #[test]
    fn wrong_password_changed_cost_and_short_password_are_refused() {
        let (created, _, _) = backup(Contents::Credentials);
        let opened = Opened::parse(&created.text).expect("parse");
        let wrong = SecretString::from("not-the-password".to_owned());
        assert!(matches!(
            opened.open_credentials(&wrong),
            Err(BackupError::WrongPassword)
        ));
        let changed = created.text.replace("\"passes\": 3", "\"passes\": 2");
        let changed = Opened::parse(&changed).expect("parse");
        assert!(changed.open_credentials(&password()).is_err());
        let huge = created
            .text
            .replace("\"memory_kib\": 65536", "\"memory_kib\": 4000000000");
        assert!(matches!(
            Opened::parse(&huge)
                .expect("parse")
                .open_credentials(&password()),
            Err(BackupError::NotABackup)
        ));

        let short = SecretString::from("short".to_owned());
        let result = create(
            Snapshot::default(),
            Contents::Credentials,
            Some(&short),
            &MemoryStore::default(),
        );
        assert!(matches!(result, Err(BackupError::ShortPassword)));
    }

    #[test]
    fn other_files_are_not_backups() {
        assert!(matches!(
            Opened::parse("<xml/>"),
            Err(BackupError::NotABackup)
        ));
        assert!(matches!(
            Opened::parse("{\"format\":\"ferrolink-backup\",\"version\":9}"),
            Err(BackupError::Newer)
        ));
    }

    #[test]
    fn restore_resets_the_vnc_warning_switch_and_keeps_the_protocol() {
        let mut vnc = ferrolink_core::model::Connection::new("mac.example");
        vnc.protocol = ferrolink_core::model::Protocol::Vnc;
        vnc.vnc_without_warning = true;
        let data = ConnectionData {
            connections: vec![vnc],
            ..ConnectionData::default()
        };
        let change = store_change(Some(data), None, false);
        assert_eq!(
            change.connections[0].protocol,
            ferrolink_core::model::Protocol::Vnc
        );
        assert!(!change.connections[0].vnc_without_warning);
    }
}
