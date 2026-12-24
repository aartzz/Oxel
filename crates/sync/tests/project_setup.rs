//! A project's views and fields: shown at once, sent once, taken back when GitHub refuses.

use std::{
    sync::{Arc, mpsc::Sender},
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    models::User,
    projects::{Choice, Field, Item, ItemsAnswer, Iteration, Project, ProjectAnswer, Value as FieldVal, View},
    vault::{MemoryVault, Vault},
};
use serde_json::{Value, json};
use store::{OutboxState, Store};
use sync::{
    Action, Config, Engine, Priority, Want,
    projects::{self, FieldChange, PENDING, ProjectChange, Values, ViewChange},
};
use testkit::FakeGitHub;

struct World {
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
        (config.web, config.api) = (github.url(), github.url());
        config.poll_every = Duration::from_millis(50);
        let engine = Engine::start(store.clone(), vault, config);
        let world = Self { engine, github, store, _dir: dir };
        world.fetch(projects::project("acme", 1));
        world.fetch(projects::items("acme", 1, "", None));
        world
    }

    fn fetch(&self, want: Want) {
        let key = want.key();
        self.engine.want(1, want, Priority::Now, 0);
        until("page fetch", || !self.engine.page_state(1, &key).loading);
        assert_eq!(self.engine.page_state(1, &key).error, None, "key {key}");
    }

    fn act(&self, change: ProjectChange) {
        let project = "PVT_acme_1".into();
        self.engine.act(1, Action::Project { owner: "acme".into(), number: 1, project, change }).unwrap();
    }

    /// Like `act`, but GitHub answers only when the guard is dropped: for looking at what shows until then.
    #[must_use]
    fn act_held(&self, change: ProjectChange) -> Sender<()> {
        let held = self.github.hold();
        self.act(change);
        held
    }

    fn sent(&self) {
        until("outbox empty", || self.store.outbox(Some(1)).unwrap().is_empty());
    }

    /// Waits for GitHub's refusal and says what it was.
    fn refused(&self) -> String {
        let failed = || self.store.outbox(Some(1)).unwrap().into_iter().find(|e| e.state == OutboxState::Failed);
        until("a refusal", || failed().is_some());
        let entry = failed().unwrap();
        self.engine.discard(&entry).unwrap();
        entry.error.unwrap_or_default()
    }

    fn project(&self) -> Project {
        let saved: ProjectAnswer = self.store.page_as(1, &projects::project("acme", 1).key()).unwrap().unwrap();
        saved.project().unwrap().clone()
    }

    fn view(&self, name: &str) -> Option<View> {
        self.project().views.into_iter().find(|v| v.name == name)
    }

    fn field(&self, name: &str) -> Option<Field> {
        self.project().fields.into_iter().find(|f| f.name == name)
    }

    fn items(&self) -> Vec<Item> {
        let saved: ItemsAnswer = self.store.page_as(1, &projects::items("acme", 1, "", None).key()).unwrap().unwrap();
        saved.items().unwrap().nodes.iter().flatten().cloned().collect()
    }

    /// What GitHub was sent for a change, one entry for each time.
    fn inputs(&self, mutation: &str) -> Vec<Value> {
        let sent = self.github.requests();
        let bodies = sent.iter().filter_map(|r| serde_json::from_str::<Value>(&r.body).ok());
        bodies
            .filter(|b| b["query"].as_str().is_some_and(|q| q.contains(&format!("{mutation}("))))
            .map(|b| b["variables"]["input"].clone())
            .collect()
    }
}

#[track_caller]
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10), "waited too long for: {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn with_value(items: &[Item], field: &str) -> Vec<(String, FieldVal)> {
    items.iter().filter_map(|i| Some((i.id.clone(), i.value(field)?))).collect()
}

fn edit_status(before: Vec<Choice>, after: Vec<Choice>) -> ProjectChange {
    ProjectChange::Field(FieldChange::Edit {
        field: "F_STATUS".into(),
        name: "Status".into(),
        data_type: "SINGLE_SELECT".into(),
        values: Some(Values::Options { before, after }),
    })
}

#[test]
fn an_update_of_options_keeps_the_values_of_items() {
    let world = World::new();
    let before = world.field("Status").unwrap().options;
    let values = with_value(&world.items(), "F_STATUS");
    assert!(values.len() > 10);

    let mut after = before.clone();
    after.reverse();
    after[0].name = "Shipped".into();
    after[0].color = "PINK".into();
    let changed = after[0].id.clone();
    after.push(Choice { name: "Blocked".into(), color: "RED".into(), ..Default::default() });
    let held = world.act_held(edit_status(before.clone(), after));

    let shown = world.field("Status").unwrap().options;
    assert_eq!(shown.last().unwrap().id, format!("{PENDING}Blocked"));
    drop(held);
    world.sent();

    let sent = world.inputs("updateProjectV2Field");
    assert_eq!(sent.len(), 1);
    let options = sent[0]["singleSelectOptions"].as_array().unwrap();
    assert_eq!(options.len(), before.len() + 1);
    for old in &before {
        assert!(options.iter().any(|o| o["id"] == json!(old.id)), "{} lost its id, and items their value", old.name);
    }
    assert!(options.last().unwrap().get("id").is_none(), "a new one has none");
    assert!(options.iter().all(|o| o["description"].is_string()), "GitHub wants a text there");

    world.fetch(projects::items("acme", 1, "", None));
    let now = with_value(&world.items(), "F_STATUS");
    assert_eq!(now.len(), values.len(), "no item lost its value");
    let renamed = now.iter().filter(|(_, v)| matches!(v, FieldVal::Choice { id, .. } if *id == changed));
    assert!(renamed.clone().count() > 0);
    for (_, value) in renamed {
        assert!(matches!(value, FieldVal::Choice { name, color, .. } if name == "Shipped" && color == "PINK"));
    }
    assert!(!world.field("Status").unwrap().options.last().unwrap().id.starts_with(PENDING));
}

#[test]
fn options_somebody_else_changed_are_never_overwritten() {
    let world = World::new();
    let before = world.field("Status").unwrap().options;
    // Somebody adds an option that this Mac hasn't heard of.
    let old = before[1..].to_vec();
    let mut after = old.clone();
    after[0].name = "Mine".into();
    let held = world.act_held(edit_status(old, after));
    assert_eq!(world.field("Status").unwrap().options[0].name, "Mine", "shown at once");
    drop(held);
    let why = world.refused();
    assert!(why.contains("somebody else") && why.contains(&before[0].name) && why.contains("Mine"), "{why}");
    assert!(world.inputs("updateProjectV2Field").is_empty(), "nothing was sent");
    until("the real options", || world.field("Status").unwrap().options == before);
}

#[test]
fn a_deleted_option_takes_its_values_along() {
    let world = World::new();
    let before = world.field("Status").unwrap().options;
    let gone = before.iter().find(|o| o.name == "Done").unwrap().id.clone();
    let has = |world: &World| {
        let values = with_value(&world.items(), "F_STATUS");
        values.iter().filter(|(_, v)| matches!(v, FieldVal::Choice { id, .. } if *id == gone)).count()
    };
    assert!(has(&world) > 0);
    let after = before.iter().filter(|o| o.id != gone).cloned().collect();
    world.act(edit_status(before, after));
    assert_eq!(has(&world), 0);
    world.sent();
    assert_eq!(has(&world), 0);
}

#[test]
fn iterations_keep_their_ids_and_take_breaks() {
    let world = World::new();
    let field = world.field("Iteration").unwrap();
    let before: Vec<Iteration> = field.completed.iter().chain(&field.iterations).cloned().collect();
    let values = with_value(&world.items(), "F_ITERATION").len();
    assert!(values > 0);
    let mut after = before.clone();
    after.last_mut().unwrap().title = "Landing".into();
    after.push(Iteration { title: "Rest".into(), start_date: "2031-01-06".into(), duration: 7, ..Default::default() });
    world.act(ProjectChange::Field(FieldChange::Edit {
        field: field.id.clone(),
        name: field.name.clone(),
        data_type: "ITERATION".into(),
        values: Some(Values::Iterations { before: before.clone(), after }),
    }));
    assert!(world.field("Iteration").unwrap().iterations.iter().any(|i| i.title == "Rest"));
    world.sent();
    let sent = &world.inputs("updateProjectV2Field")[0]["iterationConfiguration"];
    let list = sent["iterations"].as_array().unwrap();
    for old in &before {
        assert!(list.iter().any(|i| i["id"] == json!(old.id)), "{} must stay, also when it's over", old.title);
    }
    assert_eq!(sent["duration"], 7);
    assert_eq!(with_value(&world.items(), "F_ITERATION").len(), values);
    let now = world.field("Iteration").unwrap();
    assert_eq!(now.completed, field.completed);
    assert!(now.iterations.iter().any(|i| i.title == "Landing"));
}

#[test]
fn fields_come_get_a_name_and_go() {
    let world = World::new();
    let new = |name: &str, data_type: &str, options: Vec<Choice>| {
        let (name, data_type) = (name.to_string(), data_type.to_string());
        ProjectChange::Field(FieldChange::New { name, data_type, options, iterations: vec![] })
    };
    let options = vec![Choice { name: "Low".into(), color: "GREEN".into(), ..Default::default() }];
    let held = world.act_held(new("Risk", "SINGLE_SELECT", options));
    assert_eq!(world.field("Risk").unwrap().id, format!("{PENDING}Risk"));
    drop(held);
    world.sent();
    let risk = world.field("Risk").unwrap();
    assert!(!risk.id.starts_with(PENDING) && risk.options[0].name == "Low");
    assert_eq!(world.inputs("createProjectV2Field").len(), 1);

    world.act(ProjectChange::Field(FieldChange::Edit {
        field: risk.id.clone(),
        name: "Danger".into(),
        data_type: risk.data_type.clone(),
        values: None,
    }));
    assert!(world.field("Risk").is_none() && world.field("Danger").is_some());
    world.sent();
    assert_eq!(world.field("Danger").unwrap().options.len(), 1, "a new name leaves the options alone");

    // A name that is taken.
    world.act(new("Status", "TEXT", vec![]));
    assert!(world.refused().contains("already been taken"));
    until("only one Status", || world.project().fields.iter().filter(|f| f.name == "Status").count() == 1);

    let delete =
        |field: &str, name: &str| ProjectChange::Field(FieldChange::Delete { field: field.into(), name: name.into() });
    world.act(delete("F_ESTIMATE", "Estimate"));
    assert!(world.field("Estimate").is_none() && world.view("Table").unwrap().sort_by.is_empty());
    assert!(with_value(&world.items(), "F_ESTIMATE").is_empty());
    world.sent();
    assert!(world.field("Estimate").is_none());

    // Somebody else was faster: there is nothing left to do.
    world.act(delete("F_ESTIMATE", "Estimate"));
    world.sent();
}

#[test]
fn views_come_change_and_go() {
    let world = World::new();
    let held = world.act_held(ProjectChange::View(ViewChange::New {
        name: "Mine too".into(),
        layout: "TABLE_LAYOUT".into(),
        fields: vec!["F_TITLE".into(), "F_STATUS".into()],
        filter: Some("assignee:@me".into()),
    }));
    let shown = world.view("Mine too").unwrap();
    assert_eq!((shown.id.as_str(), shown.number), ("pending:Mine too", 6));
    drop(held);
    world.sent();
    let made = world.view("Mine too").unwrap();
    assert!(!made.id.starts_with(PENDING));
    assert_eq!(made.filter.as_deref(), Some("assignee:@me"));
    assert_eq!(made.fields, ["F_TITLE", "F_STATUS"]);
    assert_eq!(world.inputs("createProjectV2View").len(), 1);

    world.act(ProjectChange::View(ViewChange::Edit {
        view: made.id.clone(),
        name: Some("Ours".into()),
        layout: Some("BOARD_LAYOUT".into()),
        filter: Some(String::new()),
        fields: Some(vec!["F_TITLE".into()]),
    }));
    let check = |world: &World| {
        let view = world.view("Ours").unwrap();
        assert_eq!((view.layout.as_str(), view.fields.len()), ("BOARD_LAYOUT", 1));
        assert!(view.filter.unwrap_or_default().is_empty());
    };
    check(&world);
    world.sent();
    check(&world);

    // Refused: the old name comes back.
    let held = world.act_held(ProjectChange::View(ViewChange::Edit {
        view: made.id.clone(),
        name: Some(" ".into()),
        layout: None,
        filter: None,
        fields: None,
    }));
    assert!(world.view("Ours").is_none());
    drop(held);
    assert!(world.refused().contains("blank"));
    until("the old name", || world.view("Ours").is_some());

    world.act(ProjectChange::View(ViewChange::Delete { view: made.id.clone(), name: "Ours".into() }));
    assert!(world.view("Ours").is_none());
    world.sent();
    assert!(world.view("Ours").is_none());
    assert_eq!(world.project().views.len(), 5);
}
