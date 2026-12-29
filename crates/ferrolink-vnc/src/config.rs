//! Settings of one VNC connection.

use std::fmt;
use std::sync::Arc;

use secrecy::{ExposeSecret, SecretString};

/// Keysyms sent for the Mac modifier keys.
///
/// Which values macOS Screen Sharing really expects is not verified yet. The defaults are the X11
/// names `Super_L` (0xFFEB) for Command and `Alt_L` (0xFFE9) for Option. If the keys come out
/// wrong on a Mac, change them here; no other code depends on the values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyMapping {
    /// Keysym for the left and right Windows key, which is the Mac Command key.
    pub command: u32,
    /// Keysym for Alt, which is the Mac Option key. AltGr always sends 0xFE03.
    pub option: u32,
}

impl Default for KeyMapping {
    fn default() -> Self {
        Self {
            command: 0xFFEB,
            option: 0xFFE9,
        }
    }
}

/// Everything needed to start a VNC session.
pub struct VncConfig {
    /// Server host name or address.
    pub host: String,
    /// Server port, usually 5900.
    pub port: u16,
    /// Apple account name for the Apple login. May be empty.
    pub username: String,
    /// VNC or Apple account password. Never logged.
    pub password: SecretString,
    /// Keysyms for the Mac modifier keys.
    pub keys: KeyMapping,
    /// Ask the server to share the desktop with other clients.
    pub shared: bool,
    /// Called after every event push.
    pub wake_ui: Arc<dyn Fn() + Send + Sync>,
}

impl VncConfig {
    /// The password, exposed only where the login uses it.
    pub(crate) fn password_text(&self) -> &str {
        self.password.expose_secret()
    }

    /// True when no password is set.
    pub(crate) fn password_is_empty(&self) -> bool {
        self.password_text().is_empty()
    }
}

impl fmt::Debug for VncConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VncConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &"<redacted>")
            .field("password", &"<redacted>")
            .field("keys", &self.keys)
            .field("shared", &self.shared)
            .finish_non_exhaustive()
    }
}
