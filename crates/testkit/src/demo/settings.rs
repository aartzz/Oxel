//! Demo repository settings, access control, interaction limits, and lifecycle endpoints.

use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use super::{DemoState, data, repos, security};

const PATCH_FIELDS: &[&str] = &[
    "name",
    "description",
    "homepage",
    "visibility",
    "private",
    "default_branch",
    "has_issues",
    "has_projects",
    "has_wiki",
    "has_pull_requests",
    "pull_request_creation_policy",
    "is_template",
    "allow_merge_commit",
    "allow_squash_merge",
    "allow_rebase_merge",
    "allow_auto_merge",
    "allow_update_branch",
    "delete_branch_on_merge",
    "squash_merge_commit_title",
    "squash_merge_commit_message",
    "merge_commit_title",
    "merge_commit_message",
    "archived",
    "allow_forking",
    "web_commit_signoff_required",
];

#[derive(Default)]
pub struct DemoSettings {
    /// Former `owner/name` keys of renamed or transferred repos so GET answers 404.
    renamed_from: HashSet<String>,
    immutable_releases: HashMap<String, bool>,
    collaborators: HashMap<String, Vec<Value>>,
    invitations: HashMap<String, Vec<Value>>,
    teams: HashMap<String, Vec<Value>>,
    interaction_limits: HashMap<String, Value>,
    pull_caps: HashMap<String, Value>,
}

/// Fills missing repository settings fields without overwriting existing values.
pub fn fill_defaults(repo: &mut Value) {
    let Some(obj) = repo.as_object_mut() else { return };
    let id = obj.get("id").and_then(Value::as_u64).unwrap_or(0);
    let is_rocket = obj.get("full_name").and_then(Value::as_str) == Some("acme/rocket");

    obj.entry("node_id").or_insert_with(|| json!(format!("R_{id}")));
    for (key, val) in [
        ("has_issues", json!(true)),
        ("has_wiki", json!(true)),
        ("has_projects", json!(true)),
        ("has_pull_requests", json!(true)),
        ("allow_merge_commit", json!(true)),
        ("allow_squash_merge", json!(true)),
        ("allow_rebase_merge", json!(true)),
        ("allow_auto_merge", json!(false)),
        ("allow_update_branch", json!(false)),
        ("delete_branch_on_merge", json!(false)),
        ("is_template", json!(false)),
        ("has_discussions", json!(is_rocket)),
        ("pull_request_creation_policy", json!("all")),
        ("squash_merge_commit_title", json!("COMMIT_OR_PR_TITLE")),
        ("squash_merge_commit_message", json!("COMMIT_MESSAGES")),
        ("merge_commit_title", json!("MERGE_MESSAGE")),
        ("merge_commit_message", json!("PR_TITLE")),
    ] {
        obj.entry(key).or_insert(val);
    }
}

/// Populates default settings fields on every repository currently in the demo state.
pub fn fill_all(st: &mut DemoState) {
    for repo in st.repos.values_mut() {
        fill_defaults(repo);
    }
}

pub fn handle(
    st: &mut DemoState,
    (method, segs, query, body): (&str, &[&str], &str, &str),
    user: &Value,
) -> Option<(u16, Value)> {
    match (method, segs) {
        ("PUT", ["orgs", _org, "teams", slug, "repos", owner, name]) => {
            return Some(put_team_repo(st, &format!("{owner}/{name}"), slug, body));
        }
        ("DELETE", ["orgs", _org, "teams", slug, "repos", owner, name]) => {
            return Some(delete_team_repo(st, &format!("{owner}/{name}"), slug));
        }
        _ => {}
    }

    let ["repos", owner, name, rest @ ..] = segs else { return None };
    let repo = format!("{owner}/{name}");
    match (method, rest) {
        ("GET", []) if st.settings.renamed_from.contains(&repo) => Some((404, json!({ "message": "Not Found" }))),
        ("PATCH", []) => patch_repo(st, owner, &repo, body),
        ("DELETE", []) => Some(delete_repo(st, &repo)),
        ("POST", ["transfer"]) => Some(transfer_repo(st, owner, name, &repo, body)),

        ("GET", ["immutable-releases"]) => Some(get_immutable_releases(st, &repo)),
        ("PUT", ["immutable-releases"]) => Some(set_immutable_releases(st, &repo, true)),
        ("DELETE", ["immutable-releases"]) => Some(set_immutable_releases(st, &repo, false)),

        ("GET", ["collaborators"])
            if has_query_flag(query, "affiliation=direct")
                || (st.repos.contains_key(&repo) && !st.people.contains_key(&repo)) =>
        {
            Some(list_collaborators(st, &repo))
        }
        ("PUT", ["collaborators", login]) => Some(put_collaborator(st, &repo, login, body, user)),
        ("DELETE", ["collaborators", login]) => Some(delete_collaborator(st, &repo, login)),

        ("GET", ["invitations"]) => Some(list_invitations(st, &repo)),
        ("PATCH", ["invitations", id]) => id.parse().ok().map(|id| patch_invitation(st, &repo, id, body)),
        ("DELETE", ["invitations", id]) => id.parse().ok().map(|id| delete_invitation(st, &repo, id)),

        ("GET", ["teams"]) => Some(list_repo_teams(st, &repo)),

        ("GET", ["interaction-limits"]) => Some(get_interaction_limits(st, &repo)),
        ("PUT", ["interaction-limits"]) => Some(put_interaction_limits(st, &repo, body)),
        ("DELETE", ["interaction-limits"]) => Some(delete_interaction_limits(st, &repo)),

        ("GET", ["interaction-limits", "pulls", "creation-cap"]) => Some(get_pull_cap(st, &repo)),
        ("PATCH", ["interaction-limits", "pulls", "creation-cap"]) => Some(patch_pull_cap(st, &repo, body)),
        _ => None,
    }
}

/// Handles the GraphQL `updateRepository` mutation to toggle `has_discussions`.
pub fn handle_graphql(st: &mut DemoState, query: &str, vars: &Value) -> Option<Value> {
    if !query.contains("updateRepository") {
        return None;
    }
    let id = vars
        .get("id")
        .or_else(|| vars.get("input").and_then(|i| i.get("repositoryId").or_else(|| i.get("id"))))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let on = vars
        .get("on")
        .or_else(|| vars.get("input").and_then(|i| i.get("hasDiscussionsEnabled")))
        .and_then(Value::as_bool)
        .unwrap_or(false);

    for repo in st.repos.values_mut() {
        fill_defaults(repo);
        if repo["node_id"].as_str() == Some(id.as_str()) {
            repo["has_discussions"] = json!(on);
            return Some(json!({
                "data": { "updateRepository": { "repository": { "id": id, "hasDiscussionsEnabled": on } } }
            }));
        }
    }
    Some(json!({
        "data": { "updateRepository": null },
        "errors": [{ "message": "Could not resolve to a node with the global id" }],
    }))
}

pub(super) fn check_repo(st: &DemoState, repo: &str) -> Result<(), (u16, Value)> {
    if !st.repos.contains_key(repo) {
        return Err((404, json!({ "message": "Not Found" })));
    }
    Ok(())
}

pub(super) fn check_admin(st: &DemoState, repo: &str) -> Result<(), (u16, Value)> {
    let Some(info) = st.repos.get(repo) else {
        return Err((404, json!({ "message": "Not Found" })));
    };
    if info["permissions"]["admin"].as_bool() != Some(true) {
        return Err((403, json!({ "message": "Must have admin rights to Repository." })));
    }
    Ok(())
}

fn has_query_flag(query: &str, expected: &str) -> bool {
    query.split('&').any(|part| part == expected)
}

pub(super) fn validation_error(message: &str) -> (u16, Value) {
    (422, json!({ "message": "Validation Failed", "errors": [{ "message": message }] }))
}

fn patch_repo(st: &mut DemoState, owner: &str, repo: &str, body: &str) -> Option<(u16, Value)> {
    let payload: Value = serde_json::from_str(body).unwrap_or_default();
    // Leave security switch updates to `security.rs`.
    if payload.get("security_and_analysis").is_some() {
        return None;
    }
    // `code_pages.rs` has the description and link, which more people than admins may change.
    let about = |fields: &serde_json::Map<String, Value>| fields.keys().all(|k| k == "description" || k == "homepage");
    let archived = st.repos.get(repo).is_some_and(|r| r["archived"] == true);
    if !archived && payload.as_object().is_some_and(about) {
        return None;
    }
    if let Err(e) = check_admin(st, repo) {
        return Some(e);
    }

    if let Some(entry) = st.repos.get_mut(repo) {
        fill_defaults(entry);
    }
    let current = st.repos.get(repo)?.clone();

    if current["archived"].as_bool() == Some(true) && payload.get("archived").is_none() {
        return Some((403, json!({ "message": "Repository was archived so is read-only." })));
    }
    if payload.get("allow_forking").is_some() && current["owner"]["type"].as_str() == Some("User") {
        return Some((422, json!({ "message": "Allow forks can only be changed on org-owned repositories" })));
    }
    if payload.get("web_commit_signoff_required").is_some() {
        return Some((
            422,
            json!({ "message": "Commit signoff is enforced by the organization and cannot be disabled" }),
        ));
    }

    let merge = payload
        .get("allow_merge_commit")
        .and_then(Value::as_bool)
        .unwrap_or_else(|| current["allow_merge_commit"].as_bool().unwrap_or(true));
    let squash = payload
        .get("allow_squash_merge")
        .and_then(Value::as_bool)
        .unwrap_or_else(|| current["allow_squash_merge"].as_bool().unwrap_or(true));
    let rebase = payload
        .get("allow_rebase_merge")
        .and_then(Value::as_bool)
        .unwrap_or_else(|| current["allow_rebase_merge"].as_bool().unwrap_or(true));
    if !merge && !squash && !rebase {
        return Some(validation_error("Sorry, you need to allow at least one merge strategy. (no_merge_method)"));
    }

    if let Some(branch) = payload.get("default_branch").and_then(Value::as_str) {
        let branch_repo =
            if st.code.branches.contains_key(repo) { repo } else { repos::code_of(st, repo).unwrap_or(repo) };
        if st.code.branch(branch_repo, branch).is_none() {
            return Some(validation_error(&format!(
                "The branch {branch} was not found. Please push that ref first or create it via the Git Data API."
            )));
        }
    }

    let rename_to = payload.get("name").and_then(Value::as_str).map(String::from);
    if let Some(new_name) = rename_to.as_deref() {
        let new_full = format!("{owner}/{new_name}");
        if !new_full.eq_ignore_ascii_case(repo) && st.repos.keys().any(|k| k.eq_ignore_ascii_case(&new_full)) {
            return Some(validation_error("name already exists on this account"));
        }
    }

    if let Some(entry) = st.repos.get_mut(repo) {
        for &field in PATCH_FIELDS {
            if let Some(val) = payload.get(field) {
                entry[field] = val.clone();
            }
        }
        if let Some(vis) = payload.get("visibility").and_then(Value::as_str) {
            entry["private"] = json!(vis != "public");
        } else if let Some(priv_flag) = payload.get("private").and_then(Value::as_bool) {
            entry["visibility"] = json!(if priv_flag { "private" } else { "public" });
        }
    }

    let final_key = match rename_to {
        Some(new_name) if format!("{owner}/{new_name}") != repo => move_repo(st, repo, owner, &new_name),
        _ => repo.to_string(),
    };

    security::get_repo(st, &final_key).map(|(s, mut v)| {
        fill_defaults(&mut v);
        (s, v)
    })
}

fn delete_repo(st: &mut DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    st.repos.remove(repo);
    st.settings.immutable_releases.remove(repo);
    st.settings.collaborators.remove(repo);
    st.settings.invitations.remove(repo);
    st.settings.teams.remove(repo);
    st.settings.interaction_limits.remove(repo);
    st.settings.pull_caps.remove(repo);
    (204, Value::Null)
}

fn transfer_repo(st: &mut DemoState, _owner: &str, name: &str, repo: &str, body: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let payload: Value = serde_json::from_str(body).unwrap_or_default();
    let new_owner = payload.get("new_owner").and_then(Value::as_str).unwrap_or("");
    if new_owner.is_empty() || new_owner == "nobody" {
        return (422, json!({ "message": "new_owner is not valid" }));
    }
    let new_name = payload.get("new_name").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(name);
    let new_full = format!("{new_owner}/{new_name}");
    if !new_full.eq_ignore_ascii_case(repo) && st.repos.keys().any(|k| k.eq_ignore_ascii_case(&new_full)) {
        return validation_error("name already exists on this account");
    }

    let mut before = st.repos.get(repo).cloned().unwrap_or(Value::Null);
    fill_defaults(&mut before);
    move_repo(st, repo, new_owner, new_name);
    (202, before)
}

/// Moves a repository entry and all DemoState maps plainly keyed by `owner/name`.
fn move_repo(st: &mut DemoState, old_repo: &str, new_owner: &str, new_name: &str) -> String {
    let new_repo = format!("{new_owner}/{new_name}");
    let owner_changed = old_repo.split_once('/').is_some_and(|(o, _)| o != new_owner);

    if let Some(mut entry) = st.repos.remove(old_repo) {
        entry["name"] = json!(new_name);
        entry["full_name"] = json!(new_repo);
        entry["html_url"] = json!(format!("https://github.com/{new_repo}"));
        if owner_changed {
            let kind = if new_owner == "mona-dev" { "User" } else { "Organization" };
            entry["owner"] = data::user(st.next_id(), new_owner, new_owner, kind);
        }
        st.repos.insert(new_repo.clone(), entry);
    }

    move_map_key(&mut st.next_number, old_repo, &new_repo);
    move_map_key(&mut st.labels, old_repo, &new_repo);
    move_map_key(&mut st.milestones, old_repo, &new_repo);
    move_map_key(&mut st.people, old_repo, &new_repo);
    move_map_key(&mut st.teams, old_repo, &new_repo);
    move_map_key(&mut st.templates, old_repo, &new_repo);
    move_map_key(&mut st.code.branches, old_repo, &new_repo);
    move_map_key(&mut st.watching, old_repo, &new_repo);
    if st.starred.remove(old_repo) {
        st.starred.insert(new_repo.clone());
    }
    move_tuple_map(&mut st.issues, old_repo, &new_repo);
    move_tuple_map(&mut st.inbox_items, old_repo, &new_repo);
    move_tuple_map(&mut st.sub_issues, old_repo, &new_repo);

    move_map_key(&mut st.settings.immutable_releases, old_repo, &new_repo);
    move_map_key(&mut st.settings.collaborators, old_repo, &new_repo);
    move_map_key(&mut st.settings.invitations, old_repo, &new_repo);
    move_map_key(&mut st.settings.teams, old_repo, &new_repo);
    move_map_key(&mut st.settings.interaction_limits, old_repo, &new_repo);
    move_map_key(&mut st.settings.pull_caps, old_repo, &new_repo);

    st.settings.renamed_from.remove(&new_repo);
    st.settings.renamed_from.insert(old_repo.to_string());
    new_repo
}

fn move_map_key<V>(map: &mut HashMap<String, V>, old: &str, new: &str) {
    if let Some(val) = map.remove(old) {
        map.insert(new.to_string(), val);
    }
}

fn move_tuple_map<V>(map: &mut HashMap<(String, u64), V>, old: &str, new: &str) {
    let keys: Vec<(String, u64)> = map.keys().filter(|(r, _)| r == old).cloned().collect();
    for key in keys {
        if let Some(val) = map.remove(&key) {
            map.insert((new.to_string(), key.1), val);
        }
    }
}

fn get_immutable_releases(st: &DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_repo(st, repo) {
        return e;
    }
    let enabled = st.settings.immutable_releases.get(repo).copied().unwrap_or(false);
    (200, json!({ "enabled": enabled, "enforced_by_owner": false }))
}

fn set_immutable_releases(st: &mut DemoState, repo: &str, enabled: bool) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    st.settings.immutable_releases.insert(repo.into(), enabled);
    (204, Value::Null)
}

fn default_collaborators() -> Vec<Value> {
    let entry = |id: u64, login: &str, role: &str| {
        json!({
            "login": login,
            "id": id,
            "avatar_url": "",
            "type": "User",
            "role_name": role,
        })
    };
    vec![entry(1, "mona-dev", "admin"), entry(4, "linus-k", "write"), entry(6, "grace-h", "triage")]
}

fn list_collaborators(st: &mut DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_repo(st, repo) {
        return e;
    }
    let list = st.settings.collaborators.entry(repo.into()).or_insert_with(default_collaborators);
    (200, Value::Array(list.clone()))
}

fn permission_to_role(perm: &str) -> Option<&'static str> {
    match perm {
        "pull" | "read" => Some("read"),
        "push" | "write" => Some("write"),
        "maintain" => Some("maintain"),
        "triage" => Some("triage"),
        "admin" => Some("admin"),
        _ => None,
    }
}

fn resolve_person(st: &DemoState, login: &str) -> Value {
    if let Some(u) = st.users.values().find(|u| u["login"].as_str().is_some_and(|l| l.eq_ignore_ascii_case(login))) {
        return u.clone();
    }
    for list in st.people.values() {
        if let Some(u) = list.iter().find(|u| u["login"].as_str().is_some_and(|l| l.eq_ignore_ascii_case(login))) {
            return u.clone();
        }
    }
    data::user(900, login, login, "User")
}

fn put_collaborator(st: &mut DemoState, repo: &str, login: &str, body: &str, user: &Value) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    if login.eq_ignore_ascii_case("nobody") {
        return (404, json!({ "message": "Not Found" }));
    }
    let payload: Value = serde_json::from_str(body).unwrap_or_default();
    let perm = payload.get("permission").and_then(Value::as_str).unwrap_or("push");
    let Some(role) = permission_to_role(perm) else {
        return validation_error("Invalid permission");
    };

    let collabs = st.settings.collaborators.entry(repo.into()).or_insert_with(default_collaborators);
    if let Some(existing) =
        collabs.iter_mut().find(|c| c["login"].as_str().is_some_and(|l| l.eq_ignore_ascii_case(login)))
    {
        existing["role_name"] = json!(role);
        return (204, Value::Null);
    }

    let id = st.next_id();
    let invitee = resolve_person(st, login);
    let invitation = json!({
        "id": id,
        "invitee": invitee,
        "inviter": user,
        "permissions": role,
        "created_at": data::now_iso(),
        "expired": false,
        "html_url": format!("https://github.com/{repo}/invitations"),
    });
    let list = st.settings.invitations.entry(repo.into()).or_insert_with(|| default_invitations(repo));
    list.push(invitation.clone());
    (201, invitation)
}

fn delete_collaborator(st: &mut DemoState, repo: &str, login: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let collabs = st.settings.collaborators.entry(repo.into()).or_insert_with(default_collaborators);
    collabs.retain(|c| !c["login"].as_str().is_some_and(|l| l.eq_ignore_ascii_case(login)));
    (204, Value::Null)
}

fn default_invitations(repo: &str) -> Vec<Value> {
    vec![json!({
        "id": 9001,
        "invitee": data::user(5, "priya-ops", "Priya Ops", "User"),
        "inviter": data::user(1, "mona-dev", "Mona Dev", "User"),
        "permissions": "read",
        "created_at": data::days_ago(5),
        "expired": false,
        "html_url": format!("https://github.com/{repo}/invitations"),
    })]
}

fn list_invitations(st: &mut DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_repo(st, repo) {
        return e;
    }
    let list = st.settings.invitations.entry(repo.into()).or_insert_with(|| default_invitations(repo));
    (200, Value::Array(list.clone()))
}

fn patch_invitation(st: &mut DemoState, repo: &str, id: u64, body: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let payload: Value = serde_json::from_str(body).unwrap_or_default();
    let list = st.settings.invitations.entry(repo.into()).or_insert_with(|| default_invitations(repo));
    let Some(inv) = list.iter_mut().find(|i| i["id"].as_u64() == Some(id)) else {
        return (404, json!({ "message": "Not Found" }));
    };
    if let Some(perm) = payload.get("permissions").and_then(Value::as_str) {
        let Some(role) = permission_to_role(perm) else {
            return validation_error("Invalid permissions");
        };
        inv["permissions"] = json!(role);
    }
    (200, inv.clone())
}

fn delete_invitation(st: &mut DemoState, repo: &str, id: u64) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let list = st.settings.invitations.entry(repo.into()).or_insert_with(|| default_invitations(repo));
    let before = list.len();
    list.retain(|i| i["id"].as_u64() != Some(id));
    if list.len() == before {
        return (404, json!({ "message": "Not Found" }));
    }
    (204, Value::Null)
}

fn default_repo_teams(is_org: bool) -> Vec<Value> {
    if !is_org {
        return Vec::new();
    }
    vec![
        json!({
            "id": 503,
            "name": "Design",
            "slug": "design",
            "description": "Website and documentation",
            "permission": "pull",
            "access_source": "direct",
        }),
        json!({
            "id": 504,
            "name": "Platform",
            "slug": "platform",
            "description": "Core infrastructure and release pipelines",
            "permission": "push",
            "access_source": "direct",
        }),
    ]
}

fn team_entry(slug: &str, permission: &str) -> Value {
    let (id, name, desc) = match slug.to_ascii_lowercase().as_str() {
        "propulsion" => (501, "Propulsion", Some("Thruster and burn control")),
        "flight-software" => (502, "Flight Software", Some("Onboard guidance and telemetry")),
        "design" => (503, "Design", Some("Website and documentation")),
        "platform" => (504, "Platform", Some("Core infrastructure and release pipelines")),
        "docs" => (505, "Docs", Some("Guides and reference documentation")),
        _ => (599, slug, None),
    };
    json!({
        "id": id,
        "name": name,
        "slug": slug,
        "description": desc,
        "permission": permission,
        "access_source": "direct",
    })
}

fn list_repo_teams(st: &mut DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_repo(st, repo) {
        return e;
    }
    let is_org = st.repos.get(repo).and_then(|r| r["owner"]["type"].as_str()) == Some("Organization");
    let list = st.settings.teams.entry(repo.into()).or_insert_with(|| default_repo_teams(is_org));
    (200, Value::Array(list.clone()))
}

fn put_team_repo(st: &mut DemoState, repo: &str, slug: &str, body: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let payload: Value = serde_json::from_str(body).unwrap_or_default();
    let permission = payload.get("permission").and_then(Value::as_str).unwrap_or("pull");
    let is_org = st.repos.get(repo).and_then(|r| r["owner"]["type"].as_str()) == Some("Organization");
    let list = st.settings.teams.entry(repo.into()).or_insert_with(|| default_repo_teams(is_org));
    if let Some(existing) = list.iter_mut().find(|t| t["slug"].as_str().is_some_and(|s| s.eq_ignore_ascii_case(slug))) {
        existing["permission"] = json!(permission);
    } else {
        list.push(team_entry(slug, permission));
    }
    (204, Value::Null)
}

fn delete_team_repo(st: &mut DemoState, repo: &str, slug: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let is_org = st.repos.get(repo).and_then(|r| r["owner"]["type"].as_str()) == Some("Organization");
    let list = st.settings.teams.entry(repo.into()).or_insert_with(|| default_repo_teams(is_org));
    list.retain(|t| !t["slug"].as_str().is_some_and(|s| s.eq_ignore_ascii_case(slug)));
    (204, Value::Null)
}

fn get_interaction_limits(st: &DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_repo(st, repo) {
        return e;
    }
    let val = st.settings.interaction_limits.get(repo).cloned().unwrap_or_else(|| json!({}));
    (200, val)
}

fn put_interaction_limits(st: &mut DemoState, repo: &str, body: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    if let Some(info) = st.repos.get(repo) {
        let is_org = info["owner"]["type"].as_str() == Some("Organization");
        let is_moonbase = info["owner"]["login"].as_str().is_some_and(|l| l.eq_ignore_ascii_case("moonbase"));
        if is_org && is_moonbase {
            return (409, json!({ "message": "Conflict" }));
        }
    }
    let payload: Value = serde_json::from_str(body).unwrap_or_default();
    let Some(limit) = payload.get("limit").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
        return validation_error("limit is required");
    };
    let expiry = payload.get("expiry").and_then(Value::as_str).unwrap_or("one_day");
    let secs = match expiry {
        "one_day" => 86_400,
        "three_days" => 3 * 86_400,
        "one_week" => 7 * 86_400,
        "one_month" => 30 * 86_400,
        "six_months" => 180 * 86_400,
        _ => return validation_error("Invalid expiry"),
    };
    let val = json!({
        "limit": limit,
        "origin": "repository",
        "expires_at": from_now_iso(secs),
    });
    st.settings.interaction_limits.insert(repo.into(), val.clone());
    (200, val)
}

fn delete_interaction_limits(st: &mut DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    st.settings.interaction_limits.remove(repo);
    (204, Value::Null)
}

fn default_pull_cap() -> Value {
    json!({ "enabled": false, "max_open_pull_requests": 5, "include_drafts": false })
}

fn get_pull_cap(st: &DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_repo(st, repo) {
        return e;
    }
    let val = st.settings.pull_caps.get(repo).cloned().unwrap_or_else(default_pull_cap);
    (200, val)
}

fn patch_pull_cap(st: &mut DemoState, repo: &str, body: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let payload: Value = serde_json::from_str(body).unwrap_or_default();
    if let Some(max_val) = payload.get("max_open_pull_requests") {
        let valid = max_val.as_u64().is_some_and(|n| (1..=1000).contains(&n));
        if !valid {
            return validation_error("max_open_pull_requests must be between 1 and 1000");
        }
    }
    let entry = st.settings.pull_caps.entry(repo.into()).or_insert_with(default_pull_cap);
    for key in ["enabled", "max_open_pull_requests", "include_drafts"] {
        if let Some(v) = payload.get(key) {
            entry[key] = v.clone();
        }
    }
    (200, entry.clone())
}

pub(super) fn from_now_iso(secs: u64) -> String {
    let unix = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs().saturating_add(secs);
    let days = (unix / 86_400) as i64;
    let rem = unix % 86_400;
    let (h, mi, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::super::start_on;

    fn agent() -> ureq::Agent {
        ureq::Agent::config_builder().http_status_as_error(false).proxy(None).build().into()
    }

    fn read_json(mut r: ureq::http::Response<ureq::Body>) -> (u16, Value) {
        let status = r.status().as_u16();
        let text = r.body_mut().read_to_string().unwrap();
        let val = if text.is_empty() { Value::Null } else { serde_json::from_str(&text).unwrap_or(Value::Null) };
        (status, val)
    }

    fn get(a: &ureq::Agent, url: &str) -> (u16, Value) {
        read_json(a.get(url).header("Authorization", "Bearer demo-1").call().unwrap())
    }

    fn post(a: &ureq::Agent, url: &str, body: Value) -> (u16, Value) {
        read_json(a.post(url).header("Authorization", "Bearer demo-1").send(body.to_string()).unwrap())
    }

    fn patch(a: &ureq::Agent, url: &str, body: Value) -> (u16, Value) {
        read_json(a.patch(url).header("Authorization", "Bearer demo-1").send(body.to_string()).unwrap())
    }

    fn put(a: &ureq::Agent, url: &str, body: Value) -> (u16, Value) {
        read_json(a.put(url).header("Authorization", "Bearer demo-1").send(body.to_string()).unwrap())
    }

    fn delete(a: &ureq::Agent, url: &str) -> (u16, Value) {
        read_json(a.delete(url).header("Authorization", "Bearer demo-1").call().unwrap())
    }

    #[test]
    fn get_repo_defaults_and_access_checks() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());

        let (s, rocket) = get(&a, &format!("{base}/repos/acme/rocket"));
        assert_eq!(s, 200);
        assert_eq!(rocket["has_issues"], true);
        assert_eq!(rocket["has_discussions"], true);
        assert_eq!(rocket["has_pull_requests"], true);
        assert_eq!(rocket["pull_request_creation_policy"], "all");
        assert_eq!(rocket["squash_merge_commit_title"], "COMMIT_OR_PR_TITLE");
        assert_eq!(rocket["squash_merge_commit_message"], "COMMIT_MESSAGES");
        assert_eq!(rocket["merge_commit_title"], "MERGE_MESSAGE");
        assert_eq!(rocket["merge_commit_message"], "PR_TITLE");
        assert_eq!(rocket["node_id"], "R_101");
        // Existing value on acme/rocket must not be overwritten.
        assert_eq!(rocket["allow_auto_merge"], true);

        let (s, site) = get(&a, &format!("{base}/repos/mona-dev/website"));
        assert_eq!(s, 200);
        assert_eq!(site["has_discussions"], false);
        assert_eq!(site["allow_auto_merge"], false);

        // Newly created repo also receives defaults.
        let (s, created) = post(&a, &format!("{base}/orgs/acme/repos"), json!({ "name": "probe" }));
        assert_eq!(s, 201);
        let (s, fetched) = get(&a, &format!("{base}/repos/acme/probe"));
        assert_eq!(s, 200);
        assert_eq!(fetched["has_wiki"], true);
        assert_eq!(fetched["node_id"], format!("R_{}", created["id"]));

        // Non-admin write -> 403; unknown repo -> 404.
        let (s, err) = patch(&a, &format!("{base}/repos/acme/rocket"), json!({ "has_wiki": false }));
        assert_eq!((s, err["message"].as_str()), (403, Some("Must have admin rights to Repository.")));
        let (s, err) = patch(&a, &format!("{base}/repos/acme/missing"), json!({ "has_wiki": false }));
        assert_eq!((s, err["message"].as_str()), (404, Some("Not Found")));
    }

    #[test]
    fn patch_repo_merges_refusals_rename_and_security_passthrough() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());

        // Security switches still pass through to security.rs.
        let (s, sec) = patch(
            &a,
            &format!("{base}/repos/mona-dev/website"),
            json!({ "security_and_analysis": { "secret_scanning": { "status": "disabled" } } }),
        );
        assert_eq!(s, 200);
        assert_eq!(sec["security_and_analysis"]["secret_scanning"]["status"], "disabled");

        // Regular field merge + visibility sets private.
        let (s, updated) = patch(
            &a,
            &format!("{base}/repos/mona-dev/website"),
            json!({
                "description": "Personal site",
                "visibility": "private",
                "allow_update_branch": true,
                "is_template": true,
            }),
        );
        assert_eq!(s, 200);
        assert_eq!(updated["description"], "Personal site");
        assert_eq!(updated["visibility"], "private");
        assert_eq!(updated["private"], true);
        assert_eq!(updated["allow_update_branch"], true);
        assert_eq!(updated["is_template"], true);

        // Refusal: allow_forking on User-owned repo.
        let (s, err) = patch(&a, &format!("{base}/repos/mona-dev/website"), json!({ "allow_forking": false }));
        assert_eq!(s, 422);
        assert_eq!(err["message"], "Allow forks can only be changed on org-owned repositories");

        // Refusal: web_commit_signoff_required.
        let (s, err) =
            patch(&a, &format!("{base}/repos/mona-dev/website"), json!({ "web_commit_signoff_required": false }));
        assert_eq!(s, 422);
        assert_eq!(err["message"], "Commit signoff is enforced by the organization and cannot be disabled");

        // Refusal: all three merge methods off.
        let (s, err) = patch(
            &a,
            &format!("{base}/repos/mona-dev/website"),
            json!({ "allow_merge_commit": false, "allow_squash_merge": false, "allow_rebase_merge": false }),
        );
        assert_eq!(s, 422);
        assert_eq!(
            err["errors"][0]["message"],
            "Sorry, you need to allow at least one merge strategy. (no_merge_method)"
        );

        // Refusal: unknown default_branch.
        let (s, err) = patch(&a, &format!("{base}/repos/mona-dev/website"), json!({ "default_branch": "ghost" }));
        assert_eq!(s, 422);
        assert_eq!(
            err["errors"][0]["message"],
            "The branch ghost was not found. Please push that ref first or create it via the Git Data API."
        );

        // Refusal: archived repository rejects edits that don't touch archived.
        let (s, _) = patch(&a, &format!("{base}/repos/mona-dev/website"), json!({ "archived": true }));
        assert_eq!(s, 200);
        let (s, err) = patch(&a, &format!("{base}/repos/mona-dev/website"), json!({ "description": "blocked" }));
        assert_eq!((s, err["message"].as_str()), (403, Some("Repository was archived so is read-only.")));
        let (s, _) = patch(&a, &format!("{base}/repos/mona-dev/website"), json!({ "archived": false }));
        assert_eq!(s, 200);

        // Refusal: name already taken.
        assert_eq!(post(&a, &format!("{base}/user/repos"), json!({ "name": "taken" })).0, 201);
        let (s, err) = patch(&a, &format!("{base}/repos/mona-dev/website"), json!({ "name": "taken" }));
        assert_eq!(s, 422);
        assert_eq!(err["errors"][0]["message"], "name already exists on this account");

        // Rename moves entry; old name answers 404.
        let (s, renamed) = patch(&a, &format!("{base}/repos/mona-dev/website"), json!({ "name": "homepage" }));
        assert_eq!(s, 200);
        assert_eq!(renamed["full_name"], "mona-dev/homepage");
        assert_eq!(renamed["html_url"], "https://github.com/mona-dev/homepage");
        assert_eq!(get(&a, &format!("{base}/repos/mona-dev/website")).0, 404);
        assert_eq!(get(&a, &format!("{base}/repos/mona-dev/homepage")).0, 200);
    }

    #[test]
    fn graphql_update_repository_and_feature_flags() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());

        let (_, site) = get(&a, &format!("{base}/repos/mona-dev/website"));
        let node_id = site["node_id"].as_str().unwrap().to_string();

        let (s, gql) = post(
            &a,
            &format!("{base}/graphql"),
            json!({
                "query": "mutation($id:ID!,$on:Boolean!){updateRepository(input:{repositoryId:$id,\
                          hasDiscussionsEnabled:$on}){repository{id hasDiscussionsEnabled}}}",
                "variables": { "id": node_id, "on": true },
            }),
        );
        assert_eq!(s, 200);
        assert_eq!(gql["data"]["updateRepository"]["repository"]["hasDiscussionsEnabled"], true);

        // REST and GraphQL RepoHead reflect the updated flags.
        let (_, site) = get(&a, &format!("{base}/repos/mona-dev/website"));
        assert_eq!(site["has_discussions"], true);

        assert_eq!(
            patch(&a, &format!("{base}/repos/mona-dev/website"), json!({ "has_wiki": false, "has_issues": false })).0,
            200
        );
        let (s, head) = post(
            &a,
            &format!("{base}/graphql"),
            json!({
                "query": "query RepoHead($owner:String!,$name:String!){repository(owner:$owner,name:$name){\
                          hasIssuesEnabled hasDiscussionsEnabled hasWikiEnabled hasProjectsEnabled}}",
                "variables": { "owner": "mona-dev", "name": "website" },
            }),
        );
        assert_eq!(s, 200);
        let r = &head["data"]["repository"];
        assert_eq!(r["hasDiscussionsEnabled"], true);
        assert_eq!(r["hasWikiEnabled"], false);
        assert_eq!(r["hasIssuesEnabled"], false);
        assert_eq!(r["hasProjectsEnabled"], true);

        // DiscussionsAbout also follows the REST flag.
        let (s, disc) = post(
            &a,
            &format!("{base}/graphql"),
            json!({
                "query": "query DiscussionsAbout($owner:String!,$name:String!){repository(owner:$owner,\
                          name:$name){id hasDiscussionsEnabled}}",
                "variables": { "owner": "mona-dev", "name": "website" },
            }),
        );
        assert_eq!(s, 200);
        assert_eq!(disc["data"]["repository"]["hasDiscussionsEnabled"], true);
    }

    #[test]
    fn delete_and_transfer_repository() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());

        // Transfer refusal for "nobody".
        let (s, err) = post(&a, &format!("{base}/repos/mona-dev/website/transfer"), json!({ "new_owner": "nobody" }));
        assert_eq!((s, err["message"].as_str()), (422, Some("new_owner is not valid")));

        // Successful transfer returns 202 with original repo and moves it.
        let (s, before) = post(
            &a,
            &format!("{base}/repos/mona-dev/website/transfer"),
            json!({ "new_owner": "acme", "new_name": "site-v2" }),
        );
        assert_eq!(s, 202);
        assert_eq!(before["full_name"], "mona-dev/website");
        assert_eq!(get(&a, &format!("{base}/repos/mona-dev/website")).0, 404);
        let (s, moved) = get(&a, &format!("{base}/repos/acme/site-v2"));
        assert_eq!(s, 200);
        assert_eq!(moved["owner"]["login"], "acme");

        // Delete removes the repository.
        assert_eq!(delete(&a, &format!("{base}/repos/acme/site-v2")).0, 204);
        assert_eq!(get(&a, &format!("{base}/repos/acme/site-v2")).0, 404);
    }

    #[test]
    fn immutable_releases_collaborators_invitations_and_teams() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());

        // Create an org-owned admin repo for team tests too.
        assert_eq!(post(&a, &format!("{base}/orgs/acme/repos"), json!({ "name": "ctrl" })).0, 201);

        // Immutable releases.
        let (s, imm) = get(&a, &format!("{base}/repos/acme/ctrl/immutable-releases"));
        assert_eq!((s, imm["enabled"].as_bool(), imm["enforced_by_owner"].as_bool()), (200, Some(false), Some(false)));
        assert_eq!(put(&a, &format!("{base}/repos/acme/ctrl/immutable-releases"), json!({})).0, 204);
        assert_eq!(get(&a, &format!("{base}/repos/acme/ctrl/immutable-releases")).1["enabled"], true);
        assert_eq!(delete(&a, &format!("{base}/repos/acme/ctrl/immutable-releases")).0, 204);
        assert_eq!(get(&a, &format!("{base}/repos/acme/ctrl/immutable-releases")).1["enabled"], false);

        // Direct collaborators vs default endpoint.
        let (s, direct) = get(&a, &format!("{base}/repos/acme/ctrl/collaborators?affiliation=direct"));
        assert_eq!((s, direct.as_array().unwrap().len()), (200, 3));
        assert_eq!(direct[0]["login"], "mona-dev");
        assert_eq!(direct[0]["role_name"], "admin");

        // Update existing collaborator permission -> 204, role_name mapped.
        assert_eq!(
            put(&a, &format!("{base}/repos/acme/ctrl/collaborators/linus-k"), json!({ "permission": "pull" })).0,
            204
        );
        let (_, direct) = get(&a, &format!("{base}/repos/acme/ctrl/collaborators?affiliation=direct"));
        let linus = direct.as_array().unwrap().iter().find(|c| c["login"] == "linus-k").unwrap();
        assert_eq!(linus["role_name"], "read");

        // Unknown login "nobody" -> 404.
        assert_eq!(
            put(&a, &format!("{base}/repos/acme/ctrl/collaborators/nobody"), json!({ "permission": "push" })).0,
            404
        );

        // Non-collaborator gets an invitation (201).
        let (s, inv) = put(&a, &format!("{base}/repos/acme/ctrl/collaborators/ada"), json!({ "permission": "push" }));
        assert_eq!(s, 201);
        assert_eq!(inv["invitee"]["login"], "ada");
        assert_eq!(inv["permissions"], "write");

        // Remove collaborator -> 204.
        assert_eq!(delete(&a, &format!("{base}/repos/acme/ctrl/collaborators/grace-h")).0, 204);
        let (_, direct) = get(&a, &format!("{base}/repos/acme/ctrl/collaborators?affiliation=direct"));
        assert_eq!(direct.as_array().unwrap().len(), 2);

        // Invitations: initial priya-ops + newly added ada.
        let (s, invs) = get(&a, &format!("{base}/repos/acme/ctrl/invitations"));
        assert_eq!((s, invs.as_array().unwrap().len()), (200, 2));
        assert_eq!(invs[0]["invitee"]["login"], "priya-ops");
        let priya_id = invs[0]["id"].as_u64().unwrap();
        let (s, patched) =
            patch(&a, &format!("{base}/repos/acme/ctrl/invitations/{priya_id}"), json!({ "permissions": "maintain" }));
        assert_eq!((s, patched["permissions"].as_str()), (200, Some("maintain")));
        assert_eq!(delete(&a, &format!("{base}/repos/acme/ctrl/invitations/{priya_id}")).0, 204);
        assert_eq!(get(&a, &format!("{base}/repos/acme/ctrl/invitations")).1.as_array().unwrap().len(), 1);

        // Teams: User repo returns [], Org repo returns 2 teams; PUT/DELETE update it.
        let (s, user_teams) = get(&a, &format!("{base}/repos/mona-dev/website/teams"));
        assert_eq!((s, user_teams.as_array().unwrap().len()), (200, 0));
        let (s, org_teams) = get(&a, &format!("{base}/repos/acme/ctrl/teams"));
        assert_eq!((s, org_teams.as_array().unwrap().len()), (200, 2));
        assert_eq!(
            put(&a, &format!("{base}/orgs/acme/teams/docs/repos/acme/ctrl"), json!({ "permission": "maintain" })).0,
            204
        );
        assert_eq!(get(&a, &format!("{base}/repos/acme/ctrl/teams")).1.as_array().unwrap().len(), 3);
        assert_eq!(delete(&a, &format!("{base}/orgs/acme/teams/design/repos/acme/ctrl")).0, 204);
        assert_eq!(get(&a, &format!("{base}/repos/acme/ctrl/teams")).1.as_array().unwrap().len(), 2);
    }

    #[test]
    fn interaction_limits_and_pull_creation_cap() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());

        // Interaction limits lifecycle.
        let (s, empty) = get(&a, &format!("{base}/repos/mona-dev/website/interaction-limits"));
        assert_eq!((s, empty), (200, json!({})));
        let (s, active) = put(
            &a,
            &format!("{base}/repos/mona-dev/website/interaction-limits"),
            json!({ "limit": "existing_users", "expiry": "one_week" }),
        );
        assert_eq!(s, 200);
        assert_eq!(active["limit"], "existing_users");
        assert_eq!(active["origin"], "repository");
        assert!(active["expires_at"].as_str().unwrap().ends_with('Z'));
        assert_eq!(delete(&a, &format!("{base}/repos/mona-dev/website/interaction-limits")).0, 204);
        assert_eq!(get(&a, &format!("{base}/repos/mona-dev/website/interaction-limits")).1, json!({}));

        // Moonbase org conflict (409).
        assert_eq!(post(&a, &format!("{base}/orgs/moonbase/repos"), json!({ "name": "sec", "private": true })).0, 201);
        let (s, conflict) = put(
            &a,
            &format!("{base}/repos/moonbase/sec/interaction-limits"),
            json!({ "limit": "contributors_only", "expiry": "one_day" }),
        );
        assert_eq!((s, conflict["message"].as_str()), (409, Some("Conflict")));

        // Pull request creation cap.
        let (s, cap) = get(&a, &format!("{base}/repos/mona-dev/website/interaction-limits/pulls/creation-cap"));
        assert_eq!(s, 200);
        assert_eq!(cap, json!({ "enabled": false, "max_open_pull_requests": 5, "include_drafts": false }));

        let (s, updated) = patch(
            &a,
            &format!("{base}/repos/mona-dev/website/interaction-limits/pulls/creation-cap"),
            json!({ "enabled": true, "max_open_pull_requests": 20 }),
        );
        assert_eq!(s, 200);
        assert_eq!(updated, json!({ "enabled": true, "max_open_pull_requests": 20, "include_drafts": false }));

        // Out-of-range cap -> 422.
        assert_eq!(
            patch(
                &a,
                &format!("{base}/repos/mona-dev/website/interaction-limits/pulls/creation-cap"),
                json!({ "max_open_pull_requests": 0 }),
            )
            .0,
            422
        );
        assert_eq!(
            patch(
                &a,
                &format!("{base}/repos/mona-dev/website/interaction-limits/pulls/creation-cap"),
                json!({ "max_open_pull_requests": 1001 }),
            )
            .0,
            422
        );
    }
}
