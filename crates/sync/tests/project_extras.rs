//! Tests for project status updates, archive page, unarchive, convert, and project list paging.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    models::User,
    projects::{ItemsAnswer, ProjectAnswer, ProjectsAnswer, StatusUpdatesAnswer},
    vault::{MemoryVault, Vault},
};
use serde_json::{Value, json};
use store::{OutboxState, Store};
use sync::{
    Action, Config, Engine, Priority, Want,
    projects::{self, FieldUpdate, ProjectChange, StatusChange},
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

    fn fetch(&self, want: Want) {
        let key = want.key();
        self.engine.want(1, want, Priority::Now, 0);
        until("page fetch", || !self.engine.page_state(1, &key).loading);
        assert_eq!(self.engine.page_state(1, &key).error, None, "key {key}");
    }

    fn act(&self, change: ProjectChange) {
        self.engine
            .act(1, Action::Project { owner: "acme".into(), number: 1, project: "PVT_acme_1".into(), change })
            .unwrap();
    }

    fn wait_outbox_empty(&self) {
        until("outbox empty", || self.store.outbox(Some(1)).unwrap().is_empty());
    }

    fn wait_failed(&self) {
        until("outbox failed", || self.store.outbox(Some(1)).unwrap().iter().any(|e| e.state == OutboxState::Failed));
    }

    fn status_page(&self) -> StatusUpdatesAnswer {
        self.store.page_as(1, &projects::status_updates("acme", 1, None).key()).unwrap().unwrap()
    }

    fn archived(&self, query: &str, after: Option<&str>) -> ItemsAnswer {
        self.store.page_as(1, &projects::archived_items("acme", 1, query, after).key()).unwrap().unwrap()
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

#[test]
fn status_updates_create_edit_only_changed_and_delete() {
    let world = World::demo();
    world.fetch(projects::project("acme", 1));
    world.fetch(projects::status_updates("acme", 1, None));

    let proj: ProjectAnswer = world.store.page_as(1, &projects::project("acme", 1).key()).unwrap().unwrap();
    assert_eq!(proj.project().unwrap().status(), Some("ON_TRACK"));
    assert_eq!(world.status_page().updates().unwrap().total_count, 2);

    // Create a new status update.
    world.act(ProjectChange::Status(StatusChange::Create {
        status: Some("OFF_TRACK".into()),
        start_date: Some("2026-12-01".into()),
        target_date: Some("2026-12-30".into()),
        body: "Blocked on valve supply.".into(),
    }));
    // Optimistically updates the header status badge.
    let proj_opt: ProjectAnswer = world.store.page_as(1, &projects::project("acme", 1).key()).unwrap().unwrap();
    assert_eq!(proj_opt.project().unwrap().status(), Some("OFF_TRACK"));
    world.wait_outbox_empty();

    let created = world.status_page().updates().unwrap().nodes[0].as_ref().unwrap().clone();
    assert_eq!(created.status.as_deref(), Some("OFF_TRACK"));
    assert_eq!(created.start_date.as_deref(), Some("2026-12-01"));
    assert_eq!(created.target_date.as_deref(), Some("2026-12-30"));

    // Edit: clear target_date (must send null) and leave status/start_date/body omitted.
    world.act(ProjectChange::Status(StatusChange::Edit {
        id: created.id.clone(),
        status: FieldUpdate::Keep,
        start_date: FieldUpdate::Keep,
        target_date: FieldUpdate::Clear,
        body: None,
    }));
    world.wait_outbox_empty();

    let edit_req = world
        .github
        .requests()
        .into_iter()
        .rev()
        .find(|r| r.path == "/graphql" && r.body.contains("updateProjectV2StatusUpdate"))
        .expect("edit mutation sent");
    let parsed: Value = serde_json::from_str(&edit_req.body).unwrap();
    let input = parsed["variables"]["input"].as_object().unwrap();
    assert!(input.contains_key("targetDate"));
    assert!(input["targetDate"].is_null(), "clearing a date must send null");
    assert!(!input.contains_key("status"), "unchanged status must be omitted");
    assert!(!input.contains_key("startDate"), "unchanged startDate must be omitted");
    assert!(!input.contains_key("body"), "unchanged body must be omitted");

    let after_edit = world.status_page().updates().unwrap().nodes[0].as_ref().unwrap().clone();
    assert_eq!(after_edit.target_date, None);
    assert_eq!(after_edit.start_date.as_deref(), Some("2026-12-01"));
    assert_eq!(after_edit.status.as_deref(), Some("OFF_TRACK"));

    // Delete the created update.
    world.act(ProjectChange::Status(StatusChange::Delete { id: created.id }));
    world.wait_outbox_empty();
    assert_eq!(world.status_page().updates().unwrap().total_count, 2);
    let proj_after: ProjectAnswer = world.store.page_as(1, &projects::project("acme", 1).key()).unwrap().unwrap();
    assert_eq!(proj_after.project().unwrap().status(), Some("ON_TRACK"));
}

#[test]
fn refused_status_changes_are_taken_back_and_create_is_not_repeated() {
    let world = World::custom();
    let create_calls = Arc::new(AtomicUsize::new(0));
    let create_counter = create_calls.clone();
    world.github.on_any(move |rec| {
        if rec.path != "/graphql" {
            return None;
        }
        let body: Value = serde_json::from_str(&rec.body).ok()?;
        let query = body["query"].as_str()?;
        if query.contains("query Project(") {
            return Some((
                200,
                json!({ "data": { "repositoryOwner": { "projectV2": {
                    "id": "PVT_acme_1", "number": 1, "title": "Plan", "viewerCanUpdate": true,
                    "statusUpdates": { "nodes": [{ "status": "ON_TRACK" }] },
                    "repositories": { "nodes": [] },
                    "fields": { "nodes": [] }, "views": { "nodes": [] }
                }}}}),
            ));
        }
        if query.contains("ProjectStatusUpdates") {
            return Some((
                200,
                json!({ "data": { "repositoryOwner": { "projectV2": { "statusUpdates": {
                    "totalCount": 1,
                    "pageInfo": { "hasNextPage": false, "endCursor": null },
                    "nodes": [{
                        "id": "SU_1", "status": "ON_TRACK", "body": "Good", "bodyHTML": "<p>Good</p>",
                        "startDate": null, "targetDate": null, "createdAt": "2026-12-20T00:00:00Z",
                        "updatedAt": "2026-12-20T00:00:00Z", "creator": { "login": "mona-dev", "avatarUrl": "" }
                    }]
                }}}}}),
            ));
        }
        if query.contains("createProjectV2StatusUpdate") {
            create_counter.fetch_add(1, Ordering::SeqCst);
            return Some((502, json!({ "message": "Bad Gateway" })));
        }
        if query.contains("updateProjectV2StatusUpdate") || query.contains("deleteProjectV2StatusUpdate") {
            return Some((200, json!({ "errors": [{ "type": "FORBIDDEN", "message": "not allowed" }] })));
        }
        None
    });

    world.fetch(projects::project("acme", 1));
    world.fetch(projects::status_updates("acme", 1, None));

    // Uncertain 502 on Create: fails without repeating automatically.
    world.act(ProjectChange::Status(StatusChange::Create {
        status: Some("AT_RISK".into()),
        start_date: None,
        target_date: None,
        body: "Slipping".into(),
    }));
    world.wait_failed();
    assert_eq!(create_calls.load(Ordering::SeqCst), 1, "create must not be repeated after uncertain answer");
    let e = world.store.outbox(Some(1)).unwrap()[0].clone();
    world.engine.discard(&e).unwrap();
    world.fetch(projects::status_updates("acme", 1, None));
    assert_eq!(world.status_page().updates().unwrap().total_count, 1);

    // Refused Edit is taken back on refetch.
    world.act(ProjectChange::Status(StatusChange::Edit {
        id: "SU_1".into(),
        status: FieldUpdate::Set("OFF_TRACK".into()),
        start_date: FieldUpdate::Keep,
        target_date: FieldUpdate::Keep,
        body: None,
    }));
    world.wait_failed();
    until("edit taken back", || {
        world.status_page().updates().unwrap().nodes[0].as_ref().unwrap().status.as_deref() == Some("ON_TRACK")
    });
    let e = world.store.outbox(Some(1)).unwrap()[0].clone();
    world.engine.discard(&e).unwrap();

    // Refused Delete is taken back on refetch.
    world.act(ProjectChange::Status(StatusChange::Delete { id: "SU_1".into() }));
    world.wait_failed();
    until("delete taken back", || world.status_page().updates().unwrap().total_count == 1);
}

#[test]
fn archived_items_search_restore_and_refused_unarchive() {
    let world = World::demo();
    world.fetch(projects::archived_items("acme", 1, "", None));
    assert_eq!(world.archived("", None).items().unwrap().total_count, 2);

    // Server-side search narrows archived items.
    world.fetch(projects::archived_items("acme", 1, "checklist", None));
    let searched = world.archived("checklist", None);
    assert_eq!(searched.items().unwrap().total_count, 1);
    assert_eq!(searched.items().unwrap().nodes[0].as_ref().unwrap().id, "PVTI_ARCH_2");

    // Restore (unarchive) removes from archived list and lands on server.
    world.act(ProjectChange::Unarchive { item: "PVTI_ARCH_1".into() });
    assert_eq!(world.archived("", None).items().unwrap().total_count, 1);
    world.wait_outbox_empty();
    world.fetch(projects::archived_items("acme", 1, "", None));
    assert_eq!(world.archived("", None).items().unwrap().total_count, 1);

    // Refused unarchive is taken back. The refusal waits until the test saw the item go.
    let custom = World::custom();
    let seen = Arc::new(AtomicBool::new(false));
    let looked = seen.clone();
    custom.github.on_any(move |rec| {
        if rec.path != "/graphql" {
            return None;
        }
        let body: Value = serde_json::from_str(&rec.body).ok()?;
        let query = body["query"].as_str()?;
        if query.contains("ProjectArchivedItems") {
            return Some((
                200,
                json!({ "data": { "repositoryOwner": { "projectV2": { "items": {
                    "totalCount": 1,
                    "pageInfo": { "hasNextPage": false, "endCursor": null },
                    "nodes": [{ "id": "PVTI_A", "type": "ISSUE", "isArchived": true, "updatedAt": "", "content": null }]
                }}}}}),
            ));
        }
        if query.contains("unarchiveProjectV2Item") {
            until("a look at the page", || looked.load(Ordering::SeqCst));
            return Some((200, json!({ "errors": [{ "type": "FORBIDDEN", "message": "cannot restore" }] })));
        }
        None
    });
    custom.fetch(projects::archived_items("acme", 1, "", None));
    custom.act(ProjectChange::Unarchive { item: "PVTI_A".into() });
    assert_eq!(custom.archived("", None).items().unwrap().total_count, 0);
    seen.store(true, Ordering::SeqCst);
    custom.wait_failed();
    // The worker records the refusal before refetching the archived page.
    until("unarchive taken back", || custom.archived("", None).items().unwrap().total_count == 1);
    assert_eq!(custom.archived("", None).items().unwrap().total_count, 1);
}

#[test]
fn convert_draft_to_issue_succeeds_and_refusal_takes_it_back() {
    let world = World::demo();
    world.fetch(projects::items("acme", 1, "", None));
    let draft_id = world
        .store
        .page_as::<ItemsAnswer>(1, &projects::items("acme", 1, "", None).key())
        .unwrap()
        .unwrap()
        .items()
        .unwrap()
        .nodes
        .iter()
        .flatten()
        .find(|i| i.kind == "DRAFT_ISSUE")
        .unwrap()
        .id
        .clone();

    world.act(ProjectChange::Convert { item: draft_id.clone(), repo: "acme/rocket".into() });
    world.wait_outbox_empty();
    let after: ItemsAnswer = world.store.page_as(1, &projects::items("acme", 1, "", None).key()).unwrap().unwrap();
    let converted = after.items().unwrap().nodes.iter().flatten().find(|i| i.id == draft_id).unwrap();
    assert_eq!(converted.kind, "ISSUE");

    // Refused conversion is taken back.
    let custom = World::custom();
    custom.github.set("/repos/acme/rocket", json!({ "node_id": "R_1" }));
    custom.github.on_any(|rec| {
        if rec.path != "/graphql" {
            return None;
        }
        let body: Value = serde_json::from_str(&rec.body).ok()?;
        let query = body["query"].as_str()?;
        if query.contains("ProjectItems") {
            return Some((
                200,
                json!({ "data": { "repositoryOwner": { "projectV2": { "items": {
                    "totalCount": 1,
                    "pageInfo": { "hasNextPage": false, "endCursor": null },
                    "nodes": [{
                        "id": "PVTI_D", "type": "DRAFT_ISSUE", "isArchived": false, "updatedAt": "",
                        "content": { "__typename": "DraftIssue", "id": "DI_1", "title": "Draft" },
                        "fieldValues": { "nodes": [] }
                    }]
                }}}}}),
            ));
        }
        if query.contains("convertProjectV2DraftIssueItemToIssue") {
            return Some((200, json!({ "errors": [{ "type": "FORBIDDEN", "message": "issues disabled" }] })));
        }
        None
    });
    custom.fetch(projects::items("acme", 1, "", None));
    custom.act(ProjectChange::Convert { item: "PVTI_D".into(), repo: "acme/rocket".into() });
    custom.wait_failed();
    until("conversion taken back", || {
        let page: ItemsAnswer = custom.store.page_as(1, &projects::items("acme", 1, "", None).key()).unwrap().unwrap();
        page.items().unwrap().nodes[0].as_ref().unwrap().kind == "DRAFT_ISSUE"
    });
}

#[test]
fn project_lists_paginate_past_thirty_items() {
    let world = World::custom();
    world.github.on_any(|rec| {
        if rec.path != "/graphql" {
            return None;
        }
        let body: Value = serde_json::from_str(&rec.body).ok()?;
        let query = body["query"].as_str()?;
        let after = body["variables"]["after"].as_str();
        let make_nodes = |start: u64, count: u64| -> Vec<Value> {
            (start..start + count)
                .map(|n| {
                    json!({
                        "id": format!("PVT_{n}"), "number": n, "title": format!("Project {n}"),
                        "shortDescription": null, "closed": false, "public": true,
                        "updatedAt": "2026-12-20T00:00:00Z",
                        "owner": { "__typename": "Organization", "login": "acme" },
                        "statusUpdates": { "nodes": [] }
                    })
                })
                .collect()
        };
        let list_reply = if after.is_none() {
            json!({
                "openProjects": { "totalCount": 35 },
                "closedProjects": { "totalCount": 0 },
                "projectsV2": {
                    "totalCount": 35,
                    "pageInfo": { "hasNextPage": true, "endCursor": "c:30" },
                    "nodes": make_nodes(1, 30)
                }
            })
        } else {
            json!({
                "openProjects": { "totalCount": 35 },
                "closedProjects": { "totalCount": 0 },
                "projectsV2": {
                    "totalCount": 35,
                    "pageInfo": { "hasNextPage": false, "endCursor": "c:35" },
                    "nodes": make_nodes(31, 5)
                }
            })
        };
        if query.contains("OwnerProjects") {
            return Some((200, json!({ "data": { "repositoryOwner": list_reply } })));
        }
        if query.contains("RepoProjects") {
            return Some((200, json!({ "data": { "repository": list_reply } })));
        }
        None
    });

    for (p1, p2) in [
        (projects::of_owner("acme", false, "", None), projects::of_owner("acme", false, "", Some("c:30"))),
        (projects::of_repo("acme/rocket", false, "", None), projects::of_repo("acme/rocket", false, "", Some("c:30"))),
    ] {
        world.fetch(p1.clone());
        let first: ProjectsAnswer = world.store.page_as(1, &p1.key()).unwrap().unwrap();
        assert_eq!(first.owner.as_ref().unwrap().projects.nodes.len(), 30);
        assert!(first.owner.as_ref().unwrap().projects.page_info.has_next_page);
        world.fetch(p2.clone());
        let second: ProjectsAnswer = world.store.page_as(1, &p2.key()).unwrap().unwrap();
        assert_eq!(second.owner.as_ref().unwrap().projects.nodes.len(), 5);
        assert!(!second.owner.as_ref().unwrap().projects.page_info.has_next_page);
    }
}
