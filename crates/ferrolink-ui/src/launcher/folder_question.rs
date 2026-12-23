//! The question that asks how to delete a folder with contents.
//!
//! Cancel is the default answer (Enter and Esc). "Keep contents" moves the contents one level
//! up; "Delete everything" removes them with the folder. Both can be undone.

use egui::{Align, Context, Id, Layout, RichText, Ui};
use ferrolink_core::model::{Folder, FolderId};

use crate::dialogs::connection_form::enter_pressed;
use crate::widgets::{destructive_button, dialog, dialog_title, muted_label};

/// Width of the question in points.
const QUESTION_WIDTH: f32 = 400.0;

/// The answer the user gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuestionChoice {
    /// Keep the folder and its contents.
    Cancel,
    /// Delete the folder; its contents move up one level.
    KeepContents,
    /// Delete the folder and everything in it.
    DeleteEverything,
}

/// The question about a folder with contents. Create it with `new`, then call `show` each frame.
pub struct FolderQuestion {
    /// Whether the question is showing.
    pub open: bool,
    /// The folder the question is about.
    pub folder: FolderId,
    name: String,
    connections: usize,
    subfolders: usize,
}

impl FolderQuestion {
    /// A question about `folder`, which holds `connections` connections and `subfolders` folders.
    pub fn new(folder: &Folder, connections: usize, subfolders: usize) -> Self {
        Self {
            open: true,
            folder: folder.id,
            name: folder.name.clone(),
            connections,
            subfolders,
        }
    }

    /// The counts the question shows: taken from the store on every frame, so that "Delete
    /// everything" never removes more than the text says.
    pub fn set_counts(&mut self, connections: usize, subfolders: usize) {
        self.connections = connections;
        self.subfolders = subfolders;
    }

    /// The connections and sub-folders the question currently shows (for the tests).
    #[cfg(test)]
    pub fn counts(&self) -> (usize, usize) {
        (self.connections, self.subfolders)
    }

    /// Draws the question and returns the answer once the user has given one.
    pub fn show(&mut self, ctx: &Context) -> Option<QuestionChoice> {
        if !self.open {
            return None;
        }
        let modal = dialog(ctx, Id::unique("folder-question")).show(ctx, |ui| self.body(ui));
        let closing = modal.should_close();
        let outcome = modal
            .inner
            .or_else(|| closing.then_some(QuestionChoice::Cancel));
        if outcome.is_some() {
            self.open = false;
        }
        outcome
    }

    fn body(&mut self, ui: &mut Ui) -> Option<QuestionChoice> {
        let enter = enter_pressed(ui);
        ui.set_width(QUESTION_WIDTH);
        dialog_title(
            ui,
            RichText::new(format!("Delete the folder \u{201c}{}\u{201d}?", self.name)),
        );
        muted_label(ui, &contents_text(self.connections, self.subfolders));
        muted_label(ui, "\u{201c}Keep contents\u{201d} moves them one level up.");
        ui.add_space(8.0);
        let choice = ui
            .with_layout(Layout::right_to_left(Align::Center), |ui| {
                let mut choice = None;
                if destructive_button(ui, "Delete everything").clicked() {
                    choice = Some(QuestionChoice::DeleteEverything);
                }
                if ui.button("Keep contents").clicked() {
                    choice = Some(QuestionChoice::KeepContents);
                }
                if ui.button("Cancel").clicked() {
                    choice = Some(QuestionChoice::Cancel);
                }
                choice
            })
            .inner;
        choice.or(enter.then_some(QuestionChoice::Cancel))
    }
}

/// "It contains 12 connections and 2 folders." with the real counts; the words follow the count.
pub fn contents_text(connections: usize, subfolders: usize) -> String {
    let conns = count_text(connections, "connection", "connections");
    let folders = count_text(subfolders, "folder", "folders");
    match (connections, subfolders) {
        (0, 0) => "It is empty now.".to_owned(),
        (_, 0) => format!("It contains {conns}."),
        (0, _) => format!("It contains {folders}."),
        _ => format!("It contains {conns} and {folders}."),
    }
}

/// "1 folder", "2 folders".
fn count_text(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contents_text_uses_real_counts() {
        assert_eq!(
            contents_text(12, 2),
            "It contains 12 connections and 2 folders."
        );
        assert_eq!(
            contents_text(1, 1),
            "It contains 1 connection and 1 folder."
        );
        assert_eq!(contents_text(3, 0), "It contains 3 connections.");
        assert_eq!(contents_text(0, 4), "It contains 4 folders.");
        assert_eq!(contents_text(0, 0), "It is empty now.");
        assert_eq!(contents_text(1, 0), "It contains 1 connection.");
    }

    /// One frame of the question with `events`; returns the answer and the accessibility nodes.
    fn frame(
        ctx: &Context,
        question: &mut FolderQuestion,
        events: Vec<egui::Event>,
    ) -> (
        Option<QuestionChoice>,
        Vec<(egui::accesskit::NodeId, egui::accesskit::Node)>,
    ) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(560.0, 480.0),
            )),
            events,
            ..Default::default()
        };
        let mut choice = None;
        let mut output = ctx.run_ui(input, |ui| choice = question.show(ui.ctx()));
        output.textures_delta.clear();
        let nodes = output
            .platform_output
            .accesskit_update
            .map(|u| u.nodes)
            .unwrap_or_default();
        (choice, nodes)
    }

    #[test]
    fn enter_on_keep_contents_keeps_contents() {
        let ctx = Context::default();
        ctx.enable_accesskit();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        let folder = ferrolink_core::model::Folder {
            id: ferrolink_core::model::FolderId::from_u128(3),
            name: "Ops".to_owned(),
            parent: None,
            settings: Default::default(),
            profile: None,
        };
        let mut question = FolderQuestion::new(&folder, 2, 0);
        // The question lays out over a few frames before its buttons exist.
        let mut nodes = Vec::new();
        for _ in 0..3 {
            nodes = frame(&ctx, &mut question, Vec::new()).1;
        }
        let (node, _) = nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Keep contents"))
            .expect("the Keep contents button is in the question");
        // A screen reader moves the focus to the button; then Enter presses it.
        let focus = egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
            action: egui::accesskit::Action::Focus,
            target_node: *node,
            target_tree: egui::accesskit::TreeId::ROOT,
            data: None,
        });
        frame(&ctx, &mut question, vec![focus]);
        let enter = egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let (choice, _) = frame(&ctx, &mut question, vec![enter]);
        assert_eq!(choice, Some(QuestionChoice::KeepContents));
    }
}
