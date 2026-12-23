//! CloudEvents that `gh event listen --follow` prints, one JSON object per line.

/// The pull request event types Oxel asks `gh event listen` for.
pub const EVENTS: &[&str] = &[
    "com.github.pull_request.review.submitted.v1",
    "com.github.pull_request.state.changed.v1",
    "com.github.pull_request.head.changed.v1",
    "com.github.pull_request.merge_conflict.v1",
    "com.github.pull_request.check_suite.status.changed.v1",
];

/// What happened on GitHub, without the trailing version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EventKind {
    Review,
    State,
    Head,
    Conflict,
    Checks,
    Other,
}

impl EventKind {
    fn read(kind: &str) -> Self {
        match without_version(kind) {
            "com.github.pull_request.review.submitted" => Self::Review,
            "com.github.pull_request.state.changed" => Self::State,
            "com.github.pull_request.head.changed" => Self::Head,
            "com.github.pull_request.merge_conflict" => Self::Conflict,
            "com.github.pull_request.check_suite.status.changed" => Self::Checks,
            _ => Self::Other,
        }
    }
}

/// One event line from `gh event listen`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub kind: EventKind,
    pub id: String,
}

impl Event {
    /// Reads one CloudEvent line. Returns `None` for anything that isn't a JSON object with a string `type`.
    pub fn read(line: &str) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_str(line).ok()?;
        let object = value.as_object()?;
        let kind = EventKind::read(object.get("type")?.as_str()?);
        let id = object.get("id").and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
        Some(Self { kind, id })
    }
}

fn without_version(kind: &str) -> &str {
    match kind.rsplit_once(".v") {
        Some((base, version)) if !version.is_empty() && version.bytes().all(|b| b.is_ascii_digit()) => base,
        _ => kind,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_known_event_kind() {
        let expected = [EventKind::Review, EventKind::State, EventKind::Head, EventKind::Conflict, EventKind::Checks];
        for (i, (kind, want)) in EVENTS.iter().zip(expected).enumerate() {
            let line = format!(
                r#"{{"specversion":"1.0","id":"{i}","type":"{kind}","time":"2026-12-24T00:00:00Z","data":{{"api_url":"https://api.github.com/repos/o/r/pulls/1"}}}}"#
            );
            assert_eq!(Event::read(&line), Some(Event { kind: want, id: i.to_string() }));
        }
    }

    #[test]
    fn newer_versions_keep_the_same_kind() {
        let v2 = r#"{"id":"7","type":"com.github.pull_request.head.changed.v2"}"#;
        assert_eq!(Event::read(v2), Some(Event { kind: EventKind::Head, id: "7".into() }));
        let v12 = r#"{"id":"8","type":"com.github.pull_request.merge_conflict.v12"}"#;
        assert_eq!(Event::read(v12), Some(Event { kind: EventKind::Conflict, id: "8".into() }));
    }

    #[test]
    fn unknown_types_are_other_and_missing_id_is_empty() {
        let unknown = r#"{"type":"com.github.issue.comment.created.v1"}"#;
        assert_eq!(Event::read(unknown), Some(Event { kind: EventKind::Other, id: String::new() }));
        let bad_version = r#"{"id":"1","type":"com.github.pull_request.review.submitted.v1.beta"}"#;
        assert_eq!(Event::read(bad_version), Some(Event { kind: EventKind::Other, id: "1".into() }));
    }

    #[test]
    fn rejects_anything_without_a_string_type() {
        for line in
            ["", "not json", "[]", "123", r#""text""#, "{}", r#"{"id":"1"}"#, r#"{"type":1}"#, r#"{"type":null}"#]
        {
            assert_eq!(Event::read(line), None, "{line}");
        }
    }
}
