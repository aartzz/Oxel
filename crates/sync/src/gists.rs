//! What the pages of gists ask for, and the changes they make.

use github::{
    ApiError, Client, Method,
    gists::Gist,
    models::{Comment, User},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Created, Want, action::parse_iso_unix, patch::Pages, wants::encode};

/// How many of everybody's gists to list. GitHub has no end of them.
pub const PUBLIC: usize = 100;

const STARS: &str = "query GistStars($login: String!, $name: String!) {
  user(login: $login) { gist(name: $name) { stargazerCount viewerHasStarred } }
}";

pub fn mine() -> Want {
    Want::rest("/gists?per_page=100")
}

pub fn starred() -> Want {
    Want::rest("/gists/starred?per_page=100")
}

pub fn public() -> Want {
    Want::One(format!("/gists/public?per_page={PUBLIC}"))
}

pub fn of(login: &str) -> Want {
    Want::rest(format!("/users/{}/gists?per_page=100", encode(login)))
}

/// A gist as it is now, or as it was at a revision.
pub fn gist(id: &str, sha: Option<&str>) -> Want {
    match sha {
        Some(sha) => Want::One(format!("/gists/{id}/{sha}")),
        None => Want::One(format!("/gists/{id}")),
    }
}

pub fn comments(id: &str) -> Want {
    Want::rest(format!("/gists/{id}/comments?per_page=100"))
}

pub fn forks(id: &str) -> Want {
    Want::rest(format!("/gists/{id}/forks?per_page=100"))
}

/// How many starred it, and whether the user did.
pub fn stars(owner: &str, id: &str) -> Want {
    let variables = json!({ "login": owner, "name": id }).to_string();
    Want::Graph { name: "GistStars".into(), query: STARS.into(), variables }
}

/// Markdown of a gist, which belongs to no repository.
pub fn markdown(text: &str) -> Want {
    Want::Markdown { repo: String::new(), text: text.into() }
}

/// A new file has `name` alone. One that goes away has neither a name nor content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChange {
    /// As GitHub has it.
    pub name: String,
    pub new_name: Option<String>,
    pub content: Option<String>,
    pub delete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GistChange {
    Create {
        description: String,
        public: bool,
        /// Names and what is in them.
        files: Vec<(String, String)>,
    },
    Edit {
        id: String,
        description: String,
        files: Vec<FileChange>,
    },
    Delete {
        id: String,
    },
    Star {
        owner: String,
        id: String,
        on: bool,
    },
    Fork {
        id: String,
    },
    Comment {
        id: String,
        body: String,
    },
    DeleteComment {
        id: String,
        comment: u64,
    },
}

/// Changes a gist wherever it is listed.
fn in_lists(pages: &mut Pages, id: &str, edit: impl Fn(&mut Vec<Value>, usize)) -> store::Result<()> {
    for prefix in ["/gists", "/users/"] {
        pages.patch_under(prefix, |_, doc| {
            if let Some(list) = doc.as_array_mut()
                && let Some(at) = list.iter().position(|gist| gist["id"].as_str() == Some(id))
            {
                edit(list, at);
            }
        })?;
    }
    Ok(())
}

fn edit_files(gist: &mut Value, description: &str, changes: &[FileChange]) {
    gist["description"] = json!(description);
    let Some(files) = gist["files"].as_object_mut() else { return };
    // Lists don't have the content, and must not look as if they did.
    let whole = files.values().any(|file| file["content"].is_string());
    // All of them go before any comes, or two files couldn't swap names.
    let old: Vec<_> = changes.iter().map(|change| files.remove(&change.name)).collect();
    for (change, old) in changes.iter().zip(old).filter(|(change, _)| !change.delete) {
        let name = change.new_name.as_ref().unwrap_or(&change.name);
        let mut file = old.unwrap_or_else(|| json!({ "type": "text/plain" }));
        file["filename"] = json!(name);
        if let Some(content) = &change.content {
            file["size"] = json!(content.len());
            if whole {
                file["content"] = json!(content);
            }
        }
        files.insert(name.clone(), file);
    }
}

impl GistChange {
    pub(crate) fn apply(&self, pages: &mut Pages) -> store::Result<()> {
        match self {
            // Only GitHub knows its id.
            Self::Create { .. } | Self::Fork { .. } => Ok(()),
            Self::Edit { id, description, files } => {
                pages.patch(&gist(id, None), |doc| edit_files(doc, description, files))?;
                in_lists(pages, id, |list, at| edit_files(&mut list[at], description, files))
            }
            Self::Delete { id } => in_lists(pages, id, |list, at| drop(list.remove(at))),
            Self::Star { owner, id, on } => {
                pages.patch(&stars(owner, id), |doc| {
                    let head = &mut doc["user"]["gist"];
                    if head.is_object() && head["viewerHasStarred"].as_bool() != Some(*on) {
                        let count = head["stargazerCount"].as_u64().unwrap_or(0);
                        head["stargazerCount"] = json!(if *on { count + 1 } else { count.saturating_sub(1) });
                        head["viewerHasStarred"] = json!(on);
                    }
                })?;
                if *on {
                    return Ok(());
                }
                pages.patch(&starred(), |doc| {
                    if let Some(list) = doc.as_array_mut() {
                        list.retain(|gist| gist["id"].as_str() != Some(id));
                    }
                })
            }
            Self::Comment { id, body } => {
                let me = pages.store.accounts()?.into_iter().find(|a| a.id == pages.account);
                let user = me.map(|a| User { id: a.id, login: a.login, ..Default::default() });
                pages.patch(&comments(id), |doc| {
                    if let Some(list) = doc.as_array_mut() {
                        // Without a number until GitHub gives it one.
                        list.push(json!({ "id": 0, "user": user, "body": body }));
                    }
                })
            }
            Self::DeleteComment { id, comment } => pages.patch(&comments(id), |doc| {
                if let Some(list) = doc.as_array_mut() {
                    list.retain(|c| c["id"].as_u64() != Some(*comment));
                }
            }),
        }
    }

    /// Returns the new gist's id, for a change that makes one.
    pub(crate) fn send(&self, client: &Client) -> Result<Option<Created>, ApiError> {
        let made = |answer: String| -> Result<Option<Created>, ApiError> {
            Ok(Some(created(&serde_json::from_str::<Gist>(&answer)?)))
        };
        match self {
            Self::Create { description, public, files } => {
                let files: serde_json::Map<_, _> =
                    files.iter().map(|(name, text)| (name.clone(), json!({ "content": text }))).collect();
                let body = json!({ "description": description, "public": public, "files": files });
                made(client.write(Method::POST, "/gists", Some(&body))?)
            }
            Self::Fork { id } => made(client.write(Method::POST, &format!("/gists/{id}/forks"), None)?),
            Self::Edit { id, description, files } => {
                let file = |change: &FileChange| {
                    let mut to = json!({});
                    if change.delete {
                        to = Value::Null;
                    } else {
                        if let Some(name) = &change.new_name {
                            to["filename"] = json!(name);
                        }
                        if let Some(content) = &change.content {
                            to["content"] = json!(content);
                        }
                    }
                    (change.name.clone(), to)
                };
                let files: serde_json::Map<_, _> = files.iter().map(file).collect();
                let body = json!({ "description": description, "files": files });
                client.write(Method::PATCH, &format!("/gists/{id}"), Some(&body)).map(|_| None)
            }
            Self::Delete { id } => client.write(Method::DELETE, &format!("/gists/{id}"), None).map(|_| None),
            Self::Star { id, on, .. } => {
                let method = if *on { Method::PUT } else { Method::DELETE };
                client.write(method, &format!("/gists/{id}/star"), None).map(|_| None)
            }
            Self::Comment { id, body } => {
                let body = json!({ "body": body });
                client.write(Method::POST, &format!("/gists/{id}/comments"), Some(&body)).map(|_| None)
            }
            Self::DeleteComment { id, comment } => {
                client.write(Method::DELETE, &format!("/gists/{id}/comments/{comment}"), None).map(|_| None)
            }
        }
    }

    pub(crate) fn repeatable(&self) -> bool {
        match self {
            Self::Create { .. } | Self::Fork { .. } | Self::Comment { .. } => false,
            // The old name is gone the second time.
            Self::Edit { files, .. } => files.iter().all(|file| !file.delete && file.new_name.is_none()),
            Self::Delete { .. } | Self::Star { .. } | Self::DeleteComment { .. } => true,
        }
    }

    pub(crate) fn fine_if_gone(&self) -> bool {
        matches!(self, Self::Delete { .. } | Self::Star { on: false, .. } | Self::DeleteComment { .. })
    }

    /// Saved answers that are out of date once this is done.
    pub(crate) fn touches(&self) -> Vec<Want> {
        match self {
            Self::Create { .. } => vec![mine()],
            Self::Fork { id } => vec![mine(), forks(id)],
            Self::Edit { id, .. } => vec![gist(id, None), mine(), starred()],
            Self::Delete { .. } => vec![mine(), starred()],
            Self::Star { owner, id, .. } => vec![stars(owner, id), starred()],
            Self::Comment { id, .. } | Self::DeleteComment { id, .. } => vec![comments(id)],
        }
    }

    /// After an answer that never came: the gist or the comment that this made, if there is just one.
    pub(crate) fn recover(&self, client: &Client, login: &str, since: u64) -> Option<Created> {
        let new = |at: &str| parse_iso_unix(at).is_some_and(|t| t >= since);
        let by_me = |user: &Option<User>| user.as_ref().is_some_and(|u| u.login.eq_ignore_ascii_case(login));
        let only = |found: Vec<Created>| match <[_; 1]>::try_from(found) {
            Ok([one]) => Some(one),
            Err(_) => None,
        };
        match self {
            Self::Create { description, public, files } => {
                let all: Vec<Gist> = client.get("/gists?per_page=30").ok()?;
                let same = |gist: &&Gist| {
                    new(&gist.created_at)
                        && gist.description == *description
                        && gist.public == *public
                        && gist.files.len() == files.len()
                        && files.iter().all(|(name, _)| gist.files.contains_key(name))
                };
                only(all.iter().filter(same).map(created).collect())
            }
            Self::Fork { id } => {
                let all: Vec<Gist> = client.get(&format!("/gists/{id}/forks?per_page=100")).ok()?;
                only(all.iter().filter(|g| new(&g.created_at) && by_me(&g.owner)).map(created).collect())
            }
            Self::Comment { id, body } => {
                let path = format!("/gists/{id}/comments?per_page=100");
                let all: Vec<Comment> = client.get(&path).ok()?;
                let same = |c: &&Comment| new(&c.created_at) && by_me(&c.user) && c.body.as_ref() == Some(body);
                let it = Created { number: 0, repo: id.clone(), is_pr: false };
                only(all.iter().filter(same).map(|_| it.clone()).collect())
            }
            _ => None,
        }
    }
}

/// A new gist: `repo` is `owner/id`.
fn created(gist: &Gist) -> Created {
    Created { number: 0, repo: format!("{}/{}", gist.owner_login(), gist.id), is_pr: false }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_can_swap_names() {
        let mut gist =
            json!({ "files": { "a": { "content": "1" }, "b": { "content": "2" }, "c": { "content": "3" } } });
        let rename = |from: &str, to: &str| FileChange {
            name: from.into(),
            new_name: Some(to.into()),
            content: None,
            delete: false,
        };
        let gone = FileChange { name: "c".into(), new_name: None, content: None, delete: true };
        edit_files(&mut gist, "swapped", &[rename("a", "b"), rename("b", "a"), gone]);
        assert_eq!(gist["files"]["a"]["content"], "2");
        assert_eq!(gist["files"]["b"]["content"], "1");
        assert_eq!(gist["files"].as_object().unwrap().len(), 2);
        assert_eq!(gist["description"], "swapped");
    }
}
