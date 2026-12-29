//! The Search Network dialog: finds computers on the local network and turns one into a new
//! connection.
//!
//! Nothing is searched until the user presses Search. Stop, Close and Escape end a running
//! search; the search thread is cancelled when its `Search` value is dropped.

use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::time::Duration;

use egui::{Context, Id, Key, Modifiers, ProgressBar, ScrollArea, Ui};
use ferrolink_core::model::{Protocol, ResolvedSettings};
use ferrolink_discover::{start_search, Event, Host, Search, Service};

use crate::dialogs::connection_form::ConnectionForm;
use crate::widgets::{
    badge, dialog, dialog_buttons, dialog_title, muted_label, primary_button, BadgeKind,
    ConfirmStyle, DialogChoice,
};

const NOTE: &str = "Searches only your local network for Remote Desktop, Screen Sharing and SSH. It tries the ports on every address, which a company network may not allow.";
const EMPTY: &str = "Nothing was found. The computer must be awake, with Remote Desktop, Screen Sharing or Remote Login switched on.";
const SSH_ONLY: &str = "This computer offers only SSH. It is added as a Remote Desktop connection; open SSH from the console icon of its row.";
const WIDTH: f32 = 460.0;
const LIST_HEIGHT: f32 = 240.0;
/// How often the dialog looks at the search while it runs.
const REPAINT: Duration = Duration::from_millis(100);

/// What the dialog asks the launcher to do after this frame.
pub enum Choice {
    /// Keep the dialog open.
    Open,
    /// Close the dialog and cancel any search.
    Close,
    /// Close the dialog and open the New Connection form for this computer.
    Add(Host),
}

/// The connection a found computer becomes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prefill {
    /// The Bonjour name, or the address when there is none.
    pub name: String,
    /// The IPv4 address.
    pub host: String,
    /// VNC when the computer offers VNC and not RDP, else RDP.
    pub protocol: Protocol,
    /// True when the computer offers SSH only, so it becomes an RDP connection with a note.
    pub ssh_only: bool,
}

/// The name, host and protocol for the New Connection form.
pub fn prefill(host: &Host) -> Prefill {
    let rdp = host.services.contains(&Service::Rdp);
    let vnc = host.services.contains(&Service::Vnc);
    let protocol = if vnc && !rdp {
        Protocol::Vnc
    } else {
        Protocol::Rdp
    };
    Prefill {
        name: host
            .name
            .clone()
            .unwrap_or_else(|| host.address.to_string()),
        host: host.address.to_string(),
        protocol,
        ssh_only: !rdp && !vnc,
    }
}

/// The New Connection form for a computer the search found.
pub fn prefilled_form(defaults: &ResolvedSettings, host: &Host) -> ConnectionForm {
    let filled = prefill(host);
    ConnectionForm::for_discovered(defaults, &filled.name, &filled.host, filled.protocol)
}

/// The state of the dialog: the running search and the computers it has found.
#[derive(Default)]
pub struct DiscoverDialog {
    search: Option<Search>,
    hosts: BTreeMap<Ipv4Addr, Host>,
    progress: Option<(usize, usize)>,
    problems: Vec<String>,
    finished: bool,
    selected: Option<Ipv4Addr>,
}

impl DiscoverDialog {
    /// A dialog that has not searched yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Draws the dialog and reads the search; returns what the launcher should do.
    pub fn show(&mut self, ctx: &Context) -> Choice {
        self.poll();
        if self.search.is_some() {
            ctx.request_repaint_after(REPAINT);
        }
        let modal = dialog(ctx, Id::unique("discover-dialog")).show(ctx, |ui| self.body(ui));
        match modal.inner {
            Choice::Open if modal.should_close() => Choice::Close,
            choice => choice,
        }
    }

    /// Takes the events the search sent since the last frame.
    fn poll(&mut self) {
        let Some(search) = &self.search else {
            return;
        };
        let events: Vec<Event> = search.events.try_iter().collect();
        for event in events {
            self.apply(event);
        }
    }

    fn apply(&mut self, event: Event) {
        match event {
            Event::Found(host) => {
                self.hosts.insert(host.address, host);
            }
            Event::Progress { done, total } => self.progress = Some((done, total)),
            Event::Finished => {
                self.finished = true;
                self.progress = None;
                self.search = None;
            }
            Event::Problem(message) => self.problems.push(message),
        }
    }

    fn start(&mut self) {
        self.search = Some(start_search());
        self.hosts.clear();
        self.progress = None;
        self.problems.clear();
        self.finished = false;
        self.selected = None;
    }

    /// Ends the running search; its results stay on the list.
    fn stop(&mut self) {
        self.search = None;
        self.progress = None;
    }

    fn chosen(&self) -> Option<Host> {
        self.selected
            .and_then(|address| self.hosts.get(&address))
            .cloned()
    }

    fn body(&mut self, ui: &mut Ui) -> Choice {
        ui.set_width(WIDTH);
        dialog_title(ui, "Search Network");
        muted_label(ui, NOTE);
        ui.add_space(8.0);
        self.controls(ui);
        ui.add_space(8.0);
        self.messages(ui);
        self.list(ui);
        ui.add_space(12.0);
        let enter = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
        let chosen = self.chosen();
        match dialog_buttons(ui, "Close", "Add Connection\u{2026}", ConfirmStyle::Primary) {
            Some(DialogChoice::Cancel) => return Choice::Close,
            Some(DialogChoice::Confirm) => {
                if let Some(host) = chosen {
                    return Choice::Add(host);
                }
            }
            None => {}
        }
        match (enter, chosen) {
            (true, Some(host)) => Choice::Add(host),
            _ => Choice::Open,
        }
    }

    fn controls(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if self.search.is_some() {
                if ui.button("Stop").clicked() {
                    self.stop();
                }
                if let Some((done, total)) = self.progress {
                    let fraction = if total == 0 {
                        0.0
                    } else {
                        done as f32 / total as f32
                    };
                    ui.add(ProgressBar::new(fraction).desired_width(200.0));
                    ui.label(format!("Checked {done} of {total}"));
                } else {
                    ui.spinner();
                    ui.label("Searching\u{2026}");
                }
            } else if primary_button(ui, "Search").clicked() {
                self.start();
            }
        });
    }

    fn list(&mut self, ui: &mut Ui) {
        let mut clicked = None;
        let addresses: Vec<Ipv4Addr> = self.hosts.keys().copied().collect();
        let step = ui.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                1
            } else if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                -1
            } else {
                0
            }
        });
        if let Some(address) = moved(&addresses, self.selected, step) {
            self.selected = Some(address);
        }
        ScrollArea::vertical()
            .max_height(LIST_HEIGHT)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for host in self.hosts.values() {
                    ui.horizontal(|ui| {
                        let label = host
                            .name
                            .clone()
                            .unwrap_or_else(|| host.address.to_string());
                        let selected = self.selected == Some(host.address);
                        if ui.selectable_label(selected, label).clicked() {
                            clicked = Some(host.address);
                        }
                        muted_label(ui, &host.address.to_string());
                        badges(ui, host);
                    });
                }
            });
        if let Some(address) = clicked {
            self.selected = Some(address);
        }
    }

    fn messages(&self, ui: &mut Ui) {
        for problem in &self.problems {
            ui.colored_label(ui.visuals().warn_fg_color, problem);
        }
        if self.finished && self.hosts.is_empty() {
            muted_label(ui, EMPTY);
        }
        if self.chosen().is_some_and(|host| prefill(&host).ssh_only) {
            muted_label(ui, SSH_ONLY);
        }
    }
}

/// The address one row up or down (`step` of -1 or 1) from `selected`; the first row when none is
/// selected. Returns None when nothing moves.
fn moved(addresses: &[Ipv4Addr], selected: Option<Ipv4Addr>, step: i32) -> Option<Ipv4Addr> {
    if step == 0 || addresses.is_empty() {
        return None;
    }
    let index = match selected.and_then(|address| addresses.iter().position(|a| *a == address)) {
        Some(index) => (index as i64 + i64::from(step)).clamp(0, addresses.len() as i64 - 1),
        None => 0,
    };
    Some(addresses[index as usize])
}

/// One badge per service the computer offers.
fn badges(ui: &mut Ui, host: &Host) {
    for service in &host.services {
        let text = match service {
            Service::Rdp => "RDP",
            Service::Vnc => "Mac Screen Sharing",
            Service::Ssh => "SSH",
        };
        badge(ui, text, BadgeKind::Neutral);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(services: &[Service], name: Option<&str>) -> Host {
        Host {
            address: Ipv4Addr::new(192, 168, 1, 30),
            name: name.map(str::to_owned),
            services: services.iter().copied().collect(),
            by_bonjour: name.is_some(),
        }
    }

    #[test]
    fn vnc_only_computer_becomes_a_vnc_connection() {
        let filled = prefill(&host(&[Service::Vnc], Some("Studio")));
        assert_eq!(filled.protocol, Protocol::Vnc);
        assert_eq!(filled.name, "Studio");
        assert_eq!(filled.host, "192.168.1.30");
        assert!(!filled.ssh_only);
    }

    #[test]
    fn rdp_wins_when_both_are_offered_and_on_its_own() {
        let both = prefill(&host(&[Service::Rdp, Service::Vnc], None));
        assert_eq!(both.protocol, Protocol::Rdp);
        let rdp = prefill(&host(&[Service::Rdp], None));
        assert_eq!(rdp.protocol, Protocol::Rdp);
    }

    #[test]
    fn ssh_only_computer_becomes_rdp_with_the_note() {
        let filled = prefill(&host(&[Service::Ssh], None));
        assert_eq!(filled.protocol, Protocol::Rdp);
        assert!(filled.ssh_only);
        assert_eq!(filled.name, "192.168.1.30", "no Bonjour name: the address");
    }

    #[test]
    fn arrow_keys_move_the_selection_within_the_list() {
        let list = [Ipv4Addr::new(192, 168, 1, 2), Ipv4Addr::new(192, 168, 1, 3)];
        assert_eq!(moved(&list, None, 1), Some(list[0]));
        assert_eq!(moved(&list, Some(list[0]), 1), Some(list[1]));
        assert_eq!(
            moved(&list, Some(list[1]), 1),
            Some(list[1]),
            "stops at the end"
        );
        assert_eq!(
            moved(&list, Some(list[0]), -1),
            Some(list[0]),
            "stops at the top"
        );
        assert_eq!(moved(&list, None, 0), None);
        assert_eq!(moved(&[], None, 1), None);
    }

    #[test]
    fn new_dialog_has_no_search_running_until_search_is_pressed() {
        let dialog = DiscoverDialog::new();
        assert!(dialog.search.is_none());
        assert!(dialog.hosts.is_empty());
        assert!(!dialog.finished);
    }

    #[test]
    fn finished_event_ends_the_search_and_problems_are_kept() {
        let mut dialog = DiscoverDialog::new();
        dialog.apply(Event::Problem("no bonjour".to_owned()));
        dialog.apply(Event::Found(host(&[Service::Ssh], None)));
        dialog.apply(Event::Finished);
        assert!(dialog.finished);
        assert_eq!(dialog.problems, vec!["no bonjour".to_owned()]);
        assert_eq!(dialog.hosts.len(), 1);
    }
}
