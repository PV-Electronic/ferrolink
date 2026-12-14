//! Owned by T-015: in-memory store for tests and `/public` mode.

use std::collections::HashMap;

use parking_lot::Mutex;

use crate::api::{Credentials, SecretError, SecretKey, SecretStore};

/// One stored credential: username, domain and password.
type Entry = (String, Option<String>, secrecy::SecretString);

/// In-memory store for tests and `/public` mode; create it with `MemoryStore::default()`.
#[derive(Default)]
pub struct MemoryStore {
    entries: Mutex<HashMap<SecretKey, Entry>>,
}

impl SecretStore for MemoryStore {
    fn get(&self, key: &SecretKey) -> Result<Option<Credentials>, SecretError> {
        let entries = self.entries.lock();
        Ok(entries
            .get(key)
            .map(|(username, domain, password)| Credentials {
                username: username.clone(),
                domain: domain.clone(),
                password: password.clone(),
            }))
    }

    fn set(&self, key: &SecretKey, creds: &Credentials) -> Result<(), SecretError> {
        self.entries.lock().insert(
            key.clone(),
            (
                creds.username.clone(),
                creds.domain.clone(),
                creds.password.clone(),
            ),
        );
        Ok(())
    }

    fn delete(&self, key: &SecretKey) -> Result<(), SecretError> {
        self.entries.lock().remove(key);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use secrecy::{ExposeSecret, SecretString};

    fn creds(user: &str, pw: &str) -> Credentials {
        Credentials::from_input(user, Some("CORP"), SecretString::from(pw.to_owned()))
    }

    #[test]
    fn memory_store_roundtrip() {
        let store = MemoryStore::default();
        let key = SecretKey::Profile(uuid::Uuid::new_v4());
        assert!(store.get(&key).expect("get").is_none());

        store.set(&key, &creds("alice", "first")).expect("set");
        let got = store.get(&key).expect("get").expect("present");
        assert_eq!(got.username, "alice");
        assert_eq!(got.domain.as_deref(), Some("CORP"));
        assert_eq!(got.password.expose_secret(), "first");

        store.set(&key, &creds("bob", "second")).expect("replace");
        let got = store.get(&key).expect("get").expect("present");
        assert_eq!(got.username, "bob");
        assert_eq!(got.password.expose_secret(), "second");
    }

    #[test]
    fn memory_store_delete_missing_ok() {
        let store = MemoryStore::default();
        let key = SecretKey::Ssh(uuid::Uuid::new_v4());
        store.delete(&key).expect("deleting a missing key is ok");

        store.set(&key, &creds("alice", "pw")).expect("set");
        store.delete(&key).expect("delete");
        assert!(store.get(&key).expect("get").is_none());
        store.delete(&key).expect("second delete is ok");
    }

    #[test]
    fn memory_store_keys_are_independent() {
        let store = MemoryStore::default();
        let id = uuid::Uuid::new_v4();
        store
            .set(&SecretKey::Connection(id), &creds("conn-user", "c"))
            .expect("set");
        assert!(store.get(&SecretKey::Gateway(id)).expect("get").is_none());
    }
}
