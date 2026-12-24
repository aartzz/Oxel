//! A review shared with github.com, against the demo GitHub.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    graph::{PendingReview, PullExtraAnswer},
    models::User,
    vault::{MemoryVault, Vault},
};
use serde_json::{Value, json};
use store::{OutboxState, Store};
use sync::{
    Action, Config, Edit, Engine, LineComment, Priority, Verdict,
    reviews::{self, PendingChange, PendingOn},
    wants,
};
use testkit::FakeGitHub;

const REPO: &str = "acme/rocket";

struct World {
    github: FakeGitHub,
    store: Arc<Store>,
    engine: Engine,
    head: String,
    _dir: tempfile::TempDir,
}

#[track_caller]
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(20), "waiting for: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

impl World {
    fn new() -> Self {
        let github = testkit::demo::start_on(0);
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "mona-dev".into(), ..Default::default() }).unwrap();
        let vault = Arc::new(MemoryVault::default());
        let tokens =
            Tokens { access: "demo-1".into(), refresh: None, expires_at: Some(now() + 9999), scopes: String::new() };
        vault.save(1, &tokens).unwrap();
        let mut config = Config::new(dir.path().into());
        (config.web, config.api) = (github.url(), github.url());
        config.poll_every = Duration::from_millis(50);
        let engine = Engine::start(store.clone(), vault, config);
        let mut world = Self { github, store, engine, head: String::new(), _dir: dir };
        let pull = wants::pull(REPO, 43);
        world.engine.want(1, pull.clone(), Priority::Now, 0);
        until("the pull request", || world.store.page(1, &pull.key()).unwrap().is_some());
        world.head =
            world.store.page_as::<Value>(1, &pull.key()).unwrap().unwrap()["head"]["sha"].as_str().unwrap().into();
        world.look();
        world
    }

    fn look(&self) {
        let extra = wants::pull_extra(REPO, 43);
        let before = self.asked();
        self.engine.want(1, extra.clone(), Priority::Now, 0);
        until("the rest", || self.asked() > before && self.store.page(1, &extra.key()).unwrap().is_some());
        std::thread::sleep(Duration::from_millis(100));
    }

    fn asked(&self) -> usize {
        self.github.requests().iter().filter(|r| r.body.contains("query PullExtra")).count()
    }

    fn change(&self, change: PendingChange) {
        self.engine.act(1, Action::edit(REPO, 43, Edit::Pending(change))).unwrap();
    }

    fn add(&self, key: &str, line: u32) {
        let at = LineComment {
            path: "src/a.rs".into(),
            line,
            side: "RIGHT".into(),
            start_line: None,
            start_side: None,
            body: String::new(),
        };
        let (key, review) = (format!("local:{key}"), self.pending().map(|r| r.id).unwrap_or_default());
        let body = key.clone();
        self.change(PendingChange::Add { key, review, commit: self.head.clone(), on: PendingOn::Lines(at), body });
    }

    fn submit(&self, count: u64) {
        let (body, commit) = ("done".into(), self.head.clone());
        self.change(PendingChange::Submit { verdict: Verdict::Comment, body, commit, count });
    }

    fn pending(&self) -> Option<PendingReview> {
        let page: PullExtraAnswer = self.store.page_as(1, &wants::pull_extra(REPO, 43).key()).unwrap()?;
        page.repository?.pull_request?.pending.iter().next().cloned()
    }

    fn sent(&self) {
        until("the outbox", || self.store.outbox(None).unwrap().iter().all(|e| e.state == OutboxState::Failed));
    }

    fn errors(&self) -> Vec<String> {
        self.store.outbox(None).unwrap().into_iter().filter_map(|e| e.error).collect()
    }

    /// Does something on github.com.
    fn elsewhere(&self, query: &str, input: Value) {
        let body = json!({ "query": format!("mutation {{ {query} }}"), "variables": { "input": input } }).to_string();
        let agent = ureq::Agent::new_with_defaults();
        agent
            .post(format!("{}/graphql", self.github.url()))
            .header("Authorization", "Bearer demo-1")
            .send(body)
            .unwrap();
    }
}

#[test]
fn a_review_written_offline_goes_out_in_order() {
    let world = World::new();
    world.github.set_offline(true);
    world.add("1", 3);
    world.add("2", 4);
    world.change(PendingChange::Change { id: "local:1".into(), body: "better".into() });
    world.change(PendingChange::Remove { id: "local:2".into() });
    let shown = world.pending().unwrap();
    assert_eq!((shown.comments.total_count, shown.comments.nodes[0].body.as_str()), (1, "better"));
    world.github.set_offline(false);
    world.sent();
    assert_eq!(world.errors(), Vec::<String>::new());
    let there = world.pending().unwrap();
    assert!(!there.id.is_empty());
    assert_eq!(there.comments.nodes.len(), 1);
    assert_eq!(there.comments.nodes[0].body, "better");
    assert!(there.comments.nodes[0].id.starts_with("PRRC_"));
    world.submit(1);
    world.sent();
    assert_eq!((world.pending(), world.errors()), (None, vec![]));
}

#[test]
fn a_refused_comment_holds_back_the_review() {
    let world = World::new();
    world.add("bad", 9999);
    world.submit(1);
    world.sent();
    let errors = world.errors();
    assert!(errors[0].contains(reviews::NO_LINE) && errors[1].contains("wasn't sent"), "{errors:?}");
    // The review that was started for it is gone again.
    assert_eq!(world.pending(), None);
}

#[test]
fn a_comment_changed_before_it_was_refused_keeps_the_new_text() {
    let world = World::new();
    world.github.set_offline(true);
    world.add("bad", 9999);
    world.add("gone", 9999);
    // One that is on its way can't be changed in its place, so this one waits after it.
    world.change(PendingChange::Change { id: "local:bad".into(), body: "better".into() });
    world.change(PendingChange::Remove { id: "local:gone".into() });
    world.github.set_offline(false);
    world.sent();
    let left = world.store.outbox(None).unwrap();
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(left[0].action.contains("better") && !left[0].error.as_ref().unwrap().contains("GitHub answered"));
    // Changed once more, and then sent as it is now.
    world.change(PendingChange::Change { id: "local:bad".into(), body: "best".into() });
    let left = world.store.outbox(None).unwrap();
    assert!(left.len() == 1 && left[0].action.contains("best") && left[0].state == OutboxState::Failed);
}

#[test]
fn a_review_from_github_is_known_and_never_submitted_unseen() {
    let world = World::new();
    world.add("1", 3);
    world.sent();
    let id = world.pending().unwrap().id;
    let more = json!({ "pullRequestReviewId": id, "path": "src/a.rs", "line": 5, "side": "RIGHT", "body": "there" });
    world.elsewhere("addPullRequestReviewThread", more);
    world.submit(1);
    world.sent();
    assert!(world.errors()[0].contains("more comments"));
    world.look();
    assert_eq!(world.pending().unwrap().comments.total_count, 2);
    // It ends there while a comment waits here.
    world.elsewhere("submitPullRequestReview", json!({ "pullRequestReviewId": id, "event": "COMMENT", "body": "" }));
    world.engine.discard(&world.store.outbox(None).unwrap()[0]).unwrap();
    world.add("2", 6);
    world.sent();
    assert!(reviews::restarted(&world.store, REPO, 43));
    assert_eq!(world.pending().unwrap().comments.total_count, 1);
    world.change(PendingChange::Cancel { count: 1 });
    world.sent();
    assert_eq!(world.pending(), None);
    assert!(!reviews::restarted(&world.store, REPO, 43));
}

#[test]
fn a_push_in_between_keeps_the_text() {
    let world = World::new();
    world.github.set_offline(true);
    world.add("1", 3);
    world.github.set_offline(false);
    let agent = ureq::Agent::new_with_defaults();
    // Whichever comes first, the comment is never put on a line of another commit.
    agent
        .post(format!("{}/demo/push/{REPO}/43", world.github.url()))
        .header("Authorization", "Bearer demo-1")
        .send_empty()
        .unwrap();
    world.sent();
    world.add("2", 3);
    world.sent();
    assert!(world.errors().iter().any(|e| e.contains(reviews::MOVED)));
}
