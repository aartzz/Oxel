//! Boxes of task lists, against the demo server.

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    models::{Issue, User},
    vault::{MemoryVault, Vault},
};
use serde_json::json;
use store::{OutboxState, Store};
use sync::{Action, Config, Edit, Engine, Priority, Remark, tasks::Tick, wants};
use testkit::FakeGitHub;

const REPO: &str = "acme/website";
const ISSUE: &str = "/repos/acme/website/issues/9";

struct World {
    /// First, so it is dropped before the server it still asks things.
    engine: Engine,
    github: FakeGitHub,
    store: Arc<Store>,
    _dir: tempfile::TempDir,
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(20), "waited too long: {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

impl World {
    fn new() -> Self {
        let github = testkit::demo::start_on(0);
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(MemoryVault::default());
        let tokens =
            Tokens { access: "demo-1".into(), refresh: None, expires_at: Some(now() + 9999), scopes: String::new() };
        vault.save(1, &tokens).unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "mona-dev".into(), ..Default::default() }).unwrap();
        let mut config = Config::new(dir.path().into());
        (config.web, config.api) = (github.url(), github.url());
        config.poll_every = Duration::from_secs(60);
        let engine = Engine::start(store.clone(), vault, config);
        let world = Self { github, store, engine, _dir: dir };
        world.engine.want(1, wants::issue(REPO, 9), Priority::Now, 0);
        until("loaded", || world.store.page(1, &wants::issue(REPO, 9).key()).unwrap().is_some());
        world
    }

    fn text(&self) -> String {
        self.store.page_as::<Issue>(1, &wants::issue(REPO, 9).key()).unwrap().unwrap().body.unwrap()
    }

    fn act(&self, edit: Edit) {
        self.engine.act(1, Action::edit(REPO, 9, edit)).unwrap();
    }

    fn settle(&self) {
        until("sent", || self.store.outbox(None).unwrap().iter().all(|e| e.state == OutboxState::Failed));
    }

    fn sent(&self) -> usize {
        self.github.requests().iter().filter(|r| r.method == "PATCH").count()
    }
}

fn tick(on: Remark, index: usize, before: &str) -> (Edit, String) {
    let after = render::tasks::toggle_task(before, index).unwrap();
    (Edit::Tick(Tick { on, index, to: None, before: before.into(), after: after.clone() }), after)
}

#[test]
fn boxes_are_ticked_one_after_the_other() {
    let world = World::new();
    let (first, then) = tick(Remark::Description, 1, &world.text());
    let (second, last) = tick(Remark::Description, 3, &then);
    world.act(first);
    world.act(second);
    world.settle();
    assert!(world.store.outbox(None).unwrap().is_empty());
    assert_eq!(world.text(), last);
    assert!(last.contains("- [x] Check the valves") && last.contains("- [x] Right"));
    assert!(last.contains("- [ ] This is only an example"));
    assert_eq!(world.sent(), 2);
}

#[test]
fn an_edit_by_someone_else_stays() {
    let world = World::new();
    let before = world.text();
    world.act(Edit::ChangeComment { on: Remark::Description, body: format!("{before}\nMore"), before: None });
    world.settle();
    world.act(tick(Remark::Description, 0, &before).0);
    world.settle();
    let entry = world.store.outbox(None).unwrap().remove(0);
    assert!(entry.error.unwrap().contains("somebody changed this text"));
    assert_eq!(world.sent(), 1, "only the edit itself");
}

#[test]
fn a_refusal_leaves_the_box_alone() {
    let world = World::new();
    let before = world.text();
    world.github.fail_next("PATCH", ISSUE, 403, &[], json!({ "message": "No" }));
    world.act(tick(Remark::Description, 0, &before).0);
    world.settle();
    assert_eq!(world.store.outbox(None).unwrap()[0].state, OutboxState::Failed);
    assert_eq!(world.text(), before);
}

#[test]
fn what_is_ticked_already_is_not_sent_again() {
    let world = World::new();
    let before = "- [ ] Sam's box\n- [x] Another";
    let (edit, _) = tick(Remark::Comment(901), 0, before);
    world.act(edit.clone());
    world.settle();
    world.act(edit);
    world.settle();
    assert!(world.store.outbox(None).unwrap().is_empty());
    assert_eq!(world.sent(), 1);
}

#[test]
fn an_item_moves_and_its_neighbours_stay() {
    let world = World::new();
    let before = world.text();
    let after = render::tasks::move_task(&before, 4, 0).unwrap();
    world.act(Edit::Tick(Tick { on: Remark::Description, index: 4, to: Some(0), before, after: after.clone() }));
    world.settle();
    assert_eq!(world.text(), after);
    assert!(after.contains("- [ ] Count down\n- [x] Fuel the tanks\n- [ ] Check the valves\n  - [x] Left"));
}
