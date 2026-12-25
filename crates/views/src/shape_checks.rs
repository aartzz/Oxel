//! Window tests for grouped lists, columns, and saved per-list shapes.

use core::prelude::v1::test;
use std::{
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

use crate::{
    RepoList, SearchView, hub,
    shape::{self, By, Heads, Shape},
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

fn page_body(nodes: Vec<Value>, has_next: bool, end_cursor: Option<&str>, total: u64) -> Value {
    json!({
        "list": {
            "issueCount": total,
            "pageInfo": {"hasNextPage": has_next, "endCursor": end_cursor},
            "nodes": nodes,
        },
        "open": {"issueCount": total},
        "closed": {"issueCount": 0},
        "active": {"issueCount": total},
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
    let body = page_body(nodes, has_next, end_cursor, total);
    store.save_page(ACCOUNT, &issues_key(repo, after), &body.to_string(), None, None).unwrap();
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

fn with_by(shape: &Shape, by: Option<By>) -> Shape {
    let mut next = shape.clone();
    next.by = by;
    next
}

fn head_summary(heads: &Heads) -> Vec<(usize, String, usize)> {
    heads.iter().map(|(&at, h)| (at, h.name.clone(), h.count)).collect()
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
fn grouped_repo_list_waits_for_foot_and_keeps_scroll_and_selection(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(dir.path());
    let mut page1 = Vec::new();
    for n in 1..=13 {
        page1.push(issue_node(n, &["beta"]));
    }
    for n in 14..=26 {
        page1.push(issue_node(n, &["alpha"]));
    }
    for n in 27..=39 {
        page1.push(issue_node(n, &["gamma"]));
    }
    page1.push(issue_node(40, &[]));
    save_issues_page(&store, REPO, None, page1, true, Some("c1"), 45);
    start_offline(store.clone(), dir.path(), cx);

    let (page, vcx) =
        cx.add_window_view(|window, cx| RepoList::new(ACCOUNT, REPO.into(), "is:open", false, window, cx));
    vcx.update(|window, cx| {
        page.read(cx).focus_handle(cx).focus(window, cx);
        page.update(cx, |this, cx| {
            let next = with_by(this.shape(), Some(By::Label));
            this.apply_shape(next, cx);
        });
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();

    let page2_key = issues_key(REPO, Some("c1"));
    vcx.update(|window, cx| {
        let this = page.read(cx);
        assert_eq!(
            head_summary(this.heads()),
            vec![
                (0, "alpha".into(), 13),
                (13, "beta".into(), 13),
                (26, "gamma".into(), 13),
                (39, "No label".into(), 1),
            ]
        );
        assert_eq!(this.pages(), (1, 1, true));
        assert!(page.update(cx, |this, cx| this.has_foot(cx)));

        // Drawing the end of a grouped list must not ask for page 2.
        page.read(cx).list().scroll_to(ListOffset { item_ix: 39, offset_in_item: px(0.) });
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();

    vcx.update(|_, cx| {
        let this = page.read(cx);
        assert_eq!(this.pages(), (1, 1, true), "grouped list must not auto-load page 2");
        assert!(!this.has_key(&page2_key), "page 2 must not be requested by drawing the end");
    });

    // Select a row in "gamma" and scroll so a row in "beta" is at the top.
    for _ in 0..29 {
        vcx.simulate_keystrokes("j");
    }
    vcx.run_until_parked();
    let (top_before, top_spot, sel_before, sel_spot) = vcx.update(|window, cx| {
        page.read(cx).list().scroll_to(ListOffset { item_ix: 15, offset_in_item: px(12.) });
        window.draw(cx).clear(cx);
        let this = page.read(cx);
        let top = this.list().logical_scroll_top();
        let nums = this.item_numbers();
        let sel = this.selected().expect("a row is selected");
        assert!(top.item_ix > 0, "list is scrolled past the top");
        let top_spot = shape::spot(this.heads(), top.item_ix, nums[top.item_ix]);
        let sel_spot = shape::spot(this.heads(), sel, nums[sel]);
        assert_eq!(top_spot.1.as_deref(), Some("beta"));
        assert_eq!(sel_spot.1.as_deref(), Some("gamma"));
        (top.item_ix, top_spot, sel, sel_spot)
    });

    // Save page 2 with rows joining every existing group, then run the foot's action.
    let page2 = vec![
        issue_node(41, &["alpha"]),
        issue_node(42, &["alpha"]),
        issue_node(43, &["beta"]),
        issue_node(44, &["gamma"]),
        issue_node(45, &[]),
    ];
    save_issues_page(&store, REPO, Some("c1"), page2, false, None, 45);

    vcx.update(|window, cx| {
        page.update(cx, |this, cx| this.run_foot(cx));
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();

    vcx.update(|_, cx| {
        let this = page.read(cx);
        assert_eq!(this.pages(), (2, 2, false));
        assert_eq!(
            head_summary(this.heads()),
            vec![
                (0, "alpha".into(), 15),
                (15, "beta".into(), 14),
                (29, "gamma".into(), 14),
                (43, "No label".into(), 2),
            ]
        );
        let nums = this.item_numbers();
        let top_after = this.list().logical_scroll_top();
        let sel_after = this.selected().expect("selection kept");
        assert_eq!(top_after.item_ix, top_before + 2);
        assert_eq!(sel_after, sel_before + 3);
        assert_eq!(shape::spot(this.heads(), top_after.item_ix, nums[top_after.item_ix]), top_spot);
        assert_eq!(shape::spot(this.heads(), sel_after, nums[sel_after]), sel_spot);
    });
}

#[gpui_kit::test]
fn two_label_issue_ticks_in_both_groups_and_closes_once(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(dir.path());
    store
        .save_page(
            ACCOUNT,
            &wants::repository(REPO).key(),
            &json!({"permissions": {"triage": true}}).to_string(),
            None,
            None,
        )
        .unwrap();
    save_issues_page(
        &store,
        REPO,
        None,
        vec![issue_node(1, &["alpha", "beta"]), issue_node(2, &["alpha"]), issue_node(3, &["beta"])],
        false,
        None,
        3,
    );
    start_offline(store.clone(), dir.path(), cx);

    let (page, vcx) =
        cx.add_window_view(|window, cx| RepoList::new(ACCOUNT, REPO.into(), "is:open", false, window, cx));
    vcx.update(|window, cx| {
        page.read(cx).focus_handle(cx).focus(window, cx);
        page.update(cx, |this, cx| {
            let next = with_by(this.shape(), Some(By::Label));
            this.apply_shape(next, cx);
        });
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();

    vcx.update(|_, cx| {
        let this = page.read(cx);
        assert_eq!(head_summary(this.heads()), vec![(0, "alpha".into(), 2), (2, "beta".into(), 2)]);
        assert_eq!(this.item_numbers(), vec![1, 2, 1, 3]);
    });

    // Select row 0 (#1 in "alpha") and choose it with `x`.
    vcx.simulate_keystrokes("j x");
    vcx.run_until_parked();

    vcx.update(|window, cx| {
        let many = page.read(cx).many().clone();
        assert!(many.read(cx).chosen(0), "chosen in first group");
        assert!(many.read(cx).chosen(2), "also ticked in second group");
        assert!(!many.read(cx).chosen(1));
        assert!(!many.read(cx).chosen(3));

        many.update(cx, |m, cx| m.ask_close(window, cx));
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();

    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();

    let outbox = store.outbox(Some(ACCOUNT)).unwrap();
    assert_eq!(outbox.len(), 1, "closing an issue in two groups queues one outbox entry");
}

#[gpui_kit::test]
fn ungrouped_repo_list_asks_for_next_page_at_end(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(dir.path());
    let page1: Vec<_> = (1..=40).map(|n| issue_node(n, &[])).collect();
    save_issues_page(&store, REPO, None, page1, true, Some("c1"), 50);
    start_offline(store.clone(), dir.path(), cx);

    let (page, vcx) =
        cx.add_window_view(|window, cx| RepoList::new(ACCOUNT, REPO.into(), "is:open", false, window, cx));
    vcx.update(|window, cx| {
        assert!(page.read(cx).shape().by.is_none());
        assert_eq!(page.read(cx).pages(), (1, 1, true));
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();

    vcx.update(|window, cx| {
        page.read(cx).list().scroll_to(ListOffset { item_ix: 39, offset_in_item: px(0.) });
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();

    let page2_key = issues_key(REPO, Some("c1"));
    vcx.update(|_, cx| {
        let this = page.read(cx);
        assert_eq!(this.pages(), (2, 1, true), "reaching the end asks for page 2");
        assert!(this.has_key(&page2_key), "page 2 key requested");
    });
}

#[gpui_kit::test]
fn search_pulls_fetches_details_in_chunks_of_25_only_when_needed(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(dir.path());
    let items: Vec<_> = (1..=30)
        .map(|n| {
            json!({
                "id": n,
                "node_id": format!("PR_{n}"),
                "number": n,
                "repository_url": format!("https://api.github.com/repos/{REPO}"),
                "title": format!("PR {n}"),
                "state": "open",
                "pull_request": {},
            })
        })
        .collect();
    let search_key = wants::search("is:pr is:open", "created", 1).key();
    store.save_page(ACCOUNT, &search_key, &json!({"items": items, "total_count": 30}).to_string(), None, None).unwrap();
    start_offline(store.clone(), dir.path(), cx);

    let (page, vcx) = cx.add_window_view(|window, cx| SearchView::new(ACCOUNT, "is:open".into(), true, window, cx));
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    vcx.run_until_parked();

    let chunk1: Vec<String> = (1..=25).map(|n| format!("PR_{n}")).collect();
    let chunk2: Vec<String> = (26..=30).map(|n| format!("PR_{n}")).collect();
    let key1 = lists::details(&chunk1).key();
    let key2 = lists::details(&chunk2).key();

    vcx.update(|_, cx| {
        let keys = page.read(cx).keys();
        assert!(
            !keys.iter().any(|k| k.contains("PullDetails")),
            "no PullDetails asked without Review/Checks/Lines: {keys:?}"
        );
    });

    // Group by review state: PullDetails is asked in chunks of <= 25, rows start under "Not known yet".
    vcx.update(|window, cx| {
        page.update(cx, |this, cx| {
            let next = with_by(this.shape(), Some(By::Review));
            this.apply_shape(next, cx);
        });
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();

    vcx.update(|_, cx| {
        let this = page.read(cx);
        let keys = this.keys();
        assert!(keys.contains(&key1), "first 25 ids requested");
        assert!(keys.contains(&key2), "remaining 5 ids requested");
        assert_eq!(
            keys.iter().filter(|k| k.contains("PullDetails")).count(),
            2,
            "exactly two chunks of at most 25 ids"
        );
        assert_eq!(head_summary(this.heads()), vec![(0, "Not known yet".into(), 30)]);
    });

    // Save both PullDetails chunks and confirm rows move to their review state.
    let nodes1: Vec<_> = (1..=25)
        .map(|n| {
            let decision = match n {
                1..=10 => "APPROVED",
                11..=20 => "CHANGES_REQUESTED",
                _ => "REVIEW_REQUIRED",
            };
            json!({"id": format!("PR_{n}"), "number": n, "reviewDecision": decision})
        })
        .collect();
    let nodes2: Vec<_> =
        (26..=30).map(|n| json!({"id": format!("PR_{n}"), "number": n, "reviewDecision": null})).collect();
    store.save_page(ACCOUNT, &key1, &json!({"nodes": nodes1}).to_string(), None, None).unwrap();
    store.save_page(ACCOUNT, &key2, &json!({"nodes": nodes2}).to_string(), None, None).unwrap();

    wait_until(vcx, "PullDetails loaded into review groups", |vcx| {
        vcx.update(|_, cx| {
            head_summary(page.read(cx).heads())
                == vec![
                    (0, "Review required".into(), 5),
                    (5, "Changes requested".into(), 10),
                    (15, "Approved".into(), 10),
                    (25, "No review required".into(), 5),
                ]
        })
    });
}

#[gpui_kit::test]
fn shape_choice_is_kept_per_list(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let store = open_store(dir.path());
    start_offline(store, dir.path(), cx);

    let (first, vcx) =
        cx.add_window_view(|window, cx| RepoList::new(ACCOUNT, REPO.into(), "is:open", false, window, cx));
    let chosen = vcx.update(|_, cx| {
        first.update(cx, |this, cx| {
            let next = with_by(this.shape(), Some(By::Label));
            this.apply_shape(next.clone(), cx);
            next
        })
    });
    vcx.run_until_parked();

    let (same, _) = cx.add_window_view(|window, cx| RepoList::new(ACCOUNT, REPO.into(), "is:open", false, window, cx));
    let (other_repo, _) =
        cx.add_window_view(|window, cx| RepoList::new(ACCOUNT, "acme/other".into(), "is:open", false, window, cx));
    let (search_all, _) =
        cx.add_window_view(|window, cx| SearchView::new(ACCOUNT, "is:open".into(), false, window, cx));

    cx.update(|cx| {
        assert_eq!(same.read(cx).shape(), &chosen, "same repo and account keeps shape");
        assert_eq!(other_repo.read(cx).shape().by, None, "another repo does not get it");
        assert_eq!(search_all.read(cx).shape().by, None, "search across all does not get it");
    });
}

#[gpui_kit::test]
fn failed_last_page_offers_try_again_and_retries(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(store::Store::open(&dir.path().join("oxel.db")).unwrap());
    store.save_account(&User { id: ACCOUNT, login: "mona-dev".into(), ..Default::default() }).unwrap();
    save_issues_page(
        &store,
        REPO,
        None,
        vec![issue_node(1, &["alpha"]), issue_node(2, &["beta"])],
        true,
        Some("c1"),
        3,
    );
    with_by(&Shape::saved(&store, ACCOUNT, Some(REPO), "issues"), Some(By::Label)).save(
        &store,
        ACCOUNT,
        Some(REPO),
        "issues",
    );
    start_with_token(dir.path(), store, cx);

    let (page, vcx) =
        cx.add_window_view(|window, cx| RepoList::new(ACCOUNT, REPO.into(), "is:open", false, window, cx));
    let page2_key = issues_key(REPO, Some("c1"));
    let attempts = Arc::new(AtomicUsize::new(0));
    let seen = attempts.clone();
    let watched_key = page2_key.clone();
    vcx.update(|window, cx| {
        let h = hub(cx).clone();
        cx.subscribe(&h, move |_, change: &Change, _| {
            if let Change::Page(acc, key) = change
                && *acc == ACCOUNT
                && *key == watched_key
            {
                seen.fetch_add(1, Ordering::SeqCst);
            }
        })
        .detach();
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();

    // Ask for page 2 via the foot; the unreachable engine records a page_state error.
    vcx.update(|_, cx| page.update(cx, |this, cx| this.run_foot(cx)));

    wait_until(vcx, "page 2 fails with page_state error", |vcx| {
        attempts.load(Ordering::SeqCst) >= 1
            && vcx.update(|_, cx| {
                let state = hub(cx).read(cx).engine.page_state(ACCOUNT, &page2_key);
                !state.loading && state.error.is_some()
            })
    });

    let before_retry = attempts.load(Ordering::SeqCst);
    vcx.update(|window, cx| {
        assert_eq!(page.read(cx).pages(), (2, 1, true));
        assert_eq!(page.read(cx).last_key(), page2_key);
        assert!(page.update(cx, |this, cx| this.has_foot(cx)), "foot offers Try again while failed");
        window.draw(cx).clear(cx);
    });

    // Running the foot's action again retries the same page (does not advance to page 3).
    vcx.update(|_, cx| page.update(cx, |this, cx| this.run_foot(cx)));

    wait_until(vcx, "page 2 is asked again on Try again", |vcx| {
        attempts.load(Ordering::SeqCst) > before_retry
            && vcx.update(|_, cx| {
                let state = hub(cx).read(cx).engine.page_state(ACCOUNT, &page2_key);
                !state.loading && state.error.is_some()
            })
    });

    vcx.update(|_, cx| {
        assert_eq!(page.read(cx).pages(), (2, 1, true), "Try again retries page 2 without advancing pages");
    });
}
