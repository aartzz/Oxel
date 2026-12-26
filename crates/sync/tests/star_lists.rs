//! Sync tests for star lists (`MeChange::StarList`).

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    models::User,
    profile::RepoHeadAnswer,
    star_lists::{RepoStarListsAnswer, StarListsAnswer},
    vault::{MemoryVault, Vault},
};
use serde_json::{Value, json};
use store::{OutboxState, Store};
use sync::{
    Action, Config, Engine, Priority, Want,
    me::MeChange,
    profile,
    star_lists::{self, StarListChange},
};
use testkit::FakeGitHub;

struct World {
    engine: Engine,
    store: Arc<Store>,
    github: FakeGitHub,
    _dir: tempfile::TempDir,
}

impl World {
    fn demo() -> Self {
        let github = testkit::demo::start_on(0);
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(MemoryVault::default());
        let tokens = Tokens {
            access: "demo-1".into(),
            refresh: None,
            expires_at: Some(now() + 9999),
            scopes: "repo,read:org,notifications,gist,user".into(),
        };
        vault.save(1, &tokens).unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "mona-dev".into(), ..Default::default() }).unwrap();
        let mut config = Config::new(dir.path().into());
        config.web = github.url();
        config.api = github.url();
        config.poll_every = Duration::from_millis(40);
        config.pause = Duration::from_millis(20);
        let engine = Engine::start(store.clone(), vault, config);
        Self { engine, store, github, _dir: dir }
    }

    fn fetch(&self, want: Want) {
        let key = want.key();
        self.engine.want(1, want, Priority::Now, 0);
        until("page", || self.store.page(1, &key).unwrap().is_some() && !self.engine.page_state(1, &key).loading);
        assert_eq!(self.engine.page_state(1, &key).error, None);
    }

    fn lists(&self) -> Vec<github::star_lists::StarList> {
        let answer: StarListsAnswer = self.store.page_as(1, &star_lists::lists("mona-dev").key()).unwrap().unwrap();
        answer.user.unwrap().lists.nodes.into_iter().flatten().collect()
    }

    fn repo_lists(&self, repo: &str) -> RepoStarListsAnswer {
        self.store.page_as(1, &star_lists::for_repo(repo).key()).unwrap().unwrap()
    }

    fn graphql_inputs(&self, needle: &str) -> Vec<Value> {
        self.github
            .requests()
            .into_iter()
            .filter(|r| r.method == "POST" && r.path == "/graphql" && r.body.contains(needle))
            .filter_map(|r| serde_json::from_str::<Value>(&r.body).ok())
            .map(|v| v["variables"]["input"].clone())
            .collect()
    }

    fn outbox_count(&self) -> usize {
        self.store.outbox(Some(1)).unwrap().len()
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10), "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn create_update_and_delete_star_list_send_expected_inputs() {
    let world = World::demo();
    world.fetch(star_lists::lists("mona-dev"));
    assert_eq!(world.lists().len(), 2);

    // Create a private list.
    world
        .engine
        .act(
            1,
            Action::Me {
                change: MeChange::StarList(StarListChange::Create {
                    name: "Telemetry".into(),
                    description: Some("Downlink decoders".into()),
                    is_private: true,
                }),
            },
        )
        .unwrap();
    until("create landed", || world.outbox_count() == 0);
    let created_input = world.graphql_inputs("createUserList").pop().unwrap();
    assert_eq!(created_input, json!({"name": "Telemetry", "description": "Downlink decoders", "isPrivate": true}));

    let created = world.lists().into_iter().find(|l| l.name == "Telemetry").expect("new list should appear");
    assert!(created.is_private);

    // Update the list.
    world
        .engine
        .act(
            1,
            Action::Me {
                change: MeChange::StarList(StarListChange::Update {
                    list_id: created.id.clone(),
                    name: "Telemetry v2".into(),
                    description: None,
                    is_private: false,
                }),
            },
        )
        .unwrap();
    // Optimistic update shows immediately.
    assert!(world.lists().iter().any(|l| l.id == created.id && l.name == "Telemetry v2" && !l.is_private));
    until("update landed", || world.outbox_count() == 0);
    let updated_input = world.graphql_inputs("updateUserList(").pop().unwrap();
    assert_eq!(
        updated_input,
        json!({"listId": created.id, "name": "Telemetry v2", "description": "", "isPrivate": false})
    );

    // Delete the list.
    world
        .engine
        .act(1, Action::Me { change: MeChange::StarList(StarListChange::Delete { list_id: created.id.clone() }) })
        .unwrap();
    assert!(!world.lists().iter().any(|l| l.id == created.id));
    until("delete landed", || world.outbox_count() == 0);
    let deleted_input = world.graphql_inputs("deleteUserList").pop().unwrap();
    assert_eq!(deleted_input, json!({"listId": created.id}));
    assert!(!world.lists().iter().any(|l| l.id == created.id));
}

#[test]
fn two_quick_ticks_end_with_both_lists_and_star_unstarred_repo() {
    let world = World::demo();
    let repo = "acme/website";
    world.fetch(profile::repo_head(repo));
    world.fetch(star_lists::for_repo(repo));
    let before = world.repo_lists(repo);
    assert!(!before.repository.as_ref().unwrap().viewer_has_starred);
    let item_id = before.repository.as_ref().unwrap().id.clone();

    // Two quick ticks on two different lists: first also stars the unstarred repo.
    world
        .engine
        .act(
            1,
            Action::Me {
                change: MeChange::StarList(StarListChange::SetRepo {
                    repo: repo.into(),
                    item_id: item_id.clone(),
                    add: vec!["UL_rust".into()],
                    remove: vec![],
                    star: true,
                }),
            },
        )
        .unwrap();
    world
        .engine
        .act(
            1,
            Action::Me {
                change: MeChange::StarList(StarListChange::SetRepo {
                    repo: repo.into(),
                    item_id: item_id.clone(),
                    add: vec!["UL_reading".into()],
                    remove: vec![],
                    star: false,
                }),
            },
        )
        .unwrap();

    // Optimistic state has both lists and starred=true.
    let mut opt_ids = world.repo_lists(repo).current_list_ids();
    opt_ids.sort();
    assert_eq!(opt_ids, vec!["UL_reading", "UL_rust"]);

    until("both ticks landed", || world.outbox_count() == 0);
    let mut final_ids = world.repo_lists(repo).current_list_ids();
    final_ids.sort();
    assert_eq!(final_ids, vec!["UL_reading", "UL_rust"]);

    let head: RepoHeadAnswer = world.store.page_as(1, &profile::repo_head(repo).key()).unwrap().unwrap();
    assert!(head.repository.unwrap().viewer_has_starred);

    let last_input = world.graphql_inputs("updateUserListsForItem").pop().unwrap();
    let mut sent_ids: Vec<String> =
        last_input["listIds"].as_array().unwrap().iter().filter_map(|v| v.as_str().map(str::to_string)).collect();
    sent_ids.sort();
    assert_eq!(sent_ids, vec!["UL_reading", "UL_rust"]);
}

#[test]
fn refused_list_add_rolls_back_star_and_reverts_cache() {
    let world = World::demo();
    let repo = "acme/website";
    world.fetch(profile::repo_head(repo));
    world.fetch(star_lists::for_repo(repo));
    let item_id = world.repo_lists(repo).repository.unwrap().id;

    world
        .engine
        .act(
            1,
            Action::Me {
                change: MeChange::StarList(StarListChange::SetRepo {
                    repo: repo.into(),
                    item_id,
                    add: vec!["UL_refuse".into()],
                    remove: vec![],
                    star: true,
                }),
            },
        )
        .unwrap();

    until("list add refused", || world.store.outbox(Some(1)).unwrap().iter().any(|e| e.state == OutboxState::Failed));
    // Because adding to the list was refused after starring, the star was rolled back.
    until("repo head reverted to unstarred", || {
        let head: RepoHeadAnswer = world.store.page_as(1, &profile::repo_head(repo).key()).unwrap().unwrap();
        !head.repository.unwrap().viewer_has_starred
    });
    let unstars = world
        .github
        .requests()
        .into_iter()
        .filter(|r| r.method == "DELETE" && r.path == "/user/starred/acme/website")
        .count();
    assert_eq!(unstars, 1);
}

fn world_with_long_list(fail_second_page: bool, initially_starred: bool) -> World {
    let github = FakeGitHub::start();
    github.add_user_with_token(1, "mona-dev", "demo-1");
    github.set("/notifications", json!([]));
    let target_repo = "acme/rocket";
    let target_id = "R_acme_rocket";

    // Build 150 repo ids for UL_long with `target_id` at index 129 (item #130).
    let long_ids: Vec<String> =
        (1..=150).map(|i| if i == 130 { target_id.to_string() } else { format!("R_filler_{i}") }).collect();
    let long_ids = Arc::new(long_ids);
    let long_ids_cb = long_ids.clone();
    let memberships = Arc::new(std::sync::Mutex::new(vec!["UL_long".to_string()]));
    let memberships_cb = memberships.clone();

    github.on_any(move |rec| {
        if rec.method == "PUT" && rec.path.starts_with("/user/starred/") {
            return Some((204, json!({})));
        }
        if rec.method != "POST" || rec.path != "/graphql" {
            return None;
        }
        let req: Value = serde_json::from_str(&rec.body).ok()?;
        let query = req["query"].as_str()?;
        let vars = &req["variables"];
        if query.contains("query RepoStarLists") {
            let current = memberships_cb.lock().unwrap().clone();
            let first_100: Vec<Value> =
                long_ids_cb[..100].iter().map(|id| json!({"id": id, "nameWithOwner": format!("o/{id}")})).collect();
            let other_items: Vec<Value> = if current.iter().any(|l| l == "UL_other") {
                vec![json!({"id": target_id, "nameWithOwner": target_repo})]
            } else {
                vec![]
            };
            return Some((
                200,
                json!({
                    "data": {
                        "repository": { "id": target_id, "viewerHasStarred": initially_starred },
                        "viewer": {
                            "lists": {
                                "totalCount": 2,
                                "pageInfo": { "hasNextPage": false, "endCursor": null },
                                "nodes": [
                                    {
                                        "id": "UL_long",
                                        "name": "Huge list",
                                        "slug": "huge-list",
                                        "description": null,
                                        "isPrivate": false,
                                        "updatedAt": "2026-12-20T00:00:00Z",
                                        "items": {
                                            "totalCount": 150,
                                            "pageInfo": { "hasNextPage": true, "endCursor": "100" },
                                            "nodes": first_100,
                                        }
                                    },
                                    {
                                        "id": "UL_other",
                                        "name": "Other",
                                        "slug": "other",
                                        "description": null,
                                        "isPrivate": false,
                                        "updatedAt": "2026-12-20T00:00:00Z",
                                        "items": {
                                            "totalCount": other_items.len(),
                                            "pageInfo": { "hasNextPage": false, "endCursor": null },
                                            "nodes": other_items,
                                        }
                                    }
                                ]
                            }
                        }
                    }
                }),
            ));
        }
        if query.contains("query StarListItemIds") {
            if fail_second_page {
                return Some((200, json!({"errors": [{"message": "Page lookup refused."}]})));
            }
            let start = vars["after"].as_str().and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
            let end = (start + 100).min(long_ids_cb.len());
            let has_next = end < long_ids_cb.len();
            let nodes: Vec<Value> = long_ids_cb[start..end].iter().map(|id| json!({"id": id})).collect();
            return Some((
                200,
                json!({
                    "data": {
                        "node": {
                            "items": {
                                "totalCount": long_ids_cb.len(),
                                "pageInfo": {
                                    "hasNextPage": has_next,
                                    "endCursor": has_next.then(|| end.to_string()),
                                },
                                "nodes": nodes,
                            }
                        }
                    }
                }),
            ));
        }
        if query.contains("updateUserListsForItem") {
            let ids: Vec<String> = vars["input"]["listIds"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect();
            *memberships_cb.lock().unwrap() = ids.clone();
            return Some((200, json!({"data": {"updateUserListsForItem": {"lists": []}}})));
        }
        None
    });

    let dir = tempfile::tempdir().unwrap();
    let vault = Arc::new(MemoryVault::default());
    let tokens = Tokens {
        access: "demo-1".into(),
        refresh: None,
        expires_at: Some(now() + 9999),
        scopes: "repo,read:org,notifications,gist,user".into(),
    };
    vault.save(1, &tokens).unwrap();
    let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
    store.save_account(&User { id: 1, login: "mona-dev".into(), ..Default::default() }).unwrap();
    let mut config = Config::new(dir.path().into());
    config.web = github.url();
    config.api = github.url();
    config.poll_every = Duration::from_millis(40);
    config.pause = Duration::from_millis(20);
    let engine = Engine::start(store.clone(), vault, config);
    World { engine, store, github, _dir: dir }
}

#[test]
fn long_list_of_150_with_repo_at_130_is_preserved_when_ticking_another_list() {
    let world = world_with_long_list(false, true);
    world.fetch(star_lists::for_repo("acme/rocket"));

    world
        .engine
        .act(
            1,
            Action::Me {
                change: MeChange::StarList(StarListChange::SetRepo {
                    repo: "acme/rocket".into(),
                    item_id: "R_acme_rocket".into(),
                    add: vec!["UL_other".into()],
                    remove: vec![],
                    star: false,
                }),
            },
        )
        .unwrap();

    until("set repo landed", || world.outbox_count() == 0);
    let sent = world.graphql_inputs("updateUserListsForItem").pop().unwrap();
    let mut ids: Vec<String> =
        sent["listIds"].as_array().unwrap().iter().filter_map(|v| v.as_str().map(str::to_string)).collect();
    ids.sort();
    assert_eq!(ids, vec!["UL_long", "UL_other"]);
}

#[test]
fn failing_second_page_for_long_list_changes_nothing_and_does_not_star() {
    let world = world_with_long_list(true, false);
    world.fetch(star_lists::for_repo("acme/rocket"));

    world
        .engine
        .act(
            1,
            Action::Me {
                change: MeChange::StarList(StarListChange::SetRepo {
                    repo: "acme/rocket".into(),
                    item_id: "R_acme_rocket".into(),
                    add: vec!["UL_other".into()],
                    remove: vec![],
                    star: true,
                }),
            },
        )
        .unwrap();

    until("set repo failed", || world.store.outbox(Some(1)).unwrap().iter().any(|e| e.state == OutboxState::Failed));
    assert!(world.graphql_inputs("updateUserListsForItem").is_empty(), "must not mutate when paging fails");
    let stars = world
        .github
        .requests()
        .into_iter()
        .filter(|r| r.method == "PUT" && r.path.starts_with("/user/starred/"))
        .count();
    assert_eq!(stars, 0, "must not star when paging fails");
}
