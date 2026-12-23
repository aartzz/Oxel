//! Tests for comment-field completions against the demo server: thread search and org teams.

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
use serde_json::Value;
use store::Store;
use sync::{
    Config, Engine, Priority, Want,
    completions::{self, FoundKind, Team},
};
use testkit::FakeGitHub;

struct World {
    engine: Engine,
    _github: FakeGitHub,
    store: Arc<Store>,
    _dir: tempfile::TempDir,
}

impl World {
    fn demo() -> Self {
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
        (config.web, config.api) = (github.url(), github.url());
        config.poll_every = Duration::from_millis(50);
        let engine = Engine::start(store.clone(), vault, config);
        Self { engine, _github: github, store, _dir: dir }
    }

    fn fetch(&self, what: &str, want: Want) -> String {
        let key = want.key();
        self.engine.want(1, want, Priority::Now, 0);
        until(what, || !self.engine.page_state(1, &key).loading);
        assert_eq!(self.engine.page_state(1, &key).error, None, "key {key}");
        key
    }
}

#[track_caller]
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10), "waited too long for: {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn words_find_an_issue_and_a_discussion() {
    let world = World::demo();

    let key = world.fetch("threads matching telemetry", completions::threads("acme/rocket", "telemetry"));
    let answer: Value = world.store.page_as(1, &key).unwrap().unwrap();
    let hits = completions::found(&answer);
    assert!(hits.iter().any(|h| h.number == 38 && h.kind == FoundKind::Issue), "expected issue #38 in {hits:?}");
    assert!(hits.iter().any(|h| h.number == 42 && h.kind == FoundKind::Pull), "expected PR #42 in {hits:?}");

    let key = world.fetch("discussions matching themes", completions::threads("acme/rocket", "themes"));
    let answer: Value = world.store.page_as(1, &key).unwrap().unwrap();
    let hits = completions::found(&answer);
    assert!(
        hits.iter().any(|h| h.number == 90 && h.kind == FoundKind::Discussion && h.title.contains("themes")),
        "expected discussion #90 in {hits:?}"
    );
}

#[test]
fn teams_are_listed_for_an_org_and_owner_without_teams_leaves_nothing() {
    let world = World::demo();

    let key = world.fetch("teams of acme", completions::teams("acme"));
    let teams: Vec<Team> = world.store.list(1, &key).unwrap().unwrap();
    let slugs: Vec<&str> = teams.iter().map(|t| t.slug.as_str()).collect();
    assert_eq!(slugs, ["propulsion", "flight-software", "design"]);

    let want = completions::teams("mona-dev");
    let missing_key = want.key();
    world.engine.want(1, want, Priority::Now, 0);
    until("teams of user owner finished", || !world.engine.page_state(1, &missing_key).loading);
    assert_eq!(world.store.list::<Team>(1, &missing_key).unwrap(), None);
}
