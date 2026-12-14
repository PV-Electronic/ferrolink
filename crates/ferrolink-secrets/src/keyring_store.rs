//! Owned by T-015: OS keychain store.

use crate::api::{Credentials, SecretError, SecretKey, SecretStore};

/// OS keychain store: service "dev.ferrolink", value = JSON {username, domain, password}.
pub struct KeyringStore;

impl SecretStore for KeyringStore {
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
