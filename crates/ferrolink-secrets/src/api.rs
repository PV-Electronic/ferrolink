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
        user_input: &str,
        domain: Option<&str>,
        password: secrecy::SecretString,
    ) -> Self {
        let input = user_input.trim();
        let (username, domain) = if let Some((dom, user)) = input.split_once('\\') {
            (user.trim().to_owned(), non_empty(dom))
        } else if input.contains('@') {
            // A UPN carries its own domain, so a separate domain is not used.
            (input.to_owned(), None)
        } else {
            (input.to_owned(), domain.and_then(non_empty))
        };
        Self {
            username,
            domain,
            password,
        }
    }
}

/// Trims a value and returns it, or `None` when nothing is left.
fn non_empty(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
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
        match self {
            Self::Connection(id) => format!("conn:{id}"),
            Self::Profile(id) => format!("profile:{id}"),
            Self::Gateway(id) => format!("gw:{id}"),
            Self::Ssh(id) => format!("ssh:{id}"),
        }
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
    match keyring::Entry::new(crate::keyring_store::SERVICE, "probe")
        .and_then(|entry| entry.get_password())
    {
        Ok(_) | Err(keyring::Error::NoEntry) => Box::new(KeyringStore),
        Err(e) => {
            tracing::warn!(
                error = %e,
                "system keychain unavailable; credentials are kept in memory for this session only"
            );
            Box::new(MemoryStore::default())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use secrecy::SecretString;

    fn pw() -> SecretString {
        SecretString::from("hunter2-test".to_owned())
    }

    #[test]
    fn from_input_backslash() {
        let c = Credentials::from_input("  CORP\\alice ", Some("ignored"), pw());
        assert_eq!(c.username, "alice");
        assert_eq!(c.domain.as_deref(), Some("CORP"));
    }

    #[test]
    fn from_input_upn() {
        let c = Credentials::from_input(" alice@corp.example ", Some("CORP"), pw());
        assert_eq!(c.username, "alice@corp.example");
        assert_eq!(c.domain, None);
    }

    #[test]
    fn from_input_plain_with_domain() {
        let c = Credentials::from_input(" alice ", Some(" CORP "), pw());
        assert_eq!(c.username, "alice");
        assert_eq!(c.domain.as_deref(), Some("CORP"));
        let none = Credentials::from_input("alice", Some("   "), pw());
        assert_eq!(none.domain, None);
    }

    #[test]
    fn debug_redacts_password() {
        let c = Credentials::from_input("CORP\\alice", None, pw());
        let shown = format!("{c:?}");
        assert!(!shown.contains("hunter2-test"), "password leaked: {shown}");
        assert!(shown.contains("<redacted>"));
        assert!(shown.contains("alice"));
    }

    #[test]
    fn account_names() {
        let id = uuid::Uuid::parse_str("6f1c2a3e-0000-4000-8000-000000000001").unwrap();
        assert_eq!(
            SecretKey::Connection(id).to_account(),
            "conn:6f1c2a3e-0000-4000-8000-000000000001"
        );
        assert_eq!(
            SecretKey::Profile(id).to_account(),
            "profile:6f1c2a3e-0000-4000-8000-000000000001"
        );
        assert_eq!(
            SecretKey::Gateway(id).to_account(),
            "gw:6f1c2a3e-0000-4000-8000-000000000001"
        );
        assert_eq!(
            SecretKey::Ssh(id).to_account(),
            "ssh:6f1c2a3e-0000-4000-8000-000000000001"
        );
    }
}
