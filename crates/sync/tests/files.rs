//! Changing files on the demo GitHub, which really applies commits.

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    models::User,
    vault::{MemoryVault, Vault},
};
use serde::de::DeserializeOwned;
use serde_json::Value;
use store::{OutboxState, Store};
use sync::{
    Action, Config, Created, Engine, Priority, Want, code,
    commit::{Commit, Content, FileChange, MOVED_ON},
    files::{self, Editing, Found},
    repos::NewFork,
};
use testkit::{FakeGitHub, demo};

const ROCKET: &str = "acme/rocket";
const BRANCH: &str = "feat/gimbal-v2";

struct World {
    engine: Engine,
    _github: FakeGitHub,
    store: Arc<Store>,
    dir: tempfile::TempDir,
}

impl World {
    fn new() -> Self {
        let github = FakeGitHub::start();
        demo::install(&github);
        let vault = Arc::new(MemoryVault::default());
        let tokens =
            Tokens { access: "demo-1".into(), refresh: None, expires_at: Some(now() + 9999), scopes: String::new() };
        vault.save(1, &tokens).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "mona-dev".into(), ..Default::default() }).unwrap();
        let mut config = Config::new(dir.path().into());
        (config.web, config.api) = (github.url(), github.url());
        // Also how long it waits before it tries again.
        config.poll_every = Duration::from_millis(500);
        Self { engine: Engine::start(store.clone(), vault, config), _github: github, store, dir }
    }

    #[track_caller]
    fn wait<T>(&self, what: &str, mut done: impl FnMut() -> Option<T>) -> T {
        let start = Instant::now();
        loop {
            if let Some(found) = done() {
                return found;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "no {what}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// What GitHub says now.
    #[track_caller]
    fn text(&self, want: Want) -> Result<String, String> {
        let key = want.key();
        let before = self.store.page(1, &key).unwrap().map(|p| p.fetched_at);
        assert!(before.is_none(), "{key} is saved already");
        self.engine.want(1, want, Priority::Now, 0);
        self.wait(&key, || {
            if let Some(error) = self.engine.page_state(1, &key).error {
                return Some(Err(error));
            }
            self.store.page(1, &key).unwrap().map(|page| Ok(page.body))
        })
    }

    #[track_caller]
    fn get<T: DeserializeOwned>(&self, want: Want) -> T {
        serde_json::from_str(&self.text(want).unwrap()).unwrap()
    }

    #[track_caller]
    fn commit(&self, commit: Commit) -> Result<Created, String> {
        let id = self.engine.create(1, Action::Commit(Box::new(commit))).unwrap();
        self.wait("outcome", || {
            if let Some(created) = self.store.setting(&format!("created:{id}")).unwrap() {
                return Some(Ok(created));
            }
            let failed = self.store.outbox(Some(1)).unwrap().into_iter().find(|e| e.state == OutboxState::Failed);
            failed.map(|entry| Err(entry.error.unwrap_or_default()))
        })
    }

    /// The commit a branch is at, with its files.
    #[track_caller]
    fn last(&self, repo: &str, branch: &str) -> Value {
        self.get(code::commit(repo, branch))
    }
}

fn change(repo: &str, branch: &str, editing: &Editing, files: Vec<FileChange>) -> Commit {
    Commit {
        repo: repo.into(),
        branch: branch.into(),
        base: editing.head().unwrap().into(),
        message: "Change files".into(),
        body: String::new(),
        files,
        new_branch: None,
        fork: None,
    }
}

fn write(path: &str, text: &str) -> FileChange {
    FileChange { path: path.into(), was: None, content: Content::Text(text.into()), mode: None }
}

fn names(commit: &Value) -> Vec<(&str, &str)> {
    let files = commit["files"].as_array().unwrap().iter();
    files.map(|f| (f["filename"].as_str().unwrap(), f["status"].as_str().unwrap())).collect()
}

#[test]
fn moving_adding_and_deleting_in_one_commit() {
    let world = World::new();
    let editing: Editing = world.get(files::editing(ROCKET, BRANCH, "scripts/launch.sh"));
    let Found::Text(text) = editing.found() else { panic!("{:?}", editing.found()) };
    assert!(editing.can_push() && !editing.is_protected());
    assert_eq!((editing.login(), editing.mode("launch.sh").as_deref()), ("mona-dev", Some("100755")));
    let logo = world.dir.path().join("logo.png");
    std::fs::write(&logo, [0, 159, 146, 150]).unwrap();
    let changes = vec![
        FileChange {
            was: Some("scripts/launch.sh".into()),
            mode: editing.mode("launch.sh"),
            ..write("tools/bin/launch.sh", &text.replace("sleep 1", "sleep 2"))
        },
        FileChange { content: Content::Gone, ..write("docs/architecture.md", "") },
        FileChange { content: Content::Upload(logo), ..write("img/logo.png", "") },
    ];
    world.commit(change(ROCKET, BRANCH, &editing, changes)).unwrap();
    let last = world.last(ROCKET, BRANCH);
    let expected = [
        ("docs/architecture.md", "removed"),
        ("img/logo.png", "added"),
        ("scripts/launch.sh", "removed"),
        ("tools/bin/launch.sh", "added"),
    ];
    assert_eq!(names(&last), expected);
    let moved: Editing = world.get(files::editing(ROCKET, BRANCH, "tools/bin/launch.sh"));
    assert_eq!(moved.mode("launch.sh").as_deref(), Some("100755"));
    assert!(matches!(moved.found(), Found::Text(t) if t.contains("sleep 2")));
    let picture: Editing = world.get(files::editing(ROCKET, BRANCH, "img/logo.png"));
    assert_eq!(picture.found(), Found::Binary);
    // The other branches stay as they were.
    let other: Editing = world.get(files::editing(ROCKET, "main", "scripts/launch.sh"));
    assert!(matches!(other.found(), Found::Text(_)) && other.is_protected());
}

#[test]
fn a_protected_branch_takes_a_new_branch() {
    let world = World::new();
    let editing: Editing = world.get(files::editing(ROCKET, "main", "README.md"));
    let mut commit = change(ROCKET, "main", &editing, vec![write("README.md", "# Rocket\n")]);
    let why = world.commit(commit.clone()).unwrap_err();
    assert!(why.contains("pull request"), "{why}");
    let failed = world.store.outbox(Some(1)).unwrap().remove(0);
    world.engine.discard(&failed).unwrap();
    commit.new_branch = Some("mona-dev-patch-1".into());
    world.commit(commit).unwrap();
    let range: Value = world.get(code::compare(ROCKET, "main...mona-dev-patch-1"));
    assert_eq!((names(&range), &range["ahead_by"]), (vec![("README.md", "modified")], &1.into()));
}

#[test]
fn saving_over_somebody_elses_change_is_refused() {
    let world = World::new();
    let path = "docs/runbook.md";
    // Ada changes the file right after this answer.
    let editing: Editing = world.get(files::editing(ROCKET, BRANCH, path));
    let why = world.commit(change(ROCKET, BRANCH, &editing, vec![write(path, "Mine\n")])).unwrap_err();
    assert!(why.contains(MOVED_ON) && why.contains(path), "{why}");
    let text = world.text(code::blob_raw(ROCKET, BRANCH, path)).unwrap();
    assert!(text.contains("Call Priya"), "{text}");
}

#[test]
fn without_the_right_to_push_it_goes_through_a_new_fork() {
    let world = World::new();
    let editing: Editing = world.get(files::editing("linus-k/orbit", "main", "README.md"));
    assert!(!editing.can_push());
    let fork = NewFork {
        from: "linus-k/orbit".into(),
        owner: "mona-dev".into(),
        org: false,
        name: "orbit".into(),
        default_branch_only: true,
    };
    let commit = Commit {
        new_branch: Some("patch-1".into()),
        fork: Some(fork),
        ..change("mona-dev/orbit", "main", &editing, vec![write("README.md", "# Orbit\n")])
    };
    // The demo takes five seconds to copy it.
    assert_eq!(world.commit(commit).unwrap().repo, "mona-dev/orbit");
    let range: Value = world.get(code::compare("linus-k/orbit", "main...mona-dev:patch-1"));
    assert_eq!(names(&range), [("README.md", "modified")]);
}

#[test]
fn a_preview_comes_from_github() {
    let world = World::new();
    let html = world.text(files::preview(ROCKET, "# Hello\n\nOne & two")).unwrap();
    assert!(html.contains("<h1>Hello</h1>") && html.contains("One &amp; two"), "{html}");
}
