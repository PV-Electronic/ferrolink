//! Shared widgets used by every FerroLink screen (tasks T-017, T-034).
//!
//! Each widget takes its colours from `crate::theme::palette`, so it looks the same in the
//! light and the dark theme. Icons are Unicode symbols from egui's default font.

mod badge;
mod bar;
mod button;
mod field_state;
mod focus;
mod icon;
mod text;
mod toast;
mod window;

pub use badge::{badge, BadgeKind};
pub use bar::{inline_bar, BarKind};
#[cfg(test)]
pub(crate) use button::destructive_fills;
pub use button::{
    destructive_button, dialog_buttons, dialog_order, primary_button, ConfirmStyle, DialogChoice,
};
pub use field_state::{clear_undo_history, follow_focus, forget_field};
pub(crate) use focus::install_focus_ring;
pub use icon::{icon_button, star_toggle, ICON_GLYPHS};
pub use text::{kbd_hint, kbd_text, muted_label, platform_shortcut, section_header};
pub use toast::{ToastAction, ToastId, ToastQueue, TOAST_LIFETIME_SECS};
pub use window::{centered_window, dialog, dialog_title};

/// Draws widgets without a window and reads the accessibility tree.
#[cfg(test)]
mod test_support {
    use egui::accesskit::{Node, NodeId, Rect};

    /// Two passes of `add` in a window `width` points wide, styled like a FerroLink screen.
    pub(super) fn run(width: f32, mut add: impl FnMut(&mut egui::Ui)) -> Vec<(NodeId, Node)> {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        let mut nodes = Vec::new();
        for _ in 0..2 {
            let size = egui::vec2(width, 400.0);
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, &mut add);
            output.textures_delta.clear();
            if let Some(update) = output.platform_output.accesskit_update {
                nodes = update.nodes;
            }
        }
        nodes
    }

    /// Names of the widgets that get focus on each of `presses` presses of Tab.
    pub(super) fn tab_order(
        width: f32,
        presses: usize,
        mut add: impl FnMut(&mut egui::Ui),
    ) -> Vec<String> {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        let mut frame = |events: Vec<egui::Event>| {
            let size = egui::vec2(width, 400.0);
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, &mut add);
            output.textures_delta.clear();
            output.platform_output.accesskit_update
        };
        frame(Vec::new());
        let tab = egui::Event::Key {
            key: egui::Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        (0..presses)
            .map(|_| {
                frame(vec![tab.clone()]);
                let update = frame(Vec::new()).expect("no accessibility tree");
                let focused = update.nodes.iter().find(|(id, _)| *id == update.focus);
                let name = focused.and_then(|(_, node)| node.label());
                name.unwrap_or_default().to_owned()
            })
            .collect()
    }

    /// Bounds of the node whose name (or, for text, value) is `name`.
    pub(super) fn node_rect(nodes: &[(NodeId, Node)], name: &str) -> Rect {
        let found = nodes
            .iter()
            .find(|(_, n)| n.label() == Some(name) || n.value() == Some(name));
        let Some(rect) = found.and_then(|(_, n)| n.bounds()) else {
            panic!("no widget named {name:?}");
        };
        rect
    }
}
