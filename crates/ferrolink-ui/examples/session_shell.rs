//! Session window shell without a server: a moving square on a gradient, updated through dirty
//! rectangles only. Needs a display; run with
//! `cargo run -p ferrolink-ui --example session_shell`.
//! Ctrl+Alt+Enter (macOS also Cmd+Ctrl+F) toggles full screen.

use std::sync::Arc;
use std::time::Duration;

use ferrolink_session::api::{Framebuffer, Rect};
use ferrolink_ui::session::window::{
    build_event_loop, FrameSource, SessionWindow, WindowControl, WindowOptions,
};
use parking_lot::Mutex;

const WIDTH: u16 = 1280;
const HEIGHT: u16 = 720;
const SQUARE: u16 = 96;

/// Fake session: shares the framebuffer with the animation thread.
struct Animated {
    framebuffer: Arc<Mutex<Framebuffer>>,
    dirty: Arc<Mutex<Vec<Rect>>>,
}

impl FrameSource for Animated {
    fn framebuffer(&self) -> Arc<Mutex<Framebuffer>> {
        Arc::clone(&self.framebuffer)
    }

    fn take_dirty(&mut self) -> Vec<Rect> {
        std::mem::take(&mut *self.dirty.lock())
    }
}

/// Background colour of a pixel: a diagonal gradient.
fn background(x: u16, y: u16) -> [u8; 4] {
    [(x / 6) as u8, (y / 3) as u8, 96, 255]
}

fn fill(fb: &mut Framebuffer, r: Rect, pixel: impl Fn(u16, u16) -> [u8; 4]) {
    for y in r.y..r.y + r.h {
        for x in r.x..r.x + r.w {
            let at = (usize::from(y) * usize::from(fb.width) + usize::from(x)) * 4;
            fb.pixels[at..at + 4].copy_from_slice(&pixel(x, y));
        }
    }
}

/// Square position at frame `n`: bounces inside the image.
fn position(n: u32) -> (u16, u16) {
    let bounce = |n: u32, max: u32| {
        let t = n % (2 * max);
        if t < max {
            t
        } else {
            2 * max - t
        }
    };
    let x = bounce(n * 5, u32::from(WIDTH - SQUARE));
    let y = bounce(n * 3, u32::from(HEIGHT - SQUARE));
    (x as u16, y as u16)
}

fn animate(
    framebuffer: Arc<Mutex<Framebuffer>>,
    dirty: Arc<Mutex<Vec<Rect>>>,
    control: WindowControl,
) {
    let all = Rect {
        x: 0,
        y: 0,
        w: WIDTH,
        h: HEIGHT,
    };
    fill(&mut framebuffer.lock(), all, background);
    dirty.lock().push(all);
    let mut previous: Option<Rect> = None;
    let mut n = 0u32;
    loop {
        let (x, y) = position(n);
        let now = Rect {
            x,
            y,
            w: SQUARE,
            h: SQUARE,
        };
        {
            let mut fb = framebuffer.lock();
            let mut dirty = dirty.lock();
            if let Some(old) = previous {
                fill(&mut fb, old, background);
                dirty.push(old);
            }
            fill(&mut fb, now, |_, _| [255, 200, 0, 255]);
            dirty.push(now);
        }
        previous = Some(now);
        control.request_repaint();
        std::thread::sleep(Duration::from_millis(16));
        n = n.wrapping_add(1);
    }
}

fn main() -> anyhow::Result<()> {
    let framebuffer = Arc::new(Mutex::new(Framebuffer {
        width: WIDTH,
        height: HEIGHT,
        pixels: vec![0; usize::from(WIDTH) * usize::from(HEIGHT) * 4],
    }));
    let dirty = Arc::new(Mutex::new(Vec::new()));
    let source = Animated {
        framebuffer: Arc::clone(&framebuffer),
        dirty: Arc::clone(&dirty),
    };
    let event_loop = build_event_loop()?;
    let mut window = SessionWindow::new(
        Box::new(source),
        WindowOptions {
            title: "FerroLink session shell".to_owned(),
            smart_sizing: true,
            ..WindowOptions::default()
        },
        &event_loop,
    );
    window.on_resize = Some(Box::new(|logical, scale| {
        println!(
            "resize {}x{} logical at scale {scale}",
            logical.0, logical.1
        );
    }));
    window.on_input = Some(Box::new(|events| {
        // Counts only: input events are never printed.
        println!("{} input event(s)", events.len());
    }));
    window.on_focus_lost = Some(Box::new(|| println!("focus lost")));
    let toolbar = egui::Id::unique("shell_toolbar");
    window.draw_overlay = Some(Box::new(move |ctx| {
        egui::Area::new(toolbar)
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 8.0))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.label("Ctrl+Alt+Enter: full screen");
                });
            });
    }));
    let control = window.control();
    std::thread::spawn(move || animate(framebuffer, dirty, control));
    window.run(event_loop)
}
