//! Owned by T-029: session window assembly.

#[doc(hidden)]
pub mod cert_dialog;
#[doc(hidden)]
pub mod controller;
#[doc(hidden)]
pub mod credential_prompt;
#[doc(hidden)]
pub mod keymap;
#[doc(hidden)]
pub mod overlay;
mod render;
#[doc(hidden)]
pub mod save_bar;
#[doc(hidden)]
pub mod window;

use crate::api::SessionWindowDeps;

/// Runs the session window and returns the process exit code.
pub fn run_window(_deps: SessionWindowDeps) -> anyhow::Result<i32> {
    todo!()
}
