//! Looks up a host name in the background, to warn about names that do not exist.

use std::net::ToSocketAddrs;
use std::sync::mpsc::{channel, Receiver, TryRecvError};

use egui::Context;

/// One running or finished lookup.
pub(crate) struct HostCheck {
    /// The name that is looked up.
    pub host: String,
    result: Receiver<bool>,
    found: Option<bool>,
}

impl HostCheck {
    /// Starts the lookup and returns at once. `ctx` is repainted when the answer is there.
    pub fn start(host: &str, ctx: &Context) -> Self {
        let (sender, result) = channel();
        let (name, ctx) = (host.to_owned(), ctx.clone());
        // Without a thread the sender is dropped, which counts as "no answer".
        let _ = std::thread::Builder::new()
            .name("ferrolink-resolve".to_owned())
            .spawn(move || {
                let found = (name.as_str(), 3389)
                    .to_socket_addrs()
                    .is_ok_and(|mut addresses| addresses.next().is_some());
                let _ = sender.send(found);
                ctx.request_repaint();
            });
        Self {
            host: host.to_owned(),
            result,
            found: None,
        }
    }

    /// `None` while the lookup runs, then whether the name resolves.
    pub fn found(&mut self) -> Option<bool> {
        if self.found.is_none() {
            self.found = match self.result.try_recv() {
                Ok(found) => Some(found),
                Err(TryRecvError::Empty) => None,
                // No answer is no reason to warn.
                Err(TryRecvError::Disconnected) => Some(true),
            };
        }
        self.found
    }

    /// The warning for a name that does not resolve.
    pub fn warning(host: &str) -> String {
        format!("The host name {host} cannot be resolved. Check the spelling, DNS or VPN")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn addresses_resolve_and_invalid_names_do_not() {
        let ctx = Context::default();
        // `.invalid` never resolves (RFC 2606); an address needs no lookup.
        for (host, expected) in [("127.0.0.1", true), ("nohost.invalid", false)] {
            let mut check = HostCheck::start(host, &ctx);
            let mut found = None;
            for _ in 0..1000 {
                found = check.found();
                if found.is_some() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(found, Some(expected), "{host}");
        }
    }
}
