//! Demo status updates for GitHub Projects (v2).

use serde_json::{Value, json};

use super::super::data::{days_ago, now_iso};
use super::{DemoProject, DemoProjects, cursor_offset, date_offset};

pub(super) struct DemoStatusUpdate {
    pub id: String,
    pub status: Option<String>,
    pub body: String,
    pub start_date: Option<String>,
    pub target_date: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub creator: String,
}

pub(super) fn seed_p1() -> Vec<DemoStatusUpdate> {
    vec![
        DemoStatusUpdate {
            id: "PVTSU_1".into(),
            status: Some("ON_TRACK".into()),
            body: "Fuel valve testing passed all cold-flow runs. Telemetry integration is on schedule for Sprint 4."
                .into(),
            start_date: Some(date_offset(-14)),
            target_date: Some(date_offset(30)),
            created_at: days_ago(2),
            updated_at: days_ago(2),
            creator: "mona-dev".into(),
        },
        DemoStatusUpdate {
            id: "PVTSU_2".into(),
            status: Some("AT_RISK".into()),
            body: "Waiting on avionics supplier firmware drop. Tracking mitigation in the launch checklist.".into(),
            start_date: Some(date_offset(-28)),
            target_date: Some(date_offset(14)),
            created_at: days_ago(16),
            updated_at: days_ago(16),
            creator: "octocat".into(),
        },
    ]
}

pub(super) fn seed_one(id: &str, status: &str, body: &str, days: u64) -> Vec<DemoStatusUpdate> {
    vec![DemoStatusUpdate {
        id: id.into(),
        status: Some(status.into()),
        body: body.into(),
        start_date: None,
        target_date: None,
        created_at: days_ago(days),
        updated_at: days_ago(days),
        creator: "mona-dev".into(),
    }]
}

pub(super) fn page(proj: &DemoProject, first: usize, after: Option<&str>) -> Value {
    let total = proj.status_updates.len();
    let start = cursor_offset(after).min(total);
    let end = (start + first).min(total);
    let has_next = end < total;
    let end_cursor = (end > start).then(|| format!("c:{end}"));
    let nodes: Vec<Value> = proj.status_updates[start..end].iter().map(status_json).collect();
    json!({
        "totalCount": total,
        "pageInfo": { "hasNextPage": has_next, "endCursor": end_cursor },
        "nodes": nodes,
    })
}

fn status_json(u: &DemoStatusUpdate) -> Value {
    let html = if u.body.is_empty() { String::new() } else { format!("<p>{}</p>", u.body) };
    json!({
        "id": u.id,
        "status": u.status,
        "body": u.body,
        "bodyHTML": html,
        "startDate": u.start_date,
        "targetDate": u.target_date,
        "createdAt": u.created_at,
        "updatedAt": u.updated_at,
        "creator": { "login": u.creator, "avatarUrl": "" },
    })
}

pub(super) fn handle_mutation(
    projects: &mut DemoProjects,
    query: &str,
    input: &Value,
    viewer: &str,
) -> Option<(u16, Value)> {
    if query.contains("createProjectV2StatusUpdate") {
        let pid = input["projectId"].as_str().unwrap_or("");
        projects.next_id += 1;
        let id = format!("PVTSU_{}", projects.next_id);
        let Some(proj) = projects.projects.iter_mut().find(|p| p.id == pid) else {
            return Some((200, json!({ "errors": [{ "type": "NOT_FOUND", "message": "Project not found" }] })));
        };
        let now = now_iso();
        proj.status_updates.insert(
            0,
            DemoStatusUpdate {
                id,
                status: input.get("status").and_then(Value::as_str).map(str::to_string),
                body: input.get("body").and_then(Value::as_str).unwrap_or("").into(),
                start_date: input.get("startDate").and_then(Value::as_str).map(str::to_string),
                target_date: input.get("targetDate").and_then(Value::as_str).map(str::to_string),
                created_at: now.clone(),
                updated_at: now,
                creator: viewer.into(),
            },
        );
        return Some((200, json!({ "data": { "createProjectV2StatusUpdate": { "clientMutationId": null } } })));
    }
    if query.contains("updateProjectV2StatusUpdate") {
        let id = input["statusUpdateId"].as_str().unwrap_or("");
        let obj = input.as_object()?;
        for proj in &mut projects.projects {
            if let Some(u) = proj.status_updates.iter_mut().find(|u| u.id == id) {
                if let Some(v) = obj.get("status") {
                    u.status = v.as_str().map(str::to_string);
                }
                if let Some(v) = obj.get("startDate") {
                    u.start_date = v.as_str().map(str::to_string);
                }
                if let Some(v) = obj.get("targetDate") {
                    u.target_date = v.as_str().map(str::to_string);
                }
                if let Some(v) = obj.get("body").and_then(Value::as_str) {
                    u.body = v.into();
                }
                u.updated_at = now_iso();
                return Some((200, json!({ "data": { "updateProjectV2StatusUpdate": { "clientMutationId": null } } })));
            }
        }
        return Some((200, json!({ "errors": [{ "type": "NOT_FOUND", "message": "Status update not found" }] })));
    }
    if query.contains("deleteProjectV2StatusUpdate") {
        let id = input["statusUpdateId"].as_str().unwrap_or("");
        for proj in &mut projects.projects {
            let before = proj.status_updates.len();
            proj.status_updates.retain(|u| u.id != id);
            if proj.status_updates.len() < before {
                return Some((200, json!({ "data": { "deleteProjectV2StatusUpdate": { "clientMutationId": null } } })));
            }
        }
        return Some((200, json!({ "errors": [{ "type": "NOT_FOUND", "message": "Status update not found" }] })));
    }
    None
}
