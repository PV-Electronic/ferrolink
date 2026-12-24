//! Folder form: the dialog that creates or edits one folder.
//!
//! It holds the name, the parent folder and, under a collapsed header, the settings that every
//! connection in the folder inherits. The legacy security switch is never offered here. The
//! pure helpers (the parent choices, the folders a folder cannot move into) are tested below.

use std::collections::HashSet;

use egui::{
    CollapsingHeader, ComboBox, Context, Grid, Id, Key, Modifiers, ScrollArea, TextEdit, Ui,
};
use ferrolink_core::model::{Connection, Folder, FolderId, ResolvedSettings};
use ferrolink_core::store::Store;
use uuid::Uuid;

use super::connection_form::{
    advanced_rows, close_step, dialog_buttons, dialog_scroll_height, main_rows, resolve_settings,
    store_overrides, CloseStep, DialogAction, Inherit,
};
use super::sign_in::{credential_name, folder_hint};
use crate::theme::{metrics, Platform};
use crate::widgets::{dialog, dialog_title, inline_bar, muted_label, BarKind};

/// Width of the dialog in points.
const DIALOG_WIDTH: f32 = 520.0;

/// Width of the name and parent fields in points.
const FIELD_WIDTH: f32 = 260.0;

/// The name field, so that Enter can tell when it is the field that has the keyboard.
const NAME_FIELD: &str = "folder-name";

/// Menu text and dialog title for a new folder and an edited one are set by the mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderMode {
    /// A new folder.
    New,
    /// The folder with this id.
    Edit(FolderId),
}

/// What the user chose in the folder form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderOutcome {
    /// The folder was saved; the dialog closes.
    Saved(FolderId),
    /// Closed without saving.
    Cancel,
}

/// The folder dialog. Create it with `new` or `edit`, then call `show` every frame until it
/// returns an outcome.
pub struct FolderForm {
    /// Whether the dialog is showing.
    pub open: bool,
    draft: Folder,
    mode: FolderMode,
    errors: Vec<String>,
    /// Whether the name field still has to take focus (it does on the first frame).
    focus_name: bool,
    /// The draft after the first frame's normalisation; changes are measured against it.
    snapshot: Option<Folder>,
    /// Whether the "Discard your changes?" question is showing.
    asking: bool,
}

impl FolderForm {
    /// A form for a new folder under `parent` (the top level for `None`).
    pub fn new(parent: Option<FolderId>) -> Self {
        let draft = Folder {
            id: Uuid::new_v4(),
            name: String::new(),
            parent,
            settings: Default::default(),
            profile: None,
        };
        Self::with(draft, FolderMode::New)
    }

    /// A form that edits `folder`.
    pub fn edit(folder: &Folder) -> Self {
        Self::with(folder.clone(), FolderMode::Edit(folder.id))
    }

    fn with(draft: Folder, mode: FolderMode) -> Self {
        Self {
            open: true,
            draft,
            mode,
            errors: Vec::new(),
            focus_name: true,
            snapshot: None,
            asking: false,
        }
    }

    /// Draws the dialog and returns the outcome once the user has chosen one. A folder that
    /// is gone from the store closes the dialog without saving anything.
    pub fn show(&mut self, ctx: &Context, store: &mut Store) -> Option<FolderOutcome> {
        if !self.open {
            return None;
        }
        if let FolderMode::Edit(id) = self.mode {
            if store.folder(id).is_none() {
                self.open = false;
                return Some(FolderOutcome::Cancel);
            }
        }
        let modal = dialog(ctx, Id::unique("folder-form")).show(ctx, |ui| self.body(ui, store));
        // A drop-down open at the start of the frame takes Esc and the outside click.
        let requested = modal.should_close() && !modal.any_popup_open;
        let outcome = modal.inner.or_else(|| self.close_request(requested));
        if outcome.is_some() {
            self.open = false;
        }
        outcome
    }

    /// Acts on an Esc or an outside click: closes when nothing changed, otherwise asks first.
    fn close_request(&mut self, requested: bool) -> Option<FolderOutcome> {
        if !requested {
            return None;
        }
        match close_step(self.changed(), self.asking) {
            CloseStep::Close => Some(FolderOutcome::Cancel),
            CloseStep::Ask => {
                self.asking = true;
                None
            }
            CloseStep::KeepEditing => {
                self.asking = false;
                None
            }
        }
    }

    /// Whether the draft differs from the snapshot taken after the first frame.
    fn changed(&self) -> bool {
        self.snapshot
            .as_ref()
            .is_some_and(|snap| *snap != self.draft)
    }

    fn title(&self) -> &'static str {
        match self.mode {
            FolderMode::New => "New folder",
            FolderMode::Edit(_) => "Edit folder",
        }
    }

    /// The folders the parent drop-down may not offer: this folder and everything below it.
    fn excluded(&self, store: &Store) -> HashSet<FolderId> {
        match self.mode {
            FolderMode::New => HashSet::new(),
            FolderMode::Edit(id) => excluded_for(store, id),
        }
    }

    /// The values the parent folder chain gives, for the draft's parent (the defaults when it
    /// has none). Values equal to these are stored as "not set".
    fn inherited(&self, store: &Store) -> ResolvedSettings {
        let mut probe = Connection::new("");
        probe.folder = self.draft.parent;
        store.resolve(&probe)
    }

    /// Whether Enter saves the form this frame: when nothing has the keyboard or the name field
    /// has. While the question shows, Enter is its default answer and does not save.
    fn take_enter(&mut self, ui: &Ui) -> bool {
        let focused = ui.ctx().memory(|m| m.focused());
        let typing = focused.is_none_or(|id| id == Id::unique(NAME_FIELD));
        let pressed = typing
            && ui
                .ctx()
                .input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
        if !self.asking {
            return pressed;
        }
        if pressed {
            self.asking = false;
        }
        false
    }

    /// The question about unsaved changes, drawn above the buttons while it shows.
    fn discard_question(&mut self, ui: &mut Ui) -> Option<FolderOutcome> {
        if !self.asking {
            return None;
        }
        match inline_bar(
            ui,
            BarKind::Warning,
            "Discard your changes?",
            &["Keep editing", "Discard changes"],
        ) {
            Some(0) => {
                self.asking = false;
                None
            }
            Some(_) => Some(FolderOutcome::Cancel),
            None => None,
        }
    }

    fn body(&mut self, ui: &mut Ui, store: &mut Store) -> Option<FolderOutcome> {
        let enter = self.take_enter(ui);
        ui.set_width(DIALOG_WIDTH.min(ui.ctx().content_rect().width() - 80.0));
        let excluded = self.excluded(store);
        let choices = parent_choices(store, &excluded);
        dialog_title(ui, self.title());
        if !self.errors.is_empty() {
            inline_bar(ui, BarKind::Error, &self.errors.join("; "), &[]);
        }
        let inherited = self.inherited(store);
        let source = if self.draft.parent.is_some() {
            "the parent folder"
        } else {
            "Default"
        };
        let mut eff = resolve_settings(&self.draft.settings, &inherited);
        let inherit = Inherit {
            source: Some(source),
            from: &inherited,
        };
        let spacing = metrics(Platform::current()).item_spacing;
        // The fields scroll when the window is short; the title, the errors and the buttons stay.
        ScrollArea::vertical()
            .max_height(dialog_scroll_height(ui.ctx()))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                self.identity(ui, &choices, store);
                CollapsingHeader::new("Settings for everything in this folder")
                    .default_open(false)
                    .show(ui, |ui| {
                        Grid::new("folder-fields")
                            .num_columns(3)
                            .spacing(spacing)
                            .show(ui, |ui| main_rows(ui, &mut eff, inherit));
                        CollapsingHeader::new("Advanced").show(ui, |ui| {
                            Grid::new("folder-advanced")
                                .num_columns(3)
                                .spacing(spacing)
                                .show(ui, |ui| advanced_rows(ui, &mut eff, inherit, true));
                        });
                    });
            });
        store_overrides(&eff, &inherited, &mut self.draft.settings);
        // The legacy switch is per connection only: a folder must never turn it on.
        self.draft.settings.legacy_security = None;
        self.draft.settings.older_tls = None;
        // The first frame has normalised the draft: that is not a change.
        self.snapshot.get_or_insert_with(|| self.draft.clone());
        if let Some(outcome) = self.discard_question(ui) {
            return Some(outcome);
        }
        let action = if enter {
            Some(DialogAction::Save)
        } else {
            dialog_buttons(
                ui,
                &[DialogAction::Cancel, DialogAction::Save],
                DialogAction::Save,
            )
        };
        action.and_then(|action| self.submit(action, store))
    }

    /// The name, the parent folder and the default credential.
    fn identity(&mut self, ui: &mut Ui, choices: &[(Option<FolderId>, String)], store: &Store) {
        let spacing = metrics(Platform::current()).item_spacing;
        Grid::new("folder-identity")
            .num_columns(2)
            .spacing(spacing)
            .show(ui, |ui| {
                ui.label("Name");
                let name = ui.add(
                    TextEdit::singleline(&mut self.draft.name)
                        .id(Id::unique(NAME_FIELD))
                        .desired_width(FIELD_WIDTH),
                );
                if self.focus_name {
                    name.request_focus();
                    self.focus_name = false;
                }
                ui.end_row();
                ui.label("Parent folder");
                let selected = choices
                    .iter()
                    .find(|(id, _)| *id == self.draft.parent)
                    .map_or("Unknown folder".to_owned(), |(_, path)| path.clone());
                ComboBox::from_id_salt("folder-parent")
                    .selected_text(selected)
                    .width(FIELD_WIDTH)
                    .show_ui(ui, |ui| {
                        for (id, path) in choices {
                            ui.selectable_value(&mut self.draft.parent, *id, path.as_str());
                        }
                    });
                ui.end_row();
                self.credential_row(ui, store);
            });
    }

    /// The Default credential drop-down: Inherit, or one credential. With Inherit, a muted note
    /// names what the parent folders give.
    fn credential_row(&mut self, ui: &mut Ui, store: &Store) {
        ui.label("Default credential");
        let mut choice = self.draft.profile;
        let selected = choice.map_or_else(|| "Inherit".to_owned(), |id| credential_name(store, id));
        ComboBox::from_id_salt("folder-credential")
            .selected_text(selected)
            .width(FIELD_WIDTH)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut choice, None, "Inherit");
                for profile in store.profiles() {
                    ui.selectable_value(&mut choice, Some(profile.id), profile.name.as_str());
                }
            });
        self.draft.profile = choice;
        ui.end_row();
        if choice.is_none() {
            if let Some(hint) = folder_hint(store, self.draft.parent) {
                ui.label("");
                muted_label(ui, &hint);
                ui.end_row();
            }
        }
    }

    /// Saves the folder. A store error keeps the dialog open and is shown in it.
    fn submit(&mut self, action: DialogAction, store: &mut Store) -> Option<FolderOutcome> {
        if action != DialogAction::Save {
            return Some(FolderOutcome::Cancel);
        }
        match store.upsert_folder(self.draft.clone()) {
            Ok(()) => Some(FolderOutcome::Saved(self.draft.id)),
            Err(err) => {
                self.errors = vec![err.to_string()];
                None
            }
        }
    }
}

/// The folder and every folder below it, found by following the sub-folders.
pub fn excluded_for(store: &Store, id: FolderId) -> HashSet<FolderId> {
    let mut seen = HashSet::from([id]);
    let mut stack = vec![id];
    while let Some(current) = stack.pop() {
        for child in store.child_folders(Some(current)) {
            if seen.insert(child.id) {
                stack.push(child.id);
            }
        }
    }
    seen
}

/// The parent choices: "No folder" first, then every folder not in `excluded` by its full path,
/// sorted ignoring case.
pub fn parent_choices(
    store: &Store,
    excluded: &HashSet<FolderId>,
) -> Vec<(Option<FolderId>, String)> {
    let mut paths: Vec<(String, FolderId)> = store
        .folders()
        .iter()
        .filter(|f| !excluded.contains(&f.id))
        .map(|f| (store.folder_path(f.id), f.id))
        .collect();
    paths.sort_by_cached_key(|(path, id)| (path.to_lowercase(), *id));
    let mut choices = vec![(None, "No folder".to_owned())];
    choices.extend(paths.into_iter().map(|(path, id)| (Some(id), path)));
    choices
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrolink_core::store::StorePaths;

    fn folder(id: u128, name: &str, parent: Option<u128>) -> Folder {
        Folder {
            id: FolderId::from_u128(id),
            name: name.to_owned(),
            parent: parent.map(FolderId::from_u128),
            settings: Default::default(),
            profile: None,
        }
    }

    /// A store with the folders, saved as they are (they must be valid).
    fn store_with(dir: &std::path::Path, folders: Vec<Folder>) -> Store {
        let mut store = Store::open(StorePaths::in_dir(dir)).expect("open temp store");
        store
            .import_batch(folders, Vec::new(), Vec::new())
            .expect("save temp folders");
        store
    }

    fn paths(choices: &[(Option<FolderId>, String)]) -> Vec<String> {
        choices.iter().map(|(_, path)| path.clone()).collect()
    }

    #[test]
    fn folder_form_excludes_own_subtree() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = store_with(
            dir.path(),
            vec![
                folder(1, "alpha", None),
                folder(2, "Beta", Some(1)),
                folder(3, "gamma", Some(2)),
                folder(4, "delta", None),
            ],
        );
        let excluded = excluded_for(&store, FolderId::from_u128(1));
        assert_eq!(excluded.len(), 3, "the folder and its two sub-folders");
        let choices = parent_choices(&store, &excluded);
        assert_eq!(paths(&choices), ["No folder", "delta"]);
        // Without exclusions every folder is offered by its full path, ignoring case.
        let all = parent_choices(&store, &HashSet::new());
        assert_eq!(
            paths(&all),
            [
                "No folder",
                "alpha",
                "alpha/Beta",
                "alpha/Beta/gamma",
                "delta"
            ]
        );
    }

    /// One egui frame with `keys` pressed.
    fn step(
        ctx: &egui::Context,
        form: &mut FolderForm,
        store: &mut Store,
        keys: &[Key],
    ) -> Option<FolderOutcome> {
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
        let mut output = ctx.run_ui(input, |ui| outcome = form.show(ui.ctx(), store));
        output.textures_delta.clear();
        outcome
    }

    fn test_context() -> egui::Context {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        ctx
    }

    #[test]
    fn folder_form_shows_store_error() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = store_with(dir.path(), Vec::new());
        let ctx = test_context();
        let mut form = FolderForm::new(None);
        // The first frame draws the form and gives the name field the focus.
        step(&ctx, &mut form, &mut store, &[]);
        form.draft.name = "bad/name".to_owned();
        let outcome = step(&ctx, &mut form, &mut store, &[Key::Enter]);
        assert_eq!(outcome, None, "the dialog closed on a store error");
        assert!(form.open, "the dialog closed on a store error");
        assert_eq!(
            form.errors,
            ["the folder name must not contain '/'".to_owned()]
        );
        assert!(store.folders().is_empty(), "a folder was saved");
    }

    #[test]
    fn folder_form_stores_and_clears_the_default_credential() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = store_with(dir.path(), Vec::new());
        let credential = ferrolink_core::model::Profile {
            id: uuid::Uuid::from_u128(40),
            name: "Admins".to_owned(),
            settings: Default::default(),
            notes: String::new(),
        };
        store.upsert_profile(credential).expect("save credential");
        let mut form = FolderForm::new(None);
        form.draft.name = "Datacenter".to_owned();
        form.draft.profile = Some(FolderId::from_u128(40));
        let folder_id = form.draft.id;
        assert_eq!(
            form.submit(DialogAction::Save, &mut store),
            Some(FolderOutcome::Saved(folder_id))
        );
        assert_eq!(
            store.folder(folder_id).and_then(|f| f.profile),
            Some(FolderId::from_u128(40))
        );
        let mut edit = FolderForm::edit(&store.folder(folder_id).expect("saved").clone());
        edit.draft.profile = None;
        assert_eq!(
            edit.submit(DialogAction::Save, &mut store),
            Some(FolderOutcome::Saved(folder_id))
        );
        assert_eq!(store.folder(folder_id).and_then(|f| f.profile), None);
    }

    #[test]
    fn folder_form_never_sets_legacy_security() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut stored = folder(1, "old", None);
        stored.settings.legacy_security = Some(true);
        let mut store = store_with(dir.path(), vec![stored]);
        let ctx = test_context();
        let mut form = FolderForm::edit(&store.folders()[0].clone());
        step(&ctx, &mut form, &mut store, &[]);
        let outcome = step(&ctx, &mut form, &mut store, &[Key::Enter]);
        assert_eq!(outcome, Some(FolderOutcome::Saved(FolderId::from_u128(1))));
        assert_eq!(store.folders()[0].settings.legacy_security, None);
    }

    /// One frame of the form in a window of `size`, with `events` given; returns the frame's
    /// accessibility nodes (the form must have accesskit enabled on the context).
    fn frame_nodes(
        ctx: &egui::Context,
        form: &mut FolderForm,
        store: &mut Store,
        size: egui::Vec2,
        events: Vec<egui::Event>,
    ) -> Vec<(egui::accesskit::NodeId, egui::accesskit::Node)> {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            form.show(ui.ctx(), store);
        });
        output.textures_delta.clear();
        output
            .platform_output
            .accesskit_update
            .map(|u| u.nodes)
            .unwrap_or_default()
    }

    /// The accessibility event that clicks the node with `label`, if the node is in `nodes`.
    fn click_event(
        nodes: &[(egui::accesskit::NodeId, egui::accesskit::Node)],
        label: &str,
    ) -> Option<egui::Event> {
        let (node, _) = nodes.iter().find(|(_, n)| n.label() == Some(label))?;
        Some(egui::Event::AccessKitActionRequest(
            egui::accesskit::ActionRequest {
                action: egui::accesskit::Action::Click,
                target_node: *node,
                target_tree: egui::accesskit::TreeId::ROOT,
                data: None,
            },
        ))
    }

    #[test]
    fn folder_form_fits_a_560_by_480_window_with_both_headers_open() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = store_with(dir.path(), vec![folder(1, "alpha", None)]);
        let mut form = FolderForm::new(None);
        let ctx = test_context();
        ctx.enable_accesskit();
        let size = egui::vec2(560.0, 480.0);
        // The dialog lays out over a few frames before its widgets exist.
        let mut nodes = Vec::new();
        for _ in 0..3 {
            nodes = frame_nodes(&ctx, &mut form, &mut store, size, Vec::new());
        }
        let closed = nodes.len();
        // Open the settings header, then Advanced inside it, as a screen reader would.
        for label in ["Settings for everything in this folder", "Advanced"] {
            let event = click_event(&nodes, label).expect("the header is in the form");
            nodes = frame_nodes(&ctx, &mut form, &mut store, size, vec![event]);
            // The header opens over a few frames.
            for _ in 0..30 {
                nodes = frame_nodes(&ctx, &mut form, &mut store, size, Vec::new());
            }
        }
        assert!(
            nodes.len() > closed + 10,
            "the headers did not open: {} nodes, {closed} before",
            nodes.len()
        );
        // The buttons sit below the scrolling fields and must be inside the window.
        for button in ["Save", "Cancel"] {
            let (_, node) = nodes
                .iter()
                .find(|(_, n)| n.label() == Some(button))
                .expect("the button is in the form");
            let rect = node.bounds().expect("the button has bounds");
            assert!(
                rect.x1 <= 560.5 && rect.y1 <= 480.5,
                "the {button} button is outside the window: {rect:?}"
            );
        }
    }
}
