//! Outbox tests for updating a pull request branch by rebase, maintainer edits, and archiving.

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
use sync::{Action, Config, Edit, Engine};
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

fn run_drop_graphql_server(
    needle: &'static str,
) -> (std::net::SocketAddr, Arc<AtomicUsize>, Arc<AtomicBool>, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let server = {
        let hits = hits.clone();
        let stop = stop.clone();
        thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let req = read_request(&mut stream);
                if req.starts_with("POST /graphql ") && req.contains(needle) {
                    hits.fetch_add(1, Ordering::SeqCst);
                    drop(stream);
                } else {
                    let _ = stream.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n[]",
                    );
                }
            }
        })
    };
    (addr, hits, stop, server)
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
fn rebase_branch_sends_once_with_expected_head_and_rebase_method() {
    let (github, _dir, store, engine) = setup();
    github.on_graphql(
        "updatePullRequestBranch",
        json!({ "data": { "updatePullRequestBranch": { "clientMutationId": null } } }),
    );

    let edit = Edit::RebaseBranch { pull: "PR_42".into(), expected_head: "deadbeef".into() };
    engine.act(1, Action::edit("o/r", 42, edit)).unwrap();
    until("rebase leaves outbox", || store.outbox(None).unwrap().is_empty());

    let mutations: Vec<_> = github
        .requests()
        .into_iter()
        .filter(|r| r.path == "/graphql" && r.body.contains("updatePullRequestBranch"))
        .collect();
    assert_eq!(mutations.len(), 1);
    let body: Value = serde_json::from_str(&mutations[0].body).unwrap();
    assert_eq!(
        body["variables"]["input"],
        json!({ "pullRequestId": "PR_42", "expectedHeadOid": "deadbeef", "updateMethod": "REBASE" })
    );
    drop(engine);
}

#[test]
fn rebase_branch_refusal_keeps_github_sentence_without_repeating() {
    let (github, _dir, store, engine) = setup();
    github.on_graphql(
        "updatePullRequestBranch",
        json!({
            "data": null,
            "errors": [{ "message": "Cannot rebase pull request due to conflicts" }]
        }),
    );

    let edit = Edit::RebaseBranch { pull: "PR_42".into(), expected_head: "deadbeef".into() };
    engine.act(1, Action::edit("o/r", 42, edit)).unwrap();
    until("rebase marked failed", || {
        store.outbox(None).unwrap().first().is_some_and(|e| e.state == OutboxState::Failed)
    });

    let outbox = store.outbox(None).unwrap();
    assert_eq!(outbox.len(), 1);
    assert!(outbox[0].error.as_deref().unwrap_or_default().contains("Cannot rebase pull request due to conflicts"));
    let mutations =
        github.requests().iter().filter(|r| r.path == "/graphql" && r.body.contains("updatePullRequestBranch")).count();
    assert_eq!(mutations, 1);
    drop(engine);
}

#[test]
fn rebase_branch_uncertain_answer_is_not_repeated() {
    let (addr, hits, stop, server) = run_drop_graphql_server("updatePullRequestBranch");
    let (_dir, store, engine) = start_against(addr);

    let edit = Edit::RebaseBranch { pull: "PR_42".into(), expected_head: "deadbeef".into() };
    engine.act(1, Action::edit("o/r", 42, edit)).unwrap();
    until("rebase marked unsure", || {
        store.outbox(None).unwrap().first().is_some_and(|e| e.state == OutboxState::Failed)
    });

    let outbox = store.outbox(None).unwrap();
    assert_eq!(outbox.len(), 1);
    assert_eq!(outbox[0].error.as_deref(), Some(UNSURE));
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    drop(engine);
    stop.store(true, Ordering::SeqCst);
    let _ = std::net::TcpStream::connect(addr);
    let _ = server.join();
}

#[test]
fn maintainer_can_modify_patches_once_and_refusal_keeps_message() {
    let (github, _dir, store, engine) = setup();
    github.on_write("PATCH", "/repos/o/r/pulls/42", 200, json!({ "number": 42, "maintainer_can_modify": false }));

    engine.act(1, Action::edit("o/r", 42, Edit::MaintainerCanModify { allowed: false })).unwrap();
    until("patch leaves outbox", || store.outbox(None).unwrap().is_empty());

    let patches: Vec<_> =
        github.requests().into_iter().filter(|r| r.method == "PATCH" && r.path == "/repos/o/r/pulls/42").collect();
    assert_eq!(patches.len(), 1);
    assert_eq!(serde_json::from_str::<Value>(&patches[0].body).unwrap(), json!({ "maintainer_can_modify": false }));

    github.on_write(
        "PATCH",
        "/repos/o/r/pulls/42",
        422,
        json!({ "message": "Validation Failed", "errors": [{ "message": "Only the author can change this" }] }),
    );
    engine.act(1, Action::edit("o/r", 42, Edit::MaintainerCanModify { allowed: true })).unwrap();
    until("refused patch marked failed", || {
        store.outbox(None).unwrap().first().is_some_and(|e| e.state == OutboxState::Failed)
    });
    let outbox = store.outbox(None).unwrap();
    assert!(outbox[0].error.as_deref().unwrap_or_default().contains("Only the author can change this"));
    drop(engine);
}

#[test]
fn archive_and_unarchive_send_once_and_refusal_keeps_sentence() {
    let (github, _dir, store, engine) = setup();
    github.on_graphql("archivePullRequest", json!({ "data": { "archivePullRequest": { "clientMutationId": null } } }));
    github.on_graphql(
        "unarchivePullRequest",
        json!({ "data": { "unarchivePullRequest": { "clientMutationId": null } } }),
    );

    engine.act(1, Action::edit("o/r", 42, Edit::Archive { pull: "PR_42".into(), archived: true })).unwrap();
    until("archive leaves outbox", || store.outbox(None).unwrap().is_empty());

    engine.act(1, Action::edit("o/r", 42, Edit::Archive { pull: "PR_42".into(), archived: false })).unwrap();
    until("unarchive leaves outbox", || store.outbox(None).unwrap().is_empty());

    let archives: Vec<_> = github
        .requests()
        .into_iter()
        .filter(|r| {
            r.path == "/graphql" && r.body.contains("archivePullRequest") && !r.body.contains("unarchivePullRequest")
        })
        .collect();
    let unarchives: Vec<_> = github
        .requests()
        .into_iter()
        .filter(|r| r.path == "/graphql" && r.body.contains("unarchivePullRequest"))
        .collect();
    assert_eq!(archives.len(), 1);
    assert_eq!(unarchives.len(), 1);
    assert_eq!(
        serde_json::from_str::<Value>(&archives[0].body).unwrap()["variables"]["input"],
        json!({ "pullRequestId": "PR_42" })
    );
    assert_eq!(
        serde_json::from_str::<Value>(&unarchives[0].body).unwrap()["variables"]["input"],
        json!({ "pullRequestId": "PR_42" })
    );

    github.on_graphql(
        "archivePullRequest",
        json!({ "data": null, "errors": [{ "message": "Viewer does not have permission to archive" }] }),
    );
    engine.act(1, Action::edit("o/r", 42, Edit::Archive { pull: "PR_42".into(), archived: true })).unwrap();
    until("refused archive failed", || {
        store.outbox(None).unwrap().first().is_some_and(|e| e.state == OutboxState::Failed)
    });
    assert!(
        store.outbox(None).unwrap()[0]
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("Viewer does not have permission to archive")
    );
    drop(engine);
}

#[test]
fn archive_uncertain_answer_is_not_repeated() {
    let (addr, hits, stop, server) = run_drop_graphql_server("archivePullRequest");
    let (_dir, store, engine) = start_against(addr);

    engine.act(1, Action::edit("o/r", 42, Edit::Archive { pull: "PR_42".into(), archived: true })).unwrap();
    until("archive marked unsure", || {
        store.outbox(None).unwrap().first().is_some_and(|e| e.state == OutboxState::Failed)
    });

    let outbox = store.outbox(None).unwrap();
    assert_eq!(outbox.len(), 1);
    assert_eq!(outbox[0].error.as_deref(), Some(UNSURE));
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    drop(engine);
    stop.store(true, Ordering::SeqCst);
    let _ = std::net::TcpStream::connect(addr);
    let _ = server.join();
}

#[test]
fn leaving_the_queue_and_jumping_send_only_what_github_asks_for() {
    let (github, _dir, _store, engine) = setup();
    github.on_graphql("queuePullRequest", json!({ "data": {} }));
    let edit =
        |queued, jump| Edit::Queue { pull: "PR_7".into(), queued, sha: "abc".into(), branch: "release/1".into(), jump };
    let sent = |name: &str| {
        let all = github.requests().into_iter().filter(|r| r.path == "/graphql" && r.body.contains(name));
        all.map(|r| serde_json::from_str::<Value>(&r.body).unwrap()["variables"]["input"].clone()).collect::<Vec<_>>()
    };
    engine.act(1, Action::edit("o/r", 7, edit(true, true))).unwrap();
    until("the jump", || !sent("enqueuePullRequest").is_empty());
    engine.act(1, Action::edit("o/r", 7, edit(false, false))).unwrap();
    until("leaving", || !sent("dequeuePullRequest").is_empty());
    assert_eq!(
        sent("enqueuePullRequest"),
        [json!({ "pullRequestId": "PR_7", "expectedHeadOid": "abc", "jump": true })]
    );
    assert_eq!(sent("dequeuePullRequest"), [json!({ "id": "PR_7" })]);
}
