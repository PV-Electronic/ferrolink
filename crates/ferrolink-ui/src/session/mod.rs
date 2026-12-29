//! Owned by T-029: session window assembly.
//!
//! `run_window` builds the winit window (T-022), the `Controller` (state machine, `controller`)
//! and the live `Ports` that connect them to the engine, the window and the clipboard. The
//! overlay (`Overlay`) draws the controller's state with the T-023 pieces: toolbar, credential
//! prompt, certificate dialog, save bar.
//!
//! Threads: the event loop runs on the calling thread and owns the controller. The engine
//! runs on its own thread (`spawn_session`) and wakes the loop through the event loop proxy;
//! the controller drains the engine's events on the loop thread. A two-worker tokio runtime
//! is created for `spawn_session` (contract C8).

#[doc(hidden)]
pub mod cert_dialog;
#[doc(hidden)]
pub mod controller;
#[doc(hidden)]
pub mod credential_prompt;
#[doc(hidden)]
pub mod keymap;
#[doc(hidden)]
pub mod overlay;
mod render;
#[doc(hidden)]
pub mod save_bar;
#[doc(hidden)]
pub mod testing;
mod vnc_keys;
#[doc(hidden)]
pub mod vnc_start;
pub mod window;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Align2, Area, Context, Id, Order};
use ferrolink_core::model::Protocol;
use ferrolink_session::api::{
    spawn_session, Framebuffer, Rect, SecurityInfo, SessionCommand, SessionConfig, SessionEvent,
    SessionHandle,
};
use ferrolink_vnc::spawn_vnc;
use parking_lot::Mutex;

use self::cert_dialog::LegacyChoice;
use self::controller::{Controller, Phase, Ports, WindowOp, CLIPBOARD_POLL};
use self::credential_prompt::{CredentialPrompt, PromptOutcome};
use self::overlay::{ToolbarAction, HIDE_DELAY_SECS};
use self::window::{build_event_loop, FrameSource, SessionWindow, WindowControl, WindowOptions};
use crate::api::SessionWindowDeps;
use crate::handoff;
use crate::session_state::{report_line, SessionState, REPORT_VAR};
use crate::widgets::centered_window;
use crate::widgets::{inline_bar, BarKind};

/// How long the program waits for the engine to say goodbye after the window closed.
const GOODBYE_WAIT: Duration = Duration::from_secs(1);
/// Width of the bars at the bottom of the window, in points.
const BAR_WIDTH: f32 = 640.0;

/// The controller, shared by the window callbacks. It is filled after the window exists
/// because the live ports need the window's control handle.
type Slot = Rc<RefCell<Option<Controller>>>;

fn with_controller<R>(slot: &Slot, f: impl FnOnce(&mut Controller) -> R) -> Option<R> {
    slot.borrow_mut().as_mut().map(f)
}

/// What the window draws: the current engine framebuffer and the rectangles to upload.
struct Shared {
    framebuffer: Arc<Mutex<Framebuffer>>,
    dirty: Vec<Rect>,
}

/// The window's `FrameSource`. It drains the engine's events first, so that the rectangles of
/// a `FrameUpdated` are uploaded in the same frame.
struct LiveSource {
    shared: Rc<RefCell<Shared>>,
    slot: Slot,
}

impl FrameSource for LiveSource {
    fn framebuffer(&self) -> Arc<Mutex<Framebuffer>> {
        Arc::clone(&self.shared.borrow().framebuffer)
    }

    fn take_dirty(&mut self) -> Vec<Rect> {
        with_controller(&self.slot, Controller::pump);
        std::mem::take(&mut self.shared.borrow_mut().dirty)
    }
}

/// The controller's connection to the engine, the window and the clipboard.
struct LivePorts {
    runtime: tokio::runtime::Handle,
    handle: Option<SessionHandle>,
    shared: Rc<RefCell<Shared>>,
    control: WindowControl,
    clipboard: Option<arboard::Clipboard>,
}

impl LivePorts {
    fn clipboard(&mut self) -> Option<&mut arboard::Clipboard> {
        if self.clipboard.is_none() {
            // No clipboard (a headless session, no display server): sharing just does nothing.
            self.clipboard = arboard::Clipboard::new().ok();
        }
        self.clipboard.as_mut()
    }
}

impl Ports for LivePorts {
    fn start(&mut self, config: SessionConfig) {
        let handle = if config.protocol == Protocol::Vnc {
            spawn_vnc(vnc_start::vnc_config(config))
        } else {
            spawn_session(config, &self.runtime)
        };
        self.shared.borrow_mut().framebuffer = Arc::clone(&handle.framebuffer);
        self.handle = Some(handle);
    }

    fn send(&mut self, command: SessionCommand) {
        if let Some(handle) = &self.handle {
            // The engine thread is gone only after it sent `Disconnected`.
            let _ = handle.commands.send(command);
        }
    }

    fn try_event(&mut self) -> Option<SessionEvent> {
        self.handle.as_ref()?.events.try_recv().ok()
    }

    fn window(&mut self, op: WindowOp) {
        match op {
            WindowOp::Dirty(rects) => self.shared.borrow_mut().dirty.extend(rects),
            WindowOp::RemoteSize(w, h) => self.control.set_remote_size(w, h),
            WindowOp::Cursor {
                width,
                height,
                hotspot,
                rgba,
            } => self.control.set_remote_cursor(width, height, hotspot, rgba),
            WindowOp::HideCursor => self.control.hide_cursor(),
            WindowOp::DefaultCursor => self.control.default_cursor(),
            WindowOp::SmartSizing(on) => self.control.set_smart_sizing(on),
            WindowOp::ToggleFullscreen => self.control.toggle_fullscreen(),
            WindowOp::Repaint => self.control.request_repaint(),
            WindowOp::Close => self.control.close(),
            WindowOp::Title(title) => self.control.set_title(title),
        }
    }

    fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        let control = self.control.clone();
        Arc::new(move || control.request_repaint())
    }

    fn clipboard_get(&mut self) -> Option<String> {
        self.clipboard()?.get_text().ok()
    }

    fn clipboard_set(&mut self, text: String) {
        if let Some(clipboard) = self.clipboard() {
            if clipboard.set_text(text).is_err() {
                tracing::warn!("the local clipboard could not be set");
            }
        }
    }

    fn finish(&mut self) {
        let Some(handle) = &self.handle else { return };
        let deadline = Instant::now() + GOODBYE_WAIT;
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            match handle.events.recv_timeout(left) {
                Ok(SessionEvent::Disconnected(_)) | Err(_) => break,
                Ok(_) => {}
            }
        }
    }
}

/// Which dialog is open, to tell a freshly opened one from one that has been open for frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DialogKey {
    Prompt(u32),
    Cert,
    Legacy,
    Vnc,
}

/// Draws the controller's state every frame.
struct Overlay {
    slot: Slot,
    shared: Rc<RefCell<Shared>>,
    toolbar: overlay::Toolbar,
    prompt: Option<(u32, CredentialPrompt)>,
    dialog: Option<DialogKey>,
    show_details: bool,
    /// Whether the launcher asked for state reports, and the last one sent.
    report_state: bool,
    reported: SessionState,
}

impl Overlay {
    fn draw(&mut self, ctx: &Context) {
        let slot = Rc::clone(&self.slot);
        let mut guard = slot.borrow_mut();
        let Some(ctrl) = guard.as_mut() else { return };
        ctrl.pump();
        let (fullscreen, focused) = ctx.input(|i| {
            (
                i.viewport().fullscreen.unwrap_or(false),
                i.viewport().focused.unwrap_or(true),
            )
        });
        // The window drops key releases while egui has the keyboard: release what is held.
        if ctx.egui_wants_keyboard_input() {
            ctrl.release_held();
        }
        if crate::platform::take_disconnect_request() {
            if ctrl.phase() == Phase::Connected {
                ctrl.on_toolbar(ToolbarAction::Disconnect);
            } else {
                ctrl.request_close();
            }
        }
        self.dialogs(ctx, ctrl);
        if ctrl.phase() == Phase::Connected {
            self.connected(ctx, ctrl, fullscreen, focused);
        }
        if ctrl.phase() != Phase::Connected {
            let _ = crate::platform::take_details_request();
        }
        self.bars(ctx, ctrl);
        if self.report_state {
            let state = if ctrl.phase() == Phase::Connected {
                SessionState::Connected
            } else if ctrl.phase() == Phase::Disconnected {
                SessionState::Failed
            } else {
                SessionState::Pending
            };
            if self.reported != state {
                self.reported = state;
                state.report();
                if let Some((id, creds)) = ctrl.handoff() {
                    report_line(&handoff::encode(id, &creds));
                }
            }
        }
        if ctrl.phase() == Phase::Connecting {
            // No dialog is open while connecting, so Esc is the cancel key here. Once connected,
            // Esc is left alone and reaches the remote computer.
            let cancel = status(ctx, ctrl);
            let esc = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            if cancel || esc {
                ctrl.request_close();
            }
        }
        if !self.shared.borrow().dirty.is_empty() {
            ctx.request_repaint();
        }
    }

    fn connected(&mut self, ctx: &Context, ctrl: &mut Controller, fullscreen: bool, focused: bool) {
        if crate::platform::take_panel_toggle() {
            self.toolbar.toggle_panel();
        }
        if crate::platform::take_details_request() {
            self.show_details = true;
        }
        let info = ctrl.toolbar_info(fullscreen);
        if let Some(action) = self.toolbar.show(ctx, &info) {
            if action == ToolbarAction::ShowSecurityDetails {
                self.show_details = true;
            }
            ctrl.on_toolbar(action);
        }
        // Only a toggle or the end of a drag asks for a save; the controller writes only a change.
        if self.toolbar.take_save_request() {
            ctrl.save_panel(self.toolbar.panel_state());
        }
        // The toolbar hides itself on a frame; make sure one comes (T-023 review).
        if fullscreen && self.toolbar.visible {
            ctx.request_repaint_after(Duration::from_secs_f64(HIDE_DELAY_SECS + 0.05));
        }
        if focused && ctrl.wants_clipboard_poll() {
            ctrl.poll_clipboard(Instant::now(), true);
            ctx.request_repaint_after(CLIPBOARD_POLL);
        }
        if let Some(security) = ctrl.security() {
            security_details(ctx, security, ctrl.is_vnc(), &mut self.show_details);
        }
    }

    /// The key a dialog for the controller's phase would have, if one is open.
    fn dialog_key(ctrl: &Controller) -> Option<DialogKey> {
        match ctrl.phase() {
            Phase::NeedCredentials => Some(DialogKey::Prompt(ctrl.prompt_serial())),
            Phase::CertPrompt => Some(DialogKey::Cert),
            Phase::LegacyPrompt => Some(DialogKey::Legacy),
            Phase::VncPrompt => Some(DialogKey::Vnc),
            _ => None,
        }
    }

    fn dialogs(&mut self, ctx: &Context, ctrl: &mut Controller) {
        let key = Self::dialog_key(ctrl);
        let fresh = key.is_some() && key != self.dialog;
        self.dialog = key;
        if fresh {
            // A dialog opened by an event must not act on a key press that arrived in the same
            // frame (an Enter meant for the remote session would confirm it): drop them once.
            ctx.input_mut(|i| {
                i.events.retain(|e| {
                    !matches!(
                        e,
                        egui::Event::Key {
                            key: egui::Key::Enter | egui::Key::Escape,
                            ..
                        }
                    )
                });
            });
        }
        let host = ctrl.connection().host.clone();
        match key {
            Some(DialogKey::Prompt(serial)) => self.prompt(ctx, ctrl, serial, &host),
            Some(DialogKey::Cert) => {
                let Some((cert, pin)) = ctrl.trust_request() else {
                    return;
                };
                let (cert, pin) = (cert.clone(), pin.cloned());
                if let Some(decision) = cert_dialog::show(ctx, &cert, pin.as_ref()) {
                    ctrl.decide_trust(decision);
                }
            }
            Some(DialogKey::Legacy) => match cert_dialog::legacy_warning(ctx, &host) {
                Some(LegacyChoice::ConnectAnyway) => ctrl.decide_legacy(true),
                Some(LegacyChoice::Cancel) => ctrl.decide_legacy(false),
                None => {}
            },
            Some(DialogKey::Vnc) => match cert_dialog::vnc_warning(ctx) {
                Some(LegacyChoice::ConnectAnyway) => ctrl.decide_vnc(true),
                Some(LegacyChoice::Cancel) => ctrl.decide_vnc(false),
                None => {}
            },
            None => self.prompt = None,
        }
    }

    fn prompt(&mut self, ctx: &Context, ctrl: &mut Controller, serial: u32, host: &str) {
        if self.prompt.as_ref().map(|(s, _)| *s) != Some(serial) {
            let (user, domain) = ctrl.prompt_prefill();
            self.prompt = Some((serial, CredentialPrompt::new(user, domain)));
        }
        let error = ctrl.prompt_error().map(str::to_owned);
        let Some((_, prompt)) = self.prompt.as_mut() else {
            return;
        };
        match prompt.show(ctx, host, error.as_deref()) {
            Some(PromptOutcome::Submit(creds)) => {
                self.prompt = None;
                ctrl.submit_credentials(creds);
            }
            Some(PromptOutcome::Cancel) => {
                self.prompt = None;
                ctrl.cancel_prompt();
            }
            None => {}
        }
    }

    /// The save bar, the error bar and the "session ended" bar, at the bottom of the window.
    fn bars(&mut self, ctx: &Context, ctrl: &mut Controller) {
        let save = ctrl.save_offer();
        let update = ctrl.credential_offer().cloned();
        let notice = ctrl.notice().cloned();
        let error = ctrl.save_error().map(str::to_owned);
        if !save && notice.is_none() && error.is_none() {
            return;
        }
        let host = ctrl.connection().host.clone();
        let width = (ctx.content_rect().width() - 24.0).clamp(200.0, BAR_WIDTH);
        let mut save_choice = None;
        let mut reconnect = false;
        let mut close = false;
        let mut dismiss_error = false;
        Area::new(Id::unique("ferrolink-session-bars"))
            .anchor(Align2::CENTER_BOTTOM, egui::vec2(0.0, -12.0))
            .order(Order::Foreground)
            .show(ctx, |ui| {
                ui.set_width(width);
                if save {
                    save_choice = match &update {
                        Some(offer) => save_bar::show_update(ui, offer),
                        None => save_bar::show(ui, &host),
                    };
                }
                if let Some(text) = &error {
                    dismiss_error = inline_bar(ui, BarKind::Error, text, &["Close"]).is_some();
                }
                if let Some(notice) = &notice {
                    let buttons: &[&str] = if notice.can_reconnect {
                        &["Reconnect", "Close"]
                    } else {
                        &["Close"]
                    };
                    match inline_bar(ui, BarKind::Error, &notice.text, buttons) {
                        Some(0) if notice.can_reconnect => reconnect = true,
                        Some(_) => close = true,
                        None => {}
                    }
                }
            });
        if let Some(choice) = save_choice {
            ctrl.on_save_choice(choice);
        }
        if dismiss_error {
            ctrl.dismiss_save_error();
        }
        if reconnect {
            ctrl.reconnect();
        }
        if close {
            ctrl.request_close();
        }
    }
}

/// The engine's connection stages, in the order it reports them.
pub const STAGES: [&str; 5] = ["dns", "tcp", "tls", "nla", "licensing"];

/// The plain step line shown under "Connecting to host" for an engine stage. Unknown stages
/// and the time before the first stage say "Connecting".
pub fn stage_text(stage: &str) -> &'static str {
    match stage {
        "dns" => "Looking up the server",
        "tcp" => "Contacting the server",
        "tls" => "Securing the connection",
        "nla" => "Signing in",
        "licensing" => "Starting the session",
        _ => "Connecting",
    }
}

/// "Connecting to host", the plain step and a Cancel button, shown while no dialog is open.
/// Returns whether Cancel was clicked.
fn status(ctx: &Context, ctrl: &Controller) -> bool {
    let host = cert_dialog::printable(&ctrl.connection().host);
    let step = stage_text(ctrl.stage());
    let mut cancel = false;
    Area::new(Id::unique("ferrolink-session-status"))
        .anchor(Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .order(Order::Foreground)
        .show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.label(format!("Connecting to {host}"));
                ui.label(step);
                cancel = ui.button("Cancel").clicked();
            });
        });
    cancel
}

/// The lines of the "Security details" window.
pub fn security_lines(security: &SecurityInfo) -> Vec<String> {
    let yes_no = |on: bool| if on { "yes" } else { "no" };
    let mut lines = vec![
        format!("TLS version: {}", security.tls.version),
        format!("Cipher suite: {}", security.tls.cipher_suite),
        format!("Key exchange: {}", security.tls.kx_group),
        format!("Post-quantum hybrid: {}", yes_no(security.tls.pq_hybrid)),
        format!("Network Level Authentication: {}", yes_no(security.nla)),
        format!("Authentication: {}", security.auth),
    ];
    if security.legacy.is_some() {
        lines.push("Standard RDP Security: the connection is not protected by TLS".to_owned());
    }
    lines
}

fn security_details(ctx: &Context, security: &SecurityInfo, vnc: bool, open: &mut bool) {
    centered_window("Security details")
        .open(open)
        .show(ctx, |ui| {
            if vnc {
                ui.label("Not encrypted: VNC sends the screen and input without encryption.");
                return;
            }
            for line in security_lines(security) {
                ui.label(line);
            }
        });
}

/// What the Dock icon of a session says: the first label of a host name, or the whole address.
fn badge_text(host: &str) -> String {
    if host.parse::<std::net::IpAddr>().is_ok() {
        return host.to_owned();
    }
    host.split('.').next().unwrap_or(host).to_owned()
}

/// Runs the session window and returns the process exit code.
pub fn run_window(mut deps: SessionWindowDeps) -> anyhow::Result<i32> {
    deps.secrets = handoff::receive(deps.secrets);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("ferrolink-rt")
        .enable_all()
        .build()?;
    let event_loop = build_event_loop()?;
    let shared = Rc::new(RefCell::new(Shared {
        framebuffer: Arc::new(Mutex::new(Framebuffer {
            width: 0,
            height: 0,
            pixels: Vec::new(),
        })),
        dirty: Vec::new(),
    }));
    let slot: Slot = Rc::default();
    let badge = badge_text(&deps.connection.host);
    let options = WindowOptions {
        title: controller::window_title(
            &deps.connection.name,
            &deps.connection.host,
            None,
            deps.settings.admin_session,
        ),
        theme: deps.store.settings().theme,
        initial_client: None,
        smart_sizing: true,
        badge: Some(badge),
        vnc_keys: deps.connection.protocol == Protocol::Vnc,
    };
    let source = LiveSource {
        shared: Rc::clone(&shared),
        slot: Rc::clone(&slot),
    };
    let mut window = SessionWindow::new(Box::new(source), options, &event_loop);
    let ports = LivePorts {
        runtime: runtime.handle().clone(),
        handle: None,
        shared: Rc::clone(&shared),
        control: window.control(),
        clipboard: None,
    };
    *slot.borrow_mut() = Some(Controller::new(deps, Box::new(ports)));
    connect_callbacks(&mut window, &slot, &shared);

    let result = window.run(event_loop);
    let code = with_controller(&slot, |ctrl| {
        ctrl.finish();
        ctrl.exit_code()
    })
    .unwrap_or(1);
    slot.borrow_mut().take();
    runtime.shutdown_background();
    result?;
    Ok(code)
}

/// The toolbar with the stored panel state (none in public mode).
fn stored_toolbar(slot: &Slot) -> overlay::Toolbar {
    let mut toolbar = overlay::Toolbar::default();
    if let Some(panel) = with_controller(slot, |c| c.panel_state()).flatten() {
        toolbar.restore(panel);
    }
    toolbar
}

/// Hooks the window's callbacks to the controller and the overlay.
fn connect_callbacks(window: &mut SessionWindow, slot: &Slot, shared: &Rc<RefCell<Shared>>) {
    let s = Rc::clone(slot);
    window.on_resize = Some(Box::new(move |logical, scale| {
        with_controller(&s, |c| c.on_resize(logical, scale));
    }));
    let s = Rc::clone(slot);
    window.on_input = Some(Box::new(move |events| {
        with_controller(&s, |c| c.on_input(events));
    }));
    let s = Rc::clone(slot);
    window.on_focus_lost = Some(Box::new(move || {
        with_controller(&s, Controller::on_focus_lost);
    }));
    let s = Rc::clone(slot);
    window.on_close = Some(Box::new(move || {
        with_controller(&s, Controller::on_close);
    }));
    let mut overlay = Overlay {
        slot: Rc::clone(slot),
        shared: Rc::clone(shared),
        toolbar: stored_toolbar(slot),
        prompt: None,
        dialog: None,
        show_details: false,
        report_state: std::env::var_os(REPORT_VAR).is_some(),
        reported: SessionState::default(),
    };
    window.draw_overlay = Some(Box::new(move |ctx| overlay.draw(ctx)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badge_names_the_host_without_the_domain() {
        assert_eq!(badge_text("CLMGMT1.mail2.example"), "CLMGMT1");
        assert_eq!(badge_text("10.0.0.5"), "10.0.0.5");
        assert_eq!(badge_text("srv"), "srv");
    }

    #[test]
    fn every_stage_has_a_plain_text() {
        let mut texts = Vec::new();
        for stage in STAGES {
            let text = stage_text(stage);
            assert_ne!(text, "Connecting", "{stage} has no step of its own");
            assert!(
                !text.contains(stage),
                "{text} shows the engine name {stage}"
            );
            assert!(
                text.chars().all(|c| c.is_alphabetic() || c == ' '),
                "{text}"
            );
            texts.push(text);
        }
        texts.sort_unstable();
        texts.dedup();
        assert_eq!(texts.len(), STAGES.len(), "two stages share a text");
        assert_eq!(stage_text(""), "Connecting");
        assert_eq!(stage_text("gateway"), "Connecting");
    }

    #[test]
    fn security_lines_name_every_property() {
        let info = SecurityInfo {
            tls: ferrolink_transport::TlsInfo {
                older: false,
                version: "TLSv1.3".to_owned(),
                cipher_suite: "TLS13_AES_256_GCM_SHA384".to_owned(),
                kx_group: "X25519MLKEM768".to_owned(),
                pq_hybrid: true,
            },
            nla: true,
            auth: "NTLM".to_owned(),
            legacy: None,
        };
        let lines = security_lines(&info);
        assert_eq!(lines.len(), 6);
        assert!(lines.iter().any(|l| l == "Post-quantum hybrid: yes"));
        assert!(lines.iter().any(|l| l == "Authentication: NTLM"));
    }
}
