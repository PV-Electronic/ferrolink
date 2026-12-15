//! Panic hook: logs the panic location and a fixed message, never the payload (it may hold typed
//! text), and shows a native message box when no terminal is attached.

use std::io::IsTerminal;

use tracing::Level;

use crate::logging;

/// Replaces the default panic hook. The default hook would print the payload.
pub fn install() {
    std::panic::set_hook(Box::new(|info| {
        let location = info.location().map_or_else(
            || "unknown location".to_owned(),
            |loc| format!("{}:{}", loc.file(), loc.line()),
        );
        logging::report(Level::ERROR, &format!("panic at {location}"));
        // Native dialogs must run on the main thread; a panic elsewhere only goes to the log.
        let on_main = std::thread::current().name() == Some("main");
        if on_main && !std::io::stderr().is_terminal() {
            rfd::MessageDialog::new()
                .set_title("FerroLink")
                .set_description("FerroLink stopped unexpectedly. Details are in the log file.")
                .set_level(rfd::MessageLevel::Error)
                .show();
        }
    }));
}
