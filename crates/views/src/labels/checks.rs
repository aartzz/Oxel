//! Labels in a window, with saved answers and no connection.

use core::prelude::v1::test;
use std::sync::Arc;

use serde_json::json;
use sync::editing;

use super::*;

const REPO: &str = "acme/rocket";

fn install(dir: &std::path::Path, cx: &mut TestAppContext) -> Arc<store::Store> {
    let store = Arc::new(store::Store::open(&dir.join("oxel.db")).unwrap());
    store.save_account(&github::models::User { id: 1, login: "ana".into(), ..Default::default() }).unwrap();
    for (after, name, next) in [(None, "bug", true), (Some("next"), "Flight", false)] {
        let mut nodes = vec![json!({"name":name,"color":"abcdef"})];
        if next {
            nodes.extend((1..100).map(|i| json!({"name":format!("area/{i}"),"color":"abcdef"})));
        }
        let body = json!({"repository":{"viewerPermission":"WRITE","labels":{
            "totalCount":101, "nodes":nodes, "pageInfo":{"hasNextPage":next,"endCursor":"next"}
        }}});
        store.save_page(1, &labels::page(REPO, after).key(), &body.to_string(), None, None).unwrap();
    }
    crate::code::testing::start(store.clone(), dir, cx);
    store
}

#[gpui_kit::test]
fn search_filters_across_pages(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    install(dir.path(), cx);
    let page = cx.add_window(|window, cx| LabelsPage::new(1, REPO.into(), window, cx));
    page.update(cx, |this, window, cx| {
        assert_eq!(this.shown.len(), 101);
        this.search.update(cx, |input, cx| input.focus(window, cx));
    })
    .unwrap();
    cx.simulate_input(page.into(), "flI");
    cx.run_until_parked();
    page.update(cx, |this, _, _| {
        assert_eq!(this.shown.len(), 1);
        assert_eq!(this.rows[this.shown[0]].label.name, "Flight");
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_taken_name_stays_in_the_form_and_two_saves_queue_once(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let store = install(dir.path(), cx);
    let page = cx.add_window(|window, cx| LabelsPage::new(1, REPO.into(), window, cx));
    page.update(cx, |this, window, cx| {
        this.edit(None, window, cx);
        let name = this.form.as_ref().unwrap().name.clone();
        name.update(cx, |input, cx| input.set_value("BUG", window, cx));
        this.save(cx);
        assert!(this.form.as_ref().unwrap().tried);
        assert!(store.outbox(Some(1)).unwrap().is_empty());
        name.update(cx, |input, cx| input.set_value("launch", window, cx));
        this.save(cx);
        this.save(cx);
        assert!(this.form.is_none());
        assert_eq!(store.outbox(Some(1)).unwrap().len(), 1);
    })
    .unwrap();
}

#[gpui_kit::test]
fn cancel_leaves_the_label_alone(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let store = install(dir.path(), cx);
    let mut page = None;
    let window = cx.add_window(|window, cx| {
        let view = cx.new(|cx| LabelsPage::new(1, REPO.into(), window, cx));
        page = Some(view.clone());
        gpui_kit::component::Root::new(view, window, cx)
    });
    window
        .update(cx, |_, window, cx| page.unwrap().update(cx, |this, cx| this.delete(&this.rows[0], window, cx)))
        .unwrap();
    cx.run_until_parked();
    cx.simulate_keystrokes(window.into(), "escape");
    cx.run_until_parked();
    assert!(store.outbox(Some(1)).unwrap().is_empty());
}

#[gpui_kit::test]
fn comparing_waits_for_the_last_page_and_queues_nothing(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let store = install(dir.path(), cx);
    let other = "acme/website";
    let key = editing::labels(other).key();
    store.save_page(1, &key, "[]", None, None).unwrap();
    store.save_page(1, &editing::labels(REPO).key(), "[]", None, None).unwrap();
    let dialog = cx.add_window(|window, cx| copy::Compare::new(1, REPO.into(), window, cx));
    dialog
        .update(cx, |this, window, cx| this.input.update(cx, |input, cx| input.set_value(other, window, cx)))
        .unwrap();
    cx.run_until_parked();
    dialog
        .update(cx, |this, _, cx| {
            this.compare(cx);
            assert!(this.plan.as_ref().unwrap().is_empty());
            store.save_page(1, &key, "[]", None, Some("next")).unwrap();
            this.load(cx);
            assert!(this.plan.is_none())
        })
        .unwrap();
    store.save_page(1, &format!("{key}#2"), r#"[{"name":"design","color":"aaaaaa"}]"#, None, None).unwrap();
    cx.run_until_parked();
    dialog
        .update(cx, |this, _, cx| {
            this.load(cx);
            assert_eq!(this.plan.as_ref().unwrap().added[0].name, "design");
        })
        .unwrap();
    assert!(store.outbox(Some(1)).unwrap().is_empty());
}
