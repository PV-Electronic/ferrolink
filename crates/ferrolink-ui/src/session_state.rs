//! The state a session process reports to the launcher that started it, one word per line on
//! its standard output. Only when `REPORT_VAR` is set.

use std::io::Write as _;

/// Environment variable that asks a session process to report its state.
pub(crate) const REPORT_VAR: &str = "FERROLINK_REPORT_STATE";

/// Where a session stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum SessionState {
    /// Connecting, or asking for credentials.
    #[default]
    Pending = 0,
    Connected = 1,
    /// It shows an error.
    Failed = 2,
}

impl SessionState {
    fn word(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Connected => "connected",
            Self::Failed => "failed",
        }
    }

    /// The state a reported line names; `None` for any other output.
    pub fn from_line(line: &str) -> Option<Self> {
        [Self::Pending, Self::Connected, Self::Failed]
            .into_iter()
            .find(|state| state.word() == line)
    }

    pub fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Connected,
            2 => Self::Failed,
            _ => Self::Pending,
        }
    }

    /// Tells the launcher.
    pub fn report(self) {
        report_line(self.word());
    }
}

/// Writes one line to the launcher. A launcher that has gone away is not an error.
pub(crate) fn report_line(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}").and_then(|()| out.flush());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_round_trip() {
        for state in [
            SessionState::Pending,
            SessionState::Connected,
            SessionState::Failed,
        ] {
            assert_eq!(SessionState::from_line(state.word()), Some(state));
            assert_eq!(SessionState::from_u8(state as u8), state);
        }
        assert_eq!(SessionState::from_line("y"), None);
    }
}
