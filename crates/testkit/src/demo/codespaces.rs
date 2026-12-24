//! Demo codespaces. A change takes a few reads to finish.
use super::{
    DemoState, Recorded,
    data::{ago, now_iso},
    pct_decode_lossy,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use crypto_box::SecretKey;
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Mutex};

type Reply = (u16, Vec<(String, String)>, Value);
#[derive(Default)]
pub(super) struct Spaces {
    entries: Vec<Entry>,
    secrets: Vec<Value>,
    selected: HashMap<String, Vec<u64>>,
    next: u64,
}

struct Entry {
    space: Value,
    reads: u8,
    export: Option<Value>,
}

impl Entry {
    fn read(&mut self) -> Value {
        if self.reads > 0 {
            self.reads -= 1;
        } else if matches!(self.space["state"].as_str(), Some("Starting" | "Provisioning" | "ShuttingDown")) {
            self.space["state"] = json!(if self.space["state"] == "ShuttingDown" { "Shutdown" } else { "Available" });
            self.space["pending_operation"] = json!(false);
            self.space["updated_at"] = json!(now_iso());
        }
        self.space.clone()
    }
}

fn machines() -> Vec<Value> {
    let sizes = [
        (2, "basicLinux32gb", 32),
        (4, "standardLinux32gb", 32),
        (8, "premiumLinux", 64),
        (16, "largePremiumLinux", 128),
    ];
    sizes
        .into_iter()
        .map(|(cores, name, storage)| {
            json!({
                "name": name, "display_name": format!("{cores} cores"),
                "operating_system": "linux", "cpus": cores,
                "storage_in_bytes": storage * (1u64 << 30),
                "memory_in_bytes": cores * (4u64 << 30),
                "prebuild_availability": "none"
            })
        })
        .collect()
}

const PATH: &str = ".devcontainer/devcontainer.json";

fn entry(id: u64, repo: &Value, name: &str, branch: &str, state: &str, age: u64) -> Entry {
    let owner = json!({"login":"mona-dev","id":1});
    let space = json!({
        "id": id, "name": name, "display_name": null, "repository": repo, "owner": owner, "billable_owner": owner,
        "machine": machines()[1], "devcontainer_path": PATH, "created_at": ago(age + 3600),
        "updated_at": ago(age), "last_used_at": ago(age), "state": state,
        "git_status": {
            "ref": branch, "ahead": 0, "behind": 0, "has_unpushed_changes": false, "has_uncommitted_changes": false
        },
        "location": "EastUs", "idle_timeout_minutes": 30, "retention_period_minutes": 43200,
        "retention_expires_at": null, "web_url": format!("https://{name}.github.dev"),
        "pending_operation": state == "Provisioning", "pending_operation_disabled_reason": null,
        "pulls_url": null, "idle_timeout_notice": null, "last_known_stop_notice": null
    });
    Entry { space, reads: 0, export: None }
}

pub(super) fn build(repos: &HashMap<String, Value>) -> Spaces {
    let mut active = entry(1, &repos["acme/rocket"], "bright-orbit", "main", "Available", 300);
    active.space["display_name"] = json!("Launch tests");
    let mut dirty = entry(2, &repos["moonbase/cli"], "quiet-moon", "fix/output", "Shutdown", 259200);
    dirty.space["git_status"] =
        json!({"ref":"fix/output","ahead":2,"behind":0,"has_unpushed_changes":true,"has_uncommitted_changes":true});
    let mut review = entry(3, &repos["acme/website"], "blue-sky", "feat/pricing-refresh", "Shutdown", 86400);
    review.space["pulls_url"] = json!("https://api.github.com/repos/acme/website/pulls/7");
    let old = entry(4, &repos["acme/rocket"], "distant-star", "main", "Archived", 864000);
    Spaces { entries: vec![active, dirty, review, old], next: 5, ..Default::default() }
}

pub(super) fn handle(state: &Mutex<DemoState>, rec: &Recorded) -> Option<Reply> {
    let path = rec.path.split('?').next()?;
    let parts: Vec<_> = path.trim_matches('/').split('/').collect();
    let method = rec.method.as_str();
    let (repo, pull, rest) = match parts.as_slice() {
        ["user", "codespaces", rest @ ..] => (None, None, rest),
        ["repos", o, r, "codespaces", rest @ ..] if matches!(rest, [] | ["machines" | "new" | "devcontainers"]) => {
            (Some(format!("{o}/{r}")), None, rest)
        }
        ["repos", o, r, "pulls", n, "codespaces"] => (Some(format!("{o}/{r}")), Some(*n), &[][..]),
        _ => return None,
    };
    let mut st = state.lock().unwrap();
    let user = st.user_for(rec.authorization.as_deref())?;
    if let Ok(scopes) = std::env::var("DEMO_SCOPES").or_else(|_| std::env::var("OXEL_FAKE_SCOPES"))
        && !scopes.split([',', ' ']).any(|s| s == "codespace")
    {
        return Some((
            403,
            vec![("X-OAuth-Scopes".into(), scopes), ("X-Accepted-OAuth-Scopes".into(), "codespace".into())],
            json!({"message":"Resource not accessible by integration"}),
        ));
    }
    let mut body: Value = serde_json::from_str(&rec.body).unwrap_or_default();
    let (status, value) = if user["login"] != "mona-dev" {
        if method == "GET" && rest.is_empty() && repo.is_none() {
            (200, json!({"total_count":0,"codespaces":[]}))
        } else {
            missing()
        }
    } else if let Some(repo) = repo {
        if repo == "moonbase/api" && matches!((method, rest), ("POST", []) | ("GET", ["machines" | "new"])) {
            (403, json!({"message":"Codespaces has been disabled for this organization."}))
        } else if let Some(repository) = st.repos.get(&repo).cloned() {
            match (method, rest) {
                ("GET", ["machines"]) => machine_list(),
                ("GET", ["new"]) => {
                    (200, json!({"billable_owner":user,"defaults":{"location":"EastUs","devcontainer_path":PATH}}))
                }
                ("GET", ["devcontainers"]) => (
                    200,
                    json!({"total_count": 2, "devcontainers": [
                        {"path": PATH, "name": "Rust", "display_name": "Rust"},
                        {"path": ".devcontainer/web/devcontainer.json", "name": "Web", "display_name": "Web"}
                    ]}),
                ),
                ("POST", []) => {
                    if body["ref"].is_null()
                        && let Some(number) = pull.and_then(|n| n.parse().ok())
                        && let Some(pr) = st.issues.get(&(repo, number)).and_then(|i| i.pr.as_ref())
                    {
                        body["ref"] = pr["head"]["ref"].clone();
                    }
                    st.codespaces.create(&repository, pull, &body)
                }
                _ => missing(),
            }
        } else {
            missing()
        }
    } else if let ["secrets", tail @ ..] = rest {
        let DemoState { codespaces, repos, .. } = &mut *st;
        codespaces.secret(method, tail, &body, repos)
    } else if let ["secrets", name, "repositories"] = rest {
        let short = |r: &Value| json!({ "id": r["id"], "full_name": r["full_name"] });
        let repos: Vec<_> = st.repos.values().map(short).collect();
        st.codespaces.receivers(method, name, &body, &repos)
    } else {
        st.codespaces.personal(method, rest, &body)
    };
    Some((status, vec![], value))
}

fn missing() -> (u16, Value) {
    (404, json!({"message":"Not Found"}))
}
fn machine_list() -> (u16, Value) {
    let all = machines();
    (200, json!({"total_count":all.len(),"machines":all}))
}
fn bad_machine() -> (u16, Value) {
    (422, json!({"message":"Choose a machine for this codespace."}))
}

impl Spaces {
    fn create(&mut self, repo: &Value, pull: Option<&str>, body: &Value) -> (u16, Value) {
        let Some(machine) = machines().into_iter().find(|m| m["name"] == body["machine"]) else { return bad_machine() };
        let id = self.next;
        self.next += 1;
        let name = format!("mona-dev-{id}");
        let branch = body["ref"].as_str().or_else(|| repo["default_branch"].as_str()).unwrap_or("main");
        let mut new = entry(id, repo, &name, branch, "Provisioning", 0);
        new.reads = 3;
        new.space["machine"] = machine;
        for key in ["devcontainer_path", "location", "idle_timeout_minutes", "retention_period_minutes", "display_name"]
        {
            if let Some(value) = body.get(key) {
                new.space[key] = value.clone();
            }
        }
        if let Some(n) = pull {
            let full = repo["full_name"].as_str().unwrap_or_default();
            new.space["pulls_url"] = json!(format!("https://api.github.com/repos/{full}/pulls/{n}"));
        }
        let answer = new.space.clone();
        self.entries.push(new);
        (201, answer)
    }

    fn personal(&mut self, method: &str, rest: &[&str], body: &Value) -> (u16, Value) {
        if method == "GET" && rest.is_empty() {
            let list: Vec<_> = self.entries.iter_mut().map(Entry::read).collect();
            return (200, json!({"total_count":list.len(),"codespaces":list}));
        }
        let [name, tail @ ..] = rest else { return missing() };
        let name = pct_decode_lossy(name);
        let Some(i) = self.entries.iter().position(|e| e.space["name"] == name) else { return missing() };
        let e = &mut self.entries[i];
        match (method, tail) {
            ("GET", []) => (200, e.read()),
            ("GET", ["machines"]) => machine_list(),
            ("DELETE", []) => {
                self.entries.remove(i);
                (202, Value::Null)
            }
            ("POST", [action @ ("start" | "stop")]) => {
                let start = *action == "start";
                e.space["state"] = json!(if start { "Starting" } else { "ShuttingDown" });
                e.space["pending_operation"] = json!(true);
                e.space["updated_at"] = json!(now_iso());
                if start {
                    e.space["last_used_at"] = json!(now_iso());
                }
                e.reads = 2;
                (if start { 200 } else { 202 }, e.space.clone())
            }
            ("PATCH", []) => {
                if let Some(name) = body.get("machine") {
                    let Some(machine) = machines().into_iter().find(|m| m["name"] == *name) else {
                        return bad_machine();
                    };
                    e.space["machine"] = machine;
                }
                if let Some(title) = body.get("display_name") {
                    e.space["display_name"] = title.clone();
                }
                e.space["updated_at"] = json!(now_iso());
                (200, e.space.clone())
            }
            ("POST", ["exports"]) => {
                let export =
                    json!({"id":format!("export-{name}"),"state":"pending","branch":null,"sha":null,"html_url":null});
                e.export = Some(export.clone());
                (202, export)
            }
            ("GET", ["exports", "latest"]) => {
                let Some(export) = e.export.as_mut() else { return missing() };
                let current = export.clone();
                export["state"] = json!("succeeded");
                export["branch"] = json!(format!("codespace-{name}"));
                export["sha"] = json!("1234567890abcdef1234567890abcdef12345678");
                let repo = e.space["repository"]["full_name"].as_str().unwrap_or_default();
                export["html_url"] = json!(format!("https://github.com/{repo}/tree/codespace-{name}"));
                (200, current)
            }
            _ => missing(),
        }
    }

    /// The repositories that get a secret.
    fn receivers(&mut self, method: &str, name: &str, body: &Value, repos: &[Value]) -> (u16, Value) {
        let Some(secret) = self.secrets.iter_mut().find(|s| s["name"] == name) else { return missing() };
        if method == "PUT" {
            secret["repository_ids"] = body["selected_repository_ids"].clone();
            return (204, Value::Null);
        }
        let ids = secret["repository_ids"].as_array().cloned().unwrap_or_default();
        let chosen: Vec<_> = ids.iter().filter_map(|id| repos.iter().find(|r| r["id"] == *id)).collect();
        (200, json!({ "total_count": chosen.len(), "repositories": chosen }))
    }

    fn secret(&mut self, method: &str, tail: &[&str], body: &Value, repos: &HashMap<String, Value>) -> (u16, Value) {
        let key = SecretKey::from([7; 32]);
        match (method, tail) {
            ("GET", []) => (200, json!({"total_count":self.secrets.len(),"secrets":self.secrets})),
            ("GET", ["public-key"]) => {
                (200, json!({"key_id":"demo-key","key":STANDARD.encode(key.public_key().as_bytes())}))
            }
            ("GET" | "PUT", [name, "repositories"]) => {
                let name = pct_decode_lossy(name).to_ascii_uppercase();
                let Some(ids) = self.selected.get_mut(&name) else { return missing() };
                if method == "PUT" {
                    let Ok(selected) = serde_json::from_value(body["selected_repository_ids"].clone()) else {
                        return (422, json!({"message": "Invalid repository IDs"}));
                    };
                    *ids = selected;
                    return (204, Value::Null);
                }
                let list: Vec<_> = ids.iter().filter_map(|id| repos.values().find(|r| r["id"] == *id)).collect();
                (200, json!({"total_count": list.len(), "repositories": list}))
            }
            ("PUT", [name]) => {
                let name = pct_decode_lossy(name).to_ascii_uppercase();
                if name.is_empty()
                    || name.starts_with("GITHUB_")
                    || name.as_bytes()[0].is_ascii_digit()
                    || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
                {
                    return (422, json!({"message":"Invalid secret name"}));
                }
                if body["key_id"] != "demo-key"
                    || body["encrypted_value"]
                        .as_str()
                        .and_then(|s| STANDARD.decode(s).ok())
                        .and_then(|v| key.unseal(&v).ok())
                        .is_none()
                {
                    return (422, json!({"message":"Bad request: the value isn't sealed for this key"}));
                }
                let ids = serde_json::from_value(body["selected_repository_ids"].clone()).unwrap_or_default();
                self.selected.insert(name.clone(), ids);
                let now = now_iso();
                if let Some(old) = self.secrets.iter_mut().find(|s| s["name"] == name) {
                    old["updated_at"] = json!(now);
                    if let Some(ids) = body.get("selected_repository_ids") {
                        old["repository_ids"] = ids.clone();
                    }
                    (204, Value::Null)
                } else {
                    self.secrets.push(json!({
                        "name": name, "created_at": now, "updated_at": now, "visibility": "selected",
                        "repository_ids": body["selected_repository_ids"],
                        "selected_repositories_url": format!("https://api.github.com/user/codespaces/secrets/{name}/repositories")
                    }));
                    (201, Value::Null)
                }
            }
            ("DELETE", [name]) => {
                let name = pct_decode_lossy(name).to_ascii_uppercase();
                let Some(i) = self.secrets.iter().position(|s| s["name"] == name) else { return missing() };
                self.secrets.remove(i);
                self.selected.remove(&name);
                (204, Value::Null)
            }
            _ => missing(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_demo_lists_four_and_refuses_one_repository() {
        let state = Mutex::new(super::super::data::build_state());
        let request = |method: &str, path: &str| {
            handle(
                &state,
                &Recorded {
                    method: method.into(),
                    path: path.into(),
                    authorization: Some("Bearer demo-1".into()),
                    if_none_match: None,
                    accept: None,
                    body: String::new(),
                    status: 0,
                },
            )
            .unwrap()
        };
        let (status, headers, list) = request("GET", "/user/codespaces?per_page=100");
        if status == 403 {
            assert!(headers.contains(&("X-Accepted-OAuth-Scopes".into(), "codespace".into())));
            return;
        }
        assert_eq!(list["total_count"], 4);
        for (method, suffix) in [("GET", "/new"), ("GET", "/machines"), ("POST", "")] {
            assert_eq!(request(method, &format!("/repos/moonbase/api/codespaces{suffix}")).0, 403);
        }
    }

    #[test]
    fn a_secret_keeps_only_its_name_dates_and_repository_access() {
        let mut spaces = Spaces::default();
        let repos = HashMap::from([("acme/rocket".into(), json!({"id": 1, "full_name": "acme/rocket"}))]);
        let key = SecretKey::from([7; 32]).public_key();
        let sealed = key.seal(&mut crypto_box::aead::OsRng, b"demo").unwrap();
        let body =
            json!({"key_id": "demo-key", "encrypted_value": STANDARD.encode(sealed), "selected_repository_ids": [1]});
        let mut request = |method, tail: &[&str], body: &Value| spaces.secret(method, tail, body, &repos);
        assert_eq!(request("PUT", &["TOKEN"], &body).0, 201);
        assert_eq!(request("PUT", &["TOKEN"], &body).0, 204);
        let list = request("GET", &[], &Value::Null).1;
        assert_eq!(list["total_count"], 1);
        assert!(list["secrets"][0].get("encrypted_value").is_none());
        let access = request("GET", &["TOKEN", "repositories"], &Value::Null).1;
        assert_eq!(access["repositories"][0]["full_name"], "acme/rocket");
        assert_eq!(request("DELETE", &["TOKEN"], &Value::Null).0, 204);
        assert_eq!(request("GET", &[], &Value::Null).1["total_count"], 0);
    }

    #[test]
    fn only_reads_of_the_codespace_or_list_advance_a_change() {
        let mut spaces = Spaces { next: 1, ..Default::default() };
        let repo = json!({"full_name":"acme/rocket","default_branch":"main"});
        assert_eq!(spaces.create(&repo, None, &Value::Null).0, 422);
        let (status, new) = spaces.create(&repo, Some("42"), &json!({"machine":"basicLinux32gb"}));
        assert_eq!(status, 201);
        let name = new["name"].as_str().unwrap();
        let mut request = |method, tail: &[&str]| spaces.personal(method, tail, &Value::Null).1;
        for _ in 0..3 {
            assert_eq!(request("GET", &[name])["state"], "Provisioning");
        }
        assert_eq!(request("GET", &[name])["state"], "Available");
        for (action, during, after) in [("stop", "ShuttingDown", "Shutdown"), ("start", "Starting", "Available")] {
            request("POST", &[name, action]);
            assert_eq!(request("GET", &[name, "machines"])["total_count"], 4);
            assert_eq!(request("GET", &[])["codespaces"][0]["state"], during);
            assert_eq!(request("GET", &[name])["state"], during);
            assert_eq!(request("GET", &[name])["state"], after);
        }
        request("POST", &[name, "exports"]);
        assert_eq!(request("GET", &[name, "exports", "latest"])["state"], "pending");
        assert_eq!(request("GET", &[name, "exports", "latest"])["state"], "succeeded");
        request("DELETE", &[name]);
        assert_eq!(request("GET", &[])["total_count"], 0);
    }
}
