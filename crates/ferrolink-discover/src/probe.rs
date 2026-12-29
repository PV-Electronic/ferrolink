//! The TCP port check: a connect to each port of each address, without sending any bytes.

use std::io::{self, ErrorKind};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{unbounded, Receiver, Sender};

use crate::merge::Report;
use crate::{subnet, Service};

/// How long one connect may take before the port counts as closed.
const CONNECT_TIMEOUT: Duration = Duration::from_millis(800);
/// Most connects in flight at once.
const MAX_CONNECTIONS: usize = 64;
/// A refused connect that returns faster than this came from the system, not from the network:
/// an absent address needs the ARP timeout to answer HostUnreachable.
const BLOCKED_WITHIN: Duration = Duration::from_millis(20);
/// Share of the probes that must fail at once before the system is judged to block the network.
const BLOCKED_PERCENT: usize = 95;
/// The ports checked, each with the service it marks.
pub(crate) const PORTS: [(u16, Service); 3] = [
    (3389, Service::Rdp),
    (5900, Service::Vnc),
    (22, Service::Ssh),
];

/// One connect to try: address, port and the service the port marks.
type Task = (Ipv4Addr, u16, Service);

/// What one connect showed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Probe {
    /// The port accepted the connection.
    Open,
    /// Nothing listens there, or no answer came in time.
    Closed,
    /// The system refused at once: local network access is blocked.
    Blocked,
}

/// Counts of the probes of one scan.
#[derive(Debug, Default)]
struct Tally {
    done: AtomicUsize,
    blocked: AtomicUsize,
}

/// Runs the check of the local subnets in its own thread and reports to `reports`.
pub(crate) fn spawn(reports: Sender<Report>, cancel: Arc<AtomicBool>) {
    let spawned = thread::Builder::new()
        .name("discover-ports".to_owned())
        .spawn(move || match subnet::local_nics() {
            Ok(nics) => {
                let targets = subnet::scan_targets(&nics);
                tracing::info!(addresses = targets.len(), "port check started");
                scan(&targets, &PORTS, &reports, &cancel);
            }
            Err(err) => {
                tracing::warn!(error = %err, "port check could not read the interfaces");
                let _ = reports.send(Report::Problem(err.to_string()));
            }
        });
    if let Err(err) = spawned {
        tracing::error!(error = %err, "could not start the port check thread");
    }
}

/// Checks every port of every address with at most `MAX_CONNECTIONS` connects at once.
/// Returns when all tasks are done or `cancel` is set.
pub(crate) fn scan(
    addresses: &[Ipv4Addr],
    ports: &[(u16, Service)],
    reports: &Sender<Report>,
    cancel: &AtomicBool,
) {
    let tasks: Vec<Task> = addresses
        .iter()
        .flat_map(|&address| {
            ports
                .iter()
                .map(move |&(port, service)| (address, port, service))
        })
        .collect();
    let total = tasks.len();
    let (queue_tx, queue_rx) = unbounded();
    for task in tasks {
        let _ = queue_tx.send(task);
    }
    drop(queue_tx);
    let tally = Tally::default();
    let workers = MAX_CONNECTIONS.min(total).max(1);
    thread::scope(|scope| {
        for _ in 0..workers {
            let queue = queue_rx.clone();
            let tally = &tally;
            scope.spawn(move || work(&queue, reports, cancel, total, tally));
        }
    });
    let attempted = tally.done.load(Ordering::SeqCst);
    let blocked = tally.blocked.load(Ordering::SeqCst);
    if system_blocks(blocked, attempted) {
        tracing::warn!(blocked, attempted, "local network access looks blocked");
        let _ = reports.send(Report::Problem(blocked_message().to_owned()));
    }
}

/// True when so many probes were refused at once that the system, not the network, is the cause:
/// at least `BLOCKED_PERCENT` of the `attempted` probes. Nothing is judged without probes.
fn system_blocks(blocked: usize, attempted: usize) -> bool {
    attempted > 0 && blocked * 100 >= attempted * BLOCKED_PERCENT
}

/// The message for a search the system blocked; it names the setting on macOS.
fn blocked_message() -> &'static str {
    if cfg!(target_os = "macos") {
        "The system blocked access to the local network. Allow FerroLink under System Settings, \
         Privacy & Security, Local Network, then search again."
    } else {
        "The local network could not be reached."
    }
}

/// True for the errors a blocked local network gives, and an absent host gives after a delay.
fn is_blocked_error(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::HostUnreachable | ErrorKind::NetworkUnreachable | ErrorKind::PermissionDenied
    )
}

/// Turns the result of one connect and the time it took into what it showed.
fn classify(result: io::Result<()>, elapsed: Duration) -> Probe {
    match result {
        Ok(()) => Probe::Open,
        Err(err) if is_blocked_error(err.kind()) && elapsed < BLOCKED_WITHIN => Probe::Blocked,
        Err(_) => Probe::Closed,
    }
}

/// One worker: takes tasks until the queue is empty or the search is cancelled.
fn work(
    queue: &Receiver<Task>,
    reports: &Sender<Report>,
    cancel: &AtomicBool,
    total: usize,
    tally: &Tally,
) {
    for (address, port, service) in queue.iter() {
        if cancel.load(Ordering::SeqCst) {
            break;
        }
        match probe(address, port) {
            Probe::Open => {
                let _ = reports.send(Report::Open { address, service });
            }
            Probe::Blocked => {
                tally.blocked.fetch_add(1, Ordering::SeqCst);
            }
            Probe::Closed => {}
        }
        let finished = tally.done.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = reports.send(Report::Progress {
            done: finished,
            total,
        });
    }
}

/// Connects to the port within the timeout and reports what happened. Nothing is sent.
fn probe(address: Ipv4Addr, port: u16) -> Probe {
    let target = SocketAddr::new(IpAddr::V4(address), port);
    let started = Instant::now();
    let result = TcpStream::connect_timeout(&target, CONNECT_TIMEOUT).map(|_stream| ());
    classify(result, started.elapsed())
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use crossbeam_channel::unbounded;

    use super::*;

    fn open_reports(reports: &Receiver<Report>) -> Vec<(Ipv4Addr, Service)> {
        reports
            .try_iter()
            .filter_map(|report| match report {
                Report::Open { address, service } => Some((address, service)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn listener_on_loopback_is_reported_and_closed_port_is_not() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let open = listener.local_addr().expect("local address").port();
        let closed = {
            let probe = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
            probe.local_addr().expect("local address").port()
        };
        let ports = [(open, Service::Vnc), (closed, Service::Ssh)];
        let (tx, rx) = unbounded();
        let cancel = AtomicBool::new(false);
        scan(&[Ipv4Addr::LOCALHOST], &ports, &tx, &cancel);
        drop(tx);
        let found = open_reports(&rx);
        assert_eq!(found, vec![(Ipv4Addr::LOCALHOST, Service::Vnc)]);
        drop(listener);
    }

    #[test]
    fn every_task_reports_progress_up_to_the_total() {
        let (tx, rx) = unbounded();
        let cancel = AtomicBool::new(false);
        let ports = [(9u16, Service::Rdp), (9u16, Service::Ssh)];
        scan(&[Ipv4Addr::LOCALHOST], &ports, &tx, &cancel);
        drop(tx);
        let progress: Vec<(usize, usize)> = rx
            .try_iter()
            .filter_map(|report| match report {
                Report::Progress { done, total } => Some((done, total)),
                _ => None,
            })
            .collect();
        assert_eq!(progress.len(), 2);
        assert!(progress.iter().all(|(_, total)| *total == 2));
        // The workers send in parallel, so the last report to arrive need not be the highest.
        assert_eq!(progress.iter().max(), Some(&(2, 2)));
    }

    #[test]
    fn cancel_stops_the_check_before_any_connect() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let open = listener.local_addr().expect("local address").port();
        let (tx, rx) = unbounded();
        let cancel = AtomicBool::new(true);
        let started = Instant::now();
        let addresses = vec![Ipv4Addr::LOCALHOST; 500];
        scan(&addresses, &[(open, Service::Vnc)], &tx, &cancel);
        drop(tx);
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(open_reports(&rx).is_empty());
        assert_eq!(rx.try_iter().count(), 0, "no progress after cancel");
        drop(listener);
    }

    #[test]
    fn fast_refusals_by_the_system_count_as_blocked() {
        let fast = Duration::from_millis(1);
        for kind in [
            ErrorKind::HostUnreachable,
            ErrorKind::NetworkUnreachable,
            ErrorKind::PermissionDenied,
        ] {
            let err = io::Error::from(kind);
            assert_eq!(classify(Err(err), fast), Probe::Blocked, "{kind:?}");
        }
    }

    #[test]
    fn slow_unreachable_hosts_and_other_errors_are_not_blocked() {
        let slow = Duration::from_millis(500);
        let late = io::Error::from(ErrorKind::HostUnreachable);
        assert_eq!(classify(Err(late), slow), Probe::Closed);
        let refused = io::Error::from(ErrorKind::ConnectionRefused);
        assert_eq!(
            classify(Err(refused), Duration::from_millis(1)),
            Probe::Closed
        );
        let timed_out = io::Error::from(ErrorKind::TimedOut);
        assert_eq!(classify(Err(timed_out), slow), Probe::Closed);
        assert_eq!(classify(Ok(()), slow), Probe::Open);
    }

    #[test]
    fn system_block_needs_nearly_every_probe_to_fail_at_once() {
        assert!(!system_blocks(0, 0), "nothing probed is no verdict");
        assert!(system_blocks(3, 3));
        assert!(system_blocks(95, 100));
        assert!(!system_blocks(94, 100));
        assert!(system_blocks(19, 20));
        assert!(!system_blocks(18, 20));
        assert!(
            !system_blocks(0, 100),
            "a healthy network has no blocked probes"
        );
    }

    #[test]
    fn a_blocked_message_names_the_setting_on_macos_only() {
        let text = blocked_message();
        if cfg!(target_os = "macos") {
            assert!(text.contains("Privacy & Security, Local Network"), "{text}");
        } else {
            assert_eq!(text, "The local network could not be reached.");
        }
    }

    #[test]
    fn check_uses_only_the_three_known_ports() {
        let ports: Vec<u16> = PORTS.iter().map(|(port, _)| *port).collect();
        assert_eq!(ports, vec![3389, 5900, 22]);
        assert_eq!(Service::Rdp.port(), 3389);
        assert_eq!(Service::Vnc.port(), 5900);
        assert_eq!(Service::Ssh.port(), 22);
    }
}
