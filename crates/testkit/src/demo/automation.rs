//! Demo repository secrets, variables, environments, deployment branch policies, and workflow texts.

use std::collections::HashMap;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use crypto_box::SecretKey;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::settings::{check_admin, check_repo, validation_error};
use super::{DemoState, data, repos};

const KEY_ID: &str = "demo-key";

const WEBSITE_CI: &str = r#"name: CI
on: [push, pull_request]

jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v5
      - uses: actions/setup-node@v4
        with:
          node-version: ${{ vars.NODE_VERSION }}
      - run: npm ci
        env:
          NODE_AUTH_TOKEN: ${{ secrets.NPM_TOKEN }}
      - run: npm test
"#;

const WEBSITE_DEPLOY: &str = r#"name: Deploy
on:
  push:
    branches: [main]

jobs:
  deploy:
    runs-on: ubuntu-latest
    environment: production
    steps:
      - uses: actions/checkout@v5
      - run: ./deploy.sh
        env:
          DEPLOY_KEY: ${{ secrets.DEPLOY_KEY }}
          REGION: ${{ vars.REGION }}
"#;

pub struct DemoAutomation {
    pub(super) secrets: HashMap<(String, String), Vec<Value>>,
    variables: HashMap<(String, String), Vec<Value>>,
    environments: HashMap<String, Vec<Value>>,
    patterns: HashMap<(String, String), Vec<Value>>,
}

impl Default for DemoAutomation {
    fn default() -> Self {
        let mut secrets = HashMap::new();
        let mut variables = HashMap::new();
        let mut environments = HashMap::new();
        let mut patterns = HashMap::new();

        let secret = |name: &str, created: &str, updated: &str| json!({ "name": name, "created_at": created, "updated_at": updated });
        let var = |name: &str, value: &str, created: &str, updated: &str| json!({ "name": name, "value": value, "created_at": created, "updated_at": updated });

        let site = "mona-dev/website";
        secrets.insert(
            (site.into(), "actions".into()),
            vec![
                secret("DEPLOY_KEY", "2026-12-01T10:00:00Z", "2026-12-12T08:00:00Z"),
                secret("NPM_TOKEN", "2026-12-02T09:00:00Z", "2026-12-15T11:30:00Z"),
                secret("OLD_TOKEN", "2026-12-03T12:00:00Z", "2026-12-03T12:00:00Z"),
            ],
        );
        secrets.insert(
            (site.into(), "dependabot".into()),
            vec![secret("NPM_TOKEN", "2026-12-04T09:00:00Z", "2026-12-14T10:00:00Z")],
        );
        secrets.insert(
            (site.into(), "environments/production".into()),
            vec![secret("DEPLOY_KEY", "2026-12-05T10:00:00Z", "2026-12-16T15:00:00Z")],
        );

        variables.insert(
            (site.into(), "actions".into()),
            vec![
                var("NODE_VERSION", "22", "2026-12-01T10:00:00Z", "2026-12-10T09:00:00Z"),
                var("REGION", "eu-west-1", "2026-12-02T10:00:00Z", "2026-12-11T09:00:00Z"),
                var("UNUSED_FLAG", "yes", "2026-12-03T10:00:00Z", "2026-12-03T10:00:00Z"),
            ],
        );
        variables.insert(
            (site.into(), "environments/production".into()),
            vec![var("REGION", "eu-central-1", "2026-12-05T10:00:00Z", "2026-12-16T15:00:00Z")],
        );

        environments.insert(
            site.into(),
            vec![
                json!({
                    "id": 71,
                    "name": "production",
                    "html_url": "https://github.com/mona-dev/website/deployments/activity_log?environments_filter=production",
                    "created_at": "2026-12-01T10:00:00Z",
                    "updated_at": "2026-12-18T14:00:00Z",
                    "can_admins_bypass": true,
                    "protection_rules": [
                        { "id": 711, "type": "wait_timer", "wait_timer": 10 },
                        {
                            "id": 712,
                            "type": "required_reviewers",
                            "prevent_self_review": false,
                            "reviewers": [
                                {
                                    "type": "User",
                                    "reviewer": { "id": 3, "login": "ada", "name": "Ada Lin", "avatar_url": "", "type": "User" }
                                }
                            ]
                        },
                        { "id": 713, "type": "branch_policy" }
                    ],
                    "deployment_branch_policy": {
                        "protected_branches": false,
                        "custom_branch_policies": true
                    }
                }),
                json!({
                    "id": 72,
                    "name": "preview",
                    "html_url": "https://github.com/mona-dev/website/deployments/activity_log?environments_filter=preview",
                    "created_at": "2026-12-05T09:00:00Z",
                    "updated_at": "2026-12-05T09:00:00Z",
                    "can_admins_bypass": true,
                    "protection_rules": [],
                    "deployment_branch_policy": null
                }),
            ],
        );
        patterns.insert(
            (site.into(), "production".into()),
            vec![
                json!({ "id": 7101, "name": "main", "type": "branch" }),
                json!({ "id": 7102, "name": "release/*", "type": "branch" }),
            ],
        );

        let rocket = "acme/rocket";
        secrets.insert(
            (rocket.into(), "actions".into()),
            vec![
                secret("NPM_TOKEN", "2026-12-01T08:00:00Z", "2026-12-10T08:00:00Z"),
                secret("SIGNING_KEY", "2026-12-02T08:00:00Z", "2026-12-14T08:00:00Z"),
            ],
        );
        environments.insert(
            rocket.into(),
            vec![
                json!({
                    "id": 60,
                    "name": "staging",
                    "html_url": "https://github.com/acme/rocket/deployments/activity_log?environments_filter=staging",
                    "created_at": "2026-12-01T08:00:00Z",
                    "updated_at": "2026-12-01T08:00:00Z",
                    "can_admins_bypass": true,
                    "protection_rules": [],
                    "deployment_branch_policy": null
                }),
                json!({
                    "id": 61,
                    "name": "production",
                    "html_url": "https://github.com/acme/rocket/deployments/activity_log?environments_filter=production",
                    "created_at": "2026-12-01T08:00:00Z",
                    "updated_at": "2026-12-01T08:00:00Z",
                    "can_admins_bypass": true,
                    "protection_rules": [],
                    "deployment_branch_policy": null
                }),
            ],
        );

        Self { secrets, variables, environments, patterns }
    }
}

fn not_found() -> (u16, Value) {
    (404, json!({ "message": "Not Found" }))
}

fn pct_decode(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::with_capacity(s.len()), 0);
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(hi), Some(lo)) = ((b[i + 1] as char).to_digit(16), (b[i + 2] as char).to_digit(16))
        {
            out.push(((hi << 4) | lo) as u8);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn valid_var_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else { return false };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return false;
    }
    !name.to_ascii_uppercase().starts_with("GITHUB_")
}

fn has_env(st: &DemoState, repo: &str, env: &str) -> bool {
    st.automation.environments.get(repo).is_some_and(|list| list.iter().any(|e| e["name"].as_str() == Some(env)))
}

fn is_org_repo(st: &DemoState, repo: &str) -> bool {
    st.repos.get(repo).and_then(|r| r["owner"]["type"].as_str()) == Some("Organization")
}

pub fn handle(st: &mut DemoState, (method, segs, _, body): (&str, &[&str], &str, &str)) -> Option<(u16, Value)> {
    let ["repos", owner, name, rest @ ..] = segs else { return None };
    let repo = format!("{owner}/{name}");
    match (method, rest) {
        ("GET", [place @ ("actions" | "dependabot" | "codespaces" | "agents"), "secrets"]) => {
            Some(list_secrets(st, &repo, place))
        }
        ("GET", [place @ .., "secrets", "public-key"]) if holds_secrets(place) => Some(public_key(st, &repo)),
        ("PUT", [place @ .., "secrets", secret_name]) if holds_secrets(place) => {
            Some(put_secret(st, &repo, &pct_decode(&place.join("/")), secret_name, body))
        }
        ("DELETE", [place @ ("actions" | "dependabot" | "codespaces" | "agents"), "secrets", secret_name]) => {
            Some(delete_secret(st, &repo, place, secret_name))
        }

        ("GET", [place @ ("actions" | "dependabot" | "codespaces" | "agents"), "variables"]) => {
            Some(list_variables(st, &repo, place))
        }
        ("POST", [place @ ("actions" | "dependabot" | "codespaces" | "agents"), "variables"]) => {
            Some(create_variable(st, &repo, place, body))
        }
        ("PATCH", [place @ ("actions" | "dependabot" | "codespaces" | "agents"), "variables", var_name]) => {
            Some(patch_variable(st, &repo, place, var_name, body))
        }
        ("DELETE", [place @ ("actions" | "dependabot" | "codespaces" | "agents"), "variables", var_name]) => {
            Some(delete_variable(st, &repo, place, var_name))
        }

        ("GET", ["actions" | "agents", "organization-secrets"]) => Some(org_secrets(st, &repo)),
        ("GET", ["actions" | "agents", "organization-variables"]) => Some(org_variables(st, &repo)),

        ("GET", ["environments"]) => Some(list_environments(st, &repo)),
        ("GET", ["environments", env]) => Some(get_environment(st, &repo, &pct_decode(env))),
        ("PUT", ["environments", env]) => Some(put_environment(st, &repo, &pct_decode(env), body)),
        ("DELETE", ["environments", env]) => Some(delete_environment(st, &repo, &pct_decode(env))),

        ("GET", ["environments", env, "secrets"]) => Some(list_env_secrets(st, &repo, &pct_decode(env))),
        ("DELETE", ["environments", env, "secrets", secret_name]) => {
            Some(delete_env_secret(st, &repo, &pct_decode(env), secret_name))
        }

        ("GET", ["environments", env, "variables"]) => Some(list_env_variables(st, &repo, &pct_decode(env))),
        ("POST", ["environments", env, "variables"]) => Some(create_env_variable(st, &repo, &pct_decode(env), body)),
        ("PATCH", ["environments", env, "variables", var_name]) => {
            Some(patch_env_variable(st, &repo, &pct_decode(env), var_name, body))
        }
        ("DELETE", ["environments", env, "variables", var_name]) => {
            Some(delete_env_variable(st, &repo, &pct_decode(env), var_name))
        }

        ("GET", ["environments", env, "deployment-branch-policies"]) => {
            Some(list_patterns(st, &repo, &pct_decode(env)))
        }
        ("POST", ["environments", env, "deployment-branch-policies"]) => {
            Some(create_pattern(st, &repo, &pct_decode(env), body))
        }
        ("DELETE", ["environments", env, "deployment-branch-policies", id]) => {
            Some(delete_pattern(st, &repo, &pct_decode(env), id))
        }
        _ => None,
    }
}

fn list_secrets(st: &DemoState, repo: &str, place: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let list = st.automation.secrets.get(&(repo.into(), place.into())).cloned().unwrap_or_default();
    (200, json!({ "total_count": list.len(), "secrets": list }))
}

fn holds_secrets(place: &[&str]) -> bool {
    matches!(place, ["actions" | "dependabot" | "codespaces" | "agents"] | ["environments", _])
}

/// The demo's half of the pair that secrets are sealed for.
fn secret_key() -> SecretKey {
    SecretKey::from([7; 32])
}

fn public_key(st: &DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let key = STANDARD.encode(secret_key().public_key().as_bytes());
    (200, json!({ "key_id": KEY_ID, "key": key }))
}

/// Opens what was sealed, and keeps only its hash.
fn put_secret(st: &mut DemoState, repo: &str, place: &str, name: &str, body: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    if let Some(env) = place.strip_prefix("environments/")
        && !has_env(st, repo, env)
    {
        return not_found();
    }
    if !valid_var_name(name) {
        return validation_error("Secret names can only contain letters, digits and _");
    }
    let sent: Value = serde_json::from_str(body).unwrap_or_default();
    let sealed = sent["encrypted_value"].as_str().and_then(|text| STANDARD.decode(text).ok());
    let opened = sealed.and_then(|sealed| secret_key().unseal(&sealed).ok()).filter(|_| sent["key_id"] == KEY_ID);
    let Some(opened) = opened else { return validation_error("Bad request: the value isn't sealed for this key") };
    let hash: String = Sha256::digest(&opened).iter().map(|b| format!("{b:02x}")).collect();
    let (name, now) = (name.to_ascii_uppercase(), data::now_iso());
    let list = st.automation.secrets.entry((repo.into(), place.into())).or_default();
    match list.iter_mut().find(|s| s["name"] == name) {
        Some(old) => {
            old["updated_at"] = json!(now);
            old["demo_hash"] = json!(hash);
            (204, Value::Null)
        }
        None => {
            list.push(json!({ "name": name, "created_at": now, "updated_at": now, "demo_hash": hash }));
            (201, json!({}))
        }
    }
}

fn delete_secret(st: &mut DemoState, repo: &str, place: &str, name: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let Some(list) = st.automation.secrets.get_mut(&(repo.into(), place.into())) else {
        return not_found();
    };
    let before = list.len();
    list.retain(|s| !s["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name)));
    if list.len() == before {
        return not_found();
    }
    (204, Value::Null)
}

fn list_env_secrets(st: &DemoState, repo: &str, env: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    if !has_env(st, repo, env) {
        return not_found();
    }
    list_secrets(st, repo, &format!("environments/{env}"))
}

fn delete_env_secret(st: &mut DemoState, repo: &str, env: &str, name: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    if !has_env(st, repo, env) {
        return not_found();
    }
    delete_secret(st, repo, &format!("environments/{env}"), name)
}

fn allows_variables(place: &str) -> bool {
    matches!(place, "actions" | "agents") || place.starts_with("environments/")
}

fn list_variables(st: &DemoState, repo: &str, place: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    if !allows_variables(place) {
        return not_found();
    }
    let list = st.automation.variables.get(&(repo.into(), place.into())).cloned().unwrap_or_default();
    (200, json!({ "total_count": list.len(), "variables": list }))
}

fn create_variable(st: &mut DemoState, repo: &str, place: &str, body: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    if !allows_variables(place) {
        return not_found();
    }
    let Ok(payload) = serde_json::from_str::<Value>(body) else {
        return validation_error("Invalid JSON");
    };
    let Some(raw_name) = payload.get("name").and_then(Value::as_str) else {
        return validation_error("name is required");
    };
    if !valid_var_name(raw_name) {
        return validation_error("Invalid variable name");
    }
    let name = raw_name.to_ascii_uppercase();
    let value = payload.get("value").and_then(Value::as_str).unwrap_or("");
    let list = st.automation.variables.entry((repo.into(), place.into())).or_default();
    if list.iter().any(|v| v["name"].as_str() == Some(name.as_str())) {
        return (409, json!({ "message": "Already exists - Variable already exists" }));
    }
    let now = data::now_iso();
    list.push(json!({ "name": name, "value": value, "created_at": now, "updated_at": now }));
    (201, json!({}))
}

fn patch_variable(st: &mut DemoState, repo: &str, place: &str, target: &str, body: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    if !allows_variables(place) {
        return not_found();
    }
    let Ok(payload) = serde_json::from_str::<Value>(body) else {
        return validation_error("Invalid JSON");
    };
    let target_upper = target.to_ascii_uppercase();
    let new_name = match payload.get("name").and_then(Value::as_str) {
        Some(raw) => {
            if !valid_var_name(raw) {
                return validation_error("Invalid variable name");
            }
            Some(raw.to_ascii_uppercase())
        }
        None => None,
    };
    let Some(list) = st.automation.variables.get_mut(&(repo.into(), place.into())) else {
        return not_found();
    };
    let Some(pos) = list.iter().position(|v| v["name"].as_str() == Some(target_upper.as_str())) else {
        return not_found();
    };
    if let Some(ref renamed) = new_name
        && *renamed != target_upper
        && list.iter().any(|v| v["name"].as_str() == Some(renamed.as_str()))
    {
        return (409, json!({ "message": "Already exists - Variable already exists" }));
    }
    let entry = &mut list[pos];
    if let Some(renamed) = new_name {
        entry["name"] = json!(renamed);
    }
    if let Some(val) = payload.get("value").and_then(Value::as_str) {
        entry["value"] = json!(val);
    }
    entry["updated_at"] = json!(data::now_iso());
    (204, Value::Null)
}

fn delete_variable(st: &mut DemoState, repo: &str, place: &str, target: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    if !allows_variables(place) {
        return not_found();
    }
    let target_upper = target.to_ascii_uppercase();
    let Some(list) = st.automation.variables.get_mut(&(repo.into(), place.into())) else {
        return not_found();
    };
    let before = list.len();
    list.retain(|v| v["name"].as_str() != Some(target_upper.as_str()));
    if list.len() == before {
        return not_found();
    }
    (204, Value::Null)
}

fn list_env_variables(st: &DemoState, repo: &str, env: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    if !has_env(st, repo, env) {
        return not_found();
    }
    list_variables(st, repo, &format!("environments/{env}"))
}

fn create_env_variable(st: &mut DemoState, repo: &str, env: &str, body: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    if !has_env(st, repo, env) {
        return not_found();
    }
    create_variable(st, repo, &format!("environments/{env}"), body)
}

fn patch_env_variable(st: &mut DemoState, repo: &str, env: &str, name: &str, body: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    if !has_env(st, repo, env) {
        return not_found();
    }
    patch_variable(st, repo, &format!("environments/{env}"), name, body)
}

fn delete_env_variable(st: &mut DemoState, repo: &str, env: &str, name: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    if !has_env(st, repo, env) {
        return not_found();
    }
    delete_variable(st, repo, &format!("environments/{env}"), name)
}

fn org_secrets(st: &DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    if !is_org_repo(st, repo) {
        return (200, json!({ "total_count": 0, "secrets": [] }));
    }
    let list = vec![
        json!({ "name": "NPM_TOKEN", "created_at": "2026-12-01T09:00:00Z", "updated_at": "2026-12-10T09:00:00Z" }),
        json!({ "name": "ORG_DEPLOY_KEY", "created_at": "2026-12-02T09:00:00Z", "updated_at": "2026-12-12T09:00:00Z" }),
    ];
    (200, json!({ "total_count": list.len(), "secrets": list }))
}

fn org_variables(st: &DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    if !is_org_repo(st, repo) {
        return (200, json!({ "total_count": 0, "variables": [] }));
    }
    let list = vec![json!({
        "name": "ORG_REGION",
        "value": "us-east-1",
        "created_at": "2026-12-01T09:00:00Z",
        "updated_at": "2026-12-10T09:00:00Z",
    })];
    (200, json!({ "total_count": list.len(), "variables": list }))
}

fn list_environments(st: &DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_repo(st, repo) {
        return e;
    }
    let list = st.automation.environments.get(repo).cloned().unwrap_or_default();
    (200, json!({ "total_count": list.len(), "environments": list }))
}

fn get_environment(st: &DemoState, repo: &str, env: &str) -> (u16, Value) {
    if let Err(e) = check_repo(st, repo) {
        return e;
    }
    st.automation
        .environments
        .get(repo)
        .and_then(|list| list.iter().find(|e| e["name"].as_str() == Some(env)))
        .cloned()
        .map_or_else(not_found, |e| (200, e))
}

fn resolve_reviewer(st: &DemoState, repo: &str, kind: &str, id: u64) -> Value {
    if kind == "Team" {
        if let Some(t) = st
            .teams
            .get(repo)
            .into_iter()
            .flatten()
            .chain(st.teams.values().flatten())
            .find(|t| t["id"].as_u64() == Some(id))
        {
            return t.clone();
        }
        let known = match id {
            501 => Some(("Propulsion", "propulsion")),
            502 => Some(("Flight Software", "flight-software")),
            503 => Some(("Design", "design")),
            504 => Some(("Platform", "platform")),
            505 => Some(("Docs", "docs")),
            _ => None,
        };
        if let Some((name, slug)) = known {
            return json!({ "id": id, "name": name, "slug": slug });
        }
        return json!({ "id": id, "name": format!("team-{id}"), "slug": format!("team-{id}") });
    }

    if let Some(u) = st.users.values().chain(st.people.values().flatten()).find(|u| u["id"].as_u64() == Some(id)) {
        return u.clone();
    }
    if id == 6 {
        return json!({ "id": 6, "login": "grace-h", "avatar_url": "", "type": "User" });
    }
    json!({ "id": id, "login": format!("user-{id}"), "avatar_url": "", "type": "User" })
}

fn put_environment(st: &mut DemoState, repo: &str, env: &str, body: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let payload: Value = if body.trim().is_empty() {
        json!({})
    } else {
        match serde_json::from_str(body) {
            Ok(v) => v,
            Err(_) => return validation_error("Invalid JSON"),
        }
    };

    let wait_timer = match payload.get("wait_timer") {
        Some(v) if !v.is_null() => {
            let Some(mins) = v.as_u64() else {
                return validation_error("wait_timer must be between 0 and 43200");
            };
            if mins > 43_200 {
                return validation_error("wait_timer must be 43200 or less");
            }
            (mins > 0).then_some(mins)
        }
        _ => None,
    };

    let prevent_self_review = payload.get("prevent_self_review").and_then(Value::as_bool).unwrap_or(false);

    let reviewers = match payload.get("reviewers") {
        Some(v) if !v.is_null() => {
            let Some(list) = v.as_array() else {
                return validation_error("reviewers must be an array");
            };
            if list.len() > 6 {
                return validation_error("At most 6 reviewers are allowed");
            }
            list.iter()
                .map(|item| {
                    let kind = item.get("type").and_then(Value::as_str).unwrap_or("User");
                    let id = item.get("id").and_then(Value::as_u64).unwrap_or(0);
                    json!({ "type": kind, "reviewer": resolve_reviewer(st, repo, kind, id) })
                })
                .collect::<Vec<_>>()
        }
        _ => Vec::new(),
    };

    let branch_policy = match payload.get("deployment_branch_policy") {
        Some(v) if !v.is_null() => {
            let protected = v.get("protected_branches").and_then(Value::as_bool).unwrap_or(false);
            let custom = v.get("custom_branch_policies").and_then(Value::as_bool).unwrap_or(false);
            if protected == custom {
                return validation_error("protected_branches and custom_branch_policies cannot be equal");
            }
            Some(json!({ "protected_branches": protected, "custom_branch_policies": custom }))
        }
        _ => None,
    };

    let mut rules = Vec::new();
    if let Some(mins) = wait_timer {
        rules.push(json!({ "id": st.next_id(), "type": "wait_timer", "wait_timer": mins }));
    }
    if !reviewers.is_empty() {
        rules.push(json!({
            "id": st.next_id(),
            "type": "required_reviewers",
            "prevent_self_review": prevent_self_review,
            "reviewers": reviewers,
        }));
    }
    if branch_policy.is_some() {
        rules.push(json!({ "id": st.next_id(), "type": "branch_policy" }));
    }

    let now = data::now_iso();
    let existing = st
        .automation
        .environments
        .get(repo)
        .and_then(|list| list.iter().find(|e| e["name"].as_str() == Some(env)))
        .cloned();
    let id = existing.as_ref().and_then(|e| e["id"].as_u64()).unwrap_or_else(|| st.next_id());
    let created_at =
        existing.as_ref().and_then(|e| e["created_at"].as_str()).map(String::from).unwrap_or_else(|| now.clone());
    let can_admins_bypass = payload
        .get("can_admins_bypass")
        .and_then(Value::as_bool)
        .or_else(|| existing.as_ref().and_then(|e| e["can_admins_bypass"].as_bool()))
        .unwrap_or(true);

    let entry = json!({
        "id": id,
        "name": env,
        "html_url": format!("https://github.com/{repo}/deployments/activity_log?environments_filter={env}"),
        "created_at": created_at,
        "updated_at": now,
        "can_admins_bypass": can_admins_bypass,
        "protection_rules": rules,
        "deployment_branch_policy": branch_policy,
    });

    let list = st.automation.environments.entry(repo.into()).or_default();
    if let Some(slot) = list.iter_mut().find(|e| e["name"].as_str() == Some(env)) {
        *slot = entry.clone();
    } else {
        list.push(entry.clone());
    }
    (200, entry)
}

fn delete_environment(st: &mut DemoState, repo: &str, env: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let Some(list) = st.automation.environments.get_mut(repo) else {
        return not_found();
    };
    let before = list.len();
    list.retain(|e| e["name"].as_str() != Some(env));
    if list.len() == before {
        return not_found();
    }
    let place = format!("environments/{env}");
    st.automation.secrets.remove(&(repo.into(), place.clone()));
    st.automation.variables.remove(&(repo.into(), place));
    st.automation.patterns.remove(&(repo.into(), env.into()));
    (204, Value::Null)
}

fn list_patterns(st: &DemoState, repo: &str, env: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    if !has_env(st, repo, env) {
        return not_found();
    }
    let list = st.automation.patterns.get(&(repo.into(), env.into())).cloned().unwrap_or_default();
    (200, json!({ "total_count": list.len(), "branch_policies": list }))
}

fn create_pattern(st: &mut DemoState, repo: &str, env: &str, body: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let custom_on = st
        .automation
        .environments
        .get(repo)
        .and_then(|list| list.iter().find(|e| e["name"].as_str() == Some(env)))
        .and_then(|e| e["deployment_branch_policy"]["custom_branch_policies"].as_bool())
        .unwrap_or(false);
    if !custom_on {
        return not_found();
    }
    let Ok(payload) = serde_json::from_str::<Value>(body) else {
        return validation_error("Invalid JSON");
    };
    let Some(name) = payload.get("name").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) else {
        return validation_error("name is required");
    };
    let kind = payload.get("type").and_then(Value::as_str).unwrap_or("branch");
    let item = json!({ "id": st.next_id(), "name": name, "type": kind });
    st.automation.patterns.entry((repo.into(), env.into())).or_default().push(item.clone());
    (200, item)
}

fn delete_pattern(st: &mut DemoState, repo: &str, env: &str, id_str: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    if !has_env(st, repo, env) {
        return not_found();
    }
    let Ok(id) = id_str.parse::<u64>() else {
        return not_found();
    };
    let Some(list) = st.automation.patterns.get_mut(&(repo.into(), env.into())) else {
        return not_found();
    };
    let before = list.len();
    list.retain(|p| p["id"].as_u64() != Some(id));
    if list.len() == before {
        return not_found();
    }
    (204, Value::Null)
}

pub fn handle_graphql(st: &DemoState, query: &str, vars: &Value) -> Option<Value> {
    if !query.contains("WorkflowTexts") {
        return None;
    }
    let owner = vars.get("owner").and_then(Value::as_str).unwrap_or("");
    let name = vars.get("name").and_then(Value::as_str).unwrap_or("");
    let repo = format!("{owner}/{name}");
    if !st.repos.contains_key(&repo) {
        return Some(json!({ "data": { "repository": null } }));
    }
    let entries: Vec<Value> = if repo == "mona-dev/website" {
        vec![
            json!({ "name": "ci.yml", "object": { "text": WEBSITE_CI, "isTruncated": false } }),
            json!({ "name": "deploy.yml", "object": { "text": WEBSITE_DEPLOY, "isTruncated": false } }),
        ]
    } else if repo == "acme/rocket" || repos::code_of(st, &repo).is_some() {
        st.code
            .files
            .iter()
            .filter_map(|(path, text)| {
                let file = path.strip_prefix(".github/workflows/")?;
                if file.contains('/') {
                    return None;
                }
                Some(json!({ "name": file, "object": { "text": text, "isTruncated": false } }))
            })
            .collect()
    } else {
        Vec::new()
    };
    Some(json!({ "data": { "repository": { "object": { "entries": entries } } } }))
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
    fn variables_add_conflict_change_and_delete() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());
        let root = format!("{base}/repos/mona-dev/website");

        // Unsupported scope returns 404.
        let (s, _) = get(&a, &format!("{root}/dependabot/variables"));
        assert_eq!(s, 404);

        // Invalid names -> 422.
        let (s, _) = post(&a, &format!("{root}/actions/variables"), json!({ "name": "1BAD", "value": "x" }));
        assert_eq!(s, 422);
        let (s, _) = post(&a, &format!("{root}/actions/variables"), json!({ "name": "github_token", "value": "x" }));
        assert_eq!(s, 422);

        // Add (uppercased) and conflict -> 409.
        let (s, _) = post(&a, &format!("{root}/actions/variables"), json!({ "name": "api_host", "value": "a.test" }));
        assert_eq!(s, 201);
        let (s, err) = post(&a, &format!("{root}/actions/variables"), json!({ "name": "API_HOST", "value": "b.test" }));
        assert_eq!(s, 409);
        assert_eq!(err["message"], "Already exists - Variable already exists");

        // Patch value and rename.
        let (s, _) =
            patch(&a, &format!("{root}/actions/variables/api_host"), json!({ "name": "app_host", "value": "c.test" }));
        assert_eq!(s, 204);
        let (s, list) = get(&a, &format!("{root}/actions/variables"));
        assert_eq!(s, 200);
        assert!(
            list["variables"].as_array().unwrap().iter().any(|v| v["name"] == "APP_HOST" && v["value"] == "c.test")
        );

        // Delete.
        let (s, _) = delete(&a, &format!("{root}/actions/variables/APP_HOST"));
        assert_eq!(s, 204);
        let (s, _) = delete(&a, &format!("{root}/actions/variables/APP_HOST"));
        assert_eq!(s, 404);
    }

    #[test]
    fn environments_create_refuse_and_delete() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());
        let site = format!("{base}/repos/mona-dev/website");

        // Readers may GET environments on acme/rocket.
        let (s, rocket_envs) = get(&a, &format!("{base}/repos/acme/rocket/environments"));
        assert_eq!(s, 200);
        assert_eq!(rocket_envs["total_count"], 2);
        assert_eq!(rocket_envs["environments"][0]["id"], 60);
        assert_eq!(rocket_envs["environments"][1]["id"], 61);

        // Non-admin refused on PUT environment.
        let (s, _) = put(&a, &format!("{base}/repos/acme/rocket/environments/qa"), json!({}));
        assert_eq!(s, 403);

        // Validation refusals.
        let (s, _) = put(&a, &format!("{site}/environments/qa"), json!({ "wait_timer": 43_201 }));
        assert_eq!(s, 422);
        let seven: Vec<Value> = (1..=7).map(|id| json!({ "type": "User", "id": id })).collect();
        let (s, _) = put(&a, &format!("{site}/environments/qa"), json!({ "reviewers": seven }));
        assert_eq!(s, 422);
        let (s, _) = put(
            &a,
            &format!("{site}/environments/qa"),
            json!({ "deployment_branch_policy": { "protected_branches": true, "custom_branch_policies": true } }),
        );
        assert_eq!(s, 422);

        // Create with percent-encoded name, wait_timer, known + unknown reviewers, and branch policy.
        let (s, created) = put(
            &a,
            &format!("{site}/environments/qa%20west"),
            json!({
                "wait_timer": 15,
                "prevent_self_review": true,
                "reviewers": [
                    { "type": "User", "id": 1 },
                    { "type": "User", "id": 777 },
                    { "type": "Team", "id": 504 }
                ],
                "deployment_branch_policy": { "protected_branches": false, "custom_branch_policies": true }
            }),
        );
        assert_eq!(s, 200);
        assert_eq!(created["name"], "qa west");
        let rules = created["protection_rules"].as_array().unwrap();
        assert_eq!(rules.len(), 3);
        assert_eq!(rules[0]["wait_timer"], 15);
        assert_eq!(rules[1]["prevent_self_review"], true);
        assert_eq!(rules[1]["reviewers"][0]["reviewer"]["login"], "mona-dev");
        assert_eq!(rules[1]["reviewers"][1]["reviewer"]["login"], "user-777");
        assert_eq!(rules[1]["reviewers"][2]["reviewer"]["slug"], "platform");

        // Deleting production forgets its secrets, variables, and patterns.
        let (s, _) = delete(&a, &format!("{site}/environments/production"));
        assert_eq!(s, 204);
        let (s, _) = get(&a, &format!("{site}/environments/production"));
        assert_eq!(s, 404);
        let (s, _) = put(&a, &format!("{site}/environments/production"), json!({}));
        assert_eq!(s, 200);
        let (s, env_secrets) = get(&a, &format!("{site}/environments/production/secrets"));
        assert_eq!((s, env_secrets["total_count"].as_u64()), (200, Some(0)));
        let (s, env_vars) = get(&a, &format!("{site}/environments/production/variables"));
        assert_eq!((s, env_vars["total_count"].as_u64()), (200, Some(0)));
        let (s, env_pats) = get(&a, &format!("{site}/environments/production/deployment-branch-policies"));
        assert_eq!((s, env_pats["total_count"].as_u64()), (200, Some(0)));
    }

    #[test]
    fn deployment_branch_patterns() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());
        let site = format!("{base}/repos/mona-dev/website");

        // Seeded patterns on production.
        let (s, pats) = get(&a, &format!("{site}/environments/production/deployment-branch-policies"));
        assert_eq!(s, 200);
        assert_eq!(pats["total_count"], 2);

        // Add and delete a tag pattern.
        let (s, added) = post(
            &a,
            &format!("{site}/environments/production/deployment-branch-policies"),
            json!({ "name": "v*", "type": "tag" }),
        );
        assert_eq!(s, 200);
        assert_eq!(added["name"], "v*");
        assert_eq!(added["type"], "tag");
        let id = added["id"].as_u64().unwrap();
        let (s, _) = delete(&a, &format!("{site}/environments/production/deployment-branch-policies/{id}"));
        assert_eq!(s, 204);

        // POST refused with 404 when custom_branch_policies isn't enabled.
        let (s, _) = post(
            &a,
            &format!("{site}/environments/preview/deployment-branch-policies"),
            json!({ "name": "main", "type": "branch" }),
        );
        assert_eq!(s, 404);
    }

    #[test]
    fn organization_secrets_and_workflow_texts() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());

        // User-owned repo -> 0 org secrets and 0 org variables.
        let (s, user_org_sec) = get(&a, &format!("{base}/repos/mona-dev/website/actions/organization-secrets"));
        assert_eq!((s, user_org_sec["total_count"].as_u64()), (200, Some(0)));
        let (s, user_org_var) = get(&a, &format!("{base}/repos/mona-dev/website/agents/organization-variables"));
        assert_eq!((s, user_org_var["total_count"].as_u64()), (200, Some(0)));

        // Org-owned repo where user is admin -> 2 org secrets (including NPM_TOKEN) and 1 org variable.
        let (s, _) = post(&a, &format!("{base}/orgs/acme/repos"), json!({ "name": "ci-probe" }));
        assert_eq!(s, 201);
        let (s, org_sec) = get(&a, &format!("{base}/repos/acme/ci-probe/actions/organization-secrets"));
        assert_eq!((s, org_sec["total_count"].as_u64()), (200, Some(2)));
        assert!(org_sec["secrets"].as_array().unwrap().iter().any(|s| s["name"] == "NPM_TOKEN"));
        let (s, org_var) = get(&a, &format!("{base}/repos/acme/ci-probe/actions/organization-variables"));
        assert_eq!((s, org_var["total_count"].as_u64()), (200, Some(1)));

        // GraphQL WorkflowTexts for mona-dev/website and acme/rocket.
        let (s, gql) = post(
            &a,
            &format!("{base}/graphql"),
            json!({
                "query": "query WorkflowTexts($owner: String!, $name: String!) { repository(owner: $owner, name: $name) { object(expression: \"HEAD:.github/workflows\") { ... on Tree { entries { name object { ... on Blob { text isTruncated } } } } } } }",
                "variables": { "owner": "mona-dev", "name": "website" }
            }),
        );
        assert_eq!(s, 200);
        let entries = gql["data"]["repository"]["object"]["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 2);
        assert!(entries[0]["object"]["text"].as_str().unwrap().contains("secrets.NPM_TOKEN"));
        assert!(entries[1]["object"]["text"].as_str().unwrap().contains("environment: production"));

        let (s, rocket_gql) = post(
            &a,
            &format!("{base}/graphql"),
            json!({
                "query": "query WorkflowTexts($owner: String!, $name: String!) { repository(owner: $owner, name: $name) { object(expression: \"HEAD:.github/workflows\") { ... on Tree { entries { name object { ... on Blob { text isTruncated } } } } } } }",
                "variables": { "owner": "acme", "name": "rocket" }
            }),
        );
        assert_eq!(s, 200);
        let rocket_entries = rocket_gql["data"]["repository"]["object"]["entries"].as_array().unwrap();
        assert!(rocket_entries.iter().any(|e| e["name"] == "ci.yml"));
    }
}
