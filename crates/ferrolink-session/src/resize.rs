//! Display control resize: debounce, resend with backoff (hooks of Contract C8b).
//!
//! xrdp drops requests that arrive while the login is still running, so one send is not enough.
//! The request is repeated until the server reports the wanted desktop size. The interval doubles
//! from 2 s to 30 s; after eight sends (about two minutes) the request is dropped until the
//! window changes again. `ActiveStage::encode_resize` maps the scale to the device scale factor
//! (below 140 -> 100, 140..=179 -> 140, 180 and above -> 180).

use std::time::Duration;

use ironrdp_displaycontrol::pdu::MonitorLayoutEntry;
use tokio::time::Instant;

/// Width, height, desktop scale factor in percent.
type Layout = (u16, u16, u16);

/// Quiet time before a new size is sent (window drags produce many sizes).
const SETTLE: Duration = Duration::from_millis(300);
/// First resend interval; it doubles up to `MAX_RETRY`.
const RETRY: Duration = Duration::from_secs(2);
const MAX_RETRY: Duration = Duration::from_secs(30);
/// Eight sends span about two minutes, enough for a slow first logon.
const MAX_SENDS: u8 = 8;

/// Decides when a display control request goes out (debounce and retry).
#[derive(Default)]
pub(crate) struct Resizer {
    wanted: Option<Layout>,
    send_at: Option<Instant>,
    sends: u8,
    desktop: Option<(u16, u16)>,
}

impl Resizer {
    /// The UI asks for a size.
    pub(crate) fn request(&mut self, width: u16, height: u16, scale_percent: u16, now: Instant) {
        // Same normalisation as the engine applies, so that `applied` can compare.
        let (w, h) = MonitorLayoutEntry::adjust_display_size(u32::from(width), u32::from(height));
        let width = u16::try_from(w).unwrap_or(width);
        let height = u16::try_from(h).unwrap_or(height);
        self.wanted = Some((width, height, scale_percent));
        self.send_at = Some(now + SETTLE);
        self.sends = 0;
    }

    /// `Some((width, height, scale_percent))`: send this now. Call only while display control
    /// is ready.
    pub(crate) fn poll(&mut self, now: Instant) -> Option<(u16, u16, u16)> {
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

    /// The desktop has this size now (after connect and after each reactivation).
    pub(crate) fn applied(&mut self, width: u16, height: u16) {
        self.desktop = Some((width, height));
        if self.wanted.is_some_and(|w| (w.0, w.1) == (width, height)) {
            self.send_at = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn resize_debounce_coalesces() {
        let start = Instant::now();
        let mut resizer = Resizer::default();
        resizer.request(801, 600, 100, Instant::now());
        tokio::time::advance(Duration::from_millis(100)).await;
        resizer.request(1025, 576, 150, Instant::now());
        tokio::time::advance(Duration::from_millis(200)).await;
        // 300 ms after the first request, but only 200 ms after the last one.
        assert_eq!(resizer.poll(Instant::now()), None);
        tokio::time::advance(Duration::from_millis(100)).await;
        assert_eq!(resizer.poll(Instant::now()), Some((1024, 576, 150)));
        assert_eq!(resizer.poll(Instant::now()), None);
        tokio::time::advance(Duration::from_millis(2000)).await;
        assert_eq!(resizer.poll(Instant::now()), Some((1024, 576, 150)));
        resizer.applied(1024, 576);
        tokio::time::advance(Duration::from_secs(60)).await;
        assert_eq!(resizer.poll(Instant::now()), None);
        assert!(start.elapsed() > Duration::from_secs(2));
    }

    #[test]
    fn retries_with_backoff_then_gives_up() {
        let start = Instant::now();
        let mut resizer = Resizer::default();
        resizer.request(800, 600, 100, start);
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
