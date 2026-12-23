//! Making, renaming, deleting and restoring branches on GitHub.

use github::{ApiError, Client, Method, editing::GitRef};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Want, code, code::encode_path, editing, patch::Pages, profile};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum BranchChange {
    /// A new branch at a commit, or a deleted one that comes back.
    Create {
        name: String,
        sha: String,
    },
    Rename {
        from: String,
        to: String,
    },
    /// Only if it is still at `sha`: somebody else may have pushed to it.
    Delete {
        name: String,
        sha: String,
    },
}

/// The name as git takes it. Spaces become dashes, as on github.com. `None` if git would refuse it.
pub fn clean_name(typed: &str) -> Option<String> {
    let name = typed.split_whitespace().collect::<Vec<_>>().join("-");
    let bad = |c: char| c.is_control() || "~^:?*[\\".contains(c);
    let part = |part: &str| part.is_empty() || part.starts_with('.') || part.ends_with(".lock");
    let wrong = name.is_empty()
        || name == "@"
        || name == "HEAD"
        || name.starts_with('-')
        || name.starts_with("refs/")
        || name.ends_with('.')
        || name.contains("..")
        || name.contains("@{")
        || name.chars().any(bad)
        || name.split('/').any(part);
    (!wrong).then_some(name)
}

/// Where a branch is now.
fn head(client: &Client, repo: &str, name: &str) -> Result<String, ApiError> {
    // A "#" in a branch name would cut the address short, and name another branch.
    let found: GitRef = client.get(&format!("/repos/{repo}/git/ref/heads/{}", encode_path(name)))?;
    Ok(found.object.sha)
}

pub(crate) fn delete(client: &Client, repo: &str, name: &str, sha: &str) -> Result<(), ApiError> {
    if head(client, repo, name)? != sha {
        return Err(ApiError::Status { status: 409, message: "branch moved since you last viewed it".into() });
    }
    client.write(Method::DELETE, &format!("/repos/{repo}/git/refs/heads/{}", encode_path(name)), None).map(drop)
}

impl BranchChange {
    /// `base` is the default branch, which the others are compared with.
    pub(crate) fn apply(&self, pages: &mut Pages, repo: &str, base: &str) -> store::Result<()> {
        if self.renames(base) {
            // Pages ask for files on the default branch, so nobody hears of the new name before it's there.
            return Ok(());
        }
        let is = |b: &Value, name: &str| b["name"] == *name;
        pages.patch(&code::branches(repo, base), |doc| {
            let Some(list) = doc["repository"]["refs"]["nodes"].as_array_mut() else { return };
            match self {
                Self::Create { name, sha } if !list.iter().any(|b| is(b, name)) => {
                    // Another branch at the same commit knows who made it, and when.
                    let same = list.iter().find(|b| b["target"]["oid"] == **sha);
                    let mut new = same.cloned().unwrap_or_else(|| json!({ "target": { "oid": sha } }));
                    new["name"] = json!(name);
                    new["associatedPullRequests"] = json!({ "nodes": [] });
                    list.insert(0, new);
                }
                Self::Create { .. } => {}
                Self::Rename { from, to } => {
                    list.iter_mut().filter(|b| is(b, from)).for_each(|b| b["name"] = json!(to));
                }
                Self::Delete { name, .. } => list.retain(|b| !is(b, name)),
            }
        })?;
        pages.patch(&editing::branches(repo), |doc| {
            let Some(list) = doc.as_array_mut() else { return };
            match self {
                Self::Create { name, sha } if !list.iter().any(|b| is(b, name)) => {
                    list.push(json!({ "name": name, "commit": { "sha": sha }, "protected": false }));
                }
                Self::Create { .. } => {}
                Self::Rename { from, to } => {
                    list.iter_mut().filter(|b| is(b, from)).for_each(|b| b["name"] = json!(to));
                }
                Self::Delete { name, .. } => list.retain(|b| !is(b, name)),
            }
        })
    }

    pub(crate) fn send(&self, repo: &str, client: &Client) -> Result<(), ApiError> {
        match self {
            Self::Create { name, sha } => {
                let body = json!({ "ref": format!("refs/heads/{name}"), "sha": sha });
                match client.write(Method::POST, &format!("/repos/{repo}/git/refs"), Some(&body)) {
                    // Sent before, and only the answer got lost.
                    Err(ApiError::Status { status: 422, .. }) if head(client, repo, name).is_ok_and(|s| s == *sha) => {
                        Ok(())
                    }
                    other => other.map(drop),
                }
            }
            Self::Rename { from, to } => {
                let path = format!("/repos/{repo}/branches/{}/rename", encode_path(from));
                match client.write(Method::POST, &path, Some(&json!({ "new_name": to }))) {
                    Err(ApiError::NotFound) if head(client, repo, to).is_ok() => Ok(()),
                    other => other.map(drop),
                }
            }
            Self::Delete { name, sha } => delete(client, repo, name, sha),
        }
    }

    fn renames(&self, base: &str) -> bool {
        matches!(self, Self::Rename { from, .. } if from == base)
    }

    pub(crate) fn touches(&self, repo: &str, base: &str) -> Vec<Want> {
        let mut pages = vec![editing::branches(repo), profile::repo_head(repo)];
        match self {
            Self::Rename { to, .. } if self.renames(base) => {
                pages.extend([code::repository(repo), code::branches(repo, to)]);
            }
            _ => pages.push(code::branches(repo, base)),
        }
        pages
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_git_takes() {
        for (typed, name) in [("  my new  thing ", Some("my-new-thing")), ("feat/a#1", Some("feat/a#1"))] {
            assert_eq!(clean_name(typed).as_deref(), name, "{typed}");
        }
        for typed in
            ["", "a..b", "a/", "/a", "a//b", ".a", "a/.b", "a.lock", "a:b", "-a", "HEAD", "a@{1}", "refs/heads/a"]
        {
            assert_eq!(clean_name(typed), None, "{typed}");
        }
    }
}
