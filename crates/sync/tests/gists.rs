//! Tests for gists, on the demo GitHub: each change shows at once, is sent once, and goes away if refused.

use std::{
    sync::{Arc, mpsc::Sender},
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    gists::{Gist, GistStars},
    models::{Comment, User},
    vault::{MemoryVault, Vault},
};
use serde_json::json;
use store::{OutboxState, Store};
use sync::{
    Action, Config, Created, Engine, Priority, Want,
    gists::{self, FileChange, GistChange},
};
use testkit::FakeGitHub;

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
        Self { github, store, engine, _dir: dir }
    }

    fn load(&self, want: Want) {
        let key = want.key();
        self.engine.want(1, want, Priority::Now, 0);
        until("a page", || self.store.page(1, &key).unwrap().is_some());
    }

    fn list(&self, want: &Want) -> Vec<Gist> {
        self.store.list(1, &want.key()).unwrap().unwrap()
    }

    /// Loads the user's list, and the gist whose description is `about` from `want`.
    fn find(&self, want: Want, about: &str) -> Gist {
        self.load(want.clone());
        let found = self.list(&want).into_iter().find(|g| g.title() == about).unwrap();
        self.load(gists::gist(&found.id, None));
        self.gist(&found.id)
    }

    fn gist(&self, id: &str) -> Gist {
        self.store.page_as(1, &gists::gist(id, None).key()).unwrap().unwrap()
    }

    fn comments(&self, id: &str) -> Vec<Comment> {
        self.store.list(1, &gists::comments(id).key()).unwrap().unwrap()
    }

    fn act(&self, change: GistChange) -> u64 {
        self.engine.create(1, Action::Gist { change }).unwrap()
    }

    /// Like `act`, but GitHub answers only when the guard is dropped: for looking at what shows until then.
    #[must_use]
    fn act_held(&self, change: GistChange) -> Sender<()> {
        let held = self.github.hold();
        self.act(change);
        held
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

    fn created(&self, entry: u64) -> String {
        self.sent();
        let created: Created = self.store.setting(&format!("created:{entry}")).unwrap().unwrap();
        created.repo.strip_prefix("mona-dev/").unwrap().to_string()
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

const RETRY: &str = "Retry with a growing wait";

#[test]
fn a_new_gist_gets_its_number_and_shows_in_the_list() {
    let world = World::new();
    world.load(gists::mine());
    let files = vec![("a.rs".to_string(), "fn a() {}\n".to_string()), ("b.md".into(), "# B".into())];
    let entry = world.act(GistChange::Create { description: "Two files".into(), public: false, files });
    let id = world.created(entry);
    let gist = world.list(&gists::mine()).into_iter().find(|g| g.id == id).unwrap();
    assert_eq!((gist.title(), gist.public, gist.files.len()), ("Two files", false, 2));
    assert_eq!(world.count("POST", "/gists"), 1);

    let empty = vec![("a.txt".to_string(), String::new())];
    world.act(GistChange::Create { description: "Empty".into(), public: false, files: empty });
    world.refused();
    assert!(!world.list(&gists::mine()).iter().any(|g| g.title() == "Empty"));
}

#[test]
fn a_gist_changes_its_files() {
    let world = World::new();
    let gist = world.find(gists::mine(), RETRY);
    assert_eq!((gist.files.len(), gist.history.len()), (2, 2));
    let same = |name: &str| FileChange { name: name.into(), new_name: None, content: None, delete: false };
    let files = vec![
        FileChange { new_name: Some("wait.rs".into()), content: Some("fn wait() {}\n".into()), ..same("backoff.rs") },
        FileChange { delete: true, ..same("notes.md") },
        FileChange { content: Some("new".into()), ..same("new.txt") },
    ];
    world.act(GistChange::Edit { id: gist.id.clone(), description: "Wait".into(), files });
    let check = |gist: &Gist| {
        assert_eq!(gist.files.keys().collect::<Vec<_>>(), ["new.txt", "wait.rs"]);
        assert_eq!(gist.files["wait.rs"].content.as_deref(), Some("fn wait() {}\n"));
        assert_eq!(gist.description, "Wait");
    };
    check(&world.gist(&gist.id));
    assert_eq!(world.list(&gists::mine()).iter().filter(|g| g.title() == "Wait").count(), 1);
    world.sent();
    check(&world.gist(&gist.id));
    assert_eq!(world.gist(&gist.id).history.len(), 3);
    assert_eq!(world.count("PATCH", &format!("/gists/{}", gist.id)), 1);
}

#[test]
fn a_refused_edit_is_taken_back() {
    let world = World::new();
    let gist = world.find(gists::mine(), RETRY);
    let blank = FileChange { name: "notes.md".into(), new_name: None, content: Some(" ".into()), delete: false };
    let held = world.act_held(GistChange::Edit { id: gist.id.clone(), description: "No".into(), files: vec![blank] });
    assert_eq!(world.gist(&gist.id).description, "No");
    drop(held);
    world.refused();
    until("the old gist", || world.gist(&gist.id) == gist);
    until("the old list", || world.list(&gists::mine()).iter().any(|g| g.title() == RETRY));
}

#[test]
fn a_deleted_gist_leaves_the_list_and_comes_back_if_refused() {
    let world = World::new();
    let gist = world.find(gists::mine(), RETRY);
    let path = format!("/gists/{}", gist.id);
    let there = || world.list(&gists::mine()).iter().any(|g| g.id == gist.id);
    world.github.fail_next("DELETE", &path, 403, &[], json!({ "message": "Forbidden" }));
    let held = world.act_held(GistChange::Delete { id: gist.id.clone() });
    assert!(!there());
    drop(held);
    world.refused();
    until("the gist to come back", there);

    for entry in world.store.outbox(Some(1)).unwrap() {
        world.engine.discard(&entry).unwrap();
    }
    world.act(GistChange::Delete { id: gist.id.clone() });
    world.sent();
    assert!(!there());
    assert_eq!(world.count("DELETE", &path), 2);
}

#[test]
fn stars_count_at_once() {
    let world = World::new();
    let gist = world.find(gists::public(), "Meeting notes template");
    let want = gists::stars("ada", &gist.id);
    world.load(want.clone());
    world.load(gists::starred());
    let head = || GistStars::read(&world.store.page_as(1, &want.key()).unwrap().unwrap()).unwrap();
    assert_eq!((head().stargazer_count, head().viewer_has_starred), (3, false));
    let star = |on| GistChange::Star { owner: "ada".into(), id: gist.id.clone(), on };
    world.act(star(true));
    assert_eq!((head().stargazer_count, head().viewer_has_starred), (4, true));
    world.sent();
    assert!(world.list(&gists::starred()).iter().any(|g| g.id == gist.id));
    world.act(star(false));
    assert_eq!((head().stargazer_count, head().viewer_has_starred), (3, false));
    assert!(!world.list(&gists::starred()).iter().any(|g| g.id == gist.id));
    world.sent();
    assert_eq!(world.count("PUT", &format!("/gists/{}/star", gist.id)), 1);
}

#[test]
fn a_fork_is_the_users_own() {
    let world = World::new();
    let gist = world.find(gists::public(), "Meeting notes template");
    world.load(gists::forks(&gist.id));
    let id = world.created(world.act(GistChange::Fork { id: gist.id.clone() }));
    assert!(world.list(&gists::forks(&gist.id)).iter().any(|g| g.id == id));
    world.load(gists::gist(&id, None));
    assert_eq!(world.gist(&id).fork_of.unwrap().id, gist.id);

    let own = world.find(gists::mine(), RETRY);
    world.act(GistChange::Fork { id: own.id });
    world.refused();
}

#[test]
fn comments_come_and_go() {
    let world = World::new();
    let gist = world.find(gists::mine(), RETRY);
    world.load(gists::comments(&gist.id));
    assert_eq!(world.comments(&gist.id).len(), 2);
    let held = world.act_held(GistChange::Comment { id: gist.id.clone(), body: "Third".into() });
    let last = world.comments(&gist.id).pop().unwrap();
    assert_eq!((last.id, last.body.as_deref(), last.user.unwrap().login.as_str()), (0, Some("Third"), "mona-dev"));
    drop(held);
    world.sent();
    let all = world.comments(&gist.id);
    let last = all.last().unwrap();
    assert!(all.len() == 3 && last.id != 0);
    assert_eq!(world.count("POST", &format!("/gists/{}/comments", gist.id)), 1);
    world.act(GistChange::DeleteComment { id: gist.id.clone(), comment: last.id });
    assert_eq!(world.comments(&gist.id).len(), 2);
    world.sent();
    assert_eq!(world.comments(&gist.id).len(), 2);

    world.act(GistChange::Comment { id: gist.id.clone(), body: "fail422".into() });
    world.refused();
    until("the comment to go", || world.comments(&gist.id).len() == 2);
}

#[test]
fn a_revision_shows_what_was() {
    let world = World::new();
    let gist = world.find(gists::mine(), RETRY);
    let first = gists::gist(&gist.id, Some(&gist.history[1].version));
    world.load(first.clone());
    let first: Gist = world.store.page_as(1, &first.key()).unwrap().unwrap();
    assert_eq!(first.files.keys().collect::<Vec<_>>(), ["backoff.rs"]);
}
