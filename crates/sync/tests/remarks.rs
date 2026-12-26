//! Reactions and suggested changes, against the demo server.

use std::{
    collections::HashMap,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    graph::{PullExtraAnswer, Reacted},
    models::{ReviewComment, TimelineEvent, User},
    vault::{MemoryVault, Vault},
};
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
        config.poll_every = Duration::from_secs(60);
        let engine = Engine::start(store.clone(), vault, config);
        Self { github, store, engine, _dir: dir }
    }

    fn act(&self, edit: Edit) {
        self.engine.act(1, Action::edit(REPO, 42, edit)).unwrap();
        until("sent", || self.store.outbox(None).unwrap().iter().all(|e| e.state == OutboxState::Failed));
    }

    /// Whether the user has this reaction on it, according to the saved answer.
    fn mine(&self, node: &str, content: &str) -> bool {
        let key = wants::my_reactions(REPO, 42, &[]).key();
        let saved: HashMap<String, Vec<Option<Reacted>>> = self.store.page_as(1, &key).unwrap().unwrap();
        let post = saved.into_values().flatten().flatten().find(|r| r.id == node).unwrap();
        post.reaction_groups.iter().any(|g| g.content == content && g.viewer_has_reacted)
    }

    fn hearts(&self) -> u64 {
        let events: Vec<TimelineEvent> = self.store.list(1, &wants::timeline(REPO, 42).key()).unwrap().unwrap();
        events.iter().find(|e| e.id == Some(808)).unwrap().reactions.as_ref().unwrap().heart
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
fn a_reaction_can_be_taken_back() {
    let world = World::new();
    let nodes = ["IC_808".to_string(), "PRRC_1001".into()];
    let (want, timeline) = (wants::my_reactions(REPO, 42, &nodes), wants::timeline(REPO, 42));
    for want in [&want, &timeline] {
        world.engine.want(1, want.clone(), Priority::Now, 0);
        until("loaded", || world.store.page(1, &want.key()).unwrap().is_some());
    }
    assert!(world.mine("IC_808", "THUMBS_UP"));
    assert!(!world.mine("IC_808", "HEART"));
    let before = world.hearts();

    let react =
        |remove| Edit::React { on: Remark::Comment(808), content: "heart".into(), node: "IC_808".into(), remove };
    world.act(react(false));
    assert!(world.mine("IC_808", "HEART"), "shown without asking again");
    assert!(!world.mine("PRRC_1001", "HEART"));
    assert_eq!(world.hearts(), before + 1);

    world.act(react(true));
    assert!(!world.mine("IC_808", "HEART"));
    assert_eq!(world.hearts(), before);
    assert!(world.store.outbox(None).unwrap().is_empty());
}

#[test]
fn a_suggestion_is_committed_once_and_only_to_the_file_it_was_about() {
    let world = World::new();
    let lines = wants::review_comments(REPO, 42);
    world.engine.want(1, lines.clone(), Priority::Now, 0);
    until("loaded", || world.store.page(1, &lines.key()).unwrap().is_some());
    let comments: Vec<ReviewComment> = world.store.list(1, &lines.key()).unwrap().unwrap();
    let comment = comments.iter().find(|c| c.id == 1005).unwrap();
    let text = sync::suggest::suggestions(&comment.body).remove(0);
    let line = comment.line.unwrap() as u32;
    let suggestion = Suggestion {
        comment: comment.id,
        thread: None,
        repo: REPO.into(),
        branch: "feat/streaming-thruster".into(),
        path: comment.path.clone(),
        commit: comment.commit_id.clone(),
        from: line,
        to: line,
        text,
        message: "Apply suggestion from @linus-k".into(),
    };
    world.act(Edit::Suggest(suggestion.clone().into()));
    assert!(world.store.outbox(None).unwrap().is_empty());
    let sent: Vec<_> = world.github.requests().into_iter().filter(|r| r.method == "PUT").collect();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].path, "/repos/acme/rocket/contents/src/engine.rs");
    assert!(sent[0].body.contains("feat/streaming-thruster"));

    let raw = |body: &str| ureq::get(format!("{}{body}", world.github.url())).header("Authorization", "Bearer demo-1");
    let file = raw("/repos/acme/rocket/contents/src/engine.rs")
        .header("Accept", "application/vnd.github.raw+json")
        .call()
        .unwrap()
        .body_mut()
        .read_to_string()
        .unwrap();
    assert!(file.contains("    let smoothed = lerp(self.last, target, SMOOTH_ALPHA);"), "{file}");
    assert!(!file.contains("target * 0.75"));
    assert!(file.contains("    self.last = smoothed;"));

    // Lines past the end of the file mean the suggestion is about something else.
    world.act(Edit::Suggest(Suggestion { from: 900, to: 900, ..suggestion }.into()));
    let outbox = world.store.outbox(None).unwrap();
    assert!(outbox[0].error.as_deref().is_some_and(|e| e.contains("lines of this suggestion are gone")), "{outbox:?}");
    assert_eq!(world.github.requests().iter().filter(|r| r.method == "PUT").count(), 1);
}

#[test]
fn the_merge_queue_takes_and_gives_back() {
    let world = World::new();
    let extra = wants::pull_extra("acme/website", 7);
    world.engine.want(1, extra.clone(), Priority::Now, 0);
    until("loaded", || world.store.page(1, &extra.key()).unwrap().is_some());
    let saved = || {
        let answer: PullExtraAnswer = world.store.page_as(1, &extra.key()).unwrap().unwrap();
        answer.repository.unwrap().pull_request.unwrap()
    };
    assert!(saved().is_merge_queue_enabled && !saved().is_in_merge_queue);
    for queued in [true, false] {
        let edit = Edit::Queue { branch: "main".into(), jump: false, pull: saved().id, queued, sha: "abc".into() };
        world.engine.act(1, Action::edit("acme/website", 7, edit)).unwrap();
        until("sent", || world.store.outbox(None).unwrap().is_empty());
        assert_eq!(saved().is_in_merge_queue, queued);
        assert_eq!(saved().merge_queue_entry.is_some(), queued);
    }
    let sent = world.github.requests();
    let bodies: Vec<_> = sent.iter().map(|r| r.body.as_str()).filter(|b| b.contains("queuePullRequest(")).collect();
    assert!(bodies[0].contains("\"expectedHeadOid\":\"abc\""), "{}", bodies[0]);
    assert_eq!(bodies.len(), 2);
}

impl World {
    fn load(&self, want: &sync::Want) {
        self.engine.want(1, want.clone(), Priority::Now, 0);
        until("loaded", || self.store.page(1, &want.key()).unwrap().is_some());
    }

    fn comment(&self, number: u64, id: u64) -> TimelineEvent {
        let events: Vec<TimelineEvent> = self.store.list(1, &wants::timeline(REPO, number).key()).unwrap().unwrap();
        events.into_iter().find(|e| e.id == Some(id)).unwrap()
    }

    fn act_on(&self, number: u64, edit: Edit) {
        self.engine.act(1, Action::edit(REPO, number, edit)).unwrap();
        until("sent", || self.store.outbox(None).unwrap().iter().all(|e| e.state == OutboxState::Failed));
    }
}

#[test]
fn a_comment_is_hidden_with_its_reason_and_shown_again() {
    let world = World::new();
    world.load(&wants::timeline(REPO, 42));
    let hide = |reason: Option<&str>| Edit::Hide {
        on: Remark::Comment(808),
        node: "IC_808".into(),
        reason: reason.map(Into::into),
    };
    world.act(hide(Some("OFF_TOPIC")));
    assert_eq!(world.comment(42, 808).minimized.unwrap().reason.as_deref(), Some("off-topic"));
    world.act(hide(None));
    assert_eq!(world.comment(42, 808).minimized, None);

    // REST doesn't say it of comments on code.
    let want = sync::comment_tools::hidden(REPO, 42, &["PRRC_1001".into()]);
    world.load(&want);
    let hidden = || {
        let saved: HashMap<String, Vec<Option<sync::comment_tools::Minimized>>> =
            world.store.page_as(1, &want.key()).unwrap().unwrap();
        saved["n0"][0].clone().unwrap().is_minimized
    };
    assert!(!hidden());
    let (on, node) = (Remark::ReviewComment(1001), "PRRC_1001".to_string());
    world.act(Edit::Hide { on, node: node.clone(), reason: Some("SPAM".into()) });
    assert!(hidden());
    world.act(Edit::Hide { on, node, reason: None });
    assert!(!hidden());
    assert!(world.store.outbox(None).unwrap().is_empty());
}

#[test]
fn an_issue_keeps_one_comment_pinned() {
    let world = World::new();
    world.load(&wants::timeline(REPO, 38));
    assert!(world.comment(38, 382).pin.is_some());
    world.act_on(38, Edit::PinComment { comment: 381, pinned: true });
    assert!(world.comment(38, 381).pin.is_some() && world.comment(38, 382).pin.is_none());
    world.act_on(38, Edit::PinComment { comment: 381, pinned: false });
    assert_eq!(world.comment(38, 381).pin, None);
    assert!(world.store.outbox(None).unwrap().is_empty());
}

#[test]
fn a_text_that_someone_else_changed_is_not_replaced() {
    let world = World::new();
    world.load(&wants::timeline(REPO, 42));
    let on = Remark::Comment(808);
    let seen = world.comment(42, 808).body.unwrap();
    let change = |body: &str, before: Option<&str>| Edit::ChangeComment {
        on,
        body: body.into(),
        before: before.map(Into::into),
    };
    world.act(change("Theirs", Some(&seen)));
    assert_eq!(world.comment(42, 808).body.as_deref(), Some("Theirs"));

    // The user began with the text from before.
    world.act(change("Mine", Some(&seen)));
    let waiting = world.store.outbox(None).unwrap();
    let error = waiting[0].error.as_deref().unwrap();
    assert!(error.contains(sync::comment_tools::CHANGED_MEANWHILE), "{error}");
    assert_eq!(world.comment(42, 808).body.as_deref(), Some("Theirs"));

    // Deciding for the own text sends it.
    world.engine.discard(&waiting[0]).unwrap();
    world.act(change("Mine", Some("Theirs")));
    assert_eq!(world.comment(42, 808).body.as_deref(), Some("Mine"));
    assert!(world.store.outbox(None).unwrap().is_empty());
}

#[test]
fn a_comment_someone_changed_while_the_user_was_offline_is_not_replaced() {
    let world = World::new();
    world.load(&wants::timeline(REPO, 42));
    let seen = world.comment(42, 808).body.unwrap();
    world.github.set_offline(true);
    let on = Remark::Comment(808);
    let edit = Edit::ChangeComment { on, body: "Mine".into(), before: Some(seen) };
    world.engine.act(1, Action::edit(REPO, 42, edit)).unwrap();
    thread::sleep(Duration::from_millis(300));
    assert_eq!(world.store.outbox(None).unwrap()[0].state, OutboxState::Waiting);

    world.github.before(|request| {
        let read = request.method == "GET" && request.path.ends_with("/issues/comments/808");
        read.then(|| (200, serde_json::json!({ "id": 808, "body": "Theirs" })))
    });
    world.github.set_offline(false);
    until("held back", || world.store.outbox(None).unwrap()[0].state == OutboxState::Failed);
    let error = world.store.outbox(None).unwrap()[0].error.clone().unwrap();
    assert!(error.contains(sync::comment_tools::CHANGED_MEANWHILE), "{error}");
    assert!(!world.github.requests().iter().any(|r| r.method == "PATCH"), "nothing was sent");
}
