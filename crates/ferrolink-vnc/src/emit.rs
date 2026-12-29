//! Sends session events to the UI and wakes it up.

use std::sync::Arc;

use ferrolink_session::SessionEvent;

/// Sends events on the UI channel and calls the wake function after each one.
#[derive(Clone)]
pub(crate) struct Emitter {
    tx: crossbeam_channel::Sender<SessionEvent>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Emitter {
    /// Creates an emitter for `tx` that calls `wake` after every event.
    pub(crate) fn new(
        tx: crossbeam_channel::Sender<SessionEvent>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        Self { tx, wake }
    }

    /// Sends one event. A closed UI channel is ignored: the session then ends on its own.
    pub(crate) fn emit(&self, event: SessionEvent) {
        let _ = self.tx.send(event);
        (self.wake)();
    }
}
