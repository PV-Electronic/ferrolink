//! A visible ring around the control that has the keyboard.
//!
//! egui draws a focused button like a pressed one, which is hard to tell from hover. This
//! plugin outlines the focused widget, built-in egui widgets included.

use egui::{Context, CornerRadius, Plugin, Stroke, StrokeKind, Ui};

use crate::theme::{metrics, palette, Platform};

/// Gap between the control and its ring, so the ring shows around accent-filled buttons too.
const GAP: f32 = 1.5;
/// Width of the ring.
pub(crate) const RING_WIDTH: f32 = 2.0;

struct FocusRing;

impl Plugin for FocusRing {
    fn debug_name(&self) -> &'static str {
        "ferrolink-focus-ring"
    }

    fn on_end_pass(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx();
        let Some(response) = ctx
            .memory(|m| m.focused())
            .and_then(|id| ctx.read_response(id))
        else {
            return;
        };
        // Scrolled out of view.
        if !response.interact_rect.is_positive() {
            return;
        }
        let p = palette(ui.visuals().dark_mode);
        let radius = metrics(Platform::current()).radius.saturating_add(2);
        ctx.layer_painter(response.layer_id)
            .with_clip_rect(response.interact_rect.expand(GAP + RING_WIDTH + 1.0))
            .rect_stroke(
                response.rect.expand(GAP),
                CornerRadius::same(radius),
                Stroke::new(RING_WIDTH, p.accent),
                StrokeKind::Outside,
            );
    }
}

/// Registers the ring on `ctx`. Calling it again does nothing.
pub(crate) fn install_focus_ring(ctx: &Context) {
    ctx.add_plugin(FocusRing);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, Modifiers, RawInput, Shape};

    fn has_ring(shapes: &[egui::epaint::ClippedShape]) -> bool {
        shapes
            .iter()
            .any(|clipped| matches!(&clipped.shape, Shape::Rect(r) if r.stroke.width == RING_WIDTH))
    }

    /// Draws one button, presses Tab and reports whether a ring shows before and after.
    fn ring_before_and_after_tab(ctx: &Context) -> (bool, bool) {
        let frame = |events: Vec<Event>| {
            let input = RawInput {
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let _ = ui.button("Connect");
            });
            output.textures_delta.clear();
            output.shapes
        };
        let before = has_ring(&frame(Vec::new()));
        let tab = Event::Key {
            key: Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        frame(vec![tab]);
        (before, has_ring(&frame(Vec::new())))
    }

    #[test]
    fn focused_control_gets_a_ring() {
        let ctx = Context::default();
        install_focus_ring(&ctx);
        assert_eq!(ring_before_and_after_tab(&ctx), (false, true));
    }

    #[test]
    fn apply_installs_the_focus_ring() {
        let ctx = Context::default();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        assert_eq!(ring_before_and_after_tab(&ctx), (false, true));
    }
}
