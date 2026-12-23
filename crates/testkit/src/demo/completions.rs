//! Demo server answers for comment-field completions: `FindThreads` and `/orgs/{org}/teams`.

use serde_json::{Value, json};

use super::DemoState;

/// Two made-up discussions per repository, so `#` search can return discussions too.
const DISCUSSIONS: [(u64, &str); 2] = [(90, "Which themes do you miss?"), (91, "Ideas for the next release")];

/// Handles the `FindThreads` GraphQL query for `#` completion.
pub fn handle_graphql(st: &DemoState, query: &str, vars: &Value) -> Option<Value> {
    if !query.contains("FindThreads") {
        return None;
    }
    let q = vars["q"].as_str().unwrap_or_default();
    let tokens: Vec<&str> = q.split_whitespace().collect();
    let want_repo = tokens.iter().find_map(|t| t.strip_prefix("repo:"));
    let words: Vec<String> = tokens.iter().filter(|t| !t.contains(':')).map(|t| t.to_lowercase()).collect();

    let mut issue_hits: Vec<(u64, Value)> = st
        .issues
        .iter()
        .filter(|((repo, number), d)| {
            if want_repo.is_some_and(|r| !r.eq_ignore_ascii_case(repo)) {
                return false;
            }
            let title = d.issue["title"].as_str().unwrap_or_default().to_lowercase();
            let num = number.to_string();
            words.iter().all(|w| title.contains(w) || num == *w)
        })
        .map(|((_, number), d)| {
            let typename = if d.pr.is_some() { "PullRequest" } else { "Issue" };
            let state = if d.pr.as_ref().is_some_and(|p| p["merged"] == true) {
                "MERGED"
            } else if d.issue["state"] == "closed" {
                "CLOSED"
            } else {
                "OPEN"
            };
            (
                *number,
                json!({
                    "__typename": typename,
                    "number": number,
                    "title": d.issue["title"],
                    "state": state,
                }),
            )
        })
        .collect();
    issue_hits.sort_by_key(|a| std::cmp::Reverse(a.0));
    let issues: Vec<Value> = issue_hits.into_iter().take(8).map(|(_, v)| v).collect();

    let discussions: Vec<Value> = DISCUSSIONS
        .iter()
        .filter(|(number, title)| {
            let lower = title.to_lowercase();
            let num = number.to_string();
            words.iter().all(|w| lower.contains(w) || num == *w)
        })
        .take(5)
        .map(|(number, title)| json!({ "number": number, "title": title }))
        .collect();

    Some(json!({
        "data": {
            "issues": { "nodes": issues },
            "discussions": { "nodes": discussions },
        }
    }))
}

/// Teams of a demo organization for `GET /orgs/{org}/teams`. Unknown owners answer 404.
pub fn teams(org: &str) -> Option<(u16, Value)> {
    if !org.eq_ignore_ascii_case("acme") {
        return None;
    }
    Some((
        200,
        json!([
            { "id": 501, "name": "Propulsion", "slug": "propulsion", "description": "Thruster and burn control" },
            { "id": 502, "name": "Flight Software", "slug": "flight-software", "description": "Onboard guidance and telemetry" },
            { "id": 503, "name": "Design", "slug": "design", "description": "Website and documentation" }
        ]),
    ))
}
