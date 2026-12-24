//! Reading codespaces from the demo GitHub.
use github::{
    auth::{Tokens, now},
    codespaces::State,
    models::User,
    vault::{MemoryVault, Vault},
};
use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use store::Store;
use sync::{Config, Engine, Priority, Want, codespaces};
use testkit::FakeGitHub;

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
        until("a page", || !self.engine.page_state(1, &key).loading && self.store.page(1, &key).unwrap().is_some());
    }
}
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(8), "waited too long for: {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_start_takes_two_reads() {
    let w = World::new();
    let list = || {
        w.load(codespaces::list());
        codespaces::saved(&w.store, 1).unwrap()
    };
    let all = list();
    assert_eq!(all.len(), 4);
    assert!(all.iter().any(|c| c.pull_request() == Some(7) && c.unsaved().is_empty()));
    let stopped = all.iter().find(|c| c.state.is_stopped() && c.unsaved().len() == 2).unwrap();
    let url = format!("{}/user/codespaces/{}/start", w.github.url(), stopped.name);
    let reply = ureq::post(&url).header("Authorization", "Bearer demo-1").send_empty().unwrap();
    assert_eq!(reply.status(), 200);
    for state in [State::Starting, State::Starting, State::Available] {
        assert_eq!(list().iter().find(|c| c.id == stopped.id).unwrap().state, state);
    }
}

#[test]
fn an_organization_can_refuse_codespaces() {
    let w = World::new();
    let why = w.engine.codespace_choices(1, "moonbase/api".into(), None).recv_blocking().unwrap().unwrap_err();
    assert!(why.contains("disabled for this organization"), "{why}");
}
