//! Owned by T-020: registration of static and dynamic channels.

use ironrdp_cliprdr::backend::CliprdrBackend;
use ironrdp_cliprdr::CliprdrClient;
use ironrdp_connector::ClientConnector;
use ironrdp_displaycontrol::client::DisplayControlClient;
use ironrdp_dvc::DrdynvcClient;

use crate::api::SessionConfig;

/// Attaches one channel per feature before the connect sequence. The clipboard backend comes
/// from `clipboard::backend`. Later features add one line here (through a contract change).
pub(crate) fn register_all(
    _cfg: &SessionConfig,
    builder: ClientConnector,
    clipboard: Option<Box<dyn CliprdrBackend>>,
) -> ClientConnector {
    // Dynamic channels: display control. The callback runs when the server sent its capabilities;
    // `ActiveStage::display_control_ready` reports it, so nothing is queued here.
    let display = DisplayControlClient::new(|_capabilities| Ok(Vec::new()));
    let builder = builder.with_static_channel(DrdynvcClient::new().with_dynamic_channel(display));
    // Static channels: clipboard.
    match clipboard {
        Some(backend) => builder.with_static_channel(CliprdrClient::new(backend)),
        None => builder,
    }
}
