//! Sync tests for stacked pull requests, async merges, 409 uuid following, restarts, and 5xx/4xx fallback.

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    models::User,
    vault::{MemoryVault, Vault},
};
use serde_json::{Value, json};
use store::{OutboxState, Store};
use sync::{
    Action, Config, Edit, Engine,
    stacks::{MergeTrack, MergeTrackStatus, StackChange, save_merge_track},
};
use testkit::FakeGitHub;

fn tokens(access: &str) -> Tokens {
    Tokens { access: access.into(), refresh: None, expires_at: Some(now() + 9999), scopes: String::new() }
}

#[track_caller]
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(5), "waited too long for: {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn setup() -> (FakeGitHub, tempfile::TempDir, Arc<Store>, Arc<Engine>) {
    let github = FakeGitHub::start();
    github.on_graphql("issueOrPullRequest", json!({ "data": {} }));
    let access = github.add_user(1, "ana");
    github.set("/notifications", json!([]));
    let vault = Arc::new(MemoryVault::default());
    vault.save(1, &tokens(&access)).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
    store.save_account(&User { id: 1, login: "ana".into(), ..Default::default() }).unwrap();
    let mut config = Config::new(dir.path().into());
    config.web = github.url();
    config.api = github.url();
    config.poll_every = Duration::from_millis(40);
    let engine = Arc::new(Engine::start(store.clone(), vault, config));
    (github, dir, store, engine)
}

#[test]
fn stack_add_and_unstack_handle_200_and_204() {
    let (github, _dir, store, engine) = setup();
    github.on_write("POST", "/repos/o/r/stacks/1/add", 200, json!({ "number": 1 }));
    github.on_write("POST", "/repos/o/r/stacks/1/unstack", 200, json!({ "number": 1, "pull_requests": [] }));
    github.on_write("POST", "/repos/o/r/stacks/2/unstack", 204, json!({}));

    engine
        .act(1, Action::Stack { repo: "o/r".into(), change: StackChange::Add { stack: 1, pull_requests: vec![54] } })
        .unwrap();
    engine
        .act(
            1,
            Action::Stack {
                repo: "o/r".into(),
                change: StackChange::Unstack { stack: 1, pull_requests: vec![51, 52, 53] },
            },
        )
        .unwrap();
    engine
        .act(
            1,
            Action::Stack { repo: "o/r".into(), change: StackChange::Unstack { stack: 2, pull_requests: vec![60] } },
        )
        .unwrap();
    until("stack changes leave outbox", || store.outbox(None).unwrap().is_empty());

    let adds: Vec<_> =
        github.requests().into_iter().filter(|r| r.method == "POST" && r.path == "/repos/o/r/stacks/1/add").collect();
    assert_eq!(adds.len(), 1);
    assert_eq!(serde_json::from_str::<Value>(&adds[0].body).unwrap(), json!({ "pull_requests": [54] }));
    assert_eq!(
        github.requests().iter().filter(|r| r.method == "POST" && r.path == "/repos/o/r/stacks/1/unstack").count(),
        1
    );
    assert_eq!(
        github.requests().iter().filter(|r| r.method == "POST" && r.path == "/repos/o/r/stacks/2/unstack").count(),
        1
    );
    drop(engine);
}

#[test]
fn merge_async_pending_to_merged_on_demo_stack() {
    let github = FakeGitHub::start();
    testkit::demo::install(&github);
    let vault = Arc::new(MemoryVault::default());
    vault.save(1, &tokens("demo-1")).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
    store.save_account(&User { id: 1, login: "mona-dev".into(), ..Default::default() }).unwrap();
    let mut config = Config::new(dir.path().into());
    config.web = github.url();
    config.api = github.url();
    config.poll_every = Duration::from_millis(40);
    let engine = Arc::new(Engine::start(store.clone(), vault, config));

    let edit = Edit::MergeAsync {
        method: "squash".into(),
        action: "default".into(),
        title: "Merge stack".into(),
        message: String::new(),
        sha: "5353535353535353535353535353535353535353".into(),
        below: vec![51, 52],
        bypass: false,
    };
    engine.act(1, Action::edit("acme/rocket", 53, edit)).unwrap();
    until("async merge finishes merged", || {
        MergeTrack::load(&store, 1, "acme/rocket", 53).is_some_and(|t| t.status == MergeTrackStatus::Merged)
    });

    let starts = github
        .requests()
        .iter()
        .filter(|r| r.method == "PUT" && r.path == "/repos/acme/rocket/pulls/53/merge-async")
        .count();
    let usual =
        github.requests().iter().filter(|r| r.method == "PUT" && r.path == "/repos/acme/rocket/pulls/53/merge").count();
    assert_eq!(starts, 1);
    assert_eq!(usual, 0);
    drop(engine);
}

#[test]
fn merge_async_pending_to_failed_records_github_sentence() {
    let (github, _dir, store, engine) = setup();
    github.on_write(
        "PUT",
        "/repos/o/r/pulls/53/merge-async",
        202,
        json!({ "status": "pending", "details": { "uuid": "u-fail", "message": "Working" } }),
    );
    github.set(
        "/repos/o/r/pulls/53/merge-async/u-fail",
        json!({ "status": "failed", "details": { "uuid": "u-fail", "message": "Required status check failed" } }),
    );

    let edit = Edit::MergeAsync {
        method: "merge".into(),
        action: "default".into(),
        title: "Merge".into(),
        message: String::new(),
        sha: "aaa".into(),
        below: vec![51, 52],
        bypass: false,
    };
    engine.act(1, Action::edit("o/r", 53, edit)).unwrap();
    until("async merge finishes failed", || {
        MergeTrack::load(&store, 1, "o/r", 53).is_some_and(|t| t.status == MergeTrackStatus::Failed)
    });
    let track = MergeTrack::load(&store, 1, "o/r", 53).unwrap();
    assert_eq!(track.message, "Required status check failed");
    drop(engine);
}

#[test]
fn merge_async_409_follows_existing_uuid() {
    let (github, _dir, store, engine) = setup();
    github.on_write(
        "PUT",
        "/repos/o/r/pulls/53/merge-async",
        409,
        json!({ "status": "pending", "details": { "uuid": "existing-99", "message": "Already pending" } }),
    );
    github.set(
        "/repos/o/r/pulls/53/merge-async/existing-99",
        json!({ "status": "merged", "details": { "uuid": "existing-99", "message": "Done" } }),
    );

    let edit = Edit::MergeAsync {
        method: "merge".into(),
        action: "default".into(),
        title: "Merge".into(),
        message: String::new(),
        sha: "aaa".into(),
        below: vec![],
        bypass: false,
    };
    engine.act(1, Action::edit("o/r", 53, edit)).unwrap();
    until("followed existing uuid to merged", || {
        MergeTrack::load(&store, 1, "o/r", 53).is_some_and(|t| t.status == MergeTrackStatus::Merged)
    });
    assert_eq!(
        github
            .requests()
            .iter()
            .filter(|r| r.method == "GET" && r.path == "/repos/o/r/pulls/53/merge-async/existing-99")
            .count(),
        1
    );
    drop(engine);
}

#[test]
fn restart_keeps_following_persisted_pending_merge() {
    let github = FakeGitHub::start();
    github.on_graphql("issueOrPullRequest", json!({ "data": {} }));
    let access = github.add_user(1, "ana");
    github.set("/notifications", json!([]));
    github.set(
        "/repos/o/r/pulls/53/merge-async/saved-uuid",
        json!({ "status": "merged", "details": { "uuid": "saved-uuid", "message": "Merged" } }),
    );
    let vault = Arc::new(MemoryVault::default());
    vault.save(1, &tokens(&access)).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
    store.save_account(&User { id: 1, login: "ana".into(), ..Default::default() }).unwrap();

    // Persist a pending track before the engine even starts (simulating app restart).
    save_merge_track(
        &store,
        1,
        &MergeTrack {
            repo: "o/r".into(),
            number: 53,
            uuid: "saved-uuid".into(),
            status: MergeTrackStatus::Pending,
            message: String::new(),
            below: vec![51, 52],
            started_at: store::now(),
        },
    );

    let mut config = Config::new(dir.path().into());
    config.web = github.url();
    config.api = github.url();
    config.poll_every = Duration::from_millis(40);
    let engine = Arc::new(Engine::start(store.clone(), vault, config));

    until("restarted engine finishes persisted merge", || {
        MergeTrack::load(&store, 1, "o/r", 53).is_some_and(|t| t.status == MergeTrackStatus::Merged)
    });
    drop(engine);
}

#[test]
fn usual_merge_5xx_then_still_open_falls_back_once_to_merge_async() {
    let (github, _dir, store, engine) = setup();
    github.on_write("PUT", "/repos/o/r/pulls/7/merge", 502, json!({ "message": "Bad Gateway" }));
    github.set("/repos/o/r/pulls/7", json!({ "number": 7, "state": "open", "merged": false }));
    github.on_write(
        "PUT",
        "/repos/o/r/pulls/7/merge-async",
        202,
        json!({ "status": "pending", "details": { "uuid": "fb-1", "message": "Queued" } }),
    );
    github.set(
        "/repos/o/r/pulls/7/merge-async/fb-1",
        json!({ "status": "merged", "details": { "uuid": "fb-1", "message": "Merged" } }),
    );

    let edit = Edit::Merge {
        method: "squash".into(),
        title: "Fix".into(),
        message: "Body".into(),
        sha: "abc".into(),
        bypass: false,
    };
    engine.act(1, Action::edit("o/r", 7, edit)).unwrap();
    until("fallback merge-async completes", || {
        store.outbox(None).unwrap().is_empty()
            && MergeTrack::load(&store, 1, "o/r", 7).is_some_and(|t| t.status == MergeTrackStatus::Merged)
    });

    assert_eq!(
        github.requests().iter().filter(|r| r.method == "PUT" && r.path == "/repos/o/r/pulls/7/merge").count(),
        1
    );
    let async_puts: Vec<_> = github
        .requests()
        .into_iter()
        .filter(|r| r.method == "PUT" && r.path == "/repos/o/r/pulls/7/merge-async")
        .collect();
    assert_eq!(async_puts.len(), 1);
    let body: Value = serde_json::from_str(&async_puts[0].body).unwrap();
    assert_eq!(body["sha"], "abc");
    assert_eq!(body["merge_method"], "squash");
    drop(engine);
}

#[test]
fn usual_merge_5xx_then_already_merged_does_not_call_merge_async() {
    let (github, _dir, store, engine) = setup();
    github.on_write("PUT", "/repos/o/r/pulls/7/merge", 503, json!({ "message": "Service Unavailable" }));
    github.set("/repos/o/r/pulls/7", json!({ "number": 7, "state": "closed", "merged": true }));

    let edit = Edit::Merge {
        method: "merge".into(),
        title: "Fix".into(),
        message: String::new(),
        sha: "abc".into(),
        bypass: false,
    };
    engine.act(1, Action::edit("o/r", 7, edit)).unwrap();
    until("outbox cleared after confirming merged", || store.outbox(None).unwrap().is_empty());

    assert_eq!(
        github.requests().iter().filter(|r| r.method == "PUT" && r.path == "/repos/o/r/pulls/7/merge").count(),
        1
    );
    assert_eq!(
        github.requests().iter().filter(|r| r.method == "PUT" && r.path == "/repos/o/r/pulls/7/merge-async").count(),
        0
    );
    drop(engine);
}

#[test]
fn usual_merge_5xx_then_closed_without_merging_fails_clearly() {
    let (github, _dir, store, engine) = setup();
    github.on_write("PUT", "/repos/o/r/pulls/7/merge", 502, json!({ "message": "Bad Gateway" }));
    github.set("/repos/o/r/pulls/7", json!({ "number": 7, "state": "closed", "merged": false, "merged_at": null }));

    let edit = Edit::Merge {
        method: "merge".into(),
        title: "Fix".into(),
        message: String::new(),
        sha: "abc".into(),
        bypass: false,
    };
    engine.act(1, Action::edit("o/r", 7, edit)).unwrap();
    until("closed-without-merging fails", || {
        store.outbox(None).unwrap().first().is_some_and(|e| e.state == OutboxState::Failed)
    });

    let err = store.outbox(None).unwrap()[0].error.clone().unwrap_or_default();
    assert!(err.contains("closed") && err.contains("not merged"), "unexpected error: {err}");
    assert_eq!(
        github.requests().iter().filter(|r| r.method == "PUT" && r.path == "/repos/o/r/pulls/7/merge-async").count(),
        0
    );
    drop(engine);
}

#[test]
fn bypass_rules_reaches_merge_async_and_ordinary_fallback() {
    let (github, _dir, store, engine) = setup();
    github.on_write(
        "PUT",
        "/repos/o/r/pulls/53/merge-async",
        200,
        json!({ "status": "merged", "details": { "message": "Merged" } }),
    );
    let stacked = Edit::MergeAsync {
        method: "squash".into(),
        action: "default".into(),
        title: "Merge".into(),
        message: String::new(),
        sha: "aaa".into(),
        below: vec![51, 52],
        bypass: true,
    };
    engine.act(1, Action::edit("o/r", 53, stacked)).unwrap();
    until("stacked bypass merge lands", || store.outbox(None).unwrap().is_empty());
    let req = github
        .requests()
        .into_iter()
        .find(|r| r.method == "PUT" && r.path == "/repos/o/r/pulls/53/merge-async")
        .unwrap();
    assert_eq!(serde_json::from_str::<Value>(&req.body).unwrap()["bypass_rules"], json!(true));

    // Ordinary merge with bypass: never sent in PUT /merge, passed on in 5xx fallback to merge-async.
    github.on_write("PUT", "/repos/o/r/pulls/8/merge", 502, json!({ "message": "Bad Gateway" }));
    github.set("/repos/o/r/pulls/8", json!({ "number": 8, "state": "open", "merged": false }));
    github.on_write(
        "PUT",
        "/repos/o/r/pulls/8/merge-async",
        200,
        json!({ "status": "merged", "details": { "message": "Merged" } }),
    );
    let ordinary = Edit::Merge {
        method: "squash".into(),
        title: "Fix".into(),
        message: String::new(),
        sha: "bbb".into(),
        bypass: true,
    };
    engine.act(1, Action::edit("o/r", 8, ordinary)).unwrap();
    until("ordinary bypass fallback lands", || store.outbox(None).unwrap().is_empty());
    let usual =
        github.requests().into_iter().find(|r| r.method == "PUT" && r.path == "/repos/o/r/pulls/8/merge").unwrap();
    assert!(serde_json::from_str::<Value>(&usual.body).unwrap().get("bypass_rules").is_none());
    let fallback = github
        .requests()
        .into_iter()
        .find(|r| r.method == "PUT" && r.path == "/repos/o/r/pulls/8/merge-async")
        .unwrap();
    assert_eq!(serde_json::from_str::<Value>(&fallback.body).unwrap()["bypass_rules"], json!(true));
    drop(engine);
}

#[test]
fn merge_async_enqueued_clears_track() {
    let (github, _dir, store, engine) = setup();
    github.on_write(
        "PUT",
        "/repos/o/r/pulls/53/merge-async",
        202,
        json!({ "status": "pending", "details": { "uuid": "u-q", "message": "Working" } }),
    );
    github.set(
        "/repos/o/r/pulls/53/merge-async/u-q",
        json!({ "status": "enqueued", "details": { "uuid": "u-q", "message": "Queued" } }),
    );
    let edit = Edit::MergeAsync {
        method: "merge".into(),
        action: "merge_queue".into(),
        title: "Merge".into(),
        message: String::new(),
        sha: "aaa".into(),
        below: vec![],
        bypass: false,
    };
    engine.act(1, Action::edit("o/r", 53, edit)).unwrap();
    until("enqueued polled and track cleared", || {
        github.requests().iter().any(|r| r.method == "GET" && r.path == "/repos/o/r/pulls/53/merge-async/u-q")
            && MergeTrack::load(&store, 1, "o/r", 53).is_none()
    });
    drop(engine);
}

#[test]
fn merge_async_pending_without_uuid_fails_with_clear_message() {
    let (github, _dir, store, engine) = setup();
    github.on_write(
        "PUT",
        "/repos/o/r/pulls/53/merge-async",
        202,
        json!({ "status": "pending", "details": { "message": "Working" } }),
    );
    github.set("/repos/o/r/pulls/53", json!({ "number": 53, "state": "open", "merged": false }));

    let edit = Edit::MergeAsync {
        method: "merge".into(),
        action: "default".into(),
        title: "Merge".into(),
        message: String::new(),
        sha: "aaa".into(),
        below: vec![],
        bypass: false,
    };
    engine.act(1, Action::edit("o/r", 53, edit)).unwrap();
    until("missing-uuid merge fails", || {
        store.outbox(None).unwrap().first().is_some_and(|e| e.state == OutboxState::Failed)
    });
    let err = store.outbox(None).unwrap()[0].error.clone().unwrap_or_default();
    assert!(
        err.contains("GitHub took the merge, but gave no way to follow it. Reload to see what happened."),
        "unexpected error: {err}"
    );
    drop(engine);
}

#[test]
fn usual_merge_4xx_refusal_never_calls_merge_async() {
    let (github, _dir, store, engine) = setup();
    github.on_write("PUT", "/repos/o/r/pulls/7/merge", 405, json!({ "message": "Pull request is not mergeable" }));

    let edit = Edit::Merge {
        method: "merge".into(),
        title: "Fix".into(),
        message: String::new(),
        sha: "abc".into(),
        bypass: false,
    };
    engine.act(1, Action::edit("o/r", 7, edit)).unwrap();
    until("4xx merge fails", || store.outbox(None).unwrap().first().is_some_and(|e| e.state == OutboxState::Failed));

    assert_eq!(
        github.requests().iter().filter(|r| r.method == "PUT" && r.path == "/repos/o/r/pulls/7/merge").count(),
        1
    );
    assert_eq!(
        github.requests().iter().filter(|r| r.method == "PUT" && r.path == "/repos/o/r/pulls/7/merge-async").count(),
        0
    );
    drop(engine);
}

#[test]
fn waiting_for_a_merge_pauses_between_questions() {
    let (github, _dir, _store, engine) = setup();
    let pending = json!({ "status": "pending", "details": { "message": "Working", "uuid": "u-9" } });
    github.on_write("PUT", "/repos/o/r/pulls/7/merge-async", 202, pending.clone());
    github.set("/repos/o/r/pulls/7/merge-async/u-9", pending);
    let edit = Edit::MergeAsync {
        method: "squash".into(),
        action: "default".into(),
        title: "T".into(),
        message: "M".into(),
        sha: "abc".into(),
        below: vec![],
        bypass: false,
    };
    engine.act(1, Action::edit("o/r", 7, edit)).unwrap();
    let asked = || github.requests().iter().filter(|r| r.path.ends_with("/merge-async/u-9")).count();
    until("the first question", || asked() > 0);
    std::thread::sleep(Duration::from_millis(1500));
    assert!(asked() <= 60, "asked {} times", asked());
    drop(engine);
}

#[test]
fn new_pull_queues_the_stack_only_after_its_number_arrives() {
    for (stack, path, expected) in
        [(None, "/repos/o/r/stacks", json!([12, 13])), (Some(4), "/repos/o/r/stacks/4/add", json!([13]))]
    {
        let (github, _dir, store, engine) = setup();
        github.on_write("POST", "/repos/o/r/pulls", 201, json!({"number":13}));
        github.on_write("POST", path, 201, json!({"number":4}));
        engine
            .act(
                1,
                Action::CreatePull {
                    repo: "o/r".into(),
                    base: "middle".into(),
                    head: "top".into(),
                    title: "New layer".into(),
                    body: String::new(),
                    reviewers: vec![],
                    projects: vec![],
                    draft: false,
                    on_top: Some((12, stack)),
                },
            )
            .unwrap();
        until("pull and stack sent", || store.outbox(Some(1)).unwrap().is_empty());
        let posts: Vec<_> = github
            .requests()
            .into_iter()
            .filter(|r| r.method == "POST" && (r.path == path || r.path == "/repos/o/r/pulls"))
            .collect();
        assert_eq!(posts.len(), 2);
        assert_eq!(posts[0].path, "/repos/o/r/pulls");
        assert_eq!(posts[1].path, path);
        assert_eq!(serde_json::from_str::<Value>(&posts[1].body).unwrap()["pull_requests"], expected);
    }
}
