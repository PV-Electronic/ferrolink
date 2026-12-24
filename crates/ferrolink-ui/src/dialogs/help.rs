//! The Help page: how to prepare a server for "Open SSH Terminal", with the script to copy.

use egui::{Context, Id, RichText, ScrollArea, TextEdit, Ui};

use crate::widgets::{dialog, dialog_title, muted_label, primary_button};

/// The script that turns on OpenSSH Server, Windows Server 2012 to 2025.
pub const SSH_SETUP_SCRIPT: &str = include_str!("../../../../scripts/server/setup-ssh-server.ps1");

/// Note after the script was copied.
pub const COPIED: &str = "Script copied";

const PAGE_WIDTH: f32 = 560.0;
const SCRIPT_HEIGHT: f32 = 260.0;

/// The Help page.
#[derive(Debug, Default)]
pub struct HelpPage {
    copied: bool,
}

impl HelpPage {
    /// Draws the page; returns false once it should close.
    pub fn show(&mut self, ctx: &Context) -> bool {
        let modal = dialog(ctx, Id::unique("help-page")).show(ctx, |ui| self.body(ui));
        !(modal.should_close() || modal.inner)
    }

    /// Returns true when the Close button was pressed.
    fn body(&mut self, ui: &mut Ui) -> bool {
        ui.set_width(PAGE_WIDTH.min(ui.ctx().content_rect().width() - 80.0));
        dialog_title(ui, "Help");
        ui.label(RichText::new("Set up SSH on a Windows server (2012 to 2025)").strong());
        ui.label("\"Open SSH Terminal\" needs an SSH server on the other side:");
        ui.label("1. Copy the script.");
        ui.label("2. On the server, open PowerShell as administrator.");
        ui.label("3. Paste it and press Enter.");
        muted_label(
            ui,
            "Change $AllowFrom in the script to limit who can reach port 22.",
        );
        ui.add_space(4.0);
        ScrollArea::both().max_height(SCRIPT_HEIGHT).show(ui, |ui| {
            let mut script = SSH_SETUP_SCRIPT;
            ui.add(
                TextEdit::multiline(&mut script)
                    .code_editor()
                    .desired_width(f32::INFINITY),
            );
        });
        ui.add_space(8.0);
        let mut close = false;
        ui.horizontal(|ui| {
            if primary_button(ui, "Copy Script").clicked() {
                ui.ctx().copy_text(SSH_SETUP_SCRIPT.to_owned());
                self.copied = true;
            }
            close = ui.button("Close").clicked();
            if self.copied {
                muted_label(ui, COPIED);
            }
        });
        close
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Older consoles end a pasted block at an empty line and complete at a tab.
    #[test]
    fn the_script_can_be_pasted_into_an_old_console() {
        assert!(SSH_SETUP_SCRIPT.lines().all(|l| !l.trim().is_empty()));
        assert!(!SSH_SETUP_SCRIPT.contains('\t'));
        assert!(SSH_SETUP_SCRIPT.is_ascii());
        assert!(SSH_SETUP_SCRIPT.lines().any(|l| l == "& {"));
        assert!(SSH_SETUP_SCRIPT.lines().last() == Some("}"));
    }
}
