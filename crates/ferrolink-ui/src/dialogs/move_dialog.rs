//! Move dialog: chooses the folder of one connection.
//!
//! A scrolling list of the folders by full path, "No folder" first, the current one selected.
//! Arrow keys move the selection, Enter moves, Esc cancels.

use egui::{Button, Context, Id, Key, Modifiers, ScrollArea, Ui};
use ferrolink_core::model::{ConnectionId, FolderId};
use ferrolink_core::store::Store;

use super::connection_form::enter_pressed;
use super::folder_form::parent_choices;
use crate::widgets::{
    dialog, dialog_buttons, dialog_title, muted_label, ConfirmStyle, DialogChoice,
};

/// Width of the dialog in points.
const DIALOG_WIDTH: f32 = 360.0;

/// Height of the folder list in points; longer lists scroll.
const LIST_HEIGHT: f32 = 240.0;

/// What the user chose in the move dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveOutcome {
    /// Move the connection to this folder (the top level for `None`).
    Move {
        connection: ConnectionId,
        folder: Option<FolderId>,
    },
    /// Close without moving.
    Cancel,
}

/// The move dialog. Create it with `new`, then call `show` every frame until it returns an
/// outcome.
pub struct MoveDialog {
    /// Whether the dialog is showing.
    pub open: bool,
    connection: ConnectionId,
    name: String,
    choices: Vec<(Option<FolderId>, String)>,
    /// Index of the selected folder in `choices`.
    highlight: usize,
}

impl MoveDialog {
    /// A dialog that moves connection `connection`; `None` when it is not in the store.
    pub fn new(store: &Store, connection: ConnectionId) -> Option<Self> {
        let conn = store.get(connection)?;
        let choices = parent_choices(store, &Default::default());
        let highlight = choices
            .iter()
            .position(|(id, _)| *id == conn.folder)
            .unwrap_or(0);
        Some(Self {
            open: true,
            connection,
            name: conn.name.clone(),
            choices,
            highlight,
        })
    }

    /// Draws the dialog and returns the outcome once the user has chosen one. A connection
    /// that is gone from the store closes the dialog.
    pub fn show(&mut self, ctx: &Context, store: &Store) -> Option<MoveOutcome> {
        if !self.open {
            return None;
        }
        if store.get(self.connection).is_none() {
            self.open = false;
            return Some(MoveOutcome::Cancel);
        }
        let modal = dialog(ctx, Id::unique("move-dialog")).show(ctx, |ui| self.body(ui));
        let closing = modal.should_close();
        let outcome = modal
            .inner
            .or_else(|| closing.then_some(MoveOutcome::Cancel));
        if outcome.is_some() {
            self.open = false;
        }
        outcome
    }

    /// The outcome of a move to the selected folder.
    fn moved(&self) -> MoveOutcome {
        MoveOutcome::Move {
            connection: self.connection,
            folder: self.choices.get(self.highlight).and_then(|(id, _)| *id),
        }
    }

    /// Up and down move the selection by one folder.
    fn read_arrows(&mut self, ui: &Ui) -> bool {
        let (up, down) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
            )
        });
        if down && self.highlight + 1 < self.choices.len() {
            self.highlight += 1;
        }
        if up {
            self.highlight = self.highlight.saturating_sub(1);
        }
        up || down
    }

    fn body(&mut self, ui: &mut Ui) -> Option<MoveOutcome> {
        let enter = enter_pressed(ui);
        let moved_by_keys = self.read_arrows(ui);
        ui.set_width(DIALOG_WIDTH);
        dialog_title(ui, "Move to Folder");
        muted_label(
            ui,
            &format!("Choose the folder of \u{201c}{}\u{201d}.", self.name),
        );
        ScrollArea::vertical()
            .max_height(LIST_HEIGHT)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (index, (_, path)) in self.choices.iter().enumerate() {
                    let selected = index == self.highlight;
                    // A long path is cut off at the dialog width; the full path is the tooltip.
                    let response = ui
                        .add(Button::selectable(selected, path.as_str()).truncate())
                        .on_hover_text(path.as_str());
                    if selected && moved_by_keys {
                        response.scroll_to_me(None);
                    }
                    if response.clicked() {
                        self.highlight = index;
                        // The list keeps the keyboard, so that Enter still moves.
                        ui.ctx().memory_mut(|m| m.surrender_focus(response.id));
                    }
                }
            });
        match dialog_buttons(ui, "Cancel", "Move", ConfirmStyle::Primary) {
            Some(DialogChoice::Confirm) => Some(self.moved()),
            Some(DialogChoice::Cancel) => Some(MoveOutcome::Cancel),
            None if enter => Some(self.moved()),
            None => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrolink_core::model::Connection;
    use ferrolink_core::store::{StorePaths, Theme};

    /// A store with one folder "Ops" and one connection at the top level.
    fn store_with_connection(dir: &std::path::Path) -> (Store, ConnectionId, FolderId) {
        let mut store = Store::open(StorePaths::in_dir(dir)).expect("open temp store");
        let folder = FolderId::from_u128(5);
        store
            .import_batch(
                vec![ferrolink_core::model::Folder {
                    id: folder,
                    name: "Ops".to_owned(),
                    parent: None,
                    settings: Default::default(),
                    profile: None,
                }],
                Vec::new(),
                Vec::new(),
            )
            .expect("save temp folder");
        let mut conn = Connection::new("srv.example");
        conn.name = "srv".to_owned();
        let id = conn.id;
        store.upsert_connection(conn).expect("save temp connection");
        (store, id, folder)
    }

    /// One egui frame with `keys` pressed.
    fn step(
        ctx: &egui::Context,
        dialog: &mut MoveDialog,
        store: &Store,
        keys: &[Key],
    ) -> Option<MoveOutcome> {
        let events = keys
            .iter()
            .map(|&key| egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            })
            .collect();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 900.0),
            )),
            events,
            ..Default::default()
        };
        let mut outcome = None;
        let mut output = ctx.run_ui(input, |ui| outcome = dialog.show(ui.ctx(), store));
        output.textures_delta.clear();
        outcome
    }

    #[test]
    fn move_dialog_moves_and_cancels() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (store, conn, folder) = store_with_connection(dir.path());
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, Theme::Light);

        // The current folder is "No folder": Down selects "Ops", Enter moves there.
        let mut dialog = MoveDialog::new(&store, conn).expect("connection in the store");
        assert_eq!(dialog.choices[dialog.highlight].0, None);
        step(&ctx, &mut dialog, &store, &[]);
        step(&ctx, &mut dialog, &store, &[Key::ArrowDown]);
        let outcome = step(&ctx, &mut dialog, &store, &[Key::Enter]);
        assert_eq!(
            outcome,
            Some(MoveOutcome::Move {
                connection: conn,
                folder: Some(folder),
            })
        );
        assert!(!dialog.open);

        // Esc cancels and moves nothing.
        let mut dialog = MoveDialog::new(&store, conn).expect("connection in the store");
        step(&ctx, &mut dialog, &store, &[]);
        step(&ctx, &mut dialog, &store, &[Key::ArrowDown]);
        let outcome = step(&ctx, &mut dialog, &store, &[Key::Escape]);
        assert_eq!(outcome, Some(MoveOutcome::Cancel));
    }

    #[test]
    fn move_dialog_cuts_a_long_path_inside_the_dialog() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = Store::open(StorePaths::in_dir(dir.path())).expect("open temp store");
        let long = "a folder with a very long name that goes on and on ".repeat(3);
        let long = long.trim_end().to_owned();
        store
            .import_batch(
                vec![ferrolink_core::model::Folder {
                    id: FolderId::from_u128(9),
                    name: long.clone(),
                    parent: None,
                    settings: Default::default(),
                    profile: None,
                }],
                Vec::new(),
                Vec::new(),
            )
            .expect("save temp folder");
        let mut conn = ferrolink_core::model::Connection::new("srv.example");
        conn.name = "srv".to_owned();
        let id = conn.id;
        store.upsert_connection(conn).expect("save temp connection");

        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        let mut dialog = MoveDialog::new(&store, id).expect("connection in the store");
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 900.0),
            )),
            ..Default::default()
        };
        // The dialog is laid out over two frames; the second one is read.
        let mut first = ctx.run_ui(input.clone(), |ui| {
            dialog.show(ui.ctx(), &store);
        });
        first.textures_delta.clear();
        let mut output = ctx.run_ui(input, |ui| {
            dialog.show(ui.ctx(), &store);
        });
        output.textures_delta.clear();
        let nodes: Vec<_> = output
            .platform_output
            .accesskit_update
            .map(|u| u.nodes.into_iter().map(|(_, n)| n).collect())
            .unwrap_or_default();
        let bounds = nodes
            .iter()
            .find(|n| n.label() == Some(long.as_str()))
            .and_then(|n| n.bounds())
            .expect("the long folder is listed");
        assert!(
            bounds.width() <= f64::from(DIALOG_WIDTH) + 0.5,
            "the path is wider than the dialog: {bounds:?}"
        );
    }

    #[test]
    fn move_dialog_starts_on_the_current_folder() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (mut store, conn, folder) = store_with_connection(dir.path());
        let mut saved = store.get(conn).cloned().expect("saved connection");
        saved.folder = Some(folder);
        store.upsert_connection(saved).expect("move the connection");
        let dialog = MoveDialog::new(&store, conn).expect("connection in the store");
        assert_eq!(dialog.choices[dialog.highlight].0, Some(folder));
        assert!(MoveDialog::new(&store, ConnectionId::from_u128(77)).is_none());
    }
}
