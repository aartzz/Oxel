//! What GitHub says about pushes, deployments and comments on commits.

use serde::Deserialize;

use crate::models::{Reactions, User, null_default};

/// One entry of a repository's activity: a branch that moved, came or went.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Push {
    pub id: u64,
    /// The commit before, all zeros for a new branch.
    #[serde(deserialize_with = "null_default")]
    pub before: String,
    /// The commit after, all zeros for a deleted one.
    #[serde(deserialize_with = "null_default")]
    pub after: String,
    /// `refs/heads/main`
    #[serde(rename = "ref", deserialize_with = "null_default")]
    pub place: String,
    #[serde(deserialize_with = "null_default")]
    pub timestamp: String,
    /// `push`, `force_push`, `branch_creation`, `branch_deletion`, `pr_merge` or `merge_queue_merge`.
    #[serde(deserialize_with = "null_default")]
    pub activity_type: String,
    pub actor: Option<User>,
}

impl Push {
    pub fn branch(&self) -> &str {
        self.place.strip_prefix("refs/heads/").unwrap_or(&self.place)
    }

    /// The commit that the branch no longer has, if this took one away.
    pub fn lost(&self) -> Option<&str> {
        let took = matches!(&*self.activity_type, "force_push" | "branch_deletion");
        (took && !self.before.is_empty() && !self.before.bytes().all(|b| b == b'0')).then_some(&self.before)
    }
}

/// A comment on a commit, or on a line of its diff.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct CommitComment {
    /// 0 until GitHub gives it one.
    pub id: u64,
    #[serde(deserialize_with = "null_default")]
    pub node_id: String,
    pub user: Option<User>,
    #[serde(deserialize_with = "null_default")]
    pub body: String,
    pub path: Option<String>,
    /// The place in the diff of `path`: 1 is the first line below the first `@@`.
    pub position: Option<u32>,
    pub line: Option<u32>,
    #[serde(deserialize_with = "null_default")]
    pub commit_id: String,
    #[serde(deserialize_with = "null_default")]
    pub created_at: String,
    #[serde(deserialize_with = "null_default")]
    pub html_url: String,
    #[serde(deserialize_with = "null_default")]
    pub reactions: Reactions,
}

/// The answer of `sync::activity::deployments`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct DeploymentsAnswer {
    pub repository: Option<DeploymentsOf>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DeploymentsOf {
    #[serde(deserialize_with = "null_default")]
    pub environments: Nodes<Environment>,
    #[serde(deserialize_with = "null_default")]
    pub deployments: Nodes<Deployment>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Nodes<T> {
    pub total_count: u64,
    pub page_info: PageInfo,
    pub nodes: Vec<T>,
}

impl<T> Default for Nodes<T> {
    fn default() -> Self {
        Self { total_count: 0, page_info: PageInfo::default(), nodes: vec![] }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PageInfo {
    pub has_next_page: bool,
    pub end_cursor: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Environment {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    pub latest_completed_deployment: Option<Deployment>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Deployment {
    pub database_id: Option<u64>,
    #[serde(deserialize_with = "null_default")]
    pub created_at: String,
    #[serde(deserialize_with = "null_default")]
    pub environment: String,
    /// `ACTIVE`, `INACTIVE`, `FAILURE`, `ERROR`, `PENDING`, `IN_PROGRESS`, `QUEUED`, `WAITING`, `DESTROYED`, `ABANDONED`.
    #[serde(deserialize_with = "null_default")]
    pub state: String,
    pub description: Option<String>,
    #[serde(rename = "ref")]
    pub branch: Option<RefName>,
    #[serde(deserialize_with = "null_default")]
    pub commit_oid: String,
    pub commit: Option<Headline>,
    pub creator: Option<Creator>,
    pub latest_status: Option<DeploymentStatus>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct RefName {
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Headline {
    pub message_headline: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Creator {
    pub login: String,
    pub avatar_url: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DeploymentStatus {
    #[serde(deserialize_with = "null_default")]
    pub state: String,
    /// Where it can be looked at.
    pub environment_url: Option<String>,
    /// Usually the job in Actions that did it.
    pub log_url: Option<String>,
    pub description: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub created_at: String,
}
