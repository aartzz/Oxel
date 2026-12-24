//! Window tests for the review being written. The engine has no GitHub here, so everything waits.

use core::prelude::v1::test;

use gpui_kit::*;
use serde_json::{Value, json};
use store::Store;
use sync::{
    Action, Edit, LineComment, Verdict,
    reviews::{MOVED, PendingChange, PendingOn},
    wants,
};

use super::{
    FileRow, Row, Target, ThreadPage,
    checks::{ACCOUNT, C1, HEAD, NUMBER, REPO, open_page},
    recount,
    review::Draft,
    still_at,
};
use crate::thread::At;

type Window = WindowHandle<ThreadPage>;

fn store(page: &ThreadPage, cx: &App) -> std::sync::Arc<Store> {
    let _ = page;
    crate::hub(cx).read(cx).store.clone()
}

/// What GitHub knows: a review with these comments.
fn answer(window: Window, comments: &Value, cx: &mut TestAppContext) {
    let total = comments.as_array().unwrap().len();
    let pending = json!({ "nodes": [{ "id": "PRR_1", "comments": { "totalCount": total, "nodes": comments } }] });
    let threads =
        json!({ "nodes": [{ "id": "PRRT_1", "diffSide": "RIGHT", "comments": { "nodes": [{ "databaseId": 501 }] } }] });
    let pull = json!({ "id": "PR_1", "pending": pending, "reviewThreads": threads });
    let body = json!({ "repository": { "pullRequest": pull } });
    let store = window.update(cx, |page, _, cx| store(page, cx)).unwrap();
    store.save_page(ACCOUNT, &wants::pull_extra(REPO, NUMBER).key(), &body.to_string(), None, None).unwrap();
    cx.run_until_parked();
}

fn comment(id: &str, number: u64, body: &str) -> Value {
    json!({ "id": id, "databaseId": number, "body": body, "path": "src/engine.rs", "line": 25, "originalLine": 25,
            "side": "RIGHT", "originalCommit": { "oid": HEAD } })
}

fn type_text(page: &ThreadPage, text: &str, window: &mut gpui_kit::Window, cx: &mut Context<ThreadPage>) {
    let editor = page.writing.as_ref().unwrap().editor.clone();
    editor.update(cx, |e, cx| e.set_value(text.to_string(), window, cx));
}

/// Writes under line 25 and presses a button: "Comment now" or the other one.
fn write_there(
    page: &mut ThreadPage,
    text: &str,
    now: bool,
    window: &mut gpui_kit::Window,
    cx: &mut Context<ThreadPage>,
) {
    let rows = &page.files.as_ref().unwrap().files[0].diff.rows;
    let row = rows.iter().position(|r| r.new == Some(25)).unwrap();
    page.pick_lines(0, row, false, cx);
    page.finish_pick(window, cx);
    type_text(page, text, window, cx);
    page.finish_line_comment(now, window, cx);
}

fn write_on_25(window: Window, text: &str, now: bool, cx: &mut TestAppContext) {
    window.update(cx, |page, window, cx| write_there(page, text, now, window, cx)).unwrap();
    cx.run_until_parked();
}

fn sent(page: &ThreadPage, cx: &App) -> Vec<Edit> {
    let read = |e: store::OutboxEntry| match serde_json::from_str(&e.action).unwrap() {
        Action::Edit { edit, .. } => edit,
        _ => panic!("only edits"),
    };
    store(page, cx).outbox(None).unwrap().into_iter().map(read).collect()
}

fn heads(page: &ThreadPage) -> usize {
    let is = |r: &&FileRow| matches!(r, FileRow::Thread(Row::Head(At::Pending(_))));
    page.files.as_ref().unwrap().rows.iter().filter(is).count()
}

#[gpui_kit::test]
fn comments_join_the_review_and_go_out_with_it(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open_page(dir.path(), cx);
    answer(window, &json!([comment("PRRC_7", 7, "From github.com")]), cx);
    window
        .update(cx, |page, window, cx| {
            assert!(page.model.reviewing && page.rows.contains(&Row::Review));
            assert_eq!((page.model.pending_count, heads(page)), (1, 1));
            // All before the engine answers: it is signed out here, and would refuse them.
            write_there(page, "First", false, window, cx);
            // Even if the button was still there.
            write_there(page, "Second", true, window, cx);
            page.toggle_review(window, cx);
            page.submit_review(window, cx);
            let sent = sent(page, cx);
            let [
                Edit::Pending(PendingChange::Add { key: a, body: first, on: PendingOn::Lines(at), .. }),
                Edit::Pending(PendingChange::Add { key: b, .. }),
                Edit::Pending(PendingChange::Submit { verdict, count, commit, .. }),
            ] = &sent[..]
            else {
                panic!("two comments and their review: {sent:?}")
            };
            assert_ne!(a, b);
            assert_eq!((first.as_str(), at.line, *verdict), ("First", 25, Verdict::Comment));
            assert_eq!((*count, commit.as_str()), (3, HEAD));
        })
        .unwrap();
}

#[gpui_kit::test]
fn a_field_stays_open_when_github_names_its_comment(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open_page(dir.path(), cx);
    answer(window, &json!([]), cx);
    write_on_25(window, "First", false, cx);
    let store = window
        .update(cx, |page, window, cx| {
            let key = page.model.pending[0].post.key;
            page.write(Target::Pending(key), "First", window, cx);
            type_text(page, "First, but better", window, cx);
            store(page, cx)
        })
        .unwrap();
    // GitHub took it: the outbox is empty, and its answer has the comment under another id.
    let entry = store.outbox(None).unwrap().remove(0);
    let Ok(Action::Edit { edit: Edit::Pending(PendingChange::Add { key, .. }), .. }) =
        serde_json::from_str(&entry.action)
    else {
        panic!("a comment")
    };
    let names = std::collections::HashMap::from([(key, "PRRC_7".to_string())]);
    store.set_setting(&format!("pending_names:{REPO}#{NUMBER}"), &names).unwrap();
    store.unqueue(ACCOUNT, entry.id).unwrap();
    answer(window, &json!([comment("PRRC_7", 7, "First")]), cx);
    window
        .update(cx, |page, window, cx| {
            assert_eq!(heads(page), 1);
            let shows = |r: &FileRow| *r == FileRow::Thread(Row::Editor(At::Pending(0)));
            assert!(page.files.as_ref().unwrap().rows.iter().any(shows));
            page.finish_writing(true, window, cx);
            let sent = sent(page, cx);
            let change = PendingChange::Change { id: "PRRC_7".into(), body: "First, but better".into() };
            assert_eq!(sent, [Edit::Pending(change)]);
        })
        .unwrap();
}

#[gpui_kit::test]
fn text_about_a_comment_that_went_away_is_kept(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open_page(dir.path(), cx);
    answer(window, &json!([comment("PRRC_7", 7, "Old")]), cx);
    window
        .update(cx, |page, window, cx| {
            let key = page.model.pending[0].post.key;
            page.write(Target::Pending(key), "Old", window, cx);
            type_text(page, "New words", window, cx);
        })
        .unwrap();
    // Deleted on github.com.
    answer(window, &json!([]), cx);
    window
        .update(cx, |page, window, cx| {
            page.house(window, cx);
            assert!(page.writing.is_none());
            assert_eq!(page.composer.read(cx).value(cx).to_string(), "New words");
        })
        .unwrap();
}

#[gpui_kit::test]
fn replies_join_the_review_and_show_in_their_thread(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open_page(dir.path(), cx);
    answer(window, &json!([comment("PRRC_7", 7, "Mine")]), cx);
    window
        .update(cx, |page, window, cx| {
            page.write(Target::Reply(501), "", window, cx);
            type_text(page, "Later", window, cx);
            page.finish_writing(true, window, cx);
            let sent = sent(page, cx);
            let [Edit::Pending(PendingChange::Add { on: PendingOn::Thread { id, root }, review, .. })] = &sent[..]
            else {
                panic!("a reply in the review: {sent:?}")
            };
            assert_eq!((id.as_str(), *root, review.as_str()), ("PRRT_1", 501, "PRR_1"));
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(cx, |page, _, _| {
            let rows = page.thread_rows(0, false);
            assert!(matches!(rows[rows.len() - 2..], [Row::Foot(At::Pending(1)), Row::ThreadFoot(0)]));
            assert!(!page.is_apart(1));
        })
        .unwrap();
}

#[gpui_kit::test]
fn a_refused_comment_keeps_its_text_and_can_go_on_the_file(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open_page(dir.path(), cx);
    write_on_25(window, "Why 250?", false, cx);
    let store = window.update(cx, |page, _, cx| store(page, cx)).unwrap();
    let entry = store.outbox(None).unwrap().remove(0);
    store.fail(ACCOUNT, entry.id, MOVED).unwrap();
    cx.run_until_parked();
    window
        .update(cx, |page, _, cx| {
            assert!(!page.model.reviewing);
            assert_eq!((page.model.pending_count, heads(page)), (0, 1));
            assert_eq!(page.model.pending[0].post.source, "Why 250?");
            let entry = page.model.pending[0].post.waiting.clone().unwrap();
            page.comment_on_file_instead(&entry, cx);
            let sent = sent(page, cx);
            let [Edit::Pending(PendingChange::Add { on: PendingOn::File(path), body, .. })] = &sent[..] else {
                panic!("one comment on the file: {sent:?}")
            };
            assert_eq!((path.as_str(), body.as_str()), ("src/engine.rs", "Why 250?"));
        })
        .unwrap();
}

fn on_25(commit: &str, body: &str) -> Draft {
    let at = LineComment {
        path: "src/engine.rs".into(),
        line: 25,
        side: "RIGHT".into(),
        start_line: None,
        start_side: None,
        body: body.into(),
    };
    Draft { commit: commit.into(), at }
}

#[gpui_kit::test]
fn canceling_says_how_many_comments_showed(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open_page(dir.path(), cx);
    answer(window, &json!([comment("PRRC_7", 7, "One"), comment("PRRC_8", 8, "Two")]), cx);
    window
        .update(cx, |page, _, cx| {
            let count = page.count_pending(cx);
            page.cancel_review(count, cx);
            assert_eq!(sent(page, cx), [Edit::Pending(PendingChange::Cancel { count: 2 })]);
            assert!(!page.has_saved_review(cx));
        })
        .unwrap();
}

#[gpui_kit::test]
fn comments_kept_here_join_the_review_when_it_is_submitted(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open_page(dir.path(), cx);
    answer(window, &json!([comment("PRRC_7", 7, "Theirs")]), cx);
    window
        .update(cx, |page, window, cx| {
            crate::hub(cx).clone().update(cx, |hub, _| hub.settings.reviews.keep_drafts_local = true);
            write_there(page, "Mine", false, window, cx);
            assert_eq!(sent(page, cx), []);
            assert_eq!(page.files.as_ref().unwrap().drafts, [on_25(HEAD, "Mine")]);
            page.toggle_review(window, cx);
            page.submit_review(window, cx);
            let sent = sent(page, cx);
            let [Edit::Pending(PendingChange::Add { body, .. }), Edit::Pending(PendingChange::Submit { count, .. })] =
                &sent[..]
            else {
                panic!("the comment, then the review: {sent:?}")
            };
            assert_eq!((body.as_str(), *count), ("Mine", 2));
        })
        .unwrap();
}

#[gpui_kit::test]
fn a_review_takes_an_open_edit_and_drafts_along(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open_page(dir.path(), cx);
    answer(window, &json!([comment("PRRC_7", 7, "Old")]), cx);
    window
        .update(cx, |page, window, cx| {
            let key = page.model.pending[0].post.key;
            page.write(Target::Pending(key), "Old", window, cx);
            type_text(page, "New", window, cx);
            page.files.as_mut().unwrap().drafts = vec![on_25(C1, "Older"), on_25(HEAD, "Now")];
            page.toggle_review(window, cx);
            page.submit_review(window, cx);
            let sent = sent(page, cx);
            let [
                Edit::Pending(PendingChange::Change { id, body }),
                Edit::Pending(PendingChange::Add { body: now, .. }),
                Edit::Pending(PendingChange::Submit { count, .. }),
                Edit::Review { commit, comments, .. },
            ] = &sent[..]
            else {
                panic!("the edit, the draft, the review, and the one of the older commit: {sent:?}")
            };
            assert_eq!((id.as_str(), body.as_str(), now.as_str(), *count), ("PRRC_7", "New", "Now", 2));
            assert_eq!((commit.as_str(), comments.len(), comments[0].body.as_str()), (C1, 1, "Older"));
            assert!(page.writing.is_none() && page.files.as_ref().unwrap().drafts.is_empty());
        })
        .unwrap();
}

#[gpui_kit::test]
fn the_page_says_when_a_review_was_started_anew(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open_page(dir.path(), cx);
    let store = window.update(cx, |page, _, cx| store(page, cx)).unwrap();
    store.set_setting(&format!("pending_restarted:{REPO}#{NUMBER}"), &true).unwrap();
    answer(window, &json!([comment("PRRC_7", 7, "Mine")]), cx);
    window.update(cx, |page, _, _| assert!(page.model.restarted && page.rows.contains(&Row::Review))).unwrap();
    store.set_setting(&format!("pending_restarted:{REPO}#{NUMBER}"), &false).unwrap();
    answer(window, &json!([comment("PRRC_7", 7, "Mine"), comment("PRRC_8", 8, "More")]), cx);
    window.update(cx, |page, _, _| assert!(!page.model.restarted)).unwrap();
}

#[gpui_kit::test]
fn a_comment_right_after_the_first_one_joins_its_review(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open_page(dir.path(), cx);
    let store = window.update(cx, |page, _, cx| store(page, cx)).unwrap();
    let body = json!({ "repository": { "pullRequest": { "id": "PR_1", "pending": { "nodes": [] } } } }).to_string();
    store.save_page(ACCOUNT, &wants::pull_extra(REPO, NUMBER).key(), &body, None, None).unwrap();
    cx.run_until_parked();
    window
        .update(cx, |page, window, cx| {
            write_there(page, "First", false, window, cx);
            // The page itself doesn't know of the review yet.
            assert!(!page.model.reviewing);
            write_there(page, "Second", true, window, cx);
            let sent = sent(page, cx);
            assert!(
                matches!(
                    &sent[..],
                    [Edit::Pending(PendingChange::Add { .. }), Edit::Pending(PendingChange::Add { .. })]
                ),
                "{sent:?}"
            );
        })
        .unwrap();
}

#[test]
fn comments_above_and_below_leave_the_window_where_it_is() {
    let line = |n| FileRow::Line(0, n);
    let thread = |t| FileRow::Thread(Row::ThreadHead(t));
    let pending = |n| FileRow::Thread(Row::Head(At::Pending(n)));
    // Two pending comments become threads. The one that was the first is the second now.
    let old = [line(0), pending(0), line(1), thread(0), line(2), pending(1), line(3)];
    let new = [line(0), thread(0), line(1), thread(1), line(2), thread(2), line(3)];
    let at = |top| still_at(&old, &new, 1..6, top, |row| recount(row, |t| (t == 0).then_some(1)));
    assert_eq!((at(2), at(3), at(4)), (Some((2, true)), Some((3, true)), Some((4, true))));
    // Pending ones are gone, so the next row takes the place.
    assert_eq!((at(1), at(5)), (Some((2, false)), Some((6, false))));
    // The list knows by itself about rows that didn't change.
    assert_eq!((at(0), at(6)), (None, None));
}
