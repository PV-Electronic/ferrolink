//! Owned by V-014: writes an `ImportPlan` into the store and the secret store, in one store write.

use std::collections::{HashMap, HashSet};

use ferrolink_core::model::{self, Connection, ConnectionId, Folder, FolderId};
use ferrolink_core::store::{Store, StoreError};
use ferrolink_secrets::{Credentials, SecretKey, SecretStore};
use uuid::Uuid;

use crate::api::{ImportError, ImportOptions, ImportPlan, ImportSummary};

/// Name for a folder whose name is blank after cleaning.
const FALLBACK_FOLDER: &str = "Folder";

/// Where each folder of the plan goes.
struct FolderMap {
    /// Index of each plan folder by its plan id.
    index: HashMap<FolderId, usize>,
    /// Parent of each plan folder (index), after cycles are broken.
    parent: Vec<Option<usize>>,
    /// Plan folder indices, parents before children.
    order: Vec<usize>,
    /// Final id of each plan folder: a new id, or the id of the folder it merges into.
    target: Vec<FolderId>,
    /// The folder to write, for each plan folder that is new.
    new_folders: Vec<Option<Folder>>,
}

/// Applies a plan: merges folders, skips duplicates, writes once, then the passwords.
pub(crate) fn apply(
    plan: ImportPlan,
    store: &mut Store,
    secrets: &dyn SecretStore,
    options: &ImportOptions,
) -> Result<ImportSummary, ImportError> {
    store.reload_if_changed()?;
    if let Some(under) = options.under {
        if store.folder(under).is_none() {
            return Err(StoreError::FolderNotFound(under).into());
        }
    }
    let ImportPlan {
        folders,
        connections,
        credentials,
        mut warnings,
    } = plan;
    let mut map = map_folders(&folders, options.under, store);
    let (conn_folder, conn_index) = connection_folders(&connections, &map, options.under);
    let combined: Vec<Folder> = store
        .folders()
        .iter()
        .cloned()
        .chain(map.new_folders.iter().flatten().cloned())
        .collect();
    let skipped = if options.skip_existing {
        find_duplicates(store, &connections, &conn_folder, &combined)
    } else {
        vec![false; connections.len()]
    };
    let created = decide_folders(&mut map, &conn_index, &skipped);
    let writes_passwords = options.save_passwords;
    let (out_connections, writes) = finish_connections(
        connections,
        &conn_folder,
        &skipped,
        &credentials,
        writes_passwords,
        store,
    );
    let folder_count = created.len();
    let connection_count = out_connections.len();
    store.import_batch(created, out_connections)?;
    let (saved, failed) = if options.save_passwords {
        save_passwords(secrets, &writes)
    } else {
        (0, 0)
    };
    if failed > 0 {
        warnings.push(unsaved_password_warning(failed));
    }
    Ok(ImportSummary {
        folders: folder_count,
        connections: connection_count,
        skipped_existing: skipped.iter().filter(|s| **s).count(),
        passwords: saved,
        warnings,
    })
}

/// Lower-case key of a folder: parent and trimmed name.
fn key(parent: Option<FolderId>, name: &str) -> (Option<FolderId>, String) {
    (parent, name.trim().to_lowercase())
}

/// Folder name as the store accepts it.
fn clean_name(name: &str) -> String {
    let cleaned = name.trim().replace('/', "-");
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        FALLBACK_FOLDER.to_owned()
    } else {
        cleaned.to_owned()
    }
}

/// Orders plan folders parents first and breaks parent cycles, so the folder walk terminates.
fn visit_order(parent: &mut [Option<usize>]) -> Vec<usize> {
    let n = parent.len();
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, p) in parent.iter().enumerate() {
        if let Some(p) = p {
            children[*p].push(i);
        }
    }
    let mut seen = vec![false; n];
    let mut order = Vec::with_capacity(n);
    let roots: Vec<usize> = parent
        .iter()
        .enumerate()
        .filter(|(_, p)| p.is_none())
        .map(|(i, _)| i)
        .collect();
    for start in roots {
        walk(start, &children, &mut seen, &mut order);
    }
    let pending: Vec<usize> = (0..n).filter(|&i| !seen[i]).collect();
    for start in pending {
        if !seen[start] {
            parent[start] = None;
            walk(start, &children, &mut seen, &mut order);
        }
    }
    order
}

/// Depth-first walk over the children lists; a folder is visited once.
fn walk(start: usize, children: &[Vec<usize>], seen: &mut [bool], order: &mut Vec<usize>) {
    let mut stack = vec![start];
    while let Some(i) = stack.pop() {
        if seen[i] {
            continue;
        }
        seen[i] = true;
        order.push(i);
        stack.extend(children[i].iter().rev().copied());
    }
}

/// Maps every plan folder to a merged store folder or to a new folder.
fn map_folders(plan: &[Folder], under: Option<FolderId>, store: &Store) -> FolderMap {
    let mut index: HashMap<FolderId, usize> = HashMap::new();
    for (i, folder) in plan.iter().enumerate() {
        index.entry(folder.id).or_insert(i);
    }
    let mut parent: Vec<Option<usize>> = plan
        .iter()
        .enumerate()
        .map(|(i, f)| {
            f.parent
                .and_then(|p| index.get(&p).copied())
                .filter(|&p| p != i)
        })
        .collect();
    let order = visit_order(&mut parent);
    let mut existing: HashMap<(Option<FolderId>, String), FolderId> = store
        .folders()
        .iter()
        .map(|f| (key(f.parent, &f.name), f.id))
        .collect();
    let mut taken: HashSet<FolderId> = store.folders().iter().map(|f| f.id).collect();
    let mut target = vec![Uuid::nil(); plan.len()];
    let mut new_folders: Vec<Option<Folder>> = vec![None; plan.len()];
    for &i in &order {
        let parent_target = parent[i].map_or(under, |p| Some(target[p]));
        let name = clean_name(&plan[i].name);
        let k = key(parent_target, &name);
        let id = match existing.get(&k) {
            Some(&id) => id,
            None => {
                let id = if taken.contains(&plan[i].id) {
                    Uuid::new_v4()
                } else {
                    plan[i].id
                };
                taken.insert(id);
                existing.insert(k, id);
                new_folders[i] = Some(Folder {
                    id,
                    name,
                    parent: parent_target,
                    settings: plan[i].settings.clone(),
                    profile: plan[i].profile,
                });
                id
            }
        };
        target[i] = id;
    }
    FolderMap {
        index,
        parent,
        order,
        target,
        new_folders,
    }
}

/// The folder of each connection (the target folder, or `under`) and its plan folder index.
fn connection_folders(
    connections: &[Connection],
    map: &FolderMap,
    under: Option<FolderId>,
) -> (Vec<Option<FolderId>>, Vec<Option<usize>>) {
    connections
        .iter()
        .map(
            |c| match c.folder.and_then(|f| map.index.get(&f).copied()) {
                Some(i) => (Some(map.target[i]), Some(i)),
                None => (under, None),
            },
        )
        .unzip()
}

/// For each connection: true when the store already has it (same id, or same name and host
/// with the same resolved port).
fn find_duplicates(
    store: &Store,
    connections: &[Connection],
    folders: &[Option<FolderId>],
    combined: &[Folder],
) -> Vec<bool> {
    let existing_ids: HashSet<ConnectionId> = store.connections().iter().map(|c| c.id).collect();
    let mut by_name_host: HashMap<(String, String), Vec<&Connection>> = HashMap::new();
    for c in store.connections() {
        by_name_host
            .entry((c.host.to_lowercase(), c.name.to_lowercase()))
            .or_default()
            .push(c);
    }
    let defaults = store.defaults();
    connections
        .iter()
        .zip(folders)
        .map(|(c, folder)| {
            if existing_ids.contains(&c.id) {
                return true;
            }
            let key = (c.host.to_lowercase(), c.name.to_lowercase());
            let Some(candidates) = by_name_host.get(&key) else {
                return false;
            };
            let mut probe = c.clone();
            probe.folder = *folder;
            let port = model::resolve(&probe, combined, store.profiles(), &defaults).port;
            candidates.iter().any(|e| store.resolve(e).port == port)
        })
        .collect()
}

/// Decides which new folders are written. A folder is left out when all the connections in it
/// (and in its sub-folders) were skipped; a folder empty in the source is kept. Returns the
/// folders to write, parents first.
fn decide_folders(
    map: &mut FolderMap,
    conn_index: &[Option<usize>],
    skipped: &[bool],
) -> Vec<Folder> {
    let n = map.parent.len();
    let mut src = vec![0usize; n];
    let mut kept = vec![0usize; n];
    for (k, idx) in conn_index.iter().enumerate() {
        if let Some(i) = *idx {
            src[i] += 1;
            if !skipped[k] {
                kept[i] += 1;
            }
        }
    }
    for &i in map.order.iter().rev() {
        if let Some(p) = map.parent[i] {
            src[p] += src[i];
            kept[p] += kept[i];
        }
    }
    // Several plan folders may share one target; the counts are taken per target.
    let mut target_src: HashMap<FolderId, usize> = HashMap::new();
    let mut target_kept: HashMap<FolderId, usize> = HashMap::new();
    for i in 0..n {
        *target_src.entry(map.target[i]).or_default() += src[i];
        *target_kept.entry(map.target[i]).or_default() += kept[i];
    }
    let mut dropped = vec![false; n];
    for &i in &map.order {
        let parent_dropped = map.parent[i].is_some_and(|p| dropped[p]);
        let t = map.target[i];
        let emptied = target_src.get(&t).copied().unwrap_or(0) > 0
            && target_kept.get(&t).copied().unwrap_or(0) == 0;
        dropped[i] = parent_dropped || emptied;
    }
    let mut created = Vec::new();
    for (i, slot) in map.new_folders.iter_mut().enumerate() {
        if let Some(mut folder) = slot.take() {
            if !dropped[i] {
                folder.settings.legacy_security = None;
                folder.settings.older_tls = None;
                created.push(folder);
            }
        }
    }
    created
}

/// Connections to write (skipped ones left out) and the passwords that go with them.
fn finish_connections(
    connections: Vec<Connection>,
    folders: &[Option<FolderId>],
    skipped: &[bool],
    credentials: &[(ConnectionId, Credentials)],
    keep_passwords: bool,
    store: &Store,
) -> (Vec<Connection>, Vec<(ConnectionId, Credentials)>) {
    let mut used: HashSet<ConnectionId> = store.connections().iter().map(|c| c.id).collect();
    let mut by_plan_id: HashMap<ConnectionId, &Credentials> = HashMap::new();
    for (id, creds) in credentials {
        by_plan_id.entry(*id).or_insert(creds);
    }
    let mut out = Vec::new();
    let mut writes = Vec::new();
    for ((conn, folder), skip) in connections.into_iter().zip(folders).zip(skipped) {
        if *skip {
            continue;
        }
        let plan_id = conn.id;
        let conn = finish_one(conn, *folder, &mut used);
        if keep_passwords {
            if let Some(creds) = by_plan_id.get(&plan_id) {
                writes.push((conn.id, (*creds).clone()));
            }
        }
        out.push(conn);
    }
    (out, writes)
}

/// One connection ready for the store: a free id, its folder, no legacy security, no pin.
fn finish_one(
    mut conn: Connection,
    folder: Option<FolderId>,
    used: &mut HashSet<ConnectionId>,
) -> Connection {
    if !used.insert(conn.id) {
        conn.id = Uuid::new_v4();
        used.insert(conn.id);
    }
    conn.folder = folder;
    conn.settings.legacy_security = None;
    conn.settings.older_tls = None;
    conn.cert_pin = None;
    conn
}

/// Writes the passwords; returns (saved, failed). A failure is counted, never raised.
fn save_passwords(
    secrets: &dyn SecretStore,
    writes: &[(ConnectionId, Credentials)],
) -> (usize, usize) {
    let mut saved = 0;
    let mut failed = 0;
    for (id, creds) in writes {
        match secrets.set(&SecretKey::Connection(*id), creds) {
            Ok(()) => saved += 1,
            Err(_) => {
                tracing::warn!("a password could not be saved during import");
                failed += 1;
            }
        }
    }
    (saved, failed)
}

/// The warning for passwords that could not be saved.
fn unsaved_password_warning(count: usize) -> String {
    if count == 1 {
        "1 password could not be saved. FerroLink will ask for it when you connect.".to_owned()
    } else {
        format!(
            "{count} passwords could not be saved. FerroLink will ask for them when you connect."
        )
    }
}
