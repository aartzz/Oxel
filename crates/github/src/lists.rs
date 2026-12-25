//! A repository's pull requests and issues as its lists show them, from GraphQL.

use std::collections::HashMap;

use serde::Deserialize;

use crate::{
    graph::{Actor, Nodes, RepoName},
    models::Label,
    profile::{PageInfo, Total, or_default},
};

/// One page of a list. Only the first has the counts and what is above the list.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct ListAnswer {
    pub list: ListPage,
    pub open: Option<Found>,
    pub closed: Option<Found>,
    pub active: Option<Found>,
    pub repository: Option<ListRepo>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ListPage {
    pub issue_count: u64,
    pub page_info: PageInfo,
    pub nodes: Vec<Option<ListItem>>,
    #[serde(deserialize_with = "or_default")]
    pub lexical_fallback_reason: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Found {
    pub issue_count: u64,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ListRepo {
    /// Only repositories of organizations have issues that are "Active".
    pub is_in_organization: bool,
    #[serde(deserialize_with = "or_default")]
    pub labels: Total,
    #[serde(deserialize_with = "or_default")]
    pub milestones: Total,
    #[serde(deserialize_with = "or_default")]
    pub pinned_issues: Nodes<Pinned>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Pinned {
    pub issue: ListItem,
}

/// Who opened something. Bots have no profile.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Author {
    /// `User`, `Bot`, `Mannequin` and others.
    #[serde(rename = "__typename")]
    pub kind: String,
    pub login: String,
    pub avatar_url: String,
}

impl Author {
    pub fn is_bot(&self) -> bool {
        self.kind == "Bot"
    }

    /// As github.com writes it, and REST too.
    pub fn name(&self) -> String {
        if self.is_bot() { format!("{}[bot]", self.login) } else { self.login.clone() }
    }
}

/// A pull request or an issue. The other kind's fields stay empty.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ListItem {
    pub number: u64,
    pub title: String,
    /// `OPEN`, `CLOSED` or `MERGED`.
    pub state: String,
    /// Of a closed issue: `COMPLETED`, `NOT_PLANNED` or `DUPLICATE`.
    pub state_reason: Option<String>,
    pub is_draft: bool,
    pub created_at: String,
    pub updated_at: String,
    pub closed_at: Option<String>,
    pub merged_at: Option<String>,
    /// Such as `MEMBER`, or `NONE`.
    pub author_association: String,
    /// `None` for deleted accounts.
    pub author: Option<Author>,
    /// `APPROVED`, `CHANGES_REQUESTED` or `REVIEW_REQUIRED`. `None` if no review is required.
    pub review_decision: Option<String>,
    /// Of a pull request, with the ones in reviews.
    pub total_comments_count: Option<u64>,
    /// Of an issue.
    pub comments: Total,
    #[serde(deserialize_with = "or_default")]
    pub labels: Nodes<Label>,
    #[serde(deserialize_with = "or_default")]
    pub assignees: Nodes<Actor>,
    pub milestone: Option<ListMilestone>,
    pub issue_type: Option<ListType>,
    /// Of an issue.
    pub issue_dependencies_summary: Option<Dependencies>,
    /// Issues that a pull request closes.
    #[serde(deserialize_with = "or_default")]
    pub closing_issues_references: Links,
    /// Pull requests that close an issue.
    #[serde(deserialize_with = "or_default")]
    pub closed_by_pull_requests_references: Links,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Dependencies {
    /// How many open issues block it.
    pub blocked_by: u64,
}

impl ListItem {
    /// Whether an open issue has to be closed before this one can go on.
    pub fn is_blocked(&self) -> bool {
        self.is_open() && self.issue_dependencies_summary.as_ref().is_some_and(|d| d.blocked_by > 0)
    }

    pub fn is_open(&self) -> bool {
        self.state == "OPEN"
    }

    pub fn comment_count(&self) -> u64 {
        self.total_comments_count.unwrap_or(self.comments.total_count)
    }

    /// The issues of a pull request, or the pull requests of an issue.
    pub fn links(&self) -> &Links {
        let issues = &self.closing_issues_references;
        if issues.total_count > 0 { issues } else { &self.closed_by_pull_requests_references }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ListMilestone {
    pub number: u64,
    pub title: String,
    pub due_on: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct ListType {
    pub name: String,
    /// Such as `RED`.
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Links {
    pub total_count: u64,
    /// The first few. An entry is `None` if the user may not see it.
    pub nodes: Vec<Option<Linked>>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Linked {
    pub number: u64,
    pub title: String,
    pub state: String,
    pub is_draft: bool,
    pub repository: RepoName,
}

/// What takes GitHub longer to answer about the same pull requests.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct ChecksAnswer {
    pub list: Nodes<PullChecks>,
}

/// Review, size and checks of pull requests looked up by node id.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct DetailsAnswer {
    #[serde(deserialize_with = "or_default")]
    pub nodes: Vec<Option<PullChecks>>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PullChecks {
    #[serde(deserialize_with = "or_default")]
    pub id: String,
    pub number: u64,
    #[serde(deserialize_with = "or_default")]
    pub body: String,
    pub review_decision: Option<String>,
    pub additions: Option<u64>,
    pub deletions: Option<u64>,
    pub stack_entry: Option<StackEntry>,
    /// Only the last one.
    #[serde(deserialize_with = "or_default")]
    pub commits: Nodes<LastCommit>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct StackEntry {
    /// From 1, which is the one merged first.
    pub position: u64,
    pub stack: Stack,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Stack {
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct LastCommit {
    pub commit: RolledUp,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RolledUp {
    /// `None` if nothing checks this commit.
    pub status_check_rollup: Option<Rollup>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Rollup {
    /// `SUCCESS`, `FAILURE`, `ERROR`, `PENDING` or `EXPECTED`.
    pub state: String,
    pub contexts: Contexts,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Contexts {
    pub total_count: u64,
    pub nodes: Vec<Option<Context>>,
}

/// A check run, or the status another service set.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Context {
    /// Of a check run. `None` while it runs.
    pub conclusion: Option<String>,
    /// Only check runs have one.
    pub check_suite: Option<CheckSuite>,
    /// Of a status.
    pub state: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CheckSuite {
    pub database_id: u64,
    pub app: Option<Id>,
    pub workflow_run: Option<SuiteRun>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Id {
    pub database_id: u64,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct SuiteRun {
    pub event: String,
    pub workflow: Id,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckState {
    Passed,
    Failed,
    Running,
}

impl CheckState {
    /// From `statusCheckRollup.state`.
    pub fn of(rollup: &str) -> Self {
        match rollup {
            "SUCCESS" => Self::Passed,
            "FAILURE" | "ERROR" => Self::Failed,
            _ => Self::Running,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckCount {
    pub state: CheckState,
    pub passed: u64,
    /// `None` if there are more than the answer has.
    pub total: Option<u64>,
}

impl PullChecks {
    /// How many checks passed, counted the way github.com does: of a workflow that ran again
    /// for the same commit, only the last run counts.
    pub fn checks(&self) -> Option<CheckCount> {
        let rollup = self.commits.iter().next()?.commit.status_check_rollup.as_ref()?;
        let runs = || rollup.contexts.nodes.iter().flatten();
        let source = |suite: &CheckSuite| match &suite.workflow_run {
            Some(run) => (run.workflow.database_id, run.event.clone()),
            None => (suite.app.as_ref().map_or(0, |app| app.database_id), String::new()),
        };
        let mut latest = HashMap::new();
        for suite in runs().filter_map(|c| c.check_suite.as_ref()) {
            let id = latest.entry(source(suite)).or_insert(0);
            *id = suite.database_id.max(*id);
        }
        let counts =
            |c: &&Context| c.check_suite.as_ref().is_none_or(|suite| latest[&source(suite)] == suite.database_id);
        let passed = |c: &&Context| match &c.check_suite {
            Some(_) => matches!(c.conclusion.as_deref(), Some("SUCCESS" | "NEUTRAL" | "SKIPPED")),
            None => c.state.as_deref() == Some("SUCCESS"),
        };
        let total = runs().filter(counts).count() as u64;
        Some(CheckCount {
            state: CheckState::of(&rollup.state),
            passed: runs().filter(counts).filter(passed).count() as u64,
            total: (rollup.contexts.total_count <= rollup.contexts.nodes.len() as u64).then_some(total),
        })
    }

    /// Done and all entries of the task lists in the description.
    pub fn tasks(&self) -> Option<(u64, u64)> {
        let (mut done, mut all) = (0, 0);
        for ticked in self.body.lines().filter_map(task) {
            all += 1;
            done += u64::from(ticked);
        }
        (all > 0).then_some((done, all))
    }
}

/// Whether the line is a task, and if so, whether it is done.
fn task(line: &str) -> Option<bool> {
    let line = line.trim_start();
    let rest = line.strip_prefix(['-', '*', '+']).or_else(|| {
        let digits = line.trim_start_matches(|c: char| c.is_ascii_digit());
        digits.strip_prefix(['.', ')']).filter(|_| digits.len() < line.len())
    })?;
    let inside = rest.strip_prefix(char::is_whitespace)?.trim_start().strip_prefix('[')?;
    let (mark, after) = inside.split_once(']')?;
    // GitHub wants something after the box.
    after.strip_prefix(char::is_whitespace)?;
    match mark {
        " " => Some(false),
        "x" | "X" => Some(true),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn run(workflow: u64, event: &str, suite: u64, conclusion: Value) -> Value {
        json!({
            "__typename": "CheckRun", "conclusion": conclusion,
            "checkSuite": {
                "databaseId": suite, "app": {"databaseId": 1},
                "workflowRun": {"event": event, "workflow": {"databaseId": workflow}},
            },
        })
    }

    fn pull(state: &str, total: usize, contexts: &[Value]) -> PullChecks {
        serde_json::from_value(json!({
            "number": 1,
            "commits": {"nodes": [{"commit": {"statusCheckRollup": {
                "state": state, "contexts": {"totalCount": total, "nodes": contexts},
            }}}]},
        }))
        .unwrap()
    }

    #[test]
    fn counts_checks_as_github_does() {
        let contexts = [
            // Ran twice: only the second one counts.
            run(7, "pull_request", 10, json!("FAILURE")),
            run(7, "pull_request", 11, json!("SUCCESS")),
            run(7, "pull_request", 11, json!("SKIPPED")),
            // The same workflow, started by something else.
            run(7, "push", 9, json!(null)),
            // Another app, without a workflow.
            json!({"conclusion": "NEUTRAL", "checkSuite": {"databaseId": 3, "app": {"databaseId": 5}, "workflowRun": null}}),
            json!({"__typename": "StatusContext", "state": "SUCCESS"}),
            json!({"__typename": "StatusContext", "state": "FAILURE"}),
        ];
        let count = |state, passed, total| Some(CheckCount { state, passed, total });
        assert_eq!(pull("FAILURE", 7, &contexts).checks(), count(CheckState::Failed, 4, Some(6)));
        assert_eq!(pull("PENDING", 7, &contexts[3..4]).checks(), count(CheckState::Running, 0, None));
        assert_eq!(PullChecks::default().checks(), None);
    }

    #[test]
    fn counts_tasks() {
        let body =
            "Text\n- [ ] one\n  * [x] two\n1. [X] three\n12) [ ] four\n- [] no\n- [x]no\n[x] no\n-[x] no\n- [y] no";
        let pull = PullChecks { body: body.into(), ..Default::default() };
        assert_eq!(pull.tasks(), Some((2, 4)));
        assert_eq!(PullChecks { body: "- plain".into(), ..Default::default() }.tasks(), None);
    }

    #[test]
    fn reads_what_github_leaves_out() {
        let item: ListItem = serde_json::from_value(json!({
            "number": 3, "state": "OPEN", "updatedAt": "2026-04-01T00:00:00Z",
            "author": null, "labels": null, "milestone": {"number": 5, "title": "v2.5", "dueOn": "2026-05-01T00:00:00Z"},
            "totalCommentsCount": 4, "closingIssuesReferences": {"totalCount": 2, "nodes": [null, {"number": 9}]},
        }))
        .unwrap();
        assert_eq!(item.updated_at, "2026-04-01T00:00:00Z");
        assert_eq!(item.milestone.as_ref().and_then(|m| m.due_on.as_deref()), Some("2026-05-01T00:00:00Z"));
        assert_eq!((item.comment_count(), item.links().total_count), (4, 2));
        assert_eq!(item.links().nodes.iter().flatten().map(|l| l.number).collect::<Vec<_>>(), [9]);
        let bot = Author { kind: "Bot".into(), login: "dependabot".into(), ..Default::default() };
        assert_eq!(bot.name(), "dependabot[bot]");
    }

    #[test]
    fn reads_details_with_null_and_empty_nodes() {
        let answer: DetailsAnswer = serde_json::from_value(json!({
            "nodes": [
                {"id": "PR_1", "number": 42, "reviewDecision": "APPROVED", "additions": 35, "deletions": 14},
                null,
                {},
            ]
        }))
        .unwrap();
        assert_eq!(answer.nodes.len(), 3);
        let first = answer.nodes[0].as_ref().unwrap();
        assert_eq!(first.id, "PR_1");
        assert_eq!(first.review_decision.as_deref(), Some("APPROVED"));
        assert_eq!((first.additions, first.deletions), (Some(35), Some(14)));
        assert!(answer.nodes[1].is_none());
        assert_eq!(answer.nodes[2], Some(PullChecks::default()));
        let empty: DetailsAnswer = serde_json::from_value(json!({"nodes": null})).unwrap();
        assert!(empty.nodes.is_empty());
    }

    #[test]
    fn reads_lexical_fallback_reason_when_present_null_or_missing() {
        let with: ListAnswer = serde_json::from_value(json!({
            "list": {"lexicalFallbackReason": ["NO_TEXT_TERMS"]}
        }))
        .unwrap();
        assert_eq!(with.list.lexical_fallback_reason, ["NO_TEXT_TERMS"]);
        let nulled: ListAnswer = serde_json::from_value(json!({
            "list": {"lexicalFallbackReason": null}
        }))
        .unwrap();
        assert!(nulled.list.lexical_fallback_reason.is_empty());
        let missing: ListAnswer = serde_json::from_value(json!({"list": {}})).unwrap();
        assert!(missing.list.lexical_fallback_reason.is_empty());

        let page: crate::models::SearchPage<serde_json::Value> = serde_json::from_value(json!({
            "total_count": 1, "items": [], "lexical_fallback_reason": ["no_text_terms"]
        }))
        .unwrap();
        assert_eq!(page.lexical_fallback_reason, ["no_text_terms"]);
        let nulled_rest: crate::models::SearchPage<serde_json::Value> = serde_json::from_value(json!({
            "total_count": 0, "items": [], "lexical_fallback_reason": null
        }))
        .unwrap();
        assert!(nulled_rest.lexical_fallback_reason.is_empty());
    }
}
