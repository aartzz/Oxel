//! Commits made in the demo. Every branch has the rocket's files until something is committed to it. From
//! then on its last commit has a set of files of its own, kept here by the commit's name.

use std::collections::{BTreeMap, HashMap};

use base64::prelude::{BASE64_STANDARD, Engine as _};
use serde_json::{Value, json};

use super::{DemoState, code, data, repos};

/// Somebody else commits to this file as soon as it's opened for editing, so that saving it conflicts.
const CONTESTED: &str = "docs/runbook.md";
/// The demo's program: its executable bit has to survive.
pub const PROGRAMS: [&str; 1] = ["scripts/launch.sh"];

#[derive(Debug, Clone, PartialEq, Eq)]
struct File {
    bytes: Vec<u8>,
    mode: String,
}

impl File {
    fn sha(&self) -> String {
        code::blob_sha(&String::from_utf8_lossy(&self.bytes))
    }

    fn text(&self) -> Option<&str> {
        std::str::from_utf8(&self.bytes).ok().filter(|t| !t.contains('\0'))
    }
}

type Files = BTreeMap<String, File>;

struct Commit {
    files: Files,
    parent: String,
    message: String,
    author: Value,
    date: String,
}

#[derive(Default)]
pub struct DemoFiles {
    commits: HashMap<String, Commit>,
    /// What `git/blobs` and `git/trees` were given, until a commit names them.
    blobs: HashMap<String, Vec<u8>>,
    trees: HashMap<String, Files>,
    contested: bool,
}

/// Files the other demo pages don't need: a program, and one that somebody else edits too.
pub fn add_files(files: &mut BTreeMap<String, String>) {
    let run = "#!/bin/sh\nset -eu\n\necho \"Counting down\"\nfor n in 3 2 1; do\n\techo \"$n\"\n\tsleep 1\ndone\n";
    files.insert(PROGRAMS[0].into(), run.into());
    let runbook = "# Runbook\n\n1. Close the valves.\n2. Call the range officer.\n3. Start the countdown.\n\n\
                   ## After the launch\n\n- [ ] Save the telemetry\n- [ ] Write the report\n";
    files.insert(CONTESTED.into(), runbook.into());
}

fn answer(status: u16, body: Value) -> Option<(u16, Value)> {
    Some((status, body))
}

fn not_found() -> Option<(u16, Value)> {
    answer(404, json!({ "message": "Not Found" }))
}

/// Whether this repository has files in the demo.
fn has_code(st: &DemoState, repo: &str) -> bool {
    repo == "acme/rocket" || repos::code_of(st, repo).is_some()
}

/// The commit a branch, or a name such as `HEAD`, points at.
fn resolve(st: &DemoState, repo: &str, rev: &str) -> Option<String> {
    let name = if matches!(rev, "" | "HEAD") { "main" } else { rev.trim_start_matches("refs/heads/") };
    if let Some(branch) = st.code.branch(repo, name) {
        return Some(branch.sha.clone());
    }
    let known = st.files.commits.contains_key(name) || code::is_commit(&st.code, name);
    known.then(|| name.to_string())
}

fn files_at(st: &DemoState, sha: &str) -> Files {
    if let Some(commit) = st.files.commits.get(sha) {
        return commit.files.clone();
    }
    let file = |(path, text): (&String, &String)| {
        let mode = if PROGRAMS.contains(&path.as_str()) { "100755" } else { "100644" };
        let bytes = super::samples::bytes(path).map_or_else(|| text.clone().into_bytes(), <[u8]>::to_vec);
        (path.clone(), File { bytes, mode: mode.into() })
    };
    st.code.files.iter().map(file).collect()
}

fn commit(st: &mut DemoState, files: Files, parent: &str, message: String, author: &Value) -> String {
    let sha = format!("{:040x}", 0xf11e_0000_u64 + st.next_id());
    let made = Commit { files, parent: parent.into(), message, author: author.clone(), date: data::now_iso() };
    st.files.commits.insert(sha.clone(), made);
    sha
}

/// What differs, as GitHub lists the files of a commit. Moves aren't recognized.
fn changes(old: &Files, new: &Files) -> Vec<Value> {
    let mut paths: Vec<&String> = old.keys().chain(new.keys()).collect();
    paths.sort();
    paths.dedup();
    let one = |path: &String| {
        let (was, is) = (old.get(path), new.get(path));
        if was == is {
            return None;
        }
        let status = match (was, is) {
            (None, _) => "added",
            (_, None) => "removed",
            _ => "modified",
        };
        let text = |file: Option<&File>| file.map_or(Some(String::new()), |f| f.text().map(String::from));
        let mut patch = Value::Null;
        let (mut plus, mut minus) = (0, 0);
        if let (Some(was), Some(is)) = (text(was), text(is)) {
            let diff = similar::TextDiff::from_lines(&was, &is).unified_diff().context_radius(3).to_string();
            let lines = diff.lines().skip_while(|l| !l.starts_with("@@"));
            plus = lines.clone().filter(|l| l.starts_with('+')).count();
            minus = lines.filter(|l| l.starts_with('-')).count();
            patch = json!(diff.trim_end_matches('\n'));
        }
        let sha = is.or(was).map(File::sha);
        Some(json!({
            "filename": path, "status": status, "sha": sha, "patch": patch,
            "additions": plus, "deletions": minus, "changes": plus + minus,
        }))
    };
    paths.into_iter().filter_map(one).collect()
}

fn commit_json(sha: &str, commit: &Commit) -> Value {
    let who = json!({ "name": commit.author["login"], "email": "demo@example.invalid", "date": commit.date });
    json!({
        "sha": sha, "html_url": format!("https://github.com/acme/rocket/commit/{sha}"),
        "commit": {
            "message": commit.message, "author": who, "committer": who, "comment_count": 0,
            "verification": { "verified": true, "reason": "valid" },
        },
        "author": commit.author, "committer": commit.author, "parents": [{ "sha": commit.parent }],
    })
}

/// The demo's own commits from `sha` back to where they started, newest first, and that start.
fn log<'a>(st: &'a DemoState, sha: &str) -> (Vec<(String, &'a Commit)>, String) {
    let (mut list, mut at) = (vec![], sha.to_string());
    while let Some(commit) = st.files.commits.get(&at) {
        let name = std::mem::replace(&mut at, commit.parent.clone());
        list.push((name, commit));
    }
    (list, at)
}

/// The files that a pull request from `head` to `base` changes.
pub fn between(st: &DemoState, repo: &str, base: &str, head: &str) -> Vec<Value> {
    let (owner, branch) = head.split_once(':').unwrap_or((repo.split('/').next().unwrap_or_default(), head));
    let from = format!("{owner}/{}", repo.rsplit('/').next().unwrap_or_default());
    let Some((base, head)) = resolve(st, repo, base).zip(resolve(st, &from, branch)) else { return vec![] };
    if !st.files.commits.contains_key(&head) {
        return vec![];
    }
    changes(&files_at(st, &base), &files_at(st, &head))
}

fn reading(st: &DemoState, repo: &str, rest: &[&str], query: &str, accept: Option<&str>) -> Option<(u16, Value)> {
    let param = |name: &str| {
        let value = query.split('&').find_map(|p| p.strip_prefix(name)?.strip_prefix('='));
        value.map(super::pct_decode_lossy).unwrap_or_default()
    };
    let join = |parts: &[&str]| parts.iter().map(|s| super::pct_decode_lossy(s)).collect::<Vec<_>>().join("/");
    // Only what somebody committed to. The rest is answered as it always was.
    let own = |rev: &str| resolve(st, repo, rev).filter(|sha| st.files.commits.contains_key(sha));
    let raw = accept.is_some_and(|a| a.contains("raw+json"));
    let html = accept.is_some_and(|a| a.contains("html+json"));
    match rest {
        ["git", "trees", rev @ ..] => {
            let sha = own(&join(rev))?;
            let files = files_at(st, &sha);
            let mut dirs = std::collections::BTreeSet::new();
            for path in files.keys() {
                dirs.extend(path.match_indices('/').map(|(i, _)| path[..i].to_string()));
            }
            let blob = |(path, f): (&String, &File)| json!({ "path": path, "mode": f.mode, "type": "blob", "sha": f.sha(), "size": f.bytes.len() });
            let mut tree: Vec<Value> = files.iter().map(blob).collect();
            tree.extend(dirs.iter().map(|d| json!({ "path": d, "mode": "040000", "type": "tree", "sha": sha })));
            answer(200, json!({ "sha": sha, "tree": tree, "truncated": false }))
        }
        ["git", "blobs", sha] => {
            let sets = st.files.commits.values().map(|c| c.files.clone()).chain([files_at(st, "")]);
            let found = sets.flat_map(Files::into_values).find(|f| f.sha() == *sha);
            let Some(file) = found else { return not_found() };
            if raw {
                let encoded = || format!("{}{}", crate::RAW_BYTES, BASE64_STANDARD.encode(&file.bytes));
                return answer(200, json!(file.text().map_or_else(encoded, str::to_string)));
            }
            let content = BASE64_STANDARD.encode(&file.bytes);
            answer(200, json!({ "sha": sha, "size": file.bytes.len(), "encoding": "base64", "content": content }))
        }
        ["readme"] => {
            let files = files_at(st, &own(&param("ref"))?);
            let Some(text) = files.get("README.md").and_then(File::text) else { return not_found() };
            answer(200, if html { json!(markdown(text)) } else { json!({ "name": "README.md", "path": "README.md" }) })
        }
        ["contents", path @ ..] => {
            let (path, files) = (join(path), files_at(st, &own(&param("ref"))?));
            let about = |path: &str, file: &File| {
                json!({
                    "name": path.rsplit('/').next(), "path": path, "sha": file.sha(), "size": file.bytes.len(),
                    "type": "file", "html_url": format!("https://github.com/{repo}/blob/main/{path}"),
                })
            };
            if let Some(file) = files.get(&path) {
                let text = String::from_utf8_lossy(&file.bytes);
                if raw || html {
                    return answer(200, json!(if raw { text.into_owned() } else { markdown(&text) }));
                }
                let mut one = about(&path, file);
                (one["encoding"], one["content"]) = (json!("base64"), json!(BASE64_STANDARD.encode(&file.bytes)));
                return answer(200, one);
            }
            let prefix = if path.is_empty() { String::new() } else { format!("{path}/") };
            let mut items: BTreeMap<String, Value> = BTreeMap::new();
            for (full, file) in &files {
                let Some(rest) = full.strip_prefix(&prefix) else { continue };
                match rest.split_once('/') {
                    None => drop(items.insert(rest.into(), about(full, file))),
                    Some((dir, _)) => {
                        let path = format!("{prefix}{dir}");
                        items.insert(dir.into(), json!({ "name": dir, "path": path, "size": 0, "type": "dir" }));
                    }
                }
            }
            if items.is_empty() { not_found() } else { answer(200, items.into_values().collect()) }
        }
        ["commits"] => {
            let (path, sha) = (param("path"), own(&param("sha"))?);
            let touches = |c: &Commit| {
                let inside = |f: &Value| f["filename"].as_str().is_some_and(|name| name.starts_with(&path));
                changes(&files_at(st, &c.parent), &c.files).iter().any(inside)
            };
            let (own, _) = log(st, &sha);
            let mut list: Vec<Value> =
                own.iter().filter(|(_, c)| touches(c)).map(|(sha, c)| commit_json(sha, c)).collect();
            list.extend(st.code.commits.iter().cloned());
            let (author, since) = (param("author"), param("since"));
            list.retain(|c| {
                let day = c["commit"]["committer"]["date"].as_str().unwrap_or_default();
                (author.is_empty() || c["author"]["login"] == *author) && day >= since.as_str()
            });
            answer(200, json!(list))
        }
        ["commits", rev @ ..] if !matches!(rev, [.., "check-runs" | "status"]) => {
            let sha = own(&join(rev))?;
            let commit = &st.files.commits[&sha];
            let files = changes(&files_at(st, &commit.parent), &commit.files);
            let sum = |key: &str| files.iter().filter_map(|f| f[key].as_u64()).sum::<u64>();
            let stats = json!({
                "additions": sum("additions"), "deletions": sum("deletions"), "total": sum("changes"),
            });
            let mut full = commit_json(&sha, commit);
            (full["files"], full["stats"]) = (json!(files), stats);
            answer(200, full)
        }
        ["compare", range @ ..] => {
            let range = join(range);
            let (base, head) = range.split_once("...")?;
            let place = |name: &str| {
                let (owner, branch) = name.split_once(':')?;
                let repo = format!("{owner}/{}", repo.rsplit('/').next()?);
                resolve(st, &repo, branch)
            };
            let base = place(base).or_else(|| resolve(st, repo, base))?;
            let head = place(head).or_else(|| resolve(st, repo, head))?;
            if ![&base, &head].iter().any(|sha| st.files.commits.contains_key(*sha)) {
                return None;
            }
            let (ahead, start) = log(st, &head);
            let (behind, other) = log(st, &base);
            let new: Vec<_> = ahead.iter().take_while(|(sha, _)| *sha != base).collect();
            let old = behind.iter().take_while(|(sha, _)| *sha != head).count();
            let forward = start == base || ahead.iter().any(|(sha, _)| *sha == base);
            let old = if forward { 0 } else { old + usize::from(start != other) };
            let status = match (new.len(), old) {
                (0, 0) => "identical",
                (_, 0) => "ahead",
                (0, _) => "behind",
                _ => "diverged",
            };
            let mut commits: Vec<Value> = new.iter().map(|(sha, c)| commit_json(sha, c)).collect();
            commits.reverse();
            answer(
                200,
                json!({
                    "status": status, "ahead_by": new.len(), "behind_by": old, "total_commits": new.len(),
                    "base_commit": { "sha": base }, "merge_base_commit": { "sha": base }, "commits": commits,
                    "files": changes(&files_at(st, &base), &files_at(st, &head)),
                }),
            )
        }
        _ => None,
    }
}

fn may_push(st: &DemoState, repo: &str) -> bool {
    st.repos.get(repo).is_none_or(|r| r["permissions"]["push"] != false)
}

fn writing(
    st: &mut DemoState,
    method: &str,
    repo: &str,
    rest: &[&str],
    body: &str,
    user: &Value,
) -> Option<(u16, Value)> {
    let body: Value = serde_json::from_str(body).unwrap_or_default();
    let text = |key: &str| body[key].as_str().unwrap_or_default().to_string();
    let no = |message: &str| answer(422, json!({ "message": message }));
    // Forking needs no right to push.
    if rest.first() == Some(&"git") && !may_push(st, repo) {
        return not_found();
    }
    match (method, rest) {
        ("POST", ["git", "refs"]) => {
            let (name, sha) = (text("ref").replacen("refs/heads/", "", 1), text("sha"));
            if st.code.branch(repo, &name).is_some() {
                return no("Reference already exists");
            }
            st.code.restore_branch(repo, name, sha.clone());
            answer(201, json!({ "ref": text("ref"), "object": { "sha": sha } }))
        }
        ("POST", ["git", "blobs"]) => {
            let bytes = BASE64_STANDARD.decode(text("content")).ok()?;
            let sha = code::blob_sha(&String::from_utf8_lossy(&bytes));
            st.files.blobs.insert(sha.clone(), bytes);
            answer(201, json!({ "sha": sha }))
        }
        ("POST", ["git", "trees"]) => {
            let mut files = files_at(st, &text("base_tree"));
            for entry in body["tree"].as_array()? {
                let path = entry["path"].as_str()?.to_string();
                match entry["sha"].as_str() {
                    None if files.remove(&path).is_none() => return no("GitRPC::BadObjectState"),
                    None => {}
                    Some(sha) => {
                        let (bytes, mode) = (st.files.blobs.get(sha)?.clone(), entry["mode"].as_str()?.into());
                        files.insert(path, File { bytes, mode });
                    }
                }
            }
            let sha = format!("{:040x}", 0x73ee_0000_u64 + st.next_id());
            st.files.trees.insert(sha.clone(), files);
            answer(201, json!({ "sha": sha }))
        }
        ("POST", ["git", "commits"]) => {
            let files = st.files.trees.remove(&text("tree"))?;
            let parent = body["parents"][0].as_str()?.to_string();
            answer(201, json!({ "sha": commit(st, files, &parent, text("message"), user) }))
        }
        ("PATCH", ["git", "refs", "heads", branch @ ..]) => {
            let (branch, sha) = (branch.join("/"), text("sha"));
            let head = st.code.branch(repo, &branch)?.sha.clone();
            if st.files.commits.get(&sha).is_none_or(|c| c.parent != head) {
                return no("Update is not a fast forward");
            }
            st.code.restore_branch(repo, branch, sha.clone());
            answer(200, json!({ "object": { "sha": sha } }))
        }
        _ => None,
    }
}

/// REST about files, branches and commits. `None` leaves it to the pages that were there before.
pub fn handle(
    st: &mut DemoState,
    (method, segs, query, body): (&str, &[&str], &str, &str),
    accept: Option<&str>,
    user: &Value,
) -> Option<(u16, Value)> {
    if (method, segs) == ("POST", &["markdown"]) {
        let body: Value = serde_json::from_str(body).ok()?;
        return answer(200, json!(markdown(body["text"].as_str()?)));
    }
    let ["repos", owner, name, rest @ ..] = segs else { return None };
    let repo = format!("{owner}/{name}");
    if !has_code(st, &repo) || repos::is_missing(st, &repo) || repos::is_empty(st, &repo) {
        return None;
    }
    // Forks and new repositories start with one branch.
    if !st.code.branches.contains_key(&repo) {
        st.code.restore_branch(&repo, "main".into(), code::SHA_HEAD.into());
    }
    if method == "GET" { reading(st, &repo, rest, query, accept) } else { writing(st, method, &repo, rest, body, user) }
}

pub fn handle_graphql(st: &mut DemoState, body: &str, user: &Value) -> Option<(u16, Value)> {
    let body: Value = serde_json::from_str(body).ok()?;
    let (query, vars) = (body["query"].as_str()?, &body["variables"]);
    let refuse = |message: &str| answer(200, json!({ "data": null, "errors": [{ "message": message }] }));
    if query.contains("query EditFile") {
        return edit_file(st, vars, user);
    }
    if !query.contains("mutation CommitFiles") {
        return None;
    }
    let input = &vars["input"];
    let repo = input["branch"]["repositoryNameWithOwner"].as_str()?;
    let branch = input["branch"]["branchName"].as_str()?;
    if !has_code(st, repo) || !may_push(st, repo) {
        return refuse("Resource not accessible by integration");
    }
    let Some(head) = st.code.branch(repo, branch) else { return refuse("Could not resolve to a Ref") };
    let (head, protected) = (head.sha.clone(), head.protected);
    if protected {
        return refuse("Changes must be made through a pull request.");
    }
    if input["expectedHeadOid"].as_str() != Some(&head) {
        return refuse(&format!("Expected branch to point to {} but it did not", input["expectedHeadOid"]));
    }
    let mut files = files_at(st, &head);
    for gone in input["fileChanges"]["deletions"].as_array().into_iter().flatten() {
        let path = gone["path"].as_str()?;
        if files.remove(path).is_none() {
            return refuse(&format!("A file with the path {path} doesn't exist"));
        }
    }
    for added in input["fileChanges"]["additions"].as_array().into_iter().flatten() {
        let bytes = BASE64_STANDARD.decode(added["contents"].as_str()?).ok()?;
        // As GitHub does it: the executable bit is lost.
        files.insert(added["path"].as_str()?.into(), File { bytes, mode: "100644".into() });
    }
    let (title, text) = (input["message"]["headline"].as_str()?, input["message"]["body"].as_str().unwrap_or(""));
    let message = if text.is_empty() { title.to_string() } else { format!("{title}\n\n{text}") };
    let sha = commit(st, files, &head, message, user);
    st.code.restore_branch(repo, branch.into(), sha.clone());
    answer(200, json!({ "data": { "createCommitOnBranch": { "commit": { "oid": sha } } } }))
}

fn edit_file(st: &mut DemoState, vars: &Value, user: &Value) -> Option<(u16, Value)> {
    let repo = format!("{}/{}", vars["owner"].as_str()?, vars["name"].as_str()?);
    if !has_code(st, &repo) || repos::is_missing(st, &repo) {
        let error = json!([{ "type": "NOT_FOUND", "message": "Could not resolve to a Repository" }]);
        return answer(200, json!({ "data": { "repository": null }, "errors": error }));
    }
    if !st.code.branches.contains_key(&repo) {
        st.code.restore_branch(&repo, "main".into(), code::SHA_HEAD.into());
    }
    let branch = vars["ref"].as_str()?.trim_start_matches("refs/heads/").to_string();
    let after = |key: &str| vars[key].as_str().and_then(|s| s.split_once(':')).map(|(_, p)| p.to_string());
    let (path, folder) = (after("file")?, after("folder")?);
    let found = st.code.branch(&repo, &branch).map(|b| (b.sha.clone(), b.protected));
    let files = resolve(st, &repo, &branch).map(|sha| files_at(st, &sha)).unwrap_or_default();
    let is_folder = |path: &str| path.is_empty() || files.keys().any(|p| p.starts_with(&format!("{path}/")));
    let file = match files.get(&path) {
        Some(f) => json!({
            "__typename": "Blob", "oid": f.sha(), "isBinary": f.text().is_none(), "isTruncated": false,
            "byteSize": f.bytes.len(), "text": f.text(),
        }),
        None if is_folder(&path) => json!({ "__typename": "Tree" }),
        None => Value::Null,
    };
    let prefix = if folder.is_empty() { String::new() } else { format!("{folder}/") };
    let mut entries: BTreeMap<&str, Value> = BTreeMap::new();
    for (full, file) in &files {
        let Some(rest) = full.strip_prefix(&prefix) else { continue };
        let mode = u32::from_str_radix(&file.mode, 8).unwrap_or(0o100_644);
        match rest.split_once('/') {
            Some((dir, _)) => entries.insert(dir, json!({ "name": dir, "type": "tree", "mode": 0o040_000 })),
            None => entries.insert(rest, json!({ "name": rest, "type": "blob", "mode": mode })),
        };
    }
    let folder = is_folder(&folder).then(|| json!({ "entries": entries.into_values().collect::<Vec<_>>() }));
    let reference = found.map(|(sha, protected)| {
        let rule = protected.then(|| json!({ "viewerCanPush": true, "requiredApprovingReviewCount": 1 }));
        json!({ "name": branch, "target": { "oid": sha }, "refUpdateRule": rule, "rules": { "nodes": [] } })
    });
    let doc = json!({
        "viewer": { "login": user["login"] },
        "repository": {
            "viewerPermission": if may_push(st, &repo) { "WRITE" } else { "READ" }, "isArchived": false,
            "defaultBranchRef": { "name": "main" }, "ref": reference, "file": file, "folder": folder,
        },
    });
    if path == CONTESTED && !std::mem::replace(&mut st.files.contested, true) {
        change_meanwhile(st, &repo, &branch);
    }
    answer(200, json!({ "data": doc }))
}

/// Ada is faster.
fn change_meanwhile(st: &mut DemoState, repo: &str, branch: &str) {
    let Some(head) = st.code.branch(repo, branch).map(|b| b.sha.clone()) else { return };
    let mut files = files_at(st, &head);
    let Some(file) = files.get_mut(CONTESTED) else { return };
    let text =
        String::from_utf8_lossy(&file.bytes).replace("Call the range officer.", "Call Priya, then the range officer.");
    file.bytes = text.into_bytes();
    let ada = data::user(3, "ada-l", "Ada", "User");
    let sha = commit(st, files, &head, "Name who to call".into(), &ada);
    st.code.restore_branch(repo, branch.into(), sha);
}

/// Renders Markdown as GitHub-style HTML with tables, strikethrough, task lists, and heading anchors.
pub(crate) fn markdown(text: &str) -> String {
    use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd, html};
    use std::collections::HashMap;

    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_GFM;
    let raw: Vec<Event<'_>> = Parser::new_ext(text, options).collect();
    let mut events: Vec<Event<'_>> = Vec::with_capacity(raw.len());
    let mut seen_slugs: HashMap<String, usize> = HashMap::new();
    let mut i = 0;
    while i < raw.len() {
        if let Event::Start(Tag::Heading { level, .. }) = raw[i] {
            let start = i + 1;
            let mut end = start;
            while end < raw.len() && !matches!(raw[end], Event::End(TagEnd::Heading(_))) {
                end += 1;
            }
            let slice = &raw[start..end];
            let mut plain = String::new();
            for ev in slice {
                if let Event::Text(s) | Event::Code(s) = ev {
                    plain.push_str(s);
                }
            }
            let mut inner = String::new();
            html::push_html(&mut inner, slice.iter().cloned());
            let base = heading_slug(&plain);
            let count = seen_slugs.entry(base.clone()).or_insert(0);
            let slug = if *count == 0 { base } else { format!("{base}-{}", *count) };
            *count += 1;
            let n = match level {
                HeadingLevel::H1 => 1,
                HeadingLevel::H2 => 2,
                HeadingLevel::H3 => 3,
                HeadingLevel::H4 => 4,
                HeadingLevel::H5 => 5,
                HeadingLevel::H6 => 6,
            };
            let block = format!(
                "<div class=\"markdown-heading\"><h{n}>{inner}</h{n}>\
                 <a id=\"user-content-{slug}\" class=\"anchor\" href=\"#{slug}\"></a></div>\n"
            );
            events.push(Event::Html(block.into()));
            i = (end + 1).min(raw.len());
            continue;
        }
        events.push(raw[i].clone());
        i += 1;
    }
    let mut out = String::with_capacity(text.len() * 3 / 2);
    html::push_html(&mut out, events.into_iter());
    out
}

fn heading_slug(text: &str) -> String {
    text.trim()
        .chars()
        .filter_map(|c| match c {
            c if c.is_alphanumeric() => Some(c.to_ascii_lowercase()),
            ' ' | '-' | '_' => Some('-'),
            _ => None,
        })
        .collect()
}
