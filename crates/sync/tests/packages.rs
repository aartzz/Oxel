//! Reading packages from the demo GitHub.
use github::{
    auth::{Tokens, now},
    models::User,
    packages::{Package, PackageKind, PackageVersion},
    vault::{MemoryVault, Vault},
};
use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use store::Store;
use sync::{
    Config, Engine, Priority, Want,
    packages::{self, Owner, PackageAt},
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
}
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(8), "waited too long for: {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn both_lists_and_the_versions_of_an_image_are_saved() {
    let w = World::new();
    let org = Owner::Org("moonbase".into());
    for (owner, kind) in [(Owner::Me, PackageKind::Npm), (org.clone(), PackageKind::Container)] {
        let list = packages::list(&owner, kind);
        w.load(list.clone());
        let saved: Vec<Package> = w.store.list(1, &list.key()).unwrap().unwrap();
        assert_eq!(saved[0].package_type, kind);
    }
    let at = PackageAt { owner: org, kind: PackageKind::Container, name: "cli/base".into() };
    let package = packages::package(&at);
    w.load(package.clone());
    let saved: Package = w.store.page_as(1, &package.key()).unwrap().unwrap();
    assert_eq!(saved.name, at.name);
    let active = packages::versions(&at);
    w.load(active.clone());
    let versions: Vec<PackageVersion> = w.store.list(1, &active.key()).unwrap().unwrap();
    assert_eq!(versions.len(), 14);
    let id = versions[0].id;
    let url = format!("{}{}/versions/{id}", w.github.url(), package.key());
    ureq::delete(url).header("Authorization", "Bearer demo-1").call().unwrap();
    let deleted = packages::deleted_versions(&at).unwrap();
    w.load(deleted.clone());
    let saved: Vec<PackageVersion> = w.store.list(1, &deleted.key()).unwrap().unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].id, id);
    assert!(saved[0].deleted_at.is_some());
}

#[test]
fn a_missing_package_scope_offers_another_sign_in() {
    let w = World::new();
    let want = packages::list(&Owner::Me, PackageKind::Npm);
    let key = want.key();
    w.github.fail_next(
        "GET",
        &key,
        403,
        &[("X-OAuth-Scopes", "repo"), ("X-Accepted-OAuth-Scopes", "read:packages")],
        serde_json::json!({"message":"You need at least read:packages scope to list packages."}),
    );
    w.engine.want(1, want, Priority::Now, 0);
    until("the scope refusal", || w.engine.page_state(1, &key).needs_scope);
}
