//! Folders, tags, moves, undo and import batches of the 1.0 store (V-010).

use std::fs;
use std::path::Path;

use ferrolink_core::model::{Connection, ConnectionSettings, Folder, FolderId, Profile};
use ferrolink_core::store::{
    ConnectionsFile, DeleteFolderMode, DeletedFolder, Store, StoreError, StorePaths,
};
use uuid::Uuid;

/// A folder with the given id, name and parent.
fn folder(n: u128, name: &str, parent: Option<FolderId>) -> Folder {
    Folder {
        id: Uuid::from_u128(n),
        name: name.to_owned(),
        parent,
        settings: Default::default(),
        profile: None,
    }
}

/// A connection with the given id, name and folder.
fn conn(n: u128, name: &str, folder: Option<FolderId>) -> Connection {
    let mut c = Connection::new(&format!("{}.example", name.replace('/', "-")));
    c.id = Uuid::from_u128(n);
    c.name = name.to_owned();
    c.folder = folder;
    c
}

/// Store in a new temporary directory; the directory lives as long as the returned guard.
fn open(dir: &Path) -> (Store, StorePaths) {
    let paths = StorePaths::in_dir(&dir.join("store"));
    let store = Store::open(paths.clone()).expect("open store");
    (store, paths)
}

/// Sorted copy of the folder ids, for comparing states regardless of order.
fn folder_ids(store: &Store) -> Vec<FolderId> {
    let mut ids: Vec<FolderId> = store.folders().iter().map(|f| f.id).collect();
    ids.sort();
    ids
}

#[test]
fn folder_cycle_rejected() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut store, paths) = open(dir.path());
    let a = folder(1, "A", None);
    let b = folder(2, "B", Some(a.id));
    store.upsert_folder(a.clone()).expect("A");
    store.upsert_folder(b.clone()).expect("B under A");

    // A under its own child B, and A under itself.
    let mut moved = a.clone();
    moved.parent = Some(b.id);
    assert!(matches!(
        store.upsert_folder(moved),
        Err(StoreError::Invalid(_))
    ));
    let mut itself = a.clone();
    itself.parent = Some(a.id);
    assert!(matches!(
        store.upsert_folder(itself),
        Err(StoreError::Invalid(_))
    ));
    // Nothing was written.
    let again = Store::open(paths).expect("reopen");
    assert_eq!(again.folder(a.id).and_then(|f| f.parent), None);
}

#[test]
fn too_deep_rejected_with_subtree() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut store, _) = open(dir.path());
    // A chain of 32 levels is the deepest allowed.
    let mut parent = None;
    for n in 1..=32u128 {
        let f = folder(n, &format!("level{n}"), parent);
        parent = Some(f.id);
        store.upsert_folder(f).expect("within 32 levels");
    }
    let too_deep = folder(100, "level33", parent);
    assert!(matches!(
        store.upsert_folder(too_deep),
        Err(StoreError::Invalid(_))
    ));

    // A folder with a child: moving it under level 31 makes the child level 33.
    let s = folder(200, "S", None);
    let t = folder(201, "T", Some(s.id));
    store.upsert_folder(s.clone()).expect("S");
    store.upsert_folder(t).expect("T under S");
    let level31 = Uuid::from_u128(31);
    let mut moved = s.clone();
    moved.parent = Some(level31);
    assert!(matches!(
        store.upsert_folder(moved.clone()),
        Err(StoreError::Invalid(_))
    ));
    // Under level 30 the child reaches level 32: allowed.
    moved.parent = Some(Uuid::from_u128(30));
    store.upsert_folder(moved).expect("S under level 30");
}

#[test]
fn invalid_names_rejected() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut store, paths) = open(dir.path());
    for name in ["", "   ", "a/b", " / "] {
        let f = folder(5, name, None);
        assert!(
            matches!(store.upsert_folder(f), Err(StoreError::Invalid(_))),
            "{name:?}"
        );
    }
    assert!(store.folders().is_empty());
    store
        .upsert_folder(folder(6, "  Web  ", None))
        .expect("trimmed name is valid");
    let again = Store::open(paths).expect("reopen");
    assert_eq!(again.folders()[0].name, "Web");
}

#[test]
fn delete_folder_moves_children() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut store, _) = open(dir.path());
    let root = folder(1, "Root", None);
    let f = folder(2, "Mid", Some(root.id));
    let g = folder(3, "Leaf", Some(f.id));
    store.upsert_folder(root.clone()).expect("root");
    store.upsert_folder(f.clone()).expect("mid");
    store.upsert_folder(g.clone()).expect("leaf");
    let c = conn(10, "srv", Some(f.id));
    store.upsert_connection(c.clone()).expect("conn");

    let deleted = store
        .delete_folder(f.id, DeleteFolderMode::MoveChildrenToParent)
        .expect("delete");
    assert!(store.folder(f.id).is_none());
    assert_eq!(store.folder(g.id).and_then(|x| x.parent), Some(root.id));
    assert_eq!(store.get(c.id).and_then(|x| x.folder), Some(root.id));
    assert_eq!(deleted.moved_folders, vec![g.id]);
    assert_eq!(deleted.moved_connections, vec![c.id]);
    assert!(deleted.connections.is_empty());
    assert_eq!(deleted.root, f.id);
    assert_eq!(deleted.folders.len(), 1);
}

#[test]
fn delete_folder_deletes_subtree() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut store, paths) = open(dir.path());
    let root = folder(1, "Root", None);
    let f = folder(2, "Mid", Some(root.id));
    let g = folder(3, "Leaf", Some(f.id));
    store.upsert_folder(root.clone()).expect("root");
    store.upsert_folder(f.clone()).expect("mid");
    store.upsert_folder(g.clone()).expect("leaf");
    let in_mid = conn(10, "mid-srv", Some(f.id));
    let in_leaf = conn(11, "leaf-srv", Some(g.id));
    let in_root = conn(12, "root-srv", Some(root.id));
    for c in [&in_mid, &in_leaf, &in_root] {
        store.upsert_connection(c.clone()).expect("conn");
    }

    let deleted = store
        .delete_folder(f.id, DeleteFolderMode::DeleteChildren)
        .expect("delete");
    assert_eq!(folder_ids(&store), vec![root.id]);
    assert!(store.get(in_mid.id).is_none());
    assert!(store.get(in_leaf.id).is_none());
    assert!(store.get(in_root.id).is_some());
    assert!(deleted.moved_folders.is_empty());
    assert_eq!(deleted.folders.len(), 2);
    assert_eq!(deleted.connections.len(), 2);

    let again = Store::open(paths).expect("reopen");
    assert_eq!(folder_ids(&again), vec![root.id]);
    assert_eq!(again.connections().len(), 1);
}

/// Folders and connections of a store, sorted by id, for comparing states.
fn snapshot(store: &Store) -> (Vec<Folder>, Vec<Connection>) {
    let mut folders = store.folders().to_vec();
    folders.sort_by_key(|f| f.id);
    let mut connections = store.connections().to_vec();
    connections.sort_by_key(|c| c.id);
    (folders, connections)
}

/// A tree with a folder to delete, its child and grandchild, and connections on each level.
fn seeded(store: &mut Store) -> (Folder, Folder, Folder) {
    let root = folder(1, "Root", None);
    let f = folder(2, "Mid", Some(root.id));
    let g = folder(3, "Leaf", Some(f.id));
    store.upsert_folder(root.clone()).expect("root");
    store.upsert_folder(f.clone()).expect("mid");
    store.upsert_folder(g.clone()).expect("leaf");
    for c in [
        conn(10, "mid-srv", Some(f.id)),
        conn(11, "leaf-srv", Some(g.id)),
        conn(12, "root-srv", Some(root.id)),
    ] {
        store.upsert_connection(c).expect("conn");
    }
    (root, f, g)
}

#[test]
fn restore_after_both_delete_modes() {
    for mode in [
        DeleteFolderMode::MoveChildrenToParent,
        DeleteFolderMode::DeleteChildren,
    ] {
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut store, paths) = open(dir.path());
        let (_, f, _) = seeded(&mut store);
        let before = snapshot(&store);

        let deleted: DeletedFolder = store.delete_folder(f.id, mode).expect("delete");
        assert_ne!(snapshot(&store), before, "{mode:?} changed the store");
        store.restore_folder(deleted).expect("undo in one write");
        assert_eq!(snapshot(&store), before, "{mode:?} restored");

        let again = Store::open(paths).expect("reopen");
        assert_eq!(snapshot(&again), before, "{mode:?} persisted");
    }
}

#[test]
fn restore_keeps_newer_changes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut store, _) = open(dir.path());
    let (root, f, g) = seeded(&mut store);
    let mid_conn = Uuid::from_u128(10);
    let leaf_conn = Uuid::from_u128(11);

    // Move mode: the user files the moved connection somewhere else after the delete.
    let deleted = store
        .delete_folder(f.id, DeleteFolderMode::MoveChildrenToParent)
        .expect("delete");
    let other = folder(50, "Other", None);
    store.upsert_folder(other.clone()).expect("other");
    store
        .move_connection(mid_conn, Some(other.id))
        .expect("move");
    store.restore_folder(deleted).expect("restore");
    assert_eq!(
        store.get(mid_conn).and_then(|c| c.folder),
        Some(other.id),
        "a connection moved after the delete stays where the user put it"
    );
    assert_eq!(
        store.folder(g.id).and_then(|x| x.parent),
        Some(f.id),
        "the sub-folder still under the root goes back under the restored folder"
    );
    assert_eq!(store.get(leaf_conn).and_then(|c| c.folder), Some(g.id));
    assert!(store.folder(root.id).is_some());

    // Delete mode: a connection deleted with the subtree and re-created under the same id is
    // not overwritten by the undo.
    store
        .move_connection(mid_conn, Some(f.id))
        .expect("back into the folder");
    let deleted = store
        .delete_folder(f.id, DeleteFolderMode::DeleteChildren)
        .expect("delete subtree");
    assert!(store.get(mid_conn).is_none());
    let mut again = conn(10, "new-name", None);
    again.host = "new.example".to_owned();
    store.upsert_connection(again).expect("recreate");
    store.restore_folder(deleted).expect("restore");
    assert_eq!(
        store.get(mid_conn).map(|c| c.name.as_str()),
        Some("new-name")
    );
    assert!(
        store.get(leaf_conn).is_some(),
        "the other deleted connection is back"
    );
}

#[test]
fn orphans_and_cycles_stay_visible() {
    let dir = tempfile::tempdir().expect("tempdir");
    let paths = StorePaths::in_dir(&dir.path().join("store"));
    fs::create_dir_all(&paths.dir).expect("dir");
    // Hand-made data that the rules would refuse: an orphan, a two-folder loop and a
    // connection whose folder is missing.
    let root = folder(1, "Root", None);
    let orphan = folder(2, "Orphan", Some(Uuid::from_u128(999)));
    let loop_a = folder(4, "Loop A", Some(Uuid::from_u128(5)));
    let loop_b = folder(5, "Loop B", Some(Uuid::from_u128(4)));
    let below_loop = folder(6, "Below", Some(Uuid::from_u128(5)));
    let file = ConnectionsFile {
        schema_version: 1,
        folders: vec![
            root.clone(),
            orphan.clone(),
            loop_a.clone(),
            loop_b.clone(),
            below_loop,
        ],
        connections: vec![conn(20, "lost", Some(Uuid::from_u128(999)))],
        ..Default::default()
    };
    fs::write(
        &paths.connections,
        toml::to_string_pretty(&file).expect("toml"),
    )
    .expect("write");
    let store = Store::open(paths).expect("open hand-made data");

    let top: Vec<FolderId> = store.child_folders(None).iter().map(|f| f.id).collect();
    assert!(top.contains(&root.id));
    assert!(top.contains(&orphan.id), "orphan is listed");
    assert_eq!(
        top.iter()
            .filter(|id| **id == loop_a.id || **id == loop_b.id)
            .count(),
        1,
        "exactly one folder of the loop"
    );
    assert!(top.contains(&loop_a.id), "the smallest id of the loop");
    assert_eq!(top.len(), 3);
    let lost: Vec<&str> = store
        .connections_in(None)
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(lost, ["lost"]);
    // Walking down from the loop reaches both members (the UI keeps a visited set).
    let under_a: Vec<FolderId> = store
        .child_folders(Some(loop_a.id))
        .iter()
        .map(|f| f.id)
        .collect();
    assert_eq!(under_a, [loop_b.id]);
    let under_b: Vec<FolderId> = store
        .child_folders(Some(loop_b.id))
        .iter()
        .map(|f| f.id)
        .collect();
    assert!(under_b.contains(&loop_a.id), "the loop closes");
}

#[test]
fn folder_path_and_find_by_path() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut store, _) = open(dir.path());
    let dc = folder(1, "Datacenter", None);
    let web = folder(2, "Web", Some(dc.id));
    store.upsert_folder(dc.clone()).expect("dc");
    store.upsert_folder(web.clone()).expect("web");
    store
        .upsert_connection(conn(10, "srv/01", Some(web.id)))
        .expect("slash name");
    store
        .upsert_connection(conn(11, "root-host", None))
        .expect("root");
    store
        .upsert_connection(conn(12, "a/b", None))
        .expect("root slash");

    assert_eq!(store.folder_path(web.id), "Datacenter/Web");
    assert_eq!(store.folder_path(Uuid::from_u128(77)), "");
    assert_eq!(
        store.find_by_path("datacenter/WEB/srv/01").map(|c| c.id),
        Some(Uuid::from_u128(10)),
        "a connection name with '/' is found"
    );
    assert_eq!(
        store.find_by_path("Datacenter/Web/srv01"),
        None,
        "the name must match"
    );
    assert_eq!(
        store.find_by_path("root-host").map(|c| c.id),
        Some(Uuid::from_u128(11))
    );
    assert_eq!(
        store.find_by_path("a/b").map(|c| c.id),
        Some(Uuid::from_u128(12))
    );
    assert_eq!(store.find_by_path("Web/srv/01"), None);
    assert_eq!(store.find_by_path("  "), None);
}

#[test]
fn tags_are_cleaned() {
    let cleaned = Store::clean_tags(
        ["  web ", "WEB", "", "  ", "db", "Db", "x"]
            .into_iter()
            .map(str::to_owned),
    );
    assert_eq!(cleaned, ["web", "db", "x"]);

    let dir = tempfile::tempdir().expect("tempdir");
    let (mut store, paths) = open(dir.path());
    let c = conn(10, "srv", None);
    store.upsert_connection(c.clone()).expect("conn");
    store
        .set_tags(c.id, vec![" Prod ".into(), "prod".into(), "eu".into()])
        .expect("tags");
    store
        .upsert_connection(conn(11, "other", None))
        .expect("other");
    store
        .set_tags(
            Uuid::from_u128(11),
            vec!["EU".into(), "zz".into(), "Alpha".into()],
        )
        .expect("tags");
    assert_eq!(
        store.get(c.id).map(|c| c.tags.clone()),
        Some(vec!["Prod".into(), "eu".into()])
    );
    assert_eq!(store.all_tags(), ["Alpha", "eu", "Prod", "zz"]);
    assert!(matches!(
        store.set_tags(Uuid::from_u128(99), vec![]),
        Err(StoreError::NotFound(_))
    ));
    let again = Store::open(paths).expect("reopen");
    assert_eq!(again.get(c.id).map(|c| c.tags.len()), Some(2));
}

#[test]
fn find_by_tag() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut store, _) = open(dir.path());
    store.upsert_connection(conn(10, "zeta", None)).expect("a");
    store.upsert_connection(conn(11, "alpha", None)).expect("b");
    store.upsert_connection(conn(12, "mid", None)).expect("c");
    store
        .set_tags(Uuid::from_u128(10), vec!["web-eu".into()])
        .expect("a tag");
    store
        .set_tags(Uuid::from_u128(11), vec!["db".into()])
        .expect("b tag");
    store
        .set_tags(Uuid::from_u128(12), vec!["Web-US".into()])
        .expect("c tag");

    let names =
        |hits: Vec<&Connection>| -> Vec<String> { hits.iter().map(|c| c.name.clone()).collect() };
    assert_eq!(
        names(store.find("tag:web")),
        ["mid", "zeta"],
        "prefix, by name"
    );
    assert_eq!(names(store.find("TAG:  web-e")), ["zeta"]);
    assert_eq!(
        names(store.find("tag:")),
        ["alpha", "mid", "zeta"],
        "every tagged one"
    );
    assert!(store.find("tag:none").is_empty());
    assert!(
        store.find_exact("web").is_none(),
        "a tag never matches a connect target"
    );
}

#[test]
fn plain_find_ranks_tags_last() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut store, _) = open(dir.path());
    store
        .upsert_connection(conn(10, "web01", None))
        .expect("name prefix");
    store
        .upsert_connection(conn(11, "db", None))
        .expect("tag only");
    store
        .upsert_connection(conn(12, "api", None))
        .expect("name match");
    store
        .set_tags(Uuid::from_u128(11), vec!["myweb".into()])
        .expect("tag");
    store
        .set_tags(Uuid::from_u128(12), vec!["web".into()])
        .expect("tag");

    let names: Vec<&str> = store.find("web").iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["web01", "api", "db"], "tag substring comes last");
    assert_eq!(store.find("web").len(), 3);
}

#[test]
fn import_batch_writes_profiles_with_the_import_in_one_write() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut store, paths) = open(dir.path());
    let profile = Profile {
        id: Uuid::from_u128(40),
        name: "Admins".to_owned(),
        settings: ConnectionSettings {
            username: Some("admin".to_owned()),
            ..ConnectionSettings::default()
        },
        notes: String::new(),
    };
    store
        .import_batch(
            vec![folder(2, "New", None)],
            vec![conn(10, "ok", Some(Uuid::from_u128(2)))],
            vec![profile.clone()],
        )
        .expect("batch with a profile");
    let again = Store::open(paths).expect("reopen");
    assert_eq!(again.profiles().len(), 1);
    assert_eq!(again.profiles()[0].name, "Admins");
    assert_eq!(again.connections().len(), 1);

    // A duplicate profile id in the batch is refused, and nothing else is written.
    let before = snapshot(&store);
    let twice = vec![profile.clone(), profile];
    assert!(store.import_batch(Vec::new(), Vec::new(), twice).is_err());
    assert_eq!(snapshot(&store), before);
}

#[test]
fn import_batch_is_atomic() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut store, paths) = open(dir.path());
    store
        .upsert_folder(folder(1, "Existing", None))
        .expect("existing");
    let before = snapshot(&store);

    // The second connection names a folder that is not in the batch: nothing is written.
    let batch_folders = vec![
        folder(2, "New", None),
        folder(3, "Child", Some(Uuid::from_u128(2))),
    ];
    let bad = vec![
        conn(10, "ok", Some(Uuid::from_u128(2))),
        conn(11, "bad", Some(Uuid::from_u128(77))),
    ];
    assert!(store
        .import_batch(batch_folders.clone(), bad, Vec::new())
        .is_err());
    assert_eq!(snapshot(&store), before);

    // A cycle inside the batch is refused too.
    let cyc = vec![
        folder(4, "P", Some(Uuid::from_u128(5))),
        folder(5, "Q", Some(Uuid::from_u128(4))),
    ];
    assert!(matches!(
        store.import_batch(cyc, vec![], Vec::new()),
        Err(StoreError::Invalid(_))
    ));
    assert_eq!(snapshot(&store), before);

    // A large valid batch is written in one go.
    let mut many = Vec::new();
    for n in 0..2000u128 {
        many.push(conn(
            1000 + n,
            &format!("host{n:04}"),
            Some(Uuid::from_u128(2)),
        ));
    }
    store
        .import_batch(batch_folders, many, Vec::new())
        .expect("batch");
    let again = Store::open(paths).expect("reopen");
    assert_eq!(again.connections().len(), 2000);
    assert_eq!(again.folders().len(), 3);
}

#[test]
fn two_stores_write_folders_and_connections() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut first, paths) = open(dir.path());
    let mut second = Store::open(paths.clone()).expect("second handle");

    first
        .upsert_folder(folder(1, "One", None))
        .expect("folder one");
    second
        .upsert_connection(conn(10, "srv-a", None))
        .expect("conn a");
    first
        .upsert_folder(folder(2, "Two", None))
        .expect("folder two");
    second
        .move_connection(Uuid::from_u128(10), Some(Uuid::from_u128(2)))
        .expect("move");
    second
        .upsert_folder(folder(3, "Three", None))
        .expect("folder three");
    first
        .upsert_connection(conn(11, "srv-b", None))
        .expect("conn b");

    let both = Store::open(paths).expect("reopen");
    assert_eq!(both.folders().len(), 3);
    assert_eq!(both.connections().len(), 2);
    assert_eq!(
        both.get(Uuid::from_u128(10)).and_then(|c| c.folder),
        Some(Uuid::from_u128(2))
    );
}

#[test]
fn schema_version_stays_1() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut store, paths) = open(dir.path());
    store.upsert_folder(folder(1, "Web", None)).expect("folder");
    store
        .upsert_connection(conn(10, "srv", Some(Uuid::from_u128(1))))
        .expect("conn");
    let text = fs::read_to_string(&paths.connections).expect("read");
    assert!(text.contains("schema_version = 1"), "{text}");
    assert!(!text.contains("schema_version = 2"));
}

#[test]
fn expanded_folders_survive_reopen() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut store, paths) = open(dir.path());
    let a = folder(1, "A", None);
    let b = folder(2, "B", None);
    store.upsert_folder(a.clone()).expect("a");
    store.upsert_folder(b.clone()).expect("b");
    store.set_folder_expanded(a.id, true).expect("expand a");
    store
        .set_folder_expanded(a.id, true)
        .expect("expand a again");
    store.set_folder_expanded(b.id, true).expect("expand b");
    store.set_folder_expanded(b.id, false).expect("collapse b");
    let again = Store::open(paths.clone()).expect("reopen");
    assert_eq!(
        again.state().expanded_folders,
        vec![a.id],
        "no duplicates, collapse kept"
    );
    drop(again);

    // A deleted folder is dropped from the list on the next write.
    store
        .delete_folder(a.id, DeleteFolderMode::DeleteChildren)
        .expect("delete a");
    store.set_folder_expanded(b.id, true).expect("expand b");
    let last = Store::open(paths).expect("reopen");
    assert_eq!(last.state().expanded_folders, vec![b.id]);
    assert!(matches!(
        store.set_folder_expanded(Uuid::from_u128(99), true),
        Err(StoreError::FolderNotFound(_))
    ));
}

#[test]
fn failed_folder_write_changes_nothing_in_read_only_mode() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut store, paths) = open(dir.path());
    let root = folder(1, "Root", None);
    let child = folder(2, "Child", Some(root.id));
    store.upsert_folder(root.clone()).expect("root");
    store.upsert_folder(child.clone()).expect("child");
    store
        .upsert_connection(conn(10, "srv", Some(child.id)))
        .expect("conn");
    drop(store);

    let mut ro = Store::open_read_only(paths).expect("read only");
    let before = snapshot(&ro);

    // A cycle is refused and memory stays as it was.
    let mut cyclic = root.clone();
    cyclic.parent = Some(child.id);
    assert!(matches!(
        ro.upsert_folder(cyclic),
        Err(StoreError::Invalid(_))
    ));
    assert_eq!(snapshot(&ro), before);

    // An undo that fails its checks changes nothing either.
    let broken = DeletedFolder {
        folders: vec![folder(7, "Loop", Some(Uuid::from_u128(7)))],
        connections: Vec::new(),
        moved_folders: Vec::new(),
        moved_connections: Vec::new(),
        root: Uuid::from_u128(7),
    };
    assert!(ro.restore_folder(broken).is_err());
    assert_eq!(snapshot(&ro), before);

    // A batch with a dangling connection changes nothing.
    let bad = vec![conn(11, "dangling", Some(Uuid::from_u128(77)))];
    assert!(ro
        .import_batch(vec![folder(8, "New", None)], bad, Vec::new())
        .is_err());
    assert_eq!(snapshot(&ro), before);
}

#[test]
fn expanded_folder_in_read_only_memory() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (_, paths) = open(dir.path());
    let mut ro = Store::open_read_only(paths.clone()).expect("read only");
    let only_in_memory = folder(3, "Memory", None);
    ro.upsert_folder(only_in_memory.clone())
        .expect("memory only");
    ro.set_folder_expanded(only_in_memory.id, true)
        .expect("a folder that exists in memory can be expanded");
    assert_eq!(ro.state().expanded_folders, vec![only_in_memory.id]);
    // Nothing reached the disk.
    let disk = Store::open(paths).expect("reopen");
    assert!(disk.folders().is_empty());
    assert!(disk.state().expanded_folders.is_empty());
}
