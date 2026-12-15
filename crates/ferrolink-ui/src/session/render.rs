//! Owned by T-022: wgpu drawing of the remote image.
//!
//! The remote image lives in an `Rgba8Unorm` texture (not the sRGB variant: egui-wgpu renders to
//! a non-sRGB surface, an sRGB texture would look too dark). The texture is registered with the
//! egui renderer and painted by egui on the background layer, so the overlay is drawn on top.

use std::sync::Arc;
use std::time::Instant;

use egui_wgpu::{Renderer, RendererOptions, ScreenDescriptor};
use ferrolink_session::api::{Framebuffer, Rect};
use winit::event_loop::ActiveEventLoop;
use winit::window::Window;

/// Bytes per pixel of the framebuffer and the texture.
const BPP: usize = 4;

/// Copies the rows of `rect` out of a `fb_width` px wide RGBA8 `pixels` into `out`, tightly
/// packed (`rect.w * 4` bytes per row). `out` is cleared first.
///
/// Returns `false` and leaves `out` empty when the rectangle is empty or does not fit the
/// buffer (a rectangle queued before a resize).
pub fn staging_copy_rows(pixels: &[u8], fb_width: u16, rect: &Rect, out: &mut Vec<u8>) -> bool {
    out.clear();
    let (x, y) = (usize::from(rect.x), usize::from(rect.y));
    let (w, h) = (usize::from(rect.w), usize::from(rect.h));
    let stride = usize::from(fb_width) * BPP;
    if w == 0 || h == 0 || x + w > usize::from(fb_width) {
        return false;
    }
    let row_bytes = w * BPP;
    let end = (y + h - 1) * stride + x * BPP + row_bytes;
    if end > pixels.len() {
        return false;
    }
    out.reserve(row_bytes * h);
    for row in y..y + h {
        let start = row * stride + x * BPP;
        out.extend_from_slice(&pixels[start..start + row_bytes]);
    }
    true
}

/// Tracks the size of the remote texture without touching the GPU.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TextureSize {
    current: Option<(u16, u16)>,
}

impl TextureSize {
    /// Called with the size the framebuffer has now. Returns `true` when the texture must be
    /// (re)created, in which case the whole image has to be uploaded.
    pub fn update(&mut self, wanted: (u16, u16)) -> bool {
        if wanted.0 == 0 || wanted.1 == 0 || self.current == Some(wanted) {
            return false;
        }
        self.current = Some(wanted);
        true
    }

    /// The size of the texture that exists, if any.
    pub fn current(&self) -> Option<(u16, u16)> {
        self.current
    }
}

/// The texture of the remote image and its egui id.
struct RemoteImage {
    texture: wgpu::Texture,
    id: egui::TextureId,
}

/// Window, surface, device and egui renderer.
pub struct Gfx {
    pub window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    pub egui: egui_winit::State,
    renderer: Renderer,
    remote: Option<RemoteImage>,
    size: TextureSize,
    staging: Vec<u8>,
}

impl Gfx {
    /// Creates the window, the surface and the renderers.
    pub fn new(
        event_loop: &ActiveEventLoop,
        attributes: winit::window::WindowAttributes,
    ) -> anyhow::Result<Self> {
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
            .ok_or_else(|| anyhow::anyhow!("surface not supported by adapter"))?;
        let formats = surface.get_capabilities(&adapter).formats;
        config.format = egui_wgpu::preferred_framebuffer_format(&formats)?;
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
        Ok(Self {
            window,
            surface,
            device,
            queue,
            config,
            egui,
            renderer,
            remote: None,
            size: TextureSize::default(),
            staging: Vec::new(),
        })
    }

    /// Reconfigures the surface after a window resize.
    pub fn resize_surface(&mut self, width: u32, height: u32) {
        self.config.width = width.max(1);
        self.config.height = height.max(1);
        self.surface.configure(&self.device, &self.config);
    }

    /// The id of the remote texture and its size, once one exists.
    pub fn remote_texture(&self) -> Option<(egui::TextureId, (u16, u16))> {
        Some((self.remote.as_ref()?.id, self.size.current()?))
    }

    fn create_remote(&mut self, width: u16, height: u16) {
        if let Some(old) = self.remote.take() {
            self.renderer.free_texture(&old.id);
            old.texture.destroy();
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
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let id =
            self.renderer
                .register_native_texture(&self.device, &view, wgpu::FilterMode::Linear);
        self.remote = Some(RemoteImage { texture, id });
    }

    /// Uploads the dirty rectangles; the whole image when the remote size changed.
    pub fn upload(&mut self, fb: &Framebuffer, dirty: &[Rect]) {
        if fb.width == 0 || fb.height == 0 {
            return;
        }
        let full = [Rect {
            x: 0,
            y: 0,
            w: fb.width,
            h: fb.height,
        }];
        let mut dirty = dirty;
        if self.size.update((fb.width, fb.height)) || self.remote.is_none() {
            self.create_remote(fb.width, fb.height);
            dirty = &full;
        }
        let Some(remote) = &self.remote else { return };
        for rect in dirty {
            if !staging_copy_rows(&fb.pixels, fb.width, rect, &mut self.staging) {
                continue;
            }
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &remote.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: u32::from(rect.x),
                        y: u32::from(rect.y),
                        z: 0,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &self.staging,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(u32::from(rect.w) * BPP as u32),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: u32::from(rect.w),
                    height: u32::from(rect.h),
                    depth_or_array_layers: 1,
                },
            );
        }
    }

    /// Runs one egui frame with `ui` and presents it. Returns when egui wants the next frame.
    pub fn frame(&mut self, ui: impl FnMut(&mut egui::Ui)) -> Option<Instant> {
        let input = self.egui.take_egui_input(&self.window);
        let ctx = self.egui.egui_ctx().clone();
        let mut output = ctx.run_ui(input, ui);
        self.egui
            .handle_platform_output(&self.window, std::mem::take(&mut output.platform_output));
        let repaint_at = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .and_then(|v| Instant::now().checked_add(v.repaint_delay));
        let jobs = ctx.tessellate(std::mem::take(&mut output.shapes), output.pixels_per_point);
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
            self.renderer
                .render(&mut pass.forget_lifetime(), jobs, &screen);
        }
        self.queue
            .submit(extra.into_iter().chain([encoder.finish()]));
        self.window.pre_present_notify();
        self.queue.present(frame);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staging_copy_rows() {
        // 4x3 image, each pixel's bytes are its index.
        let pixels: Vec<u8> = (0..4 * 3).flat_map(|i| [i as u8; 4]).collect();
        let rect = Rect {
            x: 1,
            y: 1,
            w: 2,
            h: 2,
        };
        let mut out = vec![9; 3];
        assert!(super::staging_copy_rows(&pixels, 4, &rect, &mut out));
        let expect: Vec<u8> = [5u8, 6, 9, 10].iter().flat_map(|&i| [i; 4]).collect();
        assert_eq!(out, expect);

        // Does not fit: wider than the image, taller than the buffer, empty.
        let wide = Rect { w: 4, ..rect };
        assert!(!super::staging_copy_rows(&pixels, 4, &wide, &mut out));
        assert!(out.is_empty());
        let tall = Rect { h: 3, ..rect };
        assert!(!super::staging_copy_rows(&pixels, 4, &tall, &mut out));
        let empty = Rect { w: 0, ..rect };
        assert!(!super::staging_copy_rows(&pixels, 4, &empty, &mut out));
        // Full image is a plain copy.
        let all = Rect {
            x: 0,
            y: 0,
            w: 4,
            h: 3,
        };
        assert!(super::staging_copy_rows(&pixels, 4, &all, &mut out));
        assert_eq!(out, pixels);
    }

    #[test]
    fn texture_resize_on_remote_size_change() {
        let mut size = TextureSize::default();
        assert_eq!(size.current(), None);
        assert!(size.update((1280, 720)), "first frame creates the texture");
        assert!(!size.update((1280, 720)), "same size keeps it");
        assert!(size.update((1920, 1080)), "new remote size recreates it");
        assert_eq!(size.current(), Some((1920, 1080)));
        assert!(!size.update((0, 0)), "empty framebuffer is ignored");
        assert_eq!(size.current(), Some((1920, 1080)));
    }
}
