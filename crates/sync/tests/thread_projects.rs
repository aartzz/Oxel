//! Tests for an issue or pull request's projects: reading, optimistic edits, add/delete,
//! refusal recovery, arriving pages and adding on create.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    models::User,
    projects::{ItemsAnswer, ThreadProjectsAnswer, Value as FieldVal},
    vault::{MemoryVault, Vault},
};
use serde_json::{Value, json};
use store::{OutboxState, Store};
use sync::{
    Action, Config, Created, Engine, Priority, Want,
    projects::{self, InTo, NewValue, ProjectChange},
    wants,
};
use testkit::FakeGitHub;

struct World {
    engine: Engine,
    github: FakeGitHub,
    store: Arc<Store>,
    _dir: tempfile::TempDir,
}

impl World {
    fn demo() -> Self {
        let github = FakeGitHub::start();
        testkit::demo::install(&github);
        Self::with_server(github, "demo-1", "mona-dev")
    }

    fn custom() -> Self {
        let github = FakeGitHub::start();
        github.set("/notifications", json!([]));
        let token = github.add_user(1, "mona-dev");
        Self::with_server(github, &token, "mona-dev")
    }

    fn with_server(github: FakeGitHub, token: &str, login: &str) -> Self {
        let vault = Arc::new(MemoryVault::default());
        let tokens =
            Tokens { access: token.into(), refresh: None, expires_at: Some(now() + 9999), scopes: String::new() };
        vault.save(1, &tokens).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: login.into(), ..Default::default() }).unwrap();
        let mut config = Config::new(dir.path().into());
        (config.web, config.api) = (github.url(), github.url());
        config.poll_every = Duration::from_millis(50);
        let engine = Engine::start(store.clone(), vault, config);
        Self { engine, github, store, _dir: dir }
    }

    fn fetch(&self, what: &str, want: Want) {
        let key = want.key();
        self.engine.want(1, want, Priority::Now, 0);
        until(what, || !self.engine.page_state(1, &key).loading);
        assert_eq!(self.engine.page_state(1, &key).error, None, "key {key}");
    }

    fn act_project(&self, owner: &str, number: u64, project: &str, change: ProjectChange) {
        self.engine.act(1, Action::Project { owner: owner.into(), number, project: project.into(), change }).unwrap();
    }

    fn wait_outbox_empty(&self, what: &str) {
        until(what, || self.store.outbox(Some(1)).unwrap().is_empty());
    }

    fn thread_projects(&self, repo: &str, number: u64) -> ThreadProjectsAnswer {
        self.store.page_as(1, &projects::thread_projects(repo, number).key()).unwrap().unwrap()
    }

    fn project_items(&self, owner: &str, number: u64) -> ItemsAnswer {
        self.store.page_as(1, &projects::items(owner, number, "", None).key()).unwrap().unwrap()
    }
}

#[track_caller]
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10), "waited too long for: {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn choice(id: &str, name: &str, color: &str) -> FieldVal {
    FieldVal::Choice { id: id.into(), name: name.into(), color: color.into() }
}

fn custom_project_and_thread_server(world: &World, refuse: Arc<AtomicBool>) {
    let project_reply = json!({
        "data": { "repositoryOwner": { "projectV2": {
            "id": "PVT_1", "number": 1, "title": "Plan", "viewerCanUpdate": true,
            "fields": { "nodes": [{
                "__typename": "ProjectV2SingleSelectField",
                "id": "F_STATUS", "name": "Status", "dataType": "SINGLE_SELECT", "isIssueField": false,
                "options": [
                    { "id": "OPT_READY", "name": "Ready", "color": "BLUE", "description": null },
                    { "id": "OPT_DONE", "name": "Done", "color": "GREEN", "description": null }
                ]
            }]},
            "views": { "nodes": [] }
        }}}
    });
    let thread_reply = json!({
        "data": { "repository": { "issueOrPullRequest": { "projectItems": { "nodes": [{
            "id": "PVTI_1", "type": "ISSUE", "isArchived": false,
            "project": {
                "id": "PVT_1", "number": 1, "title": "Plan",
                "url": "https://github.com/orgs/acme/projects/1",
                "closed": false, "viewerCanUpdate": true,
                "owner": { "__typename": "Organization", "login": "acme" }
            },
            "fieldValues": { "nodes": [{
                "__typename": "ProjectV2ItemFieldSingleSelectValue",
                "field": { "id": "F_STATUS", "name": "Status" },
                "optionId": "OPT_READY", "name": "Ready", "color": "BLUE"
            }]}
        }]}}}}
    });
    world.github.on_any(move |rec| {
        if rec.path != "/graphql" {
            return None;
        }
        let body: Value = serde_json::from_str(&rec.body).ok()?;
        let query = body["query"].as_str()?;
        if query.contains("query ThreadProjects(") {
            return Some((200, thread_reply.clone()));
        }
        if query.contains("query Project(") {
            return Some((200, project_reply.clone()));
        }
        if query.contains("updateProjectV2ItemFieldValue") || query.contains("deleteProjectV2Item") {
            if refuse.load(Ordering::SeqCst) {
                return Some((200, json!({ "errors": [{ "type": "FORBIDDEN", "message": "read only" }] })));
            }
            return Some((503, json!({ "message": "temporary error" })));
        }
        None
    });
}

#[test]
fn reads_demo_thread_projects_and_status() {
    let world = World::demo();
    world.fetch("thread projects for acme/website#10", projects::thread_projects("acme/website", 10));

    let ans = world.thread_projects("acme/website", 10);
    let items: Vec<_> = ans.items().collect();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].project.owner.login, "acme");
    assert_eq!(items[0].project.number, 2);
    assert_eq!(items[0].status(), Some(choice("OPT2_IN_PROGRESS", "In progress", "YELLOW")));
}

#[test]
fn setting_status_updates_thread_and_project_immediately_and_after_send() {
    let world = World::demo();
    world.fetch("project acme/2", projects::project("acme", 2));
    world.fetch("items of acme/2", projects::items("acme", 2, "", None));
    world.fetch("thread projects for acme/website#10", projects::thread_projects("acme/website", 10));

    world.act_project(
        "acme",
        2,
        "PVT_acme_2",
        ProjectChange::Set {
            item: "PVTI_W_2".into(),
            field: "F2_STATUS".into(),
            value: NewValue::Choice("OPT2_DONE".into()),
        },
    );

    let done = Some(choice("OPT2_DONE", "Done", "GREEN"));
    let thread_status = || world.thread_projects("acme/website", 10).items().next().unwrap().status();
    let item_status = || {
        world
            .project_items("acme", 2)
            .items()
            .unwrap()
            .nodes
            .iter()
            .flatten()
            .find(|i| i.id == "PVTI_W_2")
            .unwrap()
            .value("F2_STATUS")
    };

    assert_eq!(thread_status(), done);
    assert_eq!(item_status(), done);

    world.wait_outbox_empty("set status sent to demo server");

    assert_eq!(thread_status(), done);
    assert_eq!(item_status(), done);
}

#[test]
fn add_and_delete_update_thread_projects_immediately_and_after_send() {
    let world = World::demo();
    world.fetch("project acme/1", projects::project("acme", 1));
    world.fetch("issue acme/website#9", wants::issue("acme/website", 9));
    world.fetch("thread projects for acme/website#9", projects::thread_projects("acme/website", 9));
    assert_eq!(world.thread_projects("acme/website", 9).items().count(), 0);

    let held = world.github.hold();
    world.act_project(
        "acme",
        1,
        "PVT_acme_1",
        ProjectChange::Add { repo: "acme/website".into(), item_number: 9, set: vec![] },
    );

    let pending: Vec<_> = world.thread_projects("acme/website", 9).items().cloned().collect();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].project.title, "Rocket launch plan");
    assert!(pending[0].id.starts_with("pending:"), "expected pending id, got {}", pending[0].id);

    drop(held);
    world.wait_outbox_empty("add acme/website#9 to acme/1");

    let added: Vec<_> = world.thread_projects("acme/website", 9).items().cloned().collect();
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].project.id, "PVT_acme_1");
    assert!(!added[0].id.starts_with("pending:"), "expected real id, got {}", added[0].id);
    let real_id = added[0].id.clone();

    let held = world.github.hold();
    world.act_project("acme", 1, "PVT_acme_1", ProjectChange::Delete { item: real_id });
    assert_eq!(world.thread_projects("acme/website", 9).items().count(), 0);

    drop(held);
    world.wait_outbox_empty("delete acme/website#9 from acme/1");
    assert_eq!(world.thread_projects("acme/website", 9).items().count(), 0);
}

#[test]
fn waiting_set_survives_arriving_thread_answer_and_refused_set_restores_status() {
    let world = World::custom();
    let refuse = Arc::new(AtomicBool::new(false));
    custom_project_and_thread_server(&world, refuse.clone());

    world.fetch("custom project acme/1", projects::project("acme", 1));
    world.fetch("custom thread projects", projects::thread_projects("acme/rocket", 1));

    let ready = Some(choice("OPT_READY", "Ready", "BLUE"));
    let done = Some(choice("OPT_DONE", "Done", "GREEN"));
    let status = || world.thread_projects("acme/rocket", 1).items().next().unwrap().status();
    assert_eq!(status(), ready);

    world.act_project(
        "acme",
        1,
        "PVT_1",
        ProjectChange::Set {
            item: "PVTI_1".into(),
            field: "F_STATUS".into(),
            value: NewValue::Choice("OPT_DONE".into()),
        },
    );
    assert_eq!(status(), done);

    // Fresh thread answer arrives while Set is still waiting in outbox.
    world.fetch("fresh thread projects while set waits", projects::thread_projects("acme/rocket", 1));
    assert_eq!(status(), done);

    // Server now refuses Set permanently; old status returns.
    refuse.store(true, Ordering::SeqCst);
    until("refused set outbox failure", || {
        world.store.outbox(Some(1)).unwrap().iter().any(|e| e.state == OutboxState::Failed)
    });
    until("old status restored after refused set", || status() == ready);
}

#[test]
fn refused_delete_restores_project_in_thread_answer() {
    let world = World::custom();
    let refuse = Arc::new(AtomicBool::new(false));
    custom_project_and_thread_server(&world, refuse.clone());

    world.fetch("custom thread projects before delete", projects::thread_projects("acme/rocket", 1));
    assert_eq!(world.thread_projects("acme/rocket", 1).items().count(), 1);

    world.act_project("acme", 1, "PVT_1", ProjectChange::Delete { item: "PVTI_1".into() });
    assert_eq!(world.thread_projects("acme/rocket", 1).items().count(), 0);

    refuse.store(true, Ordering::SeqCst);
    until("refused delete outbox failure", || {
        world.store.outbox(Some(1)).unwrap().iter().any(|e| e.state == OutboxState::Failed)
    });
    until("project restored after refused delete", || {
        world.thread_projects("acme/rocket", 1).items().any(|i| i.id == "PVTI_1")
    });
}

#[test]
fn create_issue_with_project_puts_it_into_that_project() {
    let world = World::demo();
    let entry = world
        .engine
        .create(
            1,
            Action::CreateIssue {
                repo: "acme/website".into(),
                title: "Verify beacon gif".into(),
                body: "Check rendering.".into(),
                labels: vec![],
                assignees: vec![],
                milestone: None,
                kind: None,
                projects: vec![InTo { id: "PVT_acme_2".into(), owner: "acme".into(), number: 2 }],
            },
        )
        .unwrap();

    world.wait_outbox_empty("create issue and add it to acme/2");

    let created: Created = world.store.setting(&format!("created:{entry}")).unwrap().unwrap();
    world.fetch("thread projects for created issue", projects::thread_projects(&created.repo, created.number));

    let ans = world.thread_projects(&created.repo, created.number);
    let items: Vec<_> = ans.items().collect();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].project.id, "PVT_acme_2");
    assert_eq!(items[0].project.owner.login, "acme");
    assert_eq!(items[0].project.number, 2);
}
