//! Sign-in prompt shown when a session needs credentials that are not stored. The password is
//! kept in a `String` only while it is typed. `take_credentials` copies it into a
//! `SecretString` and zeroizes the field; `Drop` zeroizes it too. The password is never
//! printed: `Debug` writes "<redacted>".

use std::fmt;

use egui::{Context, Id, Key, Response, TextEdit, Ui};
use ferrolink_secrets::Credentials;
use secrecy::SecretString;
use zeroize::Zeroize;

use super::cert_dialog::printable;
use crate::widgets::{
    dialog, dialog_buttons, dialog_title, inline_bar, BarKind, ConfirmStyle, DialogChoice,
};

/// Width of the prompt, in points.
const DIALOG_WIDTH: f32 = 420.0;

/// What the user decided in the prompt.
#[derive(Debug)]
pub enum PromptOutcome {
    /// Connect with these credentials.
    Submit(Credentials),
    /// Do not connect.
    Cancel,
}

/// The sign-in prompt and the values typed into it.
pub struct CredentialPrompt {
    user: String,
    domain: String,
    password: String,
    /// Focus goes to the first empty field (or the password) on the first frame.
    focus_initial: bool,
}

impl CredentialPrompt {
    /// A prompt pre-filled with `user` and `domain` (empty strings for none). When `user` is
    /// filled, the password gets the focus.
    pub fn new(user: &str, domain: &str) -> Self {
        Self {
            user: user.to_owned(),
            domain: domain.to_owned(),
            password: String::new(),
            focus_initial: true,
        }
    }

    /// The user name as typed.
    pub fn user(&self) -> &str {
        &self.user
    }

    /// The domain as typed.
    pub fn domain(&self) -> &str {
        &self.domain
    }

    /// Shows the prompt for `host`, with an optional error from the last attempt. Returns the
    /// outcome on the frame the user submits or cancels. Return submits; Escape cancels.
    pub fn show(
        &mut self,
        ctx: &Context,
        host: &str,
        error: Option<&str>,
    ) -> Option<PromptOutcome> {
        let host = printable(host);
        let mut choice = None;
        let modal = dialog(ctx, Id::unique("ferrolink-credential-prompt")).show(ctx, |ui| {
            ui.set_width(DIALOG_WIDTH);
            dialog_title(ui, format!("Sign in to {host}"));
            if let Some(text) = error {
                inline_bar(ui, BarKind::Error, &printable(text), &[]);
            }
            let enter = self.fields(ui);
            choice = dialog_buttons(ui, "Cancel", "Connect", ConfirmStyle::Primary);
            if choice.is_none() && enter {
                choice = Some(DialogChoice::Confirm);
            }
        });
        match choice {
            Some(DialogChoice::Confirm) => Some(PromptOutcome::Submit(self.take_credentials())),
            Some(DialogChoice::Cancel) => self.cancel(),
            None if modal.should_close() => self.cancel(),
            None => None,
        }
    }

    /// Draws the three fields. Returns true when Return was pressed this frame.
    fn fields(&mut self, ui: &mut Ui) -> bool {
        let focus_password = !self.user.is_empty();
        let focus = std::mem::take(&mut self.focus_initial);
        egui::Grid::new("ferrolink-credential-fields")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label("User name");
                let user =
                    ui.add(TextEdit::singleline(&mut self.user).desired_width(f32::INFINITY));
                name(&user, "User name");
                ui.end_row();

                ui.label("Domain");
                let domain = ui.add(
                    TextEdit::singleline(&mut self.domain)
                        .hint_text("optional")
                        .desired_width(f32::INFINITY),
                );
                name(&domain, "Domain");
                ui.end_row();

                ui.label("Password");
                let password = ui.add(
                    TextEdit::singleline(&mut self.password)
                        .password(true)
                        .desired_width(f32::INFINITY),
                );
                name(&password, "Password");
                ui.end_row();

                if focus {
                    if focus_password {
                        password.request_focus();
                    } else {
                        user.request_focus();
                    }
                }
            });
        ui.input(|i| i.key_pressed(Key::Enter))
    }

    /// Ends the prompt with a submit: the password moves into a `SecretString` and the field is
    /// zeroized.
    pub fn take_credentials(&mut self) -> Credentials {
        let password = SecretString::from(self.password.clone());
        self.password.zeroize();
        let domain = self.domain.trim();
        let domain = (!domain.is_empty()).then_some(domain);
        Credentials::from_input(&self.user, domain, password)
    }

    /// Zeroizes the password and returns `Cancel`.
    fn cancel(&mut self) -> Option<PromptOutcome> {
        self.password.zeroize();
        Some(PromptOutcome::Cancel)
    }
}

/// Sets the accessible name of a field, which the visible label does not do for egui.
fn name(response: &Response, label: &str) {
    response
        .ctx
        .accesskit_node_builder(response.id, |node| node.set_label(label));
}

impl Drop for CredentialPrompt {
    fn drop(&mut self) {
        self.password.zeroize();
    }
}

impl fmt::Debug for CredentialPrompt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CredentialPrompt")
            .field("user", &self.user)
            .field("domain", &self.domain)
            .field("password", &"<redacted>")
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use secrecy::ExposeSecret;

    #[test]
    fn prompt_zeroizes_password_after_submit() {
        let mut prompt = CredentialPrompt::new("alice", "");
        prompt.password = "test-only-pass".to_owned();
        let credentials = prompt.take_credentials();
        assert_eq!(credentials.username, "alice");
        assert_eq!(credentials.domain, None);
        assert_eq!(credentials.password.expose_secret(), "test-only-pass");
        assert!(prompt.password.is_empty(), "password kept after submit");

        prompt.password = "second".to_owned();
        prompt.cancel();
        assert!(prompt.password.is_empty(), "password kept after cancel");
    }

    #[test]
    fn password_debug_is_redacted() {
        let mut prompt = CredentialPrompt::new("bob", "LAB");
        prompt.password = "test-only-pass".to_owned();
        let shown = format!("{prompt:?}");
        assert!(shown.contains("<redacted>"));
        assert!(!shown.contains("test-only-pass"));
        assert_eq!(prompt.domain(), "LAB");
        assert_eq!(prompt.user(), "bob");
    }

    #[test]
    fn submit_with_domain_splits_user_principal() {
        let mut prompt = CredentialPrompt::new("CORP\\carol", "");
        prompt.password = "test-only-pass".to_owned();
        let credentials = prompt.take_credentials();
        assert_eq!(credentials.username, "carol");
        assert_eq!(credentials.domain.as_deref(), Some("CORP"));
    }
}
