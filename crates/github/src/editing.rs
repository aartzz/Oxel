//! Models for creating and editing issues and pull requests.

use serde::{Deserialize, Deserializer, Serialize};

use crate::models::{CommitItem, PullFile};

fn null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct OrgIssueType {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    pub description: Option<String>,
    pub color: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub is_enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RepoTemplatesAnswer {
    pub repository: Option<RepoTemplates>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RepoTemplates {
    /// `READ`, `TRIAGE`, `WRITE`, `MAINTAIN` or `ADMIN`.
    pub viewer_permission: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub has_issues_enabled: bool,
    #[serde(deserialize_with = "null_default")]
    pub is_archived: bool,
    pub default_branch_ref: Option<DefaultBranchRef>,
    #[serde(deserialize_with = "null_default")]
    pub issue_templates: Vec<IssueTemplate>,
    #[serde(deserialize_with = "null_default")]
    pub pull_request_templates: Vec<PullRequestTemplate>,
}

impl RepoTemplates {
    pub fn can_push(&self) -> bool {
        matches!(self.viewer_permission.as_deref(), Some("WRITE" | "MAINTAIN" | "ADMIN"))
    }

    pub fn can_triage(&self) -> bool {
        matches!(self.viewer_permission.as_deref(), Some("TRIAGE" | "WRITE" | "MAINTAIN" | "ADMIN"))
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DefaultBranchRef {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct IssueTemplate {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    pub about: Option<String>,
    pub title: Option<String>,
    pub body: Option<String>,
    pub filename: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PullRequestTemplate {
    #[serde(deserialize_with = "null_default")]
    pub filename: String,
    pub body: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BranchComparison {
    /// `"ahead"`, `"behind"`, `"diverged"`, or `"identical"`.
    #[serde(deserialize_with = "null_default")]
    pub status: String,
    #[serde(deserialize_with = "null_default")]
    pub ahead_by: u64,
    #[serde(deserialize_with = "null_default")]
    pub behind_by: u64,
    #[serde(deserialize_with = "null_default")]
    pub total_commits: u64,
    #[serde(deserialize_with = "null_default")]
    pub commits: Vec<CommitItem>,
    #[serde(deserialize_with = "null_default")]
    pub files: Vec<PullFile>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Branch {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub commit: BranchCommit,
    #[serde(deserialize_with = "null_default")]
    pub protected: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BranchCommit {
    #[serde(deserialize_with = "null_default")]
    pub sha: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GitRef {
    #[serde(rename = "ref", deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub object: GitObject,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GitObject {
    #[serde(deserialize_with = "null_default")]
    pub sha: String,
}
