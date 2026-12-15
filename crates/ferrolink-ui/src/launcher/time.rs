//! Relative times for the recent list, such as "5 min ago".

use chrono::{DateTime, Utc};

const MINUTE: i64 = 60;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// Text for `at` seen from `now`: "just now", "5 min ago", "2 h ago", "3 days ago", and a date
/// for anything older than a week. Times in the future read as "just now".
pub fn relative_time(now: DateTime<Utc>, at: DateTime<Utc>) -> String {
    let secs = (now - at).num_seconds();
    if secs < MINUTE {
        "just now".to_owned()
    } else if secs < HOUR {
        format!("{} min ago", secs / MINUTE)
    } else if secs < DAY {
        format!("{} h ago", secs / HOUR)
    } else if secs < 7 * DAY {
        match secs / DAY {
            1 => "1 day ago".to_owned(),
            days => format!("{days} days ago"),
        }
    } else {
        at.format("%Y-%m-%d").to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone};

    #[test]
    fn relative_time_formatting() {
        let now = Utc.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap();
        let ago = |d: Duration| relative_time(now, now - d);
        assert_eq!(ago(Duration::seconds(30)), "just now");
        assert_eq!(ago(Duration::minutes(5)), "5 min ago");
        assert_eq!(ago(Duration::minutes(90)), "1 h ago");
        assert_eq!(ago(Duration::hours(3)), "3 h ago");
        assert_eq!(ago(Duration::days(1)), "1 day ago");
        assert_eq!(ago(Duration::days(3)), "3 days ago");
        assert_eq!(ago(Duration::days(10)), "2026-12-05");
        assert_eq!(relative_time(now, now + Duration::hours(1)), "just now");
    }
}
