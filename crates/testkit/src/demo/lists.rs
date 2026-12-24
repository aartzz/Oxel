//! Lists of a repository's pull requests and issues, as GitHub's GraphQL search answers them.

use serde_json::{Value, json};

use super::{DemoState, data::ago};

const HOUR: u64 = 3600;
const PER_PAGE: usize = 25;

/// Rows that only the lists have, so that these are long enough to look real and to scroll.
const TITLES: [&str; 12] = [
    "Read `Cargo.toml` only once when the launch sequence starts",
    "chore(deps): Bump tokio from 1.48.0 to 1.49.0",
    "Keep the gimbal still while the valves settle",
    "docs: explain what a scrub is, when it happens, who decides about it, and how the countdown goes on afterwards \
     without anybody pressing the wrong button",
    "Say which sensor failed instead of `Err(None)`",
    "Fix a rounding error in the thrust curve",
    "Move `flight::plan` into a crate of its own",
    "Test the abort path on every platform",
    "Show the wind at 10 km in the launch window",
    "Drop support for the old telemetry frames",
    "Don't wait for the tower when the umbilical is out",
    "Стартовий відлік іде назад двічі",
];

const LABELS: [(&str, &str); 6] = [
    ("bug", "d73a4a"),
    ("enhancement", "a2eeef"),
    ("documentation", "0075ca"),
    ("priority:high", "b60205"),
    ("telemetry", "0e8a16"),
    ("good first issue", "7057ff"),
];

fn who(login: &str) -> Value {
    json!({"__typename": if login == "dependabot" { "Bot" } else { "User" }, "login": login, "avatarUrl": ""})
}

/// `failed` of `total` check runs, after an earlier run of all of them that failed.
fn checks(state: &str, failed: usize, total: usize) -> Value {
    let run = |suite: u64, conclusion: Value| {
        json!({
            "__typename": "CheckRun", "status": "COMPLETED", "conclusion": conclusion,
            "checkSuite": {
                "databaseId": suite, "app": {"databaseId": 15368},
                "workflowRun": {"event": "pull_request", "workflow": {"databaseId": 1}},
            },
        })
    };
    let outcome = |i: usize| match (i < failed, state) {
        (true, "PENDING") => Value::Null,
        (true, _) => json!("FAILURE"),
        (false, _) => json!("SUCCESS"),
    };
    let old = (0..total).map(|_| run(1, json!("FAILURE")));
    let nodes: Vec<_> = old.chain((0..total).map(|i| run(2, outcome(i)))).collect();
    json!({"nodes": [{"commit": {"statusCheckRollup": {
        "state": state, "contexts": {"totalCount": nodes.len(), "nodes": nodes},
    }}}]})
}

pub(super) fn made_up(i: usize, pull: bool) -> Value {
    let author = ["ada", "dependabot", "priya-ops", "mona-dev", "linus-k"][i % 5];
    let open = i < 30;
    let state = match (open, pull, i % 3) {
        (true, ..) => "OPEN",
        (false, true, 0 | 1) => "MERGED",
        _ => "CLOSED",
    };
    let labels = (0..i % 4).map(|n| LABELS[(i + n) % LABELS.len()]);
    let assignees: Vec<_> = ["mona-dev", "ada"].into_iter().take([0, 1, 0, 0, 2][i % 5]).map(who).collect();
    let closed = (!open).then(|| ago((i as u64 - 29) * 7 * HOUR));
    let created = ago(i as u64 * 5 * HOUR + 600);
    let other = json!({
        "number": 38, "title": "Telemetry stalls under cold-start thrust", "state": "OPEN", "isDraft": i.is_multiple_of(2),
        "repository": {"nameWithOwner": "acme/rocket"},
    });
    let links = i % 3 == 1;
    let links = json!({"totalCount": usize::from(links), "nodes": if links { vec![other] } else { vec![] }});
    let none = json!({"totalCount": 0, "nodes": []});
    let (state_of_checks, failed) = [("SUCCESS", 0), ("FAILURE", 1), ("SUCCESS", 0), ("PENDING", 3)][i % 4];
    let review = [json!("REVIEW_REQUIRED"), json!("APPROVED"), Value::Null, json!("CHANGES_REQUESTED")][i % 4].clone();
    json!({
        "pull": pull,
        "number": 400 - i * 2 - usize::from(pull),
        "title": TITLES[(i + usize::from(pull) * 5) % TITLES.len()],
        "state": state,
        "stateReason": if pull || open { Value::Null } else { json!(if i.is_multiple_of(2) { "COMPLETED" } else { "NOT_PLANNED" }) },
        "isDraft": pull && i % 7 == 3,
        "createdAt": created, "updatedAt": created, "closedAt": closed,
        "mergedAt": if state == "MERGED" { json!(closed) } else { Value::Null },
        "authorAssociation": if author == "ada" { "MEMBER" } else { "NONE" },
        "author": if i == 9 { Value::Null } else { who(author) },
        "reviewDecision": if pull { review } else { Value::Null },
        "totalCommentsCount": i * 7 % 13, "comments": {"totalCount": i * 7 % 13},
        "labels": {"nodes": labels.map(|(name, color)| json!({"name": name, "color": color})).collect::<Vec<_>>()},
        "assignees": {"nodes": assignees},
        "milestone": if i % 6 == 2 { json!({"number": 5, "title": "v2.5"}) } else { Value::Null },
        "issueType": if i.is_multiple_of(3) { json!({"name": "Bug", "color": "RED"}) } else { Value::Null },
        "closingIssuesReferences": if pull { &links } else { &none },
        "closedByPullRequestsReferences": if pull { &none } else { &links },
        "body": if i.is_multiple_of(3) { "- [x] Tests\n- [ ] Docs\n- [ ] Release note" } else { "" },
        "stackEntry": if (4..7).contains(&i) { json!({"position": 7 - i, "stack": {"size": 3}}) } else { Value::Null },
        "commits": checks(state_of_checks, failed, 11),
    })
}

/// An item with a page of its own, in GraphQL's words.
fn real(number: u64, d: &super::IssueData, repo: &str, projects: Vec<String>) -> Value {
    let i = &d.issue;
    let of = |list: &Value, make: fn(&Value) -> Value| list.as_array().map(|l| l.iter().map(make).collect::<Vec<_>>());
    let open = i["state"] == "open";
    let merged = d.pr.as_ref().map_or(Value::Null, |pr| pr["merged_at"].clone());
    let state = if open {
        "OPEN"
    } else if merged.is_null() {
        "CLOSED"
    } else {
        "MERGED"
    };
    let runs = d.check_runs["check_runs"].as_array();
    let run = |r: &Value| {
        let conclusion = r["conclusion"].as_str().map(str::to_uppercase);
        json!({"conclusion": conclusion, "checkSuite": {"databaseId": 1, "app": {"databaseId": 1}, "workflowRun": null}})
    };
    let runs: Vec<_> = runs.into_iter().flatten().map(run).collect();
    let failed = runs.iter().any(|r| r["conclusion"] == "FAILURE");
    let rollup = json!({
        "state": if failed { "FAILURE" } else { "SUCCESS" }, "contexts": {"totalCount": runs.len(), "nodes": runs},
    });
    let closing: Vec<_> = d.extra.iter().flat_map(|e| e.closing_issues.clone()).collect();
    let decision = d.extra.as_ref().map(|e| e.review_decision.clone()).filter(|d| !d.is_empty());
    json!({
        "pull": d.pr.is_some(),
        "number": number, "title": i["title"], "state": state,
        "stateReason": i["state_reason"].as_str().map(str::to_uppercase),
        "isDraft": i["draft"], "createdAt": i["created_at"], "updatedAt": i["updated_at"], "closedAt": i["closed_at"],
        "mergedAt": merged, "authorAssociation": i["author_association"],
        "author": {"__typename": "User", "login": i["user"]["login"], "avatarUrl": i["user"]["avatar_url"]},
        "reviewDecision": decision,
        "totalCommentsCount": i["comments"], "comments": {"totalCount": i["comments"]},
        "labels": {"nodes": of(&i["labels"], |l| json!({"name": l["name"], "color": l["color"]}))},
        "assignees": {"nodes": of(&i["assignees"], |u| json!({"login": u["login"], "avatarUrl": u["avatar_url"]}))},
        "milestone": if i["milestone"].is_null() { Value::Null } else {
            json!({"number": i["milestone"]["number"], "title": i["milestone"]["title"]})
        },
        "issueType": if i["type"].is_null() { Value::Null } else { json!({"name": i["type"]["name"], "color": "RED"}) },
        "closingIssuesReferences": {"totalCount": closing.len(), "nodes": closing},
        "closedByPullRequestsReferences": {"totalCount": 0, "nodes": []},
        "body": i["body"], "stackEntry": null,
        "commits": {"nodes": [{"commit": {"statusCheckRollup": if d.pr.is_some() { rollup } else { Value::Null }}}]},
        "pinned": i["pinned"] == true,
        "repo": repo,
        "projects": projects,
    })
}

fn everything(st: &DemoState, repo: &str) -> Vec<Value> {
    let own = st.issues.iter().filter(|((r, _), _)| r.eq_ignore_ascii_case(repo));
    let mut all: Vec<_> = own
        .map(|((r, number), d)| {
            let mut item = real(*number, d, r, st.projects.projects_of(r, *number));
            let blockers = super::issue_links::open_blockers(st, d.issue["node_id"].as_str().unwrap_or_default());
            item["issueDependenciesSummary"] = json!({"blockedBy": blockers});
            item
        })
        .collect();
    if repo.eq_ignore_ascii_case("acme/rocket") {
        all.extend((317..=400).rev().map(|number| super::many::item(st, number)));
    }
    all
}

pub fn open_count(st: &DemoState, repo: &str, pulls: bool) -> usize {
    everything(st, repo).iter().filter(|i| i["pull"] == pulls && i["state"] == "OPEN").count()
}

/// Splits at spaces outside of quotes, and drops the quotes.
fn terms(text: &str) -> Vec<String> {
    let mut quoted = false;
    let parts = text.split(|c: char| {
        quoted ^= c == '"';
        c == ' ' && !quoted
    });
    parts.filter(|t| !t.is_empty()).map(|t| t.replace('"', "")).collect()
}

fn matches(item: &Value, term: &str) -> bool {
    let named = |list: &str, field: &str, value: &str| {
        item[list]["nodes"].as_array().is_some_and(|l| l.iter().any(|n| n[field] == value))
    };
    let me = |login: &str| if login == "@me" { "mona-dev".into() } else { login.replace("app/", "") };
    match term.split_once(':') {
        Some(("repo" | "sort", _)) => true,
        Some(("is", "pr")) => item["pull"] == true,
        Some(("is", "issue")) => item["pull"] == false,
        Some(("is" | "state", "open")) => item["state"] == "OPEN",
        Some(("is" | "state", "closed")) => item["state"] != "OPEN",
        Some(("is" | "state", "merged")) => item["state"] == "MERGED",
        Some(("author", login)) => item["author"]["login"] == me(login),
        Some(("assignee", login)) => named("assignees", "login", &me(login)),
        Some(("label", name)) => named("labels", "name", name),
        Some(("no", "label")) => item["labels"]["nodes"].as_array().is_none_or(Vec::is_empty),
        Some(("no", "assignee")) => item["assignees"]["nodes"].as_array().is_none_or(Vec::is_empty),
        Some(("no", "milestone")) => item["milestone"].is_null(),
        Some(("no", "project")) => item["projects"].as_array().is_none_or(Vec::is_empty),
        Some(("project", id)) => item["projects"]
            .as_array()
            .is_some_and(|l| l.iter().any(|p| p.as_str().is_some_and(|s| s.eq_ignore_ascii_case(id)))),
        Some(("milestone", title)) => item["milestone"]["title"] == title,
        Some(("type", name)) => item["issueType"]["name"] == name,
        Some(("review", "none")) => item["reviewDecision"].is_null(),
        Some(("review", "required")) => item["reviewDecision"] == "REVIEW_REQUIRED",
        Some(("review", wanted)) => item["reviewDecision"] == wanted.to_uppercase(),
        Some(_) => false,
        None => item["title"].as_str().is_some_and(|t| t.to_lowercase().contains(&term.to_lowercase())),
    }
}

fn find(st: &DemoState, text: &str) -> Vec<Value> {
    let terms = terms(text);
    let after = |key: &str| terms.iter().find_map(|t| t.strip_prefix(key));
    let mut found = everything(st, after("repo:").unwrap_or_default());
    found.retain(|item| terms.iter().all(|term| matches(item, term)));
    let sort = after("sort:").unwrap_or("created-desc");
    let key = |item: &Value| match sort.split('-').next() {
        Some("comments") => format!("{:08}", item["totalCommentsCount"].as_u64().unwrap_or(0)),
        Some("updated") => item["updatedAt"].as_str().unwrap_or_default().to_string(),
        _ => item["createdAt"].as_str().unwrap_or_default().to_string(),
    };
    found.sort_by_key(key);
    if !sort.ends_with("-asc") {
        found.reverse();
    }
    found
}

pub fn handle_graphql(st: &DemoState, query: &str, vars: &Value) -> Option<Value> {
    let known = ["query RepoPulls(", "query RepoIssues(", "query PullChecks("];
    if !known.iter().any(|name| query.contains(name)) {
        return None;
    }
    let text = |name: &str| vars[name].as_str().unwrap_or_default();
    let found = find(st, text("text"));
    let from = text("after").parse().unwrap_or(0).min(found.len());
    let to = (from + PER_PAGE).min(found.len());
    let mut data = json!({"list": {
        "issueCount": found.len(),
        "pageInfo": {"hasNextPage": to < found.len(), "endCursor": to.to_string()},
        "nodes": found[from..to],
    }});
    if vars["first"] == true {
        let repo = format!("{}/{}", text("owner"), text("name"));
        let pinned = everything(st, &repo).into_iter().filter(|i| i["pinned"] == true);
        data["open"] = json!({"issueCount": find(st, text("open")).len()});
        data["closed"] = json!({"issueCount": find(st, text("closed")).len()});
        data["repository"] = json!({
            "labels": {"totalCount": st.labels.get(&repo).map_or(0, Vec::len)},
            "milestones": {"totalCount": st.milestones.get(&repo).map_or(0, Vec::len)},
            "pinnedIssues": {"nodes": pinned.map(|issue| json!({"issue": issue})).collect::<Vec<_>>()},
        });
    }
    Some(json!({ "data": data }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers(st: &DemoState, text: &str) -> Vec<u64> {
        let mut nums: Vec<u64> = find(st, text).iter().filter_map(|v| v["number"].as_u64()).collect();
        nums.sort_unstable();
        nums
    }

    #[test]
    fn filters_by_project_and_no_project() {
        let st = super::super::data::build_state();
        assert_eq!(numbers(&st, "repo:acme/website project:acme/2"), vec![7, 10]);
        assert_eq!(numbers(&st, "repo:acme/website project:ACME/1"), vec![3, 7]);
        assert_eq!(numbers(&st, "repo:acme/website no:project"), vec![9]);
    }
}
