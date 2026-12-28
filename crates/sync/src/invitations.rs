//! Invitations to repositories and organizations.
//!
//! An answer to one can't be taken back, so it doesn't go through the outbox. It is sent once, while
//! the person looks, and never repeated: what was sent is written down first. Without a clear answer,
//! also after a restart, GitHub's list says what became of it, and only then may it be answered again.

use std::{collections::HashMap, sync::Arc, thread, time::Duration};

use github::{ApiError, Client, Method, models::User};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{Engine, Inner, Want, code::encode_path};

pub fn to_repos() -> Want {
    Want::Rest("/user/repository_invitations?per_page=100".into())
}

pub fn to_orgs() -> Want {
    Want::Rest("/user/memberships/orgs?state=pending&per_page=100".into())
}

/// As GitHub lists it. Without `Default` for the number: an answer to number 0 makes no sense.
#[derive(Debug, Clone, Deserialize)]
pub struct ToRepo {
    pub id: u64,
    pub repository: InvitedRepo,
    #[serde(default)]
    pub inviter: Option<User>,
    /// `read`, `write`, `admin`, `triage` or `maintain`.
    #[serde(default)]
    pub permissions: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub expired: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct InvitedRepo {
    pub full_name: String,
    #[serde(default)]
    pub private: bool,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub owner: Option<User>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ToOrg {
    #[serde(default)]
    pub state: String,
    /// `member` or `admin`.
    #[serde(default)]
    pub role: String,
    pub organization: InvitingOrg,
}

#[derive(Debug, Clone, Deserialize)]
pub struct InvitingOrg {
    pub login: String,
    #[serde(default)]
    pub avatar_url: String,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Answer {
    AcceptRepo(u64),
    DeclineRepo(u64),
    /// GitHub has no request to decline one.
    AcceptOrg(String),
}

/// What became of an answer. Kept until GitHub's list has settled it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sent {
    /// Sent, and no clear answer yet. It must not be sent again.
    Unsure,
    Done,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Refused(String),
    /// No answer came, and GitHub's list couldn't be read either.
    Unknown,
    /// No answer came, and the invitation is still there.
    NotDone,
    /// It was answered before, or is being answered.
    Already,
}

const LIST: usize = 100;

impl Answer {
    /// What the invitation is called in the cache. Accepting and declining share it.
    pub fn invitation(&self) -> String {
        match self {
            Self::AcceptRepo(id) | Self::DeclineRepo(id) => format!("repo:{id}"),
            Self::AcceptOrg(org) => format!("org:{}", org.to_lowercase()),
        }
    }

    fn send(&self, client: &Client) -> Result<(), ApiError> {
        let repo = |id: &u64| format!("/user/repository_invitations/{id}");
        match self {
            Self::AcceptRepo(id) => client.write(Method::PATCH, &repo(id), None),
            Self::DeclineRepo(id) => client.write(Method::DELETE, &repo(id), None),
            Self::AcceptOrg(org) => {
                let path = format!("/user/memberships/orgs/{}", encode_path(org));
                client.write(Method::PATCH, &path, Some(&json!({ "state": "active" })))
            }
        }
        .map(|_| ())
    }
}

fn key(account: u64, invitation: &str) -> String {
    format!("invitation:{account}:{invitation}")
}

/// Whether GitHub may have done it although it didn't say so.
fn unclear(error: &ApiError) -> bool {
    match error {
        ApiError::Offline(_) | ApiError::Decode(_) => true,
        ApiError::Status { status, .. } => *status >= 500,
        _ => false,
    }
}

/// Whether the invitation still waits for an answer. `None` if the list doesn't say.
fn still_there(client: &Client, invitation: &str) -> Option<bool> {
    let (found, all) = match invitation.split_once(':')? {
        ("repo", id) => {
            let list: Vec<ToRepo> = client.get(&to_repos().key()).ok()?;
            (list.iter().any(|i| i.id.to_string() == id), list.len() < LIST)
        }
        (_, org) => {
            let list: Vec<ToOrg> = client.get(&to_orgs().key()).ok()?;
            (list.iter().any(|i| i.organization.login.eq_ignore_ascii_case(org)), list.len() < LIST)
        }
    };
    (found || all).then_some(found)
}

impl Inner {
    fn answer(&self, account: u64, answer: &Answer) -> Outcome {
        let invitation = answer.invitation();
        let at = key(account, &invitation);
        let Some(client) = self.client(account) else { return Outcome::Refused(ApiError::SignedOut.to_string()) };
        if client.is_read_only() {
            return Outcome::Refused(ApiError::ReadOnly.to_string());
        }
        // Written down first: if Oxel stops now, it must not send this again.
        match self.store.setting::<Sent>(&at) {
            Ok(None) => {}
            Ok(Some(_)) => return Outcome::Already,
            Err(e) => return Outcome::Refused(e.to_string()),
        }
        if let Err(e) = self.store.set_setting(&at, &Sent::Unsure) {
            return Outcome::Refused(e.to_string());
        }
        match answer.send(&client) {
            Ok(()) => {
                let _ = self.store.set_setting(&at, &Sent::Done);
                Outcome::Done
            }
            Err(e) if unclear(&e) => {
                thread::sleep(Duration::from_millis(500));
                self.settle(account, &client, &invitation)
            }
            Err(e) => {
                let _ = self.store.forget_setting(&at);
                Outcome::Refused(e.to_string())
            }
        }
    }

    /// Asks GitHub's list what became of an answer.
    fn settle(&self, account: u64, client: &Client, invitation: &str) -> Outcome {
        let at = key(account, invitation);
        match still_there(client, invitation) {
            None => Outcome::Unknown,
            Some(true) => {
                let _ = self.store.forget_setting(&at);
                Outcome::NotDone
            }
            Some(false) => {
                let _ = self.store.set_setting(&at, &Sent::Done);
                Outcome::Done
            }
        }
    }

    /// Runs `work` for an invitation that nothing else works on.
    fn with_invitation(&self, account: u64, invitation: &str, work: impl FnOnce() -> Outcome) -> Outcome {
        let id = (account, invitation.to_string());
        if !self.state().answering.insert(id.clone()) {
            return Outcome::Already;
        }
        let outcome = work();
        self.state().answering.remove(&id);
        outcome
    }

    fn renew_invitations(self: &Arc<Self>, account: u64) {
        self.renew(account, to_repos());
        self.renew(account, to_orgs());
    }
}

impl Engine {
    /// Answers an invitation now, once, and says how it went.
    pub fn answer_invitation(&self, account: u64, answer: Answer) -> async_channel::Receiver<Outcome> {
        let (tx, rx) = async_channel::bounded(1);
        self.spawn(move |inner| {
            let outcome = inner.with_invitation(account, &answer.invitation(), || inner.answer(account, &answer));
            inner.renew_invitations(account);
            let _ = tx.try_send(outcome);
        });
        rx
    }

    /// What was sent for each invitation, by `Answer::invitation`.
    pub fn answered_invitations(&self, account: u64) -> HashMap<String, Sent> {
        let prefix = key(account, "");
        let saved = self.inner.store.settings_starting_with(&prefix).unwrap_or_default();
        saved
            .into_iter()
            .filter_map(|(at, sent)| {
                // One that can't be read was sent too.
                Some((at.strip_prefix(&prefix)?.to_string(), serde_json::from_str(&sent).unwrap_or(Sent::Unsure)))
            })
            .collect()
    }

    /// Finds out what became of answers without a clear reply. Sends nothing. Says when it's done.
    pub fn settle_invitations(&self, account: u64) -> async_channel::Receiver<()> {
        let (tx, rx) = async_channel::bounded(1);
        let mut unsure = self.answered_invitations(account);
        unsure.retain(|_, sent| *sent == Sent::Unsure);
        if !unsure.is_empty() {
            self.spawn(move |inner| {
                // Right after the start the account may not be connected yet.
                for _ in 0..50 {
                    if inner.client(account).is_some() || inner.state().stop {
                        break;
                    }
                    thread::sleep(Duration::from_millis(200));
                }
                if let Some(client) = inner.client(account) {
                    for invitation in unsure.keys() {
                        if inner.state().stop {
                            return;
                        }
                        inner.with_invitation(account, invitation, || {
                            // It may have been settled since.
                            match inner.store.setting::<Sent>(&key(account, invitation)) {
                                Ok(Some(Sent::Unsure)) => inner.settle(account, &client, invitation),
                                _ => Outcome::Already,
                            }
                        });
                    }
                    inner.renew_invitations(account);
                }
                let _ = tx.try_send(());
            });
        }
        rx
    }

    /// An organization can invite again under the same name. GitHub's list, read after the answer, says so.
    pub fn forget_old_answers(&self, account: u64, orgs: &[ToOrg]) {
        for (invitation, sent) in self.answered_invitations(account) {
            let gone = |org: &str| !orgs.iter().any(|o| o.organization.login.eq_ignore_ascii_case(org));
            if sent == Sent::Done && invitation.strip_prefix("org:").is_some_and(gone) {
                let _ = self.inner.store.forget_setting(&key(account, &invitation));
            }
        }
    }
}
