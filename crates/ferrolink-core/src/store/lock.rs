//! Owned by T-011: the advisory write lock shared by all processes.

use std::fs::{File, OpenOptions};
use std::path::Path;

use super::StoreError;

/// Exclusive lock on the store's lock file, released when dropped.
///
/// Held only for the short read-modify-write of one store file. Other processes and other
/// `Store` handles in this process block in [`WriteLock::acquire`] until it is released.
#[derive(Debug)]
pub(crate) struct WriteLock(File);

impl WriteLock {
    /// Opens or creates `path` and blocks until the exclusive lock is held.
    pub(crate) fn acquire(path: &Path) -> Result<Self, StoreError> {
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(path)
            .map_err(|source| StoreError::Io {
                path: path.to_path_buf(),
                source,
            })?;
        file.lock().map_err(|source| StoreError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Ok(Self(file))
    }
}

impl Drop for WriteLock {
    fn drop(&mut self) {
        // Closing the file releases the lock as well, so a failed unlock is not an error.
        let _ = self.0.unlock();
    }
}
