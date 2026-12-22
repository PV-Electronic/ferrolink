//! Owned by T-028: the `/edit` dialog.
//!
//! `run` reads a .rdp file, shows it in the connection form and writes the result back to the
//! same file. `apply_form_to_rdp` is the pure part: it keeps every key the form does not own,
//! so mstsc still reads the file. "Save and connect" also starts a session for the saved file.
//! Security settings come only from the resolved settings; the CredSSP and security-layer keys
//! stay in `extra_rdp` and are never acted on.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::Context as _;
use egui::{CentralPanel, Context, Panel, Ui, ViewportBuilder, ViewportCommand};
use ferrolink_core::model::{resolve, Connection, ConnectionSettings, ResolvedSettings};
use ferrolink_core::rdpfile::{from_connection, to_connection, RdpFile};
use ferrolink_core::store::{Store, StorePaths};

use crate::dialogs::connection_form::{ConnectionForm, FormOutcome};
use crate::theme;
use crate::widgets::{inline_bar, BarKind};

/// Edits a .rdp file in a dialog window. Blocks until the window is closed.
pub fn run(store: Store, rdp_path: PathBuf) -> anyhow::Result<()> {
    let original = RdpFile::read(&rdp_path)
        .with_context(|| format!("could not read {}", rdp_path.display()))?;
    let imported = to_connection(&original).context("the file names no server")?;
    let store_dir = store.paths().dir.clone();
    let default_dir = StorePaths::beside_executable().ok().map(|paths| paths.dir);
    let app = EditApp {
        form: ConnectionForm::edit_rdp(&imported.connection),
        defaults: store.defaults(),
        theme: store.settings().theme,
        original,
        warnings: imported.warnings,
        error: None,
        exe: std::env::current_exe().context("could not find the FerroLink program")?,
        config_dir: (default_dir.as_deref() != Some(store_dir.as_path())).then_some(store_dir),
        rdp_path,
    };
    let title = format!("FerroLink — Edit {}", file_label(&app.rdp_path));
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title(title)
            .with_inner_size([480.0, 640.0])
            .with_min_inner_size([420.0, 480.0]),
        ..Default::default()
    };
    eframe::run_native(
        "FerroLink",
        options,
        Box::new(move |cc| {
            theme::apply(&cc.egui_ctx, app.theme);
            Ok(Box::new(app))
        }),
    )?;
    Ok(())
}

/// Builds the .rdp file for `conn`. Keys the form owns are replaced; every other key of
/// `original`, and every key in `conn.extra_rdp`, is kept. Signature keys are dropped because
/// an edited file no longer matches its signature.
pub fn apply_form_to_rdp(original: &RdpFile, conn: &Connection) -> RdpFile {
    let mut conn = conn.clone();
    if let Ok(imported) = to_connection(original) {
        for (key, value) in imported.connection.extra_rdp {
            conn.extra_rdp.entry(key).or_insert(value);
        }
    }
    let resolved = resolve(&conn, &[], &[], &ResolvedSettings::microsoft_rdp_direct());
    from_connection(&conn, &resolved)
}

/// `conn` with the settings that the file records made explicit from `defaults`, so that the
/// saved file holds the values the form showed, not the built-in preset.
fn with_effective_settings(conn: &Connection, defaults: &ResolvedSettings) -> Connection {
    let eff = resolve(conn, &[], &[], defaults);
    let mut out = conn.clone();
    out.settings = ConnectionSettings {
        port: Some(eff.port),
        username: eff.username,
        domain: eff.domain,
        admin_session: Some(eff.admin_session),
        display: Some(eff.display),
        color_depth: Some(eff.color_depth),
        remote_scale_percent: eff.remote_scale_percent,
        smart_sizing: Some(eff.smart_sizing),
        clipboard: Some(eff.clipboard),
        prompt_for_credentials: Some(eff.prompt_for_credentials),
        gateway: Some(eff.gateway),
        ..conn.settings.clone()
    };
    out
}

/// State of the edit window.
struct EditApp {
    form: ConnectionForm,
    defaults: ResolvedSettings,
    theme: ferrolink_core::store::Theme,
    original: RdpFile,
    rdp_path: PathBuf,
    /// Import warnings from reading the file, shown as an inline bar.
    warnings: Vec<String>,
    /// Last failure (save or start), shown as an inline bar.
    error: Option<String>,
    exe: PathBuf,
    config_dir: Option<PathBuf>,
}

impl eframe::App for EditApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.warnings.is_empty() || self.error.is_some() {
            Panel::top("edit-notices").show(ui, |ui| self.notices(ui));
        }
        CentralPanel::default().show(ui, |_ui| {});
        if let Some(outcome) = self.form.show(&ctx, &self.defaults) {
            self.finish(outcome, &ctx);
        }
    }
}

impl EditApp {
    fn notices(&self, ui: &mut Ui) {
        if !self.warnings.is_empty() {
            inline_bar(ui, BarKind::Warning, &self.warnings.join("; "), &[]);
        }
        if let Some(error) = &self.error {
            inline_bar(ui, BarKind::Error, error, &[]);
        }
    }

    /// Acts on the form's choice. Cancel closes; a failed save reopens the form with the error.
    fn finish(&mut self, outcome: FormOutcome, ctx: &Context) {
        let (conn, connect) = match outcome {
            FormOutcome::Cancel => return ctx.send_viewport_cmd(ViewportCommand::Close),
            FormOutcome::Save(conn) => (conn, false),
            FormOutcome::SaveAndConnect(conn) => (conn, true),
        };
        let result = self.save(&conn).and_then(|()| {
            if connect {
                spawn_session(&self.exe, &self.rdp_path, self.config_dir.as_deref())
                    .context("could not start the session")?;
            }
            Ok(())
        });
        match result {
            Ok(()) => ctx.send_viewport_cmd(ViewportCommand::Close),
            Err(err) => {
                self.error = Some(format!("{err:#}"));
                self.form.open = true;
            }
        }
    }

    fn save(&self, conn: &Connection) -> anyhow::Result<()> {
        let effective = with_effective_settings(conn, &self.defaults);
        apply_form_to_rdp(&self.original, &effective)
            .write(&self.rdp_path)
            .with_context(|| format!("could not save {}", self.rdp_path.display()))
    }
}

/// Starts `exe <rdp file> [--config <dir>]` without a shell. The child is waited for in a
/// background thread, as the launcher does.
fn spawn_session(exe: &Path, rdp_path: &Path, config: Option<&Path>) -> std::io::Result<()> {
    let mut args: Vec<OsString> = vec![rdp_path.as_os_str().to_owned()];
    if let Some(dir) = config {
        args.push("--config".into());
        args.push(dir.as_os_str().to_owned());
    }
    let mut child = Command::new(exe)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

fn file_label(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrolink_core::model::DisplayMode;

    #[test]
    fn edit_roundtrip_preserves_unknown_keys() {
        let text = "full address:s:srv.example.com\r\n\
            username:s:CORP\\alice\r\n\
            authentication level:i:2\r\n\
            enablecredsspsupport:i:1\r\n\
            negotiate security layer:i:1\r\n\
            vendor custom:s:keep me\r\n\
            signature:s:AAAA\r\n\
            signscope:s:Full Address\r\n";
        let original = RdpFile::parse(text.as_bytes()).unwrap();
        let mut conn = to_connection(&original).unwrap().connection;
        conn.settings.port = Some(3390);

        let saved = apply_form_to_rdp(&original, &conn);
        assert_eq!(saved.get("full address"), Some("srv.example.com:3390"));
        assert_eq!(saved.get("authentication level"), Some("2"));
        assert_eq!(saved.get("enablecredsspsupport"), Some("1"));
        assert_eq!(saved.get("negotiate security layer"), Some("1"));
        assert_eq!(saved.get("vendor custom"), Some("keep me"));
        assert_eq!(saved.get("signature"), None);
        assert_eq!(saved.get("signscope"), None);

        // A connection without the extras still keeps the file's unknown keys.
        let mut bare = conn.clone();
        bare.extra_rdp.clear();
        let saved_bare = apply_form_to_rdp(&original, &bare);
        assert_eq!(saved_bare.get("vendor custom"), Some("keep me"));

        // Reading the saved file back gives the same port and unknown keys.
        let back = to_connection(&saved).unwrap().connection;
        assert_eq!(back.settings.port, Some(3390));
        assert_eq!(
            back.extra_rdp.get("vendor custom:s").map(String::as_str),
            Some("keep me")
        );
        assert_eq!(
            back.extra_rdp
                .get("authentication level:i")
                .map(String::as_str),
            Some("2")
        );
    }

    #[test]
    fn explicit_settings_take_the_store_defaults() {
        let mut defaults = ResolvedSettings::microsoft_rdp_direct();
        defaults.display = DisplayMode::Fullscreen;
        let conn = Connection::new("srv.example.com");
        let explicit = with_effective_settings(&conn, &defaults);
        assert_eq!(explicit.settings.display, Some(DisplayMode::Fullscreen));
        assert_eq!(explicit.settings.port, Some(3389));
    }
}
