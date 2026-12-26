//! Home activity feed wants and batched repository cards against the demo server.

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    feed::{Event, EventKind, FeedReposAnswer},
    models::User,
    vault::{MemoryVault, Vault},
};
use serde::de::DeserializeOwned;
use store::Store;
use sync::{
    Config, Engine, Priority, Want,
    feed::{self, MAX_AGE, card_repos, group_events},
};
use testkit::FakeGitHub;

struct World {
    engine: Engine,
    store: Arc<Store>,
    github: FakeGitHub,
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
        Self { engine, store, github, _dir: dir }
    }

    fn get<T: DeserializeOwned>(&self, want: Want, max_age: u64) -> T {
        let key = want.key();
        self.engine.want(1, want, Priority::Now, max_age);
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

#[test]
fn received_events_group_all_ten_kinds_and_cache_for_five_minutes() {
    let world = World::new();
    let events: Vec<Event> = world.get(feed::received_events("mona-dev"), MAX_AGE);
    assert_eq!(events.len(), 40);

    let groups = group_events(&events);
    // All 10 kinds are represented after filtering unknowns, branch creates, and non-release bots.
    for kind in [
        EventKind::Watch,
        EventKind::Fork,
        EventKind::CreateRepo,
        EventKind::Release,
        EventKind::Public,
        EventKind::PullRequest,
        EventKind::Issues,
        EventKind::Member,
        EventKind::Discussion,
        EventKind::Push,
    ] {
        assert!(groups.iter().any(|g| g.kind == kind), "missing {kind:?}");
    }
    // Non-release bot is filtered out; release bot is kept.
    assert!(groups.iter().all(|g| !g.actors().contains(&"dependabot[bot]")));
    assert!(groups.iter().any(|g| g.kind == EventKind::Release && g.actors().contains(&"release-bot[bot]")));

    // A second look within 5 minutes asks no received_events request.
    world.github.clear_requests();
    world.engine.want(1, feed::received_events("mona-dev"), Priority::Now, MAX_AGE);
    thread::sleep(Duration::from_millis(80));
    let feed_hits = world.github.requests().into_iter().filter(|r| r.path.contains("/received_events")).count();
    assert_eq!(feed_hits, 0);

    // Repository cards for all visible groups come from ONE GraphQL request.
    let repos = card_repos(&groups);
    assert!(repos.len() > 2);
    world.github.clear_requests();
    let cards: FeedReposAnswer = world.get(feed::repo_cards(&repos).unwrap(), MAX_AGE);
    assert!(!cards.is_empty());
    let card_reqs = world.github.requests().into_iter().filter(|r| r.body.contains("query FeedRepos")).count();
    assert_eq!(card_reqs, 1);
}

#[test]
fn a_repository_that_is_gone_does_not_cost_the_cards_of_the_others() {
    let world = World::new();
    let asked = ["acme/gone".to_string(), "acme/rocket".to_string()];
    let cards: FeedReposAnswer = world.get(feed::repo_cards(&asked).unwrap(), MAX_AGE);
    let names: Vec<_> = cards.into_values().flatten().map(|c| c.name_with_owner).collect();
    assert_eq!(names, ["acme/rocket"]);
}
