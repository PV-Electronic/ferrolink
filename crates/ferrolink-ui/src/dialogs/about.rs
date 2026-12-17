//! The About page: who made the program, which build runs, and the update check.

use egui::{Context, Grid, Id, Ui};

use crate::update::{Check, Outcome, REPOSITORY_URL};
use crate::widgets::{dialog, dialog_title, muted_label};

const CONTACT: &str = "info@pv-groner.ch";
const PAGE_WIDTH: f32 = 380.0;

/// State of the open page.
#[derive(Default)]
pub struct AboutPage {
    /// The running update check.
    check: Option<Check>,
    /// What the last check found.
    outcome: Option<Outcome>,
}

impl AboutPage {
    /// Draws the page; returns false once it should close.
    pub fn show(&mut self, ctx: &Context) -> bool {
        if let Some(outcome) = self.check.as_ref().and_then(Check::poll) {
            self.outcome = Some(outcome);
            self.check = None;
        }
        let modal = dialog(ctx, Id::unique("about-page")).show(ctx, |ui| self.body(ui));
        !(modal.should_close() || modal.inner)
    }

    /// Returns true when the Close button was pressed.
    fn body(&mut self, ui: &mut Ui) -> bool {
        ui.set_width(PAGE_WIDTH);
        dialog_title(ui, "About FerroLink");
        muted_label(ui, "RDP client and connection manager");
        ui.add_space(8.0);
        Grid::new("about-fields")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                let mut row = |label: &str, add: &dyn Fn(&mut Ui)| {
                    muted_label(ui, label);
                    add(ui);
                    ui.end_row();
                };
                row("Developer team", &|ui| {
                    ui.label("PV-Electronic, Lyss");
                });
                row("Author", &|ui| {
                    ui.label("P. Groner with support by Claude Code");
                });
                row("Contact", &|ui| {
                    ui.hyperlink_to(CONTACT, format!("mailto:{CONTACT}"));
                });
                row("Documentation", &|ui| {
                    ui.hyperlink_to("Manual on GitHub", manual_url());
                });
                row("Version", &|ui| {
                    ui.label(env!("CARGO_PKG_VERSION"));
                });
                row("Build", &|ui| {
                    ui.label(build_text());
                });
                row("Language", &|ui| {
                    ui.label("English");
                });
            });
        ui.add_space(8.0);
        self.update_row(ui);
        ui.add_space(8.0);
        ui.button("Close").clicked()
    }

    fn update_row(&mut self, ui: &mut Ui) {
        let idle = self.check.is_none();
        if ui
            .add_enabled(idle, egui::Button::new("Check for updates"))
            .clicked()
        {
            let ctx = ui.ctx().clone();
            self.outcome = None;
            self.check = Some(Check::start(move || ctx.request_repaint()));
        }
        match &self.outcome {
            _ if self.check.is_some() => {
                ui.label("Checking\u{2026}");
            }
            Some(Outcome::UpToDate) => {
                ui.label("You have the latest version.");
            }
            Some(Outcome::Newer { version, url }) => {
                ui.label(format!("Version {version} is available."));
                ui.hyperlink_to("Open the release page", url);
            }
            Some(Outcome::Failed(why)) => {
                ui.colored_label(ui.visuals().error_fg_color, why);
            }
            None => {}
        }
    }
}

fn manual_url() -> String {
    format!("{REPOSITORY_URL}/tree/main/manual")
}

/// "c3383be, 2026-12-16".
fn build_text() -> String {
    format!(
        "{}, {}",
        env!("FERROLINK_COMMIT"),
        env!("FERROLINK_COMMIT_DATE")
    )
}
