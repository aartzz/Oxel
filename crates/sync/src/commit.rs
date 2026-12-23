//! Changing files on GitHub without a clone: every change is one commit on a branch.

use std::{collections::HashSet, path::PathBuf};

use base64::{Engine as _, prelude::BASE64_STANDARD};
use github::{ApiError, Client, Method};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Created, Want, code, code::encode_path, files, repos::NewFork, wants::encode};

/// GitHub takes no larger files this way.
pub const MAX_UPLOAD: u64 = 25_000_000;

/// The start of the refusal when somebody else changed the same file meanwhile.
pub const MOVED_ON: &str = "somebody changed";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Content {
    Text(String),
    /// A file on this Mac, read when it's sent. The outbox stays small that way.
    Upload(PathBuf),
    /// The file as it is, for one that only moves.
    Same,
    Gone,
}

/// What happens to one file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChange {
    pub path: String,
    /// Where it was, if it moves.
    pub was: Option<String>,
    pub content: Content,
    /// Git's mode, such as `100755` for a program. Only known for files that were there.
    pub mode: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Commit {
    /// Where the branch is, which can be a fork.
    pub repo: String,
    pub branch: String,
    /// The commit that the user saw while writing.
    pub base: String,
    pub message: String,
    pub body: String,
    pub files: Vec<FileChange>,
    /// Makes this branch from `base` and commits there.
    pub new_branch: Option<String>,
    /// Makes this fork first if it isn't there yet. `repo` is the fork then, and `base` a commit of
    /// the repository it comes from: forks share their commits.
    #[serde(default)]
    pub fork: Option<NewFork>,
}

fn not_ready() -> ApiError {
    ApiError::NotReady("it's still copying the repository into your fork".into())
}

fn refuse(message: impl Into<String>) -> ApiError {
    ApiError::Status { status: 409, message: message.into() }
}

impl FileChange {
    /// The paths that aren't there any more afterwards.
    fn removed(&self) -> Option<&str> {
        match &self.content {
            Content::Gone => Some(&self.path),
            _ => self.was.as_deref().filter(|was| *was != self.path),
        }
    }

    fn bytes(&self, client: &Client, commit: &Commit) -> Result<Option<Vec<u8>>, ApiError> {
        match &self.content {
            Content::Gone => Ok(None),
            Content::Text(text) => Ok(Some(text.clone().into_bytes())),
            Content::Upload(file) => {
                let name = file.file_name().unwrap_or_default().to_string_lossy();
                let size = std::fs::metadata(file).map_err(|_| refuse(format!("{name} is gone from this Mac")))?.len();
                if size > MAX_UPLOAD {
                    return Err(refuse(format!("{name} is larger than 25 MB")));
                }
                std::fs::read(file).map(Some).map_err(|e| refuse(format!("{name} can't be read: {e}")))
            }
            Content::Same => {
                let was = self.was.as_deref().unwrap_or(&self.path);
                let blob = file_at(client, &commit.repo, was, &commit.base)?;
                let sha = blob["sha"].as_str().unwrap_or_default();
                let blob: Value = client.get(&format!("/repos/{}/git/blobs/{sha}", commit.repo))?;
                let text = blob["content"].as_str().unwrap_or_default().replace(['\n', '\r'], "");
                BASE64_STANDARD.decode(text).map(Some).map_err(|_| refuse(format!("{was} can't be read")))
            }
        }
    }
}

fn file_at(client: &Client, repo: &str, path: &str, rev: &str) -> Result<Value, ApiError> {
    client.get(&format!("/repos/{repo}/contents/{}?ref={}", encode_path(path), encode(rev)))
}

impl Commit {
    pub fn lands_on(&self) -> &str {
        self.new_branch.as_deref().unwrap_or(&self.branch)
    }

    fn full_message(&self) -> String {
        if self.body.trim().is_empty() { self.message.clone() } else { format!("{}\n\n{}", self.message, self.body) }
    }

    fn head_of(&self, client: &Client, branch: &str) -> Result<String, ApiError> {
        let found: Value = client.get(&format!("/repos/{}/git/ref/heads/{}", self.repo, encode_path(branch)))?;
        found["object"]["sha"].as_str().map(String::from).ok_or_else(|| refuse("this branch has no commit"))
    }

    fn make_fork(&self, client: &Client) -> Result<(), ApiError> {
        let Some(fork) = &self.fork else { return Ok(()) };
        match client.get::<Value>(&format!("/repos/{}", self.repo)) {
            Err(ApiError::NotFound) => match fork.send(client) {
                Ok(_) => Err(not_ready()),
                // It was asked for before, and isn't there yet.
                Err(ApiError::Status { message, .. }) if message.contains("already exists") => Err(not_ready()),
                Err(e) => Err(e),
            },
            answer => answer.map(drop),
        }
    }

    /// The commit to build on. A branch that moved on is fine as long as nobody touched the same
    /// files.
    fn parent(&self, client: &Client) -> Result<String, ApiError> {
        if let Some(new) = &self.new_branch {
            let body = json!({ "ref": format!("refs/heads/{new}"), "sha": self.base });
            return match client.write(Method::POST, &format!("/repos/{}/git/refs", self.repo), Some(&body)) {
                Ok(_) => Ok(self.base.clone()),
                // From an earlier try, or somebody else's.
                Err(e) => match self.head_of(client, new) {
                    Ok(head) if head == self.base => Ok(head),
                    Ok(_) => Err(refuse(format!("there is a branch called {new} already"))),
                    // The fork has a name, but no commits.
                    Err(_) if self.fork.is_some() && matches!(e, ApiError::Status { status: 409, .. }) => {
                        Err(not_ready())
                    }
                    Err(_) => Err(e),
                },
            };
        }
        let head = self.head_of(client, &self.branch)?;
        if head == self.base {
            return Ok(head);
        }
        let between: Value = client.get(&format!("/repos/{}/compare/{}...{head}", self.repo, self.base))?;
        let mine: HashSet<&str> =
            self.files.iter().flat_map(|f| [Some(&*f.path), f.was.as_deref()]).flatten().collect();
        let files = between["files"].as_array().map(Vec::as_slice).unwrap_or_default();
        let names = files.iter().flat_map(|f| [f["filename"].as_str(), f["previous_filename"].as_str()]).flatten();
        // GitHub names 300 files at most. With more, nobody knows.
        match names.into_iter().find(|name| mine.contains(name)) {
            Some(name) => Err(refuse(format!("{MOVED_ON} {name} on {} meanwhile", self.branch))),
            None if files.len() >= 300 || between["status"] != "ahead" => {
                Err(refuse(format!("{MOVED_ON} a lot on {} meanwhile", self.branch)))
            }
            None => Ok(head),
        }
    }

    pub(crate) fn send(&self, client: &Client) -> Result<Option<Created>, ApiError> {
        // What can't be read fails before a branch is made.
        let mut contents = vec![];
        for file in &self.files {
            let on_github = file.content == Content::Same;
            contents.push(if on_github { None } else { file.bytes(client, self)? });
        }
        self.make_fork(client)?;
        for (file, bytes) in self.files.iter().zip(&mut contents) {
            if file.content == Content::Same {
                *bytes = file.bytes(client, self)?;
            }
        }
        let parent = self.parent(client)?;
        // GitHub signs commits made the first way, but it takes the executable bit off.
        if self.files.iter().all(|f| f.mode.as_deref().is_none_or(|mode| mode == "100644")) {
            self.send_signed(client, &parent, &contents)?;
        } else {
            self.send_tree(client, &parent, &contents)?;
        }
        Ok(Some(Created { number: 0, repo: self.repo.clone(), is_pr: false }))
    }

    fn send_signed(&self, client: &Client, parent: &str, contents: &[Option<Vec<u8>>]) -> Result<(), ApiError> {
        let added = self.files.iter().zip(contents).filter_map(|(file, bytes)| {
            Some(json!({ "path": file.path, "contents": BASE64_STANDARD.encode(bytes.as_ref()?) }))
        });
        let removed = self.files.iter().filter_map(FileChange::removed).map(|path| json!({ "path": path }));
        let input = json!({
            "branch": { "repositoryNameWithOwner": self.repo, "branchName": self.lands_on() },
            "message": { "headline": self.message, "body": self.body },
            "expectedHeadOid": parent,
            "fileChanges": { "additions": added.collect::<Vec<_>>(), "deletions": removed.collect::<Vec<_>>() },
        });
        let query = "mutation CommitFiles($input: CreateCommitOnBranchInput!) { \
                     createCommitOnBranch(input: $input) { commit { oid } } }";
        client.graphql::<Value>(query, json!({ "input": input })).map(drop)
    }

    fn send_tree(&self, client: &Client, parent: &str, contents: &[Option<Vec<u8>>]) -> Result<(), ApiError> {
        let post = |path: &str, body: Value| -> Result<String, ApiError> {
            let answer = client.write(Method::POST, &format!("/repos/{}/git/{path}", self.repo), Some(&body))?;
            let answer: Value = serde_json::from_str(&answer)?;
            answer["sha"].as_str().map(String::from).ok_or_else(|| refuse("GitHub's answer has no commit in it"))
        };
        let mut tree = vec![];
        for (file, bytes) in self.files.iter().zip(contents) {
            if let Some(path) = file.removed() {
                tree.push(json!({ "path": path, "mode": "100644", "type": "blob", "sha": null }));
            }
            if let Some(bytes) = bytes {
                let blob = json!({ "content": BASE64_STANDARD.encode(bytes), "encoding": "base64" });
                let mode = file.mode.as_deref().unwrap_or("100644");
                tree.push(json!({ "path": file.path, "mode": mode, "type": "blob", "sha": post("blobs", blob)? }));
            }
        }
        let tree = post("trees", json!({ "base_tree": parent, "tree": tree }))?;
        let commit = json!({ "message": self.full_message(), "tree": tree, "parents": [parent] });
        let commit = post("commits", commit)?;
        // Without `force`, GitHub refuses if somebody was faster.
        let branch = format!("/repos/{}/git/refs/heads/{}", self.repo, encode_path(self.lands_on()));
        client.write(Method::PATCH, &branch, Some(&json!({ "sha": commit }))).map(drop)
    }

    /// Whether the commit is there after an answer that got lost: the last one of the branch, with
    /// this message and these files.
    pub(crate) fn recover(&self, client: &Client, since: u64) -> Option<Created> {
        let last: Value = client.get(&format!("/repos/{}/commits/{}", self.repo, encode_path(self.lands_on()))).ok()?;
        let made = crate::action::parse_iso_unix(last["commit"]["committer"]["date"].as_str()?)?;
        let names: HashSet<&str> = last["files"].as_array()?.iter().filter_map(|f| f["filename"].as_str()).collect();
        let same = last["commit"]["message"].as_str()?.trim_end() == self.full_message().trim_end()
            && self.files.iter().all(|f| names.contains(&*f.path));
        (same && made >= since).then(|| Created { number: 0, repo: self.repo.clone(), is_pr: false })
    }

    /// The saved pages that show something else now.
    pub(crate) fn touches(&self) -> Vec<Want> {
        let (repo, rev) = (&self.repo, self.lands_on());
        let mut wants = vec![code::tree(repo, rev, true), code::commits(repo, rev, "", 1)];
        for path in self.files.iter().flat_map(|f| [Some(&f.path), f.was.as_ref()]).flatten() {
            let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
            wants.extend([code::contents(repo, rev, folder), code::blob_raw(repo, rev, path)]);
            wants.extend([code::blob_html(repo, rev, path), files::editing(repo, rev, path)]);
            if path.to_ascii_lowercase().starts_with("readme") {
                wants.push(code::readme(repo, rev));
            }
            wants.push(code::commits(repo, rev, path, 1));
        }
        let mut seen = HashSet::new();
        wants.retain(|want| seen.insert(want.key()));
        wants
    }
}
