//! What can't be taken back in a repository's settings: another name or owner, who sees it, putting
//! it away and deleting it.
//!
//! None of this goes through the outbox. It is sent once, while the person looks at the dialog, and
//! never repeated: a transfer that waits for a connection until next week would surprise everybody.

use std::{thread, time::Duration};

use github::{ApiError, Client, Method, models::Repository};
use serde_json::json;

use crate::{Engine, code::encode_path};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fate {
    Rename { to: String },
    Transfer { owner: String },
    Show { public: bool },
    Archive { on: bool },
    RenameDefaultBranch { from: String, to: String },
    Delete,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// It's done. Holds what the repository is called now, if it's still there.
    Done(Option<String>),
    /// The new owner has to accept first.
    Asked,
    Refused(String),
    /// No answer came, so nobody knows whether it was done.
    Unknown,
}

/// How long to look for a repository at its new owner. GitHub moves it in the background.
const LOOKS: [u64; 4] = [500, 1000, 2000, 3000];

fn failed(error: ApiError) -> Outcome {
    match error {
        // GitHub took it, but what it said makes no sense.
        ApiError::Offline(_) | ApiError::Decode(_) => Outcome::Unknown,
        ApiError::Status { status, .. } if status >= 500 => Outcome::Unknown,
        other => Outcome::Refused(other.to_string()),
    }
}

impl Fate {
    fn send(&self, client: &Client, repo: &str) -> Result<Outcome, ApiError> {
        let at = format!("/repos/{repo}");
        let patch = |body| client.write(Method::PATCH, &at, Some(&body));
        let same = || Outcome::Done(Some(repo.to_string()));
        match self {
            Self::Rename { to } => {
                let answer: Repository = serde_json::from_str(&patch(json!({ "name": to }))?)?;
                Ok(Outcome::Done(Some(answer.full_name)))
            }
            Self::Show { public } => {
                patch(json!({ "visibility": if *public { "public" } else { "private" } }))?;
                Ok(same())
            }
            Self::Archive { on } => {
                patch(json!({ "archived": on }))?;
                Ok(same())
            }
            Self::RenameDefaultBranch { from, to } => {
                let path = format!("{at}/branches/{}/rename", encode_path(from));
                client.write(Method::POST, &path, Some(&json!({ "new_name": to })))?;
                Ok(same())
            }
            Self::Delete => {
                client.write(Method::DELETE, &at, None)?;
                Ok(Outcome::Done(None))
            }
            Self::Transfer { owner } => {
                let body = json!({ "new_owner": owner });
                let was: Repository =
                    serde_json::from_str(&client.write(Method::POST, &format!("{at}/transfer"), Some(&body))?)?;
                let there = format!("{owner}/{}", was.name);
                for pause in LOOKS {
                    thread::sleep(Duration::from_millis(pause));
                    // The same repository, not another one of that name.
                    if let Ok(now) = client.get::<Repository>(&format!("/repos/{there}"))
                        && now.id == was.id
                        && now.full_name.eq_ignore_ascii_case(&there)
                    {
                        return Ok(Outcome::Done(Some(now.full_name)));
                    }
                }
                Ok(Outcome::Asked)
            }
        }
    }
}

impl Engine {
    /// Does it now, once, and says how it went. What is saved follows the repository.
    pub fn decide(&self, account: u64, repo: &str, fate: Fate) -> async_channel::Receiver<Outcome> {
        let (tx, rx) = async_channel::bounded(1);
        let repo = repo.to_string();
        self.spawn(move |inner| {
            let Some(client) = inner.client(account) else {
                let _ = tx.try_send(Outcome::Refused(ApiError::SignedOut.to_string()));
                return;
            };
            let outcome = fate.send(&client, &repo).unwrap_or_else(failed);
            let _still = inner.hold_pages();
            let _ = match &outcome {
                Outcome::Done(Some(now)) if *now != repo => inner.store.rename_repo(&repo, now),
                Outcome::Done(None) => inner.store.forget_repo(&repo),
                _ => Ok(()),
            };
            let _ = tx.try_send(outcome);
        });
        rx
    }
}
