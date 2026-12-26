//! Lists of a repository's pull requests and issues, as GitHub's GraphQL search answers them.

use serde_json::{Value, json};

use super::{DemoState, data::ago};

const HOUR: u64 = 3600;
const PER_PAGE: usize = 25;
pub(super) const REFUSAL: &str = "Semantic search is not available";

const SYNONYMS: [&[&str]; 3] =
    [&["crash", "panic", "freeze"], &["slow", "performance", "lag"], &["login", "sign-in", "auth"]];

const API_TITLES: [&str; 12] = [
    "Daemon crash after rotating TLS keys",
    "Worker thread panic under burst load",
    "UI freeze when switching telemetry streams",
    "Slow startup when cache is cold",
    "Query performance degrades with 10k rows",
    "Dashboard lag on large milestone lists",
    "Login form ignores Enter key",
    "OAuth sign-in loop on expired refresh token",
    "SSO auth header dropped on redirect",
    "Stream batch telemetry over HTTP/2",
    "Validate webhook signatures before queuing",
    "Compact WAL segments after snapshot",
];

fn synonyms(word: &str) -> &'static [&'static str] {
    SYNONYMS.iter().copied().find(|group| group.contains(&word)).unwrap_or(&[])
}

pub(super) fn refused_text(text: &str) -> bool {
    text.split_whitespace().any(|w| w.eq_ignore_ascii_case("refuse"))
}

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
    let created_ago = i as u64 * 5 * HOUR + 600;
    let created = ago(created_ago);
    let updated = ago(created_ago.saturating_sub((i as u64 % 4 + 1) * HOUR));
    let other = json!({
        "number": 38, "title": "Telemetry stalls under cold-start thrust", "state": "OPEN", "isDraft": i.is_multiple_of(2),
        "repository": {"nameWithOwner": "acme/rocket"},
    });
    let links = i % 3 == 1;
    let links = json!({"totalCount": usize::from(links), "nodes": if links { vec![other] } else { vec![] }});
    let none = json!({"totalCount": 0, "nodes": []});
    let (state_of_checks, failed) = [("SUCCESS", 0), ("FAILURE", 1), ("SUCCESS", 0), ("PENDING", 3)][i % 4];
    let review = [json!("REVIEW_REQUIRED"), json!("APPROVED"), Value::Null, json!("CHANGES_REQUESTED")][i % 4].clone();
    let number = 400 - i * 2 - usize::from(pull);
    let mut row = json!({
        "id": format!("list-{number}"),
        "pull": pull,
        "number": number,
        "title": TITLES[(i + usize::from(pull) * 5) % TITLES.len()],
        "state": state,
        "stateReason": if pull || open { Value::Null } else { json!(if i.is_multiple_of(2) { "COMPLETED" } else { "NOT_PLANNED" }) },
        "isDraft": pull && i % 7 == 3,
        "createdAt": created, "updatedAt": updated, "closedAt": closed,
        "mergedAt": if state == "MERGED" { json!(closed) } else { Value::Null },
        "authorAssociation": if author == "ada" { "MEMBER" } else { "NONE" },
        "author": if i == 9 { Value::Null } else { who(author) },
        "reviewDecision": if pull { review } else { Value::Null },
        "additions": (i * 17 + 5) % 240 + 1, "deletions": (i * 11 + 2) % 90,
        "totalCommentsCount": i * 7 % 13, "comments": {"totalCount": i * 7 % 13},
        "labels": {"nodes": labels.map(|(name, color)| json!({"name": name, "color": color})).collect::<Vec<_>>()},
        "assignees": {"nodes": assignees},
        "milestone": if i % 6 == 2 { json!({"number": 5, "title": "v2.5", "dueOn": ago(0)}) } else { Value::Null },
        "issueType": if i.is_multiple_of(3) { json!({"name": "Bug", "color": "RED"}) } else { Value::Null },
        "closingIssuesReferences": if pull { &links } else { &none },
        "closedByPullRequestsReferences": if pull { &none } else { &links },
        "body": if i.is_multiple_of(3) { "- [x] Tests\n- [ ] Docs\n- [ ] Release note" } else { "" },
        "stackEntry": if (4..7).contains(&i) { json!({"position": 7 - i, "stack": {"size": 3}}) } else { Value::Null },
        "commits": checks(state_of_checks, failed, 11),
    });
    if !pull && i < 3 {
        row["category"] = json!(if i == 2 { "planned" } else { "started" });
    }
    row
}

fn made_up_api(i: usize, pull: bool) -> Value {
    let open = if pull { i < 34 } else { i < 66 };
    let state = match (open, pull, i % 2) {
        (true, ..) => "OPEN",
        (false, true, 0) => "MERGED",
        _ => "CLOSED",
    };
    let number = (if pull { 700 } else { 600 }) + i;
    let id = format!("{}_{number}", if pull { "PR_moonbase_api" } else { "I_moonbase_api" });
    let author = ["ada", "mona-dev", "priya-ops", "sam-work", "linus-k"][i % 5];
    let label_indices: &[usize] = match i % 4 {
        0 => &[],
        1 => &[i % 5],
        2 => &[i % 5, (i + 1) % 5],
        _ => &[(i + 2) % 5, (i + 3) % 5],
    };
    let labels: Vec<_> = label_indices
        .iter()
        .map(|&k| {
            let (name, color) = LABELS[k];
            json!({"name": name, "color": color})
        })
        .collect();
    let assignees: Vec<_> = match i % 5 {
        0 => vec![],
        1 => vec![who("mona-dev")],
        2 => vec![who("ada")],
        3 => vec![who("mona-dev"), who("ada")],
        _ => vec![who("priya-ops"), who("sam-work")],
    };
    let milestone = match i % 3 {
        0 => json!({"number": 5, "title": "v2.5", "dueOn": ago(0)}),
        1 => json!({"number": 6, "title": "v2.6", "dueOn": null}),
        _ => Value::Null,
    };
    let created_ago = (i as u64 + 1) * 5 * HOUR + 600;
    let created = ago(created_ago);
    let updated = ago(created_ago.saturating_sub((i as u64 % 5 + 1) * HOUR));
    let closed = (!open).then(|| ago((i as u64 % 10 + 1) * 4 * HOUR));
    let (state_of_checks, failed) = [("SUCCESS", 0), ("FAILURE", 1), ("SUCCESS", 0), ("PENDING", 3)][i % 4];
    let review = [json!("REVIEW_REQUIRED"), json!("APPROVED"), Value::Null, json!("CHANGES_REQUESTED")][i % 4].clone();
    json!({
        "id": id,
        "pull": pull,
        "number": number,
        "title": API_TITLES[i % API_TITLES.len()],
        "state": state,
        "stateReason": if pull || open { Value::Null } else { json!("COMPLETED") },
        "isDraft": pull && i % 7 == 3,
        "createdAt": created, "updatedAt": updated, "closedAt": closed,
        "mergedAt": if state == "MERGED" { json!(closed) } else { Value::Null },
        "authorAssociation": if author == "ada" { "MEMBER" } else { "NONE" },
        "author": who(author),
        "reviewDecision": if pull { review } else { Value::Null },
        "additions": (i * 23 + 7) % 320 + 1, "deletions": (i * 13 + 3) % 120,
        "totalCommentsCount": i * 5 % 11, "comments": {"totalCount": i * 5 % 11},
        "labels": {"nodes": labels},
        "assignees": {"nodes": assignees},
        "milestone": milestone,
        "issueType": if i.is_multiple_of(3) { json!({"name": "Bug", "color": "RED"}) } else { Value::Null },
        "closingIssuesReferences": {"totalCount": 0, "nodes": []},
        "closedByPullRequestsReferences": {"totalCount": 0, "nodes": []},
        "body": "", "stackEntry": null,
        "commits": checks(state_of_checks, failed, 11),
        "repo": "moonbase/api",
        "projects": [],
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
        "id": i["node_id"],
        "pull": d.pr.is_some(),
        "number": number, "title": i["title"], "state": state,
        "stateReason": i["state_reason"].as_str().map(str::to_uppercase),
        "isDraft": i["draft"], "createdAt": i["created_at"], "updatedAt": i["updated_at"], "closedAt": i["closed_at"],
        "mergedAt": merged, "authorAssociation": i["author_association"],
        "author": {"__typename": "User", "login": i["user"]["login"], "avatarUrl": i["user"]["avatar_url"]},
        "reviewDecision": decision,
        "additions": d.pr.as_ref().map_or(Value::Null, |pr| pr["additions"].clone()),
        "deletions": d.pr.as_ref().map_or(Value::Null, |pr| pr["deletions"].clone()),
        "totalCommentsCount": i["comments"], "comments": {"totalCount": i["comments"]},
        "labels": {"nodes": of(&i["labels"], |l| json!({"name": l["name"], "color": l["color"]}))},
        "assignees": {"nodes": of(&i["assignees"], |u| json!({"login": u["login"], "avatarUrl": u["avatar_url"]}))},
        "milestone": if i["milestone"].is_null() { Value::Null } else {
            json!({"number": i["milestone"]["number"], "title": i["milestone"]["title"], "dueOn": i["milestone"]["due_on"]})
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
    if repo.eq_ignore_ascii_case("moonbase/api") {
        all.extend((0..72).map(|i| made_up_api(i, false)));
        all.extend((0..40).map(|i| made_up_api(i, true)));
    }
    all
}

fn resolve_node(st: &DemoState, id: &str) -> Value {
    for ((r, number), d) in &st.issues {
        if d.issue["node_id"].as_str() == Some(id) {
            return if d.pr.is_some() { real(*number, d, r, vec![]) } else { json!({}) };
        }
    }
    if let Some(n) = id.strip_prefix("list-").and_then(|s| s.parse::<u64>().ok())
        && (317..=400).contains(&n)
    {
        let row = super::many::item(st, n);
        return if row["pull"] == true { row } else { json!({}) };
    }
    if let Some(n) = id.strip_prefix("PR_moonbase_api_").and_then(|s| s.parse::<usize>().ok())
        && (700..740).contains(&n)
    {
        return made_up_api(n - 700, true);
    }
    if let Some(n) = id.strip_prefix("I_moonbase_api_").and_then(|s| s.parse::<usize>().ok())
        && (600..672).contains(&n)
    {
        return json!({});
    }
    Value::Null
}

pub fn open_count(st: &DemoState, repo: &str, pulls: bool) -> usize {
    everything(st, repo).iter().filter(|i| i["pull"] == pulls && i["state"] == "OPEN").count()
}

// Keep quotes until we have distinguished operators from quoted words.
fn terms(text: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut start = 0;
    let mut quoted = false;
    for (i, c) in text.char_indices() {
        quoted ^= c == '"';
        if !quoted && (c.is_whitespace() || matches!(c, '(' | ')')) {
            if start < i {
                tokens.push(&text[start..i]);
            }
            start = i + c.len_utf8();
            if !c.is_whitespace() {
                tokens.push(&text[i..start]);
            }
        }
    }
    if start < text.len() {
        tokens.push(&text[start..]);
    }
    tokens
}

enum Expr {
    Term(String),
    All(Vec<Expr>),
    Any(Vec<Expr>),
}

impl Expr {
    fn test(&self, item: &Value, hybrid: bool) -> bool {
        match self {
            Self::Term(t) => {
                t.strip_prefix('-').map_or_else(|| matches(item, t, hybrid), |word| !matches(item, word, false))
            }
            Self::All(xs) => xs.iter().all(|x| x.test(item, hybrid)),
            Self::Any(xs) => xs.iter().any(|x| x.test(item, hybrid)),
        }
    }
}

#[derive(Default)]
struct Search {
    repo: Option<String>,
    sort: Option<String>,
    words: Vec<String>,
}

impl Search {
    // Each OR starts a new group of terms that must all match.
    fn parse(&mut self, tokens: &mut std::slice::Iter<'_, &str>, depth: usize) -> Option<Expr> {
        if depth > 50 {
            return None;
        }
        let mut any = Vec::new();
        let mut all = Vec::new();
        let mut needs_term = false;
        loop {
            match tokens.next().copied() {
                None if depth == 0 => break,
                Some(")") if depth > 0 => break,
                None | Some(")") => return None,
                Some("AND" | "OR") if all.is_empty() || needs_term => return None,
                Some(op @ ("AND" | "OR")) => {
                    if op == "OR" {
                        any.push(Expr::All(std::mem::take(&mut all)));
                    }
                    needs_term = true;
                    continue;
                }
                Some("-" | "NOT") if tokens.as_slice().first() == Some(&"(") => return None,
                Some("(") => all.push(self.parse(tokens, depth + 1)?),
                Some(raw) => {
                    let term = raw.replace('"', "");
                    match term.split_once(':') {
                        Some(("repo", repo)) if depth == 0 => {
                            self.repo.get_or_insert_with(|| repo.into());
                        }
                        Some(("sort", sort)) if depth == 0 => {
                            self.sort.get_or_insert_with(|| sort.into());
                        }
                        None if !term.starts_with('-') => self.words.push(term.to_lowercase()),
                        _ => {}
                    }
                    all.push(Expr::Term(term));
                }
            }
            needs_term = false;
        }
        if needs_term || (depth > 0 && all.is_empty()) {
            return None;
        }
        any.push(Expr::All(all));
        Some(Expr::Any(any))
    }
}

fn matches(item: &Value, term: &str, hybrid: bool) -> bool {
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
        Some(("category", name)) => item["category"] == name,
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
        None => item["title"].as_str().is_some_and(|t| {
            let title = t.to_lowercase();
            let word = term.to_lowercase();
            title.contains(&word) || (hybrid && synonyms(&word).iter().any(|s| title.contains(s)))
        }),
    }
}

fn find(st: &DemoState, text: &str) -> Vec<Value> {
    search(st, text, None, false, false).0
}

fn search(st: &DemoState, text: &str, order: Option<&str>, rest: bool, hybrid: bool) -> (Vec<Value>, bool) {
    let mut query = Search::default();
    let Some(expr) = query.parse(&mut terms(text).iter(), 0) else { return (Vec::new(), true) };
    let mut found = match query.repo.as_deref() {
        Some(repo) => everything(st, repo),
        None if rest => {
            let mut items: Vec<_> = st
                .issues
                .iter()
                .filter(|((repo, _), _)| repo != super::walled::REPO)
                .map(|((repo, n), d)| real(*n, d, repo, st.projects.projects_of(repo, *n)))
                .collect();
            if hybrid {
                items.extend((0..72).map(|i| made_up_api(i, false)));
            }
            items
        }
        None => return (Vec::new(), query.words.is_empty()),
    };
    if hybrid && rest {
        found.retain(|item| item["pull"] == false);
    }
    found.retain(|item| expr.test(item, hybrid));
    let no_text_terms = query.words.is_empty();
    let sort = order.or(query.sort.as_deref()).unwrap_or(if rest { "updated" } else { "created" });
    let key = |item: &Value| match sort.split('-').next() {
        Some("comments") => format!("{:08}", item["totalCommentsCount"].as_u64().unwrap_or(0)),
        Some("updated") => item["updatedAt"].as_str().unwrap_or_default().to_string(),
        _ => item["createdAt"].as_str().unwrap_or_default().to_string(),
    };
    if hybrid && !no_text_terms {
        found.sort_by_cached_key(|item| {
            let title = item["title"].as_str().unwrap_or_default().to_lowercase();
            let exact = query.words.iter().filter(|w| title.contains(w.as_str())).count();
            (exact, item["createdAt"].as_str().unwrap_or_default().to_string())
        });
        found.reverse();
    } else if sort.split('-').next() == Some("relevance") {
        found.sort_by_cached_key(|item| {
            let title = item["title"].as_str().unwrap_or_default().to_lowercase();
            (query.words.iter().any(|word| title.starts_with(word)), item["totalCommentsCount"].as_u64())
        });
        if !sort.ends_with("-asc") {
            found.reverse();
        }
    } else {
        found.sort_by_key(key);
        if !sort.ends_with("-asc") {
            found.reverse();
        }
    }
    if rest {
        for item in &mut found {
            *item = match item["repo"]
                .as_str()
                .zip(item["number"].as_u64())
                .and_then(|(repo, n)| st.issues.get(&(repo.into(), n)))
            {
                Some(d) => d.issue.clone(),
                None => super::many::rest(item),
            };
        }
    }
    (found, no_text_terms)
}

pub(super) fn rest_search(st: &DemoState, text: &str, sort: Option<&str>, asc: bool) -> Vec<Value> {
    let order = sort.or(asc.then_some("updated")).map(|key| format!("{key}-{}", if asc { "asc" } else { "desc" }));
    search(st, text, order.as_deref(), true, false).0
}

pub(super) fn rest_search_hybrid(st: &DemoState, text: &str) -> (Vec<Value>, bool) {
    search(st, text, None, true, true)
}

pub(super) fn advanced(text: &str) -> bool {
    terms(text).iter().any(|t| matches!(*t, "(" | ")" | "OR"))
}

pub fn handle_graphql(st: &DemoState, query: &str, vars: &Value) -> Option<Value> {
    if query.contains("query PullDetails(") {
        let ids = vars["ids"].as_array().into_iter().flatten().filter_map(Value::as_str);
        let nodes: Vec<_> = ids.map(|id| resolve_node(st, id)).collect();
        return Some(json!({ "data": { "nodes": nodes } }));
    }
    let known = ["query RepoPulls(", "query RepoIssues(", "query PullChecks("];
    if !known.iter().any(|name| query.contains(name)) {
        return None;
    }
    let text = |name: &str| vars[name].as_str().unwrap_or_default();
    let hybrid = query.contains("ISSUE_HYBRID");
    if hybrid && refused_text(text("text")) {
        return Some(json!({ "data": null, "errors": [{ "message": REFUSAL }] }));
    }
    let (found, no_text_terms) = search(st, text("text"), None, false, hybrid);
    let from = text("after").parse().unwrap_or(0).min(found.len());
    let to = (from + PER_PAGE).min(found.len());
    let mut list = json!({
        "issueCount": found.len(),
        "pageInfo": {"hasNextPage": to < found.len(), "endCursor": to.to_string()},
        "nodes": found[from..to],
    });
    if hybrid {
        list["issueSearchType"] = json!(if no_text_terms { "LEXICAL" } else { "SEMANTIC" });
        list["lexicalFallbackReason"] = if no_text_terms { json!(["NO_TEXT_TERMS"]) } else { json!([]) };
    }
    let mut data = json!({ "list": list });
    if vars["first"] == true {
        let repo = format!("{}/{}", text("owner"), text("name"));
        let pinned = everything(st, &repo).into_iter().filter(|i| i["pinned"] == true);
        data["open"] = json!({"issueCount": find(st, text("open")).len()});
        data["closed"] = json!({"issueCount": find(st, text("closed")).len()});
        if let Some(active) = vars["active"].as_str() {
            data["active"] = json!({"issueCount": find(st, active).len()});
        }
        data["repository"] = json!({
            "isInOrganization": text("owner") == "acme",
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
    #[test]
    fn groups_and_operators() {
        let st = super::super::data::build_state();
        let run = |q: &str| numbers(&st, &format!("repo:acme/website {q}"));
        assert_eq!(run("(no:project OR (project:acme/1 AND -project:acme/2))"), [3, 9]);
        assert_eq!(run("no:project OR project:acme/1 project:acme/2"), [7, 9]);
        assert_eq!(run("project:acme/1 no:project OR project:acme/2"), [7, 10]);
        assert!(run("no:project or project:acme/1").is_empty());
        for q in ["(no:project", "no:project)", "-(no:project)", "NOT (no:project)"] {
            assert!(run(q).is_empty(), "{q}");
        }
        assert!(run(&format!("{}no:project{}", "(".repeat(51), ")".repeat(51))).is_empty());
    }

    #[test]
    fn categories_and_active_count() {
        let st = super::super::data::build_state();
        let active = "repo:acme/rocket is:issue is:open (category:started OR category:planned)";
        assert_eq!(numbers(&st, "repo:acme/rocket category:started"), [398, 400]);
        assert_eq!(numbers(&st, "repo:acme/rocket category:planned"), [396]);
        let vars = json!({"owner":"acme", "name":"rocket", "active":active, "first":true});
        let result = handle_graphql(&st, "query RepoIssues(", &vars).unwrap();
        assert_eq!(result["data"]["active"]["issueCount"], 3);
        assert_eq!(result["data"]["repository"]["isInOrganization"], true);
    }

    #[test]
    fn relevance_prefers_title_prefix_then_comments() {
        let st = super::super::data::build_state();
        for sort in ["relevance", "relevance-desc"] {
            let rows = find(&st, &format!("repo:acme/rocket is:issue (Read OR gimbal) sort:{sort}"));
            // The four Read rows have 0, 6, 12 and 5 comments in creation order.
            assert_eq!(rows[0]["number"], 352);
            assert_eq!(rows[1]["number"], 376);
            assert_eq!(rows[3]["number"], 400);
        }
    }

    #[test]
    fn rest_advanced_search() {
        let st = super::super::data::build_state();
        let run = |q: &str| super::super::handle_search(&st, q).1;
        let q = "q=repo:acme/rocket+is:issue+%28category:started+OR+category:planned%29";
        assert_eq!(run(q)["total_count"], 0);
        assert_eq!(run("q=repo:acme/website+no:project+OR+project:acme/1")["total_count"], 0);
        let page = run(&format!("{q}&advanced_search=true&sort=comments&order=asc&page=2&per_page=1"));
        assert_eq!(page["total_count"], 3);
        assert_eq!(page["items"].as_array().unwrap().len(), 1);
        assert_eq!(page["items"][0]["number"], 396);
        let bugs = run("q=is:open+label:bug");
        let bugs = bugs["items"].as_array().unwrap();
        let is_bug = |item: &Value| item["labels"].as_array().unwrap().iter().any(|l| l["name"] == "bug");
        assert!(!bugs.is_empty() && bugs.iter().all(is_bug));
        assert_eq!(run("q=repo:acme/rocket+is:pr+category:started&advanced_search=true")["total_count"], 0);
    }

    #[test]
    fn moonbase_api_pages_and_mixed_groups() {
        let st = super::super::data::build_state();
        let mut issues = Vec::new();
        let mut after: Option<String> = None;
        let mut pages = 0;
        loop {
            let vars = json!({"text": "repo:moonbase/api is:issue is:open", "after": after});
            let list = handle_graphql(&st, "query RepoIssues(", &vars).unwrap()["data"]["list"].clone();
            issues.extend(list["nodes"].as_array().unwrap().iter().cloned());
            pages += 1;
            if list["pageInfo"]["hasNextPage"] != true {
                break;
            }
            after = list["pageInfo"]["endCursor"].as_str().map(String::from);
        }
        assert!(issues.len() >= 60 && pages >= 3);
        assert!(issues.iter().any(|i| i["labels"]["nodes"].as_array().unwrap().len() == 2));
        assert!(issues.iter().any(|i| i["labels"]["nodes"].as_array().unwrap().is_empty()));
        assert!(issues.iter().any(|i| i["assignees"]["nodes"].as_array().unwrap().len() == 2));
        assert!(issues.iter().any(|i| i["assignees"]["nodes"].as_array().unwrap().is_empty()));
        assert!(issues.iter().any(|i| i["milestone"]["dueOn"].is_string()));
        assert!(issues.iter().any(|i| !i["milestone"].is_null() && i["milestone"]["dueOn"].is_null()));
        assert!(issues.iter().any(|i| i["milestone"].is_null()));
        assert!(issues.iter().any(|i| i["updatedAt"] != i["createdAt"]));

        let prs = find(&st, "repo:moonbase/api is:pr is:open");
        assert!(prs.len() >= 30);
        for decision in [json!("APPROVED"), json!("CHANGES_REQUESTED"), json!("REVIEW_REQUIRED"), Value::Null] {
            assert!(prs.iter().any(|p| p["reviewDecision"] == decision), "{decision}");
        }
        assert!(prs.iter().all(|p| p["additions"].is_u64() && p["deletions"].is_u64()));
    }

    #[test]
    fn pull_details_resolves_rest_node_ids_and_unknown_to_null() {
        let st = super::super::data::build_state();
        let rest_prs = super::super::handle_search(&st, "q=repo:moonbase/api+is:pr+is:open").1;
        let api_id = rest_prs["items"][0]["node_id"].as_str().unwrap().to_string();
        let vars = json!({ "ids": ["PR_acme_rocket_42", api_id, "list-399", "NO_SUCH_ID"] });
        let ans = handle_graphql(&st, "query PullDetails(", &vars).unwrap();
        let nodes = ans["data"]["nodes"].as_array().unwrap();
        assert_eq!(nodes.len(), 4);
        assert_eq!(nodes[0]["number"], 42);
        assert_eq!(nodes[0]["additions"], 35);
        assert!(nodes[1]["additions"].is_u64() && nodes[1]["deletions"].is_u64());
        assert_eq!(nodes[2]["number"], 399);
        assert!(nodes[3].is_null());
    }

    #[test]
    fn hybrid_search_synonyms_fallback_and_refusal() {
        let st = super::super::data::build_state();
        let gql = "query RepoIssues( list: search(type: ISSUE_HYBRID,";

        // Synonyms: exact matches come before synonym-only matches.
        let res = handle_graphql(&st, gql, &json!({"text": "repo:moonbase/api is:issue crash"})).unwrap();
        let list = &res["data"]["list"];
        assert_eq!(list["lexicalFallbackReason"], json!([]));
        let titles: Vec<_> = list["nodes"].as_array().unwrap().iter().filter_map(|n| n["title"].as_str()).collect();
        let first_syn = titles.iter().position(|t| !t.to_lowercase().contains("crash")).unwrap();
        assert!(first_syn > 0);
        assert!(titles[..first_syn].iter().all(|t| t.to_lowercase().contains("crash")));
        assert!(titles[first_syn..].iter().any(|t| t.to_lowercase().contains("panic")));
        assert!(titles[first_syn..].iter().any(|t| t.to_lowercase().contains("freeze")));

        // REST hybrid search also finds synonyms with exact first.
        let (status, rest) = super::super::handle_search(&st, "q=repo:moonbase/api+slow&search_type=hybrid");
        assert_eq!(status, 200);
        assert_eq!(rest["lexical_fallback_reason"], json!([]));
        let rest_titles: Vec<_> =
            rest["items"].as_array().unwrap().iter().filter_map(|n| n["title"].as_str()).collect();
        assert!(rest_titles[0].to_lowercase().contains("slow"));
        assert!(rest_titles.iter().any(|t| t.to_lowercase().contains("lag")));

        // Without free words: ordinary results + fallback reason.
        let fb_gql = handle_graphql(&st, gql, &json!({"text": "repo:moonbase/api is:issue is:open"})).unwrap();
        assert_eq!(fb_gql["data"]["list"]["lexicalFallbackReason"], json!(["NO_TEXT_TERMS"]));
        assert!(fb_gql["data"]["list"]["issueCount"].as_u64().unwrap() >= 60);

        let (fb_status, fb_rest) = super::super::handle_search(&st, "q=repo:moonbase/api+is:open&search_type=hybrid");
        assert_eq!(fb_status, 200);
        assert_eq!(fb_rest["lexical_fallback_reason"], json!(["no_text_terms"]));
        assert!(fb_rest["total_count"].as_u64().unwrap() >= 60);

        // Refusal in hybrid, normal answer in ordinary search.
        let ref_gql = handle_graphql(&st, gql, &json!({"text": "repo:moonbase/api is:issue refuse"})).unwrap();
        assert!(ref_gql["data"].is_null());
        assert_eq!(ref_gql["errors"][0]["message"], REFUSAL);
        let ok_gql =
            handle_graphql(&st, "query RepoIssues(", &json!({"text": "repo:moonbase/api is:issue refuse"})).unwrap();
        assert!(ok_gql.get("errors").is_none());

        let (ref_status, ref_rest) = super::super::handle_search(&st, "q=repo:moonbase/api+refuse&search_type=hybrid");
        assert_eq!(ref_status, 422);
        assert_eq!(ref_rest["message"], REFUSAL);
        let (ok_status, _) = super::super::handle_search(&st, "q=repo:moonbase/api+refuse");
        assert_eq!(ok_status, 200);
    }
}
