//! Session toolbar: security badge, round-trip time and the session actions.
//! In full screen it hides itself until the pointer reaches the top edge, and hides again
//! `HIDE_DELAY_SECS` after the pointer leaves it. `show` reads the time and the pointer from
//! the egui context; the rule itself is `Toolbar::update_visibility`, which takes the time as
//! an argument so that it can be tested.

use std::time::Duration;

use egui::{
    Align2, Area, Context, CornerRadius, Frame, Id, Margin, Order, Pos2, Rect, Response, Stroke, Ui,
};
use ferrolink_core::store::PanelState;
use ferrolink_session::api::SecurityInfo;
use ferrolink_transport::TlsInfo;

use crate::theme::{metrics, palette, Platform};
use crate::widgets::{badge, muted_label, BadgeKind};

/// Pointer distance from the top edge, in points, that reveals the toolbar in full screen.
pub const REVEAL_EDGE: f32 = 4.0;
/// Seconds the toolbar stays visible after the pointer leaves it in full screen.
pub const HIDE_DELAY_SECS: f64 = 1.5;

/// Distance of the panel from the top of the window until the user drags it (the owner's choice).
const TOOLBAR_TOP: f32 = 50.0;
/// Points of the panel that must stay inside the window, so that it can always be dragged back.
const PANEL_REACH: f32 = 40.0;
/// Hover text of the smart sizing button when it cannot change the picture.
pub const SMART_UNAVAILABLE: &str =
    "Not available: this server cannot change the screen size, or the connection uses a fixed size";
/// Hover text of the zoom buttons when the server cannot change the screen size.
pub const ZOOM_UNAVAILABLE: &str = "Not available: this server cannot change the screen size";

/// What the toolbar shows. Built by the session controller for every frame.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolbarInfo {
    /// Security of the session; `None` until connected.
    pub security: Option<SecurityInfo>,
    /// Latest round-trip time, if the server reported one.
    pub rtt: Option<Duration>,
    /// Whether the clipboard is shared with the remote computer.
    pub clipboard_on: bool,
    /// Whether the window is in full screen (enables auto-hide).
    pub fullscreen: bool,
    /// Whether smart sizing (scale the remote image to the window) is on.
    pub smart_sizing: bool,
    /// Display scale in percent, shown next to the zoom buttons.
    pub scale_percent: u16,
    /// Whether smart sizing can change the picture (the server resizes and the size is not fixed).
    pub smart_available: bool,
    /// Whether the zoom buttons work (the server can change the screen size).
    pub zoom_available: bool,
    /// VNC session: no Ctrl+Alt+Del, no smart-sizing switch and no zoom; the badge says
    /// "Not encrypted".
    pub vnc: bool,
}

/// An action the user chose in the toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolbarAction {
    /// Send Ctrl+Alt+Del to the remote computer.
    CtrlAltDel,
    /// Turn clipboard sharing on or off.
    ToggleClipboard,
    /// Enter or leave full screen.
    ToggleFullscreen,
    /// Turn smart sizing on or off.
    ToggleSmartSizing,
    /// Increase the display scale.
    ScaleUp,
    /// Decrease the display scale.
    ScaleDown,
    /// End the session.
    Disconnect,
    /// Open the security details.
    ShowSecurityDetails,
}

/// The session toolbar and its auto-hide state.
#[derive(Debug, Clone)]
pub struct Toolbar {
    /// Whether the toolbar is drawn this frame.
    pub visible: bool,
    /// Whether the user hid the panel with the corner button.
    pub panel_hidden: bool,
    /// Time at which the toolbar hides, while the pointer is away from it in full screen.
    hide_at: Option<f64>,
    /// Where the toolbar was drawn last frame, to tell whether the pointer is over it.
    last_rect: Option<Rect>,
    /// Where the panel is, as `PanelState::pos` (x fraction of the window, y in points).
    /// Set from the stored state, then from the last frame the panel was drawn.
    pos: Option<(f32, f32)>,
    /// Set when the user toggled the panel or ended a drag; read by `take_save_request`.
    save_requested: bool,
    /// Fixed ids, so egui remembers where the user dragged the panel.
    panel_id: Id,
    toggle_id: Id,
}

impl Default for Toolbar {
    fn default() -> Self {
        Self {
            visible: true,
            panel_hidden: false,
            hide_at: None,
            last_rect: None,
            pos: None,
            save_requested: false,
            panel_id: Id::unique("ferrolink-session-toolbar"),
            toggle_id: Id::unique("ferrolink-session-panel-toggle"),
        }
    }
}

impl Toolbar {
    /// Draws the toolbar for this frame and returns the action clicked, if any.
    pub fn show(&mut self, ctx: &Context, info: &ToolbarInfo) -> Option<ToolbarAction> {
        let now = ctx.input(|i| i.time);
        let pointer = ctx.input(|i| i.pointer.hover_pos());
        let near = pointer.is_some_and(|p| self.pointer_near(p));
        self.update_visibility(now, near, info.fullscreen);
        if !self.visible {
            self.last_rect = None;
            return None;
        }
        // macOS has the button in the window's title bar.
        if !cfg!(target_os = "macos") {
            self.toggle_button(ctx);
        }
        if self.panel_hidden {
            self.last_rect = None;
            return None;
        }
        let mut action = None;
        let rect = ctx.content_rect();
        let (width, height) = (rect.width(), rect.height());
        let start = self.pos.map_or(Pos2::new(width / 2.0, TOOLBAR_TOP), |pos| {
            panel_pixels(pos, (width, height))
        });
        let area = Area::new(self.panel_id)
            .pivot(Align2::CENTER_TOP)
            .default_pos(start)
            .movable(true)
            .order(Order::Foreground)
            .show(ctx, |ui| {
                let p = palette(ui.visuals().dark_mode);
                let m = metrics(Platform::current());
                Frame::new()
                    .fill(p.surface)
                    .stroke(Stroke::new(1.0, p.border))
                    .corner_radius(CornerRadius::same(m.overlay_radius))
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| action = toolbar_row(ui, info));
                    });
            });
        self.last_rect = Some(area.response.rect);
        self.pos = Some(fraction_of(area.response.rect.center_top(), width));
        if area.response.drag_stopped() {
            self.save_requested = true;
        }
        action
    }

    /// Starts from the stored state: the hidden flag, and the position if it is usable.
    pub fn restore(&mut self, state: PanelState) {
        self.panel_hidden = state.hidden;
        self.pos = sanitize_pos(state.pos);
    }

    /// The state to store: the hidden flag and the last known position.
    pub fn panel_state(&self) -> PanelState {
        PanelState {
            hidden: self.panel_hidden,
            pos: self.pos,
        }
    }

    /// Shows or hides the action panel and asks for the new state to be saved.
    pub fn toggle_panel(&mut self) {
        self.panel_hidden = !self.panel_hidden;
        self.save_requested = true;
    }

    /// Whether the user changed the panel since the last call (a toggle or the end of a drag).
    pub fn take_save_request(&mut self) -> bool {
        std::mem::take(&mut self.save_requested)
    }

    /// The small button in the top right corner that hides or shows the action panel.
    fn toggle_button(&mut self, ctx: &Context) {
        let label = toggle_label(self.panel_hidden);
        let clicked = Area::new(self.toggle_id)
            .anchor(Align2::RIGHT_TOP, egui::vec2(-6.0, 6.0))
            .order(Order::Foreground)
            .show(ctx, |ui| {
                ui.add(
                    egui::Button::new(label)
                        .small()
                        .wrap_mode(egui::TextWrapMode::Extend),
                )
                .clicked()
            })
            .inner;
        if clicked {
            self.toggle_panel();
        }
    }

    /// Whether the pointer at `p` counts as "on the toolbar": at the top edge, or over the
    /// toolbar as drawn last frame.
    fn pointer_near(&self, p: Pos2) -> bool {
        p.y <= REVEAL_EDGE || self.last_rect.is_some_and(|r| r.contains(p))
    }

    /// Applies the auto-hide rule for one frame. Outside full screen the toolbar is always
    /// visible. In full screen it hides `HIDE_DELAY_SECS` after the pointer was last near it.
    pub fn update_visibility(&mut self, now: f64, pointer_near: bool, fullscreen: bool) {
        if !fullscreen || pointer_near {
            self.visible = true;
            self.hide_at = None;
            return;
        }
        let hide_at = *self.hide_at.get_or_insert(now + HIDE_DELAY_SECS);
        if now >= hide_at {
            self.visible = false;
        }
    }
}

/// One row of toolbar widgets, left to right.
fn toolbar_row(ui: &mut Ui, info: &ToolbarInfo) -> Option<ToolbarAction> {
    let mut action = None;
    drag_grip(ui);
    if let Some(security) = &info.security {
        // The title bar names the security, but full screen has no title bar.
        if info.fullscreen {
            let (text, kind) = if info.vnc {
                vnc_badge()
            } else {
                security_badge(security)
            };
            badge(ui, &text, kind);
        }
        // macOS has this button in the title bar, which full screen does not show.
        if info.fullscreen || !cfg!(target_os = "macos") {
            let details = ui.button("Security details");
            pick(&mut action, details, ToolbarAction::ShowSecurityDetails);
        }
    }
    if let Some(rtt) = info.rtt {
        muted_label(ui, &format!("RTT {} ms", rtt.as_millis()));
    }
    if !info.vnc {
        let cad = ui.button("Ctrl+Alt+Del");
        pick(&mut action, cad, ToolbarAction::CtrlAltDel);
    }
    let clipboard = if info.clipboard_on {
        "Clipboard: on"
    } else {
        "Clipboard: off"
    };
    let response = ui.button(clipboard);
    pick(&mut action, response, ToolbarAction::ToggleClipboard);
    if !info.vnc {
        let smart = if info.smart_sizing {
            "Smart sizing: on"
        } else {
            "Smart sizing: off"
        };
        let response = ui
            .add_enabled(info.smart_available, egui::Button::new(smart))
            .on_disabled_hover_text(SMART_UNAVAILABLE);
        pick(&mut action, response, ToolbarAction::ToggleSmartSizing);
    }
    let screen = if info.fullscreen {
        "Exit full screen"
    } else {
        "Full screen"
    };
    let response = ui.button(screen);
    pick(&mut action, response, ToolbarAction::ToggleFullscreen);
    let zoom = |ui: &mut Ui, text: &str| {
        ui.add_enabled(info.zoom_available, egui::Button::new(text))
            .on_disabled_hover_text(ZOOM_UNAVAILABLE)
    };
    if !info.vnc {
        let response = zoom(ui, "Zoom out");
        pick(&mut action, response, ToolbarAction::ScaleDown);
        muted_label(ui, &format!("{} %", info.scale_percent));
        let response = zoom(ui, "Zoom in");
        pick(&mut action, response, ToolbarAction::ScaleUp);
    }
    let response = ui.button("Disconnect");
    pick(&mut action, response, ToolbarAction::Disconnect);
    action
}

/// The usable part of a stored position: `None` when a coordinate is not finite, x clamped to
/// the window width (0 to 1).
pub fn sanitize_pos(pos: Option<(f32, f32)>) -> Option<(f32, f32)> {
    let (x, y) = pos?;
    if !x.is_finite() || !y.is_finite() {
        return None;
    }
    Some((x.clamp(0.0, 1.0), y))
}

/// Keeps the top of the panel between the window's top edge and a point where the panel can
/// still be grabbed, also in a window shorter than `PANEL_REACH`.
pub fn clamp_panel_y(y: f32, window_height: f32) -> f32 {
    y.clamp(0.0, (window_height - PANEL_REACH).max(0.0))
}

/// Where the top centre of the panel is drawn, for a stored position and the window size.
pub fn panel_pixels(pos: (f32, f32), window: (f32, f32)) -> Pos2 {
    Pos2::new(
        pos.0.clamp(0.0, 1.0) * window.0,
        clamp_panel_y(pos.1, window.1),
    )
}

/// The stored form of a point: x as a fraction of the window width, y unchanged.
fn fraction_of(pos: Pos2, window_width: f32) -> (f32, f32) {
    let x = if window_width > 0.0 {
        (pos.x / window_width).clamp(0.0, 1.0)
    } else {
        0.5
    };
    (x, pos.y)
}

/// The six dots that mark where to take hold of the panel. It does not take the pointer
/// itself: the drag goes to the movable area around it.
fn drag_grip(ui: &mut Ui) {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(22.0, 24.0), egui::Sense::hover());
    let color = ui.visuals().weak_text_color();
    for column in [-3.0, 3.0] {
        for row in [-6.0, 0.0, 6.0] {
            ui.painter()
                .circle_filled(rect.center() + egui::vec2(column, row), 1.6, color);
        }
    }
    response
        .on_hover_cursor(egui::CursorIcon::Grab)
        .on_hover_text("Drag to move");
}

/// Text of the corner button: what a click does.
pub fn toggle_label(panel_hidden: bool) -> &'static str {
    if panel_hidden {
        "Show action panel"
    } else {
        "Hide action panel"
    }
}

/// Records `value` when `response` was clicked this frame.
fn pick(action: &mut Option<ToolbarAction>, response: Response, value: ToolbarAction) {
    if response.clicked() {
        *action = Some(value);
    }
}

/// Badge text and colour for a session's security: the TLS version, and whether the key
/// exchange is post-quantum hybrid. Standard RDP Security is always shown as not secure.
pub fn security_badge(security: &SecurityInfo) -> (String, BadgeKind) {
    if security.legacy.is_some() {
        return ("Standard RDP security".to_owned(), BadgeKind::Warning);
    }
    tls_badge(&security.tls)
}

/// Badge text and colour for a VNC session: it is never encrypted and never shown as secure.
pub fn vnc_badge() -> (String, BadgeKind) {
    ("Not encrypted".to_owned(), BadgeKind::Warning)
}

/// Badge text and colour for a TLS session. Accepts both "TLSv1.3" (as rustls reports it) and
/// "TLS 1.3".
pub fn tls_badge(tls: &TlsInfo) -> (String, BadgeKind) {
    if tls.older {
        return ("TLS 1.2 · older encryption".to_owned(), BadgeKind::Warning);
    }
    let version = tls.version.trim();
    let number = version
        .strip_prefix("TLSv")
        .or_else(|| version.strip_prefix("TLS "))
        .unwrap_or(version);
    match number {
        "1.3" if tls.pq_hybrid => ("TLS 1.3 · PQ hybrid".to_owned(), BadgeKind::Good),
        "1.3" => ("TLS 1.3".to_owned(), BadgeKind::Neutral),
        "1.2" => ("TLS 1.2".to_owned(), BadgeKind::Warning),
        "" => ("TLS version unknown".to_owned(), BadgeKind::Warning),
        other => (format!("TLS {other}"), BadgeKind::Warning),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tls(version: &str, pq_hybrid: bool) -> TlsInfo {
        TlsInfo {
            older: false,
            version: version.to_owned(),
            cipher_suite: String::new(),
            kx_group: String::new(),
            pq_hybrid,
        }
    }

    #[test]
    fn badge_text_variants() {
        assert_eq!(
            tls_badge(&tls("TLSv1.3", true)),
            ("TLS 1.3 · PQ hybrid".to_owned(), BadgeKind::Good)
        );
        assert_eq!(
            tls_badge(&tls("TLS 1.3", true)),
            ("TLS 1.3 · PQ hybrid".to_owned(), BadgeKind::Good)
        );
        assert_eq!(
            tls_badge(&tls("TLSv1.3", false)),
            ("TLS 1.3".to_owned(), BadgeKind::Neutral)
        );
        assert_eq!(
            tls_badge(&tls("TLSv1.2", false)),
            ("TLS 1.2".to_owned(), BadgeKind::Warning)
        );
        assert_eq!(
            tls_badge(&tls("", false)),
            ("TLS version unknown".to_owned(), BadgeKind::Warning)
        );
        assert_eq!(
            tls_badge(&tls("TLSv1.1", false)),
            ("TLS 1.1".to_owned(), BadgeKind::Warning)
        );
    }

    #[test]
    fn toggle_label_says_what_a_click_does() {
        assert_eq!(toggle_label(false), "Hide action panel");
        assert_eq!(toggle_label(true), "Show action panel");
    }

    #[test]
    fn legacy_security_badge_is_warning() {
        let security = SecurityInfo {
            tls: tls("TLSv1.2", false),
            nla: false,
            auth: "NTLM".to_owned(),
            legacy: Some(ferrolink_transport::rdpsec::Info {
                method: 0,
                level: 0,
                x509: false,
                sent: 0,
                received: 0,
            }),
        };
        assert_eq!(
            security_badge(&security),
            ("Standard RDP security".to_owned(), BadgeKind::Warning)
        );
    }

    /// Full screen: visible for 1.5 s after the pointer leaves, then hidden; the pointer at the
    /// top edge shows it again at once. Outside full screen it is always visible.
    #[test]
    fn toolbar_autohide_timing() {
        let mut bar = Toolbar::default();
        bar.update_visibility(0.0, false, false);
        bar.update_visibility(100.0, false, false);
        assert!(bar.visible, "hidden outside full screen");

        bar.update_visibility(10.0, false, true);
        assert!(bar.visible, "hidden at once in full screen");
        bar.update_visibility(11.4, false, true);
        assert!(bar.visible, "hidden before 1.5 s");
        bar.update_visibility(11.5, false, true);
        assert!(!bar.visible, "still visible after 1.5 s");

        bar.update_visibility(12.0, true, true);
        assert!(bar.visible, "pointer at the top edge did not show it");

        bar.update_visibility(13.0, false, true);
        assert!(bar.visible);
        bar.update_visibility(14.4, false, true);
        assert!(bar.visible, "timer did not restart when the pointer left");
        bar.update_visibility(14.5, false, true);
        assert!(!bar.visible);

        bar.update_visibility(15.0, false, false);
        assert!(bar.visible, "still hidden after leaving full screen");
    }

    #[test]
    fn panel_state_round_trips_through_pixels() {
        let window = (1000.0, 600.0);
        let pixels = panel_pixels((0.25, 80.0), window);
        assert_eq!(pixels, Pos2::new(250.0, 80.0));
        assert_eq!(fraction_of(pixels, window.0), (0.25, 80.0));
        let mut bar = Toolbar::default();
        bar.restore(PanelState {
            hidden: true,
            pos: Some((0.25, 80.0)),
        });
        assert_eq!(
            bar.panel_state(),
            PanelState {
                hidden: true,
                pos: Some((0.25, 80.0)),
            }
        );
    }

    #[test]
    fn panel_position_is_clamped() {
        // x is a fraction of the width: anything outside 0 to 1 is pulled back.
        assert_eq!(panel_pixels((1.7, 10.0), (1000.0, 600.0)).x, 1000.0);
        assert_eq!(panel_pixels((-0.5, 10.0), (1000.0, 600.0)).x, 0.0);
        // y stays on the window, and the grip stays reachable.
        assert_eq!(panel_pixels((0.5, 900.0), (1000.0, 600.0)).y, 560.0);
        assert_eq!(panel_pixels((0.5, -5.0), (1000.0, 600.0)).y, 0.0);
        // A window shorter than the reach puts the panel at the top.
        assert_eq!(panel_pixels((0.5, 300.0), (1000.0, 30.0)).y, 0.0);
        assert_eq!(clamp_panel_y(12.0, 0.0), 0.0);
    }

    #[test]
    fn bad_stored_position_is_ignored() {
        assert_eq!(sanitize_pos(Some((f32::NAN, 10.0))), None);
        assert_eq!(sanitize_pos(Some((0.5, f32::INFINITY))), None);
        assert_eq!(sanitize_pos(Some((2.0, 10.0))), Some((1.0, 10.0)));
        assert_eq!(sanitize_pos(None), None);
        let mut bar = Toolbar::default();
        bar.restore(PanelState {
            hidden: true,
            pos: Some((f32::NAN, 10.0)),
        });
        // The hidden flag is kept; the position falls back to the default.
        assert_eq!(
            bar.panel_state(),
            PanelState {
                hidden: true,
                pos: None,
            }
        );
    }

    #[test]
    fn toggling_the_panel_asks_for_a_save_once() {
        let mut bar = Toolbar::default();
        bar.restore(PanelState::default());
        assert!(!bar.take_save_request(), "restoring is not a change");
        bar.update_visibility(0.0, false, true);
        assert!(!bar.take_save_request(), "auto-hide is not a change");
        bar.toggle_panel();
        assert!(bar.panel_hidden);
        assert!(bar.take_save_request());
        assert!(!bar.take_save_request(), "asked twice");
    }

    #[test]
    fn reveal_zone_is_top_four_points_or_toolbar() {
        let mut bar = Toolbar::default();
        assert!(bar.pointer_near(Pos2::new(300.0, 4.0)));
        assert!(!bar.pointer_near(Pos2::new(300.0, 4.5)));
        bar.last_rect = Some(Rect::from_min_max(
            Pos2::new(0.0, 0.0),
            Pos2::new(500.0, 40.0),
        ));
        assert!(bar.pointer_near(Pos2::new(300.0, 30.0)));
        assert!(!bar.pointer_near(Pos2::new(600.0, 30.0)));
    }
}
