use super::*;
use core::prelude::v1::test;
use serde_json::json;
use std::sync::Arc;

const REPO: &str = "acme/rocket";
fn install(dir: &std::path::Path, cx: &mut TestAppContext) -> Arc<store::Store> {
    let store = Arc::new(store::Store::open(&dir.join("oxel.db")).unwrap());
    store.save_account(&github::models::User { id: 1, login: "ana".into(), ..Default::default() }).unwrap();
    let open = json!([
    {"number":1,"title":"Beta","state":"open","due_on":"2027-03-01T12:00:00Z","updated_at":"2026-01-02T12:00:00Z","open_issues":1,"closed_issues":1},
    {"number":2,"title":"Alpha","state":"open","due_on":"2027-04-01T12:00:00Z","updated_at":"2026-01-01T12:00:00Z","open_issues":0,"closed_issues":1},
    {"number":3,"title":"Gamma","state":"open","updated_at":"2026-01-03T12:00:00Z","open_issues":1,"closed_issues":0}
    ]);
    for (want, answer) in [
        (labels::page(REPO, None), json!({"repository":{"viewerPermission":"WRITE"}})),
        (labels::milestone(REPO, 1), open[0].clone()),
        (editing::milestones(REPO), open),
        (labels::closed_milestones(REPO), json!([])),
    ] {
        store.save_page(1, &want.key(), &answer.to_string(), None, None).unwrap();
    }
    crate::code::testing::start(store.clone(), dir, cx);
    store
}

#[gpui_kit::test]
fn all_six_orders(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    install(dir.path(), cx);
    let page = cx.add_window(|_, cx| MilestonesPage::new(1, REPO.into(), false, None, cx));
    page.update(cx, |this, _, cx| {
        assert_eq!(this.sort, 2);
        for (i, order) in [[3, 1, 2], [2, 1, 3], [1, 2, 3], [3, 1, 2], [2, 1, 3], [2, 1, 3]].into_iter().enumerate() {
            this.sort = i;
            this.filter(cx);
            assert_eq!(this.shown.iter().map(|&j| this.rows[j].number).collect::<Vec<_>>(), order);
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn two_saves_queue_once(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let store = install(dir.path(), cx);
    let page = cx.add_window(|_, cx| MilestonesPage::new(1, REPO.into(), false, None, cx));
    page.update(cx, |this, window, cx| {
        this.edit(Some(this.rows[0].clone()), window, cx);
        this.save(cx);
        assert!(this.form.is_none());
        this.edit(None, window, cx);
        let title = this.form.as_ref().unwrap().title.clone();
        title.update(cx, |input, cx| input.set_value("alpha", window, cx));
        this.save(cx);
        assert!(store.outbox(Some(1)).unwrap().is_empty());
        title.update(cx, |input, cx| input.set_value("Launch", window, cx));
        let due = this.form.as_ref().unwrap().due.clone();
        due.update(cx, |input, cx| input.set_value("2027-02-29", window, cx));
        this.save(cx);
        assert!(store.outbox(Some(1)).unwrap().is_empty());
        due.update(cx, |input, cx| input.set_value("2028-02-29", window, cx));
        this.save(cx);
        this.save(cx);
        assert!(this.form.is_none());
        let entries = store.outbox(Some(1)).unwrap();
        assert_eq!(entries.len(), 1);
        let action: Action = serde_json::from_str(&entries[0].action).unwrap();
        let Action::Milestone { change: MilestoneChange::Create { title, due, .. }, .. } = action else { panic!() };
        assert_eq!(title, "Launch");
        assert_eq!(due.as_deref(), Some("2028-02-29"));
    })
    .unwrap();
}

#[gpui_kit::test]
fn closing_moves_the_row(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    install(dir.path(), cx);
    let page = cx.add_window(|_, cx| MilestonesPage::new(1, REPO.into(), false, None, cx));
    page.update(cx, |this, _, cx| {
        assert!(this.queue(MilestoneChange::State { number: 1, open: false }, cx));
        this.reload(cx);
        assert_eq!(this.shown.len(), 2);
        this.closed = true;
        this.filter(cx);
        assert_eq!(this.shown.len(), 1);
        assert_eq!(this.rows[this.shown[0]].number, 1);
    })
    .unwrap();
}

#[gpui_kit::test]
fn cancel_leaves_the_milestone_alone(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let store = install(dir.path(), cx);
    let mut page = None;
    let window = cx.add_window(|window, cx| {
        let view = cx.new(|cx| MilestonesPage::new(1, REPO.into(), false, None, cx));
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
fn picker_waits_for_the_number(cx: &mut TestAppContext) {
    use crate::picker::{Picker, PickerEvent};
    let dir = tempfile::tempdir().unwrap();
    let store = install(dir.path(), cx);
    let chosen = Rc::new(std::cell::Cell::new(None));
    let result = chosen.clone();
    let saved = store.clone();
    let window = cx.add_window(|window, cx| {
        let picker =
            cx.new(|cx| Picker::new("Milestone", "Filter milestones", false, vec![], vec![], window, cx).looked_up());
        picker::attach(&picker, 1, REPO, cx);
        picker.update(cx, |_, cx| {
            cx.subscribe_in(&picker, window, move |_, _, event: &PickerEvent, window, cx| {
                if let PickerEvent::Close(ids) = event {
                    let result = result.clone();
                    let picked = result.clone();
                    picker::action(1, REPO, ids, window, cx, move |_, number, _| picked.set(Some(number)));
                    assert_eq!(result.get(), None);
                    let entry = saved.outbox(Some(1)).unwrap().remove(0);
                    let made = sync::Created { number: 9, repo: REPO.into(), is_pr: false };
                    saved.set_setting(&format!("created:{}", entry.id), &made).unwrap();
                }
            })
            .detach();
        });
        gpui_kit::component::Root::new(picker, window, cx)
    });
    cx.run_until_parked();
    cx.simulate_input(window.into(), "Launch");
    cx.run_until_parked();
    cx.simulate_keystrokes(window.into(), "enter");
    cx.run_until_parked();
    assert_eq!(store.outbox(Some(1)).unwrap().len(), 1);
    cx.update(|cx| hub(cx).clone().update(cx, |_, cx| cx.emit(Change::Outbox(1))));
    cx.run_until_parked();
    assert_eq!(chosen.get(), Some(9));
}

#[gpui_kit::test]
fn milestone_addresses(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    install(dir.path(), cx);
    for (closed, number, path) in
        [(false, None, "milestones"), (true, None, "milestones?state=closed"), (false, Some(1), "milestone/1")]
    {
        let page = cx.add_window(|_, cx| MilestonesPage::new(1, REPO.into(), closed, number, cx));
        cx.run_until_parked();
        page.update(cx, |this, _, _| {
            let route = this.route().unwrap();
            assert_eq!(route.url(), format!("https://github.com/{REPO}/{path}"));
            assert_eq!(Route::from_url(&route.url()), Some(route));
        })
        .unwrap();
    }
}
