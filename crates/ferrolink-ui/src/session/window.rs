//! Owned by T-022: winit window, input and full screen.
//!
//! `SessionWindow` owns the winit window, draws the remote framebuffer and an egui overlay, and
//! turns raw winit events into `InputEvent`s for the controller (T-029). It knows nothing about
//! the session: data comes from a [`FrameSource`], results go out through callbacks.
//!
//! Threads: the window runs on the thread that owns the event loop. Other threads talk to it
//! through a [`WindowControl`] (cursor, full screen, repaint), which wakes the loop.
//!
//! Logging: this module never logs key codes, characters or input events.

use std::sync::Arc;
use std::time::Instant;

use ferrolink_core::display::{self, WorkArea};
use ferrolink_core::store::Theme;
use ferrolink_session::api::{Framebuffer, InputEvent, MouseButton as RdpButton, Rect};
use parking_lot::Mutex;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, KeyCode, ModifiersState, PhysicalKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
use winit::window::{CursorIcon, CustomCursor, Fullscreen, WindowId};

use super::keymap;
use super::render::Gfx;
use super::vnc_keys::{ClientOs, KeyPress, Logical, VncKeys};
use crate::theme;

/// The data the window draws. The session task implements it; tests use a fake.
pub trait FrameSource {
    /// The shared framebuffer. The window locks it only while copying dirty rectangles.
    fn framebuffer(&self) -> Arc<Mutex<Framebuffer>>;
    /// The rectangles changed since the last call, in remote px.
    fn take_dirty(&mut self) -> Vec<Rect>;
}

/// User event of the window's event loop: "draw a frame at this time".
#[derive(Debug, Clone, Copy)]
pub struct Wake(pub Instant);

/// How the window starts.
#[derive(Debug, Clone)]
pub struct WindowOptions {
    /// Window title.
    pub title: String,
    /// Theme applied to the egui context.
    pub theme: Theme,
    /// Client size in logical px; `None` picks `display::initial_client_size` for the monitor.
    pub initial_client: Option<(u16, u16)>,
    /// Scale the remote image to the window (aspect kept) instead of drawing it 1:1.
    pub smart_sizing: bool,
    /// Text on the Dock icon (macOS).
    pub badge: Option<String>,
    /// Send printable keys as characters of the local layout (VNC) instead of scan codes (RDP).
    pub vnc_keys: bool,
}

impl Default for WindowOptions {
    fn default() -> Self {
        Self {
            title: "FerroLink".to_owned(),
            theme: Theme::System,
            initial_client: None,
            smart_sizing: false,
            badge: None,
            vnc_keys: false,
        }
    }
}

/// A cursor change asked for by another thread.
enum CursorRequest {
    Custom {
        width: u16,
        height: u16,
        hotspot: (u16, u16),
        rgba: Vec<u8>,
    },
    Hidden,
    Default,
}

/// Requests from other threads, applied on the event loop thread.
#[derive(Default)]
struct Pending {
    cursor: Option<CursorRequest>,
    remote_size: Option<(u16, u16)>,
    smart_sizing: Option<bool>,
    toggle_fullscreen: bool,
    close: bool,
    title: Option<String>,
}

impl Pending {
    /// Queues a new title. A later request replaces an earlier one that was not applied yet.
    fn queue_title(&mut self, title: String) {
        self.title = Some(title);
    }
}

/// A handle other threads use to steer the window. Cheap to clone.
#[derive(Clone)]
pub struct WindowControl {
    pending: Arc<Mutex<Pending>>,
    proxy: EventLoopProxy<Wake>,
}

impl WindowControl {
    fn post(&self, change: impl FnOnce(&mut Pending)) {
        change(&mut self.pending.lock());
        self.request_repaint();
    }

    /// Asks for a frame now.
    pub fn request_repaint(&self) {
        // The receiver is gone only when the event loop has ended.
        let _ = self.proxy.send_event(Wake(Instant::now()));
    }

    /// Shows the remote pointer shape (`PointerShape`). `rgba` is `width * height * 4` bytes.
    pub fn set_remote_cursor(&self, width: u16, height: u16, hotspot: (u16, u16), rgba: Vec<u8>) {
        self.post(|p| {
            p.cursor = Some(CursorRequest::Custom {
                width,
                height,
                hotspot,
                rgba,
            });
        });
    }

    /// Hides the local pointer over the remote image (`PointerHidden`).
    pub fn hide_cursor(&self) {
        self.post(|p| p.cursor = Some(CursorRequest::Hidden));
    }

    /// Shows the system arrow (`PointerDefault`).
    pub fn default_cursor(&self) {
        self.post(|p| p.cursor = Some(CursorRequest::Default));
    }

    /// Tells the window the remote desktop size (`Resized`), for mouse mapping before the next
    /// frame arrives.
    pub fn set_remote_size(&self, width: u16, height: u16) {
        self.post(|p| p.remote_size = Some((width, height)));
    }

    /// Switches smart sizing on or off.
    pub fn set_smart_sizing(&self, on: bool) {
        self.post(|p| p.smart_sizing = Some(on));
    }

    /// Enters or leaves borderless full screen.
    pub fn toggle_fullscreen(&self) {
        self.post(|p| p.toggle_fullscreen = true);
    }

    /// Sets the window title. Applied on the event loop thread (`Title`).
    pub fn set_title(&self, title: String) {
        self.post(|p| p.queue_title(title));
    }

    /// Closes the window and ends the event loop.
    pub fn close(&self) {
        self.post(|p| p.close = true);
    }
}

/// Converts raw winit input into `InputEvent`s. Pure: no window, no GPU.
#[derive(Debug, Clone)]
pub struct InputMapper {
    remote: (u16, u16),
    client: (u32, u32),
    smart: bool,
    pointer: (f32, f32),
}

impl InputMapper {
    /// A mapper for a remote desktop of `remote` px drawn into a client area of `client`
    /// physical px.
    pub fn new(remote: (u16, u16), client: (u32, u32), smart: bool) -> Self {
        Self {
            remote,
            client,
            smart,
            pointer: (0.0, 0.0),
        }
    }

    /// Updates the remote desktop size.
    pub fn set_remote(&mut self, remote: (u16, u16)) {
        self.remote = remote;
    }

    /// Updates the client area size in physical px.
    pub fn set_client(&mut self, client: (u32, u32)) {
        self.client = client;
    }

    /// Switches smart sizing.
    pub fn set_smart(&mut self, smart: bool) {
        self.smart = smart;
    }

    /// Remote position of the last pointer position, `None` outside the image.
    fn position(&self) -> Option<(u16, u16)> {
        display::client_to_remote(self.pointer, self.remote, self.client, self.smart)
    }

    /// Pointer moved to `pos` (physical px, client area).
    pub fn cursor_moved(&mut self, pos: (f32, f32)) -> Option<InputEvent> {
        self.pointer = pos;
        let (x, y) = self.position()?;
        Some(InputEvent::MouseMove { x, y })
    }

    /// Mouse button at the last pointer position. `None` outside the image or for unknown buttons.
    pub fn button(&self, button: MouseButton, down: bool) -> Option<InputEvent> {
        let button = match button {
            MouseButton::Left => RdpButton::Left,
            MouseButton::Right => RdpButton::Right,
            MouseButton::Middle => RdpButton::Middle,
            MouseButton::Back => RdpButton::X1,
            MouseButton::Forward => RdpButton::X2,
            MouseButton::Other(_) => return None,
        };
        let (x, y) = self.position()?;
        Some(InputEvent::MouseButton { button, down, x, y })
    }

    /// Wheel movement. One notch is 120 units; trackpads report pixels.
    pub fn wheel(delta: MouseScrollDelta) -> InputEvent {
        let (x, y) = match delta {
            MouseScrollDelta::LineDelta(x, y) => (x * 120.0, y * 120.0),
            MouseScrollDelta::PixelDelta(p) => (p.x as f32, p.y as f32),
        };
        // RDP: positive horizontal scrolls right; winit: positive x scrolls left.
        // Float to int casts saturate.
        InputEvent::Wheel {
            delta_x: (-x) as i16,
            delta_y: y as i16,
        }
    }

    /// A physical key. Modifier keys do not auto repeat; Pause is the E1 sequence.
    pub fn key(code: KeyCode, down: bool, repeat: bool) -> Option<InputEvent> {
        if repeat && keymap::is_modifier(code) {
            return None;
        }
        if code == KeyCode::Pause {
            return down.then_some(InputEvent::Pause);
        }
        let (scancode, extended) = keymap::scancode(code)?;
        Some(InputEvent::Key {
            scancode,
            extended,
            down,
        })
    }
}

/// The local key event as the VNC key logic needs it.
fn vnc_press(code: KeyCode, event: &winit::event::KeyEvent) -> KeyPress {
    KeyPress {
        code,
        logical: logical_of(&event.logical_key),
        base: single_char(&event.key_without_modifiers()),
        down: event.state == ElementState::Pressed,
        repeat: event.repeat,
    }
}

fn logical_of(key: &Key) -> Logical {
    match key {
        Key::Dead(_) => Logical::Dead,
        Key::Character(_) => single_char(key).map_or(Logical::Other, Logical::Char),
        _ => Logical::Other,
    }
}

/// The character of a key that produces exactly one character.
fn single_char(key: &Key) -> Option<char> {
    let Key::Character(text) = key else {
        return None;
    };
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => Some(c),
        _ => None,
    }
}

/// Ctrl+Alt+Enter everywhere, Cmd+Ctrl+F also on macOS.
pub fn is_fullscreen_shortcut(code: KeyCode, mods: ModifiersState, macos: bool) -> bool {
    let enter = matches!(code, KeyCode::Enter | KeyCode::NumpadEnter);
    (enter && mods.control_key() && mods.alt_key())
        || (macos && code == KeyCode::KeyF && mods.control_key() && mods.super_key())
}

/// Where the remote image is drawn, in egui points. Smart sizing fits the window, otherwise the
/// image is 1:1 at the top-left corner.
pub fn image_rect(remote: (u16, u16), client: (u32, u32), smart: bool, ppp: f32) -> egui::Rect {
    let ppp = ppp.max(0.01);
    if smart {
        let (x, y, w, h) = display::fit_rect(remote, client);
        egui::Rect::from_min_size(egui::pos2(x / ppp, y / ppp), egui::vec2(w / ppp, h / ppp))
    } else {
        let size = egui::vec2(f32::from(remote.0), f32::from(remote.1)) / ppp;
        egui::Rect::from_min_size(egui::Pos2::ZERO, size)
    }
}

/// Builds the event loop. On macOS the default menu is off, so Cmd+Q, Cmd+H and Cmd+W reach the
/// remote session.
pub fn build_event_loop() -> anyhow::Result<EventLoop<Wake>> {
    let mut builder = EventLoop::<Wake>::with_user_event();
    #[cfg(target_os = "macos")]
    winit::platform::macos::EventLoopBuilderExtMacOS::with_default_menu(&mut builder, false);
    Ok(builder.build()?)
}

/// Called with the client size in logical px and the OS scale factor.
pub type OnResize = Box<dyn FnMut((u32, u32), f32)>;
/// Called with the input events produced by one window event.
pub type OnInput = Box<dyn FnMut(Vec<InputEvent>)>;
/// Called without arguments.
pub type OnSignal = Box<dyn FnMut()>;
/// Draws the egui overlay on top of the remote image.
pub type DrawOverlay = Box<dyn FnMut(&egui::Context)>;

/// The session window.
pub struct SessionWindow {
    source: Box<dyn FrameSource>,
    options: WindowOptions,
    control: WindowControl,
    mapper: InputMapper,
    modifiers: ModifiersState,
    /// Key state of a VNC session; `None` for RDP.
    vnc_keys: Option<VncKeys>,
    gfx: Option<Gfx>,
    repaint_at: Option<Instant>,
    error: Option<anyhow::Error>,
    /// The client area changed: logical px and scale factor.
    pub on_resize: Option<OnResize>,
    /// Remote input from the keyboard and mouse.
    pub on_input: Option<OnInput>,
    /// The window lost focus: the controller sends `ReleaseAllKeys`.
    pub on_focus_lost: Option<OnSignal>,
    /// The user closed the window.
    pub on_close: Option<OnSignal>,
    /// Draws dialogs and the toolbar.
    pub draw_overlay: Option<DrawOverlay>,
}

impl SessionWindow {
    /// A window for `source`. Call [`SessionWindow::run`] to show it.
    pub fn new(
        source: Box<dyn FrameSource>,
        options: WindowOptions,
        event_loop: &EventLoop<Wake>,
    ) -> Self {
        let control = WindowControl {
            pending: Arc::new(Mutex::new(Pending::default())),
            proxy: event_loop.create_proxy(),
        };
        let smart = options.smart_sizing;
        let vnc_keys = options.vnc_keys.then(|| VncKeys::new(ClientOs::current()));
        Self {
            source,
            options,
            control,
            mapper: InputMapper::new((0, 0), (1, 1), smart),
            modifiers: ModifiersState::empty(),
            vnc_keys,
            gfx: None,
            repaint_at: None,
            error: None,
            on_resize: None,
            on_input: None,
            on_focus_lost: None,
            on_close: None,
            draw_overlay: None,
        }
    }

    /// The handle other threads use to steer the window.
    pub fn control(&self) -> WindowControl {
        self.control.clone()
    }

    /// Shows the remote pointer shape.
    pub fn set_remote_cursor(&self, width: u16, height: u16, hotspot: (u16, u16), rgba: Vec<u8>) {
        self.control.set_remote_cursor(width, height, hotspot, rgba);
    }

    /// Hides the local pointer over the remote image.
    pub fn hide_cursor(&self) {
        self.control.hide_cursor();
    }

    /// Shows the system arrow.
    pub fn default_cursor(&self) {
        self.control.default_cursor();
    }

    /// Tells the window the remote desktop size.
    pub fn set_remote_size(&self, width: u16, height: u16) {
        self.control.set_remote_size(width, height);
    }

    /// Runs the event loop until the window closes.
    pub fn run(mut self, event_loop: EventLoop<Wake>) -> anyhow::Result<()> {
        event_loop.run_app(&mut self)?;
        match self.error.take() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    fn input(&mut self, events: Vec<InputEvent>) {
        if events.is_empty() {
            return;
        }
        if let Some(callback) = self.on_input.as_mut() {
            callback(events);
        }
    }

    fn initial_size(event_loop: &ActiveEventLoop, options: &WindowOptions) -> (u16, u16) {
        if let Some(size) = options.initial_client {
            return size;
        }
        let area = event_loop
            .primary_monitor()
            .or_else(|| event_loop.available_monitors().next())
            .map_or(
                WorkArea {
                    width: 1920,
                    height: 1080,
                    scale: 1.0,
                },
                |m| {
                    let scale = m.scale_factor();
                    let size = m.size().to_logical::<f64>(scale);
                    WorkArea {
                        width: size.width as u32,
                        height: size.height as u32,
                        scale: scale as f32,
                    }
                },
            );
        display::initial_client_size(area)
    }

    fn create(&mut self, event_loop: &ActiveEventLoop) -> anyhow::Result<()> {
        let (w, h) = Self::initial_size(event_loop, &self.options);
        let icon = eframe::icon_data::from_png_bytes(crate::icons::SESSION_PNG)
            .ok()
            .and_then(|i| winit::window::Icon::from_rgba(i.rgba, i.width, i.height).ok());
        let attributes = winit::window::Window::default_attributes()
            .with_window_icon(icon)
            .with_title(self.options.title.clone())
            .with_inner_size(winit::dpi::LogicalSize::new(f64::from(w), f64::from(h)));
        let gfx = Gfx::new(event_loop, attributes)?;
        theme::apply(gfx.egui.egui_ctx(), self.options.theme);
        let proxy = self.control.proxy.clone();
        // Honour `info.delay`: a callback that redraws at once loops forever.
        gfx.egui
            .egui_ctx()
            .set_request_repaint_callback(move |info| {
                if let Some(at) = Instant::now().checked_add(info.delay) {
                    let _ = proxy.send_event(Wake(at));
                }
            });
        let size = gfx.window.inner_size();
        self.mapper.set_client((size.width, size.height));
        // macOS has no window icons: the session process shows its own icon in the Dock.
        crate::platform::set_dock_icon(crate::icons::SESSION_PNG);
        if let Some(badge) = &self.options.badge {
            crate::platform::set_dock_badge(badge);
        }
        let control = self.control.clone();
        crate::platform::install_title_buttons(&gfx.window, move || control.request_repaint());
        self.gfx = Some(gfx);
        self.notify_resize();
        if let Some(gfx) = &self.gfx {
            gfx.window.request_redraw();
        }
        Ok(())
    }

    /// Reports the client size in logical px.
    fn notify_resize(&mut self) {
        let Some(gfx) = &self.gfx else { return };
        let scale = gfx.window.scale_factor();
        let size = gfx.window.inner_size().to_logical::<f64>(scale);
        let logical = (size.width.round() as u32, size.height.round() as u32);
        if let Some(callback) = self.on_resize.as_mut() {
            callback(logical, scale as f32);
        }
    }

    fn apply_pending(&mut self, event_loop: &ActiveEventLoop) {
        let pending = std::mem::take(&mut *self.control.pending.lock());
        if pending.close {
            event_loop.exit();
            return;
        }
        if let Some(size) = pending.remote_size {
            self.mapper.set_remote(size);
        }
        if let Some(smart) = pending.smart_sizing {
            self.mapper.set_smart(smart);
            self.options.smart_sizing = smart;
        }
        if let Some(title) = pending.title {
            // Kept in the options too, so a title set before the window exists is used at creation.
            self.options.title = title.clone();
            if let Some(gfx) = &self.gfx {
                gfx.window.set_title(&title);
            }
        }
        let Some(gfx) = &self.gfx else { return };
        if pending.toggle_fullscreen {
            Self::toggle_fullscreen(gfx);
        }
        match pending.cursor {
            Some(CursorRequest::Custom {
                width,
                height,
                hotspot,
                rgba,
            }) => match CustomCursor::from_rgba(rgba, width, height, hotspot.0, hotspot.1) {
                Ok(source) => {
                    gfx.window
                        .set_cursor(event_loop.create_custom_cursor(source));
                    gfx.window.set_cursor_visible(true);
                }
                Err(error) => tracing::warn!(%error, "pointer shape rejected"),
            },
            Some(CursorRequest::Hidden) => gfx.window.set_cursor_visible(false),
            Some(CursorRequest::Default) => {
                gfx.window.set_cursor(CursorIcon::Default);
                gfx.window.set_cursor_visible(true);
            }
            None => {}
        }
    }

    fn toggle_fullscreen(gfx: &Gfx) {
        let next = if gfx.window.fullscreen().is_some() {
            None
        } else {
            Some(Fullscreen::Borderless(None))
        };
        gfx.window.set_fullscreen(next);
    }

    /// Keeps the earliest pending deadline.
    fn schedule(&mut self, at: Option<Instant>) {
        self.repaint_at = self.repaint_at.into_iter().chain(at).min();
    }

    fn redraw(&mut self) -> Option<Instant> {
        let dirty = self.source.take_dirty();
        let shared = self.source.framebuffer();
        let gfx = self.gfx.as_mut()?;
        {
            let fb = shared.lock();
            if fb.width > 0 && fb.height > 0 {
                self.mapper.set_remote((fb.width, fb.height));
                gfx.upload(&fb, &dirty);
            }
        }
        let image = gfx.remote_texture();
        let smart = self.options.smart_sizing;
        let client = (
            gfx.window.inner_size().width,
            gfx.window.inner_size().height,
        );
        let overlay = &mut self.draw_overlay;
        gfx.frame(|ui| {
            let ctx = ui.ctx().clone();
            if let Some((id, size)) = image {
                let rect = image_rect(size, client, smart, ctx.pixels_per_point());
                let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                ctx.layer_painter(egui::LayerId::background()).image(
                    id,
                    rect,
                    uv,
                    egui::Color32::WHITE,
                );
            }
            if let Some(draw) = overlay.as_mut() {
                draw(&ctx);
            }
        })
    }

    fn keyboard(&mut self, event: &winit::event::KeyEvent, is_synthetic: bool) {
        let PhysicalKey::Code(code) = event.physical_key else {
            return;
        };
        let down = event.state == ElementState::Pressed;
        // Synthetic presses are replays of keys held when the window got focus.
        if is_synthetic && down {
            return;
        }
        if is_fullscreen_shortcut(code, self.modifiers, cfg!(target_os = "macos")) {
            if down && !event.repeat {
                if let Some(gfx) = &self.gfx {
                    Self::toggle_fullscreen(gfx);
                }
                // The modifiers went to the server already: release them there.
                self.release_all_keys();
            }
            return;
        }
        if let Some(keys) = self.vnc_keys.as_mut() {
            let events = keys.key(vnc_press(code, event));
            self.input(events);
            return;
        }
        if let Some(input) = InputMapper::key(code, down, event.repeat) {
            self.input(vec![input]);
        }
        // Never log key codes, mapped or not: the log would record passwords.
    }

    /// Releases every key on the server and forgets the local key state.
    fn release_all_keys(&mut self) {
        if let Some(keys) = self.vnc_keys.as_mut() {
            keys.reset();
        }
        self.input(vec![InputEvent::ReleaseAllKeys]);
    }

    fn handle_event(&mut self, event_loop: &ActiveEventLoop, event: WindowEvent) {
        let Some(gfx) = self.gfx.as_ref() else { return };
        let ctx = gfx.egui.egui_ctx().clone();
        let wants_keys = ctx.egui_wants_keyboard_input();
        let wants_pointer = ctx.egui_wants_pointer_input();
        match event {
            WindowEvent::CloseRequested => {
                if let Some(callback) = self.on_close.as_mut() {
                    callback();
                }
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                if let Some(gfx) = self.gfx.as_mut() {
                    gfx.resize_surface(size.width, size.height);
                    gfx.window.request_redraw();
                }
                self.mapper
                    .set_client((size.width.max(1), size.height.max(1)));
                self.notify_resize();
            }
            WindowEvent::ModifiersChanged(mods) => self.modifiers = mods.state(),
            WindowEvent::Focused(false) => {
                if let Some(keys) = self.vnc_keys.as_mut() {
                    keys.reset();
                }
                if let Some(callback) = self.on_focus_lost.as_mut() {
                    callback();
                }
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } if !wants_keys => self.keyboard(&event, is_synthetic),
            WindowEvent::CursorMoved { position, .. } if !wants_pointer => {
                let moved = self
                    .mapper
                    .cursor_moved((position.x as f32, position.y as f32));
                self.input(moved.into_iter().collect());
            }
            WindowEvent::CursorMoved { position, .. } => {
                // Keep the position current for the next click.
                self.mapper
                    .cursor_moved((position.x as f32, position.y as f32));
            }
            WindowEvent::MouseInput { state, button, .. } if !wants_pointer => {
                let down = state == ElementState::Pressed;
                let input = self.mapper.button(button, down);
                self.input(input.into_iter().collect());
            }
            WindowEvent::MouseWheel { delta, .. } if !wants_pointer => {
                self.input(vec![InputMapper::wheel(delta)]);
            }
            _ => {}
        }
    }
}

impl ApplicationHandler<Wake> for SessionWindow {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        if let Err(error) = self.create(event_loop) {
            self.error = Some(error);
            event_loop.exit();
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, Wake(at): Wake) {
        self.apply_pending(event_loop);
        // about_to_wait requests the redraw once `at` is reached.
        self.schedule(Some(at));
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(gfx) = self.gfx.as_mut() else { return };
        let response = gfx.egui.on_window_event(&gfx.window, &event);
        // egui-winit reports `repaint` for RedrawRequested too; asking again would never stop.
        if response.repaint && !matches!(event, WindowEvent::RedrawRequested) {
            gfx.window.request_redraw();
        }
        if matches!(event, WindowEvent::RedrawRequested) {
            let next = self.redraw();
            self.schedule(next);
        } else {
            self.handle_event(event_loop, event);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        match self.repaint_at {
            Some(at) if at <= now => {
                self.repaint_at = None;
                if let Some(gfx) = &self.gfx {
                    gfx.window.request_redraw();
                }
                event_loop.set_control_flow(ControlFlow::Wait);
            }
            Some(at) => event_loop.set_control_flow(ControlFlow::WaitUntil(at)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_conversion_maps_mouse_with_smart_sizing() {
        // 1280x720 remote in a 1600x1200 client: scale 1.25, image 1600x900 at y = 150.
        let mut mapper = InputMapper::new((1280, 720), (1600, 1200), true);
        assert_eq!(
            mapper.cursor_moved((800.0, 600.0)),
            Some(InputEvent::MouseMove { x: 640, y: 360 })
        );
        assert_eq!(
            mapper.button(MouseButton::Left, true),
            Some(InputEvent::MouseButton {
                button: RdpButton::Left,
                down: true,
                x: 640,
                y: 360
            })
        );
        // In the letterbox bars: nothing is sent.
        assert_eq!(mapper.cursor_moved((800.0, 100.0)), None);
        assert_eq!(mapper.button(MouseButton::Left, true), None);
        // Top-left corner of the image.
        assert_eq!(
            mapper.cursor_moved((0.0, 150.0)),
            Some(InputEvent::MouseMove { x: 0, y: 0 })
        );

        // Without smart sizing the image is 1:1 at the top-left.
        mapper.set_smart(false);
        assert_eq!(
            mapper.cursor_moved((800.0, 600.0)),
            Some(InputEvent::MouseMove { x: 800, y: 600 })
        );
        assert_eq!(mapper.cursor_moved((1300.0, 600.0)), None);
        assert_eq!(mapper.button(MouseButton::Other(9), true), None);
    }

    #[test]
    fn keys_wheel_and_shortcut() {
        assert_eq!(
            InputMapper::key(KeyCode::KeyA, true, false),
            Some(InputEvent::Key {
                scancode: 0x1E,
                extended: false,
                down: true
            })
        );
        assert_eq!(InputMapper::key(KeyCode::ShiftLeft, true, true), None);
        assert_eq!(
            InputMapper::key(KeyCode::Pause, true, false),
            Some(InputEvent::Pause)
        );
        assert_eq!(InputMapper::key(KeyCode::Pause, false, false), None);
        assert_eq!(
            InputMapper::wheel(MouseScrollDelta::LineDelta(1.0, -2.0)),
            InputEvent::Wheel {
                delta_x: -120,
                delta_y: -240
            }
        );
        let ctrl_alt = ModifiersState::CONTROL | ModifiersState::ALT;
        assert!(is_fullscreen_shortcut(KeyCode::Enter, ctrl_alt, false));
        assert!(!is_fullscreen_shortcut(
            KeyCode::Enter,
            ModifiersState::ALT,
            false
        ));
        let cmd_ctrl = ModifiersState::CONTROL | ModifiersState::SUPER;
        assert!(is_fullscreen_shortcut(KeyCode::KeyF, cmd_ctrl, true));
        assert!(!is_fullscreen_shortcut(KeyCode::KeyF, cmd_ctrl, false));
    }

    #[test]
    fn set_title_is_queued_for_the_loop_thread() {
        let mut pending = Pending::default();
        assert_eq!(pending.title, None);
        pending.queue_title("Disconnected \u{2014} lab".to_owned());
        assert_eq!(pending.title.as_deref(), Some("Disconnected \u{2014} lab"));
        // A later request replaces the one not applied yet; other requests stay untouched.
        pending.queue_title("lab \u{2014} FerroLink".to_owned());
        assert_eq!(pending.title.as_deref(), Some("lab \u{2014} FerroLink"));
        assert!(pending.cursor.is_none());
        assert!(!pending.close);
    }

    #[test]
    fn image_rect_in_points() {
        let r = image_rect((1280, 720), (1600, 1200), true, 2.0);
        assert_eq!(r.min, egui::pos2(0.0, 75.0));
        assert_eq!(r.size(), egui::vec2(800.0, 450.0));
        let r = image_rect((1280, 720), (1600, 1200), false, 2.0);
        assert_eq!(r.min, egui::Pos2::ZERO);
        assert_eq!(r.size(), egui::vec2(640.0, 360.0));
    }
}
