//! egui screens and widgets.

#![deny(unsafe_code)]

pub mod api;
#[doc(hidden)]
pub mod dialogs;
mod handoff;
mod icons;
mod launcher;
mod monitors;
pub mod os_integration;
mod platform;
mod resolve;
#[doc(hidden)]
pub mod session;
mod session_state;
#[doc(hidden)]
pub mod theme;
pub mod update;
#[doc(hidden)]
pub mod widgets;

pub use api::*;
