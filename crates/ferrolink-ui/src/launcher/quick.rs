//! Quick connect: the text field at the top of the launcher and the list of matches under it.

use egui::{Key, Modifiers, Response, TextEdit, Ui};
use ferrolink_core::model::ConnectionId;
use ferrolink_core::store::Store;

use super::actions::Action;
use super::spawn::LaunchTarget;
use crate::widgets::muted_label;

/// Most saved connections listed under the field.
pub const MAX_MATCHES: usize = 8;
/// The label in front of the field. Screen readers read it as the name of the field.
pub const LABEL: &str = "Quick connect:";
/// The hint inside the empty field. It says what to type, so it does not repeat the label.
const PLACEHOLDER: &str = "Server name or IP";

/// One row under the quick connect field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuickRow {
    /// "Connect to <text>": the typed text is used as a host that is not saved.
    ConnectTo(String),
    /// A saved connection that matches the text.
    Saved(ConnectionId),
}

/// State of the quick connect field.
#[derive(Debug, Default)]
pub struct QuickState {
    /// The text the user typed.
    pub text: String,
    /// Index of the highlighted row.
    pub highlight: usize,
    /// Whether the field has to take focus on the next frame.
    pub focus: bool,
    /// The server only offers Standard RDP Security: the typed host is saved as a connection
    /// with that switch on, because the switch lives on a saved connection only.
    pub old_server: bool,
}

/// Whether the text asks for a tag ("tag:" in any case): such a text is never a host.
pub fn is_tag_query(text: &str) -> bool {
    text.trim()
        .get(..4)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("tag:"))
}

/// The rows for `query`, best first: "Connect to" first when no saved connection matches the
/// text exactly, then at most `MAX_MATCHES` saved connections ranked by `Store::find`. A tag
/// query only lists the matches; it never offers to connect to the text.
pub fn rank_rows(query: &str, store: &Store) -> Vec<QuickRow> {
    let text = query.trim();
    if text.is_empty() {
        return Vec::new();
    }
    let mut rows = Vec::new();
    if !is_tag_query(text) && store.find_exact(text).is_none() {
        rows.push(QuickRow::ConnectTo(text.to_owned()));
    }
    rows.extend(
        store
            .find(text)
            .into_iter()
            .take(MAX_MATCHES)
            .map(|conn| QuickRow::Saved(conn.id)),
    );
    rows
}

/// Draws the label and the field on one line, then the match list under the field.
pub fn show(ui: &mut Ui, state: &mut QuickState, store: &Store, actions: &mut Vec<Action>) {
    let (response, indent) = field_row(ui, state);
    if response.changed() {
        state.highlight = 0;
        if state.text.trim().is_empty() {
            state.old_server = false;
        }
    }
    let rows = rank_rows(&state.text, store);
    state.highlight = state.highlight.min(rows.len().saturating_sub(1));
    // The list and the tick box start under the field, not under the label.
    ui.horizontal(|ui| {
        ui.add_space(indent);
        ui.vertical(|ui| below_field(ui, state, store, &response, &rows, actions));
    });
}

/// The label and the field on one line. The field takes the width that is left and is labelled
/// by the label. Also returns the width the label takes with its gap, for the rows below.
fn field_row(ui: &mut Ui, state: &mut QuickState) -> (Response, f32) {
    ui.horizontal(|ui| {
        let label = ui.label(LABEL);
        let indent = label.rect.width() + ui.spacing().item_spacing.x;
        let response = ui
            .add(
                TextEdit::singleline(&mut state.text)
                    .hint_text(PLACEHOLDER)
                    .desired_width(f32::INFINITY),
            )
            .labelled_by(label.id);
        if state.focus {
            response.request_focus();
            state.focus = false;
        }
        (response, indent)
    })
    .inner
}

/// The tick box, the keys and the list of matches under the field.
fn below_field(
    ui: &mut Ui,
    state: &mut QuickState,
    store: &Store,
    response: &Response,
    rows: &[QuickRow],
    actions: &mut Vec<Action>,
) {
    if rows.iter().any(|row| matches!(row, QuickRow::ConnectTo(_))) {
        ui.checkbox(
            &mut state.old_server,
            format!(
                "{}: saves this host as a connection; it then connects without a warning",
                crate::dialogs::connection_form::LEGACY_SWITCH
            ),
        );
    }
    if response.has_focus() || response.lost_focus() {
        read_keys(ui, response, state, rows, actions);
    }
    list_rows(ui, state, store, rows, actions);
    if rows.is_empty() && is_tag_query(&state.text) {
        muted_label(ui, "No connection has this tag.");
    }
}

/// Arrow keys move the highlight, Enter connects (Shift+Enter as admin), Esc clears the field.
fn read_keys(
    ui: &Ui,
    response: &Response,
    state: &mut QuickState,
    rows: &[QuickRow],
    actions: &mut Vec<Action>,
) {
    let (down, up, enter, escape, shift) = ui.input_mut(|i| {
        (
            i.consume_key(Modifiers::NONE, Key::ArrowDown),
            i.consume_key(Modifiers::NONE, Key::ArrowUp),
            i.key_pressed(Key::Enter),
            i.key_pressed(Key::Escape),
            i.modifiers.shift,
        )
    });
    if down && state.highlight + 1 < rows.len() {
        state.highlight += 1;
    }
    if up {
        state.highlight = state.highlight.saturating_sub(1);
    }
    if escape && response.has_focus() {
        state.text.clear();
        state.highlight = 0;
        state.old_server = false;
    }
    if enter {
        if let Some(row) = rows.get(state.highlight) {
            actions.push(action_for(row, shift, state.old_server));
        }
        response.request_focus();
    }
}

/// The action that connects to `row`. A typed host is checked when the action runs.
fn action_for(row: &QuickRow, admin: bool, legacy: bool) -> Action {
    match row {
        QuickRow::Saved(id) => Action::Connect {
            target: LaunchTarget::Saved(*id),
            admin,
        },
        QuickRow::ConnectTo(text) => Action::ConnectText {
            text: text.clone(),
            admin,
            legacy,
        },
    }
}

fn list_rows(
    ui: &mut Ui,
    state: &QuickState,
    store: &Store,
    rows: &[QuickRow],
    actions: &mut Vec<Action>,
) {
    if rows.is_empty() {
        return;
    }
    let admin = ui.input(|i| i.modifiers.shift);
    for (index, row) in rows.iter().enumerate() {
        let selected = index == state.highlight;
        let response = match row {
            QuickRow::ConnectTo(text) => {
                ui.selectable_label(selected, format!("Connect to {text}"))
            }
            QuickRow::Saved(id) => {
                let Some(conn) = store.get(*id) else { continue };
                ui.horizontal(|ui| {
                    let response = ui.selectable_label(selected, &conn.name);
                    muted_label(ui, &conn.host);
                    response
                })
                .inner
            }
        };
        if response.clicked() {
            actions.push(action_for(row, admin, state.old_server));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialogs::connection_form::parse_host;
    use ferrolink_core::model::Connection;
    use ferrolink_core::store::StorePaths;

    fn store_with(dir: &std::path::Path, hosts: &[(&str, &str)]) -> (Store, Vec<ConnectionId>) {
        let mut store = Store::open(StorePaths::in_dir(dir)).expect("open temp store");
        let mut ids = Vec::new();
        for (name, host) in hosts {
            let mut conn = Connection::new(host);
            conn.name = (*name).to_owned();
            ids.push(conn.id);
            store.upsert_connection(conn).expect("save temp connection");
        }
        (store, ids)
    }

    #[test]
    fn quick_connect_filter_ranks_matches() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (store, ids) = store_with(
            dir.path(),
            &[
                ("web01", "web01.corp.example"),
                ("web-10", "web-10.lab.example"),
                ("webmaster", "mail.corp.example"),
                ("db01", "db01.corp.example"),
            ],
        );
        let (web01, web10, webmaster) = (ids[0], ids[1], ids[2]);
        // No exact match: "Connect to" first, then the prefix matches by name.
        assert_eq!(
            rank_rows("web", &store),
            vec![
                QuickRow::ConnectTo("web".into()),
                QuickRow::Saved(web10),
                QuickRow::Saved(web01),
                QuickRow::Saved(webmaster),
            ]
        );
        // An exact name match replaces the "Connect to" row and comes first.
        assert_eq!(rank_rows(" web01 ", &store)[0], QuickRow::Saved(web01));
        assert!(!rank_rows("web01", &store)
            .iter()
            .any(|row| matches!(row, QuickRow::ConnectTo(_))));
        assert!(rank_rows("   ", &store).is_empty());
    }

    #[test]
    fn quick_connect_lists_at_most_eight_matches() {
        let dir = tempfile::tempdir().expect("temp dir");
        let names: Vec<String> = (0..10).map(|n| format!("bulk{n:02}")).collect();
        let hosts: Vec<(&str, String)> = names
            .iter()
            .map(|n| (n.as_str(), format!("{n}.example")))
            .collect();
        let pairs: Vec<(&str, &str)> = hosts.iter().map(|(n, h)| (*n, h.as_str())).collect();
        let (store, _) = store_with(dir.path(), &pairs);
        let rows = rank_rows("bulk", &store);
        let saved = rows
            .iter()
            .filter(|row| matches!(row, QuickRow::Saved(_)))
            .count();
        assert_eq!(saved, MAX_MATCHES);
        assert_eq!(rows.len(), MAX_MATCHES + 1);
    }

    #[test]
    fn tag_query_offers_no_connect_row() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (store, ids) = store_with(dir.path(), &[("web01", "web01.example")]);
        let mut tagged = store.get(ids[0]).cloned().expect("saved connection");
        tagged.tags = vec!["web".to_owned()];
        let mut store = store;
        store.upsert_connection(tagged).expect("tag the connection");
        // A tag query lists the tagged connection and never "Connect to tag:…".
        assert_eq!(rank_rows("tag:web", &store), vec![QuickRow::Saved(ids[0])]);
        assert_eq!(rank_rows("TAG:we", &store), vec![QuickRow::Saved(ids[0])]);
        // No match: no row at all (the field shows the muted text).
        assert!(rank_rows("tag:nothing", &store).is_empty());
        assert!(is_tag_query(" Tag:x "));
        assert!(!is_tag_query("tagging.example"));
    }

    #[test]
    fn enter_on_a_host_never_opens_a_tag_match() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (mut store, ids) = store_with(dir.path(), &[("srv", "srv.example")]);
        let mut conn = store.get(ids[0]).cloned().expect("saved connection");
        conn.tags = vec!["lab.example".to_owned()];
        store.upsert_connection(conn).expect("tag the connection");
        // The typed host is the first row, so Enter connects to the host, not to the tag match.
        let rows = rank_rows("lab.example", &store);
        assert_eq!(rows[0], QuickRow::ConnectTo("lab.example".into()));
        let action = action_for(&rows[0], false, false);
        assert_eq!(
            action,
            Action::ConnectText {
                text: "lab.example".into(),
                admin: false,
                legacy: false,
            }
        );
        assert!(parse_host("lab.example").is_ok());
    }
}
