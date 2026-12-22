//! Connection form: the dialog that creates or edits one connection.
//!
//! The rules (host parsing, name auto-fill, inheritance from the defaults) are pure functions
//! at the top of this file and are tested there. The widgets only call them. The field rows
//! are shared with the defaults page.

use std::net::Ipv6Addr;

use egui::{
    Align, Button, CollapsingHeader, ComboBox, Context, DragValue, Grid, Id, Key, Layout,
    Modifiers, TextEdit, Ui,
};
use ferrolink_core::display::PRESETS;
use ferrolink_core::model::{
    resolve, ClipboardMode, ColorDepth, Connection, ConnectionId, ConnectionSettings, DisplayMode,
    Gateway, PqPolicy, ResolvedSettings,
};

use crate::resolve::HostCheck;
use crate::session::keymap::{layout_name, LAYOUTS};
use crate::theme::{metrics, Platform};
use crate::widgets::{
    dialog, dialog_title, inline_bar, muted_label, primary_button, star_toggle, BarKind,
};

/// Shows the 16-bit colour option. Off until the Windows lab checks of spike S1 pass.
pub const SHOW_16BIT: bool = false;

/// Width of the dialog in points.
const DIALOG_WIDTH: f32 = 560.0;
/// Width of the label column, so the fields of all grids start at the same place.
const LABEL_WIDTH: f32 = 110.0;
/// Width of the display name field.
const NAME_WIDTH: f32 = 240.0;
/// Width of the text fields in points.
const FIELD_WIDTH: f32 = 260.0;

/// Widget ids of the text fields. Enter is only taken by the form while focus is on one of
/// them (or nowhere); see `enter_pressed`.
pub(crate) const HOST_FIELD: &str = "connection-host";
pub(crate) const NAME_FIELD: &str = "connection-name";
pub(crate) const USERNAME_FIELD: &str = "field-username";
pub(crate) const DOMAIN_FIELD: &str = "field-domain";
const TEXT_FIELDS: [&str; 4] = [HOST_FIELD, NAME_FIELD, USERNAME_FIELD, DOMAIN_FIELD];

/// Label of the legacy security switch.
pub(crate) const LEGACY_SWITCH: &str = "Allow old, insecure RDP security";

// ---------------------------------------------------------------------------------------------
// Host text: validation and the port split-off.
// ---------------------------------------------------------------------------------------------

/// Text of the Host field, split into host and optional port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostInput {
    /// Host name or IP address, without brackets or port.
    pub host: String,
    /// Port written after the host, if any.
    pub port: Option<u16>,
}

/// Checks the text of the Host field and splits off a port.
///
/// Accepts a host name, an IPv4 address, a bare IPv6 address, and an IPv6 address in brackets
/// with an optional `:port`. Returns a message for the user when the text is not valid.
pub fn parse_host(input: &str) -> Result<HostInput, String> {
    let text = input.trim();
    if text.is_empty() {
        return Err("enter a host name or IP address".to_owned());
    }
    if text.chars().any(char::is_whitespace) {
        return Err("host must not contain spaces".to_owned());
    }
    if let Some(rest) = text.strip_prefix('[') {
        return parse_bracketed(rest);
    }
    if text.parse::<Ipv6Addr>().is_ok() {
        return Ok(HostInput {
            host: text.to_owned(),
            port: None,
        });
    }
    let (host, port) = match text.rsplit_once(':') {
        Some((host, port)) => (host, Some(parse_port(port)?)),
        None => (text, None),
    };
    check_name(host)?;
    Ok(HostInput {
        host: host.to_owned(),
        port,
    })
}

/// Parses the text after the opening bracket of an IPv6 address, such as `fe80::1]:3390`.
fn parse_bracketed(rest: &str) -> Result<HostInput, String> {
    let Some((addr, tail)) = rest.split_once(']') else {
        return Err("ipv6 address needs a closing bracket".to_owned());
    };
    if addr.parse::<Ipv6Addr>().is_err() {
        return Err("not a valid ipv6 address".to_owned());
    }
    let port = match tail.strip_prefix(':') {
        Some(port) => Some(parse_port(port)?),
        None if tail.is_empty() => None,
        None => return Err("unexpected text after ipv6 address".to_owned()),
    };
    Ok(HostInput {
        host: addr.to_owned(),
        port,
    })
}

fn parse_port(text: &str) -> Result<u16, String> {
    match text.parse::<u16>() {
        Ok(port) if port != 0 => Ok(port),
        _ => Err("port must be a number from 1 to 65535".to_owned()),
    }
}

fn check_name(host: &str) -> Result<(), String> {
    if host.is_empty() {
        return Err("enter a host name or IP address".to_owned());
    }
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_');
    if host.chars().all(allowed) {
        Ok(())
    } else {
        Err("host name may only use letters, digits, '-', '.' and '_'".to_owned())
    }
}

/// Moves the host and any port from the Host text into the connection and the port value.
/// A port in the text replaces `port`; without one, `port` keeps its value.
pub fn take_host(conn: &mut Connection, port: &mut u16, text: &str) -> Result<(), String> {
    let parsed = parse_host(text)?;
    conn.host = parsed.host;
    if let Some(value) = parsed.port {
        *port = value;
    }
    Ok(())
}

/// The name a connection gets from its host text: the short host name, as `Connection::new`
/// picks it. Text that is not a valid host is used as it is.
pub fn auto_name(host_text: &str) -> String {
    let host = parse_host(host_text).map_or_else(|_| host_text.trim().to_owned(), |p| p.host);
    Connection::new(&host).name
}

/// Keeps the name equal to the short host name until the user has edited the name.
pub fn follow_host(conn: &mut Connection, name_edited: bool) {
    if !name_edited {
        conn.name = auto_name(&conn.host);
    }
}

// ---------------------------------------------------------------------------------------------
// Inheritance: a field equal to the inherited value is stored as `None`.
// ---------------------------------------------------------------------------------------------

/// A setting the form edits, one per row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// RDP port.
    Port,
    /// User name.
    Username,
    /// Domain.
    Domain,
    /// Admin session (`/admin`).
    AdminSession,
    /// Window size.
    Display,
    /// Colour depth.
    ColorDepth,
    /// Remote desktop scale.
    RemoteScale,
    /// Smart sizing.
    SmartSizing,
    /// Clipboard sharing.
    Clipboard,
    /// Prompt for credentials on connect.
    PromptForCredentials,
    /// Standard RDP Security (T-035).
    LegacySecurity,
    /// Keyboard layout of the remote session.
    KeyboardLayout,
}

/// Whether the effective value of `field` differs from the inherited one.
pub fn is_overridden(eff: &ResolvedSettings, inherited: &ResolvedSettings, field: Field) -> bool {
    match field {
        Field::Port => eff.port != inherited.port,
        Field::Username => eff.username != inherited.username,
        Field::Domain => eff.domain != inherited.domain,
        Field::AdminSession => eff.admin_session != inherited.admin_session,
        Field::Display => eff.display != inherited.display,
        Field::ColorDepth => eff.color_depth != inherited.color_depth,
        Field::RemoteScale => eff.remote_scale_percent != inherited.remote_scale_percent,
        Field::SmartSizing => eff.smart_sizing != inherited.smart_sizing,
        Field::Clipboard => eff.clipboard != inherited.clipboard,
        Field::PromptForCredentials => {
            eff.prompt_for_credentials != inherited.prompt_for_credentials
        }
        Field::LegacySecurity => eff.legacy_security != inherited.legacy_security,
        Field::KeyboardLayout => eff.keyboard_layout != inherited.keyboard_layout,
    }
}

/// Sets `field` back to the inherited value. The next `store_overrides` stores `None` for it.
pub fn reset_field(eff: &mut ResolvedSettings, inherited: &ResolvedSettings, field: Field) {
    match field {
        Field::Port => eff.port = inherited.port,
        Field::Username => eff.username.clone_from(&inherited.username),
        Field::Domain => eff.domain.clone_from(&inherited.domain),
        Field::AdminSession => eff.admin_session = inherited.admin_session,
        Field::Display => eff.display = inherited.display,
        Field::ColorDepth => eff.color_depth = inherited.color_depth,
        Field::RemoteScale => eff.remote_scale_percent = inherited.remote_scale_percent,
        Field::SmartSizing => eff.smart_sizing = inherited.smart_sizing,
        Field::Clipboard => eff.clipboard = inherited.clipboard,
        Field::PromptForCredentials => {
            eff.prompt_for_credentials = inherited.prompt_for_credentials;
        }
        Field::LegacySecurity => eff.legacy_security = inherited.legacy_security,
        Field::KeyboardLayout => eff.keyboard_layout = inherited.keyboard_layout,
    }
}

/// Writes the edited values as overrides. A value equal to the inherited one becomes `None`,
/// so the connection keeps following the defaults. Fields the form does not edit are not
/// touched.
pub fn store_overrides(
    eff: &ResolvedSettings,
    inherited: &ResolvedSettings,
    settings: &mut ConnectionSettings,
) {
    settings.port = override_of(&eff.port, &inherited.port);
    settings.username = override_of(&eff.username, &inherited.username).flatten();
    settings.domain = override_of(&eff.domain, &inherited.domain).flatten();
    settings.admin_session = override_of(&eff.admin_session, &inherited.admin_session);
    settings.display = override_of(&eff.display, &inherited.display);
    settings.color_depth = override_of(&eff.color_depth, &inherited.color_depth);
    settings.remote_scale_percent =
        override_of(&eff.remote_scale_percent, &inherited.remote_scale_percent).flatten();
    settings.smart_sizing = override_of(&eff.smart_sizing, &inherited.smart_sizing);
    settings.clipboard = override_of(&eff.clipboard, &inherited.clipboard);
    settings.prompt_for_credentials = override_of(
        &eff.prompt_for_credentials,
        &inherited.prompt_for_credentials,
    );
    settings.legacy_security = override_of(&eff.legacy_security, &inherited.legacy_security);
    settings.keyboard_layout =
        override_of(&eff.keyboard_layout, &inherited.keyboard_layout).flatten();
}

/// `Some(value)` when it differs from the inherited value, else `None`.
fn override_of<T: Clone + PartialEq>(value: &T, inherited: &T) -> Option<T> {
    (value != inherited).then(|| value.clone())
}

/// The effective values of a connection with these overrides on top of `defaults`.
pub(crate) fn resolve_settings(
    settings: &ConnectionSettings,
    defaults: &ResolvedSettings,
) -> ResolvedSettings {
    let mut conn = Connection::new("");
    conn.settings = settings.clone();
    resolve(&conn, &[], &[], defaults)
}

// ---------------------------------------------------------------------------------------------
// Labels of the choices.
// ---------------------------------------------------------------------------------------------

/// Text of a window size in the display drop-down.
pub(crate) fn display_label(mode: DisplayMode) -> String {
    match mode {
        DisplayMode::FitWindow => "Fit window".to_owned(),
        DisplayMode::Fullscreen => "Full screen".to_owned(),
        DisplayMode::Fixed { width, height } => format!("{width}×{height}"),
    }
}

fn color_label(depth: ColorDepth) -> &'static str {
    match depth {
        ColorDepth::Bpp32 => "32-bit",
        ColorDepth::Bpp16 => "16-bit (low bandwidth)",
    }
}

fn clipboard_label(mode: ClipboardMode) -> &'static str {
    match mode {
        ClipboardMode::Off => "Off",
        ClipboardMode::Text => "Text",
        ClipboardMode::TextAndFiles => "Text and files",
    }
}

fn scale_label(percent: Option<u16>) -> String {
    percent.map_or_else(|| "Follow system".to_owned(), |p| format!("{p} %"))
}

fn gateway_label(gateway: &Gateway) -> &'static str {
    match gateway {
        Gateway::Direct => "Direct",
        _ => "Configured",
    }
}

fn pq_label(policy: PqPolicy) -> &'static str {
    match policy {
        PqPolicy::Off => "Off",
        PqPolicy::Prefer => "Prefer",
        PqPolicy::Require => "Require",
    }
}

/// Text of a keyboard layout: its name, "Other" for an id that is not in the list, or
/// "Follow system" for `None`.
pub(crate) fn layout_label(layout: Option<u32>) -> String {
    match layout {
        None => "Follow system".to_owned(),
        Some(klid) => layout_name(klid)
            .map_or_else(|| format!("Other (0x{klid:08X})"), |name| name.to_owned()),
    }
}

/// The entries of the keyboard layout drop-down as (value, text). "Follow system" (`None`) is
/// offered only when nothing is inherited: a connection cannot store "follow system" on top
/// of an inherited layout. An id that is not in `LAYOUTS` stays selectable, so it survives.
pub(crate) fn layout_options(
    inherited: Option<u32>,
    current: Option<u32>,
) -> Vec<(Option<u32>, String)> {
    let mut options = Vec::new();
    if inherited.is_none() {
        options.push((None, layout_label(None)));
    }
    options.extend(
        LAYOUTS
            .iter()
            .map(|(klid, name)| (Some(*klid), (*name).to_owned())),
    );
    if let Some(klid) = current.filter(|klid| layout_name(*klid).is_none()) {
        options.push((Some(klid), layout_label(Some(klid))));
    }
    options
}

// ---------------------------------------------------------------------------------------------
// Field rows, shared with the defaults page.
// ---------------------------------------------------------------------------------------------

/// Where the inherited values come from, for the note under each field.
#[derive(Clone, Copy)]
pub(crate) struct Inherit<'a> {
    /// Name shown in "inherited from …". `None` hides the notes (the defaults page).
    pub source: Option<&'a str>,
    /// The values a field inherits when it is not overridden.
    pub from: &'a ResolvedSettings,
}

/// The rows of the main part of the form: user, domain, admin session, display, colour, scale.
pub(crate) fn main_rows(ui: &mut Ui, eff: &mut ResolvedSettings, inherit: Inherit<'_>) {
    text_row(
        ui,
        eff,
        inherit,
        Field::Username,
        "Username",
        USERNAME_FIELD,
        |eff| &mut eff.username,
    );
    text_row(
        ui,
        eff,
        inherit,
        Field::Domain,
        "Domain",
        DOMAIN_FIELD,
        |eff| &mut eff.domain,
    );
    grid_row(ui, eff, inherit, Field::AdminSession, "", |ui, eff| {
        ui.checkbox(&mut eff.admin_session, "Admin session (/admin)")
            .on_hover_text("Bypasses RDS licensing and session broker redirection");
    });
    grid_row(ui, eff, inherit, Field::Display, "Display", display_control);
    grid_row(
        ui,
        eff,
        inherit,
        Field::ColorDepth,
        "Color depth",
        color_control,
    );
    grid_row(
        ui,
        eff,
        inherit,
        Field::RemoteScale,
        "Remote scale",
        |ui, eff| {
            scale_control(ui, eff, inherit.from);
        },
    );
    grid_row(ui, eff, inherit, Field::SmartSizing, "", |ui, eff| {
        ui.checkbox(&mut eff.smart_sizing, "Smart sizing");
    });
}

/// The legacy security switch. It is per connection only, so the defaults page has none.
fn legacy_row(ui: &mut Ui, eff: &mut ResolvedSettings, inherit: Inherit<'_>) {
    grid_row(ui, eff, inherit, Field::LegacySecurity, "", |ui, eff| {
        ui.vertical(|ui| {
            let switch = ui.checkbox(&mut eff.legacy_security, LEGACY_SWITCH);
            record(ui, LEGACY_SWITCH, switch.id);
            muted_label(ui, "Unsafe. Ticked: connects without asking.");
        });
    });
}

/// The rows under "Advanced": port, clipboard, keyboard layout, credentials and the 1.0 rows.
/// `show_layout` is false for a .rdp file, which has no key for the layout.
pub(crate) fn advanced_rows(
    ui: &mut Ui,
    eff: &mut ResolvedSettings,
    inherit: Inherit<'_>,
    show_layout: bool,
) {
    grid_row(ui, eff, inherit, Field::Port, "Port", |ui, eff| {
        ui.add(DragValue::new(&mut eff.port).range(1..=65535));
    });
    if show_layout {
        grid_row(
            ui,
            eff,
            inherit,
            Field::KeyboardLayout,
            "Keyboard layout",
            |ui, eff| layout_control(ui, eff, inherit.from),
        );
    }
    grid_row(
        ui,
        eff,
        inherit,
        Field::Clipboard,
        "Clipboard",
        clipboard_control,
    );
    grid_row(
        ui,
        eff,
        inherit,
        Field::PromptForCredentials,
        "",
        |ui, eff| {
            ui.checkbox(&mut eff.prompt_for_credentials, "Prompt for credentials");
        },
    );
    later_row(ui, "Gateway", gateway_label(&eff.gateway));
    later_row(ui, "PQ policy", pq_label(eff.pq_policy));
}

/// One row of the form: label, control, and the inherited note.
fn grid_row(
    ui: &mut Ui,
    eff: &mut ResolvedSettings,
    inherit: Inherit<'_>,
    field: Field,
    label: &str,
    control: impl FnOnce(&mut Ui, &mut ResolvedSettings),
) {
    label_cell(ui, label);
    control(ui, eff);
    note(ui, eff, inherit, field);
    ui.end_row();
}

/// A label in the label column. Returns its id, to name the field after it.
fn label_cell(ui: &mut Ui, label: &str) -> Id {
    ui.horizontal(|ui| {
        ui.set_min_width(LABEL_WIDTH);
        ui.label(label).id
    })
    .inner
}

/// A row with a text field for an optional value, linked to its visible label.
fn text_row(
    ui: &mut Ui,
    eff: &mut ResolvedSettings,
    inherit: Inherit<'_>,
    field: Field,
    label: &str,
    id: &str,
    value: impl FnOnce(&mut ResolvedSettings) -> &mut Option<String>,
) {
    let label_id = label_cell(ui, label);
    text_option(ui, id, label_id, value(eff));
    note(ui, eff, inherit, field);
    ui.end_row();
}

/// The text under a field: "inherited from …", or a "reset" link when it is overridden.
fn note(ui: &mut Ui, eff: &mut ResolvedSettings, inherit: Inherit<'_>, field: Field) {
    let Some(source) = inherit.source else {
        return;
    };
    if is_overridden(eff, inherit.from, field) {
        if ui.link("reset").clicked() {
            reset_field(eff, inherit.from, field);
        }
    } else {
        muted_label(ui, &format!("inherited from {source}"));
    }
}

/// A row for a 1.0 feature: a disabled drop-down with the hint "Available in 1.0".
fn later_row(ui: &mut Ui, label: &str, selected: &str) {
    label_cell(ui, label);
    ui.add_enabled_ui(false, |ui| {
        ComboBox::from_id_salt(label)
            .selected_text(selected)
            .show_ui(ui, |_| {});
    });
    muted_label(ui, "Available in 1.0");
    ui.end_row();
}

/// A text field for an optional value: empty text means `None`. `id` names the field for focus
/// handling (see `enter_pressed`); `label` is the visible label it is linked to.
fn text_option(ui: &mut Ui, id: &str, label: egui::Id, value: &mut Option<String>) {
    let mut text = value.clone().unwrap_or_default();
    let response = ui
        .add(
            TextEdit::singleline(&mut text)
                .id(Id::unique(id))
                .desired_width(FIELD_WIDTH)
                .hint_text("inherited"),
        )
        .labelled_by(label);
    if response.changed() {
        *value = (!text.trim().is_empty()).then_some(text);
    }
}

fn display_control(ui: &mut Ui, eff: &mut ResolvedSettings) {
    ComboBox::from_id_salt("display")
        .selected_text(display_label(eff.display))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut eff.display, DisplayMode::FitWindow, "Fit window");
            ui.selectable_value(&mut eff.display, DisplayMode::Fullscreen, "Full screen");
            for (width, height) in PRESETS {
                let mode = DisplayMode::Fixed { width, height };
                ui.selectable_value(&mut eff.display, mode, display_label(mode));
            }
            let fixed = matches!(eff.display, DisplayMode::Fixed { .. });
            if ui.selectable_label(fixed, "Custom W×H").clicked() && !fixed {
                eff.display = DisplayMode::Fixed {
                    width: 1280,
                    height: 720,
                };
            }
        });
    if let DisplayMode::Fixed { width, height } = &mut eff.display {
        ui.horizontal(|ui| {
            ui.label("Width");
            ui.add(DragValue::new(width).range(200..=8192));
            ui.label("Height");
            ui.add(DragValue::new(height).range(200..=8192));
        });
    }
}

fn color_control(ui: &mut Ui, eff: &mut ResolvedSettings) {
    ComboBox::from_id_salt("color-depth")
        .selected_text(color_label(eff.color_depth))
        .show_ui(ui, |ui| {
            let high = ColorDepth::Bpp32;
            ui.selectable_value(&mut eff.color_depth, high, color_label(high));
            if SHOW_16BIT {
                let low = ColorDepth::Bpp16;
                ui.selectable_value(&mut eff.color_depth, low, color_label(low));
            }
        });
}

/// Offers "Follow system" only when the inherited value is also "Follow system": a connection
/// cannot store "follow system" on top of a fixed percentage (see the deviations note).
fn scale_control(ui: &mut Ui, eff: &mut ResolvedSettings, inherited: &ResolvedSettings) {
    ComboBox::from_id_salt("remote-scale")
        .selected_text(scale_label(eff.remote_scale_percent))
        .show_ui(ui, |ui| {
            if inherited.remote_scale_percent.is_none() {
                ui.selectable_value(&mut eff.remote_scale_percent, None, "Follow system");
            }
            for percent in (100..=200).step_by(25) {
                let value = Some(percent);
                ui.selectable_value(&mut eff.remote_scale_percent, value, scale_label(value));
            }
        });
}

/// The keyboard layout drop-down. Its hover text says what the layout does.
fn layout_control(ui: &mut Ui, eff: &mut ResolvedSettings, inherited: &ResolvedSettings) {
    let options = layout_options(inherited.keyboard_layout, eff.keyboard_layout);
    let response = ComboBox::from_id_salt("keyboard-layout")
        .selected_text(layout_label(eff.keyboard_layout))
        .show_ui(ui, |ui| {
            for (value, text) in options {
                ui.selectable_value(&mut eff.keyboard_layout, value, text);
            }
        })
        .response;
    record(ui, "Keyboard layout", response.id);
    response.on_hover_text("The keyboard layout the remote computer uses for this connection");
}

fn clipboard_control(ui: &mut Ui, eff: &mut ResolvedSettings) {
    ComboBox::from_id_salt("clipboard")
        .selected_text(clipboard_label(eff.clipboard))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut eff.clipboard, ClipboardMode::Off, "Off");
            ui.selectable_value(&mut eff.clipboard, ClipboardMode::Text, "Text");
        });
}

// ---------------------------------------------------------------------------------------------
// Dialog buttons.
// ---------------------------------------------------------------------------------------------

/// A button of a dialog's bottom row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DialogAction {
    /// Close without saving.
    Cancel,
    /// Save and close.
    Save,
    /// Save and start the session.
    SaveAndConnect,
}

impl DialogAction {
    fn label(self) -> &'static str {
        match self {
            Self::Cancel => "Cancel",
            Self::Save => "Save",
            Self::SaveAndConnect => "Save and connect",
        }
    }
}

/// The bottom row of a dialog, right-aligned, in the platform's order (see the UI guidelines).
/// `actions` are given in macOS and Linux order; Windows puts them in reverse. `primary` is
/// drawn filled. Returns the button clicked this frame.
pub(crate) fn dialog_buttons(
    ui: &mut Ui,
    actions: &[DialogAction],
    primary: DialogAction,
) -> Option<DialogAction> {
    let platform = Platform::current();
    let m = metrics(platform);
    let mut ordered = actions.to_vec();
    if platform == Platform::Windows {
        ordered.reverse();
    }
    let widths: Vec<f32> = ordered
        .iter()
        .map(|action| label_width(ui, action.label(), m.button_min_width))
        .collect();
    let gap = ui.spacing().item_spacing.x;
    let total = widths.iter().sum::<f32>() + gap * widths.len().saturating_sub(1) as f32;
    let row = egui::vec2(ui.available_width(), m.control_height);
    let mut clicked = None;
    ui.allocate_ui_with_layout(row, Layout::left_to_right(Align::Center), |ui| {
        ui.add_space((row.x - total).max(0.0));
        for (action, width) in ordered.into_iter().zip(widths) {
            let response = if action == primary {
                primary_button(ui, action.label())
            } else {
                ui.add(Button::new(action.label()).min_size(egui::vec2(width, 0.0)))
            };
            record(ui, action.label(), response.id);
            if response.clicked() {
                clicked = Some(action);
            }
        }
    });
    clicked
}

/// Width a button with this text needs, at least `min`.
fn label_width(ui: &Ui, text: &str, min: f32) -> f32 {
    let galley = egui::WidgetText::from(text).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Button,
    );
    (galley.size().x + 2.0 * ui.spacing().button_padding.x).max(min)
}

/// Whether the form should take Enter as "Save and connect", and consume it.
///
/// Enter belongs to the form only when nothing is focused or a text field is. When a button,
/// check box, drop-down or the Advanced header has focus, the key is left for that widget, so
/// Enter on Cancel cancels.
pub(crate) fn enter_pressed(ui: &Ui) -> bool {
    let focused = ui.ctx().memory(|m| m.focused());
    let typing = focused.is_none_or(|id| TEXT_FIELDS.iter().any(|name| Id::unique(*name) == id));
    typing
        && ui
            .ctx()
            .input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter))
}

/// Remembers the widget id of a control drawn this frame, so that a test can focus it.
pub(crate) fn record(ui: &Ui, name: &str, id: Id) {
    ui.ctx()
        .data_mut(|d| d.insert_temp(Id::unique(("cf-widget", name)), id));
}

// ---------------------------------------------------------------------------------------------
// Closing with unsaved changes: the decision is pure, the form only acts on it.
// ---------------------------------------------------------------------------------------------

/// What an Esc or an outside click does to the form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CloseStep {
    /// Nothing was changed: close now.
    Close,
    /// Changes would be lost: show the question.
    Ask,
    /// The question shows: hide it and keep editing.
    KeepEditing,
}

/// The decision for an Esc or an outside click. `changed` says whether the form differs from
/// its snapshot, `asking` whether the question is showing.
pub(crate) fn close_step(changed: bool, asking: bool) -> CloseStep {
    match (changed, asking) {
        (false, _) => CloseStep::Close,
        (true, false) => CloseStep::Ask,
        (true, true) => CloseStep::KeepEditing,
    }
}

// ---------------------------------------------------------------------------------------------
// The form.
// ---------------------------------------------------------------------------------------------

/// Whether the form creates a connection or edits one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormMode {
    /// A new connection.
    New,
    /// The connection with this id.
    Edit(ConnectionId),
}

/// What the user chose in the form.
#[derive(Debug, Clone, PartialEq)]
pub enum FormOutcome {
    /// Save the connection and close.
    Save(Connection),
    /// Save the connection and start a session.
    SaveAndConnect(Connection),
    /// Close without saving.
    Cancel,
}

/// The connection dialog. Create it with `new_with_defaults` or `edit`, then call `show` every
/// frame until it returns an outcome.
pub struct ConnectionForm {
    /// Whether the dialog is showing.
    pub open: bool,
    draft: Connection,
    mode: FormMode,
    errors: Vec<String>,
    /// Set once the user types a name; from then on the name no longer follows the host.
    name_edited: bool,
    /// Whether the Host field still has to take focus (it does on the first frame).
    focus_host: bool,
    /// The lookup of the host name, to warn about one that does not exist.
    check: Option<HostCheck>,
    /// The draft after the first frame's normalisation; changes are measured against it.
    snapshot: Option<Connection>,
    /// Whether the "Discard your changes?" question is showing.
    asking: bool,
    /// Whether the form edits a .rdp file, which has no key for the keyboard layout.
    rdp_file: bool,
}

impl ConnectionForm {
    /// A form for a new connection. Every field starts inherited from the defaults.
    pub fn new_with_defaults(_defaults: &ResolvedSettings) -> Self {
        Self {
            open: true,
            draft: Connection::new(""),
            mode: FormMode::New,
            errors: Vec::new(),
            name_edited: false,
            focus_host: true,
            check: None,
            snapshot: None,
            asking: false,
            rdp_file: false,
        }
    }

    /// A form for a new connection with the host and port already filled in.
    pub fn for_host(defaults: &ResolvedSettings, host: &str, port: u16, default_port: u16) -> Self {
        let mut form = Self::new_with_defaults(defaults);
        form.draft = Connection::new(host);
        form.draft.settings.port = (port != default_port).then_some(port);
        form
    }

    /// A form that edits `conn`. The name is kept as it is.
    pub fn edit(conn: &Connection) -> Self {
        Self {
            open: true,
            draft: conn.clone(),
            mode: FormMode::Edit(conn.id),
            errors: Vec::new(),
            name_edited: true,
            focus_host: true,
            check: None,
            snapshot: None,
            asking: false,
            rdp_file: false,
        }
    }

    /// A form that edits the connection read from a .rdp file. The keyboard layout row is
    /// hidden, because the file has no key for it.
    pub fn edit_rdp(conn: &Connection) -> Self {
        Self {
            rdp_file: true,
            ..Self::edit(conn)
        }
    }

    /// Draws the dialog and returns the outcome once the user has chosen one.
    pub fn show(&mut self, ctx: &Context, defaults: &ResolvedSettings) -> Option<FormOutcome> {
        if !self.open {
            return None;
        }
        let modal =
            dialog(ctx, Id::unique("connection-form")).show(ctx, |ui| self.body(ui, defaults));
        // A drop-down open at the start of the frame takes Esc and the outside click: they close
        // it, and must not ask about the form.
        let requested = modal.should_close() && !modal.any_popup_open;
        let outcome = modal.inner.or_else(|| self.close_request(requested));
        if outcome.is_some() {
            self.open = false;
        }
        outcome
    }

    /// Acts on an Esc or an outside click: closes when nothing changed, otherwise asks first,
    /// and a second request while the question shows goes back to editing.
    fn close_request(&mut self, requested: bool) -> Option<FormOutcome> {
        if !requested {
            return None;
        }
        match close_step(self.changed(), self.asking) {
            CloseStep::Close => Some(FormOutcome::Cancel),
            CloseStep::Ask => {
                self.asking = true;
                None
            }
            CloseStep::KeepEditing => {
                self.asking = false;
                None
            }
        }
    }

    /// Whether the draft differs from the snapshot taken after the first frame.
    fn changed(&self) -> bool {
        self.snapshot
            .as_ref()
            .is_some_and(|snap| *snap != self.draft)
    }

    /// Whether Enter saves the form this frame. `enter_pressed` leaves Enter to a focused
    /// button. While the question shows and no button has focus, Enter is its default answer
    /// ("Keep editing"): it is consumed and never saves.
    fn take_enter(&mut self, ui: &Ui) -> bool {
        let pressed = enter_pressed(ui);
        if !self.asking {
            return pressed;
        }
        if pressed {
            self.asking = false;
        }
        false
    }

    /// The question about unsaved changes, drawn above the buttons while it shows. Returns
    /// Cancel when the user discards the changes.
    fn discard_question(&mut self, ui: &mut Ui) -> Option<FormOutcome> {
        if !self.asking {
            return None;
        }
        let choice = inline_bar(
            ui,
            BarKind::Warning,
            "Discard your changes?",
            &["Keep editing", "Discard changes"],
        );
        match choice {
            Some(0) => {
                self.asking = false;
                None
            }
            Some(_) => Some(FormOutcome::Cancel),
            None => None,
        }
    }

    fn title(&self) -> &'static str {
        match self.mode {
            FormMode::New => "New connection",
            FormMode::Edit(_) => "Edit connection",
        }
    }

    fn body(&mut self, ui: &mut Ui, defaults: &ResolvedSettings) -> Option<FormOutcome> {
        let enter = self.take_enter(ui);
        ui.set_width(DIALOG_WIDTH.min(ui.ctx().content_rect().width() - 80.0));
        let mut eff = resolve_settings(&self.draft.settings, defaults);
        dialog_title(ui, self.title());
        self.identity(ui);
        if let Some(check) = self.check.as_mut() {
            if check.found() == Some(false) {
                inline_bar(ui, BarKind::Warning, &HostCheck::warning(&check.host), &[]);
            }
        }
        if !self.errors.is_empty() {
            inline_bar(ui, BarKind::Error, &self.errors.join("; "), &[]);
        }
        let inherit = Inherit {
            source: Some("Default"),
            from: defaults,
        };
        let spacing = metrics(Platform::current()).item_spacing;
        Grid::new("connection-fields")
            .num_columns(3)
            .spacing(spacing)
            .show(ui, |ui| {
                main_rows(ui, &mut eff, inherit);
                legacy_row(ui, &mut eff, inherit);
            });
        let show_layout = !self.rdp_file;
        let advanced = CollapsingHeader::new("Advanced").show(ui, |ui| {
            Grid::new("connection-advanced")
                .num_columns(3)
                .spacing(spacing)
                .show(ui, |ui| advanced_rows(ui, &mut eff, inherit, show_layout));
        });
        record(ui, "Advanced", advanced.header_response.id);
        store_overrides(&eff, defaults, &mut self.draft.settings);
        // The first frame has normalised the draft: that is not a change.
        self.snapshot.get_or_insert_with(|| self.draft.clone());
        if let Some(outcome) = self.discard_question(ui) {
            return Some(outcome);
        }
        let action = if enter {
            Some(DialogAction::SaveAndConnect)
        } else {
            dialog_buttons(
                ui,
                &[
                    DialogAction::Cancel,
                    DialogAction::Save,
                    DialogAction::SaveAndConnect,
                ],
                DialogAction::SaveAndConnect,
            )
        };
        action.and_then(|action| self.submit(action, &mut eff, defaults))
    }

    /// The host row, and the display name row with the favourite star.
    fn identity(&mut self, ui: &mut Ui) {
        let spacing = metrics(Platform::current()).item_spacing;
        let height = ui.spacing().interact_size.y;
        let host_width = (ui.available_width() - LABEL_WIDTH - spacing.x).max(NAME_WIDTH);
        Grid::new("connection-identity")
            .num_columns(2)
            .spacing(spacing)
            .show(ui, |ui| {
                let host_label = label_cell(ui, "Host (FQDN)");
                let host = TextEdit::singleline(&mut self.draft.host)
                    .id(Id::unique(HOST_FIELD))
                    .hint_text("host name, IP or host:port");
                // `add_sized`: a grid cell would otherwise squeeze the field.
                let response = ui
                    .add_sized([host_width, height], host)
                    .labelled_by(host_label);
                if self.focus_host {
                    response.request_focus();
                    self.focus_host = false;
                }
                if response.changed() {
                    follow_host(&mut self.draft, self.name_edited);
                    // The warning is about the old text.
                    self.check = None;
                }
                // When the dialog opens, and when the user leaves the field.
                if self.check.is_none() && (!response.has_focus() || response.gained_focus()) {
                    if let Ok(input) = parse_host(&self.draft.host) {
                        self.check = Some(HostCheck::start(&input.host, ui.ctx()));
                    }
                }
                ui.end_row();
                let name_label = label_cell(ui, "Display name");
                ui.horizontal(|ui| {
                    let name =
                        TextEdit::singleline(&mut self.draft.name).id(Id::unique(NAME_FIELD));
                    if ui
                        .add_sized([NAME_WIDTH, height], name)
                        .labelled_by(name_label)
                        .changed()
                    {
                        self.name_edited = true;
                    }
                    star_toggle(ui, &mut self.draft.favorite);
                });
                ui.end_row();
            });
    }

    /// Turns a button into an outcome. Errors keep the dialog open.
    fn submit(
        &mut self,
        action: DialogAction,
        eff: &mut ResolvedSettings,
        defaults: &ResolvedSettings,
    ) -> Option<FormOutcome> {
        if action == DialogAction::Cancel {
            return Some(FormOutcome::Cancel);
        }
        match self.finish(eff, defaults) {
            Ok(conn) if action == DialogAction::Save => Some(FormOutcome::Save(conn)),
            Ok(conn) => Some(FormOutcome::SaveAndConnect(conn)),
            Err(errors) => {
                self.errors = errors;
                None
            }
        }
    }

    /// Checks the draft, moves a port out of the host, and returns the connection to save.
    fn finish(
        &mut self,
        eff: &mut ResolvedSettings,
        defaults: &ResolvedSettings,
    ) -> Result<Connection, Vec<String>> {
        let text = self.draft.host.clone();
        take_host(&mut self.draft, &mut eff.port, &text).map_err(|e| vec![e])?;
        let name = self.draft.name.trim().to_owned();
        self.draft.name = if name.is_empty() {
            auto_name(&self.draft.host)
        } else {
            name
        };
        store_overrides(eff, defaults, &mut self.draft.settings);
        self.errors.clear();
        Ok(self.draft.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defaults() -> ResolvedSettings {
        ResolvedSettings::microsoft_rdp_direct()
    }

    #[test]
    fn host_validation() {
        let ok = |text: &str| parse_host(text).unwrap_or_else(|e| panic!("{text}: {e}"));
        assert_eq!(ok("srv01.corp.example").host, "srv01.corp.example");
        assert_eq!(ok("10.0.0.5").host, "10.0.0.5");
        assert_eq!(ok("  srv01  ").host, "srv01");
        assert_eq!(ok("fe80::1").host, "fe80::1");
        assert_eq!(ok("[fe80::1]").host, "fe80::1");
        assert_eq!(ok("[fe80::1]").port, None);

        let bad = |text: &str| parse_host(text).err().unwrap_or_default();
        assert!(bad("").contains("enter a host"));
        assert!(bad("   ").contains("enter a host"));
        assert!(bad("srv 01").contains("spaces"));
        assert!(bad(":3389").contains("enter a host"));
        assert!(bad("bad/name").contains("may only use"));
        assert!(bad("srv:0").contains("port must be"));
        assert!(bad("srv:70000").contains("port must be"));
        assert!(bad("srv:").contains("port must be"));
        assert!(bad("[::1").contains("closing bracket"));
        assert!(bad("[nope]").contains("ipv6"));
        assert!(bad("[::1]x").contains("unexpected"));
    }

    #[test]
    fn host_with_port_moves_port() {
        let mut conn = Connection::new("");
        let mut port = 3389;
        take_host(&mut conn, &mut port, "srv.example.com:3390").expect("valid host");
        assert_eq!(conn.host, "srv.example.com");
        assert_eq!(port, 3390);

        take_host(&mut conn, &mut port, "[fe80::1]:4000").expect("valid ipv6");
        assert_eq!(conn.host, "fe80::1");
        assert_eq!(port, 4000);

        take_host(&mut conn, &mut port, "srv.example.com").expect("valid host");
        assert_eq!(port, 4000, "a host without a port keeps the port");

        assert!(take_host(&mut conn, &mut port, "srv:x").is_err());
        assert_eq!(port, 4000, "an invalid host changes nothing");
    }

    #[test]
    fn equal_to_inherited_stored_as_none() {
        let defaults = defaults();
        let mut eff = resolve_settings(&ConnectionSettings::default(), &defaults);
        eff.port = 3389;
        eff.display = DisplayMode::FitWindow;
        eff.username = Some("bob".to_owned());
        let mut settings = ConnectionSettings::default();
        store_overrides(&eff, &defaults, &mut settings);
        assert_eq!(settings.port, None, "port equal to default is inherited");
        assert_eq!(
            settings.display, None,
            "display equal to default is inherited"
        );
        assert_eq!(settings.username.as_deref(), Some("bob"));

        eff.port = 3390;
        eff.display = DisplayMode::Fullscreen;
        store_overrides(&eff, &defaults, &mut settings);
        assert_eq!(settings.port, Some(3390));
        assert_eq!(settings.display, Some(DisplayMode::Fullscreen));
    }

    #[test]
    fn reset_clears_override() {
        let defaults = defaults();
        let settings = ConnectionSettings {
            username: Some("bob".to_owned()),
            display: Some(DisplayMode::Fullscreen),
            ..ConnectionSettings::default()
        };
        let mut eff = resolve_settings(&settings, &defaults);
        assert!(is_overridden(&eff, &defaults, Field::Username));
        reset_field(&mut eff, &defaults, Field::Username);
        assert!(!is_overridden(&eff, &defaults, Field::Username));

        let mut stored = settings.clone();
        store_overrides(&eff, &defaults, &mut stored);
        assert_eq!(stored.username, None, "reset stores None");
        assert_eq!(
            stored.display,
            Some(DisplayMode::Fullscreen),
            "other fields keep their override"
        );
    }

    #[test]
    fn name_follows_host_until_edited() {
        let mut conn = Connection::new("");
        conn.host = "srv01.corp.example".to_owned();
        follow_host(&mut conn, false);
        assert_eq!(conn.name, "srv01");

        conn.host = "srv02.corp.example:3390".to_owned();
        follow_host(&mut conn, false);
        assert_eq!(
            conn.name, "srv02",
            "a port in the host does not reach the name"
        );

        conn.name = "Office".to_owned();
        conn.host = "srv03.corp.example".to_owned();
        follow_host(&mut conn, true);
        assert_eq!(conn.name, "Office", "an edited name stays");
    }

    /// Runs one egui frame with `events`, calling `show` inside it.
    fn draw(ctx: &egui::Context, events: Vec<egui::Event>, mut show: impl FnMut(&egui::Context)) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 900.0),
            )),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| show(ui.ctx()));
        output.textures_delta.clear();
    }

    fn enter_key() -> egui::Event {
        egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn enter_with_empty_host_keeps_form_open() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        let defaults = defaults();
        let mut form = ConnectionForm::new_with_defaults(&defaults);
        draw(&ctx, Vec::new(), |c| {
            let _ = form.show(c, &defaults);
        });
        let mut outcome = None;
        draw(&ctx, vec![enter_key()], |c| {
            outcome = form.show(c, &defaults);
        });
        assert_eq!(outcome, None, "an invalid host must not save");
        assert!(form.open, "the form stays open");
        assert!(!form.errors.is_empty(), "the user is told why");
    }

    #[test]
    fn enter_saves_and_connects_with_port_split_off() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        let defaults = defaults();
        let mut form = ConnectionForm::new_with_defaults(&defaults);
        form.draft.host = "srv01.corp.example:3390".to_owned();
        let mut outcome = None;
        draw(&ctx, vec![enter_key()], |c| {
            outcome = form.show(c, &defaults);
        });
        let Some(FormOutcome::SaveAndConnect(conn)) = outcome else {
            panic!("expected save and connect, got {outcome:?}");
        };
        assert_eq!(conn.host, "srv01.corp.example");
        assert_eq!(conn.name, "srv01");
        assert_eq!(conn.settings.port, Some(3390), "port is an override");
        assert!(!form.open, "the form closes after saving");
    }

    /// One egui frame: requests `focus` first, then presses `keys`, and returns the outcome.
    fn step(
        ctx: &egui::Context,
        form: &mut ConnectionForm,
        defaults: &ResolvedSettings,
        focus: Option<&str>,
        keys: &[egui::Key],
    ) -> Option<FormOutcome> {
        if let Some(name) = focus {
            let id = widget(ctx, name);
            ctx.memory_mut(|m| m.request_focus(id));
        }
        let events = keys
            .iter()
            .map(|&key| egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .collect();
        let mut outcome = None;
        draw(ctx, events, |c| outcome = form.show(c, defaults));
        outcome
    }

    /// The id of a control drawn in an earlier frame (buttons by label, "Advanced", or the
    /// legacy switch by its label).
    fn widget(ctx: &egui::Context, name: &str) -> egui::Id {
        ctx.data(|d| d.get_temp::<egui::Id>(egui::Id::unique(("cf-widget", name))))
            .unwrap_or_else(|| panic!("{name} was not drawn"))
    }

    /// Opens a new connection for 10.0.0.1 (an address: no DNS lookup changes the layout),
    /// toggles the legacy switch `presses` times, saves, and returns the saved connection.
    fn save_with_legacy_presses(presses: usize) -> Connection {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        let defaults = defaults();
        let mut form = ConnectionForm::new_with_defaults(&defaults);
        form.draft.host = "10.0.0.1".to_owned();
        step(&ctx, &mut form, &defaults, None, &[]);
        // A dialog takes some frames to get its size and place.
        for _ in 0..3 {
            step(&ctx, &mut form, &defaults, None, &[]);
        }
        for _ in 0..presses {
            step(
                &ctx,
                &mut form,
                &defaults,
                Some(LEGACY_SWITCH),
                &[egui::Key::Space],
            );
        }
        match step(
            &ctx,
            &mut form,
            &defaults,
            Some("Save"),
            &[egui::Key::Enter],
        ) {
            Some(FormOutcome::Save(conn)) => conn,
            other => panic!("expected save, got {other:?}"),
        }
    }

    #[test]
    fn new_connection_stores_no_legacy_security() {
        let conn = save_with_legacy_presses(0);
        assert_eq!(conn.settings.legacy_security, None);
    }

    #[test]
    fn legacy_switch_on_stores_true_and_off_stores_none() {
        let on = save_with_legacy_presses(1);
        assert_eq!(on.settings.legacy_security, Some(true));
        let off = save_with_legacy_presses(2);
        assert_eq!(off.settings.legacy_security, None);
    }

    #[test]
    fn focus_cancel_then_enter_cancels() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        let defaults = defaults();
        let mut form = ConnectionForm::new_with_defaults(&defaults);
        step(&ctx, &mut form, &defaults, None, &[]);
        let outcome = step(
            &ctx,
            &mut form,
            &defaults,
            Some("Cancel"),
            &[egui::Key::Enter],
        );
        assert_eq!(outcome, Some(FormOutcome::Cancel));
        assert!(!form.open);
    }

    #[test]
    fn host_has_focus_when_the_form_opens() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        let defaults = defaults();
        let mut form = ConnectionForm::new_with_defaults(&defaults);
        step(&ctx, &mut form, &defaults, None, &[]);
        let host = egui::Id::unique(HOST_FIELD);
        assert_eq!(ctx.memory(|m| m.focused()), Some(host));
    }

    /// A frame, then the Advanced section open, then one more frame: whether the keyboard
    /// layout drop-down was drawn in it.
    fn layout_row_drawn(form: &mut ConnectionForm) -> bool {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        let defaults = defaults();
        step(&ctx, form, &defaults, None, &[]);
        step(&ctx, form, &defaults, Some("Advanced"), &[egui::Key::Space]);
        step(&ctx, form, &defaults, None, &[]);
        ctx.data(|d| d.get_temp::<egui::Id>(egui::Id::unique(("cf-widget", "Keyboard layout"))))
            .is_some()
    }

    #[test]
    fn keyboard_layout_row_overrides_and_resets() {
        let defaults = defaults();
        assert_eq!(defaults.keyboard_layout, None, "built-in default inherits");
        let settings = ConnectionSettings {
            keyboard_layout: Some(0x0407),
            ..ConnectionSettings::default()
        };
        let mut eff = resolve_settings(&settings, &defaults);
        assert!(is_overridden(&eff, &defaults, Field::KeyboardLayout));
        reset_field(&mut eff, &defaults, Field::KeyboardLayout);
        assert!(!is_overridden(&eff, &defaults, Field::KeyboardLayout));
        let mut stored = settings.clone();
        store_overrides(&eff, &defaults, &mut stored);
        assert_eq!(stored.keyboard_layout, None, "reset stores None");

        let mut chosen = resolve_settings(&ConnectionSettings::default(), &defaults);
        chosen.keyboard_layout = Some(0x040C);
        assert!(is_overridden(&chosen, &defaults, Field::KeyboardLayout));
        let mut stored = ConnectionSettings::default();
        store_overrides(&chosen, &defaults, &mut stored);
        assert_eq!(stored.keyboard_layout, Some(0x040C));

        let mut with_default = defaults.clone();
        with_default.keyboard_layout = Some(0x0407);
        let inherited = resolve_settings(&ConnectionSettings::default(), &with_default);
        let mut stored = ConnectionSettings::default();
        store_overrides(&inherited, &with_default, &mut stored);
        assert_eq!(
            stored.keyboard_layout, None,
            "an inherited layout is not stored"
        );
    }

    #[test]
    fn follow_system_only_when_nothing_is_inherited() {
        let free = layout_options(None, Some(0x0409));
        assert_eq!(free.first(), Some(&(None, "Follow system".to_owned())));
        let fixed = layout_options(Some(0x0409), Some(0x0409));
        assert!(
            fixed.iter().all(|(value, _)| value.is_some()),
            "no follow-system entry when a layout is inherited"
        );
    }

    #[test]
    fn unknown_layout_id_survives_editing() {
        assert_eq!(layout_label(Some(0x1234)), "Other (0x00001234)");
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        let defaults = defaults();
        let mut conn = Connection::new("10.0.0.1");
        conn.settings.keyboard_layout = Some(0x1234);
        let mut form = ConnectionForm::edit(&conn);
        step(&ctx, &mut form, &defaults, None, &[]);
        for _ in 0..2 {
            step(&ctx, &mut form, &defaults, None, &[]);
        }
        let saved = match step(
            &ctx,
            &mut form,
            &defaults,
            Some("Save"),
            &[egui::Key::Enter],
        ) {
            Some(FormOutcome::Save(conn)) => conn,
            other => panic!("expected save, got {other:?}"),
        };
        assert_eq!(saved.settings.keyboard_layout, Some(0x1234));
    }

    #[test]
    fn layout_row_is_hidden_for_rdp_files() {
        let conn = Connection::new("10.0.0.1");
        assert!(layout_row_drawn(&mut ConnectionForm::edit(&conn)));
        assert!(!layout_row_drawn(&mut ConnectionForm::edit_rdp(&conn)));
    }

    #[test]
    fn unchanged_form_closes_at_once() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        let defaults = defaults();
        let mut form = ConnectionForm::new_with_defaults(&defaults);
        step(&ctx, &mut form, &defaults, None, &[]);
        let outcome = step(&ctx, &mut form, &defaults, None, &[egui::Key::Escape]);
        assert_eq!(outcome, Some(FormOutcome::Cancel));
        assert!(!form.open);
    }

    #[test]
    fn changed_form_asks_first() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        let defaults = defaults();
        let mut form = ConnectionForm::new_with_defaults(&defaults);
        step(&ctx, &mut form, &defaults, None, &[]);
        form.draft.host = "10.0.0.2".to_owned();
        let outcome = step(&ctx, &mut form, &defaults, None, &[egui::Key::Escape]);
        assert_eq!(outcome, None);
        assert!(form.open, "the form stays open");
        assert!(form.asking, "the question shows");
    }

    #[test]
    fn second_escape_keeps_editing() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        let defaults = defaults();
        let mut form = ConnectionForm::new_with_defaults(&defaults);
        step(&ctx, &mut form, &defaults, None, &[]);
        form.draft.host = "10.0.0.2".to_owned();
        step(&ctx, &mut form, &defaults, None, &[egui::Key::Escape]);
        let outcome = step(&ctx, &mut form, &defaults, None, &[egui::Key::Escape]);
        assert_eq!(outcome, None);
        assert!(form.open, "the second Escape does not close");
        assert!(!form.asking, "the question is hidden");
        // The question shifted the widget ids for one frame: draw once more so Save is recorded.
        step(&ctx, &mut form, &defaults, None, &[]);
        let saved = step(
            &ctx,
            &mut form,
            &defaults,
            Some("Save"),
            &[egui::Key::Enter],
        );
        assert!(
            matches!(saved, Some(FormOutcome::Save(_))),
            "saving stays possible"
        );
    }

    #[test]
    fn enter_does_not_save_while_asking() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        let defaults = defaults();
        let mut form = ConnectionForm::new_with_defaults(&defaults);
        step(&ctx, &mut form, &defaults, None, &[]);
        form.draft.host = "10.0.0.2".to_owned();
        step(&ctx, &mut form, &defaults, None, &[egui::Key::Escape]);
        let outcome = step(&ctx, &mut form, &defaults, None, &[egui::Key::Enter]);
        assert_eq!(
            outcome, None,
            "Enter must not save while the question shows"
        );
        assert!(form.open);
        assert!(!form.asking, "Enter is the default answer: keep editing");
    }

    #[test]
    fn first_frame_normalisation_is_not_a_change() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        let defaults = defaults();
        let mut conn = Connection::new("10.0.0.1");
        // Equal to the default port: the first frame stores it as inherited.
        conn.settings.port = Some(3389);
        let mut form = ConnectionForm::edit(&conn);
        step(&ctx, &mut form, &defaults, None, &[]);
        assert_eq!(
            form.draft.settings.port, None,
            "the first frame normalised the port"
        );
        let outcome = step(&ctx, &mut form, &defaults, None, &[egui::Key::Escape]);
        assert_eq!(
            outcome,
            Some(FormOutcome::Cancel),
            "opening and closing never asks"
        );
    }

    #[test]
    fn close_step_covers_every_case() {
        assert_eq!(close_step(false, false), CloseStep::Close);
        assert_eq!(close_step(false, true), CloseStep::Close);
        assert_eq!(close_step(true, false), CloseStep::Ask);
        assert_eq!(close_step(true, true), CloseStep::KeepEditing);
    }

    /// One frame with raw events (for Tab, Shift+Tab and pointer clicks).
    fn frame(
        ctx: &egui::Context,
        form: &mut ConnectionForm,
        defaults: &ResolvedSettings,
        events: Vec<egui::Event>,
    ) -> Option<FormOutcome> {
        let mut outcome = None;
        draw(ctx, events, |c| outcome = form.show(c, defaults));
        outcome
    }

    /// A click at `pos`: the press in one frame, the release in the next.
    fn click_at(
        ctx: &egui::Context,
        form: &mut ConnectionForm,
        defaults: &ResolvedSettings,
        pos: egui::Pos2,
    ) -> Option<FormOutcome> {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        // Hover first, as a real pointer does: the widgets under it are known from the last frame.
        frame(ctx, form, defaults, vec![egui::Event::PointerMoved(pos)]);
        frame(ctx, form, defaults, vec![button(true)]);
        frame(ctx, form, defaults, vec![button(false)])
    }

    /// An edit form with the Advanced section open, after one frame that drew it.
    fn advanced_form(ctx: &egui::Context) -> ConnectionForm {
        let defaults = defaults();
        let conn = Connection::new("10.0.0.1");
        let mut form = ConnectionForm::edit(&conn);
        step(ctx, &mut form, &defaults, None, &[]);
        step(
            ctx,
            &mut form,
            &defaults,
            Some("Advanced"),
            &[egui::Key::Space],
        );
        step(ctx, &mut form, &defaults, None, &[]);
        form
    }

    #[test]
    fn focused_button_takes_its_own_enter_while_asking() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        let defaults = defaults();
        let mut form = ConnectionForm::new_with_defaults(&defaults);
        step(&ctx, &mut form, &defaults, None, &[]);
        form.draft.host = "10.0.0.2".to_owned();
        step(&ctx, &mut form, &defaults, None, &[egui::Key::Escape]);
        // The question and its buttons are drawn from the next frame on, so Cancel is recorded
        // with the question in place.
        step(&ctx, &mut form, &defaults, None, &[]);
        // Focus and Enter in one frame, as the other focus tests do: focus set in an earlier
        // frame is not kept across the frame in this harness.
        let outcome = step(
            &ctx,
            &mut form,
            &defaults,
            Some("Cancel"),
            &[egui::Key::Enter],
        );
        assert_eq!(
            outcome,
            Some(FormOutcome::Cancel),
            "a focused button takes its own Enter"
        );
        assert!(!form.open);
    }

    #[test]
    fn drop_down_esc_closes_only_the_drop_down() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        let defaults = defaults();
        let mut form = advanced_form(&ctx);
        step(
            &ctx,
            &mut form,
            &defaults,
            Some("Keyboard layout"),
            &[egui::Key::Space],
        );
        assert!(egui::Popup::is_any_open(&ctx), "the drop-down opened");
        form.draft.host = "10.0.0.2".to_owned();
        let outcome = step(&ctx, &mut form, &defaults, None, &[egui::Key::Escape]);
        assert_eq!(outcome, None);
        assert!(form.open, "the form stays open");
        assert!(
            !form.asking,
            "Esc closed the drop-down, the question does not show"
        );
        assert!(!egui::Popup::is_any_open(&ctx), "the drop-down is closed");
        step(&ctx, &mut form, &defaults, None, &[egui::Key::Escape]);
        assert!(form.asking, "a further Esc asks as usual");
    }

    #[test]
    fn drop_down_outside_click_closes_only_the_drop_down() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        let defaults = defaults();
        let mut form = advanced_form(&ctx);
        step(
            &ctx,
            &mut form,
            &defaults,
            Some("Keyboard layout"),
            &[egui::Key::Space],
        );
        assert!(egui::Popup::is_any_open(&ctx), "the drop-down opened");
        form.draft.host = "10.0.0.2".to_owned();
        let outcome = click_at(&ctx, &mut form, &defaults, egui::pos2(5.0, 5.0));
        assert_eq!(outcome, None);
        assert!(
            !egui::Popup::is_any_open(&ctx),
            "the click closed the drop-down"
        );
        assert!(form.open);
        assert!(!form.asking, "the outside click closed the drop-down only");
    }

    #[test]
    fn outside_click_asks_first() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        let defaults = defaults();
        let mut form = ConnectionForm::new_with_defaults(&defaults);
        step(&ctx, &mut form, &defaults, None, &[]);
        form.draft.host = "10.0.0.2".to_owned();
        let outcome = click_at(&ctx, &mut form, &defaults, egui::pos2(5.0, 5.0));
        assert_eq!(outcome, None);
        assert!(form.asking, "an outside click asks like Esc");
    }
}
