//! Window tests and timing check for a thread with a thousand comments.

use core::prelude::v1::test;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use github::models::User;
use gpui_kit::*;
use serde_json::{Value, json};
use store::Change;
use sync::{Action, Edit, Remark, wants};
use testkit::demo::long::{LONG_FIRST_COMMENT, LONG_NUMBER, LONG_REPO, issue, timeline};

use super::{
    At, Row, Target, ThreadPage,
    gap::STEP,
    model::{Entry, Model, Subject},
};
use crate::{Page as _, route::Mark};

const ACCOUNT: u64 = 1;

fn comment_id(n: u64) -> u64 {
    LONG_FIRST_COMMENT + n - 1
}

fn save_account_and_issue(store: &store::Store) {
    let me: User = serde_json::from_value(json!({"id": ACCOUNT, "login": "mona-dev", "avatar_url": ""})).unwrap();
    store.save_account(&me).unwrap();
    let issue_key = wants::issue(LONG_REPO, LONG_NUMBER).key();
    store.save_page(ACCOUNT, &issue_key, &issue().to_string(), None, None).unwrap();
}

fn save_timeline_pages(store: &store::Store, events: &[Value]) {
    let pages: Vec<&[Value]> = events.chunks(100).collect();
    let base_key = wants::timeline(LONG_REPO, LONG_NUMBER).key();
    for (idx, chunk) in pages.iter().enumerate() {
        let n = idx + 1;
        let key = if n == 1 { base_key.clone() } else { format!("{base_key}#{n}") };
        let next = (n < pages.len()).then(|| format!("{base_key}&page={}", n + 1));
        let body = Value::Array(chunk.to_vec()).to_string();
        store.save_page(ACCOUNT, &key, &body, None, next.as_deref()).unwrap();
    }
}

fn seed_long_thread(store: &store::Store) {
    save_account_and_issue(store);
    save_timeline_pages(store, &timeline());
}

fn open(
    dir: &std::path::Path,
    events: &[Value],
    outbox: Option<(Action, Option<&str>)>,
    cx: &mut TestAppContext,
) -> (Arc<store::Store>, Option<i64>, WindowHandle<ThreadPage>) {
    let store = Arc::new(store::Store::open(&dir.join("oxel.db")).unwrap());
    save_account_and_issue(&store);
    if !events.is_empty() {
        save_timeline_pages(&store, events);
    }
    let outbox_id = outbox.map(|(action, fail)| {
        let id = store.queue(ACCOUNT, &serde_json::to_string(&action).unwrap()).unwrap();
        if let Some(error) = fail {
            store.fail(ACCOUNT, id, error).unwrap();
        }
        id
    });
    crate::code::testing::start(store.clone(), dir, cx);
    let window = cx.add_window(|window, cx| ThreadPage::new(ACCOUNT, LONG_REPO.into(), LONG_NUMBER, None, window, cx));
    cx.run_until_parked();
    (store, outbox_id, window)
}

fn entry_of(page: &ThreadPage, comment: u64) -> usize {
    let on = Remark::Comment(comment_id(comment));
    page.model
        .entries
        .iter()
        .position(|entry| matches!(entry, Entry::Post(post) if post.on == Some(on)))
        .unwrap_or_else(|| panic!("missing comment {comment}"))
}

fn gaps(page: &ThreadPage) -> Vec<(usize, usize)> {
    page.rows
        .iter()
        .filter_map(|row| match row {
            Row::Gap(start, len) => Some((*start, *len)),
            _ => None,
        })
        .collect()
}

fn extra_comment(n: u64) -> Value {
    let id = comment_id(n);
    json!({
        "event": "commented",
        "id": id,
        "node_id": format!("IC_{id}"),
        "actor": {"id": 1, "login": "mona-dev", "avatar_url": ""},
        "user": {"id": 1, "login": "mona-dev", "avatar_url": ""},
        "body": format!("Comment {n}: arrived later."),
        "body_html": format!("<p>Comment {n}: arrived later.</p>"),
        "created_at": "2026-12-25T23:59:00Z",
        "updated_at": "2026-12-25T23:59:00Z",
        "html_url": format!("https://github.com/{LONG_REPO}/issues/{LONG_NUMBER}#issuecomment-{id}"),
        "author_association": "MEMBER",
    })
}

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

#[gpui_kit::test]
fn a_long_thread_opens_quickly(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(store::Store::open(&dir.path().join("oxel.db")).unwrap());
    seed_long_thread(&store);

    let me: User = serde_json::from_value(json!({"id": ACCOUNT, "login": "mona-dev", "avatar_url": ""})).unwrap();
    let subject = Subject { account: ACCOUNT, repo: LONG_REPO.into(), number: LONG_NUMBER, is_pull: false };
    let mut load_times = Vec::with_capacity(5);
    for _ in 0..5 {
        let start = Instant::now();
        let model = Model::load(&store, &subject, &me, None);
        load_times.push(start.elapsed());
        assert!(!model.entries.is_empty());
    }
    eprintln!("Model::load median (5 runs): {:?}", median(load_times));

    crate::code::testing::start(store, dir.path(), cx);

    let mut open_times = Vec::with_capacity(5);
    let mut last_window = None;
    for _ in 0..5 {
        let mut elapsed = Duration::ZERO;
        let window = cx.add_window(|window, cx| {
            let start = Instant::now();
            let page = ThreadPage::new(ACCOUNT, LONG_REPO.into(), LONG_NUMBER, None, window, cx);
            elapsed = start.elapsed();
            page
        });
        open_times.push(elapsed);
        last_window = Some(window);
    }
    cx.run_until_parked();
    eprintln!("ThreadPage::new median (5 runs): {:?}", median(open_times));

    let last_comment_id = LONG_FIRST_COMMENT + 999;
    last_window
        .unwrap()
        .update(cx, |page, _, _| {
            assert!(!page.rows.is_empty());
            let has_last = page.model.entries.iter().any(|entry| match entry {
                Entry::Post(post) => {
                    post.on == Some(Remark::Comment(last_comment_id)) && post.source.starts_with("Comment 1000:")
                }
                _ => false,
            });
            assert!(has_last, "expected comment 1000 (id {last_comment_id}) among entries");
        })
        .unwrap();
}

#[gpui_kit::test]
fn middle_is_hidden_and_unread_until_opened(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (_, _, window) = open(dir.path(), &timeline(), None, cx);
    window
        .update(cx, |page, _, _| {
            assert_eq!(gaps(page).len(), 1);
            let (first, mid, last) = (entry_of(page, 1), entry_of(page, 500), entry_of(page, 1000));
            assert!(page.rows.contains(&Row::Head(At::Entry(first))));
            assert!(page.rows.contains(&Row::Head(At::Entry(last))));
            assert!(!page.rows.contains(&Row::Head(At::Entry(mid))));
            assert!(!page.post(At::Entry(mid)).blocks.is_read(), "hidden comment stays unread");
            for (i, entry) in page.model.entries.iter().enumerate() {
                if let Entry::Post(post) = entry
                    && !page.is_in_gap(i)
                {
                    assert!(post.blocks.is_read(), "shown entry {i} should be read");
                }
            }
        })
        .unwrap();
}

#[gpui_kit::test]
fn load_more_reveals_every_comment_once_in_order(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (_, _, window) = open(dir.path(), &timeline(), None, cx);
    window
        .update(cx, |page, _, cx| {
            while let Some(&(start, _)) = gaps(page).first() {
                page.load_more(start, cx);
            }
            assert!(gaps(page).is_empty());
            let heads: Vec<u64> = page
                .rows
                .iter()
                .filter_map(|row| match row {
                    Row::Head(At::Entry(i)) => match page.post(At::Entry(*i)).on {
                        Some(Remark::Comment(id)) => Some(id),
                        _ => None,
                    },
                    _ => None,
                })
                .collect();
            let expected: Vec<u64> = (1..=1000).map(comment_id).collect();
            assert_eq!(heads, expected);
        })
        .unwrap();
}

#[gpui_kit::test]
fn mark_opens_middle_comment_between_two_gaps_and_scrolls_to_it(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (_, _, window) = open(dir.path(), &timeline(), None, cx);
    window
        .update(cx, |page, window, cx| {
            page.point(Mark::Comment(LONG_FIRST_COMMENT + 499), window, cx);
            let mid = entry_of(page, 500);
            let head = Row::Head(At::Entry(mid));
            let pos = page.rows.iter().position(|r| *r == head).expect("comment 500 row");
            let gap_positions: Vec<usize> =
                page.rows.iter().enumerate().filter_map(|(i, r)| matches!(r, Row::Gap(..)).then_some(i)).collect();
            assert_eq!(gap_positions.len(), 2);
            assert!(gap_positions[0] < pos && pos < gap_positions[1]);
            assert_eq!(page.rows[page.list.logical_scroll_top().item_ix], head);
        })
        .unwrap();
}

#[gpui_kit::test]
fn open_edit_survives_reload_with_new_comment(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut events = timeline();
    let (store, _, window) = open(dir.path(), &events, None, cx);
    let base_key = wants::timeline(LONG_REPO, LONG_NUMBER).key();

    // Edit comment 500 after aiming at it.
    let gaps_before = window
        .update(cx, |page, window, cx| {
            page.point(Mark::Comment(comment_id(500)), window, cx);
            let mid = entry_of(page, 500);
            let src = page.post(At::Entry(mid)).source.clone();
            page.write(Target::Edit(Remark::Comment(comment_id(500))), &src, window, cx);
            assert!(page.rows.contains(&Row::Editor(At::Entry(mid))));
            gaps(page)
        })
        .unwrap();

    events.push(extra_comment(1001));
    let last_page_num = events.chunks(100).count();
    let last_chunk = events.chunks(100).last().unwrap();
    store
        .save_page(
            ACCOUNT,
            &format!("{base_key}#{last_page_num}"),
            &Value::Array(last_chunk.to_vec()).to_string(),
            None,
            None,
        )
        .unwrap();
    store.announce(Change::Page(ACCOUNT, base_key.clone()));
    crate::code::testing::until(cx, "comment 1001 reloaded", |cx| {
        window
            .update(cx, |page, _, _| {
                page.model
                    .entries
                    .iter()
                    .any(|e| matches!(e, Entry::Post(p) if p.on == Some(Remark::Comment(comment_id(1001)))))
            })
            .unwrap()
    });

    // Check comment 500 edit survived, then edit comment 58 next to the gap and reload with 1002.
    let gaps_before_58 = window
        .update(cx, |page, window, cx| {
            let mid = entry_of(page, 500);
            let added = entry_of(page, 1001);
            assert!(page.rows.contains(&Row::Editor(At::Entry(mid))));
            assert_eq!(gaps(page), gaps_before);
            assert!(page.rows.contains(&Row::Head(At::Entry(added))));

            let near = entry_of(page, 58);
            let src = page.post(At::Entry(near)).source.clone();
            page.write(Target::Edit(Remark::Comment(comment_id(58))), &src, window, cx);
            assert!(page.rows.contains(&Row::Editor(At::Entry(near))));
            gaps(page)
        })
        .unwrap();

    events.push(extra_comment(1002));
    let last_chunk = events.chunks(100).last().unwrap();
    store
        .save_page(
            ACCOUNT,
            &format!("{base_key}#{last_page_num}"),
            &Value::Array(last_chunk.to_vec()).to_string(),
            None,
            None,
        )
        .unwrap();
    store.announce(Change::Page(ACCOUNT, base_key));
    crate::code::testing::until(cx, "comment 1002 reloaded", |cx| {
        window
            .update(cx, |page, _, _| {
                page.model
                    .entries
                    .iter()
                    .any(|e| matches!(e, Entry::Post(p) if p.on == Some(Remark::Comment(comment_id(1002)))))
            })
            .unwrap()
    });

    window
        .update(cx, |page, _, _| {
            let near = entry_of(page, 58);
            let added = entry_of(page, 1002);
            assert!(page.rows.contains(&Row::Editor(At::Entry(near))));
            assert_eq!(gaps(page), gaps_before_58);
            assert!(page.rows.contains(&Row::Head(At::Entry(added))));
        })
        .unwrap();
}

#[gpui_kit::test]
fn outbox_change_shows_comment_waiting_refused_and_after_removal(cx: &mut TestAppContext) {
    let change = || {
        Action::edit(
            LONG_REPO,
            LONG_NUMBER,
            Edit::ChangeComment { on: Remark::Comment(comment_id(300)), body: "Updated 300".into(), before: None },
        )
    };

    // Waiting outbox entry makes comment 300 visible; stays visible after failing and after removal.
    let dir = tempfile::tempdir().unwrap();
    let (store, outbox_id, window) = open(dir.path(), &timeline(), Some((change(), None)), cx);
    let id = outbox_id.unwrap();
    window
        .update(cx, |page, _, _| {
            let i300 = entry_of(page, 300);
            assert!(page.rows.contains(&Row::Head(At::Entry(i300))), "waiting edit shows comment 300");
        })
        .unwrap();

    store.fail(ACCOUNT, id, "GitHub refused this").unwrap();
    crate::code::testing::until(cx, "refused outbox reloaded", |cx| {
        window.update(cx, |page, _, _| !page.model.refused.is_empty()).unwrap()
    });
    window
        .update(cx, |page, _, _| {
            let i300 = entry_of(page, 300);
            assert!(page.rows.contains(&Row::Head(At::Entry(i300))), "refused edit keeps comment 300 visible");
        })
        .unwrap();

    store.unqueue(ACCOUNT, id).unwrap();
    crate::code::testing::until(cx, "outbox cleared", |cx| {
        window
            .update(cx, |page, _, _| {
                let p = page.post(At::Entry(entry_of(page, 300)));
                p.waiting.is_none() && page.model.refused.is_empty() && page.model.busy.is_empty()
            })
            .unwrap()
    });
    window
        .update(cx, |page, _, _| {
            let i300 = entry_of(page, 300);
            assert!(page.rows.contains(&Row::Head(At::Entry(i300))), "comment 300 stays visible after outbox gone");
        })
        .unwrap();

    // Opening directly with a refused outbox entry also makes comment 300 visible.
    let dir2 = tempfile::tempdir().unwrap();
    let (_, _, window2) = open(dir2.path(), &timeline(), Some((change(), Some("GitHub refused this"))), cx);
    window2
        .update(cx, |page, _, _| {
            let i300 = entry_of(page, 300);
            assert!(page.rows.contains(&Row::Head(At::Entry(i300))), "refused on open shows comment 300");
        })
        .unwrap();
}

#[gpui_kit::test]
fn pages_arriving_one_by_one_end_with_one_gap_and_both_ends_shown(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let events = timeline();
    let pages: Vec<&[Value]> = events.chunks(100).collect();
    let base_key = wants::timeline(LONG_REPO, LONG_NUMBER).key();

    let store = Arc::new(store::Store::open(&dir.path().join("oxel.db")).unwrap());
    save_account_and_issue(&store);
    let next1 = format!("{base_key}&page=2");
    store.save_page(ACCOUNT, &base_key, &Value::Array(pages[0].to_vec()).to_string(), None, Some(&next1)).unwrap();

    crate::code::testing::start(store.clone(), dir.path(), cx);
    let window = cx.add_window(|window, cx| ThreadPage::new(ACCOUNT, LONG_REPO.into(), LONG_NUMBER, None, window, cx));
    cx.run_until_parked();

    let mut expected_events = pages[0].len();
    for (idx, chunk) in pages.iter().enumerate().skip(1) {
        let n = idx + 1;
        let key = format!("{base_key}#{n}");
        let next = (n < pages.len()).then(|| format!("{base_key}&page={}", n + 1));
        store.save_page(ACCOUNT, &key, &Value::Array(chunk.to_vec()).to_string(), None, next.as_deref()).unwrap();
        store.announce(Change::Page(ACCOUNT, base_key.clone()));
        expected_events += chunk.len();
        crate::code::testing::until(cx, "next timeline page loaded", |cx| {
            // +1 for the issue description entry at index 0.
            window.update(cx, |page, _, _| page.model.entries.len() == expected_events + 1).unwrap()
        });
    }

    window
        .update(cx, |page, _, _| {
            let total = page.model.entries.len();
            assert_eq!(gaps(page), vec![(STEP, total - 2 * STEP)]);
            for i in 0..STEP {
                assert!(!page.is_in_gap(i), "first {STEP} entry {i} should be shown");
            }
            for i in STEP..(total - STEP) {
                assert!(page.is_in_gap(i), "middle entry {i} should be hidden");
            }
            for i in (total - STEP)..total {
                assert!(!page.is_in_gap(i), "last {STEP} entry {i} should be shown");
            }
        })
        .unwrap();
}

#[gpui_kit::test]
fn pinned_comment_in_middle_is_shown_in_its_place_too(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut events = timeline();
    let id400 = comment_id(400);
    let ev = events.iter_mut().find(|e| e["id"].as_u64() == Some(id400)).unwrap();
    ev["pin"] = json!({"pinned_by": {"id": 3, "login": "ada"}});

    let (_, _, window) = open(dir.path(), &events, None, cx);
    window
        .update(cx, |page, _, _| {
            let i400 = entry_of(page, 400);
            assert!(page.rows.contains(&Row::Pinned(i400)), "pinned copy at top");
            assert!(page.rows.contains(&Row::Head(At::Entry(i400))), "shown in its timeline place too");
            assert!(page.rows.contains(&Row::Block(At::Entry(i400), 0)), "body shown in its timeline place");
            let gap_list = gaps(page);
            assert_eq!(gap_list.len(), 2, "gap before and after pinned comment");
        })
        .unwrap();
}
