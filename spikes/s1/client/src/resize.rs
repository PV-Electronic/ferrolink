//! Questions 5 and 12: live resize and scale change through the display control channel.

use std::time::Duration;

use ironrdp_displaycontrol::pdu::MonitorLayoutEntry;
use ironrdp_session::{ActiveStage, SessionResult};
use tokio::time::Instant;

/// Encodes a single-monitor layout. `None`: the channel is missing or not ready yet, so the
/// caller keeps the request (not ready) or falls back to smart sizing (never available).
pub fn encode(
    stage: &mut ActiveStage,
    width: u16,
    height: u16,
    scale_percent: u16,
) -> Option<SessionResult<Vec<u8>>> {
    // Even width, 200..=8192.
    let (width, height) =
        MonitorLayoutEntry::adjust_display_size(u32::from(width), u32::from(height));
    // `encode_resize` derives DeviceScaleFactor from the desktop scale factor itself:
    // below 140 -> 100, 140..=179 -> 140, 180 and above -> 180.
    stage.encode_resize(width, height, Some(u32::from(scale_percent)), None)
}

/// Width, height, desktop scale factor in percent.
pub type Layout = (u16, u16, u16);

/// Quiet time before a new size is sent (window drags produce many sizes).
const SETTLE: Duration = Duration::from_millis(300);
/// First resend interval; it doubles up to `MAX_RETRY`.
const RETRY: Duration = Duration::from_secs(2);
const MAX_RETRY: Duration = Duration::from_secs(30);
/// xrdp drops requests while the login is in progress. Eight sends span two minutes
/// (2 + 4 + 8 + 16 + 30 + 30 + 30 s), enough for a slow first logon.
const MAX_SENDS: u8 = 8;

/// C8b `Resizer`: decides when a display control request goes out. Debounced, and repeated until
/// the server reports the new desktop size (or `MAX_SENDS` is reached).
#[derive(Default)]
pub struct Resizer {
    wanted: Option<Layout>,
    send_at: Option<Instant>,
    sends: u8,
    desktop: Option<(u16, u16)>,
}

impl Resizer {
    /// The UI asks for a size.
    pub fn request(&mut self, width: u16, height: u16, scale_percent: u16, now: Instant) {
        // Same normalisation as `encode`, so that `applied` can compare.
        let (w, h) = MonitorLayoutEntry::adjust_display_size(u32::from(width), u32::from(height));
        let width = u16::try_from(w).unwrap_or(width);
        let height = u16::try_from(h).unwrap_or(height);
        self.wanted = Some((width, height, scale_percent));
        self.send_at = Some(now + SETTLE);
        self.sends = 0;
    }

    /// Call often, but only while display control is ready. `Some` = send this now.
    pub fn poll(&mut self, now: Instant) -> Option<Layout> {
        if self.send_at.is_none_or(|at| now < at) {
            return None;
        }
        let wanted = self.wanted?;
        self.sends += 1;
        // Only the scale differs: the server may not reactivate, so send once.
        let limit = if self.desktop == Some((wanted.0, wanted.1)) {
            1
        } else {
            MAX_SENDS
        };
        let wait = (RETRY * (1 << (self.sends - 1))).min(MAX_RETRY);
        self.send_at = (self.sends < limit).then(|| now + wait);
        Some(wanted)
    }

    /// The desktop has this size now (call after connect and after each reactivation).
    pub fn applied(&mut self, width: u16, height: u16) {
        self.desktop = Some((width, height));
        if self.wanted.is_some_and(|w| (w.0, w.1) == (width, height)) {
            self.send_at = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debounces_then_retries_until_applied() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut resizer = Resizer::default();
        resizer.request(801, 600, 100, at(0));
        resizer.request(1025, 576, 150, at(100));
        assert_eq!(resizer.poll(at(300)), None);
        assert_eq!(resizer.poll(at(400)), Some((1024, 576, 150)));
        assert_eq!(resizer.poll(at(500)), None);
        assert_eq!(resizer.poll(at(2400)), Some((1024, 576, 150)));
        resizer.applied(1024, 576);
        assert_eq!(resizer.poll(at(10_000)), None);
    }

    #[test]
    fn retries_with_backoff_then_gives_up() {
        let start = Instant::now();
        let mut resizer = Resizer::default();
        resizer.request(800, 600, 100, start);
        // One poll per second for five minutes.
        let sent: Vec<u64> = (1..300)
            .filter(|s| resizer.poll(start + Duration::from_secs(*s)).is_some())
            .collect();
        assert_eq!(sent, [1, 3, 7, 15, 31, 61, 91, 121]);
    }

    #[test]
    fn unchanged_size_is_sent_once() {
        let start = Instant::now();
        let mut resizer = Resizer::default();
        resizer.applied(800, 600);
        resizer.request(800, 600, 150, start);
        let sent = (1..300)
            .filter(|s| resizer.poll(start + Duration::from_secs(*s)).is_some())
            .count();
        assert_eq!(sent, 1);
    }
}
