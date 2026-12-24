//! Demo rulesets, their versions, what was checked, and the older branch protection.

use std::collections::HashMap;

use serde_json::{Value, json};

use super::DemoState;
use super::settings::{check_admin, check_repo, from_now_iso, validation_error};

const READ_ONLY: [&str; 8] =
    ["id", "node_id", "source", "source_type", "_links", "created_at", "updated_at", "current_user_can_bypass"];

/// One the user can only read, and one they administer.
const SEEDED: [&str; 2] = ["acme/rocket", "mona-dev/website"];

#[derive(Default)]
pub struct DemoRules {
    rulesets: HashMap<String, Vec<Value>>,
    /// The states of a ruleset, oldest first.
    versions: HashMap<(String, u64), Vec<Value>>,
    protections: HashMap<String, Vec<Value>>,
    /// How often something was saved, so that each `updated_at` is another.
    saves: u64,
}

fn seeds(repo: &str) -> Vec<Value> {
    if repo == "acme/website" {
        // Its merge box says "blocked", and has a queue.
        return vec![json!({ "id": 110, "name": "Merge queue", "target": "branch", "enforcement": "active",
            "source_type": "Repository", "source": repo, "node_id": "RRS_110", "bypass_actors": [],
            "created_at": "2026-10-02T08:00:00Z", "updated_at": "2026-10-02T08:00:00Z",
            "conditions": { "ref_name": { "include": ["~DEFAULT_BRANCH"], "exclude": [] } },
            "rules": [
                { "type": "pull_request", "parameters": { "required_approving_review_count": 1 } },
                { "type": "merge_queue", "parameters": { "merge_method": "SQUASH" } },
            ] })];
    }
    if !SEEDED.contains(&repo) {
        return vec![];
    }
    let of_org = repo.starts_with("acme/");
    let admins = json!([{ "actor_id": 5, "actor_type": "RepositoryRole", "bypass_mode": "always" }]);
    let mut all = vec![
        json!({ "id": 101, "name": "Protect main", "target": "branch", "enforcement": "active",
            "source_type": "Repository", "source": repo, "node_id": "RRS_101", "bypass_actors": admins,
            "created_at": "2026-10-02T08:00:00Z", "updated_at": "2026-11-20T10:30:00Z",
            "conditions": { "ref_name": { "include": ["~DEFAULT_BRANCH", "refs/heads/release/**/*"], "exclude": [] } },
            "rules": [
                { "type": "deletion" },
                { "type": "non_fast_forward" },
                { "type": "pull_request", "parameters": { "required_approving_review_count": 2,
                  "dismiss_stale_reviews_on_push": true, "require_code_owner_review": true,
                  "require_last_push_approval": false, "required_review_thread_resolution": true,
                  "allowed_merge_methods": ["squash", "rebase"] } },
                { "type": "required_status_checks", "parameters": {
                  "strict_required_status_checks_policy": true, "do_not_enforce_on_create": false,
                  "required_status_checks": [{ "context": "test", "integration_id": 15368 }, { "context": "lint" }] } },
                { "type": "launch_window", "parameters": { "opens": "06:00", "crew": ["mona", "ada"] } },
            ] }),
        json!({ "id": 102, "name": "Version tags", "target": "tag", "enforcement": if of_org { "evaluate" } else { "disabled" },
            "source_type": "Repository", "source": repo, "node_id": "RRS_102", "bypass_actors": [],
            "created_at": "2026-11-01T08:00:00Z", "updated_at": "2026-11-01T08:00:00Z",
            "conditions": { "ref_name": { "include": ["refs/tags/v*"], "exclude": [] } },
            "rules": [{ "type": "deletion" }, { "type": "update" }] }),
        json!({ "id": 9001, "name": "Signed commits everywhere", "target": "branch", "enforcement": "active",
            "source_type": "Organization", "source": "acme", "node_id": "RRS_9001",
            "created_at": "2026-06-01T08:00:00Z", "updated_at": "2026-06-01T08:00:00Z",
            "conditions": { "ref_name": { "include": ["~DEFAULT_BRANCH"], "exclude": [] } },
            "rules": [{ "type": "required_signatures" }] }),
    ];
    if !of_org {
        all.pop();
    }
    all
}

fn old_seeds(repo: &str) -> Vec<Value> {
    if !SEEDED.contains(&repo) {
        return vec![];
    }
    vec![json!({ "id": format!("BPR_{repo}"), "pattern": "hotfix/*",
        "matchingRefs": { "totalCount": 1, "nodes": [{ "name": "hotfix/nozzle" }] },
        "requiresApprovingReviews": true, "requiredApprovingReviewCount": 1, "dismissesStaleReviews": false,
        "requiresCodeOwnerReviews": false, "requireLastPushApproval": false, "requiresConversationResolution": true,
        "requiresStatusChecks": true, "requiresStrictStatusChecks": false, "requiredStatusCheckContexts": ["test"],
        "requiresCommitSignatures": false, "requiresLinearHistory": true, "requiresDeployments": false,
        "requiredDeploymentEnvironments": [], "lockBranch": false, "lockAllowsFetchAndMerge": false,
        "isAdminEnforced": false, "restrictsPushes": false, "blocksCreations": false,
        "allowsForcePushes": false, "allowsDeletions": false })]
}

fn suites() -> Value {
    let suite = |id: u64, who: &str, on: &str, result: &str, evaluated: &str, at: &str| {
        json!({ "id": id, "actor_id": id, "actor_name": who, "ref": on, "result": result,
            "evaluation_result": evaluated, "pushed_at": at, "repository_name": "rocket",
            "before_sha": "1111111111111111111111111111111111111111",
            "after_sha": "2222222222222222222222222222222222222222" })
    };
    json!([
        suite(21, "ada", "refs/tags/v2.1.0", "pass", "fail", "2026-12-23T15:12:00Z"),
        suite(20, "linus", "refs/heads/main", "fail", "fail", "2026-12-23T09:40:00Z"),
        suite(19, "mona-dev", "refs/heads/main", "bypass", "pass", "2026-12-22T18:05:00Z"),
        suite(18, "ada", "refs/heads/main", "pass", "pass", "2026-12-22T11:00:00Z"),
    ])
}

impl DemoRules {
    fn of(&mut self, repo: &str) -> &mut Vec<Value> {
        self.rulesets.entry(repo.into()).or_insert_with(|| seeds(repo))
    }

    fn old(&mut self, repo: &str) -> &mut Vec<Value> {
        self.protections.entry(repo.into()).or_insert_with(|| old_seeds(repo))
    }

    fn versions(&mut self, ruleset: &Value) -> &mut Vec<Value> {
        let id = ruleset["id"].as_u64().unwrap_or(0);
        self.versions.entry((ruleset["source"].to_string(), id)).or_insert_with(|| {
            let mut first = ruleset.clone();
            if id == 101 {
                first["rules"][2]["parameters"]["required_approving_review_count"] = json!(1);
                first["name"] = json!("Main");
                first["updated_at"] = json!("2026-10-02T08:00:00Z");
                return vec![first, ruleset.clone()];
            }
            vec![first]
        })
    }

    fn stamp(&mut self) -> String {
        self.saves += 1;
        from_now_iso(self.saves)
    }
}

fn catches(pattern: &str, branch: &str) -> bool {
    match pattern {
        "~ALL" => true,
        "~DEFAULT_BRANCH" => branch == "main",
        other => {
            let own = other.trim_start_matches("refs/heads/");
            own.split_once('*').map_or(own == branch, |(start, _)| branch.starts_with(start))
        }
    }
}

fn rules_of_branch(all: &[Value], branch: &str) -> Value {
    let mut rules = vec![];
    for set in all.iter().filter(|set| set["target"] == "branch" && set["enforcement"] == "active") {
        let hit = |part: &str| {
            let list = set["conditions"]["ref_name"][part].as_array().cloned().unwrap_or_default();
            list.iter().any(|p| p.as_str().is_some_and(|p| catches(p, branch)))
        };
        if !hit("include") || hit("exclude") {
            continue;
        }
        for rule in set["rules"].as_array().into_iter().flatten() {
            let mut rule = rule.clone();
            rule["ruleset_id"] = set["id"].clone();
            rule["ruleset_source_type"] = set["source_type"].clone();
            rule["ruleset_source"] = set["source"].clone();
            rules.push(rule);
        }
    }
    json!(rules)
}

/// What GitHub refuses in a ruleset.
fn check(st: &DemoState, repo: &str, body: &Value) -> Result<(), (u16, Value)> {
    check_admin(st, repo)?;
    if body["name"].as_str().is_none_or(|name| name.trim().is_empty()) {
        return Err(validation_error("Name can't be blank"));
    }
    if body["enforcement"] == "evaluate" && !repo.starts_with("acme/") {
        return Err(validation_error("Enforcement evaluate option is not supported on this plan."));
    }
    Ok(())
}

pub fn handle(
    st: &mut DemoState,
    (method, segs, _, body): (&str, &[&str], &str, &str),
    user: &Value,
) -> Option<(u16, Value)> {
    let ["repos", owner, name, rest @ ..] = segs else { return None };
    if !matches!(rest, ["rulesets", ..] | ["rules", "branches", ..]) {
        return None;
    }
    let repo = format!("{owner}/{name}");
    Some(answer(st, &repo, (method, rest, body), user).unwrap_or_else(|refused| refused))
}

fn answer(
    st: &mut DemoState,
    repo: &str,
    (method, rest, body): (&str, &[&str], &str),
    user: &Value,
) -> Result<(u16, Value), (u16, Value)> {
    let missing = || (404, json!({ "message": "Not Found" }));
    check_repo(st, repo)?;
    if st.repos[repo]["private"] == true && !repo.starts_with("acme/") {
        let words = "Upgrade to GitHub Pro or make this repository public to enable this feature.";
        return Err((403, json!({ "message": words })));
    }
    if let ["rules", "branches", branch @ ..] = rest {
        return Ok((200, rules_of_branch(st.rules.of(repo), &branch.join("/").replace("%2F", "/"))));
    }
    if let ["rulesets", "rule-suites"] = rest {
        check_admin(st, repo)?;
        return Ok((200, if SEEDED.contains(&repo) { suites() } else { json!([]) }));
    }
    if let ["rulesets"] = rest {
        if method == "GET" {
            // The list leaves out most of each ruleset.
            let mut list = st.rules.of(repo).clone();
            for set in list.iter_mut().filter_map(Value::as_object_mut) {
                set.retain(|key, _| !matches!(key.as_str(), "rules" | "conditions" | "bypass_actors"));
            }
            return Ok((200, json!(list)));
        }
        let mut new: Value = serde_json::from_str(body).map_err(|_| validation_error("Invalid JSON"))?;
        check(st, repo, &new)?;
        if st.rules.of(repo).iter().any(|set| set["name"] == new["name"]) {
            return Err(validation_error("Name must be unique"));
        }
        let at = st.rules.stamp();
        new["id"] = json!(200 + st.rules.saves);
        (new["source_type"], new["source"]) = (json!("Repository"), json!(repo));
        (new["created_at"], new["updated_at"]) = (json!(at), json!(at));
        st.rules.of(repo).push(new.clone());
        return Ok((201, new));
    }
    let ["rulesets", id, more @ ..] = rest else { return Err(missing()) };
    let place = st.rules.of(repo).iter().position(|set| set["id"].as_u64() == id.parse().ok()).ok_or_else(missing)?;
    let mut set = st.rules.of(repo)[place].clone();
    match (method, more) {
        ("GET", []) => {
            if check_admin(st, repo).is_err()
                && let Some(set) = set.as_object_mut()
            {
                set.remove("bypass_actors");
            }
            Ok((200, set))
        }
        ("PUT", []) => {
            let new: Value = serde_json::from_str(body).map_err(|_| validation_error("Invalid JSON"))?;
            check(st, repo, &new)?;
            st.rules.versions(&set);
            // The whole ruleset is another now, except for what only GitHub writes.
            if let (Some(set), Some(new)) = (set.as_object_mut(), new.as_object()) {
                set.retain(|key, _| READ_ONLY.contains(&key.as_str()));
                set.extend(new.clone());
            }
            set["updated_at"] = json!(st.rules.stamp());
            st.rules.versions(&set).push(set.clone());
            st.rules.of(repo)[place] = set.clone();
            Ok((200, set))
        }
        ("DELETE", []) => {
            check_admin(st, repo)?;
            st.rules.of(repo).remove(place);
            Ok((204, Value::Null))
        }
        ("GET", ["history"]) => {
            check_admin(st, repo)?;
            let actor = json!({ "id": user["id"], "type": "User" });
            let entry = |(i, set): (usize, &Value)| json!({ "version_id": i + 1, "actor": actor, "updated_at": set["updated_at"] });
            let list: Vec<Value> = st.rules.versions(&set).iter().enumerate().map(entry).rev().collect();
            Ok((200, json!(list)))
        }
        ("GET", ["history", version]) => {
            check_admin(st, repo)?;
            let n = version.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).ok_or_else(missing)?;
            let state = st.rules.versions(&set).get(n).cloned().ok_or_else(missing)?;
            Ok((200, json!({ "version_id": n + 1, "updated_at": state["updated_at"], "state": state })))
        }
        _ => Err(missing()),
    }
}

fn to_update_rule(old: &Value) -> Value {
    let approvals =
        if old["requiresApprovingReviews"] == true { old["requiredApprovingReviewCount"].clone() } else { Value::Null };
    let checks =
        if old["requiresStatusChecks"] == true { old["requiredStatusCheckContexts"].clone() } else { json!([]) };
    json!({
        "pattern": old["pattern"],
        "viewerCanPush": true,
        "allowsForcePushes": old["allowsForcePushes"],
        "allowsDeletions": old["allowsDeletions"],
        "blocksCreations": old["blocksCreations"],
        "requiredApprovingReviewCount": approvals,
        "requiresCodeOwnerReviews": old["requiresCodeOwnerReviews"],
        "requiresConversationResolution": old["requiresConversationResolution"],
        "requiresLinearHistory": old["requiresLinearHistory"],
        "requiresSignatures": old["requiresCommitSignatures"],
        "requiredStatusCheckContexts": checks,
    })
}

pub fn handle_graphql(st: &mut DemoState, query: &str, vars: &Value) -> Option<Value> {
    if query.contains("refUpdateRule") && query.contains("allowsForcePushes") {
        let repo = format!("{}/{}", vars["owner"].as_str()?, vars["name"].as_str()?);
        let branch = vars["ref"].as_str()?.trim_start_matches("refs/heads/");
        let rule = st
            .rules
            .old(&repo)
            .iter()
            .find(|p| p["pattern"].as_str().is_some_and(|pat| catches(pat, branch)))
            .map(to_update_rule);
        return Some(json!({ "data": { "repository": { "ref": { "refUpdateRule": rule } } } }));
    }
    if query.contains("branchProtectionRules(") {
        let repo = format!("{}/{}", vars["owner"].as_str()?, vars["name"].as_str()?);
        let nodes = st.rules.old(&repo).clone();
        return Some(json!({ "data": { "repository": { "branchProtectionRules": { "nodes": nodes } } } }));
    }
    let delete = query.contains("deleteBranchProtectionRule");
    if !delete && !query.contains("updateBranchProtectionRule") {
        return None;
    }
    let input = vars["input"].as_object()?;
    let id = input.get("branchProtectionRuleId")?;
    let all = st.rules.protections.values_mut().find(|all| all.iter().any(|rule| rule["id"] == *id));
    let Some(all) = all else {
        return Some(
            json!({ "data": null, "errors": [{ "message": "Could not resolve to a node with the global id" }] }),
        );
    };
    if delete {
        all.retain(|rule| rule["id"] != *id);
        return Some(json!({ "data": { "deleteBranchProtectionRule": { "clientMutationId": null } } }));
    }
    let rule = all.iter_mut().find(|rule| rule["id"] == *id)?.as_object_mut()?;
    rule.extend(input.clone().into_iter().filter(|(key, _)| key != "branchProtectionRuleId"));
    Some(json!({ "data": { "updateBranchProtectionRule": { "branchProtectionRule": { "id": id } } } }))
}
