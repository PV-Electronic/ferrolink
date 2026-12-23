//! Owned by V-013: mRemoteNG `confCons.xml` import (format 2.6 to 2.9 and later, AES with GCM).
//!
//! The master password is checked with the root `Protected` value. Files in an older format,
//! or with another cipher or mode, are refused with a sentence that says what to change in
//! mRemoteNG. Files with `KeyProtection="Dpapi"` are read without their passwords, which are
//! bound to a Windows account. Submodules: `xml` (streaming read), `crypto` (decryption),
//! `map` (mapping).

mod crypto;
mod map;
mod xml;

use std::collections::HashMap;
use std::path::Path;

use secrecy::SecretString;
use zeroize::Zeroizing;

use crate::api::{ImportError, ImportPlan};
use crypto::{Cipher, OpenError};
use xml::{Parsed, RawNode};

/// Largest file that is read.
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// Most key derivation iterations that a file may ask for.
const MAX_ITERATIONS: u32 = 10_000_000;
/// Most key derivations (iterations times values) that one import may run.
const MAX_WORK: u64 = 1_000_000_000;
/// The oldest format that uses AES with GCM; older files use the old CBC format.
const FIRST_GCM_VERSION: (u32, u32) = (2, 6);
/// The clipboard setting exists from this format on; older files share the clipboard.
const CLIPBOARD_VERSION: (u32, u32) = (2, 7);
/// The newest format this import knows; newer files are read with a warning.
const LAST_KNOWN_VERSION: (u32, u32) = (2, 9);
/// Shown first when a file is newer than the formats this import knows.
const NEWER_WARNING: &str =
    "This file was written by a newer mRemoteNG version. Please check the imported connections.";
/// What the user does in mRemoteNG to get a readable file.
const HOW_TO_FIX: &str = "In mRemoteNG choose AES and GCM and save the file again.";

/// Reads an mRemoteNG file. `password` is the master password, `None` for the default.
pub(crate) fn plan(
    path: &Path,
    password: Option<&SecretString>,
) -> Result<ImportPlan, ImportError> {
    let bytes = read_file(path)?;
    let body: &[u8] = bytes
        .strip_prefix(&[0xEF, 0xBB, 0xBF][..])
        .unwrap_or(&bytes[..]);
    let parsed = xml::parse(body)?;
    let root = Root::from_attrs(&parsed.root_attrs)?;
    let cipher = match root.iterations {
        Some(iterations) => Some(open_cipher(password, iterations, &root, &parsed.nodes)?),
        None => None,
    };
    let mut plan = read_nodes(&parsed, cipher.as_ref(), &root)?;
    if root.newer {
        plan.warnings.insert(0, NEWER_WARNING.to_string());
    }
    Ok(plan)
}

/// Settings of the root element that the import needs.
struct Root {
    /// Key derivation iterations; `None` for DPAPI files, which use no password.
    iterations: Option<u32>,
    /// Whether the whole file content is encrypted.
    full_file: bool,
    /// The password check value (empty for DPAPI files).
    protected: String,
    /// The format is newer than `LAST_KNOWN_VERSION`.
    newer: bool,
    /// The format predates the clipboard setting (or has no version).
    pre_clipboard: bool,
}

impl Root {
    /// Checks the root attributes; every refusal says what to do.
    fn from_attrs(attrs: &HashMap<String, String>) -> Result<Self, ImportError> {
        let version = version_of(attrs)?;
        let pre_clipboard = version.is_none_or(|v| v < CLIPBOARD_VERSION);
        let newer = version.is_some_and(|v| v > LAST_KNOWN_VERSION);
        if attrs.get("KeyProtection").map(String::as_str) == Some("Dpapi") {
            return Self::dpapi(attrs, pre_clipboard, newer);
        }
        let version = version.ok_or_else(old_format)?;
        if version < FIRST_GCM_VERSION {
            return Err(old_format());
        }
        check_engine(attrs)?;
        check_mode(attrs)?;
        let protected = attrs
            .get("Protected")
            .filter(|value| !value.is_empty())
            .cloned()
            .ok_or_else(|| ImportError::Format("The file has no password check value.".into()))?;
        Ok(Self {
            iterations: Some(iterations(attrs)?),
            full_file: full_file(attrs)?,
            protected,
            newer,
            pre_clipboard,
        })
    }

    /// The root of a file protected with Windows DPAPI: no password, no full-file encryption.
    fn dpapi(
        attrs: &HashMap<String, String>,
        pre_clipboard: bool,
        newer: bool,
    ) -> Result<Self, ImportError> {
        if full_file(attrs)? {
            return Err(ImportError::Format(
                "This file is protected with Windows (DPAPI) and its content is encrypted, which FerroLink cannot read.".into(),
            ));
        }
        Ok(Self {
            iterations: None,
            full_file: false,
            protected: String::new(),
            newer,
            pre_clipboard,
        })
    }
}

/// Reads the file, refusing one over 64 MB.
fn read_file(path: &Path) -> Result<Vec<u8>, ImportError> {
    let io_error = |source: std::io::Error| ImportError::Io {
        path: path.to_path_buf(),
        source,
    };
    let meta = std::fs::metadata(path).map_err(io_error)?;
    if meta.len() > MAX_FILE_BYTES {
        return Err(ImportError::Format("The file is larger than 64 MB.".into()));
    }
    std::fs::read(path).map_err(io_error)
}

/// Format version as (major, minor); `None` when the attribute is absent.
fn version_of(attrs: &HashMap<String, String>) -> Result<Option<(u32, u32)>, ImportError> {
    let Some(text) = attrs.get("ConfVersion") else {
        return Ok(None);
    };
    let text = text.trim().replace(',', ".");
    let parsed = match text.split_once('.') {
        Some((major, minor)) => major.parse::<u32>().ok().zip(minor.parse::<u32>().ok()),
        None => text.parse::<u32>().ok().map(|major| (major, 0)),
    };
    parsed.map(Some).ok_or_else(|| {
        ImportError::Format("The format version of this file is not a number.".into())
    })
}

/// The message for files in the old encryption format.
fn old_format() -> ImportError {
    ImportError::Format(format!(
        "This file uses the old encryption format (CBC), which FerroLink cannot read. {HOW_TO_FIX}"
    ))
}

/// Encryption engine: only AES is read.
fn check_engine(attrs: &HashMap<String, String>) -> Result<(), ImportError> {
    let engine = attrs.get("EncryptionEngine").map_or("", String::as_str);
    if engine.eq_ignore_ascii_case("AES") {
        return Ok(());
    }
    let name = ["Twofish", "Serpent"]
        .into_iter()
        .find(|known| engine.eq_ignore_ascii_case(known));
    Err(ImportError::Format(match name {
        Some(name) => {
            format!("This file is encrypted with {name}, which FerroLink cannot read. {HOW_TO_FIX}")
        }
        None => {
            format!("This file uses an encryption engine that FerroLink cannot read. {HOW_TO_FIX}")
        }
    }))
}

/// Block cipher mode: only GCM is read.
fn check_mode(attrs: &HashMap<String, String>) -> Result<(), ImportError> {
    let mode = attrs.get("BlockCipherMode").map_or("", String::as_str);
    if mode.eq_ignore_ascii_case("GCM") {
        return Ok(());
    }
    let name = ["CCM", "EAX"]
        .into_iter()
        .find(|known| mode.eq_ignore_ascii_case(known));
    Err(ImportError::Format(match name {
        Some(name) => {
            format!("This file uses the {name} mode, which FerroLink cannot read. {HOW_TO_FIX}")
        }
        None => {
            format!("This file uses a block cipher mode that FerroLink cannot read. {HOW_TO_FIX}")
        }
    }))
}

/// Key derivation iterations, 1 to 10,000,000.
fn iterations(attrs: &HashMap<String, String>) -> Result<u32, ImportError> {
    attrs
        .get("KdfIterations")
        .and_then(|value| value.trim().parse::<u32>().ok())
        .filter(|count| (1..=MAX_ITERATIONS).contains(count))
        .ok_or_else(|| {
            ImportError::Format(
                "The key derivation iterations are missing or not between 1 and 10,000,000.".into(),
            )
        })
}

/// Whether the whole file content is encrypted (`FullFileEncryption`, default false).
fn full_file(attrs: &HashMap<String, String>) -> Result<bool, ImportError> {
    match attrs
        .get("FullFileEncryption")
        .map(|v| v.trim().to_ascii_lowercase())
        .as_deref()
    {
        None | Some("false") => Ok(false),
        Some("true") => Ok(true),
        Some(_) => Err(ImportError::Format(
            "The full-file encryption flag is not true or false.".into(),
        )),
    }
}

/// Number of stored passwords, each one a key derivation when it is read.
fn password_count(nodes: &[RawNode]) -> usize {
    nodes
        .iter()
        .filter(|node| {
            node.attrs
                .get("Password")
                .is_some_and(|v| !v.trim().is_empty())
        })
        .count()
}

/// Refuses a file whose key derivations (iterations times values) exceed the work limit.
fn check_work(iterations: u32, values: usize) -> Result<(), ImportError> {
    let work = u64::from(iterations).saturating_mul(values as u64);
    if work > MAX_WORK {
        return Err(ImportError::Format(
            "This file asks for too much key derivation work (iterations times passwords is above 1,000,000,000).".into(),
        ));
    }
    Ok(())
}

/// Builds the cipher and checks the master password against the `Protected` value.
fn open_cipher(
    password: Option<&SecretString>,
    iterations: u32,
    root: &Root,
    nodes: &[RawNode],
) -> Result<Cipher, ImportError> {
    let values = 1 + if root.full_file {
        1
    } else {
        password_count(nodes)
    };
    check_work(iterations, values)?;
    let cipher = Cipher::for_password(password, iterations).ok_or(ImportError::WrongPassword)?;
    check_password(&cipher, &root.protected)?;
    Ok(cipher)
}

/// Checks the master password: the `Protected` value must open with it.
fn check_password(cipher: &Cipher, protected: &str) -> Result<(), ImportError> {
    match cipher.open(protected) {
        Ok(_) => Ok(()),
        Err(OpenError::Malformed) => Err(ImportError::Format(
            "The password check value of the file is damaged.".into(),
        )),
        Err(OpenError::Rejected) => Err(ImportError::WrongPassword),
    }
}

/// Reads the nodes, decrypting the whole content first when the file is fully encrypted.
fn read_nodes(
    parsed: &Parsed,
    cipher: Option<&Cipher>,
    root: &Root,
) -> Result<ImportPlan, ImportError> {
    match (root.full_file, cipher) {
        (true, Some(cipher)) => {
            let inner = unwrap_full_file(cipher, &parsed.root_text)?;
            let nodes = xml::parse(&inner)?;
            if let Some(iterations) = root.iterations {
                check_work(iterations, 1 + password_count(&nodes.nodes))?;
            }
            map::build(&nodes, Some(cipher), root.pre_clipboard)
        }
        _ => map::build(parsed, cipher, root.pre_clipboard),
    }
}

/// Decrypts the body of a fully encrypted file and wraps it as a document again.
fn unwrap_full_file(cipher: &Cipher, body: &str) -> Result<Zeroizing<Vec<u8>>, ImportError> {
    let plain = cipher.open(body).map_err(|error| {
        ImportError::Format(match error {
            OpenError::Malformed => "The encrypted content of the file is damaged.".into(),
            OpenError::Rejected => {
                "The encrypted content of the file does not match its check.".into()
            }
        })
    })?;
    let mut wrapped = Zeroizing::new(Vec::with_capacity(plain.len() + 26));
    wrapped.extend_from_slice(b"<Connections>");
    wrapped.extend_from_slice(&plain);
    wrapped.extend_from_slice(b"</Connections>");
    Ok(wrapped)
}
