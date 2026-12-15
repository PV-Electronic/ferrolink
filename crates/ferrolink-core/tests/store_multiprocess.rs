//! Two `Store` handles on one directory must not lose each other's writes.

use std::thread;

use ferrolink_core::model::Connection;
use ferrolink_core::store::{Store, StorePaths};
use uuid::Uuid;

/// Connections written by each of the two writers.
const PER_WRITER: u128 = 50;

#[test]
fn concurrent_writers_do_not_lose_updates() {
    let dir = tempfile::tempdir().expect("tempdir");
    let paths = StorePaths::in_dir(dir.path());
    // Create the files once so that both handles start from the same state.
    Store::open(paths.clone()).expect("create store");

    // Writer 0 stores the even ids and writer 1 the odd ids, so the two writers alternate
    // in the file. Each upsert is a separate read-modify-write under the lock.
    let writers: Vec<_> = (0..2u128)
        .map(|writer| {
            let paths = paths.clone();
            thread::spawn(move || {
                let mut store = Store::open(paths).expect("open writer handle");
                for i in 0..PER_WRITER {
                    let mut conn = Connection::new("host.example");
                    conn.id = Uuid::from_u128(i * 2 + writer);
                    store.upsert_connection(conn).expect("upsert");
                }
            })
        })
        .collect();
    for writer in writers {
        writer.join().expect("writer thread");
    }

    let store = Store::open(paths).expect("reopen");
    let mut ids: Vec<Uuid> = store.connections().iter().map(|c| c.id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(store.connections().len(), 100);
    assert_eq!(ids.len(), 100);
}
