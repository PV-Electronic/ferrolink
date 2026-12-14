//! Owned by T-021 (stubs from T-020): display control resize.

// T-020 calls the hooks from `engine.rs` and then removes this attribute.
#![expect(dead_code, reason = "C8b hook stub without a call site yet")]

use tokio::time::Instant;

/// Decides when a display control request goes out (debounce and retry).
#[derive(Default)]
pub(crate) struct Resizer {}

impl Resizer {
    /// The UI asks for a size.
    pub(crate) fn request(
        &mut self,
        _width: u16,
        _height: u16,
        _scale_percent: u16,
        _now: Instant,
    ) {
        tracing::debug!("resize::request: not implemented yet");
    }

    /// `Some((width, height, scale_percent))`: send this now. Call only while display control
    /// is ready.
    pub(crate) fn poll(&mut self, _now: Instant) -> Option<(u16, u16, u16)> {
        None
    }

    /// The desktop has this size now (after connect and after each reactivation).
    pub(crate) fn applied(&mut self, _width: u16, _height: u16) {
        tracing::debug!("resize::applied: not implemented yet");
    }
}
