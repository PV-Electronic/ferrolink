//! Modal dialogs about the server: the certificate trust dialog (first trust, and a changed pin)
//! and the warning shown before credentials are sent on a Standard RDP Security connection.
//! Subject, issuer and other server text pass through `printable` before they are drawn.

use egui::{Context, Id, Key, RichText, Ui};
use ferrolink_core::model::CertPin;
use ferrolink_transport::{PresentedCert, TrustDecision};

use crate::theme::{metrics, palette, Platform};
use crate::widgets::{destructive_button, dialog, dialog_title, muted_label, primary_button};

/// Width of the dialogs, in points.
const DIALOG_WIDTH: f32 = 460.0;
/// Where the legacy warning points for more detail.
const LEGACY_HELP: &str = "manual/shared/server-without-tls.md";

/// The answer to the warning shown before credentials go over a legacy connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegacyChoice {
    /// Send the credentials anyway (asked again on every connect).
    ConnectAnyway,
    /// Do not connect.
    Cancel,
}

/// Visual weight of a dialog button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Style {
    Plain,
    Primary,
    Destructive,
}

/// Text from the server, made safe to show: control characters (newlines included) become
/// spaces, and bidirectional controls, which can make a name read differently from its bytes,
/// are removed.
pub fn printable(text: &str) -> String {
    text.chars()
        .filter_map(|c| {
            if is_bidi_control(c) {
                None
            } else if c.is_control() {
                Some(' ')
            } else {
                Some(c)
            }
        })
        .collect()
}

fn is_bidi_control(c: char) -> bool {
    matches!(
        c,
        '\u{061C}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

/// A SHA-256 fingerprint in groups of four hex digits, separated by spaces.
pub fn group_fingerprint(hex: &str) -> String {
    let chars: Vec<char> = hex.chars().collect();
    chars
        .chunks(4)
        .map(|group| group.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Shows the trust dialog for `cert`. With no `old_pin` this is the first contact with the
/// server; with one, the certificate differs from the pinned one (even if the system trusts
/// it). Returns the decision, or `Reject` when the dialog is closed with Escape or a click on the
/// backdrop. Return runs the default button: "Connect once" on first contact, "Cancel" when the
/// certificate changed.
pub fn show(
    ctx: &Context,
    cert: &PresentedCert,
    old_pin: Option<&CertPin>,
) -> Option<TrustDecision> {
    let mut chosen = None;
    let modal = dialog(ctx, Id::unique("ferrolink-cert-trust")).show(ctx, |ui| {
        ui.set_width(DIALOG_WIDTH);
        chosen = match old_pin {
            Some(pin) => changed_body(ui, cert, pin),
            None => first_body(ui, cert),
        };
    });
    chosen.or_else(|| modal.should_close().then_some(TrustDecision::Reject))
}

/// Shows the warning before credentials are sent over Standard RDP Security. Shown on every
/// connect. Return and Escape choose Cancel.
pub fn legacy_warning(ctx: &Context, host: &str) -> Option<LegacyChoice> {
    let host = printable(host);
    let mut chosen = None;
    let modal = dialog(ctx, Id::unique("ferrolink-legacy-warning")).show(ctx, |ui| {
        ui.set_width(DIALOG_WIDTH);
        dialog_title(ui, format!("Connect to {host} without TLS?"));
        ui.label(format!(
            "{host} offers only Standard RDP Security. FerroLink cannot verify this server, \
             and your password may be readable on the network."
        ));
        ui.label("Connect only over a network you trust. This choice is not remembered; FerroLink asks again every time.");
        muted_label(ui, &format!("More: {LEGACY_HELP}"));
        chosen = choice_row(
            ui,
            &[
                ("Cancel", LegacyChoice::Cancel, Style::Primary),
                (
                    "Connect anyway",
                    LegacyChoice::ConnectAnyway,
                    Style::Destructive,
                ),
            ],
            LegacyChoice::Cancel,
        );
    });
    chosen.or_else(|| modal.should_close().then_some(LegacyChoice::Cancel))
}

/// Shows the warning before a VNC connection sends anything: VNC is not encrypted and does not
/// verify the server. Cancel is the default; Escape cancels. `ConnectAnyway` is the only
/// "go on" answer.
pub fn vnc_warning(ctx: &Context) -> Option<LegacyChoice> {
    let mut chosen = None;
    let modal = dialog(ctx, Id::unique("ferrolink-vnc-warning")).show(ctx, |ui| {
        ui.set_width(DIALOG_WIDTH);
        dialog_title(ui, "This connection is not encrypted");
        ui.label(
            "VNC sends the screen and everything you type without encryption, and it does not \
             check that this is your Mac. Someone on the network can read the session and get \
             your password. Use it only on a network you trust, or through an SSH tunnel to \
             localhost.",
        );
        chosen = choice_row(
            ui,
            &[
                ("Cancel", LegacyChoice::Cancel, Style::Primary),
                (
                    "Connect Without Encryption",
                    LegacyChoice::ConnectAnyway,
                    Style::Destructive,
                ),
            ],
            LegacyChoice::Cancel,
        );
    });
    chosen.or_else(|| modal.should_close().then_some(LegacyChoice::Cancel))
}

/// Body of the first-contact dialog.
fn first_body(ui: &mut Ui, cert: &PresentedCert) -> Option<TrustDecision> {
    dialog_title(ui, "Trust this server's certificate?");
    ui.label(
        "This server's certificate has not been seen before. Check the fingerprint with the \
         server's administrator, then choose how to continue.",
    );
    system_trust_line(ui, cert);
    details(ui, cert);
    choice_row(
        ui,
        &[
            ("Cancel", TrustDecision::Reject, Style::Plain),
            ("Connect once", TrustDecision::TrustOnce, Style::Primary),
            (
                "Trust and remember",
                TrustDecision::TrustAndPin,
                Style::Plain,
            ),
        ],
        TrustDecision::TrustOnce,
    )
}

/// Body of the dialog for a changed certificate: the old and the new side by side.
fn changed_body(ui: &mut Ui, cert: &PresentedCert, pin: &CertPin) -> Option<TrustDecision> {
    let danger = palette(ui.visuals().dark_mode).danger;
    dialog_title(
        ui,
        RichText::new("The certificate for this server changed").color(danger),
    );
    ui.label(
        "It differs from the certificate you trusted before. Continue only if you expect the \
         change, for example a renewal you were told about.",
    );
    system_trust_line(ui, cert);
    ui.columns(2, |columns| {
        let first_seen = pin.first_seen.format("%Y-%m-%d").to_string();
        let old_details = format!("Trusted since {first_seen}");
        column_block(
            &mut columns[0],
            "Trusted before",
            &pin.subject,
            &old_details,
            &pin.sha256_hex,
        );
        column_block(
            &mut columns[1],
            "Presented now",
            &cert.subject,
            &format!("Expires {}", printable(&cert.not_after)),
            &cert.sha256_hex,
        );
    });
    choice_row(
        ui,
        &[
            ("Cancel", TrustDecision::Reject, Style::Primary),
            ("Connect once", TrustDecision::TrustOnce, Style::Plain),
            (
                "Trust new certificate",
                TrustDecision::TrustAndPin,
                Style::Destructive,
            ),
        ],
        TrustDecision::Reject,
    )
}

/// Says whether the system trust store accepts the certificate, in words.
fn system_trust_line(ui: &mut Ui, cert: &PresentedCert) {
    let text = if cert.chain_valid {
        "The system trust store accepts this certificate."
    } else {
        "The system trust store does not accept this certificate."
    };
    muted_label(ui, text);
}

/// Subject, issuer, expiry and fingerprint of a certificate.
fn details(ui: &mut Ui, cert: &PresentedCert) {
    egui::Grid::new("ferrolink-cert-details")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label("Subject");
            ui.label(printable(&cert.subject));
            ui.end_row();
            ui.label("Issuer");
            ui.label(printable(&cert.issuer));
            ui.end_row();
            ui.label("Expires");
            ui.label(printable(&cert.not_after));
            ui.end_row();
        });
    ui.label("SHA-256 fingerprint");
    ui.label(RichText::new(group_fingerprint(&cert.sha256_hex)).monospace());
}

/// One column of the changed-certificate dialog.
fn column_block(ui: &mut Ui, title: &str, subject: &str, note: &str, sha256_hex: &str) {
    ui.label(RichText::new(title).strong());
    ui.label(printable(subject));
    muted_label(ui, &printable(note));
    ui.label(RichText::new(group_fingerprint(sha256_hex)).monospace());
}

/// Right-aligned button row. Buttons follow the platform order (Windows reverses it); Return
/// chooses `default` unless a button was clicked this frame.
fn choice_row<T: Copy>(ui: &mut Ui, choices: &[(&str, T, Style)], default: T) -> Option<T> {
    let m = metrics(Platform::current());
    let order: Vec<&(&str, T, Style)> = if Platform::current() == Platform::Windows {
        choices.iter().rev().collect()
    } else {
        choices.iter().collect()
    };
    let gap = ui.spacing().item_spacing.x;
    let widths: Vec<f32> = order
        .iter()
        .map(|(label, _, _)| text_width(ui, label).max(m.button_min_width))
        .collect();
    let total = widths.iter().sum::<f32>() + gap * widths.len().saturating_sub(1) as f32;
    let mut clicked = None;
    ui.horizontal(|ui| {
        ui.add_space((ui.available_width() - total).max(0.0));
        for (label, value, style) in order {
            let response = match style {
                Style::Plain => ui.button(*label),
                Style::Primary => primary_button(ui, label),
                Style::Destructive => destructive_button(ui, label),
            };
            if response.clicked() {
                clicked = Some(*value);
            }
        }
    });
    clicked.or_else(|| ui.input(|i| i.key_pressed(Key::Enter)).then_some(default))
}

/// Width of a button with this text, including its padding.
fn text_width(ui: &Ui, text: &str) -> f32 {
    let galley = egui::WidgetText::from(text).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Button,
    );
    galley.size().x + 2.0 * ui.spacing().button_padding.x
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprint_grouping() {
        let hex = "0123456789abcdef".repeat(4);
        let grouped = group_fingerprint(&hex);
        let groups: Vec<&str> = grouped.split(' ').collect();
        assert_eq!(groups.len(), 16);
        assert!(groups.iter().all(|g| g.len() == 4));
        assert_eq!(grouped.replace(' ', ""), hex);
        assert_eq!(group_fingerprint("abcdef"), "abcd ef");
        assert_eq!(group_fingerprint(""), "");
    }

    #[test]
    fn cert_text_strips_controls_and_bidi() {
        let raw = "CN=evil\nLine\u{202E}gnp.exe\t\u{2066}x\u{FEFF}";
        let shown = printable(raw);
        assert_eq!(shown, "CN=evil Linegnp.exe x");
        assert!(shown
            .chars()
            .all(|c| !c.is_control() && !is_bidi_control(c)));
        assert_eq!(printable("O=PV-Electronic"), "O=PV-Electronic");
    }
}
