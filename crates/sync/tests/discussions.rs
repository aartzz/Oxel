//! Reading discussions from the demo GitHub.

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    discussions::{About, Comments, Discussion, List},
    models::User,
    vault::{MemoryVault, Vault},
};
use serde_json::Value;
use store::Store;
use sync::{
    Config, Engine, Priority, Want,
    discussions::{Filter, Part, Sort, about, comments, discussion, list},
};
use testkit::FakeGitHub;

const REPO: &str = "acme/rocket";

struct World {
    /// First, so it is dropped before the server it still asks things.
    engine: Engine,
    _github: FakeGitHub,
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
        Self { _github: github, store, engine, _dir: dir }
    }

    fn load(&self, want: Want) {
        let key = want.key();
        self.engine.want(1, want, Priority::Now, 0);
        until("a page", || self.store.page(1, &key).unwrap().is_some());
    }

    fn read(&self, want: Want) -> Value {
        let key = want.key();
        self.load(want);
        self.store.page_as(1, &key).unwrap().unwrap()
    }

    fn numbers(&self, filter: &Filter) -> Vec<u64> {
        List::read(&self.read(list(REPO, filter, None))).unwrap().rows.iter().map(|row| row.number).collect()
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
fn a_list_knows_its_categories_and_filters() {
    let world = World::new();
    let found = About::read(&world.read(about(REPO))).unwrap();
    assert!(found.has_discussions_enabled && found.can_write());
    assert_eq!((found.discussions.total_count, found.pinned_discussions.iter().count()), (12, 2));
    let questions = found.discussion_categories.iter().find(|c| c.is_answerable).unwrap();
    assert_eq!((questions.name.as_str(), questions.emoji().as_str()), ("Q&A", "🙏"));

    assert_eq!(world.numbers(&Filter::default()).len(), 12);
    let category = Some((questions.id.clone(), questions.name.clone()));
    let mut filter = Filter { category, sort: Sort::Newest, ..Default::default() };
    assert_eq!(world.numbers(&filter), [92, 88, 82]);
    filter.answered = Some(true);
    assert_eq!(world.numbers(&filter), [82]);
    (filter.words, filter.answered) = ("engine".into(), None);
    assert_eq!(world.numbers(&filter), [88, 82]);
    let closed = Filter { open: Some(false), ..Default::default() };
    assert_eq!(world.numbers(&closed), [85]);
    let words = Filter { words: "label:telemetry".into(), ..Default::default() };
    assert_eq!(world.numbers(&words), [87]);
}

#[test]
fn a_long_discussion_loads_from_both_ends() {
    let world = World::new();
    let first = Discussion::read(&world.read(discussion(REPO, 86))).unwrap().comments;
    assert_eq!((first.total_count, first.nodes.len(), first.page_info.has_next_page), (120, 50, true));
    let after = Part::After(first.page_info.end_cursor.clone().unwrap());
    let second = Comments::read(&world.read(comments(REPO, 86, &after))).unwrap();
    let last = Comments::read(&world.read(comments(REPO, 86, &Part::Last))).unwrap();
    let ids = |part: &Comments| part.nodes.iter().flatten().map(|c| c.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&second)[0], "DC_86_51");
    assert_eq!((ids(&last)[0].as_str(), ids(&last)[49].as_str()), ("DC_86_71", "DC_86_120"));
    assert!(last.page_info.has_previous_page && !last.page_info.has_next_page);
}

#[test]
fn answers_polls_and_deleted_comments_arrive() {
    let world = World::new();
    let asked = Discussion::read(&world.read(discussion(REPO, 82))).unwrap();
    let answer = asked.answer.unwrap();
    assert!(asked.is_answered == Some(true) && answer.is_answer && answer.body_html.contains("purge_ms"));
    assert_eq!(answer.replies.total_count, 2);
    let poll = Discussion::read(&world.read(discussion(REPO, 83))).unwrap().poll.unwrap();
    assert!(
        poll.viewer_can_vote && poll.options.iter().map(|o| o.total_vote_count).sum::<u64>() == poll.total_vote_count
    );
    let sensors = Discussion::read(&world.read(discussion(REPO, 87))).unwrap();
    let gone = sensors.comments.nodes[0].as_ref().unwrap();
    assert!(gone.deleted_at.is_some() && gone.author.is_none() && gone.replies.nodes.len() == 2);
}

#[test]
fn an_unknown_number_says_so() {
    let world = World::new();
    let want = discussion(REPO, 4040);
    world.engine.want(1, want.clone(), Priority::Now, 0);
    until("an error", || world.engine.page_state(1, &want.key()).error.is_some());
}
