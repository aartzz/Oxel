//! Live updates: the demo server plays GitHub, and `fake_gh.sh` prints the events.
#![cfg(unix)]

use std::{
    fs::OpenOptions,
    io::Write,
    process::Command,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    models::{TimelineEvent, User},
    vault::{MemoryVault, Vault},
};
use store::Store;
use sync::{Config, Engine, Priority, wants};
use testkit::FakeGitHub;

const FAKE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../gh/tests/fake_gh.sh");
const REPO: &str = "acme/rocket";

struct World {
    /// First, so it is dropped before the server it still asks things.
    engine: Engine,
    github: FakeGitHub,
    store: Arc<Store>,
    dir: tempfile::TempDir,
}

impl World {
    /// `events` is what the setting of the fake `gh` says, `None` for a file to write them into.
    fn new(events: Option<&str>) -> Self {
        let github = testkit::demo::start_on(0);
        let dir = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(FAKE, dir.path().join("gh")).unwrap();
        let file = dir.path().join("events").display().to_string();
        let log = dir.path().join("log");
        let conf = format!("server={}\nlog='{}'\nevents='{}'\n", github.url(), log.display(), events.unwrap_or(&file));
        std::fs::write(dir.path().join("fake_gh.conf"), conf).unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "mona-dev".into(), ..Default::default() }).unwrap();
        let vault = Arc::new(MemoryVault::default());
        let tokens =
            Tokens { access: "demo-1".into(), refresh: None, expires_at: Some(now() + 9999), scopes: "repo".into() };
        vault.save(1, &tokens).unwrap();
        let mut config = Config::new(dir.path().into());
        (config.web, config.api) = (github.url(), github.url());
        config.gh = Some(dir.path().join("gh").display().to_string());
        let engine = Engine::start(store.clone(), vault, config);
        engine.set_live(true);
        for want in wants::thread(REPO, 42, true) {
            engine.want(1, want, Priority::Now, 0);
        }
        let world = Self { engine, github, store, dir };
        until("the page", || world.store.page(1, &wants::timeline(REPO, 42).key()).unwrap().is_some());
        world.calm();
        world
    }

    fn event(&self, kind: &str) {
        let mut file = OpenOptions::new().create(true).append(true).open(self.dir.path().join("events")).unwrap();
        writeln!(file, r#"{{"id":"1","type":"com.github.pull_request.{kind}.v1","data":{{}}}}"#).unwrap();
    }

    fn started(&self) -> usize {
        let log = std::fs::read_to_string(self.dir.path().join("log")).unwrap_or_default();
        log.lines().filter(|line| line.starts_with("event listen")).count()
    }

    /// Processes that follow the file with events.
    fn running(&self) -> usize {
        let file = self.dir.path().join("events").display().to_string();
        let found = Command::new("pgrep").args(["-f", &file]).output().unwrap();
        String::from_utf8_lossy(&found.stdout).lines().count()
    }

    fn live(&self) -> bool {
        self.engine.is_live(1, REPO, 42)
    }

    /// Waits until nothing is fetched any more, and forgets what was asked for.
    fn calm(&self) {
        let mut last = usize::MAX;
        until("quiet", || {
            let count = self.github.requests().len();
            thread::sleep(Duration::from_millis(400));
            std::mem::replace(&mut last, count) == count
        });
        self.github.clear_requests();
    }

    fn asked(&self) -> Vec<String> {
        let all = self.github.requests().into_iter().map(|r| r.path);
        all.filter(|path| path.contains(REPO) && path.contains("42")).collect()
    }
}

#[track_caller]
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(20), "waited too long: {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn an_event_brings_the_news_and_the_listener_ends_with_its_page() {
    let world = World::new(None);
    let guard = world.engine.watch_live(1, REPO, 42);
    assert_eq!(world.started(), 0, "not at once");
    until("it listens", || world.live());
    world.calm();

    // Someone else reviews.
    let address = format!("{}/repos/{REPO}/issues/42/comments", world.github.url());
    let sent = Command::new("curl")
        .args([
            "-s",
            "--fail",
            "-H",
            "Authorization: Bearer demo-1",
            "-d",
            r#"{"body":"From another place"}"#,
            &address,
        ])
        .output()
        .unwrap();
    assert!(sent.status.success());
    world.github.clear_requests();
    let start = Instant::now();
    world.event("review.submitted");
    until("the comment", || {
        let all: Vec<TimelineEvent> = world.store.list(1, &wants::timeline(REPO, 42).key()).unwrap().unwrap();
        all.iter().any(|e| e.body.as_deref() == Some("From another place"))
    });
    assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
    world.calm();
    assert!(world.live());

    drop(guard);
    assert!(!world.live());
    until("the process ended", || world.running() == 0);
    assert_eq!(world.started(), 1);
}

#[test]
fn only_what_an_event_is_about_is_asked_for() {
    let world = World::new(None);
    let _guard = world.engine.watch_live(1, REPO, 42);
    until("it listens", || world.live());
    world.calm();
    world.event("merge_conflict");
    until("asked", || !world.asked().is_empty());
    thread::sleep(Duration::from_millis(500));
    let asked = world.asked();
    assert!(asked.iter().all(|path| path.ends_with("/pulls/42")), "{asked:?}");
}

#[test]
fn passing_by_starts_nothing_and_only_three_run() {
    let world = World::new(None);
    drop(world.engine.watch_live(1, REPO, 42));
    let guards: Vec<_> = [42, 41, 40, 39].map(|n| world.engine.watch_live(1, REPO, n)).into();
    until("three listen", || world.started() == 3);
    thread::sleep(Duration::from_millis(500));
    assert_eq!((world.started(), world.live()), (3, false), "the oldest went");
    // Signing out ends them, though their pages are still there.
    world.engine.sign_out(1);
    until("all ended", || world.running() == 0);
    drop(guards);
}

#[test]
fn after_sleep_it_starts_again_and_quitting_ends_it() {
    let world = World::new(None);
    let _guard = world.engine.watch_live(1, REPO, 42);
    until("it listens", || world.live());
    world.engine.woke_up();
    until("again", || world.started() == 2 && world.live());
    until("only one", || world.running() == 1);
    let World { engine, dir, .. } = world;
    drop(_guard);
    drop(engine);
    let file = dir.path().join("events").display().to_string();
    let found = Command::new("pgrep").args(["-f", &file]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&found.stdout), "");
}

#[test]
fn nothing_starts_unless_the_user_wants_it() {
    let world = World::new(None);
    // As an engine is by itself: `World` switches it on.
    let vault = Arc::new(MemoryVault::default());
    let tokens =
        Tokens { access: "demo-1".into(), refresh: None, expires_at: Some(now() + 9999), scopes: "repo".into() };
    vault.save(1, &tokens).unwrap();
    let mut config = Config::new(world.dir.path().into());
    (config.web, config.api) = (world.github.url(), world.github.url());
    config.gh = Some(world.dir.path().join("gh").display().to_string());
    let engine = Engine::start(world.store.clone(), vault, config);
    let _guard = engine.watch_live(1, REPO, 42);
    thread::sleep(Duration::from_millis(3000));
    assert_eq!((world.started(), world.running(), engine.is_live(1, REPO, 42)), (0, 0, false));
}

#[test]
fn switching_it_off_ends_a_listener() {
    let world = World::new(None);
    let _guard = world.engine.watch_live(1, REPO, 42);
    until("it listens", || world.live());
    world.engine.set_live(false);
    assert!(!world.live());
    until("the process ended", || world.running() == 0);
    // Not even for a page that is opened later.
    let _other = world.engine.watch_live(1, REPO, 42);
    thread::sleep(Duration::from_millis(2600));
    assert_eq!((world.started(), world.running()), (1, 0));
}

#[test]
fn quitting_waits_until_no_process_is_left() {
    let world = World::new(None);
    // Its page is still there, and the engine is never dropped.
    let _guard = world.engine.watch_live(1, REPO, 42);
    until("it listens", || world.live());
    assert_eq!(world.running(), 1);
    world.engine.stop_live();
    assert_eq!(world.running(), 0);
}

#[test]
fn an_account_without_events_is_left_alone_for_a_week() {
    let world = World::new(Some("off"));
    let guard = world.engine.watch_live(1, REPO, 42);
    let since = || world.store.setting::<u64>("live_events:1").unwrap();
    until("remembered", || since().is_some());
    assert!(!world.live());
    drop(guard);
    let _guard = world.engine.watch_live(1, REPO, 42);
    thread::sleep(Duration::from_millis(2600));
    assert_eq!(world.started(), 1);
}

#[test]
fn waiting_for_a_subscription_is_not_live() {
    let world = World::new(Some("full"));
    let _guard = world.engine.watch_live(1, REPO, 42);
    until("started", || world.started() == 1);
    thread::sleep(Duration::from_millis(700));
    assert!(!world.live(), "the page has to look by itself");
}
