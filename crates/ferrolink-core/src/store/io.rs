//! Owned by T-011: reading and atomic writing of the store files.

use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::Path;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::StoreError;

/// Attempts made when a rename fails with `PermissionDenied` (Windows: file briefly in use).
const RENAME_RETRIES: u32 = 5;
/// Pause between rename attempts.
const RENAME_DELAY: Duration = Duration::from_millis(20);

/// Length and SHA-256 of a file's bytes, used to detect changes.
///
/// A hash is used instead of the modification time because two writes of the same length can
/// share one timestamp tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileStamp {
    /// Length in bytes.
    pub(crate) len: u64,
    /// SHA-256 of the bytes.
    pub(crate) sha256: [u8; 32],
}

impl FileStamp {
    /// Stamp of the given bytes.
    pub(crate) fn of(bytes: &[u8]) -> Self {
        Self {
            len: bytes.len() as u64,
            sha256: Sha256::digest(bytes).into(),
        }
    }
}

/// Wraps an I/O error with the path it happened at.
pub(crate) fn io_err(path: &Path, source: std::io::Error) -> StoreError {
    StoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Bytes of the file; a missing file reads as empty.
pub(crate) fn read_bytes(path: &Path) -> Result<Vec<u8>, StoreError> {
    match fs::read(path) {
        Ok(bytes) => Ok(bytes),
        Err(source) if source.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(source) => Err(io_err(path, source)),
    }
}

/// Parses TOML bytes; empty bytes give `T::default()`.
pub(crate) fn parse_toml<T: DeserializeOwned + Default>(
    path: &Path,
    bytes: &[u8],
) -> Result<T, StoreError> {
    if bytes.is_empty() {
        return Ok(T::default());
    }
    let text = std::str::from_utf8(bytes).map_err(|e| StoreError::Parse {
        path: path.to_path_buf(),
        message: e.to_string(),
    })?;
    toml::from_str(text).map_err(|e| StoreError::Parse {
        path: path.to_path_buf(),
        message: e.message().to_owned(),
    })
}

/// Reads and parses a TOML file, returning the value and the stamp of the bytes it came from.
///
/// A missing file gives `T::default()`.
pub(crate) fn read_toml<T: DeserializeOwned + Default>(
    path: &Path,
) -> Result<(T, FileStamp), StoreError> {
    let bytes = read_bytes(path)?;
    let stamp = FileStamp::of(&bytes);
    let value = parse_toml(path, &bytes)?;
    Ok((value, stamp))
}

/// Writes `value` as TOML to a temporary file, syncs it and renames it over `path`.
///
/// Readers see either the old or the new file, never a partial one. Returns the stamp of the
/// written bytes. The caller must hold the store's write lock.
pub(crate) fn write_toml_atomic<T: Serialize>(
    path: &Path,
    value: &T,
) -> Result<FileStamp, StoreError> {
    let text = toml::to_string_pretty(value).map_err(|e| {
        io_err(
            path,
            std::io::Error::new(ErrorKind::InvalidData, e.to_string()),
        )
    })?;
    let bytes = text.into_bytes();
    let stamp = FileStamp::of(&bytes);
    let tmp = path.with_extension("toml.tmp");
    write_synced(&tmp, &bytes)?;
    if let Err(err) = rename_with_retry(&tmp, path) {
        // Best effort: the temporary file is not needed after a failed rename.
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    sync_parent_dir(path)?;
    Ok(stamp)
}

/// Creates or truncates `path`, writes `bytes` and syncs them to disk.
fn write_synced(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    let mut file = File::create(path).map_err(|e| io_err(path, e))?;
    file.write_all(bytes).map_err(|e| io_err(path, e))?;
    file.sync_all().map_err(|e| io_err(path, e))
}

/// Renames `from` over `to`, retrying a few times on `PermissionDenied`.
fn rename_with_retry(from: &Path, to: &Path) -> Result<(), StoreError> {
    let mut retries = 0;
    loop {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == ErrorKind::PermissionDenied && retries < RENAME_RETRIES => {
                retries += 1;
                std::thread::sleep(RENAME_DELAY);
            }
            Err(e) => return Err(io_err(to, e)),
        }
    }
}

/// Makes a completed rename durable by syncing the directory that holds `path` (Unix only).
#[cfg(unix)]
fn sync_parent_dir(path: &Path) -> Result<(), StoreError> {
    let dir = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    File::open(dir)
        .and_then(|d| d.sync_all())
        .map_err(|e| io_err(dir, e))
}

/// Directories cannot be synced on this platform; the rename alone is relied upon.
#[cfg(not(unix))]
fn sync_parent_dir(_path: &Path) -> Result<(), StoreError> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};

    use super::*;

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Sample {
        name: String,
        count: u32,
    }

    #[test]
    fn atomic_write_leaves_no_tmp_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("sample.toml");
        let value = Sample {
            name: "first".into(),
            count: 1,
        };
        write_toml_atomic(&path, &value).expect("first write");
        let value = Sample {
            name: "second".into(),
            count: 2,
        };
        let stamp = write_toml_atomic(&path, &value).expect("second write");

        let names: Vec<String> = fs::read_dir(dir.path())
            .expect("read dir")
            .map(|e| {
                e.expect("dir entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(names, vec!["sample.toml".to_owned()]);

        let (read, read_stamp): (Sample, FileStamp) = read_toml(&path).expect("read back");
        assert_eq!(read, value);
        assert_eq!(read_stamp, stamp);
    }

    #[test]
    fn missing_file_reads_as_default_with_stamp_of_empty_bytes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (value, stamp): (Sample, FileStamp) =
            read_toml(&dir.path().join("absent.toml")).expect("read missing");
        assert_eq!(value, Sample::default());
        assert_eq!(stamp, FileStamp::of(&[]));
    }

    #[test]
    fn stamp_changes_on_same_length_write() {
        let a = FileStamp::of(b"count = 1");
        let b = FileStamp::of(b"count = 2");
        assert_eq!(a.len, b.len);
        assert_ne!(a, b);
    }
}
