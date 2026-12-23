//! Tests for deleting runs and caches: shown at once, sent once, taken back when refused.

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
use sync::{
    Action, Config, Engine, Priority, Want,
    actions::{self, RunChange, RunFilter},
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

    fn serve(&self, want: &Want, answer: Value) {
        let key = want.key();
        self.github.set(key.split('?').next().unwrap(), answer);
        self.engine.want(1, want.clone(), Priority::Now, 0);
        until("a page", || self.store.page(1, &key).unwrap().is_some());
    }

    fn act(&self, change: RunChange) {
        self.engine.act(1, Action::Run { repo: "o/r".into(), change }).unwrap();
    }

    fn ids(&self, want: &Want, list: &str) -> Vec<u64> {
        let doc = self.store.page_as::<Value>(1, &want.key()).unwrap().unwrap();
        doc[list].as_array().unwrap().iter().map(|r| r["id"].as_u64().unwrap()).collect()
    }

    fn deleted(&self, path: &str) -> usize {
        self.github.requests().iter().filter(|r| r.method == "DELETE" && r.path == path).count()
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

fn runs() -> Value {
    json!({ "total_count": 2, "workflow_runs": [{ "id": 8, "status": "completed" }, { "id": 7, "status": "completed" }] })
}

fn caches() -> Value {
    json!({ "total_count": 2, "actions_caches": [{ "id": 3, "key": "a" }, { "id": 4, "key": "b" }] })
}

#[test]
fn a_deleted_run_leaves_the_lists_at_once_and_is_sent_once() {
    let world = World::new();
    let list = actions::runs("o/r", &RunFilter::default(), 1);
    world.serve(&list, runs());
    world.github.on_write("DELETE", "/repos/o/r/actions/runs/7", 204, json!({}));
    world.act(RunChange::DeleteRun { run: 7 });
    assert_eq!(world.ids(&list, "workflow_runs"), [8]);
    let count = world.store.page_as::<Value>(1, &list.key()).unwrap().unwrap()["total_count"].clone();
    assert_eq!(count, 1);
    until("the change to be sent", || world.is_sent());
    assert_eq!(world.deleted("/repos/o/r/actions/runs/7"), 1);
}

#[test]
fn a_run_that_may_not_be_deleted_comes_back() {
    let world = World::new();
    let list = actions::runs("o/r", &RunFilter::default(), 1);
    world.serve(&list, runs());
    let no = json!({ "message": "Must have admin rights" });
    world.github.fail_next("DELETE", "/repos/o/r/actions/runs/7", 403, &[], no);
    world.act(RunChange::DeleteRun { run: 7 });
    until("the run to be back", || world.ids(&list, "workflow_runs") == [8, 7]);
    let failed = &world.store.outbox(Some(1)).unwrap()[0];
    assert_eq!(failed.state, OutboxState::Failed);
    assert!(failed.error.as_deref().is_some_and(|e| e.contains("admin rights")));
}

#[test]
fn a_run_that_is_gone_already_is_no_trouble() {
    let world = World::new();
    world.act(RunChange::DeleteRun { run: 7 });
    until("the change to be done", || world.is_sent());
    assert_eq!(world.deleted("/repos/o/r/actions/runs/7"), 1);
}

#[test]
fn a_deleted_cache_leaves_the_list_at_once_and_is_sent_once() {
    let world = World::new();
    world.serve(&actions::caches("o/r"), caches());
    world.github.on_write("DELETE", "/repos/o/r/actions/caches/3", 204, json!({}));
    world.act(RunChange::DeleteCache { cache: 3 });
    assert_eq!(world.ids(&actions::caches("o/r"), "actions_caches"), [4]);
    until("the change to be sent", || world.is_sent());
    assert_eq!(world.deleted("/repos/o/r/actions/caches/3"), 1);
}

#[test]
fn a_cache_that_may_not_be_deleted_comes_back() {
    let world = World::new();
    world.serve(&actions::caches("o/r"), caches());
    let no = json!({ "message": "Resource not accessible" });
    world.github.fail_next("DELETE", "/repos/o/r/actions/caches/3", 403, &[], no);
    world.act(RunChange::DeleteCache { cache: 3 });
    until("the cache to be back", || world.ids(&actions::caches("o/r"), "actions_caches") == [3, 4]);
    assert_eq!(world.store.outbox(Some(1)).unwrap()[0].state, OutboxState::Failed);
}
