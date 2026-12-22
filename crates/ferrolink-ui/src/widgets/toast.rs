//! Transient messages in the bottom-right corner, with an optional Undo button.

use egui::{Align2, Area, Context, Frame, Id, Margin, Order, Ui, Vec2};

use super::icon_button;
use crate::theme::{metrics, Platform};

/// Seconds a toast stays on screen, not counting the time it is hovered or focused.
pub const TOAST_LIFETIME_SECS: f64 = 6.0;

/// Identifies a toast, so that an Undo click can be matched to the operation it reverts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ToastId(u64);

/// What the user did in a toast this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastAction {
    /// The Undo button of the toast with this id was clicked. The toast is removed.
    Undo(ToastId),
}

#[derive(Debug, Clone)]
struct Toast {
    id: ToastId,
    text: String,
    undo_label: Option<String>,
    /// Seconds left on screen.
    remaining: f64,
    /// Time of the last frame that showed the toast, in egui seconds.
    seen_at: Option<f64>,
    /// Hovered or focused in the last frame: its time stands still.
    paused: bool,
}

/// Queue of toasts. Push from anywhere, draw once per frame with `show`.
#[derive(Debug, Default)]
pub struct ToastQueue {
    next_id: u64,
    toasts: Vec<Toast>,
}

/// What happened to one toast while it was drawn.
#[derive(Debug, Default)]
struct Drawn {
    undo: bool,
    close: bool,
    paused: bool,
}

impl ToastQueue {
    /// Adds a toast. `undo_label` adds an Undo button, e.g. `Some("Undo")`.
    pub fn push(&mut self, text: impl Into<String>, undo_label: Option<&str>) -> ToastId {
        let id = ToastId(self.next_id);
        self.next_id += 1;
        self.toasts.push(Toast {
            id,
            text: text.into(),
            undo_label: undo_label.map(str::to_owned),
            remaining: TOAST_LIFETIME_SECS,
            seen_at: None,
            paused: false,
        });
        id
    }

    /// Whether the toast with `id` is still on screen: not expired, closed or used.
    pub fn is_alive(&self, id: ToastId) -> bool {
        self.toasts.iter().any(|toast| toast.id == id)
    }

    /// Draws the queue and removes expired or closed toasts.
    /// Returns the action clicked this frame.
    pub fn show(&mut self, ctx: &Context) -> Option<ToastAction> {
        self.tick(ctx.input(|i| i.time));
        if self.toasts.is_empty() {
            return None;
        }
        // Wake up in time to hide the toasts even when the user is idle.
        ctx.request_repaint_after(std::time::Duration::from_millis(250));

        let mut undo = None;
        let mut closed = None;
        Area::new(Id::unique("ferrolink-toasts"))
            .anchor(Align2::RIGHT_BOTTOM, Vec2::new(-16.0, -16.0))
            .order(Order::Foreground)
            .show(ctx, |ui| {
                for toast in &mut self.toasts {
                    let drawn = draw(ui, toast);
                    toast.paused = drawn.paused;
                    if drawn.undo {
                        undo = Some(toast.id);
                    }
                    if drawn.close {
                        closed = Some(toast.id);
                    }
                }
            });
        self.toasts
            .retain(|t| Some(t.id) != undo && Some(t.id) != closed);
        undo.map(ToastAction::Undo)
    }

    /// Takes the time since the last frame off every running toast and removes used-up ones.
    fn tick(&mut self, now: f64) {
        for toast in &mut self.toasts {
            if let Some(before) = toast.seen_at.replace(now) {
                if !toast.paused {
                    toast.remaining -= now - before;
                }
            }
        }
        self.toasts.retain(|t| t.remaining > 1e-6);
    }
}

fn draw(ui: &mut Ui, toast: &Toast) -> Drawn {
    let mut drawn = Drawn::default();
    let radius = metrics(Platform::current()).overlay_radius;
    let frame = Frame::popup(ui.style())
        .corner_radius(radius)
        .inner_margin(Margin::symmetric(12, 8));
    let shown = frame.show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(&toast.text);
            ui.add_space(8.0);
            let mut focused = false;
            if let Some(label) = &toast.undo_label {
                let button = ui.button(label);
                drawn.undo = button.clicked();
                focused |= button.has_focus();
            }
            let close = icon_button(ui, "✖", "Close");
            drawn.close = close.clicked();
            focused |= close.has_focus();
            focused
        })
        .inner
    });
    drawn.paused = shown.inner || ui.rect_contains_pointer(shown.response.rect);
    drawn
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test_support::node_rect;
    use egui::{Event, Key, Modifiers, Pos2, RawInput, Rect};

    #[test]
    fn toast_expires_after_timeout() {
        let mut queue = ToastQueue::default();
        let id = queue.push("Connection deleted", Some("Undo"));
        assert_ne!(id, queue.push("Saved", None));
        // Not shown yet: nothing expires before the first frame.
        queue.tick(100.0);
        assert_eq!(queue.toasts.len(), 2);
        queue.tick(105.9);
        assert_eq!(queue.toasts.len(), 2, "toasts vanished before 6 s");
        queue.tick(106.0);
        assert!(queue.toasts.is_empty(), "toasts stayed after 6 s");
    }

    #[test]
    fn is_alive_follows_expiry() {
        let mut queue = ToastQueue::default();
        let id = queue.push("Deleted srv01", Some("Undo"));
        assert!(queue.is_alive(id));
        queue.tick(0.0);
        queue.tick(6.5);
        assert!(!queue.is_alive(id), "an expired toast is still alive");
    }

    #[test]
    fn push_keeps_text_and_undo_label() {
        let mut queue = ToastQueue::default();
        queue.push("Deleted srv01", Some("Undo"));
        assert_eq!(queue.toasts[0].text, "Deleted srv01");
        assert_eq!(queue.toasts[0].undo_label.as_deref(), Some("Undo"));
    }

    /// A 600 x 400 window that shows the queue once at `time`.
    fn frame(
        ctx: &Context,
        queue: &mut ToastQueue,
        time: f64,
        events: Vec<Event>,
    ) -> Vec<(egui::accesskit::NodeId, egui::accesskit::Node)> {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 400.0))),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            queue.show(ui.ctx());
        });
        output.textures_delta.clear();
        output
            .platform_output
            .accesskit_update
            .map(|u| u.nodes)
            .unwrap_or_default()
    }

    /// Runs frames every 0.25 s from `from` until `to`.
    fn idle(ctx: &Context, queue: &mut ToastQueue, from: f64, to: f64) {
        let mut time = from;
        while time < to {
            time += 0.25;
            frame(ctx, queue, time, Vec::new());
        }
    }

    fn shown() -> (Context, ToastQueue, Pos2) {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut queue = ToastQueue::default();
        queue.push("Deleted srv01", Some("Undo"));
        // The first pass of an area only measures it.
        frame(&ctx, &mut queue, 0.0, Vec::new());
        let nodes = frame(&ctx, &mut queue, 0.1, Vec::new());
        let undo = node_rect(&nodes, "Undo");
        let pos = Pos2::new(undo.x0 as f32 + 4.0, undo.y0 as f32 + 4.0);
        (ctx, queue, pos)
    }

    #[test]
    fn toast_pauses_while_hovered() {
        let (ctx, mut queue, undo) = shown();
        frame(&ctx, &mut queue, 0.2, vec![Event::PointerMoved(undo)]);
        idle(&ctx, &mut queue, 0.2, 30.0);
        assert_eq!(queue.toasts.len(), 1, "vanished under the pointer");
        frame(&ctx, &mut queue, 30.1, vec![Event::PointerGone]);
        idle(&ctx, &mut queue, 30.1, 40.0);
        assert!(queue.toasts.is_empty(), "stayed after the pointer left");
    }

    #[test]
    fn toast_pauses_while_focused() {
        let (ctx, mut queue, _) = shown();
        let tab = Event::Key {
            key: Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        frame(&ctx, &mut queue, 0.2, vec![tab]);
        idle(&ctx, &mut queue, 0.2, 30.0);
        assert_eq!(queue.toasts.len(), 1, "vanished while focused");
    }

    #[test]
    fn toast_close_button_removes_it() {
        let (ctx, mut queue, _) = shown();
        let nodes = frame(&ctx, &mut queue, 0.2, Vec::new());
        let close = node_rect(&nodes, "Close");
        let pos = Pos2::new(close.x0 as f32 + 4.0, close.y0 as f32 + 4.0);
        let click = |pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(&ctx, &mut queue, 0.3, vec![Event::PointerMoved(pos)]);
        frame(&ctx, &mut queue, 0.4, vec![click(true)]);
        frame(&ctx, &mut queue, 0.5, vec![click(false)]);
        assert!(queue.toasts.is_empty(), "close button did nothing");
    }
}
