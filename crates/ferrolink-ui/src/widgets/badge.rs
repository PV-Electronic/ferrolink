//! Small rounded status labels.

use egui::{CornerRadius, Frame, Margin, Response, RichText, Ui};

use crate::theme::{mix, palette};

/// Share of the status colour in a badge background; the rest is the surface colour.
const TINT_PERCENT: u8 = 10;

/// Meaning of a badge; sets its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeKind {
    /// Plain information, drawn in the muted text colour.
    Neutral,
    /// Good state, drawn in the success colour.
    Good,
    /// Needs attention, drawn in the warning colour.
    Warning,
}

/// Draws `text` as a pill-shaped badge.
pub fn badge(ui: &mut Ui, text: &str, kind: BadgeKind) -> Response {
    let p = palette(ui.visuals().dark_mode);
    let (fg, bg) = match kind {
        BadgeKind::Neutral => (p.muted, p.surface),
        BadgeKind::Good => (p.success, mix(p.success, p.surface, TINT_PERCENT)),
        BadgeKind::Warning => (p.warning, mix(p.warning, p.surface, TINT_PERCENT)),
    };
    Frame::new()
        .fill(bg)
        .stroke(egui::Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| ui.label(RichText::new(text).color(fg)))
        .response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{contrast_ratio, palette_for, Platform};

    #[test]
    fn badge_text_contrast_ok() {
        for platform in Platform::ALL {
            for dark in [false, true] {
                let p = palette_for(platform, dark);
                for (name, colour) in [("good", p.success), ("warning", p.warning)] {
                    let background = mix(colour, p.surface, TINT_PERCENT);
                    let ratio = contrast_ratio(colour, background);
                    assert!(
                        ratio >= 4.5,
                        "{platform:?} {name} badge (dark={dark}) contrast {ratio:.2}"
                    );
                }
            }
        }
    }
}
