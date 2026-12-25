//! A repository's lists, against the demo server.

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    lists::{ChecksAnswer, ListAnswer},
    models::User,
    vault::{MemoryVault, Vault},
};
use serde::de::DeserializeOwned;
use store::Store;
use sync::{Config, Engine, Priority, Want, lists};
use testkit::FakeGitHub;

const REPO: &str = "acme/rocket";

struct World {
    /// First, so it is dropped before the server it still asks things.
    engine: Engine,
    store: Arc<Store>,
    _github: FakeGitHub,
    _dir: tempfile::TempDir,
}

impl World {
    fn new() -> Self {
        let github = testkit::demo::start_on(0);
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(MemoryVault::default());
        let tokens =
            Tokens { access: "demo-1".into(), refresh: None, expires_at: Some(now() + 9999), scopes: String::new() };
        vault.save(1, &tokens).unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "mona-dev".into(), ..Default::default() }).unwrap();
        let mut config = Config::new(dir.path().into());
        config.web = github.url();
        config.api = github.url();
        config.poll_every = Duration::from_secs(60);
        let engine = Engine::start(store.clone(), vault, config);
        Self { engine, store, _github: github, _dir: dir }
    }

    fn get<T: DeserializeOwned>(&self, want: Want) -> T {
        let key = want.key();
        self.engine.want(1, want, Priority::Now, 0);
        let start = Instant::now();
        loop {
            if let Some(answer) = self.store.page_as(1, &key).unwrap() {
                return answer;
            }
            let error = self.engine.page_state(1, &key).error;
            assert!(error.is_none() && start.elapsed() < Duration::from_secs(20), "{error:?}");
            thread::sleep(Duration::from_millis(10));
        }
    }
}

fn search(what: &str) -> lists::Search {
    let text = |state: &str| format!("repo:{REPO} {what} {state} sort:created-desc");
    lists::Search {
        text: text("state:open"),
        open: text("state:open"),
        closed: text("state:closed"),
        ..Default::default()
    }
}

#[test]
fn pages_follow_each_other_and_only_the_first_has_the_counts() {
    let world = World::new();
    let search = search("is:pr");
    let first: ListAnswer = world.get(lists::page(REPO, true, &search, None));
    let open = first.open.as_ref().unwrap().issue_count;
    assert_eq!(open, first.list.issue_count);
    assert!(first.closed.is_some() && first.repository.is_some());
    let numbers = |answer: &ListAnswer| answer.list.nodes.iter().flatten().map(|i| i.number).collect::<Vec<_>>();
    assert_eq!(numbers(&first).len(), 25);

    let after = first.list.page_info.end_cursor.clone().unwrap();
    let second: ListAnswer = world.get(lists::page(REPO, true, &search, Some(&after)));
    assert!(second.open.is_none() && second.repository.is_none());
    assert_eq!(numbers(&second).len() as u64, open - 25);
    assert!(numbers(&second).iter().all(|n| !numbers(&first).contains(n)));

    let checks: ChecksAnswer = world.get(lists::checks(&search, None));
    let numbers_of_checks: Vec<_> = checks.list.iter().map(|c| c.number).collect();
    assert_eq!(numbers_of_checks, numbers(&first));
    // The first attempt failed, and the second one counts.
    let count = checks.list.iter().next().unwrap().checks().unwrap();
    assert_eq!((count.passed, count.total), (11, Some(11)));
}

#[test]
fn filters_narrow_the_list_down() {
    let world = World::new();
    let search = search("is:issue label:bug author:mona-dev");
    let answer: ListAnswer = world.get(lists::page(REPO, false, &search, None));
    let items: Vec<_> = answer.list.nodes.iter().flatten().collect();
    assert!(!items.is_empty());
    assert!(items.iter().all(|i| i.is_open() && i.author.as_ref().unwrap().login == "mona-dev"));
    assert_eq!(answer.repository.unwrap().pinned_issues.iter().count(), 1);
}
