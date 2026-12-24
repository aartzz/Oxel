//! Changes from the pages about code, on the demo GitHub: shown at once, sent once, and taken back when
//! it refuses.

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    code::GqlBranchesData,
    editing::Branch,
    models::{Repository, User},
    vault::{MemoryVault, Vault},
};
use store::{OutboxState, Store};
use sync::{Action, Config, Engine, Priority, Want, about::AboutChange, branches::BranchChange, code};
use testkit::{FakeGitHub, demo};

const ROCKET: &str = "acme/rocket";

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
        assert!(start.elapsed() < Duration::from_secs(15), "waited too long for: {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

impl World {
    fn new() -> Self {
        let github = FakeGitHub::start();
        demo::install(&github);
        let vault = Arc::new(MemoryVault::default());
        let tokens =
            Tokens { access: "demo-1".into(), refresh: None, expires_at: Some(now() + 9999), scopes: String::new() };
        vault.save(1, &tokens).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "mona-dev".into(), ..Default::default() }).unwrap();
        let mut config = Config::new(dir.path().into());
        (config.web, config.api) = (github.url(), github.url());
        config.poll_every = Duration::from_millis(500);
        Self { engine: Engine::start(store.clone(), vault, config), github, store, _dir: dir }
    }

    /// Asks anew, and waits for the answer.
    fn load(&self, want: Want) {
        let key = want.key();
        self.store.expire_pages(1).unwrap();
        self.engine.want(1, want, Priority::Now, 0);
        until(&key, || self.store.page(1, &key).unwrap().is_some_and(|p| p.fetched_at > 0));
    }

    fn branches(&self) -> Vec<String> {
        let data: GqlBranchesData = self.store.page_as(1, &code::branches(ROCKET, "main").key()).unwrap().unwrap();
        data.repository.unwrap().refs.nodes.into_iter().map(|b| b.name).collect()
    }

    fn has(&self, name: &str) -> bool {
        self.branches().iter().any(|b| b == name)
    }

    fn change(&self, change: BranchChange) {
        self.engine.act(1, Action::Branch { repo: ROCKET.into(), base: "main".into(), change }).unwrap();
    }

    fn settled(&self) {
        until("the outbox", || {
            self.store.outbox(Some(1)).unwrap().iter().all(|entry| entry.state == OutboxState::Failed)
        });
    }

    fn failed(&self) -> Vec<String> {
        self.store.outbox(Some(1)).unwrap().into_iter().filter_map(|entry| entry.error).collect()
    }

    fn sent(&self, method: &str) -> usize {
        self.github.requests().iter().filter(|r| r.method == method && r.path.starts_with("/repos/")).count()
    }
}

#[test]
fn a_branch_is_made_renamed_deleted_and_restored() {
    let world = World::new();
    world.load(code::branches(ROCKET, "main"));
    world.load(code::branches_rest(ROCKET));
    let list: Vec<Branch> = world.store.page_as(1, &code::branches_rest(ROCKET).key()).unwrap().unwrap();
    let sha = list.iter().find(|b| b.name == "feat/gimbal-v2").unwrap().commit.sha.clone();

    world.change(BranchChange::Create { name: "feat/new#1".into(), sha: sha.clone() });
    assert!(world.has("feat/new#1"), "shown at once");
    world.settled();
    world.change(BranchChange::Rename { from: "feat/new#1".into(), to: "feat/better".into() });
    assert!(world.has("feat/better") && !world.has("feat/new#1"));
    world.settled();
    world.load(code::branches(ROCKET, "main"));
    assert!(world.has("feat/better") && !world.has("feat/new#1"), "GitHub says so too");

    world.change(BranchChange::Delete { name: "feat/better".into(), sha: sha.clone() });
    assert!(!world.has("feat/better"));
    world.settled();
    world.change(BranchChange::Create { name: "feat/better".into(), sha });
    assert!(world.has("feat/better"));
    world.settled();
    world.load(code::branches(ROCKET, "main"));
    assert!(world.has("feat/better"));
    assert_eq!(world.failed(), Vec::<String>::new());
    assert_eq!((world.sent("POST"), world.sent("DELETE")), (3, 1), "each was sent once");
}

#[test]
fn the_default_branch_keeps_its_name_until_github_has_the_new_one() {
    let world = World::new();
    world.load(code::repository(ROCKET));
    let default = || {
        let repo: Repository = world.store.page_as(1, &code::repository(ROCKET).key()).unwrap().unwrap();
        repo.default_branch
    };
    let change = BranchChange::Rename { from: "main".into(), to: "trunk".into() };
    world.change(change);
    until("the new name", || default() == "trunk");
    world.settled();
    // The page asks for the list anew, because its address has the default branch in it.
    world.load(code::branches(ROCKET, "trunk"));
    assert_eq!(world.failed(), Vec::<String>::new());
    assert_eq!(world.sent("POST"), 1);
}

#[test]
fn refused_branch_changes_are_taken_back() {
    let world = World::new();
    world.load(code::branches(ROCKET, "main"));
    let before = world.branches();
    // Somebody pushed to it in the meantime.
    world.change(BranchChange::Delete { name: "legacy/mk3-adapter".into(), sha: "0".repeat(40) });
    world.settled();
    until("the branch", || world.has("legacy/mk3-adapter"));
    assert!(world.failed()[0].contains("moved"), "{:?}", world.failed());
    assert_eq!(world.sent("DELETE"), 0);

    world.change(BranchChange::Rename { from: "feat/gimbal-v2".into(), to: "feat/telemetry-stream".into() });
    world.settled();
    until("the old names", || {
        let (mut now, mut before) = (world.branches(), before.clone());
        now.sort();
        before.sort();
        now == before
    });
    assert_eq!(world.failed().len(), 2);
}

#[test]
fn the_about_box_is_changed_or_left_as_it_was() {
    let world = World::new();
    world.load(code::repository(ROCKET));
    let about = || {
        let repo: Repository = world.store.page_as(1, &code::repository(ROCKET).key()).unwrap().unwrap();
        (repo.description.unwrap_or_default(), repo.homepage.unwrap_or_default(), repo.topics)
    };
    let act = |change| world.engine.act(1, Action::About { repo: ROCKET.into(), change }).unwrap();
    let before = about();
    // Only the topics: the rest isn't sent at all.
    act(AboutChange { topics: Some(vec!["rust".into(), "space".into()]), ..Default::default() });
    let now = (before.0.clone(), before.1.clone(), vec!["rust".to_string(), "space".into()]);
    assert_eq!(about(), now);
    world.settled();
    assert!(!world.github.requests().iter().any(|r| r.method == "PATCH"));

    act(AboutChange { description: Some("Flies".into()), homepage: Some(String::new()), topics: None });
    world.settled();
    world.load(code::repository(ROCKET));
    let now = ("Flies".to_string(), String::new(), now.2);
    assert_eq!(about(), now);

    act(AboutChange { description: Some("x".repeat(351)), ..Default::default() });
    world.settled();
    until("the old description", || about() == now);
    assert!(world.failed()[0].contains("too long"), "{:?}", world.failed());
}

#[test]
fn commits_of_a_person_are_found_by_id() {
    let world = World::new();
    let id_of = |login: &str| {
        world.load(code::person(login));
        let answer: serde_json::Value = world.store.page_as(1, &code::person(login).key()).unwrap().unwrap();
        answer["repositoryOwner"]["id"].as_str().map(String::from)
    };
    // Bots have none, so their commits are asked for by name.
    assert_eq!(id_of("dependabot[bot]"), None);
    let id = id_of("ada").unwrap();
    let list = |since: &str| {
        let want = code::commits_of(ROCKET, "", "", None, &id, since);
        world.load(want.clone());
        let answer: serde_json::Value = world.store.page_as(1, &want.key()).unwrap().unwrap();
        github::code::parse_commit_history(&answer)
    };
    let found = list("");
    assert!(!found.commits.is_empty() && found.next.is_none());
    assert!(found.commits.iter().all(|c| c.author.as_ref().is_some_and(|user| user.login == "ada")));
    assert!(
        found.commits.iter().all(|c| !c.title().is_empty() && !c.commit.committer.as_ref().unwrap().date.is_empty())
    );
    assert!(list("2100-01-01").commits.is_empty());
}
