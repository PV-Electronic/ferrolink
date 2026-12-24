//! Changes to the keychain made for credentials: saving a password, keeping it when the user name
//! changes, and removing it. Every change runs on its own thread, because keychain calls can
//! prompt or wait. The store itself is written on the UI thread, after the reply has arrived.
//!
//! `run_work` does the change and is what the tests call. `CredentialJobs` runs it on a thread
//! and reports back through a channel; `report_credential_jobs` hands the replies to the window.

use std::fmt;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use egui::Context;
use ferrolink_core::model::{ConnectionId, ProfileId};
use ferrolink_secrets::{Credentials, SecretError, SecretKey, SecretStore};

use super::app::Launcher;
use super::secrets::DELETE_FAILED;
use crate::dialogs::sign_in::{OwnSecret, SavedPasswordCheck, SecretPlan};

/// Toast text when the password of one connection could not be saved.
pub const OWN_SAVE_FAILED: &str = "Could not save the password for this connection";

/// One keychain change for a credential.
#[derive(Debug)]
pub enum Work {
    /// Store these credentials (user name, domain and password) under the credential.
    Write { id: ProfileId, creds: Credentials },
    /// Keep the stored password and write the new user name and domain with it.
    Retitle {
        id: ProfileId,
        username: String,
        domain: Option<String>,
    },
    /// Remove the credential's password.
    Remove(ProfileId),
    /// Store these credentials as the own password of a connection.
    SaveOwn {
        id: ConnectionId,
        creds: Credentials,
    },
    /// Remove the own password of a connection.
    RemoveOwn(ConnectionId),
}

/// Why a keychain change failed.
#[derive(Debug)]
pub enum WorkError {
    /// A user name change needs the stored password, and there is none.
    NoStoredPassword,
    /// The keychain reported an error.
    Secret(SecretError),
}

impl fmt::Display for WorkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoStoredPassword => f.write_str("no stored password"),
            Self::Secret(err) => write!(f, "{err}"),
        }
    }
}

/// What a job was started for, so that its reply reaches the right place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tag {
    /// A save from the credential form: the window waits for the reply.
    Save,
    /// A credential was deleted: a failure is shown as a toast.
    Delete,
    /// Undo of a save whose store write failed: a failure is only logged.
    Cleanup,
    /// The own password of a connection was saved: a failure is shown as a toast.
    Connection,
}

/// The outcome of one job.
#[derive(Debug)]
pub struct Reply {
    /// The job's purpose.
    pub tag: Tag,
    /// Whether the keychain change worked.
    pub result: Result<(), WorkError>,
}

/// The key of a credential's password.
fn key(id: ProfileId) -> SecretKey {
    SecretKey::Profile(id)
}

/// The key of a connection's own password.
fn own_key(id: ConnectionId) -> SecretKey {
    SecretKey::Connection(id)
}

/// Does the keychain change `work` on `secrets`. Nothing else is touched.
pub fn run_work(secrets: &dyn SecretStore, work: Work) -> Result<(), WorkError> {
    match work {
        Work::Write { id, creds } => secrets.set(&key(id), &creds).map_err(WorkError::Secret),
        Work::Retitle {
            id,
            username,
            domain,
        } => retitle(secrets, &key(id), username, domain),
        Work::Remove(id) => secrets.delete(&key(id)).map_err(WorkError::Secret),
        Work::SaveOwn { id, creds } => secrets.set(&own_key(id), &creds).map_err(WorkError::Secret),
        Work::RemoveOwn(id) => secrets.delete(&own_key(id)).map_err(WorkError::Secret),
    }
}

/// Writes a new user name and domain with the password that is stored now.
fn retitle(
    secrets: &dyn SecretStore,
    key: &SecretKey,
    username: String,
    domain: Option<String>,
) -> Result<(), WorkError> {
    let mut creds = secrets
        .get(key)
        .map_err(WorkError::Secret)?
        .ok_or(WorkError::NoStoredPassword)?;
    creds.username = username;
    creds.domain = domain;
    secrets.set(key, &creds).map_err(WorkError::Secret)
}

/// Runs keychain changes on background threads and collects their replies.
pub struct CredentialJobs {
    secrets: Arc<dyn SecretStore>,
    ctx: Context,
    sender: Sender<Reply>,
    receiver: Receiver<Reply>,
    /// Threads started whose reply has not been received yet.
    running: usize,
}

impl CredentialJobs {
    /// Jobs over `secrets`; `ctx` is asked to repaint when a job ends.
    pub fn new(secrets: Arc<dyn SecretStore>, ctx: Context) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            secrets,
            ctx,
            sender,
            receiver,
            running: 0,
        }
    }

    /// The keychain and the context to repaint, for work the credentials window runs itself.
    pub fn handles(&self) -> (Arc<dyn SecretStore>, Context) {
        (Arc::clone(&self.secrets), self.ctx.clone())
    }

    /// Starts the lookup of the own saved password of connection `id`. `None` when no thread
    /// could be started.
    pub fn check_saved_password(&self, id: ConnectionId) -> Option<SavedPasswordCheck> {
        SavedPasswordCheck::start(Arc::clone(&self.secrets), self.ctx.clone(), id)
    }

    /// Starts `work` on a thread. Returns false when no thread could be started.
    pub fn start(&mut self, tag: Tag, work: Work) -> bool {
        let secrets = Arc::clone(&self.secrets);
        let sender = self.sender.clone();
        let ctx = self.ctx.clone();
        let spawned = thread::Builder::new()
            .name("ferrolink-credentials".to_owned())
            .spawn(move || {
                let result = run_work(secrets.as_ref(), work);
                if let Err(err) = &result {
                    tracing::warn!(job = ?tag, error = %err, "could not change a saved password");
                }
                // The receiver lives in the launcher; it is gone only after exit.
                let _ = sender.send(Reply { tag, result });
                ctx.request_repaint();
            });
        let started = spawned.is_ok();
        if started {
            self.running += 1;
        } else {
            tracing::warn!("could not start the credential thread");
        }
        started
    }

    /// The replies that arrived since the last call.
    pub fn poll(&mut self) -> Vec<Reply> {
        let mut done = Vec::new();
        while let Ok(reply) = self.receiver.try_recv() {
            self.running = self.running.saturating_sub(1);
            done.push(reply);
        }
        done
    }

    /// Waits for the running jobs, but no longer than `limit`.
    pub fn wait(&mut self, limit: Duration) {
        let deadline = Instant::now() + limit;
        while self.running > 0 {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() || self.receiver.recv_timeout(left).is_err() {
                break;
            }
            self.running = self.running.saturating_sub(1);
        }
    }
}

impl Launcher {
    /// Hands the replies to the credential window that asked, and shows a failed deletion.
    pub(super) fn report_credential_jobs(&mut self) {
        for reply in self.credential_jobs.poll() {
            match reply.tag {
                Tag::Save => {
                    if let Some(window) = self.credential_window.as_mut() {
                        window.save_done(reply.result, &mut self.store, &mut self.credential_jobs);
                    }
                }
                Tag::Delete => {
                    if reply.result.is_err() {
                        self.toasts.push(DELETE_FAILED, None);
                    }
                }
                Tag::Cleanup => {}
                Tag::Connection => {
                    if reply.result.is_err() {
                        self.toasts.push(OWN_SAVE_FAILED, None);
                    }
                }
            }
        }
    }

    /// Starts the keychain work of a saved connection's own password. A job that cannot start
    /// shows the toast of its kind.
    pub(super) fn apply_own_secret(&mut self, plan: Option<SecretPlan>) {
        let Some(SecretPlan { id, own }) = plan else {
            return;
        };
        let (tag, work, failed) = match own {
            OwnSecret::Keep => return,
            OwnSecret::Write(creds) => (
                Tag::Connection,
                Work::SaveOwn { id, creds },
                OWN_SAVE_FAILED,
            ),
            OwnSecret::Remove => (Tag::Delete, Work::RemoveOwn(id), DELETE_FAILED),
        };
        if !self.credential_jobs.start(tag, work) {
            self.toasts.push(failed, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrolink_secrets::MemoryStore;
    use secrecy::{ExposeSecret, SecretString};

    fn creds(user: &str, domain: Option<&str>, pw: &str) -> Credentials {
        Credentials {
            username: user.to_owned(),
            domain: domain.map(str::to_owned),
            password: SecretString::from(pw.to_owned()),
        }
    }

    #[test]
    fn retitle_keeps_the_stored_password() {
        let secrets = MemoryStore::default();
        let id = ProfileId::from_u128(7);
        secrets
            .set(&key(id), &creds("alice", Some("CORP"), "kept-pw"))
            .expect("store");
        let work = Work::Retitle {
            id,
            username: "bob".to_owned(),
            domain: Some("CORP".to_owned()),
        };
        assert!(run_work(&secrets, work).is_ok());
        let stored = secrets.get(&key(id)).expect("read").expect("present");
        assert_eq!(stored.username, "bob");
        assert_eq!(stored.password.expose_secret(), "kept-pw");
    }

    #[test]
    fn retitle_without_stored_password_says_so() {
        let secrets = MemoryStore::default();
        let work = Work::Retitle {
            id: ProfileId::from_u128(8),
            username: "bob".to_owned(),
            domain: None,
        };
        assert!(matches!(
            run_work(&secrets, work),
            Err(WorkError::NoStoredPassword)
        ));
    }

    #[test]
    fn remove_deletes_only_the_password() {
        let secrets = MemoryStore::default();
        let id = ProfileId::from_u128(9);
        secrets
            .set(&key(id), &creds("alice", None, "pw"))
            .expect("store");
        assert!(run_work(&secrets, Work::Remove(id)).is_ok());
        assert!(secrets.get(&key(id)).expect("read").is_none());
    }
}
