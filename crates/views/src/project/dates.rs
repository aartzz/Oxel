//! Pure date arithmetic, date-field guessing, and bar geometry for the roadmap view.

use github::projects::{Field, Item};
use ui::time;

use super::model::{self, Cell};

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

const LONG_MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Parses `"YYYY-MM-DD"` (or an ISO timestamp starting with it) into days since 1970-01-01.
pub fn parse_day(text: &str) -> Option<i64> {
    let part = text.get(0..10)?;
    let mut segs = part.split('-');
    let y: i64 = segs.next()?.parse().ok()?;
    let m: i64 = segs.next()?.parse().ok()?;
    let d: i64 = segs.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some(ymd_to_days(y, m as u32, d as u32))
}

/// Converts a Gregorian `(year, month, day)` (1-based month and day) into days since 1970-01-01.
pub fn ymd_to_days(year: i64, month: u32, day: u32) -> i64 {
    let m = month as i64;
    let d = day as i64;
    let y = if m <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let of_era = y - era * 400;
    let of_year = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

/// Converts days since 1970-01-01 back into `(year, month, day)` (1-based month and day).
pub fn days_to_ymd(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let day = doy - (153 * mp + 2) / 5 + 1;
    (year, month as u32, day as u32)
}

/// Day of week: 0 = Monday, ..., 5 = Saturday, 6 = Sunday.
pub fn weekday(days: i64) -> u32 {
    // 1970-01-01 was a Thursday (3).
    (days + 3).rem_euclid(7) as u32
}

pub fn is_weekend(days: i64) -> bool {
    weekday(days) >= 5
}

/// Today's UTC day number (days since 1970-01-01).
pub fn today_day() -> i64 {
    time::now().div_euclid(86_400)
}

/// `"Dec 2026"` or `"December 2026"`.
pub fn month_label(year: i64, month: u32, long: bool) -> String {
    let idx = (month.clamp(1, 12) - 1) as usize;
    let name = if long { LONG_MONTHS[idx] } else { MONTHS[idx] };
    format!("{name} {year}")
}

/// Short month name `"Jan"`..`"Dec"`.
pub fn short_month(month: u32) -> &'static str {
    MONTHS[(month.clamp(1, 12) - 1) as usize]
}

/// Returns the first day of every month whose start falls in `[from_day, to_day]` inclusive.
pub fn month_starts(from_day: i64, to_day: i64) -> Vec<(i64, i64, u32)> {
    if from_day > to_day {
        return Vec::new();
    }
    let (mut y, mut m, d) = days_to_ymd(from_day);
    if d > 1 {
        m += 1;
        if m > 12 {
            m = 1;
            y += 1;
        }
    }
    let mut out = Vec::new();
    loop {
        let day = ymd_to_days(y, m, 1);
        if day > to_day {
            break;
        }
        out.push((day, y, m));
        m += 1;
        if m > 12 {
            m = 1;
            y += 1;
        }
    }
    out
}

/// Guesses `(start_field_id, target_field_id)` from a project's fields.
/// Picks the first DATE field containing "start", and the first DATE field containing
/// "target", "end", "due", "ship" or "finish". If neither is found, falls back to the
/// first ITERATION field for both.
pub fn guess_date_fields(fields: &[Field]) -> (Option<String>, Option<String>) {
    let is_date = |f: &&Field| f.data_type == "DATE";
    let start =
        fields.iter().filter(is_date).find(|f| f.name.to_ascii_lowercase().contains("start")).map(|f| f.id.clone());
    let target = fields
        .iter()
        .filter(is_date)
        .find(|f| {
            let low = f.name.to_ascii_lowercase();
            ["target", "end", "due", "ship", "finish"].iter().any(|k| low.contains(k))
        })
        .map(|f| f.id.clone());
    if start.is_none()
        && target.is_none()
        && let Some(iter) = fields.iter().find(|f| f.data_type == "ITERATION")
    {
        return (Some(iter.id.clone()), Some(iter.id.clone()));
    }
    (start, target)
}

/// Computes an item's inclusive `(start_day, end_day)` from the chosen start and target fields.
/// An iteration as start gives its first day; as target gives `start + duration - 1`.
/// A single date yields a 1-day bar; if start > end they are swapped.
pub fn item_dates(item: &Item, start_field: Option<&Field>, target_field: Option<&Field>) -> Option<(i64, i64)> {
    let start = start_field.and_then(|f| match model::cell(item, f) {
        Cell::Date(d) => parse_day(&d),
        Cell::Iteration(it) => parse_day(&it.start_date),
        _ => None,
    });
    let end = target_field.and_then(|f| match model::cell(item, f) {
        Cell::Date(d) => parse_day(&d),
        Cell::Iteration(it) => {
            let s = parse_day(&it.start_date)?;
            let span = i64::from(it.duration.max(1)) - 1;
            Some(s + span)
        }
        _ => None,
    });
    match (start, end) {
        (Some(s), Some(e)) => Some(if s <= e { (s, e) } else { (e, s) }),
        (Some(s), None) => Some((s, s)),
        (None, Some(e)) => Some((e, e)),
        (None, None) => None,
    }
}

/// Horizontal placement of a bar relative to the visible timeline viewport `[0, viewport_width]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BarPlacement {
    OffLeft,
    OffRight,
    Visible {
        /// Left coordinate within the timeline viewport (clamped to `>= 0`).
        left: f32,
        /// Visible width within the timeline viewport (always `> 0`).
        width: f32,
        /// True when the bar's true start is to the left of the viewport (so text stays pinned at left).
        clipped_left: bool,
        /// True when the bar's true end extends past the right of the viewport.
        clipped_right: bool,
    },
}

/// Computes a bar's clipped geometry for inclusive `[start_day, end_day]` in a viewport starting
/// at `view_start_day` (in fractional days since 1970) with `px_per_day` scale and `viewport_width`.
pub fn bar_geometry(
    start_day: i64,
    end_day: i64,
    view_start_day: f64,
    px_per_day: f32,
    viewport_width: f32,
) -> BarPlacement {
    if viewport_width <= 0.0 || px_per_day <= 0.0 {
        return BarPlacement::OffRight;
    }
    let raw_left = ((start_day as f64 - view_start_day) * px_per_day as f64) as f32;
    let raw_right = (((end_day + 1) as f64 - view_start_day) * px_per_day as f64) as f32;
    if raw_right <= 0.0 {
        return BarPlacement::OffLeft;
    }
    if raw_left >= viewport_width {
        return BarPlacement::OffRight;
    }
    let clipped_left = raw_left < 0.0;
    let clipped_right = raw_right > viewport_width;
    let left = raw_left.max(0.0);
    let right = raw_right.min(viewport_width);
    let width = (right - left).max(4.0).min(viewport_width - left);
    BarPlacement::Visible { left, width, clipped_left, clipped_right }
}

#[cfg(test)]
mod tests {
    use github::{
        graph::Nodes,
        projects::{FieldRef, FieldValue},
    };

    use super::*;

    fn field(id: &str, name: &str, data_type: &str) -> Field {
        Field { id: id.into(), name: name.into(), data_type: data_type.into(), ..Default::default() }
    }

    #[test]
    fn round_trips_leap_years_and_year_ends() {
        for (y, m, d) in [
            (1970, 1, 1),
            (2000, 2, 29),
            (2024, 2, 29),
            (2024, 3, 1),
            (2025, 12, 31),
            (2026, 1, 1),
            (2026, 12, 31),
            (2027, 1, 1),
            (2100, 2, 28),
            (2100, 3, 1),
        ] {
            let days = ymd_to_days(y, m, d);
            assert_eq!(days_to_ymd(days), (y, m, d));
            assert_eq!(parse_day(&format!("{y:04}-{m:02}-{d:02}")), Some(days));
        }
        assert_eq!(ymd_to_days(2024, 3, 1) - ymd_to_days(2024, 2, 28), 2, "leap year 2024");
        assert_eq!(ymd_to_days(2025, 3, 1) - ymd_to_days(2025, 2, 28), 1, "non-leap year 2025");
        assert_eq!(ymd_to_days(2026, 1, 1) - ymd_to_days(2025, 12, 31), 1);
        assert_eq!(weekday(ymd_to_days(1970, 1, 1)), 3); // Thursday
        assert!(is_weekend(ymd_to_days(2026, 12, 26))); // Saturday
        assert!(is_weekend(ymd_to_days(2026, 12, 27))); // Sunday
        assert!(!is_weekend(ymd_to_days(2026, 12, 28))); // Monday
    }

    #[test]
    fn finds_month_starts_across_year_boundary() {
        let from = ymd_to_days(2026, 11, 15);
        let to = ymd_to_days(2027, 2, 1);
        let starts = month_starts(from, to);
        let ym: Vec<_> = starts.into_iter().map(|(_, y, m)| (y, m)).collect();
        assert_eq!(ym, [(2026, 12), (2027, 1), (2027, 2)]);
    }

    #[test]
    fn guesses_date_fields_and_falls_back_to_iteration() {
        let fields = vec![
            field("F_T", "Title", "TITLE"),
            field("F_S", "Start date", "DATE"),
            field("F_E", "Target date", "DATE"),
            field("F_I", "Sprint", "ITERATION"),
        ];
        assert_eq!(guess_date_fields(&fields), (Some("F_S".into()), Some("F_E".into())));

        let only_due = vec![field("F_D", "Ship date", "DATE"), field("F_I", "Sprint", "ITERATION")];
        assert_eq!(guess_date_fields(&only_due), (None, Some("F_D".into())));

        let only_iter = vec![field("F_T", "Title", "TITLE"), field("F_I", "Sprint", "ITERATION")];
        assert_eq!(guess_date_fields(&only_iter), (Some("F_I".into()), Some("F_I".into())));
    }

    #[test]
    fn item_dates_handles_swapped_single_and_iteration() {
        let f_start = field("F_S", "Start", "DATE");
        let f_end = field("F_E", "Target", "DATE");
        let f_iter = field("F_I", "Sprint", "ITERATION");

        let make = |fvs: Vec<FieldValue>| Item {
            id: "1".into(),
            field_values: Nodes { nodes: fvs.into_iter().map(Some).collect() },
            ..Default::default()
        };
        let fv_date = |fid: &str, d: &str| FieldValue {
            kind: "ProjectV2ItemFieldDateValue".into(),
            field: Some(FieldRef { id: fid.into() }),
            date: Some(d.into()),
            ..Default::default()
        };
        let fv_iter = |fid: &str, start: &str, dur: u32| FieldValue {
            kind: "ProjectV2ItemFieldIterationValue".into(),
            field: Some(FieldRef { id: fid.into() }),
            iteration_id: Some("IT1".into()),
            title: Some("Sprint 1".into()),
            start_date: Some(start.into()),
            duration: Some(dur),
            ..Default::default()
        };

        // Swapped start/end are normalized.
        let swapped = make(vec![fv_date("F_S", "2026-12-30"), fv_date("F_E", "2026-12-20")]);
        assert_eq!(
            item_dates(&swapped, Some(&f_start), Some(&f_end)),
            Some((ymd_to_days(2026, 12, 20), ymd_to_days(2026, 12, 30)))
        );

        // Single date produces a 1-day bar.
        let single = make(vec![fv_date("F_S", "2026-12-25")]);
        let d25 = ymd_to_days(2026, 12, 25);
        assert_eq!(item_dates(&single, Some(&f_start), Some(&f_end)), Some((d25, d25)));

        // Iteration gives start..=start+duration-1.
        let iter_item = make(vec![fv_iter("F_I", "2026-12-21", 14)]);
        assert_eq!(
            item_dates(&iter_item, Some(&f_iter), Some(&f_iter)),
            Some((ymd_to_days(2026, 12, 21), ymd_to_days(2027, 1, 3)))
        );
    }

    #[test]
    fn bar_geometry_clips_and_detects_offscreen() {
        let base = 20_000i64;
        assert_eq!(bar_geometry(base - 10, base - 5, base as f64, 48.0, 480.0), BarPlacement::OffLeft);
        assert_eq!(bar_geometry(base + 12, base + 15, base as f64, 48.0, 480.0), BarPlacement::OffRight);
        // Starts 2 days left of viewport, ends 3 days inside -> spans days [base, base+3] = 4 days visible.
        assert_eq!(
            bar_geometry(base - 2, base + 3, base as f64, 48.0, 480.0),
            BarPlacement::Visible { left: 0.0, width: 4.0 * 48.0, clipped_left: true, clipped_right: false }
        );
        // Completely inside viewport: 2 days long at day +1.
        assert_eq!(
            bar_geometry(base + 1, base + 2, base as f64, 48.0, 480.0),
            BarPlacement::Visible { left: 48.0, width: 96.0, clipped_left: false, clipped_right: false }
        );
    }
}
