//! What an issue is tied to: other issues, pull requests and branches.

use github::{
    ApiError, Client, Method,
    graph::{LinkedIssue, LinkedPull},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use store::Store;

use crate::{Want, action::resolve_node_id, editing, patch::Pages, projects::NewValue, wants};

/// One change to what an issue is tied to. `on` is false to take it away.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkChange {
    /// `id` is this issue's number in the REST API, where the parent keeps its sub-issues.
    Parent {
        id: u64,
        parent: LinkedIssue,
        on: bool,
    },
    BlockedBy {
        other: LinkedIssue,
        on: bool,
    },
    Blocking {
        other: LinkedIssue,
        on: bool,
    },
    Related {
        other: LinkedIssue,
        on: bool,
    },
    /// Closes the issue as a duplicate of the other. Off, it stays closed.
    Duplicate {
        other: LinkedIssue,
        on: bool,
    },
    /// Merging the pull request closes the issue.
    Pull {
        other: LinkedPull,
        on: bool,
    },
    /// Makes a branch on GitHub that starts at `oid`. `repo_id` is GraphQL's.
    Branch {
        name: String,
        oid: String,
        repo: String,
        repo_id: String,
    },
    /// Only the link goes. The branch stays.
    UnlinkBranch {
        id: String,
    },
    /// `None` clears it.
    Field {
        id: String,
        value: Option<NewValue>,
    },
    Status {
        id: String,
    },
    /// Puts a sub-issue right before or after another. Both are GraphQL's ids.
    Order {
        child: String,
        next_to: String,
        after: bool,
    },
    /// Does what an agent suggested, or turns it down. `input` is how GitHub names it.
    Suggestion {
        id: String,
        actor: String,
        input: Value,
        accept: bool,
    },
}

impl LinkChange {
    pub(crate) fn apply(&self, pages: &mut Pages, repo: &str, number: u64) -> store::Result<()> {
        if let Self::Duplicate { on: true, .. } = self {
            pages.patch(&wants::issue(repo, number), |doc| {
                doc["state"] = json!("closed");
                doc["state_reason"] = json!("duplicate");
            })?;
        }
        match self {
            Self::Field { id, value } => {
                crate::projects::set_on_issue(pages, (repo, number), id, value.as_ref())?;
                return pages.patch(&wants::issue_fields(repo, number), |doc| set_field(doc, id, value.as_ref()));
            }
            Self::Status { id } => {
                return pages.patch(&wants::issue_fields(repo, number), |doc| {
                    let Some(repository) = doc.get_mut("repository").filter(|r| r["issue"].is_object()) else { return };
                    let status = find(&repository["planningStatuses"], id).cloned();
                    repository["issue"]["status"] = status.unwrap_or(Value::Null);
                });
            }
            Self::Order { child, next_to, after } => {
                return pages.patch(&editing::sub_issues(repo, number), |doc| {
                    if let Some(list) = doc.as_array_mut() {
                        reorder(list, child, next_to, *after);
                    }
                });
            }
            // What it changes shows once GitHub did it.
            Self::Suggestion { id, .. } => {
                return pages.patch(&wants::issue_suggestions(repo, number), |doc| {
                    let list = doc.pointer_mut("/repository/issue/pendingSuggestions").and_then(Value::as_array_mut);
                    if let Some(list) = list {
                        list.retain(|suggestion| suggestion["id"] != **id);
                    }
                });
            }
            _ => {}
        }
        pages.patch(&wants::issue_extra(repo, number), |doc| {
            let Some(issue) = doc.pointer_mut("/repository/issue").filter(|issue| issue.is_object()) else { return };
            match self {
                Self::Parent { parent, on, .. } => issue["parent"] = if *on { json!(parent) } else { Value::Null },
                Self::BlockedBy { other, on } => set(&mut issue["blockedBy"], &other.id, json!(other), *on),
                Self::Blocking { other, on } => set(&mut issue["blocking"], &other.id, json!(other), *on),
                Self::Related { other, on } => set(&mut issue["relatesTo"], &other.id, json!(other), *on),
                Self::Duplicate { other, on: true } => {
                    issue["duplicateOf"] = json!(other);
                    issue["stateReason"] = json!("DUPLICATE");
                }
                Self::Duplicate { on: false, .. } => issue["duplicateOf"] = Value::Null,
                Self::Pull { other, on } => {
                    set(&mut issue["closedByPullRequestsReferences"], &other.id, json!(other), *on)
                }
                Self::Branch { name, repo, .. } => {
                    // GitHub makes up the id. Without one, it can't be unlinked yet.
                    let branch = json!({ "id": "", "ref": { "name": name, "repository": { "nameWithOwner": repo } } });
                    set(&mut issue["linkedBranches"], "", branch, true);
                }
                Self::UnlinkBranch { id } => set(&mut issue["linkedBranches"], id, Value::Null, false),
                Self::Field { .. } | Self::Status { .. } | Self::Order { .. } | Self::Suggestion { .. } => {}
            }
        })
    }

    pub(crate) fn send(
        &self,
        account: u64,
        store: &Store,
        repo: &str,
        number: u64,
        client: &Client,
    ) -> Result<(), ApiError> {
        let me = || resolve_node_id(account, store, repo, number, client);
        let (mutation, input) = match self {
            Self::Parent { id, parent, on } => {
                let parent = format!("/repos/{}/issues/{}", parent.repository.name_with_owner, parent.number);
                let (method, path, body) = match on {
                    true => (Method::POST, "sub_issues", json!({ "sub_issue_id": id, "replace_parent": true })),
                    false => (Method::DELETE, "sub_issue", json!({ "sub_issue_id": id })),
                };
                return client.write(method, &format!("{parent}/{path}"), Some(&body)).map(drop);
            }
            Self::BlockedBy { other, on } => (
                if *on { "addBlockedBy" } else { "removeBlockedBy" },
                json!({ "issueId": me()?, "blockingIssueId": other.id }),
            ),
            Self::Blocking { other, on } => (
                if *on { "addBlockedBy" } else { "removeBlockedBy" },
                json!({ "issueId": other.id, "blockingIssueId": me()? }),
            ),
            Self::Related { other, on } => (
                if *on { "addRelatesTo" } else { "removeRelatesTo" },
                json!({ "issueId": me()?, "relatedIssueId": other.id }),
            ),
            Self::Duplicate { other, on: true } => {
                ("closeIssue", json!({ "issueId": me()?, "stateReason": "DUPLICATE", "duplicateIssueId": other.id }))
            }
            Self::Duplicate { other, on: false } => {
                ("unmarkIssueAsDuplicate", json!({ "duplicateId": me()?, "canonicalId": other.id }))
            }
            Self::Pull { other, on } => (
                if *on { "addCloseIssueReferences" } else { "removeCloseIssueReferences" },
                json!({ "issueId": me()?, "pullRequestIds": [other.id] }),
            ),
            Self::Branch { name, oid, repo_id, .. } => {
                ("createLinkedBranch", json!({ "issueId": me()?, "name": name, "oid": oid, "repositoryId": repo_id }))
            }
            Self::UnlinkBranch { id } => ("deleteLinkedBranch", json!({ "linkedBranchId": id })),
            Self::Field { id, value } => {
                let field = sent_field(id, value.as_ref())?;
                ("setIssueFieldValue", json!({ "issueId": me()?, "issueFields": [field] }))
            }
            Self::Status { id } => ("setIssueStatus", json!({ "issueId": me()?, "statusId": id })),
            Self::Order { child, next_to, after } => {
                let place = if *after { "afterId" } else { "beforeId" };
                ("reprioritizeSubIssue", json!({ "issueId": me()?, "subIssueId": child, place: next_to }))
            }
            Self::Suggestion { actor, input, accept, .. } => (
                if *accept { "applyPendingIssueSuggestions" } else { "rejectPendingIssueSuggestions" },
                json!({ "issueId": me()?, "actorId": actor, "suggestions": [input] }),
            ),
        };
        let kind = format!("{}{}Input", mutation[..1].to_uppercase(), &mutation[1..]);
        let query = format!("mutation($input: {kind}!) {{ {mutation}(input: $input) {{ clientMutationId }} }}");
        client.graphql::<Value>(&query, json!({ "input": input })).map(drop)
    }

    /// Saved answers that are out of date once this is done, on both ends.
    pub(crate) fn touches(&self, repo: &str, number: u64) -> Vec<Want> {
        let mut wants = vec![wants::issue_extra(repo, number), wants::timeline(repo, number)];
        match self {
            Self::Field { .. } | Self::Status { .. } => {
                return vec![wants::issue_fields(repo, number), wants::timeline(repo, number)];
            }
            Self::Order { .. } => return vec![editing::sub_issues(repo, number)],
            Self::Suggestion { accept: false, .. } => return vec![wants::issue_suggestions(repo, number)],
            Self::Suggestion { .. } => {
                let (issue, fields) = (wants::issue(repo, number), wants::issue_fields(repo, number));
                wants.extend([wants::issue_suggestions(repo, number), issue, fields]);
            }
            Self::Parent { parent, .. } => {
                let (there, above) = (&parent.repository.name_with_owner, parent.number);
                wants.extend([
                    editing::parent_issue(repo, number),
                    editing::sub_issues(there, above),
                    wants::issue(there, above),
                ]);
            }
            Self::BlockedBy { other, .. } | Self::Blocking { other, .. } | Self::Related { other, .. } => {
                wants.push(wants::issue_extra(&other.repository.name_with_owner, other.number));
            }
            Self::Duplicate { .. } => wants.push(wants::issue(repo, number)),
            Self::Pull { other, .. } => {
                wants.push(wants::pull_extra(&other.repository.name_with_owner, other.number));
            }
            Self::Branch { repo: there, .. } => wants.push(editing::branches(there)),
            Self::UnlinkBranch { .. } => {}
        }
        wants
    }

    /// A second branch of the same name is refused, though the first may be there. So is a second
    /// answer to a suggestion.
    pub(crate) fn repeatable(&self) -> bool {
        !matches!(self, Self::Branch { .. } | Self::Suggestion { .. })
    }

    pub(crate) fn fine_if_gone(&self) -> bool {
        match self {
            Self::Parent { on, .. }
            | Self::BlockedBy { on, .. }
            | Self::Blocking { on, .. }
            | Self::Related { on, .. }
            | Self::Duplicate { on, .. }
            | Self::Pull { on, .. } => !on,
            Self::Branch { .. }
            | Self::Field { .. }
            | Self::Status { .. }
            | Self::Order { .. }
            | Self::Suggestion { .. } => false,
            Self::UnlinkBranch { .. } => true,
        }
    }
}

/// Puts something in a list of GraphQL's, or takes it out, and counts it if the list has a count.
fn set(list: &mut Value, id: &str, value: Value, on: bool) {
    if !list["nodes"].is_array() {
        *list = json!({ "nodes": [] });
    }
    let count = list["totalCount"].as_u64();
    let nodes = list["nodes"].as_array_mut().expect("it was just made one");
    let before = nodes.len();
    match on {
        true if id.is_empty() || !nodes.iter().any(|node| node["id"] == id) => nodes.push(value),
        true => {}
        false => nodes.retain(|node| node["id"] != id),
    }
    let after = nodes.len();
    if let Some(count) = count {
        list["totalCount"] = json!((count + after as u64).saturating_sub(before as u64));
    }
}

fn find<'a>(list: &'a Value, id: &str) -> Option<&'a Value> {
    list["nodes"].as_array()?.iter().find(|node| node["id"] == id)
}

/// Shows a field's new value as GitHub will answer it.
fn set_field(doc: &mut Value, id: &str, value: Option<&NewValue>) {
    let Some(repository) = doc.get_mut("repository").filter(|r| r["issue"].is_object()) else { return };
    let option = |choice: &String| {
        let options = find(&repository["issueFields"], id).and_then(|field| field["options"].as_array());
        let known = options.and_then(|options| options.iter().find(|option| option["id"] == *choice));
        known.cloned().unwrap_or_else(|| json!({ "id": choice, "name": "", "color": "GRAY" }))
    };
    let node = value.and_then(|value| {
        let (kind, name, value) = match value {
            NewValue::Text(text) => ("Text", "text", json!(text)),
            NewValue::Number(text) => ("Number", "number", json!(text.trim().parse::<f64>().ok())),
            NewValue::Date(date) => ("Date", "date", json!(date)),
            NewValue::Choice(choice) => {
                let option = option(choice);
                let kind = "IssueFieldSingleSelectValue";
                return Some(json!({
                    "__typename": kind, "field": { "id": id },
                    "optionId": choice, "name": option["name"], "color": option["color"],
                }));
            }
            NewValue::Choices(choices) => {
                ("MultiSelect", "options", json!(choices.iter().map(option).collect::<Vec<_>>()))
            }
            // Only projects have those.
            NewValue::Iteration(_) => return None,
        };
        Some(json!({ "__typename": format!("IssueField{kind}Value"), "field": { "id": id }, name: value }))
    });
    let values = &mut repository["issue"]["issueFieldValues"];
    if !values["nodes"].is_array() {
        *values = json!({ "nodes": [] });
    }
    let nodes = values["nodes"].as_array_mut().expect("it was just made one");
    nodes.retain(|node| node["field"]["id"] != id);
    nodes.extend(node);
}

fn refused(message: String) -> ApiError {
    ApiError::Status { status: 422, message }
}

fn sent_field(id: &str, value: Option<&NewValue>) -> Result<Value, ApiError> {
    let (name, value) = match value {
        None => ("delete", json!(true)),
        Some(NewValue::Text(text)) => ("textValue", json!(text)),
        Some(NewValue::Number(text)) => match text.trim().parse::<f64>() {
            Ok(number) if number.is_finite() => ("numberValue", json!(number)),
            _ => return Err(refused(format!("not a valid number: {text}"))),
        },
        Some(NewValue::Date(date)) => ("dateValue", json!(date)),
        Some(NewValue::Choice(choice)) => ("singleSelectOptionId", json!(choice)),
        Some(NewValue::Choices(choices)) => ("multiSelectOptionIds", json!(choices)),
        Some(NewValue::Iteration(_)) => return Err(refused("issues have no iterations".into())),
    };
    Ok(json!({ "fieldId": id, name: value }))
}

/// Moves one entry of REST's list next to another. Nothing moves if either is missing.
fn reorder(list: &mut Vec<Value>, child: &str, next_to: &str, after: bool) {
    let place = |list: &[Value], id: &str| list.iter().position(|entry| entry["node_id"] == id);
    let Some(from) = place(list, child).filter(|_| child != next_to && place(list, next_to).is_some()) else { return };
    let moved = list.remove(from);
    let to = place(list, next_to).expect("it was there, and it isn't the one that was taken out");
    list.insert(to + usize::from(after), moved);
}
