//! Changes to the extra rows in the demo lists.

use serde_json::{Value, json};

use super::{DemoState, lists, lookup_label, lookup_person, pct_decode_lossy};

const REPO: &str = "acme/rocket";

pub(super) fn item(st: &DemoState, number: u64) -> Value {
    st.inbox_items
        .get(&(REPO.into(), number))
        .cloned()
        .unwrap_or_else(|| lists::made_up((400 - number) as usize / 2, number % 2 == 1))
}

fn refused() -> (u16, Value) {
    (403, json!({"message":"Only the owner of this issue may change it"}))
}

pub(super) fn subscribe(st: &mut DemoState, n: u64, vars: &Value) -> Option<(u16, Value)> {
    if !(317..=400).contains(&n) {
        return None;
    }
    if n == 370 {
        return Some(refused());
    }
    let mut row = item(st, n);
    row["viewerSubscription"] = json!(super::var_str(vars, "state")?);
    st.inbox_items.insert((REPO.into(), n), row);
    Some((200, json!({"data":{"updateSubscription":{"clientMutationId":null}}})))
}

pub(super) fn rest(row: &Value) -> Value {
    let repo = row["repo"].as_str().unwrap_or(REPO);
    let number = &row["number"];
    let state = if row["state"] == "OPEN" { "open" } else { "closed" };
    let node_id = row["id"].as_str().map(String::from).unwrap_or_else(|| format!("list-{number}"));
    let mut issue = json!({
        "id":number,"node_id":node_id,"number":number,"title":row["title"],
        "state":state,"state_reason":row["stateReason"].as_str().map(str::to_lowercase),
        "milestone":row["milestone"],"user":row["author"],"body":row["body"],
        "labels":row["labels"]["nodes"],"assignees":row["assignees"]["nodes"],
        "created_at":row["createdAt"],"updated_at":row["updatedAt"],"closed_at":row["closedAt"],
        "comments":row["totalCommentsCount"],"draft":row["isDraft"],
        "repository_url":format!("https://api.github.com/repos/{repo}"),
        "html_url":format!("https://github.com/{repo}/issues/{number}")
    });
    if row["pull"] == true {
        issue["pull_request"] = json!({"merged_at":row["mergedAt"]});
    }
    issue
}

fn change(st: &DemoState, repo: &str, values: &mut Value, field: &str, method: &str, names: &Value) -> Option<()> {
    let list = values.as_array_mut()?;
    for name in names.as_array()?.iter().filter_map(Value::as_str) {
        let matches = |v: &Value| v[field].as_str().is_some_and(|s| s.eq_ignore_ascii_case(name));
        if method == "DELETE" {
            list.retain(|v| !matches(v));
        } else if !list.iter().any(matches) {
            list.push(if field == "name" { lookup_label(st, repo, name) } else { lookup_person(st, repo, name) });
        }
    }
    Some(())
}

pub(super) fn handle(st: &mut DemoState, method: &str, path: &[&str], body: &str) -> Option<(u16, Value)> {
    let ["repos", owner, name, "issues", number, tail @ ..] = path else { return None };
    let repo = format!("{owner}/{name}");
    let n = number.parse::<u64>().ok()?;
    let extra = repo.eq_ignore_ascii_case(REPO) && (317..=400).contains(&n);
    if extra && n == 370 && method != "GET" {
        return Some(refused());
    }
    let data: Value = serde_json::from_str(body).unwrap_or_default();
    let labels = match (method, tail) {
        ("POST", ["labels"]) => Some(data["labels"].clone()),
        ("DELETE", ["labels", label]) => Some(json!([pct_decode_lossy(label)])),
        _ => None,
    };
    if !extra {
        let names = labels?;
        let key = (repo.clone(), n);
        let mut list = st.issues.get(&key)?.issue["labels"].clone();
        change(st, &repo, &mut list, "name", method, &names)?;
        let d = st.issues.get_mut(&key)?;
        d.issue["labels"] = list.clone();
        if let Some(pr) = &mut d.pr {
            pr["labels"] = list;
        }
        return Some((200, d.issue.clone()));
    }
    let mut row = item(st, n);
    match (method, tail) {
        ("GET", []) => return Some((200, rest(&row))),
        ("PATCH", []) => {
            if let Some(state) = data["state"].as_str() {
                row["state"] = json!(state.to_uppercase());
                row["closedAt"] = json!((state == "closed").then(super::data::now_iso));
                row["stateReason"] = Value::Null;
            }
            if let Some(reason) = data.get("state_reason") {
                row["stateReason"] = json!(reason.as_str().map(str::to_uppercase));
            }
            if let Some(to) = data.get("milestone") {
                row["milestone"] = st
                    .milestones
                    .get(REPO)
                    .and_then(|all| all.iter().find(|m| m["number"] == *to))
                    .cloned()
                    .unwrap_or_default();
            }
        }
        ("POST" | "DELETE", ["assignees"]) => {
            change(st, REPO, &mut row["assignees"]["nodes"], "login", method, &data["assignees"])?
        }
        _ => change(st, REPO, &mut row["labels"]["nodes"], "name", method, &labels?)?,
    }
    let answer = rest(&row);
    st.inbox_items.insert((REPO.into(), n), row);
    Some((200, answer))
}

#[test]
fn changes_survive_reads_and_recount_the_list() {
    let mut st = super::data::build_state();
    let before = lists::open_count(&st, REPO, false);
    let mut send = |method: &str, n: &str, tail: &[&str], body: Value| {
        let mut path = vec!["repos", "acme", "rocket", "issues", n];
        path.extend_from_slice(tail);
        handle(&mut st, method, &path, &body.to_string()).unwrap()
    };
    assert_eq!(send("PATCH", "370", &[], json!({"state":"closed"})).0, 403);
    for n in ["400", "399", "42"] {
        let add = send("POST", n, &["labels"], json!({"labels":["new tag"]})).1;
        assert!(add["labels"].as_array().unwrap().iter().any(|l| l["name"] == "new tag"));
        let del = send("DELETE", n, &["labels", "new%20tag"], Value::Null).1;
        assert!(del["labels"].as_array().unwrap().iter().all(|l| l["name"] != "new tag"));
    }
    for method in ["POST", "DELETE"] {
        let result = send(method, "400", &["assignees"], json!({"assignees":["ada"]})).1;
        assert_eq!(result["assignees"].as_array().unwrap().len(), usize::from(method == "POST"));
    }
    send("PATCH", "400", &[], json!({"state":"closed","state_reason":"completed","milestone":5}));
    let read = send("GET", "400", &[], Value::Null).1;
    assert_eq!(read["state_reason"], "completed");
    assert_eq!(read["milestone"]["number"], 5);
    assert_eq!(lists::open_count(&st, REPO, false), before - 1);
    assert_eq!(subscribe(&mut st, 370, &Value::Null).unwrap().0, 403);
    let request = json!({"query":"mutation { updateSubscription }",
        "variables":{"input":{"subscribableId":"list-400","state":"SUBSCRIBED"}}});
    assert_eq!(super::handle_graphql(&mut st, &request.to_string(), &Value::Null).unwrap().0, 200);
    assert_eq!(item(&st, 400)["viewerSubscription"], "SUBSCRIBED");
}
