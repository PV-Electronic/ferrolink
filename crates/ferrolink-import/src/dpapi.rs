//! Owned by V-014: reads the Windows DPAPI blobs that protect the passwords of `.rdg` files.
//!
//! Only the Windows user account that saved the file can decrypt them. Off Windows nothing can,
//! so `unprotect` returns `None` there and every such password is reported as unreadable.

use zeroize::Zeroizing;

/// The first 20 bytes of a DPAPI blob that the current user account protects.
pub(crate) const USER_BLOB_HEADER: [u8; 20] = [
    0x01, 0x00, 0x00, 0x00, 0xD0, 0x8C, 0x9D, 0xDF, 0x01, 0x15, 0xD1, 0x11, 0x8C, 0x7A, 0x00, 0xC0,
    0x4F, 0xC2, 0x97, 0xEB,
];

/// True when the blob starts with the header of a DPAPI blob for the current user account.
pub(crate) fn is_user_blob(blob: &[u8]) -> bool {
    blob.len() > USER_BLOB_HEADER.len() && blob.starts_with(&USER_BLOB_HEADER)
}

/// Decrypts a DPAPI blob for the current user account; `None` when it cannot be read.
#[cfg(windows)]
pub(crate) fn unprotect(blob: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    windows_dpapi::decrypt_data(blob, windows_dpapi::Scope::User, None)
        .ok()
        .map(Zeroizing::new)
}

/// Decrypts a DPAPI blob for the current user account; `None` when it cannot be read.
#[cfg(not(windows))]
pub(crate) fn unprotect(_blob: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    None
}
