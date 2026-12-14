//! Owned by T-015: in-memory store for tests and `/public` mode.

use crate::api::{Credentials, SecretError, SecretKey, SecretStore};

/// In-memory store for tests and `/public` mode; create it with `MemoryStore::default()`.
#[derive(Default)]
pub struct MemoryStore {
    _private: (),
}

impl SecretStore for MemoryStore {
    fn get(&self, _key: &SecretKey) -> Result<Option<Credentials>, SecretError> {
        todo!()
    }

    fn set(&self, _key: &SecretKey, _creds: &Credentials) -> Result<(), SecretError> {
        todo!()
    }

    fn delete(&self, _key: &SecretKey) -> Result<(), SecretError> {
        todo!()
    }
}
