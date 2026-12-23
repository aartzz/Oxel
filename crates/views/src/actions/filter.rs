//! The filter text of the runs list, written like on github.com: `branch:main is:failure`.

use sync::actions::RunFilter;

/// Splits at spaces, except in quotes.
fn tokens(query: &str) -> Vec<String> {
    let (mut out, mut word, mut quoted) = (vec![], String::new(), false);
    for c in query.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                word.push(c);
            }
            c if c.is_whitespace() && !quoted => {
                if !word.is_empty() {
                    out.push(std::mem::take(&mut word));
                }
            }
            c => word.push(c),
        }
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

/// What GitHub calls a filter, whichever of its names is used.
fn field(token: &str) -> Option<(&'static str, &str)> {
    let (name, value) = token.split_once(':')?;
    let name = match name.to_ascii_lowercase().as_str() {
        "is" | "status" | "conclusion" => "is",
        "branch" => "branch",
        "event" => "event",
        "actor" => "actor",
        _ => return None,
    };
    Some((name, value.trim_matches('"')))
}

/// What to ask GitHub for, and words to look for in titles, which GitHub can't filter by.
pub fn parse(query: &str, workflow: &str, me: &str) -> (RunFilter, String) {
    let mut filter = RunFilter { workflow: workflow.into(), ..Default::default() };
    let mut words = vec![];
    for token in tokens(query) {
        match field(&token) {
            Some(("is", value)) => filter.status = value.to_ascii_lowercase().replace('-', "_"),
            Some(("branch", value)) => filter.branch = value.into(),
            Some(("event", value)) => filter.event = value.into(),
            Some(("actor", value)) => filter.actor = if value == "@me" { me } else { value }.into(),
            _ => words.push(token.trim_matches('"').to_string()),
        }
    }
    (filter, words.join(" "))
}

pub fn value(query: &str, name: &str) -> Option<String> {
    tokens(query).iter().filter_map(|t| field(t)).find(|(n, _)| *n == name).map(|(_, v)| v.to_string())
}

/// Sets, replaces or removes one filter and leaves the rest as typed.
pub fn with(query: &str, name: &str, value: Option<&str>) -> String {
    let mut out: Vec<String> = tokens(query).into_iter().filter(|t| field(t).is_none_or(|(n, _)| n != name)).collect();
    if let Some(value) = value {
        out.push(if value.contains(' ') { format!("{name}:\"{value}\"") } else { format!("{name}:{value}") });
    }
    out.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_githubs_filters() {
        let (filter, words) = parse("branch:feat/x is:Failure fix \"two words\" actor:@me", "ci.yml", "ana");
        assert_eq!((filter.branch.as_str(), filter.status.as_str()), ("feat/x", "failure"));
        assert_eq!((filter.workflow.as_str(), filter.actor.as_str()), ("ci.yml", "ana"));
        assert_eq!(words, "fix two words");
        assert_eq!(parse("conclusion:timed-out", "", "").0.status, "timed_out");
        assert_eq!(parse("", "", ""), Default::default());
    }

    #[test]
    fn menus_change_one_filter() {
        let query = with("branch:main  fix status:failure", "is", Some("success"));
        assert_eq!(query, "branch:main fix is:success");
        assert_eq!(value(&query, "is").as_deref(), Some("success"));
        assert_eq!(with(&query, "is", None), "branch:main fix");
        let odd = with("", "branch", Some("a b"));
        assert_eq!((odd.as_str(), value(&odd, "branch").as_deref()), ("branch:\"a b\"", Some("a b")));
    }
}
