//! Creating, forking and syncing repositories. New ones are Mona's, or one of the organizations'.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{DemoState, data};

/// How long a new fork is missing. GitHub copies it in the background.
const COPYING: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct DemoRepos {
    /// Forks that aren't there yet, and since when.
    copying: Vec<(String, Instant)>,
    /// Repositories without a commit.
    empty: Vec<String>,
    /// How many commits forks are ahead and behind.
    apart: Vec<(String, u64, u64)>,
}

/// Mona has a fork of the website from the start. It's behind, and its `docs` branch conflicts.
pub fn add_repos(st: &mut DemoState) {
    let _ = add(st, "mona-dev", "website", |r| {
        r["fork"] = json!(true);
        r["description"] = json!("Acme public site and docs");
    });
    set_parent(st, "mona-dev/website", "acme/website");
    st.new_repos.apart.push(("mona-dev/website".into(), 3, 12));
    // One where the user can only look, so changes need a fork.
    let _ = add(st, "linus-k", "orbit", |r| {
        r["owner"]["type"] = json!("User");
        r["description"] = json!("Orbital mechanics for small teams");
        r["permissions"] = json!({ "admin": false, "maintain": false, "push": false, "triage": false, "pull": true });
    });
    if let Some(cli) = st.repos.get_mut("moonbase/cli") {
        cli["is_template"] = json!(true);
    }
}

fn set_parent(st: &mut DemoState, fork: &str, parent: &str) {
    let from = st.repos.get(parent).cloned().unwrap_or_default();
    if let Some(repo) = st.repos.get_mut(fork) {
        repo["parent"] =
            json!({ "full_name": parent, "default_branch": from["default_branch"], "owner": from["owner"] });
    }
}

fn add(st: &mut DemoState, owner: &str, name: &str, edit: impl FnOnce(&mut Value)) -> Value {
    st.next_id += 1;
    let kind = if owner == "mona-dev" { "User" } else { "Organization" };
    let full = format!("{owner}/{name}");
    let mut repo = json!({
        "id": st.next_id, "node_id": format!("R_{}", st.next_id), "name": name, "full_name": full,
        "owner": data::user(1, owner, owner, kind), "private": false, "fork": false, "archived": false,
        "html_url": format!("https://github.com/{full}"), "description": null, "default_branch": "main",
        "language": null, "stargazers_count": 0, "forks_count": 0, "subscribers_count": 1, "open_issues_count": 0,
        "topics": [], "created_at": data::now_iso(), "pushed_at": data::now_iso(), "updated_at": data::now_iso(),
        "visibility": "public", "permissions": {"admin": true, "maintain": true, "push": true, "triage": true, "pull": true},
    });
    edit(&mut repo);
    st.repos.insert(full, repo.clone());
    repo
}

/// Why GitHub wouldn't make this repository.
fn refusal(st: &DemoState, owner: &str, name: &str, private: bool) -> Option<(u16, Value)> {
    let no = |message: &str, errors: Value| Some((422, json!({ "message": message, "errors": errors })));
    if owner == "moonbase" && !private {
        return no("Organization members may only create private repositories.", json!([]));
    }
    if name.is_empty() || st.repos.keys().any(|r| r.eq_ignore_ascii_case(&format!("{owner}/{name}"))) {
        let error =
            json!([{ "resource": "Repository", "field": "name", "message": "name already exists on this account" }]);
        return no("Repository creation failed.", error);
    }
    None
}

/// A fork GitHub is still working on.
pub fn is_missing(st: &DemoState, repo: &str) -> bool {
    st.new_repos.copying.iter().any(|(r, since)| r == repo && since.elapsed() < COPYING)
}

pub fn is_empty(st: &DemoState, repo: &str) -> bool {
    // With `OXEL_GIT`, a push fills it.
    let pushed = || on_disk(repo).is_some_and(|dir| !git(&["-C", &dir, "for-each-ref", "--count=1"]).is_empty());
    st.new_repos.empty.iter().any(|r| r == repo) && !pushed()
}

/// The bare repository that stands for one of GitHub's, if `OXEL_GIT` names a folder for them.
fn on_disk(repo: &str) -> Option<String> {
    std::env::var("OXEL_GIT").ok().map(|folder| format!("{folder}/{repo}.git"))
}

fn git(args: &[&str]) -> String {
    let out = std::process::Command::new("git").args(args).output();
    out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

pub fn handle(st: &mut DemoState, method: &str, segs: &[&str], body: &str) -> Option<(u16, Value)> {
    let body: Value = serde_json::from_str(body).unwrap_or_default();
    let text = |key: &str| body[key].as_str().unwrap_or_default().to_string();
    let private = body["private"].as_bool().unwrap_or(false);
    let visibility = if private { "private" } else { "public" };
    match (method, segs) {
        ("GET", ["user", "orgs"]) => {
            let org = |id, login| data::user(id, login, login, "Organization");
            Some((200, json!([org(1000, "acme"), org(1001, "moonbase")])))
        }
        ("GET", ["gitignore", "templates"]) => {
            Some((200, json!(["C++", "Go", "Java", "Node", "Python", "Rails", "Rust", "Swift", "Unity"])))
        }
        ("GET", ["licenses"]) => {
            let one = |key: &str, id: &str, name: &str| json!({ "key": key, "spdx_id": id, "name": name });
            Some((
                200,
                json!([
                    one("agpl-3.0", "AGPL-3.0", "GNU Affero General Public License v3.0"),
                    one("apache-2.0", "Apache-2.0", "Apache License 2.0"),
                    one("gpl-3.0", "GPL-3.0", "GNU General Public License v3.0"),
                    one("mit", "MIT", "MIT License"),
                ]),
            ))
        }
        ("POST", ["user", "repos"] | ["orgs", _, "repos"]) => {
            let owner = if segs[0] == "orgs" { segs[1] } else { "mona-dev" };
            let name = text("name");
            if let Some(no) = refusal(st, owner, &name, private) {
                return Some(no);
            }
            let filled = body["auto_init"] == true
                || body["license_template"].is_string()
                || body["gitignore_template"].is_string();
            if !filled {
                st.new_repos.empty.push(format!("{owner}/{name}"));
                if let Some(dir) = on_disk(&format!("{owner}/{name}")) {
                    git(&["init", "-q", "--bare", "-b", "main", &dir]);
                }
            }
            let repo = add(st, owner, &name, |r| {
                (r["private"], r["visibility"]) = (json!(private), json!(visibility));
                r["description"] = body["description"].clone();
            });
            Some((201, repo))
        }
        ("POST", ["repos", _, _, "generate"]) => {
            let (owner, name) = (text("owner"), text("name"));
            if let Some(no) = refusal(st, &owner, &name, private) {
                return Some(no);
            }
            let repo = add(st, &owner, &name, |r| {
                (r["private"], r["visibility"]) = (json!(private), json!(visibility));
                r["description"] = body["description"].clone();
            });
            Some((201, repo))
        }
        ("GET", ["repos", owner, name, "forks"]) => {
            let parent = format!("{owner}/{name}");
            let mut forks: Vec<_> =
                st.repos.values().filter(|r| r["parent"]["full_name"] == *parent).cloned().collect();
            let people = ["linus-k", "priya-ops", "ada-l", "grace-h", "sam-work", "kay-j"];
            forks.extend(people.iter().enumerate().map(|(i, who)| {
                let at = data::ago(86_400 * (3 + 11 * i as u64));
                json!({
                    "id": 7000 + i, "name": name, "full_name": format!("{who}/{name}"), "fork": true,
                    "owner": data::user(50 + i as u64, who, who, "User"), "stargazers_count": 6 - i, "forks_count": i / 3,
                    "open_issues_count": i, "pushed_at": at, "updated_at": at, "description": null,
                })
            }));
            Some((200, json!(forks)))
        }
        ("POST", ["repos", owner, name, "forks"]) => {
            let from = format!("{owner}/{name}");
            let to = body["organization"].as_str().unwrap_or("mona-dev").to_string();
            let new = body["name"].as_str().unwrap_or(name).to_string();
            if let Some(no) = refusal(st, &to, &new, true) {
                return Some(no);
            }
            let about = st.repos.get(&from)?["description"].clone();
            let _ = add(st, &to, &new, |r| (r["fork"], r["description"]) = (json!(true), about));
            let full = format!("{to}/{new}");
            set_parent(st, &full, &from);
            st.new_repos.copying.push((full.clone(), Instant::now()));
            st.new_repos.apart.push((full.clone(), 0, 0));
            Some((202, st.repos.get(&full)?.clone()))
        }
        ("GET", ["repos", owner, name]) if is_missing(st, &format!("{owner}/{name}")) => {
            Some((404, json!({ "message": "Not Found" })))
        }
        ("GET", ["repos", owner, name, "compare", range]) if range.contains(':') => {
            let repo = format!("{owner}/{name}");
            let (_, ahead, behind) = st.new_repos.apart.iter().find(|(r, ..)| *r == repo)?;
            Some((
                200,
                json!({ "ahead_by": ahead, "behind_by": behind, "status": "diverged", "commits": [], "files": [] }),
            ))
        }
        ("POST", ["repos", owner, name, "merge-upstream"]) => {
            if text("branch") != "main" {
                return Some((409, json!({ "message": "There are merge conflicts" })));
            }
            let repo = format!("{owner}/{name}");
            let (_, ahead, behind) = st.new_repos.apart.iter_mut().find(|(r, ..)| *r == repo)?;
            // The merge is a commit of its own, unless the fork had none.
            *ahead += u64::from(*ahead > 0 && *behind > 0);
            *behind = 0;
            Some((200, json!({ "merge_type": "merge", "base_branch": "acme:main", "message": "Successfully fetched" })))
        }
        ("GET", ["repos", owner, name, rest @ ..]) if !rest.is_empty() && is_empty(st, &format!("{owner}/{name}")) => {
            match rest[0] {
                "git" | "commits" => Some((409, json!({ "message": "Git Repository is empty." }))),
                "contents" | "readme" => Some((404, json!({ "message": "This repository is empty." }))),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The repository whose code stands in for this one: forks and new ones have the rocket's.
pub fn code_of(st: &DemoState, repo: &str) -> Option<&'static str> {
    (st.repos.get(repo)?["id"].as_u64()? > 200 && repo.contains('/')).then_some("acme/rocket")
}

/// The user's forks, for GraphQL.
pub fn my_forks(st: &DemoState) -> Value {
    let mine = st.repos.values().filter(|r| r["fork"] == true && r["owner"]["login"] == "mona-dev");
    let nodes: Vec<_> = mine
        .map(|r| json!({ "nameWithOwner": r["full_name"], "parent": { "nameWithOwner": r["parent"]["full_name"] } }))
        .collect();
    json!({ "data": { "viewer": { "repositories": { "nodes": nodes } } } })
}
