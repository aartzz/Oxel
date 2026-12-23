//! Creating repositories, forking them, and keeping forks up to date.

use github::{ApiError, Client, Method, models::Repository};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Created, Want, code, code::encode_path, patch::Pages, profile};

/// What the user filled in for a new repository.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NewRepo {
    pub owner: String,
    /// The owner is an organization, not the user.
    pub org: bool,
    pub name: String,
    pub description: String,
    pub private: bool,
    pub readme: bool,
    /// The name of one of GitHub's templates, such as `Rust`.
    pub gitignore: Option<String>,
    /// The key of a license, such as `mit`.
    pub license: Option<String>,
    /// `owner/name` of the template to start from. The three above don't count then.
    pub template: Option<String>,
    pub all_branches: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NewFork {
    /// What is forked.
    pub from: String,
    pub owner: String,
    pub org: bool,
    pub name: String,
    pub default_branch_only: bool,
}

/// GitHub's own rule for names: anything but letters, digits, `-`, `_` and `.` becomes a dash.
pub fn clean_name(typed: &str) -> String {
    let keep = |c: char| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '-' };
    let mut name = String::new();
    for c in typed.trim().chars().map(keep) {
        // One dash for several characters in a row, as github.com does it.
        if c != '-' || !name.ends_with('-') {
            name.push(c);
        }
    }
    name.truncate(100);
    name
}

pub fn gitignore_templates() -> Want {
    Want::One("/gitignore/templates".into())
}

pub fn licenses() -> Want {
    Want::One("/licenses?per_page=100".into())
}

/// Organizations the user is in.
pub fn my_orgs() -> Want {
    Want::rest("/user/orgs?per_page=100")
}

/// The user's own forks and what they are forks of. A repository's list of forks can't be asked for
/// only the user's: GitHub ignores `ownerAffiliations` there.
pub fn my_forks() -> Want {
    let query = "query MyForks { viewer { repositories(isFork: true, ownerAffiliations: [OWNER], first: 100, \
                 orderBy: { field: PUSHED_AT, direction: DESC }) { nodes { nameWithOwner parent { nameWithOwner } } } } }";
    Want::Graph { name: "MyForks".into(), query: query.into(), variables: "{}".into() }
}

pub const FORKS_PER_PAGE: usize = 50;

/// `sort` is `newest`, `oldest`, `stargazers` or `watchers`.
pub fn forks(repo: &str, sort: &str, page: u64) -> Want {
    Want::One(format!("/repos/{repo}/forks?sort={sort}&per_page={FORKS_PER_PAGE}&page={page}"))
}

/// How far `branch` of a fork is from the same branch of `upstream`'s repository. The second page
/// has the counts too, without the commits and files nobody asked for.
pub fn behind(fork: &str, upstream: &str, branch: &str) -> Want {
    let owner = upstream.split('/').next().unwrap_or_default();
    let branch = encode_path(branch);
    Want::One(format!("/repos/{fork}/compare/{owner}:{branch}...{branch}?per_page=1&page=2"))
}

/// Shows a repository among the user's own before GitHub lists it.
fn list_it(pages: &mut Pages, owner: &str, name: &str, private: bool, fork: bool) -> store::Result<()> {
    let full = format!("{owner}/{name}");
    pages.patch(&profile::my_repos(), |doc| {
        let Some(list) = doc.as_array_mut() else { return };
        let there = |r: &Value| r["full_name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(&full));
        if !list.iter().any(there) {
            let mine = list.iter().find(|r| r["owner"]["login"] == *owner).map(|r| r["owner"].clone());
            let owner = mine.unwrap_or_else(|| json!({ "login": owner }));
            let repo = json!({ "full_name": full, "name": name, "owner": owner, "private": private, "fork": fork });
            list.insert(0, repo);
        }
    })
}

/// The repository, if it's there and was made since then. After an answer that got lost.
fn made_since(client: &Client, repo: &str, since: u64, fits: impl Fn(&Value) -> bool) -> Option<Created> {
    let found: Value = client.get(&format!("/repos/{repo}")).ok()?;
    let made = crate::action::parse_iso_unix(found["created_at"].as_str()?)?;
    (made >= since && fits(&found)).then(|| Created { number: 0, repo: repo.into(), is_pr: false })
}

fn created(answer: &str) -> Result<Option<Created>, ApiError> {
    let repo: Repository = serde_json::from_str(answer)?;
    Ok(Some(Created { number: 0, repo: repo.full_name, is_pr: false }))
}

impl NewRepo {
    pub(crate) fn apply(&self, pages: &mut Pages) -> store::Result<()> {
        list_it(pages, &self.owner, &self.name, self.private, false)
    }

    pub(crate) fn send(&self, client: &Client) -> Result<Option<Created>, ApiError> {
        let mut body = json!({ "name": self.name, "private": self.private });
        if !self.description.is_empty() {
            body["description"] = json!(self.description);
        }
        let path = if let Some(template) = &self.template {
            body["owner"] = json!(self.owner);
            body["include_all_branches"] = json!(self.all_branches);
            format!("/repos/{template}/generate")
        } else {
            body["auto_init"] = json!(self.readme);
            for (key, value) in [("gitignore_template", &self.gitignore), ("license_template", &self.license)] {
                if let Some(value) = value {
                    body[key] = json!(value);
                }
            }
            if self.org { format!("/orgs/{}/repos", self.owner) } else { "/user/repos".into() }
        };
        created(&client.write(Method::POST, &path, Some(&body))?)
    }

    pub(crate) fn recover(&self, client: &Client, since: u64) -> Option<Created> {
        made_since(client, &format!("{}/{}", self.owner, self.name), since, |_| true)
    }
}

impl NewFork {
    pub(crate) fn apply(&self, pages: &mut Pages) -> store::Result<()> {
        list_it(pages, &self.owner, &self.name, false, true)
    }

    pub(crate) fn send(&self, client: &Client) -> Result<Option<Created>, ApiError> {
        let mut body = json!({ "name": self.name, "default_branch_only": self.default_branch_only });
        if self.org {
            body["organization"] = json!(self.owner);
        }
        created(&client.write(Method::POST, &format!("/repos/{}/forks", self.from), Some(&body))?)
    }

    pub(crate) fn recover(&self, client: &Client, since: u64) -> Option<Created> {
        let from = |r: &Value| r["parent"]["full_name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(&self.from));
        made_since(client, &format!("{}/{}", self.owner, self.name), since, from)
    }
}

/// Brings a branch of a fork up to date with where it came from.
pub(crate) fn sync_fork(client: &Client, repo: &str, branch: &str) -> Result<(), ApiError> {
    client.write(Method::POST, &format!("/repos/{repo}/merge-upstream"), Some(&json!({ "branch": branch }))).map(drop)
}

/// The fork isn't behind any more.
pub(crate) fn show_synced(pages: &mut Pages, repo: &str, upstream: &str, branch: &str) -> store::Result<()> {
    pages.patch(&behind(repo, upstream, branch), |doc| {
        if doc.is_object() {
            doc["behind_by"] = json!(0);
        }
    })
}

pub(crate) fn touched_by_sync(repo: &str, upstream: &str, branch: &str) -> Vec<Want> {
    vec![behind(repo, upstream, branch), code::repository(repo)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_as_github_writes_them() {
        for (typed, name) in
            [("My new app", "My-new-app"), ("a  &  b", "a-b"), (" x_y.z ", "x_y.z"), ("größe", "gr-e"), ("", "")]
        {
            assert_eq!(clean_name(typed), name, "{typed}");
        }
        assert_eq!(clean_name(&"a".repeat(200)).len(), 100);
    }

    #[test]
    fn a_fork_is_compared_by_owner() {
        let want = behind("ana/oxel", "acme/oxel-app", "feat/a");
        let path = "/repos/ana/oxel/compare/acme:feat/a...feat/a?per_page=1&page=2";
        assert_eq!(want, Want::One(path.into()));
    }
}
