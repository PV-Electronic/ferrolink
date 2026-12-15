//! "Save credentials" bar shown under the session after a successful sign-in with credentials
//! that were typed in the prompt. Built on the T-034 inline bar.

use egui::Ui;

use super::cert_dialog::printable;
use crate::widgets::{inline_bar, BarKind};

/// The user's answer in the save bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveChoice {
    /// Store the credentials for this host.
    Save,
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
}
