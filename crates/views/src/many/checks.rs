//! Choosing and confirming in a search window with saved answers.

use super::*;
use crate::search::SearchView;
use core::prelude::v1::test;
use serde_json::json;
use std::sync::Arc;

fn install(dir: &std::path::Path, cx: &mut TestAppContext) -> Arc<store::Store> {
    let store = Arc::new(store::Store::open(&dir.join("oxel.db")).unwrap());
    store.save_account(&github::models::User { id: 1, login: "ana".into(), ..Default::default() }).unwrap();
    for (repo, allowed) in [("acme/rocket", true), ("linus-k/orbit", false)] {
        store
            .save_page(
                1,
                &wants::repository(repo).key(),
                &json!({"permissions":{"triage":allowed}}).to_string(),
                None,
                None,
            )
            .unwrap();
    }
    let items: Vec<_> = ["acme/rocket", "acme/rocket", "linus-k/orbit"]
        .into_iter()
        .enumerate()
        .map(|(i, repo)| {
            let mut labels = vec![json!({"name":"bug"})];
            if i == 1 {
                labels.push(json!({"name":"flight"}));
            }
            json!({
                "id": i+1, "number": i+1, "repository_url": format!("https://api.github.com/repos/{repo}"),
                "title": "Launch", "state": "open", "labels": labels
            })
        })
        .collect();
    let key = wants::search("is:issue is:open", "created", 1).key();
    store.save_page(1, &key, &json!({"items":items,"total_count":3}).to_string(), None, None).unwrap();
    crate::code::testing::start(store.clone(), dir, cx);
    cx.update(|cx| {
        crate::search::bind_keys(cx);
        bind_keys(cx);
    });
    store
}

#[gpui_kit::test]
fn choose_a_range_cancel_then_clear(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let store = install(dir.path(), cx);
    let (page, cx) = cx.add_window_view(|window, cx| SearchView::new(1, "is:open".into(), false, window, cx));
    let many = cx.update(|window, cx| {
        page.read(cx).focus_handle(cx).focus(window, cx);
        page.read(cx).many.clone()
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("j x");
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert_eq!(many.read(cx).choice.len(), 1);
        window.draw(cx).clear(cx);
    });
    let position = cx.debug_bounds("choose-Some(2)").unwrap().center();
    cx.simulate_click(position, Modifiers { shift: true, ..Default::default() });
    cx.run_until_parked();
    cx.update(|window, cx| {
        many.update(cx, |m, cx| {
            assert_eq!(m.choice.len(), 3);
            assert!(m.single().is_none());
            m.pick(Field::Milestone, window, cx);
            assert!(m.picker.is_none());
            let wish = Wish::Close("completed");
            let (plan, _) = m.planned(&wish, cx);
            assert_eq!(plan.items.len(), 2);
            assert_eq!(
                question::reasons(&wish, &plan),
                ["Left out, because you can't write there: linus-k/orbit (1)."]
            );
        });
        many.update(cx, |m, cx| m.ask(Wish::Close("completed"), window, cx));
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|_, cx| {
        assert!(!many.read(cx).asking());
        assert!(many.read(cx).any());
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|_, cx| assert!(!many.read(cx).any()));
    assert!(store.outbox(Some(1)).unwrap().is_empty());
}

/// A window with all three rows chosen and the question about closing them on screen.
fn asked<'a>(
    dir: &std::path::Path,
    cx: &'a mut TestAppContext,
) -> (Arc<store::Store>, Entity<Many>, &'a mut VisualTestContext) {
    let store = install(dir, cx);
    let (page, cx) = cx.add_window_view(|window, cx| SearchView::new(1, "is:open".into(), false, window, cx));
    let many = cx.update(|window, cx| {
        let many = page.read(cx).many.clone();
        many.update(cx, |m, cx| {
            m.select(None, false, cx);
            m.ask(Wish::Close("completed"), window, cx);
        });
        many
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    (store, many, cx)
}

#[gpui_kit::test]
fn confirming_twice_only_queues_the_writable_rows_once(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (store, many, cx) = asked(dir.path(), cx);
    cx.simulate_keystrokes("enter enter");
    cx.update(|window, cx| {
        many.update(cx, |m, cx| {
            m.confirm(window, cx);
            assert!(!m.any());
        });
        assert_eq!(store.outbox(Some(1)).unwrap().len(), 2);
        let bulks = hub(cx).read(cx).engine.bulks(1).unwrap();
        assert_eq!(bulks.len(), 1);
        assert_eq!(bulks[0].parts.iter().map(|p| p.number).collect::<Vec<_>>(), [1, 2]);
    });
}

#[gpui_kit::test]
fn a_question_that_changed_is_asked_again(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (store, many, cx) = asked(dir.path(), cx);
    cx.update(|window, cx| {
        many.update(cx, |m, cx| {
            let mut rows = m.choice.rows.clone();
            rows[0].open = false;
            m.set_rows(rows);
            m.confirm(window, cx);
            assert!(m.asking());
        });
        assert!(store.outbox(Some(1)).unwrap().is_empty());
        window.draw(cx).clear(cx);
        many.update(cx, |m, cx| m.confirm(window, cx));
        assert_eq!(store.outbox(Some(1)).unwrap().len(), 1);
    });
}

#[gpui_kit::test]
fn enter_on_cancel_sends_nothing(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (store, many, cx) = asked(dir.path(), cx);
    cx.update(|window, cx| window.focus_next(cx));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|_, cx| assert!(!many.read(cx).asking() && many.read(cx).any()));
    assert!(store.outbox(Some(1)).unwrap().is_empty());
}
