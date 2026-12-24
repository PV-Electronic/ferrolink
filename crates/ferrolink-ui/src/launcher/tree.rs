//! The "All connections" section as a tree: folders with their connections and sub-folders.
//!
//! `tree_rows` turns the store into one flat list of rows in one pass (maps by parent and by
//! folder, never a store call per folder). `section` draws only the rows inside the visible
//! part of the scroll area, because every row has the same height.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use egui::{Align, Key, Label, Layout, Modifiers, Rect, RichText, Sense, Ui, UiBuilder};
use ferrolink_core::model::{Connection, ConnectionId, Folder, FolderId};
use ferrolink_core::store::Store;

use super::actions::Action;
use super::lists::{menu_item, saved_row_led, OpenStates};
use super::tree_paint;
use crate::theme::{heading_font, metrics, Platform};
use crate::widgets::{icon_button, muted_label};

/// Width of the count at the end of a folder row, in points.
const COUNT_WIDTH: f32 = 36.0;

/// Rows drawn above and below the visible part of the tree, so that Tab can reach the next row.
const ROW_MARGIN: usize = 4;

/// Menu text: a new connection in the folder; opens the form, so it carries the ellipsis.
pub const MENU_ADD_CONNECTION: &str = "Add New Connection\u{2026}";
/// Button at the end of a folder row: a new connection in that folder. Its tooltip and its
/// accessible name.
pub const BUTTON_ADD_CONNECTION: &str = "Add New Connection";
/// Menu text: a new folder inside the folder, or at the top level; opens the form.
pub const MENU_NEW_FOLDER: &str = "New Folder\u{2026}";
/// Button on the "All connections" line that starts a new folder.
const BUTTON_NEW_FOLDER: &str = "New Folder\u{2026}";
/// Button on the "All connections" line that opens the import wizard.
const BUTTON_IMPORT: &str = "Import\u{2026}";
/// Tooltip of Import while the passwords of an earlier import are still being saved.
const IMPORT_SAVING_TIP: &str = "The passwords of the last import are still being saved.";
/// Menu text: edit the folder; opens the form.
pub const MENU_EDIT_FOLDER: &str = "Edit Folder\u{2026}";
/// Menu text: delete an empty folder at once (no question follows).
pub const MENU_DELETE_FOLDER: &str = "Delete Folder";
/// Menu text: delete a folder with contents; a question follows.
pub const MENU_DELETE_FOLDER_CONTENTS: &str = "Delete Folder\u{2026}";

/// What a folder menu entry does.
type FolderMenuAction = fn(FolderId) -> Action;

/// Direct entries of the folder menu before the separator. The menu is drawn from these tables.
const FOLDER_MENU_BEFORE: [(&str, FolderMenuAction); 3] = [
    (MENU_ADD_CONNECTION, Action::NewIn),
    (MENU_NEW_FOLDER, |id| Action::NewFolder { parent: Some(id) }),
    (MENU_EDIT_FOLDER, Action::EditFolder),
];

/// The delete entry of the folder menu, below the separator. Its text depends on the contents.
pub fn folder_delete_label(has_contents: bool) -> &'static str {
    if has_contents {
        MENU_DELETE_FOLDER_CONTENTS
    } else {
        MENU_DELETE_FOLDER
    }
}

/// What one row of the tree shows.
#[derive(Debug)]
pub enum RowKind<'a> {
    /// A folder, with what it holds below it and whether it is expanded.
    Folder {
        folder: &'a Folder,
        /// Connections below the folder, sub-folders included.
        connections: usize,
        /// Sub-folders below the folder, at any depth.
        subfolders: usize,
        expanded: bool,
    },
    /// A saved connection.
    Connection(&'a Connection),
}

/// One visible row of the tree.
#[derive(Debug)]
pub struct TreeRow<'a> {
    /// Number of folders above the row (0 at the top level).
    pub depth: usize,
    /// The folder or connection the row shows.
    pub kind: RowKind<'a>,
}

/// Folders and connections grouped by parent, sorted as the store sorts them.
struct Index<'a> {
    /// Sub-folders by parent folder; only parents that exist.
    sub: HashMap<FolderId, Vec<&'a Folder>>,
    /// Connections by folder; `None` holds the top level and connections whose folder is gone.
    conns: HashMap<Option<FolderId>, Vec<&'a Connection>>,
}

impl<'a> Index<'a> {
    /// Groups the folders and connections in one pass each.
    fn new(folders: &'a [Folder], connections: &'a [Connection]) -> Self {
        let live: HashSet<FolderId> = folders.iter().map(|f| f.id).collect();
        let mut sub: HashMap<FolderId, Vec<&Folder>> = HashMap::new();
        for folder in folders {
            if let Some(parent) = folder.parent.filter(|p| live.contains(p)) {
                sub.entry(parent).or_default().push(folder);
            }
        }
        let mut conns: HashMap<Option<FolderId>, Vec<&Connection>> = HashMap::new();
        for conn in connections {
            conns
                .entry(conn.folder.filter(|f| live.contains(f)))
                .or_default()
                .push(conn);
        }
        for list in sub.values_mut() {
            list.sort_by_cached_key(|f| (f.name.to_lowercase(), f.id));
        }
        for list in conns.values_mut() {
            list.sort_by_cached_key(|c| (c.name.to_lowercase(), c.host.to_lowercase(), c.id));
        }
        Self { sub, conns }
    }

    /// Connections and sub-folders below `id`, each counted once. Loops are skipped.
    fn below(&self, id: FolderId, seen: &mut HashSet<FolderId>) -> (usize, usize) {
        seen.insert(id);
        let mut connections = self.conns.get(&Some(id)).map_or(0, Vec::len);
        let mut folders = 0;
        for child in self.sub.get(&id).into_iter().flatten() {
            if seen.insert(child.id) {
                let (c, f) = self.below(child.id, seen);
                connections += c;
                folders += 1 + f;
            }
        }
        (connections, folders)
    }

    /// Appends a folder and, when it is expanded, its sub-folders and connections. A folder
    /// reached twice (a loop in the data) is drawn once.
    fn push_folder(
        &self,
        folder: &'a Folder,
        depth: usize,
        expanded: &HashSet<FolderId>,
        seen: &mut HashSet<FolderId>,
        rows: &mut Vec<TreeRow<'a>>,
    ) {
        if !seen.insert(folder.id) {
            return;
        }
        let open = expanded.contains(&folder.id);
        let (connections, subfolders) = self.below(folder.id, &mut HashSet::new());
        rows.push(TreeRow {
            depth,
            kind: RowKind::Folder {
                folder,
                connections,
                subfolders,
                expanded: open,
            },
        });
        if !open {
            return;
        }
        for child in self.sub.get(&folder.id).into_iter().flatten() {
            self.push_folder(child, depth + 1, expanded, seen, rows);
        }
        for conn in self.conns.get(&Some(folder.id)).into_iter().flatten() {
            rows.push(TreeRow {
                depth: depth + 1,
                kind: RowKind::Connection(conn),
            });
        }
    }
}

/// The visible rows of a tree: `top` are the folders of the top level, in the order to show
/// them. Folders come before connections at every level; the children of a collapsed folder
/// are left out.
pub fn build_rows<'a>(
    folders: &'a [Folder],
    connections: &'a [Connection],
    top: Vec<&'a Folder>,
    expanded: &HashSet<FolderId>,
) -> Vec<TreeRow<'a>> {
    let index = Index::new(folders, connections);
    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    for folder in top {
        index.push_folder(folder, 0, expanded, &mut seen, &mut rows);
    }
    for conn in index.conns.get(&None).into_iter().flatten() {
        rows.push(TreeRow {
            depth: 0,
            kind: RowKind::Connection(conn),
        });
    }
    rows
}

/// The visible rows of the store's tree, top to bottom (see `build_rows`).
pub fn tree_rows(store: &Store) -> Vec<TreeRow<'_>> {
    let expanded: HashSet<FolderId> = store.state().expanded_folders.iter().copied().collect();
    build_rows(
        store.folders(),
        store.connections(),
        store.child_folders(None),
        &expanded,
    )
}

/// Connections and sub-folders below folder `id` (0, 0 for a folder without contents or one
/// that does not exist).
pub fn contents(store: &Store, id: FolderId) -> (usize, usize) {
    if store.folder(id).is_none() {
        return (0, 0);
    }
    Index::new(store.folders(), store.connections()).below(id, &mut HashSet::new())
}

/// Height of one row of the tree, in points: the control height of the platform.
pub fn row_height() -> f32 {
    metrics(Platform::current()).control_height
}

/// The index range of the rows of a list that lie inside `clip`. The list starts at `top` and
/// every row is `row_h` high.
pub fn visible_rows(top: f32, row_h: f32, len: usize, clip: Rect) -> Range<usize> {
    if len == 0 || row_h <= 0.0 {
        return 0..0;
    }
    let first = ((clip.min.y - top) / row_h).floor().max(0.0) as usize;
    let last = ((clip.max.y - top) / row_h).ceil().max(0.0) as usize;
    first.min(len)..last.min(len)
}

/// The "All connections" heading, with the button for a new top-level folder on its line.
///
/// `saving` is true while the passwords of an earlier import are still being saved: Import is
/// then greyed out, with a tooltip that says why.
pub fn header(ui: &mut Ui, actions: &mut Vec<Action>, saving: bool) {
    ui.add_space(metrics(Platform::current()).section_space);
    ui.horizontal(|ui| {
        let font = heading_font(ui);
        let heading = ui.label(RichText::new("All connections").font(font));
        ui.ctx().accesskit_node_builder(heading.id, |node| {
            node.set_role(egui::accesskit::Role::Heading);
            node.set_label("All connections");
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            // Right to left: Import is drawn first, so that New Folder sits to its left.
            let import = ui.add_enabled(!saving, egui::Button::new(BUTTON_IMPORT).small());
            let import = if saving {
                import.on_disabled_hover_text(IMPORT_SAVING_TIP)
            } else {
                import
            };
            if import.clicked() {
                actions.push(Action::Import);
            }
            if ui.small_button(BUTTON_NEW_FOLDER).clicked() {
                actions.push(Action::NewFolder { parent: None });
            }
        });
    });
}

/// Draws the tree. Rows outside the scroll area are not drawn.
pub fn section(
    ui: &mut Ui,
    store: &Store,
    open: &OpenStates,
    selected: Option<ConnectionId>,
    actions: &mut Vec<Action>,
) {
    let rows = tree_rows(store);
    if rows.is_empty() {
        muted_label(ui, "Add or import a connection to see it here.");
        return;
    }
    let row_h = row_height();
    let width = ui.available_width();
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(width, rows.len() as f32 * row_h), Sense::hover());
    let focus_before = focused_key(ui.ctx());
    let focused = focus_before.and_then(|key| rows.iter().position(|row| row_key(row) == key));
    let visible = visible_rows(rect.min.y, row_h, rows.len(), ui.clip_rect());
    let mut focus_now = None;
    for index in drawn_ranges(visible, focused, rows.len())
        .into_iter()
        .flatten()
    {
        let row = &rows[index];
        let top = rect.min.y + index as f32 * row_h;
        let row_rect = Rect::from_min_size(egui::pos2(rect.min.x, top), egui::vec2(width, row_h));
        let builder = UiBuilder::new()
            // An explicit id: the widgets of a row keep their ids when the rows before it scroll out.
            .scope_id(egui::Id::unique(("tree-row", row_key(row))))
            .max_rect(row_rect)
            .layout(Layout::left_to_right(Align::Center));
        let ids = ui
            .scope_builder(builder, |ui| {
                draw_row(ui, store, open, selected, row, actions)
            })
            .inner;
        if ui.ctx().memory(|m| ids.iter().any(|id| m.has_focus(*id))) {
            // Tab reached this row: bring it into view, once per move of the focus.
            if focus_before != Some(row_key(row)) {
                ui.scroll_to_rect(row_rect, None);
            }
            focus_now = Some(row_key(row));
        }
    }
    // The focus is remembered by the row itself, not by its index, which moves with the tree.
    // When no row has the focus any more, the memory goes too.
    ui.ctx().data_mut(|d| match focus_now {
        Some(key) => {
            d.insert_temp(focus_id(), key);
        }
        None => {
            d.remove::<RowKey>(focus_id());
        }
    });
}

/// Identity of a row: the kind and the id of its folder or connection.
type RowKey = (u8, uuid::Uuid);

/// Draws one row inside its own scope; returns the ids of its focusable widgets.
fn draw_row(
    ui: &mut Ui,
    store: &Store,
    open: &OpenStates,
    selected: Option<ConnectionId>,
    row: &TreeRow<'_>,
    actions: &mut Vec<Action>,
) -> Vec<egui::Id> {
    // Deeper rows keep the indent of the eighth level, so that they stay in the window.
    let row_rect = ui.max_rect();
    tree_paint::paint_row(ui, row_rect, row.depth);
    ui.add_space(tree_paint::indent(row.depth));
    match row.kind {
        RowKind::Folder {
            folder,
            connections,
            subfolders,
            expanded,
        } => folder_row(ui, folder, (connections, subfolders), expanded, actions),
        RowKind::Connection(conn) => saved_row_led(
            ui,
            store,
            conn,
            open,
            selected == Some(conn.id),
            actions,
            Some(tree_paint::connection_lead),
        ),
    }
}

/// Memory key of the row that had the keyboard focus in the last frame.
fn focus_id() -> egui::Id {
    egui::Id::unique("tree-focus-row")
}

/// The row that had the keyboard focus in the last frame, if the tree had it.
fn focused_key(ctx: &egui::Context) -> Option<RowKey> {
    ctx.data(|d| d.get_temp::<RowKey>(focus_id()))
}

/// The ranges of rows to draw, in order: the visible rows with `ROW_MARGIN` rows around them,
/// and the focused row with its neighbours even when it is scrolled out. Egui drops a focus
/// that is not drawn, and Tab can only reach the rows drawn in the frame before. The two ranges
/// are merged only when they touch, so a focus far away draws few rows.
fn drawn_ranges(visible: Range<usize>, focus: Option<usize>, len: usize) -> Vec<Range<usize>> {
    let around =
        |start: usize, end: usize| start.saturating_sub(ROW_MARGIN)..(end + ROW_MARGIN).min(len);
    let mut ranges = vec![around(visible.start, visible.end)];
    if let Some(index) = focus {
        ranges.push(around(index, index + 1));
    }
    ranges.sort_by_key(|range| range.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for range in ranges {
        match merged.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    merged
}

/// The id of a row: its folder or connection, so that the widgets keep their state.
fn row_key(row: &TreeRow<'_>) -> (u8, uuid::Uuid) {
    match row.kind {
        RowKind::Folder { folder, .. } => (0, folder.id),
        RowKind::Connection(conn) => (1, conn.id),
    }
}

/// One folder row: a chevron (its own click target), a folder icon and the name (Enter or Space
/// toggles it when the name has the focus), the count of its connections, the button that adds
/// a connection to the folder, and the folder menu on the right mouse button.
fn folder_row(
    ui: &mut Ui,
    folder: &Folder,
    contents: (usize, usize),
    expanded: bool,
    actions: &mut Vec<Action>,
) -> Vec<egui::Id> {
    let (connections, subfolders) = contents;
    let height = row_height();
    let gap = ui.spacing().item_spacing.x;
    let toggled = ui
        .scope(|ui| {
            // The chevron and the icon sit without the gap of the row: see `connection_lead`.
            ui.spacing_mut().item_spacing.x = 0.0;
            let chevron = tree_paint::chevron(ui, expanded, height);
            tree_paint::folder_icon(ui, expanded, height);
            chevron.clicked()
        })
        .inner;
    if toggled {
        actions.push(Action::ToggleFolder(folder.id));
    }
    // The name takes the width left over; the count and the add button sit at the right end.
    let name_width = (ui.available_width() - COUNT_WIDTH - height - 2.0 * gap).max(0.0);
    let response = ui
        .allocate_ui_with_layout(
            egui::vec2(name_width, height),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.add(
                    Label::new(folder.name.as_str())
                        .truncate()
                        .sense(Sense::click()),
                )
            },
        )
        .inner;
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(egui::accesskit::Role::TreeItem);
        node.set_label(folder.name.as_str());
        node.set_expanded(expanded);
    });
    let typed = response.has_focus()
        && ui.input_mut(|i| {
            i.consume_key(Modifiers::NONE, Key::Enter) || i.consume_key(Modifiers::NONE, Key::Space)
        });
    if response.clicked() || typed {
        actions.push(Action::ToggleFolder(folder.id));
    }
    muted_label(ui, &connections.to_string()).on_hover_text(count_text(connections));
    let add = icon_button(ui, "+", BUTTON_ADD_CONNECTION);
    if add.clicked() {
        actions.push(Action::NewIn(folder.id));
    }
    let has_contents = connections + subfolders > 0;
    response.context_menu(|ui| folder_menu(ui, folder, has_contents, actions));
    vec![response.id, add.id]
}

/// "1 connection", "12 connections".
fn count_text(connections: usize) -> String {
    if connections == 1 {
        "1 connection".to_owned()
    } else {
        format!("{connections} connections")
    }
}

/// The folder menu: the commands of the folder, drawn from the tables above.
pub fn folder_menu(ui: &mut Ui, folder: &Folder, has_contents: bool, actions: &mut Vec<Action>) {
    for (label, make) in FOLDER_MENU_BEFORE {
        if menu_item(ui, label) {
            actions.push(make(folder.id));
        }
    }
    ui.separator();
    if menu_item(ui, folder_delete_label(has_contents)) {
        actions.push(Action::DeleteFolder(folder.id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Key, Modifiers, RawInput};
    use ferrolink_core::store::StorePaths;

    /// A store with the given folders (id, name, parent) and connections (name, host, folder).
    fn store_with(
        dir: &std::path::Path,
        folders: &[(FolderId, &str, Option<FolderId>)],
        conns: &[(&str, &str, Option<FolderId>)],
    ) -> Store {
        let mut store = Store::open(StorePaths::in_dir(dir)).expect("open temp store");
        let folders: Vec<Folder> = folders
            .iter()
            .map(|&(id, name, parent)| folder(id, name, parent))
            .collect();
        let conns: Vec<Connection> = conns
            .iter()
            .map(|&(name, host, folder)| connection(name, host, folder))
            .collect();
        store
            .import_batch(folders, conns, Vec::new())
            .expect("save temp folders and connections");
        store
    }

    fn folder(id: FolderId, name: &str, parent: Option<FolderId>) -> Folder {
        Folder {
            id,
            name: name.to_owned(),
            parent,
            settings: Default::default(),
            profile: None,
        }
    }

    fn connection(name: &str, host: &str, folder: Option<FolderId>) -> Connection {
        let mut conn = Connection::new(host);
        conn.name = name.to_owned();
        conn.folder = folder;
        conn
    }

    /// Label of a row for the assertions: "F name" for folders, "C name" for connections.
    fn label(row: &TreeRow<'_>) -> String {
        match row.kind {
            RowKind::Folder { folder, .. } => format!("F {}", folder.name),
            RowKind::Connection(conn) => format!("C {}", conn.name),
        }
    }

    fn expand(store: &mut Store, ids: &[FolderId]) {
        for id in ids {
            store.set_folder_expanded(*id, true).expect("expand folder");
        }
    }

    #[test]
    fn tree_rows_order_and_indent() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (ops, web, db) = (
            FolderId::from_u128(1),
            FolderId::from_u128(2),
            FolderId::from_u128(3),
        );
        let mut store = store_with(
            dir.path(),
            &[
                (web, "web", None),
                (ops, "Ops", None),
                (db, "db", Some(ops)),
            ],
            &[
                ("zeta", "z.example", None),
                ("alpha", "a.example", Some(ops)),
                ("front", "f.example", Some(web)),
                ("Bravo", "b.example", None),
            ],
        );
        expand(&mut store, &[ops, web, db]);
        let rows = tree_rows(&store);
        let got: Vec<(usize, String)> = rows.iter().map(|r| (r.depth, label(r))).collect();
        assert_eq!(
            got,
            [
                (0, "F Ops".to_owned()),
                (1, "F db".to_owned()),
                (1, "C alpha".to_owned()),
                (0, "F web".to_owned()),
                (1, "C front".to_owned()),
                (0, "C Bravo".to_owned()),
                (0, "C zeta".to_owned()),
            ]
        );
        // The count of a folder includes the connections of its sub-folders.
        let RowKind::Folder {
            connections,
            subfolders,
            ..
        } = rows[0].kind
        else {
            panic!("first row is not a folder");
        };
        assert_eq!((connections, subfolders), (1, 1));
    }

    #[test]
    fn tree_hides_collapsed_children() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (outer, inner) = (FolderId::from_u128(1), FolderId::from_u128(2));
        let mut store = store_with(
            dir.path(),
            &[(outer, "outer", None), (inner, "inner", Some(outer))],
            &[("srv", "s.example", Some(inner))],
        );
        let names: Vec<String> = tree_rows(&store).iter().map(label).collect();
        assert_eq!(
            names,
            ["F outer"],
            "the children of a collapsed folder show"
        );
        expand(&mut store, &[outer]);
        let names: Vec<String> = tree_rows(&store).iter().map(label).collect();
        assert_eq!(names, ["F outer", "F inner"]);
        expand(&mut store, &[inner]);
        assert_eq!(tree_rows(&store).len(), 3);
    }

    #[test]
    fn tree_survives_loops_and_orphans() {
        // The store refuses loops, so this data is built in memory, as a file edited by hand
        // could leave it: a and b are each other's parent, c's parent does not exist, and one
        // connection names a folder that does not exist.
        let (a, b, c, missing) = (
            FolderId::from_u128(1),
            FolderId::from_u128(2),
            FolderId::from_u128(3),
            FolderId::from_u128(9),
        );
        let folders = vec![
            folder(a, "a", Some(b)),
            folder(b, "b", Some(a)),
            folder(c, "c", Some(missing)),
        ];
        let connections = vec![
            connection("orphan", "o.example", Some(missing)),
            connection("top", "t.example", None),
        ];
        // The store lists one folder of each loop and every folder whose parent is gone.
        let top = vec![&folders[0], &folders[2]];
        let expanded: HashSet<FolderId> = [a, b, c].into_iter().collect();
        let rows = build_rows(&folders, &connections, top, &expanded);
        assert!(
            rows.len() < 10,
            "the walk did not stop: {} rows",
            rows.len()
        );
        let names: Vec<String> = rows.iter().map(label).collect();
        assert_eq!(
            names.iter().filter(|n| n.as_str() == "F a").count(),
            1,
            "a folder is drawn twice: {names:?}"
        );
        assert!(names.contains(&"F c".to_owned()), "{names:?}");
        assert!(names.contains(&"C orphan".to_owned()), "{names:?}");
        assert!(names.contains(&"C top".to_owned()), "{names:?}");
    }

    #[test]
    fn tree_2000_rows_is_fast() {
        let dir = tempfile::tempdir().expect("temp dir");
        let folder_ids: Vec<FolderId> = (0..50u128).map(|n| FolderId::from_u128(n + 1)).collect();
        let folder_names: Vec<String> = (0..50).map(|n| format!("folder {n:02}")).collect();
        let folder_rows: Vec<(FolderId, &str, Option<FolderId>)> = folder_ids
            .iter()
            .zip(&folder_names)
            .map(|(id, name)| (*id, name.as_str(), None))
            .collect();
        let names: Vec<String> = (0..2000).map(|n| format!("srv{n:04}")).collect();
        let hosts: Vec<String> = names.iter().map(|n| format!("{n}.example")).collect();
        let conn_rows: Vec<(&str, &str, Option<FolderId>)> = (0..2000)
            .map(|n| {
                (
                    names[n].as_str(),
                    hosts[n].as_str(),
                    Some(folder_ids[n % 50]),
                )
            })
            .collect();
        let mut store = store_with(dir.path(), &folder_rows, &conn_rows);
        expand(&mut store, &folder_ids);
        let mut best = std::time::Duration::MAX;
        let mut count = 0;
        for _ in 0..3 {
            let start = std::time::Instant::now();
            count = tree_rows(&store).len();
            best = best.min(start.elapsed());
        }
        assert_eq!(count, 2050);
        assert!(
            best < std::time::Duration::from_millis(50),
            "tree_rows took {best:?}"
        );
    }

    #[test]
    fn visible_rows_are_only_those_in_the_clip() {
        let clip = Rect::from_min_max(egui::pos2(0.0, 50.0), egui::pos2(100.0, 130.0));
        // Rows of 20 points starting at y = 0: rows 2 to 6 touch the clip.
        assert_eq!(visible_rows(0.0, 20.0, 1000, clip), 2..7);
        // The list starts below the clip: nothing is drawn.
        assert_eq!(visible_rows(500.0, 20.0, 10, clip), 0..0);
        assert_eq!(visible_rows(0.0, 20.0, 3, clip), 2..3);
        assert_eq!(visible_rows(0.0, 20.0, 0, clip), 0..0);
    }

    #[test]
    fn folder_menus_follow_the_menu_rules() {
        let direct = FOLDER_MENU_BEFORE.len() + 1;
        assert!(direct <= 6, "too many direct entries: {direct}");
        let labels: Vec<&str> = FOLDER_MENU_BEFORE
            .iter()
            .map(|&(label, _)| label)
            .chain([MENU_DELETE_FOLDER, MENU_DELETE_FOLDER_CONTENTS])
            .collect();
        let unique: HashSet<&str> = labels.iter().copied().collect();
        assert_eq!(unique.len(), labels.len(), "a command is listed twice");
        let small = ["as", "from", "to", "of", "and", "or", "here"];
        for &label in &labels {
            let words: Vec<&str> = label.trim_end_matches('\u{2026}').split(' ').collect();
            for (index, word) in words.iter().enumerate() {
                let capital = word.chars().next().is_some_and(char::is_uppercase);
                assert!(
                    capital || (index > 0 && small.contains(word)),
                    "not Title Case: {label}"
                );
            }
        }
        // The ellipsis exactly where a dialog follows: an empty folder is deleted at once.
        for label in [MENU_ADD_CONNECTION, MENU_NEW_FOLDER, MENU_EDIT_FOLDER] {
            assert!(label.ends_with('\u{2026}'), "no ellipsis on {label}");
        }
        assert!(!folder_delete_label(false).ends_with('\u{2026}'));
        assert!(folder_delete_label(true).ends_with('\u{2026}'));
        // The first entry creates a connection inside this folder.
        let id = FolderId::from_u128(7);
        assert_eq!((FOLDER_MENU_BEFORE[0].1)(id), Action::NewIn(id));
        assert_eq!((FOLDER_MENU_BEFORE[2].1)(id), Action::EditFolder(id));
    }

    /// One frame of the tree in a 400 x 300 window, with `keys` pressed; returns the frame's
    /// accessibility nodes.
    fn frame(
        ctx: &egui::Context,
        store: &Store,
        size: egui::Vec2,
        keys: &[Key],
    ) -> Vec<egui::accesskit::Node> {
        frame_scrolled(ctx, store, size, keys, None)
    }

    /// `frame`, with the tree scrolled to `offset` when one is given.
    fn frame_scrolled(
        ctx: &egui::Context,
        store: &Store,
        size: egui::Vec2,
        keys: &[Key],
        offset: Option<f32>,
    ) -> Vec<egui::accesskit::Node> {
        let events = keys
            .iter()
            .map(|&key| egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            })
            .collect();
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            let mut area = egui::ScrollArea::vertical();
            if let Some(offset) = offset {
                area = area.vertical_scroll_offset(offset);
            }
            area.show(ui, |ui| {
                let mut actions = Vec::new();
                section(ui, store, &OpenStates::new(), None, &mut actions);
            });
        });
        output.textures_delta.clear();
        output
            .platform_output
            .accesskit_update
            .map(|u| u.nodes.into_iter().map(|(_, n)| n).collect())
            .unwrap_or_default()
    }

    /// Presses Tab until the focus is on the row at `index`; false when it never gets there.
    fn tab_to_row(ctx: &egui::Context, store: &Store, index: usize) -> bool {
        for _ in 0..200 {
            if focused_index(ctx, store) == Some(index) {
                return true;
            }
            tab(ctx, store, 1, false);
        }
        false
    }

    /// The row index the focus is on, as the tree remembers it.
    fn focused_index(ctx: &egui::Context, store: &Store) -> Option<usize> {
        let key = focused_key(ctx)?;
        tree_rows(store).iter().position(|row| row_key(row) == key)
    }

    fn tab(ctx: &egui::Context, store: &Store, count: usize, shift: bool) {
        for _ in 0..count {
            // Shift is a modifier of the event, so the press is sent by hand here.
            let events = vec![egui::Event::Key {
                key: Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: if shift {
                    Modifiers::SHIFT
                } else {
                    Modifiers::NONE
                },
            }];
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400.0, 300.0),
                )),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    let mut actions = Vec::new();
                    section(ui, store, &OpenStates::new(), None, &mut actions);
                });
            });
            output.textures_delta.clear();
        }
    }

    #[test]
    fn tab_reaches_past_the_first_screen_and_back() {
        let dir = tempfile::tempdir().expect("temp dir");
        let names: Vec<String> = (0..200).map(|n| format!("srv{n:03}")).collect();
        let hosts: Vec<String> = names.iter().map(|n| format!("{n}.example")).collect();
        let conns: Vec<(&str, &str, Option<FolderId>)> = names
            .iter()
            .zip(&hosts)
            .map(|(n, h)| (n.as_str(), h.as_str(), None))
            .collect();
        let store = store_with(dir.path(), &[], &conns);
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        // A first frame draws the rows, then Tab is pressed many times.
        frame(&ctx, &store, egui::vec2(400.0, 300.0), &[]);
        tab(&ctx, &store, 120, false);
        let forward = focused_index(&ctx, &store).expect("focus stayed on no row");
        assert!(
            forward >= 12,
            "focus stopped at row {forward}, inside the first screen"
        );
        tab(&ctx, &store, 30, true);
        let back = focused_index(&ctx, &store).expect("focus lost on Shift+Tab");
        assert!(
            back < forward,
            "Shift+Tab did not go back: {back} after {forward}"
        );
    }

    #[test]
    fn deep_rows_stay_inside_the_window() {
        let dir = tempfile::tempdir().expect("temp dir");
        // 32 levels of folders (the limit of the store); the connection sits at depth 32.
        let ids: Vec<FolderId> = (1..=32u128).map(FolderId::from_u128).collect();
        let names: Vec<String> = (0..32).map(|n| format!("level {n:02}")).collect();
        let folders: Vec<(FolderId, &str, Option<FolderId>)> = ids
            .iter()
            .zip(&names)
            .enumerate()
            .map(|(n, (id, name))| {
                (
                    *id,
                    name.as_str(),
                    if n == 0 { None } else { Some(ids[n - 1]) },
                )
            })
            .collect();
        let long_name = "a very long connection name that goes on and on and on for a while to test the cut-off";
        let long_host = "a-very-long-host-name-that-goes-on-and-on.example.internal.corp.example";
        let conns = [(long_name, long_host, Some(ids[31]))];
        let mut store = store_with(dir.path(), &folders, &conns);
        let open: Vec<FolderId> = ids.clone();
        expand(&mut store, &open);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        let size = egui::vec2(560.0, 1400.0);
        frame(&ctx, &store, size, &[]);
        let nodes = frame(&ctx, &store, size, &[]);
        let name_rect = nodes
            .iter()
            .find(|n| n.label() == Some(long_name))
            .and_then(|n| n.bounds())
            .expect("the deep connection is not drawn");
        assert!(
            name_rect.x0 >= 0.0,
            "the name starts left of the window: {name_rect:?}"
        );
        assert!(
            name_rect.x1 <= 560.0,
            "the name leaves the window: {name_rect:?}"
        );
        for node in &nodes {
            if let Some(rect) = node.bounds() {
                assert!(
                    rect.x1 <= 560.5,
                    "a widget leaves the window: {rect:?} {:?}",
                    node.label()
                );
            }
        }
    }

    /// One frame of the tree with `events`; returns the accessibility nodes and the actions.
    fn frame_events(
        ctx: &egui::Context,
        store: &Store,
        size: egui::Vec2,
        events: Vec<egui::Event>,
    ) -> (Vec<egui::accesskit::Node>, Vec<Action>) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)),
            events,
            ..Default::default()
        };
        let mut actions = Vec::new();
        let mut output = ctx.run_ui(input, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                section(ui, store, &OpenStates::new(), None, &mut actions);
            });
        });
        output.textures_delta.clear();
        let nodes = output
            .platform_output
            .accesskit_update
            .map(|u| u.nodes.into_iter().map(|(_, n)| n).collect())
            .unwrap_or_default();
        (nodes, actions)
    }

    /// A primary click at `pos`: one frame to place the pointer, then the press and release.
    fn click_at(
        ctx: &egui::Context,
        store: &Store,
        size: egui::Vec2,
        pos: egui::Pos2,
    ) -> Vec<Action> {
        frame_events(ctx, store, size, vec![egui::Event::PointerMoved(pos)]);
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let events = vec![egui::Event::PointerMoved(pos), button(true), button(false)];
        frame_events(ctx, store, size, events).1
    }

    /// Bounds of the accessibility nodes named `label`, top to bottom.
    fn bounds_named(nodes: &[egui::accesskit::Node], label: &str) -> Vec<egui::accesskit::Rect> {
        let mut found: Vec<egui::accesskit::Rect> = nodes
            .iter()
            .filter(|n| n.label() == Some(label))
            .filter_map(|n| n.bounds())
            .collect();
        found.sort_by(|a, b| a.y0.total_cmp(&b.y0));
        found
    }

    /// A tree with three collapsed top-level folders, `Ops` first, and one connection in `Ops`.
    fn three_folders(dir: &std::path::Path) -> (Store, [FolderId; 3]) {
        let ids = [
            FolderId::from_u128(1),
            FolderId::from_u128(2),
            FolderId::from_u128(3),
        ];
        let store = store_with(
            dir,
            &[
                (ids[0], "Ops", None),
                (ids[1], "web", None),
                (ids[2], "zeta", None),
            ],
            &[("db", "db.example", Some(ids[0]))],
        );
        (store, ids)
    }

    /// A context with accesskit and the theme, after two frames that lay out the tree.
    fn tree_ctx(store: &Store) -> egui::Context {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        // Fonts and the first layout come in the first frames.
        for _ in 0..2 {
            frame_events(&ctx, store, egui::vec2(400.0, 300.0), vec![]);
        }
        ctx
    }

    #[test]
    fn folder_rows_have_an_add_button_that_adds_without_toggling() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (store, [ops, _, _]) = three_folders(dir.path());
        let ctx = tree_ctx(&store);
        let size = egui::vec2(400.0, 300.0);
        let (nodes, _) = frame_events(&ctx, &store, size, vec![]);
        let buttons = bounds_named(&nodes, BUTTON_ADD_CONNECTION);
        assert_eq!(buttons.len(), 3, "one add button per folder row");
        // The first add button sits on the Ops row; a click on it adds to Ops and nothing else.
        let at = egui::pos2(
            (buttons[0].x0 + buttons[0].x1) as f32 / 2.0,
            ((buttons[0].y0 + buttons[0].y1) / 2.0) as f32,
        );
        let actions = click_at(&ctx, &store, size, at);
        assert_eq!(actions, vec![Action::NewIn(ops)]);
        assert!(!actions.iter().any(|a| matches!(a, Action::ToggleFolder(_))));
    }

    #[test]
    fn folder_name_click_toggles_the_folder() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (store, [ops, _, _]) = three_folders(dir.path());
        let ctx = tree_ctx(&store);
        let size = egui::vec2(400.0, 300.0);
        let (nodes, _) = frame_events(&ctx, &store, size, vec![]);
        let name = bounds_named(&nodes, "Ops")[0];
        let at = egui::pos2(
            ((name.x0 + name.x1) / 2.0) as f32,
            ((name.y0 + name.y1) / 2.0) as f32,
        );
        assert_eq!(
            click_at(&ctx, &store, size, at),
            vec![Action::ToggleFolder(ops)]
        );
    }

    #[test]
    fn chevron_click_toggles_the_folder() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (store, [ops, _, _]) = three_folders(dir.path());
        let ctx = tree_ctx(&store);
        let size = egui::vec2(400.0, 300.0);
        let (nodes, _) = frame_events(&ctx, &store, size, vec![]);
        let name = bounds_named(&nodes, "Ops")[0];
        // A top-level folder starts at the left edge: its chevron is the first slot, and the
        // centre of that slot is half a slot from the edge.
        let x = tree_paint::SLOT / 2.0;
        let y = ((name.y0 + name.y1) / 2.0) as f32;
        let actions = click_at(&ctx, &store, size, egui::pos2(x, y));
        assert_eq!(actions, vec![Action::ToggleFolder(ops)]);
    }

    #[test]
    fn tree_rows_keep_a_fixed_height() {
        let dir = tempfile::tempdir().expect("temp dir");
        let (store, _) = three_folders(dir.path());
        let ctx = tree_ctx(&store);
        let (nodes, _) = frame_events(&ctx, &store, egui::vec2(400.0, 300.0), vec![]);
        let names = bounds_named(&nodes, "web");
        let ops = bounds_named(&nodes, "Ops");
        let zeta = bounds_named(&nodes, "zeta");
        let step = row_height();
        assert!(
            ((names[0].y0 - ops[0].y0) as f32 - step).abs() < 0.5,
            "rows are not {step} points apart"
        );
        assert!(
            ((zeta[0].y0 - names[0].y0) as f32 - step).abs() < 0.5,
            "rows are not {step} points apart"
        );
    }

    #[test]
    fn count_tooltip_is_singular_for_one() {
        assert_eq!(count_text(1), "1 connection");
        assert_eq!(count_text(0), "0 connections");
        assert_eq!(count_text(12), "12 connections");
    }

    #[test]
    fn focus_far_away_draws_few_rows() {
        let dir = tempfile::tempdir().expect("temp dir");
        let names: Vec<String> = (0..2000).map(|n| format!("srv{n:04}")).collect();
        let hosts: Vec<String> = names.iter().map(|n| format!("{n}.example")).collect();
        let conns: Vec<(&str, &str, Option<FolderId>)> = names
            .iter()
            .zip(&hosts)
            .map(|(n, h)| (n.as_str(), h.as_str(), None))
            .collect();
        let store = store_with(dir.path(), &[], &conns);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        frame(&ctx, &store, egui::vec2(400.0, 300.0), &[]);
        assert!(tab_to_row(&ctx, &store, 5), "focus did not reach row 5");
        // Scroll to the end: row 5 is far out of view and must still be drawn with the focus.
        let nodes = frame_scrolled(&ctx, &store, egui::vec2(400.0, 300.0), &[], Some(f32::MAX));
        let drawn = nodes
            .iter()
            .filter(|n| n.label().is_some_and(|l| l.starts_with("srv")))
            .count();
        assert!(drawn < 60, "{drawn} rows drawn for a focus on row 5");
        assert_eq!(focused_index(&ctx, &store), Some(5), "the focus was lost");
    }

    #[test]
    fn focus_memory_ends_with_the_focus() {
        let dir = tempfile::tempdir().expect("temp dir");
        let conns = [("a", "a.example", None), ("b", "b.example", None)];
        let store = store_with(dir.path(), &[], &conns);
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        frame(&ctx, &store, egui::vec2(400.0, 300.0), &[]);
        assert!(tab_to_row(&ctx, &store, 0), "focus did not reach row 0");
        assert!(focused_key(&ctx).is_some());
        // The focus leaves the tree: the memory goes with it.
        let focused = ctx.memory(|m| m.focused()).expect("a widget has the focus");
        ctx.memory_mut(|m| m.surrender_focus(focused));
        frame(&ctx, &store, egui::vec2(400.0, 300.0), &[]);
        assert!(focused_key(&ctx).is_none(), "the memory outlived the focus");
    }

    #[test]
    fn focus_survives_toggling_a_folder_above() {
        let dir = tempfile::tempdir().expect("temp dir");
        let top = FolderId::from_u128(40);
        let mut store = store_with(
            dir.path(),
            &[(top, "Top", None)],
            &[
                ("inside", "inside.example", Some(top)),
                ("loose", "loose.example", None),
            ],
        );
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        frame(&ctx, &store, egui::vec2(400.0, 300.0), &[]);
        // Collapsed: Top (0), loose (1).
        assert!(
            tab_to_row(&ctx, &store, 1),
            "focus did not reach the loose connection"
        );
        let key = focused_key(&ctx);
        store
            .set_folder_expanded(top, true)
            .expect("expand the folder");
        frame(&ctx, &store, egui::vec2(400.0, 300.0), &[]);
        assert_eq!(focused_key(&ctx), key, "the focus moved to another row");
        assert_eq!(
            focused_index(&ctx, &store),
            Some(2),
            "the row moved with its folder"
        );
    }

    /// The accessibility nodes of the header alone, in a window of `size`.
    fn header_nodes(
        ctx: &egui::Context,
        size: egui::Vec2,
        saving: bool,
    ) -> Vec<egui::accesskit::Node> {
        let mut nodes = Vec::new();
        // The header lays out in the first frame; the second one is read.
        for _ in 0..2 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let mut actions = Vec::new();
                header(ui, &mut actions, saving);
            });
            output.textures_delta.clear();
            nodes = output
                .platform_output
                .accesskit_update
                .map(|u| u.nodes.into_iter().map(|(_, n)| n).collect())
                .unwrap_or_default();
        }
        nodes
    }

    #[test]
    fn import_buttons_fit_the_smallest_window() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        let nodes = header_nodes(&ctx, egui::vec2(560.0, 480.0), false);
        let rect = |label: &str| {
            nodes
                .iter()
                .find(|n| n.label() == Some(label))
                .and_then(|n| n.bounds())
                .unwrap_or_else(|| panic!("{label} is not in the header"))
        };
        let heading = rect("All connections");
        let new_folder = rect("New Folder\u{2026}");
        let import = rect("Import\u{2026}");
        for (name, r) in [
            ("heading", heading),
            ("New Folder", new_folder),
            ("Import", import),
        ] {
            assert!(
                r.x0 >= 0.0 && r.x1 <= 560.5,
                "{name} leaves the window: {r:?}"
            );
        }
        // Left to right: the heading, New Folder, then Import.
        assert!(
            heading.x1 <= new_folder.x0 + 0.5,
            "the heading overlaps New Folder"
        );
        assert!(
            new_folder.x1 <= import.x0 + 0.5,
            "New Folder overlaps Import"
        );
    }

    #[test]
    fn import_is_grey_while_saving() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::theme::apply(&ctx, ferrolink_core::store::Theme::Light);
        let nodes = header_nodes(&ctx, egui::vec2(560.0, 480.0), true);
        let import = nodes
            .iter()
            .find(|n| n.label() == Some("Import\u{2026}"))
            .expect("Import is in the header");
        assert!(
            import.is_disabled(),
            "Import is not greyed out while saving"
        );
    }
}
