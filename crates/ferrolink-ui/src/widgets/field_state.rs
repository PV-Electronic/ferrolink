//! Helpers for text fields that hold a password, and for keyboard focus inside a scroll area.
//!
//! egui keeps an undo history for every `TextEdit`, also for a password field, and feeds it the
//! typed text. Clearing the history after each frame and forgetting the field's state when the
//! password is used keeps the text out of that memory. What is not in our control: the input
//! events egui received in the frame, and the text layout cache. The layout of a password field
//! shows masked characters, so the layout does not hold the password itself.

use egui::text_edit::TextEditState;
use egui::{Context, Id, Ui};

/// Empties the undo history of the text field `id`. Call it after every frame that draws the
/// field; the history is filled again by the next frame's input.
pub fn clear_undo_history(ctx: &Context, id: Id) {
    if let Some(mut state) = TextEditState::load(ctx, id) {
        state.clear_undoer();
        state.store(ctx, id);
    }
}

/// Removes everything egui keeps for the text field `id`: cursor, selection and undo history.
pub fn forget_field(ctx: &Context, id: Id) {
    ctx.data_mut(|data| data.remove::<TextEditState>(id));
}

/// Scrolls the scroll area around `ui` so that the control that has the keyboard focus is in
/// view. `followed` holds the focus of the last call, so that a focus is followed once.
pub fn follow_focus(ui: &mut Ui, followed: &mut Option<Id>) {
    let focused = ui.ctx().memory(|m| m.focused());
    if focused == *followed {
        return;
    }
    *followed = focused;
    let rect = focused
        .and_then(|id| ui.ctx().read_response(id))
        .map(|response| response.rect);
    if let Some(rect) = rect.filter(|rect| ui.min_rect().contains(rect.center())) {
        ui.scroll_to_rect(rect, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::text_edit::TextEditState;

    #[test]
    fn forgetting_a_field_removes_its_state() {
        let ctx = Context::default();
        let id = Id::unique("field-state-test");
        TextEditState::default().store(&ctx, id);
        assert!(
            TextEditState::load(&ctx, id).is_some(),
            "the state was not stored"
        );
        forget_field(&ctx, id);
        assert!(
            TextEditState::load(&ctx, id).is_none(),
            "the state was kept"
        );
    }
}
