//! When a workflow runs, in words, and when its schedule is due next.

use serde_json::Value;

/// A line below `on: schedule:`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schedule {
    pub cron: String,
    /// `None` is UTC.
    pub zone: Option<String>,
}

fn on(file: &Value) -> Option<&Value> {
    // Older YAML reads the key `on` as the word "yes".
    file.get("on").or_else(|| file.get("true"))
}

pub fn schedules(file: &Value) -> Vec<Schedule> {
    let list = on(file).and_then(|on| on.get("schedule")).and_then(Value::as_array);
    let entry = |v: &Value| {
        let zone = v["timezone"].as_str().filter(|z| !matches!(*z, "UTC" | "Etc/UTC")).map(String::from);
        Some(Schedule { cron: v["cron"].as_str()?.to_string(), zone })
    };
    list.into_iter().flatten().filter_map(entry).collect()
}

/// What starts the workflow, one phrase for each event.
pub fn triggers(file: &Value) -> Vec<String> {
    let nothing = Value::Null;
    let events: Vec<(&str, &Value)> = match on(file) {
        Some(Value::String(event)) => vec![(event, &nothing)],
        Some(Value::Array(events)) => events.iter().filter_map(Value::as_str).map(|e| (e, &nothing)).collect(),
        Some(Value::Object(events)) => events.iter().map(|(e, v)| (e.as_str(), v)).collect(),
        _ => vec![],
    };
    events.into_iter().map(|(event, about)| phrase(event, about)).collect()
}

fn list(v: &Value) -> Vec<&str> {
    match v {
        Value::String(one) => vec![one],
        Value::Array(all) => all.iter().filter_map(Value::as_str).collect(),
        _ => vec![],
    }
}

fn phrase(event: &str, about: &Value) -> String {
    let join = |name: &str| Some(list(&about[name])).filter(|l| !l.is_empty()).map(|l| l.join(", "));
    let mut words = match event {
        "push" => match (join("branches"), join("tags")) {
            (Some(branches), Some(tags)) => format!("pushes to {branches} and tags {tags}"),
            (Some(branches), None) => format!("pushes to {branches}"),
            (None, Some(tags)) => format!("pushed tags {tags}"),
            (None, None) => "every push".into(),
        },
        "pull_request" | "pull_request_target" => match join("branches") {
            Some(branches) => format!("pull requests into {branches}"),
            None => "pull requests".into(),
        },
        "schedule" => "a schedule".into(),
        "workflow_dispatch" => "a click on “Run workflow”".into(),
        "workflow_call" => "other workflows that call it".into(),
        "repository_dispatch" => "calls to GitHub's API".into(),
        "merge_group" => "the merge queue".into(),
        "workflow_run" => match join("workflows") {
            Some(names) => format!("runs of {names}"),
            None => "runs of other workflows".into(),
        },
        "release" => "releases".into(),
        "issues" => "issues".into(),
        "issue_comment" => "comments".into(),
        other => other.replace('_', " "),
    };
    let types = join("types").filter(|_| !matches!(event, "workflow_run"));
    if let Some(types) = types {
        words.push_str(&format!(" ({})", types.replace('_', " ")));
    }
    if let Some(not) = join("branches-ignore") {
        words.push_str(&format!(", but not {not}"));
    }
    if !about["paths"].is_null() || !about["paths-ignore"].is_null() {
        words.push_str(", if certain files changed");
    }
    words
}

/// Which values one field of a cron line allows. `None` if it can't be read.
fn field(text: &str, from: u32, to: u32, names: &[&str]) -> Option<Vec<bool>> {
    let number = |t: &str| {
        let named = names.iter().position(|n| t.eq_ignore_ascii_case(n)).map(|i| i as u32 + from);
        named.or_else(|| t.parse().ok()).filter(|n| (from..=to).contains(n))
    };
    let mut allowed = vec![false; to as usize + 1];
    for part in text.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((range, step)) => (range, step.parse::<usize>().ok().filter(|s| *s > 0)?),
            None => (part, 1),
        };
        let (first, last) = match range.split_once('-') {
            _ if range == "*" => (from, to),
            Some((a, b)) => (number(a)?, number(b)?),
            // `5/15` counts on from 5.
            None if part.contains('/') => (number(range)?, to),
            None => (number(range)?, number(range)?),
        };
        if first > last {
            return None;
        }
        (first..=last).step_by(step).for_each(|n| allowed[n as usize] = true);
    }
    Some(allowed)
}

/// Year, month and day of a day counted from 1970.
fn date(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month as u32, (doy - (153 * mp + 2) / 5 + 1) as u32)
}

/// The next time after `now` (Unix seconds) that a cron line in UTC is due.
pub fn next(cron: &str, now: i64) -> Option<i64> {
    const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    const DAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
    let parts: Vec<&str> = cron.split_whitespace().collect();
    let [minute, hour, day, month, weekday] = parts[..] else { return None };
    let (minutes, hours) = (field(minute, 0, 59, &[])?, field(hour, 0, 23, &[])?);
    let (days, months) = (field(day, 1, 31, &[])?, field(month, 1, 12, &MONTHS)?);
    let mut weekdays = field(weekday, 0, 7, &DAYS)?;
    weekdays[0] |= weekdays[7];
    let fits = |at: i64| {
        let (_, m, d) = date(at);
        let (by_day, by_weekday) = (days[d as usize], weekdays[(at + 4).rem_euclid(7) as usize]);
        // If both are given, one of them is enough.
        let either = !day.starts_with('*') && !weekday.starts_with('*');
        months[m as usize] && if either { by_day || by_weekday } else { by_day && by_weekday }
    };
    let today = now.div_euclid(86_400);
    // February 29 can be eight years away.
    for at in (today..today + 366 * 8 + 2).filter(|&at| fits(at)) {
        for h in (0..24).filter(|&h| hours[h as usize]) {
            for m in (0..60).filter(|&m| minutes[m as usize]) {
                let due = at * 86_400 + h * 3600 + m * 60;
                if due > now {
                    return Some(due);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Wednesday, 23 December 2026, 12:00 UTC.
    const NOON: i64 = 1_798_027_200;

    fn after(cron: &str) -> Option<(i64, i64, i64)> {
        let due = next(cron, NOON)?;
        Some((due.div_euclid(86_400) - NOON / 86_400, due % 86_400 / 3600, due % 3600 / 60))
    }

    #[test]
    fn finds_the_next_time() {
        assert_eq!(date(NOON / 86_400), (2026, 12, 23));
        assert_eq!(after("*/15 * * * *"), Some((0, 12, 15)));
        assert_eq!(after("0 12 * * *"), Some((1, 12, 0)));
        assert_eq!(after("30 4 * * 1-5"), Some((1, 4, 30)));
        assert_eq!(after("30 4 * * SAT,SUN"), Some((3, 4, 30)));
        assert_eq!(after("0 0 * * 7"), Some((4, 0, 0)));
        assert_eq!(after("0 0 1 JAN *"), Some((9, 0, 0)));
        // The first or any Friday.
        assert_eq!(after("0 0 1 * 5"), Some((2, 0, 0)));
        assert_eq!(after("5/20 13 * * *"), Some((0, 13, 5)));
        assert!(after("0 0 29 2 *").is_some());
        for wrong in ["0 0 30 2 *", "61 * * * *", "* * * *", "a b c d e", "5-1 * * * *", "*/0 * * * *", ""] {
            assert_eq!(after(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn says_what_starts_a_workflow() {
        assert_eq!(triggers(&json!({ "on": "push" })), ["every push"]);
        assert_eq!(triggers(&json!({ "on": ["push", "deployment_status"] })), ["every push", "deployment status"]);
        let one = |event: &str, about: Value| triggers(&json!({ "true": { event: about } })).remove(0);
        assert_eq!(one("push", json!({ "branches": ["main"], "tags": "v*" })), "pushes to main and tags v*");
        assert_eq!(one("pull_request", json!({ "types": ["ready_for_review"] })), "pull requests (ready for review)");
        assert_eq!(one("push", json!({ "paths": ["a"] })), "every push, if certain files changed");
        assert_eq!(one("schedule", json!([{ "cron": "0 0 * * *" }])), "a schedule");
        assert!(triggers(&json!({})).is_empty());
    }

    #[test]
    fn reads_schedules() {
        let file = json!({ "on": { "schedule": [
            { "cron": "0 0 * * *" }, { "cron": "5 4 * * *", "timezone": "Europe/Berlin" }, {}
        ]}});
        let found = schedules(&file);
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].zone.as_deref(), found[1].zone.as_deref()), (None, Some("Europe/Berlin")));
        assert!(schedules(&json!({ "on": "push" })).is_empty());
    }
}
