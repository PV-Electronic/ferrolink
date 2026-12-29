//! Joins the results of Bonjour and the port check by address.

use std::collections::BTreeMap;
use std::net::Ipv4Addr;

use crate::{Event, Host, Service};

/// One result from a search thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Report {
    /// The port of `service` answered on `address`.
    Open { address: Ipv4Addr, service: Service },
    /// Bonjour announced `service` on `address` under `name`.
    Named {
        address: Ipv4Addr,
        name: String,
        service: Service,
    },
    /// Port probes done out of all planned.
    Progress { done: usize, total: usize },
    /// A part of the search could not run.
    Problem(String),
}

/// The hosts found so far, keyed by address.
#[derive(Debug, Default)]
pub(crate) struct Merge {
    hosts: BTreeMap<Ipv4Addr, Host>,
}

impl Merge {
    /// Adds one report and returns the event for the UI.
    pub fn apply(&mut self, report: Report) -> Option<Event> {
        match report {
            Report::Open { address, service } => {
                let host = self.entry(address);
                host.services.insert(service);
                Some(Event::Found(host.clone()))
            }
            Report::Named {
                address,
                name,
                service,
            } => {
                let host = self.entry(address);
                host.services.insert(service);
                // The first Bonjour name wins; later ones are other services of the same computer.
                if !host.by_bonjour {
                    host.name = Some(name);
                }
                host.by_bonjour = true;
                Some(Event::Found(host.clone()))
            }
            Report::Progress { done, total } => Some(Event::Progress { done, total }),
            Report::Problem(message) => Some(Event::Problem(message)),
        }
    }

    /// How many computers were found.
    pub fn len(&self) -> usize {
        self.hosts.len()
    }

    fn entry(&mut self, address: Ipv4Addr) -> &mut Host {
        self.hosts.entry(address).or_insert_with(|| Host {
            address,
            name: None,
            services: Default::default(),
            by_bonjour: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAC: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 20);
    const PC: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 21);

    fn found(event: Option<Event>) -> Host {
        match event {
            Some(Event::Found(host)) => host,
            other => panic!("expected a found host, got {other:?}"),
        }
    }

    #[test]
    fn bonjour_and_port_results_of_one_address_merge() {
        let mut merge = Merge::default();
        let first = found(merge.apply(Report::Open {
            address: MAC,
            service: Service::Ssh,
        }));
        assert_eq!(first.name, None);
        assert!(!first.by_bonjour);
        found(merge.apply(Report::Named {
            address: MAC,
            name: "Studio".to_owned(),
            service: Service::Vnc,
        }));
        let merged = found(merge.apply(Report::Open {
            address: MAC,
            service: Service::Rdp,
        }));
        assert_eq!(merged.address, MAC);
        assert_eq!(merged.name.as_deref(), Some("Studio"));
        assert!(merged.by_bonjour);
        let all: Vec<Service> = merged.services.iter().copied().collect();
        assert_eq!(all, vec![Service::Rdp, Service::Vnc, Service::Ssh]);
        assert_eq!(merge.len(), 1);
    }

    #[test]
    fn different_addresses_stay_apart_and_first_bonjour_name_wins() {
        let mut merge = Merge::default();
        merge.apply(Report::Named {
            address: MAC,
            name: "Studio".to_owned(),
            service: Service::Vnc,
        });
        merge.apply(Report::Named {
            address: MAC,
            name: "Studio 2".to_owned(),
            service: Service::Ssh,
        });
        let other = found(merge.apply(Report::Open {
            address: PC,
            service: Service::Rdp,
        }));
        assert_eq!(other.name, None);
        assert_eq!(merge.len(), 2);
        let again = found(merge.apply(Report::Open {
            address: MAC,
            service: Service::Rdp,
        }));
        assert_eq!(again.name.as_deref(), Some("Studio"));
    }

    #[test]
    fn progress_and_problems_pass_through() {
        let mut merge = Merge::default();
        assert_eq!(
            merge.apply(Report::Progress { done: 3, total: 9 }),
            Some(Event::Progress { done: 3, total: 9 })
        );
        assert_eq!(
            merge.apply(Report::Problem("no bonjour".to_owned())),
            Some(Event::Problem("no bonjour".to_owned()))
        );
        assert_eq!(merge.len(), 0);
    }
}
