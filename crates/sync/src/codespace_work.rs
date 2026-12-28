//! Making codespaces, starting and stopping them, and what else changes one.
//!
//! A running codespace costs money, so none of this goes through the outbox. It is sent once, while
//! the person looks at the dialog, and never repeated. Before a new one is asked for, that is written
//! down. If no clear answer comes, or Oxel ends, the note stays and holds back a second one for the
//! same repository, until the first shows up or the person says that it isn't there.

use std::{sync::PoisonError, time::Duration};

use github::{
    ApiError, Client, Method,
    codespaces::{Codespace, Defaults, Devcontainer, Export, Machine},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use store::Store;

use crate::{Engine, Inner, codespaces, wants::encode};

/// What a person chose for a new codespace.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewCodespace {
    pub repo: String,
    /// For a pull request GitHub takes its branch.
    pub pull: Option<u64>,
    pub branch: Option<String>,
    pub machine: String,
    pub devcontainer: Option<String>,
    /// Without one GitHub picks the nearest.
    pub location: Option<String>,
    /// After how long without use it stops.
    pub idle_minutes: u32,
}

/// A codespace that was asked for, without a clear answer so far.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    pub repo: String,
    /// In Unix seconds.
    pub when: u64,
    /// The codespaces there were before, to tell a new one from them.
    before: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Making {
    Done(Box<Codespace>),
    Refused(String),
    /// Nobody knows whether this one, or one asked for before, was made. Nothing more is sent.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Work {
    Start,
    Stop,
    Rename(String),
    /// Counts from the next start.
    Machine(String),
    /// `seen` is the unsaved work that the person was shown.
    Delete {
        seen: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Refused(String),
    Unknown,
    /// There is unsaved work that the person wasn't shown, so nothing was deleted.
    Unsaved(Vec<String>),
}

impl From<ApiError> for Outcome {
    fn from(error: ApiError) -> Self {
        if unclear(&error) { Self::Unknown } else { Self::Refused(error.to_string()) }
    }
}

fn unclear(error: &ApiError) -> bool {
    error.may_have_arrived() || matches!(error, ApiError::Decode(_))
}

fn key(account: u64) -> String {
    format!("asked-codespaces:{account}")
}

fn path(name: &str) -> String {
    format!("/user/codespaces/{}", encode(name))
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

impl Asked {
    fn is(&self, one: &Codespace) -> bool {
        same(&one.repository.full_name, &self.repo) && !self.before.contains(&one.id)
    }
}

/// What was asked for and hasn't shown up in the saved list.
pub fn asked(store: &Store, account: u64) -> Vec<Asked> {
    let mut all: Vec<Asked> = store.setting(&key(account)).ok().flatten().unwrap_or_default();
    if !all.is_empty() {
        let list = codespaces::saved(store, account).unwrap_or_default();
        all.retain(|asked| !list.iter().any(|one| asked.is(one)));
    }
    all
}

impl NewCodespace {
    fn request(&self) -> (String, Value) {
        let mut body = json!({ "machine": self.machine, "idle_timeout_minutes": self.idle_minutes });
        let mut add = |name: &str, value: &Option<String>| {
            if let Some(value) = value {
                body[name] = value.as_str().into();
            }
        };
        add("devcontainer_path", &self.devcontainer);
        add("location", &self.location);
        match self.pull {
            Some(number) => (format!("/repos/{}/pulls/{number}/codespaces", self.repo), body),
            None => {
                add("ref", &self.branch);
                (format!("/repos/{}/codespaces", self.repo), body)
            }
        }
    }
}

/// Every codespace of the account, from GitHub and not from the cache.
fn all(client: &Client) -> Result<Vec<Codespace>, ApiError> {
    #[derive(Deserialize)]
    struct List {
        codespaces: Vec<Codespace>,
    }
    client.get::<List>("/user/codespaces?per_page=100").map(|list| list.codespaces)
}

/// What there is to choose from for a new codespace.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Choices {
    /// The smallest first.
    pub machines: Vec<Machine>,
    pub devcontainers: Vec<Devcontainer>,
    pub defaults: Defaults,
}

fn choices(client: &Client, repo: &str, branch: Option<&str>) -> Result<Choices, ApiError> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Answer {
        machines: Vec<Machine>,
        devcontainers: Vec<Devcontainer>,
    }
    let at = branch.map(|branch| format!("?ref={}", encode(branch))).unwrap_or_default();
    // Says first of all whether this person may make one here, and who pays.
    let defaults = client.get(&format!("/repos/{repo}/codespaces/new{at}"))?;
    let mut machines = client.get::<Answer>(&format!("/repos/{repo}/codespaces/machines{at}"))?.machines;
    machines.sort_by_key(|machine| (machine.cpus, machine.memory_in_bytes));
    let devcontainers = match client.get::<Answer>(&format!("/repos/{repo}/codespaces/devcontainers{at}")) {
        Ok(answer) => answer.devcontainers,
        Err(ApiError::NotFound) => vec![],
        Err(e) => return Err(e),
    };
    Ok(Choices { machines, devcontainers, defaults })
}

impl Work {
    fn send(&self, client: &Client, name: &str) -> Outcome {
        let path = path(name);
        let change = |body| client.write(Method::PATCH, &path, Some(&body));
        let answer = match self {
            Self::Start => client.write(Method::POST, &format!("{path}/start"), None),
            Self::Stop => client.write(Method::POST, &format!("{path}/stop"), None),
            Self::Rename(name) => change(json!({ "display_name": name })),
            Self::Machine(machine) => change(json!({ "machine": machine })),
            Self::Delete { seen } => {
                // What was shown may be old, and somebody may have worked in it since.
                let now = match client.get::<Codespace>(&path) {
                    Ok(one) => one.unsaved(),
                    Err(e) => return Outcome::Refused(e.to_string()),
                };
                if now.iter().any(|work| !seen.contains(work)) {
                    return Outcome::Unsaved(now);
                }
                client.write(Method::DELETE, &path, None)
            }
        };
        answer.map_or_else(Into::into, |_| Outcome::Done)
    }
}

impl Inner {
    fn note_asked(&self, account: u64, change: impl FnOnce(&mut Vec<Asked>)) -> store::Result<()> {
        // Two at once would lose one of them.
        let _pages = self.pages.lock().unwrap_or_else(PoisonError::into_inner);
        let mut all = asked(&self.store, account);
        change(&mut all);
        self.store.set_setting(&key(account), &all)
    }

    fn make_codespace(&self, client: &Client, account: u64, new: &NewCodespace) -> Making {
        // Only looks, so if this fails, nothing was asked for.
        let before = match all(client) {
            Ok(list) => list,
            Err(e) => return Making::Refused(e.to_string()),
        };
        let mine = Asked {
            repo: new.repo.clone(),
            when: github::auth::now(),
            before: before.iter().map(|one| one.id).collect(),
        };
        let mut waits = false;
        let noted = self.note_asked(account, |asked| {
            asked.retain(|old| !before.iter().any(|one| old.is(one)));
            waits = asked.iter().any(|old| same(&old.repo, &new.repo));
            if !waits {
                asked.push(mine.clone());
            }
        });
        if waits {
            return Making::Unknown;
        }
        if noted.is_err() {
            return Making::Refused("Oxel couldn't write down what it sends, so nothing was sent".into());
        }
        let (path, body) = new.request();
        let answer = client.write(Method::POST, &path, Some(&body));
        let made = match answer.map(|text| serde_json::from_str::<Codespace>(&text)) {
            Ok(Ok(one)) if !one.name.is_empty() => Some(one),
            Err(e) if !unclear(&e) => {
                let _ = self.note_asked(account, |asked| asked.retain(|old| *old != mine));
                return Making::Refused(e.to_string());
            }
            // No clear answer. Looking for it is all that may happen now.
            _ => all(client).ok().and_then(|list| list.into_iter().find(|one| mine.is(one))),
        };
        let Some(made) = made else { return Making::Unknown };
        let _ = self.note_asked(account, |asked| asked.retain(|old| *old != mine));
        Making::Done(Box::new(made))
    }
}

impl Engine {
    /// Asked anew each time: a saved answer could promise what the organization forbids by now.
    pub fn codespace_choices(
        &self,
        account: u64,
        repo: String,
        branch: Option<String>,
    ) -> async_channel::Receiver<Result<Choices, String>> {
        self.ask_codespaces(account, move |client| choices(client, &repo, branch.as_deref()))
    }

    /// The machines that one can change to, the smallest first.
    pub fn codespace_machines(
        &self,
        account: u64,
        name: &str,
    ) -> async_channel::Receiver<Result<Vec<Machine>, String>> {
        #[derive(Deserialize)]
        struct Answer {
            machines: Vec<Machine>,
        }
        let path = format!("{}/machines", path(name));
        self.ask_codespaces(account, move |client| {
            let mut machines = client.get::<Answer>(&path)?.machines;
            machines.sort_by_key(|machine| (machine.cpus, machine.memory_in_bytes));
            Ok(machines)
        })
    }

    fn ask_codespaces<T: Send + 'static>(
        &self,
        account: u64,
        ask: impl FnOnce(&Client) -> Result<T, ApiError> + Send + 'static,
    ) -> async_channel::Receiver<Result<T, String>> {
        let (tx, rx) = async_channel::bounded(1);
        self.spawn(move |inner| {
            let answer = inner.client(account).ok_or(ApiError::SignedOut).and_then(|client| ask(&client));
            let _ = tx.try_send(answer.map_err(|e| e.to_string()));
        });
        rx
    }

    /// Asks for a new codespace, once.
    pub fn make_codespace(&self, account: u64, new: NewCodespace) -> async_channel::Receiver<Making> {
        let (tx, rx) = async_channel::bounded(1);
        self.spawn(move |inner| {
            let made = match inner.client(account) {
                Some(client) => inner.make_codespace(&client, account, &new),
                None => Making::Refused(ApiError::SignedOut.to_string()),
            };
            inner.renew(account, codespaces::list());
            let _ = tx.try_send(made);
        });
        rx
    }

    /// The person looked and it isn't there, so another one may be made.
    pub fn forget_asked_codespace(&self, account: u64, gone: &Asked) -> store::Result<()> {
        self.inner.note_asked(account, |all| all.retain(|asked| asked != gone))
    }

    /// Does it now, once, and says how it went.
    pub fn work_on_codespace(&self, account: u64, name: &str, work: Work) -> async_channel::Receiver<Outcome> {
        let (tx, rx) = async_channel::bounded(1);
        let name = name.to_string();
        self.spawn(move |inner| {
            let outcome = match inner.client(account) {
                Some(client) => work.send(&client, &name),
                None => Outcome::Refused(ApiError::SignedOut.to_string()),
            };
            inner.renew(account, codespaces::list());
            let _ = tx.try_send(outcome);
        });
        rx
    }

    /// Puts the unsaved work on a branch of its own, and says which. That takes GitHub a while, so
    /// this looks every `pause` until it's done or nobody listens any more.
    pub fn export_codespace(
        &self,
        account: u64,
        name: &str,
        pause: Duration,
    ) -> async_channel::Receiver<Result<Export, String>> {
        let (tx, rx) = async_channel::bounded(1);
        let path = format!("{}/exports", path(name));
        self.spawn(move |inner| {
            let Some(client) = inner.client(account) else {
                let _ = tx.try_send(Err(ApiError::SignedOut.to_string()));
                return;
            };
            let mut answer = client.write(Method::POST, &path, None).map(|_| None);
            inner.renew(account, codespaces::list());
            for _ in 0..LOOKS {
                if !matches!(answer, Ok(None)) || tx.is_closed() || inner.state().stop {
                    break;
                }
                if inner.wait(Some(pause), |s| s.stop.then_some(())).is_some() {
                    return;
                }
                answer = match client.get::<Export>(&format!("{path}/latest")) {
                    Ok(export) => Ok(matches!(export.state.as_deref(), Some("succeeded" | "failed")).then_some(export)),
                    Err(e) if e.is_temporary() => Ok(None),
                    Err(e) => Err(e),
                };
            }
            inner.renew(account, codespaces::list());
            let _ = tx.try_send(match answer {
                Ok(Some(export)) if export.state.as_deref() == Some("succeeded") => Ok(export),
                Ok(Some(_)) => Err("GitHub couldn't export the changes".into()),
                Ok(None) => Err("GitHub is still at it. Look at the repository's branches in a while".into()),
                Err(e) => Err(e.to_string()),
            });
        });
        rx
    }
}

/// How often an export is looked at. With 3 seconds between them that's five minutes.
const LOOKS: usize = 100;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_names_the_machine_and_how_long_it_stays_on() {
        let mut new = NewCodespace {
            repo: "moonbase/lander".into(),
            branch: Some("main".into()),
            machine: "basicLinux32gb".into(),
            idle_minutes: 30,
            ..Default::default()
        };
        let body = json!({ "machine": "basicLinux32gb", "idle_timeout_minutes": 30, "ref": "main" });
        assert_eq!(new.request(), ("/repos/moonbase/lander/codespaces".into(), body));
        new.pull = Some(7);
        let body = json!({ "machine": "basicLinux32gb", "idle_timeout_minutes": 30 });
        assert_eq!(new.request(), ("/repos/moonbase/lander/pulls/7/codespaces".into(), body));
    }
}
