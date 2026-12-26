//! What Oxel writes down about itself. Nothing here is ever sent, and nothing private gets in: no names, addresses,
//! titles, paths or tokens.

pub mod crash;
pub mod log;
mod system;

pub use system::system;

static COMMIT: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();

pub fn set_commit(commit: &'static str) {
    let _ = COMMIT.set(commit);
}

pub fn commit() -> &'static str {
    COMMIT.get().copied().unwrap_or("unknown")
}

/// Seconds since 1970 as "2026-12-26 04:30:50".
pub(crate) fn date(seconds: u128) -> String {
    let (days, rest) = ((seconds / 86400) as i64, seconds % 86400);
    // Howard Hinnant's `civil_from_days`, for years after 1970.
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (day, month) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year}-{month:02}-{day:02} {:02}:{:02}:{:02}", rest / 3600, rest / 60 % 60, rest % 60)
}

#[cfg(test)]
mod tests {
    use super::date;
    #[test]
    fn dates() {
        assert_eq!(date(0), "1970-01-01 00:00:00");
        assert_eq!(date(1_798_245_050), "2026-12-26 00:30:50");
        assert_eq!(date(1_709_164_800), "2024-02-29 00:00:00");
    }
}
