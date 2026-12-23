//! Copilot's spaces against the demo server.

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    models::{Repository, User},
    spaces::{Resource, Resources, Space, Spaces},
    vault::{MemoryVault, Vault},
};
use serde_json::{Value, json};
use store::{OutboxState, Store};
use sync::{
    Action, Config, Engine, Priority, Want,
    spaces::{self, NewResource, Owner, Settings, SpaceChange},
};
use testkit::{
    FakeGitHub,
    demo::{Copilot, Plan},
};

struct World {
    /// First, so it is dropped before the server it still asks things.
    engine: Engine,
    github: FakeGitHub,
    store: Arc<Store>,
    _dir: tempfile::TempDir,
}

impl World {
    fn new(plan: Plan) -> Self {
        let github = testkit::demo::start_with(0, Copilot { plan, seconds: 60 });
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "mona-dev".into(), ..Default::default() }).unwrap();
        let vault = Arc::new(MemoryVault::default());
        let tokens =
            Tokens { access: "demo-1".into(), refresh: None, expires_at: Some(now() + 9999), scopes: "repo".into() };
        vault.save(1, &tokens).unwrap();
        let mut config = Config::new(dir.path().into());
        (config.web, config.api) = (github.url(), github.url());
        config.gh = None;
        let engine = Engine::start(store.clone(), vault, config);
        Self { engine, github, store, _dir: dir }
    }

    fn try_ask<T: serde::de::DeserializeOwned>(&self, want: &Want) -> Result<T, String> {
        self.engine.want(1, want.clone(), Priority::Now, 0);
        until("an answer", || !self.engine.page_state(1, &want.key()).loading);
        let state = self.engine.page_state(1, &want.key());
        self.saved(want).ok_or_else(|| state.error.unwrap_or_default())
    }

    fn ask<T: serde::de::DeserializeOwned>(&self, want: &Want) -> T {
        self.try_ask(want).unwrap_or_else(|e| panic!("no {}: {e}", want.key()))
    }

    fn saved<T: serde::de::DeserializeOwned>(&self, want: &Want) -> Option<T> {
        self.store.page_as(1, &want.key()).unwrap()
    }

    /// Waits until GitHub has the change, or gives the refusal.
    fn act(&self, owner: &Owner, change: SpaceChange) -> Result<(), String> {
        self.queue(owner, change);
        self.settle()
    }

    /// Queues a change, which shows at once.
    fn queue(&self, owner: &Owner, change: SpaceChange) {
        self.engine.act(1, Action::Space { owner: owner.clone(), change }).unwrap();
    }

    fn settle(&self) -> Result<(), String> {
        until("the change to be over", || {
            self.store.outbox(Some(1)).unwrap().iter().all(|e| e.state == OutboxState::Failed)
        });
        let left = self.store.outbox(Some(1)).unwrap();
        left.first().map_or(Ok(()), |entry| Err(entry.error.clone().unwrap_or_default()))
    }

    fn all(&self, owner: &Owner) -> Vec<Space> {
        self.ask::<Spaces>(&spaces::list(owner)).spaces
    }

    fn resources(&self) -> Vec<Resource> {
        self.ask::<Resources>(&spaces::resources(&acme(), 1)).resources
    }

    /// The bodies of the changes that arrived, with their addresses.
    fn sent(&self, method: &str) -> Vec<(String, Value)> {
        let all = self.github.requests();
        let ours = all.iter().filter(|r| r.method == method && r.path.contains("/copilot-spaces"));
        ours.map(|r| (r.path.clone(), serde_json::from_str(&r.body).unwrap_or_default())).collect()
    }
}

fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(20), "waited too long for {what}");
        thread::sleep(Duration::from_millis(15));
    }
}

fn acme() -> Owner {
    Owner { login: "acme".into(), org: true }
}

fn mona() -> Owner {
    Owner { login: "mona-dev".into(), org: false }
}

#[test]
fn spaces_of_people_and_organizations_can_be_read() {
    let world = World::new(Plan::Personal);
    let names = |all: Vec<Space>| all.into_iter().map(|s| s.name).collect::<Vec<_>>();
    assert_eq!(names(world.all(&mona())), ["Learning Rust"]);
    assert_eq!(names(world.all(&acme())), ["Launch readiness", "Words for the website"]);
    let one: Space = world.ask(&spaces::one(&acme(), 1));
    assert!(one.general_instructions.contains("Never guess") && one.base_role == "writer");
    let all = world.resources();
    assert_eq!((all.len(), all[1].metadata.file_path.as_str()), (7, "README.md"));
    let repo: Repository = world.ask(&spaces::repository(all[1].metadata.repository_id.unwrap()));
    assert_eq!(repo.full_name, "acme/rocket");
}

#[test]
fn a_new_space_is_made_once_and_can_be_deleted() {
    let world = World::new(Plan::Personal);
    world.all(&acme());
    let new = Settings { name: Some("Moon base".into()), role: Some("reader".into()), ..Default::default() };
    world.act(&acme(), SpaceChange::Create(new)).unwrap();
    let made = world.saved::<Spaces>(&spaces::list(&acme())).unwrap().spaces.pop().unwrap();
    assert_eq!((made.number, made.name.as_str(), made.base_role.as_str()), (3, "Moon base", "reader"));
    assert_eq!(
        world.sent("POST"),
        [("/orgs/acme/copilot-spaces".to_string(), json!({ "name": "Moon base", "base_role": "reader" }),)]
    );

    world.queue(&acme(), SpaceChange::Delete { number: 3 });
    assert_eq!(world.saved::<Spaces>(&spaces::list(&acme())).unwrap().spaces.len(), 2);
    world.settle().unwrap();
    assert_eq!(world.all(&acme()).len(), 2);
    // Somebody else was faster.
    world.act(&acme(), SpaceChange::Delete { number: 3 }).unwrap();
}

#[test]
fn a_personal_space_that_github_keeps_comes_back() {
    let world = World::new(Plan::Personal);
    world.all(&mona());
    let error = world.act(&mona(), SpaceChange::Delete { number: 1 }).unwrap_err();
    assert!(error.contains("doesn't let you delete"), "{error}");
    until("the space", || world.saved::<Spaces>(&spaces::list(&mona())).unwrap().spaces.len() == 1);
}

#[test]
fn a_change_shows_at_once_and_sends_nothing_else() {
    let world = World::new(Plan::Personal);
    let one = spaces::one(&acme(), 1);
    world.all(&acme());
    let before: Space = world.ask(&one);
    let new = Settings { name: Some("Lift-off".into()), ..Settings::of(&before) };
    let settings = new.changes(&before);
    world.queue(&acme(), SpaceChange::Set { number: 1, settings });
    assert_eq!(world.saved::<Space>(&one).unwrap().name, "Lift-off");
    assert_eq!(world.saved::<Spaces>(&spaces::list(&acme())).unwrap().spaces[0].name, "Lift-off");
    world.settle().unwrap();
    assert_eq!(world.sent("PUT"), [("/orgs/acme/copilot-spaces/1".to_string(), json!({ "name": "Lift-off" }))]);
    let after: Space = world.ask(&one);
    assert_eq!((after.general_instructions, after.base_role), (before.general_instructions, before.base_role));
    assert_eq!(world.resources().len(), 7);
}

#[test]
fn a_refused_change_is_taken_back() {
    let world = World::new(Plan::Personal);
    let one = spaces::one(&acme(), 1);
    let before: Space = world.ask(&one);
    let settings = Settings { instructions: Some("x".repeat(4001)), ..Default::default() };
    let error = world.act(&acme(), SpaceChange::Set { number: 1, settings }).unwrap_err();
    assert!(error.contains("too long"), "{error}");
    until("the old settings", || world.saved::<Space>(&one).unwrap() == before);
}

#[test]
fn resources_are_added_with_the_number_of_their_repository() {
    let world = World::new(Plan::Personal);
    let before = world.resources().len();
    let repo = || "acme/rocket".to_string();
    let add = |resource| world.act(&acme(), SpaceChange::Add { number: 1, resource });
    add(NewResource::Repository { repo: "acme/website".into() }).unwrap();
    add(NewResource::File { repo: repo(), path: "src/main.rs".into() }).unwrap();
    add(NewResource::Issue { repo: repo(), number: 39 }).unwrap();
    add(NewResource::Pull { repo: repo(), number: 42 }).unwrap();
    add(NewResource::Text { name: "Rule".into(), text: "Be kind".into() }).unwrap();
    let now: Resources = world.saved(&spaces::resources(&acme(), 1)).unwrap();
    let kinds: Vec<_> = now.resources[before..].iter().map(|r| r.kind.as_str()).collect();
    assert_eq!(kinds, ["repository", "github_file", "github_issue", "github_pull_request", "free_text"]);
    let sent = world.sent("PUT");
    assert_eq!(sent.len(), 5);
    assert_eq!(
        sent[1].1,
        json!({ "resources_attributes": [{ "resource_type": "github_file",
            "metadata": { "repository_id": 101, "file_path": "src/main.rs" } }] })
    );

    let error = add(NewResource::Repository { repo: "acme/nowhere".into() }).unwrap_err();
    assert!(error.contains("no repository acme/nowhere"), "{error}");
    assert_eq!(world.sent("PUT").len(), 5, "nothing is sent about a repository that isn't there");
}

#[test]
fn a_text_changes_and_a_resource_goes_without_touching_the_others() {
    let world = World::new(Plan::Personal);
    let before = world.resources();
    let resources = spaces::resources(&acme(), 1);
    world.queue(
        &acme(),
        SpaceChange::SetText { number: 1, id: 105, name: "Checklist".into(), text: "Only one thing".into() },
    );
    assert_eq!(world.saved::<Resources>(&resources).unwrap().resources[4].metadata.text, "Only one thing");
    world.settle().unwrap();
    world.queue(&acme(), SpaceChange::Remove { number: 1, id: 101 });
    assert_eq!(world.saved::<Resources>(&resources).unwrap().resources.len(), before.len() - 1);
    world.settle().unwrap();
    let after = world.resources();
    assert_eq!(after[3].metadata.text, "Only one thing");
    assert_eq!(after[4..], before[5..]);
    assert_eq!(world.sent("PUT")[1].1, json!({ "resources_attributes": [{ "id": 101, "_destroy": true }] }));
}

#[test]
fn without_copilot_nothing_is_there() {
    let world = World::new(Plan::None);
    let error = world.try_ask::<Spaces>(&spaces::list(&mona())).unwrap_err();
    assert!(sync::agents::no_copilot(&error), "{error}");
}
