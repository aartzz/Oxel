//! Tests for security alert actions, autofix and ensuring secrets are never written to disk.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    models::User,
    security::{DependabotAlert, SecretAlert},
    vault::{MemoryVault, Vault},
};
use serde_json::Value;
use store::{OutboxState, Store};
use sync::{
    Action, Config, Engine, Priority, Want,
    security::{self, AlertChange, AlertKind},
};
use testkit::FakeGitHub;

const REPO: &str = "acme/rocket";
const DEMO_SECRET: &str = "demo-secret-DO-NOT-STORE-7731";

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
        testkit::demo::install(&github);
        let vault = Arc::new(MemoryVault::default());
        let tokens =
            Tokens { access: "demo-1".into(), refresh: None, expires_at: Some(now() + 9999), scopes: String::new() };
        vault.save(1, &tokens).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "mona-dev".into(), ..Default::default() }).unwrap();
        let mut config = Config::new(dir.path().into());
        config.web = github.url();
        config.api = github.url();
        let engine = Engine::start(store.clone(), vault, config);
        Self { github, store, engine, dir }
    }

    fn load(&self, want: Want) {
        let key = want.key();
        self.engine.want(1, want, Priority::Now, 0);
        until("a page", || self.store.page(1, &key).unwrap().is_some());
    }

    fn act(&self, kind: AlertKind, number: u64, change: AlertChange) {
        self.engine.create(1, Action::Alert { repo: REPO.into(), kind, number, change }).unwrap();
    }

    fn sent(&self) {
        until("the change to be sent", || self.store.outbox(Some(1)).unwrap().is_empty());
    }

    fn refused(&self) {
        until("a refusal", || self.store.outbox(Some(1)).unwrap().iter().any(|e| e.state == OutboxState::Failed));
    }

    fn count(&self, method: &str, path: &str) -> usize {
        self.github.requests().iter().filter(|r| r.method == method && r.path == path).count()
    }

    fn dependabot(&self, open: bool) -> Vec<DependabotAlert> {
        self.store.list(1, &security::alerts(REPO, AlertKind::Dependabot, open).key()).unwrap().unwrap()
    }

    fn secrets(&self, open: bool) -> Vec<SecretAlert> {
        self.store.list(1, &security::alerts(REPO, AlertKind::Secret, open).key()).unwrap().unwrap()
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

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn dismiss_refused_reopen_and_assign_dependabot() {
    let world = World::new();
    world.load(security::alerts(REPO, AlertKind::Dependabot, true));
    world.load(security::alerts(REPO, AlertKind::Dependabot, false));
    assert!(world.dependabot(true).iter().any(|a| a.number == 1));

    // (a) Dismissing takes it out of the open list at once, and GitHub agrees after sending.
    let held = world.github.hold();
    world.act(
        AlertKind::Dependabot,
        1,
        AlertChange::Dismiss { reason: "tolerable_risk".into(), comment: "Low exposure".into() },
    );
    assert!(!world.dependabot(true).iter().any(|a| a.number == 1));
    drop(held);
    world.sent();
    until("closed list to include alert 1", || world.dependabot(false).iter().any(|a| a.number == 1));
    assert!(!world.dependabot(true).iter().any(|a| a.number == 1));

    // (c) Reopening moves alert 1 back to the open list.
    world.act(AlertKind::Dependabot, 1, AlertChange::Reopen);
    world.sent();
    until("alert 1 back in open list", || world.dependabot(true).iter().any(|a| a.number == 1));

    // (e) Assigning updates the assignees list.
    world.act(AlertKind::Dependabot, 1, AlertChange::Assign { logins: vec!["ada".into()] });
    world.sent();
    until("assignee ada on alert 1", || {
        world
            .dependabot(true)
            .iter()
            .find(|a| a.number == 1)
            .is_some_and(|a| a.assignees.iter().any(|u| u.login == "ada"))
    });
}

#[test]
fn refused_dismiss_brings_alert_back() {
    let world = World::new();
    world.load(security::alerts(REPO, AlertKind::Dependabot, true));
    assert!(world.dependabot(true).iter().any(|a| a.number == 2));

    // (b) A refused reason brings the alert back.
    let held = world.github.hold();
    world.act(
        AlertKind::Dependabot,
        2,
        AlertChange::Dismiss { reason: "not_a_real_reason".into(), comment: String::new() },
    );
    assert!(!world.dependabot(true).iter().any(|a| a.number == 2));
    drop(held);
    world.refused();
    until("refused alert 2 to come back", || world.dependabot(true).iter().any(|a| a.number == 2));
}

#[test]
fn resolve_secret_and_autofix_code_alert() {
    let world = World::new();
    world.load(security::alerts(REPO, AlertKind::Secret, true));
    world.load(security::alerts(REPO, AlertKind::Secret, false));
    assert!(world.secrets(true).iter().any(|a| a.number == 2));

    // (d) Resolving a secret alert.
    let held = world.github.hold();
    world.act(AlertKind::Secret, 2, AlertChange::Dismiss { reason: "revoked".into(), comment: "Rotated key".into() });
    assert!(!world.secrets(true).iter().any(|a| a.number == 2));
    drop(held);
    world.sent();
    until("secret 2 in resolved list", || world.secrets(false).iter().any(|a| a.number == 2));

    // (f) MakeFix creates autofix and CommitFix posts once to /autofix/commits.
    world.act(AlertKind::Code, 1, AlertChange::MakeFix);
    world.sent();
    let autofix_want = security::autofix(REPO, 1);
    world.load(autofix_want.clone());
    let fix: Value = world.store.page_as(1, &autofix_want.key()).unwrap().unwrap();
    assert_eq!(fix["status"].as_str(), Some("success"));

    world.act(
        AlertKind::Code,
        1,
        AlertChange::CommitFix { branch: "fix/pid-clamp".into(), message: "Clamp dt".into() },
    );
    world.sent();
    assert_eq!(world.count("POST", &format!("/repos/{REPO}/code-scanning/alerts/1/autofix/commits")), 1);
}

#[test]
fn revealed_secret_never_touches_disk() {
    let world = World::new();
    world.load(security::alerts(REPO, AlertKind::Secret, true));
    world.load(security::alerts(REPO, AlertKind::Secret, false));
    world.load(security::alert(REPO, AlertKind::Secret, 1));
    world.load(security::locations(REPO, 1));

    world.act(AlertKind::Secret, 1, AlertChange::Dismiss { reason: "revoked".into(), comment: "Rotated".into() });
    world.sent();
    world.act(AlertKind::Secret, 1, AlertChange::Reopen);
    world.sent();

    let revealed = world.engine.reveal_secret(1, REPO, 1).recv_blocking().unwrap().unwrap();
    assert_eq!(revealed, DEMO_SECRET);

    let mut files = Vec::new();
    collect_files(world.dir.path(), &mut files);
    assert!(!files.is_empty(), "expected files in temp dir");
    for path in files {
        let bytes = fs::read(&path).unwrap();
        assert!(!contains_bytes(&bytes, DEMO_SECRET.as_bytes()), "secret leaked into {}", path.display());
    }
}
