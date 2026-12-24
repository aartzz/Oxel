//! Window tests for finished reviews: verdicts, dismissals, sidebar data, and pending ranges.

use core::prelude::v1::test;
use std::sync::Arc;

use gpui_kit::*;
use serde_json::{Value, json};
use sync::{Edit, wants};

use super::{
    ThreadPage,
    model::{Entry, Note, Piece},
};
use crate::route::PullTab as Tab;

const ACCOUNT: u64 = 1;
const REPO: &str = "acme/rocket";
const NUMBER: u64 = 42;
const HEAD: &str = "4200000000000000000000000000000000000001";
const BASE: &str = "4200000000000000000000000000000000000000";

fn open_conversation(
    dir: &std::path::Path,
    timeline: Value,
    extra: Value,
    cx: &mut TestAppContext,
) -> WindowHandle<ThreadPage> {
    let store = Arc::new(store::Store::open(&dir.join("oxel.db")).unwrap());
    let me: github::models::User =
        serde_json::from_value(json!({"id": ACCOUNT, "login": "mona-dev", "avatar_url": ""})).unwrap();
    store.save_account(&me).unwrap();
    let save = |want: sync::Want, body: &Value| {
        store.save_page(ACCOUNT, &want.key(), &body.to_string(), None, None).unwrap();
    };
    save(
        wants::pull(REPO, NUMBER),
        &json!({
            "number": NUMBER,
            "title": "Stream thruster telemetry",
            "state": "open",
            "user": {"id": 2, "login": "ada", "avatar_url": ""},
            "head": {"ref": "feat/telemetry", "sha": HEAD},
            "base": {"ref": "main", "sha": BASE},
        }),
    );
    save(wants::timeline(REPO, NUMBER), &timeline);
    save(wants::pull_extra(REPO, NUMBER), &json!({"repository": {"viewerPermission": "WRITE", "pullRequest": extra}}));

    crate::code::testing::start(store, dir, cx);
    let window =
        cx.add_window(|window, cx| ThreadPage::new(ACCOUNT, REPO.into(), NUMBER, Some(Tab::Conversation), window, cx));
    cx.run_until_parked();
    window
}

fn note_text(note: &Note) -> String {
    note.text
        .iter()
        .map(|p| match p {
            Piece::Text(s) | Piece::Strong(s) | Piece::Struck(s) | Piece::Link { text: s, .. } => s.as_str(),
            Piece::Label(l) => l.name.as_str(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[gpui_kit::test]
fn review_notes_carry_verdict_and_dismissal_names_reviewer_and_reason(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let timeline = json!([
        {
            "event": "reviewed", "id": 900,
            "user": {"id": 3, "login": "linus-k", "avatar_url": ""},
            "state": "changes_requested", "body": "Needs clamp", "submitted_at": "2026-12-20T00:00:00Z"
        },
        {
            "event": "reviewed", "id": 901,
            "user": {"id": 2, "login": "ada", "avatar_url": ""},
            "state": "dismissed", "body": "", "submitted_at": "2026-12-20T01:00:00Z"
        },
        {
            "event": "reviewed", "id": 902,
            "user": {"id": 4, "login": "priya-ops", "avatar_url": ""},
            "state": "commented", "body": "Just a note", "submitted_at": "2026-12-20T02:00:00Z"
        },
        {
            "event": "review_dismissed", "id": 903,
            "actor": {"id": 1, "login": "mona-dev", "avatar_url": ""},
            "created_at": "2026-12-20T03:00:00Z",
            "dismissed_review": {"state": "changes_requested", "review_id": 900, "dismissal_message": "Stale after rebase"}
        }
    ]);
    let window = open_conversation(dir.path(), timeline, json!({"id": "PR_42"}), cx);

    window
        .update(cx, |page, _, _| {
            let notes: Vec<&Note> = page
                .model
                .entries
                .iter()
                .filter_map(|e| match e {
                    Entry::Note(n) => Some(n),
                    _ => None,
                })
                .collect();
            assert_eq!(notes.len(), 4);
            assert_eq!(notes[0].verdict, Some(900));
            assert_eq!(notes[1].verdict, None);
            assert_eq!(notes[2].verdict, None);
            let dismissed = note_text(notes[3]);
            assert!(dismissed.contains("linus-k"), "{dismissed}");
            assert!(dismissed.contains("Stale after rebase"), "{dismissed}");
        })
        .unwrap();
}

#[gpui_kit::test]
fn waiting_dismiss_edit_shows_review_note_as_dismissed_at_once(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let timeline = json!([
        {
            "event": "reviewed", "id": 900,
            "user": {"id": 3, "login": "linus-k", "avatar_url": ""},
            "state": "changes_requested", "body": "Needs clamp", "submitted_at": "2026-12-20T00:00:00Z"
        }
    ]);
    let extra = json!({
        "id": "PR_42",
        "reviewDecision": "CHANGES_REQUESTED",
        "latestReviews": {"nodes": [{"databaseId": 900, "state": "CHANGES_REQUESTED", "author": {"login": "linus-k", "avatarUrl": ""}}]},
        "latestOpinionatedReviews": {"nodes": [{"databaseId": 900, "state": "CHANGES_REQUESTED", "author": {"login": "linus-k", "avatarUrl": ""}}]}
    });
    let window = open_conversation(dir.path(), timeline, extra, cx);

    window
        .update(cx, |page, _, cx| {
            page.act(Edit::Dismiss { review: 900, message: "Addressed".into() }, cx);
        })
        .unwrap();
    cx.run_until_parked();

    window
        .update(cx, |page, _, _| {
            let notes: Vec<&Note> = page
                .model
                .entries
                .iter()
                .filter_map(|e| match e {
                    Entry::Note(n) => Some(n),
                    _ => None,
                })
                .collect();
            assert_eq!(notes.len(), 1);
            assert_eq!(notes[0].verdict, None);
            assert!(note_text(notes[0]).contains("dismissed"), "{}", note_text(notes[0]));

            let pr = page.model.extra.pull_request.as_ref().unwrap();
            assert_eq!(pr.review_decision.as_deref(), Some("REVIEW_REQUIRED"));
            assert_eq!(pr.latest_reviews.iter().next().unwrap().state, "DISMISSED");
            assert_eq!(pr.latest_opinionated_reviews.iter().next().unwrap().state, "DISMISSED");
        })
        .unwrap();
}

#[gpui_kit::test]
fn sidebar_data_keeps_opinionated_approval_when_followed_by_comment(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let extra = json!({
        "id": "PR_42",
        "reviewDecision": "APPROVED",
        "latestReviews": {"nodes": [{"databaseId": 910, "state": "COMMENTED", "author": {"login": "linus-k", "avatarUrl": ""}}]},
        "latestOpinionatedReviews": {"nodes": [{"databaseId": 901, "state": "APPROVED", "author": {"login": "linus-k", "avatarUrl": ""}}]}
    });
    let window = open_conversation(dir.path(), json!([]), extra, cx);

    window
        .update(cx, |page, _, _| {
            let pr = page.model.extra.pull_request.as_ref().unwrap();
            assert_eq!(pr.latest_reviews.iter().next().unwrap().state, "COMMENTED");
            assert_eq!(pr.latest_opinionated_reviews.iter().next().unwrap().state, "APPROVED");
        })
        .unwrap();
}

#[gpui_kit::test]
fn pending_multiline_comment_keeps_start_and_end_lines(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let extra = json!({
        "id": "PR_42",
        "pending": {"nodes": [{"id": "PRR_1", "comments": {"totalCount": 1, "nodes": [{
            "id": "PRRC_1", "databaseId": 1, "body": "Simplify this range",
            "path": "src/engine.rs", "startLine": 22, "line": 25, "originalLine": 25,
            "side": "RIGHT", "originalCommit": {"oid": HEAD}
        }]}}]}
    });
    let window = open_conversation(dir.path(), json!([]), extra, cx);

    window
        .update(cx, |page, _, _| {
            assert_eq!(page.model.pending.len(), 1);
            let pending = &page.model.pending[0];
            assert_eq!(pending.path, "src/engine.rs");
            assert_eq!(pending.start, Some(22));
            assert_eq!(pending.line, Some(25));
        })
        .unwrap();
}
