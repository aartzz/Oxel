//! What the palette sends for an issue or pull request, against the demo GitHub.

use core::prelude::v1::test;

use gpui_kit::*;
use testkit::FakeGitHub;

use super::{Tab, ThreadPage, offers::What};
use crate::{
    Page, PageAction,
    code::testing::{self, Opened},
};

const REPO: &str = "acme/rocket";

/// What changed something on GitHub: its method, path and body.
fn sent(github: &FakeGitHub) -> Vec<(String, String, String)> {
    let all = github.requests().into_iter();
    let changes = all.filter(|r| r.method != "GET" && (r.path != "/graphql" || r.body.contains("mutation")));
    changes.map(|r| (r.method, r.path, r.body)).collect()
}

fn open(number: u64, tab: Option<Tab>, needs: &'static str, cx: &mut TestAppContext) -> Opened<ThreadPage> {
    open_in(REPO, number, tab, needs, cx)
}

fn open_in(
    repo: &'static str,
    number: u64,
    tab: Option<Tab>,
    needs: &'static str,
    cx: &mut TestAppContext,
) -> Opened<ThreadPage> {
    let window = Opened::new(cx, move |window, cx| ThreadPage::new(1, repo.into(), number, tab, window, cx));
    testing::until(cx, needs, |cx| window.update(cx, |page, _, cx| ids(page, cx).contains(&needs)));
    window
}

fn ids(page: &ThreadPage, cx: &App) -> Vec<&'static str> {
    page.offers(cx).iter().map(|offer| offer.id).collect()
}

fn listed(window: &Opened<ThreadPage>, id: &str, cx: &mut TestAppContext) -> PageAction {
    window.update(cx, |page, _, cx| page.actions(cx).into_iter().find(|a| a.id == id).unwrap())
}

#[gpui_kit::test]
fn the_button_and_the_palette_send_the_same_once(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let mut both = vec![];
    for palette in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let github = testing::demo(dir.path(), cx);
        let window = open(38, None, "pin-issue", cx);
        let action = listed(&window, "pin-issue", cx);
        if palette {
            window.run(cx, &action);
        } else {
            let take = |page: &mut ThreadPage, window: &mut Window, cx: &mut Context<ThreadPage>| {
                let offer = page.offers(cx).into_iter().find(|offer| offer.id == "pin-issue").unwrap();
                page.take(offer.what, window, cx);
            };
            window.update(cx, take);
        }
        testing::until(cx, "the change", |_| !sent(&github).is_empty());
        std::thread::sleep(std::time::Duration::from_millis(300));
        cx.run_until_parked();
        both.push(sent(&github));
    }
    assert_eq!(both[0].len(), 1, "{:?}", both[0]);
    assert_eq!(both[0], both[1]);
}

#[gpui_kit::test]
fn what_has_changed_since_sends_nothing(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let github = testing::demo(dir.path(), cx);
    let window = open(38, None, "close", cx);
    let action = listed(&window, "close", cx);
    assert_eq!(action.name, "Close issue");
    let run = |cx: &mut TestAppContext| {
        window.run(cx, &action);
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(300));
        cx.run_until_parked();
    };
    // A comment was started, so closing would send it too.
    window.update(cx, |page, window, cx| page.composer.update(cx, |text, cx| text.set_value("Not yet", window, cx)));
    run(cx);
    assert_eq!(sent(&github), []);
    let names = window.update(cx, |page, _, cx| page.offers(cx).iter().map(|offer| offer.name).collect::<Vec<_>>());
    assert!(names.contains(&"Comment and close as not planned") && names.contains(&"Close with comment"), "{names:?}");
    window.update(cx, |page, window, cx| page.composer.update(cx, |text, cx| text.set_value("", window, cx)));
    run(cx);
    testing::until(cx, "the change", |_| !sent(&github).is_empty());
    let once = sent(&github);
    // It is closed now. The same again must not open it, nor close it twice.
    run(cx);
    assert_eq!(sent(&github), once);
    assert_eq!(once.len(), 1, "{once:?}");
}

#[gpui_kit::test]
fn merging_from_another_tab_only_opens_the_form(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let github = testing::demo(dir.path(), cx);
    let window = open(42, Some(Tab::Commits), "merge", cx);
    let action = listed(&window, "merge", cx);
    window.run(cx, &action);
    cx.run_until_parked();
    window.update(cx, |page, window, cx| {
        assert_eq!(page.tab, Tab::Conversation);
        let form = page.merge_form.as_ref().expect("the form");
        assert_eq!(form.title.read(cx).value(), "Combine the changes");
        assert_eq!(form.message.read(cx).value(), "Suggested by the repository");
        form.message.update(cx, |text, cx| text.set_value("Mine", window, cx));
        // Asking again keeps what was typed.
        page.take(What::Merge { bypass: false }, window, cx);
        assert_eq!(page.merge_form.as_ref().unwrap().message.read(cx).value(), "Mine");
        page.merge_form = None;
    });
    std::thread::sleep(std::time::Duration::from_millis(300));
    cx.run_until_parked();
    assert_eq!(sent(&github), []);
}

#[gpui_kit::test]
fn merging_when_ready_asks(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let github = testing::demo(dir.path(), cx);
    let window = open_in("acme/website", 7, None, "ready", cx);
    let ready = listed(&window, "ready", cx);
    window.run(cx, &ready);
    testing::until(cx, "auto-merge", |cx| window.update(cx, |page, _, cx| ids(page, cx).contains(&"auto-merge")));
    testing::until(cx, "GitHub's answer", |_| !sent(&github).is_empty());
    github.clear_requests();
    let action = listed(&window, "auto-merge", cx);
    assert_eq!(action.name, "Merge when ready…");
    // Return right away, Esc, and OK after another way to merge was chosen.
    for (keys, method) in [("enter", None), ("escape", None), ("tab enter", Some("REBASE"))] {
        window.run(cx, &action);
        assert!(window.asks(cx));
        window.update(cx, |page, _, _| page.merge_method = method.map(str::to_string));
        window.keys(cx, keys);
        assert!(!window.asks(cx), "{keys}");
        std::thread::sleep(std::time::Duration::from_millis(200));
        cx.run_until_parked();
        assert_eq!(sent(&github), [], "{keys}");
    }
    window.update(cx, |page, _, _| page.merge_method = None);
    window.run(cx, &action);
    window.keys(cx, "tab enter");
    testing::until(cx, "the request", |_| !sent(&github).is_empty());
    std::thread::sleep(std::time::Duration::from_millis(200));
    cx.run_until_parked();
    let sent = sent(&github);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].2.contains("AutoMerge"), "{sent:?}");
}

#[gpui_kit::test]
fn adding_to_merge_queue_asks(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let github = testing::demo(dir.path(), cx);
    let window = open_in("acme/website", 7, None, "ready", cx);
    let ready = listed(&window, "ready", cx);
    window.run(cx, &ready);
    testing::until(cx, "auto-merge", |cx| window.update(cx, |page, _, cx| ids(page, cx).contains(&"auto-merge")));
    let auto = listed(&window, "auto-merge", cx);
    window.run(cx, &auto);
    window.keys(cx, "tab enter");
    testing::until(cx, "merge queue offer", |cx| window.update(cx, |page, _, cx| ids(page, cx).contains(&"merge")));
    testing::until(cx, "auto-merge request", |_| !sent(&github).is_empty());
    github.clear_requests();
    let action = listed(&window, "merge", cx);
    assert_eq!(action.name, "Add to merge queue…");
    // Return right away (Cancel) and Esc send nothing.
    for keys in ["enter", "escape"] {
        window.run(cx, &action);
        assert!(window.asks(cx));
        window.keys(cx, keys);
        assert!(!window.asks(cx), "{keys}");
        std::thread::sleep(std::time::Duration::from_millis(200));
        cx.run_until_parked();
        assert_eq!(sent(&github), [], "{keys}");
    }
    window.run(cx, &action);
    assert!(window.asks(cx));
    window.keys(cx, "tab enter");
    testing::until(cx, "the request", |_| !sent(&github).is_empty());
    std::thread::sleep(std::time::Duration::from_millis(200));
    cx.run_until_parked();
    let sent = sent(&github);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].2.contains("enqueuePullRequest"), "{sent:?}");
}
