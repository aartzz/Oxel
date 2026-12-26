//! Serde models for GitHub REST API (version `2022-11-28`) responses.

use serde::{Deserialize, Deserializer, Serialize};

/// Deserializes `null` as `T::default()` so nullable or unexpected `null` values never fail a page.
pub(crate) fn null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct User {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_default")]
    pub login: String,
    pub name: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub avatar_url: String,
    #[serde(deserialize_with = "null_default")]
    pub html_url: String,
    /// Account type, e.g. `"User"`, `"Bot"`, or `"Organization"`.
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Label {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    /// Six-character hex color without a leading `#`.
    #[serde(deserialize_with = "null_default")]
    pub color: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Milestone {
    #[serde(deserialize_with = "null_default")]
    pub number: u64,
    #[serde(deserialize_with = "null_default")]
    pub title: String,
    #[serde(deserialize_with = "null_default")]
    pub state: String,
    pub description: Option<String>,
    pub due_on: Option<String>,
    pub updated_at: Option<String>,
    pub closed_at: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub open_issues: u64,
    #[serde(deserialize_with = "null_default")]
    pub closed_issues: u64,
}

impl Milestone {
    pub fn is_open(&self) -> bool {
        self.state == "open"
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Permissions {
    #[serde(deserialize_with = "null_default")]
    pub admin: bool,
    #[serde(deserialize_with = "null_default")]
    pub maintain: bool,
    #[serde(deserialize_with = "null_default")]
    pub push: bool,
    #[serde(deserialize_with = "null_default")]
    pub triage: bool,
    #[serde(deserialize_with = "null_default")]
    pub pull: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct License {
    #[serde(deserialize_with = "null_default")]
    pub key: String,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    pub spdx_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Repository {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_default")]
    pub node_id: String,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub full_name: String,
    #[serde(deserialize_with = "null_default")]
    pub owner: User,
    #[serde(deserialize_with = "null_default")]
    pub private: bool,
    #[serde(deserialize_with = "null_default")]
    pub fork: bool,
    #[serde(deserialize_with = "null_default")]
    pub archived: bool,
    #[serde(deserialize_with = "null_default")]
    pub html_url: String,
    pub description: Option<String>,
    pub homepage: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub default_branch: String,
    pub language: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub stargazers_count: u64,
    #[serde(deserialize_with = "null_default")]
    pub forks_count: u64,
    #[serde(deserialize_with = "null_default")]
    pub subscribers_count: u64,
    #[serde(deserialize_with = "null_default")]
    pub open_issues_count: u64,
    #[serde(deserialize_with = "null_default")]
    pub topics: Vec<String>,
    pub license: Option<License>,
    pub pushed_at: Option<String>,
    pub updated_at: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub visibility: String,
    #[serde(deserialize_with = "null_default")]
    pub permissions: Permissions,
    pub allow_merge_commit: Option<bool>,
    pub allow_squash_merge: Option<bool>,
    pub allow_rebase_merge: Option<bool>,
    pub allow_auto_merge: Option<bool>,
    pub delete_branch_on_merge: Option<bool>,
    pub allow_update_branch: Option<bool>,
    pub allow_forking: Option<bool>,
    pub is_template: Option<bool>,
    pub has_issues: Option<bool>,
    pub has_projects: Option<bool>,
    pub has_wiki: Option<bool>,
    pub has_discussions: Option<bool>,
    pub has_pull_requests: Option<bool>,
    pub web_commit_signoff_required: Option<bool>,
    pub pull_request_creation_policy: Option<String>,
    pub squash_merge_commit_title: Option<String>,
    pub squash_merge_commit_message: Option<String>,
    pub merge_commit_title: Option<String>,
    pub merge_commit_message: Option<String>,
    /// Only for people who may change them.
    pub security_and_analysis: Option<crate::security::SecuritySwitches>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Subject {
    #[serde(deserialize_with = "null_default")]
    pub title: String,
    pub url: Option<String>,
    pub latest_comment_url: Option<String>,
    /// Subject type, e.g. `"Issue"`, `"PullRequest"`, `"CheckSuite"`, or `"Release"`.
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Notification {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(deserialize_with = "null_default")]
    pub unread: bool,
    #[serde(deserialize_with = "null_default")]
    pub reason: String,
    #[serde(deserialize_with = "null_default")]
    pub updated_at: String,
    pub last_read_at: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub subject: Subject,
    #[serde(deserialize_with = "null_default")]
    pub repository: Repository,
}

impl Notification {
    /// Trailing issue or pull request number from `subject.url`, or `None` for other subjects.
    pub fn number(&self) -> Option<u64> {
        if !matches!(self.subject.kind.as_str(), "Issue" | "PullRequest") {
            return None;
        }
        let url = self.subject.url.as_deref()?;
        url.trim_end_matches('/').rsplit('/').next()?.parse().ok()
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Reactions {
    #[serde(deserialize_with = "null_default")]
    pub total_count: u64,
    #[serde(rename = "+1", deserialize_with = "null_default")]
    pub plus_one: u64,
    #[serde(rename = "-1", deserialize_with = "null_default")]
    pub minus_one: u64,
    #[serde(deserialize_with = "null_default")]
    pub laugh: u64,
    #[serde(deserialize_with = "null_default")]
    pub hooray: u64,
    #[serde(deserialize_with = "null_default")]
    pub confused: u64,
    #[serde(deserialize_with = "null_default")]
    pub heart: u64,
    #[serde(deserialize_with = "null_default")]
    pub rocket: u64,
    #[serde(deserialize_with = "null_default")]
    pub eyes: u64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PullRequestLink {
    pub html_url: Option<String>,
    pub merged_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct IssueType {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    pub color: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SubIssuesSummary {
    #[serde(deserialize_with = "null_default")]
    pub total: u64,
    #[serde(deserialize_with = "null_default")]
    pub completed: u64,
    #[serde(deserialize_with = "null_default")]
    pub percent_completed: u64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Issue {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_default")]
    pub node_id: String,
    #[serde(deserialize_with = "null_default")]
    pub number: u64,
    #[serde(deserialize_with = "null_default")]
    pub title: String,
    #[serde(deserialize_with = "null_default")]
    pub state: String,
    pub state_reason: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub html_url: String,
    pub user: Option<User>,
    #[serde(deserialize_with = "null_default")]
    pub labels: Vec<Label>,
    #[serde(deserialize_with = "null_default")]
    pub assignees: Vec<User>,
    pub milestone: Option<Milestone>,
    #[serde(deserialize_with = "null_default")]
    pub comments: u64,
    #[serde(deserialize_with = "null_default")]
    pub created_at: String,
    #[serde(deserialize_with = "null_default")]
    pub updated_at: String,
    pub closed_at: Option<String>,
    pub body: Option<String>,
    pub body_html: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub author_association: String,
    #[serde(deserialize_with = "null_default")]
    pub draft: bool,
    #[serde(deserialize_with = "null_default")]
    pub locked: bool,
    #[serde(deserialize_with = "null_default")]
    pub pinned: bool,
    pub pull_request: Option<PullRequestLink>,
    #[serde(deserialize_with = "null_default")]
    pub repository_url: String,
    #[serde(deserialize_with = "null_default")]
    pub reactions: Reactions,
    pub closed_by: Option<User>,
    /// Nested GitHub issue type object (`"type": {"name": ..., "color": ...}`).
    #[serde(rename = "type")]
    pub kind: Option<IssueType>,
    pub sub_issues_summary: Option<SubIssuesSummary>,
}

impl Issue {
    pub fn is_open(&self) -> bool {
        self.state == "open"
    }

    pub fn is_pull_request(&self) -> bool {
        self.pull_request.is_some()
    }

    /// Repository `"owner/name"` extracted from `repository_url`.
    pub fn repo_full_name(&self) -> Option<&str> {
        let rest = self.repository_url.split("/repos/").nth(1)?;
        let trimmed = rest.trim_end_matches('/');
        let mut parts = trimmed.split('/');
        let owner = parts.next()?;
        let name = parts.next()?;
        if owner.is_empty() || name.is_empty() || parts.next().is_some() {
            return None;
        }
        Some(trimmed)
    }

    /// Name of the issue type, if set.
    pub fn kind_name(&self) -> Option<&str> {
        self.kind.as_ref().map(|t| t.name.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Team {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub slug: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BranchRef {
    pub label: Option<String>,
    /// Branch name (JSON `"ref"`).
    #[serde(rename = "ref", deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub sha: String,
    pub user: Option<User>,
    pub repo: Option<Repository>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoMerge {
    #[serde(deserialize_with = "null_default")]
    pub merge_method: String,
    pub enabled_by: Option<User>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PullRequest {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_default")]
    pub node_id: String,
    #[serde(deserialize_with = "null_default")]
    pub number: u64,
    #[serde(deserialize_with = "null_default")]
    pub title: String,
    #[serde(deserialize_with = "null_default")]
    pub state: String,
    #[serde(deserialize_with = "null_default")]
    pub draft: bool,
    #[serde(deserialize_with = "null_default")]
    pub merged: bool,
    pub merged_at: Option<String>,
    pub merged_by: Option<User>,
    pub merge_commit_sha: Option<String>,
    /// `None` while GitHub is still computing mergeability.
    pub mergeable: Option<bool>,
    #[serde(deserialize_with = "null_default")]
    pub mergeable_state: String,
    pub rebaseable: Option<bool>,
    #[serde(deserialize_with = "null_default")]
    pub html_url: String,
    pub user: Option<User>,
    pub body: Option<String>,
    pub body_html: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub author_association: String,
    #[serde(deserialize_with = "null_default")]
    pub labels: Vec<Label>,
    #[serde(deserialize_with = "null_default")]
    pub assignees: Vec<User>,
    #[serde(deserialize_with = "null_default")]
    pub requested_reviewers: Vec<User>,
    #[serde(deserialize_with = "null_default")]
    pub requested_teams: Vec<Team>,
    pub milestone: Option<Milestone>,
    #[serde(deserialize_with = "null_default")]
    pub created_at: String,
    #[serde(deserialize_with = "null_default")]
    pub updated_at: String,
    pub closed_at: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub comments: u64,
    #[serde(deserialize_with = "null_default")]
    pub review_comments: u64,
    #[serde(deserialize_with = "null_default")]
    pub commits: u64,
    #[serde(deserialize_with = "null_default")]
    pub additions: u64,
    #[serde(deserialize_with = "null_default")]
    pub deletions: u64,
    #[serde(deserialize_with = "null_default")]
    pub changed_files: u64,
    #[serde(deserialize_with = "null_default")]
    pub head: BranchRef,
    #[serde(deserialize_with = "null_default")]
    pub base: BranchRef,
    pub auto_merge: Option<AutoMerge>,
    #[serde(deserialize_with = "null_default")]
    pub locked: bool,
    #[serde(deserialize_with = "null_default")]
    pub maintainer_can_modify: bool,
}

impl PullRequest {
    pub fn is_open(&self) -> bool {
        self.state == "open"
    }

    pub fn is_merged(&self) -> bool {
        self.merged || self.merged_at.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Comment {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_default")]
    pub node_id: String,
    pub user: Option<User>,
    pub body: Option<String>,
    pub body_html: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub created_at: String,
    #[serde(deserialize_with = "null_default")]
    pub updated_at: String,
    #[serde(deserialize_with = "null_default")]
    pub html_url: String,
    #[serde(deserialize_with = "null_default")]
    pub author_association: String,
    #[serde(deserialize_with = "null_default")]
    pub reactions: Reactions,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Review {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_default")]
    pub node_id: String,
    pub user: Option<User>,
    pub body: Option<String>,
    pub body_html: Option<String>,
    /// Review state, e.g. `"APPROVED"`, `"CHANGES_REQUESTED"`, `"COMMENTED"`, `"DISMISSED"`.
    #[serde(deserialize_with = "null_default")]
    pub state: String,
    pub submitted_at: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub html_url: String,
    pub commit_id: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub author_association: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ReviewComment {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_default")]
    pub node_id: String,
    pub pull_request_review_id: Option<u64>,
    pub in_reply_to_id: Option<u64>,
    pub user: Option<User>,
    #[serde(deserialize_with = "null_default")]
    pub body: String,
    pub body_html: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub path: String,
    pub line: Option<u64>,
    pub original_line: Option<u64>,
    pub start_line: Option<u64>,
    pub original_start_line: Option<u64>,
    pub side: Option<String>,
    pub start_side: Option<String>,
    pub position: Option<u64>,
    pub original_position: Option<u64>,
    #[serde(deserialize_with = "null_default")]
    pub diff_hunk: String,
    #[serde(deserialize_with = "null_default")]
    pub commit_id: String,
    #[serde(deserialize_with = "null_default")]
    pub original_commit_id: String,
    #[serde(deserialize_with = "null_default")]
    pub created_at: String,
    #[serde(deserialize_with = "null_default")]
    pub updated_at: String,
    #[serde(deserialize_with = "null_default")]
    pub html_url: String,
    #[serde(deserialize_with = "null_default")]
    pub author_association: String,
    #[serde(deserialize_with = "null_default")]
    pub reactions: Reactions,
    /// `"line"` or `"file"`.
    pub subject_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GitActor {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub email: String,
    #[serde(deserialize_with = "null_default")]
    pub date: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Rename {
    #[serde(deserialize_with = "null_default")]
    pub from: String,
    #[serde(deserialize_with = "null_default")]
    pub to: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CrossReference {
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: String,
    pub issue: Option<Issue>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DismissedReview {
    #[serde(deserialize_with = "null_default")]
    pub state: String,
    #[serde(deserialize_with = "null_default")]
    pub review_id: u64,
    pub dismissal_message: Option<String>,
    pub dismissal_commit_id: Option<String>,
}

/// Flat union covering every event variant returned by `/issues/{n}/timeline`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TimelineEvent {
    #[serde(deserialize_with = "null_default")]
    pub event: String,
    pub id: Option<u64>,
    pub node_id: Option<String>,
    pub actor: Option<User>,
    pub user: Option<User>,
    pub author_association: Option<String>,
    pub created_at: Option<String>,
    pub submitted_at: Option<String>,
    pub updated_at: Option<String>,
    pub body: Option<String>,
    pub body_html: Option<String>,
    pub state: Option<String>,
    pub html_url: Option<String>,
    pub commit_id: Option<String>,
    pub sha: Option<String>,
    pub message: Option<String>,
    pub author: Option<GitActor>,
    pub committer: Option<GitActor>,
    pub label: Option<Label>,
    pub assignee: Option<User>,
    pub assigner: Option<User>,
    pub milestone: Option<Milestone>,
    pub rename: Option<Rename>,
    pub requested_reviewer: Option<User>,
    pub requested_team: Option<Team>,
    pub review_requester: Option<User>,
    pub source: Option<CrossReference>,
    pub state_reason: Option<String>,
    pub lock_reason: Option<String>,
    pub reactions: Option<Reactions>,
    pub comments: Option<Vec<ReviewComment>>,
    pub dismissed_review: Option<DismissedReview>,
    /// Set on a hidden comment.
    pub minimized: Option<MinimizedFor>,
    /// Set on the comment that is pinned to its issue.
    pub pin: Option<PinnedBy>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MinimizedFor {
    /// Such as `off-topic`.
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PinnedBy {
    pub pinned_at: Option<String>,
    pub pinned_by: Option<User>,
}

impl TimelineEvent {
    /// Best available ISO 8601 timestamp: `created_at`, `submitted_at`, `committer.date`, or `""`.
    pub fn when(&self) -> &str {
        self.created_at
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| self.submitted_at.as_deref().filter(|s| !s.is_empty()))
            .or_else(|| self.committer.as_ref().map(|c| c.date.as_str()).filter(|s| !s.is_empty()))
            .unwrap_or("")
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PullFile {
    #[serde(deserialize_with = "null_default")]
    pub sha: String,
    #[serde(deserialize_with = "null_default")]
    pub filename: String,
    pub previous_filename: Option<String>,
    /// File change status, e.g. `"added"`, `"modified"`, `"removed"`, `"renamed"`.
    #[serde(deserialize_with = "null_default")]
    pub status: String,
    #[serde(deserialize_with = "null_default")]
    pub additions: u64,
    #[serde(deserialize_with = "null_default")]
    pub deletions: u64,
    #[serde(deserialize_with = "null_default")]
    pub changes: u64,
    /// Omitted for binary or oversized diffs.
    pub patch: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub blob_url: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Verification {
    #[serde(deserialize_with = "null_default")]
    pub verified: bool,
    #[serde(deserialize_with = "null_default")]
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CommitDetail {
    #[serde(deserialize_with = "null_default")]
    pub message: String,
    pub author: Option<GitActor>,
    pub committer: Option<GitActor>,
    #[serde(deserialize_with = "null_default")]
    pub comment_count: u64,
    pub verification: Option<Verification>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Parent {
    #[serde(deserialize_with = "null_default")]
    pub sha: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CommitItem {
    #[serde(deserialize_with = "null_default")]
    pub sha: String,
    #[serde(deserialize_with = "null_default")]
    pub html_url: String,
    pub author: Option<User>,
    pub committer: Option<User>,
    #[serde(deserialize_with = "null_default")]
    pub commit: CommitDetail,
    #[serde(deserialize_with = "null_default")]
    pub parents: Vec<Parent>,
}

impl CommitItem {
    /// First line of the commit message.
    pub fn title(&self) -> &str {
        self.commit.message.lines().next().unwrap_or("").trim_end()
    }

    /// Remainder of the commit message after the first line, trimmed, if non-empty.
    pub fn description(&self) -> Option<&str> {
        let (_, rest) = self.commit.message.split_once('\n')?;
        let trimmed = rest.trim();
        if trimmed.is_empty() { None } else { Some(trimmed) }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct App {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    pub slug: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CheckOutput {
    pub title: Option<String>,
    pub summary: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub annotations_count: u64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CheckRun {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    /// Lifecycle status, e.g. `"queued"`, `"in_progress"`, or `"completed"`.
    #[serde(deserialize_with = "null_default")]
    pub status: String,
    /// Outcome once completed, e.g. `"success"`, `"failure"`, `"neutral"`, `"skipped"`.
    pub conclusion: Option<String>,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
    pub html_url: Option<String>,
    pub details_url: Option<String>,
    pub app: Option<App>,
    #[serde(deserialize_with = "null_default")]
    pub output: CheckOutput,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CheckRuns {
    #[serde(deserialize_with = "null_default")]
    pub total_count: u64,
    #[serde(deserialize_with = "null_default")]
    pub check_runs: Vec<CheckRun>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CommitStatus {
    #[serde(deserialize_with = "null_default")]
    pub context: String,
    /// `"error"`, `"failure"`, `"pending"`, or `"success"`.
    #[serde(deserialize_with = "null_default")]
    pub state: String,
    pub description: Option<String>,
    pub target_url: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CombinedStatus {
    /// Roll-up state: `"failure"`, `"pending"`, or `"success"`.
    #[serde(deserialize_with = "null_default")]
    pub state: String,
    #[serde(deserialize_with = "null_default")]
    pub total_count: u64,
    #[serde(deserialize_with = "null_default")]
    pub statuses: Vec<CommitStatus>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, bound(deserialize = "T: Default + Deserialize<'de>"))]
pub struct SearchPage<T> {
    #[serde(deserialize_with = "null_default")]
    pub total_count: u64,
    #[serde(deserialize_with = "null_default")]
    pub incomplete_results: bool,
    #[serde(deserialize_with = "null_default")]
    pub items: Vec<T>,
    #[serde(deserialize_with = "null_default")]
    pub lexical_fallback_reason: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ApiError {
    #[serde(deserialize_with = "null_default")]
    pub message: String,
    pub documentation_url: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub errors: Vec<serde_json::Value>,
}

/// The three request budgets shown in Diagnostics.
#[derive(serde::Deserialize)]
pub struct RateLimits {
    pub resources: Resources,
}

#[derive(serde::Deserialize)]
pub struct Resources {
    pub core: RateLimit,
    pub search: RateLimit,
    pub graphql: RateLimit,
}

#[derive(serde::Deserialize)]
pub struct RateLimit {
    pub remaining: u64,
    pub limit: u64,
    pub reset: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pr_notification() {
        let json = r#"{
            "id": "987654321",
            "unread": true,
            "reason": "review_requested",
            "updated_at": "2026-03-14T10:15:00Z",
            "last_read_at": null,
            "subject": {
                "title": "Add keyboard navigation",
                "url": "https://api.github.com/repos/acme/oxel/pulls/412",
                "latest_comment_url": "https://api.github.com/repos/acme/oxel/issues/comments/99",
                "type": "PullRequest"
            },
            "repository": {
                "id": 1001,
                "name": "oxel",
                "full_name": "acme/oxel",
                "private": false,
                "owner": {
                    "id": 42,
                    "login": "acme",
                    "avatar_url": "https://avatars.githubusercontent.com/u/42",
                    "html_url": "https://github.com/acme",
                    "type": "Organization"
                },
                "html_url": "https://github.com/acme/oxel",
                "description": null,
                "fork": false
            }
        }"#;

        let n: Notification = serde_json::from_str(json).unwrap();
        assert_eq!(n.id, "987654321");
        assert!(n.unread);
        assert_eq!(n.reason, "review_requested");
        assert_eq!(n.subject.kind, "PullRequest");
        assert_eq!(n.number(), Some(412));
        assert_eq!(n.repository.full_name, "acme/oxel");
        assert_eq!(n.repository.owner.kind, "Organization");
    }

    #[test]
    fn check_suite_notification_with_null_subject_url() {
        let json = r#"{
            "id": "111222333",
            "unread": false,
            "reason": "ci_activity",
            "updated_at": "2026-03-14T11:00:00Z",
            "last_read_at": "2026-03-14T11:05:00Z",
            "subject": {
                "title": "CI workflow run failed for main branch",
                "url": null,
                "latest_comment_url": null,
                "type": "CheckSuite"
            },
            "repository": {
                "id": 1001,
                "name": "oxel",
                "full_name": "acme/oxel",
                "owner": { "id": 42, "login": "acme", "type": "Organization" }
            }
        }"#;

        let n: Notification = serde_json::from_str(json).unwrap();
        assert!(!n.unread);
        assert_eq!(n.subject.kind, "CheckSuite");
        assert_eq!(n.subject.url, None);
        assert_eq!(n.number(), None);
    }

    #[test]
    fn issue_with_deleted_user() {
        let json = r#"{
            "id": 55501,
            "node_id": "I_kwDOAAA",
            "number": 88,
            "title": "Crash on empty diff",
            "state": "closed",
            "state_reason": "completed",
            "html_url": "https://github.com/acme/oxel/issues/88",
            "repository_url": "https://api.github.com/repos/acme/oxel",
            "user": null,
            "labels": [
                { "name": "bug", "color": "d73a4a", "description": "Something isn't working" }
            ],
            "assignees": [],
            "milestone": null,
            "comments": 3,
            "created_at": "2026-01-02T03:04:05Z",
            "updated_at": "2026-01-03T04:05:06Z",
            "closed_at": "2026-01-03T04:05:06Z",
            "body": null,
            "author_association": "NONE",
            "active_lock_reason": null,
            "draft": null,
            "locked": false,
            "closed_by": null,
            "type": { "name": "Bug", "color": "red" },
            "sub_issues_summary": { "total": 4, "completed": 3, "percent_completed": 75 },
            "reactions": {
                "total_count": 3,
                "+1": 2,
                "-1": 0,
                "laugh": 0,
                "hooray": 1,
                "confused": 0,
                "heart": 0,
                "rocket": 0,
                "eyes": 0
            }
        }"#;

        let issue: Issue = serde_json::from_str(json).unwrap();
        assert_eq!(issue.number, 88);
        assert_eq!(issue.user, None);
        assert_eq!(issue.body, None);
        assert!(!issue.is_open());
        assert!(!issue.is_pull_request());
        assert_eq!(issue.repo_full_name(), Some("acme/oxel"));
        assert_eq!(issue.kind_name(), Some("Bug"));
        assert_eq!(issue.reactions.plus_one, 2);
        assert_eq!(issue.reactions.hooray, 1);
        assert_eq!(issue.sub_issues_summary.as_ref().unwrap().completed, 3);
    }

    #[test]
    fn timeline_committed_event() {
        let json = r#"{
            "sha": "7638417db6d59f3c431d3e1f261cc637155684cd",
            "node_id": "C_kwDOAAA",
            "author": {
                "name": "Alice Dev",
                "email": "alice@example.com",
                "date": "2026-02-10T09:00:00Z"
            },
            "committer": {
                "name": "GitHub",
                "email": "noreply@github.com",
                "date": "2026-02-10T09:05:00Z"
            },
            "message": "Handle null user in issue parser",
            "html_url": "https://github.com/acme/oxel/commit/7638417db6d59f3c431d3e1f261cc637155684cd",
            "event": "committed"
        }"#;

        let ev: TimelineEvent = serde_json::from_str(json).unwrap();
        assert_eq!(ev.event, "committed");
        assert_eq!(ev.id, None);
        assert_eq!(ev.actor, None);
        assert_eq!(ev.sha.as_deref(), Some("7638417db6d59f3c431d3e1f261cc637155684cd"));
        assert_eq!(ev.author.as_ref().unwrap().name, "Alice Dev");
        assert_eq!(ev.when(), "2026-02-10T09:05:00Z");
    }

    #[test]
    fn timeline_cross_referenced_event() {
        let json = r#"{
            "event": "cross-referenced",
            "created_at": "2026-02-11T14:22:00Z",
            "actor": {
                "id": 7,
                "login": "octocat",
                "avatar_url": "https://avatars.githubusercontent.com/u/7",
                "html_url": "https://github.com/octocat",
                "type": "User"
            },
            "source": {
                "type": "issue",
                "issue": {
                    "id": 99001,
                    "number": 412,
                    "title": "Add keyboard navigation",
                    "state": "open",
                    "html_url": "https://github.com/acme/oxel/pull/412",
                    "repository_url": "https://api.github.com/repos/acme/oxel",
                    "pull_request": {
                        "html_url": "https://github.com/acme/oxel/pull/412",
                        "merged_at": null
                    }
                }
            }
        }"#;

        let ev: TimelineEvent = serde_json::from_str(json).unwrap();
        assert_eq!(ev.event, "cross-referenced");
        assert_eq!(ev.when(), "2026-02-11T14:22:00Z");
        let src = ev.source.as_ref().unwrap();
        assert_eq!(src.kind, "issue");
        let issue = src.issue.as_ref().unwrap();
        assert!(issue.is_pull_request());
        assert_eq!(issue.number, 412);
    }

    #[test]
    fn pull_request_with_nulls() {
        let json = r#"{
            "id": 77701,
            "node_id": "PR_kwDOAAA",
            "number": 412,
            "title": "Add keyboard navigation",
            "state": "open",
            "draft": false,
            "merged": null,
            "merged_at": null,
            "merged_by": null,
            "merge_commit_sha": null,
            "mergeable": null,
            "mergeable_state": null,
            "rebaseable": null,
            "html_url": "https://github.com/acme/oxel/pull/412",
            "user": null,
            "body": null,
            "body_html": null,
            "author_association": "CONTRIBUTOR",
            "labels": null,
            "assignees": [],
            "requested_reviewers": [],
            "requested_teams": [{ "id": 5, "name": "Core", "slug": "core" }],
            "milestone": null,
            "created_at": "2026-03-01T12:00:00Z",
            "updated_at": "2026-03-02T12:00:00Z",
            "closed_at": null,
            "comments": 2,
            "review_comments": 5,
            "commits": 3,
            "additions": 120,
            "deletions": 14,
            "changed_files": 4,
            "head": {
                "label": null,
                "ref": "feat/keys",
                "sha": "abc123",
                "user": null,
                "repo": null
            },
            "base": {
                "label": "acme:main",
                "ref": "main",
                "sha": "def456",
                "user": { "id": 42, "login": "acme", "type": "Organization" },
                "repo": {
                    "id": 1001,
                    "name": "oxel",
                    "full_name": "acme/oxel",
                    "default_branch": "main",
                    "allow_squash_merge": true
                }
            },
            "auto_merge": null,
            "locked": false,
            "maintainer_can_modify": null
        }"#;

        let pr: PullRequest = serde_json::from_str(json).unwrap();
        assert_eq!(pr.number, 412);
        assert!(pr.is_open());
        assert!(!pr.is_merged());
        assert_eq!(pr.mergeable, None);
        assert_eq!(pr.mergeable_state, "");
        assert_eq!(pr.head.name, "feat/keys");
        assert_eq!(pr.head.repo, None);
        assert_eq!(pr.base.name, "main");
        assert_eq!(pr.base.repo.as_ref().unwrap().allow_squash_merge, Some(true));
        assert_eq!(pr.requested_teams[0].slug, "core");
    }

    #[test]
    fn file_without_patch() {
        let json = r#"{
            "sha": "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391",
            "filename": "assets/icon.png",
            "previous_filename": null,
            "status": "added",
            "additions": 0,
            "deletions": 0,
            "changes": 0,
            "blob_url": "https://github.com/acme/oxel/blob/abc123/assets/icon.png"
        }"#;

        let file: PullFile = serde_json::from_str(json).unwrap();
        assert_eq!(file.filename, "assets/icon.png");
        assert_eq!(file.status, "added");
        assert_eq!(file.patch, None);
    }

    #[test]
    fn commit_title_and_description() {
        let json = r#"{
            "sha": "deadbeef",
            "html_url": "https://github.com/acme/oxel/commit/deadbeef",
            "author": null,
            "committer": null,
            "commit": {
                "message": "Fix focus ring\n\nRestores visible ring on macOS.",
                "comment_count": 0,
                "verification": { "verified": true, "reason": "valid" }
            },
            "parents": [{ "sha": "cafebabe" }]
        }"#;

        let item: CommitItem = serde_json::from_str(json).unwrap();
        assert_eq!(item.title(), "Fix focus ring");
        assert_eq!(item.description(), Some("Restores visible ring on macOS."));
        assert!(item.commit.verification.as_ref().unwrap().verified);
    }
}
