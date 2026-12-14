//! Owned by T-027: files opened through Finder ("open documents" Apple event).

use std::path::PathBuf;

/// Registers the handler; does nothing yet.
pub(crate) fn install_open_handler(_wake: impl Fn() + Send + Sync + 'static) {
    tracing::debug!("platform::install_open_handler: not implemented yet");
}

/// Files received so far; empty for now.
pub(crate) fn take_opened_files() -> Vec<PathBuf> {
    Vec::new()
}
