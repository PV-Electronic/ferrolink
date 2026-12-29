//! Session overlay pieces with sample data: the toolbar, the certificate dialogs, the legacy
//! warning, the credential prompt and the save bar. No server is contacted.
//!
//! Run with `cargo run -p ferrolink-ui --example overlay_demo`.
//! Toggle "Full screen" in the toolbar to see the toolbar hide when the pointer leaves it.

use std::time::Duration;

use eframe::egui;
use ferrolink_core::model::CertPin;
use ferrolink_core::store::Theme;
use ferrolink_session::api::SecurityInfo;
use ferrolink_transport::rdpsec;
use ferrolink_transport::{PresentedCert, TlsInfo};
use ferrolink_ui::session::cert_dialog;
use ferrolink_ui::session::credential_prompt::{CredentialPrompt, PromptOutcome};
use ferrolink_ui::session::overlay::{Toolbar, ToolbarAction, ToolbarInfo};
use ferrolink_ui::session::save_bar;
use ferrolink_ui::theme;

/// Demo state: which pieces are open and what the user chose last.
struct Demo {
    theme: Theme,
    toolbar: Toolbar,
    fullscreen: bool,
    clipboard_on: bool,
    smart_sizing: bool,
    scale_percent: u16,
    /// Whether the sample server can change the screen size (greys out smart sizing and zoom).
    server_resizes: bool,
    legacy_security: bool,
    last_event: String,
    show_first_trust: bool,
    show_changed: bool,
    show_legacy: bool,
    prompt: Option<CredentialPrompt>,
    prompt_error: Option<String>,
    save_visible: bool,
    first: PresentedCert,
    changed: PresentedCert,
    pin: CertPin,
}

/// A certificate with sample values; the DER bytes are not used by the dialogs.
fn sample_cert(subject: &str, sha256_hex: &str, chain_valid: bool) -> PresentedCert {
    PresentedCert {
        der: Vec::new(),
        sha256_hex: sha256_hex.to_owned(),
        subject: subject.to_owned(),
        issuer: "CN=Sample Lab CA".to_owned(),
        not_after: "2027-12-31".to_owned(),
        chain_valid,
    }
}

impl Default for Demo {
    fn default() -> Self {
        let old_hex = "5a1e0c7d9b2f4e6a8c0d1b3f5a7e9c2d4b6f8a0c1e3d5f7a9b2c4d6e8f0a1b2c";
        let new_hex = "9f3b7e1a5c8d2f4b6e0a9c3d7f1b5e8a2c6d0f4b8e2a6c0d4f8b2e6a0c4d8f2e";
        Self {
            theme: Theme::Light,
            toolbar: Toolbar::default(),
            fullscreen: false,
            clipboard_on: true,
            smart_sizing: true,
            scale_percent: 100,
            server_resizes: true,
            legacy_security: false,
            last_event: "nothing yet".to_owned(),
            show_first_trust: false,
            show_changed: false,
            show_legacy: false,
            prompt: None,
            prompt_error: None,
            save_visible: false,
            first: sample_cert("CN=rdp01.lab.example", old_hex, false),
            changed: sample_cert("CN=rdp01.lab.example", new_hex, true),
            pin: CertPin {
                sha256_hex: old_hex.to_owned(),
                subject: "CN=rdp01.lab.example".to_owned(),
                first_seen: chrono::Utc::now(),
            },
        }
    }
}

impl Demo {
    fn security(&self) -> SecurityInfo {
        let tls = TlsInfo {
            older: false,
            version: "TLSv1.3".to_owned(),
            cipher_suite: "TLS_AES_256_GCM_SHA384".to_owned(),
            kx_group: "X25519MLKEM768".to_owned(),
            pq_hybrid: true,
        };
        let legacy = self.legacy_security.then_some(rdpsec::Info {
            method: 0,
            level: 0,
            x509: false,
            sent: 0,
            received: 0,
        });
        SecurityInfo {
            tls,
            nla: !self.legacy_security,
            auth: "NTLM".to_owned(),
            legacy,
        }
    }

    fn toolbar(&mut self, ctx: &egui::Context) {
        let info = ToolbarInfo {
            security: Some(self.security()),
            rtt: Some(Duration::from_millis(23)),
            clipboard_on: self.clipboard_on,
            fullscreen: self.fullscreen,
            smart_sizing: self.smart_sizing,
            scale_percent: self.scale_percent,
            smart_available: self.server_resizes,
            zoom_available: self.server_resizes,
            vnc: false,
        };
        if let Some(action) = self.toolbar.show(ctx, &info) {
            self.apply(action);
        }
    }

    fn apply(&mut self, action: ToolbarAction) {
        self.last_event = format!("{action:?}");
        match action {
            ToolbarAction::ToggleClipboard => self.clipboard_on = !self.clipboard_on,
            ToolbarAction::ToggleFullscreen => self.fullscreen = !self.fullscreen,
            ToolbarAction::ToggleSmartSizing => self.smart_sizing = !self.smart_sizing,
            ToolbarAction::ScaleUp => self.scale_percent = (self.scale_percent + 25).min(400),
            ToolbarAction::ScaleDown => self.scale_percent = self.scale_percent.saturating_sub(25),
            _ => {}
        }
    }

    fn controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Theme:");
            ui.selectable_value(&mut self.theme, Theme::Light, "Light");
            ui.selectable_value(&mut self.theme, Theme::Dark, "Dark");
            ui.checkbox(&mut self.legacy_security, "Legacy security (toolbar badge)");
            ui.checkbox(
                &mut self.server_resizes,
                "Server can change the screen size",
            );
        });
        ui.label(format!("Last toolbar action: {}", self.last_event));
        ui.horizontal(|ui| {
            if ui.button("Open first-trust dialog").clicked() {
                self.show_first_trust = true;
            }
            if ui.button("Open changed-certificate dialog").clicked() {
                self.show_changed = true;
            }
            if ui.button("Open legacy warning").clicked() {
                self.show_legacy = true;
            }
            if ui.button("Open credential prompt").clicked() {
                self.prompt = Some(CredentialPrompt::new("CORP\\alice", ""));
                self.prompt_error = Some("The user name or password is wrong.".to_owned());
            }
            if ui.button("Show save bar").clicked() {
                self.save_visible = true;
            }
        });
        if self.save_visible {
            if let Some(choice) = save_bar::show(ui, "rdp01.lab.example") {
                self.last_event = format!("save bar: {choice:?}");
                self.save_visible = false;
            }
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if self.show_first_trust {
            if let Some(decision) = cert_dialog::show(ctx, &self.first, None) {
                self.last_event = format!("first trust: {decision:?}");
                self.show_first_trust = false;
            }
        }
        if self.show_changed {
            if let Some(decision) = cert_dialog::show(ctx, &self.changed, Some(&self.pin)) {
                self.last_event = format!("changed certificate: {decision:?}");
                self.show_changed = false;
            }
        }
        if self.show_legacy {
            if let Some(choice) = cert_dialog::legacy_warning(ctx, "rdp01.lab.example") {
                self.last_event = format!("legacy warning: {choice:?}");
                self.show_legacy = false;
            }
        }
        if let Some(prompt) = self.prompt.as_mut() {
            let error = self.prompt_error.as_deref();
            if let Some(outcome) = prompt.show(ctx, "rdp01.lab.example", error) {
                self.last_event = match outcome {
                    PromptOutcome::Submit(credentials) => {
                        format!("prompt submitted for {}", credentials.username)
                    }
                    PromptOutcome::Cancel => "prompt cancelled".to_owned(),
                };
                self.prompt = None;
            }
        }
    }
}

impl eframe::App for Demo {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        theme::apply(&ctx, self.theme);
        egui::CentralPanel::default().show(ui, |ui| self.controls(ui));
        self.toolbar(&ctx);
        self.dialogs(&ctx);
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("FerroLink overlay demo")
            .with_inner_size([960.0, 640.0]),
        ..Default::default()
    };
    eframe::run_native(
        "FerroLink overlay demo",
        options,
        Box::new(|_cc| Ok(Box::new(Demo::default()))),
    )
}
