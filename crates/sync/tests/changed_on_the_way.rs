//! What shows after a change when an answer from before it is still on its way.

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    models::{Issue, User},
    vault::{MemoryVault, Vault},
};
use store::Store;
use sync::{
    Action, Config, Edit, Engine, Priority, Want,
    automation::Hidden,
    codespace_secrets::{self, UserSecret},
    wants,
};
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
        let github = FakeGitHub::start();
        testkit::demo::install(&github);
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "mona-dev".into(), ..Default::default() }).unwrap();
        let vault = Arc::new(MemoryVault::default());
        let access = "demo-1".into();
        vault
            .save(1, &Tokens { access, refresh: None, expires_at: Some(now() + 9999), scopes: String::new() })
            .unwrap();
        let mut cfg = Config::new(dir.path().into());
        (cfg.web, cfg.api) = (github.url(), github.url());
        Self { engine: Engine::start(store.clone(), vault, cfg), github, store, _dir: dir }
    }

    fn ask(&self, want: &Want) {
        self.engine.want(1, want.clone(), Priority::Now, 0);
    }

    fn loading(&self, want: &Want) -> bool {
        self.engine.page_state(1, &want.key()).loading
    }

    /// How often a page was asked for.
    fn asked(&self, path: &str) -> usize {
        let all = self.github.requests();
        all.iter().filter(|r| r.method == "GET" && r.path.split('?').next() == Some(path)).count()
    }

    fn secrets(&self) -> Vec<String> {
        let saved = sync::automation::saved::<UserSecret>(&self.store, 1, &codespace_secrets::list(), "secrets");
        saved.unwrap_or_default().into_iter().map(|secret| secret.name).collect()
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

#[test]
fn a_list_from_before_a_change_is_asked_for_once_more() {
    let w = World::new();
    let list = codespace_secrets::list();
    let value = Some(Hidden::new("hush-hush"));
    w.engine.save_codespace_secret(1, "API_KEY".into(), value, vec![REPO.into()]).recv_blocking().unwrap().unwrap();
    until("the secret", || w.secrets() == ["API_KEY"] && !w.loading(&list));

    let path = "/user/codespaces/secrets";
    let before = w.asked(path);
    let held = w.github.hold_answer("GET", path);
    w.ask(&list);
    held.wait_until_made();
    // Two changes, and pages that ask on every draw, are still one more request.
    for _ in 0..2 {
        let _ = w.engine.delete_codespace_secret(1, "API_KEY".into()).recv_blocking().unwrap();
        w.ask(&list);
    }
    assert!(w.loading(&list));
    drop(held);
    until("it to be gone", || w.secrets().is_empty());
    until("quiet", || !w.loading(&list));
    thread::sleep(Duration::from_millis(100));
    assert_eq!(w.asked(path) - before, 2);
}

#[test]
fn asking_while_it_is_on_its_way_is_one_request() {
    let w = World::new();
    let list = codespace_secrets::list();
    let held = w.github.hold_answer("GET", "/user/codespaces/secrets");
    w.ask(&list);
    held.wait_until_made();
    (0..20).for_each(|_| w.ask(&list));
    drop(held);
    until("quiet", || !w.loading(&list));
    thread::sleep(Duration::from_millis(100));
    assert_eq!(w.asked("/user/codespaces/secrets"), 1);
}

/// `saved` says whether the issue was open before, so that the outbox asks for it itself.
fn close_while_it_loads(saved: bool) {
    let w = World::new();
    let want = wants::issue(REPO, 42);
    let is_open = || w.store.page_as::<Issue>(1, &want.key()).unwrap().map(|issue| issue.is_open());
    if saved {
        w.ask(&want);
        until("the issue", || is_open() == Some(true) && !w.loading(&want));
    }
    let held = w.github.hold_answer("GET", "/repos/acme/rocket/issues/42");
    w.ask(&want);
    held.wait_until_made();
    w.engine.act(1, Action::edit(REPO, 42, Edit::State { open: false, reason: Some("completed".into()) })).unwrap();
    until("the change to be sent", || w.store.outbox(Some(1)).unwrap().is_empty());
    drop(held);
    let mut reopened = false;
    until("the answers", || {
        reopened |= is_open() == Some(true);
        !w.loading(&want)
    });
    assert!(!reopened, "the old state came back");
    assert_eq!(is_open(), Some(false));
}

#[test]
fn an_older_answer_does_not_bring_back_what_the_outbox_changed() {
    close_while_it_loads(true);
}

#[test]
fn a_page_that_loads_for_the_first_time_has_the_change() {
    close_while_it_loads(false);
}
