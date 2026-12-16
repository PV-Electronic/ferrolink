//! The Favorites and Recent sections, and the footer row of the launcher.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use egui::{RichText, Ui};
use ferrolink_core::model::{ConnectResult, Connection, ConnectionId};
use ferrolink_core::store::state::visible_recents;
use ferrolink_core::store::Store;

use super::actions::Action;
use super::spawn::{LaunchTarget, DEFAULT_PORT};
use super::time::relative_time;
use crate::dialogs::connection_form::HostInput;
use crate::session_state::SessionState;
use crate::theme::palette;
use crate::widgets::{icon_button, muted_label, star_toggle};

/// The reported state of the servers that have a running session, by (host in lower case, port).
pub type OpenStates = HashMap<(String, u16), SessionState>;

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
                            && c.settings.port.unwrap_or(DEFAULT_PORT) == entry.port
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

/// Draws the favorites: a star, the name and the host. A click connects.
pub fn favorites(
    ui: &mut Ui,
    store: &Store,
    open: &OpenStates,
    selected: Option<ConnectionId>,
    actions: &mut Vec<Action>,
) {
    let rows = favorite_rows(store);
    if rows.is_empty() {
        muted_label(ui, "No favorites yet.");
    }
    for conn in rows {
        saved_row(ui, conn, open, selected == Some(conn.id), actions);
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
            state_dot(ui, open, &row.host, row.port, row.failed);
            let label = ui.selectable_label(false, &row.label);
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
            if icon_button(ui, "\u{270f}", "Edit").clicked() {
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
        });
    }
    if any && ui.small_button("Clear recent").clicked() {
        actions.push(Action::ClearRecents);
    }
}

/// One saved connection in the favorites: star, name, host, and the context menu.
fn saved_row(
    ui: &mut Ui,
    conn: &Connection,
    open: &OpenStates,
    selected: bool,
    actions: &mut Vec<Action>,
) {
    ui.horizontal(|ui| {
        let port = conn.settings.port.unwrap_or(DEFAULT_PORT);
        state_dot(ui, open, &conn.host, port, false);
        let mut favorite = conn.favorite;
        if star_toggle(ui, &mut favorite).clicked() {
            actions.push(Action::ToggleFavorite(conn.id));
        }
        let row = ui.selectable_label(selected, &conn.name);
        muted_label(ui, &conn.host);
        if icon_button(ui, "\u{270f}", "Edit").clicked() {
            actions.push(Action::Edit(conn.id));
        }
        if row.clicked() {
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
}

/// The right-click menu of a saved connection.
fn context_menu(ui: &mut Ui, conn: &Connection, actions: &mut Vec<Action>) {
    let item = |ui: &mut Ui, label: &str| {
        let clicked = ui.button(label).clicked();
        if clicked {
            ui.close();
        }
        clicked
    };
    if item(ui, "Connect") {
        actions.push(Action::Connect {
            target: LaunchTarget::Saved(conn.id),
            admin: false,
        });
    }
    if item(ui, "Connect as admin") {
        actions.push(Action::Connect {
            target: LaunchTarget::Saved(conn.id),
            admin: true,
        });
    }
    if item(ui, "Edit") {
        actions.push(Action::Edit(conn.id));
    }
    if item(ui, "Duplicate") {
        actions.push(Action::Duplicate(conn.id));
    }
    if item(ui, "Copy hostname") {
        actions.push(Action::CopyHost(conn.host.clone()));
    }
    ui.separator();
    if item(ui, "Delete") {
        actions.push(Action::Delete(conn.id));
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
