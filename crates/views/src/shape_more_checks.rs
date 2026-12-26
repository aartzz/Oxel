//! Extra window tests for grouped lists: failed pages, details refresh, 1,000-result cap, and selection fallback.

use core::prelude::v1::test;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use github::models::User;
use gpui_kit::*;
use serde_json::{Value, json};
use store::Change;
use sync::{lists, wants};
use testkit::FakeGitHub;

use crate::{
    Open, RepoList, Route, SearchView, hub,
    shape::{By, Shape},
};

const ACCOUNT: u64 = 1;
const REPO: &str = "acme/rocket";

fn issues_key(repo: &str, after: Option<&str>) -> String {
    let unsorted = crate::terms::guarded("is:open");
    let search = lists::Search {
        text: format!("repo:{repo} is:issue {unsorted} sort:created-desc"),
        open: format!("repo:{repo} is:issue {}", crate::terms::with_state(&unsorted, "open")),
        closed: format!("repo:{repo} is:issue {}", crate::terms::with_state(&unsorted, "closed")),
        active: format!("repo:{repo} is:issue {}", crate::terms::with_state(&unsorted, "active")),
    };
    lists::page(repo, false, &search, after).key()
}

fn issue_node(number: u64, labels: &[&str]) -> Value {
    let label_nodes: Vec<_> = labels.iter().map(|name| json!({"name": name, "color": "abcdef"})).collect();
    json!({
        "number": number,
        "title": format!("Issue {number}"),
        "state": "OPEN",
        "createdAt": "2026-12-20T00:00:00Z",
        "updatedAt": "2026-12-20T00:00:00Z",
        "author": {"login": "ada", "avatarUrl": ""},
        "comments": {"totalCount": 0},
        "labels": {"nodes": label_nodes},
        "assignees": {"nodes": []},
        "milestone": null,
    })
}

fn save_issues_page(
    store: &store::Store,
    repo: &str,
    after: Option<&str>,
    nodes: Vec<Value>,
    has_next: bool,
    end_cursor: Option<&str>,
    total: u64,
) {
    let body = json!({
        "list": {
            "issueCount": total,
            "pageInfo": {"hasNextPage": has_next, "endCursor": end_cursor},
            "nodes": nodes,
        },
        "open": {"issueCount": total},
        "closed": {"issueCount": 0},
        "active": {"issueCount": total},
    });
    store.save_page(ACCOUNT, &issues_key(repo, after), &body.to_string(), None, None).unwrap();
}

fn search_item(number: u64, pull: bool, labels: &[&str]) -> Value {
    let label_nodes: Vec<_> = labels.iter().map(|name| json!({"name": name, "color": "abcdef"})).collect();
    let mut item = json!({
        "id": number,
        "node_id": format!("NODE_{number}"),
        "number": number,
        "repository_url": format!("https://api.github.com/repos/{REPO}"),
        "title": format!("Item {number}"),
        "state": "open",
        "labels": label_nodes,
    });
    if pull {
        item["pull_request"] = json!({});
    }
    item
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

fn start_with_engine(
    dir: &std::path::Path,
    github: Option<&FakeGitHub>,
    store: Arc<store::Store>,
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let mut config = sync::Config::new(dir.into());
    config.hold_changes = github.is_none();
    let address = github.map_or_else(|| "http://127.0.0.1:1".into(), FakeGitHub::url);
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

fn with_by(shape: &Shape, by: Option<By>) -> Shape {
    let mut next = shape.clone();
    next.by = by;
    next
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
fn repo_list_failed_page_resets_after_ungrouping(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(store::Store::open(&dir.path().join("oxel.db")).unwrap());
    store.save_account(&User { id: ACCOUNT, login: "mona-dev".into(), ..Default::default() }).unwrap();
    let page1: Vec<_> = (1..=40).map(|n| issue_node(n, &["alpha"])).collect();
    save_issues_page(&store, REPO, None, page1, true, Some("c1"), 50);
    with_by(&Shape::saved(&store, ACCOUNT, Some(REPO), "issues"), Some(By::Label)).save(
        &store,
        ACCOUNT,
        Some(REPO),
        "issues",
    );
    start_with_engine(dir.path(), None, store.clone(), cx);

    let (page, vcx) =
        cx.add_window_view(|window, cx| RepoList::new(ACCOUNT, REPO.into(), "is:open", false, window, cx));
    let page2_key = issues_key(REPO, Some("c1"));
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();

    // Ask for page 2 via the foot and let it fail.
    vcx.update(|_, cx| page.update(cx, |this, cx| this.run_foot(cx)));
    wait_until(vcx, "page 2 fails", |vcx| {
        vcx.update(|_, cx| {
            let state = hub(cx).read(cx).engine.page_state(ACCOUNT, &page2_key);
            !state.loading && state.error.is_some()
        })
    });
    vcx.update(|_, cx| assert_eq!(page.read(cx).pages(), (2, 1, true)));

    // Ungroup: the failed page count must reset to loaded pages so scrolling can advance again.
    vcx.update(|window, cx| {
        page.update(cx, |this, cx| {
            let next = with_by(this.shape(), None);
            this.apply_shape(next, cx);
        });
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        assert_eq!(page.read(cx).pages(), (1, 1, true), "failed page must not block ungrouped list");
    });

    // Save page 2 and scroll to the end: ungrouped list must now load page 2 by itself.
    let page2: Vec<_> = (41..=50).map(|n| issue_node(n, &["alpha"])).collect();
    save_issues_page(&store, REPO, Some("c1"), page2, false, None, 50);
    vcx.update(|window, cx| {
        page.read(cx).list().scroll_to(ListOffset { item_ix: 39, offset_in_item: px(0.) });
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();

    vcx.update(|_, cx| {
        assert_eq!(page.read(cx).pages(), (2, 2, false), "scrolling to end loads page 2 after ungrouping");
        assert_eq!(page.read(cx).item_numbers().len(), 50);
    });
}

#[gpui_kit::test]
fn search_view_failed_page_resets_after_ungrouping(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let gh = FakeGitHub::start();
    gh.add_user_with_token(ACCOUNT, "mona-dev", "demo-1");
    gh.set("/notifications", json!([]));
    let allow_page2 = Arc::new(AtomicUsize::new(0));
    let allowed = allow_page2.clone();
    gh.on_any(move |rec| {
        if rec.method == "GET" && rec.path.starts_with("/search/issues") && rec.path.contains("page=2") {
            if allowed.load(Ordering::SeqCst) == 0 {
                return Some((500, json!({"message": "temporary error"})));
            }
            let page2: Vec<_> = (51..=60).map(|n| search_item(n, false, &["alpha"])).collect();
            return Some((200, json!({"items": page2, "total_count": 60})));
        }
        None
    });

    let store = Arc::new(store::Store::open(&dir.path().join("oxel.db")).unwrap());
    store.save_account(&User { id: ACCOUNT, login: "mona-dev".into(), ..Default::default() }).unwrap();
    let page1: Vec<_> = (1..=50).map(|n| search_item(n, false, &["alpha"])).collect();
    let key1 = wants::search("is:issue is:open", "created", 1).key();
    let key2 = wants::search("is:issue is:open", "created", 2).key();
    store.save_page(ACCOUNT, &key1, &json!({"items": page1, "total_count": 60}).to_string(), None, None).unwrap();
    start_with_engine(dir.path(), Some(&gh), store.clone(), cx);

    let (page, vcx) = cx.add_window_view(|window, cx| SearchView::new(ACCOUNT, "is:open".into(), false, window, cx));
    vcx.update(|window, cx| {
        page.read(cx).focus_handle(cx).focus(window, cx);
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();

    // Reach the end while ungrouped so page 2 is asked and fails with 500.
    for _ in 0..50 {
        vcx.simulate_keystrokes("j");
    }
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();

    wait_until(vcx, "search page 2 fails", |vcx| {
        vcx.update(|_, cx| {
            let state = hub(cx).read(cx).engine.page_state(ACCOUNT, &key2);
            !state.loading && state.error.is_some()
        })
    });
    vcx.update(|_, cx| assert_eq!(page.read(cx).loaded_pages(), 1));

    // Group then ungroup: set_shape must drop the failed page count so scrolling can auto-load page 2.
    vcx.update(|window, cx| {
        page.update(cx, |this, cx| {
            let grouped = with_by(this.shape(), Some(By::Label));
            this.apply_shape(grouped, cx);
            let ungrouped = with_by(this.shape(), None);
            this.apply_shape(ungrouped, cx);
        });
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();

    // Now page 2 succeeds on GitHub; scrolling down to the end must auto-load page 2.
    allow_page2.store(1, Ordering::SeqCst);
    for _ in 0..50 {
        vcx.simulate_keystrokes("j");
    }
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();

    for _ in 0..50 {
        vcx.run_until_parked();
        if vcx.update(|_, cx| page.read(cx).loaded_pages() == 2) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    vcx.update(|_, cx| {
        assert_eq!(page.read(cx).loaded_pages(), 2, "scrolling loads page 2 after ungrouping");
    });
}

#[gpui_kit::test]
fn search_pulls_reasks_details_after_bulk_change_and_shape_change(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let gh = FakeGitHub::start();
    gh.add_user_with_token(ACCOUNT, "mona-dev", "demo-1");
    gh.set("/notifications", json!([]));
    let detail_calls = Arc::new(AtomicUsize::new(0));
    let seen = detail_calls.clone();
    let fail_details = Arc::new(AtomicUsize::new(1));
    let failing = fail_details.clone();
    gh.on_any(move |rec| {
        if rec.method == "POST" && rec.path == "/graphql" && rec.body.contains("PullDetails") {
            let call = seen.fetch_add(1, Ordering::SeqCst);
            if call < failing.load(Ordering::SeqCst) {
                return Some((500, json!({"message": "temporary error"})));
            }
            return Some((
                200,
                json!({
                    "data": {
                        "nodes": [
                            {"id": "NODE_1", "number": 1, "reviewDecision": "APPROVED"},
                            {"id": "NODE_2", "number": 2, "reviewDecision": "REVIEW_REQUIRED"}
                        ]
                    }
                }),
            ));
        }
        if rec.method == "PATCH" && rec.path.starts_with(&format!("/repos/{REPO}/issues/")) {
            return Some((200, json!({"number": 1, "state": "closed"})));
        }
        if rec.method == "GET" && rec.path.starts_with("/search/issues") {
            return Some((
                200,
                json!({
                    "items": [search_item(1, true, &[]), search_item(2, true, &[])],
                    "total_count": 2
                }),
            ));
        }
        None
    });

    let store = Arc::new(store::Store::open(&dir.path().join("oxel.db")).unwrap());
    store.save_account(&User { id: ACCOUNT, login: "mona-dev".into(), ..Default::default() }).unwrap();
    store
        .save_page(
            ACCOUNT,
            &wants::repository(REPO).key(),
            &json!({"permissions": {"triage": true}}).to_string(),
            None,
            None,
        )
        .unwrap();
    let search_key = wants::search("is:pr is:open", "created", 1).key();
    let items = vec![search_item(1, true, &[]), search_item(2, true, &[])];
    store.save_page(ACCOUNT, &search_key, &json!({"items": items, "total_count": 2}).to_string(), None, None).unwrap();
    start_with_engine(dir.path(), Some(&gh), store, cx);

    let (page, vcx) = cx.add_window_view(|window, cx| SearchView::new(ACCOUNT, "is:open".into(), true, window, cx));
    vcx.update(|window, cx| {
        page.read(cx).focus_handle(cx).focus(window, cx);
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();

    // First grouping by Review asks PullDetails once and gets a 500 (so key is in self.keys, not cached).
    vcx.update(|window, cx| {
        page.update(cx, |this, cx| {
            let next = with_by(this.shape(), Some(By::Review));
            this.apply_shape(next, cx);
        });
        window.draw(cx).clear(cx);
    });
    let details_key = lists::details(&["NODE_1".into(), "NODE_2".into()]).key();
    wait_until(vcx, "first PullDetails fails", |vcx| {
        detail_calls.load(Ordering::SeqCst) == 1
            && vcx.update(|_, cx| {
                let state = hub(cx).read(cx).engine.page_state(ACCOUNT, &details_key);
                !state.loading && state.error.is_some()
            })
    });

    // Changing shape (even though details_key is already in self.keys) asks PullDetails again with Some(FRESH).
    vcx.update(|window, cx| {
        page.update(cx, |this, cx| {
            let next = with_by(this.shape(), Some(By::Review));
            this.apply_shape(next, cx);
        });
        window.draw(cx).clear(cx);
    });
    wait_until(vcx, "PullDetails re-asked on shape change", |_| detail_calls.load(Ordering::SeqCst) >= 2);
    wait_until(vcx, "PullDetails loaded after shape change", |vcx| {
        vcx.update(|_, cx| page.read(cx).heads().values().any(|h| h.name == "Approved"))
    });
    let after_shape = detail_calls.load(Ordering::SeqCst);

    // An answer from before the change is on its way when the change ends.
    let old_answer = gh.hold_answer("POST", "/graphql");
    vcx.update(|_, cx| {
        let details = lists::details(&["NODE_1".into(), "NODE_2".into()]);
        hub(cx).read(cx).engine.want(ACCOUNT, details, sync::Priority::Now, 0);
    });
    old_answer.wait_until_made();
    assert_eq!(detail_calls.load(Ordering::SeqCst), after_shape + 1);

    // Run a bulk change via Many: Finished must ask for PullDetails again, though it is fresh and on its way.
    vcx.simulate_keystrokes("j x");
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let many = page.read(cx).many.clone();
        many.update(cx, |m, cx| m.ask_close(window, cx));
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();

    wait_until(vcx, "bulk close sent", |_| {
        gh.requests().iter().any(|r| r.method == "PATCH" && r.path.starts_with(&format!("/repos/{REPO}/issues/")))
    });
    // Not when GitHub got it: the page starts its clock when it hears of the answer.
    let many = vcx.update(|_, cx| page.read(cx).many.clone());
    wait_until(vcx, "the page knows of it", |vcx| vcx.update(|_, cx| many.read(cx).knows_all_is_sent()));
    vcx.executor().advance_clock(Duration::from_secs(6));
    wait_until(vcx, "Many::Finished", |vcx| vcx.update(|_, cx| !many.read(cx).busy()));
    drop(old_answer);
    wait_until(vcx, "PullDetails re-asked after Many::Finished", |_| {
        detail_calls.load(Ordering::SeqCst) > after_shape + 1
    });
}

#[gpui_kit::test]
fn grouped_lists_show_full_note_without_button_past_1000_results(cx: &mut TestAppContext) {
    // RepoList: more == false, total == 2 has no foot; total == 1500 has Foot::Full with no button.
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(dir.path());
    let repo_key = issues_key(REPO, None);
    save_issues_page(&store, REPO, None, vec![issue_node(1, &["alpha"]), issue_node(2, &["beta"])], false, None, 2);
    start_offline(store.clone(), dir.path(), cx);

    let (repo_page, vcx) =
        cx.add_window_view(|window, cx| RepoList::new(ACCOUNT, REPO.into(), "is:open", false, window, cx));
    vcx.update(|window, cx| {
        repo_page.update(cx, |this, cx| {
            let next = with_by(this.shape(), Some(By::Label));
            this.apply_shape(next, cx);
        });
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        assert!(!repo_page.update(cx, |this, cx| this.has_foot(cx)), "no foot when all <= 1,000 results are loaded");
    });

    save_issues_page(&store, REPO, None, vec![issue_node(1, &["alpha"]), issue_node(2, &["beta"])], false, None, 1_500);
    vcx.update(|window, cx| {
        hub(cx).clone().update(cx, |_, cx| cx.emit(Change::Page(ACCOUNT, repo_key.clone())));
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        assert!(repo_page.update(cx, |this, cx| this.has_foot(cx)), "RepoList shows Foot::Full past 1,000 results");
    });
    // Clicking across the Foot::Full band must not trigger a "Load more" button.
    let row1 = vcx.debug_bounds("choose-Some(1)").expect("row 1 checkbox");
    let foot_y = row1.center().y + px(56.);
    for x in (100..900).step_by(30) {
        vcx.simulate_click(point(px(x as f32), foot_y), Modifiers::default());
    }
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        assert_eq!(
            repo_page.read(cx).pages(),
            (1, 1, false),
            "Foot::Full in RepoList must not have a Load more button"
        );
    });

    // SearchView: with 15 items (> viewport height) scrolled to the last row, Foot::Full shifts row 14 up by FOOT
    // and renders no "Load more" button.
    let dir2 = tempfile::tempdir().unwrap();
    let store2 = open_store(dir2.path());
    let key = wants::search("is:issue is:open", "created", 1).key();
    let items: Vec<_> = (1..=15).map(|n| search_item(n, false, &["alpha"])).collect();
    store2.save_page(ACCOUNT, &key, &json!({"items": items, "total_count": 15}).to_string(), None, None).unwrap();
    start_offline(store2.clone(), dir2.path(), cx);

    let (search_page, vcx2) =
        cx.add_window_view(|window, cx| SearchView::new(ACCOUNT, "is:open".into(), false, window, cx));
    vcx2.update(|window, cx| {
        search_page.read(cx).focus_handle(cx).focus(window, cx);
        search_page.update(cx, |this, cx| {
            let next = with_by(this.shape(), Some(By::Label));
            this.apply_shape(next, cx);
        });
        window.draw(cx).clear(cx);
    });
    vcx2.run_until_parked();
    for _ in 0..15 {
        vcx2.simulate_keystrokes("j");
    }
    vcx2.update(|window, cx| window.draw(cx).clear(cx));
    vcx2.run_until_parked();
    let y_small = vcx2.debug_bounds("choose-Some(14)").expect("search row 14 checkbox").center().y;

    store2.save_page(ACCOUNT, &key, &json!({"items": items, "total_count": 1_500}).to_string(), None, None).unwrap();
    vcx2.update(|window, cx| {
        hub(cx).clone().update(cx, |_, cx| cx.emit(Change::Page(ACCOUNT, key.clone())));
        window.draw(cx).clear(cx);
    });
    vcx2.run_until_parked();
    // Re-reveal the last row now that Foot::Full is attached below it.
    vcx2.simulate_keystrokes("k j");
    vcx2.update(|window, cx| window.draw(cx).clear(cx));
    vcx2.run_until_parked();
    let y_capped = vcx2.debug_bounds("choose-Some(14)").expect("search row 14 checkbox after cap").center().y;
    assert_eq!(
        y_small - y_capped,
        px(crate::shape::FOOT),
        "SearchView must attach Foot::Full below the last row when total_count > 1,000"
    );

    // Clicking across the Foot::Full band in SearchView must not trigger a "Load more" button.
    let sfoot_y = y_capped + px(56.);
    let keys_before = vcx2.update(|_, cx| search_page.read(cx).keys().len());
    for x in (100..900).step_by(30) {
        vcx2.simulate_click(point(px(x as f32), sfoot_y), Modifiers::default());
    }
    vcx2.run_until_parked();
    vcx2.update(|_, cx| {
        assert_eq!(
            search_page.read(cx).keys().len(),
            keys_before,
            "Foot::Full in SearchView must not have a Load more button"
        );
    });
}

#[gpui_kit::test]
fn selection_stays_at_nearest_row_when_selected_row_disappears(cx: &mut TestAppContext) {
    // RepoList
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(dir.path());
    let key = issues_key(REPO, None);
    save_issues_page(
        &store,
        REPO,
        None,
        vec![issue_node(1, &[]), issue_node(2, &[]), issue_node(3, &[]), issue_node(4, &[])],
        false,
        None,
        4,
    );
    start_offline(store.clone(), dir.path(), cx);

    let (repo_page, vcx) =
        cx.add_window_view(|window, cx| RepoList::new(ACCOUNT, REPO.into(), "is:open", false, window, cx));
    vcx.update(|window, cx| {
        repo_page.read(cx).focus_handle(cx).focus(window, cx);
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();

    // Select row 2 (#3).
    vcx.simulate_keystrokes("j j j");
    vcx.run_until_parked();
    vcx.update(|_, cx| assert_eq!(repo_page.read(cx).selected(), Some(2)));

    // Remove #3: selection stays at index 2 (now #4).
    save_issues_page(
        &store,
        REPO,
        None,
        vec![issue_node(1, &[]), issue_node(2, &[]), issue_node(4, &[])],
        false,
        None,
        3,
    );
    vcx.update(|window, cx| {
        hub(cx).clone().update(cx, |_, cx| cx.emit(Change::Page(ACCOUNT, key.clone())));
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| assert_eq!(repo_page.read(cx).selected(), Some(2), "keeps index when middle row disappears"));

    // Remove #4 (the last row): selection clamps to the new last row (index 1, #2).
    save_issues_page(&store, REPO, None, vec![issue_node(1, &[]), issue_node(2, &[])], false, None, 2);
    vcx.update(|window, cx| {
        hub(cx).clone().update(cx, |_, cx| cx.emit(Change::Page(ACCOUNT, key.clone())));
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| assert_eq!(repo_page.read(cx).selected(), Some(1), "clamps to last row when tail disappears"));

    // SearchView
    let dir2 = tempfile::tempdir().unwrap();
    let store2 = open_store(dir2.path());
    let skey = wants::search("is:issue is:open", "created", 1).key();
    let initial = vec![
        search_item(1, false, &[]),
        search_item(2, false, &[]),
        search_item(3, false, &[]),
        search_item(4, false, &[]),
    ];
    store2.save_page(ACCOUNT, &skey, &json!({"items": initial, "total_count": 4}).to_string(), None, None).unwrap();
    start_offline(store2.clone(), dir2.path(), cx);

    let (search_page, vcx2) =
        cx.add_window_view(|window, cx| SearchView::new(ACCOUNT, "is:open".into(), false, window, cx));
    let opened: Rc<RefCell<Vec<Route>>> = Rc::new(RefCell::new(vec![]));
    let seen = opened.clone();
    vcx2.update(|window, cx| {
        search_page.read(cx).focus_handle(cx).focus(window, cx);
        let h = hub(cx).clone();
        cx.subscribe(&h, move |_, event: &Open, _| seen.borrow_mut().push(event.place.route.clone())).detach();
        window.draw(cx).clear(cx);
    });
    vcx2.run_until_parked();

    // Select row 2 (#3).
    vcx2.simulate_keystrokes("j j j");
    vcx2.run_until_parked();

    // Remove #3: pressing enter must open #4 (index 2).
    let without_3 = vec![search_item(1, false, &[]), search_item(2, false, &[]), search_item(4, false, &[])];
    store2.save_page(ACCOUNT, &skey, &json!({"items": without_3, "total_count": 3}).to_string(), None, None).unwrap();
    vcx2.update(|window, cx| {
        hub(cx).clone().update(cx, |_, cx| cx.emit(Change::Page(ACCOUNT, skey.clone())));
        window.draw(cx).clear(cx);
    });
    vcx2.run_until_parked();
    vcx2.simulate_keystrokes("enter");
    vcx2.run_until_parked();
    assert_eq!(
        opened.borrow().as_slice(),
        &[Route::Issue { repo: REPO.into(), number: 4 }],
        "SearchView keeps index when selected row disappears"
    );

    // Remove #4 (last row): pressing enter must open #2 (clamped to index 1).
    opened.borrow_mut().clear();
    let without_4 = vec![search_item(1, false, &[]), search_item(2, false, &[])];
    store2.save_page(ACCOUNT, &skey, &json!({"items": without_4, "total_count": 2}).to_string(), None, None).unwrap();
    vcx2.update(|window, cx| {
        hub(cx).clone().update(cx, |_, cx| cx.emit(Change::Page(ACCOUNT, skey.clone())));
        window.draw(cx).clear(cx);
    });
    vcx2.run_until_parked();
    vcx2.simulate_keystrokes("enter");
    vcx2.run_until_parked();
    assert_eq!(
        opened.borrow().as_slice(),
        &[Route::Issue { repo: REPO.into(), number: 2 }],
        "SearchView clamps selection to last row when tail disappears"
    );
}
