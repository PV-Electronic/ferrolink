//! Floating windows. Every dialog of FerroLink opens in the centre of its window: questions and
//! forms use `egui::Modal` (centred by itself); information windows use `centered_window`.

use egui::{Align2, Vec2, WidgetText, Window};

/// An information window that stays in the centre. Use this instead of `egui::Window::new`,
/// which opens in the top left corner.
pub fn centered_window<'open>(title: impl Into<WidgetText>) -> Window<'open> {
    Window::new(title.into())
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .collapsible(false)
        .resizable(false)
}
