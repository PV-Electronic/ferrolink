//! Deletes saved passwords: after Undo has run out, on "Forget Saved Password" and on exit.
//!
//! Keychain calls can prompt or wait, so every deletion runs on its own thread. The thread
//! reports back through a channel and the launcher shows the toasts on the UI thread.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use egui::Context;
use ferrolink_core::model::ConnectionId;
use ferrolink_secrets::{SecretError, SecretKey, SecretStore};

use super::app::Launcher;

/// Longest the exit waits for running deletions.
pub const EXIT_WAIT: Duration = Duration::from_secs(3);

/// Toast text after "Forget Saved Password" removed the password.
pub const FORGET_DONE: &str = "Saved password removed";

/// Toast text when a saved password could not be deleted.
pub const DELETE_FAILED: &str = "Could not delete the saved password";

/// Which deletion a job does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    /// Undo is over: remove the connection's own, gateway and SSH passwords.
    Purge,
    /// The user chose "Forget Saved Password": remove the connection's own password only.
    Forget,
}

/// How a job ended, reported to the UI thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outcome {
    /// The job that ended.
    pub job: Job,
    /// Whether every key was deleted.
    pub ok: bool,
}

/// The keys a purge removes. Profile secrets are shared and never listed here.
pub fn purge_keys(id: ConnectionId) -> [SecretKey; 3] {
    [
        SecretKey::Connection(id),
        SecretKey::Gateway(id),
        SecretKey::Ssh(id),
    ]
}

/// The keys one job removes.
fn keys_of(job: Job, id: ConnectionId) -> Vec<SecretKey> {
    match job {
        Job::Purge => purge_keys(id).to_vec(),
        Job::Forget => vec![SecretKey::Connection(id)],
    }
}

/// Runs deletions on background threads and reports their outcomes.
pub struct SecretJobs {
    secrets: Arc<dyn SecretStore>,
    ctx: Context,
    sender: Sender<Outcome>,
    receiver: Receiver<Outcome>,
    /// Threads started whose outcome has not been received yet.
    running: usize,
}

impl SecretJobs {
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

    /// Starts `job` for the connections `ids` in one thread. Returns false when no thread could
    /// be started.
    pub fn start(&mut self, job: Job, ids: Vec<ConnectionId>) -> bool {
        let secrets = Arc::clone(&self.secrets);
        let sender = self.sender.clone();
        let ctx = self.ctx.clone();
        let spawned = thread::Builder::new()
            .name("ferrolink-secrets".to_owned())
            .spawn(move || {
                let ok = delete_keys(secrets.as_ref(), job, &ids);
                // The receiver lives in the launcher; it is gone only after exit.
                let _ = sender.send(Outcome { job, ok });
                ctx.request_repaint();
            });
        let started = spawned.is_ok();
        if started {
            self.running += 1;
        } else {
            tracing::warn!("could not start the secret deletion thread");
        }
        started
    }

    /// The outcomes of the jobs that ended since the last call.
    pub fn poll(&mut self) -> Vec<Outcome> {
        let mut done = Vec::new();
        while let Ok(outcome) = self.receiver.try_recv() {
            self.running = self.running.saturating_sub(1);
            done.push(outcome);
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

/// Deletes the keys of one job for every connection. A failure is logged with the connection id only.
fn delete_keys(secrets: &dyn SecretStore, job: Job, ids: &[ConnectionId]) -> bool {
    let mut ok = true;
    for &id in ids {
        for key in keys_of(job, id) {
            if let Err(err) = secrets.delete(&key) {
                log_failure(job, id, &err);
                ok = false;
            }
        }
    }
    ok
}

/// Writes the warning for a failed deletion. Never includes the secret or the host.
fn log_failure(job: Job, id: ConnectionId, err: &SecretError) {
    tracing::warn!(
        connection_id = %id,
        job = ?job,
        error = %err,
        "could not delete a saved password"
    );
}

impl Launcher {
    /// Removes the passwords of removed connections, unless they are back in the store. The
    /// files are read once and all the passwords go to one background job.
    pub(super) fn purge_secrets(&mut self, ids: Vec<ConnectionId>) {
        if ids.is_empty() {
            return;
        }
        // An import still saving passwords may write the ones of these connections: wait for it.
        if self.import_saving() {
            self.deferred_purge.extend(ids);
            return;
        }
        // Another process may have saved a connection again: read the files first.
        if let Err(err) = self.store.reload_if_changed() {
            tracing::warn!(
                error = %err,
                "could not reload the connections; the saved passwords are kept"
            );
            return;
        }
        // Restored or saved again: its passwords are still in use.
        let gone: Vec<ConnectionId> = ids
            .into_iter()
            .filter(|id| self.store.get(*id).is_none())
            .collect();
        if gone.is_empty() {
            return;
        }
        if !self.secret_jobs.start(Job::Purge, gone) {
            self.toasts.push(DELETE_FAILED, None);
        }
    }

    /// Purges the passwords of removed items whose Undo toast has ended.
    pub(super) fn sweep_undo(&mut self) {
        let toasts = &self.toasts;
        let mut expired = Vec::new();
        self.undo.retain(|(toast, removed)| {
            let alive = toasts.is_alive(*toast);
            if !alive {
                expired.extend(removed.connection_ids());
            }
            alive
        });
        self.purge_secrets(expired);
    }

    /// Removes the saved password of one connection on request.
    pub(super) fn forget_password(&mut self, id: ConnectionId) {
        self.credentials.remove(&id);
        if !self.secret_jobs.start(Job::Forget, vec![id]) {
            self.toasts.push(DELETE_FAILED, None);
        }
    }

    /// Shows the outcome of each finished job. A purge that worked is silent.
    pub(super) fn report_secret_jobs(&mut self) {
        for outcome in self.secret_jobs.poll() {
            match (outcome.job, outcome.ok) {
                (Job::Forget, true) => {
                    self.toasts.push(FORGET_DONE, None);
                }
                (_, false) => {
                    self.toasts.push(DELETE_FAILED, None);
                }
                (Job::Purge, true) => {}
            }
        }
    }

    /// On exit: waits for an import's passwords, purges every pending Undo, then waits for the
    /// deletions. All the waiting shares one deadline of `EXIT_WAIT`.
    pub(super) fn shut_down(&mut self) {
        let deadline = Instant::now() + EXIT_WAIT;
        let left = || deadline.saturating_duration_since(Instant::now());
        if let Some(wizard) = self.import.as_mut() {
            wizard.wait(left());
        }
        let mut pending: Vec<ConnectionId> = std::mem::take(&mut self.undo)
            .into_iter()
            .flat_map(|(_, removed)| removed.connection_ids())
            .collect();
        pending.append(&mut self.deferred_purge);
        self.purge_secrets(pending);
        self.secret_jobs.wait(left());
        self.credential_jobs.wait(left());
    }
}
