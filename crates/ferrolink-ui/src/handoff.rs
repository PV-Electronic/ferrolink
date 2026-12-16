//! Credentials handed between the launcher and its session processes, so that the keychain is
//! asked only once per connection and application run.
//!
//! A session that connected reports what worked on its standard output, a pipe to the launcher.
//! The launcher keeps it in memory only and writes it to the standard input of the next session
//! for the same connection. It is never put on a command line, in the environment, in a file or
//! in a log.

use std::io::BufRead as _;
use std::sync::Arc;

use ferrolink_core::model::ConnectionId;
use ferrolink_secrets::{Credentials, SecretError, SecretKey, SecretStore};
use secrecy::{ExposeSecret as _, SecretString};
use zeroize::Zeroizing;

/// Environment variable that tells a session process to read one line from standard input.
pub(crate) const HANDOFF_VAR: &str = "FERROLINK_HANDOFF";
/// First word of a credentials line.
const PREFIX: &str = "credentials";

fn hex(text: &str) -> Zeroizing<String> {
    use std::fmt::Write as _;
    let mut out = Zeroizing::new(String::with_capacity(text.len() * 2 + 1));
    // A leading marker, so that an empty value is still a word.
    out.push('x');
    for byte in text.bytes() {
        let _ = write!(*out, "{byte:02x}");
    }
    out
}

fn unhex(word: &str) -> Option<Zeroizing<String>> {
    let digits = word.strip_prefix('x')?;
    if !digits.is_ascii() || digits.len() % 2 != 0 {
        return None;
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(digits.len() / 2));
    for start in (0..digits.len()).step_by(2) {
        bytes.push(u8::from_str_radix(&digits[start..start + 2], 16).ok()?);
    }
    std::str::from_utf8(&bytes)
        .ok()
        .map(|text| Zeroizing::new(text.to_owned()))
}

/// The line that carries `creds` of connection `id`.
pub(crate) fn encode(id: ConnectionId, creds: &Credentials) -> Zeroizing<String> {
    let domain = creds.domain.as_deref().map(hex);
    Zeroizing::new(format!(
        "{PREFIX} {id} {} {} {}",
        *hex(&creds.username),
        domain.as_ref().map_or("-", |d| d.as_str()),
        *hex(creds.password.expose_secret()),
    ))
}

/// Reads a line made by `encode`; `None` for anything else.
pub(crate) fn decode(line: &str) -> Option<(ConnectionId, Credentials)> {
    let mut words = line.split(' ');
    if words.next()? != PREFIX {
        return None;
    }
    let id = words.next()?.parse().ok()?;
    let username = unhex(words.next()?)?.to_string();
    let domain = match words.next()? {
        "-" => None,
        word => Some(unhex(word)?.to_string()),
    };
    let password = SecretString::from(unhex(words.next()?)?.to_string());
    Some((
        id,
        Credentials {
            username,
            domain,
            password,
        },
    ))
}

/// A credential store that answers for one connection from what the launcher handed over.
struct Handed {
    inner: Arc<dyn SecretStore>,
    id: ConnectionId,
    credentials: Credentials,
}

impl SecretStore for Handed {
    fn get(&self, key: &SecretKey) -> Result<Option<Credentials>, SecretError> {
        match key {
            SecretKey::Connection(id) if *id == self.id => Ok(Some(self.credentials.clone())),
            _ => self.inner.get(key),
        }
    }

    fn set(&self, key: &SecretKey, creds: &Credentials) -> Result<(), SecretError> {
        self.inner.set(key, creds)
    }

    fn delete(&self, key: &SecretKey) -> Result<(), SecretError> {
        self.inner.delete(key)
    }
}

/// In a session process: the store to use, which holds the handed credentials if the launcher
/// sent any.
pub(crate) fn receive(inner: Arc<dyn SecretStore>) -> Arc<dyn SecretStore> {
    if std::env::var_os(HANDOFF_VAR).is_none() {
        return inner;
    }
    let mut line = Zeroizing::new(String::new());
    if std::io::stdin().lock().read_line(&mut line).is_err() {
        return inner;
    }
    match decode(line.trim_end()) {
        Some((id, credentials)) => Arc::new(Handed {
            inner,
            id,
            credentials,
        }),
        None => inner,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_round_trip() {
        let id = ConnectionId::from_u128(7);
        for domain in [None, Some(String::new()), Some("CORP".to_owned())] {
            let creds = Credentials {
                username: "a user".to_owned(),
                domain: domain.clone(),
                password: SecretString::from("p w\u{e4}\u{df} -x".to_owned()),
            };
            let (got_id, got) = decode(&encode(id, &creds)).expect("decode");
            assert_eq!(got_id, id);
            assert_eq!(got.username, "a user");
            assert_eq!(got.domain, domain);
            assert_eq!(got.password.expose_secret(), "p w\u{e4}\u{df} -x");
        }
        assert!(decode("connected").is_none());
        assert!(decode("credentials nonsense x - x").is_none());
    }
}
