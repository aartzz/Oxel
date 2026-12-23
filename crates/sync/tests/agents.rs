//! Copilot's tasks. The demo server plays GitHub, and `fake_gh.sh` plays `gh`, which can start
//! tasks where the API refuses, and alone can show what Copilot wrote.
#![cfg(unix)]

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    agents::{AgentMerge, Task, TaskPulls, Tasks},
    auth::{Tokens, now},
    models::{Issue, PullRequest, User},
    vault::{MemoryVault, Vault},
};
use store::{OutboxState, Store};
use sync::{
    Action, Config, Edit, Engine, Priority, Want,
    agents::{self, AgentChange, LogNews},
    wants,
};
use testkit::{
    FakeGitHub,
    demo::{Copilot, Plan},
};

const FAKE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../gh/tests/fake_gh.sh");
const REPO: &str = "acme/rocket";

struct World {
    /// First, so it is dropped before the server it still asks things.
    engine: Engine,
    github: FakeGitHub,
    store: Arc<Store>,
    dir: tempfile::TempDir,
}

impl World {
    fn new(plan: Plan, seconds: u64, with_gh: bool) -> Self {
        let github = testkit::demo::start_with(0, Copilot { plan, seconds });
        let dir = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(FAKE, dir.path().join("gh")).unwrap();
        let conf = format!("server={}\nlog='{}'\n", github.url(), dir.path().join("log").display());
        std::fs::write(dir.path().join("fake_gh.conf"), conf).unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "mona-dev".into(), ..Default::default() }).unwrap();
        let vault = Arc::new(MemoryVault::default());
        let tokens =
            Tokens { access: "demo-1".into(), refresh: None, expires_at: Some(now() + 9999), scopes: "repo".into() };
        vault.save(1, &tokens).unwrap();
        let mut config = Config::new(dir.path().into());
        (config.web, config.api) = (github.url(), github.url());
        config.gh = with_gh.then(|| dir.path().join("gh").display().to_string());
        let engine = Engine::start(store.clone(), vault, config);
        Self { engine, github, store, dir }
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("log")).unwrap_or_default()
    }

    fn ask<T: serde::de::DeserializeOwned>(&self, want: &Want) -> T {
        self.engine.want(1, want.clone(), Priority::Now, 0);
        until("an answer", || !self.engine.page_state(1, &want.key()).loading);
        let state = self.engine.page_state(1, &want.key());
        self.store.page_as(1, &want.key()).unwrap().unwrap_or_else(|| panic!("no page: {:?}", state.error))
    }

    fn tasks(&self) -> Vec<Task> {
        self.ask::<Tasks>(&agents::tasks(None, "")).tasks
    }

    /// Makes a change and waits until GitHub has it, or gives the refusal.
    fn act(&self, action: Action) -> Result<(), String> {
        self.engine.act(1, action).unwrap();
        until("the change to be over", || {
            self.store.outbox(Some(1)).unwrap().iter().all(|e| e.state == OutboxState::Failed)
        });
        let left = self.store.outbox(Some(1)).unwrap();
        left.first().map_or(Ok(()), |entry| Err(entry.error.clone().unwrap_or_default()))
    }

    fn start(&self) -> Result<(), String> {
        let change = AgentChange::Start {
            prompt: "Say \"hi\"\nand \\ nothing else".into(),
            base: "main".into(),
            agent: Some("performance".into()),
            model: None,
        };
        self.act(Action::Agent { repo: REPO.into(), change })
    }

    fn posts(&self) -> usize {
        self.github.requests().iter().filter(|r| r.method == "POST" && r.path.starts_with("/agents/")).count()
    }
}

fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(20), "waited too long for {what}");
        thread::sleep(Duration::from_millis(15));
    }
}

#[test]
fn a_task_runs_and_ends_with_a_pull_request() {
    let world = World::new(Plan::Business, 3, false);
    let before = world.tasks().len();
    world.start().unwrap();
    let tasks = world.tasks();
    assert_eq!((tasks.len(), tasks[0].title(), tasks[0].is_busy()), (before + 1, "Say \"hi\"", true));
    assert_eq!(tasks[0].repo().as_deref(), Some(REPO));

    let want = agents::task(REPO, &tasks[0].id);
    until("the end of the task", || !world.ask::<Task>(&want).is_busy());
    let task: Task = world.ask(&want);
    assert_eq!(task.sessions[0].prompt, "Say \"hi\"\nand \\ nothing else");
    assert_eq!(task.custom_agent.as_ref().unwrap().id, "performance");
    let pulls: TaskPulls = world.ask(&agents::pulls(&[task.pull().unwrap(), "PR_gone"]));
    let pull = pulls.nodes.iter().flatten().next().unwrap();
    assert_eq!((pull.state.as_str(), pull.is_draft, pulls.nodes.len()), ("OPEN", true, 2));
    let pull: PullRequest = world.ask(&wants::pull(REPO, pull.number));
    assert!(pull.title.contains("Say"));
    assert_eq!(world.log(), "", "gh isn't needed for this");
}

#[test]
fn gh_starts_what_the_api_refuses() {
    let world = World::new(Plan::Personal, 60, true);
    world.start().unwrap();
    let started: Task = world.ask(&agents::task(REPO, &world.tasks()[0].id));
    assert_eq!(started.sessions[0].prompt, "Say \"hi\"\nand \\ nothing else");
    assert_eq!(started.sessions[0].base_ref.as_deref(), Some("main"));
    assert_eq!(world.posts(), 2, "one refused, one through gh");
    let log = world.log();
    assert!(log.contains("--custom-agent=performance") && !log.contains("Say"), "{log}");
}

#[test]
fn gh_never_takes_another_model_in_silence() {
    let world = World::new(Plan::Personal, 60, true);
    let model = Some("gpt-5.4".into());
    let change = AgentChange::Start { prompt: "Hi".into(), base: String::new(), agent: None, model };
    let why = world.act(Action::Agent { repo: REPO.into(), change }).unwrap_err();
    assert!(why.contains("without a choice of model"), "{why}");
    assert_eq!(world.posts(), 1);
}

#[test]
fn a_refusal_says_that_gh_may_help() {
    let world = World::new(Plan::Personal, 60, false);
    let why = world.start().unwrap_err();
    assert!(why.contains("Copilot Business") && why.contains("gh"), "{why}");
    // Copilot costs credits, so nothing is sent again by itself.
    assert_eq!(world.posts(), 1);
}

#[test]
fn without_copilot_the_list_is_refused_for_good() {
    let world = World::new(Plan::None, 60, false);
    let want = agents::tasks(None, "");
    world.engine.want(1, want.clone(), Priority::Now, 0);
    until("the refusal", || world.engine.page_state(1, &want.key()).error.is_some());
    assert!(agents::no_copilot(&world.engine.page_state(1, &want.key()).error.unwrap()));
    assert!(!agents::has_copilot(&world.ask(&agents::copilot(REPO))));
}

#[test]
fn copilot_works_on_an_issue() {
    for (plan, with_gh) in [(Plan::Business, false), (Plan::Personal, true)] {
        let world = World::new(plan, 60, with_gh);
        assert!(agents::has_copilot(&world.ask(&agents::copilot(REPO))));
        let issue = wants::issue(REPO, 38);
        let before: Issue = world.ask(&issue);
        let edit = Edit::Assignees { add: vec!["Copilot".into(), "ada".into()], remove: vec![] };
        world.act(Action::Edit { repo: REPO.into(), number: 38, edit }).unwrap();
        let after: Issue = world.ask(&issue);
        let copilots = after.assignees.iter().filter(|u| agents::is_copilot(&u.login)).count();
        assert_eq!(copilots, 1, "{plan:?}: {:?}", after.assignees);
        assert!(after.assignees.len() > before.assignees.len());
        assert!(world.tasks()[0].title().contains(&before.title[..8]));

        let edit = Edit::Assignees { add: vec![], remove: vec!["Copilot".into()] };
        world.act(Action::Edit { repo: REPO.into(), number: 38, edit }).unwrap();
        let after: Issue = world.ask(&issue);
        assert!(!after.assignees.iter().any(|u| agents::is_copilot(&u.login)));
    }
}

#[test]
fn copilot_reviews_a_pull_request() {
    let world = World::new(Plan::Business, 60, false);
    let edit = Edit::AskCopilot { effort: Some("BALANCED".into()) };
    world.act(Action::Edit { repo: REPO.into(), number: 42, edit }).unwrap();
    let pull: PullRequest = world.ask(&wants::pull(REPO, 42));
    assert!(pull.requested_reviewers.iter().any(|u| agents::is_copilot(&u.login)));
    let asked = world.github.requests();
    assert!(asked.iter().any(|r| r.body.contains("\"reviewEffort\":\"BALANCED\"")));
    let edit = Edit::Reviewers {
        add_users: vec![],
        add_teams: vec![],
        remove_users: vec!["Copilot".into()],
        remove_teams: vec![],
    };
    world.act(Action::Edit { repo: REPO.into(), number: 42, edit }).unwrap();
    let pull: PullRequest = world.ask(&wants::pull(REPO, 42));
    assert!(!pull.requested_reviewers.iter().any(|u| agents::is_copilot(&u.login)));

    let world = World::new(Plan::None, 60, false);
    let edit = Edit::AskCopilot { effort: None };
    let why = world.act(Action::Edit { repo: REPO.into(), number: 42, edit }).unwrap_err();
    assert!(why.contains("Copilot can't review this: not enabled"), "{why}");
}

#[test]
fn copilot_watches_a_pull_request() {
    let world = World::new(Plan::Personal, 60, false);
    let (own, theirs) = ((REPO, 42), ("acme/website", 7));
    let watched = |(repo, number)| world.ask::<Option<AgentMerge>>(&agents::agent_merge(repo, number));
    let allow = |(repo, number): (&str, u64), actions: &[&str]| {
        let actions = actions.iter().map(|a| a.to_string()).collect();
        world.act(Action::edit(repo, number, Edit::AgentMerge { actions }))
    };
    assert_eq!(watched(own), None, "off is an answer, not an error");
    allow(own, &["fix_ci", "resolve_merge_conflicts"]).unwrap();
    assert_eq!(watched(own).unwrap().allowed_actions.len(), 2);
    allow(own, &["fix_ci"]).unwrap();
    let now = watched(own).unwrap();
    assert_eq!((now.allowed_actions, now.user.unwrap().id), (vec!["fix_ci".to_string()], 1));
    allow(own, &[]).unwrap();
    assert_eq!(watched(own), None);
    // Someone else may have stopped it before.
    allow(own, &[]).unwrap();

    // Another user's can be stopped, but not changed. The page shows theirs again.
    let before = watched(theirs);
    let why = allow(theirs, &["resolve_merge_conflicts"]).unwrap_err();
    assert!(why.contains("Only the user"), "{why}");
    let key = agents::agent_merge(theirs.0, theirs.1).key();
    until("the refused change to go", || world.store.page_as(1, &key).unwrap() == Some(before.clone()));
    for entry in world.store.outbox(Some(1)).unwrap() {
        world.engine.discard(&entry).unwrap();
    }
    allow(theirs, &[]).unwrap();
    assert_eq!(watched(theirs), None);
}

#[test]
fn a_log_is_followed_and_then_kept() {
    let world = World::new(Plan::Business, 4, true);
    world.start().unwrap();
    let id = format!("{}-session", world.tasks()[0].id);
    let news = world.engine.agent_log(1, &id, true);
    let (mut lines, mut parts) = (vec![], 0);
    loop {
        match news.recv_blocking().unwrap() {
            LogNews::Lines(more) => {
                lines.extend(more);
                parts += 1;
            }
            LogNews::End(end) => break end.unwrap(),
        }
    }
    assert!(parts > 1, "the log came all at once");
    assert!(lines[0].starts_with("I'll start") && lines.last().unwrap().contains("example.com"), "{lines:?}");

    let runs = world.log().matches("agent-task view").count();
    let again = world.engine.agent_log(1, &id, true);
    assert_eq!(again.recv_blocking().unwrap(), LogNews::Lines(lines));
    assert_eq!(world.log().matches("agent-task view").count(), runs, "a finished log is kept");

    // Nobody listens any more: `gh` ends, and the half of a log isn't kept.
    world.start().unwrap();
    let id = format!("{}-session", world.tasks()[0].id);
    drop(world.engine.agent_log(1, &id, true));
    thread::sleep(Duration::from_millis(900));
    assert!(world.store.page(1, &format!("agent-log:{id}")).unwrap().is_none());
}

#[test]
fn a_log_without_gh_says_why() {
    let world = World::new(Plan::Business, 60, false);
    let news = world.engine.agent_log(1, "x", false);
    let LogNews::End(Err(why)) = news.recv_blocking().unwrap() else { panic!("a log without gh") };
    assert!(why.contains("gh"), "{why}");
}
