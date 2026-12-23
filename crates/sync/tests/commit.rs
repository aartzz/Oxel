//! Tests for changing files on GitHub without a clone.

use std::{
    path::Path,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    models::User,
    vault::{MemoryVault, Vault},
};
use serde_json::{Value, json};
use store::{OutboxState, Store};
use sync::{
    Action, Config, Created, Engine,
    commit::{Commit, Content, FileChange, MOVED_ON},
};
use testkit::FakeGitHub;

const HEAD: &str = "/repos/acme/app/git/ref/heads/main";

struct World {
    /// First, so it is dropped before the server it still asks things.
    engine: Engine,
    github: FakeGitHub,
    store: Arc<Store>,
    dir: tempfile::TempDir,
}

impl World {
    fn new() -> Self {
        let github = FakeGitHub::start();
        let vault = Arc::new(MemoryVault::default());
        let access = github.add_user(1, "ana");
        let tokens = Tokens { access, refresh: None, expires_at: Some(now() + 9999), scopes: String::new() };
        vault.save(1, &tokens).unwrap();
        github.set("/notifications", json!([]));
        github.set(HEAD, json!({ "object": { "sha": "base" } }));
        github.on_graphql("CommitFiles", json!({ "data": { "createCommitOnBranch": { "commit": { "oid": "new" } } } }));
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "ana".into(), ..Default::default() }).unwrap();
        let mut config = Config::new(dir.path().into());
        config.web = github.url();
        config.api = github.url();
        Self { engine: Engine::start(store.clone(), vault, config), github, store, dir }
    }

    /// Sends it, and waits for what became of it.
    #[track_caller]
    fn commit(&self, commit: Commit) -> Result<Created, String> {
        let id = self.engine.create(1, Action::Commit(Box::new(commit))).unwrap();
        let start = Instant::now();
        loop {
            if let Some(created) = self.store.setting(&format!("created:{id}")).unwrap() {
                return Ok(created);
            }
            let failed = self.store.outbox(Some(1)).unwrap().into_iter().find(|e| e.state == OutboxState::Failed);
            if let Some(entry) = failed {
                return Err(entry.error.unwrap_or_default());
            }
            assert!(start.elapsed() < Duration::from_secs(8), "no answer");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn sent(&self, method: &str, path: &str) -> Vec<Value> {
        let requests = self.github.requests().into_iter();
        let these = requests.filter(|r| r.method == method && r.path == path);
        these.filter_map(|r| serde_json::from_str(&r.body).ok()).collect()
    }

    fn mutation(&self) -> Value {
        let sent = self.sent("POST", "/graphql");
        let of = |v: &&Value| v["query"].as_str().is_some_and(|q| q.contains("CommitFiles"));
        sent.iter().rfind(of).expect("no commit was sent")["variables"]["input"].clone()
    }
}

fn text(path: &str, text: &str) -> FileChange {
    FileChange { path: path.into(), was: None, content: Content::Text(text.into()), mode: None }
}

fn change(files: Vec<FileChange>) -> Commit {
    Commit {
        repo: "acme/app".into(),
        branch: "main".into(),
        base: "base".into(),
        message: "Change things".into(),
        body: "Because.".into(),
        files,
        new_branch: None,
        fork: None,
    }
}

#[test]
fn several_files_are_one_commit() {
    let world = World::new();
    let upload = world.dir.path().join("logo.png");
    std::fs::write(&upload, [0, 159, 146, 150]).unwrap();
    let files = vec![
        text("a.txt", "hi\n"),
        FileChange { was: Some("old/b.txt".into()), ..text("new/b.txt", "moved") },
        FileChange { content: Content::Gone, ..text("c.txt", "") },
        FileChange { content: Content::Upload(upload), ..text("img/logo.png", "") },
    ];
    let created = world.commit(change(files)).unwrap();
    assert_eq!(created, Created { number: 0, repo: "acme/app".into(), is_pr: false });
    let sent = world.mutation();
    assert_eq!(sent["branch"], json!({ "repositoryNameWithOwner": "acme/app", "branchName": "main" }));
    assert_eq!((&sent["expectedHeadOid"], &sent["message"]["body"]), (&json!("base"), &json!("Because.")));
    let added = json!([
        { "path": "a.txt", "contents": "aGkK" },
        { "path": "new/b.txt", "contents": "bW92ZWQ=" },
        { "path": "img/logo.png", "contents": "AJ+Slg==" },
    ]);
    let changes = json!({ "additions": added, "deletions": [{ "path": "old/b.txt" }, { "path": "c.txt" }] });
    assert_eq!(sent["fileChanges"], changes);
}

#[test]
fn a_new_branch_starts_where_the_user_was() {
    let world = World::new();
    world.github.on_write("POST", "/repos/acme/app/git/refs", 201, json!({}));
    let commit = Commit { new_branch: Some("ana-patch-1".into()), ..change(vec![text("a.txt", "hi")]) };
    world.commit(commit).unwrap();
    let refs = world.sent("POST", "/repos/acme/app/git/refs");
    assert_eq!(refs, [json!({ "ref": "refs/heads/ana-patch-1", "sha": "base" })]);
    assert_eq!(world.mutation()["branch"]["branchName"], "ana-patch-1");
}

#[test]
fn a_program_stays_one() {
    let world = World::new();
    for (kind, sha) in [("blobs", "blob"), ("trees", "tree"), ("commits", "commit")] {
        world.github.on_write("POST", &format!("/repos/acme/app/git/{kind}"), 201, json!({ "sha": sha }));
    }
    world.github.on_write("PATCH", "/repos/acme/app/git/refs/heads/main", 200, json!({}));
    let run =
        FileChange { was: Some("run.sh".into()), mode: Some("100755".into()), ..text("bin/run.sh", "#!/bin/sh\n") };
    world.commit(change(vec![run])).unwrap();
    let tree = &world.sent("POST", "/repos/acme/app/git/trees")[0];
    let moved = json!([
        { "path": "run.sh", "mode": "100644", "type": "blob", "sha": null },
        { "path": "bin/run.sh", "mode": "100755", "type": "blob", "sha": "blob" },
    ]);
    assert_eq!((&tree["tree"], &tree["base_tree"]), (&moved, &json!("base")));
    let commit = &world.sent("POST", "/repos/acme/app/git/commits")[0];
    assert_eq!(commit["message"], "Change things\n\nBecause.");
    assert_eq!(world.sent("PATCH", "/repos/acme/app/git/refs/heads/main"), [json!({ "sha": "commit" })]);
}

#[test]
fn a_branch_that_moved_on_is_only_in_the_way_if_it_changed_the_same_file() {
    let world = World::new();
    world.github.set(HEAD, json!({ "object": { "sha": "later" } }));
    let between = |name: &str| json!({ "status": "ahead", "files": [{ "filename": name }] });
    world.github.set("/repos/acme/app/compare/base...later", between("other.txt"));
    world.commit(change(vec![text("a.txt", "hi")])).unwrap();
    assert_eq!(world.mutation()["expectedHeadOid"], "later");

    world.github.clear_requests();
    world.github.set("/repos/acme/app/compare/base...later", between("a.txt"));
    let why = world.commit(change(vec![text("a.txt", "hi")])).unwrap_err();
    assert!(why.contains(MOVED_ON) && why.contains("a.txt"), "{why}");
    assert!(world.sent("POST", "/graphql").iter().all(|v| !v["query"].as_str().unwrap().contains("CommitFiles")));
}

#[test]
fn a_file_that_is_gone_from_this_mac_stops_it_before_a_branch_is_made() {
    let world = World::new();
    let gone = FileChange { content: Content::Upload(Path::new("/nowhere/logo.png").into()), ..text("logo.png", "") };
    let why = world.commit(Commit { new_branch: Some("b".into()), ..change(vec![gone]) }).unwrap_err();
    assert!(why.contains("logo.png is gone from this Mac"), "{why}");
    assert!(world.sent("POST", "/repos/acme/app/git/refs").is_empty());
}

#[test]
fn a_lost_answer_is_looked_up_and_never_sent_twice() {
    let world = World::new();
    world.github.on_graphql("CommitFiles", json!({ "errors": [{ "message": "Something went wrong" }] }));
    world.github.fail_next("POST", "/graphql", 502, &[], json!({}));
    let last = |message: &str| {
        json!({
            "commit": { "message": message, "committer": { "date": "2999-01-01T00:00:00Z" } },
            "files": [{ "filename": "a.txt" }],
        })
    };
    world.github.set("/repos/acme/app/commits/main", last("Change things\n\nBecause."));
    let created = world.commit(change(vec![text("a.txt", "hi")])).unwrap();
    assert_eq!(created.repo, "acme/app");
    assert_eq!(world.sent("POST", "/graphql").len(), 1);

    // Somebody else's commit is not taken for this one.
    world.github.set("/repos/acme/app/commits/main", last("Another change"));
    world.github.fail_next("POST", "/graphql", 502, &[], json!({}));
    assert!(world.commit(change(vec![text("a.txt", "hi")])).is_err());
}
