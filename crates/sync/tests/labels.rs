//! Changes to repository labels and milestones against the demo.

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
    Action, Config, Created, Engine, Priority, Want, editing,
    labels::{self, LabelChange, MilestoneChange},
    lists, wants,
};
use testkit::FakeGitHub;

const REPO: &str = "acme/rocket";

struct World {
    engine: Engine,
    github: FakeGitHub,
    store: Arc<Store>,
    _dir: tempfile::TempDir,
}

#[track_caller]
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(20), "waited too long for: {what}");
        thread::sleep(Duration::from_millis(5));
    }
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
        config.poll_every = Duration::from_secs(1);
        config.gh = Some(concat!(env!("CARGO_MANIFEST_DIR"), "/../gh/tests/fake_gh.sh").into());
        let engine = Engine::start(store.clone(), vault, config);
        let world = Self { engine, github, store, _dir: dir };
        for want in [
            editing::labels(REPO),
            labels::page(REPO, None),
            editing::milestones(REPO),
            labels::closed_milestones(REPO),
            wants::issue(REPO, 38),
        ] {
            world.engine.want(1, want.clone(), Priority::Now, 0);
            until("saved answer", || world.store.page(1, &want.key()).unwrap().is_some());
        }
        world
    }

    fn settled(&self) {
        until("the outbox", || {
            let list = self.store.outbox(Some(1)).unwrap();
            let failed = list.iter().find(|e| e.state == OutboxState::Failed);
            assert!(failed.is_none(), "{failed:?}");
            list.is_empty()
        });
    }

    fn read(&self, w: Want) -> Value {
        self.store.page_as(1, &w.key()).unwrap().unwrap()
    }

    fn label(&self, change: LabelChange) {
        self.engine.act(1, Action::Label { repo: REPO.into(), change }).unwrap()
    }

    fn milestone(&self, change: MilestoneChange) -> u64 {
        self.engine.create(1, Action::Milestone { repo: REPO.into(), change }).unwrap()
    }

    fn count(&self, method: &str, path: &str) -> usize {
        self.github
            .requests()
            .iter()
            .filter(|r| {
                r.method == method && r.path.contains(path) && r.authorization.as_deref() == Some("Bearer demo-1")
            })
            .count()
    }

    fn has(&self, name: &str, yes: bool) {
        for list in
            [&self.read(editing::labels(REPO)), &self.read(labels::page(REPO, None))["repository"]["labels"]["nodes"]]
        {
            assert_eq!(list.as_array().unwrap().iter().filter(|l| l["name"] == name).count(), usize::from(yes));
        }
    }

    // Forward the first write, then lose its answer on the way back.
    fn lose(&self, method: &'static str, part: &'static str) {
        let url = self.github.url();
        let first = std::sync::atomic::AtomicBool::new(true);
        self.github.before(move |r| {
            if r.method != method || !r.path.contains(part) || !first.swap(false, std::sync::atomic::Ordering::SeqCst) {
                return None;
            }
            let path = format!("{url}{}", r.path);
            let request = if method == "POST" { ureq::post(path) } else { ureq::patch(path) };
            request.header("Authorization", "Bearer demo-2").send(r.body.clone()).unwrap();
            Some((502, json!({})))
        });
    }
}

fn create(name: &str) -> LabelChange {
    LabelChange::Create { name: name.into(), color: "abcdef".into(), description: "Test".into() }
}

fn rename(name: &str, new_name: &str) -> LabelChange {
    LabelChange::Edit {
        name: name.into(),
        new_name: new_name.into(),
        color: "123456".into(),
        description: String::new(),
    }
}

#[test]
fn each_change_shows_before_its_one_answer() {
    let w = World::new();
    let special = "area/ui? 🚀 +";
    for (change, method, name, yes) in [
        (create("new"), "POST", "new", true),
        (rename("new", special), "PATCH", special, true),
        (LabelChange::Delete { name: special.into() }, "DELETE", special, false),
    ] {
        let held = w.github.hold();
        w.label(change);
        w.has(name, yes);
        drop(held);
        w.settled();
        assert_eq!(w.count(method, "/labels"), 1);
        w.has(name, yes);
    }
}

#[test]
fn a_rename_only_reaches_issues_here() {
    let w = World::new();
    let page = |repo: &str| {
        lists::page(
            repo,
            false,
            &lists::Search {
                text: format!("repo:{repo} is:issue"),
                open: String::new(),
                closed: String::new(),
                ..Default::default()
            },
            None,
        )
    };
    let other = "acme/website";
    for repo in [REPO, other] {
        w.store
            .save_page(
                1,
                &page(repo).key(),
                r#"{"list":{"nodes":[{"labels":{"nodes":[{"name":"bug"}]}}]}}"#,
                None,
                None,
            )
            .unwrap();
    }
    w.label(rename("bug", "fault"));
    w.settled();
    assert_eq!(w.read(wants::issue(REPO, 38))["labels"][0]["name"], "fault");
    for (repo, expected) in [(REPO, "fault"), (other, "bug")] {
        assert_eq!(w.read(page(repo))["list"]["nodes"][0]["labels"]["nodes"][0]["name"], expected);
    }
}

#[test]
fn a_refused_rename_leaves_the_issue_alone() {
    let w = World::new();
    let issue = wants::issue(REPO, 38);
    let before = w.read(issue.clone());
    w.label(rename("bug", "GUIDANCE"));
    until("refusal", || w.store.outbox(Some(1)).unwrap().iter().any(|e| e.state == OutboxState::Failed));
    assert_eq!(w.read(issue), before);
}

#[test]
fn lost_label_answers_are_retried() {
    let w = World::new();
    for (method, change, name) in [("POST", create("new"), "new"), ("PATCH", rename("new", "renamed"), "renamed")] {
        w.lose(method, "/labels");
        w.label(change);
        w.settled();
        w.has(name, true);
        assert_eq!(w.count(method, "/labels"), 2);
    }
    w.has("new", false);
}

fn new_milestone() -> MilestoneChange {
    MilestoneChange::Create { title: "Flight".into(), description: "Launch".into(), due: Some("2027-01-02".into()) }
}

#[test]
fn a_milestone_can_be_edited_closed_reopened_and_deleted() {
    let w = World::new();
    let entry = w.milestone(new_milestone());
    w.settled();
    let number = w.store.setting::<Created>(&format!("created:{entry}")).unwrap().unwrap().number;
    assert_ne!(number, 0);
    let has = |want| w.read(want).as_array().unwrap().iter().any(|m| m["number"] == number && m["title"] == "Landing");
    w.milestone(MilestoneChange::Edit { number, title: "Landing".into(), description: "Back".into(), due: None });
    w.settled();
    assert!(has(editing::milestones(REPO)));
    for open in [false, true] {
        w.milestone(MilestoneChange::State { number, open });
        w.settled();
        assert_eq!(has(editing::milestones(REPO)), open);
        assert_eq!(has(labels::closed_milestones(REPO)), !open);
    }
    w.milestone(MilestoneChange::Delete { number });
    w.settled();
    assert!(!has(editing::milestones(REPO)));
    assert_eq!(w.count("PATCH", "/milestones/"), 3);
    assert_eq!(w.count("DELETE", "/milestones/"), 1);
}

#[test]
fn a_lost_milestone_answer_leaves_one() {
    let w = World::new();
    w.lose("POST", "/milestones");
    let entry = w.milestone(new_milestone());
    w.settled();
    let made = w.store.setting::<Created>(&format!("created:{entry}")).unwrap().unwrap();
    let list = w.read(editing::milestones(REPO));
    let flights: Vec<_> = list.as_array().unwrap().iter().filter(|m| m["title"] == "Flight").collect();
    assert_eq!(flights.len(), 1);
    assert_eq!(flights[0]["number"], made.number);
    assert_eq!(w.count("POST", "/milestones"), 2);
}
