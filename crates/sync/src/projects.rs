//! API wants and changes for GitHub Projects (v2).

use std::collections::HashMap;

use github::{
    ApiError, Client,
    models::{Issue, PullRequest},
    projects::{Project, ProjectAnswer},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use store::{KeyedPage, Store};

use crate::{Want, action::resolve_node_id, patch::Pages, wants};

mod issue_field;
mod manage;
mod setup;
mod status;
mod thread;

pub(crate) use issue_field::{set_on_issue, touched_by_issue};
pub use manage::{NewProject, SettingsChange, more_repositories, workflows};
pub use setup::{FieldChange, PENDING, Values, ViewChange};
pub use status::{
    FieldUpdate, StatusChange, archived_items, archived_items_from_key, archived_items_prefix, status_updates,
    status_updates_prefix,
};
pub use thread::thread_projects;

const ITEMS: &str = include_str!("projects.graphql");

const CARD_FIELDS: &str = "\
fragment ProjectCardFields on ProjectV2 {
  id number title shortDescription closed public updatedAt
  owner { __typename ... on User { login } ... on Organization { login } }
  statusUpdates(first: 1) { nodes { status } }
}";

const OF_REPO: &str = "\
query RepoProjects($owner: String!, $name: String!, $query: String, $after: String) {
  repository(owner: $owner, name: $name) {
    openProjects: projectsV2(first: 0, query: \"is:open\") { totalCount }
    closedProjects: projectsV2(first: 0, query: \"is:closed\") { totalCount }
    projectsV2(first: 30, after: $after, query: $query, orderBy: { field: UPDATED_AT, direction: DESC }) {
      totalCount pageInfo { hasNextPage endCursor }
      nodes { ...ProjectCardFields }
    }
  }
}\n";

const OF_OWNER: &str = "\
query OwnerProjects($login: String!, $query: String, $after: String) {
  repositoryOwner(login: $login) {
    ... on ProjectV2Owner {
      openProjects: projectsV2(first: 0, query: \"is:open\") { totalCount }
      closedProjects: projectsV2(first: 0, query: \"is:closed\") { totalCount }
      projectsV2(first: 30, after: $after, query: $query, orderBy: { field: UPDATED_AT, direction: DESC }) {
        totalCount pageInfo { hasNextPage endCursor }
        nodes { ...ProjectCardFields }
      }
    }
  }
}\n";

const PROJECT: &str = "\
query Project($owner: String!, $number: Int!) {
  repositoryOwner(login: $owner) {
    __typename
    ... on ProjectV2Owner {
      projectV2(number: $number) {
        id number title shortDescription readme closed public template viewerCanUpdate url updatedAt
        statusUpdates(first: 1, orderBy: { field: CREATED_AT, direction: DESC }) { nodes { status } }
        repositories(first: 50) { pageInfo { hasNextPage endCursor } nodes { nameWithOwner } }
        fields(first: 50) {
          nodes {
            __typename
            ... on ProjectV2FieldCommon { id name dataType isIssueField }
            ... on ProjectV2Field { issueField { ...IssueField } }
            ... on ProjectV2SingleSelectField { options { id name color description } issueField { ...IssueField } }
            ... on ProjectV2MultiSelectField {
              multiSelectOptions { id name color description }
              issueField { ...IssueField }
            }
            ... on ProjectV2IterationField {
              configuration {
                iterations { id title startDate duration }
                completedIterations { id title startDate duration }
              }
            }
          }
        }
        views(first: 50, orderBy: { field: POSITION, direction: ASC }) {
          nodes {
            id number name layout filter
            fields(first: 50) { nodes { ... on ProjectV2FieldCommon { id } } }
            groupByFields(first: 10) { nodes { ... on ProjectV2FieldCommon { id } } }
            verticalGroupByFields(first: 10) { nodes { ... on ProjectV2FieldCommon { id } } }
            sortByFields(first: 10) { nodes { direction field { ... on ProjectV2FieldCommon { id } } } }
          }
        }
      }
    }
  }
}
fragment IssueField on IssueFields {
  ... on IssueFieldText { id }
  ... on IssueFieldNumber { id }
  ... on IssueFieldDate { id }
  ... on IssueFieldSingleSelect { id options { id name color description } }
  ... on IssueFieldMultiSelect { id options { id name color description } }
}";

const DRAFT: &str = "\
query ProjectDraft($id: ID!) {
  node(id: $id) {
    ... on DraftIssue {
      id title body bodyHTML createdAt updatedAt
      assignees(first: 10) { nodes { login avatarUrl } }
      creator { login avatarUrl }
    }
  }
}";

fn graph(name: impl Into<String>, query: String, variables: &Value) -> Want {
    Want::Graph { name: name.into(), query, variables: variables.to_string() }
}

fn list_query(closed: bool, words: &str) -> String {
    let state = if closed { "is:closed" } else { "is:open" };
    let words = words.trim();
    if words.is_empty() { state.into() } else { format!("{state} {words}") }
}

/// Projects linked to a repository, 30 a page, latest update first, with open and closed totals.
pub fn of_repo(repo: &str, closed: bool, words: &str, after: Option<&str>) -> Want {
    let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
    let query = list_query(closed, words);
    graph(
        "RepoProjects",
        format!("{OF_REPO}{CARD_FIELDS}"),
        &json!({ "owner": owner, "name": name, "query": query, "after": after }),
    )
}

/// Projects owned by a user or organization, 30 a page, latest update first, with open and closed totals.
pub fn of_owner(login: &str, closed: bool, words: &str, after: Option<&str>) -> Want {
    let query = list_query(closed, words);
    graph(
        "OwnerProjects",
        format!("{OF_OWNER}{CARD_FIELDS}"),
        &json!({ "login": login, "query": query, "after": after }),
    )
}

/// Metadata, up to 50 fields and 50 views of one project.
pub fn project(owner: &str, number: u64) -> Want {
    graph("Project", PROJECT.into(), &json!({ "owner": owner, "number": number }))
}

/// Store key prefix shared by every saved items page of a project, whatever its filter.
pub fn items_prefix(owner: &str, number: u64) -> String {
    format!("graphql:ProjectItems:{}/{number}:", owner.to_ascii_lowercase())
}

/// One page of up to 100 items of a project, filtered by GitHub via `filter`.
pub fn items(owner: &str, number: u64, filter: &str, after: Option<&str>) -> Want {
    let name = format!("ProjectItems:{}/{number}", owner.to_ascii_lowercase());
    let query = (!filter.trim().is_empty()).then_some(filter.trim());
    graph(name, ITEMS.into(), &json!({ "owner": owner, "number": number, "query": query, "after": after }))
}

/// Rebuilds an `items` want from a saved store key under `items_prefix(owner, number)`.
pub fn items_from_key(owner: &str, number: u64, key: &str) -> Option<Want> {
    let prefix = items_prefix(owner, number);
    let variables = key.strip_prefix(&prefix)?;
    let _: Value = serde_json::from_str(variables).ok()?;
    let name = format!("ProjectItems:{}/{number}", owner.to_ascii_lowercase());
    Some(Want::Graph { name, query: ITEMS.into(), variables: variables.into() })
}

/// Full body and details of a draft issue, stored under its own key.
pub fn draft(id: &str) -> Want {
    graph(format!("ProjectDraft:{id}"), DRAFT.into(), &json!({ "id": id }))
}

/// A custom field value to write to a project item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum NewValue {
    Text(String),
    /// Kept as text so `Action` stays `Eq`; parsed to a float when sending.
    Number(String),
    Date(String),
    Choice(String),
    Choices(Vec<String>),
    Iteration(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectChange {
    Set {
        item: String,
        field: String,
        value: NewValue,
    },
    /// Setting a field on an item that was just added, so a refusal never re-adds the item.
    SetAdded {
        item: String,
        field: String,
        value: NewValue,
    },
    Clear {
        item: String,
        field: String,
    },
    Move {
        item: String,
        after: Option<String>,
    },
    AddDraft {
        title: String,
        set: Vec<(String, NewValue)>,
    },
    Add {
        repo: String,
        item_number: u64,
        set: Vec<(String, NewValue)>,
    },
    EditDraft {
        draft: String,
        item: String,
        title: String,
        body: String,
    },
    Convert {
        item: String,
        repo: String,
    },
    Archive {
        item: String,
    },
    Unarchive {
        item: String,
    },
    Delete {
        item: String,
    },
    Close {
        closed: bool,
    },
    View(ViewChange),
    Field(FieldChange),
    Status(StatusChange),
    Settings(SettingsChange),
}

/// A project that a new issue or pull request goes into.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InTo {
    pub id: String,
    pub owner: String,
    pub number: u64,
}

impl ProjectChange {
    pub(crate) fn repeatable(&self) -> bool {
        match self {
            Self::View(change) => return change.repeatable(),
            Self::Field(change) => return change.repeatable(),
            Self::Status(change) => return change.repeatable(),
            Self::Settings(change) => return change.repeatable(),
            _ => {}
        }
        !matches!(self, Self::AddDraft { .. } | Self::Add { .. } | Self::Convert { .. })
    }

    pub(crate) fn fine_if_gone(&self) -> bool {
        matches!(
            self,
            Self::Delete { .. }
                | Self::Archive { .. }
                | Self::View(ViewChange::Delete { .. })
                | Self::Field(FieldChange::Delete { .. })
        ) || matches!(self, Self::Status(change) if change.fine_if_gone())
            || matches!(self, Self::Settings(change) if change.fine_if_gone())
    }

    pub(crate) fn apply(&self, pages: &mut Pages, owner: &str, number: u64, id: &str) -> store::Result<()> {
        let prefix = items_prefix(owner, number);
        let archived_prefix = archived_items_prefix(owner, number);
        match self {
            Self::View(change) => change.apply(pages, owner, number),
            Self::Field(change) => change.apply(pages, owner, number),
            Self::Status(change) => change.apply(pages, owner, number),
            Self::Settings(change) => change.apply(pages, owner, number, id),
            Self::Set { item, field, value } | Self::SetAdded { item, field, value } => {
                let meta = saved_project(pages.account, pages.store, owner, number);
                let mut fv = field_value_json(meta.as_ref(), field, value);
                pages.patch_under(&prefix, |_key, doc| {
                    if let Some(node) = find_item_mut(doc, item) {
                        set_field_value(node, field, fv.clone());
                    }
                })?;
                name_field(meta.as_ref(), &mut fv);
                thread::patch_item(pages, item, |node| set_field_value(node, field, fv.clone()))
            }
            Self::Clear { item, field } => {
                pages.patch_under(&prefix, |_key, doc| {
                    if let Some(node) = find_item_mut(doc, item) {
                        clear_field_value(node, field);
                    }
                })?;
                thread::patch_item(pages, item, |node| clear_field_value(node, field))
            }
            Self::Move { item, after } => apply_move(pages, &prefix, item, after.as_deref()),
            Self::AddDraft { title, set } => {
                let meta = saved_project(pages.account, pages.store, owner, number);
                let id = format!("pending:{title}");
                let fvs: Vec<Value> =
                    set.iter().map(|(field, val)| field_value_json(meta.as_ref(), field, val)).collect();
                let pending = json!({
                    "id": id,
                    "type": "DRAFT_ISSUE",
                    "isArchived": false,
                    "updatedAt": "",
                    "content": {
                        "__typename": "DraftIssue",
                        "id": id,
                        "title": title,
                    },
                    "fieldValues": { "nodes": fvs },
                });
                pages.patch_under(&prefix, |_key, doc| append_if_last_page(doc, &pending))
            }
            Self::Add { repo, item_number, set } => {
                let meta = saved_project(pages.account, pages.store, owner, number);
                let id = format!("pending:{repo}#{item_number}");
                let mut fvs: Vec<Value> =
                    set.iter().map(|(field, val)| field_value_json(meta.as_ref(), field, val)).collect();
                fvs.iter_mut().for_each(|fv| name_field(meta.as_ref(), fv));
                thread::add_item(pages, (owner, number), (repo, *item_number), &fvs)?;
                let (kind, content) = pending_content(pages.account, pages.store, repo, *item_number);
                let pending = json!({
                    "id": id,
                    "type": kind,
                    "isArchived": false,
                    "updatedAt": "",
                    "content": content,
                    "fieldValues": { "nodes": fvs },
                });
                pages.patch_under(&prefix, |_key, doc| append_if_last_page(doc, &pending))
            }
            Self::EditDraft { draft: draft_id, item, title, body } => {
                pages.patch(&draft(draft_id), |doc| {
                    if let Some(node) = doc.get_mut("node").and_then(Value::as_object_mut) {
                        node.insert("title".into(), json!(title));
                        node.insert("body".into(), json!(body));
                    }
                })?;
                pages.patch_under(&prefix, |_key, doc| {
                    if let Some(node) = find_item_mut(doc, item)
                        && let Some(content) = node.get_mut("content").and_then(Value::as_object_mut)
                    {
                        content.insert("title".into(), json!(title));
                    }
                })
            }
            Self::Convert { item, repo } => pages.patch_under(&prefix, |_key, doc| {
                if let Some(node) = find_item_mut(doc, item) {
                    node["type"] = json!("ISSUE");
                    if let Some(content) = node.get_mut("content").and_then(Value::as_object_mut) {
                        content.insert("__typename".into(), json!("Issue"));
                        content.insert("state".into(), json!("OPEN"));
                        content.insert("repository".into(), json!({ "nameWithOwner": repo }));
                    }
                }
            }),
            Self::Archive { item } => {
                remove_item_from_pages(pages, &prefix, item)?;
                thread::remove_item(pages, item)
            }
            Self::Unarchive { item } => remove_item_from_pages(pages, &archived_prefix, item),
            Self::Delete { item } => {
                remove_item_from_pages(pages, &prefix, item)?;
                remove_item_from_pages(pages, &archived_prefix, item)?;
                thread::remove_item(pages, item)
            }
            Self::Close { closed } => SettingsChange::Closed(*closed).apply(pages, owner, number, id),
        }
    }

    /// Sends the change to GitHub. Returns any follow-up changes (such as setting fields on a
    /// newly added item) to queue once the item itself has landed.
    pub(crate) fn send(
        &self,
        account: u64,
        store: &Store,
        project_id: &str,
        client: &Client,
    ) -> Result<Vec<ProjectChange>, ApiError> {
        let graph = |mutation: &str, input: &str, variables: Value| {
            let query = format!("mutation($input: {input}!) {{ {mutation}(input: $input) {{ clientMutationId }} }}");
            client.graphql::<Value>(&query, json!({ "input": variables })).map(|_| Vec::new())
        };
        match self {
            Self::View(change) => change.send(project_id, client).map(|()| Vec::new()),
            Self::Field(change) => change.send(project_id, client).map(|()| Vec::new()),
            Self::Status(change) => change.send(project_id, client).map(|()| Vec::new()),
            Self::Settings(change) => change.send(project_id, client).map(|()| Vec::new()),
            Self::Set { item, field, value } | Self::SetAdded { item, field, value } => {
                send_set(client, project_id, item, field, value).map(|()| Vec::new())
            }
            Self::Clear { item, field } => graph(
                "clearProjectV2ItemFieldValue",
                "ClearProjectV2ItemFieldValueInput",
                json!({ "projectId": project_id, "itemId": item, "fieldId": field }),
            ),
            Self::Move { item, after } => {
                let mut input = json!({ "projectId": project_id, "itemId": item });
                if let Some(after_id) = after {
                    input["afterId"] = json!(after_id);
                }
                graph("updateProjectV2ItemPosition", "UpdateProjectV2ItemPositionInput", input)
            }
            Self::AddDraft { title, set } => {
                let query = "mutation($input: AddProjectV2DraftIssueInput!) { \
                             addProjectV2DraftIssue(input: $input) { projectItem { id } } }";
                let reply: Value =
                    client.graphql(query, json!({ "input": { "projectId": project_id, "title": title } }))?;
                let follow = reply
                    .pointer("/addProjectV2DraftIssue/projectItem/id")
                    .and_then(Value::as_str)
                    .map(|id| {
                        set.iter()
                            .map(|(field, value)| ProjectChange::SetAdded {
                                item: id.into(),
                                field: field.clone(),
                                value: value.clone(),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                Ok(follow)
            }
            Self::Add { repo, item_number, set } => {
                let content_id = resolve_node_id(account, store, repo, *item_number, client)?;
                let query = "mutation($input: AddProjectV2ItemByIdInput!) { \
                             addProjectV2ItemById(input: $input) { item { id } } }";
                let reply: Value =
                    client.graphql(query, json!({ "input": { "projectId": project_id, "contentId": content_id } }))?;
                let follow = reply
                    .pointer("/addProjectV2ItemById/item/id")
                    .and_then(Value::as_str)
                    .map(|id| {
                        set.iter()
                            .map(|(field, value)| ProjectChange::SetAdded {
                                item: id.into(),
                                field: field.clone(),
                                value: value.clone(),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                Ok(follow)
            }
            Self::EditDraft { draft, title, body, .. } => graph(
                "updateProjectV2DraftIssue",
                "UpdateProjectV2DraftIssueInput",
                json!({ "draftIssueId": draft, "title": title, "body": body }),
            ),
            Self::Convert { item, repo } => {
                let info: Value = client.get(&format!("/repos/{repo}"))?;
                let repo_id = info["node_id"].as_str().filter(|s| !s.is_empty()).ok_or(ApiError::NotFound)?;
                graph(
                    "convertProjectV2DraftIssueItemToIssue",
                    "ConvertProjectV2DraftIssueItemToIssueInput",
                    json!({ "itemId": item, "repositoryId": repo_id }),
                )
            }
            Self::Archive { item } => graph(
                "archiveProjectV2Item",
                "ArchiveProjectV2ItemInput",
                json!({ "projectId": project_id, "itemId": item }),
            ),
            Self::Unarchive { item } => graph(
                "unarchiveProjectV2Item",
                "UnarchiveProjectV2ItemInput",
                json!({ "projectId": project_id, "itemId": item }),
            ),
            Self::Delete { item } => graph(
                "deleteProjectV2Item",
                "DeleteProjectV2ItemInput",
                json!({ "projectId": project_id, "itemId": item }),
            ),
            Self::Close { closed } => SettingsChange::Closed(*closed).send(project_id, client).map(|()| Vec::new()),
        }
    }

    /// Saved pages to refetch after this change lands or is refused. Follows at most the pages
    /// of the two most recently fetched item filters.
    pub(crate) fn touches_in(&self, account: u64, store: &Store, owner: &str, number: u64, id: &str) -> Vec<Want> {
        if let Self::Status(change) = self {
            return change.touches_in(account, store, owner, number);
        }
        if let Self::Close { closed } = self {
            return SettingsChange::Closed(*closed).touches(account, store, owner, number, id);
        }
        if let Self::Settings(change) = self {
            return change.touches(account, store, owner, number, id);
        }
        let mut out = Vec::new();
        if matches!(self, Self::View(_) | Self::Field(_)) {
            out.push(project(owner, number));
        }
        // Which items there are and what they say stays the same.
        if matches!(self, Self::View(_)) || matches!(self, Self::Field(change) if !change.changes_items()) {
            return out;
        }
        if let Self::EditDraft { draft: draft_id, .. } = self {
            out.push(draft(draft_id));
        }
        if matches!(self, Self::Archive { .. } | Self::Unarchive { .. } | Self::Delete { .. }) {
            out.extend(status::touched_archived(account, store, owner, number));
        }
        match self {
            Self::Set { item, .. }
            | Self::SetAdded { item, .. }
            | Self::Clear { item, .. }
            | Self::Archive { item }
            | Self::Unarchive { item }
            | Self::Delete { item } => {
                out.extend(thread::holding(account, store, item));
            }
            Self::Add { repo, item_number, .. } => out.push(thread_projects(repo, *item_number)),
            _ => {}
        }
        out.extend(recent_items(account, store, owner, number));
        out
    }
}

/// The saved pages of the two filters that were asked for last.
fn recent_items(account: u64, store: &Store, owner: &str, number: u64) -> Vec<Want> {
    let prefix = items_prefix(owner, number);
    let mut by_filter: HashMap<Option<String>, (u64, Vec<String>)> = HashMap::new();
    for saved in store.pages_under(account, &prefix).unwrap_or_default() {
        let entry = by_filter.entry(key_filter(&prefix, &saved.key)).or_default();
        entry.0 = entry.0.max(saved.page.fetched_at);
        entry.1.push(saved.key);
    }
    let mut groups: Vec<_> = by_filter.into_values().collect();
    groups.sort_by_key(|g| std::cmp::Reverse(g.0));
    groups.iter().take(2).flat_map(|(_, keys)| keys).filter_map(|key| items_from_key(owner, number, key)).collect()
}

fn send_set(client: &Client, project_id: &str, item: &str, field: &str, value: &NewValue) -> Result<(), ApiError> {
    let val = match value {
        NewValue::Text(s) => json!({ "text": s }),
        NewValue::Number(s) => {
            let n: f64 = s
                .trim()
                .parse()
                .ok()
                .filter(|n: &f64| n.is_finite())
                .ok_or_else(|| ApiError::Status { status: 422, message: format!("not a valid number: {s}") })?;
            json!({ "number": n })
        }
        NewValue::Date(s) => json!({ "date": s }),
        NewValue::Choice(id) => json!({ "singleSelectOptionId": id }),
        NewValue::Choices(ids) => json!({ "multiSelectOptionIds": ids }),
        NewValue::Iteration(id) => json!({ "iterationId": id }),
    };
    let query = "mutation($input: UpdateProjectV2ItemFieldValueInput!) { \
                 updateProjectV2ItemFieldValue(input: $input) { clientMutationId } }";
    let input = json!({ "projectId": project_id, "itemId": item, "fieldId": field, "value": val });
    client.graphql::<Value>(query, json!({ "input": input })).map(drop)
}

fn saved_project(account: u64, store: &Store, owner: &str, number: u64) -> Option<Project> {
    store.page_as::<ProjectAnswer>(account, &project(owner, number).key()).ok().flatten()?.owner?.project_v2
}

fn field_value_json(meta: Option<&Project>, field_id: &str, value: &NewValue) -> Value {
    let field = meta.and_then(|p| p.fields.iter().find(|f| f.id == field_id));
    match value {
        NewValue::Text(text) => json!({
            "__typename": "ProjectV2ItemFieldTextValue",
            "field": { "id": field_id },
            "text": text,
        }),
        NewValue::Number(text) => json!({
            "__typename": "ProjectV2ItemFieldNumberValue",
            "field": { "id": field_id },
            "number": text.trim().parse::<f64>().unwrap_or(0.0),
        }),
        NewValue::Date(date) => json!({
            "__typename": "ProjectV2ItemFieldDateValue",
            "field": { "id": field_id },
            "date": date,
        }),
        NewValue::Choice(id) => {
            let opt = field.and_then(|f| f.options.iter().find(|o| o.id == *id));
            json!({
                "__typename": "ProjectV2ItemFieldSingleSelectValue",
                "field": { "id": field_id },
                "optionId": id,
                "name": opt.map_or("", |o| o.name.as_str()),
                "color": opt.map_or("", |o| o.color.as_str()),
            })
        }
        NewValue::Choices(ids) => {
            let opts: Vec<Value> = ids
                .iter()
                .map(|id| {
                    let opt = field.and_then(|f| f.options.iter().find(|o| o.id == *id));
                    json!({
                        "id": id,
                        "name": opt.map_or("", |o| o.name.as_str()),
                        "color": opt.map_or("", |o| o.color.as_str()),
                    })
                })
                .collect();
            json!({
                "__typename": "ProjectV2ItemFieldMultiSelectValue",
                "field": { "id": field_id },
                "options": opts,
            })
        }
        NewValue::Iteration(id) => {
            let it = field.and_then(|f| f.iterations.iter().chain(&f.completed).find(|i| i.id == *id));
            json!({
                "__typename": "ProjectV2ItemFieldIterationValue",
                "field": { "id": field_id },
                "iterationId": id,
                "title": it.map_or("", |i| i.title.as_str()),
                "startDate": it.map_or("", |i| i.start_date.as_str()),
                "duration": it.map_or(0, |i| i.duration),
            })
        }
    }
}

/// A thread's sidebar finds the status by the name of its field.
fn name_field(meta: Option<&Project>, value: &mut Value) {
    let field = meta.and_then(|p| p.fields.iter().find(|f| value["field"]["id"] == f.id.as_str()));
    if let Some(field) = field {
        value["field"]["name"] = json!(field.name);
    }
}

fn remove_item_from_pages(pages: &mut Pages, prefix: &str, item: &str) -> store::Result<()> {
    pages.patch_under(prefix, |_key, doc| {
        let Some(items) = items_obj_mut(doc) else { return };
        let Some(nodes) = items.get_mut("nodes").and_then(Value::as_array_mut) else { return };
        let before = nodes.len();
        nodes.retain(|n| n["id"].as_str() != Some(item));
        if nodes.len() < before {
            let total = items["totalCount"].as_u64().unwrap_or(0).saturating_sub(1);
            items["totalCount"] = json!(total);
        }
    })
}

fn items_obj_mut(doc: &mut Value) -> Option<&mut serde_json::Map<String, Value>> {
    doc.pointer_mut("/repositoryOwner/projectV2/items")?.as_object_mut()
}

fn items_nodes(doc: &Value) -> Option<&Vec<Value>> {
    doc.pointer("/repositoryOwner/projectV2/items/nodes")?.as_array()
}

fn items_nodes_mut(doc: &mut Value) -> Option<&mut Vec<Value>> {
    doc.pointer_mut("/repositoryOwner/projectV2/items/nodes")?.as_array_mut()
}

fn find_item_mut<'a>(doc: &'a mut Value, item_id: &str) -> Option<&'a mut Value> {
    items_nodes_mut(doc)?.iter_mut().find(|n| n["id"].as_str() == Some(item_id))
}

fn set_field_value(item: &mut Value, field_id: &str, fv: Value) {
    if !item["fieldValues"].is_object() {
        item["fieldValues"] = json!({ "nodes": [] });
    }
    if !item["fieldValues"]["nodes"].is_array() {
        item["fieldValues"]["nodes"] = json!([]);
    }
    if let Some(nodes) = item["fieldValues"]["nodes"].as_array_mut() {
        if let Some(slot) = nodes.iter_mut().find(|v| v["field"]["id"].as_str() == Some(field_id)) {
            *slot = fv;
        } else {
            nodes.push(fv);
        }
    }
}

fn clear_field_value(item: &mut Value, field_id: &str) {
    if let Some(nodes) = item.pointer_mut("/fieldValues/nodes").and_then(Value::as_array_mut) {
        nodes.retain(|v| v["field"]["id"].as_str() != Some(field_id));
    }
}

fn append_if_last_page(doc: &mut Value, pending: &Value) {
    let Some(items) = items_obj_mut(doc) else { return };
    if items.get("pageInfo").and_then(|p| p["hasNextPage"].as_bool()).unwrap_or(false) {
        return;
    }
    let id = pending["id"].as_str().unwrap_or_default();
    let Some(nodes) = items.get_mut("nodes").and_then(Value::as_array_mut) else { return };
    if nodes.iter().any(|n| n["id"].as_str() == Some(id)) {
        return;
    }
    nodes.push(pending.clone());
    let total = items["totalCount"].as_u64().unwrap_or(0) + 1;
    items["totalCount"] = json!(total);
}

fn pending_content(account: u64, store: &Store, repo: &str, number: u64) -> (&'static str, Value) {
    if let Ok(Some(pr)) = store.page_as::<PullRequest>(account, &wants::pull(repo, number).key()) {
        let state = if pr.merged {
            "MERGED"
        } else if pr.state == "closed" {
            "CLOSED"
        } else {
            "OPEN"
        };
        return (
            "PULL_REQUEST",
            json!({
                "__typename": "PullRequest",
                "id": pr.node_id,
                "number": number,
                "title": pr.title,
                "state": state,
                "isDraft": pr.draft,
                "repository": { "nameWithOwner": repo },
            }),
        );
    }
    if let Ok(Some(issue)) = store.page_as::<Issue>(account, &wants::issue(repo, number).key()) {
        let is_pr = issue.is_pull_request();
        let state = if issue.state == "closed" { "CLOSED" } else { "OPEN" };
        return (
            if is_pr { "PULL_REQUEST" } else { "ISSUE" },
            json!({
                "__typename": if is_pr { "PullRequest" } else { "Issue" },
                "id": issue.node_id,
                "number": number,
                "title": issue.title,
                "state": state,
                "isDraft": issue.draft,
                "repository": { "nameWithOwner": repo },
            }),
        );
    }
    (
        "ISSUE",
        json!({
            "__typename": "Issue",
            "id": format!("pending:{repo}#{number}"),
            "number": number,
            "title": format!("{repo}#{number}"),
            "state": "OPEN",
            "repository": { "nameWithOwner": repo },
        }),
    )
}

fn key_vars(prefix: &str, key: &str) -> Option<Value> {
    serde_json::from_str(key.strip_prefix(prefix)?).ok()
}

pub(super) fn key_filter(prefix: &str, key: &str) -> Option<String> {
    key_vars(prefix, key)?.get("query")?.as_str().map(str::to_string)
}

fn key_after(prefix: &str, key: &str) -> Option<String> {
    key_vars(prefix, key)?.get("after")?.as_str().map(str::to_string)
}

fn apply_move(pages: &mut Pages, prefix: &str, item: &str, after: Option<&str>) -> store::Result<()> {
    if after == Some(item) {
        return Ok(());
    }
    if pages.is_arriving() {
        let saved = pages.store.pages_under(pages.account, prefix)?;
        return pages.patch_under(prefix, |key, doc| {
            apply_move_arriving(prefix, key, doc, &saved, item, after);
        });
    }
    let saved = pages.store.pages_under(pages.account, prefix)?;
    let mut by_filter: HashMap<Option<String>, Vec<(KeyedPage, Value)>> = HashMap::new();
    for kp in saved {
        let Ok(doc) = serde_json::from_str::<Value>(&kp.page.body) else { continue };
        let filter = key_filter(prefix, &kp.key);
        by_filter.entry(filter).or_default().push((kp, doc));
    }
    for mut group in by_filter.into_values() {
        order_filter_pages(prefix, &mut group);
        let Some((src_p, src_i)) = find_in_group(&group, item) else { continue };
        let target = match after {
            None => Some((0, 0)),
            Some(after_id) => find_in_group(&group, after_id).map(|(p, i)| (p, i + 1)),
        };
        let Some((dst_p, mut dst_i)) = target else { continue };
        if src_p == dst_p && (src_i == dst_i || src_i + 1 == dst_i) {
            continue;
        }
        let Some(moved) = items_nodes_mut(&mut group[src_p].1).map(|n| n.remove(src_i)) else { continue };
        if src_p == dst_p && src_i < dst_i {
            dst_i -= 1;
        }
        if let Some(nodes) = items_nodes_mut(&mut group[dst_p].1) {
            let idx = dst_i.min(nodes.len());
            nodes.insert(idx, moved);
        }
        for p in [src_p, dst_p] {
            let (kp, doc) = &group[p];
            pages.store.save_page(pages.account, &kp.key, &doc.to_string(), None, kp.page.next.as_deref())?;
            if src_p == dst_p {
                break;
            }
        }
    }
    Ok(())
}

fn apply_move_arriving(prefix: &str, key: &str, doc: &mut Value, saved: &[KeyedPage], item: &str, after: Option<&str>) {
    let filter = key_filter(prefix, key);
    let is_first = key_after(prefix, key).is_none();
    let same_filter: Vec<(&KeyedPage, Value)> = saved
        .iter()
        .filter(|kp| key_filter(prefix, &kp.key) == filter)
        .filter_map(|kp| serde_json::from_str::<Value>(&kp.page.body).ok().map(|d| (kp, d)))
        .collect();

    let item_here = items_nodes(doc).and_then(|n| n.iter().position(|x| x["id"].as_str() == Some(item)));
    let target_here = match after {
        None => is_first.then_some(0),
        Some(after_id) => {
            items_nodes(doc).and_then(|n| n.iter().position(|x| x["id"].as_str() == Some(after_id))).map(|i| i + 1)
        }
    };

    match (item_here, target_here) {
        (Some(src), Some(mut dst)) => {
            if src != dst
                && src + 1 != dst
                && let Some(nodes) = items_nodes_mut(doc)
            {
                let moved = nodes.remove(src);
                if src < dst {
                    dst -= 1;
                }
                nodes.insert(dst.min(nodes.len()), moved);
            }
        }
        (Some(src), None) => {
            // Item is on this page, but its destination is on another saved page of the same filter.
            let target_elsewhere = match after {
                None => {
                    !is_first && same_filter.iter().any(|(kp, _)| kp.key != key && key_after(prefix, &kp.key).is_none())
                }
                Some(after_id) => same_filter.iter().any(|(kp, d)| {
                    kp.key != key
                        && items_nodes(d).is_some_and(|n| n.iter().any(|x| x["id"].as_str() == Some(after_id)))
                }),
            };
            if target_elsewhere && let Some(nodes) = items_nodes_mut(doc) {
                nodes.remove(src);
            }
        }
        (None, Some(dst)) => {
            // Destination is on this page; pull the item from any saved page of the same filter.
            let found = same_filter
                .iter()
                .find_map(|(_, d)| items_nodes(d)?.iter().find(|x| x["id"].as_str() == Some(item)).cloned());
            if let Some(moved) = found
                && let Some(nodes) = items_nodes_mut(doc)
            {
                nodes.insert(dst.min(nodes.len()), moved);
            }
        }
        (None, None) => {}
    }
}

fn order_filter_pages(prefix: &str, group: &mut Vec<(KeyedPage, Value)>) {
    let mut ordered = Vec::with_capacity(group.len());
    let mut cursor: Option<String> = None;
    loop {
        let next = group.iter().position(|(kp, _)| key_after(prefix, &kp.key) == cursor);
        let Some(idx) = next else { break };
        let entry = group.remove(idx);
        cursor = entry
            .1
            .pointer("/repositoryOwner/projectV2/items/pageInfo/endCursor")
            .and_then(Value::as_str)
            .map(str::to_string);
        ordered.push(entry);
        if cursor.is_none() {
            break;
        }
    }
    ordered.append(group);
    *group = ordered;
}

fn find_in_group(group: &[(KeyedPage, Value)], item_id: &str) -> Option<(usize, usize)> {
    for (p, (_, doc)) in group.iter().enumerate() {
        if let Some(nodes) = items_nodes(doc)
            && let Some(i) = nodes.iter().position(|n| n["id"].as_str() == Some(item_id))
        {
            return Some((p, i));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_keys_share_lowercased_prefix_and_rebuild() {
        let prefix = items_prefix("Acme", 1);
        assert_eq!(prefix, "graphql:ProjectItems:acme/1:");
        let page1 = items("Acme", 1, "status:Ready", None);
        let page2 = items("acme", 1, "", Some("cursor-2"));
        assert!(page1.key().starts_with(&prefix));
        assert!(page2.key().starts_with(&prefix));
        assert_ne!(page1.key(), page2.key());
        assert_eq!(items_from_key("Acme", 1, &page1.key()), Some(page1));
        assert_eq!(items_from_key("Acme", 1, &page2.key()), Some(page2));
        assert_eq!(items_from_key("Acme", 2, &items("Acme", 1, "", None).key()), None);
    }

    #[test]
    fn list_queries_include_state_and_words() {
        let w = of_repo("acme/rocket", false, "launch", None);
        let Want::Graph { variables, .. } = w else { panic!() };
        let vars: Value = serde_json::from_str(&variables).unwrap();
        assert_eq!(vars["query"], "is:open launch");

        let w = of_owner("mona-dev", true, "  ", Some("c1"));
        let Want::Graph { variables, .. } = w else { panic!() };
        let vars: Value = serde_json::from_str(&variables).unwrap();
        assert_eq!(vars["query"], "is:closed");
        assert_eq!(vars["after"], "c1");
    }
}
