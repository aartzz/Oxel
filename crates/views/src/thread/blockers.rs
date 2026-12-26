//! Known reasons why an open pull request cannot be merged yet, gathered from GitHub's answers.

use std::collections::HashSet;

use github::{
    graph::PullExtra,
    models::{CommitItem, PullRequest},
};
use gpui_kit::{prelude::*, *};
use serde_json::Value;
use sync::{rulesets as rs, wants};
use ui::{ActiveLook, Button, Octicon, color, octicon};

use super::{
    Tab, ThreadPage,
    model::{Check, LineThread, Outcome},
};
use crate::{
    Route,
    bits::{hstack, vstack},
    hub, open_link,
    route::{Mark, SettingsTab},
};

const MAX_CHECKS: usize = 5;

#[derive(Debug, Default)]
pub struct Blockers {
    /// Known reasons why this pull request cannot be merged right now.
    pub reasons: Vec<Reason>,
    /// Whether the branch's rules ask for verified commit signatures.
    pub wants_signatures: bool,
    /// Whether the pull request's commits have been loaded for signature checks.
    pub commits_loaded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    Draft,
    Conflicts,
    Behind,
    /// `required == 0` means GitHub says a review is required without a known count.
    MissingReviews {
        approved: u64,
        required: u64,
    },
    ChangesRequested {
        by: Vec<String>,
    },
    CodeOwnerReview {
        from: Vec<String>,
    },
    Checks {
        items: Vec<CheckProblem>,
        more: usize,
    },
    UnresolvedConversations {
        count: usize,
        first: Option<u64>,
    },
    UnsignedCommits {
        count: usize,
    },
    Ruleset {
        id: Option<u64>,
        name: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckProblem {
    pub name: String,
    pub url: Option<String>,
    pub state: CheckProblemState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckProblemState {
    Failed,
    Pending,
    Missing,
}

/// Everything `compute` needs, already read from the store on the background thread.
pub struct Inputs<'a> {
    pub pull: &'a PullRequest,
    pub extra: Option<&'a PullExtra>,
    pub checks: &'a [Check],
    pub checks_loaded: bool,
    pub threads: &'a [LineThread],
    pub branch_rules: Option<&'a [Value]>,
    pub update_rule: Option<&'a Value>,
    pub rulesets: Option<&'a [Value]>,
    pub commits: Option<&'a [CommitItem]>,
}

/// Works out only the blocking reasons that are known from GitHub's answers.
/// A missing source (such as a refused permission) only omits what depends on it.
pub fn compute(input: Inputs<'_>) -> Blockers {
    if !input.pull.is_open() {
        return Blockers::default();
    }
    let rules = RuleRequirements::from_sources(input.branch_rules, input.update_rule);
    let mut out = Blockers {
        reasons: vec![],
        wants_signatures: rules.require_signatures,
        commits_loaded: input.commits.is_some(),
    };
    let draft = input.pull.draft || input.extra.is_some_and(|e| e.merge_state_status == "DRAFT");
    let mergeable = input.extra.map(|e| e.mergeable.as_str()).unwrap_or_default();
    let merge_state = input.extra.map(|e| e.merge_state_status.as_str()).unwrap_or_default();

    if draft {
        out.reasons.push(Reason::Draft);
    }
    if mergeable == "CONFLICTING" || merge_state == "DIRTY" {
        out.reasons.push(Reason::Conflicts);
    }
    if merge_state == "BEHIND" {
        out.reasons.push(Reason::Behind);
    }

    if let Some(extra) = input.extra {
        let decision = extra.review_decision.as_deref();
        let changes_by = unique_logins(
            extra
                .latest_opinionated_reviews
                .iter()
                .filter(|r| r.state == "CHANGES_REQUESTED")
                .filter_map(|r| r.author.as_ref().map(|a| a.login.as_str())),
        );
        // Without a rule that asks for reviews, GitHub has no decision, and a request for changes blocks nothing.
        if decision == Some("CHANGES_REQUESTED") {
            out.reasons.push(Reason::ChangesRequested { by: changes_by });
        }

        let approved = extra.latest_opinionated_reviews.iter().filter(|r| r.state == "APPROVED").count() as u64;
        if rules.required_approvals > 0 && approved < rules.required_approvals && decision != Some("APPROVED") {
            out.reasons.push(Reason::MissingReviews { approved, required: rules.required_approvals });
        } else if decision == Some("REVIEW_REQUIRED") && rules.required_approvals == 0 {
            out.reasons.push(Reason::MissingReviews { approved, required: 0 });
        }

        let code_owners = unique_logins(extra.review_requests.iter().filter(|r| r.as_code_owner).filter_map(|r| {
            r.requested_reviewer.as_ref().and_then(|rev| rev.login.as_deref().or(rev.slug.as_deref()))
        }));
        if rules.require_code_owner && !code_owners.is_empty() && decision != Some("APPROVED") {
            out.reasons.push(Reason::CodeOwnerReview { from: code_owners });
        }
    }

    let check_problems = check_problems(&rules.required_checks, input.checks, input.checks_loaded);
    if !check_problems.is_empty() {
        let more = check_problems.len().saturating_sub(MAX_CHECKS);
        let items = check_problems.into_iter().take(MAX_CHECKS).collect();
        out.reasons.push(Reason::Checks { items, more });
    }

    if rules.require_conversations {
        let (count, first) = unresolved_conversations(input.threads, input.extra);
        if count > 0 {
            out.reasons.push(Reason::UnresolvedConversations { count, first });
        }
    }

    if rules.require_signatures
        && let Some(commits) = input.commits
    {
        let unsigned = commits.iter().filter(|c| c.commit.verification.as_ref().is_some_and(|v| !v.verified)).count();
        if unsigned > 0 {
            out.reasons.push(Reason::UnsignedCommits { count: unsigned });
        }
    }

    if matches!(merge_state, "BLOCKED" | "BEHIND") || !out.reasons.is_empty() {
        for (id, name) in active_rulesets(input.branch_rules, input.rulesets) {
            out.reasons.push(Reason::Ruleset { id, name });
        }
    }

    out
}

#[derive(Default)]
struct RuleRequirements {
    required_approvals: u64,
    require_code_owner: bool,
    require_conversations: bool,
    require_signatures: bool,
    required_checks: Vec<String>,
}

impl RuleRequirements {
    fn from_sources(branch_rules: Option<&[Value]>, update_rule: Option<&Value>) -> Self {
        let mut req = Self::default();
        let mut seen_checks = HashSet::new();
        let mut add_check = |name: &str| {
            let trimmed = name.trim();
            if !trimmed.is_empty() && seen_checks.insert(trimmed.to_ascii_lowercase()) {
                req.required_checks.push(trimmed.to_string());
            }
        };

        if let Some(rules) = branch_rules {
            for rule in rules {
                let params = &rule["parameters"];
                match rule["type"].as_str().unwrap_or_default() {
                    "pull_request" => {
                        if let Some(n) = params["required_approving_review_count"].as_u64() {
                            req.required_approvals = req.required_approvals.max(n);
                        }
                        if params["require_code_owner_review"].as_bool() == Some(true) {
                            req.require_code_owner = true;
                        }
                        if params["required_review_thread_resolution"].as_bool() == Some(true) {
                            req.require_conversations = true;
                        }
                    }
                    "required_status_checks" => {
                        if let Some(list) = params["required_status_checks"].as_array() {
                            for item in list {
                                if let Some(ctx) = item["context"].as_str() {
                                    add_check(ctx);
                                }
                            }
                        }
                    }
                    "required_signatures" => req.require_signatures = true,
                    _ => {}
                }
            }
        }

        if let Some(rule) =
            update_rule.and_then(|v| v.pointer("/repository/ref/refUpdateRule")).filter(|v| v.is_object())
        {
            if let Some(n) = rule["requiredApprovingReviewCount"].as_u64() {
                req.required_approvals = req.required_approvals.max(n);
            }
            if rule["requiresCodeOwnerReviews"].as_bool() == Some(true) {
                req.require_code_owner = true;
            }
            if rule["requiresConversationResolution"].as_bool() == Some(true) {
                req.require_conversations = true;
            }
            if rule["requiresSignatures"].as_bool() == Some(true) {
                req.require_signatures = true;
            }
            if let Some(list) = rule["requiredStatusCheckContexts"].as_array() {
                for item in list {
                    if let Some(ctx) = item.as_str() {
                        add_check(ctx);
                    }
                }
            }
        }

        req
    }
}

fn unique_logins<'a>(iter: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = vec![];
    for login in iter {
        if !login.is_empty() && seen.insert(login.to_ascii_lowercase()) {
            out.push(login.to_string());
        }
    }
    out
}

/// Required checks that failed, run, or never reported. Others block nothing: the box lists them on its own.
/// Several with one name all have to pass.
fn check_problems(required_checks: &[String], checks: &[Check], checks_loaded: bool) -> Vec<CheckProblem> {
    let mut out = vec![];
    for req in required_checks {
        let matching: Vec<&Check> = checks.iter().filter(|c| c.name.eq_ignore_ascii_case(req)).collect();
        if matching.is_empty() {
            if checks_loaded {
                out.push(CheckProblem { name: req.clone(), url: None, state: CheckProblemState::Missing });
            }
            continue;
        }
        if let Some(failed) = matching.iter().find(|c| c.outcome == Outcome::Failed) {
            out.push(CheckProblem {
                name: failed.name.clone(),
                url: failed.url.clone(),
                state: CheckProblemState::Failed,
            });
        } else if let Some(pending) =
            matching.iter().find(|c| !matches!(c.outcome, Outcome::Passed | Outcome::Skipped | Outcome::Neutral))
        {
            out.push(CheckProblem {
                name: pending.name.clone(),
                url: pending.url.clone(),
                state: CheckProblemState::Pending,
            });
        }
    }
    // Stable: what failed comes before what isn't done.
    out.sort_by_key(|check| check.state != CheckProblemState::Failed);
    out
}

fn unresolved_conversations(threads: &[LineThread], extra: Option<&PullExtra>) -> (usize, Option<u64>) {
    if !threads.is_empty() {
        let unresolved: Vec<&LineThread> = threads.iter().filter(|t| !t.resolved).collect();
        return (unresolved.len(), unresolved.first().map(|t| t.root));
    }
    let Some(extra) = extra else { return (0, None) };
    let unresolved: Vec<_> = extra.review_threads.iter().filter(|t| !t.is_resolved).collect();
    let first = unresolved.first().and_then(|t| t.comments.iter().next()).map(|c| c.database_id).filter(|&id| id > 0);
    (unresolved.len(), first)
}

/// Active rulesets referenced by `branch_rules` whose names are known from `rulesets`.
fn active_rulesets(branch_rules: Option<&[Value]>, rulesets: Option<&[Value]>) -> Vec<(Option<u64>, String)> {
    let (Some(rules), Some(sets)) = (branch_rules, rulesets) else { return vec![] };
    let mut seen = HashSet::new();
    let mut out = vec![];
    for rule in rules {
        let Some(id) = rule["ruleset_id"].as_u64() else { continue };
        if !seen.insert(id) {
            continue;
        }
        let Some(set) = sets.iter().find(|s| s["id"].as_u64() == Some(id)) else { continue };
        let Some(name) = set["name"].as_str().filter(|n| !n.trim().is_empty()) else { continue };
        let link_id = (set["source_type"].as_str() == Some("Repository")).then_some(id);
        out.push((link_id, name.to_string()));
    }
    out
}

impl ThreadPage {
    pub(super) fn merge_rules_loading(&self, cx: &App) -> bool {
        let Some(base) = self.model.pull.as_ref().map(|p| p.base.name.as_str()).filter(|b| !b.is_empty()) else {
            return false;
        };
        let engine = &hub(cx).read(cx).engine;
        let loading = |key: String| engine.page_state(self.subject.account, &key).loading;
        let rules_loading = loading(rs::branch_rules(&self.subject.repo, base).key())
            || loading(rs::update_rule(&self.subject.repo, base).key());
        let sigs_loading = self.model.blockers.wants_signatures
            && !self.model.blockers.commits_loaded
            && loading(wants::commits(&self.subject.repo, self.subject.number).key());
        rules_loading || sigs_loading
    }

    /// Draws the unified list of known reasons why this pull request cannot be merged.
    pub(super) fn blocker_list(&self, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let account = self.subject.account;
        let repo = self.subject.repo.clone();
        let reasons = &self.model.blockers.reasons;

        if reasons.is_empty() {
            let text = if self.merge_rules_loading(cx) {
                "Checking why this can't be merged…"
            } else {
                "GitHub says this can't be merged, but not why."
            };
            return vstack(6.).pl(px(32.)).child(div().text_color(color(p.fg_muted)).child(text));
        }

        let item_row = |icon: Octicon, tint: u32, content: AnyElement| {
            hstack(8.)
                .items_start()
                .child(octicon(icon, tint).size(px(16.)).flex_none().mt(px(2.)))
                .child(div().flex_1().min_w_0().child(content))
        };

        let mut list = vstack(6.).pl(px(32.));
        // The names of the rules in force don't say which of them isn't met.
        if reasons.iter().all(|reason| matches!(reason, Reason::Ruleset { .. })) {
            let text = "GitHub says this can't be merged, but not why.";
            list = list.child(div().text_color(color(p.fg_muted)).child(text));
        }
        for (idx, reason) in reasons.iter().enumerate() {
            match reason {
                Reason::Draft => {
                    list = list.child(item_row(
                        Octicon::GitPullRequestDraft,
                        p.fg_muted,
                        div().child("It can't be merged until it's marked as ready for review").into_any_element(),
                    ));
                }
                Reason::Conflicts => {
                    list = list.child(item_row(
                        Octicon::Alert,
                        p.fg_attention,
                        div().child("This branch has conflicts that must be resolved").into_any_element(),
                    ));
                }
                Reason::Behind => {
                    list = list.child(item_row(
                        Octicon::Alert,
                        p.fg_attention,
                        div().child("This branch is out of date with the base branch").into_any_element(),
                    ));
                }
                Reason::MissingReviews { approved, required } => {
                    let text = if *required > 0 {
                        let word = if *required == 1 { "review is" } else { "reviews are" };
                        format!("At least {required} approving {word} required ({approved} of {required})")
                    } else {
                        "An approving review is required".into()
                    };
                    list = list.child(item_row(Octicon::Eye, p.fg_attention, div().child(text).into_any_element()));
                }
                Reason::ChangesRequested { by } => {
                    let text = if by.is_empty() {
                        "Changes requested by a reviewer".into()
                    } else {
                        format!("Changes requested by {}", by.join(", "))
                    };
                    list = list.child(item_row(Octicon::FileDiff, p.fg_danger, div().child(text).into_any_element()));
                }
                Reason::CodeOwnerReview { from } => {
                    let text = if from.is_empty() {
                        "A code owner's review is required".into()
                    } else {
                        format!("Code owner review required from {}", from.join(", "))
                    };
                    list = list.child(item_row(Octicon::Shield, p.fg_attention, div().child(text).into_any_element()));
                }
                Reason::Checks { items, more } => {
                    for (ci, check) in items.iter().enumerate() {
                        let (icon, tint, suffix) = match check.state {
                            CheckProblemState::Failed => (Octicon::XCircleFill, p.fg_danger, " (required)"),
                            CheckProblemState::Pending => (Octicon::Clock, p.fg_attention, " (required, pending)"),
                            CheckProblemState::Missing => {
                                (Octicon::Alert, p.fg_attention, " (required, hasn't reported)")
                            }
                        };
                        let label = format!("{}{suffix}", check.name);
                        let name_el = match check.url.clone() {
                            Some(url) => div()
                                .id(("blocker-check", idx * 16 + ci))
                                .role(Role::Link)
                                .aria_label(check.name.clone())
                                .cursor_pointer()
                                .text_color(color(p.fg_accent))
                                .hover(|s| s.underline())
                                .on_click(move |e, _, cx| open_link(account, &url, e.modifiers().secondary(cx), cx))
                                .child(label)
                                .into_any_element(),
                            None => div().child(label).into_any_element(),
                        };
                        list = list.child(item_row(icon, tint, name_el));
                    }
                    if *more > 0 {
                        let label = format!("and {more} more");
                        let more_btn = div()
                            .id("blocker-checks-more")
                            .role(Role::Button)
                            .aria_label(format!("Show {more} more checks"))
                            .cursor_pointer()
                            .text_color(color(p.fg_accent))
                            .hover(|s| s.underline())
                            .on_click(cx.listener(|this, _, window, cx| this.set_tab(Tab::Checks, window, cx)))
                            .child(label);
                        list = list.child(div().pl(px(24.)).child(more_btn));
                    }
                }
                Reason::UnresolvedConversations { count, first } => {
                    let word = if *count == 1 { "conversation" } else { "conversations" };
                    let jump = first.map(|root| {
                        Button::new("jump-unresolved").xsmall().label("Jump to first").on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.aim_at(Mark::ReviewComment(root), cx);
                            },
                        ))
                    });
                    let row = hstack(8.).child(format!("{count} unresolved {word}")).children(jump);
                    list = list.child(item_row(Octicon::CommentDiscussion, p.fg_attention, row.into_any_element()));
                }
                Reason::UnsignedCommits { count } => {
                    let word = if *count == 1 { "commit" } else { "commits" };
                    let text = format!("{count} {word} without a verified signature");
                    list = list.child(item_row(Octicon::ShieldLock, p.fg_danger, div().child(text).into_any_element()));
                }
                Reason::Ruleset { id, name } => {
                    let route = match id {
                        Some(id) => Route::Ruleset { repo: repo.clone(), id: Some(*id) },
                        None => Route::RepoSettings { repo: repo.clone(), page: SettingsTab::Rules },
                    };
                    let link = div()
                        .id(("blocker-ruleset", idx))
                        .role(Role::Link)
                        .aria_label(format!("Open ruleset {name}"))
                        .cursor_pointer()
                        .text_color(color(p.fg_accent))
                        .hover(|s| s.underline())
                        .on_click(move |e, _, cx| {
                            let route = route.clone();
                            let background = e.modifiers().secondary(cx);
                            hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, background, cx));
                        })
                        .child(name.clone());
                    let row = hstack(4.).child("Rules in force:").child(link);
                    list = list.child(item_row(Octicon::Law, p.fg_muted, row.into_any_element()));
                }
            }
        }
        list
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use github::{
        graph::{Actor, CommentId, LatestReview, Nodes, PullExtra, RequestedReviewer, ReviewRequest, ReviewThread},
        models::{CommitDetail, CommitItem, PullRequest, Verification},
    };
    use serde_json::json;

    use super::*;

    fn open_pull(draft: bool) -> PullRequest {
        PullRequest { state: "open".into(), draft, ..Default::default() }
    }

    fn check(name: &str, outcome: Outcome, url: Option<&str>) -> Check {
        Check {
            rerequest_id: None,
            name: name.into(),
            outcome,
            detail: String::new(),
            url: url.map(str::to_string),
            started_at: None,
            completed_at: None,
        }
    }

    fn review_thread(root: u64, is_resolved: bool) -> Option<ReviewThread> {
        Some(ReviewThread {
            id: format!("T_{root}"),
            is_resolved,
            comments: Nodes { nodes: vec![Some(CommentId { database_id: root })] },
            ..Default::default()
        })
    }

    fn commit(verified: Option<bool>) -> CommitItem {
        CommitItem {
            sha: "abc".into(),
            commit: CommitDetail {
                verification: verified.map(|v| Verification { verified: v, reason: String::new() }),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn collects_all_known_blocking_reasons_and_orders_required_checks_first() {
        let pull = open_pull(true);
        let extra = PullExtra {
            mergeable: "CONFLICTING".into(),
            merge_state_status: "BEHIND".into(),
            review_decision: Some("CHANGES_REQUESTED".into()),
            latest_opinionated_reviews: Nodes {
                nodes: vec![
                    Some(LatestReview {
                        database_id: Some(1),
                        state: "APPROVED".into(),
                        author: Some(Actor { login: "mona".into(), ..Default::default() }),
                    }),
                    Some(LatestReview {
                        database_id: Some(2),
                        state: "CHANGES_REQUESTED".into(),
                        author: Some(Actor { login: "sam".into(), ..Default::default() }),
                    }),
                ],
            },
            review_requests: Nodes {
                nodes: vec![Some(ReviewRequest {
                    as_code_owner: true,
                    requested_reviewer: Some(RequestedReviewer { login: Some("ada".into()), slug: None }),
                })],
            },
            review_threads: Nodes {
                nodes: vec![review_thread(10, true), review_thread(20, false), review_thread(30, false)],
            },
            ..Default::default()
        };
        let branch_rules = vec![
            json!({
                "type": "pull_request",
                "ruleset_id": 101,
                "parameters": {
                    "required_approving_review_count": 2,
                    "require_code_owner_review": true,
                    "required_review_thread_resolution": true
                }
            }),
            json!({
                "type": "required_status_checks",
                "ruleset_id": 101,
                "parameters": {
                    "required_status_checks": [
                        { "context": "req-fail" },
                        { "context": "req-missing" },
                        { "context": "req-pass" }
                    ]
                }
            }),
            json!({ "type": "required_signatures", "ruleset_id": 9001 }),
        ];
        let rulesets = vec![
            json!({ "id": 101, "name": "Protect main", "source_type": "Repository" }),
            json!({ "id": 9001, "name": "Signed commits", "source_type": "Organization" }),
        ];
        let checks = vec![
            check("opt-1", Outcome::Failed, Some("https://ci/1")),
            check("opt-2", Outcome::Failed, Some("https://ci/2")),
            check("opt-3", Outcome::Failed, Some("https://ci/3")),
            check("opt-4", Outcome::Failed, Some("https://ci/4")),
            check("req-fail", Outcome::Failed, Some("https://ci/req")),
            check("req-pass", Outcome::Passed, Some("https://ci/ok")),
        ];
        let commits = vec![commit(Some(true)), commit(Some(false)), commit(None)];

        let blockers = compute(Inputs {
            pull: &pull,
            extra: Some(&extra),
            checks: &checks,
            checks_loaded: true,
            threads: &[],
            branch_rules: Some(&branch_rules),
            update_rule: None,
            rulesets: Some(&rulesets),
            commits: Some(&commits),
        });

        assert!(blockers.wants_signatures);
        assert!(blockers.commits_loaded);
        assert!(blockers.reasons.contains(&Reason::Draft));
        assert!(blockers.reasons.contains(&Reason::Conflicts));
        assert!(blockers.reasons.contains(&Reason::Behind));
        assert!(blockers.reasons.contains(&Reason::ChangesRequested { by: vec!["sam".into()] }));
        assert!(blockers.reasons.contains(&Reason::MissingReviews { approved: 1, required: 2 }));
        assert!(blockers.reasons.contains(&Reason::CodeOwnerReview { from: vec!["ada".into()] }));
        assert!(blockers.reasons.contains(&Reason::UnresolvedConversations { count: 2, first: Some(20) }));
        assert!(blockers.reasons.contains(&Reason::UnsignedCommits { count: 1 }));
        assert!(blockers.reasons.contains(&Reason::Ruleset { id: Some(101), name: "Protect main".into() }));
        assert!(blockers.reasons.contains(&Reason::Ruleset { id: None, name: "Signed commits".into() }));

        let checks_reason = blockers.reasons.iter().find_map(|r| match r {
            Reason::Checks { items, more } => Some((items, *more)),
            _ => None,
        });
        let (items, more) = checks_reason.expect("checks reason");
        // The failed ones that aren't required block nothing.
        assert_eq!((items.len(), more), (2, 0));
        assert_eq!(items[0].name, "req-fail");
        assert_eq!(items[0].url.as_deref(), Some("https://ci/req"));
        assert_eq!(items[1].name, "req-missing");
        assert_eq!(items[1].state, CheckProblemState::Missing);
    }

    #[test]
    fn only_what_really_blocks_is_named() {
        let pull = open_pull(false);
        let review = |state: &str, by: &str| {
            let author = Some(Actor { login: by.into(), ..Default::default() });
            Some(LatestReview { database_id: Some(1), state: state.into(), author })
        };
        // No rule asks for reviews, so GitHub has no decision.
        let extra = PullExtra {
            mergeable: "MERGEABLE".into(),
            merge_state_status: "BLOCKED".into(),
            latest_opinionated_reviews: Nodes { nodes: vec![review("CHANGES_REQUESTED", "sam")] },
            review_requests: Nodes {
                nodes: vec![Some(ReviewRequest {
                    as_code_owner: true,
                    requested_reviewer: Some(RequestedReviewer { login: Some("ada".into()), slug: None }),
                })],
            },
            ..Default::default()
        };
        let reasons = |checks: &[Check], checks_loaded: bool, required: &[&str]| {
            let required: Vec<Value> = required.iter().map(|name| json!({ "context": name })).collect();
            let rules =
                [json!({ "type": "required_status_checks", "parameters": { "required_status_checks": required } })];
            compute(Inputs {
                pull: &pull,
                extra: Some(&extra),
                checks,
                checks_loaded,
                threads: &[],
                branch_rules: Some(&rules),
                update_rule: None,
                rulesets: None,
                commits: None,
            })
            .reasons
        };
        assert_eq!(reasons(&[check("optional", Outcome::Failed, None)], true, &[]), vec![]);
        // Not all checks are here yet, so none is missing.
        assert_eq!(reasons(&[], false, &["build"]), vec![]);
        // Two with one name: both have to pass.
        let both = [check("build", Outcome::Passed, None), check("build", Outcome::Failed, None)];
        let failed = CheckProblem { name: "build".into(), url: None, state: CheckProblemState::Failed };
        assert_eq!(reasons(&both, true, &["build"]), vec![Reason::Checks { items: vec![failed], more: 0 }]);
        assert_eq!(reasons(&both[..1], true, &["build"]), vec![]);
    }

    #[test]
    fn missing_rulesets_permission_only_costs_ruleset_names() {
        let pull = open_pull(false);
        let extra = PullExtra {
            mergeable: "MERGEABLE".into(),
            merge_state_status: "BLOCKED".into(),
            review_decision: Some("REVIEW_REQUIRED".into()),
            review_threads: Nodes { nodes: vec![review_thread(5, false)] },
            ..Default::default()
        };
        let branch_rules = vec![json!({
            "type": "pull_request",
            "ruleset_id": 101,
            "parameters": { "required_approving_review_count": 2 }
        })];

        let blockers = compute(Inputs {
            pull: &pull,
            extra: Some(&extra),
            checks: &[],
            checks_loaded: true,
            threads: &[],
            branch_rules: Some(&branch_rules),
            update_rule: None,
            rulesets: None,
            commits: None,
        });

        assert_eq!(blockers.reasons, vec![Reason::MissingReviews { approved: 0, required: 2 }]);
    }

    #[test]
    fn unknown_block_returns_empty_reasons_so_ui_shows_fallback() {
        let pull = open_pull(false);
        let extra =
            PullExtra { mergeable: "MERGEABLE".into(), merge_state_status: "BLOCKED".into(), ..Default::default() };

        let blockers = compute(Inputs {
            pull: &pull,
            extra: Some(&extra),
            checks: &[],
            checks_loaded: true,
            threads: &[],
            branch_rules: None,
            update_rule: None,
            rulesets: None,
            commits: None,
        });

        assert!(blockers.reasons.is_empty());
    }
}
