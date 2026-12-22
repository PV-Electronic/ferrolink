//! Keyboard shortcuts of the launcher. Ctrl means Cmd on macOS (`Modifiers::COMMAND`).

use egui::{Context, Key, KeyboardShortcut, Modifiers};

use super::actions::Action;
use super::app::Launcher;
use crate::theme::Platform;

const FOCUS_QUICK: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::K);
const NEW: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::N);
const EDIT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::E);
const FAVORITE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::D);
const SETTINGS: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::Comma);

/// Whether `key` deletes the selected connection on `platform`. Delete does everywhere. The
/// key labelled "delete" on a Mac sends Backspace, so Backspace counts there too.
pub fn deletes_selection(key: Key, platform: Platform) -> bool {
    match key {
        Key::Delete => true,
        Key::Backspace => platform == Platform::MacOs,
        _ => false,
    }
}

/// Whether a key that deletes the selection was pressed this frame.
fn delete_pressed(ctx: &Context, platform: Platform) -> bool {
    ctx.input(|i| {
        [Key::Delete, Key::Backspace]
            .into_iter()
            .any(|key| deletes_selection(key, platform) && i.key_pressed(key))
    })
}

impl Launcher {
    /// Reads the shortcuts of this frame and returns the actions they start. Nothing acts while
    /// the form or the defaults page is open.
    pub(super) fn shortcuts(&mut self, ctx: &Context) -> Vec<Action> {
        let mut actions = Vec::new();
        if self.form.is_some() || self.defaults.is_some() || self.about.is_some() {
            return actions;
        }
        if ctx.input_mut(|i| i.consume_shortcut(&FOCUS_QUICK)) {
            self.quick.focus = true;
        }
        if ctx.input_mut(|i| i.consume_shortcut(&NEW)) {
            actions.push(Action::New);
        }
        if ctx.input_mut(|i| i.consume_shortcut(&SETTINGS)) {
            actions.push(Action::Settings);
        }
        if let Some(id) = self.selected {
            if ctx.input_mut(|i| i.consume_shortcut(&EDIT)) {
                actions.push(Action::Edit(id));
            }
            if ctx.input_mut(|i| i.consume_shortcut(&FAVORITE)) {
                actions.push(Action::ToggleFavorite(id));
            }
            // Delete only when no text field has the keyboard.
            if !ctx.egui_wants_keyboard_input() && delete_pressed(ctx, Platform::current()) {
                actions.push(Action::Delete(id));
            }
        }
        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, RawInput};
    use ferrolink_core::model::{Connection, ConnectionId};
    use ferrolink_core::store::{Store, StorePaths};
    use ferrolink_secrets::{MemoryStore, SecretStore};
    use std::path::PathBuf;
    use std::sync::Arc;

    /// One key press with `modifiers`, as the window would deliver it.
    fn press(key: Key, modifiers: Modifiers) -> RawInput {
        RawInput {
            events: vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            ..Default::default()
        }
    }

    /// Runs one egui frame with `input` and returns the actions the shortcuts start.
    fn frame(ctx: &Context, launcher: &mut Launcher, input: RawInput) -> Vec<Action> {
        let mut actions = Vec::new();
        let mut output = ctx.run_ui(input, |ui| actions = launcher.shortcuts(ui.ctx()));
        output.textures_delta.clear();
        actions
    }

    fn launcher(dir: &std::path::Path, ctx: &Context) -> (Launcher, ConnectionId) {
        let mut store = Store::open(StorePaths::in_dir(dir)).expect("open temp store");
        let conn = Connection::new("srv01.example");
        let id = conn.id;
        store.upsert_connection(conn).expect("save temp connection");
        let secrets: Arc<dyn SecretStore> = Arc::new(MemoryStore::default());
        (
            Launcher::new(ctx, store, PathBuf::from("ferrolink"), secrets),
            id,
        )
    }

    #[test]
    fn ctrl_n_starts_a_new_connection() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let (mut launcher, _) = launcher(dir.path(), &ctx);
        let actions = frame(&ctx, &mut launcher, press(Key::N, Modifiers::COMMAND));
        assert_eq!(actions, vec![Action::New]);
    }

    #[test]
    fn backspace_deletes_on_macos_only() {
        assert!(deletes_selection(Key::Backspace, Platform::MacOs));
        assert!(!deletes_selection(Key::Backspace, Platform::Windows));
        assert!(!deletes_selection(Key::Backspace, Platform::Linux));
        for platform in [Platform::MacOs, Platform::Windows, Platform::Linux] {
            assert!(deletes_selection(Key::Delete, platform));
        }
        assert!(!deletes_selection(Key::Enter, Platform::MacOs));
    }

    #[test]
    fn delete_key_acts_on_the_selected_connection_only() {
        let dir = tempfile::tempdir().expect("temp dir");
        let ctx = Context::default();
        let (mut launcher, id) = launcher(dir.path(), &ctx);
        let none = frame(&ctx, &mut launcher, press(Key::Delete, Modifiers::NONE));
        assert!(none.is_empty());
        launcher.selected = Some(id);
        let some = frame(&ctx, &mut launcher, press(Key::Delete, Modifiers::NONE));
        assert_eq!(some, vec![Action::Delete(id)]);
    }
}
