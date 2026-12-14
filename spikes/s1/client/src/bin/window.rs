//! Question 7: winit + wgpu + egui overlay showing the session framebuffer with dirty-rect
//! uploads. Same environment as `probe`, plus:
//! S1_EXIT_SECS (close after n seconds), S1_CAPTURE (write the last frame as PPM),
//! S1_RESIZE_AFTER (shrink the window after n seconds),
//! S1_ARBOARD=1 (bridge the system clipboard; off by default).

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui_wgpu::{Renderer, RendererOptions, ScreenDescriptor};
use parking_lot::Mutex;
use s1_client::connect::{connect, Settings};
use s1_client::input::{Button, InputEvent};
use s1_client::session::{self, Command, Emitter, Event, Framebuffer, Rect};
use s1_client::{capture, keymap, logging};
use tokio::sync::mpsc;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CustomCursor, Window, WindowId};

#[derive(Debug)]
struct Wake;

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// The remote image: a texture egui paints.
struct Remote {
    texture: wgpu::Texture,
    id: egui::TextureId,
    size: (u16, u16),
}

struct Gfx {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    egui: egui_winit::State,
    renderer: Renderer,
    remote: Option<Remote>,
}

impl Gfx {
    fn create_remote(&mut self, width: u16, height: u16) {
        if let Some(old) = self.remote.take() {
            self.renderer.free_texture(&old.id);
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("remote"),
            size: wgpu::Extent3d {
                width: u32::from(width),
                height: u32::from(height),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            // NOT sRGB: egui-wgpu renders to a non-sRGB surface.
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let id =
            self.renderer
                .register_native_texture(&self.device, &view, wgpu::FilterMode::Linear);
        self.remote = Some(Remote {
            texture,
            id,
            size: (width, height),
        });
    }

    /// Uploads only the changed rectangles.
    fn upload(&mut self, fb: &Framebuffer, dirty: &[Rect]) {
        let full = [Rect {
            x: 0,
            y: 0,
            w: fb.width,
            h: fb.height,
        }];
        let mut dirty = dirty;
        if self.remote.as_ref().map(|r| r.size) != Some((fb.width, fb.height)) {
            self.create_remote(fb.width, fb.height);
            dirty = &full;
        }
        let Some(remote) = &self.remote else { return };
        for r in dirty {
            // Rects queued before a resize may not fit any more.
            if u32::from(r.x) + u32::from(r.w) > u32::from(fb.width)
                || u32::from(r.y) + u32::from(r.h) > u32::from(fb.height)
            {
                continue;
            }
            let offset = (u64::from(r.y) * u64::from(fb.width) + u64::from(r.x)) * 4;
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &remote.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: u32::from(r.x),
                        y: u32::from(r.y),
                        z: 0,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &fb.pixels,
                wgpu::TexelCopyBufferLayout {
                    offset,
                    bytes_per_row: Some(u32::from(fb.width) * 4),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: u32::from(r.w),
                    height: u32::from(r.h),
                    depth_or_array_layers: 1,
                },
            );
        }
    }

    fn redraw(&mut self, status: &str, capture_to: Option<&str>) {
        let input = self.egui.take_egui_input(&self.window);
        let ctx = self.egui.egui_ctx().clone();
        let remote = self.remote.as_ref().map(|r| (r.id, r.size));
        let mut output = ctx.run_ui(input, |ui| {
            if let Some((id, (w, h))) = remote {
                // Smart sizing: fit the image, keep the aspect ratio.
                let area = ui.ctx().content_rect();
                let scale = (area.width() / f32::from(w)).min(area.height() / f32::from(h));
                let size = egui::vec2(f32::from(w), f32::from(h)) * scale;
                let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                ui.ctx().layer_painter(egui::LayerId::background()).image(
                    id,
                    egui::Rect::from_center_size(area.center(), size),
                    uv,
                    egui::Color32::WHITE,
                );
            }
            egui::Area::new(egui::Id::unique("toolbar"))
                .anchor(egui::Align2::CENTER_TOP, egui::Vec2::ZERO)
                .show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| ui.label(status));
                });
        });
        self.egui
            .handle_platform_output(&self.window, std::mem::take(&mut output.platform_output));
        let jobs = ctx.tessellate(std::mem::take(&mut output.shapes), output.pixels_per_point);
        for (id, deltas) in output.textures_delta.set.drain() {
            for delta in deltas {
                self.renderer
                    .update_texture(&self.device, &self.queue, id, &delta);
            }
        }
        self.paint(&jobs, output.pixels_per_point, capture_to);
        for id in output.textures_delta.free.drain() {
            self.renderer.free_texture(&id);
        }
    }

    fn paint(&mut self, jobs: &[egui::ClippedPrimitive], ppp: f32, capture_to: Option<&str>) {
        use wgpu::CurrentSurfaceTexture as Current;
        let frame = match self.surface.get_current_texture() {
            Current::Success(frame) | Current::Suboptimal(frame) => frame,
            Current::Outdated | Current::Lost => {
                self.surface.configure(&self.device, &self.config);
                self.window.request_redraw();
                return;
            }
            other => {
                tracing::warn!(?other, "no surface texture");
                return;
            }
        };
        let view = frame.texture.create_view(&Default::default());
        let screen = ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point: ppp,
        };
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let extra =
            self.renderer
                .update_buffers(&self.device, &self.queue, &mut encoder, jobs, &screen);
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("frame"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            self.renderer
                .render(&mut pass.forget_lifetime(), jobs, &screen);
        }
        self.queue
            .submit(extra.into_iter().chain([encoder.finish()]));
        if let Some(path) = capture_to {
            if let Err(error) = capture::save(&self.device, &self.queue, &frame.texture, path) {
                tracing::error!(%error, "capture failed");
            }
        }
        self.window.pre_present_notify();
        self.queue.present(frame);
    }
}

fn init(event_loop: &ActiveEventLoop) -> anyhow::Result<Gfx> {
    let attributes = Window::default_attributes()
        .with_title("FerroLink spike S1")
        .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 720.0));
    let window = Arc::new(event_loop.create_window(attributes)?);
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle(
        Box::new(event_loop.owned_display_handle()),
    ));
    let surface = instance.create_surface(window.clone())?;
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        compatible_surface: Some(&surface),
        ..Default::default()
    }))?;
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;
    let size = window.inner_size();
    let mut config = surface
        .get_default_config(&adapter, size.width.max(1), size.height.max(1))
        .ok_or_else(|| anyhow::anyhow!("surface not supported"))?;
    let formats = surface.get_capabilities(&adapter).formats;
    config.format = egui_wgpu::preferred_framebuffer_format(&formats)?;
    if var("S1_CAPTURE").is_some() {
        config.usage |= wgpu::TextureUsages::COPY_SRC;
    }
    surface.configure(&device, &config);
    let egui = egui_winit::State::new(
        egui::Context::default(),
        egui::ViewportId::ROOT,
        event_loop,
        Some(window.scale_factor() as f32),
        window.theme(),
        Some(device.limits().max_texture_dimension_2d as usize),
    );
    let renderer = Renderer::new(&device, config.format, RendererOptions::default());
    Ok(Gfx {
        window,
        surface,
        device,
        queue,
        config,
        egui,
        renderer,
        remote: None,
    })
}

struct App {
    gfx: Option<Gfx>,
    framebuffer: Arc<Mutex<Framebuffer>>,
    commands: mpsc::UnboundedSender<Command>,
    events: mpsc::UnboundedReceiver<Event>,
    dirty: Vec<Rect>,
    status: String,
    pointer: (f64, f64),
    clipboard: Option<arboard::Clipboard>,
    last_clipboard: String,
    next_poll: Instant,
    exit_at: Option<Instant>,
    captured: bool,
    uploaded_pixels: u64,
    /// S1_RESIZE_AFTER: seconds, then shrink the window to 1024x640 (logical).
    resize_at: Option<Instant>,
}

impl App {
    /// Window position (physical px) to remote pixel; inverse of the smart-sizing rectangle.
    fn remote_position(&self) -> Option<(u16, u16)> {
        let gfx = self.gfx.as_ref()?;
        let (w, h) = gfx.remote.as_ref()?.size;
        let size = gfx.window.inner_size();
        let scale =
            (f64::from(size.width) / f64::from(w)).min(f64::from(size.height) / f64::from(h));
        let x = (self.pointer.0 - (f64::from(size.width) - f64::from(w) * scale) / 2.0) / scale;
        let y = (self.pointer.1 - (f64::from(size.height) - f64::from(h) * scale) / 2.0) / scale;
        let inside = x >= 0.0 && y >= 0.0 && x < f64::from(w) && y < f64::from(h);
        inside.then_some((x as u16, y as u16))
    }

    fn input(&self, event: InputEvent) {
        // The receiver is gone only when the session ended.
        let _ = self.commands.send(Command::Input(vec![event]));
    }

    fn session_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        let Some(gfx) = self.gfx.as_mut() else { return };
        match event {
            Event::FrameUpdated(rects) => self.dirty.extend(rects),
            Event::PointerShape {
                width,
                height,
                hotspot,
                rgba,
            } => {
                // An empty or oversized shape is rejected by winit.
                match CustomCursor::from_rgba(rgba, width, height, hotspot.0, hotspot.1) {
                    Ok(source) => {
                        gfx.window
                            .set_cursor(event_loop.create_custom_cursor(source));
                        gfx.window.set_cursor_visible(true);
                    }
                    Err(error) => tracing::warn!(%error, "bad cursor"),
                }
            }
            Event::PointerHidden => gfx.window.set_cursor_visible(false),
            Event::PointerDefault => {
                gfx.window.set_cursor(winit::window::CursorIcon::Default);
                gfx.window.set_cursor_visible(true);
            }
            Event::RemoteClipboardText(text) => {
                if let Some(clipboard) = self.clipboard.as_mut() {
                    self.last_clipboard = text.clone();
                    if let Err(error) = clipboard.set_text(text) {
                        tracing::warn!(%error, "clipboard write failed");
                    }
                }
            }
            Event::Disconnected(reason) => self.status = format!("disconnected: {reason}"),
            other => tracing::info!(?other, "session event"),
        }
    }

    /// Local clipboard changes: arboard has no change notification, so poll.
    fn poll_clipboard(&mut self) {
        let Some(clipboard) = self.clipboard.as_mut() else {
            return;
        };
        if let Ok(text) = clipboard.get_text() {
            if text != self.last_clipboard {
                self.last_clipboard = text.clone();
                let _ = self.commands.send(Command::ClipboardLocalText(text));
            }
        }
    }

    fn redraw(&mut self) {
        let Some(gfx) = self.gfx.as_mut() else { return };
        let dirty = std::mem::take(&mut self.dirty);
        {
            let fb = self.framebuffer.lock();
            if fb.width > 0 {
                self.uploaded_pixels += dirty
                    .iter()
                    .map(|r| u64::from(r.w) * u64::from(r.h))
                    .sum::<u64>();
                gfx.upload(&fb, &dirty);
            }
        }
        let due = self
            .exit_at
            .is_some_and(|at| Instant::now() + Duration::from_secs(1) >= at);
        let capture_to = var("S1_CAPTURE").filter(|_| due && !self.captured);
        self.captured |= capture_to.is_some();
        gfx.redraw(&self.status, capture_to.as_deref());
    }

    fn mouse_button(&self, state: ElementState, button: MouseButton) {
        let button = match button {
            MouseButton::Left => Button::Left,
            MouseButton::Right => Button::Right,
            MouseButton::Middle => Button::Middle,
            MouseButton::Back => Button::X1,
            MouseButton::Forward => Button::X2,
            MouseButton::Other(_) => return,
        };
        if let Some((x, y)) = self.remote_position() {
            let down = state.is_pressed();
            self.input(InputEvent::MouseButton { button, down, x, y });
        }
    }

    fn key(&self, event: &winit::event::KeyEvent) {
        let PhysicalKey::Code(code) = event.physical_key else {
            return;
        };
        if event.repeat && keymap::is_modifier(code) {
            return; // would reach the server as repeated Alt/Win taps
        }
        let down = event.state.is_pressed();
        if code == KeyCode::Pause {
            if down {
                self.input(InputEvent::Pause);
            }
        } else if let Some((scancode, extended)) = keymap::scancode(code) {
            // Auto repeat arrives as repeated key-downs; `Database` sends release + press.
            self.input(InputEvent::Key {
                scancode,
                extended,
                down,
            });
        }
        // Never log key codes, mapped or not: the log would record passwords.
    }
}

impl ApplicationHandler<Wake> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        match init(event_loop) {
            Ok(gfx) => {
                gfx.window.request_redraw();
                self.gfx = Some(gfx);
            }
            Err(error) => {
                tracing::error!(%error, "window setup failed");
                event_loop.exit();
            }
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, _: Wake) {
        while let Ok(event) = self.events.try_recv() {
            self.session_event(event_loop, event);
        }
        if let Some(gfx) = &self.gfx {
            gfx.window.request_redraw();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(gfx) = self.gfx.as_mut() else { return };
        let response = gfx.egui.on_window_event(&gfx.window, &event);
        if response.repaint && !matches!(event, WindowEvent::RedrawRequested) {
            gfx.window.request_redraw();
        }
        let ctx = gfx.egui.egui_ctx().clone();
        match event {
            WindowEvent::CloseRequested => {
                let _ = self.commands.send(Command::Disconnect);
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                gfx.config.width = size.width.max(1);
                gfx.config.height = size.height.max(1);
                gfx.surface.configure(&gfx.device, &gfx.config);
                let scale_percent = (gfx.window.scale_factor() * 100.0).round() as u16;
                let _ = self.commands.send(Command::Resize {
                    width: u16::try_from(size.width).unwrap_or(8192),
                    height: u16::try_from(size.height).unwrap_or(8192),
                    scale_percent,
                });
            }
            WindowEvent::RedrawRequested => self.redraw(),
            WindowEvent::Focused(false) => self.input(InputEvent::ReleaseAllKeys),
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } if !ctx.egui_wants_keyboard_input()
                && !(is_synthetic && event.state.is_pressed()) =>
            {
                self.key(&event);
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer = (position.x, position.y);
                if let Some((x, y)) = self.remote_position() {
                    self.input(InputEvent::MouseMove { x, y });
                }
            }
            WindowEvent::MouseInput { state, button, .. } if !ctx.egui_wants_pointer_input() => {
                self.mouse_button(state, button);
            }
            WindowEvent::MouseWheel { delta, .. } if !ctx.egui_wants_pointer_input() => {
                // One notch = 120 units. Trackpads report pixels.
                let (x, y) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x * 120.0, y * 120.0),
                    MouseScrollDelta::PixelDelta(p) => (p.x as f32, p.y as f32),
                };
                // RDP: positive horizontal scrolls right, winit: positive x scrolls left.
                self.input(InputEvent::Wheel {
                    delta_x: -x as i16,
                    delta_y: y as i16,
                });
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        if now >= self.next_poll {
            self.poll_clipboard();
            self.next_poll = now + Duration::from_millis(500);
        }
        if self.resize_at.is_some_and(|at| now >= at) {
            self.resize_at = None;
            if let Some(gfx) = &self.gfx {
                let size = winit::dpi::LogicalSize::new(1024.0, 640.0);
                let _ = gfx.window.request_inner_size(size);
            }
        }
        if self.exit_at.is_some_and(|at| now >= at) {
            tracing::info!(pixels = self.uploaded_pixels, "uploaded");
            let _ = self.commands.send(Command::Disconnect);
            event_loop.exit();
        }
        if let (Some(gfx), Some(at)) = (&self.gfx, self.exit_at) {
            if !self.captured && now + Duration::from_secs(1) >= at {
                gfx.window.request_redraw();
            }
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(self.next_poll));
    }
}

fn settings() -> anyhow::Result<Settings> {
    use anyhow::Context as _;
    Ok(Settings {
        host: var("S1_HOST").context("S1_HOST")?,
        port: var("S1_PORT").map_or(Ok(3389), |p| p.parse())?,
        username: var("S1_USER").context("S1_USER")?,
        password: var("S1_PASSWORD").context("S1_PASSWORD")?,
        domain: var("S1_DOMAIN"),
        width: 1280,
        height: 720,
        scale_percent: 100,
        color_depth: var("S1_BPP").map_or(Ok(32), |p| p.parse())?,
        keyboard_layout: 0x0409,
        admin_session: var("S1_ADMIN").is_some(),
        require_nla: var("S1_REQUIRE_NLA").as_deref() != Some("0"),
        cert_pin: var("S1_PIN"),
    })
}

/// Connects on the runtime and feeds the window through `events` + the proxy.
async fn session_task(
    s: Settings,
    framebuffer: Arc<Mutex<Framebuffer>>,
    commands: mpsc::UnboundedReceiver<Command>,
    events: mpsc::UnboundedSender<Event>,
    proxy: EventLoopProxy<Wake>,
) {
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        let _ = proxy.send_event(Wake);
    });
    let out = Emitter { events, wake };
    let (backend, clip_events) = session::clipboard_pair(&s);
    // The spike trusts any certificate here; the real app shows the dialog.
    match connect(&s, backend, |_hash| async { true }).await {
        Ok((result, framed)) => {
            session::run(result, framed, framebuffer, commands, clip_events, out).await;
        }
        Err(error) => {
            tracing::error!("connect failed: {error:#}");
            let _ = out.events.send(Event::Disconnected(format!("{error:#}")));
            (out.wake)();
        }
    }
}

fn main() -> anyhow::Result<()> {
    logging::init();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let mut builder = EventLoop::<Wake>::with_user_event();
    // Without winit's default menu, Cmd+Q / Cmd+H / Cmd+W reach the remote session.
    #[cfg(target_os = "macos")]
    winit::platform::macos::EventLoopBuilderExtMacOS::with_default_menu(&mut builder, false);
    let event_loop = builder.build()?;
    let framebuffer = Arc::new(Mutex::new(Framebuffer::new(0, 0)));
    let (commands, command_rx) = mpsc::unbounded_channel();
    let (event_tx, events) = mpsc::unbounded_channel();
    runtime.spawn(session_task(
        settings()?,
        Arc::clone(&framebuffer),
        command_rx,
        event_tx,
        event_loop.create_proxy(),
    ));
    let mut app = App {
        gfx: None,
        framebuffer,
        commands,
        events,
        dirty: Vec::new(),
        status: "spike S1".to_owned(),
        pointer: (0.0, 0.0),
        clipboard: var("S1_ARBOARD").and_then(|_| arboard::Clipboard::new().ok()),
        last_clipboard: String::new(),
        next_poll: Instant::now(),
        exit_at: var("S1_EXIT_SECS")
            .and_then(|s| s.parse().ok())
            .map(|s| Instant::now() + Duration::from_secs(s)),
        captured: false,
        uploaded_pixels: 0,
        resize_at: var("S1_RESIZE_AFTER")
            .and_then(|s| s.parse().ok())
            .map(|s| Instant::now() + Duration::from_secs(s)),
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}
