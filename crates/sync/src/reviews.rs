//! The review being written, which github.com and Oxel share. GitHub allows one for each pull request and person.

use std::collections::HashMap;

use github::{
    Method,
    http::{ApiError, Client},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use store::{OutboxState, Store};

use crate::{Action, Edit, LineComment, Verdict, patch::Pages, wants};

const STATE: &str = "query PendingReview($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) { pullRequest(number: $number) {
    id headRefOid reviews(states: PENDING, first: 1) { nodes { id comments { totalCount } } }
  } }
}";

/// Why a comment on lines of an older commit wasn't sent.
pub const MOVED: &str = "there are new commits, so this line may be another one now";
pub const NO_LINE: &str = "GitHub can't find this line in the changes";

/// Shows that a review doesn't count any more.
pub(crate) fn dismissed(pages: &mut Pages, repo: &str, number: u64, review: u64) -> store::Result<()> {
    // A long timeline has more pages than one.
    pages.patch_under(&wants::timeline(repo, number).key(), |_, doc| {
        for event in doc.as_array_mut().into_iter().flatten() {
            if event["event"] == "reviewed" && event["id"] == review {
                event["state"] = json!("dismissed");
            }
        }
    })?;
    pages.patch(&wants::pull_extra(repo, number), |doc| {
        let pull = &mut doc["repository"]["pullRequest"];
        for list in ["latestReviews", "latestOpinionatedReviews"] {
            for known in pull[list]["nodes"].as_array_mut().into_iter().flatten() {
                if known["databaseId"] == review {
                    known["state"] = json!("DISMISSED");
                }
            }
        }
        // `null` means that no review is needed, and stays.
        let decision = pull["reviewDecision"].as_str().unwrap_or_default().to_string();
        let mut left = pull["latestOpinionatedReviews"]["nodes"].as_array().into_iter().flatten();
        if !decision.is_empty() && !left.any(|known| known["state"] == decision) {
            pull["reviewDecision"] = json!("REVIEW_REQUIRED");
        }
    })
}

pub(crate) fn dismiss(client: &Client, review: &str, message: &str) -> Result<(), ApiError> {
    let change = json!({ "message": message, "event": "DISMISS" });
    let refused = match client.write(Method::PUT, &format!("{review}/dismissals"), Some(&change)) {
        Ok(_) => return Ok(()),
        Err(error) => error,
    };
    // Somebody was faster, or the answer to the first try got lost.
    let gone = matches!(refused, ApiError::Status { status: 422, .. })
        && client
            .get::<Value>(review)
            .is_ok_and(|review| review["state"].as_str().is_some_and(|state| state.eq_ignore_ascii_case("dismissed")));
    if gone { Ok(()) } else { Err(refused) }
}

/// What a waiting comment is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PendingOn {
    /// Its text is in the change itself.
    Lines(LineComment),
    File(String),
    /// A thread, by its id and its first comment.
    Thread {
        id: String,
        root: u64,
    },
}

/// A change to the review that isn't submitted yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PendingChange {
    /// Starts the review if there is none. `key` stands for the comment until GitHub names it, and
    /// `review` is the one that the page knew.
    Add {
        key: String,
        review: String,
        commit: String,
        on: PendingOn,
        body: String,
    },
    Change {
        id: String,
        body: String,
    },
    Remove {
        id: String,
    },
    /// `count` is how many comments the page showed. With more, somebody would lose or publish them unseen.
    Cancel {
        count: u64,
    },
    Submit {
        verdict: Verdict,
        body: String,
        commit: String,
        count: u64,
    },
}

fn names_key(repo: &str, number: u64) -> String {
    format!("pending_names:{repo}#{number}")
}

/// GitHub's ids of comments that Oxel made, by the key they had before.
pub fn names(store: &Store, repo: &str, number: u64) -> HashMap<String, String> {
    store.setting(&names_key(repo, number)).ok().flatten().unwrap_or_default()
}

fn restarted_key(repo: &str, number: u64) -> String {
    format!("pending_restarted:{repo}#{number}")
}

/// The review that the user was writing ended on github.com, and waiting comments started another.
pub fn restarted(store: &Store, repo: &str, number: u64) -> bool {
    store.setting(&restarted_key(repo, number)).ok().flatten().unwrap_or(false)
}

fn refuse(message: impl Into<String>) -> ApiError {
    ApiError::Status { status: 0, message: message.into() }
}

/// Nothing is written by then that a second try would write again, so a broken connection only means waiting.
fn harmless(e: ApiError) -> ApiError {
    if e.may_have_arrived() { ApiError::RateLimited { until: store::now() + 5 } } else { e }
}

impl PendingChange {
    pub(crate) fn repeatable(&self) -> bool {
        !matches!(self, Self::Add { .. } | Self::Submit { .. })
    }

    pub(crate) fn fine_if_gone(&self) -> bool {
        matches!(self, Self::Remove { .. } | Self::Cancel { .. })
    }

    /// Changes or takes back a comment that GitHub doesn't have, where it waits. Otherwise a refused comment would
    /// keep its old text, with the new one apart from it. Returns the comment's place in the outbox.
    pub(crate) fn settle_unsent(&self, account: u64, store: &Store) -> Option<i64> {
        let (Self::Change { id, .. } | Self::Remove { id }) = self else { return None };
        if !id.starts_with("local:") {
            return None;
        }
        store.outbox(Some(account)).ok()?.into_iter().find_map(|entry| {
            let mut action: Action = serde_json::from_str(&entry.action).ok()?;
            let Action::Edit { edit: Edit::Pending(Self::Add { key, body, .. }), .. } = &mut action else {
                return None;
            };
            if key != id {
                return None;
            }
            let new = match self {
                Self::Change { body: new, .. } => {
                    *body = new.clone();
                    Some(serde_json::to_string(&action).ok()?)
                }
                _ => None,
            };
            store.replace_unsent(&entry, new.as_deref()).ok()?.then_some(entry.id)
        })
    }

    pub(crate) fn apply(&self, pages: &mut Pages, repo: &str, number: u64) -> store::Result<()> {
        let names = names(pages.store, repo, number);
        let real = |id: &str| names.get(id).cloned().unwrap_or_else(|| id.to_string());
        pages.patch(&wants::pull_extra(repo, number), |doc| {
            let Some(pull) = doc.pointer_mut("/repository/pullRequest").filter(|p| p.is_object()) else { return };
            let reviews = &mut pull["pending"]["nodes"];
            if !reviews.is_array() {
                *reviews = json!([]);
            }
            let Some(reviews) = reviews.as_array_mut() else { return };
            if matches!(self, Self::Cancel { .. } | Self::Submit { .. }) {
                reviews.clear();
                return;
            }
            if reviews.is_empty() {
                if !matches!(self, Self::Add { .. }) {
                    return;
                }
                reviews.push(json!({ "id": "", "comments": { "totalCount": 0, "nodes": [] } }));
            }
            let comments = &mut reviews[0]["comments"];
            let total = comments["totalCount"].as_u64().unwrap_or_default();
            let Some(list) = comments["nodes"].as_array_mut() else { return };
            let is = |c: &Value, id: &str| c["id"].as_str().is_some_and(|c| c == id || c == real(id));
            let mut now = total;
            match self {
                Self::Add { key, commit, on, body, .. } => {
                    if list.iter().any(|c| is(c, key)) {
                        return;
                    }
                    let mut new = json!({ "id": key, "body": body, "originalCommit": { "oid": commit } });
                    match on {
                        PendingOn::Lines(at) => {
                            new["path"] = json!(at.path);
                            new["line"] = json!(at.line);
                            new["originalLine"] = json!(at.line);
                            new["startLine"] = json!(at.start_line);
                            new["side"] = json!(at.side);
                        }
                        PendingOn::File(path) => {
                            new["path"] = json!(path);
                            new["subjectType"] = json!("FILE");
                        }
                        PendingOn::Thread { root, .. } => new["replyTo"] = json!({ "databaseId": root }),
                    }
                    list.push(new);
                    now += 1;
                }
                Self::Change { id, body } => {
                    for c in list.iter_mut().filter(|c| is(c, id)) {
                        c["body"] = json!(body);
                        c["bodyHTML"] = Value::Null;
                    }
                }
                Self::Remove { id } => {
                    let before = list.len();
                    list.retain(|c| !is(c, id));
                    now = now.saturating_sub((before - list.len()) as u64);
                }
                Self::Cancel { .. } | Self::Submit { .. } => {}
            }
            comments["totalCount"] = json!(now);
        })
    }

    pub(crate) fn send(
        &self,
        account: u64,
        store: &Store,
        repo: &str,
        number: u64,
        client: &Client,
    ) -> Result<(), ApiError> {
        let run = |mutation: &str, input: &str, answer: &str, variables: Value| {
            let query = format!("mutation($input: {input}!) {{ {mutation}(input: $input) {{ {answer} }} }}");
            client.graphql::<Value>(&query, json!({ "input": variables })).map(|mut a| a[mutation].take())
        };
        let id_of = |id: &String| match id.strip_prefix("local:") {
            Some(_) => names(store, repo, number).get(id).cloned(),
            None => Some(id.clone()),
        };
        match self {
            // The comment was on its way when the user changed it, and GitHub refused it.
            Self::Change { id, .. } | Self::Remove { id }
                if id_of(id).is_none() && self.settle_unsent(account, store).is_some() =>
            {
                return Ok(());
            }
            Self::Change { id, body } => {
                let id = id_of(id).ok_or_else(|| refuse("the comment itself wasn't sent"))?;
                let input = json!({ "pullRequestReviewCommentId": id, "body": body });
                let (name, kind) = ("updatePullRequestReviewComment", "UpdatePullRequestReviewCommentInput");
                return run(name, kind, "clientMutationId", input).map(drop);
            }
            Self::Remove { id } => {
                let Some(id) = id_of(id) else { return Ok(()) };
                let (name, kind) = ("deletePullRequestReviewComment", "DeletePullRequestReviewCommentInput");
                return run(name, kind, "clientMutationId", json!({ "id": id })).map(drop);
            }
            _ => {}
        }
        let (owner, name) = repo.split_once('/').unwrap_or((repo, ""));
        let variables = json!({ "owner": owner, "name": name, "number": number });
        let mut state = client.graphql::<Value>(STATE, variables).map_err(harmless)?;
        let pull = state["repository"]["pullRequest"].take();
        let pending = &pull["reviews"]["nodes"][0];
        let there = pending["id"].as_str();
        let unseen = |count: u64| pending["comments"]["totalCount"].as_u64().unwrap_or_default() > count;
        let forget = || {
            let _ = store.set_setting(&names_key(repo, number), &HashMap::<String, String>::new());
            let _ = store.set_setting(&restarted_key(repo, number), &false);
        };
        let cancel = |id: &str| {
            let input = json!({ "pullRequestReviewId": id });
            run("deletePullRequestReview", "DeletePullRequestReviewInput", "clientMutationId", input).map(drop)
        };
        let start = |commit: &str, more: Value| {
            let mut input = json!({ "pullRequestId": pull["id"], "commitOID": commit });
            for (key, value) in more.as_object().into_iter().flatten() {
                input[key] = value.clone();
            }
            run("addPullRequestReview", "AddPullRequestReviewInput", "pullRequestReview { id }", input)
        };
        match self {
            Self::Add { key, review, commit, on, body } => {
                if matches!(on, PendingOn::Lines(_)) && pull["headRefOid"].as_str() != Some(commit) {
                    return Err(refuse(MOVED));
                }
                let (to, new) = match there {
                    Some(id) => (id.to_string(), false),
                    None => {
                        let made = start(commit, Value::Null).map_err(harmless)?;
                        let id = made["pullRequestReview"]["id"].as_str().ok_or_else(|| refuse("no review started"))?;
                        (id.to_string(), true)
                    }
                };
                let (name, kind, answer, input) = match on {
                    PendingOn::Thread { id, .. } => (
                        "addPullRequestReviewThreadReply",
                        "AddPullRequestReviewThreadReplyInput",
                        "comment { id }",
                        json!({ "pullRequestReviewId": to, "pullRequestReviewThreadId": id, "body": body }),
                    ),
                    on => {
                        let mut input = json!({ "pullRequestReviewId": to, "body": body });
                        if let PendingOn::Lines(at) = on {
                            input["path"] = json!(at.path);
                            input["line"] = json!(at.line);
                            input["side"] = json!(at.side);
                            if let Some(start) = at.start_line {
                                input["startLine"] = json!(start);
                                input["startSide"] = json!(at.start_side.as_ref().unwrap_or(&at.side));
                            }
                        } else if let PendingOn::File(path) = on {
                            input["path"] = json!(path);
                            input["subjectType"] = json!("FILE");
                        }
                        let answer = "thread { comments(first: 1) { nodes { id } } }";
                        ("addPullRequestReviewThread", "AddPullRequestReviewThreadInput", answer, input)
                    }
                };
                // For a line outside the changes GitHub answers without an error, and without a thread.
                let added = run(name, kind, answer, input).and_then(|a| {
                    let id = a["comment"]["id"].as_str().or(a["thread"]["comments"]["nodes"][0]["id"].as_str());
                    id.map(str::to_string).ok_or_else(|| refuse(NO_LINE))
                });
                match added {
                    Ok(id) => {
                        let mut names = names(store, repo, number);
                        names.insert(key.clone(), id);
                        let _ = store.set_setting(&names_key(repo, number), &names);
                        if new && !review.is_empty() {
                            let _ = store.set_setting(&restarted_key(repo, number), &true);
                        }
                        Ok(())
                    }
                    Err(e) => {
                        // Nobody asked for an empty review.
                        if new && !e.may_have_arrived() {
                            let _ = cancel(&to);
                        }
                        Err(e)
                    }
                }
            }
            Self::Cancel { count } => {
                if unseen(*count) {
                    return Err(refuse("the review has more comments on github.com than Oxel showed"));
                }
                there.map_or(Ok(()), cancel)?;
                forget();
                Ok(())
            }
            Self::Submit { verdict, body, commit, count } => {
                let unsent = store.outbox(Some(account)).unwrap_or_default().into_iter().any(|e| {
                    let action = serde_json::from_str::<Action>(&e.action);
                    e.state == OutboxState::Failed
                        && matches!(action, Ok(Action::Edit { repo: r, number: n, edit: Edit::Pending(
                            Self::Add { .. } | Self::Change { .. }) }) if r == repo && n == number)
                });
                if unsent {
                    return Err(refuse("a comment of this review wasn't sent. Send or discard it first"));
                }
                if unseen(*count) {
                    return Err(refuse("the review has more comments on github.com than Oxel showed"));
                }
                if *verdict == Verdict::Approve && pull["headRefOid"].as_str() != Some(commit) {
                    return Err(refuse("there are new commits that you haven't seen"));
                }
                match there {
                    Some(id) => {
                        let input = json!({ "pullRequestReviewId": id, "event": verdict, "body": body });
                        let (name, kind) = ("submitPullRequestReview", "SubmitPullRequestReviewInput");
                        run(name, kind, "clientMutationId", input)?;
                    }
                    None if *count > 0 => return Err(refuse("the review was submitted or cancelled on github.com")),
                    None => drop(start(commit, json!({ "event": verdict, "body": body }))?),
                }
                forget();
                Ok(())
            }
            Self::Change { .. } | Self::Remove { .. } => Ok(()),
        }
    }
}
