//! Text for durations, ages, counts and sizes.

use chrono::{DateTime, Utc};

/// "9:31", "38:12", "1:52:30".
pub fn duration(secs: u32) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// How long ago `published` was, as of `now` (both unix seconds).
pub fn age(published: i64, now: i64) -> String {
    let secs = (now - published).max(0);
    let plural = |n: i64, unit: &str| {
        if n == 1 {
            format!("1 {unit} ago")
        } else {
            format!("{n} {unit}s ago")
        }
    };
    match secs {
        s if s < 60 => "Just now".into(),
        s if s < 3600 => plural(s / 60, "minute"),
        s if s < 86_400 => plural(s / 3600, "hour"),
        s if s < 2 * 86_400 => "Yesterday".into(),
        s if s < 7 * 86_400 => plural(s / 86_400, "day"),
        s if s < 30 * 86_400 => plural(s / (7 * 86_400), "week"),
        s if s < 365 * 86_400 => plural(s / (30 * 86_400), "month"),
        s => plural(s / (365 * 86_400), "year"),
    }
}

/// "312", "21.4K", "412K", "1.2M": a decimal under 100 of the unit, like the designs.
pub fn count(n: u64) -> String {
    fn scaled(n: u64, unit: u64, suffix: &str) -> String {
        let tenths = n * 10 / unit;
        if tenths < 1000 && !tenths.is_multiple_of(10) {
            format!("{}.{}{suffix}", tenths / 10, tenths % 10)
        } else {
            format!("{}{suffix}", n / unit)
        }
    }
    match n {
        n if n < 1_000 => n.to_string(),
        n if n < 1_000_000 => scaled(n, 1_000, "K"),
        n if n < 1_000_000_000 => scaled(n, 1_000_000, "M"),
        n => scaled(n, 1_000_000_000, "B"),
    }
}

/// "8 Nov 2026".
pub fn date(unix: i64) -> String {
    DateTime::<Utc>::from_timestamp(unix, 0)
        .map(|d| d.format("%-d %b %Y").to_string())
        .unwrap_or_default()
}

/// "2017".
pub fn year(unix: i64) -> String {
    DateTime::<Utc>::from_timestamp(unix, 0)
        .map(|d| d.format("%Y").to_string())
        .unwrap_or_default()
}

/// "820 KB", "260 MB", "1.2 GB".
pub fn bytes(n: u64) -> String {
    const KB: f64 = 1000.0;
    let n = n as f64;
    if n < KB * KB {
        format!("{:.0} KB", n / KB)
    } else if n < KB * KB * KB {
        format!("{:.0} MB", n / (KB * KB))
    } else {
        format!("{:.1} GB", n / (KB * KB * KB))
    }
}

pub fn now() -> i64 {
    Utc::now().timestamp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        assert_eq!(duration(0), "0:00");
        assert_eq!(duration(571), "9:31");
        assert_eq!(duration(2292), "38:12");
        assert_eq!(duration(6750), "1:52:30");
    }

    #[test]
    fn ages() {
        let now = 1_800_000_000;
        assert_eq!(age(now - 5, now), "Just now");
        assert_eq!(age(now + 50, now), "Just now");
        assert_eq!(age(now - 60, now), "1 minute ago");
        assert_eq!(age(now - 5 * 3600, now), "5 hours ago");
        assert_eq!(age(now - 30 * 3600, now), "Yesterday");
        assert_eq!(age(now - 3 * 86_400, now), "3 days ago");
        assert_eq!(age(now - 8 * 86_400, now), "1 week ago");
        assert_eq!(age(now - 65 * 86_400, now), "2 months ago");
        assert_eq!(age(now - 800 * 86_400, now), "2 years ago");
    }

    #[test]
    fn counts() {
        assert_eq!(count(312), "312");
        assert_eq!(count(1_000), "1K");
        assert_eq!(count(21_400), "21.4K");
        assert_eq!(count(57_000), "57K");
        assert_eq!(count(412_345), "412K");
        assert_eq!(count(1_234_567), "1.2M");
        assert_eq!(count(3_000_000_000), "3B");
    }

    #[test]
    fn dates_and_sizes() {
        assert_eq!(date(1_794_096_000), "8 Nov 2026");
        assert_eq!(year(1_500_000_000), "2017");
        assert_eq!(bytes(820_000), "820 KB");
        assert_eq!(bytes(260_000_000), "260 MB");
        assert_eq!(bytes(1_234_000_000), "1.2 GB");
    }
}
