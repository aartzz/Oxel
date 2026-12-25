use github::{
    auth::{Tokens, now},
    models::User,
    vault::{MemoryVault, Vault},
};
use serde_json::json;
use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use store::Store;
use sync::{
    Action, Config, Engine, Priority, Watching,
    watching::{Watched, mine},
};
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
        let vault = Arc::new(MemoryVault::default());
        let access = github.add_user(1, "ana");
        let tokens = Tokens { access, refresh: None, expires_at: Some(now() + 9999), scopes: String::new() };
        vault.save(1, &tokens).unwrap();
        github.set("/notifications", json!([]));
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "ana".into(), ..Default::default() }).unwrap();
        let mut config = Config::new(dir.path().into());
        config.web = github.url();
        config.api = github.url();
        let engine = Engine::start(store.clone(), vault, config);
        Self { github, store, engine, _dir: dir }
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
fn reads_both_pages() {
    let world = World::new();
    let key = mine().key();
    let next = "/user/subscriptions?per_page=100&page=2";
    let link = format!("<{}{next}>; rel=\"next\"", world.github.url());
    world.github.set_with_headers(&key, json!([{"full_name":"o/a"}]), &[("Link", &link)]);
    world.github.set(next, json!([{"full_name":"o/b"}]));
    world.engine.want(1, mine(), Priority::Now, 0);
    until("both pages", || {
        world
            .store
            .list::<Watched>(1, &key)
            .unwrap()
            .is_some_and(|rows| rows.iter().map(|r| r.full_name.as_str()).eq(["o/a", "o/b"]))
    });
}

#[test]
fn changes_each_repository_once() {
    let world = World::new();
    let paths = ["o/a", "o/b", "o/c"].map(|repo| format!("/repos/{repo}/subscription"));
    for (repo, path) in ["o/a", "o/b", "o/c"].into_iter().zip(&paths) {
        world.github.on_write("PUT", path, 200, json!({}));
        world.engine.act(1, Action::Watch { repo: repo.into(), watching: Watching::Ignored }).unwrap();
    }
    until("all sent", || world.store.outbox(Some(1)).unwrap().is_empty());
    let mut sent: Vec<_> =
        world.github.requests().into_iter().filter(|r| r.path.ends_with("/subscription")).map(|r| r.path).collect();
    sent.sort();
    assert_eq!(sent, paths);
}
