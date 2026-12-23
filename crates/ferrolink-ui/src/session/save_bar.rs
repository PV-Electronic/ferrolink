//! "Save credentials" bar shown under the session after a successful sign-in with credentials
//! that were typed in the prompt. Built on the T-034 inline bar.

use egui::Ui;
use ferrolink_core::model::ProfileId;

use super::cert_dialog::printable;
use crate::dialogs::credentials::count_text;
use crate::widgets::{inline_bar, BarKind};

/// A shared credential whose password was refused and then replaced by a typed sign-in that
/// used the same user name and domain. The bar offers to update it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CredentialOffer {
    /// The credential to update.
    pub id: ProfileId,
    /// Its name, as shown in the bar.
    pub name: String,
    /// Folders whose default credential it is.
    pub folders: usize,
    /// Connections assigned to it.
    pub connections: usize,
}

/// The user's answer in the save bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveChoice {
    /// Store the credentials for this connection only.
    Save,
    /// Store the typed credentials as the password of the shared credential.
    UpdateCredential,
    /// Keep the bar closed without storing anything; it may be shown again.
    NotNow,
    /// Store nothing for this host and do not ask again.
    NeverForHost,
}

/// Draws the bar for `host`. Returns the choice clicked this frame, if any.
pub fn show(ui: &mut Ui, host: &str) -> Option<SaveChoice> {
    let text = format!("Save credentials for {}?", printable(host));
    let clicked = inline_bar(
        ui,
        BarKind::Info,
        &text,
        &["Save", "Not now", "Never for this host"],
    )?;
    Some(match clicked {
        0 => SaveChoice::Save,
        1 => SaveChoice::NotNow,
        _ => SaveChoice::NeverForHost,
    })
}

/// Draws the update bar for a shared credential. Returns the choice clicked this frame, if any.
pub fn show_update(ui: &mut Ui, offer: &CredentialOffer) -> Option<SaveChoice> {
    let text = update_text(offer);
    let clicked = inline_bar(
        ui,
        BarKind::Info,
        &text,
        &[
            "Update credential",
            "Save for this connection only",
            "Not now",
            "Never for this host",
        ],
    )?;
    Some(match clicked {
        0 => SaveChoice::UpdateCredential,
        1 => SaveChoice::Save,
        2 => SaveChoice::NotNow,
        _ => SaveChoice::NeverForHost,
    })
}

/// The question of the update bar, with the number of folders and connections that use it.
pub fn update_text(offer: &CredentialOffer) -> String {
    format!(
        "Update the password of the credential \u{201c}{}\u{201d}? It is used by {}, {}.",
        printable(&offer.name),
        count_text(offer.folders, "folder", "folders"),
        count_text(offer.connections, "connection", "connections")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme;
    use ferrolink_core::store::Theme;

    #[test]
    fn save_bar_names_host_and_choices() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        theme::apply(&ctx, Theme::Light);
        let mut output = None;
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(500.0, 200.0),
                )),
                ..Default::default()
            };
            let mut frame = ctx.run_ui(input, |ui| {
                show(ui, "srv01.lab.example");
            });
            frame.textures_delta.clear();
            output = frame.platform_output.accesskit_update;
        }
        let update = output.expect("no accessibility tree");
        let labels: Vec<&str> = update.nodes.iter().filter_map(|(_, n)| n.label()).collect();
        assert!(labels.contains(&"Save"));
        assert!(labels.contains(&"Not now"));
        assert!(labels.contains(&"Never for this host"));
    }

    #[test]
    fn update_bar_names_credential_and_choices() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        theme::apply(&ctx, Theme::Light);
        let offer = CredentialOffer {
            id: ProfileId::new_v4(),
            name: "Team".to_owned(),
            folders: 2,
            connections: 1,
        };
        assert_eq!(
            update_text(&offer),
            "Update the password of the credential \u{201c}Team\u{201d}? It is used by 2 folders, 1 connection."
        );
        let mut output = None;
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(700.0, 200.0),
                )),
                ..Default::default()
            };
            let mut frame = ctx.run_ui(input, |ui| {
                show_update(ui, &offer);
            });
            frame.textures_delta.clear();
            output = frame.platform_output.accesskit_update;
        }
        let update = output.expect("no accessibility tree");
        let labels: Vec<&str> = update.nodes.iter().filter_map(|(_, n)| n.label()).collect();
        assert!(labels.contains(&"Update credential"));
        assert!(labels.contains(&"Save for this connection only"));
        assert!(labels.contains(&"Not now"));
        assert!(labels.contains(&"Never for this host"));
    }
}
