//! Question 4: text clipboard both ways. The backend only queues; the session loop talks to the
//! channel, and the UI owns `arboard`.

use std::fmt;

use ironrdp_cliprdr::backend::{ClipboardMessage, CliprdrBackend};
use ironrdp_cliprdr::pdu::{
    ClipboardFormat, ClipboardFormatId, ClipboardGeneralCapabilityFlags, FileContentsRequest,
    FileContentsResponse, FormatDataRequest, FormatDataResponse, LockDataId,
    OwnedFormatDataResponse,
};
use tokio::sync::mpsc::UnboundedSender;

use crate::connect::Settings;

/// Largest text we send or accept (UTF-8 bytes out, UTF-16 bytes in).
pub const MAX_TEXT_BYTES: usize = 4 * 1024 * 1024;

/// Events from the channel to the session loop.
pub enum ClipEvent {
    /// Forward to `CliprdrClient` (initiate copy/paste).
    Channel(ClipboardMessage),
    /// The server asked for our text.
    ServerWantsText(FormatDataRequest),
    /// The server's clipboard text.
    RemoteText(String),
}

/// Variant name only: the payload is typed or clipboard data and must never be logged.
impl fmt::Debug for ClipEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Channel(_) => "Channel",
            Self::ServerWantsText(_) => "ServerWantsText",
            Self::RemoteText(_) => "RemoteText",
        })
    }
}

/// cliprdr backend for text only.
#[derive(Debug)]
pub struct TextClipboard {
    events: UnboundedSender<ClipEvent>,
}

impl TextClipboard {
    pub fn new(events: UnboundedSender<ClipEvent>) -> Self {
        Self { events }
    }

    fn send(&self, event: ClipEvent) {
        // The receiver is gone only when the session already ended.
        let _ = self.events.send(event);
    }

    fn advertise(&self) {
        let formats = vec![ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT)];
        self.send(ClipEvent::Channel(ClipboardMessage::SendInitiateCopy(
            formats,
        )));
    }
}

ironrdp_core::impl_as_any!(TextClipboard);

impl CliprdrBackend for TextClipboard {
    fn temporary_directory(&self) -> &str {
        // Only used for file transfer (1.0).
        ""
    }

    fn client_capabilities(&self) -> ClipboardGeneralCapabilityFlags {
        ClipboardGeneralCapabilityFlags::USE_LONG_FORMAT_NAMES
    }

    fn on_ready(&mut self) {}

    fn on_request_format_list(&mut self) {
        // The client MUST answer with a format list, else the channel never becomes ready.
        self.advertise();
    }

    fn on_process_negotiated_capabilities(&mut self, _flags: ClipboardGeneralCapabilityFlags) {}

    fn on_remote_copy(&mut self, formats: &[ClipboardFormat]) {
        if formats
            .iter()
            .any(|f| f.id() == ClipboardFormatId::CF_UNICODETEXT)
        {
            self.send(ClipEvent::Channel(ClipboardMessage::SendInitiatePaste(
                ClipboardFormatId::CF_UNICODETEXT,
            )));
        }
    }

    fn on_format_data_request(&mut self, request: FormatDataRequest) {
        self.send(ClipEvent::ServerWantsText(request));
    }

    fn on_format_data_response(&mut self, response: FormatDataResponse<'_>) {
        if response.is_error() || response.data().len() > MAX_TEXT_BYTES {
            return;
        }
        match response.to_unicode_string() {
            Ok(text) => self.send(ClipEvent::RemoteText(text)),
            Err(error) => tracing::warn!(%error, "bad clipboard text from server"),
        }
    }

    fn on_file_contents_request(&mut self, _request: FileContentsRequest) {}
    fn on_file_contents_response(&mut self, _response: FileContentsResponse<'_>) {}
    fn on_lock(&mut self, _data_id: LockDataId) {}
    fn on_unlock(&mut self, _data_id: LockDataId) {}
}

/// C8b `clipboard::backend`. `Settings` stands in for `SessionConfig`; the real hook returns
/// `None` when the clipboard setting is off.
pub fn backend(
    _cfg: &Settings,
    events: UnboundedSender<ClipEvent>,
) -> Option<Box<dyn CliprdrBackend>> {
    Some(Box::new(TextClipboard::new(events)))
}

/// What the session loop must do with a `ClipEvent`.
pub enum ClipAction {
    Nothing,
    /// Hand to `CliprdrClient`.
    Send(ClipboardMessage),
    /// Tell the UI about the server's text.
    Emit(String),
}

/// Variant name only: the payload is typed or clipboard data and must never be logged.
impl fmt::Debug for ClipAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Nothing => "Nothing",
            Self::Send(_) => "Send",
            Self::Emit(_) => "Emit",
        })
    }
}

/// The engine side of the clipboard. No `Debug`: it holds clipboard contents.
pub struct ClipboardState {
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
    pub fn on_local_text(&mut self, text: String) -> Option<ClipboardMessage> {
        if text.len() > MAX_TEXT_BYTES {
            // Never serve a stale, older text in its place.
            self.local = None;
            return None;
        }
        self.local = Some(text);
        let formats = vec![ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT)];
        self.enabled
            .then_some(ClipboardMessage::SendInitiateCopy(formats))
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub fn on_event(&mut self, event: ClipEvent) -> ClipAction {
        match event {
            ClipEvent::RemoteText(text) if self.enabled => ClipAction::Emit(text),
            ClipEvent::RemoteText(_) => ClipAction::Nothing,
            ClipEvent::ServerWantsText(request) => {
                let local = self.local.as_deref().filter(|_| self.enabled);
                let data = text_response(&request, local);
                ClipAction::Send(ClipboardMessage::SendFormatData(data))
            }
            ClipEvent::Channel(ClipboardMessage::SendInitiatePaste(_)) if !self.enabled => {
                ClipAction::Nothing
            }
            ClipEvent::Channel(message) => ClipAction::Send(message),
        }
    }
}

/// Answer to `ServerWantsText`.
fn text_response(request: &FormatDataRequest, local: Option<&str>) -> OwnedFormatDataResponse {
    match local {
        Some(text) if request.format == ClipboardFormatId::CF_UNICODETEXT => {
            FormatDataResponse::new_unicode_string(text)
        }
        _ => FormatDataResponse::new_error(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oversized_local_text_is_not_announced() {
        let mut state = ClipboardState::default();
        assert!(state.on_local_text("a".to_owned()).is_some());
        assert!(state
            .on_local_text("a".repeat(MAX_TEXT_BYTES + 1))
            .is_none());
        assert!(state.local.is_none());
    }

    #[test]
    fn disabled_clipboard_drops_remote_text() {
        let mut state = ClipboardState::default();
        state.set_enabled(false);
        assert!(state.on_local_text("a".to_owned()).is_none());
        let action = state.on_event(ClipEvent::RemoteText("b".to_owned()));
        assert!(matches!(action, ClipAction::Nothing));
    }
}
