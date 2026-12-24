//! Owned by V-014: writes an `ImportPlan` into the store and the secret store, in one store write.

use std::collections::{HashMap, HashSet};

use ferrolink_core::model::{self, Connection, ConnectionId, Folder, FolderId, Profile, ProfileId};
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

/// Applies a plan: maps the profiles, merges folders, skips duplicates, writes once, then passwords.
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
        profiles,
        profile_passwords,
        mut warnings,
    } = plan;
    let profile_map = map_profiles(&profiles, store);
    let folders = retarget_folders(folders, &profile_map);
    let connections = retarget_connections(connections, &profile_map);
    let mut map = map_folders(&folders, options.under, store);
    let (conn_folder, conn_index) = connection_folders(&connections, &map, options.under);
    let skipped = detect_skipped(store, &connections, &conn_folder, &map, options);
    let created = decide_folders(&mut map, &conn_index, &skipped);
    let (out_connections, writes) = finish_connections(
        connections,
        &conn_folder,
        &skipped,
        &credentials,
        options.save_passwords,
        store,
    );
    let written = written_profiles(&profile_map, &created, &out_connections);
    let to_save = if options.save_passwords {
        passwords_to_save(writes, &profile_passwords, &profile_map, &written)
    } else {
        Vec::new()
    };
    let folder_count = created.len();
    let connection_count = out_connections.len();
    let profile_count = written.len();
    store.import_batch(created, out_connections, written)?;
    let (saved, failed) = save_passwords(secrets, &to_save);
    if failed > 0 {
        warnings.push(unsaved_password_warning(failed));
    }
    Ok(ImportSummary {
        folders: folder_count,
        connections: connection_count,
        skipped_existing: skipped.iter().filter(|s| **s).count(),
        passwords: saved,
        credentials: profile_count,
        warnings,
    })
}

/// Where each credentials profile of the plan goes.
struct ProfileMap {
    /// Final id of each plan profile: an existing profile of the store, or the new one.
    target: HashMap<ProfileId, ProfileId>,
    /// Profiles that are new in the store, with their final ids, in plan order.
    new: Vec<Profile>,
}

impl ProfileMap {
    /// The id that a plan profile id stands for; an id that is not in the plan stays as it is.
    fn target_of(&self, id: ProfileId) -> ProfileId {
        self.target.get(&id).copied().unwrap_or(id)
    }
}

/// Where one plan profile goes: an existing profile of the store, or a new one with this name.
enum Placed {
    Existing(ProfileId),
    New(String),
}

/// Lower-case, trimmed form for comparing names and user names.
fn fold(text: &str) -> String {
    text.trim().to_lowercase()
}

/// True when two optional texts are the same, ignoring case; two absent texts are the same.
fn same_text(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => fold(a) == fold(b),
        (None, None) => true,
        _ => false,
    }
}

/// Finds the profile a plan profile stands for: the store profile with the same name, user
/// name and domain, or the first free name ("name", "name (2)", ...).
fn place_profile(profile: &Profile, stored: &[Profile], used_names: &HashSet<String>) -> Placed {
    let base = profile.name.trim().to_owned();
    let username = profile.settings.username.as_deref();
    let domain = profile.settings.domain.as_deref();
    let mut k = 1usize;
    loop {
        let name = if k == 1 {
            base.clone()
        } else {
            format!("{base} ({k})")
        };
        let same_name = fold(&name);
        let found = stored.iter().find(|p| {
            fold(&p.name) == same_name
                && same_text(p.settings.username.as_deref(), username)
                && same_text(p.settings.domain.as_deref(), domain)
        });
        if let Some(existing) = found {
            return Placed::Existing(existing.id);
        }
        if !used_names.contains(&same_name) {
            return Placed::New(name);
        }
        k += 1;
    }
}

/// Maps every plan profile to an existing store profile or to a new one. A new profile keeps
/// its plan id unless the store has that id already.
fn map_profiles(plan: &[Profile], store: &Store) -> ProfileMap {
    let stored = store.profiles();
    let mut used_names: HashSet<String> = stored.iter().map(|p| fold(&p.name)).collect();
    let mut used_ids: HashSet<ProfileId> = stored.iter().map(|p| p.id).collect();
    let mut map = ProfileMap {
        target: HashMap::new(),
        new: Vec::new(),
    };
    for profile in plan {
        match place_profile(profile, stored, &used_names) {
            Placed::Existing(id) => {
                map.target.insert(profile.id, id);
            }
            Placed::New(name) => {
                used_names.insert(fold(&name));
                let id = if used_ids.insert(profile.id) {
                    profile.id
                } else {
                    let fresh = Uuid::new_v4();
                    used_ids.insert(fresh);
                    fresh
                };
                map.target.insert(profile.id, id);
                map.new.push(Profile {
                    id,
                    name,
                    settings: profile.settings.clone(),
                    notes: profile.notes.clone(),
                });
            }
        }
    }
    map
}

/// Folders with their profile ids replaced by the ids of the store.
fn retarget_folders(folders: Vec<Folder>, map: &ProfileMap) -> Vec<Folder> {
    folders
        .into_iter()
        .map(|mut f| {
            f.profile = f.profile.map(|id| map.target_of(id));
            f
        })
        .collect()
}

/// Connections with their profile ids replaced by the ids of the store.
fn retarget_connections(connections: Vec<Connection>, map: &ProfileMap) -> Vec<Connection> {
    connections
        .into_iter()
        .map(|mut c| {
            c.profile = c.profile.map(|id| map.target_of(id));
            c
        })
        .collect()
}

/// The new profiles that a written folder or connection uses. Profiles of nothing written are
/// not created.
fn written_profiles(
    map: &ProfileMap,
    created: &[Folder],
    connections: &[Connection],
) -> Vec<Profile> {
    let used: HashSet<ProfileId> = created
        .iter()
        .filter_map(|f| f.profile)
        .chain(connections.iter().filter_map(|c| c.profile))
        .collect();
    map.new
        .iter()
        .filter(|p| used.contains(&p.id))
        .cloned()
        .collect()
}

/// For each connection: true when it is left out because the store has it already. Nothing is
/// left out unless `skip_existing` is set.
fn detect_skipped(
    store: &Store,
    connections: &[Connection],
    conn_folder: &[Option<FolderId>],
    map: &FolderMap,
    options: &ImportOptions,
) -> Vec<bool> {
    if !options.skip_existing {
        return vec![false; connections.len()];
    }
    let combined: Vec<Folder> = store
        .folders()
        .iter()
        .cloned()
        .chain(map.new_folders.iter().flatten().cloned())
        .collect();
    find_duplicates(store, connections, conn_folder, &combined)
}

/// The passwords to save after the write: the connections' and the written profiles'.
fn passwords_to_save(
    connections: Vec<(ConnectionId, Credentials)>,
    profiles: &[(ProfileId, Credentials)],
    map: &ProfileMap,
    written: &[Profile],
) -> Vec<(SecretKey, Credentials)> {
    let mut out: Vec<(SecretKey, Credentials)> = connections
        .into_iter()
        .map(|(id, creds)| (SecretKey::Connection(id), creds))
        .collect();
    out.extend(profile_writes(profiles, map, written));
    out
}

/// The passwords of the new profiles that are written, under their final ids.
fn profile_writes(
    passwords: &[(ProfileId, Credentials)],
    map: &ProfileMap,
    written: &[Profile],
) -> Vec<(SecretKey, Credentials)> {
    passwords
        .iter()
        .filter_map(|(id, creds)| {
            let target = map.target_of(*id);
            written
                .iter()
                .any(|p| p.id == target)
                .then(|| (SecretKey::Profile(target), creds.clone()))
        })
        .collect()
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
    writes: &[(SecretKey, Credentials)],
) -> (usize, usize) {
    let mut saved = 0;
    let mut failed = 0;
    for (key, creds) in writes {
        match secrets.set(key, creds) {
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
