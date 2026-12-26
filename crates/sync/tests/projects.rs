//! Tests for GitHub Projects: reading, filtering, pagination, optimistic changes, moves and scopes.

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    models::User,
    projects::{DraftAnswer, ItemsAnswer, ProjectAnswer, ProjectsAnswer, Value as FieldVal},
    vault::{MemoryVault, Vault},
};
use serde_json::{Value, json};
use store::{OutboxState, Store};
use sync::{
    Action, Config, Edit, Engine, Priority, Want,
    issue_links::LinkChange,
    projects::{self, NewValue, ProjectChange},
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

    fn items(&self, filter: &str, after: Option<&str>) -> ItemsAnswer {
        self.store.page_as(1, &projects::items("acme", 1, filter, after).key()).unwrap().unwrap()
    }

    fn project(&self) -> ProjectAnswer {
        self.store.page_as(1, &projects::project("acme", 1).key()).unwrap().unwrap()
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
fn reads_demo_projects_fields_views_and_filters() {
    let world = World::demo();

    let repo_open = projects::of_repo("acme/rocket", false, "", None);
    world.fetch(repo_open.clone());
    let ans: ProjectsAnswer = world.store.page_as(1, &repo_open.key()).unwrap().unwrap();
    let list = ans.owner.unwrap();
    assert_eq!((list.open_projects.total_count, list.closed_projects.total_count), (1, 1));
    assert_eq!(list.projects.nodes[0].as_ref().unwrap().title, "Rocket launch plan");

    let owner_open = projects::of_owner("mona-dev", false, "", None);
    world.fetch(owner_open.clone());
    let ans: ProjectsAnswer = world.store.page_as(1, &owner_open.key()).unwrap().unwrap();
    let card = ans.owner.unwrap().projects.nodes[0].as_ref().unwrap().clone();
    assert_eq!(card.title, "Personal backlog");
    assert_eq!(card.short_description, None);

    world.fetch(projects::project("acme", 1));
    let proj = world.project();
    let proj = proj.project().unwrap();
    assert_eq!(proj.fields.len(), 17);
    let editable = |id: &str| proj.fields.iter().find(|f| f.id == id).unwrap().editable();
    assert!(editable("F_STATUS") && editable("F_NOTES"));
    assert!(editable("F_SEVERITY") && !editable("F_TITLE"));
    let Want::Graph { query, .. } = projects::project("acme", 1) else { panic!() };
    assert!(query.contains("isIssueField"), "without it GitHub never says which fields those are");
    assert_eq!(proj.views.len(), 5);
    assert_eq!(proj.views[4].name, "By priority");
    assert_eq!(proj.views[4].group_by, vec!["F_PRIORITY"]);
    assert_eq!(proj.views[0].columns_by, vec!["F_STATUS"]);
    assert_eq!(proj.views[1].sort_by, vec![("F_ESTIMATE".into(), true)]);
    let iter_field = proj.fields.iter().find(|f| f.id == "F_ITERATION").unwrap();
    assert_eq!((iter_field.completed.len(), iter_field.iterations.len()), (2, 4));

    world.fetch(projects::items("acme", 1, "", None));
    let all = world.items("", None);
    let page = all.items().unwrap();
    assert_eq!(page.total_count, 45);
    assert!(page.nodes.iter().flatten().any(|i| i.kind == "REDACTED" && i.content.is_none()));

    let mine = projects::items("acme", 1, "assignee:@me", None);
    world.fetch(mine);
    let mine_items = world.items("assignee:@me", None);
    assert!(mine_items.items().unwrap().total_count > 0);
    assert!(mine_items.items().unwrap().total_count < 45);

    let in_prog = projects::items("acme", 1, r#"status:"In progress" -is:closed"#, None);
    world.fetch(in_prog);
    let prog_items = world.items(r#"status:"In progress" -is:closed"#, None);
    assert!(prog_items.items().unwrap().total_count > 0);
    for item in prog_items.items().unwrap().nodes.iter().flatten() {
        assert_eq!(
            item.value("F_STATUS"),
            Some(FieldVal::Choice { id: "OPT_IN_PROGRESS".into(), name: "In progress".into(), color: "YELLOW".into() })
        );
    }

    let no_status = projects::items("acme", 1, "no:status", None);
    world.fetch(no_status);
    let no_st = world.items("no:status", None);
    assert!(no_st.items().unwrap().total_count > 0);
    for item in no_st.items().unwrap().nodes.iter().flatten() {
        assert_eq!(item.value("F_STATUS"), None);
    }
}

#[test]
fn reads_items_over_two_pages() {
    let world = World::custom();
    world.github.on_any(|rec| {
        if rec.path != "/graphql" {
            return None;
        }
        let body: Value = serde_json::from_str(&rec.body).ok()?;
        let query = body["query"].as_str()?;
        if !query.contains("ProjectItems") {
            return None;
        }
        let after = body["variables"]["after"].as_str();
        let reply = match after {
            None => json!({
                "data": { "repositoryOwner": { "projectV2": { "items": {
                    "totalCount": 3,
                    "pageInfo": { "hasNextPage": true, "endCursor": "c:2" },
                    "nodes": [
                        { "id": "I1", "type": "ISSUE", "isArchived": false, "updatedAt": "", "content": { "__typename": "Issue", "id": "N1", "number": 1, "title": "First" }, "fieldValues": { "nodes": [] } },
                        { "id": "I2", "type": "ISSUE", "isArchived": false, "updatedAt": "", "content": { "__typename": "Issue", "id": "N2", "number": 2, "title": "Second" }, "fieldValues": { "nodes": [] } }
                    ]
                }}}}
            }),
            Some("c:2") => json!({
                "data": { "repositoryOwner": { "projectV2": { "items": {
                    "totalCount": 3,
                    "pageInfo": { "hasNextPage": false, "endCursor": "c:3" },
                    "nodes": [
                        { "id": "I3", "type": "ISSUE", "isArchived": false, "updatedAt": "", "content": { "__typename": "Issue", "id": "N3", "number": 3, "title": "Third" }, "fieldValues": { "nodes": [] } }
                    ]
                }}}}
            }),
            _ => return None,
        };
        Some((200, reply))
    });

    world.fetch(projects::items("acme", 1, "", None));
    let p1 = world.items("", None);
    assert!(p1.items().unwrap().page_info.has_next_page);
    let cursor = p1.items().unwrap().page_info.end_cursor.clone().unwrap();
    world.fetch(projects::items("acme", 1, "", Some(&cursor)));
    let p2 = world.items("", Some(&cursor));
    assert!(!p2.items().unwrap().page_info.has_next_page);
    let ids: Vec<String> =
        p1.items().unwrap().nodes.iter().chain(&p2.items().unwrap().nodes).flatten().map(|i| i.id.clone()).collect();
    assert_eq!(ids, vec!["I1", "I2", "I3"]);
}

#[test]
fn every_change_shows_at_once_and_reaches_demo_server() {
    let world = World::demo();
    world.fetch(projects::project("acme", 1));
    world.fetch(projects::items("acme", 1, "", None));
    world.fetch(projects::draft("DI_1"));
    world.fetch(wants::issue("acme/rocket", 38));

    // Set (choice, number, text, date, iteration)
    world.act(ProjectChange::Set {
        item: "PVTI_1".into(),
        field: "F_STATUS".into(),
        value: NewValue::Choice("OPT_DONE".into()),
    });
    let item1 =
        || world.items("", None).items().unwrap().nodes.iter().flatten().find(|i| i.id == "PVTI_1").unwrap().clone();
    assert_eq!(
        item1().value("F_STATUS"),
        Some(FieldVal::Choice { id: "OPT_DONE".into(), name: "Done".into(), color: "GREEN".into() })
    );
    world.wait_outbox_empty();
    assert_eq!(
        item1().value("F_STATUS"),
        Some(FieldVal::Choice { id: "OPT_DONE".into(), name: "Done".into(), color: "GREEN".into() })
    );

    world.act(ProjectChange::Set {
        item: "PVTI_1".into(),
        field: "F_ESTIMATE".into(),
        value: NewValue::Number("13".into()),
    });
    assert_eq!(item1().value("F_ESTIMATE"), Some(FieldVal::Number(13.0)));
    world.wait_outbox_empty();
    assert_eq!(item1().value("F_ESTIMATE"), Some(FieldVal::Number(13.0)));

    // Clear
    world.act(ProjectChange::Clear { item: "PVTI_1".into(), field: "F_NOTES".into() });
    assert_eq!(item1().value("F_NOTES"), None);
    world.wait_outbox_empty();
    assert_eq!(item1().value("F_NOTES"), None);

    // Move within a page
    world.act(ProjectChange::Move { item: "PVTI_3".into(), after: None });
    assert_eq!(world.items("", None).items().unwrap().nodes[0].as_ref().unwrap().id, "PVTI_3");
    world.wait_outbox_empty();
    assert_eq!(world.items("", None).items().unwrap().nodes[0].as_ref().unwrap().id, "PVTI_3");

    // AddDraft with multiple field values set (e.g. swimlane column + lane)
    world.act(ProjectChange::AddDraft {
        title: "New launch check".into(),
        set: vec![
            ("F_STATUS".into(), NewValue::Choice("OPT_READY".into())),
            ("F_PRIORITY".into(), NewValue::Choice("OPT_P1".into())),
        ],
    });
    let pending_draft = world
        .items("", None)
        .items()
        .unwrap()
        .nodes
        .iter()
        .flatten()
        .find(|i| i.id == "pending:New launch check")
        .unwrap()
        .clone();
    assert_eq!(
        pending_draft.value("F_STATUS"),
        Some(FieldVal::Choice { id: "OPT_READY".into(), name: "Ready".into(), color: "BLUE".into() })
    );
    assert_eq!(
        pending_draft.value("F_PRIORITY"),
        Some(FieldVal::Choice { id: "OPT_P1".into(), name: "P1".into(), color: "ORANGE".into() })
    );
    world.wait_outbox_empty();
    let created = world
        .items("", None)
        .items()
        .unwrap()
        .nodes
        .iter()
        .flatten()
        .find(|i| i.content.as_ref().is_some_and(|c| c.title == "New launch check"))
        .unwrap()
        .clone();
    assert_eq!(
        created.value("F_STATUS"),
        Some(FieldVal::Choice { id: "OPT_READY".into(), name: "Ready".into(), color: "BLUE".into() })
    );
    assert_eq!(
        created.value("F_PRIORITY"),
        Some(FieldVal::Choice { id: "OPT_P1".into(), name: "P1".into(), color: "ORANGE".into() })
    );

    // Add existing issue
    world.act(ProjectChange::Add { repo: "acme/rocket".into(), item_number: 38, set: vec![] });
    let pending_add = world
        .items("", None)
        .items()
        .unwrap()
        .nodes
        .iter()
        .flatten()
        .find(|i| i.id == "pending:acme/rocket#38")
        .unwrap()
        .clone();
    assert!(!pending_add.content.unwrap().title.is_empty());
    world.wait_outbox_empty();

    // EditDraft
    world.act(ProjectChange::EditDraft {
        draft: "DI_1".into(),
        item: "PVTI_DRAFT_1".into(),
        title: "Updated agenda".into(),
        body: "Updated body text".into(),
    });
    let draft: DraftAnswer = world.store.page_as(1, &projects::draft("DI_1").key()).unwrap().unwrap();
    assert_eq!(draft.node.unwrap().title, "Updated agenda");
    world.wait_outbox_empty();
    let draft: DraftAnswer = world.store.page_as(1, &projects::draft("DI_1").key()).unwrap().unwrap();
    assert_eq!(draft.node.unwrap().body, "Updated body text");

    // Convert draft to issue
    world.act(ProjectChange::Convert { item: "PVTI_DRAFT_2".into(), repo: "acme/rocket".into() });
    let conv_now =
        world.items("", None).items().unwrap().nodes.iter().flatten().find(|i| i.id == "PVTI_DRAFT_2").unwrap().clone();
    assert_eq!(conv_now.kind, "ISSUE");
    world.wait_outbox_empty();
    let conv_after =
        world.items("", None).items().unwrap().nodes.iter().flatten().find(|i| i.id == "PVTI_DRAFT_2").unwrap().clone();
    assert_eq!(conv_after.kind, "ISSUE");
    assert!(conv_after.content.unwrap().number.is_some());

    // Archive and Delete
    let before_total = world.items("", None).items().unwrap().total_count;
    world.act(ProjectChange::Archive { item: "PVTI_DRAFT_3".into() });
    assert_eq!(world.items("", None).items().unwrap().total_count, before_total - 1);
    world.wait_outbox_empty();
    assert_eq!(world.items("", None).items().unwrap().total_count, before_total - 1);

    world.act(ProjectChange::Delete { item: "PVTI_DRAFT_4".into() });
    assert_eq!(world.items("", None).items().unwrap().total_count, before_total - 2);
    world.wait_outbox_empty();
    assert_eq!(world.items("", None).items().unwrap().total_count, before_total - 2);

    // Close project
    world.act(ProjectChange::Close { closed: true });
    assert!(world.project().project().unwrap().closed);
    world.wait_outbox_empty();
    assert!(world.project().project().unwrap().closed);
}

#[test]
fn waiting_change_survives_arriving_page_and_refused_change_disappears() {
    let world = World::custom();
    let page_reply = json!({
        "data": { "repositoryOwner": { "projectV2": { "items": {
            "totalCount": 1,
            "pageInfo": { "hasNextPage": false, "endCursor": null },
            "nodes": [{
                "id": "PVTI_1", "type": "ISSUE", "isArchived": false, "updatedAt": "",
                "content": { "__typename": "Issue", "id": "I_1", "number": 1, "title": "Alpha" },
                "fieldValues": { "nodes": [
                    { "__typename": "ProjectV2ItemFieldTextValue", "field": { "id": "F_NOTES" }, "text": "original" }
                ]}
            }]
        }}}}
    });
    let refuse = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let refuse_flag = refuse.clone();
    world.github.on_any(move |rec| {
        if rec.path != "/graphql" {
            return None;
        }
        let body: Value = serde_json::from_str(&rec.body).ok()?;
        let query = body["query"].as_str()?;
        if query.contains("ProjectItems") {
            return Some((200, page_reply.clone()));
        }
        if query.contains("updateProjectV2ItemFieldValue") {
            if refuse_flag.load(std::sync::atomic::Ordering::SeqCst) {
                return Some((200, json!({ "errors": [{ "type": "FORBIDDEN", "message": "read only" }] })));
            }
            return Some((503, json!({ "message": "temporary error" })));
        }
        None
    });

    world.fetch(projects::items("acme", 1, "", None));
    world.act(ProjectChange::Set {
        item: "PVTI_1".into(),
        field: "F_NOTES".into(),
        value: NewValue::Text("optimistic".into()),
    });

    // Fresh page arrives from server while change is still waiting.
    world.fetch(projects::items("acme", 1, "", None));
    let val = world.items("", None).items().unwrap().nodes[0].as_ref().unwrap().value("F_NOTES");
    assert_eq!(val, Some(FieldVal::Text("optimistic".into())));

    // Now the server refuses the mutation permanently.
    refuse.store(true, std::sync::atomic::Ordering::SeqCst);
    until("outbox failure", || world.store.outbox(Some(1)).unwrap().iter().any(|e| e.state == OutboxState::Failed));
    until("refused change gone", || {
        world.items("", None).items().unwrap().nodes[0].as_ref().unwrap().value("F_NOTES")
            == Some(FieldVal::Text("original".into()))
    });
}

#[test]
fn move_across_pages_never_duplicates_or_loses_item() {
    let world = World::custom();
    let page1_body = json!({
        "data": { "repositoryOwner": { "projectV2": { "items": {
            "totalCount": 4,
            "pageInfo": { "hasNextPage": true, "endCursor": "c:2" },
            "nodes": [
                { "id": "A", "type": "ISSUE", "isArchived": false, "updatedAt": "", "content": { "__typename": "Issue", "id": "N1", "number": 1, "title": "A" }, "fieldValues": { "nodes": [] } },
                { "id": "B", "type": "ISSUE", "isArchived": false, "updatedAt": "", "content": { "__typename": "Issue", "id": "N2", "number": 2, "title": "B" }, "fieldValues": { "nodes": [] } }
            ]
        }}}}
    });
    let page2_body = json!({
        "data": { "repositoryOwner": { "projectV2": { "items": {
            "totalCount": 4,
            "pageInfo": { "hasNextPage": false, "endCursor": "c:4" },
            "nodes": [
                { "id": "C", "type": "ISSUE", "isArchived": false, "updatedAt": "", "content": { "__typename": "Issue", "id": "N3", "number": 3, "title": "C" }, "fieldValues": { "nodes": [] } },
                { "id": "D", "type": "ISSUE", "isArchived": false, "updatedAt": "", "content": { "__typename": "Issue", "id": "N4", "number": 4, "title": "D" }, "fieldValues": { "nodes": [] } }
            ]
        }}}}
    });
    let p1_clone = page1_body.clone();
    let p2_clone = page2_body.clone();
    world.github.on_any(move |rec| {
        if rec.path != "/graphql" {
            return None;
        }
        let body: Value = serde_json::from_str(&rec.body).ok()?;
        let query = body["query"].as_str()?;
        if query.contains("updateProjectV2ItemPosition") {
            return Some((503, json!({ "message": "try later" })));
        }
        if query.contains("ProjectItems") {
            return match body["variables"]["after"].as_str() {
                None => Some((200, p1_clone.clone())),
                Some("c:2") => Some((200, p2_clone.clone())),
                _ => None,
            };
        }
        None
    });

    world.fetch(projects::items("acme", 1, "", None));
    world.fetch(projects::items("acme", 1, "", Some("c:2")));

    let ids = |after: Option<&str>| -> Vec<String> {
        world.items("", after).items().unwrap().nodes.iter().flatten().map(|i| i.id.clone()).collect()
    };

    // Move C from page 2 to right after A on page 1.
    world.act(ProjectChange::Move { item: "C".into(), after: Some("A".into()) });
    assert_eq!(ids(None), vec!["A", "C", "B"]);
    assert_eq!(ids(Some("c:2")), vec!["D"]);

    // While Move is still waiting, both pages arrive fresh from GitHub.
    world.fetch(projects::items("acme", 1, "", Some("c:2")));
    assert_eq!(ids(Some("c:2")), vec!["D"]);
    world.fetch(projects::items("acme", 1, "", None));
    assert_eq!(ids(None), vec!["A", "C", "B"]);
}

#[test]
fn missing_scope_is_distinguishable_in_page_state() {
    let world = World::custom();
    world.github.on_graphql(
        "RepoProjects",
        json!({
            "errors": [{
                "type": "INSUFFICIENT_SCOPES",
                "message": "Your token has not been granted the required scopes to execute this query. The 'projectsV2' field requires one of the following scopes: ['read:project']"
            }]
        }),
    );

    let want = projects::of_repo("acme/rocket", false, "", None);
    let key = want.key();
    world.engine.want(1, want, Priority::Now, 0);
    until("scope error", || !world.engine.page_state(1, &key).loading);
    let state = world.engine.page_state(1, &key);
    assert!(state.needs_scope, "UI must be able to tell missing scope apart");
    assert!(state.error.as_deref().is_some_and(|m| m.contains("sign in again") && m.contains("read:project")));
}

#[test]
fn failed_field_set_after_add_still_shows_github_state_from_refetch() {
    let world = World::custom();
    let added = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let added_flag = added.clone();
    world.github.on_any(move |rec| {
        if rec.path != "/graphql" {
            return None;
        }
        let body: Value = serde_json::from_str(&rec.body).ok()?;
        let query = body["query"].as_str()?;
        if query.contains("ProjectItems") {
            let mut nodes = vec![];
            if added_flag.load(std::sync::atomic::Ordering::SeqCst) {
                // Server has the new item with Status set, but Priority was refused so it's absent.
                nodes.push(json!({
                    "id": "PVTI_NEW",
                    "type": "DRAFT_ISSUE",
                    "isArchived": false,
                    "updatedAt": "",
                    "content": { "__typename": "DraftIssue", "id": "DI_NEW", "title": "Half set" },
                    "fieldValues": { "nodes": [
                        {
                            "__typename": "ProjectV2ItemFieldSingleSelectValue",
                            "field": { "id": "F_STATUS" },
                            "optionId": "OPT_READY",
                            "name": "Ready",
                            "color": "BLUE"
                        }
                    ]}
                }));
            }
            return Some((
                200,
                json!({
                    "data": { "repositoryOwner": { "projectV2": { "items": {
                        "totalCount": nodes.len(),
                        "pageInfo": { "hasNextPage": false, "endCursor": null },
                        "nodes": nodes
                    }}}}
                }),
            ));
        }
        if query.contains("addProjectV2DraftIssue") {
            added_flag.store(true, std::sync::atomic::Ordering::SeqCst);
            return Some((
                200,
                json!({ "data": { "addProjectV2DraftIssue": { "projectItem": { "id": "PVTI_NEW" } } } }),
            ));
        }
        if query.contains("updateProjectV2ItemFieldValue") {
            if body["variables"]["input"]["fieldId"].as_str() == Some("F_PRIORITY") {
                return Some((200, json!({ "errors": [{ "type": "FORBIDDEN", "message": "cannot set priority" }] })));
            }
            return Some((200, json!({ "data": { "updateProjectV2ItemFieldValue": { "clientMutationId": null } } })));
        }
        None
    });

    world.fetch(projects::items("acme", 1, "", None));
    world.act(ProjectChange::AddDraft {
        title: "Half set".into(),
        set: vec![
            ("F_STATUS".into(), NewValue::Choice("OPT_READY".into())),
            ("F_PRIORITY".into(), NewValue::Choice("OPT_P1".into())),
        ],
    });
    // Optimistically both fields appear on the pending item.
    let pending = world.items("", None).items().unwrap().nodes[0].as_ref().unwrap().clone();
    assert_eq!(pending.id, "pending:Half set");
    assert!(pending.value("F_STATUS").is_some());
    assert!(pending.value("F_PRIORITY").is_some());

    // After sending, AddDraft and Status landed while Priority stayed as a failed SetAdded entry.
    until("priority failed and refetched", || {
        let out = world.store.outbox(Some(1)).unwrap();
        let failed = out.len() == 1 && out[0].state == OutboxState::Failed;
        let reverted = world
            .items("", None)
            .items()
            .and_then(|p| p.nodes.first())
            .and_then(|n| n.as_ref())
            .is_some_and(|item| item.id == "PVTI_NEW" && item.value("F_PRIORITY").is_none());
        failed && reverted
    });
    let failed = &world.store.outbox(Some(1)).unwrap()[0];
    assert!(failed.error.as_deref().is_some_and(|e| e.contains("cannot set priority")));
    assert!(matches!(
        serde_json::from_str::<Action>(&failed.action).unwrap(),
        Action::Project { change: ProjectChange::SetAdded { ref item, ref field, .. }, .. }
            if item == "PVTI_NEW" && field == "F_PRIORITY"
    ));
    let real = world.items("", None).items().unwrap().nodes[0].as_ref().unwrap().clone();
    assert_eq!(real.id, "PVTI_NEW");
    assert_eq!(
        real.value("F_STATUS"),
        Some(FieldVal::Choice { id: "OPT_READY".into(), name: "Ready".into(), color: "BLUE".into() })
    );
    assert_eq!(real.value("F_PRIORITY"), None);
    // Retrying the refused field never adds the draft a second time.
    let add_calls_before = world
        .github
        .requests()
        .iter()
        .filter(|r| r.path == "/graphql" && r.body.contains("addProjectV2DraftIssue"))
        .count();
    assert_eq!(add_calls_before, 1);
    world.engine.retry(failed).unwrap();
    until("priority failed again", || {
        let out = world.store.outbox(Some(1)).unwrap();
        out.len() == 1 && out[0].state == OutboxState::Failed
    });
    let add_calls_after = world
        .github
        .requests()
        .iter()
        .filter(|r| r.path == "/graphql" && r.body.contains("addProjectV2DraftIssue"))
        .count();
    assert_eq!(add_calls_after, 1);
}

#[path = "projects/manage.rs"]
mod manage;

/// GitHub refuses to change these through the project, so they go to the issue and still show in the project.
#[test]
fn a_field_of_the_issues_is_changed_on_the_issue_and_shows_in_the_project() {
    let world = World::demo();
    world.fetch(projects::project("acme", 1));
    world.fetch(projects::items("acme", 1, "", None));
    let page = world.items("", None);
    let has = |i: &&github::projects::Item| i.id == "PVTI_3";
    let item = page.items().unwrap().nodes.iter().flatten().find(has).unwrap().clone();
    let content = item.content.clone().unwrap();
    let (repo, number) = (content.repository.unwrap().name_with_owner, content.number.unwrap());
    let shown = || {
        let page = world.items("", None);
        page.items().unwrap().nodes.iter().flatten().find(|i| i.id == item.id).unwrap().value("F_SEVERITY")
    };
    let before = shown();
    let low = Some(FieldVal::Choice { id: "IFO_OPT_SEV_LOW".into(), name: "Low".into(), color: "GRAY".into() });
    assert_ne!(before, low);
    let act = |value: Option<NewValue>| {
        let edit = Edit::Link(LinkChange::Field { id: "IF_severity".into(), value });
        world.engine.act(1, Action::Edit { repo: repo.clone(), number, edit }).unwrap();
    };
    for (value, after) in [(Some(NewValue::Choice("IFO_OPT_SEV_LOW".into())), low), (None, None)] {
        let before = shown();
        world.github.refuse_next_change("Not allowed");
        let held = world.github.hold();
        act(value.clone());
        assert_eq!(shown(), after, "at once");
        drop(held);
        until("refused", || world.store.outbox(None).unwrap().iter().any(|e| e.state == OutboxState::Failed));
        until("taken back", || shown() == before);
        let failed = world.store.outbox(None).unwrap().remove(0);
        world.engine.discard(&failed).unwrap();

        world.github.clear_requests();
        act(value);
        until("sent", || {
            let left = world.store.outbox(Some(1)).unwrap();
            assert!(left.iter().all(|e| e.state != OutboxState::Failed), "{left:?}");
            left.is_empty()
        });
        let sent = |r: &testkit::Recorded| r.body.contains("setIssueFieldValue");
        assert_eq!(world.github.requests().iter().filter(|r| sent(r)).count(), 1);
        until("asked again", || world.github.requests().iter().any(|r| r.body.contains("query ProjectItems")));
        let want = projects::items("acme", 1, "", None);
        until("answered", || !world.engine.page_state(1, &want.key()).loading);
        assert_eq!(shown(), after, "GitHub says the same");
    }
}
