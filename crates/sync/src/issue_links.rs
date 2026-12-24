//! What an issue is tied to: other issues, pull requests and branches.

use github::{
    ApiError, Client,
    graph::{LinkedIssue, LinkedPull},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use store::Store;

use crate::{Want, action::resolve_node_id, patch::Pages, wants};

/// One change to what an issue is tied to. `on` is false to take it away.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkChange {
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
}

impl LinkChange {
    pub(crate) fn apply(&self, pages: &mut Pages, repo: &str, number: u64) -> store::Result<()> {
        if let Self::Duplicate { on: true, .. } = self {
            pages.patch(&wants::issue(repo, number), |doc| {
                doc["state"] = json!("closed");
                doc["state_reason"] = json!("duplicate");
            })?;
        }
        pages.patch(&wants::issue_extra(repo, number), |doc| {
            let Some(issue) = doc.pointer_mut("/repository/issue").filter(|issue| issue.is_object()) else { return };
            match self {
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
        };
        let kind = format!("{}{}Input", mutation[..1].to_uppercase(), &mutation[1..]);
        let query = format!("mutation($input: {kind}!) {{ {mutation}(input: $input) {{ clientMutationId }} }}");
        client.graphql::<Value>(&query, json!({ "input": input })).map(drop)
    }

    /// Saved answers that are out of date once this is done, on both ends.
    pub(crate) fn touches(&self, repo: &str, number: u64) -> Vec<Want> {
        let mut wants = vec![wants::issue_extra(repo, number), wants::timeline(repo, number)];
        match self {
            Self::BlockedBy { other, .. } | Self::Blocking { other, .. } | Self::Related { other, .. } => {
                wants.push(wants::issue_extra(&other.repository.name_with_owner, other.number));
            }
            Self::Duplicate { .. } => wants.push(wants::issue(repo, number)),
            Self::Pull { other, .. } => {
                wants.push(wants::pull_extra(&other.repository.name_with_owner, other.number));
            }
            Self::Branch { repo: there, .. } => wants.push(crate::editing::branches(there)),
            Self::UnlinkBranch { .. } => {}
        }
        wants
    }

    /// A second branch of the same name is refused, though the first may be there.
    pub(crate) fn repeatable(&self) -> bool {
        !matches!(self, Self::Branch { .. })
    }

    pub(crate) fn fine_if_gone(&self) -> bool {
        match self {
            Self::BlockedBy { on, .. }
            | Self::Blocking { on, .. }
            | Self::Related { on, .. }
            | Self::Duplicate { on, .. }
            | Self::Pull { on, .. } => !on,
            Self::Branch { .. } => false,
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
