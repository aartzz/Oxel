//! General GitHub search wants against the demo server.

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    find::{CommitHit, CountsAnswer, DiscussionHit, GraphAnswer, PersonHit, RepoHit, TopicHit},
    models::{SearchPage, User},
    vault::{MemoryVault, Vault},
};
use serde::de::DeserializeOwned;
use store::Store;
use sync::{Config, Engine, Priority, Want, find};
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

#[test]
fn each_kind_is_asked_once_and_repositories_page_beyond_thirty() {
    let world = World::new();

    // Repositories: first page has 30 items and a cursor to the second page (>= 45 total for "rocket").
    let first: GraphAnswer<RepoHit> = world.get(find::repositories("rocket", None));
    assert!(first.search.repository_count >= 45);
    assert_eq!(first.search.nodes.len(), 30);
    assert!(first.search.page_info.has_next_page);
    let after = first.search.page_info.end_cursor.clone().unwrap();

    let second: GraphAnswer<RepoHit> = world.get(find::repositories("rocket", Some(&after)));
    assert!(!second.search.nodes.is_empty());
    let first_names: Vec<_> = first.search.nodes.iter().flatten().map(|r| r.card.name_with_owner.clone()).collect();
    assert!(second.search.nodes.iter().flatten().all(|r| !first_names.contains(&r.card.name_with_owner)));

    // Sort and qualifiers filter and order results.
    let sorted: GraphAnswer<RepoHit> = world.get(find::repositories("rocket language:rust sort:stars-asc", None));
    let stars: Vec<u64> = sorted.search.nodes.iter().flatten().map(|r| r.card.stargazer_count).collect();
    assert!(!stars.is_empty());
    assert!(stars.windows(2).all(|w| w[0] <= w[1]));

    // People, discussions, commits, topics: each asked once.
    let people: GraphAnswer<PersonHit> = world.get(find::people("rocket", None));
    assert!(!people.search.nodes.is_empty());

    let discussions: GraphAnswer<DiscussionHit> = world.get(find::discussions("rocket", None));
    assert!(!discussions.search.nodes.is_empty());

    let commits: SearchPage<CommitHit> = world.get(find::commits("rocket sort:author-date-asc", 1));
    assert!(!commits.items.is_empty());

    let topics: SearchPage<TopicHit> = world.get(find::topics("rocket", 1));
    assert!(topics.items.iter().any(|t| t.name == "rocket"));

    let recorded = world.github.requests();
    assert_eq!(recorded.iter().filter(|r| r.path.starts_with("/search/commits")).count(), 1);
    assert_eq!(recorded.iter().filter(|r| r.path.starts_with("/search/topics")).count(), 1);
}

#[test]
fn counts_are_one_graphql_request_and_never_ask_commits_or_code() {
    let world = World::new();
    let before = world.github.requests().len();

    let counts: CountsAnswer = world.get(find::counts("rocket sort:stars-desc"));
    assert!(counts.repositories.repository_count >= 45);
    assert!(counts.users.user_count > 0);
    assert!(counts.discussions.discussion_count > 0);

    let after = world.github.requests();
    let new_requests = &after[before..];
    let graphql_counts = new_requests.iter().filter(|r| r.path == "/graphql" && r.body.contains("FindCounts")).count();
    assert_eq!(graphql_counts, 1);
    assert!(new_requests.iter().all(|r| !r.path.starts_with("/search/commits")));
    assert!(new_requests.iter().all(|r| !r.path.starts_with("/search/code")));
}
