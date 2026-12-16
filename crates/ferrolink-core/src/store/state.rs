//! Owned by T-012: pure functions on recents, favorites and never-save hosts.

use super::StateFile;
use crate::model::{ConnectionId, RecentEntry};

/// Maximum number of entries kept in `StateFile::recents`.
const MAX_RECENTS: usize = 50;

/// Puts an entry at the front of the recents.
///
/// An existing entry with the same host (compared case-insensitively) and port is removed first
/// when it has the same connection id, or none (the host was tried before it was saved), so each
/// target appears once. The list is capped at 50 entries.
pub fn push_recent(state: &mut StateFile, entry: RecentEntry) {
    let host = entry.host.to_lowercase();
    state.recents.retain(|old| {
        // A saved connection also replaces the attempt made before its host was saved.
        let same_connection =
            old.connection_id == entry.connection_id || old.connection_id.is_none();
        !(same_connection && old.port == entry.port && old.host.to_lowercase() == host)
    });
    state.recents.insert(0, entry);
    state.recents.truncate(MAX_RECENTS);
}

/// Removes the recent entry for this connection id, host (case-insensitive) and port.
/// Returns whether an entry was removed.
pub fn remove_recent(
    state: &mut StateFile,
    connection_id: Option<ConnectionId>,
    host: &str,
    port: u16,
) -> bool {
    let host = host.to_lowercase();
    let before = state.recents.len();
    state.recents.retain(|old| {
        !(old.connection_id == connection_id && old.port == port && old.host.to_lowercase() == host)
    });
    state.recents.len() != before
}

/// The first `n` recents, newest first.
pub fn visible_recents(state: &StateFile, n: usize) -> Vec<&RecentEntry> {
    state.recents.iter().take(n).collect()
}

/// Remembers that credentials are never saved for this host.
///
/// The host is trimmed and lowercased; blank hosts and duplicates are ignored.
pub fn add_never_save(state: &mut StateFile, host: &str) {
    let host = host.trim().to_lowercase();
    if host.is_empty() || state.never_save_hosts.contains(&host) {
        return;
    }
    state.never_save_hosts.push(host);
}

/// Whether credentials must not be saved for this host (case-insensitive).
pub fn is_never_save(state: &StateFile, host: &str) -> bool {
    let host = host.trim().to_lowercase();
    state
        .never_save_hosts
        .iter()
        .any(|h| h.to_lowercase() == host)
}

/// Drops favorites order entries that no longer exist.
///
/// Keeps the existing order and removes duplicates (the first occurrence wins).
pub fn normalize_favorites(state: &mut StateFile, existing: &[ConnectionId]) {
    let mut seen: Vec<ConnectionId> = Vec::with_capacity(state.favorites_order.len());
    for id in &state.favorites_order {
        if existing.contains(id) && !seen.contains(id) {
            seen.push(*id);
        }
    }
    state.favorites_order = seen;
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};
    use uuid::Uuid;

    use super::*;
    use crate::model::ConnectResult;

    fn id(n: u128) -> ConnectionId {
        Uuid::from_u128(n)
    }

    fn entry(conn: Option<ConnectionId>, host: &str, port: u16) -> RecentEntry {
        RecentEntry {
            connection_id: conn,
            host: host.to_owned(),
            port,
            at: DateTime::<Utc>::default(),
            result: ConnectResult::Connected,
        }
    }

    #[test]
    fn remove_recent_drops_only_the_matching_entry() {
        let mut state = StateFile::default();
        push_recent(&mut state, entry(Some(id(1)), "alpha.example", 3389));
        push_recent(&mut state, entry(None, "beta.example", 3389));
        assert!(!remove_recent(&mut state, None, "alpha.example", 3389));
        assert!(remove_recent(
            &mut state,
            Some(id(1)),
            "ALPHA.example",
            3389
        ));
        assert_eq!(state.recents.len(), 1);
        assert_eq!(state.recents[0].host, "beta.example");
    }

    #[test]
    fn a_saved_host_replaces_its_unsaved_attempt() {
        let mut state = StateFile::default();
        push_recent(&mut state, entry(None, "alpha.example", 3389));
        push_recent(&mut state, entry(Some(id(1)), "alpha.example", 3389));
        assert_eq!(state.recents.len(), 1);
        assert_eq!(state.recents[0].connection_id, Some(id(1)));
    }

    #[test]
    fn push_recent_dedupes_and_moves_to_front() {
        let mut state = StateFile::default();
        let a = Some(id(1));
        let b = Some(id(2));
        push_recent(&mut state, entry(a, "alpha.example", 3389));
        push_recent(&mut state, entry(b, "beta.example", 3389));
        // Same connection, host in other case, same port: replaces the old entry.
        push_recent(&mut state, entry(a, "ALPHA.example", 3389));

        assert_eq!(state.recents.len(), 2);
        assert_eq!(state.recents[0].host, "ALPHA.example");
        assert_eq!(state.recents[0].connection_id, a);
        assert_eq!(state.recents[1].host, "beta.example");

        // Same host and port but another port is a different target: kept.
        push_recent(&mut state, entry(a, "ALPHA.example", 3390));
        assert_eq!(state.recents.len(), 3);
        // Same host and port but no connection id is a different target: kept.
        push_recent(&mut state, entry(None, "ALPHA.example", 3389));
        assert_eq!(state.recents.len(), 4);
        assert_eq!(state.recents[0].connection_id, None);
        // Same connection and port but another host is a different target: kept.
        push_recent(&mut state, entry(a, "gamma.example", 3389));
        assert_eq!(state.recents.len(), 5);
        assert_eq!(state.recents[0].host, "gamma.example");
    }

    #[test]
    fn push_recent_caps_at_50() {
        let mut state = StateFile::default();
        for i in 0..60u16 {
            push_recent(
                &mut state,
                entry(Some(id(u128::from(i))), "host.example", 3389),
            );
        }
        assert_eq!(state.recents.len(), 50);
        // Newest first: the last pushed connection is at the front.
        assert_eq!(state.recents[0].connection_id, Some(id(59)));
        assert_eq!(state.recents[49].connection_id, Some(id(10)));
    }

    #[test]
    fn visible_recents_limits() {
        let mut state = StateFile::default();
        for i in 0..5u128 {
            push_recent(&mut state, entry(Some(id(i)), "host.example", 3389));
        }
        let two = visible_recents(&state, 2);
        assert_eq!(two.len(), 2);
        assert_eq!(two[0].connection_id, Some(id(4)));
        assert_eq!(two[1].connection_id, Some(id(3)));
        assert_eq!(visible_recents(&state, 0).len(), 0);
        assert_eq!(visible_recents(&state, 99).len(), 5);
    }

    #[test]
    fn never_save_case_insensitive() {
        let mut state = StateFile::default();
        add_never_save(&mut state, "  Server.Example ");
        add_never_save(&mut state, "server.example");
        add_never_save(&mut state, "");
        add_never_save(&mut state, "   ");
        assert_eq!(state.never_save_hosts, vec!["server.example".to_owned()]);

        assert!(is_never_save(&state, "SERVER.example"));
        assert!(is_never_save(&state, "server.EXAMPLE"));
        assert!(is_never_save(&state, " server.example "));
        assert!(!is_never_save(&state, "other.example"));
        assert!(!is_never_save(&state, ""));

        // A hand-edited state file may hold mixed case; the check still matches.
        state.never_save_hosts.push("Mixed.Example".to_owned());
        assert!(is_never_save(&state, "mixed.example"));
    }

    #[test]
    fn normalize_favorites_drops_missing() {
        let mut state = StateFile {
            favorites_order: vec![id(3), id(9), id(1), id(3), id(2), id(1)],
            ..StateFile::default()
        };
        normalize_favorites(&mut state, &[id(1), id(2), id(3)]);
        assert_eq!(state.favorites_order, vec![id(3), id(1), id(2)]);

        normalize_favorites(&mut state, &[]);
        assert!(state.favorites_order.is_empty());
    }
}
