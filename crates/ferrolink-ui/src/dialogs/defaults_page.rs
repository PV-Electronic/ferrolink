//! Defaults page: the overrides every connection inherits from the "Microsoft RDP direct" preset.
//!
//! It shows the same field rows as the connection form, without the inherited notes, and
//! outputs the `ConnectionSettings` object that is stored as the defaults.

use egui::{CollapsingHeader, Context, Grid, Id, Ui};
use ferrolink_core::model::{ConnectionSettings, ResolvedSettings};

use super::connection_form::{
    advanced_rows, dialog_buttons, enter_pressed, main_rows, resolve_settings, store_overrides,
    DialogAction, Inherit,
};
use crate::theme::{metrics, Platform};
use crate::widgets::{dialog, dialog_title, muted_label};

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
        let modal = dialog(ctx, Id::unique("defaults-page")).show(ctx, |ui| self.body(ui));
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
        dialog_title(ui, "Defaults");
        muted_label(
            ui,
            "Every connection uses these values unless it sets its own.",
        );
        muted_label(
            ui,
            "Old, insecure RDP security is never a default: turn it on in the connection itself.",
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
                .show(ui, |ui| advanced_rows(ui, &mut eff, inherit, true));
        });
        if ui.button("Reset to Microsoft RDP direct").clicked() {
            self.settings = ConnectionSettings::default();
            eff = preset.clone();
        }
        store_overrides(&eff, &preset, &mut self.settings);
        // The legacy switch is per connection only: a default must never turn it on.
        self.settings.legacy_security = None;
        self.settings.older_tls = None;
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

    /// One egui frame with `keys` pressed and, if given, `focus` requested first.
    fn step(
        ctx: &egui::Context,
        page: &mut DefaultsPage,
        focus: Option<egui::Id>,
        keys: &[egui::Key],
    ) -> Option<DefaultsOutcome> {
        if let Some(id) = focus {
            ctx.memory_mut(|m| m.request_focus(id));
        }
        let events = keys
            .iter()
            .map(|&key| egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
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
        let mut output = ctx.run_ui(input, |ui| outcome = page.show(ui.ctx()));
        output.textures_delta.clear();
        outcome
    }

    /// The id of a button drawn in an earlier frame.
    fn button(ctx: &egui::Context, label: &str) -> egui::Id {
        ctx.data(|d| d.get_temp::<egui::Id>(egui::Id::unique(("cf-widget", label))))
            .unwrap_or_else(|| panic!("{label} was not drawn"))
    }

    #[test]
    fn focus_cancel_then_enter_cancels() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        let mut page = DefaultsPage::new(ConnectionSettings::default());
        step(&ctx, &mut page, None, &[]);
        let cancel = button(&ctx, "Cancel");
        let outcome = step(&ctx, &mut page, Some(cancel), &[egui::Key::Enter]);
        assert_eq!(outcome, Some(DefaultsOutcome::Cancel));
        assert!(!page.open);
    }

    #[test]
    fn defaults_never_store_legacy_security() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        // Even a stored switch value must not survive the defaults page.
        let stored = ConnectionSettings {
            legacy_security: Some(true),
            ..ConnectionSettings::default()
        };
        let mut page = DefaultsPage::new(stored);
        let outcome = step(&ctx, &mut page, None, &[egui::Key::Enter]);
        let Some(DefaultsOutcome::Save(saved)) = outcome else {
            panic!("expected save, got {outcome:?}");
        };
        assert_eq!(saved.legacy_security, None);
    }
}
