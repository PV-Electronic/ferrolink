//! The update check: reads `version.json` of the latest GitHub release, only when the user asks.
//! The request carries no user data, and nothing is downloaded or installed.

use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::Duration;

use semver::Version;
use serde::Deserialize;

/// The repository on GitHub.
pub const REPOSITORY_URL: &str = "https://github.com/PVAutomationAndAI/ferrolink";

const TIMEOUT: Duration = Duration::from_secs(10);
/// The version file is a few lines; anything bigger is not it.
const MAX_BYTES: usize = 16 * 1024;

#[derive(Debug, Deserialize)]
struct VersionFile {
    version: String,
    release_url: String,
}

/// What a check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// This version is the latest one, or newer.
    UpToDate,
    /// A newer version, with the page of its release.
    Newer { version: String, url: String },
    /// Why the check failed, in words for the user.
    Failed(String),
}

/// A running check.
pub struct Check(Receiver<Outcome>);

impl Check {
    /// Starts the request in the background; `wake` runs when the answer is there.
    pub fn start(wake: impl FnOnce() + Send + 'static) -> Self {
        let (send, receive) = channel();
        std::thread::spawn(move || {
            let outcome = fetch().map_or_else(Outcome::Failed, |body| {
                evaluate(env!("CARGO_PKG_VERSION"), &body)
            });
            // The page may be closed by now.
            let _ = send.send(outcome);
            wake();
        });
        Self(receive)
    }

    /// The result, once it is there.
    pub fn poll(&self) -> Option<Outcome> {
        match self.0.try_recv() {
            Ok(outcome) => Some(outcome),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                Some(Outcome::Failed("The check stopped unexpectedly".to_owned()))
            }
        }
    }
}

fn fetch() -> Result<Vec<u8>, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|err| failed(&err))?;
    runtime.block_on(async {
        let client = reqwest::Client::builder()
            .https_only(true)
            .timeout(TIMEOUT)
            .user_agent("FerroLink")
            .build()
            .map_err(|err| failed(&err))?;
        let url = format!("{REPOSITORY_URL}/releases/latest/download/version.json");
        let mut response = client.get(url).send().await.map_err(|err| failed(&err))?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Err("No release with version information has been published yet".to_owned());
        }
        if !response.status().is_success() {
            return Err(format!("GitHub answered {}", response.status()));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|err| failed(&err))? {
            body.extend_from_slice(&chunk);
            if body.len() > MAX_BYTES {
                return Err("The version file is too large".to_owned());
            }
        }
        Ok(body)
    })
}

/// Logs the cause; the user gets the short version.
fn failed(error: &dyn std::error::Error) -> String {
    tracing::warn!(error = %error, "update check failed");
    "GitHub could not be reached. Check the network connection".to_owned()
}

/// Compares the version file with `current`. The file is untrusted: only a link into this
/// repository's releases is accepted.
fn evaluate(current: &str, body: &[u8]) -> Outcome {
    let unreadable = || Outcome::Failed("The version file could not be read".to_owned());
    let Ok(file) = serde_json::from_slice::<VersionFile>(body) else {
        return unreadable();
    };
    let (Ok(latest), Ok(current)) = (Version::parse(&file.version), Version::parse(current)) else {
        return unreadable();
    };
    if latest <= current {
        return Outcome::UpToDate;
    }
    let releases = format!("{REPOSITORY_URL}/releases/");
    let plain = file
        .release_url
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "-._/:+".contains(c));
    if !file.release_url.starts_with(&releases) || !plain || file.release_url.contains("..") {
        return unreadable();
    }
    Outcome::Newer {
        version: latest.to_string(),
        url: file.release_url,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(version: &str, url: &str) -> Vec<u8> {
        format!(r#"{{"version":"{version}","released":"2026-01-01","release_url":"{url}"}}"#)
            .into_bytes()
    }

    #[test]
    fn only_a_higher_version_is_newer() {
        let url = format!("{REPOSITORY_URL}/releases/tag/v0.10.0");
        for old in ["0.2.0", "0.1.9", "0.10.0-rc.1"] {
            assert_eq!(evaluate("0.10.0", &file(old, &url)), Outcome::UpToDate);
        }
        assert_eq!(
            evaluate("0.9.0", &file("0.10.0", &url)),
            Outcome::Newer {
                version: "0.10.0".to_owned(),
                url
            }
        );
    }

    #[test]
    fn a_link_elsewhere_is_refused() {
        for url in [
            "https://example.com/releases/",
            "https://github.com/PVAutomationAndAI/ferrolink-evil/releases/x",
            "https://github.com/PVAutomationAndAI/ferrolink/releases/../../../other",
            "https://github.com/PVAutomationAndAI/ferrolink/releases/%2e%2e",
        ] {
            let outcome = evaluate("0.1.0", &file("0.2.0", url));
            assert!(matches!(outcome, Outcome::Failed(_)), "{url}: {outcome:?}");
        }
    }

    #[test]
    fn nonsense_is_a_failure() {
        for body in [&b"<html>"[..], br#"{"version":"x","release_url":""}"#] {
            assert!(matches!(evaluate("0.1.0", body), Outcome::Failed(_)));
        }
    }
}
