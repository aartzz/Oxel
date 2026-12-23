//! Copilot's automations against the demo server.

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    agents::Tasks,
    auth::{Tokens, now},
    automations::{Automation, Automations, Configuration, Revisions, ToolCatalog, TriggerKind},
    models::User,
    vault::{MemoryVault, Vault},
};
use serde_json::{Map, Value, json};
use store::{OutboxState, Store};
use sync::{
    Action, Config, Engine, Priority, Want,
    agents::AgentChange,
    automations::{self, AutomationChange, Settings},
};
use testkit::{
    FakeGitHub,
    demo::{Copilot, Plan},
};

const REPO: &str = "acme/rocket";
const TRIAGE: &str = "a017e-11aa";
const WEEKLY: &str = "a027e-11aa";

struct World {
    /// First, so it is dropped before the server it still asks things.
    engine: Engine,
    github: FakeGitHub,
    store: Arc<Store>,
    _dir: tempfile::TempDir,
}

impl World {
    fn new(plan: Plan) -> Self {
        let github = testkit::demo::start_with(0, Copilot { plan, seconds: 60 });
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "mona-dev".into(), ..Default::default() }).unwrap();
        let vault = Arc::new(MemoryVault::default());
        let tokens =
            Tokens { access: "demo-1".into(), refresh: None, expires_at: Some(now() + 9999), scopes: "repo".into() };
        vault.save(1, &tokens).unwrap();
        let mut config = Config::new(dir.path().into());
        (config.web, config.api) = (github.url(), github.url());
        config.gh = None;
        let engine = Engine::start(store.clone(), vault, config);
        Self { engine, github, store, _dir: dir }
    }

    fn try_ask<T: serde::de::DeserializeOwned>(&self, want: &Want) -> Result<T, String> {
        self.engine.want(1, want.clone(), Priority::Now, 0);
        until("an answer", || !self.engine.page_state(1, &want.key()).loading);
        let state = self.engine.page_state(1, &want.key());
        self.saved(want).ok_or_else(|| state.error.unwrap_or_default())
    }

    fn ask<T: serde::de::DeserializeOwned>(&self, want: &Want) -> T {
        self.try_ask(want).unwrap_or_else(|e| panic!("no {}: {e}", want.key()))
    }

    fn saved<T: serde::de::DeserializeOwned>(&self, want: &Want) -> Option<T> {
        self.store.page_as(1, &want.key()).unwrap()
    }

    /// Queues a change, which shows at once.
    fn queue(&self, change: AutomationChange) {
        self.engine.act(1, Action::Agent { repo: REPO.into(), change: AgentChange::Automation(change) }).unwrap();
    }

    /// Waits until GitHub has every change, or gives the refusal.
    fn settle(&self) -> Result<(), String> {
        until("the change to be over", || {
            self.store.outbox(Some(1)).unwrap().iter().all(|e| e.state == OutboxState::Failed)
        });
        let left = self.store.outbox(Some(1)).unwrap();
        left.first().map_or(Ok(()), |entry| Err(entry.error.clone().unwrap_or_default()))
    }

    fn act(&self, change: AutomationChange) -> Result<(), String> {
        self.queue(change);
        self.settle()
    }

    fn all(&self) -> Vec<Automation> {
        self.ask::<Automations>(&automations::list(REPO)).automations
    }

    /// The bodies of the changes that arrived.
    fn sent(&self, method: &str) -> Vec<Value> {
        let all = self.github.requests();
        let ours = all.iter().filter(|r| r.method == method && r.path.contains("/automations"));
        ours.map(|r| serde_json::from_str(&r.body).unwrap_or_default()).collect()
    }
}

fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(20), "waited too long for {what}");
        thread::sleep(Duration::from_millis(15));
    }
}

fn triggers(value: Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}

fn set(id: &str, settings: Settings) -> AutomationChange {
    AutomationChange::Set { id: id.into(), settings }
}

#[test]
fn everything_about_automations_can_be_read() {
    let world = World::new(Plan::Business);
    let all = world.all();
    assert_eq!(all.iter().map(Automation::is_on).collect::<Vec<_>>(), [true, true, false]);
    assert!(all[0].prompt.is_empty() && all[0].is_shared() && !all[1].is_shared());
    let triage: Automation = world.ask(&automations::one(REPO, TRIAGE));
    assert!(triage.prompt.contains("Never close anything"));
    let kinds: Vec<TriggerKind> = world.ask(&automations::trigger_kinds(REPO));
    assert!(kinds.iter().any(|k| k.id == "interval" && k.fields[0].required));
    let tools: ToolCatalog = world.ask(&automations::tools(REPO));
    assert!(tools.tool_groups.len() == 3 && tools.mcp_servers[0].supports_wildcard);
    let past: Revisions = world.ask(&automations::revisions(REPO, TRIAGE));
    assert_eq!(past.revisions.iter().map(|r| r.revision_number).collect::<Vec<_>>(), [3, 2, 1]);
    let editor: User = world.ask(&automations::user(past.revisions[1].editor.as_ref().unwrap().id));
    assert_eq!(editor.login, "sam-work");
    assert_eq!(world.ask::<Tasks>(&automations::tasks(REPO, TRIAGE)).tasks.len(), 1);
    let on: Configuration = world.ask(&automations::configuration(REPO));
    let off: Configuration = world.ask(&automations::configuration("acme/website"));
    assert_eq!((on.automations_enabled, off.automations_enabled), (Some(true), Some(false)));
}

#[test]
fn a_new_automation_is_made_once_and_can_be_deleted() {
    let world = World::new(Plan::Business);
    let before = world.all().len();
    let new = Settings {
        name: Some("Greet".into()),
        kind: Some("shared".into()),
        triggers: Some(triggers(json!({ "issue_opened": {} }))),
        prompt: Some("Say hello.".into()),
        tools: Some(vec!["github/issue_write".into()]),
        ..Default::default()
    };
    world.act(AutomationChange::Create(new)).unwrap();
    let all: Automations = world.saved(&automations::list(REPO)).unwrap();
    let made = all.automations.last().unwrap();
    assert_eq!((all.automations.len(), made.name.as_str(), made.is_shared()), (before + 1, "Greet", true));
    let sent = world.sent("POST");
    assert_eq!(sent.len(), 1);
    assert!(sent[0].get("model").is_none(), "what wasn't chosen isn't sent");

    world.queue(AutomationChange::Delete { id: made.id.clone() });
    assert_eq!(world.saved::<Automations>(&automations::list(REPO)).unwrap().automations.len(), before);
    world.settle().unwrap();
    assert_eq!(world.all().len(), before);
    // Somebody else was faster.
    world.act(AutomationChange::Delete { id: made.id.clone() }).unwrap();
}

#[test]
fn switching_one_off_shows_at_once_and_sends_nothing_else() {
    let world = World::new(Plan::Business);
    let one = automations::one(REPO, TRIAGE);
    world.all();
    let before: Automation = world.ask(&one);
    world.queue(set(TRIAGE, Settings { enabled: Some(false), ..Default::default() }));
    assert!(!world.saved::<Automations>(&automations::list(REPO)).unwrap().automations[0].is_on());
    assert!(!world.saved::<Automation>(&one).unwrap().is_on());
    world.settle().unwrap();
    assert_eq!(world.sent("PATCH"), [json!({ "enabled": false })]);
    let after: Automation = world.ask(&one);
    assert_eq!((after.prompt, after.triggers), (before.prompt, before.triggers));
    let past: Revisions = world.ask(&automations::revisions(REPO, TRIAGE));
    assert_eq!(past.revisions[0].change_type, "disabled");
}

#[test]
fn a_refused_change_is_taken_back() {
    let world = World::new(Plan::Business);
    let one = automations::one(REPO, WEEKLY);
    world.all();
    let before: Automation = world.ask(&one);
    let wrong = triggers(json!({ "interval": { "cadence": [] } }));
    let settings = Settings { name: Some("Daily".into()), triggers: Some(wrong), ..Default::default() };
    let error = world.act(set(WEEKLY, settings)).unwrap_err();
    assert!(error.contains("interval.cadence is required"), "{error}");
    until("the old settings", || world.saved::<Automation>(&one).unwrap() == before);
    until("the old name", || {
        world.saved::<Automations>(&automations::list(REPO)).unwrap().automations[1].name == before.name
    });
}

#[test]
fn running_one_starts_a_task_with_the_context() {
    let world = World::new(Plan::Business);
    let tasks = automations::tasks(REPO, TRIAGE);
    let before = world.ask::<Tasks>(&tasks).tasks.len();
    world.act(AutomationChange::Run { id: TRIAGE.into(), context: "Only #12".into() }).unwrap();
    let now: Tasks = world.saved(&tasks).unwrap();
    assert_eq!((now.tasks.len(), now.tasks[0].title(), now.tasks[0].is_busy()), (before + 1, "Issue triage", true));
    assert_eq!(world.sent("POST"), [json!({ "event": "manual", "context": "Only #12" })]);

    let error = world.act(AutomationChange::Run { id: WEEKLY.into(), context: String::new() }).unwrap_err();
    assert!(error.contains("used up"), "{error}");
    assert_eq!(world.sent("POST").len(), 2, "a refused run isn't sent again");
}

#[test]
fn an_earlier_version_can_come_back() {
    let world = World::new(Plan::Business);
    let now: Automation = world.ask(&automations::one(REPO, TRIAGE));
    let past: Revisions = world.ask(&automations::revisions(REPO, TRIAGE));
    let first = past.revisions.last().unwrap().snapshot.clone().unwrap();
    let settings = Settings::of(&first).changes(&now);
    assert_eq!((settings.name.as_ref(), settings.tools.as_ref()), (None, None));
    world.act(set(TRIAGE, settings)).unwrap();
    let after: Automation = world.ask(&automations::one(REPO, TRIAGE));
    assert_eq!((after.prompt, after.triggers, after.model), (first.prompt, first.triggers, first.model));
    assert_eq!(world.ask::<Revisions>(&automations::revisions(REPO, TRIAGE)).revisions.len(), 4);
}

#[test]
fn without_copilot_nothing_is_there() {
    let world = World::new(Plan::None);
    let error = world.try_ask::<Automations>(&automations::list(REPO)).unwrap_err();
    assert!(sync::agents::no_copilot(&error), "{error}");
}
