//! Questions 4, 5 and 13: static and dynamic channels are attached before the connect sequence.

use ironrdp_cliprdr::backend::CliprdrBackend;
use ironrdp_cliprdr::CliprdrClient;
use ironrdp_connector::ClientConnector;
use ironrdp_displaycontrol::client::DisplayControlClient;
use ironrdp_dvc::DrdynvcClient;

use crate::connect::Settings;

/// C8b `channels::register_all`: `ClientConnector` in, `ClientConnector` out. `Settings` stands
/// in for `SessionConfig`; the backend comes from `clipboard::backend`.
pub fn register_all(
    _cfg: &Settings,
    builder: ClientConnector,
    clipboard: Option<Box<dyn CliprdrBackend>>,
) -> ClientConnector {
    // The callback runs when the server sent its display control capabilities.
    let display = DisplayControlClient::new(|_capabilities| Ok(Vec::new()));
    let builder = builder.with_static_channel(DrdynvcClient::new().with_dynamic_channel(display));
    match clipboard {
        Some(backend) => builder.with_static_channel(CliprdrClient::new(backend)),
        None => builder,
    }
}
