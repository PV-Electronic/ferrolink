//! `.rdp` batch import (V-014).

use std::fs;
use std::path::PathBuf;

use ferrolink_import::api::{plan_import, ImportError, ImportSource};

/// Writes an .rdp file with the given body into `dir/sub` and returns its path.
fn rdp(dir: &std::path::Path, sub: &str, name: &str, body: &str) -> PathBuf {
    let folder = dir.join(sub);
    fs::create_dir_all(&folder).expect("mkdir");
    let path = folder.join(name);
    fs::write(&path, body).expect("write");
    path
}

#[test]
fn rdp_batch_name_collisions() {
    let dir = tempfile::tempdir().expect("tempdir");
    let body = "full address:s:host.example.com\r\n";
    let paths = vec![
        rdp(dir.path(), "a", "web.rdp", body),
        rdp(dir.path(), "b", "WEB.rdp", body),
        rdp(dir.path(), "c", "web.rdp", body),
        rdp(dir.path(), "d", "other.rdp", body),
    ];
    let plan = plan_import(&ImportSource::RdpFiles(paths)).expect("reads");
    let names: Vec<&str> = plan.connections.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["web", "WEB (2)", "web (3)", "other"]);
    assert!(plan
        .connections
        .iter()
        .all(|c| c.host == "host.example.com"));
    assert!(plan.connections.iter().all(|c| c.folder.is_none()));
}

#[test]
fn rdp_batch_skips_unreadable_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    let good = rdp(
        dir.path(),
        "ok",
        "good.rdp",
        "full address:s:good.example.com\r\n",
    );
    let missing = dir.path().join("missing.rdp");
    let no_address = rdp(dir.path(), "bad", "noaddress.rdp", "username:s:alice\r\n");
    let plan = plan_import(&ImportSource::RdpFiles(vec![good, missing, no_address]))
        .expect("one file reads");
    assert_eq!(plan.connections.len(), 1);
    let warning = plan
        .warnings
        .iter()
        .find(|w| w.contains("missing.rdp"))
        .expect("warning names the file");
    assert!(warning.contains("noaddress.rdp"));
    let dir_text = dir.path().display().to_string();
    assert!(
        plan.warnings.iter().all(|w| !w.contains(&dir_text)),
        "no folder in warnings: {:?}",
        plan.warnings
    );

    let none = plan_import(&ImportSource::RdpFiles(vec![dir.path().join("gone.rdp")]));
    assert!(matches!(none, Err(ImportError::Format(_))));
}

#[test]
fn rdp_batch_never_takes_passwords() {
    let dir = tempfile::tempdir().expect("tempdir");
    let body = "full address:s:host.example.com\r\nusername:s:alice\r\npassword 51:b:01000000PLACEHOLDER\r\n";
    let path = rdp(dir.path(), "p", "secret.rdp", body);
    let plan = plan_import(&ImportSource::RdpFiles(vec![path])).expect("reads");
    assert!(plan.credentials.is_empty());
    let conn = &plan.connections[0];
    assert_eq!(conn.settings.username.as_deref(), Some("alice"));
    assert!(
        conn.extra_rdp
            .keys()
            .all(|k| !k.to_lowercase().starts_with("password")),
        "no password key kept"
    );
    assert!(conn.extra_rdp.values().all(|v| !v.contains("PLACEHOLDER")));
    assert!(plan.warnings.iter().any(|w| w.contains("Windows-only")));
}
