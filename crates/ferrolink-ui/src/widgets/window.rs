//! Floating windows. Every dialog of FerroLink opens in the centre of its window: questions and
//! forms use `egui::Modal` (centred by itself); information windows use `centered_window`.

use egui::{Align2, Context, Frame, Id, Margin, Modal, RichText, Ui, Vec2, WidgetText, Window};

/// An information window that stays in the centre. Use this instead of `egui::Window::new`,
/// which opens in the top left corner.
pub fn centered_window<'open>(title: impl Into<WidgetText>) -> Window<'open> {
    Window::new(title.into())
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .collapsible(false)
        .resizable(false)
}

/// Space between a dialog's border and its content, in points.
const DIALOG_PADDING: i8 = 24;

/// A modal dialog with FerroLink's padding. Use this instead of `egui::Modal::new`.
pub fn dialog(ctx: &Context, id: Id) -> Modal {
    Modal::new(id)
        .frame(Frame::popup(&ctx.global_style()).inner_margin(Margin::same(DIALOG_PADDING)))
}

/// The centred title of a dialog.
pub fn dialog_title(ui: &mut Ui, title: impl Into<RichText>) {
    ui.vertical_centered(|ui| ui.heading(title));
    ui.add_space(12.0);
}
