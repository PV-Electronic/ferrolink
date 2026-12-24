//! "Move Logins Here": turns the logins saved on single connections and folders into shared
//! credentials. Connections with the same user, domain and password share one credential.
//!
//! Three steps, so that keychain calls never run on the UI thread and nothing is lost half way:
//! [`read_logins`] and [`plan`] (nothing is written), [`write_passwords`] (the new shared
//! passwords), then `Store::assign_credentials` and, only after it worked, the removal of the old
//! own passwords.

use std::collections::{BTreeMap, HashSet};

use ferrolink_core::model::{ConnectionId, ConnectionSettings, FolderId, Profile, ProfileId};
use ferrolink_core::store::Store;
use ferrolink_secrets::{Credentials, SecretError, SecretKey, SecretStore};
use secrecy::{ExposeSecret, SecretString};

/// What the keychain is asked about: everything that could hold or use a login.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    /// Every connection: id, name, own user and domain, assigned credential.
    pub connections: Vec<(ConnectionId, String, Option<Credentials>, Option<ProfileId>)>,
    /// Folders that name their own user and have no default credential.
    pub folders: Vec<(FolderId, String, Credentials)>,
    /// The credentials that exist.
    pub profiles: Vec<Profile>,
}

/// The logins of the store, without passwords.
pub fn snapshot(store: &Store) -> Snapshot {
    let login = |s: &ConnectionSettings| {
        s.username
            .as_deref()
            .filter(|u| !u.trim().is_empty())
            .map(|u| Credentials::from_input(u, s.domain.as_deref(), SecretString::default()))
    };
    Snapshot {
        connections: store
            .connections()
            .iter()
            .map(|c| (c.id, c.name.clone(), login(&c.settings), c.profile))
            .collect(),
        folders: store
            .folders()
            .iter()
            .filter(|f| f.profile.is_none())
            .filter_map(|f| Some((f.id, store.folder_path(f.id), login(&f.settings)?)))
            .collect(),
        profiles: store.profiles().to_vec(),
    }
}

/// One shared credential of the plan and what moves to it.
#[derive(Debug, Clone)]
pub struct Move {
    /// The credential, new or existing.
    pub profile: Profile,
    /// Whether the credential has to be created.
    pub is_new: bool,
    /// The password to store for a new credential; `None` when none was saved.
    pub password: Option<Credentials>,
    /// Connections that move to it, with their names.
    pub connections: Vec<(ConnectionId, String)>,
    /// Folders that get it as default credential, with their paths.
    pub folders: Vec<(FolderId, String)>,
    /// Connections whose own saved password is removed afterwards.
    pub own_passwords: Vec<ConnectionId>,
}

/// What would happen.
#[derive(Debug, Clone, Default)]
pub struct Plan {
    /// One entry per credential.
    pub moves: Vec<Move>,
    /// Logins left where they are: no saved password, while the same user has different ones.
    pub left: usize,
}

/// A login found on a connection or folder.
struct Found {
    creds: Credentials,
    /// `None` when only the user name is known.
    password: Option<String>,
    owner: Owner,
}

enum Owner {
    Connection(ConnectionId, String, bool),
    Folder(FolderId, String),
}

fn account_key(creds: &Credentials) -> (String, String) {
    (
        creds.username.to_lowercase(),
        creds.domain.as_deref().unwrap_or_default().to_lowercase(),
    )
}

fn saved_password(creds: &Credentials) -> Option<String> {
    Some(creds.password.expose_secret().to_owned()).filter(|p| !p.is_empty())
}

/// Reads the keychain for the snapshot and builds the plan. Writes nothing.
pub fn read_and_plan(snapshot: Snapshot, secrets: &dyn SecretStore) -> Result<Plan, SecretError> {
    let mut found = Vec::new();
    for (id, name, login, profile) in snapshot.connections {
        let own = secrets
            .get(&SecretKey::Connection(id))?
            .filter(|c| !c.username.is_empty());
        // A connection that already uses a credential and has no own password is done.
        let (creds, has_own) = match (own, login) {
            (Some(own), _) => (own, true),
            (None, Some(login)) if profile.is_none() => (login, false),
            _ => continue,
        };
        found.push(Found {
            password: saved_password(&creds),
            creds,
            owner: Owner::Connection(id, name, has_own),
        });
    }
    for (id, path, creds) in snapshot.folders {
        found.push(Found {
            password: None,
            creds,
            owner: Owner::Folder(id, path),
        });
    }
    let mut existing = Vec::new();
    for profile in &snapshot.profiles {
        let stored = secrets.get(&SecretKey::Profile(profile.id))?;
        let creds = Credentials::from_input(
            profile.settings.username.as_deref().unwrap_or_default(),
            profile.settings.domain.as_deref(),
            SecretString::default(),
        );
        existing.push((
            account_key(&creds),
            stored.as_ref().and_then(saved_password),
            profile.clone(),
        ));
    }
    Ok(plan(found, existing, &snapshot.profiles))
}

/// User and domain, lower case.
type Account = (String, String);
/// Logins that can share a credential: the same account and the same password.
type Group = (Account, Option<String>);
type Existing = (Account, Option<String>, Profile);

fn plan(found: Vec<Found>, existing: Vec<Existing>, profiles: &[Profile]) -> Plan {
    // Accounts that have at least one password somewhere.
    let with_password: HashSet<(String, String)> = found
        .iter()
        .filter(|f| f.password.is_some())
        .map(|f| account_key(&f.creds))
        .chain(
            existing
                .iter()
                .filter(|e| e.1.is_some())
                .map(|e| e.0.clone()),
        )
        .collect();
    let mut groups: BTreeMap<Group, Vec<Found>> = BTreeMap::new();
    let mut left = 0;
    for item in found {
        let account = account_key(&item.creds);
        // Never give a server a password it did not have.
        if item.password.is_none() && with_password.contains(&account) {
            left += 1;
            continue;
        }
        groups
            .entry((account, item.password.clone()))
            .or_default()
            .push(item);
    }
    let mut names: HashSet<String> = profiles.iter().map(|p| p.name.to_lowercase()).collect();
    let mut moves = Vec::new();
    for ((account, password), items) in groups {
        let Some(first) = items.first().map(|f| f.creds.clone()) else {
            continue;
        };
        let same = existing
            .iter()
            .find(|e| e.0 == account && e.1 == password)
            .map(|e| e.2.clone());
        let is_new = same.is_none();
        let profile = same.unwrap_or_else(|| new_profile(&first, &mut names));
        let mut entry = Move {
            profile,
            is_new,
            password: (is_new && password.is_some()).then_some(first),
            connections: Vec::new(),
            folders: Vec::new(),
            own_passwords: Vec::new(),
        };
        for item in items {
            match item.owner {
                Owner::Connection(id, name, has_own) => {
                    entry.connections.push((id, name));
                    if has_own {
                        entry.own_passwords.push(id);
                    }
                }
                Owner::Folder(id, path) => entry.folders.push((id, path)),
            }
        }
        moves.push(entry);
    }
    Plan { moves, left }
}

/// A credential named like its account, with a number when the name is taken.
fn new_profile(creds: &Credentials, names: &mut HashSet<String>) -> Profile {
    let account = match &creds.domain {
        Some(domain) => format!("{domain}\\{}", creds.username),
        None => creds.username.clone(),
    };
    let mut name = account.clone();
    let mut number = 1;
    while !names.insert(name.to_lowercase()) {
        number += 1;
        name = format!("{account} ({number})");
    }
    Profile {
        id: ProfileId::new_v4(),
        name,
        settings: ConnectionSettings {
            username: Some(creds.username.clone()),
            domain: creds.domain.clone(),
            ..ConnectionSettings::default()
        },
        notes: String::new(),
    }
}

/// Stores the passwords of the new credentials. On a failure the ones written are removed again.
pub fn write_passwords(plan: &Plan, secrets: &dyn SecretStore) -> Result<(), SecretError> {
    let mut written = Vec::new();
    for entry in &plan.moves {
        let Some(creds) = &entry.password else {
            continue;
        };
        let key = SecretKey::Profile(entry.profile.id);
        if let Err(error) = secrets.set(&key, creds) {
            remove(secrets, &written);
            return Err(error);
        }
        written.push(key);
    }
    Ok(())
}

/// Removes keys; a failure is only logged.
pub fn remove(secrets: &dyn SecretStore, keys: &[SecretKey]) {
    for key in keys {
        if let Err(error) = secrets.delete(key) {
            tracing::warn!(%error, "could not remove a saved password");
        }
    }
}

/// Writes the store: creates the credentials and points connections and folders to them.
pub fn assign(plan: &Plan, store: &mut Store) -> Result<(), ferrolink_core::store::StoreError> {
    let profiles = plan
        .moves
        .iter()
        .filter(|m| m.is_new)
        .map(|m| m.profile.clone())
        .collect();
    let connections = plan
        .moves
        .iter()
        .flat_map(|m| m.connections.iter().map(|c| (c.0, m.profile.id)))
        .collect();
    let folders = plan
        .moves
        .iter()
        .flat_map(|m| m.folders.iter().map(|f| (f.0, m.profile.id)))
        .collect();
    store.assign_credentials(profiles, connections, folders)
}

#[cfg(test)]
mod tests {
    use ferrolink_core::model::Connection;
    use ferrolink_core::store::StorePaths;
    use ferrolink_secrets::MemoryStore;

    use super::*;

    fn creds(user: &str, password: &str) -> Credentials {
        Credentials::from_input(user, None, SecretString::from(password.to_owned()))
    }

    fn add(
        store: &mut Store,
        secrets: &MemoryStore,
        name: &str,
        login: (&str, &str),
    ) -> ConnectionId {
        let mut conn = Connection::new(name);
        conn.settings.username = Some(login.0.to_owned());
        let id = conn.id;
        store.upsert_connection(conn).unwrap();
        if !login.1.is_empty() {
            secrets
                .set(&SecretKey::Connection(id), &creds(login.0, login.1))
                .unwrap();
        }
        id
    }

    #[test]
    fn same_logins_share_one_credential_and_keep_their_password() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(StorePaths::in_dir(dir.path())).unwrap();
        let secrets = MemoryStore::default();
        let a = add(&mut store, &secrets, "a", (r"LAB\admin", "one"));
        let b = add(&mut store, &secrets, "b", (r"lab\Admin", "one"));
        let c = add(&mut store, &secrets, "c", (r"LAB\admin", "two"));
        let d = add(&mut store, &secrets, "d", (r"LAB\admin", ""));
        let e = add(&mut store, &secrets, "e", ("root", ""));

        let plan = read_and_plan(snapshot(&store), &secrets).unwrap();
        assert_eq!(plan.moves.len(), 3);
        assert_eq!(plan.left, 1, "d has no password while admin has two");
        write_passwords(&plan, &secrets).unwrap();
        assign(&plan, &mut store).unwrap();

        let login = |id| store.login_for(store.get(id).unwrap());
        assert_eq!(login(a), login(b));
        assert_ne!(login(a), login(c));
        assert!(login(d).is_none());
        assert!(login(e).is_some());
        assert_eq!(store.get(a).unwrap().settings.username, None);
        let shared = secrets
            .get(&SecretKey::Profile(login(c).unwrap()))
            .unwrap()
            .unwrap();
        assert_eq!(shared.password.expose_secret(), "two");

        // Running it again finds nothing new to move.
        let again = read_and_plan(snapshot(&store), &secrets).unwrap();
        assert!(again.moves.iter().all(|m| !m.is_new
            && m.own_passwords == m.connections.iter().map(|c| c.0).collect::<Vec<_>>()));
    }
}
