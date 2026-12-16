//! Icon-only buttons and the favourite star toggle.

use egui::{Button, Response, RichText, Ui};

use crate::theme::palette;

/// Every icon glyph the widgets and the gallery use. Each must exist in egui's bundled fonts;
/// the test `icon_glyphs_in_bundled_fonts` checks that.
pub const ICON_GLYPHS: [&str; 9] = ["⟳", "✖", "✏", "⚙", "+", "⏏", "★", "☆", "🗑"];

/// Square icon-only button. `icon` is a Unicode symbol such as "⟳"; `tooltip` is shown on
/// hover and is the name a screen reader says.
pub fn icon_button(ui: &mut Ui, icon: &str, tooltip: &str) -> Response {
    let response = square_button(ui, RichText::new(icon));
    name(&response, tooltip);
    response.on_hover_text(tooltip)
}

/// Star button that flips `on` when clicked. Filled stars use the accent colour.
pub fn star_toggle(ui: &mut Ui, on: &mut bool) -> Response {
    let (icon, tooltip) = if *on {
        ("★", "Remove from favorites")
    } else {
        ("☆", "Add to favorites")
    };
    let colour = palette(ui.visuals().dark_mode).accent;
    let mut text = RichText::new(icon);
    if *on {
        text = text.color(colour);
    }
    let response = square_button(ui, text);
    name(&response, tooltip);
    let response = response.on_hover_text(tooltip);
    if response.clicked() {
        *on = !*on;
    }
    response
}

/// A button as wide as it is high.
fn square_button(ui: &mut Ui, text: RichText) -> Response {
    let side = ui.spacing().interact_size.y;
    let padding = std::mem::replace(&mut ui.spacing_mut().button_padding, egui::Vec2::ZERO);
    let response = ui.add(Button::new(text).min_size(egui::Vec2::splat(side)));
    ui.spacing_mut().button_padding = padding;
    response
}

/// Replaces the accessible name, which would otherwise be the glyph.
fn name(response: &Response, label: &str) {
    response
        .ctx
        .accesskit_node_builder(response.id, |node| node.set_label(label));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{metrics, Platform};
    use crate::widgets::test_support::{node_rect, run};
    use egui::{FontId, RawInput};

    #[test]
    fn icon_glyphs_in_bundled_fonts() {
        let ctx = egui::Context::default();
        // Fonts are installed on the first pass, so run one empty frame first.
        let mut output = ctx.run_ui(RawInput::default(), |_ui| {});
        output.textures_delta.clear();
        // The Command symbol must also render if the macOS system font is missing.
        let glyphs = ICON_GLYPHS.iter().copied().chain(["⌘"]);
        let missing: Vec<&str> = ctx.fonts_mut(|fonts| {
            glyphs
                .filter(|icon| {
                    !icon
                        .chars()
                        .all(|c| fonts.has_glyph(&FontId::proportional(14.0), c))
                })
                .collect()
        });
        assert!(
            missing.is_empty(),
            "icons missing from bundled fonts: {missing:?}"
        );
    }

    #[test]
    fn icon_buttons_are_named_by_their_tooltip() {
        let mut starred = false;
        let nodes = run(450.0, |ui| {
            ui.horizontal(|ui| {
                icon_button(ui, "⟳", "Refresh");
                icon_button(ui, "+", "Add connection");
                star_toggle(ui, &mut starred);
            });
        });
        let side = f64::from(metrics(Platform::current()).control_height);
        for label in ["Refresh", "Add connection", "Add to favorites"] {
            let r = node_rect(&nodes, label);
            assert_eq!((r.x1 - r.x0, r.y1 - r.y0), (side, side), "{label}");
        }
        for (_, node) in &nodes {
            assert_ne!(node.label(), Some("⟳"), "glyph is still the name");
        }
    }
}
