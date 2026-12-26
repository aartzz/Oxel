//! Explore, topic and "New and popular" (trending) wants against the demo server.

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    find::{GraphAnswer, RepoHit, TopicAnswer, TopicHit},
    models::{SearchPage, User},
    profile::ListAnswer,
    vault::{MemoryVault, Vault},
};
use serde::de::DeserializeOwned;
use store::Store;
use sync::{
    Config, Engine, Priority, Want, find,
    profile::{self, List},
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
fn trending_query_caches_for_an_hour_and_filters_by_language() {
    let world = World::new();
    let q = find::trending_query("2020-01-01", None);
    let first: GraphAnswer<RepoHit> = world.get(find::repositories(&q, None), 3600);
    assert!(!first.search.nodes.is_empty());

    // A second look within an hour asks nothing.
    world.github.clear_requests();
    world.engine.want(1, find::repositories(&q, None), Priority::Now, 3600);
    thread::sleep(Duration::from_millis(80));
    assert!(
        !world.github.requests().iter().any(|r| r.body.contains("FindRepositories")),
        "expected cache hit within an hour, got {:?}",
        world.github.requests()
    );

    // Language filter narrows results to that language.
    let rust_q = find::trending_query("2020-01-01", Some("Rust"));
    let rust: GraphAnswer<RepoHit> = world.get(find::repositories(&rust_q, None), 3600);
    assert!(!rust.search.nodes.is_empty());
    assert!(
        rust.search
            .nodes
            .iter()
            .flatten()
            .all(|r| { r.card.primary_language.as_ref().is_some_and(|l| l.name.eq_ignore_ascii_case("Rust")) })
    );
}

#[test]
fn topic_info_featured_topics_and_starred_repo_topics_load() {
    let world = World::new();

    let rocket: TopicAnswer = world.get(find::topic("rocket"), 3600);
    let info = rocket.topic.expect("known topic");
    assert_eq!(info.name, "rocket");
    assert!(!info.related_topics.is_empty());

    let missing: TopicAnswer = world.get(find::topic("unknown-topic-xyz"), 3600);
    assert!(missing.topic.is_none());

    let featured: SearchPage<TopicHit> = world.get(find::featured_topics(), 3600);
    assert!(featured.items.len() >= 12);
    assert!(featured.items.iter().all(|t| t.featured));

    // Profile's StarredRepos query includes topics so Explore can count them without a second query.
    let stars: ListAnswer = world.get(profile::list("mona-dev", List::Stars, None), 3600);
    let repos = stars.owner.and_then(|o| o.repos).expect("starred repos");
    assert!(repos.nodes.iter().flatten().any(|r| !r.topics().is_empty()));
}
