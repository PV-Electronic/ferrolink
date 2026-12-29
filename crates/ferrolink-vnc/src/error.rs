//! Errors of the VNC client and their mapping to disconnect reasons.

use std::io;

use ferrolink_session::DisconnectReason;

/// A failure inside the VNC client.
#[derive(Debug, thiserror::Error)]
pub(crate) enum VncError {
    /// The network failed.
    #[error("network error: {0}")]
    Io(#[from] io::Error),
    /// The server sent data that breaks the protocol.
    #[error("protocol error: {0}")]
    Protocol(String),
    /// Login failed, or no login method this client supports is offered.
    #[error("{0}")]
    Auth(String),
    /// The server refused the connection and gave a reason.
    #[error("server refused the connection: {0}")]
    Refused(String),
    /// A time limit passed.
    #[error("{0} timed out")]
    Timeout(&'static str),
}

impl VncError {
    /// The disconnect reason the UI shows for this error.
    pub(crate) fn into_reason(self) -> DisconnectReason {
        match self {
            Self::Io(error) if error.kind() == io::ErrorKind::UnexpectedEof => {
                DisconnectReason::ServerClosed("the server closed the connection".to_owned())
            }
            Self::Io(error) => DisconnectReason::Network(error.to_string()),
            Self::Protocol(message) => DisconnectReason::Protocol(message),
            Self::Auth(message) => DisconnectReason::AuthFailed(message),
            Self::Refused(message) => DisconnectReason::ServerClosed(message),
            Self::Timeout(what) => DisconnectReason::Network(format!("{what} timed out")),
        }
    }
}

/// Shorthand for a protocol error.
pub(crate) fn protocol(message: impl Into<String>) -> VncError {
    VncError::Protocol(message.into())
}
