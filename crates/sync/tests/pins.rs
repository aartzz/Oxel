//! Repositories that are kept for reading offline.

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
use serde_json::{Value, json};
use store::Store;
use sync::{Config, Engine, lists, pins::Keep, wants};
use testkit::FakeGitHub;

struct World {
    github: FakeGitHub,
    engine: Engine,
    store: Arc<Store>,
    _dir: tempfile::TempDir,
}

fn row(number: u64, updated: &str, pull: bool) -> Value {
    let mut row = json!({ "number": number, "title": format!("Issue {number}"), "updated_at": updated });
    if pull {
        row["pull_request"] = json!({});
    }
    row
}

impl World {
    fn new() -> Self {
        let github = FakeGitHub::start();
        let access = github.add_user(1, "ana");
        let vault = Arc::new(MemoryVault::default());
        let tokens = Tokens { access, refresh: None, expires_at: Some(now() + 9999), scopes: String::new() };
        vault.save(1, &tokens).unwrap();
        github.set("/notifications", json!([]));
        github.set("/repos/o/r", json!({ "full_name": "o/r", "default_branch": "main" }));
        let page = json!({ "issueCount": 1, "nodes": [], "pageInfo": { "hasNextPage": false } });
        github.on_graphql("list: search", json!({ "data": { "list": page } }));
        github.on_graphql("query", json!({ "data": {} }));
        let rows = json!([row(8, "2026-12-02T00:00:00Z", true), row(7, "2026-12-01T00:00:00Z", false)]);
        github.set("/repos/o/r/issues", rows);
        for n in [7, 8] {
            github.set(&format!("/repos/o/r/issues/{n}"), json!({ "number": n, "title": "x" }));
            github.set(&wants::timeline("o/r", n).key(), json!([]));
        }
        github.set("/repos/o/r/pulls/8", json!({ "number": 8, "title": "x" }));
        github.set(&wants::files("o/r", 8).key(), json!([]));
        github.set(&wants::review_comments("o/r", 8).key(), json!([]));
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "ana".into(), ..Default::default() }).unwrap();
        let mut config = Config::new(dir.path().into());
        (config.web, config.api) = (github.url(), github.url());
        let engine = Engine::start(store.clone(), vault, config);
        Self { github, engine, store, _dir: dir }
    }

    fn asked(&self, start: &str) -> usize {
        self.github.requests().iter().filter(|r| r.method == "GET" && r.path.starts_with(start)).count()
    }

    #[track_caller]
    fn done(&self) {
        let start = Instant::now();
        while self.engine.pin_state(1, "O/R").working {
            assert!(start.elapsed() < Duration::from_secs(8), "still at work: {:?}", self.github.requests());
            thread::sleep(Duration::from_millis(5));
        }
    }
}

#[test]
fn a_pinned_repository_is_there_offline_and_then_only_news_is_fetched() {
    let world = World::new();
    world.engine.keep(1, "o/r", Keep::Open, true).unwrap();
    world.done();
    assert_eq!(world.engine.pin_state(1, "o/r").trouble, None);
    assert!(world.store.pins().unwrap()[0].synced_at.is_some());
    for want in wants::thread("o/r", 7, false).into_iter().chain(wants::thread("o/r", 8, true)) {
        assert!(world.store.page(1, &want.key()).unwrap().is_some(), "{} isn't there", want.key());
    }
    let list = lists::page("o/r", false, &lists::Search::usual("o/r", false, "open"), None);
    assert!(world.store.page(1, &list.key()).unwrap().is_some());

    // Only what changed since is asked for again.
    world.github.set("/repos/o/r/issues", json!([row(7, "2099-01-01T00:00:00Z", false)]));
    let (seven, eight) = (world.asked("/repos/o/r/issues/7"), world.asked("/repos/o/r/issues/8"));
    world.engine.update_pin(1, "o/r");
    world.done();
    let since = |r: &testkit::Recorded| r.path.contains("state=all&since=20");
    assert!(world.github.requests().iter().any(since));
    assert!(world.asked("/repos/o/r/issues/7") > seven);
    assert_eq!(world.asked("/repos/o/r/issues/8"), eight);
}

#[test]
fn a_round_that_breaks_off_says_why_and_goes_on_later() {
    let world = World::new();
    world.github.set_offline(true);
    world.engine.keep(1, "o/r", Keep::Open, true).unwrap();
    world.done();
    assert!(world.engine.pin_state(1, "o/r").trouble.is_some());
    assert_eq!(world.store.pins().unwrap()[0].synced_at, None);
    world.github.set_offline(false);
    world.engine.update_pin(1, "o/r");
    world.done();
    assert_eq!(world.engine.pin_state(1, "o/r").trouble, None);
    assert!(world.store.pins().unwrap()[0].synced_at.is_some());
}

#[test]
fn a_part_that_is_missing_does_not_stop_the_others() {
    let world = World::new();
    // No releases are set, so GitHub doesn't find them.
    world.engine.keep(1, "o/r", Keep::Releases, true).unwrap();
    world.engine.keep(1, "o/r", Keep::Open, true).unwrap();
    world.done();
    let synced = |what: Keep| {
        let pins = world.store.pins().unwrap();
        pins.iter().find(|pin| pin.what == what.id()).unwrap().synced_at.is_some()
    };
    assert!(synced(Keep::Open) && !synced(Keep::Releases));
    assert!(world.engine.pin_state(1, "o/r").trouble.is_some());
}
