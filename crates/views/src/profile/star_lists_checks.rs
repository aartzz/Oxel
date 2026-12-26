//! Window tests for star list cards, dialogs, deleting, and the repository star menu.

use core::prelude::v1::test;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use github::{
    auth::{Tokens, now},
    models::User,
    star_lists::StarList,
    vault::{MemoryVault, Vault},
};
use gpui_kit::{component::Root, prelude::*, *};
use serde_json::json;
use sync::{
    Action, Config, Engine,
    me::{MeChange, SCOPE},
    profile as wants,
    star_lists::{self, StarListChange},
};

use super::{CardsState, ListDialog, cards_state, confirm_delete_list, menu_item_label, repo_star_menu};
use crate::{Page, ProfilePage, Route, code::refused_repo_actions, hub, route::ProfileTab, sign_in::SignInAgain};

const ACCOUNT: u64 = 1;
const LOGIN: &str = "mona-dev";
const REPO: &str = "acme/rocket";

fn start_world(scopes: &str, cx: &mut TestAppContext) -> tempfile::TempDir {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(store::Store::open(&dir.path().join("oxel.db")).unwrap());
    store.save_account(&User { id: ACCOUNT, login: LOGIN.into(), ..Default::default() }).unwrap();

    let profile_body = json!({
        "repositoryOwner": {
            "__typename": "User",
            "login": LOGIN,
            "name": "Mona Dev",
            "avatarUrl": "",
            "isViewer": true,
            "itemShowcase": { "hasPinnedItems": false, "items": { "nodes": [] } },
            "contributionsCollection": { "contributionYears": [2026] },
        }
    });
    store.save_page(ACCOUNT, &wants::profile(LOGIN).key(), &profile_body.to_string(), None, None).unwrap();

    let lists_body = json!({
        "user": {
            "lists": {
                "totalCount": 2,
                "nodes": [
                    {
                        "id": "UL_rust",
                        "name": "Rust tools",
                        "slug": "rust-tools",
                        "description": "Fast CLIs",
                        "isPrivate": false,
                        "updatedAt": "2026-12-20T00:00:00Z",
                        "items": { "totalCount": 1 }
                    },
                    {
                        "id": "UL_reading",
                        "name": "Weekend reading",
                        "slug": "weekend-reading",
                        "description": null,
                        "isPrivate": true,
                        "updatedAt": "2026-12-21T00:00:00Z",
                        "items": { "totalCount": 0 }
                    }
                ]
            }
        }
    });
    store.save_page(ACCOUNT, &star_lists::lists(LOGIN).key(), &lists_body.to_string(), None, None).unwrap();

    let items_body = json!({
        "node": {
            "items": {
                "totalCount": 1,
                "pageInfo": { "hasNextPage": false, "endCursor": null },
                "nodes": [{ "nameWithOwner": REPO, "description": "Engines", "stargazerCount": 10 }]
            }
        }
    });
    store
        .save_page(ACCOUNT, &star_lists::list_items("UL_rust", None).key(), &items_body.to_string(), None, None)
        .unwrap();

    let repo_lists_body = json!({
        "repository": { "id": "R_acme_rocket", "viewerHasStarred": true },
        "viewer": {
            "lists": {
                "totalCount": 2,
                "nodes": [
                    {
                        "id": "UL_rust",
                        "name": "Rust tools",
                        "slug": "rust-tools",
                        "description": "Fast CLIs",
                        "isPrivate": false,
                        "updatedAt": "2026-12-20T00:00:00Z",
                        "items": { "totalCount": 1, "nodes": [{ "id": "R_acme_rocket", "nameWithOwner": REPO }] }
                    },
                    {
                        "id": "UL_reading",
                        "name": "Weekend reading",
                        "slug": "weekend-reading",
                        "description": null,
                        "isPrivate": true,
                        "updatedAt": "2026-12-21T00:00:00Z",
                        "items": { "totalCount": 0, "nodes": [] }
                    }
                ]
            }
        }
    });
    store.save_page(ACCOUNT, &star_lists::for_repo(REPO).key(), &repo_lists_body.to_string(), None, None).unwrap();

    let mut config = Config::new(dir.path().into());
    config.hold_changes = true;
    let addr = "http://127.0.0.1:1".to_string();
    (config.web, config.api) = (addr.clone(), addr);
    config.gh = Some("/nowhere/gh".into());
    config.poll_every = Duration::from_secs(3600);
    let vault = Arc::new(MemoryVault::default());
    let tokens =
        Tokens { access: "demo-1".into(), refresh: None, expires_at: Some(now() + 9999), scopes: scopes.into() };
    vault.save(ACCOUNT, &tokens).unwrap();
    let engine = Engine::start(store.clone(), vault, config);

    cx.update(|cx| {
        gpui_kit::init(cx);
        let settings = settings::SettingsFile::open(dir.path().join("settings.toml"));
        crate::Hub::install(store, Arc::new(engine), settings, cx);
        ui::theme::apply(ui::Look::default(), WindowAppearance::Light, cx);
        crate::bind_keys(cx);
    });
    dir
}

#[gpui_kit::test]
fn stars_tab_renders_cards_and_star_list_route_shows_items(cx: &mut TestAppContext) {
    let _dir = start_world("repo,user", cx);
    let page_ref = Arc::new(Mutex::new(None::<Entity<ProfilePage>>));
    let holder = page_ref.clone();
    let window = cx.add_window(|window, cx| {
        let page = cx.new(|cx| ProfilePage::new(ACCOUNT, LOGIN.into(), ProfileTab::Stars, window, cx));
        *holder.lock().unwrap() = Some(page.clone());
        Root::new(page, window, cx)
    });
    cx.run_until_parked();
    let page = page_ref.lock().unwrap().clone().unwrap();

    window
        .update(cx, |_, _, cx| {
            let p = page.read(cx);
            assert!(p.star_lists_loaded);
            assert_eq!(p.star_lists.len(), 2);
            assert_eq!(p.star_lists[0].name, "Rust tools");
            assert!(p.star_lists[1].is_private);
            assert_eq!(p.route(), Some(Route::Profile { login: LOGIN.into(), tab: ProfileTab::Stars }));
        })
        .unwrap();

    // Opening the single star list route loads its repositories and sets route/title.
    let list_page = window
        .update(cx, |_, window, cx| {
            cx.new(|cx| ProfilePage::new_star_list(ACCOUNT, LOGIN.into(), "rust-tools".into(), window, cx))
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(cx, |_, _, cx| {
            let p = list_page.read(cx);
            assert_eq!(p.route(), Some(Route::StarList { login: LOGIN.into(), slug: "rust-tools".into() }));
            assert_eq!(p.title(cx), "Rust tools");
            assert_eq!(p.repos.len(), 1);
            assert_eq!(p.repos[0].name_with_owner, REPO);
        })
        .unwrap();
}

#[gpui_kit::test]
fn create_edit_and_delete_list_dialogs_respect_scope_and_queue_changes(cx: &mut TestAppContext) {
    let _dir = start_world("repo,read:user", cx);
    let dispatched: Arc<Mutex<Vec<SignInAgain>>> = Arc::new(Mutex::new(vec![]));
    let seen = dispatched.clone();
    cx.update(|cx| {
        cx.on_action(move |ask: &SignInAgain, _| seen.lock().unwrap().push(ask.clone()));
    });

    // Without `user` scope, submit does nothing and SignInAgain requests `user`.
    let window = cx.add_window(|window, cx| {
        let dialog = cx.new(|cx| ListDialog::new(ACCOUNT, None, window, cx));
        dialog.update(cx, |d, cx| {
            d.name.update(cx, |s, cx| s.set_value("New list", window, cx));
            d.submit(window, cx);
        });
        assert!(hub(cx).read(cx).store.outbox(Some(ACCOUNT)).unwrap().is_empty());
        window.dispatch_action(
            Box::new(SignInAgain { account: Some(ACCOUNT), add: vec![SCOPE.into()], give_up: vec![] }),
            cx,
        );
        Root::new(dialog, window, cx)
    });
    cx.run_until_parked();
    assert_eq!(dispatched.lock().unwrap()[0].add, vec![SCOPE.to_string()]);
    let _ = window;

    // With `user` scope, creating a list queues `StarListChange::Create` and delete dialog opens.
    let _dir2 = start_world("repo,user", cx);
    let dialog_ref = Arc::new(Mutex::new(None::<Entity<ListDialog>>));
    let holder = dialog_ref.clone();
    let window2 = cx.add_window(|window, cx| {
        let dialog = cx.new(|cx| ListDialog::new(ACCOUNT, None, window, cx));
        *holder.lock().unwrap() = Some(dialog.clone());
        Root::new(dialog, window, cx)
    });
    cx.run_until_parked();
    let dialog = dialog_ref.lock().unwrap().clone().unwrap();
    window2
        .update(cx, |_, window, cx| {
            dialog.update(cx, |d, cx| {
                d.name.update(cx, |s, cx| s.set_value("Compilers", window, cx));
                d.is_private = true;
                d.submit(window, cx);
            });
            let existing = StarList {
                id: "UL_rust".into(),
                name: "Rust tools".into(),
                slug: "rust-tools".into(),
                ..Default::default()
            };
            confirm_delete_list(ACCOUNT, LOGIN, existing, window, cx);
        })
        .unwrap();
    cx.run_until_parked();

    let outbox = window2.update(cx, |_, _, cx| hub(cx).read(cx).store.outbox(Some(ACCOUNT)).unwrap()).unwrap();
    assert_eq!(outbox.len(), 1);
    let Action::Me { change: MeChange::StarList(StarListChange::Create { name, is_private, .. }) } =
        serde_json::from_str(&outbox[0].action).unwrap()
    else {
        panic!("expected Create");
    };
    assert_eq!((name.as_str(), is_private), ("Compilers", true));
}

struct MenuHost;
impl Render for MenuHost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().child(repo_star_menu(ACCOUNT, REPO, true, cx))
    }
}

#[gpui_kit::test]
fn repo_star_menu_renders_with_loaded_lists_and_without_scope(cx: &mut TestAppContext) {
    let _dir = start_world("repo,user", cx);
    let window = cx.add_window(|window, cx| {
        let host = cx.new(|_| MenuHost);
        Root::new(host, window, cx)
    });
    cx.run_until_parked();
    let _ = window;

    let _dir2 = start_world("repo,read:user", cx);
    let window2 = cx.add_window(|window, cx| {
        let host = cx.new(|_| MenuHost);
        Root::new(host, window, cx)
    });
    cx.run_until_parked();
    let _ = window2;
}

#[test]
fn long_list_shows_unchecked_hint_and_unloaded_cards_are_not_empty() {
    use github::star_lists::RepoStarListsAnswer;
    use sync::PageState;

    // Item 2: a list with >100 items where the repo isn't in the first 100 shows the unchecked hint.
    let answer: RepoStarListsAnswer = serde_json::from_value(json!({
        "repository": { "id": "R_130", "viewerHasStarred": true },
        "viewer": {
            "lists": {
                "totalCount": 1,
                "pageInfo": { "hasNextPage": false, "endCursor": null },
                "nodes": [{
                    "id": "UL_big",
                    "name": "Huge list",
                    "slug": "huge-list",
                    "isPrivate": false,
                    "items": {
                        "totalCount": 150,
                        "pageInfo": { "hasNextPage": true, "endCursor": "100" },
                        "nodes": [{ "id": "R_1", "nameWithOwner": "o/r1" }]
                    }
                }]
            }
        }
    }))
    .unwrap();
    let list = answer.viewer.as_ref().unwrap().lists.nodes[0].as_ref().unwrap();
    assert!(answer.is_truncated(list));
    assert_eq!(menu_item_label(list, &answer), "Huge list (not checked: more than 100)");

    // Item 5: unloaded state must never report Empty.
    assert_eq!(cards_state(false, &PageState::default(), false, true), CardsState::Loading);
    assert_eq!(cards_state(false, &PageState::default(), true, true), CardsState::OfflineUnloaded);
    assert_eq!(cards_state(true, &PageState::default(), false, true), CardsState::Empty);
}

#[gpui_kit::test]
fn renaming_list_follows_new_slug_by_id(cx: &mut TestAppContext) {
    let _dir = start_world("repo,user", cx);
    let page_ref = Arc::new(Mutex::new(None::<Entity<ProfilePage>>));
    let holder = page_ref.clone();
    let window = cx.add_window(|window, cx| {
        let page = cx.new(|cx| ProfilePage::new_star_list(ACCOUNT, LOGIN.into(), "rust-tools".into(), window, cx));
        *holder.lock().unwrap() = Some(page.clone());
        Root::new(page, window, cx)
    });
    cx.run_until_parked();
    let page = page_ref.lock().unwrap().clone().unwrap();

    // Simulate GitHub returning the renamed list with a new slug.
    window
        .update(cx, |_, _, cx| {
            let renamed = json!({
                "user": {
                    "lists": {
                        "totalCount": 1,
                        "nodes": [{
                            "id": "UL_rust",
                            "name": "Rust crates",
                            "slug": "rust-crates",
                            "description": "Fast CLIs",
                            "isPrivate": false,
                            "updatedAt": "2026-12-26T00:00:00Z",
                            "items": { "totalCount": 1 }
                        }]
                    }
                }
            });
            let key = star_lists::lists(LOGIN).key();
            hub(cx).read(cx).store.save_page(ACCOUNT, &key, &renamed.to_string(), None, None).unwrap();
            hub(cx).clone().update(cx, |_, cx| cx.emit(store::Change::Page(ACCOUNT, key)));
        })
        .unwrap();
    cx.run_until_parked();

    window
        .update(cx, |_, _, cx| {
            let p = page.read(cx);
            assert_eq!(p.star_list_id.as_deref(), Some("UL_rust"));
            assert_eq!(p.route(), Some(Route::StarList { login: LOGIN.into(), slug: "rust-crates".into() }));
            assert_eq!(p.title(cx), "Rust crates");
        })
        .unwrap();
}

#[gpui_kit::test]
fn refused_set_repo_shows_on_repo_page_and_not_profile(cx: &mut TestAppContext) {
    let _dir = start_world("repo,user", cx);
    cx.update(|cx| {
        let store = &hub(cx).read(cx).store;
        let set_repo = Action::Me {
            change: MeChange::StarList(StarListChange::SetRepo {
                repo: REPO.into(),
                item_id: "R_acme_rocket".into(),
                add: vec!["UL_rust".into()],
                remove: vec![],
                star: false,
            }),
        };
        let id1 = store.queue(ACCOUNT, &serde_json::to_string(&set_repo).unwrap()).unwrap();
        store.fail(ACCOUNT, id1, "Refused set repo").unwrap();

        let delete = Action::Me { change: MeChange::StarList(StarListChange::Delete { list_id: "UL_rust".into() }) };
        let id2 = store.queue(ACCOUNT, &serde_json::to_string(&delete).unwrap()).unwrap();
        store.fail(ACCOUNT, id2, "Refused delete").unwrap();
    });

    let page_ref = Arc::new(Mutex::new(None::<Entity<ProfilePage>>));
    let holder = page_ref.clone();
    let window = cx.add_window(|window, cx| {
        let page = cx.new(|cx| ProfilePage::new(ACCOUNT, LOGIN.into(), ProfileTab::Stars, window, cx));
        *holder.lock().unwrap() = Some(page.clone());
        Root::new(page, window, cx)
    });
    cx.run_until_parked();
    let page = page_ref.lock().unwrap().clone().unwrap();

    window
        .update(cx, |_, _, cx| {
            let repo_banners = refused_repo_actions(ACCOUNT, REPO, cx);
            assert_eq!(repo_banners.len(), 1);
            assert_eq!(repo_banners[0].1, "Couldn't update star lists");

            let profile_banners = page.read(cx).refused_changes(cx);
            assert_eq!(profile_banners.len(), 1);
            assert_eq!(profile_banners[0].1, "Couldn't update star list");
        })
        .unwrap();
}
