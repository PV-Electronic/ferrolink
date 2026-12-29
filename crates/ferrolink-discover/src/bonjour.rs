//! Bonjour browsing for Remote Desktop, Screen Sharing and SSH announcements.

use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use mdns_sd::{instance_name_unescaped, ResolvedService, ServiceDaemon, ServiceEvent};

use crate::merge::Report;
use crate::{subnet, Service};

/// How long Bonjour browses.
const BROWSE_TIME: Duration = Duration::from_secs(5);
/// How often the browser looks at its receivers.
const TICK: Duration = Duration::from_millis(50);
/// The service types browsed, with the service each one marks.
const TYPES: [(&str, Service); 3] = [
    ("_rfb._tcp.local.", Service::Vnc),
    ("_ssh._tcp.local.", Service::Ssh),
    ("_rdp._tcp.local.", Service::Rdp),
];

/// Starts the browse in its own thread; it reports to `reports` and ends after `BROWSE_TIME`.
pub(crate) fn spawn(reports: Sender<Report>, cancel: Arc<AtomicBool>) {
    let spawned = thread::Builder::new()
        .name("discover-bonjour".to_owned())
        .spawn(move || browse(&reports, &cancel));
    if let Err(err) = spawned {
        tracing::error!(error = %err, "could not start the Bonjour thread");
    }
}

fn browse(reports: &Sender<Report>, cancel: &AtomicBool) {
    let daemon = match ServiceDaemon::new() {
        Ok(daemon) => daemon,
        Err(err) => {
            tracing::warn!(error = %err, "Bonjour is not available");
            let _ = reports.send(Report::Problem(format!("Bonjour is not available: {err}")));
            return;
        }
    };
    let receivers: Vec<_> = TYPES
        .iter()
        .filter_map(|(ty, _)| match daemon.browse(ty) {
            Ok(receiver) => Some(receiver),
            Err(err) => {
                tracing::warn!(service = ty, error = %err, "Bonjour browse failed");
                None
            }
        })
        .collect();
    let deadline = Instant::now() + BROWSE_TIME;
    while Instant::now() < deadline && !cancel.load(Ordering::SeqCst) {
        for receiver in &receivers {
            while let Ok(event) = receiver.try_recv() {
                if let ServiceEvent::ServiceResolved(resolved) = event {
                    for report in reports_of(&resolved) {
                        let _ = reports.send(report);
                    }
                }
            }
        }
        thread::sleep(TICK);
    }
    if let Err(err) = daemon.shutdown() {
        tracing::debug!(error = %err, "Bonjour shutdown failed");
    }
}

/// The reports of one resolved service: one per private IPv4 address.
fn reports_of(resolved: &ResolvedService) -> Vec<Report> {
    let addresses: Vec<Ipv4Addr> = resolved.get_addresses_v4().into_iter().collect();
    report_list(
        &resolved.ty_domain,
        &resolved.fullname,
        &resolved.host,
        &addresses,
    )
}

/// Pure part of `reports_of`: skips unknown service types and public addresses.
fn report_list(ty_domain: &str, fullname: &str, host: &str, addresses: &[Ipv4Addr]) -> Vec<Report> {
    let Some(service) = service_for_type(ty_domain) else {
        return Vec::new();
    };
    let name = name_for(fullname, host);
    addresses
        .iter()
        .filter(|address| subnet::is_private(**address))
        .map(|&address| Report::Named {
            address,
            name: name.clone(),
            service,
        })
        .collect()
}

/// The service a Bonjour service type marks, if it is one of the three browsed.
fn service_for_type(ty_domain: &str) -> Option<Service> {
    let wanted = ty_domain.trim_end_matches('.').to_ascii_lowercase();
    TYPES
        .iter()
        .find(|(ty, _)| ty.trim_end_matches('.') == wanted)
        .map(|(_, service)| *service)
}

/// The instance name, or the host name without its trailing dot when the instance is unnamed.
fn name_for(fullname: &str, host: &str) -> String {
    let instance = instance_name_unescaped(fullname);
    if instance.trim().is_empty() {
        host.trim_end_matches('.').to_owned()
    } else {
        instance
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_types_map_to_their_marks() {
        assert_eq!(service_for_type("_rfb._tcp.local."), Some(Service::Vnc));
        assert_eq!(service_for_type("_ssh._tcp.local"), Some(Service::Ssh));
        assert_eq!(service_for_type("_RDP._tcp.local."), Some(Service::Rdp));
        assert_eq!(service_for_type("_http._tcp.local."), None);
    }

    #[test]
    fn name_is_the_instance_or_the_host_without_dot() {
        assert_eq!(
            name_for("Studio._rfb._tcp.local.", "studio.local."),
            "Studio"
        );
        assert_eq!(name_for("._ssh._tcp.local.", "box.local."), "box.local");
    }

    #[test]
    fn only_private_addresses_are_reported() {
        let addresses = [
            Ipv4Addr::new(192, 168, 1, 20),
            Ipv4Addr::new(8, 8, 8, 8),
            Ipv4Addr::new(169, 254, 3, 4),
        ];
        let reports = report_list(
            "_ssh._tcp.local.",
            "Box._ssh._tcp.local.",
            "box.local.",
            &addresses,
        );
        let shown: Vec<Ipv4Addr> = reports
            .iter()
            .filter_map(|report| match report {
                Report::Named { address, .. } => Some(*address),
                _ => None,
            })
            .collect();
        assert_eq!(shown, vec![addresses[0], addresses[2]]);
        assert!(report_list("_http._tcp.local.", "x", "y", &addresses).is_empty());
    }
}
