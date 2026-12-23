//! Owned by V-014: import of `.rdp` batches, one connection per file.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use ferrolink_core::model::Connection;
use ferrolink_core::rdpfile::{to_connection, RdpFile};

use crate::api::{ImportError, ImportPlan};

/// How many file names the unreadable-files warning lists before it says "and N more".
const NAMES_IN_WARNING: usize = 10;
/// Name used when a file name gives no usable text.
const FALLBACK_NAME: &str = "Connection";

/// Reads a batch of .rdp files. Files that cannot be read are skipped and counted.
pub(crate) fn plan(paths: &[PathBuf]) -> Result<ImportPlan, ImportError> {
    if paths.is_empty() {
        return Err(ImportError::Format(
            "No .rdp files were selected.".to_owned(),
        ));
    }
    let mut plan = ImportPlan::default();
    let mut used: HashSet<String> = HashSet::new();
    let mut unreadable: Vec<String> = Vec::new();
    let mut warnings: BTreeMap<String, usize> = BTreeMap::new();
    for path in paths {
        match read_one(path) {
            Some((mut connection, file_warnings)) => {
                connection.name = unique_name(&stem(path), &mut used);
                for warning in file_warnings {
                    *warnings.entry(warning).or_default() += 1;
                }
                plan.connections.push(connection);
            }
            None => unreadable.push(file_name(path)),
        }
    }
    if plan.connections.is_empty() {
        return Err(ImportError::Format(
            "None of the .rdp files could be read.".to_owned(),
        ));
    }
    if !unreadable.is_empty() {
        plan.warnings.push(skipped_warning(&unreadable));
    }
    for (text, count) in warnings {
        let files = if count == 1 { "file" } else { "files" };
        // A text that ends with a full stop keeps its stop before the count.
        let text = text.strip_suffix('.').unwrap_or(&text);
        plan.warnings.push(format!("{text}: {count} {files}"));
    }
    Ok(plan)
}

/// Reads and maps one file. Any failure gives `None`; the file name is all that is reported.
/// Stored passwords are dropped: a batch never imports a password.
fn read_one(path: &Path) -> Option<(Connection, Vec<String>)> {
    let file = RdpFile::read(path).ok()?;
    let imported = to_connection(&file).ok()?;
    let mut connection = imported.connection;
    connection
        .extra_rdp
        .retain(|key, _| !key.to_ascii_lowercase().starts_with("password"));
    Some((connection, imported.warnings))
}

/// The file name without its extension.
fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().trim().to_owned())
        .unwrap_or_default()
}

/// The file name with its extension, never the folder.
fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| FALLBACK_NAME.to_owned())
}

/// The name, or " (2)", " (3)" ... when the name is taken already (ignoring case).
fn unique_name(base: &str, used: &mut HashSet<String>) -> String {
    let base = if base.is_empty() { FALLBACK_NAME } else { base };
    let mut candidate = base.to_owned();
    let mut number = 2;
    while used.contains(&candidate.to_lowercase()) {
        candidate = format!("{base} ({number})");
        number += 1;
    }
    used.insert(candidate.to_lowercase());
    candidate
}

/// One sentence for all skipped files, with the file names.
fn skipped_warning(names: &[String]) -> String {
    let listed: Vec<&str> = names
        .iter()
        .take(NAMES_IN_WARNING)
        .map(String::as_str)
        .collect();
    let more = names.len().saturating_sub(NAMES_IN_WARNING);
    let tail = if more > 0 {
        format!(" and {more} more")
    } else {
        String::new()
    };
    let (noun, verb) = if names.len() == 1 {
        ("file", "was")
    } else {
        ("files", "were")
    };
    format!(
        "{} {noun} could not be read and {verb} skipped: {}{tail}.",
        names.len(),
        listed.join(", ")
    )
}
