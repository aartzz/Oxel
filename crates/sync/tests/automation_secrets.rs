//! What becomes of a secret's value: it reaches GitHub sealed, and nothing of it stays here.

use std::{
    fs,
    path::Path,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    models::User,
    vault::{MemoryVault, Vault},
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use store::Store;
use sync::{
    Config, Engine, Priority,
    automation::{self, Change, Hidden, Kind, Place, Saved, User as For},
    hooks::{HookChange, Secret, Setup},
};
use testkit::FakeGitHub;

const REPO: &str = "mona-dev/website";
/// Found nowhere by accident.
const VALUE: &str = "xq7-Falkenstein-0451";

struct World {
    engine: Engine,
    github: FakeGitHub,
    store: Arc<Store>,
    dir: tempfile::TempDir,
}

impl World {
    /// `at` leads somewhere else than to the demo.
    fn new(at: Option<&str>, read_only: bool) -> Self {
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
        config.api = at.map_or_else(|| github.url(), Into::into);
        config.read_only = read_only;
        let engine = Engine::start(store.clone(), vault, config);
        Self { engine, github, store, dir }
    }

    fn save(&self, account: u64, place: Place, names: &[&str]) -> Saved {
        let values = names.iter().map(|name| (name.to_string(), Hidden::new(VALUE))).collect();
        self.engine.save_values(account, place, Kind::Secret, values).recv_blocking().unwrap()
    }

    /// The hash that the demo made of what it opened.
    fn hash(&self, place: &Place, name: &str) -> Option<String> {
        let want = place.list(Kind::Secret);
        self.engine.want(1, want.clone(), Priority::Now, 0);
        let start = Instant::now();
        loop {
            let all: Vec<Value> = automation::saved(&self.store, 1, &want, "secrets").unwrap_or_default();
            if let Some(hash) = all.iter().find(|s| s["name"] == name).and_then(|s| s["demo_hash"].as_str()) {
                return Some(hash.into());
            }
            if start.elapsed() > Duration::from_secs(8) {
                return None;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Stops everything, and looks into every file that is left.
    fn leaves_nothing(self) {
        let requests = self.github.requests();
        assert!(requests.iter().all(|r| !r.body.contains(VALUE) && !r.path.contains(VALUE)));
        assert!(self.store.outbox(None).unwrap().is_empty());
        let Self { engine, github, store, dir } = self;
        drop((engine, github, store));
        assert!(search(dir.path()) > 0, "there has to be a file to look into");
    }
}

/// How many files don't hold the value, in plain or as base64.
fn search(dir: &Path) -> usize {
    let coded = ["eHE3LUZhbGtlbnN0ZWluLTA0NT", VALUE];
    let mut clean = 0;
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            clean += search(&path);
            continue;
        }
        let bytes = fs::read(&path).unwrap();
        for text in coded {
            let found = bytes.windows(text.len()).any(|w| w == text.as_bytes());
            assert!(!found, "a secret lies in {}", path.display());
        }
        clean += 1;
    }
    clean
}

#[test]
fn a_secret_arrives_whole_and_leaves_nothing_behind() {
    let w = World::new(None, false);
    let hash: String = Sha256::digest(VALUE.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    let places = For::ALL.map(|user| Place::repo(REPO, user));
    for place in places.into_iter().chain([Place::environment(REPO, "production")]) {
        let saved = w.save(1, place.clone(), &["NEW_ONE", "DEPLOY_KEY"]);
        assert_eq!((saved.done.len(), saved.failed), (2, vec![]));
        assert_eq!(w.hash(&place, "NEW_ONE").as_ref(), Some(&hash));
        assert_eq!(w.hash(&place, "DEPLOY_KEY").as_ref(), Some(&hash));
    }
    w.leaves_nothing();
}

#[test]
fn a_refused_secret_leaves_nothing_behind() {
    let w = World::new(None, false);
    let saved = w.save(1, Place::repo(REPO, For::Actions), &["GITHUB_NO", "FINE"]);
    assert_eq!((saved.done.as_slice(), saved.failed.len()), (["FINE".to_string()].as_slice(), 1));
    // Somebody who isn't an admin doesn't even get the key.
    let refused = w.save(1, Place::repo("acme/rocket", For::Actions), &["FINE"]);
    // And nobody is signed in to this account.
    let nobody = w.save(9, Place::repo(REPO, For::Actions), &["FINE"]);
    for saved in [&saved, &refused, &nobody] {
        assert!(!saved.failed.is_empty() && !format!("{saved:?}").contains(VALUE), "{saved:?}");
    }
    w.leaves_nothing();
}

#[test]
fn without_a_connection_a_secret_is_dropped_and_not_kept_for_later() {
    let w = World::new(Some("http://127.0.0.1:9"), false);
    let saved = w.save(1, Place::repo(REPO, For::Actions), &["ONE", "TWO"]);
    assert_eq!((saved.done.len(), saved.failed.len()), (0, 2));
    assert!(saved.failed[0].1.contains("could not reach GitHub"));
    w.leaves_nothing();
}

#[test]
fn read_only_sends_no_secret() {
    let w = World::new(None, true);
    let saved = w.save(1, Place::repo(REPO, For::Actions), &["ONE"]);
    assert!(saved.done.is_empty() && saved.failed[0].1.contains("read-only"));
    // The inbox may ask its own questions meanwhile, and those are sent with POST too.
    let reads =
        |r: &testkit::Recorded| r.method == "GET" || (r.path == "/graphql" && r.body.starts_with(r#"{"query":"query"#));
    assert!(w.github.requests().iter().all(reads));
    w.leaves_nothing();
}

#[test]
fn the_secret_of_a_webhook_leaves_nothing_behind() {
    let world = World::new(None, false);
    let hook = |id: u64| -> Value {
        let path = format!("/repos/{REPO}/hooks/{id}");
        let client = ureq::get(format!("{}{path}", world.github.url())).header("Authorization", "Bearer demo-1");
        serde_json::from_str(&client.call().unwrap().body_mut().read_to_string().unwrap()).unwrap()
    };
    let save = |id, before: Option<&Setup>, setup: &Setup, secret| {
        let change = HookChange::Save { id, before: before.cloned(), setup: setup.clone(), secret };
        world.engine.automate(1, Change::Hook { repo: REPO.into(), change }).recv_blocking().unwrap()
    };
    let hash: String = Sha256::digest(VALUE).iter().map(|b| format!("{b:02x}")).collect();
    let set = || Secret::Set(Hidden::new(VALUE));
    let first = Setup { url: "https://new.example.com/a".into(), ..Default::default() };
    let id = save(None, None, &first, set()).unwrap().unwrap();
    assert_eq!(hook(id)["config"]["demo_hash"], hash.as_str());

    // Another address and other events leave the secret alone. Only "Remove" takes it away.
    let events = vec!["push".into(), "release".into()];
    let second = Setup { url: "https://new.example.com/b".into(), events, ..first.clone() };
    save(Some(id), Some(&first), &second, Secret::Keep).unwrap();
    let now = hook(id);
    assert_eq!((&now["config"]["url"], now["events"].as_array().unwrap().len()), (&second.url.as_str().into(), 2));
    assert_eq!(now["config"]["demo_hash"], hash.as_str());
    let old = save(Some(id), Some(&first), &first, set()).unwrap_err();
    assert!(old.contains("meanwhile") && !old.contains(VALUE));
    save(Some(id), Some(&second), &second, Secret::Remove).unwrap();
    assert!(hook(id)["config"]["secret"].is_null());

    // Here the value goes to GitHub as it is, over https. So only the disk is searched.
    world.engine.want(1, sync::hooks::hooks(REPO), Priority::Now, 0);
    thread::sleep(Duration::from_millis(300));
    assert!(world.store.outbox(None).unwrap().is_empty());
    let World { engine, github, store, dir } = world;
    drop((engine, github, store));
    assert!(search(dir.path()) > 0);
}
