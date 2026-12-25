//! Dismissing, editing, and batch-applying suggestions on finished reviews against the demo server.

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    graph::PullExtraAnswer,
    models::{PullRequest, ReviewComment, TimelineEvent, User},
    vault::{MemoryVault, Vault},
};
use serde_json::Value;
use store::{OutboxState, Store};
use sync::{Action, Config, Edit, Engine, Priority, Remark, Suggestion, wants};
use testkit::FakeGitHub;

const REPO: &str = "acme/rocket";

struct World {
    /// First, so it is dropped before the server it still asks things.
    engine: Engine,
    github: FakeGitHub,
    store: Arc<Store>,
    _dir: tempfile::TempDir,
}

impl World {
    fn new() -> Self {
        let github = testkit::demo::start_on(0);
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(MemoryVault::default());
        let tokens =
            Tokens { access: "demo-1".into(), refresh: None, expires_at: Some(now() + 9999), scopes: String::new() };
        vault.save(1, &tokens).unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "mona-dev".into(), ..Default::default() }).unwrap();
        let mut config = Config::new(dir.path().into());
        config.web = github.url();
        config.api = github.url();
        config.poll_every = Duration::from_millis(50);
        let engine = Engine::start(store.clone(), vault, config);
        Self { github, store, engine, _dir: dir }
    }

    fn load(&self, want: &sync::Want) {
        self.engine.want(1, want.clone(), Priority::Now, 0);
        until("loaded", || self.store.page(1, &want.key()).unwrap().is_some());
    }

    fn act(&self, edit: Edit) {
        self.engine.act(1, Action::edit(REPO, 42, edit)).unwrap();
        until("sent", || self.store.outbox(None).unwrap().iter().all(|e| e.state == OutboxState::Failed));
    }

    fn timeline(&self) -> Vec<TimelineEvent> {
        self.store.list(1, &wants::timeline(REPO, 42).key()).unwrap().unwrap()
    }

    fn extra(&self) -> github::graph::PullExtra {
        let ans: PullExtraAnswer = self.store.page_as(1, &wants::pull_extra(REPO, 42).key()).unwrap().unwrap();
        ans.repository.unwrap().pull_request.unwrap()
    }

    fn raw_engine(&self) -> String {
        ureq::get(format!("{}/repos/{REPO}/contents/src/engine.rs", self.github.url()))
            .header("Authorization", "Bearer demo-1")
            .header("Accept", "application/vnd.github.raw+json")
            .call()
            .unwrap()
            .body_mut()
            .read_to_string()
            .unwrap()
    }

    fn suggestion_1005(&self) -> Suggestion {
        let lines = wants::review_comments(REPO, 42);
        self.load(&lines);
        let comments: Vec<ReviewComment> = self.store.list(1, &lines.key()).unwrap().unwrap();
        let comment = comments.iter().find(|c| c.id == 1005).unwrap();
        let text = sync::suggest::suggestions(&comment.body).remove(0);
        let line = comment.line.unwrap() as u32;
        Suggestion {
            comment: comment.id,
            thread: None,
            repo: REPO.into(),
            branch: "feat/streaming-thruster".into(),
            path: comment.path.clone(),
            commit: comment.commit_id.clone(),
            from: line,
            to: line,
            text,
            message: "Apply suggestion from @linus-k\n\nCo-authored-by: Linus K <linus@example.invalid>".into(),
        }
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(20), "waited too long: {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn dismissing_shows_at_once_and_sends_when_online() {
    let world = World::new();
    world.load(&wants::timeline(REPO, 42));
    world.load(&wants::pull_extra(REPO, 42));

    world.github.set_offline(true);
    world.engine.act(1, Action::edit(REPO, 42, Edit::Dismiss { review: 900, message: "Addressed".into() })).unwrap();

    let r900 = world.timeline().into_iter().find(|e| e.event == "reviewed" && e.id == Some(900)).unwrap();
    assert_eq!(r900.state.as_deref(), Some("dismissed"));
    let extra = world.extra();
    assert_eq!(extra.review_decision.as_deref(), Some("REVIEW_REQUIRED"));
    assert_eq!(extra.latest_reviews.iter().find(|r| r.database_id == Some(900)).unwrap().state, "DISMISSED");
    assert_eq!(
        extra.latest_opinionated_reviews.iter().find(|r| r.database_id == Some(900)).unwrap().state,
        "DISMISSED"
    );
    assert!(world.github.requests().iter().all(|r| r.method != "PUT"));

    world.github.set_offline(false);
    until("dismissal sent", || world.store.outbox(None).unwrap().is_empty());

    let puts: Vec<_> = world.github.requests().into_iter().filter(|r| r.method == "PUT").collect();
    assert_eq!(puts.len(), 1);
    assert_eq!(puts[0].path, "/repos/acme/rocket/pulls/42/reviews/900/dismissals");
    assert!(puts[0].body.contains("Addressed"), "{}", puts[0].body);
}

#[test]
fn a_refused_dismissal_is_taken_back() {
    let world = World::new();
    world.load(&wants::timeline(REPO, 42));
    world.load(&wants::pull_extra(REPO, 42));

    world.act(Edit::Dismiss { review: 900, message: String::new() });
    let outbox = world.store.outbox(None).unwrap();
    assert_eq!(outbox.len(), 1);
    assert_eq!(outbox[0].state, OutboxState::Failed);

    until("pages restored after refusal", || {
        let tl_ok = world
            .timeline()
            .into_iter()
            .any(|e| e.event == "reviewed" && e.id == Some(900) && e.state.as_deref() == Some("changes_requested"));
        let ex = world.extra();
        let ex_ok = ex.review_decision.as_deref() == Some("CHANGES_REQUESTED")
            && ex.latest_reviews.iter().any(|r| r.database_id == Some(900) && r.state == "CHANGES_REQUESTED")
            && ex
                .latest_opinionated_reviews
                .iter()
                .any(|r| r.database_id == Some(900) && r.state == "CHANGES_REQUESTED");
        tl_ok && ex_ok
    });
}

#[test]
fn a_review_already_dismissed_by_somebody_else_is_not_an_error() {
    let world = World::new();
    let resp = ureq::put(format!("{}/repos/{REPO}/pulls/42/reviews/900/dismissals", world.github.url()))
        .header("Authorization", "Bearer demo-1")
        .send(r#"{"message":"Already handled","event":"DISMISS"}"#)
        .unwrap();
    assert_eq!(resp.status(), 200);

    world.act(Edit::Dismiss { review: 900, message: "Dismissing too".into() });
    assert!(world.store.outbox(None).unwrap().is_empty(), "{:?}", world.store.outbox(None).unwrap());
}

#[test]
fn changing_the_text_of_a_sent_review_sends_put_and_refreshes_timeline() {
    let world = World::new();
    world.load(&wants::timeline(REPO, 42));

    world.act(Edit::ChangeComment { on: Remark::Review(900), body: "Looks good now.".into(), before: None });
    assert!(world.store.outbox(None).unwrap().is_empty());

    let puts: Vec<_> = world.github.requests().into_iter().filter(|r| r.method == "PUT").collect();
    assert_eq!(puts.len(), 1);
    assert_eq!(puts[0].path, "/repos/acme/rocket/pulls/42/reviews/900");

    until("refreshed timeline has new review text", || {
        world
            .timeline()
            .into_iter()
            .any(|e| e.event == "reviewed" && e.id == Some(900) && e.body.as_deref() == Some("Looks good now."))
    });
}

#[test]
fn several_suggestions_make_one_commit() {
    let world = World::new();
    let pull = wants::pull(REPO, 42);
    world.load(&pull);
    let head = world.store.page_as::<PullRequest>(1, &pull.key()).unwrap().unwrap().head.sha;

    let first = world.suggestion_1005();
    let second = Suggestion {
        comment: 1006,
        from: 16,
        to: 16,
        text: Some("    /// Clamped between 0 and 1.".into()),
        message: "Apply suggestion\n\nCo-authored-by: Linus K <linus@example.invalid>\nCo-authored-by: Priya <priya@example.invalid>".into(),
        ..first.clone()
    };

    world.act(Edit::SuggestAll { items: vec![first, second], head });
    assert!(world.store.outbox(None).unwrap().is_empty(), "{:?}", world.store.outbox(None).unwrap());

    let reqs = world.github.requests();
    assert!(reqs.iter().all(|r| !(r.method == "PUT" && r.path.contains("/contents/"))));
    let commits: Vec<_> = reqs.iter().filter(|r| r.body.contains("createCommitOnBranch")).collect();
    assert_eq!(commits.len(), 1);

    let payload: Value = serde_json::from_str(&commits[0].body).unwrap();
    let msg = &payload["variables"]["input"]["message"];
    assert_eq!(msg["headline"], "Apply suggestions from code review");
    let body = msg["body"].as_str().unwrap();
    assert_eq!(body.matches("Co-authored-by: Linus K <linus@example.invalid>").count(), 1, "{body}");
    assert_eq!(body.matches("Co-authored-by: Priya <priya@example.invalid>").count(), 1, "{body}");

    let file = world.raw_engine();
    assert!(file.contains("    let smoothed = lerp(self.last, target, SMOOTH_ALPHA);"), "{file}");
    assert!(file.contains("    /// Clamped between 0 and 1."), "{file}");
}

#[test]
fn suggest_all_refuses_wrong_head_and_overlapping_suggestions() {
    let world = World::new();
    let pull = wants::pull(REPO, 42);
    world.load(&pull);
    let head = world.store.page_as::<PullRequest>(1, &pull.key()).unwrap().unwrap().head.sha;
    let before = world.raw_engine();
    let first = world.suggestion_1005();

    // Wrong head oid is refused by GitHub.
    world.act(Edit::SuggestAll { items: vec![first.clone()], head: "0000000000000000000000000000000000000000".into() });
    let outbox = world.store.outbox(None).unwrap();
    assert_eq!(outbox.len(), 1);
    assert_eq!(outbox[0].state, OutboxState::Failed);
    assert!(outbox[0].error.as_deref().is_some_and(|e| !e.is_empty()), "{outbox:?}");
    assert_eq!(world.raw_engine(), before);
    world.engine.discard(&outbox[0]).unwrap();

    // Overlapping suggestions are refused before committing.
    let overlap = Suggestion { comment: 1007, from: 36, to: 38, text: Some("    // overlap".into()), ..first.clone() };
    world.act(Edit::SuggestAll { items: vec![first, overlap], head });
    let outbox = world.store.outbox(None).unwrap();
    assert_eq!(outbox.len(), 1);
    assert_eq!(outbox[0].state, OutboxState::Failed);
    assert!(outbox[0].error.as_deref().is_some_and(|e| e.contains("same lines")), "{outbox:?}");
    assert_eq!(world.raw_engine(), before);
}
