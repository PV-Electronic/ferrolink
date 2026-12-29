//! Finds computers on the local network: Bonjour announcements and a TCP check of three ports.
//!
//! `start_search` returns at once. A background thread runs Bonjour browsing and the port check
//! and sends `Event`s on `Search::events`. Dropping the `Search` or calling `Search::cancel` stops
//! all work within about one connect timeout. Only private and link-local addresses are used.

#![forbid(unsafe_code)]

mod bonjour;
mod merge;
mod probe;
mod subnet;

use std::collections::BTreeSet;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use crossbeam_channel::{unbounded, Receiver, RecvTimeoutError, Sender};
use thiserror::Error;

use merge::{Merge, Report};

/// How often the collector checks the cancel flag while no report arrives.
const POLL: Duration = Duration::from_millis(100);

/// A remote service a found computer offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Service {
    /// Remote Desktop Protocol, TCP 3389.
    Rdp,
    /// VNC as offered by macOS Screen Sharing, TCP 5900.
    Vnc,
    /// Secure Shell, TCP 22.
    Ssh,
}

impl Service {
    /// The TCP port the service listens on.
    pub const fn port(self) -> u16 {
        match self {
            Self::Rdp => 3389,
            Self::Vnc => 5900,
            Self::Ssh => 22,
        }
    }
}

/// A computer found on the local network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Host {
    /// The IPv4 address.
    pub address: Ipv4Addr,
    /// The Bonjour name, when Bonjour announced the computer.
    pub name: Option<String>,
    /// The services found open or announced.
    pub services: BTreeSet<Service>,
    /// True when Bonjour announced the computer.
    pub by_bonjour: bool,
}

/// What a search reports, in the order it happens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A computer was found, or an earlier one gained a service or a name. Replace by address.
    Found(Host),
    /// Port probes done out of all port probes.
    Progress {
        /// Probes finished.
        done: usize,
        /// Probes planned.
        total: usize,
    },
    /// The search has ended (completed or cancelled).
    Finished,
    /// Something could not be done; the search goes on with the rest.
    Problem(String),
}

/// Errors of the discovery setup.
#[derive(Debug, Error)]
pub enum DiscoverError {
    /// The operating system did not list the network interfaces.
    #[error("cannot read the network interfaces: {0}")]
    Interfaces(#[from] std::io::Error),
}

/// A running search. Read `events`; `cancel` or dropping the value stops it.
pub struct Search {
    /// The events of this search, in order.
    pub events: Receiver<Event>,
    cancel: Arc<AtomicBool>,
}

impl Search {
    /// Wraps a receiver and the flag the search threads watch.
    fn new(events: Receiver<Event>, cancel: Arc<AtomicBool>) -> Self {
        Self { events, cancel }
    }

    /// Stops the search. The threads end soon; no further events are sent for the rest.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

impl Drop for Search {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Starts a search of the local network and returns at once.
pub fn start_search() -> Search {
    let (events_tx, events_rx) = unbounded();
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel);
    let spawned = thread::Builder::new()
        .name("discover".to_owned())
        .spawn(move || {
            let (reports_tx, reports_rx) = unbounded();
            tracing::info!("network search started");
            bonjour::spawn(reports_tx.clone(), Arc::clone(&worker_cancel));
            probe::spawn(reports_tx, Arc::clone(&worker_cancel));
            collect(&reports_rx, &events_tx, &worker_cancel);
        });
    if let Err(err) = spawned {
        tracing::error!(error = %err, "could not start the network search thread");
    }
    Search::new(events_rx, cancel)
}

/// Merges the reports into hosts and forwards the events until every source has ended.
fn collect(reports: &Receiver<Report>, events: &Sender<Event>, cancel: &AtomicBool) {
    let mut merge = Merge::default();
    while !cancel.load(Ordering::SeqCst) {
        match reports.recv_timeout(POLL) {
            Ok(report) => {
                if let Some(event) = merge.apply(report) {
                    if events.send(event).is_err() {
                        return;
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    tracing::info!(hosts = merge.len(), "network search finished");
    let _ = events.send(Event::Finished);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropping_the_search_sets_the_cancel_flag() {
        let cancel = Arc::new(AtomicBool::new(false));
        let (_tx, rx) = unbounded();
        let search = Search::new(rx, Arc::clone(&cancel));
        search.cancel();
        assert!(cancel.load(Ordering::SeqCst));
        let other = Arc::new(AtomicBool::new(false));
        let (_tx, rx) = unbounded();
        drop(Search::new(rx, Arc::clone(&other)));
        assert!(other.load(Ordering::SeqCst), "drop must cancel");
    }

    #[test]
    fn collector_reports_finished_when_sources_end() {
        let (reports_tx, reports_rx) = unbounded();
        let (events_tx, events_rx) = unbounded();
        let cancel = AtomicBool::new(false);
        reports_tx
            .send(Report::Open {
                address: Ipv4Addr::new(192, 168, 1, 7),
                service: Service::Ssh,
            })
            .expect("send");
        drop(reports_tx);
        collect(&reports_rx, &events_tx, &cancel);
        let events: Vec<Event> = events_rx.try_iter().collect();
        assert_eq!(events.len(), 2);
        assert!(matches!(events[0], Event::Found(_)));
        assert_eq!(events[1], Event::Finished);
    }

    #[test]
    fn collector_stops_at_once_when_cancelled() {
        let (reports_tx, reports_rx) = unbounded();
        let (events_tx, events_rx) = unbounded();
        let cancel = AtomicBool::new(true);
        reports_tx
            .send(Report::Progress { done: 1, total: 2 })
            .expect("send");
        collect(&reports_rx, &events_tx, &cancel);
        let events: Vec<Event> = events_rx.try_iter().collect();
        assert_eq!(
            events,
            vec![Event::Finished],
            "no report is read after cancel"
        );
    }
}
