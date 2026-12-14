//! Owned by T-021 (stubs from T-020): text clipboard redirection.
//!
//! Nothing here derives `Debug`: the values hold clipboard contents. `ClipboardMessage` does
//! derive it, so never format one.

// T-020 calls the hooks from `engine.rs`; T-021 fills the bodies and removes this attribute.
#![expect(dead_code, reason = "C8b hook stubs without a call site yet")]

use ironrdp_cliprdr::backend::{ClipboardMessage, CliprdrBackend};
use ironrdp_cliprdr::pdu::FormatDataRequest;
use tokio::sync::mpsc::UnboundedSender;

use crate::api::SessionConfig;

/// Events from the clipboard backend to the session loop.
pub(crate) enum ClipEvent {
    /// Forward to `CliprdrClient` (initiate copy or paste).
    Channel(ClipboardMessage),
    /// The server asked for the local text.
    ServerWantsText(FormatDataRequest),
    /// The server's clipboard text.
    RemoteText(String),
}

/// What the engine must do with a `ClipEvent`.
pub(crate) enum ClipAction {
    /// Ignore the event.
    Nothing,
    /// Hand to `CliprdrClient`.
    Send(ClipboardMessage),
    /// Tell the UI about the server's text.
    Emit(String),
}

/// The backend for `channels::register_all`; `None` when the clipboard is off.
pub(crate) fn backend(
    _cfg: &SessionConfig,
    _events: UnboundedSender<ClipEvent>,
) -> Option<Box<dyn CliprdrBackend>> {
    tracing::debug!("clipboard::backend: not implemented yet");
    None
}

/// The engine side of the clipboard. Default: enabled, no local text.
pub(crate) struct ClipboardState {
    enabled: bool,
    local: Option<String>,
}

impl Default for ClipboardState {
    fn default() -> Self {
        Self {
            enabled: true,
            local: None,
        }
    }
}

impl ClipboardState {
    /// The local clipboard changed. `Some`: announce it to the server.
    pub(crate) fn on_local_text(&mut self, _text: String) -> Option<ClipboardMessage> {
        tracing::debug!("clipboard::on_local_text: not implemented yet");
        None
    }

    /// Turns redirection on or off.
    pub(crate) fn set_enabled(&mut self, _enabled: bool) {
        tracing::debug!("clipboard::set_enabled: not implemented yet");
    }

    /// Decides what to do with a backend event.
    pub(crate) fn on_event(&mut self, _event: ClipEvent) -> ClipAction {
        tracing::debug!("clipboard::on_event: not implemented yet");
        ClipAction::Nothing
    }
}
