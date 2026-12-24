//! An item of a task list becomes one sub-issue, whatever happens on the way.

use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    models::User,
    vault::{MemoryVault, Vault},
};
use serde_json::json;
use store::{OutboxEntry, OutboxState, Store};
use sync::{
    Action, Config, Created, Edit, Engine,
    task_issue::{Conversion, UNKNOWN},
};
use testkit::FakeGitHub;

const REPO: &str = "acme/rocket";
const NUMBER: u64 = 38;
const TITLE: &str = "Check the fuel lines";

#[track_caller]
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(20), "waited too long: {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn open(dir: &Path) -> Arc<Store> {
    let store = Arc::new(Store::open(&dir.join("oxel.db")).unwrap());
    store.save_account(&User { id: 1, login: "mona-dev".into(), ..Default::default() }).unwrap();
    store
}

fn engine(store: &Arc<Store>, dir: &Path, url: &str) -> Engine {
    let vault = Arc::new(MemoryVault::default());
    let tokens =
        Tokens { access: "demo-1".into(), refresh: None, expires_at: Some(now() + 9999), scopes: String::new() };
    vault.save(1, &tokens).unwrap();
    let mut config = Config::new(dir.into());
    (config.web, config.api) = (url.into(), url.into());
    config.poll_every = Duration::from_secs(60);
    Engine::start(store.clone(), vault, config)
}

/// How often GitHub was asked to make an issue, in any way.
fn made(github: &FakeGitHub) -> usize {
    let asks = |r: &testkit::Recorded| {
        r.method == "POST" && (r.body.contains("createIssue(") || r.path == format!("/repos/{REPO}/issues"))
    };
    github.requests().iter().filter(|r| asks(r)).count()
}

fn failed(store: &Store) -> Option<OutboxEntry> {
    store.outbox(None).unwrap().into_iter().find(|e| e.state == OutboxState::Failed)
}

#[track_caller]
fn answered(store: &Store) -> bool {
    assert_eq!(failed(store).and_then(|e| e.error), None);
    store.outbox(None).unwrap().is_empty()
}

fn convert(engine: &Engine) -> Conversion {
    engine.convert_task(1, REPO, NUMBER, TITLE).unwrap()
}

#[track_caller]
fn done(engine: &Engine) -> Created {
    match convert(engine) {
        Conversion::Done(created) => created,
        other => panic!("not done: {other:?}"),
    }
}

/// Long enough for a second try, which comes a second after the first.
fn wait_for_more() {
    thread::sleep(Duration::from_millis(2500));
}

#[test]
fn an_item_becomes_one_sub_issue() {
    let (github, dir) = (testkit::demo::start_on(0), tempfile::tempdir().unwrap());
    let store = open(dir.path());
    let first = engine(&store, dir.path(), &github.url());
    assert_eq!(convert(&first), Conversion::Queued);
    until("the answer", || answered(&store));
    let created = done(&first);
    assert_eq!(
        first.convert_task(1, "Acme/Rocket", NUMBER, " Check the fuel lines ").unwrap(),
        Conversion::Done(created.clone())
    );
    drop(first);
    let second = engine(&store, dir.path(), &github.url());
    assert_eq!(done(&second), created);
    wait_for_more();
    assert_eq!(made(&github), 1);
}

/// Two windows, a slow GitHub, and a person who keeps clicking.
#[test]
fn clicking_again_while_it_is_on_its_way_does_nothing() {
    let (github, dir) = (testkit::demo::start_on(0), tempfile::tempdir().unwrap());
    let store = open(dir.path());
    github.before(|request| {
        if request.body.contains("createIssue(") {
            thread::sleep(Duration::from_millis(600));
        }
        None
    });
    let engine = engine(&store, dir.path(), &github.url());
    assert_eq!(convert(&engine), Conversion::Queued);
    let start = Instant::now();
    while !store.outbox(None).unwrap().is_empty() {
        assert!(!matches!(convert(&engine), Conversion::Queued));
        assert!(start.elapsed() < Duration::from_secs(20));
        thread::sleep(Duration::from_millis(20));
    }
    done(&engine);
    assert_eq!(made(&github), 1);
}

/// GitHub made it and its answer got lost, so the look afterwards finds it.
#[test]
fn a_lost_answer_is_looked_up() {
    let (github, dir) = (testkit::demo::start_on(0), tempfile::tempdir().unwrap());
    let store = open(dir.path());
    let there = AtomicBool::new(false);
    github.before(move |request| {
        if request.body.contains("createIssue(") {
            there.store(true, Ordering::SeqCst);
            return Some((502, json!({})));
        }
        let look = request.body.contains("subIssues(last: 100)") && there.load(Ordering::SeqCst);
        let child = json!({ "title": TITLE, "number": 77, "repository": { "nameWithOwner": REPO } });
        let issue = json!({ "id": "I", "subIssues": { "nodes": [child] } });
        look.then(|| (200, json!({ "data": { "repository": { "id": "R", "issue": issue } } })))
    });
    let engine = engine(&store, dir.path(), &github.url());
    assert_eq!(convert(&engine), Conversion::Queued);
    until("the answer", || answered(&store));
    assert_eq!(done(&engine), Created { number: 77, repo: REPO.into(), is_pr: false });
    assert_eq!(made(&github), 1);
}

#[test]
fn no_clear_answer_never_sends_a_second_one() {
    for (status, body) in [
        (502, json!({})),
        (200, json!("garbled")),
        (200, json!({ "data": null, "errors": [{ "message": "Something went wrong" }] })),
    ] {
        let (github, dir) = (testkit::demo::start_on(0), tempfile::tempdir().unwrap());
        let store = open(dir.path());
        let answer = body.clone();
        github.before(move |request| request.body.contains("createIssue(").then(|| (status, answer.clone())));
        let first = engine(&store, dir.path(), &github.url());
        assert_eq!(convert(&first), Conversion::Queued);
        until("the failure", || failed(&store).is_some());
        assert_eq!(failed(&store).unwrap().error.as_deref(), Some(UNKNOWN));
        // Try again in the notice, the button on the item, throwing the notice away, a restart.
        first.retry(&failed(&store).unwrap()).unwrap();
        until("the second look", || failed(&store).is_some());
        assert_eq!(convert(&first), Conversion::Queued);
        until("the third look", || failed(&store).is_some());
        first.discard(&failed(&store).unwrap()).unwrap();
        drop(first);
        let second = engine(&store, dir.path(), &github.url());
        assert_eq!(convert(&second), Conversion::Queued);
        until("the fourth look", || failed(&store).is_some());
        assert_eq!(made(&github), 1, "{status} {body}");
    }
}

#[test]
fn a_restart_in_the_middle_only_looks() {
    let (github, dir) = (testkit::demo::start_on(0), tempfile::tempdir().unwrap());
    let store = open(dir.path());
    let action = Action::edit(REPO, NUMBER, Edit::Task { title: TITLE.into() });
    let id = store.queue(1, &serde_json::to_string(&action).unwrap()).unwrap();
    store.set_outbox_state(1, id, OutboxState::Sending).unwrap();
    let sent = json!([{ "title": TITLE, "created": null }]);
    store.set_setting(&format!("task-issues:{REPO}#{NUMBER}"), &sent).unwrap();
    let _engine = engine(&store, dir.path(), &github.url());
    until("the look", || failed(&store).is_some());
    assert_eq!(failed(&store).unwrap().error.as_deref(), Some(UNKNOWN));
    assert_eq!(made(&github), 0);
}

#[test]
fn a_refusal_makes_nothing_and_can_be_tried_again() {
    let (github, dir) = (testkit::demo::start_on(0), tempfile::tempdir().unwrap());
    let store = open(dir.path());
    let no = Arc::new(AtomicBool::new(true));
    let still = no.clone();
    github.before(move |request| {
        let refuse = request.body.contains("createIssue(") && still.load(Ordering::SeqCst);
        refuse.then(|| (200, json!({ "data": null, "errors": [{ "message": "Issues are disabled" }] })))
    });
    let engine = engine(&store, dir.path(), &github.url());
    assert_eq!(convert(&engine), Conversion::Queued);
    until("the refusal", || failed(&store).is_some());
    assert!(failed(&store).unwrap().error.unwrap().contains("Issues are disabled"));
    no.store(false, Ordering::SeqCst);
    assert_eq!(convert(&engine), Conversion::Queued);
    until("the answer", || answered(&store));
    done(&engine);
    assert_eq!(made(&github), 2);
}
