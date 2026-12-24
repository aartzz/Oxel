//! Integration tests for variables, environments, patterns and workflows in `automation`.

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    automation::{DeployPattern, Environment, Variable},
    models::User,
    vault::{MemoryVault, Vault},
};
use serde_json::{Value, json};
use store::Store;
use sync::{
    Config, Engine, Priority, Want,
    automation::{self, Branches, Change, Hidden, Kind, Place, Rules, Saved, User as Scope},
};
use testkit::FakeGitHub;

const REPO: &str = "mona-dev/website";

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
        let tok =
            Tokens { access: "demo-1".into(), refresh: None, expires_at: Some(now() + 9999), scopes: String::new() };
        vault.save(1, &tok).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "mona-dev".into(), ..Default::default() }).unwrap();
        let mut cfg = Config::new(dir.path().into());
        (cfg.web, cfg.api) = (github.url(), github.url());
        let engine = Engine::start(store.clone(), vault, cfg);
        Self { engine, github, store, _dir: dir }
    }

    fn load(&self, want: Want) {
        let key = want.key();
        self.engine.want(1, want, Priority::Now, 0);
        until("page", || self.store.page(1, &key).unwrap().is_some());
    }

    fn save_vars(&self, place: Place, values: Vec<(&str, &str)>) -> Saved {
        let values = values.into_iter().map(|(k, v)| (k.into(), Hidden::new(v))).collect();
        self.engine.save_values(1, place, Kind::Variable, values).recv_blocking().unwrap()
    }

    fn automate(&self, change: Change) -> Result<Option<u64>, String> {
        self.engine.automate(1, change).recv_blocking().unwrap()
    }

    fn count(&self, method: &str, path: &str) -> usize {
        self.github.requests().iter().filter(|r| r.method == method && r.path == path).count()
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
fn a_variable_is_made_changed_listed_and_dropped() {
    let w = World::new();
    let place = Place::repo(REPO, Scope::Actions);
    let one = format!("/repos/{REPO}/actions/variables/DEPLOY_ENV");
    let all = format!("/repos/{REPO}/actions/variables");

    // First save gets 404 on PATCH, then creates with POST.
    let created = w.save_vars(place.clone(), vec![("DEPLOY_ENV", "staging")]);
    assert_eq!(created, Saved { done: vec!["DEPLOY_ENV".into()], failed: vec![] });
    assert_eq!((w.count("PATCH", &one), w.count("POST", &all)), (1, 1));

    // Second save updates in place with one PATCH and no POST.
    let updated = w.save_vars(place.clone(), vec![("DEPLOY_ENV", "prod")]);
    assert_eq!(updated, Saved { done: vec!["DEPLOY_ENV".into()], failed: vec![] });
    assert_eq!((w.count("PATCH", &one), w.count("POST", &all)), (2, 1));

    let want = place.list(Kind::Variable);
    w.load(want.clone());
    let vars: Vec<Variable> = automation::saved(&w.store, 1, &want, "variables").unwrap();
    assert!(vars.iter().any(|v| v.name == "DEPLOY_ENV" && v.value == "prod"));

    assert_eq!(w.automate(Change::Drop { place, kind: Kind::Variable, name: "DEPLOY_ENV".into() }), Ok(None));
    w.engine.want(1, want.clone(), Priority::Now, 0);
    until("variable dropped", || {
        !automation::saved::<Variable>(&w.store, 1, &want, "variables").unwrap().iter().any(|v| v.name == "DEPLOY_ENV")
    });
}

#[test]
fn a_refused_variable_name_leaves_the_others_saved() {
    let w = World::new();
    let place = Place::repo(REPO, Scope::Actions);

    let saved = w.save_vars(place, vec![("FIRST_VAR", "1"), ("GITHUB_X", "nope"), ("SECOND_VAR", "2")]);
    assert_eq!(saved.done, vec!["FIRST_VAR", "SECOND_VAR"]);
    assert_eq!(saved.failed.len(), 1);
    assert_eq!(saved.failed[0].0, "GITHUB_X");
    assert!(!saved.failed[0].1.is_empty());
}

#[test]
fn more_than_thirty_variables_are_listed_across_pages() {
    let w = World::new();
    let want = Place::repo(REPO, Scope::Actions).list(Kind::Variable);
    let key = want.key();
    let page = |range: std::ops::Range<usize>| {
        let items: Vec<Value> =
            range.map(|i| json!({ "name": format!("VAR_{i:02}"), "value": i.to_string() })).collect();
        json!({ "total_count": 35, "variables": items }).to_string()
    };

    w.store.save_page(1, &key, &page(0..30), None, Some("next")).unwrap();
    w.store.save_page(1, &format!("{key}#2"), &page(30..35), None, None).unwrap();

    let vars: Vec<Variable> = automation::saved(&w.store, 1, &want, "variables").unwrap();
    assert_eq!(vars.len(), 35);
    assert_eq!(vars[0].name, "VAR_00");
    assert_eq!(vars[34].name, "VAR_34");
}

#[test]
fn an_environment_with_rules_and_patterns_is_changed_and_dropped() {
    let w = World::new();
    let name = "qa west/1";
    let rules = Rules {
        wait: 15,
        prevent_self_review: true,
        reviewers: vec![("User".into(), 1)],
        branches: Some(Branches::Listed),
    };

    let id = w
        .automate(Change::Environment { repo: REPO.into(), name: name.into(), before: None, rules: rules.clone() })
        .unwrap()
        .expect("environment id");
    assert!(id > 0);

    let envs_want = automation::environments(REPO);
    w.load(envs_want.clone());
    let envs: Vec<Environment> = automation::saved(&w.store, 1, &envs_want, "environments").unwrap();
    let env = envs.iter().find(|e| e.name == name).expect("listed environment");
    assert_eq!(env.id, id);
    assert_eq!(Rules::of(env), rules);

    assert_eq!(
        w.automate(Change::Pattern {
            repo: REPO.into(),
            environment: name.into(),
            name: "release/*".into(),
            tag: false
        }),
        Ok(None)
    );
    let pats_want = automation::patterns(REPO, name);
    w.load(pats_want.clone());
    let pats: Vec<DeployPattern> = automation::saved(&w.store, 1, &pats_want, "branch_policies").unwrap();
    assert_eq!(pats.len(), 1);
    assert_eq!(pats[0].name, "release/*");

    assert_eq!(
        w.automate(Change::DropPattern { repo: REPO.into(), environment: name.into(), id: pats[0].id }),
        Ok(None)
    );
    w.engine.want(1, pats_want.clone(), Priority::Now, 0);
    until("pattern dropped", || {
        automation::saved::<DeployPattern>(&w.store, 1, &pats_want, "branch_policies").unwrap().is_empty()
    });

    let open = Rules { branches: None, ..rules.clone() };
    let change = |before| Change::Environment { repo: REPO.into(), name: name.into(), before, rules: open.clone() };
    // Neither making it anew nor working from older rules may replace what is there.
    assert!(w.automate(change(None)).unwrap_err().contains("already"));
    assert!(w.automate(change(Some(Rules::default()))).unwrap_err().contains("meanwhile"));
    w.automate(change(Some(rules))).unwrap();
    w.engine.want(1, envs_want.clone(), Priority::Now, 0);
    until("branches cleared", || {
        automation::saved::<Environment>(&w.store, 1, &envs_want, "environments")
            .unwrap()
            .iter()
            .find(|e| e.name == name)
            .is_some_and(|e| Rules::of(e) == open)
    });

    assert_eq!(w.automate(Change::DropEnvironment { repo: REPO.into(), name: name.into() }), Ok(None));
    w.engine.want(1, envs_want.clone(), Priority::Now, 0);
    until("environment dropped", || {
        !automation::saved::<Environment>(&w.store, 1, &envs_want, "environments")
            .unwrap()
            .iter()
            .any(|e| e.name == name)
    });
}

#[test]
fn refused_environment_changes_return_words_and_never_hit_the_outbox() {
    let w = World::new();

    let too_long = w
        .automate(Change::Environment {
            repo: REPO.into(),
            name: "qa".into(),
            before: None,
            rules: Rules { wait: 50_000, ..Rules::default() },
        })
        .unwrap_err();
    assert!(!too_long.is_empty());

    let reader_only = w
        .automate(Change::Environment {
            repo: "acme/rocket".into(),
            name: "qa".into(),
            before: None,
            rules: Rules::default(),
        })
        .unwrap_err();
    assert!(!reader_only.is_empty());

    assert!(w.store.outbox(None).unwrap().is_empty());
    assert!(w.store.outbox(Some(1)).unwrap().is_empty());
}

#[test]
fn workflows_find_named_secrets_and_variables() {
    let w = World::new();
    let want = automation::workflows(REPO);
    w.load(want.clone());

    let answer: Value = w.store.page_as(1, &want.key()).unwrap().unwrap();
    let files = automation::workflow_texts(&answer).unwrap();
    let (_, ci) = files.iter().find(|(name, _)| name == "ci.yml").unwrap();

    assert!(automation::names(ci, Kind::Secret, "NPM_TOKEN"));
    assert!(automation::names(ci, Kind::Variable, "NODE_VERSION"));
    assert!(files.iter().all(|(_, text)| !automation::names(text, Kind::Secret, "OLD_TOKEN")));
}
