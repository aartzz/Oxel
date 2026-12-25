//! The inbox beyond issues and pull requests.

use serde_json::{Value, json};

use super::{DemoState, data};

const REPO: &str = "acme/rocket";
pub(super) const OTHER_KINDS: usize = 9;

/// Kind, title, reason, and where the API has it. A gist's and a commit's address is filled in.
const KINDS: [(&str, &str, &str, &str); OTHER_KINDS] = [
    ("Discussion", "Ideas for the next release", "subscribed", ""),
    ("Discussion", "A title from before it was renamed", "mention", ""),
    ("WorkflowRun", "ada requested your review to deploy to an environment", "approval_requested", ""),
    ("Commit", "Stream telemetry", "author", "commit"),
    ("Gist", "Notes about valves", "comment", "gist"),
    ("RepositoryVulnerabilityAlert", "Your repository has a vulnerable dependency", "security_alert", ""),
    ("RepositoryDependabotAlertsThread", "Alerts for acme/rocket", "security_alert", ""),
    ("RepositoryInvitation", "Invitation to join acme/probe from ada", "invitation", ""),
    ("TeamDiscussion", "Welcome to the team", "team_mention", ""),
];

/// Adds one of every other kind that GitHub has, below everything else.
pub(super) fn install(st: &mut DemoState) {
    let repo = st.repos[REPO].clone();
    let gist = st.gists.first_id();
    let run = st.actions.last_failure("CI", "main");
    let Some(list) = st.notifications.get_mut(&1) else { return };
    // GitHub tells about a run moments after its end.
    if let (Some(n), Some(at)) = (list.iter_mut().find(|n| n["id"] == "104"), run) {
        n["updated_at"] = json!(at);
    }
    for (i, (kind, title, reason, about)) in KINDS.into_iter().enumerate() {
        let at = data::ago(16 * 86400 + i as u64 * 60);
        let mut n = data::notif(&(150 + i).to_string(), &repo, kind, None, title, reason, false, at);
        let path = match about {
            "commit" => format!("repos/{REPO}/commits/{}", super::code::SHA_HEAD),
            "gist" => format!("gists/{gist}"),
            _ => String::new(),
        };
        if !path.is_empty() {
            n["subject"]["url"] = json!(format!("https://api.github.com/{path}"));
        }
        list.push(n);
    }
    list.sort_by(|a, b| text(b).cmp(text(a)));
}

/// Marks everything as read that had no news since the time in `body`.
pub(super) fn mark_all(st: &mut DemoState, user: &Value, repo: Option<&str>, body: &str) -> (u16, Value) {
    let body: Value = serde_json::from_str(body).unwrap_or_default();
    let up_to = body["last_read_at"].as_str().unwrap_or("9");
    let list = st.notifications.get_mut(&user["id"].as_u64().unwrap_or(1));
    for n in list.into_iter().flatten() {
        if text(n) <= up_to && repo.is_none_or(|r| n["repository"]["full_name"] == r) {
            n["unread"] = json!(false);
        }
    }
    (205, json!({}))
}

/// Two repositories, one invitation that ran out, and an organization.
pub(super) fn invited() -> (Vec<Value>, Vec<Value>) {
    let ada = data::user(21, "ada", "Ada", "User");
    let repo = |id: u64, name: &str, role: &str, expired: bool| {
        json!({
            "id": id, "inviter": ada, "invitee": data::user(1, "mona-dev", "Mona Dev", "User"),
            "permissions": role, "expired": expired, "created_at": data::days_ago(if expired { 9 } else { 2 }),
            "repository": { "id": id, "full_name": name, "private": true, "owner": ada },
        })
    };
    let moon = json!({ "state": "pending", "role": "member", "organization": { "login": "moonwalkers" } });
    (vec![repo(7001, "acme/probe", "write", false), repo(7002, "ada/old-notes", "read", true)], vec![moon])
}

/// Lists and answers invitations. Joining an organization needs a permission that Oxel doesn't ask for.
pub(super) fn invitations(st: &mut DemoState, method: &str, at: &[&str], user: &Value) -> Option<(u16, Value)> {
    if user["id"] != 1 {
        return (method == "GET").then(|| (200, json!([])));
    }
    let (repos, orgs) = &mut st.invited;
    match (method, at) {
        ("GET", ["repository_invitations"]) => Some((200, json!(repos))),
        ("GET", ["memberships", "orgs"]) => Some((200, json!(orgs))),
        ("PATCH" | "DELETE", ["repository_invitations", id]) => {
            let before = repos.len();
            repos.retain(|i| i["id"].as_u64() != id.parse().ok());
            Some(if repos.len() < before { (204, Value::Null) } else { (404, json!({ "message": "Not Found" })) })
        }
        ("PATCH", ["memberships", "orgs", _]) => {
            Some((403, json!({ "message": "This API operation needs the \"write:org\" scope." })))
        }
        _ => None,
    }
}

fn text(n: &Value) -> &str {
    n["updated_at"].as_str().unwrap_or_default()
}
