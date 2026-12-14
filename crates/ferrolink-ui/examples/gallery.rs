//! Widget gallery: every T-017 widget, shown in the light and the dark theme side by side.
//!
//! Run with `cargo run -p ferrolink-ui --example gallery`.

use eframe::egui;
use ferrolink_core::store::Theme;
use ferrolink_ui::theme::{self, metrics, palette, Platform};
use ferrolink_ui::widgets::{
    badge, destructive_button, dialog_buttons, icon_button, inline_bar, kbd_hint, muted_label,
    primary_button, section_header, star_toggle, BadgeKind, BarKind, ConfirmStyle, ToastAction,
    ToastQueue,
};

/// State shown by the gallery widgets.
struct Gallery {
    theme: Theme,
    starred: bool,
    toasts: ToastQueue,
    toasts_sent: u32,
    search: String,
    last_event: String,
}

impl Default for Gallery {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            starred: false,
            toasts: ToastQueue::default(),
            toasts_sent: 0,
            search: String::new(),
            last_event: "nothing yet".to_owned(),
        }
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("FerroLink widget gallery")
            .with_inner_size([960.0, 780.0]),
        ..Default::default()
    };
    eframe::run_native(
        "FerroLink widget gallery",
        options,
        Box::new(|_cc| Ok(Box::new(Gallery::default()))),
    )
}

impl Gallery {
    fn theme_selector(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Theme:");
            ui.selectable_value(&mut self.theme, Theme::System, "System");
            ui.selectable_value(&mut self.theme, Theme::Light, "Light");
            ui.selectable_value(&mut self.theme, Theme::Dark, "Dark");
            ui.separator();
            ui.label(format!("Last event: {}", self.last_event));
        });
    }

    /// Draws every widget once. Called once per theme column.
    fn widgets(&mut self, ui: &mut egui::Ui) {
        self.buttons(ui);

        section_header(ui, "Inline bars");
        for (kind, text) in [
            (
                BarKind::Info,
                "Settings take effect on the next connection.",
            ),
            (BarKind::Warning, "The certificate of srv01 has changed."),
            (BarKind::Error, "Could not reach srv01:3389."),
        ] {
            if let Some(index) = inline_bar(ui, kind, text, &["Retry", "Dismiss"]) {
                self.last_event = format!("bar button {index}");
            }
        }

        section_header(ui, "Badges");
        ui.horizontal(|ui| {
            badge(ui, "Connected", BadgeKind::Good);
            badge(ui, "Pending", BadgeKind::Warning);
            badge(ui, "Offline", BadgeKind::Neutral);
        });

        section_header(ui, "Text and shortcuts");
        muted_label(ui, "Hints and captions use the muted colour.");
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text("Server name or IP")
                    .desired_width(200.0),
            );
            for shortcut in ["Ctrl+K", "Ctrl+Shift+F", "Ctrl+,"] {
                kbd_hint(ui, shortcut);
            }
        });

        section_header(ui, "Dialog and toast");
        if ui.button("Show toast with Undo").clicked() {
            self.toasts_sent += 1;
            let text = format!("Deleted connection {}", self.toasts_sent);
            self.toasts.push(text, Some("Undo"));
        }
        ui.add_space(4.0);
        if let Some(choice) = dialog_buttons(ui, "Cancel", "Save connection", ConfirmStyle::Primary)
        {
            self.last_event = format!("dialog {choice:?}");
        }
    }

    fn buttons(&mut self, ui: &mut egui::Ui) {
        section_header(ui, "Icon buttons");
        ui.horizontal(|ui| {
            for (icon, tip) in [
                ("⟳", "Refresh"),
                ("✖", "Close"),
                ("✏", "Edit"),
                ("⚙", "Settings"),
                ("+", "Add connection"),
                ("⏏", "Disconnect"),
            ] {
                if icon_button(ui, icon, tip).clicked() {
                    self.last_event = format!("icon {tip}");
                }
            }
            star_toggle(ui, &mut self.starred);
        });

        section_header(ui, "Buttons");
        ui.horizontal(|ui| {
            if primary_button(ui, "Connect").clicked() {
                self.last_event = "connect".to_owned();
            }
            if ui.button("Edit connection").clicked() {
                self.last_event = "edit".to_owned();
            }
            if destructive_button(ui, "Delete connection").clicked() {
                self.last_event = "delete".to_owned();
            }
        });
    }

    fn two_themes(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.columns(2, |columns| {
            if let [light, dark] = columns {
                for (column, which, dark_mode) in [
                    (light, egui::Theme::Light, false),
                    (dark, egui::Theme::Dark, true),
                ] {
                    column.set_style(ctx.style_of(which));
                    let bg = palette(dark_mode).background;
                    egui::Frame::new()
                        .fill(bg)
                        .corner_radius(metrics(Platform::current()).overlay_radius)
                        .inner_margin(egui::Margin::same(16))
                        .show(column, |column| {
                            // Columns stretch widgets to their width; native controls do not.
                            column.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                ui.set_width(ui.available_width());
                                muted_label(ui, if dark_mode { "Dark" } else { "Light" });
                                self.widgets(ui);
                            });
                        });
                }
            }
        });
    }
}

impl eframe::App for Gallery {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        theme::apply(&ctx, self.theme);

        let bar =
            egui::Frame::side_top_panel(ui.style()).inner_margin(egui::Margin::symmetric(12, 8));
        egui::Panel::top("theme")
            .frame(bar)
            .show(ui, |ui| self.theme_selector(ui));
        egui::CentralPanel::default().show(ui, |ui| self.two_themes(ui));

        if let Some(ToastAction::Undo(id)) = self.toasts.show(&ctx) {
            self.last_event = format!("undo toast {id:?}");
        }
    }
}
