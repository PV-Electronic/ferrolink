//! Owned by T-015: OS keychain store.

use crate::api::{Credentials, SecretError, SecretKey, SecretStore};
use secrecy::{ExposeSecret, SecretString};
use zeroize::Zeroize;

/// Keychain service name used for every FerroLink entry.
pub(crate) const SERVICE: &str = "dev.ferrolink";

/// OS keychain store: service "dev.ferrolink", value = JSON {username, domain, password}.
pub struct KeyringStore;

/// The stored form of a credential. Its password is zeroized when dropped.
#[derive(serde::Serialize, serde::Deserialize)]
struct StoredCreds {
    username: String,
    domain: Option<String>,
    password: String,
}

impl Drop for StoredCreds {
    fn drop(&mut self) {
        self.password.zeroize();
    }
}

impl StoredCreds {
    /// Copies a credential into its stored form.
    fn from_credentials(creds: &Credentials) -> Self {
        Self {
            username: creds.username.clone(),
            domain: creds.domain.clone(),
            password: creds.password.expose_secret().to_owned(),
        }
    }

    /// Moves the values out, leaving the emptied password for `Drop` to zeroize.
    fn into_credentials(mut self) -> Credentials {
        Credentials {
            username: std::mem::take(&mut self.username),
            domain: self.domain.take(),
            password: SecretString::from(std::mem::take(&mut self.password)),
        }
    }
}

/// Maps a keyring error to a store error without echoing stored data.
fn backend(e: &keyring::Error) -> SecretError {
    SecretError::Backend(e.to_string())
}

/// Decodes the stored JSON. The JSON text is zeroized before returning.
fn decode(mut json: String) -> Result<Credentials, SecretError> {
    let parsed = serde_json::from_str::<StoredCreds>(&json);
    json.zeroize();
    parsed
        .map(StoredCreds::into_credentials)
        .map_err(|_| SecretError::Backend("stored credentials are not readable".to_owned()))
}

/// Encodes credentials as JSON. The caller must zeroize the result.
fn encode(creds: &Credentials) -> Result<String, SecretError> {
    let stored = StoredCreds::from_credentials(creds);
    serde_json::to_string(&stored)
        .map_err(|_| SecretError::Backend("credentials could not be encoded".to_owned()))
}

impl SecretStore for KeyringStore {
    fn get(&self, key: &SecretKey) -> Result<Option<Credentials>, SecretError> {
        let entry = keyring::Entry::new(SERVICE, &key.to_account()).map_err(|e| backend(&e))?;
        match entry.get_password() {
            Ok(json) => decode(json).map(Some),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(backend(&e)),
        }
    }

    fn set(&self, key: &SecretKey, creds: &Credentials) -> Result<(), SecretError> {
        let entry = keyring::Entry::new(SERVICE, &key.to_account()).map_err(|e| backend(&e))?;
        let mut json = encode(creds)?;
        let result = entry.set_password(&json).map_err(|e| backend(&e));
        json.zeroize();
        result
    }

    fn delete(&self, key: &SecretKey) -> Result<(), SecretError> {
        let entry = keyring::Entry::new(SERVICE, &key.to_account()).map_err(|e| backend(&e))?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(backend(&e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use secrecy::SecretString;

    #[test]
    fn stored_json_roundtrip() {
        let creds = Credentials {
            username: "alice@corp.example".to_owned(),
            domain: None,
            password: SecretString::from("p4ss-test".to_owned()),
        };
        let json = encode(&creds).expect("encodes");
        let back = decode(json).expect("decodes");
        assert_eq!(back.username, "alice@corp.example");
        assert_eq!(back.domain, None);
        assert_eq!(back.password.expose_secret(), "p4ss-test");
    }

    #[test]
    fn undecodable_json_is_a_backend_error_without_content() {
        let err = decode("{\"password\": \"leak-me\"".to_owned()).expect_err("must fail");
        let shown = err.to_string();
        assert!(!shown.contains("leak-me"), "content leaked: {shown}");
    }

    #[test]
    #[ignore = "touches real keychain"]
    fn keyring_roundtrip() {
        let store = KeyringStore;
        let key = SecretKey::Connection(uuid::Uuid::new_v4());
        let creds = Credentials::from_input(
            "CORP\\alice",
            None,
            SecretString::from("keyring-test-value".to_owned()),
        );
        store.set(&key, &creds).expect("set");
        let back = store.get(&key).expect("get").expect("present");
        assert_eq!(back.username, "alice");
        assert_eq!(back.domain.as_deref(), Some("CORP"));
        assert_eq!(back.password.expose_secret(), "keyring-test-value");
        store.delete(&key).expect("delete");
        assert!(store.get(&key).expect("get").is_none());
        store.delete(&key).expect("delete missing is ok");
    }
}
