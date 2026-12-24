//! Window tests for a push while someone reads or writes. Nothing written may get lost or land on another line.

use core::prelude::v1::test;

use gpui_kit::*;
use serde_json::{Value, json};
use store::Store;
use sync::{Edit, Verdict, wants};

use super::{
    FileRow, Row, Target, ThreadPage, Writing,
    checks::{ACCOUNT, BASE, C1, ENGINE_PATCH, HEAD, NUMBER, REPO, open_page},
};

const PUSHED: &str = "1903000000000000000000000000000000000003";
const ENGINE: &str = "src/engine.rs";

type Window = WindowHandle<ThreadPage>;

fn save(window: Window, want: sync::Want, body: &Value, cx: &mut TestAppContext) {
    let store = window.update(cx, |_, _, cx| crate::hub(cx).read(cx).store.clone()).unwrap();
    store.save_page(ACCOUNT, &want.key(), &body.to_string(), None, None).unwrap();
}

/// The pull request with its new head.
fn push_pull(window: Window, cx: &mut TestAppContext) {
    let pull = json!({
        "number": NUMBER, "title": "Second stage ignition", "state": "open",
        "user": {"login": "ada", "avatar_url": ""},
        "head": {"ref": "feat/ignition", "sha": PUSHED},
        "base": {"ref": "main", "sha": BASE},
    });
    save(window, wants::pull(REPO, NUMBER), &pull, cx);
    cx.run_until_parked();
}

/// The files of the new head: what was line 25 is line 28 now.
fn push_files(window: Window, path: &str, cx: &mut TestAppContext) {
    let files = json!([{
        "filename": path, "status": "modified", "additions": 1, "deletions": 1,
        "patch": ENGINE_PATCH.replace("+22,7", "+25,7"),
        "blob_url": format!("https://github.com/{REPO}/blob/{PUSHED}/{path}"),
    }]);
    save(window, wants::files(REPO, NUMBER), &files, cx);
    let commits = json!([
        {"sha": C1, "commit": {"message": "First pass"}, "parents": [{"sha": BASE}]},
        {"sha": PUSHED, "commit": {"message": "Second pass"}, "parents": [{"sha": C1}]},
    ]);
    save(window, wants::commits(REPO, NUMBER), &commits, cx);
    cx.run_until_parked();
}

fn row_of(page: &ThreadPage, new: u32) -> usize {
    page.files.as_ref().unwrap().files[0].diff.rows.iter().position(|r| r.new == Some(new)).unwrap()
}

/// Opens the field under line 25 and types.
fn write_on_25(window: Window, text: &str, cx: &mut TestAppContext) {
    window
        .update(cx, |page, window, cx| {
            let row = row_of(page, 25);
            page.pick_lines(0, row, false, cx);
            page.finish_pick(window, cx);
            type_text(page, text, window, cx);
        })
        .unwrap();
    cx.run_until_parked();
}

fn type_text(page: &ThreadPage, text: &str, window: &mut gpui_kit::Window, cx: &mut Context<ThreadPage>) {
    let editor = page.writing.as_ref().unwrap().editor.clone();
    editor.update(cx, |e, cx| e.set_value(text.to_string(), window, cx));
}

fn news(page: &ThreadPage) -> bool {
    page.files.as_ref().unwrap().news
}

fn sent(store: &Store) -> Vec<Edit> {
    let read = |e: store::OutboxEntry| match serde_json::from_str(&e.action).unwrap() {
        sync::Action::Edit { edit, .. } => edit,
        _ => panic!("only edits"),
    };
    store.outbox(None).unwrap().into_iter().map(read).collect()
}

#[gpui_kit::test]
fn a_push_leaves_the_field_on_its_line_until_refresh(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open_page(dir.path(), cx);
    write_on_25(window, "Why 250?", cx);
    push_pull(window, cx);
    push_files(window, ENGINE, cx);

    window
        .update(cx, |page, window, cx| {
            assert!(news(page));
            assert_eq!(page.shown_commit(), HEAD);
            assert_eq!(page.files.as_ref().unwrap().files.len(), 3);
            let Some(Writing { on: Target::Lines(lines), .. }) = &page.writing else { panic!("still writing") };
            assert_eq!(page.line_comment(*lines, "x".into()).unwrap().line, 25);
            page.show_pushed(window, cx);
        })
        .unwrap();
    cx.run_until_parked();

    window
        .update(cx, |page, window, cx| {
            assert!(!news(page) && page.writing.is_none());
            assert_eq!(page.shown_commit(), PUSHED);
            let files = page.files.as_ref().unwrap();
            assert_eq!(files.files.len(), 1);
            let draft = &files.drafts[0];
            assert_eq!((draft.commit.as_str(), draft.at.line, draft.at.body.as_str()), (HEAD, 25, "Why 250?"));
            // Line 25 of the new files is another one, so the comment stands after all lines.
            let at = files.rows.iter().position(|r| *r == FileRow::Draft(0)).unwrap();
            assert!(files.rows[at..].iter().all(|r| !matches!(r, FileRow::Line(..))));
            page.toggle_review(window, cx);
            page.submit_review(window, cx);
            let sent = sent(&crate::hub(cx).read(cx).store);
            let [Edit::Review { verdict, commit, comments, .. }] = &sent[..] else { panic!("one review: {sent:?}") };
            assert_eq!((*verdict, commit.as_str(), comments[0].line), (Verdict::Comment, HEAD, 25));
        })
        .unwrap();
}

#[gpui_kit::test]
fn files_that_come_before_their_pull_request_wait_too(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open_page(dir.path(), cx);
    write_on_25(window, "Why 250?", cx);
    push_files(window, ENGINE, cx);
    window
        .update(cx, |page, window, cx| {
            assert!(news(page));
            page.finish_line_comment(true, window, cx);
            let sent = sent(&crate::hub(cx).read(cx).store);
            let [Edit::Review { commit, comments, .. }] = &sent[..] else { panic!("one review: {sent:?}") };
            assert_eq!((commit.as_str(), comments[0].line), (HEAD, 25));
        })
        .unwrap();
}

#[gpui_kit::test]
fn a_waiting_comment_shows_even_without_its_file(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open_page(dir.path(), cx);
    write_on_25(window, "Why 250?", cx);
    window
        .update(cx, |page, window, cx| {
            let hub = crate::hub(cx).clone();
            hub.update(cx, |hub, _| hub.settings.reviews.keep_drafts_local = true);
            page.finish_line_comment(false, window, cx);
            let files = page.files.as_ref().unwrap();
            // Right under its line, after what a check says about it.
            let at = files.rows.iter().position(|r| *r == FileRow::Draft(0)).unwrap();
            assert_eq!(files.rows[at - 2..at], [FileRow::Line(0, row_of(page, 25)), FileRow::Note(0, 0)]);
        })
        .unwrap();
    // Nobody scrolled or writes, so what was pushed shows at once.
    push_pull(window, cx);
    push_files(window, "src/other.rs", cx);
    window
        .update(cx, |page, _, _| {
            assert!(!news(page));
            assert_eq!(page.shown_commit(), PUSHED);
            let files = page.files.as_ref().unwrap();
            assert_eq!(files.files[0].info.filename, "src/other.rs");
            assert_eq!(files.drafts[0].commit, HEAD);
            assert_eq!(files.rows.last(), Some(&FileRow::Draft(0)));
        })
        .unwrap();
}

#[gpui_kit::test]
fn conversations_keep_their_lines_while_older_files_show(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open_page(dir.path(), cx);
    let comment = |line: u32| {
        json!([{
            "id": 601, "user": {"login": "ada", "avatar_url": ""}, "body": "Too high", "path": ENGINE,
            "line": line, "original_line": 25, "side": "RIGHT", "diff_hunk": ENGINE_PATCH,
            "commit_id": HEAD, "original_commit_id": HEAD, "subject_type": "line",
            "created_at": "2026-12-20T00:00:00Z", "updated_at": "2026-12-20T00:00:00Z",
        }])
    };
    let before = |page: &ThreadPage| {
        let rows = &page.files.as_ref().unwrap().rows;
        let at = rows.iter().position(|r| *r == FileRow::Thread(Row::ThreadHead(0))).unwrap();
        rows[at - 1]
    };
    save(window, wants::review_comments(REPO, NUMBER), &comment(25), cx);
    cx.run_until_parked();
    write_on_25(window, "x", cx);
    push_pull(window, cx);
    // GitHub's place in the pushed files.
    save(window, wants::review_comments(REPO, NUMBER), &comment(28), cx);
    cx.run_until_parked();
    window
        .update(cx, |page, window, cx| {
            assert!(news(page));
            // The field comes first, both are under line 25.
            let rows = &page.files.as_ref().unwrap().rows;
            let field = rows.iter().position(|r| *r == FileRow::Write).unwrap();
            assert_eq!(rows[field - 1], FileRow::Line(0, row_of(page, 25)));
            assert_eq!(before(page), FileRow::Write);
            page.finish_writing(false, window, cx);
        })
        .unwrap();
    push_files(window, ENGINE, cx);
    window.update(cx, |page, window, cx| page.show_pushed(window, cx)).unwrap();
    cx.run_until_parked();
    window.update(cx, |page, _, _| assert_eq!(before(page), FileRow::Line(0, row_of(page, 28)))).unwrap();
}

#[gpui_kit::test]
fn a_comment_on_a_file_follows_the_file(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let window = open_page(dir.path(), cx);
    window
        .update(cx, |page, window, cx| {
            page.comment_on_file(2, window, cx);
            type_text(page, "Split this file", window, cx);
            let rows = &page.files.as_ref().unwrap().rows;
            let head = rows.iter().position(|r| *r == FileRow::Head(2)).unwrap();
            assert_eq!(rows[head + 1], FileRow::Write);
        })
        .unwrap();
    // It was the third file, and is the only one now.
    push_pull(window, cx);
    push_files(window, "src/format.rs", cx);
    window
        .update(cx, |page, window, cx| {
            if news(page) {
                page.show_pushed(window, cx);
            }
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(cx, |page, window, cx| {
            page.finish_line_comment(true, window, cx);
            let sent = sent(&crate::hub(cx).read(cx).store);
            let [Edit::FileComment { path, commit, body }] = &sent[..] else { panic!("one comment: {sent:?}") };
            assert_eq!((path.as_str(), commit.as_str(), body.as_str()), ("src/format.rs", PUSHED, "Split this file"));
            assert!(page.writing.is_none());
        })
        .unwrap();
}
