//! Puts the content of a backup into the store in one write.

use std::collections::HashSet;

use super::{put, Store, StoreError};
use crate::model::{Connection, ConnectionSettings, Folder, Profile};

/// What a restore brings in. Empty lists change nothing.
#[derive(Debug, Clone, Default)]
pub struct Restore {
    /// The default overrides of the backup.
    pub defaults: Option<ConnectionSettings>,
    /// Folders.
    pub folders: Vec<Folder>,
    /// Saved connections.
    pub connections: Vec<Connection>,
    /// Shared credentials (without passwords).
    pub profiles: Vec<Profile>,
    /// Replace entries with the same id; otherwise the entry in the store stays.
    pub replace: bool,
}

/// How many entries a restore wrote.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Restored {
    /// Folders added or replaced.
    pub folders: usize,
    /// Connections added or replaced.
    pub connections: usize,
    /// Credentials added or replaced.
    pub profiles: usize,
}

/// Puts `items` into `target` by id and returns how many were written.
fn merge<T>(
    target: &mut Vec<T>,
    items: Vec<T>,
    replace: bool,
    id: impl Fn(&T) -> uuid::Uuid,
) -> usize {
    let present: HashSet<uuid::Uuid> = target.iter().map(&id).collect();
    let mut written = 0;
    for item in items {
        let key = id(&item);
        if replace || !present.contains(&key) {
            put(target, item, |other| id(other) == key);
            written += 1;
        }
    }
    written
}

impl Store {
    /// Writes the restore in one step. Folders that would sit in a cycle or under a missing
    /// parent are shown at the top level by the tree, so nothing is rejected for them.
    pub fn restore(&mut self, data: Restore) -> Result<Restored, StoreError> {
        self.mutate_connections(|file| {
            // Defaults replace the current ones only on request, or when there are none yet.
            if data.defaults.is_some() && (data.replace || file.defaults.is_none()) {
                file.defaults = data.defaults;
            }
            Ok(Restored {
                folders: merge(&mut file.folders, data.folders, data.replace, |f| f.id),
                connections: merge(&mut file.connections, data.connections, data.replace, |c| {
                    c.id
                }),
                profiles: merge(&mut file.profiles, data.profiles, data.replace, |p| p.id),
            })
        })
    }
}
