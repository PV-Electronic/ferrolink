//! The slim status bar at the bottom of the launcher.
//!
//! One flat row, with smaller text and lower buttons than the rest of the window.
//! Information on the left, About on the right. The New Connection, Credentials and Settings
//! commands are in the top action bar (`action_bar.rs`), so each is shown once. In a narrow
//! window the information drops away first. On macOS the actions are in the menu bar and the
//! bar shows the information only. The design follows the status bar of the sister
//! project notepadpv; see `docs/design/status-bar.md`.

use egui::{Align, Frame, Layout, Margin, Panel, TextStyle, Ui, Vec2};
use ferrolink_core::store::Store;

use super::actions::Action;
use crate::theme::{metrics, Platform, SMALL_SIZE};
use crate::widgets::muted_label;

/// Height of every button in the bar: four points less than a control, so the bar stays slim.
fn button_height() -> f32 {
    metrics(Platform::current()).control_height - 4.0
}
/// On macOS the actions live in the menu bar, not in the window.
const NATIVE_MENU: bool = cfg!(target_os = "macos");
/// Below this width the information text is hidden.
const INFO_MIN_WIDTH: f32 = 580.0;

/// What the left side of the bar says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusInfo {
    /// Number of saved connections.
    pub connections: usize,
    /// How many of them are favorites.
    pub favorites: usize,
}

impl StatusInfo {
    /// Counts the connections of `store`.
    pub fn from_store(store: &Store) -> Self {
        let all = store.connections();
        Self {
            connections: all.len(),
            favorites: all.iter().filter(|conn| conn.favorite).count(),
        }
    }

    /// "3 connections · 1 favorite".
    pub fn text(&self) -> String {
        let connections = plural(self.connections, "connection", "connections");
        let favorites = plural(self.favorites, "favorite", "favorites");
        format!("{connections} \u{b7} {favorites}")
    }
}

fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// Draws the bar as the bottom panel of the window.
pub fn show(ui: &mut Ui, info: StatusInfo, actions: &mut Vec<Action>) {
    let frame = Frame::new()
        .fill(ui.visuals().panel_fill)
        .inner_margin(Margin {
            left: 10,
            right: 8,
            top: 2,
            bottom: 2,
        });
    Panel::bottom("footer").frame(frame).show(ui, |ui| {
        compact_style(ui);
        if NATIVE_MENU {
            // macOS: New connection, Settings and About are in the menu bar.
            muted_label(ui, &info.text());
            return;
        }
        let width = ui.available_width();
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            // Right side first, so the information on the left takes the room that is left.
            if ui.button("About").clicked() {
                actions.push(Action::About);
            }
            if width >= INFO_MIN_WIDTH {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    muted_label(ui, &info.text());
                });
            }
        });
    });
}

/// Smaller text and lower buttons than the rest of the window.
fn compact_style(ui: &mut Ui) {
    let style = ui.style_mut();
    for text in [TextStyle::Body, TextStyle::Button] {
        style
            .text_styles
            .insert(text, egui::FontId::proportional(SMALL_SIZE));
    }
    style.spacing.button_padding = Vec2::new(7.0, 2.0);
    style.spacing.interact_size.y = button_height();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bottom_bar_keeps_about_and_the_info_only() {
        use super::super::test_support::{accessible_context, find, settle};
        let ctx = accessible_context();
        let info = StatusInfo {
            connections: 1,
            favorites: 0,
        };
        let mut add = |ui: &mut Ui| show(ui, info, &mut Vec::new());
        let shown = settle(&ctx, egui::vec2(600.0, 500.0), &mut add);
        for gone in [
            "+ New connection",
            "New Connection",
            "Settings",
            "Settings\u{2026}",
            "Credentials\u{2026}",
        ] {
            assert!(find(&shown.nodes, gone).is_none(), "{gone} is still here");
        }
        assert!(
            find(&shown.nodes, &info.text()).is_some(),
            "info text is gone"
        );
        // On macOS About is in the menu bar, so the bar has no button for it.
        assert_eq!(find(&shown.nodes, "About").is_some(), !NATIVE_MENU);
    }

    #[test]
    fn info_text_uses_singular_and_plural() {
        let text = |connections, favorites| {
            StatusInfo {
                connections,
                favorites,
            }
            .text()
        };
        assert_eq!(text(0, 0), "0 connections \u{b7} 0 favorites");
        assert_eq!(text(1, 1), "1 connection \u{b7} 1 favorite");
        assert_eq!(text(3, 2), "3 connections \u{b7} 2 favorites");
    }
}
