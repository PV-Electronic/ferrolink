//! The import wizard as the launcher runs it: it opens from the tree header, and it stays alive
//! after it closes while its password job saves passwords. Purges wait for that job.

use std::sync::Arc;

use egui::Context;

use super::app::Launcher;
use crate::dialogs::import_wizard::{ImportWizard, WizardOutcome};

impl Launcher {
    /// Opens the import wizard. Nothing happens while an earlier wizard still saves passwords.
    pub(super) fn open_import(&mut self, ctx: &Context) {
        if self.import.is_some() {
            return;
        }
        self.import = Some(ImportWizard::new(ctx, Arc::clone(&self.import_secrets)));
    }

    /// Whether the passwords of an import are still being saved.
    pub(super) fn import_saving(&self) -> bool {
        self.import.as_ref().is_some_and(ImportWizard::is_busy)
    }

    /// Draws the wizard while it is open, and keeps it after it closes while it saves passwords.
    /// Called every frame.
    pub(super) fn import_show(&mut self, ctx: &Context) {
        let Some(wizard) = self.import.as_mut() else {
            return;
        };
        wizard.poll();
        let late = wizard.take_late_failures();
        let outcome = if wizard.open {
            wizard.show(ctx, &mut self.store)
        } else {
            None
        };
        let target = wizard.target();
        if let Some(sentence) = late {
            self.toasts.push(sentence, None);
        }
        if let Some(WizardOutcome::Done(_)) = outcome {
            // Only the folder the import went into opens; nothing else changes in the tree.
            if let Some(folder) = target {
                self.reveal_folder(folder);
            }
        }
        if self
            .import
            .as_ref()
            .is_some_and(|wizard| !wizard.open && !wizard.is_busy())
        {
            self.import = None;
        }
        if !self.deferred_purge.is_empty() && !self.import_saving() {
            let ids = std::mem::take(&mut self.deferred_purge);
            self.purge_secrets(ids);
        }
    }
}
