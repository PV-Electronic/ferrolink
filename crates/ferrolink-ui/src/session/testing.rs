//! Owned by T-029: a fake session for tests (the controller tests here and the secret-leak test
//! T-031).
//!
//! `FakeSession` implements `Ports`: events pushed with `push` come out of `try_event`, started
//! configurations and sent commands are recorded, window changes are recorded, and the
//! clipboard is a field. It is cheap to clone; every clone sees the same state, so a test keeps
//! one clone and gives the other to `Controller::new`.
//!
//! Example (T-031):
//! ```ignore
//! let fake = FakeSession::default();
//! let mut ctrl = Controller::new(deps, Box::new(fake.clone()));
//! ctrl.on_resize((1280, 720), 1.0);
//! ctrl.submit_credentials(creds);
//! fake.push(SessionEvent::Disconnected(DisconnectReason::AuthFailed(String::new())));
//! ctrl.pump();
//! ```

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;

use ferrolink_session::api::{SessionCommand, SessionConfig, SessionEvent};

use super::controller::{Ports, WindowOp};

/// Everything the fake records.
#[derive(Default)]
pub struct FakeState {
    /// Events waiting for `try_event`.
    pub events: VecDeque<SessionEvent>,
    /// Configurations passed to `start`, oldest first.
    pub started: Vec<SessionConfig>,
    /// Commands sent since the last `take_commands`.
    pub commands: Vec<SessionCommand>,
    /// Window changes since the last `take_ops`.
    pub ops: Vec<WindowOp>,
    /// The local clipboard.
    pub clipboard: Option<String>,
    /// How many times the waker was called.
    pub wakes: usize,
}

/// A fake engine and window. See the module docs.
#[derive(Default, Clone)]
pub struct FakeSession {
    state: Rc<RefCell<FakeState>>,
}

impl FakeSession {
    /// Queues an event as if the engine had sent it.
    pub fn push(&self, event: SessionEvent) {
        self.state.borrow_mut().events.push_back(event);
    }

    /// How many sessions were started.
    pub fn started(&self) -> usize {
        self.state.borrow().started.len()
    }

    /// Runs `f` on the configuration of the latest started session.
    pub fn with_last_config<R>(&self, f: impl FnOnce(&SessionConfig) -> R) -> Option<R> {
        self.state.borrow().started.last().map(f)
    }

    /// Takes the commands recorded so far.
    pub fn take_commands(&self) -> Vec<SessionCommand> {
        std::mem::take(&mut self.state.borrow_mut().commands)
    }

    /// Takes the window changes recorded so far.
    pub fn take_ops(&self) -> Vec<WindowOp> {
        std::mem::take(&mut self.state.borrow_mut().ops)
    }

    /// Sets the local clipboard text.
    pub fn set_clipboard(&self, text: Option<&str>) {
        self.state.borrow_mut().clipboard = text.map(str::to_owned);
    }

    /// The local clipboard text.
    pub fn clipboard(&self) -> Option<String> {
        self.state.borrow().clipboard.clone()
    }
}

impl Ports for FakeSession {
    fn start(&mut self, config: SessionConfig) {
        self.state.borrow_mut().started.push(config);
    }

    fn send(&mut self, command: SessionCommand) {
        self.state.borrow_mut().commands.push(command);
    }

    fn try_event(&mut self) -> Option<SessionEvent> {
        self.state.borrow_mut().events.pop_front()
    }

    fn window(&mut self, op: WindowOp) {
        self.state.borrow_mut().ops.push(op);
    }

    fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        Arc::new(|| {})
    }

    fn clipboard_get(&mut self) -> Option<String> {
        self.state.borrow().clipboard.clone()
    }

    fn clipboard_set(&mut self, text: String) {
        self.state.borrow_mut().clipboard = Some(text);
    }
}
