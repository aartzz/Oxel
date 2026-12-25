//! Repository labels and milestones shared by issues and pull requests.

use std::collections::HashMap;

use serde_json::{Value, json};

use super::{DemoState, Recorded, data, pct_decode_lossy, query_map};

pub(super) fn seed(st: &mut DemoState) {
    let repo = "acme/rocket";
    let labels = st.labels.get_mut(repo).unwrap();
    for (name, color, description) in [
        ("good first issue", "7057ff", "A good place to start"),
        ("help wanted", "008672", "Extra help is welcome"),
        ("🚀 launch", "5319e7", "Launch readiness"),
        ("area/ui", "006b75", "Flight display"),
        ("question?", "d4c5f9", "Needs an answer"),
    ] {
        labels.push(json!({ "node_id":format!("L_{name}"), "name":name, "color":color, "description":description }));
    }
    let list = st.milestones.get_mut(repo).unwrap();
    list[0]["due_on"] = json!(data::days_ago(3));
    for (number, title, state) in [(7, "Flight checks", "open"), (8, "v2.4", "closed"), (9, "v2.3", "closed")] {
        let due = if state == "open" { data::now_iso() } else { data::days_ago(7) };
        list.push(json!({
            "number": number, "title": title, "state": state, "open_issues": 0, "closed_issues": 5, "due_on": due
        }));
    }
    for (repo, list) in &mut st.milestones {
        for m in list {
            let n = m["number"].as_u64().unwrap();
            m["description"] = json!(format!("Flight plan for {}", m["title"].as_str().unwrap()));
            m["html_url"] = json!(format!("https://github.com/{repo}/milestone/{n}"));
            m["created_at"] = json!(data::ago(2592000));
            m["updated_at"] = json!(data::ago(3600));
            m["closed_at"] = if m["state"] == "closed" { m["updated_at"].clone() } else { Value::Null };
        }
    }
    st.issues.get_mut(&(repo.into(), 38)).unwrap().issue["milestone"] = st.milestones[repo][0].clone();
}

fn writable(repo: &Value) -> bool {
    repo["archived"] != true && repo["permissions"]["push"] != false
}

pub(super) fn handle(st: &mut DemoState, rec: &Recorded, parts: &[&str], query: &str) -> Option<(u16, Value)> {
    let ["repos", owner, name, kind, tail @ ..] = parts else { return None };
    if !matches!(*kind, "labels" | "milestones") || tail.len() > 1 {
        return None;
    }
    let repo = format!("{owner}/{name}");
    let missing = (404, json!({"message":"Not Found"}));
    let Some(info) = st.repos.get(&repo) else { return Some(missing) };
    let method = rec.method.as_str();
    if method != "GET" && !writable(info) {
        return Some((403, json!({"message":"Write access required"})));
    }
    let label = *kind == "labels";
    let (resource, field) = if label { ("Label", "name") } else { ("Milestone", "title") };
    let list = if label { &mut st.labels } else { &mut st.milestones }.entry(repo.clone()).or_default();
    let same = |a: &str, b: &str| if label { a.to_lowercase() == b.to_lowercase() } else { a == b };
    let at = if let Some(id) = tail.first() {
        let id = pct_decode_lossy(id);
        let Some(i) = list.iter().position(|v| {
            if label {
                same(v["name"].as_str().unwrap_or_default(), &id)
            } else {
                v["number"].as_u64() == id.parse().ok()
            }
        }) else {
            return Some(missing);
        };
        Some(i)
    } else {
        None
    };
    if method == "GET" {
        if let Some(i) = at {
            return Some((200, list[i].clone()));
        }
        let params = query_map(query);
        let state = params.get("state").map_or("open", String::as_str);
        return Some((
            200,
            Value::Array(list.iter().filter(|m| label || state == "all" || m["state"] == state).cloned().collect()),
        ));
    }
    let body: Value = serde_json::from_str(&rec.body).unwrap_or_default();
    let now = data::now_iso();
    let mut item = match (method, at) {
        ("PATCH" | "DELETE", Some(i)) => list[i].clone(),
        ("POST", None) if label => json!({"description":null,"color":"ffffff"}),
        ("POST", None) => {
            let number = list.iter().filter_map(|m| m["number"].as_u64()).max().unwrap_or_default() + 1;
            json!({
                "number": number, "state": "open", "created_at": now, "closed_at": null, "description": null,
                "due_on": null, "open_issues": 0, "closed_issues": 0,
                "html_url": format!("https://github.com/{repo}/milestone/{number}")
            })
        }
        _ => return Some(missing),
    };
    let old = item[if label { "name" } else { "number" }].clone();
    let delete = method == "DELETE";
    if delete {
        list.remove(at?);
    } else {
        let key = if label && at.is_some() { "new_name" } else { field };
        if let Some(title) = body[key].as_str() {
            if list.iter().enumerate().any(|(i, v)| Some(i) != at && same(v[field].as_str().unwrap_or_default(), title))
            {
                return Some((
                    422,
                    json!({"message":"Validation Failed","errors":[{"resource":resource,"code":"already_exists","field":field}]}),
                ));
            }
            item[field] = json!(title);
        }
        if item[field].as_str().is_none_or(str::is_empty) {
            return Some((422, json!({"message":"Validation Failed"})));
        }
        for key in if label { &["description", "color"][..] } else { &["description", "state", "due_on"][..] } {
            if let Some(v) = body.get(*key) {
                item[*key] = v.clone()
            }
        }
        if !label {
            item["updated_at"] = json!(now);
            if body.get("state").is_some() {
                item["closed_at"] = if body["state"] == "closed" { json!(now) } else { Value::Null }
            }
        }
        if let Some(i) = at {
            list[i] = item.clone()
        } else {
            list.push(item.clone());
            return Some((201, item));
        }
    }
    for ((r, _), issue) in &mut st.issues {
        if r != &repo {
            continue;
        }
        for doc in std::iter::once(&mut issue.issue).chain(issue.pr.iter_mut()) {
            if label {
                if let Some(labels) = doc["labels"].as_array_mut() {
                    labels.retain_mut(|l| {
                        if l["name"] != old {
                            return true;
                        }
                        *l = item.clone();
                        !delete
                    });
                }
            } else if doc["milestone"]["number"] == old {
                doc["milestone"] = if delete { Value::Null } else { item.clone() };
            }
        }
    }
    Some(if delete { (204, Value::Null) } else { (200, item) })
}

// The extra rows made by lists have no issue of their own. Their labels keep the original node ids.
pub(super) fn follow(st: &DemoState, mut answer: Value) -> Value {
    let repo = "acme/rocket";
    let Some(rows) = answer["data"]["list"]["nodes"].as_array_mut() else { return answer };
    let Some(labels) = st.labels.get(repo) else { return answer };
    for row in rows.iter_mut().filter(|row| row.get("repo").is_none()) {
        if let Some(nodes) = row["labels"]["nodes"].as_array_mut() {
            nodes.retain_mut(|node| {
                let id = format!("L_{}", node["name"].as_str().unwrap_or_default());
                let Some(label) = labels.iter().find(|l| l["node_id"] == id) else { return false };
                node["name"] = label["name"].clone();
                node["color"] = label["color"].clone();
                true
            });
        }
        if let Some(number) = row["milestone"]["number"].as_u64() {
            row["milestone"] = st
                .milestones
                .get(repo)
                .into_iter()
                .flatten()
                .find(|m| m["number"] == number)
                .map(|m| json!({"number": m["number"], "title": m["title"], "dueOn": m["due_on"]}))
                .unwrap_or_default();
        }
    }
    answer
}

fn usage(st: &DemoState, repo: &str) -> HashMap<String, [usize; 4]> {
    let mut counts = HashMap::new();
    let mut vars = json!({"text":format!("repo:{repo}")});
    while let Some(answer) = super::lists::handle_graphql(st, "query RepoIssues(", &vars) {
        let answer = follow(st, answer);
        let page = &answer["data"]["list"];
        for row in page["nodes"].as_array().into_iter().flatten() {
            let i = usize::from(row["pull"] == true);
            for label in row["labels"]["nodes"].as_array().into_iter().flatten() {
                let Some(name) = label["name"].as_str() else { continue };
                let entry = counts.entry(name.to_string()).or_insert([0; 4]);
                entry[i + 2] += 1;
                if row["state"] == "OPEN" {
                    entry[i] += 1;
                }
            }
        }
        if page["pageInfo"]["hasNextPage"] != true {
            break;
        }
        vars["after"] = page["pageInfo"]["endCursor"].clone();
    }
    counts
}

pub(super) fn graphql(st: &DemoState, query: &str, vars: &Value) -> Option<Value> {
    if !query.contains("allPulls: pullRequests") {
        return None;
    }
    let repo = format!("{}/{}", vars["owner"].as_str()?, vars["name"].as_str()?);
    let Some(info) = st.repos.get(&repo) else { return Some(json!({"data":{"repository":null}})) };
    let mut labels = st.labels.get(&repo).cloned().unwrap_or_default();
    labels.sort_by_cached_key(|l| l["name"].as_str().unwrap_or_default().to_lowercase());
    let start = vars["after"].as_str().and_then(|v| v.parse::<usize>().ok()).unwrap_or_default().min(labels.len());
    let end = (start + 100).min(labels.len());
    let usage = usage(st, &repo);
    for label in &mut labels[start..end] {
        let counts = usage.get(label["name"].as_str().unwrap_or_default()).copied().unwrap_or_default();
        for (key, count) in ["issues", "pullRequests", "allIssues", "allPulls"].into_iter().zip(counts) {
            label[key] = json!({"totalCount":count});
        }
    }
    Some(json!({"data":{"repository":{
        "viewerPermission": if writable(info) {"WRITE"} else {"READ"},
        "isArchived": info["archived"]==true,
        "labels": {
            "totalCount": labels.len(), "nodes": &labels[start..end],
            "pageInfo": {"endCursor":end.to_string(), "hasNextPage":end<labels.len()}
        }
    }}}))
}

#[cfg(test)]
mod tests {
    use super::super::{activity, handle_request, repos};
    use super::*;
    use std::sync::Mutex;

    fn demo() -> impl Fn(&str, &str, Value) -> (u16, Value) {
        let mut st = data::build_state();
        repos::add_repos(&mut st);
        seed(&mut st);
        let (st, act) = (Mutex::new(st), Mutex::new(activity::build_activity()));
        move |method, path, body| {
            handle_request(
                &st,
                &act,
                &Recorded {
                    method: method.into(),
                    path: path.into(),
                    body: body.to_string(),
                    authorization: Some("Bearer demo-1".into()),
                    accept: None,
                    if_none_match: None,
                    status: 0,
                },
            )
            .unwrap()
        }
    }

    #[test]
    fn labels_follow_renames_and_deletions() {
        let send = demo();
        let at = "/repos/acme/rocket/labels/bug";
        let encoded = "/repos/acme/rocket/labels/test%2F%3F%20%F0%9F%9A%80";
        let name = "test/? 🚀";
        assert_eq!(send("PATCH", at, json!({"new_name":"GUIDANCE"})).0, 422);
        assert_eq!(send("PATCH", at, json!({"new_name":name})).0, 200);
        assert_eq!(send("GET", encoded, Value::Null).1["name"], name);
        assert_eq!(send("GET", at, Value::Null).0, 404);
        let paths = ["/repos/acme/rocket/issues/38", "/repos/acme/rocket/pulls/40"];
        for path in paths {
            assert_eq!(send("GET", path, Value::Null).1["labels"][0]["name"], name)
        }
        assert_eq!(send("DELETE", encoded, Value::Null).0, 204);
        for path in paths {
            assert_ne!(send("GET", path, Value::Null).1["labels"][0]["name"], name)
        }
        assert_eq!(send("POST", "/repos/linus-k/orbit/labels", json!({"name":"bug"})).0, 403);
    }

    #[test]
    fn milestones_have_both_states_and_follow_the_issue() {
        let send = demo();
        let at = "/repos/acme/rocket/milestones";
        for (state, n) in [("open", 3), ("closed", 2), ("all", 5)] {
            assert_eq!(send("GET", &format!("{at}?state={state}"), Value::Null).1.as_array().unwrap().len(), n);
        }
        assert_eq!(send("POST", at, json!({"title":"v2.5"})).1["errors"][0]["field"], "title");
        let one = "/repos/acme/rocket/milestones/5";
        let issue = "/repos/acme/rocket/issues/38";
        assert_eq!(send("PATCH", one, json!({"state":"closed","title":"Flight"})).0, 200);
        assert!(send("GET", one, Value::Null).1["closed_at"].is_string());
        assert_eq!(send("GET", issue, Value::Null).1["milestone"]["title"], "Flight");
        assert_eq!(send("DELETE", one, Value::Null).0, 204);
        assert!(send("GET", issue, Value::Null).1["milestone"].is_null());
    }

    #[test]
    fn graph_pages_have_one_hundred_labels() {
        let send = demo();
        for i in 0..100 {
            assert_eq!(send("POST", "/repos/acme/rocket/labels", json!({"name":format!("Area {i}")})).0, 201);
        }
        let page = |after: Value| {
            let body =
                json!({"query":"allPulls: pullRequests","variables":{"owner":"acme","name":"rocket","after":after}});
            send("POST", "/graphql", body).1["data"]["repository"]["labels"].clone()
        };
        let first = page(Value::Null);
        assert_eq!(first["nodes"].as_array().unwrap().len(), 100);
        assert_eq!(first["pageInfo"]["hasNextPage"], true);
        let last = page(first["pageInfo"]["endCursor"].clone());
        assert_eq!(last["pageInfo"]["hasNextPage"], false);
        assert_eq!(last["nodes"].as_array().unwrap().len() + 100, first["totalCount"].as_u64().unwrap() as usize);
    }
}
