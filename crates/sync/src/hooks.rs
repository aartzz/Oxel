//! Webhooks and deploy keys. Like the rest of `automation` they go straight to GitHub, never through
//! the outbox: a webhook's secret may not lie on the disk.

use github::{ApiError, Client, Method, hooks::Hook};
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::{Engine, Want, automation::Hidden, permits, properties, site};

pub fn hooks(repo: &str) -> Want {
    Want::rest(format!("/repos/{repo}/hooks?per_page=100"))
}

/// The last deliveries, without what was sent. That is read by [`Engine::delivery`] and not saved.
pub fn deliveries(repo: &str, hook: u64) -> Want {
    Want::One(format!("/repos/{repo}/hooks/{hook}/deliveries?per_page=50"))
}

pub fn keys(repo: &str) -> Want {
    Want::rest(format!("/repos/{repo}/keys?per_page=100"))
}

/// A webhook, but for its secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setup {
    pub url: String,
    /// Otherwise it is sent like a form.
    pub json: bool,
    pub checks_tls: bool,
    pub active: bool,
    /// In order. `*` stands for all.
    pub events: Vec<String>,
}

impl Default for Setup {
    fn default() -> Self {
        Self { url: String::new(), json: true, checks_tls: true, active: true, events: vec!["push".into()] }
    }
}

impl Setup {
    pub fn of(hook: &Hook) -> Self {
        let mut events = hook.events.clone();
        events.sort();
        Self {
            url: hook.config.url.clone(),
            json: hook.config.content_type == "json",
            checks_tls: hook.checks_tls(),
            active: hook.active,
            events,
        }
    }

    fn config(&self) -> Value {
        json!({
            "url": self.url,
            "content_type": if self.json { "json" } else { "form" },
            "insecure_ssl": if self.checks_tls { "0" } else { "1" },
        })
    }
}

/// What becomes of a webhook's secret. GitHub never says what it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Secret {
    Keep,
    Set(Hidden),
    Remove,
}

#[derive(Debug, Clone, PartialEq)]
pub enum HookChange {
    /// A new one, or with an id one that was `before`.
    Save {
        id: Option<u64>,
        before: Option<Setup>,
        setup: Setup,
        secret: Secret,
    },
    Drop(u64),
    Ping(u64),
    /// Sends a delivery again.
    Again {
        hook: u64,
        delivery: u64,
    },
    AddKey {
        title: String,
        key: String,
        writes: bool,
    },
    DropKey(u64),
    /// What workflows may do.
    Permits(Vec<permits::Step>),
    DropRunner(u64),
    SetRunnerLabels(u64, Vec<String>),
    /// The website and the autolinks.
    Site(site::SiteChange),
    Properties(properties::PropertyChange),
}

fn refuse(why: impl Into<String>) -> ApiError {
    ApiError::Status { status: 0, message: why.into() }
}

fn save(
    client: &Client,
    base: &str,
    id: Option<u64>,
    before: Option<&Setup>,
    setup: &Setup,
    secret: &Secret,
) -> Result<Option<u64>, ApiError> {
    let mut config = setup.config();
    if let Secret::Set(value) = secret {
        config["secret"] = value.reveal().into();
    }
    let Some(id) = id else {
        let body = json!({ "name": "web", "active": setup.active, "events": setup.events, "config": config });
        let answer = client.write(Method::POST, base, Some(&body))?;
        return Ok(serde_json::from_str::<Hook>(&answer).ok().map(|hook| hook.id));
    };
    let path = format!("{base}/{id}");
    let now = Setup::of(&client.get::<Hook>(&path)?);
    if before != Some(&now) {
        return Err(refuse("somebody changed this webhook meanwhile, so nothing was saved"));
    }
    let rest = json!({ "active": setup.active, "events": setup.events });
    if *secret != Secret::Keep {
        // A `config` without a secret takes the old one away.
        let body = json!({ "active": setup.active, "events": setup.events, "config": config });
        return client.write(Method::PATCH, &path, Some(&body)).map(|_| None);
    }
    // So with a secret that stays, the address has a request of its own, which leaves it alone.
    let moved = now.config() != config;
    if moved {
        client.write(Method::PATCH, &format!("{path}/config"), Some(&config))?;
    }
    if (now.active, &now.events) != (setup.active, &setup.events) {
        client
            .write(Method::PATCH, &path, Some(&rest))
            .map_err(|e| if moved { refuse(format!("the address was saved, but not the events: {e}")) } else { e })?;
    }
    Ok(None)
}

impl HookChange {
    pub(crate) fn send(&self, client: &Client, repo: &str) -> Result<Option<u64>, ApiError> {
        let base = format!("/repos/{repo}/hooks");
        let (method, path, body) = match self {
            Self::Save { id, before, setup, secret } => {
                let result = save(client, &base, *id, before.as_ref(), setup, secret);
                return result.map_err(|e| without(e, secret));
            }
            Self::Drop(id) => (Method::DELETE, format!("{base}/{id}"), None),
            Self::Ping(id) => (Method::POST, format!("{base}/{id}/pings"), None),
            Self::Again { hook, delivery } => {
                (Method::POST, format!("{base}/{hook}/deliveries/{delivery}/attempts"), None)
            }
            Self::AddKey { title, key, writes } => {
                let body = json!({ "title": title, "key": key, "read_only": !writes });
                (Method::POST, format!("/repos/{repo}/keys"), Some(body))
            }
            Self::Permits(steps) => return permits::save(client, repo, steps).map(|()| None),
            Self::Site(change) => return change.send(client, repo).map(|()| None),
            Self::Properties(change) => return change.send(client, repo).map(|()| None),
            Self::SetRunnerLabels(id, labels) => {
                (Method::PUT, format!("/repos/{repo}/actions/runners/{id}/labels"), Some(json!({"labels":labels})))
            }
            Self::DropRunner(id) => (Method::DELETE, format!("/repos/{repo}/actions/runners/{id}"), None),
            Self::DropKey(id) => (Method::DELETE, format!("/repos/{repo}/keys/{id}"), None),
        };
        client.write(method, &path, body.as_ref()).map(|_| None)
    }

    pub(crate) fn touches(&self, repo: &str) -> Vec<Want> {
        match self {
            Self::Save { .. } | Self::Drop(_) => vec![hooks(repo)],
            Self::Ping(hook) | Self::Again { hook, .. } => vec![deliveries(repo, *hook), hooks(repo)],
            Self::AddKey { .. } | Self::DropKey(_) => vec![keys(repo)],
            Self::Permits(steps) => steps.iter().map(|(_, after)| after.part().want(repo)).collect(),
            Self::Site(change) => change.touches(repo),
            Self::Properties(change) => change.touches(repo),
            Self::DropRunner(_) | Self::SetRunnerLabels(..) => vec![permits::runners(repo)],
        }
    }
}

/// GitHub may repeat what it refuses. A secret isn't shown for that.
fn without(error: ApiError, secret: &Secret) -> ApiError {
    match secret {
        Secret::Set(value) if !value.reveal().is_empty() && error.to_string().contains(value.reveal()) => {
            refuse("GitHub refused this secret")
        }
        _ => error,
    }
}

impl Engine {
    /// What was sent and answered, for looking at it now. It can hold private content and tokens, so
    /// it goes to the page and nowhere else.
    pub fn delivery(
        &self,
        account: u64,
        repo: &str,
        hook: u64,
        id: u64,
    ) -> async_channel::Receiver<Result<Value, String>> {
        let (tx, rx) = async_channel::bounded(1);
        let path = format!("/repos/{repo}/hooks/{hook}/deliveries/{id}");
        self.spawn(move |inner| {
            let client = inner.client(account).ok_or(ApiError::SignedOut);
            let _ = tx.try_send(client.and_then(|client| client.get::<Value>(&path)).map_err(|e| e.to_string()));
        });
        rx
    }
}

/// What is wrong with the public half of a key, before GitHub says it. A private one must not leave.
pub fn key_trouble(typed: &str) -> Option<&'static str> {
    let text = Zeroizing::new(typed.trim().to_string());
    if text.contains("PRIVATE KEY") {
        return Some("This is the private half, which nobody else may see. Paste the .pub file.");
    }
    let mut parts = text.split_whitespace();
    let kind = parts.next().unwrap_or_default();
    let known = ["ssh-ed25519", "ssh-rsa", "ecdsa-sha2-", "sk-"].iter().any(|start| kind.starts_with(start));
    let whole = parts.next().is_some_and(|body| body.starts_with("AAAA")) && text.lines().count() == 1;
    (!known || !whole).then_some("This isn't a public key. It is one line that starts like ssh-ed25519 AAAA…")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_private_key_is_never_sent() {
        assert!(key_trouble("-----BEGIN OPENSSH PRIVATE KEY-----\nabc").is_some_and(|w| w.contains("private")));
        assert_eq!(key_trouble(" ssh-ed25519 AAAAC3Nz me@example.com\n"), None);
        assert!(key_trouble("ssh-ed25519").is_some() && key_trouble("hello AAAA").is_some());
    }

    #[test]
    fn a_secret_that_github_repeats_is_not_shown() {
        let secret = Secret::Set(Hidden::new("hunter2"));
        assert!(!without(refuse("hunter2 is too short"), &secret).to_string().contains("hunter2"));
        assert!(without(refuse("no"), &secret).to_string().contains("no"));
        assert!(!format!("{secret:?}").contains("hunter2"));
        assert!(!format!("{secret:#?}").contains("hunter2"));
        let change = HookChange::Save { id: None, before: None, setup: Setup::default(), secret };
        for shown in [format!("{change:?}"), format!("{change:#?}")] {
            assert!(!shown.contains("hunter2"));
        }
    }
}
