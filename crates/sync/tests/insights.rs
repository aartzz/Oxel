//! Tests for repository insights: 202 warm-up, SBOM chain, traffic history and access errors.

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    insights::{ContributorStats, Sbom},
    models::User,
    vault::{MemoryVault, Vault},
};
use serde_json::Value;
use store::Store;
use sync::{Config, Engine, Priority, Want, insights};
use testkit::FakeGitHub;

const REPO: &str = "acme/rocket";

struct World {
    /// First, so it is dropped before the server it still asks things.
    engine: Engine,
    _github: FakeGitHub,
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
        Self { _github: github, store, engine, _dir: dir }
    }

    fn load(&self, want: Want) {
        let key = want.key();
        self.engine.want(1, want, Priority::Now, 0);
        until("a page", || self.store.page(1, &key).unwrap().is_some());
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
fn contributors_answers_202_then_five_people() {
    let world = World::new();
    let want = insights::contributors(REPO);
    world.engine.want(1, want.clone(), Priority::Now, 0);
    until("202 counting state", || {
        let state = world.engine.page_state(1, &want.key());
        !state.loading && state.error.is_some()
    });
    let state = world.engine.page_state(1, &want.key());
    assert!(insights::is_counting(&state), "expected counting state, got: {:?}", state.error);

    world.load(want.clone());
    let people: Vec<ContributorStats> = world.store.page_as(1, &want.key()).unwrap().unwrap();
    assert_eq!(people.len(), 5);
}

#[test]
fn sbom_chain_reads_fourteen_dependencies_six_direct() {
    let world = World::new();
    let report_want = insights::sbom_report(REPO);
    world.load(report_want.clone());
    let report: Value = world.store.page_as(1, &report_want.key()).unwrap().unwrap();
    let url = report["sbom_url"].as_str().unwrap();

    let sbom_want = insights::sbom(REPO, url).unwrap();
    world.load(sbom_want.clone());
    let page = world.store.page(1, &sbom_want.key()).unwrap().unwrap();
    let sbom = Sbom::parse(&page.body).unwrap();
    let deps = sbom.dependencies();
    assert_eq!(deps.len(), 14);
    assert_eq!(deps.iter().filter(|d| d.direct).count(), 6);
}

#[test]
fn traffic_history_keeps_pauses_and_forgets() {
    let world = World::new();
    world.load(insights::views(REPO));
    world.engine.keep_traffic(1, REPO, true);

    let history = world.engine.traffic_history(1, REPO);
    assert!(history.on);
    assert_eq!(history.views.len(), 14);

    world.engine.keep_traffic(1, REPO, false);
    let paused = world.engine.traffic_history(1, REPO);
    assert!(!paused.on);
    assert_eq!(paused.views.len(), 14);

    world.engine.forget_traffic(1, REPO);
    let gone = world.engine.traffic_history(1, REPO);
    assert!(!gone.on);
    assert!(gone.views.is_empty());
}

#[test]
fn traffic_without_push_access_errors() {
    let world = World::new();
    let want = insights::views("linus-k/orbit");
    world.engine.want(1, want.clone(), Priority::Now, 0);
    until("traffic error", || {
        let state = world.engine.page_state(1, &want.key());
        !state.loading && state.error.is_some()
    });
    let err = world.engine.page_state(1, &want.key()).error.unwrap();
    assert!(err.contains("push access") || err.contains("403"), "unexpected error: {err}");
}
