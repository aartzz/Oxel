//! Invented spaces of Copilot, one of the user and some of organizations.

use serde_json::{Value, json};

use super::{DemoState, agents::Plan, data};

struct Space {
    /// As GitHub sends it, without its resources.
    shown: Value,
    resources: Vec<Value>,
}

pub struct DemoSpaces(Vec<Space>);

const KINDS: [&str; 5] = ["repository", "github_file", "free_text", "github_issue", "github_pull_request"];

fn hours(n: u64) -> String {
    data::ago(n * 3600)
}

fn owner(login: &str) -> Value {
    match login {
        "acme" => data::user(1000, "acme", "acme", "Organization"),
        "moonbase" => data::user(1001, "moonbase", "moonbase", "Organization"),
        "sam-work" => data::user(2, "sam-work", "Sam Work", "User"),
        login => data::user(1, login, "Mona Dev", "User"),
    }
}

fn resource(id: u64, kind: &str, metadata: Value) -> Value {
    json!({"id": id, "resource_type": kind, "copilot_chat_attachment_id": null, "metadata": metadata,
        "created_at": hours(50), "updated_at": hours(50)})
}

fn space(id: u64, number: u64, of: &str, settings: &Value) -> Space {
    let mut shown = json!({
        "id": id, "number": number, "name": "", "description": null, "general_instructions": null,
        "base_role": "no_access", "owner": owner(of), "creator": owner("mona-dev"), "created_at": hours(0),
        "updated_at": hours(0), "html_url": format!("https://github.com/copilot/spaces/{of}/{number}"),
    });
    set(&mut shown, settings);
    Space { shown, resources: vec![] }
}

fn set(shown: &mut Value, settings: &Value) {
    for key in ["name", "description", "general_instructions", "base_role", "updated_at"] {
        if let Some(value) = settings.get(key) {
            shown[key] = value.clone();
        }
    }
}

pub fn build() -> DemoSpaces {
    let mut launch = space(
        7001,
        1,
        "acme",
        &json!({"name": "Launch readiness", "description": "What has to be true before the rocket leaves",
            "general_instructions": "Answer from the checklist first. Name the file a number comes from.\n\nNever guess \
                a thrust value.",
            "base_role": "writer", "updated_at": hours(3)}),
    );
    launch.resources = vec![
        resource(101, "repository", json!({"repository_id": 101})),
        resource(102, "github_file", json!({"repository_id": 101, "file_path": "README.md", "sha": "abc123"})),
        resource(103, "github_issue", json!({"repository_id": 101, "number": 38})),
        resource(104, "github_pull_request", json!({"repository_id": 101, "number": 42})),
        resource(
            105,
            "free_text",
            json!({"name": "Checklist", "text": "1. Valves closed\n2. Telemetry green for ten minutes\n3. Ada said go"}),
        ),
        resource(106, "uploaded_text_file", json!({"name": "thrust.csv", "text": "second,newton\n0,0\n1,4200"})),
        // GitHub may invent kinds.
        resource(107, "moon_rock", json!({"name": "Sample 7"})),
    ];
    let words = space(
        7002,
        2,
        "acme",
        &json!({"name": "Words for the website", "base_role": "reader", "updated_at": hours(24 * 9)}),
    );
    let mut notes = space(
        7003,
        1,
        "mona-dev",
        &json!({"name": "Learning Rust", "description": "Notes and examples", "updated_at": hours(30)}),
    );
    notes.resources =
        vec![resource(108, "free_text", json!({"name": "Borrowing", "text": "One writer or many readers."}))];
    DemoSpaces(vec![launch, words, notes])
}

/// What GitHub has against these settings.
fn trouble(body: &Value, org: bool) -> Option<&'static str> {
    if body["name"].as_str().is_some_and(|name| name.trim().is_empty()) {
        return Some("Name can't be blank");
    }
    if body["general_instructions"].as_str().is_some_and(|text| text.chars().count() > 4000) {
        return Some("General instructions is too long (maximum is 4000 characters)");
    }
    match body["base_role"].as_str() {
        None | Some("no_access" | "reader") => None,
        Some("writer" | "admin") if org => None,
        Some(_) => Some("Base role is not included in the list"),
    }
}

/// Makes, changes and removes resources, all of them or none.
fn change(st: &mut DemoState, at: usize, all: &[Value]) -> Result<(), &'static str> {
    let mut now = st.agents.spaces.0[at].resources.clone();
    for new in all {
        let found = now.iter().position(|r| r["id"] == new["id"]);
        match found {
            None if !new["id"].is_null() => return Err("Resource not found"),
            Some(i) if new["_destroy"] == true => drop(now.remove(i)),
            Some(i) => {
                for (key, value) in new["metadata"].as_object().into_iter().flatten() {
                    now[i]["metadata"][key] = value.clone();
                }
            }
            None => {
                let kind = new["resource_type"].as_str().unwrap_or_default();
                let metadata = &new["metadata"];
                if !KINDS.contains(&kind) {
                    return Err("Resource type is not included in the list");
                }
                let repo = st.repos.values().find(|r| r["id"] == metadata["repository_id"]);
                let repo = repo.and_then(|r| r["full_name"].as_str()).map(String::from);
                let number = metadata["number"].as_u64();
                let there = match (kind, repo) {
                    ("free_text", _) => metadata["text"].as_str().is_some_and(|text| !text.is_empty()),
                    (_, None) => false,
                    ("github_issue" | "github_pull_request", Some(repo)) => {
                        let thread = number.and_then(|number| st.issues.get(&(repo, number)));
                        thread.is_some_and(|thread| thread.pr.is_some() == (kind == "github_pull_request"))
                    }
                    ("github_file", _) => metadata["file_path"].as_str().is_some_and(|path| !path.is_empty()),
                    _ => true,
                };
                if !there {
                    return Err("Resource could not be found");
                }
                now.push(resource(st.next_id(), kind, metadata.clone()));
            }
        }
    }
    st.agents.spaces.0[at].resources = now;
    Ok(())
}

/// Answers `/users/{login}/copilot-spaces…` and the same of organizations. `rest` is what comes after it.
pub(super) fn handle(
    st: &mut DemoState,
    method: &str,
    (kind, login): (&str, &str),
    rest: &[&str],
    body: &Value,
    who: &Value,
) -> Option<(u16, Value)> {
    let refused = |status: u16, why: &str| Some((status, json!({"message": why})));
    let missing = refused(404, "Not Found");
    let org = kind == "orgs";
    let is_org = matches!(login, "acme" | "moonbase");
    if st.agents.copilot.plan == Plan::None {
        return refused(403, "Copilot is not enabled for this account.");
    }
    if org != is_org {
        return missing;
    }
    let mine = org || who["login"] == login;
    let of = |space: &Space| space.shown["owner"]["login"] == login;
    let seen = |space: &Space| of(space) && (mine || space.shown["base_role"] == "reader");
    let whole = |space: &Space| {
        let mut shown = space.shown.clone();
        shown["resources_attributes"] = space.resources.clone().into();
        shown
    };
    if method != "GET" {
        if !mine {
            return refused(403, "You can only change your own spaces.");
        }
        if let Some(why) = trouble(body, org) {
            return refused(422, why);
        }
    }
    let resources = body["resources_attributes"].as_array().cloned().unwrap_or_default();
    match (method, rest) {
        ("GET", []) => {
            let all: Vec<_> = st.agents.spaces.0.iter().filter(|s| seen(s)).map(whole).collect();
            Some((200, json!({"spaces": all})))
        }
        ("POST", []) if body["name"].is_null() => refused(422, "Name can't be blank"),
        ("POST", []) => {
            let numbers = st.agents.spaces.0.iter().filter(|s| of(s)).filter_map(|s| s.shown["number"].as_u64());
            let number = numbers.max().unwrap_or(0) + 1;
            let new = space(st.next_id(), number, login, body);
            st.agents.spaces.0.push(new);
            let at = st.agents.spaces.0.len() - 1;
            if let Err(why) = change(st, at, &resources) {
                st.agents.spaces.0.pop();
                return refused(422, why);
            }
            Some((201, whole(&st.agents.spaces.0[at])))
        }
        (_, [number, rest @ ..]) => {
            let number: u64 = number.parse().ok()?;
            let Some(at) = st.agents.spaces.0.iter().position(|s| seen(s) && s.shown["number"] == number) else {
                return missing;
            };
            match (method, rest) {
                ("GET", []) => Some((200, whole(&st.agents.spaces.0[at]))),
                ("GET", ["resources"]) => Some((200, json!({"resources": st.agents.spaces.0[at].resources}))),
                ("PUT", []) => {
                    if let Err(why) = change(st, at, &resources) {
                        return refused(422, why);
                    }
                    let space = &mut st.agents.spaces.0[at];
                    set(&mut space.shown, body);
                    space.shown["updated_at"] = hours(0).into();
                    Some((200, whole(space)))
                }
                // That needs the permission `user`, which Oxel's sign-in doesn't have.
                ("DELETE", []) if !org => missing,
                ("DELETE", []) => {
                    st.agents.spaces.0.remove(at);
                    Some((204, json!({})))
                }
                // Changing something here needs `write:user` or `write:org`, which it doesn't have either.
                _ => missing,
            }
        }
        _ => missing,
    }
}

/// Answers `/repositories/{id}`.
pub(super) fn repository(st: &DemoState, id: &str) -> Option<(u16, Value)> {
    let id: u64 = id.parse().ok()?;
    let repo = st.repos.values().find(|r| r["id"] == id).cloned();
    Some(repo.map_or((404, json!({"message": "Not Found"})), |repo| (200, repo)))
}
