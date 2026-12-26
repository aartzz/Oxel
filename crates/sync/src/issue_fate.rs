//! What can't be taken back about an issue: deleting it, and moving it to another repository.
//!
//! Both are written down before they go out, and go out once. Without a clear answer nobody sends
//! them again: the page says that it isn't known, and the person looks on github.com.

use std::time::Duration;

use github::{
    ApiError, Client,
    models::{Issue, Repository},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use store::{OutboxEntry, OutboxState, Store};

use crate::{Action, Created, Edit, Engine, Inner, action::PAUSE, patch::Pages, wants};

/// What an entry says when no clear answer came.
pub const UNKNOWN: &str = "No clear answer came from GitHub, so it isn't known whether this was done";

/// `id` is the issue's in GraphQL, from when the person was asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueFate {
    Delete { id: String },
    Transfer { id: String, to: String, to_id: String },
}

/// Why an issue isn't where it was. `to` is its new place, or nothing if it was deleted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Left {
    pub id: String,
    pub to: Option<Created>,
}

#[derive(Debug)]
enum Answer {
    Done(Option<Created>),
    Refused(String),
    Unknown,
}

fn key(repo: &str, number: u64) -> String {
    format!("left:{}#{number}", repo.to_lowercase())
}

/// Whether Oxel deleted this issue or moved it away.
pub fn left(store: &Store, repo: &str, number: u64) -> Option<Left> {
    store.setting(&key(repo, number)).ok().flatten()
}

/// What a saved entry wants to do to an issue, if it is one of these.
pub fn of(entry: &OutboxEntry) -> Option<(String, u64, IssueFate)> {
    match serde_json::from_str(&entry.action).ok()? {
        Action::Edit { repo, number, edit: Edit::Fate(fate) } => Some((repo, number, fate)),
        _ => None,
    }
}

/// What to say about an entry that Oxel finds when it starts. None of them is sent.
pub(crate) fn found_at_start(entry: &OutboxEntry) -> Option<&'static str> {
    of(entry)?;
    match entry.state {
        OutboxState::Sending => Some(UNKNOWN),
        OutboxState::Waiting => Some("Oxel ended before this was sent, so nothing happened"),
        OutboxState::Held | OutboxState::Failed => None,
    }
}

impl IssueFate {
    fn id(&self) -> &str {
        match self {
            Self::Delete { id } | Self::Transfer { id, .. } => id,
        }
    }

    fn send(&self, client: &Client) -> Answer {
        let (name, query, input) = match self {
            Self::Delete { id } => (
                "deleteIssue",
                "mutation($input: DeleteIssueInput!) { deleteIssue(input: $input) { clientMutationId } }",
                json!({ "issueId": id }),
            ),
            Self::Transfer { id, to_id, .. } => (
                "transferIssue",
                "mutation($input: TransferIssueInput!) { transferIssue(input: $input) \
                 { issue { number repository { nameWithOwner } } } }",
                json!({ "issueId": id, "repositoryId": to_id, "createLabelsIfMissing": true }),
            ),
        };
        let (data, error) = match client.graphql_partial(query, json!({ "input": input })) {
            Ok(answer) => answer,
            Err(e) if e.may_have_arrived() || matches!(e, ApiError::Decode(_)) => return Answer::Unknown,
            Err(e) => return Answer::Refused(e.to_string()),
        };
        let done = &data[name];
        match (self, error) {
            (Self::Delete { .. }, _) if done.is_object() => Answer::Done(None),
            (Self::Transfer { .. }, _) if done.is_object() => {
                let issue = &done["issue"];
                match (issue["repository"]["nameWithOwner"].as_str(), issue["number"].as_u64()) {
                    (Some(repo), Some(number)) => {
                        Answer::Done(Some(Created { number, repo: repo.into(), is_pr: false }))
                    }
                    _ => Answer::Unknown,
                }
            }
            // GitHub's words for running out of time, which says nothing about the change.
            (_, Some(e)) if e.to_string().to_lowercase().contains("something went wrong") => Answer::Unknown,
            (_, Some(e)) => Answer::Refused(e.to_string()),
            (_, None) => Answer::Unknown,
        }
    }
}

impl Engine {
    /// Deletes an issue or moves it, once. `None` if that is on its way or done already.
    pub fn decide_issue(&self, account: u64, repo: &str, number: u64, fate: IssueFate) -> Option<u64> {
        let store = &self.inner.store;
        if left(store, repo, number).is_some_and(|left| left.id == fate.id()) {
            return None;
        }
        let before: Vec<_> =
            store.outbox(None).ok()?.into_iter().filter(|entry| is_about(entry, repo, number)).collect();
        if before.iter().any(|entry| entry.state != OutboxState::Failed) {
            return None;
        }
        for entry in before {
            let _ = store.unqueue(entry.account, entry.id);
        }
        self.create(account, Action::edit(repo, number, Edit::Fate(fate))).ok()
    }
}

fn is_about(entry: &OutboxEntry, repo: &str, number: u64) -> bool {
    of(entry).is_some_and(|(there, n, _)| n == number && there.eq_ignore_ascii_case(repo))
}

impl Inner {
    /// Sends it and writes down how it went. The entry never goes back to waiting.
    pub(crate) fn send_fate(
        &self,
        client: &Client,
        entry: &OutboxEntry,
        (repo, number): (&str, u64),
        fate: &IssueFate,
    ) -> Duration {
        let (account, id) = (entry.account, entry.id);
        match fate.send(client) {
            Answer::Done(to) => {
                let left = Left { id: fate.id().into(), to };
                let _ = self.store.set_setting(&key(repo, number), &left);
                let _ = self.forget_issue(account, repo, number, fate.id());
                let _ = self.store.unqueue(account, id);
            }
            Answer::Refused(why) => drop(self.store.fail(account, id, &why)),
            Answer::Unknown => drop(self.store.fail(account, id, UNKNOWN)),
        }
        PAUSE
    }

    /// Notices that somebody moved an issue. GitHub then answers with the one in the new place.
    /// Runs before the answer is saved, so whoever hears of that finds the new address.
    pub(crate) fn follow_issue(&self, client: &Client, account: u64, path: &str, body: &str) {
        let mut parts = path.trim_start_matches('/').split('/');
        let (Some("repos"), Some(owner), Some(name), Some("issues"), Some(number), None) =
            (parts.next(), parts.next(), parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return;
        };
        let (repo, Ok(number)) = (format!("{owner}/{name}"), number.parse::<u64>()) else { return };
        let Ok(issue) = serde_json::from_str::<Issue>(body) else { return };
        let Some(there) = issue.repo_full_name().filter(|there| !there.eq_ignore_ascii_case(&repo)) else { return };
        // The same happens to every issue of a repository with a new name, which is no move.
        let Ok(now) = client.get::<Repository>(&format!("/repos/{repo}")) else { return };
        if now.full_name.eq_ignore_ascii_case(there) || issue.node_id.is_empty() {
            return;
        }
        let before = self.store.page_as::<Issue>(account, &wants::issue(&repo, number).key()).ok().flatten();
        if let Some(before) = before.filter(|before| !before.node_id.is_empty()) {
            let _ = self.forget_issue(account, &repo, number, &before.node_id);
        }
        let to = Created { number: issue.number, repo: there.into(), is_pr: false };
        let _ = self.store.set_setting(&key(&repo, number), &Left { id: issue.node_id.clone(), to: Some(to) });
    }

    /// Takes an issue out of what is saved, and out of every saved list.
    fn forget_issue(&self, account: u64, repo: &str, number: u64, id: &str) -> store::Result<()> {
        let graph = [wants::issue_extra(repo, number).key(), wants::issue_fields(repo, number).key()];
        self.store.forget_issue(repo, number, &graph)?;
        let mut pages = Pages::saved(account, &self.store);
        let others = |list: &mut Vec<Value>| {
            let before = list.len();
            list.retain(|issue| issue["node_id"] != id);
            before - list.len()
        };
        pages.patch_only("/search/issues?", id, |doc| {
            let gone = doc["items"].as_array_mut().map_or(0, others);
            if let Some(count) = doc["total_count"].as_u64() {
                doc["total_count"] = json!(count.saturating_sub(gone as u64));
            }
        })?;
        pages.patch_only(&format!("/repos/{repo}/issues"), id, |doc| {
            doc.as_array_mut().map(others);
        })
    }
}
