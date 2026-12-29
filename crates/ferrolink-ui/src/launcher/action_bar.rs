//! The top action bar of the launcher: New Connection, Credentials, Backup, Settings and Help in
//! one row.
//!
//! The bar is a top panel, so it stays above the scrolling content. Its buttons push the same
//! actions as the shortcuts and the native menu (`Action::New`, `Action::Credentials`,
//! `Action::Settings`). The shortcut hints sit beside their buttons and drop out in a narrow
//! window. The bar never shows messages, so its size does not change.

use egui::{Frame, Margin, Panel, Ui};

use super::actions::Action;
use crate::theme::{metrics, Platform};
use crate::widgets::kbd_hint;

/// Below this width the shortcut hints are hidden, so the buttons keep their room.
const HINTS_MIN_WIDTH: f32 = 680.0;

/// Draws the bar as the top panel of the window. `credentials` is false in public (read-only)
/// mode, where the Credentials button is not offered.
pub fn show(ui: &mut Ui, credentials: bool, actions: &mut Vec<Action>) {
    let frame = Frame::new()
        .fill(ui.visuals().panel_fill)
        .inner_margin(padding());
    Panel::top("action_bar").frame(frame).show(ui, |ui| {
        let hints = ui.available_width() >= HINTS_MIN_WIDTH;
        ui.horizontal_wrapped(|ui| {
            if ui.button("New Connection\u{2026}").clicked() {
                actions.push(Action::New);
            }
            if hints {
                kbd_hint(ui, "Ctrl+N");
            }
            if ui.button("Search Network\u{2026}").clicked() {
                actions.push(Action::SearchNetwork);
            }
            if credentials && ui.button("Credentials\u{2026}").clicked() {
                actions.push(Action::Credentials);
            }
            // Backup reads saved passwords, so it goes with the credentials.
            if credentials && ui.button("Backup\u{2026}").clicked() {
                actions.push(Action::Backup);
            }
            if ui.button("Settings\u{2026}").clicked() {
                actions.push(Action::Settings);
            }
            if hints {
                kbd_hint(ui, "Ctrl+,");
            }
            if ui.button("Help\u{2026}").clicked() {
                actions.push(Action::Help);
            }
        });
        ui.separator();
    });
}

/// Inner margin of the bar, taken from the theme's widget gap so that it follows the platform.
fn padding() -> Margin {
    let gap = metrics(Platform::current()).item_spacing;
    Margin::symmetric(gap.x as i8, gap.y as i8)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use egui::{Context, Ui, Vec2};
    use ferrolink_core::model::Connection;
    use ferrolink_core::store::{Store, StorePaths};
    use ferrolink_secrets::{MemoryStore, SecretStore};

    use super::super::app::Launcher;
    use super::super::quick::LABEL;
    use super::super::test_support::{
        accessible_context, bounds, bounds_of, click, find, frame, settle, Shown,
    };
    use super::*;
    use crate::widgets::kbd_text;

    /// The window the user starts with, and the smallest one the launcher allows.
    const START: Vec2 = Vec2::new(820.0, 640.0);
    const MINIMUM: Vec2 = Vec2::new(600.0, 500.0);
    /// A window narrower than the hints need.
    const NARROW: Vec2 = Vec2::new(520.0, 500.0);

    /// A launcher over a temp store; `read_only` opens the store the way public mode does.
    fn launcher(dir: &std::path::Path, ctx: &Context, read_only: bool) -> Launcher {
        let paths = StorePaths::in_dir(dir);
        let store = if read_only {
            Store::open_read_only(paths)
        } else {
            Store::open(paths)
        }
        .expect("open temp store");
        let secrets: Arc<dyn SecretStore> = Arc::new(MemoryStore::default());
        Launcher::new(ctx, store, PathBuf::from("ferrolink"), secrets)
    }

    /// Two frames of the whole launcher content (bars and body) for `launcher`.
    fn settle_launcher(ctx: &Context, launcher: &mut Launcher, size: Vec2) -> Shown {
        let mut add = |ui: &mut Ui| {
            let mut actions = Vec::new();
            launcher.panels(ui, &mut actions);
        };
        settle(ctx, size, &mut add)
    }

    /// Two frames of the bar alone, with `credentials` as the flag; returns the actions a click
    /// on the button named `label` pushes.
    fn pressed(label: &str, credentials: bool) -> Vec<Action> {
        let ctx = accessible_context();
        let mut actions = Vec::new();
        let mut add = |ui: &mut Ui| show(ui, credentials, &mut actions);
        let shown = settle(&ctx, MINIMUM, &mut add);
        let node = find(&shown.nodes, label).unwrap_or_else(|| panic!("no button {label:?}"));
        frame(&ctx, MINIMUM, vec![click(node)], &mut add);
        drop(add);
        actions
    }

    #[test]
    fn bar_shows_the_labels_in_order_on_one_row() {
        let ctx = accessible_context();
        let mut add = |ui: &mut Ui| show(ui, true, &mut Vec::new());
        // At the start size the row does not wrap; narrower windows wrap it.
        let shown = settle(&ctx, START, &mut add);
        let new = bounds(&shown.nodes, "New Connection\u{2026}");
        let search = bounds(&shown.nodes, "Search Network\u{2026}");
        assert!(
            new.x1 <= search.x0,
            "Search Network is not after New Connection"
        );
        let cred = bounds(&shown.nodes, "Credentials\u{2026}");
        let settings = bounds(&shown.nodes, "Settings\u{2026}");
        assert!(new.x1 <= cred.x0, "New Connection is not first");
        assert!(cred.x1 <= settings.x0, "Credentials is not before Settings");
        assert!(
            (new.y0 - settings.y0).abs() < 2.0,
            "buttons are not on one row"
        );
    }

    #[test]
    fn each_button_pushes_its_action() {
        assert_eq!(pressed("New Connection\u{2026}", true), vec![Action::New]);
        assert_eq!(
            pressed("Credentials\u{2026}", true),
            vec![Action::Credentials]
        );
        assert_eq!(pressed("Settings\u{2026}", true), vec![Action::Settings]);
    }

    #[test]
    fn search_network_button_pushes_its_action() {
        assert_eq!(
            pressed("Search Network\u{2026}", true),
            vec![Action::SearchNetwork]
        );
    }

    #[test]
    fn credentials_is_not_offered_without_the_flag() {
        let ctx = accessible_context();
        let mut add = |ui: &mut Ui| show(ui, false, &mut Vec::new());
        let shown = settle(&ctx, MINIMUM, &mut add);
        assert!(find(&shown.nodes, "Credentials\u{2026}").is_none());
        assert!(find(&shown.nodes, "New Connection\u{2026}").is_some());
        assert!(find(&shown.nodes, "Settings\u{2026}").is_some());
    }

    #[test]
    fn credentials_hidden_in_read_only_mode() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = accessible_context();
        let mut public = launcher(dir.path(), &ctx, true);
        let shown = settle_launcher(&ctx, &mut public, MINIMUM);
        assert!(find(&shown.nodes, "Credentials\u{2026}").is_none());
        assert!(find(&shown.nodes, "Settings\u{2026}").is_some());

        let dir = tempfile::tempdir().expect("temp dir");
        let mut normal = launcher(dir.path(), &ctx, false);
        let shown = settle_launcher(&ctx, &mut normal, MINIMUM);
        assert!(find(&shown.nodes, "Credentials\u{2026}").is_some());
    }

    #[test]
    fn quick_connect_label_names_the_field_and_the_field_keeps_focus() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = accessible_context();
        let mut launcher = launcher(dir.path(), &ctx, false);
        let shown = settle_launcher(&ctx, &mut launcher, START);
        let label = find(&shown.nodes, LABEL).expect("no Quick connect: label");
        let focus = shown.focus.expect("no widget has focus");
        let field = shown
            .nodes
            .iter()
            .find(|(id, _)| *id == focus)
            .expect("the focused node is reported")
            .1
            .clone();
        assert!(
            field.labelled_by().contains(&label),
            "the field is not labelled by the Quick connect: label"
        );
        assert!(
            find(&shown.nodes, "New Connection\u{2026}") != Some(focus),
            "a bar button took the focus at start"
        );
    }

    #[test]
    fn layout_fits_the_minimum_window() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = accessible_context();
        let mut launcher = launcher(dir.path(), &ctx, false);
        let mut conn = Connection::new("fav.example");
        conn.favorite = true;
        launcher.store.upsert_connection(conn).expect("save");
        let shown = settle_launcher(&ctx, &mut launcher, MINIMUM);

        let buttons = [
            "New Connection\u{2026}",
            "Search Network\u{2026}",
            "Credentials\u{2026}",
            "Backup\u{2026}",
            "Settings\u{2026}",
            "Help\u{2026}",
        ];
        let rects: Vec<_> = buttons.iter().map(|b| bounds(&shown.nodes, b)).collect();
        // Narrow windows wrap the row; buttons on one row must not overlap.
        for pair in rects.windows(2) {
            let same_row = (pair[0].y0 - pair[1].y0).abs() < 2.0;
            if same_row {
                assert!(pair[0].x1 <= pair[1].x0, "buttons overlap: {pair:?}");
            }
        }
        for rect in &rects {
            assert!(
                rect.x0 >= 0.0 && rect.x1 <= f64::from(MINIMUM.x),
                "cut off: {rect:?}"
            );
        }

        let label = bounds(&shown.nodes, LABEL);
        let field = shown
            .focus
            .and_then(|id| bounds_of(&shown.nodes, id))
            .expect("the field has bounds");
        assert!(
            field.x1 <= f64::from(MINIMUM.x),
            "field runs past the edge: {field:?}"
        );
        assert!(label.x1 <= field.x0, "field starts under the label");
        let centre = |r: egui::accesskit::Rect| (r.y0 + r.y1) / 2.0;
        assert!(
            (centre(label) - centre(field)).abs() < 2.0,
            "label and field are not on one line"
        );
    }

    #[test]
    fn start_window_shows_the_hints() {
        let ctx = accessible_context();
        let mut add = |ui: &mut Ui| show(ui, true, &mut Vec::new());
        let shown = settle(&ctx, START, &mut add);
        assert!(find(&shown.nodes, &kbd_text("Ctrl+N")).is_some());
        assert!(bounds(&shown.nodes, "Help\u{2026}").x1 <= f64::from(START.x));
    }

    #[test]
    fn narrow_window_drops_the_hints_and_keeps_the_buttons() {
        let ctx = accessible_context();
        let mut add = |ui: &mut Ui| show(ui, true, &mut Vec::new());
        let shown = settle(&ctx, NARROW, &mut add);
        assert!(find(&shown.nodes, &kbd_text("Ctrl+N")).is_none());
        assert!(find(&shown.nodes, &kbd_text("Ctrl+,")).is_none());
        let settings = bounds(&shown.nodes, "Settings\u{2026}");
        assert!(
            settings.x1 <= f64::from(NARROW.x),
            "Settings runs past the edge"
        );
    }
}
