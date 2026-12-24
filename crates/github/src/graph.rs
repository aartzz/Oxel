//! Answers to the app's GraphQL queries.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Nodes<T> {
    #[serde(bound(deserialize = "T: Deserialize<'de>"))]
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
    pub merge_commit_allowed: bool,
    pub squash_merge_allowed: bool,
    pub rebase_merge_allowed: bool,
    pub auto_merge_allowed: bool,
    /// `MERGE`, `SQUASH` or `REBASE`.
    pub viewer_default_merge_method: Option<String>,
    pub pull_request: Option<PullExtra>,
}

impl PullExtraRepo {
    pub fn can_write(&self) -> bool {
        matches!(self.viewer_permission.as_deref(), Some("WRITE" | "MAINTAIN" | "ADMIN"))
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PullExtra {
    pub id: String,
    pub head_ref_oid: String,
    /// `MERGEABLE`, `CONFLICTING` or `UNKNOWN` while GitHub works it out.
    pub mergeable: String,
    /// `BEHIND`, `BLOCKED`, `CLEAN`, `DIRTY`, `DRAFT`, `HAS_HOOKS`, `UNKNOWN` or `UNSTABLE`.
    pub merge_state_status: String,
    /// `APPROVED`, `CHANGES_REQUESTED` or `REVIEW_REQUIRED`. `None` if no review is required.
    pub review_decision: Option<String>,
    /// The base branch only takes changes through a merge queue.
    pub is_merge_queue_enabled: bool,
    pub is_in_merge_queue: bool,
    pub merge_queue_entry: Option<MergeQueueEntry>,
    pub viewer_can_update: bool,
    pub viewer_can_apply_suggestion: bool,
    /// Without waiting for reviews and checks.
    pub viewer_can_merge_as_admin: bool,
    pub viewer_did_author: bool,
    pub viewer_can_enable_auto_merge: bool,
    pub viewer_can_disable_auto_merge: bool,
    pub viewer_subscription: Option<String>,
    pub auto_merge_request: Option<AutoMergeRequest>,
    pub latest_reviews: Nodes<LatestReview>,
    pub latest_opinionated_reviews: Nodes<LatestReview>,
    pub review_requests: Nodes<ReviewRequest>,
    /// Plain list rather than a connection; GitHub may include null entries.
    pub suggested_reviewers: Vec<Option<SuggestedReviewer>>,
    pub review_threads: Nodes<ReviewThread>,
    /// The user's own review that isn't submitted yet.
    pub pending: Nodes<PendingReview>,
    pub files: Nodes<ViewedFile>,
    pub closing_issues_references: Nodes<ClosingIssue>,
    pub commits: Nodes<PullCommit>,
}

/// A commit of a pull request: what REST's timeline leaves out about it.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct PullCommit {
    pub commit: CommitExtra,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CommitExtra {
    pub oid: String,
    pub status_check_rollup: Option<Rollup>,
    pub author: Option<CommitAuthor>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Rollup {
    /// `SUCCESS`, `FAILURE`, `ERROR`, `PENDING` or `EXPECTED`.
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
    pub login: String,
    pub avatar_url: String,
    pub database_id: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AutoMergeRequest {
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
    pub login: String,
    pub avatar_url: String,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LatestReview {
    pub database_id: Option<u64>,
    pub state: String,
    pub author: Option<Actor>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ReviewRequest {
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
    pub is_author: bool,
    pub is_commenter: bool,
    pub reviewer: Actor,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ReviewThread {
    pub id: String,
    pub is_resolved: bool,
    pub is_outdated: bool,
    /// `LEFT` or `RIGHT`.
    pub diff_side: Option<String>,
    pub viewer_can_resolve: bool,
    pub viewer_can_unresolve: bool,
    pub viewer_can_reply: bool,
    /// Only the first, to match the thread with REST's comments.
    pub comments: Nodes<CommentId>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CommentId {
    pub database_id: u64,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct PendingReview {
    /// Empty until GitHub has it.
    pub id: String,
    pub comments: PendingComments,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PendingComments {
    pub total_count: u64,
    pub nodes: Vec<PendingComment>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PendingComment {
    pub id: String,
    pub database_id: Option<u64>,
    pub body: String,
    #[serde(rename = "bodyHTML")]
    pub body_html: Option<String>,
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
    pub oid: String,
}

/// Something with reactions, and which of them are the viewer's own.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Reacted {
    pub id: String,
    pub reaction_groups: Vec<ReactionGroup>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ReactionGroup {
    /// Such as `THUMBS_UP`.
    pub content: String,
    pub viewer_has_reacted: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ViewedFile {
    pub path: String,
    /// `VIEWED`, `UNVIEWED`, or `DISMISSED` if it changed since.
    pub viewer_viewed_state: String,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ClosingIssue {
    pub number: u64,
    pub title: String,
    pub state: String,
    pub repository: RepoName,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RepoName {
    pub name_with_owner: String,
    /// Only where the query asks for it.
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
    pub id: String,
    /// `READ`, `TRIAGE`, `WRITE`, `MAINTAIN` or `ADMIN`.
    pub viewer_permission: Option<String>,
    pub default_branch_ref: Option<DefaultBranch>,
    pub issue: Option<IssueExtra>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DefaultBranch {
    pub name: String,
    pub target: Option<Oid>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct IssueExtra {
    pub id: String,
    /// `SUBSCRIBED`, `UNSUBSCRIBED` or `IGNORED`.
    pub viewer_subscription: Option<String>,
    pub viewer_can_delete: bool,
    pub viewer_can_update: bool,
    pub viewer_can_close: bool,
    /// `COMPLETED`, `NOT_PLANNED`, `REOPENED` or `DUPLICATE`.
    pub state_reason: Option<String>,
    pub parent: Option<LinkedIssue>,
    pub duplicate_of: Option<LinkedIssue>,
    pub blocked_by: LinkedIssues,
    pub blocking: LinkedIssues,
    pub relates_to: LinkedIssues,
    pub linked_branches: Nodes<LinkedBranch>,
    pub closed_by_pull_requests_references: Option<Nodes<LinkedPull>>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LinkedIssues {
    pub total_count: u64,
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
    pub id: String,
    pub number: u64,
    pub title: String,
    /// `OPEN` or `CLOSED`.
    pub state: String,
    /// `COMPLETED`, `NOT_PLANNED`, `REOPENED` or `DUPLICATE`.
    pub state_reason: Option<String>,
    pub repository: RepoName,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LinkedBranch {
    pub id: String,
    pub r#ref: Option<BranchRef>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BranchRef {
    pub name: String,
    pub repository: RepoName,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LinkedPull {
    pub id: String,
    pub number: u64,
    pub title: String,
    /// `OPEN`, `CLOSED` or `MERGED`.
    pub state: String,
    pub is_draft: bool,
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
}
