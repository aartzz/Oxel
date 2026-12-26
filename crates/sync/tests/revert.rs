//! Outbox tests for reverting a merged pull request.

use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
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
use sync::{Action, Config, Created, Edit, Engine};
use testkit::FakeGitHub;

const UNSURE: &str = "The connection broke while sending, so this may already be on GitHub. Check before trying again";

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
    config.poll_every = Duration::from_millis(50);
    let engine = Arc::new(Engine::start(store.clone(), vault, config));
    (github, dir, store, engine)
}

fn revert_action() -> Action {
    Action::edit(
        "o/r",
        40,
        Edit::Revert {
            pull: "PR_40".into(),
            title: "Revert \"Tighten timeout\"".into(),
            body: "Reverts o/r#40".into(),
            draft: true,
        },
    )
}

#[test]
fn revert_sends_once_and_records_new_pull_request_number() {
    let (github, _dir, store, engine) = setup();
    github.on_graphql(
        "revertPullRequest",
        json!({
            "data": {
                "revertPullRequest": {
                    "pullRequest": { "number": 40 },
                    "revertPullRequest": { "number": 99 }
                }
            }
        }),
    );

    let id = engine.create(1, revert_action()).unwrap();
    until("revert leaves outbox", || store.outbox(None).unwrap().is_empty());

    let mutations: Vec<_> = github
        .requests()
        .into_iter()
        .filter(|r| r.path == "/graphql" && r.body.contains("revertPullRequest"))
        .collect();
    assert_eq!(mutations.len(), 1);
    let body: Value = serde_json::from_str(&mutations[0].body).unwrap();
    assert_eq!(
        body["variables"]["input"],
        json!({
            "pullRequestId": "PR_40",
            "title": "Revert \"Tighten timeout\"",
            "body": "Reverts o/r#40",
            "draft": true
        })
    );
    let created: Option<Created> = store.setting(&format!("created:{id}")).unwrap();
    assert_eq!(created, Some(Created { number: 99, repo: "o/r".into(), is_pr: true }));
    drop(engine);
}

#[test]
fn revert_refusal_keeps_github_sentence_without_repeating() {
    let (github, _dir, store, engine) = setup();
    github.on_graphql(
        "revertPullRequest",
        json!({
            "data": { "revertPullRequest": null },
            "errors": [{ "message": "Pull request could not be reverted due to merge conflicts" }]
        }),
    );

    let _id = engine.create(1, revert_action()).unwrap();
    until("revert marked failed", || {
        store.outbox(None).unwrap().first().is_some_and(|e| e.state == OutboxState::Failed)
    });

    let outbox = store.outbox(None).unwrap();
    assert_eq!(outbox.len(), 1);
    assert!(
        outbox[0]
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("Pull request could not be reverted due to merge conflicts"),
        "unexpected error: {:?}",
        outbox[0].error
    );
    let mutations =
        github.requests().iter().filter(|r| r.path == "/graphql" && r.body.contains("revertPullRequest")).count();
    assert_eq!(mutations, 1);
    drop(engine);
}

fn read_request(stream: &mut std::net::TcpStream) -> String {
    let mut data = Vec::new();
    let mut buf = [0u8; 4096];
    let mut expected = None;
    loop {
        let n = stream.read(&mut buf).unwrap_or(0);
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
        if expected.is_none()
            && let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n")
        {
            let head = String::from_utf8_lossy(&data[..pos]);
            let len = head
                .lines()
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("content-length").then(|| v.trim().parse::<usize>().ok())?
                })
                .unwrap_or(0);
            expected = Some(pos + 4 + len);
        }
        if expected.is_some_and(|want| data.len() >= want) {
            break;
        }
    }
    String::from_utf8_lossy(&data).into_owned()
}

fn run_drop_server(
    pulls_json: String,
) -> (std::net::SocketAddr, Arc<AtomicUsize>, Arc<AtomicBool>, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let mutations = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let server = {
        let mutations = mutations.clone();
        let stop = stop.clone();
        thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let req = read_request(&mut stream);
                if req.starts_with("POST /graphql ") && req.contains("revertPullRequest") {
                    mutations.fetch_add(1, Ordering::SeqCst);
                    drop(stream);
                } else if req.starts_with("GET /repos/o/r/pulls?") {
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        pulls_json.len(),
                        pulls_json
                    );
                    let _ = stream.write_all(resp.as_bytes());
                } else {
                    let _ = stream.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n[]",
                    );
                }
            }
        })
    };
    (addr, mutations, stop, server)
}

fn start_against(addr: std::net::SocketAddr) -> (tempfile::TempDir, Arc<Store>, Arc<Engine>) {
    let dir = tempfile::tempdir().unwrap();
    let vault = Arc::new(MemoryVault::default());
    vault.save(1, &tokens("fake-token")).unwrap();
    let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
    store.save_account(&User { id: 1, login: "ana".into(), ..Default::default() }).unwrap();
    let mut config = Config::new(dir.path().into());
    config.web = format!("http://{addr}");
    config.api = format!("http://{addr}");
    config.poll_every = Duration::from_millis(50);
    let engine = Arc::new(Engine::start(store.clone(), vault, config));
    (dir, store, engine)
}

#[test]
fn revert_uncertain_answer_recovers_matching_revert_branch_without_repeating() {
    let pulls = json!([{
        "id": 101,
        "number": 101,
        "title": "Revert \"Tighten timeout\"",
        "state": "open",
        "draft": true,
        "merged": false,
        "user": { "id": 1, "login": "ana" },
        "created_at": "2099-01-01T00:00:00Z",
        "head": { "ref": "revert-40-fix-timeout", "sha": "aaa" },
        "base": { "ref": "main", "sha": "bbb" }
    }])
    .to_string();
    let (addr, mutations, stop, server) = run_drop_server(pulls);
    let (_dir, store, engine) = start_against(addr);

    let id = engine.create(1, revert_action()).unwrap();
    until("recovered revert leaves outbox", || store.outbox(None).unwrap().is_empty());

    assert_eq!(mutations.load(Ordering::SeqCst), 1);
    let created: Option<Created> = store.setting(&format!("created:{id}")).unwrap();
    assert_eq!(created, Some(Created { number: 101, repo: "o/r".into(), is_pr: true }));

    drop(engine);
    stop.store(true, Ordering::SeqCst);
    let _ = std::net::TcpStream::connect(addr);
    let _ = server.join();
}

#[test]
fn revert_uncertain_answer_without_revert_branch_marks_unsure_without_repeating() {
    let pulls = json!([{
        "id": 102,
        "number": 102,
        "title": "Revert \"Tighten timeout\"",
        "state": "open",
        "draft": true,
        "merged": false,
        "user": { "id": 1, "login": "ana" },
        "created_at": "2099-01-01T00:00:00Z",
        "head": { "ref": "some-other-branch", "sha": "aaa" },
        "base": { "ref": "main", "sha": "bbb" }
    }])
    .to_string();
    let (addr, mutations, stop, server) = run_drop_server(pulls);
    let (_dir, store, engine) = start_against(addr);

    let id = engine.create(1, revert_action()).unwrap();
    until("uncertain revert marked failed", || {
        store.outbox(None).unwrap().first().is_some_and(|e| e.state == OutboxState::Failed)
    });

    let outbox = store.outbox(None).unwrap();
    assert_eq!(outbox.len(), 1);
    assert_eq!(outbox[0].error.as_deref(), Some(UNSURE));
    assert_eq!(mutations.load(Ordering::SeqCst), 1);
    let created: Option<Created> = store.setting(&format!("created:{id}")).unwrap();
    assert_eq!(created, None);

    drop(engine);
    stop.store(true, Ordering::SeqCst);
    let _ = std::net::TcpStream::connect(addr);
    let _ = server.join();
}
