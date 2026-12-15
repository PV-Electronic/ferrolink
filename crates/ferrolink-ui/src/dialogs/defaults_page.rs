//! Defaults page: the overrides every connection inherits from the "Microsoft RDP direct" preset.
//!
//! It shows the same field rows as the connection form, without the inherited notes, and
//! outputs the `ConnectionSettings` object that is stored as the defaults.

use egui::{CollapsingHeader, Context, Grid, Id, Modal, Ui};
use ferrolink_core::model::{ConnectionSettings, ResolvedSettings};

use super::connection_form::{
    advanced_rows, dialog_buttons, enter_pressed, main_rows, resolve_settings, store_overrides,
    DialogAction, Inherit,
};
use crate::theme::{metrics, Platform};
use crate::widgets::{muted_label, section_header};

/// Width of the page in points.
const PAGE_WIDTH: f32 = 480.0;

/// What the user chose on the defaults page.
#[derive(Debug, Clone, PartialEq)]
pub enum DefaultsOutcome {
    /// Store these overrides as the defaults.
    Save(ConnectionSettings),
    /// Close without saving.
    Cancel,
}

/// The defaults dialog. Create it with `new`, then call `show` every frame until it returns
/// an outcome.
pub struct DefaultsPage {
    /// Whether the page is showing.
    pub open: bool,
    settings: ConnectionSettings,
}

impl DefaultsPage {
    /// A page that edits `settings`, the overrides on top of the preset.
    pub fn new(settings: ConnectionSettings) -> Self {
        Self {
            open: true,
            settings,
        }
    }

    /// The overrides as they are now.
    pub fn settings(&self) -> &ConnectionSettings {
        &self.settings
    }

    /// Draws the page and returns the outcome once the user has chosen one.
    pub fn show(&mut self, ctx: &Context) -> Option<DefaultsOutcome> {
        if !self.open {
            return None;
        }
        let modal = Modal::new(Id::unique("defaults-page")).show(ctx, |ui| self.body(ui));
        let closing = modal.should_close();
        let outcome = modal
            .inner
            .or_else(|| closing.then_some(DefaultsOutcome::Cancel));
        if outcome.is_some() {
            self.open = false;
        }
        outcome
    }

    fn body(&mut self, ui: &mut Ui) -> Option<DefaultsOutcome> {
        let enter = enter_pressed(ui);
        ui.set_width(PAGE_WIDTH);
        let preset = ResolvedSettings::microsoft_rdp_direct();
        let mut eff = resolve_settings(&self.settings, &preset);
        section_header(ui, "Defaults");
        muted_label(
            ui,
            "Every connection uses these values unless it sets its own.",
        );
        let inherit = Inherit {
            source: None,
            from: &preset,
        };
        let spacing = metrics(Platform::current()).item_spacing;
        Grid::new("defaults-fields")
            .num_columns(3)
            .spacing(spacing)
            .show(ui, |ui| main_rows(ui, &mut eff, inherit));
        CollapsingHeader::new("Advanced").show(ui, |ui| {
            Grid::new("defaults-advanced")
                .num_columns(3)
                .spacing(spacing)
                .show(ui, |ui| advanced_rows(ui, &mut eff, inherit));
        });
        if ui.button("Reset to Microsoft RDP direct").clicked() {
            self.settings = ConnectionSettings::default();
            eff = preset.clone();
        }
        store_overrides(&eff, &preset, &mut self.settings);
        let action = if enter {
            Some(DialogAction::Save)
        } else {
            dialog_buttons(
                ui,
                &[DialogAction::Cancel, DialogAction::Save],
                DialogAction::Save,
            )
        };
        action.map(|action| match action {
            DialogAction::Save => DefaultsOutcome::Save(self.settings.clone()),
            _ => DefaultsOutcome::Cancel,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_page_keeps_its_overrides() {
        let settings = ConnectionSettings {
            port: Some(3390),
            ..ConnectionSettings::default()
        };
        let page = DefaultsPage::new(settings.clone());
        assert!(page.open);
        assert_eq!(page.settings(), &settings);
    }

    #[test]
    fn enter_saves_the_overrides_and_closes() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        let settings = ConnectionSettings {
            port: Some(3390),
            ..ConnectionSettings::default()
        };
        let mut page = DefaultsPage::new(settings.clone());
        let enter = egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 900.0),
            )),
            events: vec![enter],
            ..Default::default()
        };
        let mut outcome = None;
        let mut output = ctx.run_ui(input, |ui| outcome = page.show(ui.ctx()));
        output.textures_delta.clear();
        assert_eq!(outcome, Some(DefaultsOutcome::Save(settings)));
        assert!(!page.open);
    }
}
