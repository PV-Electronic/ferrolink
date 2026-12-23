//! Owned by T-024: the launcher window (easy mode).
//!
//! `run` opens one eframe window. `app` holds the state and the frame loop; `quick` is the
//! quick connect field, `lists` the favorites and recents, `actions` runs what the user asks
//! for, `shortcuts` reads the keyboard, `spawn` builds the session command lines and starts the
//! session processes, `secrets` deletes saved passwords off the UI thread, `credential_jobs`
//! saves and removes credential passwords off the UI thread, `time` formats
//! the recent times, `tree` draws the folders and connections, and `folder_question` asks how
//! to delete a folder with contents.

mod actions;
mod app;
pub(crate) mod credential_jobs;
mod folder_question;
mod import;
mod lists;
mod quick;
pub(crate) mod secrets;
mod shortcuts;
mod spawn;
mod status_bar;
mod time;
mod tree;
mod tree_paint;

use std::sync::{Arc, OnceLock};

use egui::ViewportBuilder;

use crate::api::LauncherDeps;

/// Runs the launcher window; blocks until it is closed.
pub fn run(deps: LauncherDeps) -> anyhow::Result<()> {
    let LauncherDeps {
        store,
        secrets,
        exe,
    } = deps;
    // Filled by the window creator. The OS open-files handler uses it to wake the window.
    let context: Arc<OnceLock<egui::Context>> = Arc::new(OnceLock::new());
    let wake = Arc::clone(&context);
    crate::os_integration::install_open_handler(move || {
        if let Some(ctx) = wake.get() {
            ctx.request_repaint();
        }
    });
    // Without an icon of its own, eframe shows the egui logo.
    let icon = eframe::icon_data::from_png_bytes(crate::icons::APP_PNG)?;
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_icon(Arc::new(icon))
            .with_title(concat!("FerroLink ", env!("CARGO_PKG_VERSION")))
            .with_inner_size([820.0, 640.0])
            .with_min_inner_size([600.0, 500.0]),
        ..Default::default()
    };
    eframe::run_native(
        "FerroLink",
        options,
        Box::new(move |cc| {
            let _ = context.set(cc.egui_ctx.clone());
            let menu_wake = cc.egui_ctx.clone();
            crate::platform::install_menu(move || menu_wake.request_repaint());
            Ok(Box::new(app::Launcher::new(
                &cc.egui_ctx,
                store,
                exe,
                secrets,
            )))
        }),
    )?;
    Ok(())
}
