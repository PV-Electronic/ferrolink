//! Text clipboard redirection (hooks of Contract C8b).
//!
//! Nothing here derives `Debug`: the values hold clipboard contents. `ClipboardMessage` does
//! derive it, so never format one. Text is capped at 4 MiB in both directions. Line endings:
//! the server gets CRLF; text from the server is converted to LF on non-Windows clients.

use ferrolink_core::model::ClipboardMode;
use ironrdp_cliprdr::backend::{ClipboardMessage, CliprdrBackend};
use ironrdp_cliprdr::pdu::{
    ClipboardFormat, ClipboardFormatId, ClipboardGeneralCapabilityFlags, FileContentsRequest,
    FileContentsResponse, FormatDataRequest, FormatDataResponse, LockDataId,
    OwnedFormatDataResponse,
};
use tokio::sync::mpsc::UnboundedSender;

use crate::api::SessionConfig;

/// Largest text we send (UTF-8 bytes) or accept (UTF-16 bytes).
const MAX_TEXT_BYTES: usize = 4 * 1024 * 1024;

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

/// cliprdr backend for text only. It queues events; the engine talks to the channel.
#[derive(Debug)]
struct TextClipboard {
    events: UnboundedSender<ClipEvent>,
}

impl TextClipboard {
    fn send(&self, event: ClipEvent) {
        // The receiver is gone only when the session already ended.
        let _ = self.events.send(event);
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
        // The list is empty here; `ClipboardState::on_event` fills in the text format when a
        // local text exists, so a connect never clears or invents the server's clipboard.
        self.send(ClipEvent::Channel(ClipboardMessage::SendInitiateCopy(
            Vec::new(),
        )));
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
            // The error text names no clipboard content.
            Err(_) => tracing::warn!("bad clipboard text from server"),
        }
    }

    fn on_file_contents_request(&mut self, _request: FileContentsRequest) {}
    fn on_file_contents_response(&mut self, _response: FileContentsResponse<'_>) {}
    fn on_lock(&mut self, _data_id: LockDataId) {}
    fn on_unlock(&mut self, _data_id: LockDataId) {}
}

/// The backend for `channels::register_all`; `None` when the clipboard is off.
pub(crate) fn backend(
    cfg: &SessionConfig,
    events: UnboundedSender<ClipEvent>,
) -> Option<Box<dyn CliprdrBackend>> {
    match cfg.settings.clipboard {
        ClipboardMode::Off => None,
        ClipboardMode::Text | ClipboardMode::TextAndFiles => {
            Some(Box::new(TextClipboard { events }))
        }
    }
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
    pub(crate) fn on_local_text(&mut self, text: String) -> Option<ClipboardMessage> {
        if text.len() > MAX_TEXT_BYTES {
            // Never serve a stale, older text in its place.
            self.local = None;
            return None;
        }
        self.local = Some(text);
        self.enabled
            .then(|| ClipboardMessage::SendInitiateCopy(text_formats()))
    }

    /// Turns redirection on or off. `Some`: redirection was just turned on and there is local
    /// text, so announce it to the server.
    pub(crate) fn set_enabled(&mut self, enabled: bool) -> Option<ClipboardMessage> {
        self.enabled = enabled;
        (enabled && self.local.is_some())
            .then(|| ClipboardMessage::SendInitiateCopy(text_formats()))
    }

    /// Decides what to do with a backend event.
    pub(crate) fn on_event(&mut self, event: ClipEvent) -> ClipAction {
        match event {
            ClipEvent::RemoteText(text) if self.enabled => ClipAction::Emit(from_server(text)),
            ClipEvent::RemoteText(_) => ClipAction::Nothing,
            ClipEvent::ServerWantsText(request) => {
                let local = self.local.as_deref().filter(|_| self.enabled);
                ClipAction::Send(ClipboardMessage::SendFormatData(text_response(
                    &request, local,
                )))
            }
            ClipEvent::Channel(ClipboardMessage::SendInitiatePaste(_)) if !self.enabled => {
                ClipAction::Nothing
            }
            // The announcement at connect: the text format only when there is text to give.
            ClipEvent::Channel(ClipboardMessage::SendInitiateCopy(formats))
                if formats.is_empty() =>
            {
                let has_text = self.enabled && self.local.is_some();
                let formats = if has_text { text_formats() } else { formats };
                ClipAction::Send(ClipboardMessage::SendInitiateCopy(formats))
            }
            ClipEvent::Channel(message) => ClipAction::Send(message),
        }
    }
}

fn text_formats() -> Vec<ClipboardFormat> {
    vec![ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT)]
}

/// Answer to `ServerWantsText`.
fn text_response(request: &FormatDataRequest, local: Option<&str>) -> OwnedFormatDataResponse {
    match local {
        Some(text) if request.format == ClipboardFormatId::CF_UNICODETEXT => {
            FormatDataResponse::new_unicode_string(&to_crlf(text))
        }
        _ => FormatDataResponse::new_error(),
    }
}

/// Windows servers expect CRLF.
fn to_crlf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\r\n")
}

/// LF on clients whose clipboard uses LF; Windows keeps CRLF.
fn from_server(text: String) -> String {
    if cfg!(windows) {
        text
    } else {
        text.replace("\r\n", "\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_caps_size() {
        let mut state = ClipboardState::default();
        assert!(state.on_local_text("a".to_owned()).is_some());
        assert!(state
            .on_local_text("a".repeat(MAX_TEXT_BYTES + 1))
            .is_none());
        // The older text is not served in its place.
        assert!(state.local.is_none());
        let exact = "a".repeat(MAX_TEXT_BYTES);
        assert!(state.on_local_text(exact).is_some());

        // Incoming: a response over the cap is dropped by the backend.
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut backend = TextClipboard { events: tx };
        let big = "a".repeat(MAX_TEXT_BYTES / 2 + 1);
        backend.on_format_data_response(FormatDataResponse::new_unicode_string(&big));
        assert!(rx.try_recv().is_err());
        backend.on_format_data_response(FormatDataResponse::new_unicode_string("ok"));
        assert!(matches!(rx.try_recv(), Ok(ClipEvent::RemoteText(t)) if t == "ok"));
    }

    #[test]
    fn clipboard_disabled_drops_remote_text() {
        let mut state = ClipboardState::default();
        assert!(state.set_enabled(false).is_none());
        assert!(state.on_local_text("a".to_owned()).is_none());
        let action = state.on_event(ClipEvent::RemoteText("b".to_owned()));
        assert!(matches!(action, ClipAction::Nothing));
        let request = FormatDataRequest {
            format: ClipboardFormatId::CF_UNICODETEXT,
        };
        // Nothing is served either: an error response.
        match state.on_event(ClipEvent::ServerWantsText(request)) {
            ClipAction::Send(ClipboardMessage::SendFormatData(data)) => assert!(data.is_error()),
            _ => panic!("expected an error response"),
        }
        let paste = ClipEvent::Channel(ClipboardMessage::SendInitiatePaste(
            ClipboardFormatId::CF_UNICODETEXT,
        ));
        assert!(matches!(state.on_event(paste), ClipAction::Nothing));
    }

    #[test]
    fn enabling_announces_local_text_and_disabling_returns_none() {
        let mut state = ClipboardState::default();
        // No text yet: nothing to announce.
        assert!(state.set_enabled(true).is_none());
        assert!(state.on_local_text("a".to_owned()).is_some());
        assert!(state.set_enabled(false).is_none());
        // Text copied while disabled is kept; turning redirection on announces it.
        assert!(state.on_local_text("b".to_owned()).is_none());
        match state.set_enabled(true) {
            Some(ClipboardMessage::SendInitiateCopy(f)) => assert_eq!(f.len(), 1),
            _ => panic!("expected an announcement"),
        }
        assert!(state.set_enabled(false).is_none());
    }

    #[test]
    fn remote_text_is_emitted_when_enabled() {
        let mut state = ClipboardState::default();
        match state.on_event(ClipEvent::RemoteText("a\r\nb".to_owned())) {
            ClipAction::Emit(t) => assert_eq!(t, if cfg!(windows) { "a\r\nb" } else { "a\nb" }),
            _ => panic!("expected emit"),
        }
    }

    #[test]
    fn local_text_goes_out_with_crlf() {
        assert_eq!(to_crlf("a\nb\r\nc"), "a\r\nb\r\nc");
        let mut state = ClipboardState::default();
        state.on_local_text("x\ny".to_owned());
        let request = FormatDataRequest {
            format: ClipboardFormatId::CF_UNICODETEXT,
        };
        match state.on_event(ClipEvent::ServerWantsText(request)) {
            ClipAction::Send(ClipboardMessage::SendFormatData(data)) => {
                assert_eq!(data.to_unicode_string().ok().as_deref(), Some("x\r\ny"));
            }
            _ => panic!("expected data"),
        }
    }

    #[test]
    fn announcement_at_connect_carries_text_only_when_there_is_some() {
        let empty = || ClipEvent::Channel(ClipboardMessage::SendInitiateCopy(Vec::new()));
        let mut state = ClipboardState::default();
        match state.on_event(empty()) {
            ClipAction::Send(ClipboardMessage::SendInitiateCopy(f)) => assert!(f.is_empty()),
            _ => panic!("expected a format list"),
        }
        state.on_local_text("a".to_owned());
        match state.on_event(empty()) {
            ClipAction::Send(ClipboardMessage::SendInitiateCopy(f)) => assert_eq!(f.len(), 1),
            _ => panic!("expected a format list"),
        }
    }
}
