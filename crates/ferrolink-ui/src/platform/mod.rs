//! Owned by C-0: selects the platform code. The macOS module is owned by T-027.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub(crate) use macos::{install_open_handler, take_opened_files};

/// Only macOS delivers opened files through events; elsewhere they are arguments.
#[cfg(not(target_os = "macos"))]
pub(crate) fn install_open_handler(_wake: impl Fn() + Send + Sync + 'static) {}

/// Always empty off macOS.
#[cfg(not(target_os = "macos"))]
pub(crate) fn take_opened_files() -> Vec<std::path::PathBuf> {
    Vec::new()
}
