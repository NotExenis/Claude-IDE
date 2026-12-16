//! Turning stored rate-limit records into display text and warning levels.
use store::UsageRecord;

const WARN: f64 = 0.8;
const CRITICAL: f64 = 0.95;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Ok,
    Warn,
    Critical,
}

/// One window after accounting for resets that have already happened.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    pub fraction: f64,
    pub resets_in: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Effective {
    pub five_hour: Option<Window>,
    pub seven_day: Option<Window>,
    pub rejected: bool,
}

/// A window exactly as the account reported it. Nothing is estimated here: when a reset time has
/// passed the number is simply out of date, and the app refreshes it from the account.
fn window(fraction: Option<f64>, resets_at: Option<i64>, now: i64) -> Option<Window> {
    let f = fraction?;
    Some(Window {
        fraction: f,
        resets_in: resets_at.filter(|t| *t > now).map(|t| t - now),
    })
}

pub fn effective(rec: &UsageRecord, now: i64) -> Effective {
    let five_hour = window(rec.five_hour, rec.five_hour_resets_at, now);
    let seven_day = window(rec.seven_day, rec.seven_day_resets_at, now);
    // A stored "rejected" only counts while a nearly-full window is still active.
    let blocked = [five_hour, seven_day]
        .into_iter()
        .flatten()
        .any(|w| w.resets_in.is_some() && w.fraction >= 0.9);
    Effective {
        five_hour,
        seven_day,
        rejected: rec.status == "rejected" && blocked,
    }
}

impl Effective {
    /// Highest utilization across windows (0.0 when unknown).
    pub fn peak(&self) -> f64 {
        [self.five_hour, self.seven_day]
            .into_iter()
            .flatten()
            .map(|w| w.fraction)
            .fold(0.0, f64::max)
    }

    pub fn severity(&self) -> Severity {
        let p = self.peak();
        if self.rejected || p >= CRITICAL {
            Severity::Critical
        } else if p >= WARN {
            Severity::Warn
        } else {
            Severity::Ok
        }
    }

    pub fn label(&self) -> String {
        let pct = |w: Option<Window>| {
            w.map(|w| format!("{:.0}%", w.fraction * 100.0))
                .unwrap_or_else(|| "–".into())
        };
        format!("5h {} · 7d {}", pct(self.five_hour), pct(self.seven_day))
    }

    /// The most-used window, for messages like "92% of the 5-hour limit".
    pub fn worst(&self) -> Option<(&'static str, Window)> {
        match (self.five_hour, self.seven_day) {
            (Some(a), Some(b)) if b.fraction > a.fraction => Some(("7-day", b)),
            (Some(a), _) => Some(("5-hour", a)),
            (None, Some(b)) => Some(("7-day", b)),
            (None, None) => None,
        }
    }
}

pub fn fmt_duration(secs: i64) -> String {
    let secs = secs.max(0);
    let (d, h, m) = (secs / 86_400, secs % 86_400 / 3_600, secs % 3_600 / 60);
    if d > 0 {
        format!("{d}d {h}h")
    } else if h > 0 {
        format!("{h}h {m:02}m")
    } else {
        format!("{}m", m.max(1))
    }
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(five: f64, seven: f64, r5: i64, r7: i64, status: &str) -> UsageRecord {
        UsageRecord {
            account_id: 1,
            five_hour: Some(five),
            seven_day: Some(seven),
            five_hour_resets_at: Some(r5),
            seven_day_resets_at: Some(r7),
            status: status.into(),
        }
    }

    #[test]
    fn severity_thresholds() {
        let now = 1_000;
        assert_eq!(
            effective(&rec(0.1, 0.5, 2_000, 9_000, "allowed"), now).severity(),
            Severity::Ok
        );
        assert_eq!(
            effective(&rec(0.85, 0.5, 2_000, 9_000, "allowed"), now).severity(),
            Severity::Warn
        );
        assert_eq!(
            effective(&rec(0.96, 0.5, 2_000, 9_000, "allowed"), now).severity(),
            Severity::Critical
        );
        assert_eq!(
            effective(&rec(0.92, 0.5, 2_000, 9_000, "rejected"), now).severity(),
            Severity::Critical
        );
    }

    #[test]
    fn reported_numbers_are_shown_as_received_never_recomputed() {
        // A reset time in the past does not zero the value: it is stale until the account is asked again.
        let e = effective(&rec(0.99, 0.5, 900, 9_000, "rejected"), 1_000);
        assert_eq!(e.five_hour.unwrap().fraction, 0.99);
        assert_eq!(e.five_hour.unwrap().resets_in, None);
        assert_eq!(e.seven_day.unwrap().resets_in, Some(8_000));
        let e = effective(&rec(0.99, 0.5, 2_000, 9_000, "rejected"), 1_000);
        assert!(e.rejected);
    }

    #[test]
    fn durations() {
        assert_eq!(fmt_duration(30), "1m");
        assert_eq!(fmt_duration(3_725), "1h 02m");
        assert_eq!(fmt_duration(200_000), "2d 7h");
    }

    #[test]
    fn worst_window_picked() {
        let e = effective(&rec(0.2, 0.9, 2_000, 9_000, "allowed"), 1_000);
        assert_eq!(e.worst().unwrap().0, "7-day");
    }
}
