//! Tests for GitHub Actions: logs from other servers, downloads, and starting things once.

use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::Arc,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use github::{
    actions::{WorkflowRun, Workflows},
    auth::{Tokens, now},
    models::User,
    vault::{MemoryVault, Vault},
};
use serde_json::json;
use store::{OutboxState, Store};
use sync::{
    Action, Config, Engine, Priority, Want, Watching,
    actions::{self, RunChange},
    profile,
};
use testkit::FakeGitHub;

struct World {
    /// First, so it is dropped before the server it still asks things.
    engine: Engine,
    github: FakeGitHub,
    store: Arc<Store>,
    dir: tempfile::TempDir,
}

impl World {
    fn new() -> Self {
        let github = FakeGitHub::start();
        let vault = Arc::new(MemoryVault::default());
        let access = github.add_user(1, "ana");
        let tokens = Tokens { access, refresh: None, expires_at: Some(now() + 9999), scopes: String::new() };
        vault.save(1, &tokens).unwrap();
        github.set("/notifications", json!([]));
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "ana".into(), ..Default::default() }).unwrap();
        let mut config = Config::new(dir.path().into());
        config.web = github.url();
        config.api = github.url();
        let engine = Engine::start(store.clone(), vault, config);
        Self { github, store, engine, dir }
    }

    fn text(&self, want: &Want) -> String {
        until("the text", || self.store.page(1, &want.key()).unwrap().is_some());
        self.store.page(1, &want.key()).unwrap().unwrap().body
    }

    fn load(&self, want: Want) {
        let key = want.key();
        self.engine.want(1, want, Priority::Now, 0);
        until("a page", || self.store.page(1, &key).unwrap().is_some());
    }

    fn count(&self, method: &str, path: &str) -> usize {
        self.github.requests().iter().filter(|r| r.method == method && r.path == path).count()
    }

    fn act(&self, change: RunChange) {
        self.engine.act(1, Action::Run { repo: "o/r".into(), change }).unwrap();
    }

    /// Whether the repository has a star, how many it has, and what is watched.
    fn head(&self) -> (bool, u64, String) {
        let page = self.store.page_as::<serde_json::Value>(1, &profile::repo_head("o/r").key()).unwrap().unwrap();
        let head = &page["repository"];
        let watching = head["viewerSubscription"].as_str().unwrap().to_string();
        (head["viewerHasStarred"].as_bool().unwrap(), head["stargazerCount"].as_u64().unwrap(), watching)
    }

    fn run_status(&self) -> String {
        self.store.page_as::<WorkflowRun>(1, &actions::run("o/r", 7, None).key()).unwrap().unwrap().status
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

/// The kind of server GitHub keeps files on. Answers once, and returns what it was sent.
fn storage(body: Vec<u8>) -> (String, JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://localhost:{}/blob", listener.local_addr().unwrap().port());
    let served = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let (mut seen, mut piece) = (Vec::new(), [0; 1024]);
        while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = stream.read(&mut piece).unwrap();
            seen.extend_from_slice(&piece[..n]);
        }
        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
        stream.write_all(head.as_bytes()).unwrap();
        let _ = stream.write_all(&body);
        String::from_utf8_lossy(&seen).to_lowercase()
    });
    (url, served)
}

#[test]
fn logs_come_from_elsewhere_without_the_token() {
    let world = World::new();
    let (url, served) = storage(b"one\ntwo \xff\n".to_vec());
    world.github.fail_next("GET", "/repos/o/r/actions/jobs/5/logs", 302, &[("Location", &url)], json!({}));
    let want = actions::log("o/r", 5);
    world.engine.want(1, want.clone(), Priority::Now, 0);
    assert_eq!(world.text(&want), "one\ntwo \u{fffd}\n");
    let request = served.join().unwrap();
    assert!(request.starts_with("get /blob") && !request.contains("authorization") && !request.contains("fake-access"));
}

#[test]
fn a_very_long_log_keeps_its_end() {
    let world = World::new();
    let lines: String = (0..50_000).map(|n| format!("line {n}\n")).collect();
    let (url, served) = storage(lines.into_bytes());
    world.github.fail_next("GET", "/long", 302, &[("Location", &url)], json!({}));
    let want = Want::Tail { path: "/long".into(), keep: 1000 };
    world.engine.want(1, want.clone(), Priority::Now, 0);
    let text = world.text(&want);
    served.join().unwrap();
    let lines: Vec<_> = text.lines().collect();
    assert!(lines[0].starts_with("##[warning]"));
    assert!(lines[1].starts_with("line ") && text.len() < 1200);
    assert_eq!(*lines.last().unwrap(), "line 49999");
}

#[test]
fn an_artifact_is_saved_whole_or_not_at_all() {
    let world = World::new();
    let to = world.dir.path().join("app.zip");
    let (url, served) = storage(vec![7; 300_000]);
    world.github.fail_next("GET", "/repos/o/r/actions/artifacts/9/zip", 302, &[("Location", &url)], json!({}));
    let saved = world.engine.download_artifact(1, "o/r", 9, to.clone()).recv_blocking().unwrap();
    assert_eq!(saved, Ok(to.clone()));
    assert_eq!(std::fs::read(&to).unwrap(), vec![7; 300_000]);
    assert!(!served.join().unwrap().contains("authorization"));

    let gone = world.dir.path().join("gone.zip");
    assert!(world.engine.download_artifact(1, "o/r", 10, gone.clone()).recv_blocking().unwrap().is_err());
    assert!(!gone.exists() && !world.dir.path().join("gone.zip.part").exists());
}

#[test]
fn a_rerun_shows_at_once_and_is_sent_once() {
    let world = World::new();
    let path = "/repos/o/r/actions/runs/7";
    world.github.set(path, json!({ "id": 7, "status": "completed", "conclusion": "failure" }));
    world.load(actions::run("o/r", 7, None));
    // The server broke while answering: nobody knows whether the run started.
    world.github.fail_next("POST", &format!("{path}/rerun-failed-jobs"), 502, &[], json!({}));
    world.act(RunChange::Rerun { run: 7, failed_only: true, debug: false });
    assert_eq!(world.run_status(), "queued");
    until("the change to be given up", || {
        world.store.outbox(Some(1)).unwrap().iter().any(|e| e.state == OutboxState::Failed)
    });
    thread::sleep(Duration::from_millis(100));
    assert_eq!(world.count("POST", &format!("{path}/rerun-failed-jobs")), 1);
}

#[test]
fn a_refused_rerun_shows_the_old_state_again() {
    let world = World::new();
    let path = "/repos/o/r/actions/runs/7";
    world.github.set(path, json!({ "id": 7, "status": "completed", "conclusion": "failure" }));
    world.load(actions::run("o/r", 7, None));
    world.github.fail_next("POST", &format!("{path}/rerun"), 403, &[], json!({ "message": "This run is too old" }));
    world.act(RunChange::Rerun { run: 7, failed_only: false, debug: true });
    until("the old state", || world.run_status() == "completed");
    let failed = &world.store.outbox(Some(1)).unwrap()[0];
    assert!(failed.error.as_deref().is_some_and(|e| e.contains("too old")));
    let sent = world.github.requests().into_iter().find(|r| r.method == "POST").unwrap();
    assert!(sent.body.contains("\"enable_debug_logging\":true"));
}

#[test]
fn starting_and_switching_off_a_workflow() {
    let world = World::new();
    let list = json!({ "workflows": [{ "id": 1, "path": ".github/workflows/ci.yml", "state": "active" }] });
    world.github.set("/repos/o/r/actions/workflows?per_page=100", list);
    world.load(actions::workflows("o/r"));
    world.github.on_write("POST", "/repos/o/r/actions/workflows/ci.yml/dispatches", 204, json!({}));
    world.github.on_write("PUT", "/repos/o/r/actions/workflows/ci.yml/disable", 204, json!({}));
    let inputs = [("level".to_string(), "high".to_string())].into();
    world.act(RunChange::Start { workflow: "ci.yml".into(), branch: "main".into(), inputs });
    world.act(RunChange::Enable { workflow: "ci.yml".into(), on: false });
    let saved: Workflows = world.store.page_as(1, &actions::workflows("o/r").key()).unwrap().unwrap();
    assert!(saved.workflows[0].is_disabled());
    until("both to be sent", || world.store.outbox(Some(1)).unwrap().is_empty());
    let start = world.github.requests().into_iter().find(|r| r.path.ends_with("/dispatches")).unwrap();
    let body: serde_json::Value = serde_json::from_str(&start.body).unwrap();
    assert_eq!(body, json!({ "ref": "main", "inputs": { "level": "high" } }));
}

#[test]
fn rejecting_a_deployment_never_approves_it() {
    let world = World::new();
    let at = "/repos/o/r/actions/runs/7/pending_deployments";
    world.github.on_write("POST", at, 200, json!([]));
    let review = |approve| RunChange::Review { run: 7, environments: vec![61], approve, comment: "Not today".into() };
    let sent = || -> Vec<serde_json::Value> {
        let requests = world.github.requests();
        let posts = requests.iter().filter(|r| r.method == "POST" && r.path == at);
        posts.map(|r| serde_json::from_str(&r.body).unwrap()).collect()
    };
    world.act(review(false));
    until("the rejection", || sent().len() == 1);
    assert_eq!(sent()[0], json!({ "environment_ids": [61], "state": "rejected", "comment": "Not today" }));
    world.act(review(true));
    until("the approval", || sent().len() == 2);
    assert_eq!(sent()[1]["state"], "approved");
}

fn repo_head(starred: bool, stars: u64, watching: &str) -> serde_json::Value {
    let head = json!({ "viewerHasStarred": starred, "stargazerCount": stars, "viewerSubscription": watching });
    json!({ "data": { "repository": head } })
}

#[test]
fn a_star_shows_at_once_and_goes_when_refused() {
    let world = World::new();
    world.github.on_graphql("RepoHead", repo_head(false, 7, "UNSUBSCRIBED"));
    world.load(profile::repo_head("o/r"));
    world.github.fail_next("PUT", "/user/starred/o/r", 403, &[], json!({ "message": "Not for you" }));
    world.engine.act(1, Action::Star { repo: "o/r".into(), starred: true }).unwrap();
    assert_eq!(world.head(), (true, 8, "UNSUBSCRIBED".into()));
    until("the star to go", || world.head().1 == 7);
    assert!(!world.head().0);
    assert_eq!(world.count("PUT", "/user/starred/o/r"), 1);
}

#[test]
fn starring_twice_counts_once_and_a_missing_star_is_no_trouble() {
    let world = World::new();
    world.github.on_graphql("RepoHead", repo_head(true, 7, "UNSUBSCRIBED"));
    world.load(profile::repo_head("o/r"));
    world.github.fail_next("DELETE", "/user/starred/o/r", 404, &[], json!({}));
    world.github.on_write("PUT", "/user/starred/o/r", 204, json!({}));
    world.engine.act(1, Action::Star { repo: "o/r".into(), starred: true }).unwrap();
    assert_eq!(world.head().1, 7, "it had one already");
    world.engine.act(1, Action::Star { repo: "o/r".into(), starred: false }).unwrap();
    until("both to be sent", || world.store.outbox(Some(1)).unwrap().is_empty());
    assert_eq!(world.count("DELETE", "/user/starred/o/r"), 1);
}

#[test]
fn watching_and_ignoring_a_repository() {
    let world = World::new();
    world.github.on_graphql("RepoHead", repo_head(false, 7, "UNSUBSCRIBED"));
    world.load(profile::repo_head("o/r"));
    let path = "/repos/o/r/subscription";
    world.github.on_write("PUT", path, 200, json!({}));
    world.github.on_write("DELETE", path, 204, json!({}));
    for watching in [Watching::Subscribed, Watching::Ignored, Watching::Unsubscribed] {
        world.engine.act(1, Action::Watch { repo: "o/r".into(), watching }).unwrap();
        assert_eq!(world.head().2, watching.name());
        until("it to be sent", || world.store.outbox(Some(1)).unwrap().is_empty());
    }
    let sent: Vec<_> = world.github.requests().into_iter().filter(|r| r.path == path).collect();
    assert_eq!(sent.iter().map(|r| &*r.method).collect::<Vec<_>>(), ["PUT", "PUT", "DELETE"]);
    assert!(sent[0].body.contains("\"subscribed\":true") && sent[1].body.contains("\"ignored\":true"));
}

fn profile_doc(following: bool, followers: Option<u64>) -> serde_json::Value {
    let mut owner = json!({ "__typename": if followers.is_some() { "User" } else { "Organization" }, "login": "ada", "viewerIsFollowing": following });
    if let Some(n) = followers {
        owner["followers"] = json!({ "totalCount": n });
    }
    json!({ "data": { "repositoryOwner": owner } })
}

#[test]
fn following_shows_at_once_and_reverts_when_refused() {
    let world = World::new();
    world.github.on_graphql("Profile", profile_doc(false, Some(10)));
    world.load(profile::profile("ada"));
    world.github.fail_next("PUT", "/user/following/ada", 403, &[], json!({ "message": "Missing scope" }));
    world.engine.act(1, Action::Follow { login: "ada".into(), on: true }).unwrap();
    let read = || {
        let doc = world.store.page_as::<serde_json::Value>(1, &profile::profile("ada").key()).unwrap().unwrap();
        let owner = &doc["repositoryOwner"];
        (owner["viewerIsFollowing"].as_bool().unwrap(), owner["followers"]["totalCount"].as_u64().unwrap())
    };
    assert_eq!(read(), (true, 11));
    until("follow to revert", || read() == (false, 10));
    assert_eq!(world.count("PUT", "/user/following/ada"), 1);
}

#[test]
fn following_and_unfollowing_people_and_orgs() {
    let world = World::new();
    world.github.on_graphql("Profile", profile_doc(true, Some(10)));
    world.load(profile::profile("ada"));
    world.github.on_write("PUT", "/user/following/ada", 204, json!({}));
    world.github.fail_next("DELETE", "/user/following/ada", 404, &[], json!({}));
    world.engine.act(1, Action::Follow { login: "ada".into(), on: true }).unwrap();
    let doc = world.store.page_as::<serde_json::Value>(1, &profile::profile("ada").key()).unwrap().unwrap();
    assert_eq!(doc["repositoryOwner"]["followers"]["totalCount"].as_u64(), Some(10), "already following");
    world.engine.act(1, Action::Follow { login: "ada".into(), on: false }).unwrap();
    until("both sent", || world.store.outbox(Some(1)).unwrap().is_empty());
    assert_eq!(world.count("DELETE", "/user/following/ada"), 1);

    // Organizations have no followers object.
    world.github.on_graphql("Profile", profile_doc(false, None));
    world.load(profile::profile("acme"));
    world.github.on_write("PUT", "/user/following/acme", 204, json!({}));
    world.engine.act(1, Action::Follow { login: "acme".into(), on: true }).unwrap();
    let doc = world.store.page_as::<serde_json::Value>(1, &profile::profile("acme").key()).unwrap().unwrap();
    assert_eq!(doc["repositoryOwner"]["viewerIsFollowing"].as_bool(), Some(true));
    until("org follow sent", || world.store.outbox(Some(1)).unwrap().is_empty());
}

#[test]
fn a_star_shows_on_a_saved_card_and_leaves_with_a_refusal() {
    let world = World::new();
    let card = |starred: bool, stars: u64| {
        let repo = json!({ "nameWithOwner": "O/R", "viewerHasStarred": starred, "stargazerCount": stars });
        json!({ "data": { "repository": repo } })
    };
    world.github.on_graphql("CardRepo", card(false, 4));
    // Keys don't tell upper case from lower case.
    let want = sync::cards::card(&sync::cards::Subject::Repo { repo: "O/R".into() });
    world.load(want.clone());
    let read = || {
        let doc = world.store.page_as::<serde_json::Value>(1, &want.key()).unwrap().unwrap();
        let repo = &doc["repository"];
        (repo["viewerHasStarred"].as_bool().unwrap(), repo["stargazerCount"].as_u64().unwrap())
    };
    world.github.fail_next("PUT", "/user/starred/o/r", 403, &[], json!({ "message": "No" }));
    world.engine.act(1, Action::Star { repo: "o/r".into(), starred: true }).unwrap();
    assert_eq!(read(), (true, 5));
    until("the star to leave again", || read() == (false, 4));

    world.github.on_write("PUT", "/user/starred/o/r", 204, json!({}));
    world.github.on_graphql("CardRepo", card(true, 9));
    world.engine.act(1, Action::Star { repo: "o/r".into(), starred: true }).unwrap();
    until("GitHub's own numbers", || read() == (true, 9));
    assert_eq!(world.count("PUT", "/user/starred/o/r"), 2);
}

#[test]
fn a_step_that_just_ended_is_asked_for_again() {
    let world = World::new();
    let path = "/repos/o/r/actions/jobs/5/steps/3/logs";
    let want = actions::step_log("o/r", 5, 3);
    assert_ne!(want.key(), actions::log("o/r", 5).key());
    world.github.fail_next("GET", path, 404, &[], json!({ "message": "Not Found" }));
    world.engine.want(1, want.clone(), Priority::Now, u64::MAX);
    until("the refusal", || world.engine.page_state(1, &want.key()).error.is_some());
    assert!(world.store.page(1, &want.key()).unwrap().is_none(), "nothing saved, so it can be asked for again");

    let (url, served) = storage("\u{feff}2026-12-23T03:11:27.1Z done\n".into());
    world.github.fail_next("GET", path, 302, &[("Location", &url)], json!({}));
    world.engine.want(1, want.clone(), Priority::Now, u64::MAX);
    assert!(world.text(&want).ends_with("Z done\n"));
    served.join().unwrap();
    assert_eq!(world.engine.page_state(1, &want.key()).error, None);
    world.engine.want(1, want, Priority::Now, u64::MAX);
    assert_eq!(world.count("GET", path), 2, "what a finished step printed never changes");
}
