//! Stacked pull requests and asynchronous merge tracking.

use std::{sync::Arc, time::Duration};

use github::{ApiError, Client, Method, models::PullRequest, stacks::MergeAsyncReply};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use store::{OutboxEntry, OutboxState, Store};

use crate::{Action, Edit, Inner, Priority, Want, wants};

/// Prefix for store pages holding active or recent async merge states.
pub const MERGE_STATE_PREFIX: &str = "merge-async:";

/// How long an async merge can be polled before Oxel forgets it.
const MAX_AGE_SECS: u64 = 24 * 3600;

/// Single-page lookup of open pull requests whose head branch is `base_branch` (for "Stack on #N").
/// Asking for at most 2 lets the caller reject ambiguous matches without fetching the whole repo.
pub fn parent_pull(repo: &str, base_branch: &str) -> Want {
    let owner = repo.split_once('/').map_or(repo, |(o, _)| o);
    Want::One(format!(
        "/repos/{repo}/pulls?state=open&head={}&per_page=2",
        wants::encode(&format!("{owner}:{base_branch}"))
    ))
}

/// Single-page lookup of open pull requests based on `base_branch` (for "Add to stack…").
pub fn pulls_on_base(repo: &str, base_branch: &str) -> Want {
    Want::One(format!("/repos/{repo}/pulls?state=open&base={}&per_page=100", wants::encode(base_branch)))
}

/// Stacks that include a given pull request (`GET /repos/{o}/{r}/stacks?pull_request=N`).
pub fn stacks_for(repo: &str, pull_request: u64) -> Want {
    Want::One(format!("/repos/{repo}/stacks?pull_request={pull_request}"))
}

/// Store page key for an async merge's state on a pull request. Never contains `#`.
pub fn merge_state_key(repo: &str, number: u64) -> String {
    format!("{MERGE_STATE_PREFIX}{repo}:{number}")
}

/// Changes to a pull request stack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum StackChange {
    /// Creates a stack from bottom to top: `POST /repos/{repo}/stacks`.
    Create { pull_requests: Vec<u64> },
    /// Adds pull requests from the current top upward: `POST /repos/{repo}/stacks/{stack}/add`.
    Add { stack: u64, pull_requests: Vec<u64> },
    /// Unstacks without closing any pull request: `POST /repos/{repo}/stacks/{stack}/unstack`.
    Unstack { stack: u64, pull_requests: Vec<u64> },
}

impl StackChange {
    pub(crate) fn send(&self, repo: &str, client: &Client) -> Result<(), ApiError> {
        match self {
            Self::Create { pull_requests } => client
                .write(Method::POST, &format!("/repos/{repo}/stacks"), Some(&json!({ "pull_requests": pull_requests })))
                .map(drop),
            Self::Add { stack, pull_requests } => client
                .write(
                    Method::POST,
                    &format!("/repos/{repo}/stacks/{stack}/add"),
                    Some(&json!({ "pull_requests": pull_requests })),
                )
                .map(drop),
            Self::Unstack { stack, .. } => {
                client.write(Method::POST, &format!("/repos/{repo}/stacks/{stack}/unstack"), None).map(drop)
            }
        }
    }

    pub(crate) fn touches(&self, repo: &str) -> Vec<Want> {
        let numbers = match self {
            Self::Create { pull_requests } | Self::Add { pull_requests, .. } | Self::Unstack { pull_requests, .. } => {
                pull_requests
            }
        };
        let mut out = vec![];
        for &n in numbers {
            out.push(wants::pull_extra(repo, n));
            out.push(wants::pull(repo, n));
            out.push(stacks_for(repo, n));
        }
        out
    }

    pub(crate) fn repeatable(&self) -> bool {
        false
    }

    pub(crate) fn fine_if_gone(&self) -> bool {
        matches!(self, Self::Unstack { .. })
    }
}

/// Persisted state of an asynchronous merge, stored as a JSON page under `merge-async:{repo}:{number}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeTrack {
    pub repo: String,
    pub number: u64,
    pub uuid: String,
    pub status: MergeTrackStatus,
    #[serde(default)]
    pub message: String,
    /// Open pull requests below this one in the stack, refreshed once merged.
    #[serde(default)]
    pub below: Vec<u64>,
    /// Unix timestamp (seconds) when tracking started.
    pub started_at: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeTrackStatus {
    Pending,
    Merged,
    Failed,
}

impl MergeTrack {
    pub fn load(store: &Store, account: u64, repo: &str, number: u64) -> Option<Self> {
        store.page_as::<Option<Self>>(account, &merge_state_key(repo, number)).ok().flatten().flatten()
    }
}

pub fn save_merge_track(store: &Store, account: u64, track: &MergeTrack) {
    if let Ok(body) = serde_json::to_string(track) {
        let _ = store.save_page(account, &merge_state_key(&track.repo, track.number), &body, None, None);
    }
}

pub fn clear_merge_track(store: &Store, account: u64, repo: &str, number: u64) {
    let _ = store.save_page(account, &merge_state_key(repo, number), "null", None, None);
}

fn merge_async_payload(method: &str, merge_action: &str, title: &str, message: &str, sha: &str, bypass: bool) -> Value {
    let mut body = json!({
        "merge_method": method,
        "merge_action": merge_action,
        "sha": sha,
    });
    if method != "rebase" {
        body["commit_title"] = json!(title);
        body["commit_message"] = json!(message);
    }
    if bypass {
        body["bypass_rules"] = json!(true);
    }
    body
}

impl Inner {
    pub(crate) fn merges_changed(&self) {
        self.state().merges_version += 1;
        self.wake.notify_all();
    }

    /// Sends an ordinary merge (with 5xx/timeout fallback to `merge-async`) or a stacked `merge-async`.
    pub(crate) fn send_merge(
        self: &Arc<Self>,
        client: &Client,
        entry: &OutboxEntry,
        action: &Action,
        unsure: &str,
    ) -> Duration {
        let (account, id) = (entry.account, entry.id);
        let Action::Edit { repo, number, edit } = action else { return Duration::ZERO };
        let number = *number;
        let wait = |pause| {
            let _ = self.store.set_outbox_state(account, id, OutboxState::Waiting);
            pause
        };
        match edit {
            Edit::Merge { method, title, message, sha, bypass } => {
                let mut merge = json!({ "merge_method": method, "sha": sha });
                if method != "rebase" {
                    merge["commit_title"] = json!(title);
                    merge["commit_message"] = json!(message);
                }
                let path = format!("/repos/{repo}/pulls/{number}/merge");
                match client.write(Method::PUT, &path, Some(&merge)) {
                    Ok(_) => {
                        clear_merge_track(&self.store, account, repo, number);
                        self.landed(client, entry, action, None);
                        self.config.pause
                    }
                    Err(ApiError::RateLimited { until }) => {
                        wait(Duration::from_secs(until.saturating_sub(store::now()).max(1)))
                    }
                    Err(e) if e.may_have_arrived() => {
                        // Uncertain outcome (timeout or 5xx): read the PR first before deciding.
                        match client.get::<PullRequest>(&format!("/repos/{repo}/pulls/{number}")) {
                            Ok(pr) if pr.merged || pr.merged_at.is_some() => {
                                // Already merged — never call merge-async.
                                clear_merge_track(&self.store, account, repo, number);
                                self.landed(client, entry, action, None);
                            }
                            Ok(pr) if !pr.is_open() => {
                                // Closed without merging: fail cleanly.
                                clear_merge_track(&self.store, account, repo, number);
                                let _ = self.store.fail(account, id, "This pull request was closed and not merged.");
                                self.refresh_pull(client, account, repo, number);
                            }
                            Ok(_) => {
                                // Still open: try merge-async once with the same sha, method, and bypass.
                                match self.start_merge_async(
                                    client,
                                    account,
                                    repo,
                                    number,
                                    method,
                                    "default",
                                    title,
                                    message,
                                    sha,
                                    &[],
                                    *bypass,
                                ) {
                                    Ok(()) => self.landed(client, entry, action, None),
                                    Err(e2) if e2.may_have_arrived() => {
                                        let _ = self.store.fail(account, id, unsure);
                                    }
                                    Err(e2) => {
                                        let _ = self.store.fail(account, id, &e2.to_string());
                                    }
                                }
                            }
                            Err(_) => {
                                let _ = self.store.fail(account, id, unsure);
                            }
                        }
                        self.config.pause
                    }
                    Err(e) if e.is_temporary() => wait(Duration::from_secs(10).min(self.config.poll_every)),
                    Err(e) => {
                        // Clear refusal (4xx): never try merge-async.
                        let _ = self.store.fail(account, id, &e.to_string());
                        for want in action.touches_in(account, &self.store) {
                            if self.store.page(account, &want.key()).is_ok_and(|p| p.is_some()) {
                                self.refetch(client, account, want, None);
                            }
                        }
                        if matches!(e, ApiError::ReadOnly) { Duration::ZERO } else { self.config.pause }
                    }
                }
            }
            Edit::MergeAsync { method, action: merge_action, title, message, sha, below, bypass } => {
                match self.start_merge_async(
                    client,
                    account,
                    repo,
                    number,
                    method,
                    merge_action,
                    title,
                    message,
                    sha,
                    below,
                    *bypass,
                ) {
                    Ok(()) => {
                        self.landed(client, entry, action, None);
                        self.config.pause
                    }
                    Err(ApiError::RateLimited { until }) => {
                        wait(Duration::from_secs(until.saturating_sub(store::now()).max(1)))
                    }
                    Err(e) if e.may_have_arrived() => {
                        let _ = self.store.fail(account, id, unsure);
                        self.config.pause
                    }
                    Err(e) if e.is_temporary() => wait(Duration::from_secs(10).min(self.config.poll_every)),
                    Err(e) => {
                        let _ = self.store.fail(account, id, &e.to_string());
                        for want in action.touches_in(account, &self.store) {
                            if self.store.page(account, &want.key()).is_ok_and(|p| p.is_some()) {
                                self.refetch(client, account, want, None);
                            }
                        }
                        if matches!(e, ApiError::ReadOnly) { Duration::ZERO } else { self.config.pause }
                    }
                }
            }
            _ => Duration::ZERO,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn start_merge_async(
        self: &Arc<Self>,
        client: &Client,
        account: u64,
        repo: &str,
        number: u64,
        method: &str,
        merge_action: &str,
        title: &str,
        message: &str,
        sha: &str,
        below: &[u64],
        bypass: bool,
    ) -> Result<(), ApiError> {
        let payload = merge_async_payload(method, merge_action, title, message, sha, bypass);
        let path = format!("/repos/{repo}/pulls/{number}/merge-async");
        let (status, raw) = client.write_or_conflict(Method::PUT, &path, Some(&payload))?;
        let reply: MergeAsyncReply = serde_json::from_str(&raw).unwrap_or_default();
        if status == 409 {
            let Some(uuid) = reply.details.uuid.filter(|u| !u.is_empty()) else {
                let msg = if reply.details.message.is_empty() {
                    serde_json::from_str::<Value>(&raw)
                        .ok()
                        .and_then(|v| v["message"].as_str().map(str::to_string))
                        .unwrap_or_else(|| "A merge is already in progress".into())
                } else {
                    reply.details.message
                };
                return Err(ApiError::Status { status: 409, message: msg });
            };
            let track = MergeTrack {
                repo: repo.to_string(),
                number,
                uuid,
                status: MergeTrackStatus::Pending,
                message: reply.details.message,
                below: below.to_vec(),
                started_at: store::now(),
            };
            save_merge_track(&self.store, account, &track);
            self.merges_changed();
            return Ok(());
        }
        let no_uuid = !matches!(reply.status.as_str(), "merged" | "enqueued" | "failed")
            && reply.details.uuid.as_deref().is_none_or(str::is_empty);
        if no_uuid {
            self.refresh_pull(client, account, repo, number);
            let merged = client
                .get::<PullRequest>(&format!("/repos/{repo}/pulls/{number}"))
                .ok()
                .is_some_and(|pr| pr.merged || pr.merged_at.is_some());
            let in_queue = self
                .store
                .page_as::<github::graph::PullExtraAnswer>(account, &wants::pull_extra(repo, number).key())
                .ok()
                .flatten()
                .and_then(|a| a.repository)
                .and_then(|r| r.pull_request)
                .is_some_and(|p| p.is_in_merge_queue);
            if !merged && !in_queue {
                return Err(ApiError::Status {
                    status: 0,
                    message: "GitHub took the merge, but gave no way to follow it. Reload to see what happened.".into(),
                });
            }
            return Ok(());
        }
        self.apply_merge_reply(client, account, repo, number, below, store::now(), reply);
        // Only a new merge wakes the follower. Its own answers must not, or it would never pause.
        self.merges_changed();
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_merge_reply(
        self: &Arc<Self>,
        client: &Client,
        account: u64,
        repo: &str,
        number: u64,
        below: &[u64],
        started_at: u64,
        reply: MergeAsyncReply,
    ) {
        let uuid = reply.details.uuid.unwrap_or_default();
        match reply.status.as_str() {
            "merged" => {
                let track = MergeTrack {
                    repo: repo.to_string(),
                    number,
                    uuid,
                    status: MergeTrackStatus::Merged,
                    message: reply.details.message,
                    below: below.to_vec(),
                    started_at,
                };
                save_merge_track(&self.store, account, &track);
                self.refresh_merged_stack(client, account, repo, number, below);
            }
            "enqueued" => {
                // `isInMergeQueue` on PullExtra already shows queue state; don't keep a stale track.
                self.refresh_pull(client, account, repo, number);
                clear_merge_track(&self.store, account, repo, number);
            }
            "failed" => {
                let message = if reply.details.message.is_empty() {
                    "GitHub couldn't merge this pull request".into()
                } else {
                    reply.details.message
                };
                let track = MergeTrack {
                    repo: repo.to_string(),
                    number,
                    uuid,
                    status: MergeTrackStatus::Failed,
                    message,
                    below: below.to_vec(),
                    started_at,
                };
                save_merge_track(&self.store, account, &track);
                self.refresh_pull(client, account, repo, number);
            }
            // "pending" or any unknown status: keep following if we have a uuid.
            _ => {
                if !uuid.is_empty() {
                    let track = MergeTrack {
                        repo: repo.to_string(),
                        number,
                        uuid,
                        status: MergeTrackStatus::Pending,
                        message: reply.details.message,
                        below: below.to_vec(),
                        started_at,
                    };
                    save_merge_track(&self.store, account, &track);
                }
            }
        }
    }

    fn refresh_pull(&self, client: &Client, account: u64, repo: &str, number: u64) {
        for want in [
            wants::pull(repo, number),
            wants::pull_extra(repo, number),
            wants::issue(repo, number),
            wants::timeline(repo, number),
        ] {
            self.outdate(account, &want);
            if self.store.page(account, &want.key()).is_ok_and(|p| p.is_some()) {
                self.refetch(client, account, want, None);
            }
        }
    }

    fn refresh_merged_stack(&self, client: &Client, account: u64, repo: &str, number: u64, below: &[u64]) {
        self.refresh_pull(client, account, repo, number);
        for &n in below {
            self.refresh_pull(client, account, repo, n);
        }
        // Refresh cached pull request lists for this account.
        if let Ok(pages) = self.store.pages_under(account, &format!("/repos/{repo}/pulls?")) {
            for saved in pages {
                let want = Want::One(saved.key);
                self.want(account, want, Priority::Background, 0);
            }
        }
    }

    /// Background thread that polls active async merges every 2s for a minute, then every 15s.
    pub(crate) fn follow_merges(self: &Arc<Self>) {
        loop {
            let seen = self.state().merges_version;
            let accounts = self.store.accounts().unwrap_or_default();
            let mut pending: Vec<(u64, MergeTrack)> = vec![];
            for acc in accounts {
                let Ok(pages) = self.store.pages_under(acc.id, MERGE_STATE_PREFIX) else { continue };
                for saved in pages {
                    if let Ok(Some(track)) = serde_json::from_str::<Option<MergeTrack>>(&saved.page.body)
                        && track.status == MergeTrackStatus::Pending
                        && !track.uuid.is_empty()
                    {
                        pending.push((acc.id, track));
                    }
                }
            }
            if pending.is_empty() {
                let stop = self.wait(None, |s| (s.stop || s.merges_version != seen).then_some(s.stop));
                if stop == Some(true) {
                    return;
                }
                continue;
            }
            let mut any_fast = false;
            for (account, track) in pending {
                if self.state().stop {
                    return;
                }
                let Some(client) = self.client(account) else { continue };
                let age = store::now().saturating_sub(track.started_at);
                if age >= MAX_AGE_SECS {
                    self.refresh_pull(&client, account, &track.repo, track.number);
                    clear_merge_track(&self.store, account, &track.repo, track.number);
                    continue;
                }
                let path = format!("/repos/{}/pulls/{}/merge-async/{}", track.repo, track.number, track.uuid);
                match client.get::<MergeAsyncReply>(&path) {
                    Ok(mut reply) => {
                        if reply.details.uuid.as_deref().is_none_or(str::is_empty) {
                            reply.details.uuid = Some(track.uuid.clone());
                        }
                        let still_pending = !matches!(reply.status.as_str(), "merged" | "enqueued" | "failed");
                        if still_pending && age < 60 {
                            any_fast = true;
                        }
                        self.apply_merge_reply(
                            &client,
                            account,
                            &track.repo,
                            track.number,
                            &track.below,
                            track.started_at,
                            reply,
                        );
                    }
                    Err(ApiError::NotFound) => {
                        self.refresh_pull(&client, account, &track.repo, track.number);
                        clear_merge_track(&self.store, account, &track.repo, track.number);
                    }
                    // Offline or server error: keep waiting, don't call it failed.
                    Err(_) => {
                        if age < 60 {
                            any_fast = true;
                        }
                    }
                }
            }
            let fast = Duration::from_secs(2).min(self.config.poll_every);
            let slow = Duration::from_secs(15).min(self.config.poll_every);
            let pause = if any_fast { fast } else { slow };
            let stop = self.wait(Some(pause), |s| (s.stop || s.merges_version != seen).then_some(s.stop));
            if stop == Some(true) {
                return;
            }
        }
    }
}
