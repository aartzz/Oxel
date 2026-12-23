//! Tests for rerequesting a check run from an external app.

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
use store::{OutboxState, Store};
use sync::{Action, Config, Engine, Priority, Want, actions::RunChange, wants};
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

    fn serve(&self, want: &Want, answer: Value) {
        let key = want.key();
        self.github.set(key.split('?').next().unwrap(), answer);
        self.engine.want(1, want.clone(), Priority::Now, 0);
        until("a page", || self.store.page(1, &key).unwrap().is_some());
    }

    fn act(&self, change: RunChange) {
        self.engine.act(1, Action::Run { repo: "o/r".into(), change }).unwrap();
    }

    fn status(&self, want: &Want) -> String {
        let doc = self.store.page_as::<Value>(1, &want.key()).unwrap().unwrap();
        doc["check_runs"][0]["status"].as_str().unwrap().into()
    }

    fn posted(&self, path: &str) -> usize {
        self.github.requests().iter().filter(|r| r.method == "POST" && r.path == path).count()
    }

    fn is_sent(&self) -> bool {
        self.store.outbox(Some(1)).unwrap().is_empty()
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

fn check_runs(status: &str) -> Value {
    json!({
        "total_count": 1,
        "check_runs": [{
            "id": 5006,
            "name": "Vercel",
            "status": status,
            "conclusion": if status == "completed" { json!("failure") } else { Value::Null },
            "app": { "id": 8329, "slug": "vercel", "name": "Vercel" },
        }]
    })
}

#[test]
fn rerequest_check_posts_and_refreshes_check_runs() {
    let world = World::new();
    let checks = wants::check_runs("o/r", "abc123");
    world.serve(&checks, check_runs("completed"));
    world.github.on_write("POST", "/repos/o/r/check-runs/5006/rerequest", 201, json!({}));
    world.github.set("/repos/o/r/commits/abc123/check-runs", check_runs("queued"));

    world.act(RunChange::RerequestCheck { check_run: 5006, sha: "abc123".into() });
    until("the change to be sent", || world.is_sent());
    assert_eq!(world.posted("/repos/o/r/check-runs/5006/rerequest"), 1);
    until("check runs to refresh", || world.status(&checks) == "queued");
}

#[test]
fn rerequest_check_refused_is_shown_as_failed() {
    let world = World::new();
    let checks = wants::check_runs("o/r", "abc123");
    world.serve(&checks, check_runs("completed"));
    let no = json!({ "message": "Must have write access" });
    world.github.fail_next("POST", "/repos/o/r/check-runs/5006/rerequest", 403, &[], no);

    world.act(RunChange::RerequestCheck { check_run: 5006, sha: "abc123".into() });
    until("the change to fail", || {
        world.store.outbox(Some(1)).unwrap().first().is_some_and(|e| e.state == OutboxState::Failed)
    });
    let failed = &world.store.outbox(Some(1)).unwrap()[0];
    assert!(failed.error.as_deref().is_some_and(|e| e.contains("write access")));
    assert_eq!(world.status(&checks), "completed");
}
