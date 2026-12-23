//! What starts an automation, in words and as settings to fill in. GitHub describes the settings of
//! every kind of trigger, so nothing here is made for one of them, except the schedule's words.

use github::automations::{Schema, TriggerField, TriggerKind};
use serde_json::{Map, Value};

use super::words;

const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// What a trigger is called, also one that GitHub doesn't list any more.
pub fn title(id: &str, kinds: &[TriggerKind]) -> String {
    let known = kinds.iter().find(|k| k.id == id).map(|k| k.title.clone()).filter(|t| !t.is_empty());
    known.unwrap_or_else(|| if id == "interval" { "Schedule".into() } else { words(id) })
}

/// `Weekly on Monday at 06:00 UTC`, from the settings of a schedule.
fn schedule(set: &Value) -> Option<String> {
    let number = |key: &str, usual: u64| set[key].as_u64().unwrap_or(usual);
    let at = format!("{:02}:{:02} UTC", number("hour_utc", 0), number("minute_utc", 0));
    let day = DAYS.get(number("day_of_week", 1) as usize)?;
    let each = set["cadence"].as_array()?.iter().map(|cadence| match cadence.as_str() {
        Some("hourly") => "every hour".into(),
        Some("daily") => format!("every day at {at}"),
        Some("weekly") => format!("every {day} at {at}"),
        other => other.unwrap_or("sometimes").into(),
    });
    let all = each.collect::<Vec<String>>().join(" and ");
    let mut letters = all.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect())
}

/// A trigger in a few words, for a list of automations.
pub fn short(id: &str, set: &Value, kinds: &[TriggerKind]) -> String {
    (id == "interval").then(|| schedule(set)).flatten().unwrap_or_else(|| title(id, kinds))
}

/// What is set on a trigger, each as a name and a value.
pub fn facts(id: &str, set: &Value, kinds: &[TriggerKind]) -> Vec<(String, String)> {
    if let Some(when) = (id == "interval").then(|| schedule(set)).flatten() {
        return vec![("Runs".into(), when)];
    }
    let fields = kinds.iter().find(|k| k.id == id).map(|k| k.fields.as_slice()).unwrap_or_default();
    let all = set.as_object().into_iter().flatten();
    all.filter_map(|(key, value)| {
        let field = fields.iter().find(|f| f.id == *key);
        let name = field.map(|f| f.label.clone()).filter(|l| !l.is_empty()).unwrap_or_else(|| words(key));
        let value = match field.map(options).unwrap_or_default().as_slice() {
            [] => text_of(value),
            known => {
                let chosen = known.iter().filter(|(option, _)| holds(value, option));
                chosen.map(|(_, words)| words.as_str()).collect::<Vec<_>>().join(", ")
            }
        };
        (!value.is_empty()).then_some((name, value))
    })
    .collect()
}

/// Whether a setting is this option, or has it among others.
pub fn holds(value: &Value, option: &Value) -> bool {
    value == option || value.as_array().is_some_and(|all| all.contains(option))
}

/// What can be chosen for a setting, with words for it. Empty if anything can be typed.
pub fn options(field: &TriggerField) -> Vec<(Value, String)> {
    if field.id == "day_of_week" {
        return DAYS.iter().enumerate().map(|(i, day)| (i.into(), (*day).into())).collect();
    }
    let schema = field.schema.items.as_deref().unwrap_or(&field.schema);
    schema
        .options
        .iter()
        .map(|value| (value.clone(), value.as_str().map_or_else(|| value.to_string(), words)))
        .collect()
}

pub fn takes_many(field: &TriggerField) -> bool {
    field.schema.kind == "array"
}

/// Switches one of several options on or off.
pub fn toggle(set: &mut Map<String, Value>, field: &TriggerField, option: &Value) {
    let mut now = set.get(&field.id).and_then(Value::as_array).cloned().unwrap_or_default();
    match now.iter().position(|value| value == option) {
        Some(i) => drop(now.remove(i)),
        None => now.push(option.clone()),
    }
    if now.is_empty() {
        set.remove(&field.id)
    } else {
        set.insert(field.id.clone(), now.into())
    };
}

/// A setting as someone would type it.
pub fn text_of(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        Value::Bool(on) => if *on { "Yes" } else { "No" }.into(),
        Value::Array(all) => all.iter().map(text_of).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}

/// Reads what somebody typed for a setting. `None` leaves it out.
pub fn read(field: &TriggerField, text: &str) -> Result<Option<Value>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let Schema { kind, minimum, maximum, .. } = &field.schema;
    match kind.as_str() {
        "array" => {
            let parts = text.split(',').map(str::trim).filter(|part| !part.is_empty());
            let all: Vec<Value> = parts.map(Value::from).collect();
            Ok((!all.is_empty()).then(|| all.into()))
        }
        "integer" => {
            let number: i64 = text.parse().map_err(|_| format!("{} has to be a whole number", field.label))?;
            if minimum.is_some_and(|min| number < min) || maximum.is_some_and(|max| number > max) {
                let range = match (minimum, maximum) {
                    (Some(min), Some(max)) => format!("from {min} to {max}"),
                    (Some(min), None) => format!("at least {min}"),
                    (_, max) => format!("at most {}", max.unwrap_or_default()),
                };
                return Err(format!("{} has to be {range}", field.label));
            }
            Ok(Some(number.into()))
        }
        _ => Ok(Some(text.into())),
    }
}

/// The first setting that is needed and not there.
pub fn missing(set: &Map<String, Value>, kind: &TriggerKind) -> Option<String> {
    let empty = |value: &Value| value.is_null() || value.as_array().is_some_and(Vec::is_empty);
    let field = kind.fields.iter().find(|f| f.required && set.get(&f.id).is_none_or(empty))?;
    Some(format!("{} needs something for “{}”", kind.title, field.label))
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use serde_json::json;

    use super::*;

    fn field(value: Value) -> TriggerField {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn says_when_a_schedule_runs() {
        let words = |set: Value| short("interval", &set, &[]);
        assert_eq!(words(json!({ "cadence": ["hourly"] })), "Every hour");
        assert_eq!(words(json!({ "cadence": ["weekly"], "hour_utc": 6 })), "Every Monday at 06:00 UTC");
        let both = json!({ "cadence": ["daily", "weekly"], "minute_utc": 15, "day_of_week": 0 });
        assert_eq!(words(both), "Every day at 00:15 UTC and every Sunday at 00:15 UTC");
        // Nothing that GitHub may send breaks it.
        assert_eq!(words(json!({ "cadence": ["weekly"], "day_of_week": 9 })), "Schedule");
        assert_eq!(words(Value::Null), "Schedule");
    }

    #[test]
    fn shows_what_it_doesnt_know() {
        assert_eq!(short("moon_rises", &json!({}), &[]), "Moon rises");
        let set = json!({ "phase": "full", "dogs": ["a", "b"], "loud": true });
        let shown = facts("moon_rises", &set, &[]);
        let expected = [("Dogs", "a, b"), ("Loud", "Yes"), ("Phase", "full")];
        assert_eq!(shown.len(), 3);
        for (name, value) in expected {
            assert!(shown.contains(&(name.into(), value.into())), "{name}");
        }
    }

    #[test]
    fn reads_what_was_typed() {
        let hour = field(json!({"id": "hour_utc", "label": "Hour", "schema":
            {"type": "integer", "minimum": 0, "maximum": 23}}));
        assert_eq!(read(&hour, " 7 "), Ok(Some(json!(7))));
        assert_eq!(read(&hour, ""), Ok(None));
        assert_eq!(read(&hour, "24").unwrap_err(), "Hour has to be from 0 to 23");
        assert!(read(&hour, "seven").is_err());
        let paths = field(json!({"id": "paths", "schema": {"type": "array", "items": {"type": "string"}}}));
        assert_eq!(read(&paths, "src/**, , docs/"), Ok(Some(json!(["src/**", "docs/"]))));
        assert_eq!(read(&paths, " , "), Ok(None));
    }

    #[test]
    fn choosing_the_last_option_away_leaves_nothing() {
        let states = field(json!({"id": "states", "label": "Verdicts", "required": true, "schema":
            {"type": "array", "items": {"type": "string", "enum": ["approved", "changes_requested"]}}}));
        assert_eq!(options(&states)[1].1, "Changes requested");
        let kind = TriggerKind { title: "Review".into(), fields: vec![states.clone()], ..Default::default() };
        let mut set = Map::new();
        assert_eq!(missing(&set, &kind).unwrap(), "Review needs something for “Verdicts”");
        toggle(&mut set, &states, &json!("approved"));
        assert_eq!((Value::from(set.clone()), missing(&set, &kind)), (json!({ "states": ["approved"] }), None));
        toggle(&mut set, &states, &json!("approved"));
        assert!(set.is_empty());
    }
}
