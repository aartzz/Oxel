//! Making a sub-issue of a task list item, once.
//!
//! One request makes the issue and ties it to its parent. Before it goes out, the item's text is
//! written down. From then on Oxel only looks whether that issue is there, and never asks for a
//! second one: not after a restart, not after an answer that was lost.

use std::{sync::Arc, time::Duration};

use github::{ApiError, Client};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use store::{OutboxEntry, OutboxState, Store};

use crate::{Action, Created, Edit, Engine, Inner, action::PAUSE};

/// What an entry says when no clear answer came.
pub const UNKNOWN: &str = "No clear answer came from GitHub, so it isn't known whether the sub-issue was made. \
                           Oxel only looks for it from now on, and won't make a second one";

const LOOK: &str = "query($owner: String!, $name: String!, $number: Int!) { repository(owner: $owner, name: $name) \
                    { id issue(number: $number) { id subIssues(last: 100) \
                    { nodes { title number repository { nameWithOwner } } } } } }";
const CREATE: &str = "mutation($input: CreateIssueInput!) { createIssue(input: $input) \
                      { issue { number repository { nameWithOwner } } } }";

/// An item that was sent. Without `created` nobody knows yet what became of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Sent {
    title: String,
    created: Option<Created>,
}

/// What came of asking for a sub-issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Conversion {
    Queued,
    OnItsWay,
    /// It was made before.
    Done(Created),
}

enum Answer {
    Done(Created),
    /// Nothing was made, and it may be sent later.
    Later(Duration),
    Refused(String),
    Unknown,
}

struct Parent {
    repo_id: String,
    id: String,
    /// The sub-issue with the item's text, made here, elsewhere, or by hand.
    child: Option<Created>,
}

fn key(repo: &str, number: u64) -> String {
    format!("task-issues:{}#{number}", repo.to_lowercase())
}

fn all_sent(store: &Store, repo: &str, number: u64) -> store::Result<Vec<Sent>> {
    Ok(store.setting(&key(repo, number))?.unwrap_or_default())
}

fn sent(store: &Store, repo: &str, number: u64, title: &str) -> store::Result<Option<Sent>> {
    Ok(all_sent(store, repo, number)?.into_iter().find(|sent| sent.title == title))
}

/// Replaces what is written down about an item. `None` forgets it.
fn note(store: &Store, (repo, number): (&str, u64), title: &str, now: Option<Sent>) -> store::Result<()> {
    let mut all = all_sent(store, repo, number)?;
    all.retain(|sent| sent.title != title);
    all.extend(now);
    store.set_setting(&key(repo, number), &all)
}

/// The issue and the text of the item, if a saved entry is one of these.
pub fn of(entry: &OutboxEntry) -> Option<(String, u64, String)> {
    match serde_json::from_str(&entry.action).ok()? {
        Action::Edit { repo, number, edit: Edit::Task { title } } => Some((repo, number, title)),
        _ => None,
    }
}

fn created(issue: &Value) -> Option<Created> {
    let repo = issue["repository"]["nameWithOwner"].as_str()?.to_string();
    Some(Created { number: issue["number"].as_u64()?, repo, is_pr: false })
}

fn look(client: &Client, repo: &str, number: u64, title: &str) -> Result<Parent, ApiError> {
    let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
    let data: Value = client.graphql(LOOK, json!({ "owner": owner, "name": name, "number": number }))?;
    let repository = &data["repository"];
    let issue = &repository["issue"];
    let (Some(repo_id), Some(id)) = (repository["id"].as_str(), issue["id"].as_str()) else {
        return Err(ApiError::NotFound);
    };
    let children = issue["subIssues"]["nodes"].as_array().into_iter().flatten();
    let child = children.filter(|child| child["title"].as_str().is_some_and(|t| t.trim() == title)).find_map(created);
    Ok(Parent { repo_id: repo_id.into(), id: id.into(), child })
}

/// How long to wait after an error that says that nothing was done, if trying again can help.
fn later(e: &ApiError) -> Option<Duration> {
    match e {
        ApiError::RateLimited { until } => Some(Duration::from_secs(until.saturating_sub(store::now()).max(1))),
        e if e.is_temporary() => Some(Duration::from_secs(10)),
        _ => None,
    }
}

fn convert(store: &Store, client: &Client, at: (&str, u64), title: &str) -> Answer {
    let (repo, number) = at;
    let Ok(before) = sent(store, repo, number, title) else {
        return Answer::Refused("Oxel couldn't read its own notes, so nothing was sent".into());
    };
    if let Some(Sent { created: Some(created), .. }) = before {
        return Answer::Done(created);
    }
    // Looking changes nothing, so it can be tried as often as it takes.
    let parent = match look(client, repo, number, title) {
        Ok(Parent { child: Some(child), .. }) => return Answer::Done(child),
        Ok(parent) => parent,
        Err(e) => return later(&e).map_or_else(|| Answer::Refused(e.to_string()), Answer::Later),
    };
    if before.is_some() {
        return Answer::Unknown;
    }
    if note(store, at, title, Some(Sent { title: title.into(), created: None })).is_err() {
        return Answer::Refused("Oxel couldn't write down what it sends, so nothing was sent".into());
    }
    let input = json!({ "repositoryId": parent.repo_id, "title": title, "parentIssueId": parent.id });
    let nothing_made = |e: ApiError| {
        let _ = note(store, at, title, None);
        later(&e).map_or_else(|| Answer::Refused(e.to_string()), Answer::Later)
    };
    match client.graphql_partial(CREATE, json!({ "input": input })) {
        Ok((data, error)) => match (created(&data["createIssue"]["issue"]), error) {
            (Some(created), _) => return Answer::Done(created),
            // GitHub's words for running out of time, which says nothing about the change.
            (None, Some(e)) if !e.to_string().to_lowercase().contains("something went wrong") => {
                return nothing_made(e);
            }
            _ => {}
        },
        Err(e) if e.may_have_arrived() || matches!(e, ApiError::Decode(_)) => {}
        Err(e) => return nothing_made(e),
    }
    match look(client, repo, number, title) {
        Ok(Parent { child: Some(child), .. }) => Answer::Done(child),
        _ => Answer::Unknown,
    }
}

impl Engine {
    /// Makes a sub-issue of an item with this text, unless that was done or is on its way.
    pub fn convert_task(&self, account: u64, repo: &str, number: u64, title: &str) -> store::Result<Conversion> {
        let (store, title) = (&self.inner.store, title.trim());
        // The outbox first: an entry leaves it only after its issue is written down.
        let mut mine = store.outbox(None)?;
        mine.retain(|e| of(e).is_some_and(|(r, n, t)| n == number && r.eq_ignore_ascii_case(repo) && t == title));
        if mine.iter().any(|entry| entry.state != OutboxState::Failed) {
            return Ok(Conversion::OnItsWay);
        }
        for entry in mine {
            store.unqueue(entry.account, entry.id)?;
        }
        if let Some(Sent { created: Some(created), .. }) = sent(store, repo, number, title)? {
            return Ok(Conversion::Done(created));
        }
        self.create(account, Action::edit(repo, number, Edit::Task { title: title.into() }))?;
        Ok(Conversion::Queued)
    }
}

impl Inner {
    pub(crate) fn send_task(
        self: &Arc<Self>,
        client: &Client,
        entry: &OutboxEntry,
        action: &Action,
        (at, title): ((&str, u64), &str),
    ) -> Duration {
        let (account, id) = (entry.account, entry.id);
        match convert(&self.store, client, at, title) {
            Answer::Done(created) => {
                let done = Sent { title: title.into(), created: Some(created) };
                let _ = note(&self.store, at, title, Some(done));
                self.landed(client, entry, action, None);
            }
            Answer::Later(pause) => {
                let _ = self.store.set_outbox_state(account, id, OutboxState::Waiting);
                return pause;
            }
            Answer::Refused(why) => drop(self.store.fail(account, id, &why)),
            Answer::Unknown => drop(self.store.fail(account, id, UNKNOWN)),
        }
        PAUSE
    }
}
