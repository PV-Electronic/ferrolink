//! Owned by T-027: operating system integration.

use std::path::PathBuf;

/// Starts collecting files the OS asks the application to open. Call before the event loop runs
/// (`run_app` / `run_native`); `wake` runs when files arrived. Does nothing off macOS.
pub fn install_open_handler(wake: impl Fn() + Send + Sync + 'static) {
    crate::platform::install_open_handler(wake);
}

/// Returns and clears the files received so far. Never blocks.
pub fn take_opened_files() -> Vec<PathBuf> {
    crate::platform::take_opened_files()
}
