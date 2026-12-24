//! Demo webhooks, deliveries, deploy keys, self-hosted runners, and Actions permissions.

use std::collections::{BTreeSet, HashMap};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::settings::{check_admin, from_now_iso, validation_error};
use super::{DemoState, data};

pub struct DemoHooks {
    hooks: HashMap<String, Vec<Value>>,
    deliveries: HashMap<(String, u64), Vec<Value>>,
    keys: HashMap<String, Vec<Value>>,
    runners: HashMap<String, Vec<Value>>,
    actions_permissions: HashMap<String, Value>,
    selected_actions: HashMap<String, Value>,
    workflow_permissions: HashMap<String, Value>,
    actions_access: HashMap<String, Value>,
    retention: HashMap<String, Value>,
    cache: HashMap<String, HashMap<String, u64>>,
    fork_approval: HashMap<String, Value>,
}

fn hash_secret(secret: &str) -> String {
    Sha256::digest(secret.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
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

fn insecure_ssl_string(val: &Value) -> String {
    match val {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => if *b { "1" } else { "0" }.into(),
        _ => "0".into(),
    }
}

fn event_set(events: &Value) -> BTreeSet<String> {
    events.as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect()
}

fn delivery_summary(full: &Value) -> Value {
    json!({
        "id": full["id"],
        "guid": full["guid"],
        "delivered_at": full["delivered_at"],
        "redelivery": full["redelivery"],
        "duration": full["duration"],
        "status": full["status"],
        "status_code": full["status_code"],
        "event": full["event"],
        "action": full["action"],
    })
}

struct DeliverySpec<'a> {
    id: u64,
    guid: &'a str,
    delivered_at: &'a str,
    redelivery: bool,
    duration: f64,
    status_code: u64,
    status: &'a str,
    event: &'a str,
    action: Option<&'a str>,
    url: &'a str,
    response_body: &'a str,
}

fn make_delivery(spec: DeliverySpec<'_>) -> Value {
    json!({
        "id": spec.id,
        "guid": spec.guid,
        "delivered_at": spec.delivered_at,
        "redelivery": spec.redelivery,
        "duration": spec.duration,
        "status": spec.status,
        "status_code": spec.status_code,
        "event": spec.event,
        "action": spec.action,
        "url": spec.url,
        "request": {
            "headers": {
                "content-type": "application/json",
                "X-GitHub-Delivery": spec.guid,
                "X-GitHub-Event": spec.event,
                "User-Agent": "GitHub-Hookshot/demo"
            },
            "payload": {
                "event": spec.event,
                "action": spec.action,
                "repository": { "full_name": "mona-dev/website" }
            }
        },
        "response": {
            "headers": {
                "content-type": "text/plain"
            },
            "payload": spec.response_body
        }
    })
}

fn default_actions_permissions() -> Value {
    json!({
        "enabled": true,
        "allowed_actions": "selected",
        "sha_pinning_required": false
    })
}

fn default_selected_actions() -> Value {
    json!({
        "github_owned_allowed": true,
        "verified_allowed": true,
        "patterns_allowed": ["acme/*"]
    })
}

fn default_workflow_permissions() -> Value {
    json!({
        "default_workflow_permissions": "read",
        "can_approve_pull_request_reviews": false
    })
}

fn default_actions_access() -> Value {
    json!({ "access_level": "none" })
}

fn default_retention() -> Value {
    json!({ "days": 30, "maximum_allowed_days": 90 })
}

fn default_fork_approval() -> Value {
    json!({ "approval_policy": "first_time_contributors_new_to_github" })
}

impl Default for DemoHooks {
    fn default() -> Self {
        let site = "mona-dev/website";

        let mut hooks = HashMap::new();
        let mut deliveries = HashMap::new();
        let mut keys = HashMap::new();
        let mut runners = HashMap::new();

        let h1_url = "https://hooks.example.com/deploy";
        let h2_url = "https://ci.example.com/events";
        let h3_url = "https://staging.example.com/hook";

        hooks.insert(
            site.into(),
            vec![
                json!({
                    "id": 801,
                    "name": "web",
                    "active": true,
                    "events": ["push", "release"],
                    "config": {
                        "url": h1_url,
                        "content_type": "json",
                        "insecure_ssl": "0",
                        "secret": "********",
                        "demo_hash": hash_secret("seeded-deploy-hook-secret")
                    },
                    "created_at": "2026-12-01T10:00:00Z",
                    "updated_at": "2026-12-18T09:15:00Z",
                    "last_response": { "code": 200, "status": "active", "message": "OK" }
                }),
                json!({
                    "id": 802,
                    "name": "web",
                    "active": true,
                    "events": ["push", "pull_request"],
                    "config": {
                        "url": h2_url,
                        "content_type": "json",
                        "insecure_ssl": "0"
                    },
                    "created_at": "2026-12-04T14:20:00Z",
                    "updated_at": "2026-12-19T16:45:00Z",
                    "last_response": { "code": 500, "status": "failed", "message": "Internal Server Error" }
                }),
                json!({
                    "id": 803,
                    "name": "web",
                    "active": false,
                    "events": ["issues"],
                    "config": {
                        "url": h3_url,
                        "content_type": "form",
                        "insecure_ssl": "1"
                    },
                    "created_at": "2026-12-07T08:00:00Z",
                    "updated_at": "2026-12-07T08:00:00Z",
                    "last_response": { "code": null, "status": "unused", "message": null }
                }),
            ],
        );

        // Newest first: 4 deliveries on hook 801, 3 deliveries on hook 802 (7 total).
        deliveries.insert(
            (site.into(), 801),
            vec![
                make_delivery(DeliverySpec {
                    id: 8104,
                    guid: "d1a2b3c4-0004-4000-8000-000000000801",
                    delivered_at: "2026-12-20T11:30:00Z",
                    redelivery: false,
                    duration: 0.18,
                    status_code: 200,
                    status: "OK",
                    event: "release",
                    action: Some("published"),
                    url: h1_url,
                    response_body: "accepted",
                }),
                make_delivery(DeliverySpec {
                    id: 8103,
                    guid: "d1a2b3c4-0003-4000-8000-000000000801",
                    delivered_at: "2026-12-19T15:10:00Z",
                    redelivery: false,
                    duration: 0.22,
                    status_code: 202,
                    status: "Accepted",
                    event: "push",
                    action: None,
                    url: h1_url,
                    response_body: "queued",
                }),
                make_delivery(DeliverySpec {
                    id: 8102,
                    guid: "d1a2b3c4-0002-4000-8000-000000000801",
                    delivered_at: "2026-12-17T09:05:00Z",
                    redelivery: false,
                    duration: 0.15,
                    status_code: 200,
                    status: "OK",
                    event: "push",
                    action: None,
                    url: h1_url,
                    response_body: "ok",
                }),
                make_delivery(DeliverySpec {
                    id: 8101,
                    guid: "d1a2b3c4-0001-4000-8000-000000000801",
                    delivered_at: "2026-12-01T10:01:00Z",
                    redelivery: false,
                    duration: 0.11,
                    status_code: 200,
                    status: "OK",
                    event: "ping",
                    action: None,
                    url: h1_url,
                    response_body: "pong",
                }),
            ],
        );

        deliveries.insert(
            (site.into(), 802),
            vec![
                make_delivery(DeliverySpec {
                    id: 8203,
                    guid: "e2b3c4d5-0003-4000-8000-000000000802",
                    delivered_at: "2026-12-19T16:45:00Z",
                    redelivery: false,
                    duration: 1.42,
                    status_code: 500,
                    status: "Internal Server Error",
                    event: "pull_request",
                    action: Some("opened"),
                    url: h2_url,
                    response_body: "upstream worker crashed",
                }),
                make_delivery(DeliverySpec {
                    id: 8202,
                    guid: "e2b3c4d5-0002-4000-8000-000000000802",
                    delivered_at: "2026-12-18T12:20:00Z",
                    redelivery: false,
                    duration: 0.31,
                    status_code: 404,
                    status: "Not Found",
                    event: "push",
                    action: None,
                    url: h2_url,
                    response_body: "route /events not found",
                }),
                make_delivery(DeliverySpec {
                    id: 8201,
                    guid: "e2b3c4d5-0001-4000-8000-000000000802",
                    delivered_at: "2026-12-16T08:40:00Z",
                    redelivery: false,
                    duration: 0.88,
                    status_code: 500,
                    status: "Internal Server Error",
                    event: "push",
                    action: None,
                    url: h2_url,
                    response_body: "database timeout",
                }),
            ],
        );

        keys.insert(
            site.into(),
            vec![
                json!({
                    "id": 901,
                    "key": "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIDemoWebsiteReadOnlyDeployKey00001",
                    "title": "CI mirror (read-only)",
                    "created_at": "2026-12-02T09:00:00Z",
                    "read_only": true,
                    "verified": true,
                    "added_by": "mona-dev",
                    "last_used": "2026-12-19T18:10:00Z",
                    "enabled": true
                }),
                json!({
                    "id": 902,
                    "key": "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIDemoWebsiteReleasePushKey00000002",
                    "title": "Release bot (write)",
                    "created_at": "2026-12-10T11:30:00Z",
                    "read_only": false,
                    "verified": true,
                    "added_by": "mona-dev",
                    "last_used": null,
                    "enabled": true
                }),
            ],
        );

        runners.insert(
            site.into(),
            vec![
                json!({
                    "id": 1001,
                    "name": "web-linux-01",
                    "os": "linux",
                    "status": "online",
                    "busy": false,
                    "ephemeral": false,
                    "labels": [
                        { "id": 1, "name": "self-hosted", "type": "read-only" },
                        { "id": 2, "name": "Linux", "type": "read-only" },
                        { "id": 3, "name": "X64", "type": "read-only" }
                    ]
                }),
                json!({
                    "id": 1002,
                    "name": "web-macos-02",
                    "os": "macos",
                    "status": "online",
                    "busy": true,
                    "ephemeral": false,
                    "labels": [
                        { "id": 1, "name": "self-hosted", "type": "read-only" },
                        { "id": 4, "name": "macOS", "type": "read-only" },
                        { "id": 5, "name": "ARM64", "type": "read-only" }
                    ]
                }),
                json!({
                    "id": 1003,
                    "name": "web-gpu-03",
                    "os": "linux",
                    "status": "offline",
                    "busy": false,
                    "ephemeral": true,
                    "labels": [
                        { "id": 1, "name": "self-hosted", "type": "read-only" },
                        { "id": 2, "name": "Linux", "type": "read-only" },
                        { "id": 3, "name": "X64", "type": "read-only" },
                        { "id": 101, "name": "gpu", "type": "custom" },
                        { "id": 102, "name": "staging", "type": "custom" }
                    ]
                }),
            ],
        );

        let mut actions_permissions = HashMap::new();
        let mut selected_actions = HashMap::new();
        let mut workflow_permissions = HashMap::new();
        let mut actions_access = HashMap::new();
        let mut retention = HashMap::new();
        let mut fork_approval = HashMap::new();

        actions_permissions.insert(site.into(), default_actions_permissions());
        selected_actions.insert(site.into(), default_selected_actions());
        workflow_permissions.insert(site.into(), default_workflow_permissions());
        actions_access.insert(site.into(), default_actions_access());
        retention.insert(site.into(), default_retention());
        fork_approval.insert(site.into(), default_fork_approval());

        Self {
            hooks,
            deliveries,
            keys,
            runners,
            actions_permissions,
            selected_actions,
            workflow_permissions,
            actions_access,
            retention,
            cache: HashMap::new(),
            fork_approval,
        }
    }
}

pub fn handle(st: &mut DemoState, (method, segs, _, body): (&str, &[&str], &str, &str)) -> Option<(u16, Value)> {
    let ["repos", owner, name, rest @ ..] = segs else { return None };
    let repo = format!("{owner}/{name}");
    match (method, rest) {
        ("GET", ["hooks"]) => Some(list_hooks(st, &repo)),
        ("POST", ["hooks"]) => Some(create_hook(st, &repo, body)),
        ("GET", ["hooks", id]) => Some(get_hook(st, &repo, id)),
        ("PATCH", ["hooks", id]) => Some(patch_hook(st, &repo, id, body)),
        ("DELETE", ["hooks", id]) => Some(delete_hook(st, &repo, id)),
        ("PATCH", ["hooks", id, "config"]) => Some(patch_hook_config(st, &repo, id, body)),
        ("POST", ["hooks", id, "pings"]) => Some(ping_hook(st, &repo, id)),

        ("GET", ["hooks", id, "deliveries"]) => Some(list_deliveries(st, &repo, id)),
        ("GET", ["hooks", id, "deliveries", did]) => Some(get_delivery(st, &repo, id, did)),
        ("POST", ["hooks", id, "deliveries", did, "attempts"]) => Some(redeliver(st, &repo, id, did)),

        ("GET", ["keys"]) => Some(list_keys(st, &repo)),
        ("POST", ["keys"]) => Some(create_key(st, &repo, body)),
        ("DELETE", ["keys", id]) => Some(delete_key(st, &repo, id)),

        ("GET", ["actions", "runners"]) => Some(list_runners(st, &repo)),
        ("GET", ["actions", "runners", "downloads"]) => Some(runner_downloads(st, &repo)),
        ("DELETE", ["actions", "runners", id]) => Some(delete_runner(st, &repo, id)),
        ("POST", ["actions", "runners", "registration-token"]) => Some(registration_token(st, &repo)),
        ("POST" | "PUT", ["actions", "runners", id, "labels"]) => {
            Some(runner_labels(st, &repo, id, body, method == "PUT"))
        }
        ("GET" | "PUT", ["actions", "cache", limit @ ("retention-limit" | "storage-limit")]) => {
            Some(cache_limit(st, &repo, limit, (method == "PUT").then_some(body)))
        }
        ("DELETE", ["actions", "runners", id, "labels", label]) => {
            Some(delete_runner_label(st, &repo, id, &pct_decode(label)))
        }

        ("GET", ["actions", "permissions"]) => Some(get_actions_permissions(st, &repo)),
        ("PUT", ["actions", "permissions"]) => Some(put_actions_permissions(st, &repo, body)),
        ("GET", ["actions", "permissions", "selected-actions"]) => Some(get_selected_actions(st, &repo)),
        ("PUT", ["actions", "permissions", "selected-actions"]) => Some(put_selected_actions(st, &repo, body)),
        ("GET", ["actions", "permissions", "workflow"]) => Some(get_workflow_permissions(st, &repo)),
        ("PUT", ["actions", "permissions", "workflow"]) => Some(put_workflow_permissions(st, &repo, body)),
        ("GET", ["actions", "permissions", "access"]) => Some(get_actions_access(st, &repo)),
        ("PUT", ["actions", "permissions", "access"]) => Some(put_actions_access(st, &repo, body)),
        ("GET", ["actions", "permissions", "artifact-and-log-retention"]) => Some(get_retention(st, &repo)),
        ("PUT", ["actions", "permissions", "artifact-and-log-retention"]) => Some(put_retention(st, &repo, body)),
        ("GET", ["actions", "permissions", "fork-pr-contributor-approval"]) => Some(get_fork_approval(st, &repo)),
        ("PUT", ["actions", "permissions", "fork-pr-contributor-approval"]) => Some(put_fork_approval(st, &repo, body)),

        _ => None,
    }
}

fn list_hooks(st: &DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let list = st.hooks.hooks.get(repo).cloned().unwrap_or_default();
    (200, Value::Array(list))
}

fn get_hook(st: &DemoState, repo: &str, id_str: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let Ok(id) = id_str.parse::<u64>() else {
        return not_found();
    };
    st.hooks
        .hooks
        .get(repo)
        .and_then(|list| list.iter().find(|h| h["id"].as_u64() == Some(id)))
        .cloned()
        .map_or_else(not_found, |h| (200, h))
}

fn build_config(raw: &Value, existing: Option<&Value>, keep_secret_if_omitted: bool) -> Value {
    let mut cfg = serde_json::Map::new();
    let url = raw.get("url").and_then(Value::as_str).or_else(|| existing.and_then(|e| e["url"].as_str())).unwrap_or("");
    let content_type = raw
        .get("content_type")
        .and_then(Value::as_str)
        .or_else(|| existing.and_then(|e| e["content_type"].as_str()))
        .unwrap_or("form");
    let insecure_ssl = raw
        .get("insecure_ssl")
        .map(insecure_ssl_string)
        .or_else(|| existing.and_then(|e| e.get("insecure_ssl")).map(insecure_ssl_string))
        .unwrap_or_else(|| "0".into());

    cfg.insert("url".into(), json!(url));
    cfg.insert("content_type".into(), json!(content_type));
    cfg.insert("insecure_ssl".into(), json!(insecure_ssl));

    match raw.get("secret") {
        Some(Value::String(s)) if !s.is_empty() => {
            cfg.insert("secret".into(), json!("********"));
            cfg.insert("demo_hash".into(), json!(hash_secret(s)));
        }
        Some(_) => {}
        None if keep_secret_if_omitted => {
            if let Some(ex) = existing
                && ex.get("secret").is_some()
            {
                cfg.insert("secret".into(), ex["secret"].clone());
                if let Some(h) = ex.get("demo_hash") {
                    cfg.insert("demo_hash".into(), h.clone());
                }
            }
        }
        None => {}
    }

    Value::Object(cfg)
}

fn create_hook(st: &mut DemoState, repo: &str, body: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let Ok(payload) = serde_json::from_str::<Value>(body) else {
        return validation_error("Invalid JSON");
    };
    let Some(raw_cfg) = payload.get("config").filter(|c| c.is_object()) else {
        return validation_error("config.url is required");
    };
    let Some(url) = raw_cfg.get("url").and_then(Value::as_str).filter(|u| !u.trim().is_empty()) else {
        return validation_error("config.url is required");
    };

    let events: Vec<String> = payload
        .get("events")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).map(String::from).collect::<Vec<_>>())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| vec!["push".into()]);
    let new_events_val = json!(events);
    let new_set = event_set(&new_events_val);

    if st.hooks.hooks.get(repo).is_some_and(|list| {
        list.iter().any(|h| h["config"]["url"].as_str() == Some(url) && event_set(&h["events"]) == new_set)
    }) {
        return validation_error("Hook already exists on this repository");
    }

    let id = st.next_id();
    let now = data::now_iso();
    let name = payload.get("name").and_then(Value::as_str).unwrap_or("web");
    let active = payload.get("active").and_then(Value::as_bool).unwrap_or(true);
    let config = build_config(raw_cfg, None, false);

    let hook = json!({
        "id": id,
        "name": name,
        "active": active,
        "events": new_events_val,
        "config": config,
        "created_at": now,
        "updated_at": now,
        "last_response": { "code": null, "status": "unused", "message": null }
    });
    st.hooks.hooks.entry(repo.into()).or_default().push(hook.clone());
    (201, hook)
}

fn patch_hook(st: &mut DemoState, repo: &str, id_str: &str, body: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let Ok(id) = id_str.parse::<u64>() else {
        return not_found();
    };
    let Ok(payload) = serde_json::from_str::<Value>(body) else {
        return validation_error("Invalid JSON");
    };
    let Some(list) = st.hooks.hooks.get_mut(repo) else {
        return not_found();
    };
    let Some(hook) = list.iter_mut().find(|h| h["id"].as_u64() == Some(id)) else {
        return not_found();
    };

    if let Some(active) = payload.get("active").and_then(Value::as_bool) {
        hook["active"] = json!(active);
    }
    if let Some(events) = payload.get("events").and_then(Value::as_array) {
        let vals: Vec<String> = events.iter().filter_map(Value::as_str).map(String::from).collect();
        hook["events"] = json!(vals);
    }
    if let Some(raw_cfg) = payload.get("config").filter(|c| c.is_object()) {
        // Real GitHub behaviour: PATCH /hooks/{id} with `config` drops any existing secret unless given again.
        let existing = hook["config"].clone();
        hook["config"] = build_config(raw_cfg, Some(&existing), false);
    }
    hook["updated_at"] = json!(data::now_iso());
    (200, hook.clone())
}

fn patch_hook_config(st: &mut DemoState, repo: &str, id_str: &str, body: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let Ok(id) = id_str.parse::<u64>() else {
        return not_found();
    };
    let Ok(payload) = serde_json::from_str::<Value>(body) else {
        return validation_error("Invalid JSON");
    };
    let Some(list) = st.hooks.hooks.get_mut(repo) else {
        return not_found();
    };
    let Some(hook) = list.iter_mut().find(|h| h["id"].as_u64() == Some(id)) else {
        return not_found();
    };

    // Real GitHub behaviour: PATCH /hooks/{id}/config updates only named properties and keeps secret if omitted.
    let existing = hook["config"].clone();
    hook["config"] = build_config(&payload, Some(&existing), true);
    hook["updated_at"] = json!(data::now_iso());
    (200, hook["config"].clone())
}

fn delete_hook(st: &mut DemoState, repo: &str, id_str: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let Ok(id) = id_str.parse::<u64>() else {
        return not_found();
    };
    let Some(list) = st.hooks.hooks.get_mut(repo) else {
        return not_found();
    };
    let before = list.len();
    list.retain(|h| h["id"].as_u64() != Some(id));
    if list.len() == before {
        return not_found();
    }
    st.hooks.deliveries.remove(&(repo.into(), id));
    (204, Value::Null)
}

fn ping_hook(st: &mut DemoState, repo: &str, id_str: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let Ok(id) = id_str.parse::<u64>() else {
        return not_found();
    };
    let Some(url) = st
        .hooks
        .hooks
        .get(repo)
        .and_then(|list| list.iter().find(|h| h["id"].as_u64() == Some(id)))
        .and_then(|h| h["config"]["url"].as_str())
        .map(String::from)
    else {
        return not_found();
    };

    let did = st.next_id();
    let guid = format!("ping-{id}-{did}");
    let now = data::now_iso();
    let delivery = make_delivery(DeliverySpec {
        id: did,
        guid: &guid,
        delivered_at: &now,
        redelivery: false,
        duration: 0.14,
        status_code: 200,
        status: "OK",
        event: "ping",
        action: None,
        url: &url,
        response_body: "pong",
    });
    st.hooks.deliveries.entry((repo.into(), id)).or_default().insert(0, delivery);
    if let Some(hook) = st.hooks.hooks.get_mut(repo).and_then(|l| l.iter_mut().find(|h| h["id"].as_u64() == Some(id))) {
        hook["last_response"] = json!({ "code": 200, "status": "active", "message": "OK" });
    }
    (204, Value::Null)
}

fn has_hook(st: &DemoState, repo: &str, id: u64) -> bool {
    st.hooks.hooks.get(repo).is_some_and(|list| list.iter().any(|h| h["id"].as_u64() == Some(id)))
}

fn list_deliveries(st: &DemoState, repo: &str, id_str: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let Ok(id) = id_str.parse::<u64>() else {
        return not_found();
    };
    if !has_hook(st, repo, id) {
        return not_found();
    }
    let rows: Vec<Value> =
        st.hooks.deliveries.get(&(repo.into(), id)).into_iter().flatten().map(delivery_summary).collect();
    (200, Value::Array(rows))
}

fn get_delivery(st: &DemoState, repo: &str, id_str: &str, did_str: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let (Ok(id), Ok(did)) = (id_str.parse::<u64>(), did_str.parse::<u64>()) else {
        return not_found();
    };
    if !has_hook(st, repo, id) {
        return not_found();
    }
    st.hooks
        .deliveries
        .get(&(repo.into(), id))
        .and_then(|list| list.iter().find(|d| d["id"].as_u64() == Some(did)))
        .cloned()
        .map_or_else(not_found, |d| (200, d))
}

fn redeliver(st: &mut DemoState, repo: &str, id_str: &str, did_str: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let (Ok(id), Ok(did)) = (id_str.parse::<u64>(), did_str.parse::<u64>()) else {
        return not_found();
    };
    if !has_hook(st, repo, id) {
        return not_found();
    }
    let Some(orig) = st
        .hooks
        .deliveries
        .get(&(repo.into(), id))
        .and_then(|list| list.iter().find(|d| d["id"].as_u64() == Some(did)))
        .cloned()
    else {
        return not_found();
    };

    let new_id = st.next_id();
    let now = data::now_iso();
    let guid = orig["guid"].as_str().unwrap_or("");
    let event = orig["event"].as_str().unwrap_or("push");
    let action = orig["action"].as_str();
    let url = orig["url"].as_str().unwrap_or("");
    let redelivered = make_delivery(DeliverySpec {
        id: new_id,
        guid,
        delivered_at: &now,
        redelivery: true,
        duration: 0.19,
        status_code: 200,
        status: "OK",
        event,
        action,
        url,
        response_body: "redelivered",
    });
    st.hooks.deliveries.entry((repo.into(), id)).or_default().insert(0, redelivered);
    (202, json!({}))
}

fn valid_ssh_key(key: &str) -> bool {
    ["ssh-ed25519", "ssh-rsa", "ecdsa-sha2-", "sk-"].iter().any(|prefix| key.starts_with(prefix))
}

fn key_fingerprint(key: &str) -> String {
    let mut parts = key.split_whitespace();
    match (parts.next(), parts.next()) {
        (Some(kind), Some(body)) => format!("{kind} {body}"),
        _ => key.trim().to_owned(),
    }
}

fn list_keys(st: &DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let list = st.hooks.keys.get(repo).cloned().unwrap_or_default();
    (200, Value::Array(list))
}

fn create_key(st: &mut DemoState, repo: &str, body: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let Ok(payload) = serde_json::from_str::<Value>(body) else {
        return validation_error("Invalid JSON");
    };
    let key = payload.get("key").and_then(Value::as_str).unwrap_or("").trim();
    if !valid_ssh_key(key) {
        return validation_error("key is invalid. You must supply a key in OpenSSH public key format");
    }
    let fp = key_fingerprint(key);
    if st
        .hooks
        .keys
        .get(repo)
        .is_some_and(|list| list.iter().any(|k| k["key"].as_str().is_some_and(|s| key_fingerprint(s) == fp)))
    {
        return validation_error("key is already in use");
    }

    let id = st.next_id();
    let title = payload.get("title").and_then(Value::as_str).unwrap_or("");
    let read_only = payload.get("read_only").and_then(Value::as_bool).unwrap_or(true);
    let entry = json!({
        "id": id,
        "key": key,
        "title": title,
        "created_at": data::now_iso(),
        "read_only": read_only,
        "verified": true,
        "added_by": "mona-dev",
        "last_used": null,
        "enabled": true
    });
    st.hooks.keys.entry(repo.into()).or_default().push(entry.clone());
    (201, entry)
}

fn delete_key(st: &mut DemoState, repo: &str, id_str: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let Ok(id) = id_str.parse::<u64>() else {
        return not_found();
    };
    let Some(list) = st.hooks.keys.get_mut(repo) else {
        return not_found();
    };
    let before = list.len();
    list.retain(|k| k["id"].as_u64() != Some(id));
    if list.len() == before {
        return not_found();
    }
    (204, Value::Null)
}

fn list_runners(st: &DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let list = st.hooks.runners.get(repo).cloned().unwrap_or_default();
    (200, json!({ "total_count": list.len(), "runners": list }))
}

fn delete_runner(st: &mut DemoState, repo: &str, id_str: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let Ok(id) = id_str.parse::<u64>() else {
        return not_found();
    };
    let Some(list) = st.hooks.runners.get_mut(repo) else {
        return not_found();
    };
    let before = list.len();
    list.retain(|r| r["id"].as_u64() != Some(id));
    if list.len() == before {
        return not_found();
    }
    (204, Value::Null)
}

fn runner_downloads(st: &DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let all = [("osx", "arm64"), ("osx", "x64"), ("linux", "x64"), ("linux", "arm64"), ("win", "x64")];
    let all = all.map(|(os, arch)| {
        let end = if os == "win" { "zip" } else { "tar.gz" };
        let file = format!("actions-runner-{os}-{arch}-2.330.0.{end}");
        json!({
            "os": os,
            "architecture": arch,
            "download_url": format!("https://github.com/actions/runner/releases/download/v2.330.0/{file}"),
            "filename": file,
            "sha256_checksum": "0".repeat(64),
        })
    });
    (200, json!(all))
}

fn registration_token(st: &DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    (201, json!({ "token": "DEMO-REGISTRATION-TOKEN", "expires_at": from_now_iso(3600) }))
}

fn cache_limit(st: &mut DemoState, repo: &str, limit: &str, body: Option<&str>) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let (key, default, max) =
        if limit == "retention-limit" { ("max_cache_retention_days", 7, 90) } else { ("max_cache_size_gb", 10, 10000) };
    let limits = st.hooks.cache.entry(repo.into()).or_default();
    if let Some(body) = body {
        let Ok(payload) = serde_json::from_str::<Value>(body) else { return validation_error("Invalid JSON") };
        let Some(n) = payload[key].as_u64().filter(|n| (1..=max).contains(n)) else {
            return validation_error(&format!("{key} must be between 1 and {max}"));
        };
        limits.insert(key.into(), n);
        return (204, Value::Null);
    }
    (200, json!({(key):limits.get(key).copied().unwrap_or(default)}))
}

fn runner_labels(st: &mut DemoState, repo: &str, id_str: &str, body: &str, replace: bool) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let Ok(id) = id_str.parse::<u64>() else {
        return not_found();
    };
    let Ok(payload) = serde_json::from_str::<Value>(body) else {
        return validation_error("Invalid JSON");
    };
    let Some(names) = payload.get("labels").and_then(Value::as_array) else {
        return validation_error("labels must be an array");
    };
    let to_add: Vec<String> =
        names.iter().filter_map(Value::as_str).map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect();

    if replace && (names.len() != to_add.len() || to_add.iter().any(|n| n.contains(',') || n.chars().count() > 256)) {
        return validation_error("Invalid label");
    }
    let Some(mut out) = st
        .hooks
        .runners
        .get(repo)
        .and_then(|l| l.iter().find(|r| r["id"].as_u64() == Some(id)))
        .and_then(|r| r["labels"].as_array())
        .cloned()
    else {
        return not_found();
    };
    if replace {
        out.retain(|l| l["type"] == "read-only");
    }
    for name in to_add {
        if !out.iter().any(|l| l["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(&name))) {
            out.push(json!({"id":st.next_id(),"name":name,"type":"custom"}));
        }
    }
    let runner = st
        .hooks
        .runners
        .get_mut(repo)
        .and_then(|l| l.iter_mut().find(|r| r["id"].as_u64() == Some(id)))
        .expect("checked above");
    runner["labels"] = json!(out);
    (200, json!({ "total_count": out.len(), "labels": out }))
}

fn delete_runner_label(st: &mut DemoState, repo: &str, id_str: &str, name: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let Ok(id) = id_str.parse::<u64>() else {
        return not_found();
    };
    let Some(runner) = st.hooks.runners.get_mut(repo).and_then(|l| l.iter_mut().find(|r| r["id"].as_u64() == Some(id)))
    else {
        return not_found();
    };
    let Some(labels) = runner["labels"].as_array_mut() else {
        return not_found();
    };
    let Some(pos) = labels.iter().position(|l| l["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name))) else {
        return not_found();
    };
    if labels[pos]["type"].as_str() == Some("read-only") {
        return validation_error("Cannot remove a read-only label");
    }
    labels.remove(pos);
    let out = labels.clone();
    (200, json!({ "total_count": out.len(), "labels": out }))
}

fn get_actions_permissions(st: &DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let val = st.hooks.actions_permissions.get(repo).cloned().unwrap_or_else(default_actions_permissions);
    (200, val)
}

fn put_actions_permissions(st: &mut DemoState, repo: &str, body: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let Ok(payload) = serde_json::from_str::<Value>(body) else {
        return validation_error("Invalid JSON");
    };
    if let Some(allowed) = payload.get("allowed_actions").and_then(Value::as_str)
        && !matches!(allowed, "all" | "local_only" | "selected")
    {
        return validation_error("Invalid allowed_actions value");
    }
    let entry = st.hooks.actions_permissions.entry(repo.into()).or_insert_with(default_actions_permissions);
    if let Some(enabled) = payload.get("enabled").and_then(Value::as_bool) {
        entry["enabled"] = json!(enabled);
    }
    if let Some(allowed) = payload.get("allowed_actions").and_then(Value::as_str) {
        entry["allowed_actions"] = json!(allowed);
    }
    if let Some(sha_pin) = payload.get("sha_pinning_required").and_then(Value::as_bool) {
        entry["sha_pinning_required"] = json!(sha_pin);
    }
    (204, Value::Null)
}

fn check_selected_allowed(st: &DemoState, repo: &str) -> Result<(), (u16, Value)> {
    let perms = st.hooks.actions_permissions.get(repo).cloned().unwrap_or_else(default_actions_permissions);
    if perms["allowed_actions"].as_str() != Some("selected") {
        return Err((
            409,
            json!({ "message": "Selected actions can only be configured when allowed_actions is set to selected" }),
        ));
    }
    Ok(())
}

fn get_selected_actions(st: &DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    if let Err(e) = check_selected_allowed(st, repo) {
        return e;
    }
    let val = st.hooks.selected_actions.get(repo).cloned().unwrap_or_else(default_selected_actions);
    (200, val)
}

fn put_selected_actions(st: &mut DemoState, repo: &str, body: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    if let Err(e) = check_selected_allowed(st, repo) {
        return e;
    }
    let Ok(payload) = serde_json::from_str::<Value>(body) else {
        return validation_error("Invalid JSON");
    };
    let entry = st.hooks.selected_actions.entry(repo.into()).or_insert_with(default_selected_actions);
    if let Some(v) = payload.get("github_owned_allowed").and_then(Value::as_bool) {
        entry["github_owned_allowed"] = json!(v);
    }
    if let Some(v) = payload.get("verified_allowed").and_then(Value::as_bool) {
        entry["verified_allowed"] = json!(v);
    }
    if let Some(arr) = payload.get("patterns_allowed").and_then(Value::as_array) {
        let pats: Vec<String> = arr.iter().filter_map(Value::as_str).map(String::from).collect();
        entry["patterns_allowed"] = json!(pats);
    }
    (204, Value::Null)
}

fn get_workflow_permissions(st: &DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let val = st.hooks.workflow_permissions.get(repo).cloned().unwrap_or_else(default_workflow_permissions);
    (200, val)
}

fn put_workflow_permissions(st: &mut DemoState, repo: &str, body: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let Ok(payload) = serde_json::from_str::<Value>(body) else {
        return validation_error("Invalid JSON");
    };
    if let Some(perm) = payload.get("default_workflow_permissions").and_then(Value::as_str)
        && !matches!(perm, "read" | "write")
    {
        return validation_error("Invalid default_workflow_permissions");
    }
    let entry = st.hooks.workflow_permissions.entry(repo.into()).or_insert_with(default_workflow_permissions);
    if let Some(perm) = payload.get("default_workflow_permissions").and_then(Value::as_str) {
        entry["default_workflow_permissions"] = json!(perm);
    }
    if let Some(approve) = payload.get("can_approve_pull_request_reviews").and_then(Value::as_bool) {
        entry["can_approve_pull_request_reviews"] = json!(approve);
    }
    (204, Value::Null)
}

fn check_private_repo(st: &DemoState, repo: &str) -> Result<(), (u16, Value)> {
    let is_private = st.repos.get(repo).and_then(|r| r["private"].as_bool()).unwrap_or(false);
    if !is_private {
        return Err(validation_error("Workflow access level is not available for public repositories"));
    }
    Ok(())
}

fn get_actions_access(st: &DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    if let Err(e) = check_private_repo(st, repo) {
        return e;
    }
    let val = st.hooks.actions_access.get(repo).cloned().unwrap_or_else(default_actions_access);
    (200, val)
}

fn put_actions_access(st: &mut DemoState, repo: &str, body: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    if let Err(e) = check_private_repo(st, repo) {
        return e;
    }
    let Ok(payload) = serde_json::from_str::<Value>(body) else {
        return validation_error("Invalid JSON");
    };
    let Some(level) = payload.get("access_level").and_then(Value::as_str) else {
        return validation_error("access_level is required");
    };
    if !matches!(level, "none" | "user" | "organization") {
        return validation_error("Invalid access_level");
    }
    st.hooks.actions_access.insert(repo.into(), json!({ "access_level": level }));
    (204, Value::Null)
}

fn get_retention(st: &DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let val = st.hooks.retention.get(repo).cloned().unwrap_or_else(default_retention);
    (200, val)
}

fn put_retention(st: &mut DemoState, repo: &str, body: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let Ok(payload) = serde_json::from_str::<Value>(body) else {
        return validation_error("Invalid JSON");
    };
    let Some(days) = payload.get("days").and_then(Value::as_u64) else {
        return validation_error("days is required");
    };
    let entry = st.hooks.retention.entry(repo.into()).or_insert_with(default_retention);
    let max = entry["maximum_allowed_days"].as_u64().unwrap_or(90);
    if days == 0 || days > max {
        return validation_error("days must be between 1 and maximum_allowed_days");
    }
    entry["days"] = json!(days);
    (204, Value::Null)
}

fn get_fork_approval(st: &DemoState, repo: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let val = st.hooks.fork_approval.get(repo).cloned().unwrap_or_else(default_fork_approval);
    (200, val)
}

fn put_fork_approval(st: &mut DemoState, repo: &str, body: &str) -> (u16, Value) {
    if let Err(e) = check_admin(st, repo) {
        return e;
    }
    let Ok(payload) = serde_json::from_str::<Value>(body) else {
        return validation_error("Invalid JSON");
    };
    let Some(policy) = payload.get("approval_policy").and_then(Value::as_str) else {
        return validation_error("approval_policy is required");
    };
    if !matches!(
        policy,
        "first_time_contributors_new_to_github" | "first_time_contributors" | "all_external_contributors"
    ) {
        return validation_error("Invalid approval_policy");
    }
    st.hooks.fork_approval.insert(repo.into(), json!({ "approval_policy": policy }));
    (204, Value::Null)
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
    fn webhooks_crud_secret_handling_and_ping() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());
        let site = format!("{base}/repos/mona-dev/website");

        // Non-admin refused on acme/rocket.
        assert_eq!(get(&a, &format!("{base}/repos/acme/rocket/hooks")).0, 403);

        // Seeded three hooks.
        let (s, hooks) = get(&a, &format!("{site}/hooks"));
        assert_eq!(s, 200);
        assert_eq!(hooks.as_array().unwrap().len(), 3);

        // Validation: missing config.url -> 422.
        assert_eq!(post(&a, &format!("{site}/hooks"), json!({ "config": {} })).0, 422);

        // Create with a secret: never echoed back, masked as "********" with demo_hash.
        let raw_secret = "super-secret-webhook-key-99";
        let (s, created) = post(
            &a,
            &format!("{site}/hooks"),
            json!({
                "events": ["push", "issues"],
                "config": {
                    "url": "https://notify.example.com/hook",
                    "content_type": "json",
                    "insecure_ssl": 0,
                    "secret": raw_secret
                }
            }),
        );
        assert_eq!(s, 201);
        assert!(!created.to_string().contains(raw_secret));
        assert_eq!(created["config"]["secret"], "********");
        let original_hash = created["config"]["demo_hash"].as_str().unwrap().to_owned();
        let id = created["id"].as_u64().unwrap();

        // Duplicate url + events -> 422 with exact message.
        let (s, dup) = post(
            &a,
            &format!("{site}/hooks"),
            json!({
                "events": ["issues", "push"],
                "config": { "url": "https://notify.example.com/hook" }
            }),
        );
        assert_eq!(s, 422);
        assert_eq!(dup["errors"][0]["message"], "Hook already exists on this repository");

        // PATCH /hooks/{id}/config without secret KEEPS the secret.
        let (s, cfg) = patch(&a, &format!("{site}/hooks/{id}/config"), json!({ "content_type": "form" }));
        assert_eq!(s, 200);
        assert_eq!(cfg["content_type"], "form");
        assert_eq!(cfg["secret"], "********");
        assert_eq!(cfg["demo_hash"], original_hash);
        assert!(!cfg.to_string().contains(raw_secret));

        // PATCH /hooks/{id} with config but NO secret DROPS the secret.
        let (s, patched) = patch(
            &a,
            &format!("{site}/hooks/{id}"),
            json!({ "config": { "url": "https://notify.example.com/hook", "content_type": "json" } }),
        );
        assert_eq!(s, 200);
        assert!(patched["config"].get("secret").is_none());
        assert!(patched["config"].get("demo_hash").is_none());

        // GET /hooks/{id} reflects dropped secret, and never leaks raw_secret.
        let (s, fetched) = get(&a, &format!("{site}/hooks/{id}"));
        assert_eq!(s, 200);
        assert!(fetched["config"].get("secret").is_none());
        assert!(!fetched.to_string().contains(raw_secret));

        // Ping adds a delivery with event "ping".
        assert_eq!(post(&a, &format!("{site}/hooks/{id}/pings"), json!({})).0, 204);
        let (s, dels) = get(&a, &format!("{site}/hooks/{id}/deliveries"));
        assert_eq!(s, 200);
        assert_eq!(dels[0]["event"], "ping");

        // Delete hook.
        assert_eq!(delete(&a, &format!("{site}/hooks/{id}")).0, 204);
        assert_eq!(get(&a, &format!("{site}/hooks/{id}")).0, 404);
    }

    #[test]
    fn webhook_deliveries_and_redelivery() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());
        let site = format!("{base}/repos/mona-dev/website");

        // List deliveries on hook 802 (newest first, no payload).
        let (s, list) = get(&a, &format!("{site}/hooks/802/deliveries"));
        assert_eq!(s, 200);
        let arr = list.as_array().unwrap();
        assert_eq!(arr.len(), 3);
        assert_eq!(arr[0]["status_code"], 500);
        assert!(arr[0].get("request").is_none());
        assert!(arr[0].get("response").is_none());
        assert!(arr[0]["delivered_at"].as_str().unwrap() > arr[1]["delivered_at"].as_str().unwrap());

        let orig_id = arr[0]["id"].as_u64().unwrap();
        let orig_guid = arr[0]["guid"].as_str().unwrap().to_owned();

        // Single delivery includes url, request, and response.
        let (s, detail) = get(&a, &format!("{site}/hooks/802/deliveries/{orig_id}"));
        assert_eq!(s, 200);
        assert_eq!(detail["url"], "https://ci.example.com/events");
        assert!(detail["request"]["payload"].is_object());
        assert!(detail["response"]["payload"].is_string());

        // Redeliver -> 202 and adds a new delivery with same guid, redelivery=true, status 200 "OK".
        assert_eq!(post(&a, &format!("{site}/hooks/802/deliveries/{orig_id}/attempts"), json!({})).0, 202);
        let (s, after) = get(&a, &format!("{site}/hooks/802/deliveries"));
        assert_eq!(s, 200);
        assert_eq!(after.as_array().unwrap().len(), 4);
        assert_eq!(after[0]["guid"], orig_guid);
        assert_eq!(after[0]["redelivery"], true);
        assert_eq!(after[0]["status_code"], 200);
        assert_eq!(after[0]["status"], "OK");
    }

    #[test]
    fn deploy_keys_validate_dedupe_and_delete() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());
        let site = format!("{base}/repos/mona-dev/website");

        // Seeded two deploy keys.
        let (s, keys) = get(&a, &format!("{site}/keys"));
        assert_eq!(s, 200);
        assert_eq!(keys.as_array().unwrap().len(), 2);

        // Invalid key -> 422 with exact message.
        let (s, err) = post(&a, &format!("{site}/keys"), json!({ "title": "Bad", "key": "not-an-ssh-key" }));
        assert_eq!(s, 422);
        assert_eq!(err["errors"][0]["message"], "key is invalid. You must supply a key in OpenSSH public key format");

        // Add valid key -> 201.
        let valid = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAINewTestDeployKeyMaterial00000003 deploy@example.com";
        let (s, added) = post(&a, &format!("{site}/keys"), json!({ "title": "Prod", "key": valid, "read_only": true }));
        assert_eq!(s, 201);
        let id = added["id"].as_u64().unwrap();

        // Duplicate key -> 422 "key is already in use".
        let (s, dup) = post(&a, &format!("{site}/keys"), json!({ "title": "Prod 2", "key": valid }));
        assert_eq!(s, 422);
        assert_eq!(dup["errors"][0]["message"], "key is already in use");

        // Delete key -> 204.
        assert_eq!(delete(&a, &format!("{site}/keys/{id}")).0, 204);
        assert_eq!(delete(&a, &format!("{site}/keys/{id}")).0, 404);
    }

    #[test]
    fn runner_labels_and_cache_limits_round_trip() {
        let mut st = super::super::data::build_state();
        super::super::repos::add_repos(&mut st);
        super::super::settings::fill_all(&mut st);
        let mut request = |method: &str, path: &[&str], body: Value| {
            super::handle(&mut st, (method, path, "", &body.to_string())).unwrap()
        };
        let labels = ["repos", "mona-dev", "website", "actions", "runners", "1001", "labels"];
        for names in [vec!["gpu", "fast"], vec!["fast"], vec![]] {
            let (status, answer) = request("PUT", &labels, json!({"labels":names}));
            assert_eq!(status, 200);
            let mut expected = vec!["self-hosted", "Linux", "X64"];
            expected.extend(names);
            assert_eq!(
                answer["labels"].as_array().unwrap().iter().map(|l| l["name"].as_str().unwrap()).collect::<Vec<_>>(),
                expected
            );
        }
        for (suffix, key, default, max) in
            [("retention-limit", "max_cache_retention_days", 7, 90), ("storage-limit", "max_cache_size_gb", 10, 10000)]
        {
            let path = ["repos", "mona-dev", "website", "actions", "cache", suffix];
            assert_eq!(request("GET", &path, Value::Null), (200, json!({(key):default})));
            assert_eq!(request("PUT", &path, json!({(key):max})).0, 204);
            for bad in [0, max + 1] {
                assert_eq!(request("PUT", &path, json!({(key):bad})).0, 422);
            }
            assert_eq!(request("GET", &path, Value::Null), (200, json!({(key):max})));
        }
    }

    #[test]
    fn runners_tokens_and_labels() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());
        let site = format!("{base}/repos/mona-dev/website");

        let (s, list) = get(&a, &format!("{site}/actions/runners"));
        assert_eq!((s, list["total_count"].as_u64()), (200, Some(3)));

        // Registration token -> 201 with expected token and ISO timestamp.
        let (s, tok) = post(&a, &format!("{site}/actions/runners/registration-token"), json!({}));
        assert_eq!(s, 201);
        assert_eq!(tok["token"], "DEMO-REGISTRATION-TOKEN");
        assert!(tok["expires_at"].as_str().unwrap().ends_with('Z'));

        // Add custom label.
        let (s, labels) = post(&a, &format!("{site}/actions/runners/1001/labels"), json!({ "labels": ["nvme"] }));
        assert_eq!(s, 200);
        assert!(labels["labels"].as_array().unwrap().iter().any(|l| l["name"] == "nvme" && l["type"] == "custom"));

        // Removing read-only label -> 422.
        assert_eq!(delete(&a, &format!("{site}/actions/runners/1001/labels/self-hosted")).0, 422);

        // Removing custom label -> 200 with updated list.
        let (s, after) = delete(&a, &format!("{site}/actions/runners/1001/labels/nvme"));
        assert_eq!(s, 200);
        assert!(!after["labels"].as_array().unwrap().iter().any(|l| l["name"] == "nvme"));

        // Delete runner -> 204.
        assert_eq!(delete(&a, &format!("{site}/actions/runners/1003")).0, 204);
        let (s, list) = get(&a, &format!("{site}/actions/runners"));
        assert_eq!((s, list["total_count"].as_u64()), (200, Some(2)));
    }

    #[test]
    fn actions_permissions_endpoints() {
        let gh = start_on(0);
        let (a, base) = (agent(), gh.url());
        let site = format!("{base}/repos/mona-dev/website");

        // Permissions GET/PUT and selected-actions 409 gating.
        let (s, perms) = get(&a, &format!("{site}/actions/permissions"));
        assert_eq!(s, 200);
        assert_eq!(perms["allowed_actions"], "selected");

        let (s, sel) = get(&a, &format!("{site}/actions/permissions/selected-actions"));
        assert_eq!(s, 200);
        assert_eq!(sel["github_owned_allowed"], true);

        assert_eq!(
            put(
                &a,
                &format!("{site}/actions/permissions/selected-actions"),
                json!({ "patterns_allowed": ["acme/*", "org/*"] })
            )
            .0,
            204
        );
        let (_, sel) = get(&a, &format!("{site}/actions/permissions/selected-actions"));
        assert_eq!(sel["patterns_allowed"], json!(["acme/*", "org/*"]));

        // Switch allowed_actions to "all" -> selected-actions returns 409.
        assert_eq!(put(&a, &format!("{site}/actions/permissions"), json!({ "allowed_actions": "all" })).0, 204);
        assert_eq!(get(&a, &format!("{site}/actions/permissions/selected-actions")).0, 409);
        assert_eq!(put(&a, &format!("{site}/actions/permissions/selected-actions"), json!({})).0, 409);

        // Workflow permissions.
        assert_eq!(
            put(
                &a,
                &format!("{site}/actions/permissions/workflow"),
                json!({ "default_workflow_permissions": "write", "can_approve_pull_request_reviews": true })
            )
            .0,
            204
        );
        let (s, wf) = get(&a, &format!("{site}/actions/permissions/workflow"));
        assert_eq!(s, 200);
        assert_eq!(wf["default_workflow_permissions"], "write");
        assert_eq!(wf["can_approve_pull_request_reviews"], true);

        // Access: 422 on public repo, 200/204 on private repo.
        assert_eq!(get(&a, &format!("{site}/actions/permissions/access")).0, 422);
        assert_eq!(put(&a, &format!("{site}/actions/permissions/access"), json!({ "access_level": "user" })).0, 422);

        let (s, _) = post(&a, &format!("{base}/user/repos"), json!({ "name": "secret-lab", "private": true }));
        assert_eq!(s, 201);
        let priv_repo = format!("{base}/repos/mona-dev/secret-lab");
        assert_eq!(
            put(&a, &format!("{priv_repo}/actions/permissions/access"), json!({ "access_level": "user" })).0,
            204
        );
        let (s, acc) = get(&a, &format!("{priv_repo}/actions/permissions/access"));
        assert_eq!((s, acc["access_level"].as_str()), (200, Some("user")));

        // Retention.
        assert_eq!(
            put(&a, &format!("{site}/actions/permissions/artifact-and-log-retention"), json!({ "days": 14 })).0,
            204
        );
        let (s, ret) = get(&a, &format!("{site}/actions/permissions/artifact-and-log-retention"));
        assert_eq!((s, ret["days"].as_u64()), (200, Some(14)));

        // Fork PR contributor approval.
        assert_eq!(
            put(
                &a,
                &format!("{site}/actions/permissions/fork-pr-contributor-approval"),
                json!({ "approval_policy": "all_external_contributors" })
            )
            .0,
            204
        );
        let (s, fork) = get(&a, &format!("{site}/actions/permissions/fork-pr-contributor-approval"));
        assert_eq!((s, fork["approval_policy"].as_str()), (200, Some("all_external_contributors")));
    }
}
