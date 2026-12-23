//! Iterations of a field: the next one, breaks between them, and whether they fit together.

use github::projects::Iteration;

use super::dates::{format_iso_day, parse_day};

const USUAL: u32 = 14;

fn end(iteration: &Iteration) -> Option<i64> {
    parse_day(&iteration.start_date).map(|start| start + i64::from(iteration.duration.max(1)))
}

/// One more, right after the last and just as long.
pub fn next(list: &[Iteration], today: i64) -> Iteration {
    let last = list.iter().filter_map(|i| Some((end(i)?, i.duration))).max();
    let (start, duration) = last.unwrap_or((today, USUAL));
    let title = (list.len() + 1..)
        .map(|n| format!("Iteration {n}"))
        .find(|title| list.iter().all(|i| i.title != *title))
        .unwrap_or_default();
    Iteration { id: String::new(), title, start_date: format_iso_day(start), duration }
}

/// Days without an iteration before the one at `index`.
pub fn break_before(list: &[Iteration], index: usize) -> i64 {
    let days = || Some(parse_day(&list.get(index)?.start_date)? - end(list.get(index.checked_sub(1)?)?)?);
    days().unwrap_or(0).max(0)
}

/// Moves the iteration at `index` and all after it by some days, which leaves a break before it.
pub fn shift_from(list: &mut [Iteration], index: usize, days: i64) {
    for iteration in list.iter_mut().skip(index) {
        if let Some(start) = parse_day(&iteration.start_date) {
            iteration.start_date = format_iso_day(start + days);
        }
    }
}

/// What is wrong, if anything. The list has to be in order.
pub fn trouble(list: &[Iteration]) -> Option<String> {
    for (i, one) in list.iter().enumerate() {
        if one.title.trim().is_empty() {
            return Some("Every iteration needs a name".into());
        }
        if parse_day(&one.start_date).is_none() {
            return Some(format!("{} needs a start like 2026-12-31", one.title));
        }
        if !(1..=365).contains(&one.duration) {
            return Some(format!("{} has to be 1 to 365 days long", one.title));
        }
        if let Some(before) = i.checked_sub(1).map(|b| &list[b])
            && end(before) > parse_day(&one.start_date)
        {
            return Some(format!("{} begins before {} is over", one.title, before.title));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn one(title: &str, start: &str, duration: u32) -> Iteration {
        Iteration { id: title.into(), title: title.into(), start_date: start.into(), duration }
    }

    #[test]
    fn the_next_one_follows_the_last() {
        let list = [one("Iteration 1", "2026-01-05", 7), one("Iteration 3", "2026-01-12", 7)];
        let new = next(&list, 0);
        assert_eq!((new.title.as_str(), new.start_date.as_str(), new.duration), ("Iteration 4", "2026-01-19", 7));
        assert_eq!(next(&[], 0).start_date, "1970-01-01");
    }

    #[test]
    fn breaks_move_what_comes_later() {
        let mut list = vec![one("A", "2026-01-05", 7), one("B", "2026-01-12", 7), one("C", "2026-01-19", 7)];
        assert_eq!(break_before(&list, 1), 0);
        shift_from(&mut list, 1, 7);
        assert_eq!((break_before(&list, 1), break_before(&list, 2)), (7, 0));
        assert_eq!(list[2].start_date, "2026-01-26");
        assert_eq!(break_before(&list, 0), 0);
    }

    #[test]
    fn iterations_that_overlap_are_not_sent() {
        assert_eq!(trouble(&[one("A", "2026-01-05", 7), one("B", "2026-01-12", 7)]), None);
        assert!(trouble(&[one("A", "2026-01-05", 8), one("B", "2026-01-12", 7)]).is_some());
        assert!(trouble(&[one("A", "soon", 8)]).is_some() && trouble(&[one("A", "2026-01-05", 0)]).is_some());
    }
}
