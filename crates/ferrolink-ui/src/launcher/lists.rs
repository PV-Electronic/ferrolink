//! The Favorites, Recent and All connections sections, and the footer row of the launcher.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use egui::{Align, Button, Color32, Label, Layout, RichText, Stroke, Ui};
use ferrolink_core::model::{ConnectResult, Connection, ConnectionId};
use ferrolink_core::store::state::visible_recents;
use ferrolink_core::store::Store;

use super::actions::Action;
use super::spawn::{LaunchTarget, DEFAULT_PORT};
use super::time::relative_time;
use super::tree_paint::{connect_button, Via};
use crate::dialogs::connection_form::HostInput;
use crate::session_state::SessionState;
use crate::theme::{metrics, palette, Platform};
use crate::widgets::{icon_button, muted_label, section_header, star_toggle};

/// Width of the host column of a saved row, in points.
const HOST_WIDTH: f32 = 160.0;

/// Where the second column (host, or time of a recent row) starts, from the list's left edge.
/// Every row uses it, so the columns line up at every depth.
const SECOND_COLUMN_X: f32 = 540.0;

/// Narrowest the name of a saved row is cut to, in points.
const NAME_MIN_WIDTH: f32 = 80.0;

/// The reported state of the servers that have a running session, by (host in lower case, port).
pub type OpenStates = HashMap<(String, u16), SessionState>;

/// Buttons in a row show their frame only under the pointer, so the list stays calm.
fn quiet_buttons(ui: &mut Ui) {
    let inactive = &mut ui.visuals_mut().widgets.inactive;
    inactive.weak_bg_fill = Color32::TRANSPARENT;
    inactive.bg_stroke = Stroke::NONE;
}

/// The width of the name column that starts at the cursor, and of the column after it.
fn column_widths(ui: &Ui) -> (f32, f32) {
    let gap = ui.spacing().item_spacing.x;
    let shared = ui.available_width() - gap;
    // In a narrow window the second column gives way before the name does.
    let second = (shared - NAME_MIN_WIDTH).clamp(0.0, HOST_WIDTH);
    let aligned = ui.clip_rect().left() + SECOND_COLUMN_X - ui.cursor().left() - gap;
    let name = aligned.min(shared - second).max(NAME_MIN_WIDTH);
    (name, second)
}

/// A column of fixed width: its content starts at the left and the next column does not move up.
fn column<R>(ui: &mut Ui, width: f32, height: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.allocate_ui_with_layout(
        egui::vec2(width, height),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_min_width(width);
            add(ui)
        },
    )
    .inner
}

/// The dot in front of a row: green connected, red error, gray not connected.
fn state_dot(ui: &mut Ui, open: &OpenStates, host: &str, port: u16, last_failed: bool) {
    let p = palette(ui.visuals().dark_mode);
    let (colour, text) = match open.get(&(host.to_lowercase(), port)) {
        Some(SessionState::Connected) => (p.success, "Connected"),
        Some(SessionState::Failed) => (p.danger, "Error"),
        Some(SessionState::Pending) => (p.muted, "Connecting"),
        None if last_failed => (p.danger, "Last attempt failed"),
        None => (p.muted, "Not connected"),
    };
    ui.label(RichText::new("\u{25cf}").color(colour))
        .on_hover_text(text);
}

/// Most recent connections listed.
const RECENT_ROWS: usize = 10;

/// What a menu entry does with a saved connection.
pub(super) type MenuAction = fn(&Connection) -> Action;

/// Direct entries before the More submenu, in order. The menu is drawn from these tables.
const MENU_BEFORE_MORE: [(&str, MenuAction); 4] = [
    (MENU_CONNECT, |conn| Action::Connect {
        target: LaunchTarget::Saved(conn.id),
        admin: false,
    }),
    (MENU_CONNECT_ADMIN, |conn| Action::Connect {
        target: LaunchTarget::Saved(conn.id),
        admin: true,
    }),
    (MENU_SSH_TERMINAL, |conn| Action::OpenSsh(conn.id)),
    (MENU_EDIT, |conn| Action::Edit(conn.id)),
];

/// Entries of the More submenu (2 to 6).
const MENU_MORE_ITEMS: [(&str, MenuAction); 5] = [
    (MENU_DUPLICATE, |conn| Action::Duplicate(conn.id)),
    (MENU_COPY_HOSTNAME, |conn| {
        Action::CopyHost(conn.host.clone())
    }),
    (MENU_MOVE, |conn| Action::MoveTo(conn.id)),
    (MENU_FORGET_PASSWORD, |conn| Action::ForgetPassword(conn.id)),
    (MENU_COPY_SSH_SCRIPT, |_| Action::CopySshScript),
];

/// Direct entries after the More submenu, below a separator.
const MENU_AFTER_MORE: [(&str, MenuAction); 1] = [(MENU_DELETE, |conn| Action::Delete(conn.id))];

/// Menu text: connect to the saved connection.
pub const MENU_CONNECT: &str = "Connect";
/// Menu text: connect with administrator rights.
pub const MENU_CONNECT_ADMIN: &str = "Connect as Admin";
/// Menu text: open `ssh` to the server in the platform's terminal.
pub const MENU_SSH_TERMINAL: &str = "Open SSH Terminal";
/// Menu text: copy the script that sets up an SSH server.
pub const MENU_COPY_SSH_SCRIPT: &str = "Copy SSH Setup Script";
/// Menu text: edit the connection; opens the form, so it carries the ellipsis.
pub const MENU_EDIT: &str = "Edit\u{2026}";
/// Menu text: the submenu with the less used commands.
pub const MENU_MORE: &str = "More";
/// Menu text: save a copy of the connection.
pub const MENU_DUPLICATE: &str = "Duplicate";
/// Name of the row icon that opens the remote desktop.
pub const CONNECT_SCREEN: &str = "Connect screen (RDP)";
/// Name of the row icon that opens the command line.
pub const CONNECT_CONSOLE: &str = "Connect console (SSH)";
/// Menu text: copy the host name to the clipboard.
pub const MENU_COPY_HOSTNAME: &str = "Copy Hostname";
/// Menu text: choose another folder for the connection; opens a dialog, so it carries the ellipsis.
pub const MENU_MOVE: &str = "Move to Folder\u{2026}";
/// Menu text: delete the saved password of this connection.
pub const MENU_FORGET_PASSWORD: &str = "Forget Saved Password";
/// Menu text: remove the connection (Undo is offered).
pub const MENU_DELETE: &str = "Delete";

/// One row of the Recent section.
#[derive(Debug, Clone, PartialEq)]
pub struct RecentRow {
    /// Saved connection name, or the host when the connection is not saved.
    pub label: String,
    /// The saved connection behind the row and whether it is a favorite.
    pub saved: Option<(ConnectionId, bool)>,
    /// What a click starts.
    pub target: LaunchTarget,
    /// Time of the attempt.
    pub at: DateTime<Utc>,
    /// Whether the last attempt did not connect.
    pub failed: bool,
    /// The stored entry this row shows, to remove it.
    pub connection_id: Option<ConnectionId>,
    /// Host and port of the stored entry.
    pub host: String,
    pub port: u16,
}

/// Saved favorites, in the stored order; those missing from the order follow, by name.
pub fn favorite_rows(store: &Store) -> Vec<&Connection> {
    let order = &store.state().favorites_order;
    let mut rows: Vec<&Connection> = store.connections().iter().filter(|c| c.favorite).collect();
    rows.sort_by_cached_key(|conn| {
        let position = order
            .iter()
            .position(|id| *id == conn.id)
            .unwrap_or(usize::MAX);
        (position, conn.name.to_lowercase())
    });
    rows
}

/// "name (host)", or the name alone when it is the host.
fn row_label(conn: &Connection) -> String {
    if conn.name.eq_ignore_ascii_case(&conn.host) {
        conn.name.clone()
    } else {
        format!("{} ({})", conn.name, conn.host)
    }
}

/// The newest recent entries, as rows.
pub fn recent_rows(store: &Store) -> Vec<RecentRow> {
    // A saved connection is matched by the port it really uses, inherited ones included. Only
    // connections on the recent host are resolved.
    visible_recents(store.state(), RECENT_ROWS)
        .into_iter()
        .map(|entry| {
            // A host that was tried before it was saved belongs to the saved connection too.
            let saved = entry
                .connection_id
                .and_then(|id| store.get(id))
                .or_else(|| {
                    store.connections().iter().find(|c| {
                        c.host.eq_ignore_ascii_case(&entry.host)
                            && store.resolve(c).port == entry.port
                    })
                });
            let target = match saved {
                Some(conn) => LaunchTarget::Saved(conn.id),
                None => LaunchTarget::Host(HostInput {
                    host: entry.host.clone(),
                    port: (entry.port != DEFAULT_PORT).then_some(entry.port),
                }),
            };
            RecentRow {
                label: saved.map_or_else(|| entry.host.clone(), row_label),
                saved: saved.map(|c| (c.id, c.favorite)),
                target,
                at: entry.at,
                failed: entry.result != ConnectResult::Connected,
                connection_id: entry.connection_id,
                host: entry.host.clone(),
                port: entry.port,
            }
        })
        .collect()
}

/// True when at least one saved connection is a favorite.
pub fn has_favorites(store: &Store) -> bool {
    store.connections().iter().any(|conn| conn.favorite)
}

/// The Favorites section: heading and rows, drawn only when a connection is a favorite. With
/// no favorite nothing is drawn, so the section appears and disappears with the last star.
pub fn favorites_section(
    ui: &mut Ui,
    store: &Store,
    open: &OpenStates,
    selected: Option<ConnectionId>,
    actions: &mut Vec<Action>,
) {
    if !has_favorites(store) {
        return;
    }
    section_header(ui, "Favorites");
    favorites(ui, store, open, selected, actions);
}

/// Draws the favorites: a star, the name and the host. A click connects.
fn favorites(
    ui: &mut Ui,
    store: &Store,
    open: &OpenStates,
    selected: Option<ConnectionId>,
    actions: &mut Vec<Action>,
) {
    for conn in favorite_rows(store) {
        ui.push_id(("favorite", conn.id), |ui| {
            saved_row(ui, store, conn, open, selected == Some(conn.id), actions);
        });
    }
}

/// Draws the recent connections, newest first. A click connects.
pub fn recents(ui: &mut Ui, store: &Store, open: &OpenStates, actions: &mut Vec<Action>) {
    let rows = recent_rows(store);
    if rows.is_empty() {
        muted_label(ui, "No recent connections.");
    }
    let now = Utc::now();
    let any = !rows.is_empty();
    for row in rows {
        let remove = Action::RemoveRecent {
            connection_id: row.connection_id,
            host: row.host.clone(),
            port: row.port,
        };
        ui.horizontal(|ui| {
            quiet_buttons(ui);
            state_dot(ui, open, &row.host, row.port, row.failed);
            let mut favorite = row.saved.is_some_and(|(_, favorite)| favorite);
            if star_toggle(ui, &mut favorite).clicked() {
                actions.push(match row.saved {
                    Some((id, _)) => Action::ToggleFavorite(id),
                    None => Action::FavoriteHost {
                        host: row.host.clone(),
                        port: row.port,
                    },
                });
            }
            if icon_button(ui, "\u{270f}", MENU_EDIT).clicked() {
                actions.push(match row.saved {
                    Some((id, _)) => Action::Edit(id),
                    None => Action::EditHost {
                        host: row.host.clone(),
                        port: row.port,
                    },
                });
            }
            if icon_button(ui, "\u{1f5d1}", "Remove from recent").clicked() {
                actions.push(remove.clone());
            }
            let (name_width, _) = column_widths(ui);
            let height = ui.spacing().interact_size.y;
            let label = column(ui, name_width, height, |ui| {
                ui.add(Button::selectable(false, row.label.as_str()).truncate())
            });
            if label.clicked() {
                actions.push(Action::Connect {
                    target: row.target.clone(),
                    admin: false,
                });
            }
            label.context_menu(|ui| {
                if ui.button("Remove from recent").clicked() {
                    actions.push(remove.clone());
                    ui.close();
                }
            });
            let when = relative_time(now, row.at);
            if row.failed {
                muted_label(ui, &format!("{when}, last attempt failed"));
            } else {
                muted_label(ui, &when);
            }
        });
    }
    if any && ui.small_button("Clear recent").clicked() {
        actions.push(Action::ClearRecents);
    }
}

/// One saved connection: state dot, star, the screen, console and edit buttons, name, host and
/// the context menu. The name is cut off to the width left over, so a long name never widens the window. The port
/// is the one the connection really uses (its folders and the defaults included).
pub fn saved_row(
    ui: &mut Ui,
    store: &Store,
    conn: &Connection,
    open: &OpenStates,
    selected: bool,
    actions: &mut Vec<Action>,
) -> Vec<egui::Id> {
    saved_row_led(ui, store, conn, open, selected, actions, None)
}

/// `saved_row` with an element in front of it, drawn by `lead` (the icon slot of the tree).
pub(super) fn saved_row_led(
    ui: &mut Ui,
    store: &Store,
    conn: &Connection,
    open: &OpenStates,
    selected: bool,
    actions: &mut Vec<Action>,
    lead: Option<fn(&mut Ui, f32)>,
) -> Vec<egui::Id> {
    let port = store.resolve(conn).port;
    let height = metrics(Platform::current()).control_height;
    let mut ids = Vec::new();
    ui.horizontal(|ui| {
        quiet_buttons(ui);
        if let Some(lead) = lead {
            lead(ui, height);
        }
        state_dot(ui, open, &conn.host, port, false);
        let mut favorite = conn.favorite;
        let star = star_toggle(ui, &mut favorite);
        ids.push(star.id);
        if star.clicked() {
            actions.push(Action::ToggleFavorite(conn.id));
        }
        let screen = connect_button(ui, Via::Screen, CONNECT_SCREEN);
        ids.push(screen.id);
        let console = connect_button(ui, Via::Console, CONNECT_CONSOLE);
        ids.push(console.id);
        if console.clicked() {
            actions.push(Action::OpenSsh(conn.id));
        }
        let edit = icon_button(ui, "\u{270f}", MENU_EDIT);
        ids.push(edit.id);
        if edit.clicked() {
            actions.push(Action::Edit(conn.id));
        }
        let (name_width, host_width) = column_widths(ui);
        let row = column(ui, name_width, height, |ui| {
            ui.add(Button::selectable(selected, conn.name.as_str()).truncate())
        });
        ids.push(row.id);
        let colour = palette(ui.visuals().dark_mode).muted;
        column(ui, host_width, height, |ui| {
            ui.add(Label::new(RichText::new(conn.host.as_str()).color(colour)).truncate())
        });
        if row.clicked() || screen.clicked() {
            actions.push(Action::Connect {
                target: LaunchTarget::Saved(conn.id),
                admin: false,
            });
        }
        if row.secondary_clicked() {
            actions.push(Action::Select(conn.id));
        }
        row.context_menu(|ui| context_menu(ui, conn, actions));
    });
    ids
}

/// One button of a menu; closes the menu and returns true when it was clicked.
pub(super) fn menu_item(ui: &mut Ui, label: &str) -> bool {
    let clicked = ui.button(label).clicked();
    if clicked {
        ui.close();
    }
    clicked
}

/// The right-click menu of a saved connection, drawn from the menu tables.
pub(super) fn context_menu(ui: &mut Ui, conn: &Connection, actions: &mut Vec<Action>) {
    menu_entries(ui, conn, &MENU_BEFORE_MORE, actions);
    ui.menu_button(MENU_MORE, |ui| {
        menu_entries(ui, conn, &MENU_MORE_ITEMS, actions)
    });
    ui.separator();
    menu_entries(ui, conn, &MENU_AFTER_MORE, actions);
}

/// Draws one table of menu entries; a clicked entry pushes its action.
fn menu_entries(
    ui: &mut Ui,
    conn: &Connection,
    entries: &[(&str, MenuAction)],
    actions: &mut Vec<Action>,
) {
    for (label, make) in entries {
        if menu_item(ui, label) {
            actions.push(make(conn));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrolink_core::model::RecentEntry;
    use ferrolink_core::store::StorePaths;

    #[test]
    fn favorites_follow_stored_order() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = Store::open(StorePaths::in_dir(dir.path())).expect("open temp store");
        let mut ids = Vec::new();
        for name in ["charlie", "alpha", "bravo", "plain"] {
            let mut conn = Connection::new(&format!("{name}.example"));
            conn.name = name.to_owned();
            conn.favorite = name != "plain";
            ids.push(conn.id);
            store.upsert_connection(conn).expect("save temp connection");
        }
        // Stored order: bravo, then charlie. Alpha is not in the order, so it follows by name.
        store
            .set_favorites_order(vec![ids[2], ids[0]])
            .expect("store favorites order");
        let names: Vec<&str> = favorite_rows(&store)
            .iter()
            .map(|c| c.name.as_str())
            .collect();
        assert_eq!(names, ["bravo", "charlie", "alpha"]);
    }

    /// Accessibility labels of one frame of the Favorites section for `store`.
    fn favorites_labels(store: &Store) -> Vec<String> {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        let mut labels = Vec::new();
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(600.0, 400.0),
                )),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                favorites_section(ui, store, &OpenStates::new(), None, &mut Vec::new());
            });
            output.textures_delta.clear();
            if let Some(update) = output.platform_output.accesskit_update {
                labels = update
                    .nodes
                    .iter()
                    .filter_map(|(_, n)| n.label().map(str::to_owned))
                    .collect();
            }
        }
        labels
    }

    #[test]
    fn favorites_section_appears_only_with_a_favorite() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = Store::open(StorePaths::in_dir(dir.path())).expect("open temp store");
        let mut conn = Connection::new("fav.example");
        conn.name = "fav".into();
        let id = conn.id;
        store.upsert_connection(conn).expect("save temp connection");
        assert!(!has_favorites(&store));
        let labels = favorites_labels(&store);
        assert!(!labels.iter().any(|l| l == "Favorites"), "{labels:?}");
        assert!(
            !labels.iter().any(|l| l.contains("No favorites")),
            "{labels:?}"
        );
        let mut starred = store.get(id).expect("saved connection").clone();
        starred.favorite = true;
        store.upsert_connection(starred).expect("star connection");
        let labels = favorites_labels(&store);
        assert!(labels.iter().any(|l| l == "Favorites"), "{labels:?}");
        assert!(labels.iter().any(|l| l == "fav"), "{labels:?}");
    }

    #[test]
    fn context_menu_follows_the_menu_rules() {
        use std::collections::HashSet;
        // Direct entries: the two tables before and after More, plus More itself.
        let direct = MENU_BEFORE_MORE.len() + 1 + MENU_AFTER_MORE.len();
        assert!(direct <= 6, "too many direct entries: {direct}");
        assert!((2..=6).contains(&MENU_MORE_ITEMS.len()), "submenu size");
        let commands: Vec<&str> = MENU_BEFORE_MORE
            .iter()
            .chain(MENU_MORE_ITEMS.iter())
            .chain(MENU_AFTER_MORE.iter())
            .map(|&(label, _)| label)
            .collect();
        let unique: HashSet<&str> = commands.iter().copied().collect();
        assert_eq!(unique.len(), commands.len(), "a command is listed twice");
        // Title Case: every word starts with a capital, except the small words inside.
        let small = ["as", "from", "to", "of", "and", "or"];
        for label in commands.iter().copied().chain([MENU_MORE]) {
            let words: Vec<&str> = label.trim_end_matches('\u{2026}').split(' ').collect();
            for (index, word) in words.iter().enumerate() {
                let capital = word.chars().next().is_some_and(char::is_uppercase);
                assert!(
                    capital || (index > 0 && small.contains(word)),
                    "not Title Case: {label}"
                );
            }
            // The ellipsis only on entries that open a dialog: Edit and Move to Folder.
            assert_eq!(
                label.ends_with('\u{2026}'),
                [MENU_EDIT, MENU_MOVE].contains(&label),
                "ellipsis on {label}"
            );
        }
    }

    #[test]
    fn recent_rows_use_saved_names_and_default_port() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut store = Store::open(StorePaths::in_dir(dir.path())).expect("open temp store");
        let mut saved = Connection::new("srv01.example");
        saved.name = "srv01".into();
        let saved_id = saved.id;
        store
            .upsert_connection(saved)
            .expect("save temp connection");
        let at = Utc::now();
        let entry = |connection_id, host: &str, port, result| RecentEntry {
            connection_id,
            host: host.into(),
            port,
            at,
            result,
        };
        store
            .record_recent(entry(
                None,
                "lab.example",
                3390,
                ConnectResult::NetworkError,
            ))
            .expect("record recent");
        store
            .record_recent(entry(
                Some(saved_id),
                "srv01.example",
                3389,
                ConnectResult::Connected,
            ))
            .expect("record recent");
        let rows = recent_rows(&store);
        assert_eq!(rows[0].label, "srv01 (srv01.example)");
        assert_eq!(rows[0].target, LaunchTarget::Saved(saved_id));
        assert!(!rows[0].failed);
        assert_eq!(rows[1].label, "lab.example");
        assert!(rows[1].failed);
        assert_eq!(
            rows[1].target,
            LaunchTarget::Host(HostInput {
                host: "lab.example".into(),
                port: Some(3390),
            })
        );
    }
}
