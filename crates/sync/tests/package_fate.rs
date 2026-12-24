//! Deleting, restoring and tidying up packages against the demo GitHub.

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    models::User,
    packages::{Package, PackageKind, PackageVersion},
    vault::{MemoryVault, Vault},
};
use serde_json::json;
use store::Store;
use sync::{
    Config, Engine, Priority, Want,
    package_fate::{PackageFate, PackageOutcome as Outcome, deleted_packages},
    package_tidy::{End, Tidying, untagged},
    packages::{self, Owner, PackageAt},
};
use testkit::FakeGitHub;

struct World {
    /// First, so it is dropped before the server it still asks things.
    engine: Engine,
    github: FakeGitHub,
    store: Arc<Store>,
    dir: tempfile::TempDir,
}

fn engine(github: &FakeGitHub, store: &Arc<Store>, dir: &tempfile::TempDir) -> Engine {
    let vault = Arc::new(MemoryVault::default());
    let tok = Tokens { access: "demo-1".into(), refresh: None, expires_at: Some(now() + 9999), scopes: String::new() };
    vault.save(1, &tok).unwrap();
    let mut cfg = Config::new(dir.path().into());
    (cfg.web, cfg.api) = (github.url(), github.url());
    Engine::start(store.clone(), vault, cfg)
}

impl World {
    fn new() -> Self {
        let github = FakeGitHub::start();
        testkit::demo::install(&github);
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "mona-dev".into(), ..Default::default() }).unwrap();
        Self { engine: engine(&github, &store, &dir), github, store, dir }
    }

    fn load(&self, want: Want) {
        let key = want.key();
        self.engine.want(1, want, Priority::Now, 0);
        until("page", || self.store.page(1, &key).unwrap().is_some());
    }

    fn versions(&self, at: &PackageAt) -> Vec<PackageVersion> {
        self.store.list(1, &packages::versions(at).key()).unwrap().unwrap()
    }

    fn decide(&self, at: &PackageAt, fate: PackageFate) -> Outcome {
        self.engine.decide_package(1, at.clone(), fate).recv_blocking().unwrap()
    }

    /// The paths that were deleted.
    fn deletes(&self) -> Vec<String> {
        self.github.requests().into_iter().filter(|r| r.method == "DELETE").map(|r| r.path).collect()
    }

    fn ended(&self) -> Tidying {
        until("the end", || self.engine.tidying(1).is_some_and(|run| run.end.is_some()));
        self.engine.tidying(1).unwrap()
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

fn base() -> PackageAt {
    PackageAt { owner: Owner::Org("moonbase".into()), kind: PackageKind::Container, name: "cli/base".into() }
}

fn path(id: u64) -> String {
    format!("/orgs/moonbase/packages/container/cli%2Fbase/versions/{id}")
}

#[test]
fn a_version_goes_once_and_comes_back() {
    let (w, at) = (World::new(), base());
    w.load(packages::versions(&at));
    let id = w.versions(&at)[0].id;
    assert_eq!(w.decide(&at, PackageFate::Delete { version: Some(id) }), Outcome::Done);
    assert!(w.versions(&at).iter().all(|v| v.id != id), "it's gone at once");
    let gone = packages::deleted_versions(&at).unwrap().key();
    let listed = || w.store.list::<PackageVersion>(1, &gone).unwrap().unwrap_or_default().iter().any(|v| v.id == id);
    until("the deleted one", listed);

    assert_eq!(w.decide(&at, PackageFate::Restore { version: Some(id) }), Outcome::Done);
    until("it to be back", || w.versions(&at).iter().any(|v| v.id == id) && !listed());
    assert_eq!(w.deletes(), [path(id)]);
}

#[test]
fn a_package_goes_and_oxel_remembers_it_until_it_is_back() {
    let (w, at) = (World::new(), base());
    let list = packages::list(&at.owner, at.kind);
    w.load(list.clone());
    let listed = || w.store.list::<Package>(1, &list.key()).unwrap().unwrap().iter().any(|p| p.name == at.name);
    assert!(listed());
    assert_eq!(w.decide(&at, PackageFate::Delete { version: None }), Outcome::Done);
    assert!(!listed());
    assert_eq!(deleted_packages(&w.store, 1).iter().map(|gone| &gone.at).collect::<Vec<_>>(), [&at]);

    assert_eq!(w.decide(&at, PackageFate::Restore { version: None }), Outcome::Done);
    assert!(deleted_packages(&w.store, 1).is_empty());
    until("it to be back", listed);
}

#[test]
fn a_refusal_is_told_and_changes_nothing() {
    let (w, at) = (World::new(), base());
    w.load(packages::versions(&at));
    let id = w.versions(&at)[0].id;
    w.github.fail_next("DELETE", &path(id), 400, &[], json!({ "message": "more than 5000 downloads" }));
    let Outcome::Refused(why) = w.decide(&at, PackageFate::Delete { version: Some(id) }) else { panic!() };
    assert!(why.contains("5000 downloads"));
    assert!(w.versions(&at).iter().any(|v| v.id == id));
}

#[test]
fn without_a_clear_answer_nothing_is_sent_again_not_even_after_a_restart() {
    let (mut w, at) = (World::new(), base());
    let whole = "/orgs/moonbase/packages/container/cli%2Fbase";
    w.github.fail_next("DELETE", whole, 502, &[], json!({ "message": "boom" }));
    assert_eq!(w.decide(&at, PackageFate::Delete { version: None }), Outcome::Unknown);
    assert!(deleted_packages(&w.store, 1).is_empty(), "nobody knows whether it's gone");
    w.engine = engine(&w.github, &w.store, &w.dir);
    thread::sleep(Duration::from_millis(1500));
    assert_eq!(w.deletes(), [whole]);
}

#[test]
fn tidying_leaves_every_tag_alone_even_one_that_came_meanwhile() {
    let (w, at) = (World::new(), base());
    w.load(packages::versions(&at));
    let all = w.versions(&at);
    let old = untagged(at.kind, &all, |_| true);
    let tagged: Vec<_> = all.iter().filter(|v| v.tags().is_some_and(|t| !t.is_empty())).cloned().collect();
    assert!(!tagged.is_empty() && old.len() > 3);

    // One that has a tag by the time its turn comes, two that go, and all with tags.
    let late = json!({ "id": old[0].id, "name": old[0].name,
        "metadata": { "package_type": "container", "container": { "tags": ["v9"] } } });
    w.github.fail_next("GET", &path(old[0].id), 200, &[], late);
    let mut asked = tagged.clone();
    asked.extend_from_slice(&old[..3]);
    let start = Instant::now();
    assert!(w.engine.tidy_up(1, at.clone(), &asked));
    assert!(!w.engine.tidy_up(1, at.clone(), &asked), "one at a time");
    let run = w.ended();
    assert_eq!((run.total, run.deleted, run.left_alone, run.end), (3, 2, 1, Some(End::Finished)));
    assert!(start.elapsed() >= Duration::from_secs(2), "one per second");
    assert_eq!(w.deletes(), [path(old[1].id), path(old[2].id)]);

    assert!(!w.engine.tidy_up(1, at, &tagged), "nothing without a tag, nothing to do");
}

#[test]
fn stop_and_quitting_end_it() {
    let (mut w, at) = (World::new(), base());
    w.load(packages::versions(&at));
    let old = untagged(at.kind, &w.versions(&at), |_| true);
    assert!(w.engine.tidy_up(1, at.clone(), &old));
    until("the first", || w.engine.tidying(1).unwrap().deleted == 1);
    w.engine.stop_tidying(1);
    assert_eq!((w.ended().deleted, w.ended().end), (1, Some(End::Stopped)));

    assert!(w.engine.tidy_up(1, at, &old[1..]));
    until("the second", || w.deletes().len() == 2);
    w.engine = engine(&w.github, &w.store, &w.dir);
    thread::sleep(Duration::from_millis(1500));
    assert_eq!(w.deletes().len(), 2);
    assert_eq!(w.engine.tidying(1), None);
}

#[test]
fn tidying_goes_past_one_that_github_keeps_and_ends_when_it_isnt_clear() {
    let (w, at) = (World::new(), base());
    w.load(packages::versions(&at));
    let old = untagged(at.kind, &w.versions(&at), |_| true);
    w.github.fail_next("DELETE", &path(old[0].id), 400, &[], json!({ "message": "too popular" }));
    w.github.fail_next("DELETE", &path(old[1].id), 502, &[], json!({ "message": "boom" }));
    assert!(w.engine.tidy_up(1, at, &old));
    let run = w.ended();
    assert_eq!((run.deleted, run.kept.len(), run.end), (0, 1, Some(End::Unknown)));
    assert_eq!(w.deletes().len(), 2);
}
