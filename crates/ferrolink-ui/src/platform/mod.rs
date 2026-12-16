//! Owned by C-0: selects the platform code. The macOS module is owned by T-027.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub(crate) use macos::{install_menu, install_open_handler, take_menu_requests, take_opened_files};

/// Only macOS delivers opened files through events; elsewhere they are arguments.
#[cfg(not(target_os = "macos"))]
pub(crate) fn install_open_handler(_wake: impl Fn() + Send + Sync + 'static) {}

/// The main menu is a macOS matter; elsewhere the window shows the buttons itself.
#[cfg(not(target_os = "macos"))]
pub(crate) fn install_menu(_wake: impl Fn() + Send + Sync + 'static) {}

/// Always (false, false) off macOS.
#[cfg(not(target_os = "macos"))]
pub(crate) fn take_menu_requests() -> (bool, bool) {
    (false, false)
}

/// Always empty off macOS.
#[cfg(not(target_os = "macos"))]
pub(crate) fn take_opened_files() -> Vec<std::path::PathBuf> {
    Vec::new()
}
