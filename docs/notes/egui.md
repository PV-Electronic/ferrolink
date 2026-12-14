# egui, winit and wgpu: APIs of the pinned versions

Written by T-000. Read this before writing UI code. Older tutorials and model memory
describe older APIs that no longer compile.

| Crate | Version |
|---|---|
| egui, eframe, egui-winit, egui-wgpu | 0.38.0 |
| winit | 0.30.13 |
| wgpu | 30.0.2 |
| pollster | 1.0 |

The three listings below are complete programs. They compile with `cargo clippy -- -D warnings`
(macOS, rustc 1.100.1). Only listing 2 was run, on macOS, to check that it stops redrawing
when idle.

Crates need `eframe`, `egui`, `egui-winit`, `egui-wgpu`, `winit`, `wgpu` and `pollster`
from the workspace. Add `ferrolink` code on top; do not copy the `println!` or `eprintln!`
calls (the project logs with `tracing`).

## Changed names: use the right-hand column

| Old | egui 0.38 |
|---|---|
| `App::update(ctx, frame)` | `App::ui(ui, frame)` draws; `App::logic(ctx, frame)` for non-drawing work |
| `TopBottomPanel::top(id)`, `SidePanel::left(id)` | `egui::Panel::top(id)`, `Panel::left(id)` |
| `panel.show(ctx, ..)` | `panel.show(ui, ..)` (panels nest inside a `Ui`) |
| `ctx.wants_keyboard_input()` | `ctx.egui_wants_keyboard_input()` |
| `ctx.wants_pointer_input()` | `ctx.egui_wants_pointer_input()` |
| `ctx.style_mut(..)` | `ctx.global_style_mut(..)` or `ctx.all_styles_mut(..)` |
| `egui::Id::new(x)` | `egui::Id::unique(x)` |
| `ui.close_menu()` | `ui.close()` |
| `ctx.run(input, ..)` | `ctx.run_ui(input, \|ui\| ..)` |

## 1. eframe app (launcher, dialogs)

Covers: app skeleton, `TextEdit` with focus, suggestion popup list, `ComboBox`, context menu,
`Modal`, `Window`, `request_repaint_after`, keyboard shortcuts, RGBA texture,
`egui_wants_keyboard_input`.

```rust
//! eframe 0.38 widgets and APIs.
use std::time::Duration;

struct App {
    host: String,
    password: String,
    focus_host: bool,
    preset: usize,
    suggestions: Vec<String>,
    show_modal: bool,
    show_window: bool,
    texture: Option<egui::TextureHandle>,
}

const PRESETS: [&str; 2] = ["1920 x 1080", "1280 x 720"];
const FIND: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::F);

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("FerroLink")
            .with_inner_size([480.0, 600.0])
            .with_min_inner_size([420.0, 480.0]),
        ..Default::default()
    };
    eframe::run_native(
        "FerroLink",
        options,
        Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx)))),
    )
}

impl App {
    fn new(ctx: &egui::Context) -> Self {
        ctx.set_theme(egui::ThemePreference::System);
        ctx.all_styles_mut(|style| style.spacing.item_spacing = egui::vec2(8.0, 6.0));
        Self {
            host: String::new(),
            password: String::new(),
            focus_host: true,
            preset: 0,
            suggestions: vec!["srv01".into(), "srv02".into()],
            show_modal: false,
            show_window: false,
            texture: None,
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        // consume_shortcut returns true once and removes the event.
        if ctx.input_mut(|i| i.consume_shortcut(&FIND)) {
            self.focus_host = true;
        }
    }

    fn text_edit(&mut self, ui: &mut egui::Ui) {
        let response = ui.add(
            egui::TextEdit::singleline(&mut self.host)
                .hint_text("host name")
                .desired_width(f32::INFINITY),
        );
        if self.focus_host {
            response.request_focus();
            self.focus_host = false;
        }
        // Enter pressed: a single-line edit loses focus on Enter.
        if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            self.show_modal = true;
        }
        self.suggestion_popup(&response);
        ui.add(egui::TextEdit::singleline(&mut self.password).password(true));
    }

    fn suggestion_popup(&mut self, field: &egui::Response) {
        let open = field.has_focus() && !self.host.is_empty();
        let mut picked = None;
        egui::Popup::from_response(field)
            .open(open)
            .width(field.rect.width())
            .show(|ui| {
                for name in self.suggestions.iter().filter(|n| n.contains(&self.host)) {
                    // React on press: the field may lose focus, closing the popup, before clicked().
                    if ui.selectable_label(false, name).is_pointer_button_down_on() {
                        picked = Some(name.clone());
                    }
                }
            });
        if let Some(name) = picked {
            self.host = name;
        }
    }

    fn combo(&mut self, ui: &mut egui::Ui) {
        egui::ComboBox::from_label("Window size")
            .selected_text(PRESETS[self.preset])
            .show_ui(ui, |ui| {
                for (i, label) in PRESETS.iter().enumerate() {
                    ui.selectable_value(&mut self.preset, i, *label);
                }
            });
    }

    fn context_menu(&mut self, ui: &mut egui::Ui) {
        let row = ui.selectable_label(false, "srv01 (right-click me)");
        row.context_menu(|ui| {
            if ui.button("Connect").clicked() {
                ui.close();
            }
            ui.separator();
            if ui.button("Delete").clicked() {
                self.show_modal = true;
                ui.close();
            }
        });
    }

    fn modal(&mut self, ctx: &egui::Context) {
        if !self.show_modal {
            return;
        }
        let modal = egui::Modal::new(egui::Id::unique("confirm")).show(ctx, |ui| {
            ui.heading("Delete srv01?");
            ui.horizontal(|ui| {
                if ui.button("Delete").clicked() || ui.button("Cancel").clicked() {
                    ui.close();
                }
            });
        });
        // true on ui.close(), Escape or a click on the backdrop
        if modal.should_close() {
            self.show_modal = false;
        }
    }

    fn window(&mut self, ctx: &egui::Context) {
        egui::Window::new("Details")
            .open(&mut self.show_window)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label("content");
            });
    }

    fn texture(&mut self, ui: &mut egui::Ui) {
        let texture = self.texture.get_or_insert_with(|| {
            let (w, h) = (2, 2);
            let rgba = vec![255_u8; w * h * 4];
            let image = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
            ui.ctx()
                .load_texture("logo", image, egui::TextureOptions::LINEAR)
        });
        ui.image((texture.id(), egui::vec2(32.0, 32.0)));
    }
}

impl eframe::App for App {
    // Non-drawing work (polling, timers). Also runs while the window is hidden.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.shortcuts(ctx);
        // Wake again in 2 s even without input, e.g. to reload the store.
        ctx.request_repaint_after(Duration::from_secs(2));
    }

    // Drawing. `ui` is the root Ui of the window and has no margin or background.
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::top("toolbar").show(ui, |ui| {
            if ui.button("Details").clicked() {
                self.show_window = true;
            }
        });
        egui::CentralPanel::default().show(ui, |ui| {
            self.text_edit(ui);
            self.combo(ui);
            self.context_menu(ui);
            self.texture(ui);
            if ui.ctx().egui_wants_keyboard_input() {
                ui.label("a text field has the keyboard");
            }
        });
        let ctx = ui.ctx().clone();
        self.modal(&ctx);
        self.window(&ctx);
    }
}
```

## 2. Raw winit window with egui-winit and egui-wgpu (session window)

Covers: `ApplicationHandler`, wake-up from other threads with `EventLoopProxy`, raw
`physical_key`, delayed repaints, the egui frame and the wgpu 30 render pass.

Points that are easy to get wrong:

- `set_request_repaint_callback` receives a `delay`. Wait for it in `about_to_wait`. A callback
  that redraws at once loops forever as soon as any widget calls `request_repaint_after`.
- `on_window_event` returns `repaint: true` for `WindowEvent::RedrawRequested` itself. Do not call
  `request_redraw` for that event, or every frame requests the next one.
- `Surface::get_current_texture` returns the enum `CurrentSurfaceTexture`, not a `Result`.
- Present with `queue.present(frame)`.
- Always apply `textures_delta` (set before painting, free after), even when no frame is shown.
- `RenderPass::forget_lifetime` is required by `egui_wgpu::Renderer::render`.

```rust
//! winit 0.30 + egui-winit 0.38 + egui-wgpu 0.38 + wgpu 30, without eframe.
use std::sync::Arc;
use std::time::Instant;

use egui_wgpu::{Renderer, RendererOptions, ScreenDescriptor};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::PhysicalKey;
use winit::window::{Window, WindowId};

/// Sent through the EventLoopProxy: draw a frame at this time.
/// Other threads that want a frame now send `Wake(Instant::now())`.
#[derive(Debug)]
struct Wake(Instant);

struct Gfx {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    egui: egui_winit::State,
    renderer: Renderer,
}

struct App {
    proxy: EventLoopProxy<Wake>,
    gfx: Option<Gfx>,
    repaint_at: Option<Instant>,
}

fn main() -> Result<(), winit::error::EventLoopError> {
    let event_loop = EventLoop::<Wake>::with_user_event().build()?;
    let mut app = App {
        proxy: event_loop.create_proxy(),
        gfx: None,
        repaint_at: None,
    };
    event_loop.run_app(&mut app)
}

fn init(event_loop: &ActiveEventLoop) -> Result<Gfx, Box<dyn std::error::Error>> {
    let attributes = Window::default_attributes()
        .with_title("FerroLink session")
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
        .ok_or("surface not supported by adapter")?;
    // egui blends in gamma space: prefer a non-sRGB surface format.
    let formats = surface.get_capabilities(&adapter).formats;
    config.format = egui_wgpu::preferred_framebuffer_format(&formats)?;
    surface.configure(&device, &config);

    let ctx = egui::Context::default();
    let egui = egui_winit::State::new(
        ctx,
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
    })
}

impl ApplicationHandler<Wake> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        match init(event_loop) {
            Ok(gfx) => {
                // Lets egui (animations, other threads) wake the loop.
                // Honour `info.delay`: egui calls this in every frame that calls
                // request_repaint_after, so redrawing at once would never stop.
                let proxy = self.proxy.clone();
                gfx.egui
                    .egui_ctx()
                    .set_request_repaint_callback(move |info| {
                        if let Some(at) = Instant::now().checked_add(info.delay) {
                            let _ = proxy.send_event(Wake(at));
                        }
                    });
                gfx.window.request_redraw();
                self.gfx = Some(gfx);
            }
            Err(err) => {
                eprintln!("window setup failed: {err}");
                event_loop.exit();
            }
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, Wake(at): Wake) {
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
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                gfx.config.width = size.width.max(1);
                gfx.config.height = size.height.max(1);
                gfx.surface.configure(&gfx.device, &gfx.config);
                gfx.window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                let next = gfx.redraw();
                self.schedule(next);
            }
            WindowEvent::KeyboardInput { event: key, .. } => {
                // Forward to the remote session only when egui does not want the keyboard.
                if !gfx.egui.egui_ctx().egui_wants_keyboard_input() {
                    if let PhysicalKey::Code(code) = key.physical_key {
                        println!("key {code:?} {:?} repeat={}", key.state, key.repeat);
                    }
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // Honour egui's delayed repaints (request_repaint_after).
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

impl App {
    /// Keeps the earliest pending deadline.
    fn schedule(&mut self, at: Option<Instant>) {
        self.repaint_at = self.repaint_at.into_iter().chain(at).min();
    }
}

fn overlay(ui: &mut egui::Ui) {
    // No CentralPanel: the remote image drawn underneath stays visible.
    egui::Area::new(egui::Id::unique("toolbar"))
        .anchor(egui::Align2::CENTER_TOP, egui::Vec2::ZERO)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                let _ = ui.button("Disconnect");
            });
        });
}

impl Gfx {
    /// Draws one frame and returns when egui wants the next one.
    fn redraw(&mut self) -> Option<Instant> {
        let input = self.egui.take_egui_input(&self.window);
        let ctx = self.egui.egui_ctx().clone();
        let mut output = ctx.run_ui(input, overlay);
        self.egui
            .handle_platform_output(&self.window, std::mem::take(&mut output.platform_output));
        let repaint_at = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .and_then(|v| Instant::now().checked_add(v.repaint_delay));

        let jobs = ctx.tessellate(std::mem::take(&mut output.shapes), output.pixels_per_point);
        // Texture deltas must be applied even if no frame can be presented.
        for (id, deltas) in output.textures_delta.set.drain() {
            for delta in deltas {
                self.renderer
                    .update_texture(&self.device, &self.queue, id, &delta);
            }
        }
        self.paint(&jobs, output.pixels_per_point);
        for id in output.textures_delta.free.drain() {
            self.renderer.free_texture(&id);
        }
        repaint_at
    }

    fn paint(&mut self, jobs: &[egui::ClippedPrimitive], pixels_per_point: f32) {
        use wgpu::CurrentSurfaceTexture as Current;
        let frame = match self.surface.get_current_texture() {
            Current::Success(frame) | Current::Suboptimal(frame) => frame,
            Current::Outdated | Current::Lost => {
                self.surface.configure(&self.device, &self.config);
                self.window.request_redraw();
                return;
            }
            Current::Timeout | Current::Occluded | Current::Validation => return,
        };
        let view = frame.texture.create_view(&Default::default());
        let screen = ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point,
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
            // Draw the remote image quad into `pass` here, before egui.
            self.renderer
                .render(&mut pass.forget_lifetime(), jobs, &screen);
        }
        self.queue
            .submit(extra.into_iter().chain([encoder.finish()]));
        self.window.pre_present_notify();
        self.queue.present(frame);
    }
}
```

## 3. Remote framebuffer texture, dirty-rectangle upload

```rust
//! wgpu 30: a texture for the remote framebuffer, updated by dirty rectangle.

struct Rect {
    x: u16,
    y: u16,
    w: u16,
    h: u16,
}

fn create_remote_texture(device: &wgpu::Device, width: u32, height: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("remote"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        // NOT the sRGB variant: egui-wgpu renders to a non-sRGB surface.
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// Uploads one rectangle of a full RGBA8 framebuffer that is `fb_width` pixels wide.
fn upload(queue: &wgpu::Queue, texture: &wgpu::Texture, pixels: &[u8], fb_width: u32, r: &Rect) {
    let offset = (u64::from(r.y) * u64::from(fb_width) + u64::from(r.x)) * 4;
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: u32::from(r.x),
                y: u32::from(r.y),
                z: 0,
            },
            aspect: wgpu::TextureAspect::All,
        },
        pixels,
        wgpu::TexelCopyBufferLayout {
            offset,
            bytes_per_row: Some(fb_width * 4),
            rows_per_image: None,
        },
        wgpu::Extent3d {
            width: u32::from(r.w),
            height: u32::from(r.h),
            depth_or_array_layers: 1,
        },
    );
}

fn main() {
    let _ = (create_remote_texture, upload);
    let _ = Rect {
        x: 0,
        y: 0,
        w: 1,
        h: 1,
    };
}
```
