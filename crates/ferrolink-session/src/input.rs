//! Owned by T-021 (stubs from T-020): keyboard and mouse encoding.

// T-020 calls the hooks from `engine.rs`; T-021 fills the bodies and removes this attribute.
#![expect(dead_code, reason = "C8b hook stub without a call site yet")]

use ironrdp_pdu::input::fast_path::FastPathInputEvent;

use crate::api::InputEvent;

/// Pressed keys and buttons.
///
/// No `Debug`: it holds typed keys. `FastPathInputEvent` carries key codes too: never format it.
#[derive(Default)]
pub(crate) struct InputState(ironrdp_input::Database);

impl InputState {
    /// Converts a batch of local input to fast-path events.
    pub(crate) fn encode(&mut self, _events: Vec<InputEvent>) -> Vec<FastPathInputEvent> {
        tracing::debug!("input::encode: not implemented yet");
        Vec::new()
    }

    /// Ctrl down, Alt down, Delete down, then up in reverse order.
    pub(crate) fn ctrl_alt_del(&mut self) -> Vec<FastPathInputEvent> {
        tracing::debug!("input::ctrl_alt_del: not implemented yet");
        Vec::new()
    }

    /// Key-up for everything that is down.
    pub(crate) fn release_all(&mut self) -> Vec<FastPathInputEvent> {
        tracing::debug!("input::release_all: not implemented yet");
        Vec::new()
    }
}
