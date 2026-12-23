//! What pages show of changes that still wait to be sent, or that GitHub refused.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    models::{Issue, User},
    vault::{MemoryVault, Vault},
};
use serde_json::{Value, json};
use store::{OutboxState, Store};
use sync::{Action, Config, Edit, Engine, Priority, Want, editing, profile, wants};
use testkit::FakeGitHub;

const ISSUE: &str = "/repos/o/r/issues/7";
const LOCK: &str = "/repos/o/r/issues/7/lock";
const LABELS: &str = "/repos/o/r/issues/7/labels";

struct World {
    github: FakeGitHub,
    store: Arc<Store>,
    engine: Engine,
    _dir: tempfile::TempDir,
}

impl World {
    fn signed_in() -> Self {
        let github = FakeGitHub::start();
        github.on_graphql("issueOrPullRequest", json!({ "data": {} }));
        github.set("/notifications", json!([]));
        let vault = Arc::new(MemoryVault::default());
        let access = github.add_user(1, "ana");
        let tokens = Tokens { access, refresh: None, expires_at: Some(now() + 9999), scopes: String::new() };
        vault.save(1, &tokens).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "ana".into(), ..Default::default() }).unwrap();
        let mut config = Config::new(dir.path().into());
        (config.web, config.api) = (github.url(), github.url());
        // Also how long a change waits before it is sent again.
        config.poll_every = Duration::from_millis(50);
        let engine = Engine::start(store.clone(), vault, config);
        Self { github, store, engine, _dir: dir }
    }

    /// Asks GitHub for a page and waits until the answer is saved.
    fn fetch(&self, want: Want) {
        let key = want.key();
        self.engine.want(1, want, Priority::Now, 0);
        until("the page", || !self.engine.page_state(1, &key).loading);
        assert_eq!(self.engine.page_state(1, &key).error, None);
    }

    fn act(&self, edit: Edit) {
        self.engine.act(1, Action::edit("o/r", 7, edit)).unwrap();
    }

    fn lock(&self, locked: bool) {
        self.act(Edit::Lock { locked, reason: None });
    }

    fn issue(&self) -> Issue {
        self.store.page_as(1, &wants::issue("o/r", 7).key()).unwrap().unwrap()
    }

    fn waiting(&self) -> usize {
        self.store.outbox(Some(1)).unwrap().len()
    }
}

#[track_caller]
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(8), "waited too long for: {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn issue(title: &str, labels: &[&str], locked: bool, sub_issues: u64) -> Value {
    let labels: Vec<Value> = labels.iter().map(|name| json!({ "name": name, "color": "d73a4a" })).collect();
    json!({
        "id": 700, "node_id": "I_7", "number": 7, "title": title, "state": "open", "labels": labels,
        "assignees": [], "milestone": null, "locked": locked,
        "sub_issues_summary": { "total": sub_issues, "completed": 0, "percent_completed": 0 }
    })
}

#[test]
fn a_page_that_arrives_keeps_what_was_not_sent_yet() {
    let world = World::signed_in();
    world.github.set(ISSUE, issue("Old", &["bug"], false, 0));
    world.github.on_write("PUT", LABELS, 503, json!({}));
    world.fetch(wants::issue("o/r", 7));

    world.act(Edit::Labels { names: vec!["docs".into()] });
    world.github.set(ISSUE, issue("New", &["bug"], false, 0));
    world.fetch(wants::issue("o/r", 7));
    let shown = world.issue();
    assert_eq!(shown.title, "New", "the news are there");
    assert_eq!(shown.labels.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["docs"], "and so is the change");

    world.github.set(ISSUE, issue("New", &["docs"], false, 0));
    world.github.on_write("PUT", LABELS, 200, json!([]));
    until("the labels to be sent", || world.waiting() == 0);
    assert_eq!(world.issue().labels[0].color, "d73a4a", "GitHub's own answer replaces it");
}

#[test]
fn a_change_that_was_taken_back_stays_that_way() {
    let world = World::signed_in();
    world.github.on_write("PUT", LOCK, 503, json!({}));
    world.github.on_write("DELETE", LOCK, 503, json!({}));
    world.github.set(ISSUE, issue("Old", &[], false, 0));
    world.fetch(wants::issue("o/r", 7));
    world.lock(true);
    world.lock(false);
    world.github.set(ISSUE, issue("New", &[], false, 0));
    world.fetch(wants::issue("o/r", 7));
    assert!(world.issue().title == "New" && !world.issue().locked);

    // Now only the first of the two gets through, and GitHub says "locked".
    world.github.set(ISSUE, issue("Newer", &[], true, 0));
    world.github.on_write("PUT", LOCK, 204, json!({}));
    until("the lock to be sent", || world.waiting() == 1);
    assert!(world.issue().title == "Newer" && !world.issue().locked);
}

/// The answer after sending has the change in it already.
#[test]
fn a_change_that_was_sent_counts_once() {
    let world = World::signed_in();
    world.github.set(ISSUE, issue("Old", &[], false, 1));
    world.fetch(wants::issue("o/r", 7));
    world.github.set(ISSUE, issue("Old", &[], false, 2));
    world.github.on_write("POST", "/repos/o/r/issues/7/sub_issues", 201, json!({}));
    world.act(Edit::AddSubIssue { id: 900 });
    until("the sub-issue to be sent", || world.waiting() == 0);
    assert_eq!(world.issue().sub_issues_summary.unwrap().total, 2);
}

/// GitHub answers "unchanged" to those who have its last answer. A page with a change in it isn't
/// that, and would keep the change for good.
#[test]
fn a_refused_change_is_gone_from_the_next_answer() {
    let world = World::signed_in();
    world.github.set(ISSUE, issue("Same", &[], false, 0));
    world.github.on_write("PUT", LOCK, 503, json!({}));
    world.fetch(wants::issue("o/r", 7));
    world.lock(true);
    world.fetch(wants::issue("o/r", 7));
    assert!(world.issue().locked);

    world.github.on_write("PUT", LOCK, 403, json!({ "message": "no" }));
    until("the refusal", || world.store.outbox(None).unwrap()[0].state == OutboxState::Failed);
    world.fetch(wants::issue("o/r", 7));
    assert!(!world.issue().locked);
}

#[test]
fn answers_from_graphql_keep_changes_too() {
    let world = World::signed_in();
    let head = json!({ "viewerHasStarred": false, "stargazerCount": 10, "viewerSubscription": "SUBSCRIBED" });
    world.github.on_graphql("RepoHead", json!({ "data": { "repository": head } }));
    world.github.on_write("PUT", "/user/starred/o/r", 503, json!({}));
    world.fetch(profile::repo_head("o/r"));
    world.engine.act(1, Action::Star { repo: "o/r".into(), starred: true }).unwrap();
    for _ in 0..2 {
        world.fetch(profile::repo_head("o/r"));
        let page: Value = world.store.page_as(1, &profile::repo_head("o/r").key()).unwrap().unwrap();
        let head = &page["repository"];
        assert_eq!((&head["viewerHasStarred"], &head["stargazerCount"]), (&json!(true), &json!(11)));
    }
}

/// With many accounts, sending would begin long before the last of them is open.
#[test]
fn a_change_from_before_the_start_waits_for_its_account() {
    let github = FakeGitHub::start();
    github.set("/notifications", json!([]));
    github.on_write("PUT", LOCK, 204, json!({}));
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
    for id in 1..=80 {
        store.save_account(&User { id, login: format!("ana-{id}"), ..Default::default() }).unwrap();
    }
    let last = store.accounts().unwrap().last().unwrap().id;
    let access = github.add_user(last, "ana");
    let tokens = Tokens { access, refresh: None, expires_at: Some(now() + 9999), scopes: String::new() };
    let vault = Arc::new(MemoryVault::default());
    vault.save(last, &tokens).unwrap();
    let lock = Action::edit("o/r", 7, Edit::Lock { locked: true, reason: None });
    store.queue(last, &serde_json::to_string(&lock).unwrap()).unwrap();

    let mut config = Config::new(dir.path().into());
    (config.web, config.api) = (github.url(), github.url());
    let _engine = Engine::start(store.clone(), vault, config);
    until("the change to be sent", || {
        let waiting = store.outbox(Some(last)).unwrap();
        assert!(waiting.iter().all(|entry| entry.state != OutboxState::Failed), "{:?}", waiting[0].error);
        waiting.is_empty()
    });
}

/// Every change that is written into saved pages. Nothing else asks for them here.
#[test]
fn a_refused_change_goes_from_every_page_at_once() {
    let names = |list: &[&str]| list.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    let edits = [
        Edit::Labels { names: names(&["docs"]) },
        Edit::Assignees { add: names(&["ben"]), remove: vec![] },
        Edit::Milestone { number: Some(3) },
        Edit::Type { name: Some("Bug".into()) },
        Edit::Lock { locked: true, reason: None },
        Edit::Pin { pinned: true },
        Edit::Subscribe { subscribed: false },
        Edit::Reviewers {
            add_users: names(&["ben"]),
            add_teams: names(&["core"]),
            remove_users: vec![],
            remove_teams: vec![],
        },
        Edit::ChangeBase { branch: "release".into() },
        Edit::UpdateBranch { expected_head: "aaa".into() },
        Edit::AddSubIssue { id: 900 },
        Edit::RestoreBranch { name: "gone".into(), sha: "bbb".into() },
    ];
    let try_one = |edit: &Edit| {
        let world = World::signed_in();
        let pull = json!({
            "id": 700, "node_id": "PR_7", "number": 7, "title": "Same", "state": "open", "labels": [],
            "assignees": [], "requested_reviewers": [], "requested_teams": [], "milestone": null, "locked": false,
            "head": { "ref": "feat/x", "sha": "aaa" }, "base": { "ref": "main", "sha": "000" }
        });
        let extra = json!({ "repository": { "pullRequest": {
            "id": "PR_7", "mergeStateStatus": "BEHIND", "viewerSubscription": "SUBSCRIBED"
        } } });
        world.github.on_graphql("PullExtra", json!({ "data": extra }));
        let pages = [
            (wants::issue("o/r", 7), issue("Same", &[], false, 0)),
            (wants::pull("o/r", 7), pull),
            (wants::pull_extra("o/r", 7), extra),
            (editing::sub_issues("o/r", 7), json!([])),
            (editing::branches("o/r"), json!([{ "name": "main", "commit": { "sha": "000" }, "protected": true }])),
        ];
        for (want, body) in &pages {
            if let Want::Rest(path) = want {
                world.github.set(path, body.clone());
            }
            world.fetch(want.clone());
        }
        let as_github_says = || {
            let saved = |want: &Want| world.store.page_as::<Value>(1, &want.key()).unwrap().unwrap();
            pages.iter().all(|(want, body)| saved(want) == *body)
        };
        assert!(as_github_says());
        // The fake GitHub knows none of these addresses, and answers "not found". Only after the look at the
        // pages: on a busy machine the refusal would be faster.
        let (looked, answer) = mpsc::channel::<()>();
        let answer = Mutex::new(answer);
        world.github.on_any(move |_| {
            let _ = answer.lock().unwrap().recv();
            None
        });
        world.act(edit.clone());
        assert!(!as_github_says(), "shows at once: {edit:?}");
        drop(looked);
        until("the refusal", || world.store.outbox(None).unwrap()[0].state == OutboxState::Failed);
        until(&format!("the pages to forget {edit:?}"), as_github_says);
    };
    thread::scope(|threads| edits.iter().for_each(|edit| drop(threads.spawn(|| try_one(edit)))));
}

#[test]
fn a_refused_change_leaves_the_waiting_ones() {
    let world = World::signed_in();
    world.github.set(ISSUE, issue("Same", &["bug"], false, 0));
    world.fetch(wants::issue("o/r", 7));
    world.github.on_write("PUT", LABELS, 422, json!({ "message": "no" }));
    world.github.on_write("PUT", LOCK, 503, json!({}));
    world.act(Edit::Labels { names: vec!["docs".into()] });
    world.lock(true);
    until("the old label", || world.issue().labels[0].name == "bug");
    assert!(world.issue().locked, "this one may still get through");
}

/// An answer must not land between showing a change and writing down that it waits.
#[test]
fn changes_made_while_pages_arrive_are_never_lost() {
    let world = World::signed_in();
    let answers = Arc::new(AtomicU32::new(0));
    let count = answers.clone();
    // Always something new, so every answer is saved.
    world.github.on_any(move |request| {
        let new = || format!("Title {}", count.fetch_add(1, Ordering::SeqCst));
        (request.method == "GET" && request.path == ISSUE).then(|| (200, issue(&new(), &[], false, 0)))
    });
    world.github.on_write("PUT", LOCK, 503, json!({}));
    world.github.on_write("DELETE", LOCK, 503, json!({}));
    world.fetch(wants::issue("o/r", 7));
    for n in 0..300 {
        let locked = n % 2 == 0;
        world.lock(locked);
        world.engine.want(1, wants::issue("o/r", 7), Priority::Now, 0);
        for _ in 0..3 {
            assert_eq!(world.issue().locked, locked, "change {n}");
            thread::sleep(Duration::from_micros(300));
        }
    }
    assert!(answers.load(Ordering::SeqCst) > 50, "pages kept arriving");
}
