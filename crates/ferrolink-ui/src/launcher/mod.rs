//! Owned by T-024: the launcher window (easy mode).
//!
//! `run` opens one eframe window. `app` holds the state and the frame loop; `action_bar` is the
//! top row with New Connection, Credentials and Settings; `status_bar` the bottom row; `quick` is
//! the quick connect field, `lists` the favorites and recents, `actions` runs what the user asks
//! for, `shortcuts` reads the keyboard, `spawn` builds the session command lines and starts the
//! session processes, `ssh_terminal`
//! opens SSH in the platform's terminal, `secrets` deletes saved passwords off the UI thread, `credential_jobs`
//! saves and removes credential passwords off the UI thread, `time` formats
//! the recent times, `tree` draws the folders and connections, and `folder_question` asks how
//! to delete a folder with contents.

mod action_bar;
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
mod ssh_terminal;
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

/// Headless frames for the launcher tests: egui runs with accessibility on, so a test can find
/// widgets by their names and read their bounds, and can click them.
#[cfg(test)]
mod test_support {
    use egui::accesskit::{self, Node, NodeId, Rect};
    use egui::{Context, Event, RawInput, Ui, Vec2};

    /// What one frame reports: every node, and the node with keyboard focus.
    pub(super) struct Shown {
        pub nodes: Vec<(NodeId, Node)>,
        pub focus: Option<NodeId>,
    }

    /// A context with accessibility on and the light theme, as the window has it.
    pub(super) fn accessible_context() -> Context {
        let ctx = Context::default();
        ctx.enable_accesskit();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        ctx
    }

    /// One frame of `add` in a window of `size` with `events`.
    pub(super) fn frame(
        ctx: &Context,
        size: Vec2,
        events: Vec<Event>,
        add: &mut dyn FnMut(&mut Ui),
    ) -> Shown {
        let input = RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| add(ui));
        output.textures_delta.clear();
        match output.platform_output.accesskit_update {
            Some(update) => Shown {
                nodes: update.nodes,
                focus: Some(update.focus),
            },
            None => Shown {
                nodes: Vec::new(),
                focus: None,
            },
        }
    }

    /// Two frames without input: the second one has every widget laid out and reports it.
    pub(super) fn settle(ctx: &Context, size: Vec2, add: &mut dyn FnMut(&mut Ui)) -> Shown {
        frame(ctx, size, Vec::new(), add);
        frame(ctx, size, Vec::new(), add)
    }

    /// The node whose name (or, for text, value) is `name`.
    pub(super) fn find(nodes: &[(NodeId, Node)], name: &str) -> Option<NodeId> {
        nodes
            .iter()
            .find(|(_, n)| n.label() == Some(name) || n.value() == Some(name))
            .map(|(id, _)| *id)
    }

    /// Bounds of a node, in window points.
    pub(super) fn bounds_of(nodes: &[(NodeId, Node)], id: NodeId) -> Option<Rect> {
        nodes
            .iter()
            .find(|(node, _)| *node == id)
            .and_then(|(_, n)| n.bounds())
    }

    /// Bounds of the node named `name`; panics when there is no such node.
    pub(super) fn bounds(nodes: &[(NodeId, Node)], name: &str) -> Rect {
        let Some(id) = find(nodes, name) else {
            panic!("no widget named {name:?}");
        };
        bounds_of(nodes, id).unwrap_or_else(|| panic!("no bounds for {name:?}"))
    }

    /// The click an assistive tool sends to `node`.
    pub(super) fn click(node: NodeId) -> Event {
        Event::AccessKitActionRequest(accesskit::ActionRequest {
            action: accesskit::Action::Click,
            target_node: node,
            target_tree: accesskit::TreeId::ROOT,
            data: None,
        })
    }
}
