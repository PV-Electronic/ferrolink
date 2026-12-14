//! Primary and destructive buttons, and the button row of a dialog.

use egui::{Align, Button, Color32, Layout, Response, Stroke, Ui, Widget};

use crate::theme::{metrics, mix, palette, Palette, Platform};

/// How the confirming button of a dialog looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmStyle {
    /// The filled default action.
    Primary,
    /// An action that destroys something: danger text, never filled, never the default.
    Destructive,
}

/// One of the two buttons of a dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogChoice {
    /// Close without doing anything.
    Cancel,
    /// Do what the dialog asks about.
    Confirm,
}

/// The one filled button of a view or dialog. Use it for the action that Return runs.
pub fn primary_button(ui: &mut Ui, text: &str) -> Response {
    primary(ui, Button::new(text))
}

/// A button for an action that destroys something.
pub fn destructive_button(ui: &mut Ui, text: &str) -> Response {
    destructive(ui, Button::new(text))
}

/// Left-to-right order of the dialog buttons on `platform`.
pub const fn dialog_order(platform: Platform) -> [DialogChoice; 2] {
    match platform {
        Platform::Windows => [DialogChoice::Confirm, DialogChoice::Cancel],
        Platform::MacOs | Platform::Linux => [DialogChoice::Cancel, DialogChoice::Confirm],
    }
}

/// The right-aligned button row at the bottom of a dialog, in the platform's order.
///
/// Give the dialog a width first (`ui.set_width`). Returns the button clicked this frame.
/// The dialog itself handles Return and Escape.
pub fn dialog_buttons(
    ui: &mut Ui,
    cancel: &str,
    confirm: &str,
    style: ConfirmStyle,
) -> Option<DialogChoice> {
    button_row(ui, Platform::current(), cancel, confirm, style)
}

fn button_row(
    ui: &mut Ui,
    platform: Platform,
    cancel: &str,
    confirm: &str,
    style: ConfirmStyle,
) -> Option<DialogChoice> {
    let m = metrics(platform);
    let order = dialog_order(platform);
    let label = |choice| match choice {
        DialogChoice::Cancel => cancel,
        DialogChoice::Confirm => confirm,
    };
    let widths = order.map(|choice| button_width(ui, label(choice), m.button_min_width));
    let mut clicked = None;
    let size = egui::vec2(ui.available_width(), m.control_height);
    // Left to right, so that Tab moves the way the eye does; leading space aligns right.
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
        let gap = ui.spacing().item_spacing.x;
        ui.add_space((size.x - widths.iter().sum::<f32>() - gap).max(0.0));
        for choice in order {
            let button = Button::new(label(choice)).min_size(egui::vec2(m.button_min_width, 0.0));
            let response = match (choice, style) {
                (DialogChoice::Cancel, _) => ui.add(button),
                (DialogChoice::Confirm, ConfirmStyle::Primary) => primary(ui, button),
                (DialogChoice::Confirm, ConfirmStyle::Destructive) => destructive(ui, button),
            };
            if response.clicked() {
                clicked = Some(choice);
            }
        }
    });
    clicked
}

/// The width `ui` gives a button with this text, to right-align a row laid out from the left.
pub(super) fn button_width(ui: &Ui, text: &str, min_width: f32) -> f32 {
    let galley = egui::WidgetText::from(text).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Button,
    );
    (galley.size().x + 2.0 * ui.spacing().button_padding.x).max(min_width)
}

fn primary(ui: &mut Ui, button: Button<'_>) -> Response {
    let p = palette(ui.visuals().dark_mode);
    let fill = p.accent_fill;
    let shade = |percent| mix(Color32::BLACK, fill, percent);
    let fills = [fill, shade(8), shade(16)];
    recoloured(ui, button, p.on_accent, fills, Border::None)
}

fn destructive(ui: &mut Ui, button: Button<'_>) -> Response {
    let p = palette(ui.visuals().dark_mode);
    recoloured(ui, button, p.danger, destructive_fills(&p), Border::Keep)
}

/// Fills of the destructive button at rest, hovered, and focused or pressed. The usual
/// hover and pressed fills leave too little contrast for red text in the dark themes: hover
/// shades towards the background instead, and focus keeps the control fill (the ring shows
/// where the keyboard is).
pub(crate) fn destructive_fills(p: &Palette) -> [Color32; 3] {
    [p.control, mix(p.background, p.control, 70), p.control]
}

/// Whether a recoloured button keeps the hairline of an ordinary button.
#[derive(Clone, Copy, PartialEq)]
enum Border {
    Keep,
    None,
}

/// Adds `button` with its own text colour and fills at rest, hovered, and focused or
/// pressed. Changing the visuals keeps hover and press feedback, which
/// `Button::fill` would remove.
fn recoloured(
    ui: &mut Ui,
    button: impl Widget,
    text: Color32,
    fills: [Color32; 3],
    border: Border,
) -> Response {
    let saved = ui.visuals().widgets.clone();
    let widgets = &mut ui.visuals_mut().widgets;
    let states = [
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
    ];
    for (state, fill) in states.into_iter().zip(fills) {
        state.fg_stroke = Stroke::new(1.0, text);
        state.weak_bg_fill = fill;
        if border == Border::None {
            state.bg_stroke = Stroke::new(1.0, fill);
        }
    }
    let response = ui.add(button);
    ui.visuals_mut().widgets = saved;
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::test_support::{node_rect, run, tab_order};

    #[test]
    fn button_order_follows_platform() {
        use DialogChoice::{Cancel, Confirm};
        assert_eq!(dialog_order(Platform::MacOs), [Cancel, Confirm]);
        assert_eq!(dialog_order(Platform::Linux), [Cancel, Confirm]);
        assert_eq!(dialog_order(Platform::Windows), [Confirm, Cancel]);
    }

    #[test]
    fn button_row_draws_in_order_and_right_aligned() {
        for platform in Platform::ALL {
            let nodes = run(450.0, |ui| {
                button_row(ui, platform, "Cancel", "Save", ConfirmStyle::Primary);
            });
            let cancel = node_rect(&nodes, "Cancel");
            let save = node_rect(&nodes, "Save");
            assert_eq!(cancel.y0, save.y0, "{platform:?}: not on one row");
            let windows = platform == Platform::Windows;
            assert_eq!(save.x0 < cancel.x0, windows, "{platform:?}: wrong order");
            let right = save.x1.max(cancel.x1);
            assert!((right - 450.0).abs() < 1.0, "{platform:?}: ends at {right}");
        }
    }

    #[test]
    fn tab_moves_through_dialog_buttons_left_to_right() {
        for platform in Platform::ALL {
            for style in [ConfirmStyle::Primary, ConfirmStyle::Destructive] {
                let order = tab_order(450.0, 2, |ui| {
                    button_row(ui, platform, "Cancel", "Delete", style);
                });
                let expected = match platform {
                    Platform::Windows => ["Delete", "Cancel"],
                    Platform::MacOs | Platform::Linux => ["Cancel", "Delete"],
                };
                assert_eq!(order, expected, "{platform:?} {style:?}");
            }
        }
    }
}
