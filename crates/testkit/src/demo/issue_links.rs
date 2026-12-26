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
    /// `issue_node_id -> [IssueFieldValue]`.
    pub field_values: HashMap<String, Vec<Value>>,
    /// `issue_node_id -> status id`.
    pub statuses: HashMap<String, String>,
    /// Where transferred issues are now.
    pub moved: HashMap<(String, u64), (String, u64)>,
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
            field_values: HashMap::from([(
                "I_acme_rocket_38".into(),
                vec![
                    json!({
                        "__typename": "IssueFieldSingleSelectValue", "field": { "id": "IF_priority" },
                        "optionId": "IFO_high", "name": "High", "color": "ORANGE",
                    }),
                    json!({ "__typename": "IssueFieldNumberValue", "field": { "id": "IF_effort" }, "number": 5.0 }),
                ],
            )]),
            statuses: HashMap::from([("I_acme_rocket_38".into(), "PS_progress".into())]),
            moved: HashMap::new(),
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
    if query.contains("query IssueFields") {
        let (owner, name) = (vars["owner"].as_str()?, vars["name"].as_str()?);
        let num = vars["number"].as_u64()?;
        return Some((200, issue_fields_reply(st, &format!("{owner}/{name}"), num)));
    }
    if query.contains("setIssueFieldValue") {
        let issue_id = input["issueId"].as_str()?;
        for change in input["issueFields"].as_array()? {
            let id = &change["fieldId"];
            let fields = field_definitions();
            let Some(field) = fields.iter().find(|field| field["id"] == *id) else {
                return refused("Could not resolve to a node with the given field id");
            };
            let option = |id: &Value| field["options"].as_array()?.iter().find(|o| o["id"] == *id).cloned();
            let mut value = json!({ "field": { "id": id } });
            let kind = field["__typename"].as_str()?;
            value["__typename"] = json!(format!("{kind}Value"));
            match kind {
                "IssueFieldText" => value["text"] = change["textValue"].clone(),
                "IssueFieldNumber" => value["number"] = change["numberValue"].clone(),
                "IssueFieldDate" => value["date"] = change["dateValue"].clone(),
                "IssueFieldSingleSelect" => {
                    if let Some(option) = option(&change["singleSelectOptionId"]) {
                        value["optionId"] = option["id"].clone();
                        value["name"] = option["name"].clone();
                        value["color"] = option["color"].clone();
                    }
                }
                _ => {
                    let ids = change["multiSelectOptionIds"].as_array().cloned().unwrap_or_default();
                    value["options"] = ids.iter().filter_map(option).collect();
                }
            }
            let empty = value.as_object()?.values().any(Value::is_null) || value.as_object()?.len() < 3;
            let clear = change["delete"] == true;
            if empty && !clear {
                return refused("The value does not fit the field");
            }
            if *id == "IF_severity" {
                super::projects::set_severity(st, issue_id, change["singleSelectOptionId"].as_str().filter(|_| !clear));
            }
            let values = st.issue_links.field_values.entry(issue_id.into()).or_default();
            values.retain(|value| value["field"]["id"] != *id);
            if !clear {
                values.push(value);
            }
        }
        return ok("setIssueFieldValue");
    }
    if query.contains("setIssueStatus") {
        let (issue_id, status) = (input["issueId"].as_str()?, input["statusId"].as_str()?);
        if !STATUSES.iter().any(|(id, _)| *id == status) {
            return refused("Could not resolve to a node with the given status id");
        }
        st.issue_links.statuses.insert(issue_id.into(), status.into());
        return ok("setIssueStatus");
    }
    if query.contains("deleteIssue(") || query.contains("transferIssue(") {
        let at = st.issues.iter().find(|(_, d)| d.issue["node_id"] == input["issueId"]).map(|(key, _)| key.clone());
        let Some(at) = at else { return refused("Could not resolve to a node with the given issue id") };
        if st.repos.get(&at.0).is_none_or(|repo| repo["permissions"]["push"] != true) {
            return refused("You don't have permission to do this on this issue");
        }
        let to = match query.contains("transferIssue(") {
            true => {
                let Some(to) = repo_for_id(st, input["repositoryId"].as_str()?) else {
                    return refused("Could not resolve to a node with the given repository id");
                };
                if to.split('/').next() != at.0.split('/').next() {
                    return refused("Issues can only be transferred to a repository of the same owner");
                }
                // One that always says no, to look at.
                if to == "moonbase/cli" {
                    return refused("You can't transfer issues to this repository");
                }
                Some(to)
            }
            false => None,
        };
        let mut moved = st.issues.remove(&at)?;
        let kids = st.sub_issues.remove(&at);
        st.inbox_items.remove(&at);
        let Some(to) = to else { return ok("deleteIssue") };
        let next = st
            .issues
            .keys()
            .chain(st.inbox_items.keys())
            .filter(|(repo, _)| *repo == to)
            .map(|(_, n)| n + 1)
            .max()
            .unwrap_or(1);
        let number = next.max(st.next_number.get(&to).copied().unwrap_or(1));
        st.next_number.insert(to.clone(), number + 1);
        moved.issue["number"] = json!(number);
        moved.issue["node_id"] = json!(format!("I_{}_{number}", to.replace('/', "_")));
        moved.issue["html_url"] = json!(format!("https://github.com/{to}/issues/{number}"));
        moved.issue["repository_url"] = json!(format!("https://api.github.com/repos/{to}"));
        moved.issue["milestone"] = Value::Null;
        st.sub_issues.extend(kids.map(|kids| ((to.clone(), number), kids)));
        st.issues.insert((to.clone(), number), moved);
        st.issue_links.moved.insert(at, (to.clone(), number));
        let issue = json!({ "number": number, "repository": { "nameWithOwner": to } });
        return done("transferIssue", json!({ "issue": issue }));
    }
    if query.contains("reprioritizeSubIssue") {
        let number_of = |id: &Value| {
            let issue = st.issues.values().find(|d| d.issue["node_id"] == *id)?;
            issue.issue["id"].as_u64()
        };
        let above =
            st.issues.iter().find(|(_, d)| d.issue["node_id"] == input["issueId"]).map(|(key, _)| key.clone())?;
        let (child, after) = (number_of(&input["subIssueId"]), input["afterId"].is_string());
        let next_to = number_of(&input[if after { "afterId" } else { "beforeId" }]);
        let kids = st.sub_issues.entry(above).or_default();
        let (Some(child), Some(next_to)) = (child, next_to) else { return refused("Sub-issue not found") };
        if child == next_to || !kids.contains(&child) || !kids.contains(&next_to) {
            return refused("Sub-issue not found");
        }
        kids.retain(|id| *id != child);
        let at = kids.iter().position(|id| *id == next_to)? + usize::from(after);
        kids.insert(at, child);
        return ok("reprioritizeSubIssue");
    }
    // Pull requests and discussions keep theirs elsewhere.
    let of_issue = |id: &str| st.issues.values().any(|d| d.pr.is_none() && d.issue["node_id"] == id);
    if query.contains("updateSubscription") && input["subscribableId"].as_str().is_some_and(of_issue) {
        let (id, state) = (input["subscribableId"].as_str()?, input["state"].as_str()?);
        st.issue_links.subscriptions.insert(id.into(), state.into());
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
const STATUSES: [(&str, &str); 4] =
    [("PS_triage", "Triage"), ("PS_ready", "Ready"), ("PS_progress", "In progress"), ("PS_review", "In review")];

/// The organization acme has one of each kind.
fn field_definitions() -> Vec<Value> {
    let option = |(id, name, color): (&str, &str, &str)| json!({ "id": id, "name": name, "color": color });
    let priorities =
        [("IFO_urgent", "Urgent", "RED"), ("IFO_high", "High", "ORANGE"), ("IFO_low", "Low", "GREEN")].map(option);
    let parts = [("IFO_engine", "Engine", "BLUE"), ("IFO_avionics", "Avionics", "PURPLE")].map(option);
    vec![
        json!({ "__typename": "IssueFieldSingleSelect", "id": "IF_priority", "name": "Priority", "options": priorities }),
        json!({ "__typename": "IssueFieldNumber", "id": "IF_effort", "name": "Effort" }),
        json!({ "__typename": "IssueFieldDate", "id": "IF_target", "name": "Target date" }),
        json!({ "__typename": "IssueFieldText", "id": "IF_customer", "name": "Customer" }),
        json!({ "__typename": "IssueFieldMultiSelect", "id": "IF_parts", "name": "Parts", "options": parts }),
        severity(),
    ]
}

/// The field that acme's project 1 shows too.
pub fn severity() -> Value {
    let options = [("IFO_OPT_SEV_HIGH", "High", "RED"), ("IFO_OPT_SEV_LOW", "Low", "GRAY")];
    let options = options.map(|(id, name, color)| json!({ "id": id, "name": name, "color": color }));
    json!({ "__typename": "IssueFieldSingleSelect", "id": "IF_severity", "name": "Severity", "options": options })
}

fn issue_fields_reply(st: &DemoState, repo: &str, num: u64) -> Value {
    let Some(repo_val) = st.repos.get(repo) else { return json!({ "data": { "repository": null } }) };
    let ours = repo.starts_with("acme/");
    let may = repo_val["permissions"]["push"] == true || repo_val["permissions"]["triage"] == true;
    let status = |id: &str, name: &str| json!({ "id": id, "name": name });
    let issue = st.issues.get(&(repo.to_string(), num)).filter(|d| d.pr.is_none()).map(|d| {
        let id = d.issue["node_id"].as_str().unwrap_or_default();
        let set = st.issue_links.statuses.get(id).filter(|_| ours);
        let set = set.and_then(|set| STATUSES.iter().find(|(id, _)| id == set));
        json!({
            "viewerCanSetFields": may, "viewerCanSetStatus": may,
            "status": set.map(|(id, name)| status(id, name)),
            "issueFieldValues": { "nodes": st.issue_links.field_values.get(id).cloned().unwrap_or_default() },
        })
    });
    let statuses: Vec<_> = STATUSES.iter().filter(|_| ours).map(|(id, name)| status(id, name)).collect();
    json!({ "data": { "repository": {
        "issueFields": { "nodes": if ours { field_definitions() } else { vec![] } },
        "planningStatuses": { "nodes": statuses },
        "issue": issue,
    } } })
}

/// How many open issues block this one.
pub fn open_blockers(st: &DemoState, issue_id: &str) -> usize {
    let blockers = st.issue_links.blocked_by.iter().filter(|(issue, _)| issue == issue_id);
    blockers
        .filter(|(_, by)| st.issues.values().any(|d| d.issue["node_id"] == *by && d.issue["state"] == "open"))
        .count()
}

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
            // Only admins may on GitHub. The demo needs an issue to try it with.
            "viewerCanDelete": is_admin || is_push,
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
