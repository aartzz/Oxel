//! Answers to the app's GraphQL queries.

use serde::{Deserialize, Serialize};

use crate::models::null_default;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Nodes<T> {
    #[serde(deserialize_with = "null_default", bound(deserialize = "T: Deserialize<'de>"))]
    pub nodes: Vec<Option<T>>,
}

impl<T> Nodes<T> {
    /// GitHub answers null for what the user may not see.
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.nodes.iter().flatten()
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct PullExtraAnswer {
    pub repository: Option<PullExtraRepo>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PullExtraRepo {
    /// `READ`, `TRIAGE`, `WRITE`, `MAINTAIN` or `ADMIN`.
    pub viewer_permission: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub merge_commit_allowed: bool,
    #[serde(deserialize_with = "null_default")]
    pub squash_merge_allowed: bool,
    #[serde(deserialize_with = "null_default")]
    pub rebase_merge_allowed: bool,
    #[serde(deserialize_with = "null_default")]
    pub auto_merge_allowed: bool,
    /// `MERGE`, `SQUASH` or `REBASE`.
    pub viewer_default_merge_method: Option<String>,
    pub pull_request: Option<PullExtra>,
}

impl PullExtraRepo {
    pub fn can_write(&self) -> bool {
        matches!(self.viewer_permission.as_deref(), Some("WRITE" | "MAINTAIN" | "ADMIN"))
    }

    pub fn can_triage(&self) -> bool {
        matches!(self.viewer_permission.as_deref(), Some("TRIAGE" | "WRITE" | "MAINTAIN" | "ADMIN"))
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PullExtra {
    pub merge_title: Option<String>,
    pub merge_body: Option<String>,
    pub squash_title: Option<String>,
    pub squash_body: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(deserialize_with = "null_default")]
    pub head_ref_oid: String,
    /// `MERGEABLE`, `CONFLICTING` or `UNKNOWN` while GitHub works it out.
    #[serde(deserialize_with = "null_default")]
    pub mergeable: String,
    /// `BEHIND`, `BLOCKED`, `CLEAN`, `DIRTY`, `DRAFT`, `HAS_HOOKS`, `UNKNOWN` or `UNSTABLE`.
    #[serde(deserialize_with = "null_default")]
    pub merge_state_status: String,
    /// `APPROVED`, `CHANGES_REQUESTED` or `REVIEW_REQUIRED`. `None` if no review is required.
    pub review_decision: Option<String>,
    /// The base branch only takes changes through a merge queue.
    #[serde(deserialize_with = "null_default")]
    pub is_merge_queue_enabled: bool,
    #[serde(deserialize_with = "null_default")]
    pub is_in_merge_queue: bool,
    #[serde(deserialize_with = "null_default")]
    pub is_archived: bool,
    pub merge_queue_entry: Option<MergeQueueEntry>,
    #[serde(deserialize_with = "null_default")]
    pub viewer_can_update: bool,
    #[serde(deserialize_with = "null_default")]
    pub viewer_can_apply_suggestion: bool,
    /// Without waiting for reviews and checks.
    #[serde(deserialize_with = "null_default")]
    pub viewer_can_merge_as_admin: bool,
    #[serde(deserialize_with = "null_default")]
    pub viewer_did_author: bool,
    #[serde(deserialize_with = "null_default")]
    pub viewer_can_enable_auto_merge: bool,
    #[serde(deserialize_with = "null_default")]
    pub viewer_can_disable_auto_merge: bool,
    pub viewer_subscription: Option<String>,
    pub auto_merge_request: Option<AutoMergeRequest>,
    #[serde(deserialize_with = "null_default")]
    pub latest_reviews: Nodes<LatestReview>,
    #[serde(deserialize_with = "null_default")]
    pub latest_opinionated_reviews: Nodes<LatestReview>,
    #[serde(deserialize_with = "null_default")]
    pub review_requests: Nodes<ReviewRequest>,
    /// Plain list rather than a connection; GitHub may include null entries.
    #[serde(deserialize_with = "null_default")]
    pub suggested_reviewers: Vec<Option<SuggestedReviewer>>,
    #[serde(deserialize_with = "null_default")]
    pub review_threads: Nodes<ReviewThread>,
    /// The user's own review that isn't submitted yet.
    #[serde(deserialize_with = "null_default")]
    pub pending: Nodes<PendingReview>,
    #[serde(deserialize_with = "null_default")]
    pub files: Nodes<ViewedFile>,
    #[serde(deserialize_with = "null_default")]
    pub closing_issues_references: Nodes<ClosingIssue>,
    #[serde(deserialize_with = "null_default")]
    pub commits: Nodes<PullCommit>,
    pub stack: Option<PullStack>,
}

/// The stack a pull request belongs to, from GraphQL `pullRequest.stack`.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PullStack {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(deserialize_with = "null_default")]
    pub number: u64,
    #[serde(deserialize_with = "null_default")]
    pub size: u64,
    #[serde(deserialize_with = "null_default")]
    pub base_ref_name: String,
    #[serde(deserialize_with = "null_default")]
    pub entries: Nodes<PullStackEntry>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PullStackEntry {
    /// 1-based position from the bottom (merged first) upward.
    #[serde(deserialize_with = "null_default")]
    pub position: u64,
    pub pull_request: Option<StackPull>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StackPull {
    #[serde(deserialize_with = "null_default")]
    pub number: u64,
    #[serde(deserialize_with = "null_default")]
    pub title: String,
    /// `OPEN`, `CLOSED`, `MERGED`.
    #[serde(deserialize_with = "null_default")]
    pub state: String,
    #[serde(deserialize_with = "null_default")]
    pub is_draft: bool,
    /// `MERGEABLE`, `CONFLICTING`, `UNKNOWN`.
    #[serde(deserialize_with = "null_default")]
    pub mergeable: String,
    #[serde(deserialize_with = "null_default")]
    pub head_ref_name: String,
    #[serde(deserialize_with = "null_default")]
    pub base_ref_name: String,
}

/// A commit of a pull request: what REST's timeline leaves out about it.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct PullCommit {
    #[serde(deserialize_with = "null_default")]
    pub commit: CommitExtra,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CommitExtra {
    #[serde(deserialize_with = "null_default")]
    pub oid: String,
    pub status_check_rollup: Option<Rollup>,
    pub author: Option<CommitAuthor>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Rollup {
    /// `SUCCESS`, `FAILURE`, `ERROR`, `PENDING` or `EXPECTED`.
    #[serde(deserialize_with = "null_default")]
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct CommitAuthor {
    /// `None` if GitHub doesn't know the address in the commit.
    pub user: Option<CommitUser>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CommitUser {
    #[serde(deserialize_with = "null_default")]
    pub login: String,
    #[serde(deserialize_with = "null_default")]
    pub avatar_url: String,
    pub database_id: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AutoMergeRequest {
    #[serde(deserialize_with = "null_default")]
    pub merge_method: String,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MergeQueueEntry {
    /// From 1.
    pub position: Option<u64>,
    /// In seconds.
    pub estimated_time_to_merge: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Actor {
    #[serde(deserialize_with = "null_default")]
    pub login: String,
    #[serde(deserialize_with = "null_default")]
    pub avatar_url: String,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LatestReview {
    pub database_id: Option<u64>,
    #[serde(deserialize_with = "null_default")]
    pub state: String,
    pub author: Option<Actor>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ReviewRequest {
    #[serde(deserialize_with = "null_default")]
    pub as_code_owner: bool,
    pub requested_reviewer: Option<RequestedReviewer>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct RequestedReviewer {
    pub login: Option<String>,
    pub slug: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SuggestedReviewer {
    #[serde(deserialize_with = "null_default")]
    pub is_author: bool,
    #[serde(deserialize_with = "null_default")]
    pub is_commenter: bool,
    #[serde(deserialize_with = "null_default")]
    pub reviewer: Actor,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ReviewThread {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(deserialize_with = "null_default")]
    pub is_resolved: bool,
    #[serde(deserialize_with = "null_default")]
    pub is_outdated: bool,
    /// `LEFT` or `RIGHT`.
    pub diff_side: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub viewer_can_resolve: bool,
    #[serde(deserialize_with = "null_default")]
    pub viewer_can_unresolve: bool,
    #[serde(deserialize_with = "null_default")]
    pub viewer_can_reply: bool,
    /// Only the first, to match the thread with REST's comments.
    #[serde(deserialize_with = "null_default")]
    pub comments: Nodes<CommentId>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CommentId {
    #[serde(deserialize_with = "null_default")]
    pub database_id: u64,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct PendingReview {
    /// Empty until GitHub has it.
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(deserialize_with = "null_default")]
    pub comments: PendingComments,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PendingComments {
    #[serde(deserialize_with = "null_default")]
    pub total_count: u64,
    #[serde(deserialize_with = "null_default")]
    pub nodes: Vec<PendingComment>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PendingComment {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    pub database_id: Option<u64>,
    #[serde(deserialize_with = "null_default")]
    pub body: String,
    #[serde(rename = "bodyHTML")]
    pub body_html: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub path: String,
    /// `None` once the line is gone.
    pub line: Option<u32>,
    pub original_line: Option<u32>,
    pub start_line: Option<u32>,
    /// `LINE` or `FILE`.
    pub subject_type: Option<String>,
    pub original_commit: Option<Oid>,
    pub reply_to: Option<CommentId>,
    /// Only for comments that GitHub doesn't have yet. For others the thread says it.
    pub side: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Oid {
    #[serde(deserialize_with = "null_default")]
    pub oid: String,
}

/// Something with reactions, and which of them are the viewer's own.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Reacted {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(deserialize_with = "null_default")]
    pub reaction_groups: Vec<ReactionGroup>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ReactionGroup {
    /// Such as `THUMBS_UP`.
    #[serde(deserialize_with = "null_default")]
    pub content: String,
    #[serde(deserialize_with = "null_default")]
    pub viewer_has_reacted: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ViewedFile {
    #[serde(deserialize_with = "null_default")]
    pub path: String,
    /// `VIEWED`, `UNVIEWED`, or `DISMISSED` if it changed since.
    #[serde(deserialize_with = "null_default")]
    pub viewer_viewed_state: String,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ClosingIssue {
    #[serde(deserialize_with = "null_default")]
    pub number: u64,
    #[serde(deserialize_with = "null_default")]
    pub title: String,
    #[serde(deserialize_with = "null_default")]
    pub state: String,
    #[serde(deserialize_with = "null_default")]
    pub repository: RepoName,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RepoName {
    #[serde(deserialize_with = "null_default")]
    pub name_with_owner: String,
    /// Only where the query asks for it.
    #[serde(deserialize_with = "null_default")]
    pub is_private: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct IssueExtraAnswer {
    pub repository: Option<IssueExtraRepo>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct IssueExtraRepo {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    /// `READ`, `TRIAGE`, `WRITE`, `MAINTAIN` or `ADMIN`.
    pub viewer_permission: Option<String>,
    pub default_branch_ref: Option<DefaultBranch>,
    pub issue: Option<IssueExtra>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DefaultBranch {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    pub target: Option<Oid>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct IssueExtra {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    /// `SUBSCRIBED`, `UNSUBSCRIBED` or `IGNORED`.
    pub viewer_subscription: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub viewer_can_delete: bool,
    #[serde(deserialize_with = "null_default")]
    pub viewer_can_update: bool,
    #[serde(deserialize_with = "null_default")]
    pub viewer_can_close: bool,
    /// `COMPLETED`, `NOT_PLANNED`, `REOPENED` or `DUPLICATE`.
    pub state_reason: Option<String>,
    pub parent: Option<LinkedIssue>,
    pub duplicate_of: Option<LinkedIssue>,
    #[serde(deserialize_with = "null_default")]
    pub blocked_by: LinkedIssues,
    #[serde(deserialize_with = "null_default")]
    pub blocking: LinkedIssues,
    #[serde(deserialize_with = "null_default")]
    pub relates_to: LinkedIssues,
    #[serde(deserialize_with = "null_default")]
    pub linked_branches: Nodes<LinkedBranch>,
    pub closed_by_pull_requests_references: Option<Nodes<LinkedPull>>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LinkedIssues {
    #[serde(deserialize_with = "null_default")]
    pub total_count: u64,
    #[serde(deserialize_with = "null_default")]
    pub nodes: Vec<Option<LinkedIssue>>,
}

impl LinkedIssues {
    /// GitHub answers null for issues the user may not see.
    pub fn iter(&self) -> impl Iterator<Item = &LinkedIssue> {
        self.nodes.iter().flatten()
    }

    /// Issues counted in `total_count` that the user cannot see.
    pub fn hidden(&self) -> u64 {
        if self.nodes.len() >= 50 {
            return 0;
        }
        self.total_count.saturating_sub(self.iter().count() as u64)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LinkedIssue {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(deserialize_with = "null_default")]
    pub number: u64,
    #[serde(deserialize_with = "null_default")]
    pub title: String,
    /// `OPEN` or `CLOSED`.
    #[serde(deserialize_with = "null_default")]
    pub state: String,
    /// `COMPLETED`, `NOT_PLANNED`, `REOPENED` or `DUPLICATE`.
    pub state_reason: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub repository: RepoName,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LinkedBranch {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    pub r#ref: Option<BranchRef>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BranchRef {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub repository: RepoName,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LinkedPull {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(deserialize_with = "null_default")]
    pub number: u64,
    #[serde(deserialize_with = "null_default")]
    pub title: String,
    /// `OPEN`, `CLOSED` or `MERGED`.
    #[serde(deserialize_with = "null_default")]
    pub state: String,
    #[serde(deserialize_with = "null_default")]
    pub is_draft: bool,
    #[serde(deserialize_with = "null_default")]
    pub repository: RepoName,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pull_extra_reads_reviews_requests_and_suggestions() {
        let json = r#"{
            "repository": {
                "pullRequest": {
                    "latestReviews": { "nodes": [
                        { "databaseId": 900, "state": "CHANGES_REQUESTED", "author": { "login": "mona-dev", "avatarUrl": "" } }
                    ] },
                    "latestOpinionatedReviews": { "nodes": [
                        { "databaseId": 901, "state": "APPROVED", "author": { "login": "linus-k", "avatarUrl": "" } }
                    ] },
                    "reviewRequests": { "nodes": [
                        { "asCodeOwner": true, "requestedReviewer": { "__typename": "User", "login": "mona-dev" } },
                        { "asCodeOwner": false, "requestedReviewer": { "__typename": "Team", "slug": "propulsion" } }
                    ] },
                    "suggestedReviewers": [
                        null,
                        { "isAuthor": false, "isCommenter": true, "reviewer": { "login": "priya-ops", "avatarUrl": "https://example.invalid/p.png" } }
                    ]
                }
            }
        }"#;
        let ans: PullExtraAnswer = serde_json::from_str(json).unwrap();
        let pr = ans.repository.unwrap().pull_request.unwrap();

        let latest: Vec<_> = pr.latest_reviews.iter().collect();
        assert_eq!(latest.len(), 1);
        assert_eq!(latest[0].database_id, Some(900));
        assert_eq!(latest[0].state, "CHANGES_REQUESTED");

        let opinionated: Vec<_> = pr.latest_opinionated_reviews.iter().collect();
        assert_eq!(opinionated.len(), 1);
        assert_eq!(opinionated[0].database_id, Some(901));
        assert_eq!(opinionated[0].state, "APPROVED");

        let reqs: Vec<_> = pr.review_requests.iter().collect();
        assert_eq!(reqs.len(), 2);
        assert!(reqs[0].as_code_owner);
        assert_eq!(reqs[0].requested_reviewer.as_ref().unwrap().login.as_deref(), Some("mona-dev"));
        assert!(!reqs[1].as_code_owner);
        assert_eq!(reqs[1].requested_reviewer.as_ref().unwrap().slug.as_deref(), Some("propulsion"));

        assert_eq!(pr.suggested_reviewers.len(), 2);
        assert!(pr.suggested_reviewers[0].is_none());
        let s = pr.suggested_reviewers[1].as_ref().unwrap();
        assert!(!s.is_author);
        assert!(s.is_commenter);
        assert_eq!(s.reviewer.login, "priya-ops");
    }

    #[test]
    fn issue_extra_reads_links_nulls_and_hidden() {
        let json = r#"{
            "repository": {
                "id": "R_101",
                "viewerPermission": "MAINTAIN",
                "defaultBranchRef": { "name": "main", "target": { "oid": "deadbeef" } },
                "issue": {
                    "id": "I_38",
                    "viewerSubscription": "SUBSCRIBED",
                    "viewerCanDelete": false,
                    "viewerCanUpdate": true,
                    "viewerCanClose": true,
                    "stateReason": "DUPLICATE",
                    "parent": {
                        "id": "I_10", "number": 10, "title": "Parent", "state": "OPEN",
                        "stateReason": null, "repository": { "nameWithOwner": "acme/rocket" }
                    },
                    "duplicateOf": {
                        "id": "I_11", "number": 11, "title": "Canonical", "state": "OPEN",
                        "stateReason": null, "repository": { "nameWithOwner": "acme/rocket" }
                    },
                    "blockedBy": {
                        "totalCount": 3,
                        "nodes": [
                            {
                                "id": "I_39", "number": 39, "title": "Blocker", "state": "OPEN",
                                "stateReason": null, "repository": { "nameWithOwner": "acme/rocket" }
                            },
                            null
                        ]
                    },
                    "blocking": { "totalCount": 0, "nodes": [] },
                    "relatesTo": { "totalCount": 0, "nodes": [] },
                    "linkedBranches": {
                        "nodes": [
                            { "id": "LB_1", "ref": { "name": "38-fix", "repository": { "nameWithOwner": "acme/rocket" } } }
                        ]
                    },
                    "closedByPullRequestsReferences": {
                        "nodes": [
                            {
                                "id": "PR_42", "number": 42, "title": "Fix", "state": "OPEN",
                                "isDraft": false, "repository": { "nameWithOwner": "acme/rocket" }
                            }
                        ]
                    }
                }
            }
        }"#;
        let ans: IssueExtraAnswer = serde_json::from_str(json).unwrap();
        let repo = ans.repository.as_ref().unwrap();
        assert_eq!(repo.id, "R_101");
        assert_eq!(repo.viewer_permission.as_deref(), Some("MAINTAIN"));
        assert_eq!(repo.default_branch_ref.as_ref().unwrap().name, "main");
        assert_eq!(repo.default_branch_ref.as_ref().unwrap().target.as_ref().unwrap().oid, "deadbeef");

        let issue = repo.issue.as_ref().unwrap();
        assert_eq!(issue.id, "I_38");
        assert_eq!(issue.viewer_subscription.as_deref(), Some("SUBSCRIBED"));
        assert!(!issue.viewer_can_delete);
        assert!(issue.viewer_can_update);
        assert!(issue.viewer_can_close);
        assert_eq!(issue.state_reason.as_deref(), Some("DUPLICATE"));
        assert_eq!(issue.parent.as_ref().unwrap().number, 10);
        assert_eq!(issue.duplicate_of.as_ref().unwrap().number, 11);

        let blockers: Vec<_> = issue.blocked_by.iter().collect();
        assert_eq!(blockers.len(), 1);
        assert_eq!(blockers[0].number, 39);
        assert_eq!(issue.blocked_by.hidden(), 2);

        let full_page = LinkedIssues { total_count: 60, nodes: vec![None; 50] };
        assert_eq!(full_page.hidden(), 0);

        let branches: Vec<_> = issue.linked_branches.iter().collect();
        assert_eq!(branches.len(), 1);
        assert_eq!(branches[0].r#ref.as_ref().unwrap().name, "38-fix");

        let pulls: Vec<_> = issue.closed_by_pull_requests_references.as_ref().unwrap().iter().collect();
        assert_eq!(pulls.len(), 1);
        assert_eq!(pulls[0].number, 42);
    }

    #[test]
    fn nulls_default_in_graph_answers() {
        let pr: PullExtraAnswer = serde_json::from_str(
            r#"{"repository":{"mergeCommitAllowed":null,"pullRequest":{"id":null,"mergeable":null,"latestReviews":{"nodes":null},"suggestedReviewers":null}}}"#,
        )
        .unwrap();
        let pr = pr.repository.unwrap().pull_request.unwrap();
        assert!(pr.id.is_empty() && pr.latest_reviews.nodes.is_empty() && pr.suggested_reviewers.is_empty());

        let issue: IssueExtraAnswer = serde_json::from_str(
            r#"{"repository":{"id":null,"issue":{"id":null,"viewerCanClose":null,"blockedBy":null}}}"#,
        )
        .unwrap();
        let issue = issue.repository.unwrap().issue.unwrap();
        assert!(issue.id.is_empty() && !issue.viewer_can_close && issue.blocked_by.nodes.is_empty());
    }
}
