//! Comments on commits, and on lines of what they change.

use github::{ApiError, Client, Method, activity::CommitComment, models::User};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Want, action::parse_iso_unix, patch::Pages};

pub fn comments(repo: &str, sha: &str) -> Want {
    Want::rest(format!("/repos/{repo}/commits/{sha}/comments?per_page=100"))
}

/// Pull requests that a commit belongs to.
pub fn pulls(repo: &str, sha: &str) -> Want {
    Want::One(format!("/repos/{repo}/commits/{sha}/pulls?per_page=10"))
}

/// Whether the default branch has a commit: its `status` is `behind` or `identical` then.
pub fn contained(repo: &str, base: &str, sha: &str) -> Want {
    Want::One(format!("/repos/{repo}/compare/{}...{sha}?per_page=1", crate::code::encode_path(base)))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommitTalk {
    /// On the commit, or on a line: `at` is the file and the place in its diff.
    Add {
        body: String,
        at: Option<(String, u32)>,
    },
    Change {
        comment: u64,
        body: String,
    },
    Delete {
        comment: u64,
    },
    React {
        comment: u64,
        content: String,
    },
}

impl CommitTalk {
    pub(crate) fn apply(&self, pages: &mut Pages, repo: &str, sha: &str) -> store::Result<()> {
        let me = pages.store.accounts()?.into_iter().find(|a| a.id == pages.account);
        let user = me.map(|a| User { id: a.id, login: a.login, ..Default::default() });
        pages.patch(&comments(repo, sha), |doc| {
            let Some(list) = doc.as_array_mut() else { return };
            let is = |c: &Value, id: u64| c["id"].as_u64() == Some(id);
            match self {
                // Without a number until GitHub gives it one.
                Self::Add { body, at } => list.push(json!({
                    "id": 0, "user": user, "body": body, "commit_id": sha,
                    "path": at.as_ref().map(|(path, _)| path), "position": at.as_ref().map(|(_, n)| n),
                })),
                Self::Change { comment, body } => {
                    list.iter_mut().filter(|c| is(c, *comment)).for_each(|c| c["body"] = json!(body));
                }
                Self::Delete { comment } => list.retain(|c| !is(c, *comment)),
                Self::React { comment, content } => {
                    for c in list.iter_mut().filter(|c| is(c, *comment)) {
                        for count in ["total_count", content] {
                            c["reactions"][count] = json!(c["reactions"][count].as_u64().unwrap_or(0) + 1);
                        }
                    }
                }
            }
        })
    }

    pub(crate) fn send(&self, client: &Client, repo: &str, sha: &str) -> Result<(), ApiError> {
        let one = |id: &u64| format!("/repos/{repo}/comments/{id}");
        let (method, path, body) = match self {
            Self::Add { body, at } => {
                let mut new = json!({ "body": body });
                if let Some((path, position)) = at {
                    new["path"] = json!(path);
                    new["position"] = json!(position);
                }
                (Method::POST, format!("/repos/{repo}/commits/{sha}/comments"), Some(new))
            }
            Self::Change { comment, body } => (Method::PATCH, one(comment), Some(json!({ "body": body }))),
            Self::Delete { comment } => (Method::DELETE, one(comment), None),
            Self::React { comment, content } => {
                (Method::POST, format!("{}/reactions", one(comment)), Some(json!({ "content": content })))
            }
        };
        client.write(method, &path, body.as_ref()).map(drop)
    }

    /// GitHub keeps one reaction of a kind for each person, so only a comment would come twice.
    pub(crate) fn repeatable(&self) -> bool {
        !matches!(self, Self::Add { .. })
    }

    pub(crate) fn fine_if_gone(&self) -> bool {
        matches!(self, Self::Delete { .. })
    }

    /// After an answer that never came: whether the comment is there.
    pub(crate) fn arrived(&self, client: &Client, repo: &str, sha: &str, login: &str, since: u64) -> bool {
        let Self::Add { body, at } = self else { return false };
        let found = client.get::<Vec<CommitComment>>(&format!("/repos/{repo}/commits/{sha}/comments?per_page=100"));
        found.unwrap_or_default().iter().any(|c| {
            c.body.trim() == body.trim()
                && c.user.as_ref().is_some_and(|u| u.login.eq_ignore_ascii_case(login))
                && at.as_ref().is_none_or(|(path, n)| c.path.as_ref() == Some(path) && c.position == Some(*n))
                && parse_iso_unix(&c.created_at).is_some_and(|t| t >= since)
        })
    }
}
