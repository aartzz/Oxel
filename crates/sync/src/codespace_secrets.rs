//! A person's own secrets for codespaces, and which repositories get them.
//!
//! As with the secrets of a repository, a value is sealed here and sent at once, or not at all.

use github::{ApiError, Client, Method, automation::PublicKey};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    Engine, Want,
    automation::{Hidden, seal},
};

const START: &str = "/user/codespaces/secrets";

#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct UserSecret {
    pub name: String,
    pub updated_at: String,
}

pub fn list() -> Want {
    Want::rest(format!("{START}?per_page=100"))
}

/// The names of the repositories that get it, a hundred at a time.
fn repositories(client: &Client, name: &str) -> Result<Vec<String>, String> {
    #[derive(Deserialize)]
    struct Repo {
        full_name: String,
    }
    #[derive(Deserialize)]
    struct Answer {
        total_count: usize,
        repositories: Vec<Repo>,
    }
    let mut all = vec![];
    for page in 1..=10 {
        let path = format!("{START}/{name}/repositories?per_page=100&page={page}");
        let answer: Answer = client.get(&path).map_err(|e| e.to_string())?;
        let last = answer.repositories.len() < 100;
        all.extend(answer.repositories.into_iter().map(|repo| repo.full_name));
        if last || all.len() >= answer.total_count {
            return Ok(all);
        }
    }
    // Saving a part of them would take the secret away from the rest.
    Err("More repositories get this secret than Oxel can show. Change it on github.com".into())
}

/// The numbers of the repositories. One that can't be found stops everything, before anything is sent.
fn ids(client: &Client, repos: &[String]) -> Result<Vec<u64>, String> {
    let id = |repo: &String| match client.get::<Value>(&format!("/repos/{repo}")) {
        Ok(answer) => answer["id"].as_u64().ok_or_else(|| format!("{repo} has no number")),
        Err(ApiError::NotFound) => Err(format!("There is no repository {repo} that you can see")),
        Err(e) => Err(e.to_string()),
    };
    repos.iter().map(id).collect()
}

fn save(client: &Client, name: &str, value: Option<&Hidden>, repos: &[String]) -> Result<(), String> {
    let ids = ids(client, repos)?;
    let sent = match value {
        Some(value) => client.get::<PublicKey>(&format!("{START}/public-key")).and_then(|key| {
            let body =
                json!({ "encrypted_value": seal(value, &key)?, "key_id": key.key_id, "selected_repository_ids": ids });
            client.write(Method::PUT, &format!("{START}/{name}"), Some(&body))
        }),
        None => {
            let body = json!({ "selected_repository_ids": ids });
            client.write(Method::PUT, &format!("{START}/{name}/repositories"), Some(&body))
        }
    };
    sent.map(drop).map_err(|e| e.to_string())
}

impl Engine {
    /// Saves one now, or not at all. Without a value only its repositories change.
    pub fn save_codespace_secret(
        &self,
        account: u64,
        name: String,
        value: Option<Hidden>,
        repos: Vec<String>,
    ) -> async_channel::Receiver<Result<(), String>> {
        self.about_secret(account, move |client| save(client, &name, value.as_ref(), &repos))
    }

    pub fn codespace_secret_repositories(
        &self,
        account: u64,
        name: String,
    ) -> async_channel::Receiver<Result<Vec<String>, String>> {
        let (tx, rx) = async_channel::bounded(1);
        self.spawn(move |inner| {
            let client = inner.client(account).ok_or_else(|| ApiError::SignedOut.to_string());
            let _ = tx.try_send(client.and_then(|client| repositories(&client, &name)));
        });
        rx
    }

    pub fn delete_codespace_secret(&self, account: u64, name: String) -> async_channel::Receiver<Result<(), String>> {
        self.about_secret(account, move |client| {
            client.write(Method::DELETE, &format!("{START}/{name}"), None).map(drop).map_err(|e| e.to_string())
        })
    }

    fn about_secret(
        &self,
        account: u64,
        run: impl FnOnce(&Client) -> Result<(), String> + Send + 'static,
    ) -> async_channel::Receiver<Result<(), String>> {
        let (tx, rx) = async_channel::bounded(1);
        self.spawn(move |inner| {
            let done = match inner.client(account) {
                Some(client) => run(&client),
                None => Err(ApiError::SignedOut.to_string()),
            };
            inner.want(account, list(), crate::Priority::Now, 0);
            let _ = tx.try_send(done);
        });
        rx
    }
}
