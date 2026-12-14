//! Owned by T-020: registration of static and dynamic channels.

// T-020 calls the hook from `connect.rs` and then removes this attribute.
#![expect(dead_code, reason = "C8b hook stub without a call site yet")]

use ironrdp_cliprdr::backend::CliprdrBackend;
use ironrdp_connector::ClientConnector;

use crate::api::SessionConfig;

/// Attaches one channel per feature before the connect sequence. The clipboard backend comes
/// from `clipboard::backend`.
pub(crate) fn register_all(
    _cfg: &SessionConfig,
    builder: ClientConnector,
    _clipboard: Option<Box<dyn CliprdrBackend>>,
) -> ClientConnector {
    tracing::debug!("channels::register_all: not implemented yet");
    builder
}
