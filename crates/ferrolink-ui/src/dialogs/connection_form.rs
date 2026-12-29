//! Connection form: the dialog that creates or edits one connection.
//!
//! The rules (host parsing, name auto-fill, inheritance from the defaults) are pure functions
//! at the top of this file and are tested there. The widgets only call them. The field rows
//! are shared with the defaults page.

use std::net::Ipv6Addr;

use egui::{
    Align, Button, CollapsingHeader, ComboBox, Context, DragValue, Grid, Id, Key, Layout,
    Modifiers, ScrollArea, TextEdit, Ui,
};
use ferrolink_core::display::PRESETS;
use ferrolink_core::model::{
    resolve, ClipboardMode, ColorDepth, Connection, ConnectionId, ConnectionSettings, DisplayMode,
    FolderId, Gateway, PqPolicy, Protocol, ResolvedSettings, VNC_DEFAULT_PORT,
};
use ferrolink_core::store::Store;

use super::sign_in::{
    credential_name, inherit_label, Choice, OwnSecret, SavedPasswordCheck, SecretPlan, SignIn,
    OWN_LOGIN, REMOVED_NOTE,
};
use crate::resolve::HostCheck;
use crate::session::keymap::{layout_name, LAYOUTS};
use crate::theme::{metrics, Platform};
use crate::widgets::{
    clear_undo_history, dialog, dialog_title, forget_field, inline_bar, muted_label,
    primary_button, star_toggle, BarKind,
};

/// The password field of the Own login row.
const PASSWORD_FIELD: &str = "connection-password";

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
/// Widget id of the Tags field.
pub(crate) const TAGS_FIELD: &str = "connection-tags";
const TEXT_FIELDS: [&str; 5] = [
    HOST_FIELD,
    NAME_FIELD,
    TAGS_FIELD,
    USERNAME_FIELD,
    DOMAIN_FIELD,
];
/// Most tag suggestions offered below the Tags field.
const MAX_SUGGESTIONS: usize = 5;
/// Text of the folder drop-down entry for a connection in no folder.
pub(crate) const NO_FOLDER: &str = "No folder";

/// Height of the dialog outside its fields, in points: title, error bar, question bar, buttons
/// and margins. The fields scroll in what is left.
const DIALOG_CHROME_HEIGHT: f32 = 260.0;
/// The fields never get less than this, however small the window.
const MIN_FIELDS_HEIGHT: f32 = 160.0;

/// The largest height for the fields of a dialog, so that the title, the error bar, the question
/// bar and the buttons still fit in the window. Taller fields scroll.
pub(crate) fn dialog_scroll_height(ctx: &Context) -> f32 {
    (ctx.content_rect().height() - DIALOG_CHROME_HEIGHT).max(MIN_FIELDS_HEIGHT)
}

/// Label of the legacy security switch.
pub(crate) const LEGACY_SWITCH: &str = "Allow old, insecure RDP security";

/// Label of the older TLS switch.
const OLDER_TLS_SWITCH: &str = "Allow older TLS encryption";
/// Label of the protocol drop-down entries.
pub(crate) fn protocol_label(protocol: Protocol) -> &'static str {
    match protocol {
        Protocol::Rdp => "Remote Desktop (RDP)",
        Protocol::Vnc => "Mac Screen Sharing (VNC)",
    }
}
/// Label of the VNC switch that skips the "not encrypted" warning.
const VNC_NO_WARNING_SWITCH: &str = "Connect without the encryption warning";
/// Note under the VNC switch.
const VNC_NO_WARNING_NOTE: &str = "VNC is not encrypted. Switch this on only for a host you     trust; the warning is then not shown before connecting.";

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
    /// TLS through the system's library, with CBC suites.
    OlderTls,
    /// Keyboard layout of the remote session.
    KeyboardLayout,
    /// User name for the SSH terminal.
    SshUsername,
    /// Port for the SSH terminal.
    SshPort,
}

/// Every field the form edits.
const ALL_FIELDS: [Field; 15] = [
    Field::Port,
    Field::Username,
    Field::Domain,
    Field::AdminSession,
    Field::Display,
    Field::ColorDepth,
    Field::RemoteScale,
    Field::SmartSizing,
    Field::Clipboard,
    Field::PromptForCredentials,
    Field::LegacySecurity,
    Field::OlderTls,
    Field::KeyboardLayout,
    Field::SshUsername,
    Field::SshPort,
];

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
        Field::OlderTls => eff.older_tls != inherited.older_tls,
        Field::KeyboardLayout => eff.keyboard_layout != inherited.keyboard_layout,
        Field::SshUsername => eff.ssh_username != inherited.ssh_username,
        Field::SshPort => eff.ssh_port != inherited.ssh_port,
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
        Field::OlderTls => eff.older_tls = inherited.older_tls,
        Field::KeyboardLayout => eff.keyboard_layout = inherited.keyboard_layout,
        Field::SshUsername => eff.ssh_username.clone_from(&inherited.ssh_username),
        Field::SshPort => eff.ssh_port = inherited.ssh_port,
    }
}

/// Id of the temporary value that a "reset" link sets to the field it reset.
fn reset_key() -> Id {
    Id::unique("cf-reset-field")
}

/// Makes the value shown for `field` an own value of the connection, even when it equals the
/// inherited one: it is dropped only when the connection is saved (see `store_form`).
fn set_own(settings: &mut ConnectionSettings, eff: &ResolvedSettings, field: Field) {
    match field {
        Field::Port => settings.port = Some(eff.port),
        Field::Username => settings.username.clone_from(&eff.username),
        Field::Domain => settings.domain.clone_from(&eff.domain),
        Field::AdminSession => settings.admin_session = Some(eff.admin_session),
        Field::Display => settings.display = Some(eff.display),
        Field::ColorDepth => settings.color_depth = Some(eff.color_depth),
        Field::RemoteScale => settings.remote_scale_percent = eff.remote_scale_percent,
        Field::SmartSizing => settings.smart_sizing = Some(eff.smart_sizing),
        Field::Clipboard => settings.clipboard = Some(eff.clipboard),
        Field::PromptForCredentials => {
            settings.prompt_for_credentials = Some(eff.prompt_for_credentials);
        }
        Field::LegacySecurity => settings.legacy_security = eff.legacy_security.then_some(true),
        Field::OlderTls => settings.older_tls = eff.older_tls.then_some(true),
        Field::KeyboardLayout => settings.keyboard_layout = eff.keyboard_layout,
        Field::SshUsername => settings.ssh_username.clone_from(&eff.ssh_username),
        Field::SshPort => settings.ssh_port = Some(eff.ssh_port),
    }
}

/// Removes the own value of `field`: the connection inherits it again.
fn clear_own(settings: &mut ConnectionSettings, field: Field) {
    match field {
        Field::Port => settings.port = None,
        Field::Username => settings.username = None,
        Field::Domain => settings.domain = None,
        Field::AdminSession => settings.admin_session = None,
        Field::Display => settings.display = None,
        Field::ColorDepth => settings.color_depth = None,
        Field::RemoteScale => settings.remote_scale_percent = None,
        Field::SmartSizing => settings.smart_sizing = None,
        Field::Clipboard => settings.clipboard = None,
        Field::PromptForCredentials => settings.prompt_for_credentials = None,
        Field::LegacySecurity => settings.legacy_security = None,
        Field::OlderTls => settings.older_tls = None,
        Field::KeyboardLayout => settings.keyboard_layout = None,
        Field::SshUsername => settings.ssh_username = None,
        Field::SshPort => settings.ssh_port = None,
    }
}

/// Keeps this frame's edits in the draft. A field whose shown value changed becomes an own
/// value; a field reset by its link becomes inherited again. Other own values stay as they are,
/// also when they equal the inherited value, so that a folder change does not lose them.
fn keep_edits(
    settings: &mut ConnectionSettings,
    before: &ResolvedSettings,
    eff: &ResolvedSettings,
    reset: Option<Field>,
) {
    for field in ALL_FIELDS {
        if reset == Some(field) {
            clear_own(settings, field);
        } else if is_overridden(eff, before, field) {
            set_own(settings, eff, field);
        }
    }
}

/// Where the note under an inherited field names its layers: "Default" for a connection with
/// neither a folder nor a credential, else the layers that can apply, e.g. "folder or Default".
pub(crate) fn inherit_source(folder: bool, profile: bool) -> &'static str {
    match (folder, profile) {
        (false, false) => "Default",
        (true, false) => "folder or Default",
        (false, true) => "credential or Default",
        (true, true) => "folder, credential or Default",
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
    settings.older_tls = override_of(&eff.older_tls, &inherited.older_tls);
    settings.keyboard_layout =
        override_of(&eff.keyboard_layout, &inherited.keyboard_layout).flatten();
}

/// The settings that saving would store for `settings` on top of `inherited`: values equal to
/// the inherited ones are dropped, legacy security is kept only as `Some(true)`.
fn saved_settings(
    settings: &ConnectionSettings,
    inherited: &ResolvedSettings,
    vnc: bool,
) -> ConnectionSettings {
    let mut eff = resolve_settings(settings, inherited);
    eff.legacy_security = settings.legacy_security == Some(true);
    eff.older_tls = settings.older_tls == Some(true);
    let mut saved = settings.clone();
    store_form(&eff, inherited, &mut saved, vnc);
    saved
}

/// Writes the form's values as overrides against `inherited` (see `store_overrides`). Legacy
/// security is stored only as `Some(true)` on the connection itself. A VNC connection keeps its
/// own port: the RDP port is not its port.
fn store_form(
    eff: &ResolvedSettings,
    inherited: &ResolvedSettings,
    settings: &mut ConnectionSettings,
    vnc: bool,
) {
    let own_port = settings.port;
    store_overrides(eff, inherited, settings);
    if vnc {
        settings.port = own_port;
    }
    settings.legacy_security = eff.legacy_security.then_some(true);
    settings.older_tls = eff.older_tls.then_some(true);
}

/// Clears the settings that only RDP uses. A VNC connection stores none of them.
fn clear_rdp_only(settings: &mut ConnectionSettings) {
    settings.domain = None;
    settings.admin_session = None;
    settings.display = None;
    settings.color_depth = None;
    settings.remote_scale_percent = None;
    settings.smart_sizing = None;
    settings.gateway = None;
    settings.pq_policy = None;
    settings.redirect_folder = None;
    settings.audio = None;
    settings.legacy_security = None;
    settings.older_tls = None;
    settings.keyboard_layout = None;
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
// Folders and tags: pure rules for the drop-down and the Tags field.
// ---------------------------------------------------------------------------------------------

/// The tags typed in the Tags field: split at commas, cleaned like `Store::clean_tags`.
pub fn split_tags(text: &str) -> Vec<String> {
    Store::clean_tags(text.split(',').map(str::to_owned))
}

/// The tags as the Tags field shows them: "a, b".
pub fn join_tags(tags: &[String]) -> String {
    tags.join(", ")
}

/// Existing tags that start with the word being typed (the text after the last comma, ignoring
/// case). Tags already listed before that comma are left out. None when no word is typed.
pub fn tag_suggestions(text: &str, existing: &[String]) -> Vec<String> {
    let word = text.rsplit(',').next().unwrap_or("").trim().to_lowercase();
    if word.is_empty() {
        return Vec::new();
    }
    let before = text.rsplit_once(',').map_or("", |(before, _)| before);
    let listed: Vec<String> = split_tags(before)
        .iter()
        .map(|tag| tag.to_lowercase())
        .collect();
    existing
        .iter()
        .filter(|tag| {
            let key = tag.to_lowercase();
            key.starts_with(&word) && !listed.contains(&key)
        })
        .take(MAX_SUGGESTIONS)
        .cloned()
        .collect()
}

/// The Tags text with its last word replaced by `tag`.
pub fn complete_tag(text: &str, tag: &str) -> String {
    match text.rsplit_once(',') {
        Some((before, _)) => format!("{before}, {tag}"),
        None => tag.to_owned(),
    }
}

/// The entries of the folder drop-down as (value, text): "No folder" first, then every folder
/// by its full path, sorted ignoring case.
pub fn folder_options(store: &Store) -> Vec<(Option<FolderId>, String)> {
    let mut folders: Vec<(Option<FolderId>, String)> = store
        .folders()
        .iter()
        .map(|folder| (Some(folder.id), store.folder_path(folder.id)))
        .collect();
    folders.sort_by_cached_key(|(_, path)| path.to_lowercase());
    folders.insert(0, (None, NO_FOLDER.to_owned()));
    folders
}

/// The text of the folder drop-down for `folder`: its full path, or "No folder" when it is none
/// or does not exist.
pub fn folder_label(store: &Store, folder: Option<FolderId>) -> String {
    match folder.filter(|id| store.folder(*id).is_some()) {
        Some(id) => store.folder_path(id),
        None => NO_FOLDER.to_owned(),
    }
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
    account_rows(ui, eff, inherit);
    display_rows(ui, eff, inherit);
}

/// The user name row.
pub(crate) fn username_row(ui: &mut Ui, eff: &mut ResolvedSettings, inherit: Inherit<'_>) {
    text_row(
        ui,
        eff,
        inherit,
        Field::Username,
        "Username",
        USERNAME_FIELD,
        |eff| &mut eff.username,
    );
}

/// The user name and domain rows (the own login of a connection, or of the defaults page).
pub(crate) fn account_rows(ui: &mut Ui, eff: &mut ResolvedSettings, inherit: Inherit<'_>) {
    username_row(ui, eff, inherit);
    text_row(
        ui,
        eff,
        inherit,
        Field::Domain,
        "Domain",
        DOMAIN_FIELD,
        |eff| &mut eff.domain,
    );
}

/// The Advanced rows of a VNC connection: port (own, 5900 when empty), clipboard, the prompt
/// switch and the SSH rows. The RDP rows are not shown.
fn vnc_advanced_rows(
    ui: &mut Ui,
    settings: &mut ConnectionSettings,
    eff: &mut ResolvedSettings,
    inherit: Inherit<'_>,
) {
    let label = label_cell(ui, "Port");
    let mut port = settings.port.unwrap_or(VNC_DEFAULT_PORT);
    ui.horizontal(|ui| {
        let response = ui
            .add(DragValue::new(&mut port).range(1..=65535))
            .labelled_by(label);
        muted_label(ui, "Default 5900");
        if response.changed() {
            settings.port = (port != VNC_DEFAULT_PORT).then_some(port);
        }
    });
    ui.end_row();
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
    text_row(
        ui,
        eff,
        inherit,
        Field::SshUsername,
        "SSH user",
        "cf-ssh-user",
        |eff| &mut eff.ssh_username,
    );
    grid_row(ui, eff, inherit, Field::SshPort, "SSH port", |ui, eff| {
        ui.add(DragValue::new(&mut eff.ssh_port).range(1..=65535));
    });
}

/// The rows of the display, colour, scale and other settings below the account rows.
fn display_rows(ui: &mut Ui, eff: &mut ResolvedSettings, inherit: Inherit<'_>) {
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

/// The older TLS switch. Per connection only, like the legacy security switch.
fn older_tls_row(ui: &mut Ui, eff: &mut ResolvedSettings, inherit: Inherit<'_>) {
    grid_row(ui, eff, inherit, Field::OlderTls, "", |ui, eff| {
        let switch = ui
            .checkbox(&mut eff.older_tls, OLDER_TLS_SWITCH)
            .on_hover_text("Weaker. For old servers such as Windows Server 2012 R2.");
        record(ui, OLDER_TLS_SWITCH, switch.id);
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
    // A .rdp file (no layout row) has no keys for the SSH terminal either.
    if show_layout {
        text_row(
            ui,
            eff,
            inherit,
            Field::SshUsername,
            "SSH user",
            "cf-ssh-user",
            |eff| &mut eff.ssh_username,
        );
        grid_row(ui, eff, inherit, Field::SshPort, "SSH port", |ui, eff| {
            ui.add(DragValue::new(&mut eff.ssh_port).range(1..=65535));
        });
    }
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
        let link = ui.link("reset");
        record(ui, &format!("reset {field:?}"), link.id);
        if link.clicked() {
            reset_field(eff, inherit.from, field);
            ui.ctx()
                .data_mut(|d| d.insert_temp(reset_key(), Some(field)));
        }
    } else {
        muted_label(ui, &format!("inherited from {source}"));
    }
}

/// A row for a feature that is not available yet: a disabled drop-down with the hint "Not available yet".
fn later_row(ui: &mut Ui, label: &str, selected: &str) {
    label_cell(ui, label);
    ui.add_enabled_ui(false, |ui| {
        ComboBox::from_id_salt(label)
            .selected_text(selected)
            .show_ui(ui, |_| {});
    });
    muted_label(ui, "Not available yet");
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
    let response = ComboBox::from_id_salt("display")
        .selected_text(display_label(eff.display))
        .show_ui(ui, |ui| {
            let fit = ui.selectable_value(&mut eff.display, DisplayMode::FitWindow, "Fit window");
            record(ui, "Display Fit window", fit.id);
            let full =
                ui.selectable_value(&mut eff.display, DisplayMode::Fullscreen, "Full screen");
            record(ui, "Display Full screen", full.id);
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
        })
        .response;
    record(ui, "Display", response.id);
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
    /// The text of the Tags field. It is split at commas into the draft's tags on every frame.
    tags_text: String,
    /// The widget that the scroll area last followed, so that focus moves scroll once.
    followed_focus: Option<Id>,
    /// The Sign-in choice, the typed own password and the saved state of the own password.
    sign_in: SignIn,
    /// Whether the Sign-in drop-down and its rows are shown (a store is open, not a .rdp file).
    sign_in_active: bool,
    /// Whether saving may change the keychain (false in public mode).
    keychain: bool,
    /// The keychain work of the last save, taken by the launcher.
    secret_plan: Option<SecretPlan>,
}

/// The values of the fields for one frame.
struct FieldValues {
    /// The inherited values after this frame's folder choice.
    inherited: ResolvedSettings,
    /// The values shown before the widgets changed anything.
    before: ResolvedSettings,
    /// The values shown after the widgets.
    eff: ResolvedSettings,
    /// The field whose reset link was clicked, if any.
    reset: Option<Field>,
}

/// Where the inherited values come from: the defaults alone (the .rdp editor), or the store's
/// credential, folders and defaults.
#[derive(Clone, Copy)]
enum Source<'a> {
    /// Only these defaults.
    Defaults(&'a ResolvedSettings),
    /// The folders and profile of the connection, then the store's defaults.
    Store(&'a Store),
}

impl<'a> Source<'a> {
    /// The store, when the form may show the folder and tag rows.
    fn store(self) -> Option<&'a Store> {
        match self {
            Self::Defaults(_) => None,
            Self::Store(store) => Some(store),
        }
    }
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
            tags_text: String::new(),
            followed_focus: None,
            sign_in: SignIn::new(&ConnectionSettings::default(), None),
            sign_in_active: false,
            keychain: false,
            secret_plan: None,
        }
    }

    /// A form for a new connection with the host and port already filled in.
    pub fn for_host(defaults: &ResolvedSettings, host: &str, port: u16, default_port: u16) -> Self {
        let mut form = Self::new_with_defaults(defaults);
        form.draft = Connection::new(host);
        form.draft.settings.port = (port != default_port).then_some(port);
        form
    }

    /// A form for a computer found on the network: the name and protocol are filled in and the
    /// name is kept when the host changes.
    pub fn for_discovered(
        defaults: &ResolvedSettings,
        name: &str,
        host: &str,
        protocol: Protocol,
    ) -> Self {
        let mut form = Self::new_with_defaults(defaults);
        form.draft = Connection::new(host);
        form.draft.name = name.to_owned();
        form.draft.protocol = protocol;
        form.name_edited = true;
        form
    }

    /// A form for a new connection placed in `folder` (the top level for `None`).
    pub fn new_in_folder(folder: Option<FolderId>) -> Self {
        let mut form = Self::new_with_defaults(&ResolvedSettings::microsoft_rdp_direct());
        form.draft.folder = folder;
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
            tags_text: String::new(),
            followed_focus: None,
            sign_in: SignIn::new(&conn.settings, conn.profile),
            sign_in_active: false,
            keychain: false,
            secret_plan: None,
        }
    }

    /// Hands the form the check of the connection's saved password (see `SavedPasswordCheck`).
    pub fn set_saved_check(&mut self, check: Option<SavedPasswordCheck>) {
        self.sign_in.set_check(check);
    }

    /// The keychain work of the last save, once: the launcher starts it after the connection
    /// is written.
    pub fn take_secret_plan(&mut self) -> Option<SecretPlan> {
        self.secret_plan.take()
    }

    /// A form that edits the connection read from a .rdp file. The keyboard layout row is
    /// hidden, because the file has no key for it.
    pub fn edit_rdp(conn: &Connection) -> Self {
        Self {
            rdp_file: true,
            ..Self::edit(conn)
        }
    }

    /// Draws the dialog for a connection of `store`: inherited values come from its folders,
    /// profile and defaults, and the folder and tag rows are shown.
    pub fn show_in_store(&mut self, ctx: &Context, store: &Store) -> Option<FormOutcome> {
        self.show_from(ctx, Source::Store(store))
    }

    /// Draws the dialog and returns the outcome once the user has chosen one.
    pub fn show(&mut self, ctx: &Context, defaults: &ResolvedSettings) -> Option<FormOutcome> {
        self.show_from(ctx, Source::Defaults(defaults))
    }

    /// The dialog with the values inherited from `source`.
    fn show_from(&mut self, ctx: &Context, source: Source<'_>) -> Option<FormOutcome> {
        if !self.open {
            return None;
        }
        self.keychain = matches!(source, Source::Store(store) if !store.is_read_only());
        let modal =
            dialog(ctx, Id::unique("connection-form")).show(ctx, |ui| self.body(ui, source));
        // A drop-down open at the start of the frame takes Esc and the outside click: they close
        // it, and must not ask about the form.
        let requested = modal.should_close() && !modal.any_popup_open;
        let outcome = modal
            .inner
            .or_else(|| self.close_request(requested, source));
        if outcome.is_some() {
            // The typed password leaves no text in the field's state when the form closes.
            forget_field(ctx, Id::unique(PASSWORD_FIELD));
            self.open = false;
        }
        outcome
    }

    /// Acts on an Esc or an outside click: closes when nothing changed, otherwise asks first,
    /// and a second request while the question shows goes back to editing.
    fn close_request(&mut self, requested: bool, source: Source<'_>) -> Option<FormOutcome> {
        if !requested {
            return None;
        }
        match close_step(self.changed(source), self.asking) {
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

    /// Whether saving now would store something else than the snapshot taken after the first
    /// frame. Own values that equal the inherited ones are not stored, so an edit that the user
    /// took back is no change.
    fn changed(&self, source: Source<'_>) -> bool {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return false;
        };
        if self.sign_in.changed() {
            return true;
        }
        let inherited = self.inherited(source);
        let mut now = self.draft.clone();
        now.settings = saved_settings(&now.settings, &inherited, now.protocol == Protocol::Vnc);
        now != *snapshot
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

    /// The values the draft inherits: from its profile and folders (nearest first), then the
    /// defaults. Its own settings are ignored. Read again after every change of the folder.
    fn inherited(&self, source: Source<'_>) -> ResolvedSettings {
        match source {
            Source::Defaults(defaults) => defaults.clone(),
            Source::Store(store) => {
                let mut bare = self.draft.clone();
                bare.settings = ConnectionSettings::default();
                // The values of the credential that the choice gives, not of the saved one.
                bare.profile = self.sign_in.profile();
                store.resolve(&bare)
            }
        }
    }

    /// The values shown: the draft's own settings on top of `inherited`. Legacy security counts
    /// only when the connection itself saved it, so a folder or the defaults never turn it on.
    fn effective(&self, inherited: &ResolvedSettings) -> ResolvedSettings {
        let mut eff = resolve_settings(&self.draft.settings, inherited);
        eff.legacy_security = self.draft.settings.legacy_security == Some(true);
        eff.older_tls = self.draft.settings.older_tls == Some(true);
        eff
    }

    /// The first frame's normalisation: tags are cleaned and shown as "a, b", and a folder that
    /// does not exist is dropped. Neither is a change.
    fn normalise(&mut self, source: Source<'_>) {
        if self.snapshot.is_some() {
            return;
        }
        self.draft.tags = Store::clean_tags(std::mem::take(&mut self.draft.tags));
        self.tags_text = join_tags(&self.draft.tags);
        if let Source::Store(store) = source {
            if self
                .draft
                .folder
                .is_some_and(|id| store.folder(id).is_none())
            {
                self.draft.folder = None;
            }
            self.sign_in.drop_missing(store.profiles());
        }
    }

    /// Adds a suggested tag in place of the word being typed.
    fn complete_tag(&mut self, tag: &str) {
        self.tags_text = complete_tag(&self.tags_text, tag);
    }

    fn body(&mut self, ui: &mut Ui, source: Source<'_>) -> Option<FormOutcome> {
        let enter = self.take_enter(ui);
        ui.set_width(DIALOG_WIDTH.min(ui.ctx().content_rect().width() - 80.0));
        self.normalise(source);
        dialog_title(ui, self.title());
        if !self.errors.is_empty() {
            inline_bar(ui, BarKind::Error, &self.errors.join("; "), &[]);
        }
        let store = if self.rdp_file { None } else { source.store() };
        let scrolled = ScrollArea::vertical()
            .id_salt("connection-fields")
            .max_height(dialog_scroll_height(ui.ctx()))
            .auto_shrink([false, true])
            .show(ui, |ui| self.fields(ui, source, store));
        let FieldValues {
            inherited,
            before,
            mut eff,
            reset,
        } = scrolled.inner;
        keep_edits(&mut self.draft.settings, &before, &eff, reset);
        // The first frame drops own values that equal the inherited ones: that is not a change.
        if self.snapshot.is_none() {
            let vnc = self.is_vnc();
            store_form(&eff, &inherited, &mut self.draft.settings, vnc);
        }
        self.snapshot.get_or_insert_with(|| self.draft.clone());
        clear_undo_history(ui.ctx(), Id::unique(PASSWORD_FIELD));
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
        action.and_then(|action| self.submit(action, &mut eff, &inherited))
    }

    /// The fields in the scroll area: identity, the main rows, the check bar and Advanced.
    fn fields(&mut self, ui: &mut Ui, source: Source<'_>, store: Option<&Store>) -> FieldValues {
        ui.ctx()
            .data_mut(|d| d.remove_temp::<Option<Field>>(reset_key()).flatten());
        self.sign_in.poll();
        self.sign_in_active = store.is_some();
        self.identity(ui, store);
        // A new folder changes the inherited values: the rows below read them from it.
        let inherited = self.inherited(source);
        let before = self.effective(&inherited);
        let mut eff = before.clone();
        #[cfg(test)]
        ui.ctx()
            .data_mut(|d| d.insert_temp(Id::unique("cf-shown-display"), eff.display));
        if let Some(check) = self.check.as_mut() {
            if check.found() == Some(false) {
                inline_bar(ui, BarKind::Warning, &HostCheck::warning(&check.host), &[]);
            }
        }
        let (folder, profile) = match source {
            Source::Defaults(_) => (false, false),
            Source::Store(_) => (
                self.draft.folder.is_some(),
                self.sign_in.profile().is_some(),
            ),
        };
        let inherit = Inherit {
            source: Some(inherit_source(folder, profile)),
            from: &inherited,
        };
        // The legacy switch shows the connection's own value only, so it has no inherited note.
        let legacy_inherit = Inherit {
            source: None,
            from: &inherited,
        };
        self.main_grid(ui, &mut eff, inherit, legacy_inherit);
        if self.is_vnc() {
            ui.checkbox(&mut self.draft.vnc_without_warning, VNC_NO_WARNING_SWITCH);
            muted_label(ui, VNC_NO_WARNING_NOTE);
        }
        let spacing = metrics(Platform::current()).item_spacing;
        let show_layout = !self.rdp_file;
        let vnc = self.is_vnc();
        let settings = &mut self.draft.settings;
        let advanced = CollapsingHeader::new("Advanced").show(ui, |ui| {
            Grid::new("connection-advanced")
                .num_columns(3)
                .spacing(spacing)
                .show(ui, |ui| {
                    if vnc {
                        vnc_advanced_rows(ui, settings, &mut eff, inherit);
                    } else {
                        advanced_rows(ui, &mut eff, inherit, show_layout);
                    }
                });
        });
        record(ui, "Advanced", advanced.header_response.id);
        self.follow_focus(ui);
        let reset = ui
            .ctx()
            .data_mut(|d| d.remove_temp::<Option<Field>>(reset_key()).flatten());
        FieldValues {
            inherited,
            before,
            eff,
            reset,
        }
    }

    /// The main grid: the own login or the account rows, the display rows and the legacy switch.
    fn main_grid(
        &mut self,
        ui: &mut Ui,
        eff: &mut ResolvedSettings,
        inherit: Inherit<'_>,
        legacy_inherit: Inherit<'_>,
    ) {
        let spacing = metrics(Platform::current()).item_spacing;
        let vnc = self.is_vnc();
        Grid::new("connection-fields")
            .num_columns(3)
            .spacing(spacing)
            .show(ui, |ui| {
                if self.sign_in_active {
                    self.own_login_rows(ui, eff, inherit);
                } else if vnc {
                    username_row(ui, eff, inherit);
                } else {
                    account_rows(ui, eff, inherit);
                }
                // VNC has no display, colour, TLS or legacy security settings.
                if !vnc {
                    display_rows(ui, eff, inherit);
                    older_tls_row(ui, eff, legacy_inherit);
                    legacy_row(ui, eff, legacy_inherit);
                }
            });
    }

    /// Scrolls the field that just got the focus (Tab) into view. Buttons outside the fields do
    /// not scroll.
    fn follow_focus(&mut self, ui: &mut Ui) {
        let focused = ui.ctx().memory(|m| m.focused());
        if focused == self.followed_focus {
            return;
        }
        self.followed_focus = focused;
        let rect = focused
            .and_then(|id| ui.ctx().read_response(id))
            .map(|response| response.rect);
        if let Some(rect) = rect.filter(|rect| ui.min_rect().contains(rect.center())) {
            ui.scroll_to_rect(rect, None);
        }
    }

    /// The host row, the display name row with the favourite star, and, when `store` is given,
    /// the folder and tag rows.
    fn identity(&mut self, ui: &mut Ui, store: Option<&Store>) {
        let spacing = metrics(Platform::current()).item_spacing;
        let height = ui.spacing().interact_size.y;
        let host_width = (ui.available_width() - LABEL_WIDTH - spacing.x).max(NAME_WIDTH);
        Grid::new("connection-identity")
            .num_columns(2)
            .spacing(spacing)
            .show(ui, |ui| {
                if !self.rdp_file {
                    self.protocol_row(ui);
                }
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
                if let Some(store) = store {
                    self.folder_row(ui, store);
                    self.sign_in_row(ui, store);
                    self.tags_row(ui, store);
                }
            });
    }

    /// The protocol drop-down: RDP or VNC. Switching back restores the RDP form.
    fn protocol_row(&mut self, ui: &mut Ui) {
        let label = label_cell(ui, "Protocol");
        ComboBox::from_id_salt("connection-protocol")
            .selected_text(protocol_label(self.draft.protocol))
            .width(FIELD_WIDTH)
            .show_ui(ui, |ui| {
                for protocol in [Protocol::Rdp, Protocol::Vnc] {
                    ui.selectable_value(
                        &mut self.draft.protocol,
                        protocol,
                        protocol_label(protocol),
                    );
                }
            })
            .response
            .labelled_by(label);
        ui.end_row();
    }

    /// True when the draft is a VNC connection.
    fn is_vnc(&self) -> bool {
        self.draft.protocol == Protocol::Vnc
    }

    /// The folder drop-down: "No folder" first, then every folder by its full path.
    fn folder_row(&mut self, ui: &mut Ui, store: &Store) {
        let label = label_cell(ui, "Folder");
        let selected = folder_label(store, self.draft.folder);
        let response = ComboBox::from_id_salt("connection-folder")
            .selected_text(selected)
            .show_ui(ui, |ui| {
                for (value, text) in folder_options(store) {
                    let response = ui.selectable_value(&mut self.draft.folder, value, text.clone());
                    record(ui, &format!("Folder entry {text}"), response.id);
                }
            })
            .response
            .labelled_by(label);
        record(ui, "Folder", response.id);
        ui.end_row();
    }

    /// The Sign-in drop-down: Inherit (naming what it gives), one entry per credential, and Own
    /// login. A note says when a save removes the own saved password.
    fn sign_in_row(&mut self, ui: &mut Ui, store: &Store) {
        let label = label_cell(ui, "Sign-in");
        let inherit = inherit_label(store, self.draft.folder);
        let mut choice = self.sign_in.choice();
        let selected = match choice {
            Choice::Inherit => inherit.clone(),
            Choice::Credential(id) => credential_name(store, id),
            Choice::Own => OWN_LOGIN.to_owned(),
        };
        let response = ComboBox::from_id_salt("connection-sign-in")
            .selected_text(selected)
            .width(FIELD_WIDTH)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut choice, Choice::Inherit, inherit.as_str());
                for profile in store.profiles() {
                    let text = profile.name.as_str();
                    ui.selectable_value(&mut choice, Choice::Credential(profile.id), text);
                }
                ui.selectable_value(&mut choice, Choice::Own, OWN_LOGIN);
            })
            .response
            .labelled_by(label);
        record(ui, "Sign-in", response.id);
        self.sign_in.pick(choice);
        ui.end_row();
        if self.sign_in.removal_note() {
            label_cell(ui, "");
            muted_label(ui, REMOVED_NOTE);
            ui.end_row();
        }
    }

    /// The rows of an own login: user name and domain, and the password when the keychain may
    /// change. Nothing is drawn for a connection that uses a credential or the folders.
    fn own_login_rows(&mut self, ui: &mut Ui, eff: &mut ResolvedSettings, inherit: Inherit<'_>) {
        if !self.sign_in.is_own() {
            return;
        }
        if self.is_vnc() {
            username_row(ui, eff, inherit);
        } else {
            account_rows(ui, eff, inherit);
        }
        if self.keychain {
            self.password_row(ui);
        }
    }

    /// The password field: never shows a saved password; "Unchanged" stands for it.
    fn password_row(&mut self, ui: &mut Ui) {
        let label = label_cell(ui, "Password");
        let hint = self.sign_in.password_hint();
        let response = ui
            .add(
                TextEdit::singleline(self.sign_in.password_mut())
                    .id(Id::unique(PASSWORD_FIELD))
                    .password(true)
                    .hint_text(hint)
                    .desired_width(FIELD_WIDTH),
            )
            .labelled_by(label);
        record(ui, "Password", response.id);
        ui.end_row();
    }

    /// The Tags field (comma separated) and, below it, up to five existing tags that complete
    /// the word being typed.
    fn tags_row(&mut self, ui: &mut Ui, store: &Store) {
        let label = label_cell(ui, "Tags");
        let response = ui
            .add(
                TextEdit::singleline(&mut self.tags_text)
                    .id(Id::unique(TAGS_FIELD))
                    .desired_width(FIELD_WIDTH)
                    .hint_text("web, production"),
            )
            .labelled_by(label);
        record(ui, "Tags", response.id);
        self.draft.tags = split_tags(&self.tags_text);
        ui.end_row();
        let suggestions = tag_suggestions(&self.tags_text, &store.all_tags());
        if suggestions.is_empty() {
            return;
        }
        label_cell(ui, "");
        let mut picked = None;
        ui.horizontal_wrapped(|ui| {
            for tag in &suggestions {
                let response = ui.small_button(tag);
                record(ui, &format!("Tag {tag}"), response.id);
                if response.clicked() {
                    picked = Some(tag.clone());
                }
            }
        });
        ui.end_row();
        if let Some(tag) = picked {
            self.complete_tag(&tag);
        }
    }

    /// Turns a button into an outcome. Errors keep the dialog open.
    fn submit(
        &mut self,
        action: DialogAction,
        eff: &mut ResolvedSettings,
        inherited: &ResolvedSettings,
    ) -> Option<FormOutcome> {
        if action == DialogAction::Cancel {
            return Some(FormOutcome::Cancel);
        }
        match self.finish(eff, inherited) {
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
        inherited: &ResolvedSettings,
    ) -> Result<Connection, Vec<String>> {
        self.secret_plan = None;
        let text = self.draft.host.clone();
        let vnc = self.is_vnc();
        if vnc {
            // The host text may carry the port: it is the connection's own VNC port.
            let mut port = self.draft.settings.port.unwrap_or(VNC_DEFAULT_PORT);
            take_host(&mut self.draft, &mut port, &text).map_err(|e| vec![e])?;
            self.draft.settings.port = (port != VNC_DEFAULT_PORT).then_some(port);
        } else {
            take_host(&mut self.draft, &mut eff.port, &text).map_err(|e| vec![e])?;
        }
        let name = self.draft.name.trim().to_owned();
        self.draft.name = if name.is_empty() {
            auto_name(&self.draft.host)
        } else {
            name
        };
        store_form(eff, inherited, &mut self.draft.settings, vnc);
        if vnc {
            clear_rdp_only(&mut self.draft.settings);
        } else {
            self.draft.vnc_without_warning = false;
        }
        if self.sign_in_active {
            self.apply_sign_in(eff).map_err(|e| vec![e])?;
        }
        self.errors.clear();
        Ok(self.draft.clone())
    }

    /// Writes the Sign-in choice into the draft (the credential, and no own user unless Own
    /// login) and plans the keychain work of the own password.
    fn apply_sign_in(&mut self, eff: &ResolvedSettings) -> Result<(), String> {
        let user = eff.username.as_deref().unwrap_or("");
        let own = self
            .sign_in
            .own_secret(user, eff.domain.as_deref(), self.keychain)?;
        self.sign_in.clear_login(&mut self.draft.settings);
        self.draft.profile = self.sign_in.profile();
        self.secret_plan = match own {
            OwnSecret::Keep => None,
            own => Some(SecretPlan {
                id: self.draft.id,
                own,
            }),
        };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrolink_core::model::Folder;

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

    /// One egui frame: requests `focus` first, then presses `keys`, and returns what `show`
    /// returns.
    fn press(
        ctx: &egui::Context,
        focus: Option<&str>,
        keys: &[egui::Key],
        mut show: impl FnMut(&egui::Context) -> Option<FormOutcome>,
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
        draw(ctx, events, |c| outcome = show(c));
        outcome
    }

    /// One egui frame: requests `focus` first, then presses `keys`, and returns the outcome.
    fn step(
        ctx: &egui::Context,
        form: &mut ConnectionForm,
        defaults: &ResolvedSettings,
        focus: Option<&str>,
        keys: &[egui::Key],
    ) -> Option<FormOutcome> {
        press(ctx, focus, keys, |c| form.show(c, defaults))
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
    fn older_tls_is_stored_only_when_the_connection_switches_it_on() {
        let inherited = ResolvedSettings::microsoft_rdp_direct();
        let mut own = ConnectionSettings::default();
        assert_eq!(saved_settings(&own, &inherited, false).older_tls, None);
        own.older_tls = Some(true);
        assert_eq!(
            saved_settings(&own, &inherited, false).older_tls,
            Some(true)
        );
        own.older_tls = Some(false);
        assert_eq!(saved_settings(&own, &inherited, false).older_tls, None);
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

    // -----------------------------------------------------------------------------------------
    // Folders, tags and inherited values (the store path).
    // -----------------------------------------------------------------------------------------

    /// A test context with the light theme applied.
    fn new_ctx() -> egui::Context {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        ctx
    }

    /// A store in a new temporary directory; the directory lives as long as `dir`.
    fn store_in(dir: &tempfile::TempDir) -> Store {
        let paths = ferrolink_core::store::StorePaths::in_dir(&dir.path().join("store"));
        Store::open(paths).expect("open store")
    }

    /// A folder with a fixed id, for the tests.
    fn folder(
        n: u128,
        name: &str,
        parent: Option<FolderId>,
        settings: ConnectionSettings,
    ) -> Folder {
        Folder {
            id: uuid::Uuid::from_u128(n),
            name: name.to_owned(),
            parent,
            settings,
            profile: None,
        }
    }

    /// Adds the folders in order; each parent must come before its children.
    fn add_folders(store: &mut Store, folders: Vec<Folder>) {
        for folder in folders {
            store.upsert_folder(folder).expect("folder is valid");
        }
    }

    /// A connection in `folder`, with a fixed id.
    fn connection_in(n: u128, folder: Option<FolderId>) -> Connection {
        let mut conn = Connection::new("10.0.0.1");
        conn.id = uuid::Uuid::from_u128(n);
        conn.folder = folder;
        conn
    }

    /// Frames of `form` in `store` until the Save button is pressed with Enter; returns the
    /// saved connection.
    fn save_in(ctx: &egui::Context, form: &mut ConnectionForm, store: &Store) -> Connection {
        for _ in 0..4 {
            press(ctx, None, &[], |c| form.show_in_store(c, store));
        }
        match press(ctx, Some("Save"), &[egui::Key::Enter], |c| {
            form.show_in_store(c, store)
        }) {
            Some(FormOutcome::Save(conn)) => conn,
            other => panic!("expected save, got {other:?}"),
        }
    }

    /// Whether a frame of `form` in `store` draws the Folder row (the .rdp editor has none).
    fn folder_row_drawn(form: &mut ConnectionForm, store: &Store) -> bool {
        let ctx = new_ctx();
        for _ in 0..2 {
            press(&ctx, None, &[], |c| form.show_in_store(c, store));
        }
        ctx.data(|d| d.get_temp::<egui::Id>(egui::Id::unique(("cf-widget", "Folder"))))
            .is_some()
    }

    #[test]
    fn inherited_value_from_folder_is_not_stored() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = store_in(&dir);
        add_folders(
            &mut store,
            vec![folder(
                1,
                "Office",
                None,
                ConnectionSettings {
                    display: Some(DisplayMode::Fullscreen),
                    username: Some("alice".to_owned()),
                    ..ConnectionSettings::default()
                },
            )],
        );
        let ctx = new_ctx();
        let conn = connection_in(2, Some(uuid::Uuid::from_u128(1)));
        let saved = save_in(&ctx, &mut ConnectionForm::edit(&conn), &store);
        assert_eq!(
            saved.settings.display, None,
            "the folder's display is inherited"
        );
        assert_eq!(
            saved.settings.username, None,
            "the folder's user is inherited"
        );
    }

    #[test]
    fn changing_folder_updates_inherited_rows() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = store_in(&dir);
        add_folders(
            &mut store,
            vec![
                folder(
                    1,
                    "A",
                    None,
                    ConnectionSettings {
                        display: Some(DisplayMode::Fullscreen),
                        ..ConnectionSettings::default()
                    },
                ),
                folder(
                    3,
                    "B",
                    None,
                    ConnectionSettings {
                        display: Some(DisplayMode::Fixed {
                            width: 1024,
                            height: 768,
                        }),
                        ..ConnectionSettings::default()
                    },
                ),
            ],
        );
        let ctx = new_ctx();
        let mut form = ConnectionForm::edit(&connection_in(2, Some(uuid::Uuid::from_u128(1))));
        for _ in 0..2 {
            press(&ctx, None, &[], |c| form.show_in_store(c, &store));
        }
        form.draft.folder = Some(uuid::Uuid::from_u128(3));
        press(&ctx, None, &[], |c| form.show_in_store(c, &store));
        let shown = ctx.data(|d| d.get_temp::<DisplayMode>(Id::unique("cf-shown-display")));
        assert_eq!(
            shown,
            Some(DisplayMode::Fixed {
                width: 1024,
                height: 768
            }),
            "the row shows the value of the new folder in the frame of the change"
        );
        let saved = save_in(&ctx, &mut form, &store);
        assert_eq!(
            saved.settings.display, None,
            "the value of the old folder is not stored against the new one"
        );
    }

    #[test]
    fn changing_folder_keeps_overrides() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = store_in(&dir);
        add_folders(
            &mut store,
            vec![
                folder(1, "A", None, ConnectionSettings::default()),
                folder(
                    3,
                    "B",
                    None,
                    ConnectionSettings {
                        display: Some(DisplayMode::Fullscreen),
                        ..ConnectionSettings::default()
                    },
                ),
            ],
        );
        let own = DisplayMode::Fixed {
            width: 1280,
            height: 720,
        };
        let mut conn = connection_in(2, Some(uuid::Uuid::from_u128(1)));
        conn.settings.username = Some("bob".to_owned());
        conn.settings.display = Some(own);
        let ctx = new_ctx();
        let mut form = ConnectionForm::edit(&conn);
        press(&ctx, None, &[], |c| form.show_in_store(c, &store));
        form.draft.folder = Some(uuid::Uuid::from_u128(3));
        let saved = save_in(&ctx, &mut form, &store);
        assert_eq!(saved.settings.username.as_deref(), Some("bob"));
        assert_eq!(saved.settings.display, Some(own), "the own value survives");
    }

    #[test]
    fn nearest_folder_wins_in_the_form() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = store_in(&dir);
        add_folders(
            &mut store,
            vec![
                folder(
                    1,
                    "Root",
                    None,
                    ConnectionSettings {
                        display: Some(DisplayMode::Fullscreen),
                        ..ConnectionSettings::default()
                    },
                ),
                folder(
                    2,
                    "Child",
                    Some(uuid::Uuid::from_u128(1)),
                    ConnectionSettings {
                        display: Some(DisplayMode::Fixed {
                            width: 800,
                            height: 600,
                        }),
                        ..ConnectionSettings::default()
                    },
                ),
            ],
        );
        let conn = connection_in(9, Some(uuid::Uuid::from_u128(2)));
        let form = ConnectionForm::edit(&conn);
        assert_eq!(
            form.inherited(Source::Store(&store)).display,
            DisplayMode::Fixed {
                width: 800,
                height: 600
            },
            "the child folder wins over its parent and the defaults"
        );
        let ctx = new_ctx();
        let saved = save_in(&ctx, &mut ConnectionForm::edit(&conn), &store);
        assert_eq!(saved.settings.display, None);
    }

    #[test]
    fn legacy_from_folder_or_defaults_shows_off() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = store_in(&dir);
        add_folders(
            &mut store,
            vec![folder(
                1,
                "Old",
                None,
                ConnectionSettings {
                    legacy_security: Some(true),
                    ..ConnectionSettings::default()
                },
            )],
        );
        store
            .set_default_overrides(ConnectionSettings {
                legacy_security: Some(true),
                ..ConnectionSettings::default()
            })
            .expect("defaults saved");
        let ctx = new_ctx();
        let in_folder = connection_in(2, Some(uuid::Uuid::from_u128(1)));
        let form = ConnectionForm::edit(&in_folder);
        assert!(
            !form
                .effective(&form.inherited(Source::Store(&store)))
                .legacy_security
        );
        let saved = save_in(&ctx, &mut ConnectionForm::edit(&in_folder), &store);
        assert_eq!(
            saved.settings.legacy_security, None,
            "a folder does not turn it on"
        );

        let loose = connection_in(3, None);
        let saved = save_in(&ctx, &mut ConnectionForm::edit(&loose), &store);
        assert_eq!(
            saved.settings.legacy_security, None,
            "the defaults do not turn it on"
        );
    }

    #[test]
    fn tags_round_trip_and_are_cleaned() {
        assert_eq!(
            split_tags(" a ,, A, b "),
            vec!["a".to_owned(), "b".to_owned()]
        );
        assert_eq!(join_tags(&["a".to_owned(), "b".to_owned()]), "a, b");

        let dir = tempfile::tempdir().expect("tempdir");
        let store = store_in(&dir);
        let mut conn = connection_in(2, None);
        conn.tags = vec!["web".to_owned(), "prod".to_owned()];
        let ctx = new_ctx();
        let mut form = ConnectionForm::edit(&conn);
        press(&ctx, None, &[], |c| form.show_in_store(c, &store));
        assert_eq!(form.tags_text, "web, prod", "tags show as a comma list");
        form.tags_text = "web, Prod, web,  , db".to_owned();
        let saved = save_in(&ctx, &mut form, &store);
        assert_eq!(
            saved.tags,
            vec!["web".to_owned(), "Prod".to_owned(), "db".to_owned()],
            "tags are split, cleaned and de-duplicated ignoring case"
        );
    }

    #[test]
    fn tag_suggestion_completes_the_word() {
        let existing: Vec<String> = ["web", "server", "Serv-B", "prod"]
            .iter()
            .map(|t| (*t).to_owned())
            .collect();
        assert_eq!(tag_suggestions("ser", &existing), ["server", "Serv-B"]);
        assert_eq!(tag_suggestions("SER", &existing), ["server", "Serv-B"]);
        assert_eq!(tag_suggestions("web, s", &existing), ["server", "Serv-B"]);
        assert!(
            tag_suggestions("web, ", &existing).is_empty(),
            "no word typed"
        );
        assert!(
            tag_suggestions("web, web", &existing).is_empty(),
            "already listed"
        );
        assert_eq!(complete_tag("web, ser", "server"), "web, server");
        assert_eq!(complete_tag("ser", "server"), "server");

        let many: Vec<String> = (0..9).map(|i| format!("t{i}")).collect();
        assert_eq!(tag_suggestions("t", &many).len(), MAX_SUGGESTIONS);
    }

    #[test]
    fn folder_and_tags_count_as_changes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = store_in(&dir);
        add_folders(
            &mut store,
            vec![folder(1, "A", None, ConnectionSettings::default())],
        );
        let ctx = new_ctx();
        let mut form = ConnectionForm::edit(&connection_in(2, None));
        press(&ctx, None, &[], |c| form.show_in_store(c, &store));
        press(&ctx, None, &[], |c| form.show_in_store(c, &store));
        form.draft.folder = Some(uuid::Uuid::from_u128(1));
        let outcome = press(&ctx, None, &[egui::Key::Escape], |c| {
            form.show_in_store(c, &store)
        });
        assert_eq!(outcome, None, "a folder change asks first");
        assert!(form.asking);

        let mut form = ConnectionForm::edit(&connection_in(3, None));
        press(&ctx, None, &[], |c| form.show_in_store(c, &store));
        form.tags_text = "web".to_owned();
        let outcome = press(&ctx, None, &[egui::Key::Escape], |c| {
            form.show_in_store(c, &store)
        });
        assert_eq!(outcome, None, "a tag change asks first");
        assert!(form.asking);
    }

    #[test]
    fn untidy_tags_do_not_ask() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store_in(&dir);
        let mut conn = connection_in(2, Some(uuid::Uuid::from_u128(77)));
        conn.tags = vec!["  web ".to_owned(), String::new(), "WEB".to_owned()];
        let ctx = new_ctx();
        let mut form = ConnectionForm::edit(&conn);
        press(&ctx, None, &[], |c| form.show_in_store(c, &store));
        assert_eq!(form.tags_text, "web", "the first frame cleans the tags");
        let outcome = press(&ctx, None, &[egui::Key::Escape], |c| {
            form.show_in_store(c, &store)
        });
        assert_eq!(
            outcome,
            Some(FormOutcome::Cancel),
            "opening and closing never asks"
        );
    }

    #[test]
    fn folder_rows_hidden_for_rdp_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store_in(&dir);
        let conn = connection_in(2, None);
        assert!(folder_row_drawn(&mut ConnectionForm::edit(&conn), &store));
        assert!(!folder_row_drawn(
            &mut ConnectionForm::edit_rdp(&conn),
            &store
        ));
        let ctx = new_ctx();
        let defaults = defaults();
        let mut form = ConnectionForm::edit(&conn);
        press(&ctx, None, &[], |c| form.show(c, &defaults));
        press(&ctx, None, &[], |c| form.show(c, &defaults));
        let drawn = ctx.data(|d| d.get_temp::<egui::Id>(egui::Id::unique(("cf-widget", "Folder"))));
        assert!(drawn.is_none(), "the plain show has no folder row");
    }

    #[test]
    fn missing_folder_shows_no_folder() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store_in(&dir);
        assert_eq!(
            folder_label(&store, Some(uuid::Uuid::from_u128(7))),
            NO_FOLDER
        );
        assert_eq!(folder_label(&store, None), NO_FOLDER);
        let conn = connection_in(2, Some(uuid::Uuid::from_u128(7)));
        let ctx = new_ctx();
        let mut form = ConnectionForm::edit(&conn);
        press(&ctx, None, &[], |c| form.show_in_store(c, &store));
        assert_eq!(
            form.draft.folder, None,
            "the first frame drops the missing folder"
        );
    }

    #[test]
    fn folder_options_sorted_by_path_with_no_folder_first() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = store_in(&dir);
        add_folders(
            &mut store,
            vec![
                folder(1, "beta", None, ConnectionSettings::default()),
                folder(2, "Alpha", None, ConnectionSettings::default()),
                folder(
                    3,
                    "Zeta",
                    Some(uuid::Uuid::from_u128(2)),
                    ConnectionSettings::default(),
                ),
            ],
        );
        let texts: Vec<String> = folder_options(&store).into_iter().map(|(_, t)| t).collect();
        assert_eq!(texts, [NO_FOLDER, "Alpha", "Alpha/Zeta", "beta"]);
    }

    #[test]
    fn new_in_folder_saves_there() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = store_in(&dir);
        add_folders(
            &mut store,
            vec![folder(5, "Web", None, ConnectionSettings::default())],
        );
        let ctx = new_ctx();
        let mut form = ConnectionForm::new_in_folder(Some(uuid::Uuid::from_u128(5)));
        form.draft.host = "10.0.0.1".to_owned();
        let saved = save_in(&ctx, &mut form, &store);
        assert_eq!(saved.folder, Some(uuid::Uuid::from_u128(5)));
    }

    /// Size of the windows the tests draw in unless they say otherwise.
    fn draw_size() -> egui::Vec2 {
        egui::vec2(800.0, 1100.0)
    }

    /// Size of the smallest launcher window.
    fn small_size() -> egui::Vec2 {
        egui::vec2(560.0, 480.0)
    }

    /// A Tab key press.
    fn key_event(key: egui::Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// One frame of `show` in a window of `size`, with `events`.
    fn frame_in(
        ctx: &egui::Context,
        size: egui::Vec2,
        events: Vec<egui::Event>,
        mut show: impl FnMut(&egui::Context) -> Option<FormOutcome>,
    ) -> Option<FormOutcome> {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            events,
            ..Default::default()
        };
        let mut outcome = None;
        let mut output = ctx.run_ui(input, |ui| outcome = show(ui.ctx()));
        output.textures_delta.clear();
        outcome
    }

    /// A pointer click at `pos`: the pointer moves there, then presses and releases, one frame
    /// each.
    fn click_in(
        ctx: &egui::Context,
        pos: egui::Pos2,
        mut show: impl FnMut(&egui::Context) -> Option<FormOutcome>,
    ) -> Option<FormOutcome> {
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame_in(
            ctx,
            draw_size(),
            vec![egui::Event::PointerMoved(pos)],
            &mut show,
        );
        frame_in(ctx, draw_size(), vec![button(true)], &mut show);
        frame_in(ctx, draw_size(), vec![button(false)], &mut show)
    }

    /// Frames without input until the dialog has settled in its size and place. The dialog moves
    /// a step per frame; with the taller Windows controls it takes a dozen.
    fn settle(
        ctx: &egui::Context,
        size: egui::Vec2,
        mut show: impl FnMut(&egui::Context) -> Option<FormOutcome>,
    ) {
        for _ in 0..20 {
            frame_in(ctx, size, vec![], &mut show);
        }
    }

    /// The centre of a control drawn in an earlier frame.
    fn center_of(ctx: &egui::Context, name: &str) -> egui::Pos2 {
        ctx.read_response(widget(ctx, name))
            .unwrap_or_else(|| panic!("{name} was not drawn"))
            .rect
            .center()
    }

    /// A store with six connections, each with one tag: web, wifi, wiki, winter, wiring, workshop.
    fn tagged_store(dir: &tempfile::TempDir) -> Store {
        let mut store = store_in(dir);
        for (n, tag) in ["web", "wiki", "wifi", "workshop", "wiring", "winter"]
            .iter()
            .enumerate()
        {
            let mut conn = connection_in(10 + n as u128, None);
            conn.tags = vec![(*tag).to_owned()];
            store.upsert_connection(conn).expect("connection saved");
        }
        store
    }

    /// Whether a rect lies inside a window of `size`.
    fn inside(rect: egui::Rect, size: egui::Vec2) -> bool {
        rect.min.x >= 0.0 && rect.min.y >= 0.0 && rect.max.x <= size.x && rect.max.y <= size.y
    }

    #[test]
    fn inherit_source_names_the_layers_that_apply() {
        assert_eq!(inherit_source(false, false), "Default");
        assert_eq!(inherit_source(true, false), "folder or Default");
        assert_eq!(inherit_source(false, true), "credential or Default");
        assert_eq!(inherit_source(true, true), "folder, credential or Default");
    }

    #[test]
    fn own_value_survives_a_folder_round_trip() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = store_in(&dir);
        add_folders(
            &mut store,
            vec![
                folder(1, "A", None, ConnectionSettings::default()),
                folder(
                    3,
                    "B",
                    None,
                    ConnectionSettings {
                        port: Some(3390),
                        ..ConnectionSettings::default()
                    },
                ),
            ],
        );
        let mut conn = connection_in(2, Some(uuid::Uuid::from_u128(1)));
        conn.settings.port = Some(3390);
        let ctx = new_ctx();
        let mut form = ConnectionForm::edit(&conn);
        for _ in 0..2 {
            press(&ctx, None, &[], |c| form.show_in_store(c, &store));
        }
        form.draft.folder = Some(uuid::Uuid::from_u128(3));
        for _ in 0..2 {
            press(&ctx, None, &[], |c| form.show_in_store(c, &store));
        }
        assert_eq!(
            form.draft.settings.port,
            Some(3390),
            "kept while folder B gives 3390"
        );
        form.draft.folder = Some(uuid::Uuid::from_u128(1));
        for _ in 0..2 {
            press(&ctx, None, &[], |c| form.show_in_store(c, &store));
        }
        assert_eq!(
            form.draft.settings.port,
            Some(3390),
            "kept back in folder A (3389)"
        );
        let saved = save_in(&ctx, &mut form, &store);
        assert_eq!(saved.settings.port, Some(3390), "the own value is saved");
    }

    #[test]
    fn form_fits_the_smallest_window() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = tagged_store(&dir);
        let ctx = new_ctx();
        let mut form = ConnectionForm::new_in_folder(None);
        form.draft.host = "10.0.0.1".to_owned();
        frame_in(&ctx, small_size(), vec![], |c| {
            form.show_in_store(c, &store)
        });
        let id = widget(&ctx, "Advanced");
        ctx.memory_mut(|m| m.request_focus(id));
        frame_in(&ctx, small_size(), vec![key_event(egui::Key::Space)], |c| {
            form.show_in_store(c, &store)
        });
        form.tags_text = "w".to_owned();
        form.errors = vec!["Line 1, column 1: test error".to_owned()];
        form.asking = true;
        for _ in 0..3 {
            frame_in(&ctx, small_size(), vec![], |c| {
                form.show_in_store(c, &store)
            });
        }
        // The suggestions are drawn: the lookup panics otherwise.
        let _ = widget(&ctx, "Tag wifi");
        let dialog = ctx
            .memory(|m| m.area_rect(egui::Id::unique("connection-form")))
            .expect("the dialog is shown");
        assert!(
            inside(dialog, small_size()),
            "dialog {dialog:?} leaves the window"
        );
        for name in ["Cancel", "Save", "Save and connect"] {
            let button = ctx.read_response(widget(&ctx, name)).expect("button drawn");
            assert!(
                inside(button.rect, small_size()),
                "{name} is outside the window"
            );
        }
    }

    #[test]
    fn tab_scrolls_the_focused_field_into_view() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store_in(&dir);
        let ctx = new_ctx();
        let mut form = ConnectionForm::edit(&Connection::new("10.0.0.1"));
        frame_in(&ctx, small_size(), vec![], |c| {
            form.show_in_store(c, &store)
        });
        let id = widget(&ctx, "Advanced");
        ctx.memory_mut(|m| m.request_focus(id));
        frame_in(&ctx, small_size(), vec![key_event(egui::Key::Space)], |c| {
            form.show_in_store(c, &store)
        });
        settle(&ctx, small_size(), |c| form.show_in_store(c, &store));
        let target = widget(&ctx, "Keyboard layout");
        for _ in 0..60 {
            if ctx.memory(|m| m.focused()) == Some(target) {
                break;
            }
            frame_in(&ctx, small_size(), vec![key_event(egui::Key::Tab)], |c| {
                form.show_in_store(c, &store)
            });
        }
        assert_eq!(
            ctx.memory(|m| m.focused()),
            Some(target),
            "Tab reached the field"
        );
        for _ in 0..2 {
            frame_in(&ctx, small_size(), vec![], |c| {
                form.show_in_store(c, &store)
            });
        }
        let rect = ctx.read_response(target).expect("field drawn").rect;
        assert!(
            inside(rect, small_size()),
            "the focused field {rect:?} is not in view"
        );
    }

    #[test]
    fn drop_down_opens_over_the_scroll_edge() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store_in(&dir);
        let ctx = new_ctx();
        let mut form = ConnectionForm::edit(&Connection::new("10.0.0.1"));
        frame_in(&ctx, small_size(), vec![], |c| {
            form.show_in_store(c, &store)
        });
        let id = widget(&ctx, "Advanced");
        ctx.memory_mut(|m| m.request_focus(id));
        frame_in(&ctx, small_size(), vec![key_event(egui::Key::Space)], |c| {
            form.show_in_store(c, &store)
        });
        frame_in(&ctx, small_size(), vec![], |c| {
            form.show_in_store(c, &store)
        });
        let id = widget(&ctx, "Keyboard layout");
        ctx.memory_mut(|m| m.request_focus(id));
        frame_in(&ctx, small_size(), vec![key_event(egui::Key::Space)], |c| {
            form.show_in_store(c, &store)
        });
        assert!(egui::Popup::is_any_open(&ctx), "the drop-down opened");
    }

    #[test]
    fn pointer_click_completes_a_tag_suggestion() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = tagged_store(&dir);
        let ctx = new_ctx();
        let mut form = ConnectionForm::new_in_folder(None);
        form.draft.host = "10.0.0.1".to_owned();
        settle(&ctx, draw_size(), |c| form.show_in_store(c, &store));
        form.tags_text = "wi".to_owned();
        settle(&ctx, draw_size(), |c| form.show_in_store(c, &store));
        let pos = center_of(&ctx, "Tag wiki");
        click_in(&ctx, pos, |c| form.show_in_store(c, &store));
        press(&ctx, None, &[], |c| form.show_in_store(c, &store));
        assert_eq!(form.tags_text, "wiki", "the click completed the word");
        assert_eq!(form.draft.tags, ["wiki".to_owned()]);
    }

    #[test]
    fn pointer_click_changes_the_folder() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = store_in(&dir);
        add_folders(
            &mut store,
            vec![
                folder(1, "Office", None, ConnectionSettings::default()),
                folder(2, "Lab", None, ConnectionSettings::default()),
            ],
        );
        let ctx = new_ctx();
        let mut form = ConnectionForm::edit(&connection_in(9, None));
        settle(&ctx, draw_size(), |c| form.show_in_store(c, &store));
        let combo = center_of(&ctx, "Folder");
        click_in(&ctx, combo, |c| form.show_in_store(c, &store));
        press(&ctx, None, &[], |c| form.show_in_store(c, &store));
        let entry = center_of(&ctx, "Folder entry Lab");
        click_in(&ctx, entry, |c| form.show_in_store(c, &store));
        assert_eq!(
            form.draft.folder,
            Some(uuid::Uuid::from_u128(2)),
            "Lab was chosen"
        );
    }

    #[test]
    fn undone_edits_do_not_ask() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = store_in(&dir);
        add_folders(
            &mut store,
            vec![folder(
                1,
                "Office",
                None,
                ConnectionSettings {
                    username: Some("alice".to_owned()),
                    ..ConnectionSettings::default()
                },
            )],
        );
        let in_office = connection_in(2, Some(uuid::Uuid::from_u128(1)));

        // A text field: a character typed and deleted again.
        let ctx = new_ctx();
        let mut form = ConnectionForm::edit(&in_office);
        settle(&ctx, draw_size(), |c| form.show_in_store(c, &store));
        ctx.memory_mut(|m| m.request_focus(egui::Id::unique(USERNAME_FIELD)));
        frame_in(
            &ctx,
            draw_size(),
            vec![egui::Event::Text("x".to_owned())],
            |c| form.show_in_store(c, &store),
        );
        frame_in(
            &ctx,
            draw_size(),
            vec![key_event(egui::Key::Backspace)],
            |c| form.show_in_store(c, &store),
        );
        let outcome = frame_in(&ctx, draw_size(), vec![key_event(egui::Key::Escape)], |c| {
            form.show_in_store(c, &store)
        });
        assert_eq!(
            outcome,
            Some(FormOutcome::Cancel),
            "a typed and deleted character does not ask"
        );

        // The legacy switch: on, then off again.
        let ctx = new_ctx();
        let mut form = ConnectionForm::edit(&connection_in(3, None));
        settle(&ctx, draw_size(), |c| form.show_in_store(c, &store));
        press(&ctx, Some(LEGACY_SWITCH), &[egui::Key::Space], |c| {
            form.show_in_store(c, &store)
        });
        press(&ctx, Some(LEGACY_SWITCH), &[egui::Key::Space], |c| {
            form.show_in_store(c, &store)
        });
        let outcome = press(&ctx, None, &[egui::Key::Escape], |c| {
            form.show_in_store(c, &store)
        });
        assert_eq!(
            outcome,
            Some(FormOutcome::Cancel),
            "switched on and off does not ask"
        );

        // A choice: Full screen, then Fit window again.
        let ctx = new_ctx();
        let mut form = ConnectionForm::edit(&connection_in(4, None));
        settle(&ctx, draw_size(), |c| form.show_in_store(c, &store));
        let combo = center_of(&ctx, "Display");
        click_in(&ctx, combo, |c| form.show_in_store(c, &store));
        press(&ctx, None, &[], |c| form.show_in_store(c, &store));
        let full = center_of(&ctx, "Display Full screen");
        click_in(&ctx, full, |c| form.show_in_store(c, &store));
        assert_eq!(
            form.draft.settings.display,
            Some(DisplayMode::Fullscreen),
            "the choice was made"
        );
        settle(&ctx, draw_size(), |c| form.show_in_store(c, &store));
        let combo = center_of(&ctx, "Display");
        click_in(&ctx, combo, |c| form.show_in_store(c, &store));
        press(&ctx, None, &[], |c| form.show_in_store(c, &store));
        let fit = center_of(&ctx, "Display Fit window");
        click_in(&ctx, fit, |c| form.show_in_store(c, &store));
        settle(&ctx, draw_size(), |c| form.show_in_store(c, &store));
        let outcome = press(&ctx, None, &[egui::Key::Escape], |c| {
            form.show_in_store(c, &store)
        });
        assert_eq!(
            outcome,
            Some(FormOutcome::Cancel),
            "the choice taken back does not ask"
        );
    }

    #[test]
    fn reset_link_with_pointer_click_clears_own_port() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store_in(&dir);
        let ctx = new_ctx();
        let mut conn = connection_in(2, None);
        conn.settings.port = Some(3390);
        let mut form = ConnectionForm::edit(&conn);
        settle(&ctx, draw_size(), |c| form.show_in_store(c, &store));
        let advanced = center_of(&ctx, "Advanced");
        click_in(&ctx, advanced, |c| form.show_in_store(c, &store));
        settle(&ctx, draw_size(), |c| form.show_in_store(c, &store));
        let reset = center_of(&ctx, "reset Port");
        click_in(&ctx, reset, |c| form.show_in_store(c, &store));
        press(&ctx, None, &[], |c| form.show_in_store(c, &store));
        assert_eq!(
            form.draft.settings.port, None,
            "the reset clears the own port"
        );
        let inherited = form.inherited(Source::Store(&store));
        assert_eq!(
            form.effective(&inherited).port,
            inherited.port,
            "the shown port is inherited"
        );
        let saved = save_in(&ctx, &mut form, &store);
        assert_eq!(saved.settings.port, None, "the saved port is inherited");
    }

    #[test]
    fn stale_reset_from_another_dialog_does_not_reset_a_later_form() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store_in(&dir);
        // A reset click in another dialog (the folder form) leaves its flag behind.
        let ctx = new_ctx();
        // The folder form's frame: its reset link was clicked and it left the flag behind.
        frame_in(&ctx, draw_size(), vec![], |c| {
            c.data_mut(|d| d.insert_temp(reset_key(), Some(Field::Port)));
            None
        });
        let mut conn = connection_in(2, None);
        conn.settings.port = Some(3390);
        let mut form = ConnectionForm::edit(&conn);
        settle(&ctx, draw_size(), |c| form.show_in_store(c, &store));
        assert_eq!(
            form.draft.settings.port,
            Some(3390),
            "the later form keeps its port"
        );
    }

    #[test]
    fn legacy_switched_on_is_saved_later() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store_in(&dir);
        let ctx = new_ctx();
        let mut form = ConnectionForm::edit(&connection_in(2, None));
        settle(&ctx, draw_size(), |c| form.show_in_store(c, &store));
        press(&ctx, Some(LEGACY_SWITCH), &[egui::Key::Space], |c| {
            form.show_in_store(c, &store)
        });
        for _ in 0..5 {
            press(&ctx, None, &[], |c| form.show_in_store(c, &store));
        }
        let saved = save_in(&ctx, &mut form, &store);
        assert_eq!(
            saved.settings.legacy_security,
            Some(true),
            "switched on is stored as true"
        );
    }

    // -----------------------------------------------------------------------------------------
    // Sign-in: the selector, the own login and its password (1.0 credentials).
    // -----------------------------------------------------------------------------------------

    /// A store with the credential "Admins" (id 40).
    fn store_with_credential(dir: &tempfile::TempDir) -> Store {
        let mut store = store_in(dir);
        let admins = ferrolink_core::model::Profile {
            id: uuid::Uuid::from_u128(40),
            name: "Admins".to_owned(),
            settings: ConnectionSettings::default(),
            notes: String::new(),
        };
        store.upsert_profile(admins).expect("save credential");
        store
    }

    /// The id of the test credential "Admins".
    fn admins() -> uuid::Uuid {
        uuid::Uuid::from_u128(40)
    }

    /// Frames of `form` until its saved-password check answered, or until the frames run out.
    fn settle_check(ctx: &egui::Context, form: &mut ConnectionForm, store: &Store) {
        for _ in 0..200 {
            press(ctx, None, &[], |c| form.show_in_store(c, store));
            if form.sign_in.saved().is_some() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// A check of `conn`'s saved password, answered by a store that holds it (`saved`) or not.
    fn check_for(
        ctx: &egui::Context,
        conn: &Connection,
        saved: bool,
    ) -> crate::dialogs::sign_in::SavedPasswordCheck {
        let memory = std::sync::Arc::new(ferrolink_secrets::MemoryStore::default());
        if saved {
            let key = ferrolink_secrets::SecretKey::Connection(conn.id);
            let creds = ferrolink_secrets::Credentials::from_input(
                "bob",
                None,
                secrecy::SecretString::from("kept"),
            );
            ferrolink_secrets::SecretStore::set(memory.as_ref(), &key, &creds)
                .expect("store test secret");
        }
        let secrets: std::sync::Arc<dyn ferrolink_secrets::SecretStore> = memory;
        crate::dialogs::sign_in::SavedPasswordCheck::start(secrets, ctx.clone(), conn.id)
            .expect("start the check")
    }

    #[test]
    fn sign_in_credential_is_saved_without_own_user() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store_with_credential(&dir);
        let ctx = new_ctx();
        let mut conn = connection_in(1, None);
        conn.settings.username = Some("bob".to_owned());
        let mut form = ConnectionForm::edit(&conn);
        form.sign_in.pick(Choice::Credential(admins()));
        let saved = save_in(&ctx, &mut form, &store);
        assert_eq!(saved.profile, Some(admins()));
        assert_eq!(saved.settings.username, None);
        assert!(
            form.take_secret_plan().is_none(),
            "no keychain work for a credential"
        );
    }

    #[test]
    fn sign_in_own_login_saves_user_and_no_credential() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store_with_credential(&dir);
        let ctx = new_ctx();
        let mut conn = connection_in(2, None);
        conn.profile = Some(admins());
        let mut form = ConnectionForm::edit(&conn);
        assert_eq!(form.sign_in.choice(), Choice::Credential(admins()));
        form.sign_in.pick(Choice::Own);
        form.draft.settings.username = Some("alice".to_owned());
        let saved = save_in(&ctx, &mut form, &store);
        assert_eq!(saved.profile, None);
        assert_eq!(saved.settings.username.as_deref(), Some("alice"));
    }

    #[test]
    fn sign_in_initial_choice_for_the_four_cases() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store_with_credential(&dir);
        let ctx = new_ctx();
        let mut with_credential = connection_in(3, None);
        with_credential.profile = Some(admins());
        let form = ConnectionForm::edit(&with_credential);
        assert_eq!(form.sign_in.choice(), Choice::Credential(admins()));
        let mut own = connection_in(4, None);
        own.settings.username = Some("bob".to_owned());
        assert_eq!(ConnectionForm::edit(&own).sign_in.choice(), Choice::Own);
        let plain = connection_in(5, None);
        assert_eq!(
            ConnectionForm::edit(&plain).sign_in.choice(),
            Choice::Inherit
        );
        let mut saved = ConnectionForm::edit(&plain);
        saved.set_saved_check(Some(check_for(&ctx, &plain, true)));
        settle_check(&ctx, &mut saved, &store);
        assert_eq!(saved.sign_in.choice(), Choice::Own);
        assert_eq!(saved.sign_in.saved(), Some(true));
    }

    #[test]
    fn own_saved_password_is_removed_only_when_found_and_not_own() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store_with_credential(&dir);
        let ctx = new_ctx();
        let conn = connection_in(6, None);
        let mut found = ConnectionForm::edit(&conn);
        found.set_saved_check(Some(check_for(&ctx, &conn, true)));
        settle_check(&ctx, &mut found, &store);
        found.sign_in.pick(Choice::Inherit);
        save_in(&ctx, &mut found, &store);
        let plan = found
            .take_secret_plan()
            .expect("the saved password is removed");
        assert_eq!(plan.id, conn.id);
        assert!(matches!(plan.own, OwnSecret::Remove));
        let mut unknown = ConnectionForm::edit(&conn);
        unknown.sign_in.pick(Choice::Inherit);
        save_in(&ctx, &mut unknown, &store);
        assert!(
            unknown.take_secret_plan().is_none(),
            "an unknown state removed a password"
        );
    }

    #[test]
    fn cancel_after_a_sign_in_change_changes_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store_with_credential(&dir);
        let ctx = new_ctx();
        let conn = connection_in(7, None);
        let mut form = ConnectionForm::edit(&conn);
        form.sign_in.pick(Choice::Own);
        form.sign_in.password_mut().push_str("typed");
        for _ in 0..3 {
            press(&ctx, None, &[], |c| form.show_in_store(c, &store));
        }
        let outcome = press(&ctx, Some("Cancel"), &[Key::Enter], |c| {
            form.show_in_store(c, &store)
        });
        assert_eq!(outcome, Some(FormOutcome::Cancel));
        assert!(
            form.take_secret_plan().is_none(),
            "Cancel planned a keychain change"
        );
    }

    #[test]
    fn typed_own_password_is_planned_and_leaves_no_undo_history() {
        const SECRET: &str = "typed-own-password";
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store_with_credential(&dir);
        let ctx = new_ctx();
        let mut conn = connection_in(8, None);
        conn.settings.username = Some("CORP\\bob".to_owned());
        let mut form = ConnectionForm::edit(&conn);
        for _ in 0..2 {
            press(&ctx, None, &[], |c| form.show_in_store(c, &store));
        }
        ctx.memory_mut(|m| m.request_focus(Id::unique(PASSWORD_FIELD)));
        let typed = vec![egui::Event::Text(SECRET.to_owned())];
        draw(&ctx, typed, |c| {
            form.show_in_store(c, &store);
        });
        for _ in 0..4 {
            press(&ctx, None, &[], |c| form.show_in_store(c, &store));
        }
        assert_eq!(
            form.sign_in.password_mut().as_str(),
            SECRET,
            "the text did not reach the field"
        );
        assert!(
            undo_texts(&ctx).iter().all(|text| !text.contains(SECRET)),
            "the undo history holds the password"
        );
        save_in(&ctx, &mut form, &store);
        let plan = form
            .take_secret_plan()
            .expect("the typed password is written");
        let OwnSecret::Write(creds) = plan.own else {
            panic!("the typed password is not written");
        };
        assert_eq!(creds.username, "bob");
        assert_eq!(creds.domain.as_deref(), Some("CORP"));
        assert_eq!(
            secrecy::ExposeSecret::expose_secret(&creds.password),
            SECRET
        );
        assert!(
            form.sign_in.password_mut().is_empty(),
            "the field was not wiped"
        );
    }

    #[test]
    fn typed_own_password_without_user_name_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = store_with_credential(&dir);
        let ctx = new_ctx();
        let mut form = ConnectionForm::edit(&connection_in(9, None));
        form.sign_in.pick(Choice::Own);
        form.sign_in.password_mut().push_str("no-user");
        for _ in 0..3 {
            press(&ctx, None, &[], |c| form.show_in_store(c, &store));
        }
        let outcome = press(&ctx, Some("Save"), &[Key::Enter], |c| {
            form.show_in_store(c, &store)
        });
        assert_eq!(outcome, None, "the form saved without a user name");
        assert_eq!(
            form.errors,
            [crate::dialogs::sign_in::NEEDS_USER.to_owned()]
        );
        assert!(store.connections().is_empty(), "a connection was saved");
    }

    /// The texts egui's undo history of the own password field still holds.
    fn undo_texts(ctx: &egui::Context) -> Vec<String> {
        let Some(state) = egui::text_edit::TextEditState::load(ctx, Id::unique(PASSWORD_FIELD))
        else {
            return Vec::new();
        };
        let mut undoer = state.undoer();
        let current = (
            egui::text::CCursorRange::one(egui::text::CCursor::new(0)),
            String::new(),
        );
        let mut texts = Vec::new();
        while let Some((_, text)) = undoer.undo(&current) {
            texts.push(text.clone());
        }
        texts
    }

    /// Saves a form's draft through the same path as the Save button, without drawing it.
    fn finish_draft(form: &mut ConnectionForm) -> Connection {
        let defaults = defaults();
        let mut eff = resolve_settings(&form.draft.settings, &defaults);
        form.finish(&mut eff, &defaults).expect("saves")
    }

    #[test]
    fn vnc_connection_saves_protocol_and_no_rdp_overrides() {
        let mut conn = Connection::new("mac.example");
        conn.settings.domain = Some("LAB".to_owned());
        conn.settings.legacy_security = Some(true);
        conn.settings.display = Some(DisplayMode::Fullscreen);
        let mut form = ConnectionForm::edit(&conn);
        form.draft.protocol = Protocol::Vnc;
        form.draft.vnc_without_warning = true;
        let saved = finish_draft(&mut form);
        assert_eq!(saved.protocol, Protocol::Vnc);
        assert!(saved.vnc_without_warning);
        assert_eq!(saved.settings.domain, None);
        assert_eq!(saved.settings.legacy_security, None);
        assert_eq!(saved.settings.display, None);
    }

    #[test]
    fn discovered_computer_prefills_name_host_and_protocol() {
        let defaults = ResolvedSettings::microsoft_rdp_direct();
        let form =
            ConnectionForm::for_discovered(&defaults, "Studio", "192.168.1.20", Protocol::Vnc);
        assert_eq!(form.draft.name, "Studio");
        assert_eq!(form.draft.host, "192.168.1.20");
        assert_eq!(form.draft.protocol, Protocol::Vnc);
        assert!(form.name_edited, "the host must not rename the computer");
        assert_eq!(form.draft.settings.port, None, "the protocol's own port");
    }

    #[test]
    fn vnc_port_is_stored_only_when_it_differs_from_5900() {
        let mut form = ConnectionForm::new_with_defaults(&defaults());
        form.draft.host = "mac.example".to_owned();
        form.draft.protocol = Protocol::Vnc;
        form.draft.settings.port = Some(5900);
        assert_eq!(finish_draft(&mut form).settings.port, None);
        form.draft.settings.port = Some(5901);
        assert_eq!(finish_draft(&mut form).settings.port, Some(5901));
    }

    #[test]
    fn switching_back_to_rdp_saves_rdp_and_drops_the_warning_switch() {
        let mut form = ConnectionForm::new_with_defaults(&defaults());
        form.draft.host = "rdp.example".to_owned();
        form.draft.protocol = Protocol::Vnc;
        form.draft.vnc_without_warning = true;
        form.draft.protocol = Protocol::Rdp;
        let saved = finish_draft(&mut form);
        assert_eq!(saved.protocol, Protocol::Rdp);
        assert!(!saved.vnc_without_warning);
    }
}
