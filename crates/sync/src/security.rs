//! Security alerts: what GitHub found in a repository, and what the user does about it.

use github::{ApiError, Client, Method, security::SecretLocation};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Engine, Want, patch::Pages, wants::encode};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertKind {
    Dependabot,
    Code,
    Secret,
}

impl AlertKind {
    pub const ALL: [Self; 3] = [Self::Dependabot, Self::Code, Self::Secret];

    /// Its part of an address, on github.com and in the API.
    pub fn path(self) -> &'static str {
        match self {
            Self::Dependabot => "dependabot",
            Self::Code => "code-scanning",
            Self::Secret => "secret-scanning",
        }
    }

    pub fn from_path(path: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.path() == path)
    }

    /// Why an alert can be closed: what GitHub calls it, and what people read.
    pub fn reasons(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Dependabot => &[
                ("fix_started", "A fix has already been started"),
                ("no_bandwidth", "No bandwidth to fix this"),
                ("tolerable_risk", "Risk is tolerable to this project"),
                ("inaccurate", "This alert is inaccurate or incorrect"),
                ("not_used", "Vulnerable code is not actually used"),
            ],
            Self::Code => {
                &[("false positive", "False positive"), ("used in tests", "Used in tests"), ("won't fix", "Won't fix")]
            }
            Self::Secret => &[
                ("revoked", "Revoked"),
                ("used_in_tests", "Used in tests"),
                ("false_positive", "False positive"),
                ("wont_fix", "Won't fix"),
            ],
        }
    }
}

/// Never without `hide_secret`: what comes back is written to the cache.
fn hidden(kind: AlertKind, first: char) -> String {
    if kind == AlertKind::Secret { format!("{first}hide_secret=true") } else { String::new() }
}

/// The open alerts, or the closed ones.
pub fn alerts(repo: &str, kind: AlertKind, open: bool) -> Want {
    let state = match (kind, open) {
        (_, true) => "open",
        (AlertKind::Dependabot, false) => "dismissed,fixed,auto_dismissed",
        (AlertKind::Code, false) => "closed",
        (AlertKind::Secret, false) => "resolved",
    };
    let state = encode(state);
    Want::rest(format!("/repos/{repo}/{}/alerts?state={state}&per_page=100{}", kind.path(), hidden(kind, '&')))
}

pub fn alert(repo: &str, kind: AlertKind, number: u64) -> Want {
    Want::One(format!("/repos/{repo}/{}/alerts/{number}{}", kind.path(), hidden(kind, '?')))
}

/// On which branches a code scanning alert is.
pub fn instances(repo: &str, number: u64) -> Want {
    Want::One(format!("/repos/{repo}/code-scanning/alerts/{number}/instances?per_page=100"))
}

/// What Copilot suggests to change. 404 until someone asks for it.
pub fn autofix(repo: &str, number: u64) -> Want {
    Want::One(format!("/repos/{repo}/code-scanning/alerts/{number}/autofix"))
}

/// Where a secret was found.
pub fn locations(repo: &str, number: u64) -> Want {
    Want::rest(format!("/repos/{repo}/secret-scanning/alerts/{number}/locations?per_page=100"))
}

pub fn quality(repo: &str) -> Want {
    Want::rest(format!("/repos/{repo}/code-quality/findings?per_page=100"))
}

pub fn advisories(repo: &str) -> Want {
    Want::rest(format!("/repos/{repo}/security-advisories?per_page=100"))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertChange {
    /// `reason` is one of the kind's `reasons`.
    Dismiss {
        reason: String,
        comment: String,
    },
    Reopen,
    /// Everyone it is assigned to from now on. A secret has room for one.
    Assign {
        logins: Vec<String>,
    },
    /// Asks Copilot for a fix.
    MakeFix,
    /// Puts Copilot's fix on a branch.
    CommitFix {
        branch: String,
        message: String,
    },
}

impl AlertChange {
    fn body(&self, kind: AlertKind) -> Value {
        match self {
            Self::Dismiss { reason, comment } if kind == AlertKind::Secret => {
                json!({ "state": "resolved", "resolution": reason, "resolution_comment": comment })
            }
            Self::Dismiss { reason, comment } => {
                json!({ "state": "dismissed", "dismissed_reason": reason, "dismissed_comment": comment })
            }
            Self::Reopen => json!({ "state": "open" }),
            Self::Assign { logins } if kind == AlertKind::Secret => json!({ "assignee": logins.first() }),
            Self::Assign { logins } => json!({ "assignees": logins }),
            Self::MakeFix => json!({}),
            Self::CommitFix { branch, message } => {
                json!({ "target_ref": format!("refs/heads/{branch}"), "message": message })
            }
        }
    }

    pub(crate) fn apply(&self, pages: &mut Pages, repo: &str, kind: AlertKind, number: u64) -> store::Result<()> {
        if matches!(self, Self::MakeFix | Self::CommitFix { .. }) {
            return Ok(());
        }
        let mut new = self.body(kind);
        if let Self::Assign { logins } = self {
            let people: Vec<Value> = logins.iter().map(|login| json!({ "login": login })).collect();
            new = match kind {
                AlertKind::Secret => json!({ "assigned_to": people.first() }),
                _ => json!({ "assignees": people }),
            };
        }
        let change = |alert: &mut Value| {
            for (name, value) in new.as_object().into_iter().flatten() {
                alert[name] = value.clone();
            }
        };
        pages.patch(&alert(repo, kind, number), change)?;
        for open in [true, false] {
            // Which list it belongs to now.
            let stays = match self {
                Self::Dismiss { .. } => !open,
                Self::Reopen => open,
                _ => true,
            };
            pages.patch(&alerts(repo, kind, open), |doc| {
                let Some(list) = doc.as_array_mut() else { return };
                list.iter_mut().filter(|a| a["number"].as_u64() == Some(number)).for_each(change);
                list.retain(|a| stays || a["number"].as_u64() != Some(number));
            })?;
        }
        Ok(())
    }

    /// GitHub answers with the alert, for a secret with the secret in it. So the answer is dropped.
    pub(crate) fn send(&self, client: &Client, repo: &str, kind: AlertKind, number: u64) -> Result<(), ApiError> {
        let at = format!("/repos/{repo}/{}/alerts/{number}", kind.path());
        let (method, path, body) = match self {
            Self::MakeFix => (Method::POST, format!("{at}/autofix"), None),
            Self::CommitFix { .. } => (Method::POST, format!("{at}/autofix/commits"), Some(self.body(kind))),
            _ => (Method::PATCH, at, Some(self.body(kind))),
        };
        client.write(method, &path, body.as_ref()).map(drop)
    }

    pub(crate) fn touches(&self, repo: &str, kind: AlertKind, number: u64) -> Vec<Want> {
        match self {
            Self::MakeFix => vec![autofix(repo, number)],
            Self::CommitFix { .. } => vec![],
            _ => vec![alert(repo, kind, number), alerts(repo, kind, true), alerts(repo, kind, false)],
        }
    }

    /// A second commit of the same fix would be one too many.
    pub(crate) fn repeatable(&self) -> bool {
        !matches!(self, Self::CommitFix { .. })
    }
}

impl Engine {
    /// The secret of an alert, straight from GitHub. It is handed over and nowhere kept.
    pub fn reveal_secret(
        &self,
        account: u64,
        repo: &str,
        number: u64,
    ) -> async_channel::Receiver<Result<String, String>> {
        let (tx, rx) = async_channel::bounded(1);
        let path = format!("/repos/{repo}/secret-scanning/alerts/{number}");
        self.spawn(move |inner| {
            let Some(client) = inner.client(account) else { return };
            let answer = client.get::<Value>(&path).map_err(|e| e.to_string());
            let secret =
                answer.and_then(|a| a["secret"].as_str().map(String::from).ok_or("GitHub kept it back".into()));
            let _ = tx.try_send(secret);
        });
        rx
    }
}

/// Why a secret may be pushed after all: GitHub's name, what people read, and what follows from it.
pub const LET_THROUGH: [(&str, &str, &str); 3] = [
    ("used_in_tests", "It's used in tests", "The secret poses no risk. If anyone finds it, they can't do any damage."),
    ("false_positive", "It's a false positive", "The detected text isn't a secret."),
    (
        "will_fix_later",
        "I'll fix it later",
        "The secret is real and will be in the history. GitHub opens an alert and tells the repository's admins.",
    ),
];

impl Engine {
    /// Lets one secret through GitHub's push protection. Not through the outbox: the push that
    /// follows needs the answer.
    pub fn let_secret_through(
        &self,
        account: u64,
        repo: &str,
        placeholder: &str,
        reason: &str,
    ) -> async_channel::Receiver<Result<(), String>> {
        let (tx, rx) = async_channel::bounded(1);
        let path = format!("/repos/{repo}/secret-scanning/push-protection-bypasses");
        let body = json!({ "reason": reason, "placeholder_id": placeholder });
        self.spawn(move |inner| {
            let Some(client) = inner.client(account) else { return };
            let _ = tx.try_send(client.write(Method::POST, &path, Some(&body)).map(drop).map_err(|e| e.to_string()));
        });
        rx
    }
}

/// The page on github.com for a place where a secret was found.
pub fn web_address(repo: &str, at: &SecretLocation) -> Option<String> {
    match (at.path(), at.commit()) {
        (Some(path), Some(commit)) => {
            let line = at.line().map(|n| format!("#L{n}")).unwrap_or_default();
            Some(format!("https://github.com/{repo}/blob/{commit}/{}{line}", crate::code::encode_path(path)))
        }
        // The API's address of an issue or a comment, such as `…/repos/o/r/issues/3`.
        _ => {
            let url = at.url()?;
            let rest = url.split_once("/repos/").map_or(url, |(_, rest)| rest);
            let web = if url.contains("/repos/") { format!("https://github.com/{rest}") } else { url.into() };
            Some(web.replace("/pulls/", "/pull/"))
        }
    }
}
