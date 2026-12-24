//! Owned by V-013/V-014: the import contract (C11), types and signatures.
//!
//! Security rule (owner decision): an import never sets `legacy_security`, never sets a
//! certificate pin, and never writes a password unless `ImportOptions::save_passwords` is true.
//! Passwords that an import reads are only handed to the secret store by `apply_import`.

use std::fmt;
use std::path::PathBuf;

use ferrolink_core::model::{Connection, ConnectionId, Folder, FolderId, Profile, ProfileId};
use ferrolink_core::store::{Store, StoreError};
use ferrolink_secrets::{Credentials, SecretStore};
use secrecy::SecretString;

/// Where an import reads from.
#[derive(Debug)]
pub enum ImportSource {
    /// An mRemoteNG `confCons.xml`; `password` is the master password, `None` for the default.
    MRemoteNg {
        /// File to read.
        path: PathBuf,
        /// Master password of the file, if it has one.
        password: Option<SecretString>,
    },
    /// An RDCMan `.rdg` file.
    RdcMan {
        /// File to read.
        path: PathBuf,
    },
    /// One or more `.rdp` files, one connection each.
    RdpFiles(Vec<PathBuf>),
}

/// What an import found, before it is written to the store.
#[derive(Clone, Default)]
pub struct ImportPlan {
    /// Folders found, with new ids.
    pub folders: Vec<Folder>,
    /// Connections found, with new ids.
    pub connections: Vec<Connection>,
    /// Credentials found, by connection id; written only when `save_passwords` is set.
    pub credentials: Vec<(ConnectionId, Credentials)>,
    /// Credentials profiles found, with new ids; written only when a folder or connection uses them.
    pub profiles: Vec<Profile>,
    /// Passwords of the profiles, by profile id; written only when `save_passwords` is set.
    pub profile_passwords: Vec<(ProfileId, Credentials)>,
    /// Things that were skipped or could not be imported, as sentences for the user.
    pub warnings: Vec<String>,
}

impl fmt::Debug for ImportPlan {
    /// Shows counts only, never names, hosts or credentials.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImportPlan")
            .field("folders", &self.folders.len())
            .field("connections", &self.connections.len())
            .field("credentials", &self.credentials.len())
            .field("profiles", &self.profiles.len())
            .field("profile_passwords", &self.profile_passwords.len())
            .field("warnings", &self.warnings.len())
            .finish()
    }
}

/// Failures of an import. Messages never contain file content.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    /// The file could not be read.
    #[error("Cannot read {path}: {source}.")]
    Io {
        /// File that failed.
        path: PathBuf,
        /// Underlying error.
        source: std::io::Error,
    },
    /// The file is not in the expected format.
    #[error("{0}")]
    Format(String),
    /// The master password of the file is wrong.
    #[error("The master password of the file is wrong.")]
    WrongPassword,
    /// The store refused the import.
    #[error("The store refused the import: {0}.")]
    Store(#[from] StoreError),
}

/// Where and how an import is stored.
#[derive(Debug, Clone, Default)]
pub struct ImportOptions {
    /// Folder that receives the top-level folders of the import; `None` for the top level.
    pub under: Option<FolderId>,
    /// Write the credentials of the import to the secret store.
    pub save_passwords: bool,
    /// Leave out connections whose id or host and name already exist.
    pub skip_existing: bool,
}

/// Counts of an applied import.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportSummary {
    /// Folders written.
    pub folders: usize,
    /// Connections written.
    pub connections: usize,
    /// Connections left out because they exist already.
    pub skipped_existing: usize,
    /// Passwords written to the secret store (connections and profiles).
    pub passwords: usize,
    /// Credentials (profiles) newly written to the store.
    pub credentials: usize,
    /// Warnings of the plan, passed on to the user.
    pub warnings: Vec<String>,
}

/// Reads the source and returns what it contains, without writing anything.
pub fn plan_import(src: &ImportSource) -> Result<ImportPlan, ImportError> {
    match src {
        ImportSource::MRemoteNg { path, password } => {
            crate::mremoteng::plan(path, password.as_ref())
        }
        ImportSource::RdcMan { path } => crate::rdcman::plan(path),
        ImportSource::RdpFiles(paths) => crate::rdpbatch::plan(paths),
    }
}

/// Writes a plan into the store and the secret store, in one store write.
pub fn apply_import(
    plan: ImportPlan,
    store: &mut Store,
    secrets: &dyn SecretStore,
    options: &ImportOptions,
) -> Result<ImportSummary, ImportError> {
    crate::apply::apply(plan, store, secrets, options)
}
