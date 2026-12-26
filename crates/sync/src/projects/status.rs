//! Project status updates and archived items: wants and outbox changes.

use std::collections::HashMap;

use github::{ApiError, Client};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use store::Store;

use super::{graph, key_filter, project};
use crate::{Want, patch::Pages};

const STATUS_UPDATES: &str = "\
query ProjectStatusUpdates($owner: String!, $number: Int!, $after: String) {
  repositoryOwner(login: $owner) {
    ... on ProjectV2Owner {
      projectV2(number: $number) {
        statusUpdates(first: 20, after: $after, orderBy: { field: CREATED_AT, direction: DESC }) {
          totalCount
          pageInfo { hasNextPage endCursor }
          nodes {
            id status body bodyHTML startDate targetDate createdAt updatedAt
            creator { login avatarUrl }
          }
        }
      }
    }
  }
}";

const ARCHIVED_ITEMS: &str = "\
query ProjectArchivedItems($owner: String!, $number: Int!, $query: String, $after: String) {
  repositoryOwner(login: $owner) {
    ... on ProjectV2Owner {
      projectV2(number: $number) {
        items(first: 50, after: $after, archivedStates: ARCHIVED, query: $query, orderBy: { field: POSITION, direction: ASC }) {
          totalCount
          pageInfo { hasNextPage endCursor }
          nodes {
            id
            type
            isArchived
            updatedAt
            content {
              __typename
              ... on Issue {
                id number title url state stateReason createdAt updatedAt closedAt
                repository { nameWithOwner }
              }
              ... on PullRequest {
                id number title url state isDraft createdAt updatedAt closedAt
                repository { nameWithOwner }
              }
              ... on DraftIssue {
                id title createdAt updatedAt
              }
            }
          }
        }
      }
    }
  }
}";

/// Store key prefix shared by all status update pages of a project.
pub fn status_updates_prefix(owner: &str, number: u64) -> String {
    format!("graphql:ProjectStatusUpdates:{}/{number}:", owner.to_ascii_lowercase())
}

/// One page of up to 20 status updates of a project, newest first.
pub fn status_updates(owner: &str, number: u64, after: Option<&str>) -> Want {
    let name = format!("ProjectStatusUpdates:{}/{number}", owner.to_ascii_lowercase());
    graph(name, STATUS_UPDATES.into(), &json!({ "owner": owner, "number": number, "after": after }))
}

/// Store key prefix shared by all archived item pages of a project, whatever their search query.
pub fn archived_items_prefix(owner: &str, number: u64) -> String {
    format!("graphql:ProjectArchivedItems:{}/{number}:", owner.to_ascii_lowercase())
}

/// One page of up to 50 archived items of a project, filtered on the server by `query`.
pub fn archived_items(owner: &str, number: u64, filter: &str, after: Option<&str>) -> Want {
    let name = format!("ProjectArchivedItems:{}/{number}", owner.to_ascii_lowercase());
    let query = (!filter.trim().is_empty()).then_some(filter.trim());
    graph(name, ARCHIVED_ITEMS.into(), &json!({ "owner": owner, "number": number, "query": query, "after": after }))
}

/// Rebuilds an `archived_items` want from a saved store key under `archived_items_prefix`.
pub fn archived_items_from_key(owner: &str, number: u64, key: &str) -> Option<Want> {
    let prefix = archived_items_prefix(owner, number);
    let variables = key.strip_prefix(&prefix)?;
    let _: Value = serde_json::from_str(variables).ok()?;
    let name = format!("ProjectArchivedItems:{}/{number}", owner.to_ascii_lowercase());
    Some(Want::Graph { name, query: ARCHIVED_ITEMS.into(), variables: variables.into() })
}

/// Saved archived item wants (up to two most recent queries) to refetch after archive/unarchive/delete.
pub(super) fn touched_archived(account: u64, store: &Store, owner: &str, number: u64) -> Vec<Want> {
    let mut out = Vec::new();
    let prefix = archived_items_prefix(owner, number);
    let Ok(saved) = store.pages_under(account, &prefix) else { return out };
    let mut by_filter: HashMap<Option<String>, (u64, Vec<String>)> = HashMap::new();
    for kp in saved {
        let filter = key_filter(&prefix, &kp.key);
        let entry = by_filter.entry(filter).or_insert((0, Vec::new()));
        entry.0 = entry.0.max(kp.page.fetched_at);
        entry.1.push(kp.key);
    }
    let mut groups: Vec<_> = by_filter.into_values().collect();
    groups.sort_by_key(|g| std::cmp::Reverse(g.0));
    for (_, keys) in groups.into_iter().take(2) {
        for key in keys {
            if let Some(want) = archived_items_from_key(owner, number, &key) {
                out.push(want);
            }
        }
    }
    out
}

/// A nullable field on a status update: unchanged, set to a value, or cleared (`null`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "op", content = "value", rename_all = "snake_case")]
pub enum FieldUpdate {
    #[default]
    Keep,
    Set(String),
    Clear,
}

impl FieldUpdate {
    pub fn from_diff(old: Option<&str>, new: Option<String>) -> Self {
        if old == new.as_deref() {
            Self::Keep
        } else {
            match new {
                Some(v) => Self::Set(v),
                None => Self::Clear,
            }
        }
    }

    pub fn is_keep(&self) -> bool {
        matches!(self, Self::Keep)
    }

    fn as_json(&self) -> Option<Value> {
        match self {
            Self::Keep => None,
            Self::Set(v) => Some(json!(v)),
            Self::Clear => Some(Value::Null),
        }
    }
}

/// Creating, editing or deleting a project status update.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusChange {
    Create {
        status: Option<String>,
        start_date: Option<String>,
        target_date: Option<String>,
        body: String,
    },
    /// Only non-`Keep` fields are sent; `Clear` sends JSON `null`.
    Edit {
        id: String,
        #[serde(default)]
        status: FieldUpdate,
        #[serde(default)]
        start_date: FieldUpdate,
        #[serde(default)]
        target_date: FieldUpdate,
        #[serde(default)]
        body: Option<String>,
    },
    Delete {
        id: String,
    },
}

impl StatusChange {
    pub(crate) fn repeatable(&self) -> bool {
        !matches!(self, Self::Create { .. })
    }

    pub(crate) fn fine_if_gone(&self) -> bool {
        matches!(self, Self::Delete { .. })
    }

    pub(crate) fn apply(&self, pages: &mut Pages, owner: &str, number: u64) -> store::Result<()> {
        let prefix = status_updates_prefix(owner, number);
        let first_want = status_updates(owner, number, None);
        let project_want = project(owner, number);
        match self {
            Self::Create { status, start_date, target_date, body } => {
                let pending = json!({
                    "id": format!("pending:status:{}", body.len()),
                    "status": status,
                    "body": body,
                    "bodyHTML": null,
                    "startDate": start_date,
                    "targetDate": target_date,
                    "createdAt": "",
                    "updatedAt": "",
                    "creator": null,
                });
                pages.patch(&first_want, |doc| {
                    let Some(su) =
                        doc.pointer_mut("/repositoryOwner/projectV2/statusUpdates").and_then(Value::as_object_mut)
                    else {
                        return;
                    };
                    let Some(nodes) = su.get_mut("nodes").and_then(Value::as_array_mut) else { return };
                    if nodes.first().and_then(|n| n["id"].as_str()) == pending["id"].as_str() {
                        return;
                    }
                    nodes.insert(0, pending.clone());
                    let total = su["totalCount"].as_u64().unwrap_or(0) + 1;
                    su["totalCount"] = json!(total);
                })?;
                if let Some(s) = status {
                    patch_project_status(pages, &project_want, Some(s.as_str()))?;
                }
                Ok(())
            }
            Self::Edit { id, status, start_date, target_date, body } => {
                let mut newest_status: Option<Option<String>> = None;
                pages.patch_under(&prefix, |_key, doc| {
                    let Some(nodes) =
                        doc.pointer_mut("/repositoryOwner/projectV2/statusUpdates/nodes").and_then(Value::as_array_mut)
                    else {
                        return;
                    };
                    let is_first = nodes.first().and_then(|n| n["id"].as_str()) == Some(id.as_str());
                    if let Some(node) =
                        nodes.iter_mut().find(|n| n["id"].as_str() == Some(id.as_str())).and_then(Value::as_object_mut)
                    {
                        if let Some(v) = status.as_json() {
                            if is_first {
                                newest_status = Some(v.as_str().map(str::to_string));
                            }
                            node.insert("status".into(), v);
                        }
                        if let Some(v) = start_date.as_json() {
                            node.insert("startDate".into(), v);
                        }
                        if let Some(v) = target_date.as_json() {
                            node.insert("targetDate".into(), v);
                        }
                        if let Some(b) = body {
                            node.insert("body".into(), json!(b));
                            node.insert("bodyHTML".into(), Value::Null);
                        }
                    }
                })?;
                if let Some(s) = newest_status {
                    patch_project_status(pages, &project_want, s.as_deref())?;
                }
                Ok(())
            }
            Self::Delete { id } => {
                let mut next_newest: Option<Option<String>> = None;
                pages.patch_under(&prefix, |_key, doc| {
                    let Some(su) =
                        doc.pointer_mut("/repositoryOwner/projectV2/statusUpdates").and_then(Value::as_object_mut)
                    else {
                        return;
                    };
                    let Some(nodes) = su.get_mut("nodes").and_then(Value::as_array_mut) else { return };
                    let was_first = nodes.first().and_then(|n| n["id"].as_str()) == Some(id.as_str());
                    let before = nodes.len();
                    nodes.retain(|n| n["id"].as_str() != Some(id.as_str()));
                    let removed = nodes.len() < before;
                    if removed && was_first {
                        next_newest = Some(nodes.first().and_then(|n| n["status"].as_str()).map(str::to_string));
                    }
                    if removed {
                        let total = su["totalCount"].as_u64().unwrap_or(0).saturating_sub(1);
                        su["totalCount"] = json!(total);
                    }
                })?;
                if let Some(s) = next_newest {
                    patch_project_status(pages, &project_want, s.as_deref())?;
                }
                Ok(())
            }
        }
    }

    pub(crate) fn send(&self, project_id: &str, client: &Client) -> Result<(), ApiError> {
        match self {
            Self::Create { status, start_date, target_date, body } => {
                let mut input = Map::new();
                input.insert("projectId".into(), json!(project_id));
                if let Some(s) = status {
                    input.insert("status".into(), json!(s));
                }
                if let Some(d) = start_date {
                    input.insert("startDate".into(), json!(d));
                }
                if let Some(d) = target_date {
                    input.insert("targetDate".into(), json!(d));
                }
                input.insert("body".into(), json!(body));
                let query = "mutation($input: CreateProjectV2StatusUpdateInput!) { \
                             createProjectV2StatusUpdate(input: $input) { clientMutationId } }";
                client.graphql::<Value>(query, json!({ "input": Value::Object(input) })).map(drop)
            }
            Self::Edit { id, status, start_date, target_date, body } => {
                let mut input = Map::new();
                input.insert("statusUpdateId".into(), json!(id));
                if let Some(v) = status.as_json() {
                    input.insert("status".into(), v);
                }
                if let Some(v) = start_date.as_json() {
                    input.insert("startDate".into(), v);
                }
                if let Some(v) = target_date.as_json() {
                    input.insert("targetDate".into(), v);
                }
                if let Some(b) = body {
                    input.insert("body".into(), json!(b));
                }
                let query = "mutation($input: UpdateProjectV2StatusUpdateInput!) { \
                             updateProjectV2StatusUpdate(input: $input) { clientMutationId } }";
                client.graphql::<Value>(query, json!({ "input": Value::Object(input) })).map(drop)
            }
            Self::Delete { id } => {
                let query = "mutation($input: DeleteProjectV2StatusUpdateInput!) { \
                             deleteProjectV2StatusUpdate(input: $input) { clientMutationId } }";
                client.graphql::<Value>(query, json!({ "input": { "statusUpdateId": id } })).map(drop)
            }
        }
    }

    pub(crate) fn touches_in(&self, account: u64, store: &Store, owner: &str, number: u64) -> Vec<Want> {
        let mut out = vec![project(owner, number), status_updates(owner, number, None)];
        let prefix = status_updates_prefix(owner, number);
        if let Ok(saved) = store.pages_under(account, &prefix) {
            for kp in saved {
                if let Some(vars) = kp.key.strip_prefix(&prefix)
                    && let Ok(v) = serde_json::from_str::<Value>(vars)
                    && let Some(after) = v["after"].as_str()
                {
                    out.push(status_updates(owner, number, Some(after)));
                }
            }
        }
        out
    }
}

fn patch_project_status(pages: &mut Pages, project_want: &Want, status: Option<&str>) -> store::Result<()> {
    pages.patch(project_want, |doc| {
        if let Some(p) = doc.pointer_mut("/repositoryOwner/projectV2").and_then(Value::as_object_mut) {
            let nodes = match status {
                Some(s) => json!([{ "status": s }]),
                None => json!([]),
            };
            p.insert("statusUpdates".into(), json!({ "nodes": nodes }));
        }
    })
}
