//! Painted parts of the "All connections" tree: the disclosure chevron, the folder and computer
//! icons, the indent guide lines and the hover highlight of a row.
//!
//! Everything is drawn with the painter in the theme colours, so no font has to carry the
//! shapes. The slots are fixed widths: a connection's icon sits under the icon of a folder at
//! the same depth, because both start after one chevron slot.

use egui::{pos2, vec2, CornerRadius, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui};

use crate::theme::{mix, palette};

/// Width of one indent level, and of the chevron slot that sits at the start of each row.
pub const SLOT: f32 = 20.0;
/// Width of the icon slot after the chevron (folder icon, or computer icon of a connection).
pub const ICON_SLOT: f32 = 22.0;
/// Deepest level that is indented; deeper rows keep this indent so that they stay in the window.
pub const MAX_LEVELS: usize = 8;

/// Left edge of the content of a row at `depth`.
pub fn indent(depth: usize) -> f32 {
    depth.min(MAX_LEVELS) as f32 * SLOT
}

/// Centre of the chevron slot of the folders at `level`, as an x offset from the row's left edge.
fn guide_x(row: Rect, level: usize) -> f32 {
    row.min.x + indent(level) + SLOT / 2.0
}

/// Paints the hover highlight of a whole row, then the indent guides of the row at `depth`.
/// Call before the row's widgets, so that the widgets draw on top.
pub fn paint_row(ui: &Ui, row: Rect, depth: usize) {
    let p = palette(ui.visuals().dark_mode);
    let painter = ui.painter();
    if ui.rect_contains_pointer(row) {
        painter.rect_filled(row, CornerRadius::same(4), mix(p.text, p.surface, 8));
    }
    if depth == 0 {
        return;
    }
    let stroke = Stroke::new(1.0, p.border);
    // A full-height line for every folder above the row: the children of a folder are then
    // joined by one line from row to row.
    for level in 0..depth {
        let x = guide_x(row, level);
        painter.line_segment([pos2(x, row.min.y), pos2(x, row.max.y)], stroke);
    }
    // The elbow from the parent's line to the row itself, at the middle of the row.
    let x = guide_x(row, depth - 1);
    let y = row.center().y;
    let end = row.min.x + indent(depth) + SLOT - 2.0;
    painter.line_segment([pos2(x, y), pos2(end, y)], stroke);
}

/// The two ways to connect that each connection row offers as an icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Via {
    /// The remote desktop.
    Screen,
    /// A command line over SSH.
    Console,
}

/// A square button with a painted monitor or terminal, named and explained by `label`.
pub fn connect_button(ui: &mut Ui, via: Via, label: &str) -> Response {
    let side = ui.spacing().interact_size.y;
    let (rect, response) = ui.allocate_exact_size(vec2(side, side), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    let visuals = ui.style().interact(&response);
    let painter = ui.painter();
    painter.rect(
        rect,
        visuals.corner_radius,
        visuals.weak_bg_fill,
        visuals.bg_stroke,
        StrokeKind::Inside,
    );
    if response.has_focus() {
        painter.rect_stroke(
            rect,
            visuals.corner_radius,
            ui.visuals().selection.stroke,
            StrokeKind::Inside,
        );
    }
    let stroke = Stroke::new(1.3, palette(ui.visuals().dark_mode).text);
    let c = rect.center();
    let line = |a: Pos2, b: Pos2| painter.line_segment([a, b], stroke);
    let frame = |r: Rect| {
        painter.rect_stroke(r, CornerRadius::same(2), stroke, StrokeKind::Middle);
    };
    match via {
        Via::Screen => {
            frame(Rect::from_center_size(c - vec2(0.0, 1.5), vec2(14.0, 9.0)));
            line(c + vec2(0.0, 3.0), c + vec2(0.0, 6.0));
            line(c + vec2(-4.0, 6.0), c + vec2(4.0, 6.0));
        }
        Via::Console => {
            frame(Rect::from_center_size(c, vec2(15.0, 12.0)));
            line(c + vec2(-4.5, -3.0), c + vec2(-1.5, 0.0));
            line(c + vec2(-1.5, 0.0), c + vec2(-4.5, 3.0));
            line(c + vec2(0.5, 3.0), c + vec2(4.5, 3.0));
        }
    }
    response.on_hover_text(label)
}

/// Disclosure chevron of a folder: a click target as wide as its slot and as high as the row.
/// It points right when closed and down when open. It is not in the Tab order; the folder
/// name is.
pub fn chevron(ui: &mut Ui, expanded: bool, height: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(SLOT, height), Sense::CLICK);
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let colour = palette(ui.visuals().dark_mode).text;
    let c = rect.center();
    let points: Vec<Pos2> = if expanded {
        vec![
            pos2(c.x - 4.0, c.y - 2.0),
            pos2(c.x, c.y + 2.0),
            pos2(c.x + 4.0, c.y - 2.0),
        ]
    } else {
        vec![
            pos2(c.x - 2.0, c.y - 4.0),
            pos2(c.x + 2.0, c.y),
            pos2(c.x - 2.0, c.y + 4.0),
        ]
    };
    ui.painter().line(points, Stroke::new(1.5, colour));
    response
}

/// Folder icon in the icon slot: a closed folder, or an open one with its front panel lifted.
pub fn folder_icon(ui: &mut Ui, open: bool, height: f32) {
    let (slot, _) = ui.allocate_exact_size(vec2(ICON_SLOT, height), Sense::hover());
    let p = palette(ui.visuals().dark_mode);
    let icon = Rect::from_center_size(slot.center(), vec2(16.0, 12.0));
    let painter = ui.painter();
    let radius = CornerRadius::same(2);
    let tab = Rect::from_min_max(icon.min, pos2(icon.min.x + 7.0, icon.min.y + 3.0));
    let back = Rect::from_min_max(pos2(icon.min.x, icon.min.y + 2.0), icon.max);
    let back_fill = mix(p.accent, p.surface, 45);
    painter.rect_filled(tab, CornerRadius::same(1), back_fill);
    painter.rect_filled(back, radius, back_fill);
    painter.rect_stroke(back, radius, Stroke::new(1.0, p.accent), StrokeKind::Inside);
    if open {
        let front = Rect::from_min_max(pos2(icon.min.x + 2.0, icon.min.y + 5.0), icon.max);
        let front_fill = mix(p.accent, p.surface, 20);
        painter.rect_filled(front, radius, front_fill);
        painter.rect_stroke(
            front,
            radius,
            Stroke::new(1.0, p.accent),
            StrokeKind::Inside,
        );
    }
}

/// Computer icon in the icon slot: a screen on a short stand.
pub fn computer_icon(ui: &mut Ui, height: f32) {
    let (slot, _) = ui.allocate_exact_size(vec2(ICON_SLOT, height), Sense::hover());
    let p = palette(ui.visuals().dark_mode);
    let c = slot.center();
    let screen = Rect::from_center_size(pos2(c.x, c.y - 2.0), vec2(15.0, 10.0));
    let painter = ui.painter();
    painter.rect_filled(screen, CornerRadius::same(2), mix(p.accent, p.surface, 30));
    painter.rect_stroke(
        screen,
        CornerRadius::same(2),
        Stroke::new(1.0, p.accent),
        StrokeKind::Inside,
    );
    let stroke = Stroke::new(1.5, p.accent);
    let foot = screen.max.y;
    painter.line_segment([pos2(c.x, foot), pos2(c.x, foot + 2.0)], stroke);
    painter.line_segment(
        [pos2(c.x - 3.5, foot + 2.0), pos2(c.x + 3.5, foot + 2.0)],
        stroke,
    );
}

/// Leading part of a connection row in the tree: an empty chevron slot, then the computer icon
/// in the icon slot, which lines up under the folder icon of the same depth. The two slots sit
/// without the gap of the row, so that the icon positions are exact.
pub fn connection_lead(ui: &mut Ui, height: f32) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.allocate_exact_size(vec2(SLOT, height), Sense::hover());
        computer_icon(ui, height);
    });
}
