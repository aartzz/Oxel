//! Reading and changing discussions on the demo GitHub.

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
use store::{OutboxState, Store};
use sync::{
    Action, Config, Created, Engine, Priority, Want,
    discussions::{DiscussionChange, Filter, PENDING, Part, Sort, about, comments, discussion, list},
};
use testkit::FakeGitHub;

const REPO: &str = "acme/rocket";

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

/// What a reader sees of a discussion: neither times nor GitHub's HTML, which only come with its answer.
fn seen(comment: &github::discussions::Comment) -> String {
    let c = comment;
    let author = c.author.as_ref().map(|a| a.login.as_str());
    let reactions: Vec<_> = c
        .reaction_groups
        .iter()
        .filter(|g| g.reactors.total_count > 0)
        .map(|g| (&g.content, g.reactors.total_count, g.viewer_has_reacted))
        .collect();
    let replies: Vec<_> = c.replies.nodes.iter().flatten().map(seen).collect();
    format!(
        "{author:?} {:?} gone {} hidden {:?} answer {} votes {} {} {reactions:?} {replies:?}",
        c.body,
        c.deleted_at.is_some(),
        c.is_minimized.then_some(&c.minimized_reason),
        c.is_answer,
        c.upvote_count,
        c.viewer_has_upvoted,
    )
}

impl World {
    fn one(&self, number: u64) -> Discussion {
        let page = self.store.page_as::<Value>(1, &discussion(REPO, number).key()).unwrap().unwrap();
        Discussion::read(&page).unwrap()
    }

    fn seen(&self, number: u64) -> Vec<String> {
        let d = self.one(number);
        let labels: Vec<_> = d.labels.iter().map(|l| l.name.clone()).collect();
        let mut all = vec![format!(
            "{} {:?} {} closed {} {:?} locked {} votes {} {} {} answered {:?} {labels:?} {} comments",
            d.title,
            d.body,
            d.category.slug,
            d.closed,
            d.state_reason.filter(|_| d.closed),
            d.locked,
            d.upvote_count,
            d.viewer_has_upvoted,
            d.viewer_subscription,
            d.is_answered,
            d.comments.total_count,
        )];
        all.extend(d.answer.iter().map(|a| format!("{} {}", a.id, a.is_answer)));
        all.extend(d.poll.iter().flat_map(|p| {
            p.options.iter().map(|o| {
                format!("{} {} {} of {}", o.option, o.total_vote_count, o.viewer_has_voted, p.total_vote_count)
            })
        }));
        all.extend(d.comments.nodes.iter().flatten().map(seen));
        all
    }

    fn change(&self, number: u64, change: DiscussionChange) {
        self.engine.create(1, Action::Discussion { repo: REPO.into(), number, change }).unwrap();
    }

    fn sent(&self) {
        until("the change to be sent", || self.store.outbox(Some(1)).unwrap().is_empty());
    }

    /// The change shows before GitHub hears of it, and GitHub's own answer says the same afterwards.
    #[track_caller]
    fn agrees(&self, number: u64, change: DiscussionChange) {
        self.load(discussion(REPO, number));
        let before = self.seen(number);
        let held = self.github.hold();
        let what = format!("{change:?}");
        self.change(number, change);
        let shown = self.seen(number);
        assert_ne!(before, shown, "{what} shows at once");
        drop(held);
        self.sent();
        assert_eq!(shown, self.seen(number), "{what} looks the same on GitHub");
    }
}

#[test]
fn changes_of_comments_agree_with_github() {
    use DiscussionChange::*;
    let world = World::new();
    let id = |s: &str| s.to_string();
    world.agrees(82, Comment { discussion: id("D_82"), reply_to: None, body: id("Thanks!") });
    world.agrees(82, Comment { discussion: id("D_82"), reply_to: Some(id("DC_82_1")), body: id("1.4") });
    world.agrees(82, ChangeComment { comment: id("DC_82_3"), body: id("That fixed it.") });
    world.agrees(82, DeleteComment { comment: id("DC_82_4") });
    world.agrees(82, Upvote { on: id("DC_82_3"), up: true });
    world.agrees(82, Upvote { on: id("DC_82_3"), up: false });
    world.agrees(82, React { on: id("DC_82_2"), content: id("ROCKET"), add: true });
    world.agrees(82, React { on: id("DC_82_2"), content: id("ROCKET"), add: false });
    world.agrees(82, Hide { comment: id("DC_82_1"), reason: Some(id("OUTDATED")) });
    world.agrees(82, Hide { comment: id("DC_82_1"), reason: None });
}

#[test]
fn answers_and_votes_agree_with_github() {
    use DiscussionChange::*;
    let world = World::new();
    let id = |s: &str| s.to_string();
    world.agrees(82, Answer { comment: id("DC_82_2"), on: false });
    world.agrees(82, Answer { comment: id("DC_82_1"), on: true });
    // One with a reply stays as a gap, one without goes.
    world.agrees(82, DeleteComment { comment: id("DC_82_2") });
    world.agrees(92, Answer { comment: id("DC_92_1"), on: true });
    world.agrees(92, DeleteComment { comment: id("DC_92_1") });

    let option = world_option(&world);
    world.agrees(83, Vote { option });
    assert!(!world.one(83).poll.unwrap().viewer_can_vote);
}

#[test]
fn changes_of_a_discussion_agree_with_github() {
    use DiscussionChange::*;
    let world = World::new();
    world.load(about(REPO));
    let id = |s: &str| s.to_string();
    let label = |name: &str| serde_json::json!({ "id": format!("L_{name}"), "name": name, "color": "ededed" });
    world.agrees(91, Upvote { on: id("D_91"), up: false });
    let edit = |title: Option<&str>, body: Option<&str>, category: Option<&str>| Edit {
        discussion: id("D_91"),
        title: title.map(id),
        body: body.map(id),
        category: category.map(id),
    };
    world.agrees(91, edit(Some("Ideas for 1.5"), Some("One for each"), None));
    world.agrees(91, edit(None, None, Some("DIC_general")));
    world.agrees(91, Close { discussion: id("D_91"), reason: id("OUTDATED") });
    world.agrees(91, Reopen { discussion: id("D_91") });
    world.agrees(91, Lock { discussion: id("D_91"), on: true });
    world.agrees(91, Lock { discussion: id("D_91"), on: false });
    world.agrees(91, Subscribe { discussion: id("D_91"), state: id("IGNORED") });
    let added = vec![id("L_bug")];
    world.agrees(
        91,
        Labels { discussion: id("D_91"), labels: vec![label("bug")], added: added.clone(), removed: vec![] },
    );
    world.agrees(91, Labels { discussion: id("D_91"), labels: vec![], added: vec![], removed: added });
}

fn world_option(world: &World) -> String {
    world.load(discussion(REPO, 83));
    world.one(83).poll.unwrap().options.iter().nth(1).unwrap().id.clone()
}

#[test]
fn a_comment_joins_the_end_of_a_long_discussion() {
    let world = World::new();
    world.load(discussion(REPO, 86));
    world.load(comments(REPO, 86, &Part::Last));
    let last = || {
        let page = world.store.page_as::<Value>(1, &comments(REPO, 86, &Part::Last).key()).unwrap().unwrap();
        Comments::read(&page).unwrap()
    };
    let held = world.github.hold();
    let body = "Mine was yesterday.".to_string();
    world.change(86, DiscussionChange::Comment { discussion: "D_86".into(), reply_to: None, body: body.clone() });
    assert!(last().nodes.last().unwrap().as_ref().unwrap().id.starts_with(PENDING));
    assert_eq!((last().total_count, world.one(86).comments.total_count), (121, 121));
    // The first part doesn't reach the end.
    assert!(world.one(86).comments.nodes.iter().flatten().all(|c| c.body != body));
    drop(held);
    world.sent();
    let newest = last().nodes.last().unwrap().clone().unwrap();
    assert_eq!((newest.id.as_str(), newest.body, last().total_count), ("DC_86_121", body, 121));
}

#[test]
fn an_upvote_reaches_every_list() {
    let world = World::new();
    let newest = Filter { sort: Sort::Newest, ..Default::default() };
    let votes = |filter: &Filter| {
        let page = world.store.page_as::<Value>(1, &list(REPO, filter, None).key()).unwrap().unwrap();
        List::read(&page).unwrap().rows.into_iter().find(|r| r.number == 86).unwrap().upvote_count
    };
    for filter in [&Filter::default(), &newest] {
        world.load(list(REPO, filter, None));
    }
    let old = votes(&newest);
    let held = world.github.hold();
    world.change(86, DiscussionChange::Upvote { on: "D_86".into(), up: true });
    assert_eq!((votes(&newest), votes(&Filter::default())), (old + 1, old + 1));
    drop(held);
    world.sent();
    assert_eq!((votes(&newest), votes(&Filter::default())), (old + 1, old + 1));
}

#[test]
fn a_new_discussion_tells_its_number_and_a_deleted_one_leaves_the_list() {
    let world = World::new();
    let numbers = || {
        let page = world.store.page_as::<Value>(1, &list(REPO, &Filter::default(), None).key()).unwrap().unwrap();
        List::read(&page).unwrap().rows.iter().map(|r| r.number).collect::<Vec<_>>()
    };
    world.load(list(REPO, &Filter::default(), None));
    let change = DiscussionChange::New {
        repository: "R_rocket".into(),
        category: "DIC_ideas".into(),
        title: "A quieter pump".into(),
        body: "It wakes the cat.".into(),
    };
    let id = world.engine.create(1, Action::Discussion { repo: REPO.into(), number: 0, change }).unwrap();
    world.sent();
    let made = world.store.setting::<Created>(&format!("created:{id}")).unwrap().unwrap();
    assert_eq!((made.number, numbers()[0]), (93, 93));

    let held = world.github.hold();
    world.change(93, DiscussionChange::Delete { discussion: "D_93".into() });
    assert!(!numbers().contains(&93));
    drop(held);
    world.sent();
    assert!(!numbers().contains(&93));
}

#[test]
fn a_refused_comment_is_taken_back() {
    let world = World::new();
    world.load(discussion(REPO, 90));
    let before = world.seen(90);
    world.change(90, DiscussionChange::Comment { discussion: "D_90".into(), reply_to: None, body: "fail422".into() });
    until("a refusal", || world.store.outbox(Some(1)).unwrap().iter().any(|e| e.state == OutboxState::Failed));
    until("GitHub's state", || world.seen(90) == before);
}
