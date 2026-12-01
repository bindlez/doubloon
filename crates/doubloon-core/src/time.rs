//! Small UTC helpers.
//!
//! Deliberately dependency-free: the app needs "seconds since the epoch" and
//! "2026-12-05T18:20:00Z", nothing else. Pulling a calendar crate for two
//! functions would be the sort of dependency that ends up in the hot path of a
//! binary that is supposed to cost no frames.

/// Seconds since the Unix epoch, UTC.
pub fn now_unix() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(_) => 0,
    }
}

/// Milliseconds from a monotonic clock, for the live pipeline's timers.
pub fn now_ms() -> u64 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    let origin = ORIGIN.get_or_init(Instant::now);
    origin.elapsed().as_millis() as u64
}

/// Howard Hinnant's `days_from_civil`, shifted to the Unix epoch.
pub fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y } as i64;
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Inverse of [`days_from_civil`].
pub fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        (if m <= 2 { y + 1 } else { y }) as i32,
        m as u32,
        d as u32,
    )
}

/// Parse `YYYY-MM-DDTHH:MM:SSZ` (or a bare `YYYY-MM-DD`). Returns `None` on
/// anything else rather than guessing.
pub fn parse_utc(s: &str) -> Option<i64> {
    let s = s.trim();
    let bytes = s.as_bytes();
    if bytes.len() < 10 {
        return None;
    }
    let num = |from: usize, to: usize| -> Option<i64> {
        let part = s.get(from..to)?;
        if !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        part.parse().ok()
    };
    let y = num(0, 4)? as i32;
    let m = num(5, 7)? as u32;
    let d = num(8, 10)? as u32;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let (mut hh, mut mm, mut ss) = (0i64, 0i64, 0i64);
    if bytes.len() >= 19 {
        hh = num(11, 13)?;
        mm = num(14, 16)?;
        ss = num(17, 19)?;
    }
    if !(0..=23).contains(&hh) || !(0..=59).contains(&mm) || !(0..=60).contains(&ss) {
        return None;
    }
    Some(days_from_civil(y, m, d) * 86_400 + hh * 3_600 + mm * 60 + ss)
}

/// Render seconds as `YYYY-MM-DDTHH:MM:SSZ`.
pub fn format_utc(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        y,
        m,
        d,
        rem / 3_600,
        (rem % 3_600) / 60,
        rem % 60
    )
}

/// `YYYY-MM-DD HH:MM` in UTC, which is what the dashboard shows.
pub fn format_short(secs: i64) -> String {
    let s = format_utc(secs);
    format!("{} {}", &s[0..10], &s[11..16])
}

/// "3h 12m", "48m", "—".
pub fn format_duration(secs: i64) -> String {
    if secs <= 0 {
        return "—".to_string();
    }
    let h = secs / 3_600;
    let m = (secs % 3_600) / 60;
    if h > 0 {
        format!("{h}h {m:02}m")
    } else {
        format!("{m}m")
    }
}

/// Thousands separators, because "95307 chests" reads as a typo.
pub fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoch_round_trips() {
        assert_eq!(parse_utc("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(format_utc(0), "1970-01-01T00:00:00Z");
    }

    #[test]
    fn season_end_round_trips() {
        let t = parse_utc("2026-12-05T18:20:00Z").expect("parses");
        assert_eq!(format_utc(t), "2026-12-05T18:20:00Z");
        // 2026-12-05 is a Saturday.
        let (_, _, _) = civil_from_days(t.div_euclid(86_400));
        assert!(t > 1_700_000_000 && t < 1_800_000_000);
    }

    #[test]
    fn rejects_nonsense() {
        assert_eq!(parse_utc("not a date"), None);
        assert_eq!(parse_utc("2026-13-01"), None);
        assert_eq!(parse_utc("2026-12-05T99:00:00Z"), None);
        assert_eq!(parse_utc(""), None);
    }

    #[test]
    fn thousands_separates() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1_000), "1,000");
        assert_eq!(thousands(95_307), "95,307");
        assert_eq!(thousands(1_562_500), "1,562,500");
    }

    #[test]
    fn durations() {
        assert_eq!(format_duration(0), "—");
        assert_eq!(format_duration(59), "0m");
        assert_eq!(format_duration(3_600 + 12 * 60), "1h 12m");
    }
}
