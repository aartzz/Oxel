//! Tests for commit comments, reactions, activity filters and restoring a branch from a force push.

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    activity::{CommitComment, Push},
    auth::{Tokens, now},
    models::User,
    vault::{MemoryVault, Vault},
};
use serde_json::Value;
use store::{OutboxState, Store};
use sync::{
    Action, Config, Engine, Priority, Want,
    activity::{self, ActivityFilter},
    branches::BranchChange,
    commit_talk::{self, CommitTalk},
    editing,
};
use testkit::FakeGitHub;

const REPO: &str = "acme/rocket";
const HEAD: &str = "a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2";

struct World {
    /// First, so it is dropped before the server it still asks things.
    engine: Engine,
    github: FakeGitHub,
    store: Arc<Store>,
    _dir: tempfile::TempDir,
}

impl World {
    fn new() -> Self {
        let github = FakeGitHub::start();
        testkit::demo::install(&github);
        let vault = Arc::new(MemoryVault::default());
        let tokens =
            Tokens { access: "demo-1".into(), refresh: None, expires_at: Some(now() + 9999), scopes: String::new() };
        vault.save(1, &tokens).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "mona-dev".into(), ..Default::default() }).unwrap();
        let mut config = Config::new(dir.path().into());
        config.web = github.url();
        config.api = github.url();
        let engine = Engine::start(store.clone(), vault, config);
        Self { github, store, engine, _dir: dir }
    }

    fn load(&self, want: Want) {
        let key = want.key();
        self.engine.want(1, want, Priority::Now, 0);
        until("a page", || self.store.page(1, &key).unwrap().is_some());
    }

    fn comments(&self) -> Vec<CommitComment> {
        self.store.list(1, &commit_talk::comments(REPO, HEAD).key()).unwrap().unwrap()
    }

    fn pushes(&self, filter: &ActivityFilter) -> Vec<Push> {
        let want = activity::activity(REPO, filter, false);
        self.load(want.clone());
        self.store.list(1, &want.key()).unwrap().unwrap()
    }

    fn branches(&self) -> Vec<Value> {
        self.store.list(1, &editing::branches(REPO).key()).unwrap().unwrap()
    }

    fn talk(&self, change: CommitTalk) {
        self.engine.create(1, Action::CommitTalk { repo: REPO.into(), sha: HEAD.into(), change }).unwrap();
    }

    fn sent(&self) {
        until("the change to be sent", || self.store.outbox(Some(1)).unwrap().is_empty());
    }

    fn refused(&self) {
        until("a refusal", || self.store.outbox(Some(1)).unwrap().iter().any(|e| e.state == OutboxState::Failed));
    }

    fn count(&self, method: &str, path: &str) -> usize {
        self.github.requests().iter().filter(|r| r.method == method && r.path == path).count()
    }
}

#[track_caller]
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(8), "waited too long for: {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_comment_shows_at_once_and_gets_a_number() {
    let world = World::new();
    world.load(commit_talk::comments(REPO, HEAD));
    assert_eq!(world.comments().len(), 2);

    let held = world.github.hold();
    world.talk(CommitTalk::Add { body: "Looks clean".into(), at: None });
    let last = world.comments().pop().unwrap();
    assert_eq!((last.id, last.body.as_str(), last.user.unwrap().login.as_str()), (0, "Looks clean", "mona-dev"));
    assert_eq!((last.path, last.position), (None, None));
    drop(held);

    world.sent();
    let all = world.comments();
    let last = all.last().unwrap();
    assert_eq!(all.len(), 3);
    assert_ne!(last.id, 0);
    assert_eq!(last.body, "Looks clean");
    assert_eq!(world.count("POST", &format!("/repos/{REPO}/commits/{HEAD}/comments")), 1);
}

#[test]
fn a_line_comment_keeps_path_and_position() {
    let world = World::new();
    world.load(commit_talk::comments(REPO, HEAD));

    let held = world.github.hold();
    world.talk(CommitTalk::Add { body: "Check dt == 0".into(), at: Some(("src/guidance/pid.rs".into(), 6)) });
    let last = world.comments().pop().unwrap();
    assert_eq!((last.id, last.path.as_deref(), last.position), (0, Some("src/guidance/pid.rs"), Some(6)));
    drop(held);

    world.sent();
    let last = world.comments().pop().unwrap();
    assert_ne!(last.id, 0);
    assert_eq!((last.path.as_deref(), last.position), (Some("src/guidance/pid.rs"), Some(6)));
}

#[test]
fn change_and_delete_a_comment() {
    let world = World::new();
    world.load(commit_talk::comments(REPO, HEAD));
    let id = world.comments()[0].id;

    let held = world.github.hold();
    world.talk(CommitTalk::Change { comment: id, body: "Updated note".into() });
    assert_eq!(world.comments().iter().find(|c| c.id == id).unwrap().body, "Updated note");
    drop(held);
    world.sent();
    assert_eq!(world.comments().iter().find(|c| c.id == id).unwrap().body, "Updated note");
    assert_eq!(world.count("PATCH", &format!("/repos/{REPO}/comments/{id}")), 1);

    let held = world.github.hold();
    world.talk(CommitTalk::Delete { comment: id });
    assert!(!world.comments().iter().any(|c| c.id == id));
    drop(held);
    world.sent();
    assert!(!world.comments().iter().any(|c| c.id == id));
    assert_eq!(world.count("DELETE", &format!("/repos/{REPO}/comments/{id}")), 1);
}

#[test]
fn a_refused_comment_is_taken_back() {
    let world = World::new();
    world.load(commit_talk::comments(REPO, HEAD));

    let held = world.github.hold();
    world.talk(CommitTalk::Add { body: "fail422".into(), at: None });
    assert_eq!(world.comments().len(), 3);
    drop(held);
    world.refused();
    until("the comment to go", || world.comments().len() == 2);
}

#[test]
fn a_reaction_counts_at_once() {
    let world = World::new();
    world.load(commit_talk::comments(REPO, HEAD));
    let id = world.comments()[0].id;
    assert_eq!(world.comments()[0].reactions.total_count, 0);

    let held = world.github.hold();
    world.talk(CommitTalk::React { comment: id, content: "rocket".into() });
    let reacted = &world.comments()[0].reactions;
    assert_eq!((reacted.total_count, reacted.rocket), (1, 1));
    drop(held);

    world.sent();
    let reacted = &world.comments()[0].reactions;
    assert_eq!((reacted.total_count, reacted.rocket), (1, 1));
    assert_eq!(world.count("POST", &format!("/repos/{REPO}/comments/{id}/reactions")), 1);
}

#[test]
fn activity_filters_and_branch_restores_from_force_push() {
    let world = World::new();
    let all = world.pushes(&ActivityFilter::default());
    assert_eq!(all.len(), 14);

    let forced = world.pushes(&ActivityFilter { kind: "force_push".into(), ..Default::default() });
    assert_eq!(forced.len(), 2);
    assert!(forced.iter().all(|p| p.activity_type == "force_push"));

    let on_gimbal = world.pushes(&ActivityFilter {
        kind: "force_push".into(),
        branch: "feat/gimbal-v2".into(),
        ..Default::default()
    });
    assert_eq!(on_gimbal.len(), 1);
    assert_eq!(on_gimbal[0].branch(), "feat/gimbal-v2");
    let lost = on_gimbal[0].lost().unwrap().to_string();

    world.load(editing::branches(REPO));
    let name = "recovered/gimbal";
    world
        .engine
        .create(
            1,
            Action::Branch {
                repo: REPO.into(),
                base: "main".into(),
                change: BranchChange::Create { name: name.into(), sha: lost.clone() },
            },
        )
        .unwrap();
    let has = || {
        world.branches().into_iter().any(|b| b["name"] == name && b["commit"]["sha"].as_str() == Some(lost.as_str()))
    };
    assert!(has());
    world.sent();
    assert!(has());
    assert_eq!(world.count("POST", &format!("/repos/{REPO}/git/refs")), 1);
}
