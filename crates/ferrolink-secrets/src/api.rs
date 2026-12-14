//! Owned by T-015 (bodies only): the secret store contract (C6).

use ferrolink_core::model::{ConnectionId, ProfileId};

pub use crate::keyring_store::KeyringStore;
pub use crate::memory_store::MemoryStore;

/// User name, domain and password.
#[derive(Clone)]
pub struct Credentials {
    /// User name or UPN.
    pub username: String,
    /// Logon domain.
    pub domain: Option<String>,
    /// Password.
    pub password: secrecy::SecretString,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials")
            .field("username", &self.username)
            .field("domain", &self.domain)
            .field("password", &"<redacted>")
            .finish()
    }
}

impl Credentials {
    /// Accepts "DOMAIN\\user", "user@domain" or "user" (+ separate domain).
    pub fn from_input(
        _user_input: &str,
        _domain: Option<&str>,
        _password: secrecy::SecretString,
    ) -> Self {
        todo!()
    }
}

/// Which secret is meant.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SecretKey {
    /// Credentials of a connection.
    Connection(ConnectionId),
    /// Credentials of a profile.
    Profile(ProfileId),
    /// Gateway credentials of a connection.
    Gateway(ConnectionId),
    /// SSH credentials of a connection.
    Ssh(ConnectionId),
}

impl SecretKey {
    /// "conn:<uuid>", "profile:<uuid>", "gw:<uuid>", "ssh:<uuid>".
    pub fn to_account(&self) -> String {
        todo!()
    }
}

/// Secret store failures.
#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    /// No usable store on this system.
    #[error("secret store unavailable: {0}")]
    Unavailable(String),
    /// The store reported an error.
    #[error("secret store error: {0}")]
    Backend(String),
}

/// Storage for credentials.
pub trait SecretStore: Send + Sync {
    /// Reads credentials, `None` if nothing is stored.
    fn get(&self, key: &SecretKey) -> Result<Option<Credentials>, SecretError>;
    /// Stores or replaces credentials.
    fn set(&self, key: &SecretKey, creds: &Credentials) -> Result<(), SecretError>;
    /// Removes credentials; Ok if missing.
    fn delete(&self, key: &SecretKey) -> Result<(), SecretError>;
}

/// `KeyringStore`, or `MemoryStore` with a logged warning if the keyring is unavailable.
pub fn default_store() -> Box<dyn SecretStore> {
    todo!()
}
