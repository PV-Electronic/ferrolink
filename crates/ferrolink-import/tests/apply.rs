//! Writing an import plan into the store (V-014).

use std::time::Instant;

use ferrolink_core::model::{CertPin, Connection, ConnectionSettings, Folder, FolderId, Profile};
use ferrolink_core::store::{Store, StoreError, StorePaths};
use ferrolink_import::api::{apply_import, ImportError, ImportOptions, ImportPlan};
use ferrolink_secrets::{Credentials, MemoryStore, SecretError, SecretKey, SecretStore};
use secrecy::{ExposeSecret, SecretString};
use uuid::Uuid;

/// A store in a temporary folder.
fn open(dir: &tempfile::TempDir) -> Store {
    Store::open(StorePaths::in_dir(dir.path())).expect("store opens")
}

/// A folder with a new id.
fn folder(name: &str, parent: Option<FolderId>) -> Folder {
    Folder {
        id: Uuid::new_v4(),
        name: name.to_owned(),
        parent,
        settings: ConnectionSettings::default(),
        profile: None,
    }
}

/// A connection with a new id, named after its host.
fn conn(host: &str, folder: Option<FolderId>) -> Connection {
    let mut c = Connection::new(host);
    c.folder = folder;
    c
}

/// Credentials with a placeholder password.
fn creds() -> Credentials {
    Credentials {
        username: "alice".to_owned(),
        domain: None,
        password: SecretString::from("PLACEHOLDER".to_owned()),
    }
}

/// A secret store whose writes always fail.
#[derive(Default)]
struct FailingSecrets;

impl SecretStore for FailingSecrets {
    fn get(&self, _key: &SecretKey) -> Result<Option<Credentials>, SecretError> {
        Ok(None)
    }
    fn set(&self, _key: &SecretKey, _creds: &Credentials) -> Result<(), SecretError> {
        Err(SecretError::Backend("refused".to_owned()))
    }
    fn delete(&self, _key: &SecretKey) -> Result<(), SecretError> {
        Ok(())
    }
}

fn options() -> ImportOptions {
    ImportOptions::default()
}

#[test]
fn apply_import_under_folder() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut store = open(&dir);
    let parent = folder("Parent", None);
    let parent_id = parent.id;
    store.upsert_folder(parent).expect("folder");
    let imported = folder("Imported", None);
    let imported_id = imported.id;
    let c = conn("web1.example.com", Some(imported_id));
    let plan = ImportPlan {
        folders: vec![imported],
        connections: vec![c.clone()],
        ..ImportPlan::default()
    };
    let opts = ImportOptions {
        under: Some(parent_id),
        ..options()
    };
    let summary = apply_import(plan, &mut store, &MemoryStore::default(), &opts).expect("applies");
    assert_eq!(summary.folders, 1);
    assert_eq!(summary.connections, 1);
    let folder_now = store.folder(imported_id).expect("folder written");
    assert_eq!(folder_now.parent, Some(parent_id));
    assert_eq!(
        store.get(c.id).expect("connection written").folder,
        Some(imported_id)
    );
}

#[test]
fn apply_skips_existing_with_inherited_port() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut store = open(&dir);
    let mut f = folder("Servers", None);
    f.settings.port = Some(3390);
    let fid = f.id;
    store.upsert_folder(f).expect("folder");
    store
        .upsert_connection(conn("srv.example.com", Some(fid)))
        .expect("existing");

    // Same host and name, port 3390 from the plan equals the inherited port: skipped.
    let mut same = conn("srv.example.com", None);
    same.settings.port = Some(3390);
    // Same host and name but another port: a different connection, imported.
    let mut other = conn("srv.example.com", None);
    other.settings.port = Some(3389);
    let plan = ImportPlan {
        connections: vec![same, other],
        ..ImportPlan::default()
    };
    let opts = ImportOptions {
        skip_existing: true,
        ..options()
    };
    let summary = apply_import(plan, &mut store, &MemoryStore::default(), &opts).expect("applies");
    assert_eq!(summary.skipped_existing, 1);
    assert_eq!(summary.connections, 1);
    assert_eq!(store.connections().len(), 2);
}

#[test]
fn apply_merges_same_folder() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut store = open(&dir);
    let mut existing = folder("Servers", None);
    existing.settings.port = Some(2000);
    let existing_id = existing.id;
    store.upsert_folder(existing).expect("folder");

    let mut from_plan = folder("servers", None);
    from_plan.settings.port = Some(3000);
    let c = conn("new.example.com", Some(from_plan.id));
    let plan = ImportPlan {
        folders: vec![from_plan],
        connections: vec![c.clone()],
        ..ImportPlan::default()
    };
    let summary =
        apply_import(plan, &mut store, &MemoryStore::default(), &options()).expect("applies");
    assert_eq!(summary.folders, 0, "merged folders are not counted");
    assert_eq!(store.folders().len(), 1);
    assert_eq!(
        store.folder(existing_id).expect("kept").settings.port,
        Some(2000)
    );
    assert_eq!(store.get(c.id).expect("written").folder, Some(existing_id));
}

#[test]
fn apply_twice_adds_nothing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut store = open(&dir);
    let f = folder("Lab", None);
    let c1 = conn("a.example.com", Some(f.id));
    let c2 = conn("b.example.com", Some(f.id));
    let plan = ImportPlan {
        folders: vec![f],
        connections: vec![c1, c2],
        ..ImportPlan::default()
    };
    let opts = ImportOptions {
        skip_existing: true,
        ..options()
    };
    let secrets = MemoryStore::default();
    let first = apply_import(plan.clone(), &mut store, &secrets, &opts).expect("first");
    assert_eq!((first.folders, first.connections), (1, 2));
    let second = apply_import(plan, &mut store, &secrets, &opts).expect("second");
    assert_eq!(
        (second.folders, second.connections, second.skipped_existing),
        (0, 0, 2)
    );
    assert_eq!(store.connections().len(), 2);
    assert_eq!(store.folders().len(), 1);
}

#[test]
fn passwords_only_when_asked() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut store = open(&dir);
    let c = conn("pw.example.com", None);
    let plan = ImportPlan {
        connections: vec![c.clone()],
        credentials: vec![(c.id, creds())],
        ..ImportPlan::default()
    };
    let secrets = MemoryStore::default();
    let summary = apply_import(plan.clone(), &mut store, &secrets, &options()).expect("applies");
    assert_eq!(summary.passwords, 0);
    assert!(secrets
        .get(&SecretKey::Connection(c.id))
        .expect("get")
        .is_none());

    // A second store, so that the connection id is free again.
    let other_dir = tempfile::tempdir().expect("tempdir");
    let mut other = open(&other_dir);
    let opts = ImportOptions {
        save_passwords: true,
        ..options()
    };
    let summary = apply_import(plan, &mut other, &secrets, &opts).expect("applies");
    assert_eq!(summary.passwords, 1);
    let saved = secrets.get(&SecretKey::Connection(c.id)).expect("get");
    assert_eq!(saved.map(|s| s.username).as_deref(), Some("alice"));
}

#[test]
fn failed_password_keeps_the_import() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut store = open(&dir);
    let c = conn("fail.example.com", None);
    let plan = ImportPlan {
        connections: vec![c.clone()],
        credentials: vec![(c.id, creds())],
        ..ImportPlan::default()
    };
    let opts = ImportOptions {
        save_passwords: true,
        ..options()
    };
    let summary = apply_import(plan, &mut store, &FailingSecrets, &opts).expect("import kept");
    assert_eq!(summary.connections, 1);
    assert_eq!(summary.passwords, 0);
    assert!(store.get(c.id).is_some());
    assert!(summary.warnings.contains(
        &"1 password could not be saved. FerroLink will ask for it when you connect.".to_owned()
    ));
}

#[test]
fn apply_clears_legacy_and_pin() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut store = open(&dir);
    let mut f = folder("Lab", None);
    f.settings.legacy_security = Some(true);
    let mut c = conn("pin.example.com", Some(f.id));
    c.settings.legacy_security = Some(true);
    c.cert_pin = Some(CertPin {
        sha256_hex: "00".repeat(32),
        subject: "CN=pin".to_owned(),
        first_seen: Default::default(),
    });
    let plan = ImportPlan {
        folders: vec![f.clone()],
        connections: vec![c.clone()],
        ..ImportPlan::default()
    };
    apply_import(plan, &mut store, &MemoryStore::default(), &options()).expect("applies");
    assert_eq!(
        store.folder(f.id).expect("folder").settings.legacy_security,
        None
    );
    let written = store.get(c.id).expect("connection");
    assert_eq!(written.settings.legacy_security, None);
    assert!(written.cert_pin.is_none());
}

#[test]
fn failed_batch_saves_no_password() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut store = open(&dir);
    // Fill a chain of folders until the store refuses one more level.
    let mut parent: Option<FolderId> = None;
    for level in 0..100 {
        let f = folder(&format!("level{level}"), parent);
        let id = f.id;
        if store.upsert_folder(f).is_err() {
            break;
        }
        parent = Some(id);
    }
    let deepest = parent.expect("chain has a deepest folder");
    let child = folder("too deep", None);
    let c = conn("deep.example.com", Some(child.id));
    let plan = ImportPlan {
        folders: vec![child],
        connections: vec![c.clone()],
        credentials: vec![(c.id, creds())],
        ..ImportPlan::default()
    };
    let secrets = MemoryStore::default();
    let opts = ImportOptions {
        under: Some(deepest),
        save_passwords: true,
        ..options()
    };
    let result = apply_import(plan, &mut store, &secrets, &opts);
    assert!(matches!(result, Err(ImportError::Store(_))), "{result:?}");
    assert!(store.get(c.id).is_none());
    assert!(secrets
        .get(&SecretKey::Connection(c.id))
        .expect("get")
        .is_none());
}

#[test]
fn missing_under_folder_is_refused() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut store = open(&dir);
    let opts = ImportOptions {
        under: Some(Uuid::new_v4()),
        ..options()
    };
    let result = apply_import(
        ImportPlan::default(),
        &mut store,
        &MemoryStore::default(),
        &opts,
    );
    assert!(matches!(
        result,
        Err(ImportError::Store(StoreError::FolderNotFound(_)))
    ));
}

#[test]
fn two_thousand_connections_apply_in_one_write() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut store = open(&dir);
    let f = folder("Bulk", None);
    let connections: Vec<Connection> = (0..2000)
        .map(|i| conn(&format!("host{i}.example.com"), Some(f.id)))
        .collect();
    let plan = ImportPlan {
        folders: vec![f],
        connections,
        ..ImportPlan::default()
    };
    let started = Instant::now();
    let summary =
        apply_import(plan, &mut store, &MemoryStore::default(), &options()).expect("applies");
    let elapsed = started.elapsed();
    assert_eq!(summary.connections, 2000);
    assert_eq!(store.connections().len(), 2000);
    assert!(elapsed.as_secs_f64() < 1.0, "took {elapsed:?}");
}

/// A credentials profile with a new id.
fn profile(name: &str, user: &str, domain: Option<&str>) -> Profile {
    Profile {
        id: Uuid::new_v4(),
        name: name.to_owned(),
        settings: ConnectionSettings {
            username: Some(user.to_owned()),
            domain: domain.map(str::to_owned),
            ..ConnectionSettings::default()
        },
        notes: String::new(),
    }
}

/// Credentials with a given password, for the profile's login.
fn creds_with(user: &str, domain: Option<&str>, password: &str) -> Credentials {
    Credentials {
        username: user.to_owned(),
        domain: domain.map(str::to_owned),
        password: SecretString::from(password.to_owned()),
    }
}

/// A plan with one folder holding one connection that uses the profile, and the profile password.
fn profile_plan(p: &Profile, password: &str) -> ImportPlan {
    let f = folder("Lab", None);
    let mut c = conn("lab.example.com", Some(f.id));
    c.profile = Some(p.id);
    let login = p.settings.username.clone().unwrap_or_default();
    ImportPlan {
        folders: vec![f],
        connections: vec![c],
        profiles: vec![p.clone()],
        profile_passwords: vec![(
            p.id,
            creds_with(&login, p.settings.domain.as_deref(), password),
        )],
        ..ImportPlan::default()
    }
}

#[test]
fn profile_is_created_once_with_its_password_when_asked() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut store = open(&dir);
    let p = profile("Admins", "admin", Some("CORP"));
    let secrets = MemoryStore::default();
    let opts = ImportOptions {
        save_passwords: true,
        ..options()
    };
    let summary =
        apply_import(profile_plan(&p, "pw-admin"), &mut store, &secrets, &opts).expect("applies");
    assert_eq!(summary.credentials, 1);
    assert_eq!(summary.passwords, 1);
    assert_eq!(store.profiles().len(), 1);
    assert_eq!(store.profiles()[0].id, p.id);
    assert_eq!(store.connections()[0].profile, Some(p.id));
    let saved = secrets
        .get(&SecretKey::Profile(p.id))
        .expect("reads")
        .expect("saved");
    assert_eq!(saved.password.expose_secret(), "pw-admin");
}

#[test]
fn profile_without_save_box_is_written_without_password() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut store = open(&dir);
    let p = profile("Admins", "admin", None);
    let secrets = MemoryStore::default();
    let summary =
        apply_import(profile_plan(&p, "pw"), &mut store, &secrets, &options()).expect("applies");
    assert_eq!(summary.credentials, 1);
    assert_eq!(summary.passwords, 0);
    assert_eq!(store.profiles().len(), 1);
    assert!(secrets
        .get(&SecretKey::Profile(p.id))
        .expect("reads")
        .is_none());
}

#[test]
fn existing_credential_is_reused_and_its_password_kept() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut store = open(&dir);
    let existing = profile("Admins", "alice", Some("CORP"));
    store.upsert_profile(existing.clone()).expect("profile");
    let secrets = MemoryStore::default();
    secrets
        .set(
            &SecretKey::Profile(existing.id),
            &creds_with("alice", Some("CORP"), "old-password"),
        )
        .expect("set");
    let incoming = profile("admins", "ALICE", Some("corp"));
    let opts = ImportOptions {
        save_passwords: true,
        ..options()
    };
    let summary = apply_import(
        profile_plan(&incoming, "new-password"),
        &mut store,
        &secrets,
        &opts,
    )
    .expect("applies");
    assert_eq!(summary.credentials, 0);
    assert_eq!(summary.passwords, 0);
    assert_eq!(store.profiles().len(), 1, "no second credential");
    assert_eq!(store.connections()[0].profile, Some(existing.id));
    let kept = secrets
        .get(&SecretKey::Profile(existing.id))
        .expect("reads")
        .expect("kept");
    assert_eq!(kept.password.expose_secret(), "old-password");
}

#[test]
fn same_name_with_other_login_gets_a_number() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut store = open(&dir);
    store
        .upsert_profile(profile("Admins", "bob", None))
        .expect("profile");
    let incoming = profile("Admins", "alice", None);
    let summary = apply_import(
        profile_plan(&incoming, "pw"),
        &mut store,
        &MemoryStore::default(),
        &options(),
    )
    .expect("applies");
    assert_eq!(summary.credentials, 1);
    let names: Vec<&str> = store.profiles().iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, vec!["Admins", "Admins (2)"]);
    assert_eq!(store.connections()[0].profile, Some(incoming.id));
}

#[test]
fn skipped_connection_creates_no_credential() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut store = open(&dir);
    store
        .upsert_connection(conn("lab.example.com", None))
        .expect("existing connection");
    let p = profile("Admins", "admin", None);
    let opts = ImportOptions {
        skip_existing: true,
        save_passwords: true,
        ..options()
    };
    let secrets = MemoryStore::default();
    let summary =
        apply_import(profile_plan(&p, "pw"), &mut store, &secrets, &opts).expect("applies");
    assert_eq!(summary.skipped_existing, 1);
    assert_eq!(summary.connections, 0);
    assert_eq!(summary.credentials, 0);
    assert_eq!(summary.passwords, 0);
    assert!(store.profiles().is_empty());
    assert!(secrets
        .get(&SecretKey::Profile(p.id))
        .expect("reads")
        .is_none());
}
