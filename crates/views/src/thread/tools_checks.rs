//! Window tests for hidden, folded and pinned comments, and a change that met someone else's.

use core::prelude::v1::test;
use std::sync::Arc;

use gpui_kit::*;
use serde_json::{Value, json};
use sync::{Action, Edit, Remark, comment_tools::CHANGED_MEANWHILE, wants};

use super::{At, Row, ThreadPage};

const REPO: &str = "acme/rocket";

fn open(dir: &std::path::Path, change: Option<Action>, cx: &mut TestAppContext) -> WindowHandle<ThreadPage> {
    let store = Arc::new(store::Store::open(&dir.join("oxel.db")).unwrap());
    let me = json!({"id": 1, "login": "mona-dev", "avatar_url": ""});
    store.save_account(&serde_json::from_value(me).unwrap()).unwrap();
    let comment = |id: u64, extra: Value| {
        let mut c = json!({
            "event": "commented", "id": id, "node_id": format!("IC_{id}"), "body": format!("Text {id}"),
            "body_html": format!("<p>Text {id}</p>"), "created_at": "2026-12-20T00:00:00Z",
            "user": {"id": 2, "login": "ada", "avatar_url": ""},
        });
        c.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        c
    };
    let timeline = json!([
        comment(1, json!({})),
        comment(2, json!({"pin": {"pinned_by": {"id": 3, "login": "sam"}}})),
        comment(3, json!({"minimized": {"reason": "off-topic"}, "pin": null})),
    ]);
    let issue =
        json!({"number": 38, "title": "Stalls", "state": "open", "body": "Why", "user": {"id": 2, "login": "ada"}});
    for (want, body) in [(wants::issue(REPO, 38), issue), (wants::timeline(REPO, 38), timeline)] {
        store.save_page(1, &want.key(), &body.to_string(), None, None).unwrap();
    }
    if let Some(change) = change {
        let id = store.queue(1, &serde_json::to_string(&change).unwrap()).unwrap();
        store.fail(1, id, CHANGED_MEANWHILE).unwrap();
    }
    crate::code::testing::start(store, dir, cx);
    let window = cx.add_window(|window, cx| ThreadPage::new(1, REPO.into(), 38, None, window, cx));
    cx.run_until_parked();
    window
}

#[gpui_kit::test]
fn hidden_comments_load_closed_and_the_pinned_one_is_on_top(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open(dir.path(), None, cx);
    window
        .update(cx, |page, _, cx| {
            let has_text = |page: &ThreadPage, i| page.rows.contains(&Row::Block(At::Entry(i), 0));
            assert!(page.rows.contains(&Row::Head(At::Entry(3))) && !has_text(page, 3), "hidden and closed");
            assert_eq!(page.post(At::Entry(3)).hidden.as_deref(), Some("off-topic"));
            let place = |row| page.rows.iter().position(|r| *r == row).unwrap();
            assert!(place(Row::Pinned(2)) < place(Row::Head(At::Entry(1))));
            assert_eq!(page.rows.iter().filter(|r| **r == Row::Block(At::Entry(2), 0)).count(), 2);

            let (one, three) = (page.post(At::Entry(1)).key, page.post(At::Entry(3)).key);
            page.fold(three, true, cx);
            assert!(has_text(page, 3), "opened");
            page.fold(one, false, cx);
            assert!(!has_text(page, 1), "folded by its header");
        })
        .unwrap();
}

#[gpui_kit::test]
fn a_change_that_met_another_shows_both_texts(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let edit = Edit::ChangeComment { on: Remark::Comment(1), body: "Mine".into(), before: Some("Older".into()) };
    let window = open(dir.path(), Some(Action::edit(REPO, 38, edit)), cx);
    window
        .update(cx, |page, _, cx| {
            let entry = page.model.refused[0].clone();
            assert!(page.both_texts(&entry, cx).is_some());
            assert_eq!(page.post(At::Entry(1)).source, "Text 1", "GitHub's text stays in its place");
        })
        .unwrap();
}

#[gpui_kit::test]
fn a_link_opens_the_comment_it_points_to(cx: &mut TestAppContext) {
    use crate::{Page as _, route::Mark};
    let dir = tempfile::tempdir().unwrap();
    let window = open(dir.path(), None, cx);
    window
        .update(cx, |page, window, cx| {
            let top = |page: &ThreadPage| page.rows[page.list.logical_scroll_top().item_ix];
            let one = page.post(At::Entry(1)).key;
            page.fold(one, false, cx);
            page.point(Mark::Comment(1), window, cx);
            assert!(page.rows.contains(&Row::Block(At::Entry(1), 0)), "folded before");
            assert_eq!((top(page), page.marked), (Row::Head(At::Entry(1)), Some(one)));

            page.point(Mark::Comment(3), window, cx);
            assert!(page.rows.contains(&Row::Block(At::Entry(3), 0)), "hidden before");
            assert_eq!(top(page), Row::Head(At::Entry(3)));

            page.point(Mark::Comment(9), window, cx);
            assert_eq!(page.marked, None);
            assert_eq!(page.aim.mark, Some(Mark::Comment(9)), "looks on, because it may still arrive");
        })
        .unwrap();
    let late = json!([{
        "event": "commented", "id": 9, "node_id": "IC_9", "body": "Late", "body_html": "<p>Late</p>",
        "created_at": "2026-12-21T00:00:00Z", "user": {"id": 2, "login": "ada", "avatar_url": ""},
    }]);
    window
        .update(cx, |_, _, cx| {
            let store = crate::hub(cx).read(cx).store.clone();
            store.save_page(1, &wants::timeline(REPO, 38).key(), &late.to_string(), None, None).unwrap();
        })
        .unwrap();
    crate::code::testing::until(cx, "the late comment", |cx| {
        window.update(cx, |page, _, _| page.marked.is_some() && page.aim.mark.is_none()).unwrap()
    });
}

#[gpui_kit::test]
fn a_link_to_a_comment_that_is_gone_says_so(cx: &mut TestAppContext) {
    use crate::{Page as _, route::Mark};
    let dir = tempfile::tempdir().unwrap();
    let window = open(dir.path(), None, cx);
    window.update(cx, |page, window, cx| page.point(Mark::Comment(9), window, cx)).unwrap();
    cx.executor().advance_clock(std::time::Duration::from_secs(16));
    cx.run_until_parked();
    window
        .update(cx, |page, _, cx| {
            assert_eq!(page.aim.mark, None);
            assert!(page.aim.notice("https://github.com/acme/rocket/issues/38", ThreadPage::aim, cx).is_some());
        })
        .unwrap();
}
