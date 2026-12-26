//! What workflows may do in a repository, and the machines that run them. Like webhooks this goes
//! straight to GitHub: a change of rights shouldn't wait in the outbox and happen hours later.

use github::{
    ApiError, Client, Method,
    hooks::{ActionsAccess, ActionsPermissions, ForkApproval, Retention, Runner, SelectedActions, WorkflowPermissions},
};
use serde::Deserialize;
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::{Engine, Want, automation::Hidden};

/// One of the settings, as GitHub keeps them apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// Whether anything runs, and which actions.
    Allowed,
    /// Only if some actions are picked.
    Picked,
    Token,
    /// Who outside needs an approval. Only for public repositories.
    Outsiders,
    /// Who else may use the workflows here. Only for private repositories.
    Access,
    Days,
    CacheSize,
    CacheDays,
}

impl Part {
    fn path(self, repo: &str) -> String {
        let suffix = match self {
            Self::Allowed => "",
            Self::Picked => "/selected-actions",
            Self::Token => "/workflow",
            Self::Outsiders => "/fork-pr-contributor-approval",
            Self::Access => "/access",
            Self::Days => "/artifact-and-log-retention",
            Self::CacheDays => return format!("/repos/{repo}/actions/cache/retention-limit"),
            Self::CacheSize => return format!("/repos/{repo}/actions/cache/storage-limit"),
        };
        format!("/repos/{repo}/actions/permissions{suffix}")
    }

    pub fn want(self, repo: &str) -> Want {
        Want::One(self.path(repo))
    }

    fn words(self) -> &'static str {
        match self {
            Self::Allowed => "which actions may run",
            Self::Picked => "the picked actions",
            Self::Token => "the rights of the token",
            Self::Outsiders => "the approval for people from outside",
            Self::Access => "who else may use the workflows",
            Self::Days => "how long logs stay",
            Self::CacheSize => "cache storage",
            Self::CacheDays => "how long caches stay",
        }
    }
}

/// How long caches stay that nobody uses.
#[derive(Clone, Deserialize)]
pub struct CacheDays {
    pub max_cache_retention_days: u64,
}

/// How much all caches together may hold before the oldest go.
#[derive(Clone, Deserialize)]
pub struct CacheSize {
    pub max_cache_size_gb: u64,
}

/// One setting with its value.
#[derive(Debug, Clone, PartialEq)]
pub enum Permit {
    Allowed(ActionsPermissions),
    Picked(SelectedActions),
    Token(WorkflowPermissions),
    Outsiders(ForkApproval),
    Access(ActionsAccess),
    Days(u64),
    CacheSize(u64),
    CacheDays(u64),
}

impl Permit {
    pub fn part(&self) -> Part {
        match self {
            Self::Allowed(_) => Part::Allowed,
            Self::Picked(_) => Part::Picked,
            Self::Token(_) => Part::Token,
            Self::Outsiders(_) => Part::Outsiders,
            Self::Access(_) => Part::Access,
            Self::Days(_) => Part::Days,
            Self::CacheSize(_) => Part::CacheSize,
            Self::CacheDays(_) => Part::CacheDays,
        }
    }

    /// As GitHub has it now.
    fn read(client: &Client, repo: &str, part: Part) -> Result<Self, ApiError> {
        let path = part.path(repo);
        Ok(match part {
            Part::Allowed => Self::Allowed(client.get(&path)?),
            Part::Picked => Self::Picked(client.get(&path)?),
            Part::Token => Self::Token(client.get(&path)?),
            Part::Outsiders => Self::Outsiders(client.get(&path)?),
            Part::Access => Self::Access(client.get(&path)?),
            Part::Days => Self::Days(client.get::<Retention>(&path)?.days),
            Part::CacheSize => Self::CacheSize(client.get::<CacheSize>(&path)?.max_cache_size_gb),
            Part::CacheDays => Self::CacheDays(client.get::<CacheDays>(&path)?.max_cache_retention_days),
        })
    }

    fn body(&self) -> Value {
        match self {
            Self::Allowed(all) => {
                let mut body = json!({ "enabled": all.enabled });
                // GitHub wants to know which only if any may run.
                if all.enabled {
                    body["allowed_actions"] = json!(all.allowed_actions.as_deref().unwrap_or("all"));
                    if let Some(pinned) = all.sha_pinning_required {
                        body["sha_pinning_required"] = pinned.into();
                    }
                }
                body
            }
            Self::Picked(picked) => json!(picked),
            Self::Token(token) => json!(token),
            Self::Outsiders(outsiders) => json!(outsiders),
            Self::Access(access) => json!(access),
            Self::Days(days) => json!({ "days": days }),
            Self::CacheSize(n) => json!({ "max_cache_size_gb": n }),
            Self::CacheDays(n) => json!({ "max_cache_retention_days": n }),
        }
    }
}

/// A setting before, if it could be read, and after.
pub type Step = (Option<Permit>, Permit);

fn refuse(why: impl Into<String>) -> ApiError {
    ApiError::Status { status: 0, message: why.into() }
}

/// Compares everything first, so that nothing is saved if somebody else changed one of them.
pub(crate) fn save(client: &Client, repo: &str, steps: &[Step]) -> Result<(), ApiError> {
    for (before, after) in steps {
        let Some(before) = before else { continue };
        if Permit::read(client, repo, after.part())? != *before {
            let what = after.part().words();
            return Err(refuse(format!("somebody changed {what} meanwhile, so nothing was saved")));
        }
    }
    let mut saved: Vec<&str> = vec![];
    for (_, after) in steps {
        let path = after.part().path(repo);
        client.write(Method::PUT, &path, Some(&after.body())).map_err(|e| match saved.as_slice() {
            [] => e,
            _ => refuse(format!("{} was saved, but not {}: {e}", saved.join(", "), after.part().words())),
        })?;
        saved.push(after.part().words());
    }
    Ok(())
}

pub fn runners(repo: &str) -> Want {
    Want::rest(format!("/repos/{repo}/actions/runners?per_page=100"))
}

/// The programs that a new runner starts from.
pub fn downloads(repo: &str) -> Want {
    Want::One(format!("/repos/{repo}/actions/runners/downloads"))
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Download {
    pub os: String,
    pub architecture: String,
    pub download_url: String,
    pub filename: String,
    pub sha256_checksum: String,
}

impl Download {
    /// They become part of a command, so nothing in them may mean something to a shell.
    pub fn is_plain(&self) -> bool {
        let plain =
            |text: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || ":/._-".contains(c));
        plain(&self.filename)
            && plain(&self.download_url)
            && self.sha256_checksum.chars().all(|c| c.is_ascii_hexdigit())
    }
}

pub fn saved_runners(store: &store::Store, account: u64, repo: &str) -> Option<Vec<Runner>> {
    crate::automation::saved(store, account, &runners(repo), "runners")
}

#[derive(Deserialize)]
struct Registration {
    token: String,
    #[serde(default)]
    expires_at: String,
}

/// Lets a machine join as a runner for an hour. Never saved or logged.
#[derive(Debug, Clone)]
pub struct Invitation {
    pub token: Hidden,
    pub expires: String,
}

impl Engine {
    /// It goes to the page that asked, and nowhere else.
    pub fn invite_runner(&self, account: u64, repo: &str) -> async_channel::Receiver<Result<Invitation, String>> {
        let (tx, rx) = async_channel::bounded(1);
        let path = format!("/repos/{repo}/actions/runners/registration-token");
        self.spawn(move |inner| {
            let ask = || {
                let client = inner.client(account).ok_or(ApiError::SignedOut)?;
                let answer = Zeroizing::new(client.write(Method::POST, &path, None)?);
                // The error of the parser could quote the answer.
                let made: Registration =
                    serde_json::from_str(&answer).map_err(|_| refuse("GitHub's answer had no token in it"))?;
                Ok(Invitation { token: Hidden::new(made.token), expires: made.expires_at })
            };
            let _ = tx.try_send(ask().map_err(|e: ApiError| e.to_string()));
        });
        rx
    }
}

#[test]
fn debug_keeps_the_runner_token_private() {
    let invite = Invitation { token: Hidden::new("private-token"), expires: String::new() };
    let token = &invite.token;
    for shown in [format!("{invite:?}"), format!("{invite:#?}"), format!("{token:?}"), format!("{token:#?}")] {
        assert!(!shown.contains("private-token"));
    }
}
