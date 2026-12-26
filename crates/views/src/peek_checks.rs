//! Window tests for list look-ahead prefetching and the space-bar thread peek.

use core::prelude::v1::test;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use github::models::{Notification, User};
use gpui_kit::*;
use serde_json::json;
use store::InboxPage;
use sync::{Health, lists};
use testkit::FakeGitHub;

use crate::{InboxView, Open, RepoList, Route, hub};

const ACCOUNT: u64 = 1;
const REPO: &str = "acme/rocket";

fn issues_list_key() -> String {
    let unsorted = crate::terms::guarded("is:open");
    let search = lists::Search {
        text: format!("repo:{REPO} is:issue {unsorted} sort:created-desc"),
        open: format!("repo:{REPO} is:issue {}", crate::terms::with_state(&unsorted, "open")),
        closed: format!("repo:{REPO} is:issue {}", crate::terms::with_state(&unsorted, "closed")),
        active: format!("repo:{REPO} is:issue {}", crate::terms::with_state(&unsorted, "active")),
    };
    lists::page(REPO, false, &search, None).key()
}

fn save_issues(store: &store::Store, count: u64) {
    let nodes: Vec<_> = (1..=count)
        .map(|n| {
            json!({
                "number": n,
                "title": format!("Issue {n}"),
                "state": "OPEN",
                "createdAt": "2026-12-20T00:00:00Z",
                "updatedAt": "2026-12-20T00:00:00Z",
                "author": {"login": "ada", "avatarUrl": ""},
                "comments": {"totalCount": 0},
                "labels": {"nodes": []},
                "assignees": {"nodes": []},
                "milestone": null,
            })
        })
        .collect();
    let body = json!({
        "list": {
            "pageInfo": {"hasNextPage": false, "endCursor": null},
            "nodes": nodes,
        },
        "open": {"issueCount": count},
        "closed": {"issueCount": 0},
        "active": {"issueCount": count},
    });
    store.save_page(ACCOUNT, &issues_list_key(), &body.to_string(), None, None).unwrap();
}

fn start_with_fake(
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

fn setup_fake_github() -> FakeGitHub {
    let gh = FakeGitHub::start();
    gh.add_user_with_token(ACCOUNT, "mona-dev", "demo-1");
    gh.set("/notifications", json!([]));
    gh.on_any(|rec| {
        if rec.method != "GET" {
            return None;
        }
        let path = rec.path.split('?').next().unwrap_or(&rec.path);
        if path.ends_with("/timeline") {
            Some((200, json!([])))
        } else if path.contains("/issues/") {
            Some((200, json!({"number": 1, "title": "Issue", "state": "open"})))
        } else {
            None
        }
    });
    gh
}

fn setup_store(dir: &std::path::Path, issue_count: u64) -> Arc<store::Store> {
    let store = Arc::new(store::Store::open(&dir.join("oxel.db")).unwrap());
    store.save_account(&User { id: ACCOUNT, login: "mona-dev".into(), ..Default::default() }).unwrap();
    if issue_count > 0 {
        save_issues(&store, issue_count);
    }
    store
}

fn timeline_numbers(gh: &FakeGitHub) -> Vec<u64> {
    gh.requests()
        .into_iter()
        .filter_map(|r| {
            let base = r.path.split('?').next()?;
            let rest = base.strip_prefix(&format!("/repos/{REPO}/issues/"))?;
            rest.strip_suffix("/timeline")?.parse().ok()
        })
        .collect()
}

fn open_repo_list<'a>(
    dir: &std::path::Path,
    gh: Option<&FakeGitHub>,
    cx: &'a mut TestAppContext,
) -> (Arc<store::Store>, Entity<RepoList>, &'a mut VisualTestContext) {
    let store = setup_store(dir, 25);
    start_with_fake(dir, gh, store.clone(), cx);
    let (page, vcx) =
        cx.add_window_view(|window, cx| RepoList::new(ACCOUNT, REPO.into(), "is:open", false, window, cx));
    vcx.update(|window, cx| {
        page.read(cx).focus_handle(cx).focus(window, cx);
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
    (store, page, vcx)
}

fn wait_until(vcx: &mut VisualTestContext, what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..500 {
        vcx.run_until_parked();
        if done() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("waited too long for {what}");
}

#[gpui_kit::test]
fn prefetch_waits_one_second_and_asks_first_ten_timelines_once(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let gh = setup_fake_github();
    let (_, _, vcx) = open_repo_list(dir.path(), Some(&gh), cx);

    vcx.executor().advance_clock(Duration::from_millis(900));
    vcx.run_until_parked();
    std::thread::sleep(Duration::from_millis(50));
    assert!(timeline_numbers(&gh).is_empty(), "nothing fetched before 1s");

    vcx.executor().advance_clock(Duration::from_millis(200));
    wait_until(vcx, "first 10 timelines prefetched", || timeline_numbers(&gh).len() == 10);
    let mut got = timeline_numbers(&gh);
    got.sort();
    assert_eq!(got, (1..=10).collect::<Vec<_>>());

    vcx.executor().advance_clock(Duration::from_secs(2));
    vcx.run_until_parked();
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(timeline_numbers(&gh).len(), 10, "two more seconds bring nothing more");
}

#[gpui_kit::test]
fn scrolling_every_300ms_through_list_prefetches_nothing(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let gh = setup_fake_github();
    let (_, page, vcx) = open_repo_list(dir.path(), Some(&gh), cx);

    let mut moved = false;
    for _ in 0..8 {
        vcx.executor().advance_clock(Duration::from_millis(300));
        vcx.update(|window, cx| {
            page.read(cx).list().scroll_by(px(200.));
            window.draw(cx).clear(cx);
            let top = page.read(cx).list().logical_scroll_top();
            if top.item_ix > 0 || top.offset_in_item > px(0.) {
                moved = true;
            }
        });
        vcx.run_until_parked();
    }
    assert!(moved, "list actually scrolled");
    std::thread::sleep(Duration::from_millis(50));
    assert!(timeline_numbers(&gh).is_empty(), "scrolling resets the timer so nothing is prefetched");
}

#[gpui_kit::test]
fn offline_and_low_budget_accounts_prefetch_nothing(cx: &mut TestAppContext) {
    // Offline account prefetches nothing.
    let dir = tempfile::tempdir().unwrap();
    let gh = setup_fake_github();
    gh.set_offline(true);
    let store = setup_store(dir.path(), 25);
    start_with_fake(dir.path(), Some(&gh), store, cx);
    crate::code::testing::until(cx, "account becomes offline", |cx| {
        cx.update(|cx| hub(cx).read(cx).engine.status(ACCOUNT).health == Health::Offline)
    });
    let (page, vcx) =
        cx.add_window_view(|window, cx| RepoList::new(ACCOUNT, REPO.into(), "is:open", false, window, cx));
    vcx.update(|window, cx| {
        page.read(cx).focus_handle(cx).focus(window, cx);
        window.draw(cx).clear(cx);
    });
    vcx.executor().advance_clock(Duration::from_secs(2));
    vcx.run_until_parked();
    std::thread::sleep(Duration::from_millis(50));
    assert!(timeline_numbers(&gh).is_empty(), "offline account prefetches nothing");

    // Account with less than half its REST rate limit remaining prefetches nothing.
    let dir2 = tempfile::tempdir().unwrap();
    let gh2 = setup_fake_github();
    let future = (SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() + 3600).to_string();
    gh2.set_with_headers(
        "/notifications",
        json!([]),
        &[
            ("X-RateLimit-Limit", "5000"),
            ("X-RateLimit-Remaining", "2000"),
            ("X-RateLimit-Reset", &future),
            ("X-RateLimit-Resource", "core"),
        ],
    );
    let store2 = setup_store(dir2.path(), 25);
    start_with_fake(dir2.path(), Some(&gh2), store2, cx);
    crate::code::testing::until(cx, "initial inbox poll sets low budget", |_| {
        gh2.requests().iter().any(|r| r.path.starts_with("/notifications"))
    });
    let (page2, vcx2) =
        cx.add_window_view(|window, cx| RepoList::new(ACCOUNT, REPO.into(), "is:open", false, window, cx));
    vcx2.update(|window, cx| {
        page2.read(cx).focus_handle(cx).focus(window, cx);
        window.draw(cx).clear(cx);
    });
    vcx2.executor().advance_clock(Duration::from_secs(2));
    vcx2.run_until_parked();
    std::thread::sleep(Duration::from_millis(50));
    assert!(timeline_numbers(&gh2).is_empty(), "low rate-limit budget skips background prefetch");
}

#[gpui_kit::test]
fn peek_in_repo_list_opens_moves_closes_and_enter_opens_page(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (_, page, vcx) = open_repo_list(dir.path(), None, cx);
    let opened: Rc<RefCell<Vec<Route>>> = Rc::new(RefCell::new(vec![]));
    let seen = opened.clone();
    vcx.update(|_, cx| {
        let h = hub(cx).clone();
        cx.subscribe(&h, move |_, event: &Open, _| seen.borrow_mut().push(event.place.route.clone())).detach();
    });

    vcx.simulate_keystrokes("space");
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let peek = page.read(cx).peek().expect("space opens peek");
        assert_eq!(peek.read(cx).number(), Some(1));
    });

    vcx.simulate_keystrokes("down");
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let peek = page.read(cx).peek().expect("peek follows down");
        assert_eq!(peek.read(cx).number(), Some(2));
    });

    vcx.simulate_keystrokes("space");
    vcx.run_until_parked();
    vcx.update(|_, cx| assert!(page.read(cx).peek().is_none(), "space closes peek"));

    vcx.simulate_keystrokes("space");
    vcx.run_until_parked();
    vcx.update(|_, cx| assert_eq!(page.read(cx).peek().unwrap().read(cx).number(), Some(2)));

    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    vcx.update(|_, cx| assert!(page.read(cx).peek().is_none(), "escape closes peek"));

    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    assert_eq!(opened.borrow().as_slice(), &[Route::Issue { repo: REPO.into(), number: 2 }]);
}

#[gpui_kit::test]
fn space_in_search_field_types_space_and_opens_no_peek(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (_, page, vcx) = open_repo_list(dir.path(), None, cx);

    let before = vcx.update(|window, cx| {
        let input = page.read(cx).input().clone();
        input.update(cx, |input, cx| input.focus(window, cx));
        input.read(cx).value().to_string()
    });
    vcx.run_until_parked();

    vcx.simulate_keystrokes("space");
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        assert!(page.read(cx).peek().is_none(), "space in search input must not open peek");
        let after = page.read(cx).input().read(cx).value().to_string();
        assert_eq!(after, format!("{before} "));
    });
}

#[gpui_kit::test]
fn inbox_peek_leaves_unread_and_release_has_no_number(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let store = setup_store(dir.path(), 0);
    let threads: Vec<Notification> = serde_json::from_value(json!([
        {
            "id": "n-issue",
            "unread": true,
            "reason": "mention",
            "updated_at": "2026-12-25T10:00:00Z",
            "subject": {
                "title": "Telemetry stall",
                "url": "https://api.github.com/repos/acme/rocket/issues/42",
                "latest_comment_url": null,
                "type": "Issue"
            },
            "repository": {
                "full_name": "acme/rocket",
                "private": false,
                "owner": {"id": 1000, "login": "acme", "avatar_url": ""}
            }
        },
        {
            "id": "n-release",
            "unread": false,
            "reason": "subscribed",
            "updated_at": "2026-12-25T09:00:00Z",
            "subject": {
                "title": "v1.4.0",
                "url": "https://api.github.com/repos/acme/rocket/releases/9",
                "latest_comment_url": null,
                "type": "Release"
            },
            "repository": {
                "full_name": "acme/rocket",
                "private": false,
                "owner": {"id": 1000, "login": "acme", "avatar_url": ""}
            }
        }
    ]))
    .unwrap();
    store.save_inbox_page(ACCOUNT, &InboxPage { threads: &threads, after: None, is_last: true }).unwrap();
    start_with_fake(dir.path(), None, store.clone(), cx);

    let (inbox, vcx) = cx.add_window_view(InboxView::new);
    vcx.update(|window, cx| {
        inbox.read(cx).focus_handle(cx).focus(window, cx);
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();

    vcx.simulate_keystrokes("space");
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let peek = inbox.read(cx).peek().expect("space opens peek in inbox");
        assert_eq!(peek.read(cx).number(), Some(42));
    });
    let saved = store.inbox(Some(ACCOUNT)).unwrap();
    assert!(saved.iter().find(|t| t.id == "n-issue").unwrap().unread, "peek leaves thread unread");
    assert!(store.outbox(Some(ACCOUNT)).unwrap().is_empty(), "peek queues nothing in outbox");

    vcx.simulate_keystrokes("down");
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let peek = inbox.read(cx).peek().expect("peek stays open on release");
        assert_eq!(peek.read(cx).number(), None, "release thread has no number");
    });
}

#[gpui_kit::test]
fn escape_closes_peek_before_clearing_chosen_rows(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (_, page, vcx) = open_repo_list(dir.path(), None, cx);

    vcx.simulate_keystrokes("space x");
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        assert!(page.read(cx).peek().is_some());
        assert!(page.read(cx).many().read(cx).any());
    });

    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        assert!(page.read(cx).peek().is_none(), "first escape closes peek");
        assert!(page.read(cx).many().read(cx).any(), "first escape keeps chosen rows");
    });

    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        assert!(!page.read(cx).many().read(cx).any(), "second escape clears chosen rows");
    });
}

#[gpui_kit::test]
fn grouped_prefetch_deduplicates_multi_label_issues_before_taking_ten(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let gh = setup_fake_github();
    let store = setup_store(dir.path(), 0);
    let nodes: Vec<_> = (1..=12)
        .map(|n| {
            let labels = if n <= 5 {
                vec![json!({"name": "alpha", "color": "abcdef"}), json!({"name": "beta", "color": "abcdef"})]
            } else {
                vec![json!({"name": "beta", "color": "abcdef"})]
            };
            json!({
                "number": n,
                "title": format!("Issue {n}"),
                "state": "OPEN",
                "createdAt": "2026-12-20T00:00:00Z",
                "updatedAt": "2026-12-20T00:00:00Z",
                "author": {"login": "ada", "avatarUrl": ""},
                "comments": {"totalCount": 0},
                "labels": {"nodes": labels},
                "assignees": {"nodes": []},
                "milestone": null,
            })
        })
        .collect();
    let body = json!({
        "list": {
            "pageInfo": {"hasNextPage": false, "endCursor": null},
            "nodes": nodes,
        },
        "open": {"issueCount": 12},
        "closed": {"issueCount": 0},
        "active": {"issueCount": 12},
    });
    store.save_page(ACCOUNT, &issues_list_key(), &body.to_string(), None, None).unwrap();
    start_with_fake(dir.path(), Some(&gh), store, cx);

    let (page, vcx) =
        cx.add_window_view(|window, cx| RepoList::new(ACCOUNT, REPO.into(), "is:open", false, window, cx));
    vcx.update(|window, cx| {
        page.read(cx).focus_handle(cx).focus(window, cx);
        page.update(cx, |this, cx| {
            let mut next = this.shape().clone();
            next.by = Some(crate::shape::By::Label);
            this.apply_shape(next, cx);
        });
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();

    vcx.executor().advance_clock(Duration::from_millis(1_100));
    wait_until(vcx, "at least 5 timelines prefetched", || timeline_numbers(&gh).len() >= 5);
    for _ in 0..30 {
        vcx.run_until_parked();
        if timeline_numbers(&gh).len() == 10 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut got = timeline_numbers(&gh);
    got.sort();
    assert_eq!(got, (1..=10).collect::<Vec<_>>(), "duplicates in two groups must not consume the 10-thread budget");
}

/// How diffs look was once remembered in the cache. Whoever had chosen it keeps it, and can change it afterwards.
#[gpui_kit::test]
fn earlier_choices_for_diffs_become_settings_once(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let store = setup_store(dir.path(), 0);
    store.set_setting("split_diff", &true).unwrap();
    start_with_fake(dir.path(), None, store.clone(), cx);
    let view = |cx: &mut TestAppContext| cx.update(|cx| crate::hub(cx).read(cx).settings.diff.clone());
    assert_eq!(view(cx).view, settings::DiffView::Split);
    assert!(!view(cx).hide_whitespace);
    assert_eq!(store.setting::<bool>("split_diff").unwrap(), Some(false));
    cx.update(|cx| crate::hub(cx).clone().update(cx, |hub, cx| hub.set(&["diff", "view"], "unified", cx)));
    assert_eq!(
        settings::SettingsFile::open(dir.path().join("settings.toml")).current().0.diff.view,
        settings::DiffView::Unified
    );
}
