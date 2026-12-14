//! Inline message bar with a severity icon.

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Label, Layout, Margin, Pos2, Sense, Shape,
    Stroke, Ui,
};

use super::button::button_width;
use crate::theme::{metrics, mix, palette, Palette, Platform, BODY_SIZE};

/// Share of the severity colour in the bar background.
const TINT_PERCENT: u8 = 10;
/// Side of the severity icon.
const ICON_SIZE: f32 = 16.0;

/// Severity of an inline bar; sets its icon and colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarKind {
    /// Neutral information: a circle with "i", in the accent colour.
    Info,
    /// Something needs attention: a triangle with "!", in the warning colour.
    Warning,
    /// Something failed: a circle with a cross, in the danger colour.
    Error,
}

impl BarKind {
    fn colour(self, p: &Palette) -> Color32 {
        match self {
            Self::Info => p.accent,
            Self::Warning => p.warning,
            Self::Error => p.danger,
        }
    }

    /// The word a screen reader says before the text.
    fn severity(self) -> &'static str {
        match self {
            Self::Info => "Information",
            Self::Warning => "Warning",
            Self::Error => "Error",
        }
    }
}

/// Draws `text` in a full-width bar with one button per entry of `buttons`, grouped on the
/// right in the given order. The text wraps; the buttons stay on one row.
/// Returns the index of the button that was clicked this frame, if any.
pub fn inline_bar(ui: &mut Ui, kind: BarKind, text: &str, buttons: &[&str]) -> Option<usize> {
    let p = palette(ui.visuals().dark_mode);
    let m = metrics(Platform::current());
    let colour = kind.colour(&p);
    let mut clicked = None;
    Frame::new()
        .fill(mix(colour, p.surface, TINT_PERCENT))
        .stroke(Stroke::new(1.0, mix(colour, p.surface, 35)))
        .corner_radius(CornerRadius::same(m.radius.saturating_add(2)))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let row = egui::vec2(ui.available_width(), m.control_height);
            // Left to right, so that Tab and screen readers follow what is seen.
            ui.allocate_ui_with_layout(row, Layout::left_to_right(Align::Center), |ui| {
                let gap = ui.spacing().item_spacing.x;
                // egui makes every button at least `interact_size.x` wide.
                let min_button = ui.spacing().interact_size.x;
                let taken: f32 = buttons
                    .iter()
                    .map(|label| button_width(ui, label, min_button) + gap)
                    .sum();
                let space = egui::vec2((row.x - taken).max(0.0), row.y);
                ui.allocate_ui_with_layout(space, Layout::left_to_right(Align::Center), |ui| {
                    // Fill the space, so that the buttons end at the right edge.
                    ui.set_min_width(space.x);
                    severity_icon(ui, kind, colour, p.surface);
                    message(ui, kind, text);
                });
                for (index, label) in buttons.iter().enumerate() {
                    if ui.button(*label).clicked() {
                        clicked = Some(index);
                    }
                }
            });
        });
    clicked
}

/// The wrapped message, announced as "severity: text".
fn message(ui: &mut Ui, kind: BarKind, text: &str) {
    let response = ui.add(Label::new(text).wrap());
    let spoken = format!("{}: {text}", kind.severity());
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_value(spoken));
}

/// Paints the icon, so that its shape does not depend on which fonts are installed.
fn severity_icon(ui: &mut Ui, kind: BarKind, colour: Color32, on: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(ICON_SIZE), Sense::hover());
    let c = rect.center();
    let r = ICON_SIZE / 2.0;
    let painter = ui.painter();
    let glyph = |at: Pos2, text: &str| {
        let font = FontId::proportional(BODY_SIZE - 1.0);
        painter.text(at, Align2::CENTER_CENTER, text, font, on);
    };
    match kind {
        BarKind::Info => {
            painter.circle_filled(c, r, colour);
            glyph(c, "i");
        }
        BarKind::Warning => {
            let points = vec![
                Pos2::new(c.x, rect.top() + 0.5),
                Pos2::new(rect.right() + 0.5, rect.bottom() - 1.0),
                Pos2::new(rect.left() - 0.5, rect.bottom() - 1.0),
            ];
            painter.add(Shape::convex_polygon(points, colour, Stroke::NONE));
            glyph(Pos2::new(c.x, c.y + 1.5), "!");
        }
        BarKind::Error => {
            painter.circle_filled(c, r, colour);
            let d = r * 0.4;
            let stroke = Stroke::new(1.75, on);
            painter.line_segment([c + egui::vec2(-d, -d), c + egui::vec2(d, d)], stroke);
            painter.line_segment([c + egui::vec2(-d, d), c + egui::vec2(d, -d)], stroke);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test_support::{node_rect, run, tab_order};

    #[test]
    fn inline_bar_buttons_share_one_row() {
        let text = "Settings take effect on the next connection, and only for new windows.";
        let nodes = run(450.0, |ui| {
            inline_bar(ui, BarKind::Info, text, &["Retry", "Dismiss"]);
        });
        let retry = node_rect(&nodes, "Retry");
        let dismiss = node_rect(&nodes, "Dismiss");
        assert_eq!(retry.y0, dismiss.y0, "buttons are on two rows");
        assert!(retry.x1 <= dismiss.x0, "buttons are out of order");
        assert!(dismiss.x1 > 420.0 && dismiss.x1 <= 450.0, "not at right");
        let message = node_rect(&nodes, &format!("Information: {text}"));
        assert!(message.x1 <= retry.x0, "text runs under the buttons");
        let middle = |r: egui::accesskit::Rect| (r.y0 + r.y1) / 2.0;
        assert!(
            (middle(message) - middle(retry)).abs() < 2.0,
            "buttons are not centred on the wrapped text"
        );
    }

    #[test]
    fn inline_bar_short_button_stays_inside() {
        let nodes = run(450.0, |ui| {
            inline_bar(ui, BarKind::Warning, "Check the server.", &["OK"]);
        });
        let ok = node_rect(&nodes, "OK");
        assert!(ok.x1 <= 450.0, "button runs past the edge: {ok:?}");
        assert!(ok.x1 > 420.0, "button not at the right: {ok:?}");
    }

    #[test]
    fn inline_bar_announces_severity_and_text() {
        for (kind, spoken) in [
            (BarKind::Info, "Information: Saved."),
            (BarKind::Warning, "Warning: Saved."),
            (BarKind::Error, "Error: Saved."),
        ] {
            let nodes = run(450.0, |ui| {
                inline_bar(ui, kind, "Saved.", &[]);
            });
            node_rect(&nodes, spoken);
        }
    }

    #[test]
    fn tab_moves_through_bar_buttons_left_to_right() {
        let order = tab_order(450.0, 2, |ui| {
            inline_bar(ui, BarKind::Info, "Saved.", &["Retry", "Dismiss"]);
        });
        assert_eq!(order, ["Retry", "Dismiss"]);
    }
}
