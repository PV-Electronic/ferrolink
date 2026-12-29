//! VNC (RFB 3.8) client, mainly for macOS Screen Sharing.
//!
//! `spawn_vnc` starts a session on its own thread and returns at once. The UI talks to it with
//! the same `SessionHandle` as the RDP engine: commands in, `SessionEvent`s out, and the shared
//! framebuffer. Server data is untrusted: every length is bounded before it allocates, and bad
//! input ends the session with a protocol error instead of a panic.

#![forbid(unsafe_code)]

mod auth;
mod config;
mod emit;
mod error;
mod handshake;
mod input;
mod keymap;
mod messages;
mod reader;
mod rects;
mod session;
mod zrle;

#[cfg(test)]
mod tests;

use std::sync::Arc;

use ferrolink_session::{Framebuffer, SessionHandle};
use parking_lot::Mutex;

pub use config::{KeyMapping, VncConfig};

/// Starts a VNC session and returns at once. Never blocks.
///
/// The session runs on its own thread with a current-thread Tokio runtime, the same pattern as
/// `ferrolink_session::spawn_session`. The framebuffer starts empty and gets the server's size
/// when the handshake completes.
#[must_use]
pub fn spawn_vnc(cfg: VncConfig) -> SessionHandle {
    let (commands, command_rx) = tokio::sync::mpsc::unbounded_channel();
    let (event_tx, events) = crossbeam_channel::unbounded();
    let framebuffer = Arc::new(Mutex::new(Framebuffer::new(0, 0)));
    let emitter = emit::Emitter::new(event_tx, Arc::clone(&cfg.wake_ui));
    let task_emitter = emitter.clone();
    let task_fb = Arc::clone(&framebuffer);
    let started = std::thread::Builder::new()
        .name("ferrolink-vnc".to_owned())
        .spawn(move || {
            match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime.block_on(session::run(
                    cfg,
                    session::Link {
                        commands: command_rx,
                        emitter: task_emitter,
                        fb: task_fb,
                    },
                )),
                Err(error) => task_emitter.emit(ferrolink_session::SessionEvent::Disconnected(
                    ferrolink_session::DisconnectReason::Network(format!(
                        "cannot start the session runtime: {error}"
                    )),
                )),
            }
        });
    if let Err(error) = started {
        emitter.emit(ferrolink_session::SessionEvent::Disconnected(
            ferrolink_session::DisconnectReason::Network(format!(
                "cannot start the session thread: {error}"
            )),
        ));
    }
    SessionHandle {
        commands,
        events,
        framebuffer,
    }
}
