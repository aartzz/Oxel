//! Issue relationships, linked branches, linked pull requests, and `IssueExtra` GraphQL handlers.

use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

use super::{DemoState, code, data};

pub struct LinkedBranchEntry {
    pub id: String,
    pub issue_id: String,
    pub name: String,
    pub repo: String,
}

pub struct IssueLinks {
    /// `(issue_node_id, blocking_issue_node_id)` pairs.
    pub blocked_by: Vec<(String, String)>,
    /// Extra hidden blockers counted in `totalCount` and surfaced as `null` nodes.
    pub hidden_blocked_by: HashMap<String, usize>,
    /// Symmetric `(issue_a, issue_b)` related pairs.
    pub related: Vec<(String, String)>,
    /// `duplicate_issue_node_id -> canonical_issue_node_id`.
    pub duplicate_of: HashMap<String, String>,
    pub linked_branches: Vec<LinkedBranchEntry>,
    /// `issue_node_id -> Vec<pr_node_id>`.
    pub linked_pulls: HashMap<String, Vec<String>>,
    /// `issue_node_id -> SUBSCRIBED | UNSUBSCRIBED | IGNORED`.
    pub subscriptions: HashMap<String, String>,
}

impl Default for IssueLinks {
    fn default() -> Self {
        Self {
            blocked_by: vec![
                ("I_acme_rocket_38".into(), "I_acme_rocket_39".into()),
                ("I_acme_website_10".into(), "I_acme_rocket_38".into()),
            ],
            hidden_blocked_by: HashMap::from([("I_acme_rocket_38".into(), 1)]),
            related: vec![("I_acme_rocket_38".into(), "I_acme_website_9".into())],
            duplicate_of: HashMap::new(),
            linked_branches: vec![LinkedBranchEntry {
                id: "LB_38".into(),
                issue_id: "I_acme_rocket_38".into(),
                name: "38-telemetry-stalls".into(),
                repo: "acme/rocket".into(),
            }],
            linked_pulls: HashMap::from([("I_acme_rocket_38".into(), vec!["PR_acme_rocket_42".into()])]),
            subscriptions: HashMap::new(),
        }
    }
}

/// Registers initial linked branches in the demo repository branch list.
pub fn install(st: &mut DemoState) {
    let entries: Vec<(String, String)> =
        st.issue_links.linked_branches.iter().map(|b| (b.repo.clone(), b.name.clone())).collect();
    for (repo, name) in entries {
        if st.code.branch(&repo, &name).is_none() {
            let sha = st.code.branch(&repo, "main").map(|b| b.sha.clone()).unwrap_or_else(|| code::SHA_HEAD.into());
            st.code.restore_branch(&repo, name, sha);
        }
    }
}

pub fn handle(st: &mut DemoState, query: &str, vars: &Value) -> Option<(u16, Value)> {
    let input = &vars["input"];
    let done = |name: &str, answer: Value| Some((200, json!({ "data": { name: answer } })));
    let ok = |name: &str| done(name, json!({ "clientMutationId": null }));
    let refused = |message: &str| Some((200, json!({ "data": null, "errors": [{ "message": message }] })));

    if query.contains("IssueExtra") {
        let owner = vars["owner"].as_str().unwrap_or("");
        let name = vars["name"].as_str().unwrap_or("");
        let num = vars["number"].as_u64().unwrap_or(0);
        return Some((200, issue_extra_reply(st, &format!("{owner}/{name}"), num)));
    }
    if query.contains("updateSubscription") {
        let id = input["subscribableId"].as_str().or_else(|| vars["subscribableId"].as_str()).unwrap_or_default();
        let state = input["state"].as_str().or_else(|| vars["state"].as_str()).unwrap_or("SUBSCRIBED");
        if !id.is_empty() {
            st.issue_links.subscriptions.insert(id.to_string(), state.to_string());
            for d in st.issues.values_mut() {
                if let Some(ex) = &mut d.extra
                    && ex.node_id == id
                {
                    ex.subscription = state.to_string();
                }
            }
        }
        return ok("updateSubscription");
    }
    if query.contains("addBlockedBy") {
        let issue_id = input["issueId"].as_str()?;
        let blocking_id = input["blockingIssueId"].as_str()?;
        if issue_id == blocking_id || would_cycle(&st.issue_links.blocked_by, issue_id, blocking_id) {
            return refused("Dependency would create a cycle");
        }
        let pair = (issue_id.to_string(), blocking_id.to_string());
        if !st.issue_links.blocked_by.contains(&pair) {
            st.issue_links.blocked_by.push(pair);
        }
        return ok("addBlockedBy");
    }
    if query.contains("removeBlockedBy") {
        let issue_id = input["issueId"].as_str()?;
        let blocking_id = input["blockingIssueId"].as_str()?;
        st.issue_links.blocked_by.retain(|(a, b)| !(a == issue_id && b == blocking_id));
        return ok("removeBlockedBy");
    }
    if query.contains("addRelatesTo") {
        let issue_id = input["issueId"].as_str()?;
        let related_id = input["relatedIssueId"].as_str()?;
        if issue_id != related_id
            && !st
                .issue_links
                .related
                .iter()
                .any(|(a, b)| (a == issue_id && b == related_id) || (a == related_id && b == issue_id))
        {
            st.issue_links.related.push((issue_id.to_string(), related_id.to_string()));
        }
        return ok("addRelatesTo");
    }
    if query.contains("removeRelatesTo") {
        let issue_id = input["issueId"].as_str()?;
        let related_id = input["relatedIssueId"].as_str()?;
        st.issue_links
            .related
            .retain(|(a, b)| !((a == issue_id && b == related_id) || (a == related_id && b == issue_id)));
        return ok("removeRelatesTo");
    }
    if query.contains("addCloseIssueReferences") {
        let issue_id = input["issueId"].as_str()?;
        let list = st.issue_links.linked_pulls.entry(issue_id.to_string()).or_default();
        for pr_id in input["pullRequestIds"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            if !list.iter().any(|existing| existing == pr_id) {
                list.push(pr_id.to_string());
            }
        }
        return ok("addCloseIssueReferences");
    }
    if query.contains("removeCloseIssueReferences") {
        let issue_id = input["issueId"].as_str()?;
        let drop: Vec<&str> =
            input["pullRequestIds"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        if let Some(list) = st.issue_links.linked_pulls.get_mut(issue_id) {
            list.retain(|existing| !drop.contains(&existing.as_str()));
        }
        return ok("removeCloseIssueReferences");
    }
    if query.contains("closeIssue") {
        let issue_id = input["issueId"].as_str()?;
        let state_reason = input["stateReason"].as_str();
        let dup_id = input["duplicateIssueId"].as_str();
        let rest_reason = if dup_id.is_some() || state_reason == Some("DUPLICATE") {
            "duplicate".to_string()
        } else {
            state_reason.map(|s| s.to_ascii_lowercase()).unwrap_or_else(|| "completed".to_string())
        };
        let now = data::now_iso();
        let ev_closed = st.next_id();
        let ev_dup = st.next_id();
        let actor = st.users.get("demo-1").cloned().unwrap_or_else(|| data::user(1, "mona-dev", "Mona Dev", "User"));
        if let Some(d) = st.issues.values_mut().find(|d| d.issue["node_id"].as_str() == Some(issue_id)) {
            d.issue["state"] = json!("closed");
            d.issue["state_reason"] = json!(rest_reason);
            d.issue["closed_at"] = json!(now);
            d.issue["updated_at"] = json!(now);
            d.issue["closed_by"] = actor.clone();
            d.timeline.push(json!({
                "event": "closed", "id": ev_closed, "actor": actor,
                "state_reason": rest_reason, "created_at": now,
            }));
            if let Some(canonical_id) = dup_id {
                st.issue_links.duplicate_of.insert(issue_id.to_string(), canonical_id.to_string());
                d.timeline.push(json!({
                    "event": "marked_as_duplicate", "id": ev_dup, "actor": actor, "created_at": now,
                }));
            }
        }
        return ok("closeIssue");
    }
    if query.contains("unmarkIssueAsDuplicate") {
        let dup_id = input["duplicateId"].as_str()?;
        st.issue_links.duplicate_of.remove(dup_id);
        let now = data::now_iso();
        let ev_id = st.next_id();
        let actor = st.users.get("demo-1").cloned().unwrap_or_else(|| data::user(1, "mona-dev", "Mona Dev", "User"));
        if let Some(d) = st.issues.values_mut().find(|d| d.issue["node_id"].as_str() == Some(dup_id)) {
            d.timeline.push(json!({
                "event": "unmarked_as_duplicate", "id": ev_id, "actor": actor, "created_at": now,
            }));
        }
        return ok("unmarkIssueAsDuplicate");
    }
    if query.contains("createLinkedBranch") {
        let issue_id = input["issueId"].as_str()?;
        let oid = input["oid"].as_str().unwrap_or(code::SHA_HEAD);
        let name = input["name"].as_str()?;
        let repo_id = input["repositoryId"].as_str().unwrap_or("");
        let repo = repo_for_id(st, repo_id).or_else(|| repo_for_issue(st, issue_id))?;
        let exists = st.code.branch(&repo, name).is_some()
            || st.issue_links.linked_branches.iter().any(|b| b.repo == repo && b.name == name);
        if exists {
            return refused("A ref with that name already exists");
        }
        let id = format!("LB_{}", st.next_id());
        st.issue_links.linked_branches.push(LinkedBranchEntry {
            id: id.clone(),
            issue_id: issue_id.to_string(),
            name: name.to_string(),
            repo: repo.clone(),
        });
        st.code.restore_branch(&repo, name.to_string(), oid.to_string());
        return done("createLinkedBranch", json!({ "linkedBranch": { "id": id, "ref": { "name": name } } }));
    }
    if query.contains("deleteLinkedBranch") {
        let id = input["linkedBranchId"].as_str()?;
        st.issue_links.linked_branches.retain(|b| b.id != id);
        return ok("deleteLinkedBranch");
    }
    None
}

/// True if `blocking_id` is already directly or transitively blocked by `issue_id`.
fn would_cycle(edges: &[(String, String)], issue_id: &str, blocking_id: &str) -> bool {
    let mut visited = HashSet::new();
    let mut stack = vec![blocking_id];
    while let Some(cur) = stack.pop() {
        if !visited.insert(cur) {
            continue;
        }
        for (blocked, blocker) in edges {
            if blocked == cur {
                if blocker == issue_id {
                    return true;
                }
                stack.push(blocker.as_str());
            }
        }
    }
    false
}

fn repo_for_id(st: &DemoState, repo_id: &str) -> Option<String> {
    st.repos.iter().find(|(_, v)| v["node_id"].as_str() == Some(repo_id)).map(|(k, _)| k.clone())
}

fn repo_for_issue(st: &DemoState, issue_id: &str) -> Option<String> {
    st.issues.iter().find(|(_, d)| d.issue["node_id"].as_str() == Some(issue_id)).map(|((r, _), _)| r.clone())
}

fn linked_issue_json(repo: &str, issue: &Value) -> Value {
    let state = if issue["state"] == "closed" { "CLOSED" } else { "OPEN" };
    let reason = issue["state_reason"].as_str().map(|s| s.to_ascii_uppercase());
    json!({
        "id": issue["node_id"],
        "number": issue["number"],
        "title": issue["title"],
        "state": state,
        "stateReason": reason,
        "repository": { "nameWithOwner": repo },
    })
}

fn linked_issue_by_node_id(st: &DemoState, node_id: &str) -> Option<Value> {
    st.issues
        .iter()
        .find(|(_, d)| d.issue["node_id"].as_str() == Some(node_id))
        .map(|((r, _), d)| linked_issue_json(r, &d.issue))
}

fn linked_pull_by_node_id(st: &DemoState, node_id: &str) -> Option<Value> {
    let ((repo, _), d) = st.issues.iter().find(|(_, d)| {
        d.pr.is_some()
            && (d.issue["node_id"].as_str() == Some(node_id) || d.extra.as_ref().is_some_and(|e| e.node_id == node_id))
    })?;
    let pr = d.pr.as_ref()?;
    let state = if pr["merged"] == true {
        "MERGED"
    } else if pr["state"] == "closed" {
        "CLOSED"
    } else {
        "OPEN"
    };
    Some(json!({
        "id": node_id,
        "number": pr["number"],
        "title": pr["title"],
        "state": state,
        "isDraft": pr["draft"].as_bool().unwrap_or(false),
        "repository": { "nameWithOwner": repo },
    }))
}

fn issue_extra_reply(st: &DemoState, repo: &str, num: u64) -> Value {
    let Some(repo_val) = st.repos.get(repo) else {
        return json!({ "data": { "repository": null } });
    };
    let perms = &repo_val["permissions"];
    let is_admin = perms["admin"].as_bool().unwrap_or(false);
    let is_maintain = perms["maintain"].as_bool().unwrap_or(false);
    let is_push = perms["push"].as_bool().unwrap_or(false);
    let is_triage = perms["triage"].as_bool().unwrap_or(false);
    let viewer_permission = if is_admin {
        "ADMIN"
    } else if is_maintain {
        "MAINTAIN"
    } else if is_push {
        "WRITE"
    } else if is_triage {
        "TRIAGE"
    } else {
        "READ"
    };
    let can_write = is_admin || is_maintain || is_push;

    let default_name = repo_val["default_branch"].as_str().unwrap_or("main");
    let default_branch_ref = st
        .code
        .branch(repo, default_name)
        .or_else(|| st.code.branches.get(repo).and_then(|list| list.first()))
        .map(|b| json!({ "name": b.name, "target": { "oid": b.sha } }));

    let issue_val = st.issues.get(&(repo.to_string(), num)).map(|d| {
        let node_id = d.issue["node_id"].as_str().unwrap_or("").to_string();
        let subscription = st
            .issue_links
            .subscriptions
            .get(&node_id)
            .map(String::as_str)
            .or_else(|| d.extra.as_ref().map(|e| e.subscription.as_str()))
            .unwrap_or("SUBSCRIBED");
        let state_reason = d.issue["state_reason"].as_str().map(|s| s.to_ascii_uppercase());

        let parent = d.issue["id"].as_u64().and_then(|id| {
            let parent_key = st.sub_issues.iter().find_map(|(k, kids)| kids.contains(&id).then(|| k.clone()))?;
            let p = st.issues.get(&parent_key)?;
            Some(linked_issue_json(&parent_key.0, &p.issue))
        });

        let duplicate_of = st.issue_links.duplicate_of.get(&node_id).and_then(|cid| linked_issue_by_node_id(st, cid));

        let mut blocked_by_nodes: Vec<Value> = st
            .issue_links
            .blocked_by
            .iter()
            .filter(|(a, _)| a == &node_id)
            .filter_map(|(_, b)| linked_issue_by_node_id(st, b))
            .collect();
        let hidden = st.issue_links.hidden_blocked_by.get(&node_id).copied().unwrap_or(0);
        for _ in 0..hidden {
            blocked_by_nodes.push(Value::Null);
        }
        let blocked_by_total = blocked_by_nodes.len();

        let blocking_nodes: Vec<Value> = st
            .issue_links
            .blocked_by
            .iter()
            .filter(|(_, b)| b == &node_id)
            .filter_map(|(a, _)| linked_issue_by_node_id(st, a))
            .collect();

        let relates_nodes: Vec<Value> = st
            .issue_links
            .related
            .iter()
            .filter_map(|(a, b)| {
                if a == &node_id {
                    linked_issue_by_node_id(st, b)
                } else if b == &node_id {
                    linked_issue_by_node_id(st, a)
                } else {
                    None
                }
            })
            .collect();

        let linked_branches: Vec<Value> = st
            .issue_links
            .linked_branches
            .iter()
            .filter(|b| b.issue_id == node_id)
            .map(|b| {
                json!({
                    "id": b.id,
                    "ref": { "name": b.name, "repository": { "nameWithOwner": b.repo } },
                })
            })
            .collect();

        let linked_pulls: Vec<Value> = st
            .issue_links
            .linked_pulls
            .get(&node_id)
            .into_iter()
            .flatten()
            .filter_map(|pid| linked_pull_by_node_id(st, pid))
            .collect();

        json!({
            "id": node_id,
            "viewerSubscription": subscription,
            "viewerCanDelete": is_admin,
            "viewerCanUpdate": can_write,
            "viewerCanClose": can_write,
            "stateReason": state_reason,
            "parent": parent,
            "duplicateOf": duplicate_of,
            "blockedBy": { "totalCount": blocked_by_total, "nodes": blocked_by_nodes },
            "blocking": { "totalCount": blocking_nodes.len(), "nodes": blocking_nodes },
            "relatesTo": { "totalCount": relates_nodes.len(), "nodes": relates_nodes },
            "linkedBranches": { "nodes": linked_branches },
            "closedByPullRequestsReferences": { "nodes": linked_pulls },
        })
    });

    json!({
        "data": {
            "repository": {
                "id": repo_val["node_id"],
                "viewerPermission": viewer_permission,
                "defaultBranchRef": default_branch_ref,
                "issue": issue_val,
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> DemoState {
        let mut st = data::build_state();
        install(&mut st);
        st
    }

    #[test]
    fn circle_refused() {
        let mut st = state();
        // Self-blocking refused.
        let (status, ans) = handle(
            &mut st,
            "mutation { addBlockedBy(input: $input) { clientMutationId } }",
            &json!({ "input": { "issueId": "I_acme_rocket_38", "blockingIssueId": "I_acme_rocket_38" } }),
        )
        .unwrap();
        assert_eq!(status, 200);
        assert!(ans["data"].is_null());
        assert_eq!(ans["errors"][0]["message"], "Dependency would create a cycle");

        // #38 is already blocked by #39, and #38 blocks website#10; making #39 blocked by website#10 closes a 3-cycle.
        let (status, ans) = handle(
            &mut st,
            "mutation { addBlockedBy(input: $input) { clientMutationId } }",
            &json!({ "input": { "issueId": "I_acme_rocket_39", "blockingIssueId": "I_acme_website_10" } }),
        )
        .unwrap();
        assert_eq!(status, 200);
        assert!(ans["data"].is_null());
        assert_eq!(ans["errors"][0]["message"], "Dependency would create a cycle");
    }

    #[test]
    fn hidden_issue_counted() {
        let mut st = state();
        let (status, ans) =
            handle(&mut st, "query IssueExtra", &json!({ "owner": "acme", "name": "rocket", "number": 38 })).unwrap();
        assert_eq!(status, 200);
        let blocked = &ans["data"]["repository"]["issue"]["blockedBy"];
        let nodes = blocked["nodes"].as_array().unwrap();
        let visible = nodes.iter().filter(|n| !n.is_null()).count();
        assert_eq!(visible, 1);
        assert_eq!(nodes.iter().filter(|n| n.is_null()).count(), 1);
        assert_eq!(blocked["totalCount"], 2);
    }

    #[test]
    fn duplicate_closes() {
        let mut st = state();
        let (status, ans) = handle(
            &mut st,
            "mutation { closeIssue(input: $input) { clientMutationId } }",
            &json!({ "input": {
                "issueId": "I_acme_rocket_38",
                "stateReason": "DUPLICATE",
                "duplicateIssueId": "I_acme_rocket_39",
            } }),
        )
        .unwrap();
        assert_eq!(status, 200);
        assert!(ans["errors"].is_null());

        let d = st.issues.get(&("acme/rocket".into(), 38)).unwrap();
        assert_eq!(d.issue["state"], "closed");
        assert_eq!(d.issue["state_reason"], "duplicate");
        assert!(d.timeline.iter().any(|e| e["event"] == "closed" && e["state_reason"] == "duplicate"));
        assert!(d.timeline.iter().any(|e| e["event"] == "marked_as_duplicate"));

        let (_, extra) =
            handle(&mut st, "query IssueExtra", &json!({ "owner": "acme", "name": "rocket", "number": 38 })).unwrap();
        let issue = &extra["data"]["repository"]["issue"];
        assert_eq!(issue["stateReason"], "DUPLICATE");
        assert_eq!(issue["duplicateOf"]["number"], 39);
    }
}
