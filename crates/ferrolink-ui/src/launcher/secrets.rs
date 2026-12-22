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

    /// Starts `job` for connection `id`. Returns false when no thread could be started.
    pub fn start(&mut self, job: Job, id: ConnectionId) -> bool {
        let secrets = Arc::clone(&self.secrets);
        let sender = self.sender.clone();
        let ctx = self.ctx.clone();
        let spawned = thread::Builder::new()
            .name("ferrolink-secrets".to_owned())
            .spawn(move || {
                let ok = delete_keys(secrets.as_ref(), job, id);
                // The receiver lives in the launcher; it is gone only after exit.
                let _ = sender.send(Outcome { job, ok });
                ctx.request_repaint();
            });
        let started = spawned.is_ok();
        if started {
            self.running += 1;
        } else {
            tracing::warn!(connection_id = %id, "could not start the secret deletion thread");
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

/// Deletes the keys of one job. A failure is logged with the connection id only.
fn delete_keys(secrets: &dyn SecretStore, job: Job, id: ConnectionId) -> bool {
    let mut ok = true;
    for key in keys_of(job, id) {
        if let Err(err) = secrets.delete(&key) {
            log_failure(job, id, &err);
            ok = false;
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
    /// Removes the passwords of a removed connection, unless it is back in the store.
    pub(super) fn purge_secrets(&mut self, id: ConnectionId) {
        // Another process may have saved the connection again: read the files first.
        if let Err(err) = self.store.reload_if_changed() {
            tracing::warn!(
                connection_id = %id,
                error = %err,
                "could not reload the connections; the saved password is kept"
            );
            return;
        }
        if self.store.get(id).is_some() {
            // Restored or saved again: its passwords are still in use.
            return;
        }
        if !self.secret_jobs.start(Job::Purge, id) {
            self.toasts.push(DELETE_FAILED, None);
        }
    }

    /// Purges the passwords of removed connections whose Undo toast has ended.
    pub(super) fn sweep_undo(&mut self) {
        let toasts = &self.toasts;
        let mut expired = Vec::new();
        self.undo.retain(|(toast, conn)| {
            let alive = toasts.is_alive(*toast);
            if !alive {
                expired.push(conn.id);
            }
            alive
        });
        for id in expired {
            self.purge_secrets(id);
        }
    }

    /// Removes the saved password of one connection on request.
    pub(super) fn forget_password(&mut self, id: ConnectionId) {
        self.credentials.remove(&id);
        if !self.secret_jobs.start(Job::Forget, id) {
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

    /// On exit: purges every pending Undo, then waits up to `EXIT_WAIT` for the deletions.
    pub(super) fn shut_down(&mut self) {
        for (_, conn) in std::mem::take(&mut self.undo) {
            self.purge_secrets(conn.id);
        }
        self.secret_jobs.wait(EXIT_WAIT);
    }
}
