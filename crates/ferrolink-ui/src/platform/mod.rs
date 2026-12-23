//! Owned by C-0: selects the platform code. The macOS module is owned by T-027.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub(crate) use macos::{
    activate_process, install_menu, install_open_handler, install_title_buttons, set_dock_badge,
    set_dock_icon, take_details_request, take_disconnect_request, take_menu_requests,
    take_opened_files, take_panel_toggle,
};

/// Off macOS the session window draws its own corner button.
#[cfg(not(target_os = "macos"))]
pub(crate) fn install_title_buttons(
    _window: &winit::window::Window,
    _wake: impl Fn() + Send + Sync + 'static,
) {
}

/// Always false off macOS.
#[cfg(not(target_os = "macos"))]
pub(crate) fn take_panel_toggle() -> bool {
    false
}

/// Only macOS delivers opened files through events; elsewhere they are arguments.
#[cfg(not(target_os = "macos"))]
pub(crate) fn install_open_handler(_wake: impl Fn() + Send + Sync + 'static) {}

/// The main menu is a macOS matter; elsewhere the window shows the buttons itself.
#[cfg(not(target_os = "macos"))]
pub(crate) fn install_menu(_wake: impl Fn() + Send + Sync + 'static) {}

/// Always all false off macOS.
#[cfg(not(target_os = "macos"))]
pub(crate) fn take_menu_requests() -> (bool, bool, bool, bool) {
    (false, false, false, false)
}

/// Always empty off macOS.
#[cfg(not(target_os = "macos"))]
pub(crate) fn take_opened_files() -> Vec<std::path::PathBuf> {
    Vec::new()
}

/// Off macOS the window itself carries the icon.
#[cfg(not(target_os = "macos"))]
pub(crate) fn set_dock_icon(_png: &[u8]) {}

/// Always false off macOS, where the panel has the button.
#[cfg(not(target_os = "macos"))]
pub(crate) fn take_details_request() -> bool {
    false
}

/// The Dock is a macOS matter.
#[cfg(not(target_os = "macos"))]
pub(crate) fn set_dock_badge(_text: &str) {}

/// Always false off macOS.
#[cfg(not(target_os = "macos"))]
pub(crate) fn take_disconnect_request() -> bool {
    false
}

/// Elsewhere the launcher only says that the server is open.
#[cfg(not(target_os = "macos"))]
pub(crate) fn activate_process(_pid: u32) {}
