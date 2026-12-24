//! Owned by V-010: folders (tree rules, delete and undo), tags, moves and import batches (C2, 1.0).
//!
//! Every write uses the store's lock, re-read, apply and atomic write pattern. A rule that
//! fails returns `StoreError::Invalid` and writes nothing.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::{io, normalize, put, ConnectionsFile, Store, StoreError};
use crate::model::{Connection, ConnectionId, Folder, FolderId, Profile};

/// Deepest nesting of folders, counting the top level as level 1.
const MAX_LEVELS: usize = 32;

/// What `Store::delete_folder` does with the contents of the folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteFolderMode {
    /// Sub-folders and connections move to the folder's parent (the top level when it has none).
    MoveChildrenToParent,
    /// The folder, its sub-folders and their connections are deleted.
    DeleteChildren,
}

/// What a folder delete removed or moved, enough for `Store::restore_folder` to undo it.
#[derive(Debug, Clone)]
pub struct DeletedFolder {
    /// Folders removed by the delete, as they were; the deleted folder comes first.
    pub folders: Vec<Folder>,
    /// Connections removed by the delete, as they were.
    pub connections: Vec<Connection>,
    /// Sub-folders moved to the parent by the delete.
    pub moved_folders: Vec<FolderId>,
    /// Connections moved to the parent by the delete.
    pub moved_connections: Vec<ConnectionId>,
    /// Id of the deleted folder.
    pub root: FolderId,
}

/// A rule violation with a sentence the user can read.
fn invalid(message: &str) -> StoreError {
    StoreError::Invalid(message.to_owned())
}

/// Trimmed folder name, or the reason it is not allowed.
fn clean_name(name: &str) -> Result<String, StoreError> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(invalid("the folder name must not be empty"));
    }
    if trimmed.contains('/') {
        return Err(invalid("the folder name must not contain '/'"));
    }
    Ok(trimmed.to_owned())
}

/// Folders by id and the sub-folders of each folder, for the tree rules.
struct Index<'a> {
    by_id: HashMap<FolderId, &'a Folder>,
    children: HashMap<FolderId, Vec<FolderId>>,
}

impl<'a> Index<'a> {
    /// Index of the given list.
    fn new(folders: &'a [Folder]) -> Self {
        let by_id = folders.iter().map(|f| (f.id, f)).collect();
        let mut children: HashMap<FolderId, Vec<FolderId>> = HashMap::new();
        for folder in folders {
            if let Some(parent) = folder.parent {
                children.entry(parent).or_default().push(folder.id);
            }
        }
        Self { by_id, children }
    }

    /// Number of folders from the top down to `start`, both included. Fails when the chain
    /// leads back to `moved`, or loops.
    fn levels_up(&self, moved: FolderId, start: FolderId) -> Result<usize, StoreError> {
        if !self.by_id.contains_key(&start) {
            return Err(invalid("the parent folder does not exist"));
        }
        let mut count = 0;
        let mut seen = HashSet::new();
        let mut cur = Some(start);
        while let Some(id) = cur {
            if id == moved {
                return Err(invalid(
                    "a folder cannot be moved into one of its own subfolders",
                ));
            }
            if !seen.insert(id) {
                return Err(invalid(
                    "the parent folder is part of a loop in the folder tree",
                ));
            }
            count += 1;
            cur = self.by_id.get(&id).and_then(|f| f.parent);
        }
        Ok(count)
    }

    /// Number of levels below `id`; a folder without sub-folders has 0. Loops are skipped.
    fn height(&self, id: FolderId, path: &mut HashSet<FolderId>) -> usize {
        path.insert(id);
        let mut best = 0;
        for child in self.children.get(&id).into_iter().flatten() {
            if !path.contains(child) {
                best = best.max(1 + self.height(*child, path));
            }
        }
        path.remove(&id);
        best
    }

    /// Checks where `folder` may sit: its parent exists, it is not in a cycle, and it and its
    /// sub-folders stay within `MAX_LEVELS`.
    fn check_placement(&self, folder: &Folder) -> Result<(), StoreError> {
        let above = match folder.parent {
            Some(parent) => self.levels_up(folder.id, parent)?,
            None => 0,
        };
        let below = self.height(folder.id, &mut HashSet::new());
        if above + 1 + below > MAX_LEVELS {
            return Err(invalid("folders can be nested at most 32 levels deep"));
        }
        Ok(())
    }
}

/// Checks the folders with the given ids against the whole list.
fn check_folders(folders: &[Folder], changed: &[FolderId]) -> Result<(), StoreError> {
    let index = Index::new(folders);
    for id in changed {
        if let Some(folder) = index.by_id.get(id) {
            index.check_placement(folder)?;
        }
    }
    Ok(())
}

/// Ids reachable from `starts` by following sub-folders (the starts included).
fn reachable(index: &Index, starts: impl IntoIterator<Item = FolderId>) -> HashSet<FolderId> {
    let mut seen = HashSet::new();
    let mut stack: Vec<FolderId> = starts.into_iter().collect();
    while let Some(id) = stack.pop() {
        if seen.insert(id) {
            stack.extend(index.children.get(&id).into_iter().flatten().copied());
        }
    }
    seen
}

/// Walks up from `start` and returns the folder with the smallest id of a loop found on the way.
/// Every folder walked is marked covered, so each loop is reported once.
fn loop_for<'a>(
    index: &Index<'a>,
    start: FolderId,
    covered: &mut HashSet<FolderId>,
) -> Option<&'a Folder> {
    let mut path: Vec<FolderId> = Vec::new();
    let mut cur = Some(start);
    let mut rep = None;
    while let Some(id) = cur {
        if covered.contains(&id) {
            break;
        }
        if let Some(pos) = path.iter().position(|p| *p == id) {
            rep = path[pos..].iter().min().copied();
            break;
        }
        path.push(id);
        cur = index.by_id.get(&id).and_then(|f| f.parent);
    }
    covered.extend(path);
    rep.and_then(|id| index.by_id.get(&id).copied())
}

/// Folders listed at the top level: real roots, folders whose parent does not exist, and one
/// folder of each parent loop that no root leads to. Nothing is hidden.
fn top_level(folders: &[Folder]) -> Vec<&Folder> {
    let index = Index::new(folders);
    let mut top: Vec<&Folder> = folders
        .iter()
        .filter(|f| f.parent.is_none_or(|p| !index.by_id.contains_key(&p)))
        .collect();
    let mut covered = reachable(&index, top.iter().map(|f| f.id));
    let mut by_id: Vec<&Folder> = folders.iter().collect();
    by_id.sort_by_key(|f| f.id);
    for folder in by_id {
        if !covered.contains(&folder.id) {
            top.extend(loop_for(&index, folder.id, &mut covered));
        }
    }
    top
}

/// Sorts by name ignoring case, then id.
fn sort_folders(folders: &mut [&Folder]) {
    folders.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
}

/// "A/B" for folder `id`; the walk stops at a missing folder or a loop.
fn path_in(by_id: &HashMap<FolderId, &Folder>, id: FolderId) -> String {
    let mut names = Vec::new();
    let mut seen = HashSet::new();
    let mut cur = Some(id);
    while let Some(current) = cur {
        if !seen.insert(current) {
            break;
        }
        let Some(folder) = by_id.get(&current) else {
            break;
        };
        names.push(folder.name.as_str());
        cur = folder.parent;
    }
    names.reverse();
    names.join("/")
}

/// Path of the folder of a connection in lowercase; `None` when its folder does not exist.
fn folder_key(by_id: &HashMap<FolderId, &Folder>, folder: Option<FolderId>) -> Option<String> {
    match folder {
        None => Some(String::new()),
        Some(id) if by_id.contains_key(&id) => Some(path_in(by_id, id).to_lowercase()),
        Some(_) => None,
    }
}

/// Removes the folder and moves its sub-folders and connections to its parent.
fn move_children(file: &mut ConnectionsFile, root: &Folder, deleted: &mut DeletedFolder) {
    let target = root.parent;
    for folder in file
        .folders
        .iter_mut()
        .filter(|f| f.parent == Some(root.id))
    {
        // A loop can make a child the target itself; it then becomes a top-level folder.
        folder.parent = target.filter(|t| *t != folder.id);
        deleted.moved_folders.push(folder.id);
    }
    for conn in file
        .connections
        .iter_mut()
        .filter(|c| c.folder == Some(root.id))
    {
        conn.folder = target;
        deleted.moved_connections.push(conn.id);
    }
    file.folders.retain(|f| f.id != root.id);
}

/// Removes the folder, its sub-folders and every connection in them.
fn delete_subtree(file: &mut ConnectionsFile, root: FolderId, deleted: &mut DeletedFolder) {
    let subtree = reachable(&Index::new(&file.folders), [root]);
    let mut folders: Vec<Folder> = file
        .folders
        .iter()
        .filter(|f| subtree.contains(&f.id) && f.id != root)
        .cloned()
        .collect();
    deleted.folders.append(&mut folders);
    file.folders.retain(|f| !subtree.contains(&f.id));

    let in_subtree = |c: &Connection| c.folder.is_some_and(|f| subtree.contains(&f));
    let mut conns: Vec<Connection> = file
        .connections
        .iter()
        .filter(|c| in_subtree(c))
        .cloned()
        .collect();
    deleted.connections.append(&mut conns);
    file.connections.retain(|c| !in_subtree(c));
}

/// The delete itself, applied to the re-read file.
fn remove_folder(
    file: &mut ConnectionsFile,
    id: FolderId,
    mode: DeleteFolderMode,
) -> Result<DeletedFolder, StoreError> {
    let root = file
        .folders
        .iter()
        .find(|f| f.id == id)
        .cloned()
        .ok_or(StoreError::FolderNotFound(id))?;
    let mut deleted = DeletedFolder {
        folders: vec![root.clone()],
        connections: Vec::new(),
        moved_folders: Vec::new(),
        moved_connections: Vec::new(),
        root: id,
    };
    match mode {
        DeleteFolderMode::MoveChildrenToParent => move_children(file, &root, &mut deleted),
        DeleteFolderMode::DeleteChildren => delete_subtree(file, id, &mut deleted),
    }
    Ok(deleted)
}

/// Adds the folders that are not in the file again; returns their ids. A folder whose parent
/// is gone is added at the top level.
fn put_back_folders(file: &mut ConnectionsFile, folders: Vec<Folder>) -> Vec<FolderId> {
    let present: HashSet<FolderId> = file.folders.iter().map(|f| f.id).collect();
    let mut added = Vec::new();
    for folder in folders {
        if !present.contains(&folder.id) {
            added.push(folder.id);
            file.folders.push(folder);
        }
    }
    let ids: HashSet<FolderId> = file.folders.iter().map(|f| f.id).collect();
    for folder in file.folders.iter_mut().filter(|f| added.contains(&f.id)) {
        if folder.parent.is_some_and(|p| !ids.contains(&p)) {
            folder.parent = None;
        }
    }
    added
}

/// Adds the connections whose id is not in the file again.
fn put_back_connections(file: &mut ConnectionsFile, connections: Vec<Connection>) {
    let present: HashSet<ConnectionId> = file.connections.iter().map(|c| c.id).collect();
    file.connections
        .extend(connections.into_iter().filter(|c| !present.contains(&c.id)));
}

/// The undo, applied to the re-read file. Moved items go back only where the delete put them.
fn restore_into(file: &mut ConnectionsFile, deleted: DeletedFolder) -> Result<(), StoreError> {
    let target = deleted
        .folders
        .iter()
        .find(|f| f.id == deleted.root)
        .and_then(|f| f.parent);
    let mut changed = put_back_folders(file, deleted.folders);
    put_back_connections(file, deleted.connections);
    if file.folders.iter().any(|f| f.id == deleted.root) {
        for folder in file.folders.iter_mut() {
            if deleted.moved_folders.contains(&folder.id) && folder.parent == target {
                folder.parent = Some(deleted.root);
                changed.push(folder.id);
            }
        }
        for conn in file.connections.iter_mut() {
            if deleted.moved_connections.contains(&conn.id) && conn.folder == target {
                conn.folder = Some(deleted.root);
            }
        }
    }
    check_folders(&file.folders, &changed)
}

/// Rejects a list where an id appears twice.
fn ensure_unique(ids: impl Iterator<Item = uuid::Uuid>) -> Result<(), StoreError> {
    let mut seen = HashSet::new();
    if ids.into_iter().all(|id| seen.insert(id)) {
        Ok(())
    } else {
        Err(invalid("the import lists the same id twice"))
    }
}

/// Puts the batch into the re-read file and checks it; nothing is written when a check fails.
fn apply_batch(
    file: &mut ConnectionsFile,
    folders: Vec<Folder>,
    connections: Vec<Connection>,
    profiles: Vec<Profile>,
) -> Result<(), StoreError> {
    let changed: Vec<FolderId> = folders.iter().map(|f| f.id).collect();
    let replaced: HashSet<FolderId> = changed.iter().copied().collect();
    file.folders.retain(|f| !replaced.contains(&f.id));
    file.folders.extend(folders);
    check_folders(&file.folders, &changed)?;

    let live: HashSet<FolderId> = file.folders.iter().map(|f| f.id).collect();
    if let Some(missing) = connections
        .iter()
        .filter_map(|c| c.folder)
        .find(|f| !live.contains(f))
    {
        return Err(StoreError::FolderNotFound(missing));
    }
    let replaced: HashSet<ConnectionId> = connections.iter().map(|c| c.id).collect();
    file.connections.retain(|c| !replaced.contains(&c.id));
    file.connections.extend(connections);
    for profile in profiles {
        let id = profile.id;
        put(&mut file.profiles, profile, |p| p.id == id);
    }
    Ok(())
}

/// Names checked and trimmed for every folder of a batch.
fn clean_folders(folders: Vec<Folder>) -> Result<Vec<Folder>, StoreError> {
    folders
        .into_iter()
        .map(|mut folder| -> Result<Folder, StoreError> {
            folder.name = clean_name(&folder.name)?;
            Ok(folder)
        })
        .collect()
}

impl Store {
    /// The folder with this id.
    pub fn folder(&self, id: FolderId) -> Option<&Folder> {
        self.folders().iter().find(|f| f.id == id)
    }

    /// Sub-folders of `parent` (the top level for `None`), sorted by name ignoring case.
    /// The top level also lists folders that would be hidden otherwise (see `top_level`).
    pub fn child_folders(&self, parent: Option<FolderId>) -> Vec<&Folder> {
        let mut out: Vec<&Folder> = match parent {
            Some(id) => self
                .folders()
                .iter()
                .filter(|f| f.parent == Some(id))
                .collect(),
            None => top_level(self.folders()),
        };
        sort_folders(&mut out);
        out
    }

    /// Connections in `folder` (the top level for `None`, which also lists connections whose
    /// folder does not exist), sorted by name then host, ignoring case.
    pub fn connections_in(&self, folder: Option<FolderId>) -> Vec<&Connection> {
        let mut out: Vec<&Connection> = match folder {
            Some(id) => self
                .connections()
                .iter()
                .filter(|c| c.folder == Some(id))
                .collect(),
            None => {
                let live: HashSet<FolderId> = self.folders().iter().map(|f| f.id).collect();
                self.connections()
                    .iter()
                    .filter(|c| c.folder.is_none_or(|f| !live.contains(&f)))
                    .collect()
            }
        };
        out.sort_by_cached_key(|c| (c.name.to_lowercase(), c.host.to_lowercase(), c.id));
        out
    }

    /// Inserts or replaces a folder. The name is trimmed; a rule that fails writes nothing.
    pub fn upsert_folder(&mut self, mut folder: Folder) -> Result<(), StoreError> {
        folder.name = clean_name(&folder.name)?;
        let id = folder.id;
        self.mutate_connections(|file| {
            put(&mut file.folders, folder, |f| f.id == id);
            check_folders(&file.folders, &[id])
        })
    }

    /// Deletes a folder. `MoveChildrenToParent` keeps the contents, `DeleteChildren` removes
    /// the whole subtree. Returns what was removed or moved, for `restore_folder`.
    pub fn delete_folder(
        &mut self,
        id: FolderId,
        mode: DeleteFolderMode,
    ) -> Result<DeletedFolder, StoreError> {
        self.mutate_connections(|file| remove_folder(file, id, mode))
    }

    /// Undoes a `delete_folder` in one write. Items whose id exists again are left alone.
    pub fn restore_folder(&mut self, deleted: DeletedFolder) -> Result<(), StoreError> {
        self.mutate_connections(|file| restore_into(file, deleted))
    }

    /// Moves a connection into a folder, or to the top level for `None`.
    pub fn move_connection(
        &mut self,
        id: ConnectionId,
        folder: Option<FolderId>,
    ) -> Result<(), StoreError> {
        self.mutate_connections(|file| {
            if let Some(target) = folder {
                if !file.folders.iter().any(|f| f.id == target) {
                    return Err(StoreError::FolderNotFound(target));
                }
            }
            let conn = file
                .connections
                .iter_mut()
                .find(|c| c.id == id)
                .ok_or(StoreError::NotFound(id))?;
            conn.folder = folder;
            Ok(())
        })
    }

    /// Replaces the tags of a connection; they are cleaned with `clean_tags` first.
    pub fn set_tags(&mut self, id: ConnectionId, tags: Vec<String>) -> Result<(), StoreError> {
        let tags = Self::clean_tags(tags);
        self.mutate_connections(|file| {
            let conn = file
                .connections
                .iter_mut()
                .find(|c| c.id == id)
                .ok_or(StoreError::NotFound(id))?;
            conn.tags = tags;
            Ok(())
        })
    }

    /// Trims tags, drops empty ones and duplicates (ignoring case; the first spelling stays).
    pub fn clean_tags(tags: impl IntoIterator<Item = String>) -> Vec<String> {
        let mut seen: HashSet<String> = HashSet::new();
        let mut out = Vec::new();
        for tag in tags {
            let trimmed = tag.trim();
            if !trimmed.is_empty() && seen.insert(trimmed.to_lowercase()) {
                out.push(trimmed.to_owned());
            }
        }
        out
    }

    /// Every distinct tag, ignoring case, sorted.
    pub fn all_tags(&self) -> Vec<String> {
        let mut by_key: BTreeMap<String, String> = BTreeMap::new();
        for tag in self.connections().iter().flat_map(|c| c.tags.iter()) {
            let trimmed = tag.trim();
            if !trimmed.is_empty() {
                by_key
                    .entry(trimmed.to_lowercase())
                    .or_insert_with(|| trimmed.to_owned());
            }
        }
        by_key.into_values().collect()
    }

    /// Connections with a tag that starts with `prefix` (every tagged connection when empty),
    /// sorted by name.
    pub(super) fn tagged_connections(&self, prefix: &str) -> Vec<&Connection> {
        let mut hits: Vec<&Connection> = self
            .connections()
            .iter()
            .filter(|c| {
                c.tags.iter().any(|t| {
                    let t = normalize(t);
                    !t.is_empty() && t.starts_with(prefix)
                })
            })
            .collect();
        hits.sort_by_cached_key(|c| (c.name.to_lowercase(), c.id));
        hits
    }

    /// "Datacenter/Web": the names of the folders from the top down to `id`. Empty when the
    /// folder does not exist.
    pub fn folder_path(&self, id: FolderId) -> String {
        let by_id: HashMap<FolderId, &Folder> = self.folders().iter().map(|f| (f.id, f)).collect();
        path_in(&by_id, id)
    }

    /// The connection at a path such as "Datacenter/Web/srv01" (case ignored). The last segment
    /// is the connection name; a name may contain '/', so the longest folder match is tried
    /// first.
    pub fn find_by_path(&self, path: &str) -> Option<&Connection> {
        let wanted = normalize(path);
        if wanted.is_empty() {
            return None;
        }
        let by_id: HashMap<FolderId, &Folder> = self.folders().iter().map(|f| (f.id, f)).collect();
        let mut splits: Vec<(&str, &str)> = wanted
            .match_indices('/')
            .rev()
            .map(|(at, _)| (&wanted[..at], &wanted[at + 1..]))
            .collect();
        splits.push(("", wanted.as_str()));
        splits.into_iter().find_map(|(folder_part, name)| {
            self.connections().iter().find(|c| {
                normalize(&c.name) == name
                    && folder_key(&by_id, c.folder).as_deref() == Some(folder_part)
            })
        })
    }

    /// Stores a whole import in one write. Folders are checked as `upsert_folder` checks them,
    /// connections must name a folder of the result, profiles are put as `upsert_profile` puts
    /// them. Nothing is written when a check fails.
    pub fn import_batch(
        &mut self,
        folders: Vec<Folder>,
        connections: Vec<Connection>,
        profiles: Vec<Profile>,
    ) -> Result<(), StoreError> {
        let folders = clean_folders(folders)?;
        ensure_unique(folders.iter().map(|f| f.id))?;
        ensure_unique(connections.iter().map(|c| c.id))?;
        ensure_unique(profiles.iter().map(|p| p.id))?;
        self.mutate_connections(|file| apply_batch(file, folders, connections, profiles))
    }

    /// Marks a folder expanded or collapsed in the tree. Folders that no longer exist are
    /// dropped on this write. Expanding a folder that does not exist fails.
    pub fn set_folder_expanded(&mut self, id: FolderId, expanded: bool) -> Result<(), StoreError> {
        // A read-only store changes memory only, so its folders are the ones in memory.
        let live: HashSet<FolderId> = if self.read_only {
            self.folders().iter().map(|f| f.id).collect()
        } else {
            let (saved, _) = io::read_toml::<ConnectionsFile>(&self.paths.connections)?;
            saved.folders.iter().map(|f| f.id).collect()
        };
        if expanded && !live.contains(&id) {
            return Err(StoreError::FolderNotFound(id));
        }
        self.mutate_state(|st| {
            st.expanded_folders.retain(|f| live.contains(f) && *f != id);
            if expanded {
                st.expanded_folders.push(id);
            }
            Ok(())
        })
    }
}
