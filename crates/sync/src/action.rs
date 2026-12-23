//! Changes the user makes. They show at once, are sent one at a time, and are undone if
//! GitHub refuses them.

use std::{sync::Arc, time::Duration};

use github::{ApiError, Client, Method};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use store::{OutboxEntry, OutboxState, Store};

use crate::{Engine, Inner, Want, wants};

/// GitHub asks for at least a second between changes.
const PAUSE: Duration = Duration::from_secs(1);

const UNSURE: &str = "The connection broke while sending, so this may already be on GitHub. Check before trying again";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Action {
    MarkRead {
        thread: String,
    },
    MarkDone {
        thread: String,
    },
    Unsubscribe {
        thread: String,
    },
    /// Something on an issue or pull request.
    Edit {
        repo: String,
        number: u64,
        edit: Edit,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edit {
    Comment {
        body: String,
    },
    ChangeComment {
        on: Remark,
        body: String,
    },
    DeleteComment {
        on: Remark,
    },
    /// Answers the review thread that starts with comment `to`.
    Reply {
        to: u64,
        body: String,
    },
    Review {
        verdict: Verdict,
        body: String,
        commit: String,
        comments: Vec<LineComment>,
    },
    /// Closes or reopens. The reason is `completed` or `not_planned`, for issues.
    State {
        open: bool,
        reason: Option<String>,
    },
    Title {
        title: String,
    },
    /// `sha` is the commit the user saw, so nothing newer gets merged by accident.
    Merge {
        method: String,
        title: String,
        message: String,
        sha: String,
    },
    Resolve {
        thread: String,
        resolved: bool,
    },
    Viewed {
        pull: String,
        path: String,
        viewed: bool,
    },
    Draft {
        pull: String,
        draft: bool,
    },
    /// Merge once everything passes. `None` turns it off.
    AutoMerge {
        pull: String,
        method: Option<String>,
    },
    React {
        on: Remark,
        content: String,
    },
}

/// Something with text and reactions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Remark {
    /// The issue or pull request itself.
    Description,
    Comment(u64),
    ReviewComment(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Verdict {
    Comment,
    Approve,
    RequestChanges,
}

/// A comment on lines of a diff, sent as part of a review.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineComment {
    pub path: String,
    pub line: u32,
    /// `RIGHT` for the new version, `LEFT` for the old one.
    pub side: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub start_line: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub start_side: Option<String>,
    pub body: String,
}

impl Edit {
    fn send(&self, repo: &str, number: u64, client: &Client) -> Result<(), ApiError> {
        let issue = format!("/repos/{repo}/issues/{number}");
        let pull = format!("/repos/{repo}/pulls/{number}");
        let at = |on: &Remark| match on {
            Remark::Description => issue.clone(),
            Remark::Comment(id) => format!("/repos/{repo}/issues/comments/{id}"),
            Remark::ReviewComment(id) => format!("/repos/{repo}/pulls/comments/{id}"),
        };
        let rest = |method, path: &str, body: Value| client.write(method, path, Some(&body)).map(drop);
        let graph = |mutation: &str, input: &str, variables: Value| {
            let query = format!("mutation($input: {input}!) {{ {mutation}(input: $input) {{ clientMutationId }} }}");
            client.graphql::<Value>(&query, json!({ "input": variables })).map(drop)
        };
        match self {
            Self::Comment { body } => rest(Method::POST, &format!("{issue}/comments"), json!({ "body": body })),
            Self::ChangeComment { on, body } => rest(Method::PATCH, &at(on), json!({ "body": body })),
            Self::DeleteComment { on } => client.write(Method::DELETE, &at(on), None).map(drop),
            Self::Reply { to, body } => {
                rest(Method::POST, &format!("{pull}/comments/{to}/replies"), json!({ "body": body }))
            }
            Self::Review { verdict, body, commit, comments } => rest(
                Method::POST,
                &format!("{pull}/reviews"),
                json!({ "event": verdict, "body": body, "commit_id": commit, "comments": comments }),
            ),
            Self::State { open, reason } => {
                let mut change = json!({ "state": if *open { "open" } else { "closed" } });
                if let Some(reason) = reason {
                    change["state_reason"] = json!(reason);
                }
                rest(Method::PATCH, &issue, change)
            }
            Self::Title { title } => rest(Method::PATCH, &issue, json!({ "title": title })),
            Self::Merge { method, title, message, sha } => {
                let mut merge = json!({ "merge_method": method, "sha": sha });
                // A rebase has no commit of its own.
                if method != "rebase" {
                    merge["commit_title"] = json!(title);
                    merge["commit_message"] = json!(message);
                }
                rest(Method::PUT, &format!("{pull}/merge"), merge)
            }
            Self::Resolve { thread, resolved: true } => {
                graph("resolveReviewThread", "ResolveReviewThreadInput", json!({ "threadId": thread }))
            }
            Self::Resolve { thread, resolved: false } => {
                graph("unresolveReviewThread", "UnresolveReviewThreadInput", json!({ "threadId": thread }))
            }
            Self::Viewed { pull, path, viewed } => {
                let input = json!({ "pullRequestId": pull, "path": path });
                match viewed {
                    true => graph("markFileAsViewed", "MarkFileAsViewedInput", input),
                    false => graph("unmarkFileAsViewed", "UnmarkFileAsViewedInput", input),
                }
            }
            Self::Draft { pull, draft } => {
                let input = json!({ "pullRequestId": pull });
                match draft {
                    true => graph("convertPullRequestToDraft", "ConvertPullRequestToDraftInput", input),
                    false => graph("markPullRequestReadyForReview", "MarkPullRequestReadyForReviewInput", input),
                }
            }
            Self::AutoMerge { pull, method: Some(method) } => graph(
                "enablePullRequestAutoMerge",
                "EnablePullRequestAutoMergeInput",
                json!({ "pullRequestId": pull, "mergeMethod": method }),
            ),
            Self::AutoMerge { pull, method: None } => graph(
                "disablePullRequestAutoMerge",
                "DisablePullRequestAutoMergeInput",
                json!({ "pullRequestId": pull }),
            ),
            Self::React { on, content } => {
                rest(Method::POST, &format!("{}/reactions", at(on)), json!({ "content": content }))
            }
        }
    }

    /// Saved answers that are out of date once this is done.
    fn touches(&self, repo: &str, number: u64) -> Vec<Want> {
        let (pull, issue) = (wants::pull(repo, number), wants::issue(repo, number));
        let (timeline, extra) = (wants::timeline(repo, number), wants::pull_extra(repo, number));
        let lines = wants::review_comments(repo, number);
        match self {
            Self::Comment { .. } => vec![timeline],
            Self::ChangeComment { on, .. } | Self::DeleteComment { on } | Self::React { on, .. } => match on {
                Remark::Description => vec![pull, issue],
                Remark::Comment(_) => vec![timeline],
                Remark::ReviewComment(_) => vec![lines],
            },
            Self::Reply { .. } => vec![lines, timeline],
            Self::Review { .. } => vec![lines, extra, pull, timeline],
            Self::Resolve { .. } | Self::Viewed { .. } => vec![extra],
            Self::State { .. }
            | Self::Title { .. }
            | Self::Merge { .. }
            | Self::Draft { .. }
            | Self::AutoMerge { .. } => vec![extra, pull, issue, timeline],
        }
    }
}

impl Action {
    pub fn edit(repo: impl Into<String>, number: u64, edit: Edit) -> Self {
        Self::Edit { repo: repo.into(), number, edit }
    }

    /// Shows the change before GitHub has heard of it. Pages of issues and pull requests
    /// draw waiting edits themselves, on top of what is saved.
    fn apply(&self, account: u64, store: &Store) -> store::Result<()> {
        match self {
            Self::MarkRead { thread } => store.set_unread(account, thread, false),
            Self::MarkDone { thread } => store.set_archived(account, thread, true),
            Self::Unsubscribe { .. } | Self::Edit { .. } => Ok(()),
        }
    }

    fn undo(&self, account: u64, store: &Store) -> store::Result<()> {
        match self {
            Self::MarkRead { thread } => store.set_unread(account, thread, true),
            Self::MarkDone { thread } => store.set_archived(account, thread, false),
            Self::Unsubscribe { .. } | Self::Edit { .. } => Ok(()),
        }
    }

    fn send(&self, client: &Client) -> Result<(), ApiError> {
        let thread = |method, thread: &str, rest: &str, body: Option<&Value>| {
            client.write(method, &format!("/notifications/threads/{thread}{rest}"), body).map(drop)
        };
        match self {
            Self::MarkRead { thread: id } => thread(Method::PATCH, id, "", None),
            Self::MarkDone { thread: id } => thread(Method::DELETE, id, "", None),
            Self::Unsubscribe { thread: id } => {
                thread(Method::PUT, id, "/subscription", Some(&json!({ "ignored": true })))
            }
            Self::Edit { repo, number, edit } => edit.send(repo, *number, client),
        }
    }

    /// Sending it twice does the same as sending it once.
    fn repeatable(&self) -> bool {
        !matches!(self, Self::Edit { edit: Edit::Comment { .. } | Edit::Reply { .. } | Edit::Review { .. }, .. })
    }

    /// "Not found" means there is nothing left to do.
    fn fine_if_gone(&self) -> bool {
        !matches!(self, Self::Edit { .. }) || matches!(self, Self::Edit { edit: Edit::DeleteComment { .. }, .. })
    }
}

impl Engine {
    /// Makes a change: visible now, sent as soon as possible.
    pub fn act(&self, account: u64, action: Action) -> store::Result<()> {
        action.apply(account, &self.inner.store)?;
        self.inner.store.queue(account, &serde_json::to_string(&action)?)?;
        self.inner.outbox_changed();
        Ok(())
    }

    pub fn retry(&self, entry: &OutboxEntry) -> store::Result<()> {
        if let Ok(action) = serde_json::from_str::<Action>(&entry.action) {
            action.apply(entry.account, &self.inner.store)?;
        }
        self.inner.store.set_outbox_state(entry.account, entry.id, OutboxState::Waiting)?;
        self.inner.outbox_changed();
        Ok(())
    }

    pub fn discard(&self, entry: &OutboxEntry) -> store::Result<()> {
        self.inner.store.unqueue(entry.account, entry.id)
    }
}

impl Inner {
    /// An answer from before a change was sent would bring the old state back.
    pub(crate) fn reapply_waiting(&self, account: u64) -> store::Result<()> {
        for entry in self.store.outbox(Some(account))?.iter().filter(|e| e.state != OutboxState::Failed) {
            if let Ok(action) = serde_json::from_str::<Action>(&entry.action) {
                action.apply(account, &self.store)?;
            }
        }
        Ok(())
    }

    pub(crate) fn send_outbox(self: &Arc<Self>) {
        // Oxel stopped in the middle of these.
        for entry in self.store.outbox(None).unwrap_or_default() {
            if entry.state == OutboxState::Sending {
                let _ = self.store.fail(entry.account, entry.id, UNSURE);
            }
        }
        loop {
            // Read before looking, so a change queued in between isn't missed.
            let seen = self.state().outbox_version;
            let entries = self.store.outbox(None).unwrap_or_default();
            let next = entries.into_iter().find(|e| e.state == OutboxState::Waiting);
            let stop = match next {
                Some(entry) => {
                    let pause = self.send_one(&entry);
                    self.wait(Some(pause), |s| s.stop.then_some(())).is_some()
                }
                None => self.wait(None, |s| (s.stop || s.outbox_version != seen).then_some(s.stop)) == Some(true),
            };
            if stop {
                return;
            }
        }
    }

    fn outbox_changed(&self) {
        self.state().outbox_version += 1;
        self.wake.notify_all();
    }

    /// Returns how long to wait before the next one.
    fn send_one(self: &Arc<Self>, entry: &OutboxEntry) -> Duration {
        let (account, id) = (entry.account, entry.id);
        let Ok(action) = serde_json::from_str::<Action>(&entry.action) else {
            let _ = self.store.fail(account, id, "This change was saved by a newer version of Oxel");
            return Duration::ZERO;
        };
        let Some(client) = self.client(account) else {
            let _ = self.store.fail(account, id, &ApiError::SignedOut.to_string());
            return Duration::ZERO;
        };
        // Written down first: if Oxel stops now, it must not send this again by itself.
        if !action.repeatable() && self.store.set_outbox_state(account, id, OutboxState::Sending).is_err() {
            return PAUSE;
        }
        let wait = |pause| {
            if !action.repeatable() {
                let _ = self.store.set_outbox_state(account, id, OutboxState::Waiting);
            }
            pause
        };
        match action.send(&client) {
            Err(e) if !(matches!(e, ApiError::NotFound) && action.fine_if_gone()) => match e {
                ApiError::RateLimited { until } => wait(Duration::from_secs(until.saturating_sub(store::now()).max(1))),
                e if e.may_have_arrived() && !action.repeatable() => {
                    let _ = self.store.fail(account, id, UNSURE);
                    PAUSE
                }
                e if e.is_temporary() => wait(Duration::from_secs(10).min(self.config.poll_every)),
                e => {
                    let _ = action.undo(account, &self.store);
                    let _ = self.store.fail(account, id, &e.to_string());
                    PAUSE
                }
            },
            _ => {
                // Fetch the new state before forgetting the change, or it would flicker.
                if let Action::Edit { repo, number, edit } = &action {
                    for want in edit.touches(repo, *number) {
                        if self.store.page(account, &want.key()).is_ok_and(|p| p.is_some()) {
                            self.refetch(&client, account, want);
                        }
                    }
                }
                let _ = self.store.unqueue(account, id);
                PAUSE
            }
        }
    }
}
