//! Tests for creating and forking repositories, and for syncing a fork.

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
    Action, Config, Created, Engine, Priority, Want, profile,
    repos::{self, NewFork, NewRepo},
};
use testkit::FakeGitHub;

struct World {
    /// First, so it is dropped before the server it still asks things.
    engine: Engine,
    github: FakeGitHub,
    store: Arc<Store>,
    _dir: tempfile::TempDir,
}

#[track_caller]
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(8), "waited too long for: {what}");
        thread::sleep(Duration::from_millis(5));
    }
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
        github.set(
            "/user/repos?sort=pushed&per_page=100",
            json!([{ "full_name": "ana/old", "owner": { "login": "ana" } }]),
        );
        let world = Self { engine, github, store, _dir: dir };
        world.load(profile::my_repos());
        world
    }

    fn load(&self, want: Want) {
        let key = want.key();
        self.engine.want(1, want, Priority::Now, 0);
        until("a page", || self.store.page(1, &key).unwrap().is_some());
    }

    fn mine(&self) -> Vec<String> {
        let list: Vec<Value> = self.store.page_as(1, &profile::my_repos().key()).unwrap().unwrap();
        list.iter().map(|r| r["full_name"].as_str().unwrap().to_string()).collect()
    }

    fn sent(&self, path: &str) -> Vec<Value> {
        let requests = self.github.requests();
        let posts = requests.iter().filter(|r| r.method == "POST" && r.path == path);
        posts.map(|r| serde_json::from_str(&r.body).unwrap()).collect()
    }

    fn created(&self, entry: u64) -> Option<Created> {
        self.store.setting(&format!("created:{entry}")).unwrap()
    }
}

fn new_repo(name: &str) -> NewRepo {
    NewRepo { owner: "ana".into(), name: name.into(), private: true, readme: true, ..Default::default() }
}

#[test]
fn a_new_repository_is_listed_at_once() {
    let world = World::new();
    world.github.on_write("POST", "/user/repos", 201, json!({ "full_name": "ana/app" }));
    let new = NewRepo { license: Some("mit".into()), ..new_repo("app") };
    let entry = world.engine.create(1, Action::CreateRepo(new)).unwrap();
    assert_eq!(world.mine(), ["ana/app", "ana/old"]);
    until("the answer", || world.created(entry).is_some());
    assert_eq!(world.created(entry).unwrap().repo, "ana/app");
    let body = json!({ "name": "app", "private": true, "auto_init": true, "license_template": "mit" });
    assert_eq!(world.sent("/user/repos"), [body]);
}

#[test]
fn a_taken_name_takes_it_off_the_list_again() {
    let world = World::new();
    let why = json!({ "message": "Repository creation failed.", "errors": [{ "message": "name already exists on this account" }] });
    world.github.fail_next("POST", "/orgs/acme/repos", 422, &[], why);
    let new = NewRepo { owner: "acme".into(), org: true, ..new_repo("app") };
    world.engine.act(1, Action::CreateRepo(new)).unwrap();
    until("the old list", || world.mine() == ["ana/old"]);
    let failed = &world.store.outbox(Some(1)).unwrap()[0];
    assert_eq!(failed.state, OutboxState::Failed);
    assert!(failed.error.as_deref().unwrap().contains("already exists"), "{:?}", failed.error);
}

#[test]
fn a_lost_answer_never_creates_a_second_one() {
    let world = World::new();
    let made =
        |at: &str, parent: &str| json!({ "full_name": "ana/app", "created_at": at, "parent": { "full_name": parent } });
    // It arrived, but the answer didn't.
    world.github.set("/repos/ana/app", made("2999-01-01T00:00:00Z", "acme/app"));
    world.github.fail_next("POST", "/user/repos", 502, &[], json!({}));
    let entry = world.engine.create(1, Action::CreateRepo(new_repo("app"))).unwrap();
    until("it to be found", || world.created(entry).is_some());
    assert_eq!(world.sent("/user/repos").len(), 1);

    // An old one with the name isn't the one that was asked for.
    world.github.set("/repos/ana/app", made("2020-01-01T00:00:00Z", "acme/app"));
    world.github.fail_next("POST", "/repos/acme/app/forks", 502, &[], json!({}));
    let fork = NewFork { from: "acme/app".into(), owner: "ana".into(), name: "app".into(), ..Default::default() };
    let entry = world.engine.create(1, Action::Fork(fork)).unwrap();
    until("it to be given up", || world.store.outbox(Some(1)).unwrap().iter().any(|e| e.state == OutboxState::Failed));
    assert!(world.created(entry).is_none());
    assert_eq!(world.sent("/repos/acme/app/forks").len(), 1);
}

#[test]
fn templates_and_forks_for_an_organization() {
    let world = World::new();
    world.github.on_write("POST", "/repos/acme/kit/generate", 201, json!({ "full_name": "crew/app" }));
    world.github.on_write("POST", "/repos/acme/kit/forks", 202, json!({ "full_name": "crew/kit" }));
    let new = NewRepo { owner: "crew".into(), org: true, template: Some("acme/kit".into()), ..new_repo("app") };
    let fork = NewFork {
        from: "acme/kit".into(),
        owner: "crew".into(),
        org: true,
        name: "kit".into(),
        default_branch_only: true,
    };
    let entries = [Action::CreateRepo(new), Action::Fork(fork)].map(|a| world.engine.create(1, a).unwrap());
    until("both answers", || entries.iter().all(|e| world.created(*e).is_some()));
    let from_template = json!({ "owner": "crew", "name": "app", "private": true, "include_all_branches": false });
    assert_eq!(world.sent("/repos/acme/kit/generate"), [from_template]);
    let forked = json!({ "organization": "crew", "name": "kit", "default_branch_only": true });
    assert_eq!(world.sent("/repos/acme/kit/forks"), [forked]);
}

#[test]
fn syncing_a_fork_shows_at_once_and_conflicts_bring_it_back() {
    let world = World::new();
    let want = repos::behind("ana/kit", "acme/kit", "main");
    let Want::One(path) = &want else { unreachable!() };
    world.github.set(path, json!({ "ahead_by": 3, "behind_by": 12 }));
    world.load(want.clone());
    let behind = || world.store.page_as::<Value>(1, &want.key()).unwrap().unwrap()["behind_by"].as_u64();
    let conflict = json!({ "message": "There are merge conflicts" });
    world.github.fail_next("POST", "/repos/ana/kit/merge-upstream", 409, &[], conflict);
    let sync = Action::SyncFork { repo: "ana/kit".into(), upstream: "acme/kit".into(), branch: "main".into() };
    world.engine.act(1, sync).unwrap();
    assert_eq!(behind(), Some(0));
    until("the old count", || behind() == Some(12));
    assert_eq!(world.sent("/repos/ana/kit/merge-upstream"), [json!({ "branch": "main" })]);
    assert!(world.store.outbox(Some(1)).unwrap()[0].error.as_deref().unwrap().contains("conflicts"));
}

#[test]
fn a_synced_fork_stays_up_to_date() {
    let world = World::new();
    let want = repos::behind("ana/kit", "acme/kit", "main");
    let Want::One(path) = &want else { unreachable!() };
    world.github.set(path, json!({ "ahead_by": 3, "behind_by": 12 }));
    world.load(want.clone());
    let apart = || {
        let page: Value = world.store.page_as(1, &want.key()).unwrap().unwrap();
        (page["ahead_by"].as_u64().unwrap(), page["behind_by"].as_u64().unwrap())
    };
    let done = json!({ "merge_type": "merge", "base_branch": "acme:main", "message": "Successfully fetched" });
    world.github.on_write("POST", "/repos/ana/kit/merge-upstream", 200, done);
    // GitHub's merge is a commit of its own.
    world.github.set(path, json!({ "ahead_by": 4, "behind_by": 0 }));
    let sync = Action::SyncFork { repo: "ana/kit".into(), upstream: "acme/kit".into(), branch: "main".into() };
    world.engine.act(1, sync).unwrap();
    assert_eq!(apart().1, 0, "shown at once");
    until("GitHub's new count", || apart() == (4, 0));
    assert_eq!(world.sent("/repos/ana/kit/merge-upstream"), [json!({ "branch": "main" })]);
    assert!(world.store.outbox(Some(1)).unwrap().is_empty());
}
