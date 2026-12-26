//! Window tests for the "Similar words" switch in `RepoList` and `SearchView`.

use core::prelude::v1::test;
use std::{sync::Arc, time::Duration};

use github::models::User;
use gpui_kit::*;
use serde_json::{Value, json};
use sync::{lists, wants};

use crate::{RepoList, SearchView, hub};

const ACCOUNT: u64 = 1;
const REPO: &str = "acme/rocket";
const DEMO_REPO: &str = "moonbase/api";

fn repo_search(repo: &str, query: &str, pulls: bool, similar: bool) -> lists::Search {
    let kind = if pulls { "is:pr" } else { "is:issue" };
    let about = |text: &str| format!("repo:{repo} {kind} {text}");
    let unsorted = crate::terms::guarded(&crate::terms::without_sort(query));
    let order = match crate::terms::values(query, "sort").pop() {
        _ if similar => String::new(),
        Some(best) if best.starts_with("relevance") => String::new(),
        Some(order) => format!(" sort:{order}"),
        None => " sort:created-desc".into(),
    };
    let active = if pulls { String::new() } else { crate::terms::with_state(&unsorted, "active") };
    lists::Search {
        text: about(&format!("{unsorted}{order}")),
        open: about(&crate::terms::with_state(&unsorted, "open")),
        closed: about(&crate::terms::with_state(&unsorted, "closed")),
        active: if active.is_empty() { active } else { about(&active) },
    }
}

fn repo_key(repo: &str, query: &str, pulls: bool, similar: bool) -> String {
    let search = repo_search(repo, query, pulls, similar);
    if similar { lists::similar(repo, &search, None).key() } else { lists::page(repo, pulls, &search, None).key() }
}

fn repo_similar_body(fallback: &[&str]) -> Value {
    json!({
        "list": {
            "issueCount": 1,
            "pageInfo": {"hasNextPage": false, "endCursor": null},
            "lexicalFallbackReason": fallback,
            "nodes": [{
                "number": 1,
                "title": "Daemon crash after rotating TLS keys",
                "state": "OPEN",
                "createdAt": "2026-12-20T00:00:00Z",
                "updatedAt": "2026-12-20T00:00:00Z",
                "author": {"login": "ada", "avatarUrl": ""},
                "comments": {"totalCount": 0},
                "labels": {"nodes": []},
                "assignees": {"nodes": []},
                "milestone": null,
            }],
        },
        "open": {"issueCount": 1},
        "closed": {"issueCount": 0},
        "active": {"issueCount": 1},
    })
}

fn search_similar_body(fallback: &[&str]) -> Value {
    json!({
        "total_count": 1,
        "lexical_fallback_reason": fallback,
        "items": [{
            "id": 1,
            "node_id": "I_1",
            "number": 1,
            "repository_url": format!("https://api.github.com/repos/{REPO}"),
            "title": "Daemon crash after rotating TLS keys",
            "state": "open",
        }],
    })
}

fn open_store(dir: &std::path::Path) -> Arc<store::Store> {
    let store = Arc::new(store::Store::open(&dir.join("oxel.db")).unwrap());
    store.save_account(&User { id: ACCOUNT, login: "ana".into(), ..Default::default() }).unwrap();
    store
}

fn start_offline(store: Arc<store::Store>, dir: &std::path::Path, cx: &mut TestAppContext) {
    crate::code::testing::start(store, dir, cx);
    cx.update(crate::bind_keys);
}

fn start_with_token(dir: &std::path::Path, store: Arc<store::Store>, cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let mut config = sync::Config::new(dir.into());
    config.hold_changes = true;
    let address = "http://127.0.0.1:1".to_string();
    (config.web, config.api) = (address.clone(), address);
    config.gh = Some("/nowhere/gh".into());
    let vault = Arc::new(github::vault::MemoryVault::default());
    let expires_at = Some(github::auth::now() + 9999);
    let token = github::auth::Tokens { access: "demo-1".into(), refresh: None, expires_at, scopes: String::new() };
    github::vault::Vault::save(&*vault, ACCOUNT, &token).unwrap();
    let engine = Arc::new(sync::Engine::start(store.clone(), vault, config));
    cx.update(|cx| {
        gpui_kit::init(cx);
        ui::theme::apply(ui::Look::default(), WindowAppearance::Light, cx);
        crate::Hub::install(store, engine, settings::SettingsFile::open(dir.join("settings.toml")), cx);
        crate::bind_keys(cx);
    });
}

fn wait_until(vcx: &mut VisualTestContext, what: &str, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    for _ in 0..500 {
        vcx.run_until_parked();
        if done(vcx) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("waited too long for {what}");
}

#[gpui_kit::test]
fn similar_switch_asks_for_similar_page_without_sort_and_ignores_filters_only(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(dir.path());
    start_offline(store, dir.path(), cx);

    let query = "is:open crash sort:updated-desc";
    let repo_usual = repo_key(REPO, query, false, false);
    let repo_sim = repo_key(REPO, query, false, true);
    assert!(repo_usual.contains("sort:updated-desc"));
    assert!(!repo_sim.contains("sort:"));

    let (repo_page, vcx) =
        cx.add_window_view(|window, cx| RepoList::new(ACCOUNT, REPO.into(), query, false, window, cx));
    vcx.update(|_, cx| {
        let this = repo_page.read(cx);
        assert_eq!(this.first_key(), repo_usual);
        assert!(!this.has_key(&repo_sim));
        assert!(this.has_similar_switch());

        repo_page.update(cx, |this, cx| this.set_similar(true, cx));
        let this = repo_page.read(cx);
        assert!(this.similar_on());
        assert_eq!(this.first_key(), repo_sim);
        assert!(!this.first_key().contains("sort:"));
        assert!(!this.has_key(&repo_usual));

        repo_page.update(cx, |this, cx| this.set_similar(false, cx));
        let this = repo_page.read(cx);
        assert!(!this.similar_on());
        assert_eq!(this.first_key(), repo_usual);
        assert!(!this.has_key(&repo_sim));
    });

    let filters = "is:open label:bug";
    let filters_usual = repo_key(REPO, filters, false, false);
    let filters_sim = repo_key(REPO, filters, false, true);
    let (filters_repo, vcx) =
        cx.add_window_view(|window, cx| RepoList::new(ACCOUNT, REPO.into(), filters, false, window, cx));
    vcx.update(|_, cx| {
        filters_repo.update(cx, |this, cx| this.set_similar(true, cx));
        let this = filters_repo.read(cx);
        assert!(!this.similar_on());
        assert!(!this.has_similar_switch());
        assert_eq!(this.first_key(), filters_usual);
        assert!(!this.has_key(&filters_sim));
    });

    let search_usual = wants::search("is:issue is:open crash", "updated", 1).key();
    let search_sim = wants::search_similar("is:issue is:open crash", 1).key();
    assert!(search_usual.contains("&sort=updated"));
    assert!(!search_sim.contains("sort"));

    let (search_page, vcx) = cx.add_window_view(|window, cx| SearchView::new(ACCOUNT, query.into(), false, window, cx));
    vcx.update(|_, cx| {
        let this = search_page.read(cx);
        assert!(this.keys().contains(&search_usual));
        assert!(!this.keys().contains(&search_sim));
        assert!(this.has_similar_switch());

        search_page.update(cx, |this, cx| this.set_similar(true, cx));
        let this = search_page.read(cx);
        assert!(this.similar_on());
        assert!(this.keys().contains(&search_sim));
        assert!(!this.keys().contains(&search_usual));

        search_page.update(cx, |this, cx| this.set_similar(false, cx));
        let this = search_page.read(cx);
        assert!(!this.similar_on());
        assert!(this.keys().contains(&search_usual));
        assert!(!this.keys().contains(&search_sim));
    });

    let filters_search_usual = wants::search("is:issue is:open label:bug", "created", 1).key();
    let filters_search_sim = wants::search_similar("is:issue is:open label:bug", 1).key();
    let (filters_search, vcx) =
        cx.add_window_view(|window, cx| SearchView::new(ACCOUNT, filters.into(), false, window, cx));
    vcx.update(|_, cx| {
        filters_search.update(cx, |this, cx| this.set_similar(true, cx));
        let this = filters_search.read(cx);
        assert!(!this.similar_on());
        assert!(!this.has_similar_switch());
        assert!(this.keys().contains(&filters_search_usual));
        assert!(!this.keys().contains(&filters_search_sim));
    });
}

#[gpui_kit::test]
fn repo_list_refusal_turns_switch_off_loads_usual_and_restores_on_new_search(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let _github = crate::code::testing::demo(dir.path(), cx);
    cx.update(crate::bind_keys);

    let (page, vcx) =
        cx.add_window_view(|window, cx| RepoList::new(ACCOUNT, DEMO_REPO.into(), "is:open crash", false, window, cx));
    let usual_refuse = repo_key(DEMO_REPO, "is:open refuse", false, false);
    vcx.update(|window, cx| {
        page.update(cx, |this, cx| {
            this.set_similar(true, cx);
            this.submit_query("is:open refuse", window, cx);
        });
    });

    wait_until(vcx, "RepoList gives up on similar and loads usual list", |vcx| {
        vcx.update(|_, cx| {
            let this = page.read(cx);
            !this.similar_on() && this.first_key() == usual_refuse && this.pages().1 == 1
        })
    });

    vcx.update(|window, cx| {
        let this = page.read(cx);
        assert!(!this.similar_on());
        assert!(!this.has_similar_switch(), "switch is hidden after refusal");
        assert!(this.has_similar_note(cx), "refusal note is shown");
        assert_eq!(this.first_key(), usual_refuse);
        assert_eq!(this.pages().1, 1);

        page.update(cx, |this, cx| this.submit_query("is:open slow", window, cx));
        let this = page.read(cx);
        assert!(this.has_similar_switch(), "another search brings the switch back");
        assert!(!this.has_similar_note(cx), "refusal note clears on another search");
    });
}

#[gpui_kit::test]
fn search_view_refusal_turns_switch_off_loads_usual_and_restores_on_new_search(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let _github = crate::code::testing::demo(dir.path(), cx);
    cx.update(crate::bind_keys);

    let (page, vcx) =
        cx.add_window_view(|window, cx| SearchView::new(ACCOUNT, "is:open crash".into(), false, window, cx));
    let usual_refuse = wants::search("is:issue is:open refuse", "created", 1).key();
    vcx.update(|window, cx| {
        page.update(cx, |this, cx| {
            this.set_similar(true, cx);
            this.search_for("is:open refuse", window, cx);
        });
    });

    wait_until(vcx, "SearchView gives up on similar and loads usual list", |vcx| {
        vcx.update(|_, cx| {
            let this = page.read(cx);
            !this.similar_on() && this.keys().contains(&usual_refuse) && this.loaded_pages() == 1
        })
    });

    vcx.update(|window, cx| {
        let this = page.read(cx);
        assert!(!this.similar_on());
        assert!(!this.has_similar_switch(), "switch is hidden after refusal");
        assert!(this.has_similar_note(cx), "refusal note is shown");
        assert_eq!(this.loaded_pages(), 1);

        page.update(cx, |this, cx| this.search_for("is:open slow", window, cx));
        let this = page.read(cx);
        assert!(this.has_similar_switch(), "another search brings the switch back");
        assert!(!this.has_similar_note(cx), "refusal note clears on another search");
    });
}

#[gpui_kit::test]
fn offline_leaves_similar_switch_on(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(dir.path());
    start_with_token(dir.path(), store, cx);

    let query = "is:open crash";
    let repo_sim = repo_key(REPO, query, false, true);
    let (repo_page, vcx) =
        cx.add_window_view(|window, cx| RepoList::new(ACCOUNT, REPO.into(), query, false, window, cx));
    vcx.update(|_, cx| repo_page.update(cx, |this, cx| this.set_similar(true, cx)));

    wait_until(vcx, "RepoList similar fetch fails offline", |vcx| {
        vcx.update(|_, cx| {
            let state = hub(cx).read(cx).engine.page_state(ACCOUNT, &repo_sim);
            !state.loading && state.error.is_some()
        })
    });

    vcx.update(|_, cx| {
        let state = hub(cx).read(cx).engine.page_state(ACCOUNT, &repo_sim);
        assert!(!state.refused, "offline is not a refusal");
        let this = repo_page.read(cx);
        assert!(this.similar_on(), "RepoList switch stays on when offline");
        assert!(this.has_similar_switch());
        assert!(!this.has_similar_note(cx));
        assert_eq!(this.first_key(), repo_sim);
    });

    let search_sim = wants::search_similar("is:issue is:open crash", 1).key();
    let (search_page, vcx) = cx.add_window_view(|window, cx| SearchView::new(ACCOUNT, query.into(), false, window, cx));
    vcx.update(|_, cx| search_page.update(cx, |this, cx| this.set_similar(true, cx)));

    wait_until(vcx, "SearchView similar fetch fails offline", |vcx| {
        vcx.update(|_, cx| {
            let state = hub(cx).read(cx).engine.page_state(ACCOUNT, &search_sim);
            !state.loading && state.error.is_some()
        })
    });

    vcx.update(|_, cx| {
        let state = hub(cx).read(cx).engine.page_state(ACCOUNT, &search_sim);
        assert!(!state.refused, "offline is not a refusal");
        let this = search_page.read(cx);
        assert!(this.similar_on(), "SearchView switch stays on when offline");
        assert!(this.has_similar_switch());
        assert!(!this.has_similar_note(cx));
        assert!(this.keys().contains(&search_sim));
    });
}

#[gpui_kit::test]
fn lexical_fallback_reason_sets_exact_and_empty_list_does_not(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(dir.path());
    let query = "is:open crash";
    let repo_sim = repo_key(REPO, query, false, true);
    let search_sim = wants::search_similar("is:issue is:open crash", 1).key();
    store.save_page(ACCOUNT, &repo_sim, &repo_similar_body(&[]).to_string(), None, None).unwrap();
    store.save_page(ACCOUNT, &search_sim, &search_similar_body(&[]).to_string(), None, None).unwrap();
    start_offline(store.clone(), dir.path(), cx);

    let (repo_page, vcx) =
        cx.add_window_view(|window, cx| RepoList::new(ACCOUNT, REPO.into(), query, false, window, cx));
    vcx.update(|_, cx| {
        repo_page.update(cx, |this, cx| this.set_similar(true, cx));
        let this = repo_page.read(cx);
        assert!(!this.exact(), "empty lexicalFallbackReason leaves exact false");
        assert!(!this.has_similar_note(cx));
    });

    store.save_page(ACCOUNT, &repo_sim, &repo_similar_body(&["NO_TEXT_TERMS"]).to_string(), None, None).unwrap();
    wait_until(vcx, "RepoList sees non-empty lexicalFallbackReason", |vcx| {
        vcx.update(|_, cx| repo_page.read(cx).exact())
    });
    vcx.update(|_, cx| {
        assert!(repo_page.read(cx).exact());
        assert!(repo_page.read(cx).has_similar_note(cx));
    });

    let (search_page, vcx) = cx.add_window_view(|window, cx| SearchView::new(ACCOUNT, query.into(), false, window, cx));
    vcx.update(|_, cx| {
        search_page.update(cx, |this, cx| this.set_similar(true, cx));
        let this = search_page.read(cx);
        assert!(!this.exact(), "empty lexical_fallback_reason leaves exact false");
        assert!(!this.has_similar_note(cx));
    });

    store.save_page(ACCOUNT, &search_sim, &search_similar_body(&["no_text_terms"]).to_string(), None, None).unwrap();
    wait_until(vcx, "SearchView sees non-empty lexical_fallback_reason", |vcx| {
        vcx.update(|_, cx| search_page.read(cx).exact())
    });
    vcx.update(|_, cx| {
        assert!(search_page.read(cx).exact());
        assert!(search_page.read(cx).has_similar_note(cx));
    });
}

#[gpui_kit::test]
fn pulls_never_ask_for_similar_even_with_switch_set(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(dir.path());
    start_offline(store, dir.path(), cx);

    let query = "is:open crash";
    let repo_pulls = repo_key(REPO, query, true, false);
    let (repo_page, vcx) =
        cx.add_window_view(|window, cx| RepoList::new(ACCOUNT, REPO.into(), query, true, window, cx));
    vcx.update(|_, cx| {
        repo_page.update(cx, |this, cx| this.set_similar(true, cx));
        let this = repo_page.read(cx);
        assert!(!this.similar_on());
        assert!(!this.has_similar_switch());
        assert_eq!(this.first_key(), repo_pulls);
        assert!(!this.first_key().contains("Similar"));
    });

    let search_pulls = wants::search("is:pr is:open crash", "created", 1).key();
    let (search_page, vcx) = cx.add_window_view(|window, cx| SearchView::new(ACCOUNT, query.into(), true, window, cx));
    vcx.update(|_, cx| {
        search_page.update(cx, |this, cx| this.set_similar(true, cx));
        let this = search_page.read(cx);
        assert!(!this.similar_on());
        assert!(!this.has_similar_switch());
        assert!(this.keys().contains(&search_pulls));
        assert!(!this.keys().iter().any(|k| k.contains("search_type=hybrid")));
    });
}
