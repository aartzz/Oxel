//! Integration tests for `repo_settings` and `repo_fate` against the demo GitHub.

use std::{
    collections::BTreeMap,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    access::{Collaborator, ImmutableReleases, InteractionLimit, PullCap, RepoInvitation, TeamAccess},
    auth::{Tokens, now},
    models::{Repository, User},
    vault::{MemoryVault, Vault},
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use store::{OutboxState, Store};
use sync::{
    Action, Config, Engine, Priority, Want, code, editing,
    repo_fate::{Fate, Outcome},
    repo_settings::{self as rs, Field, SettingChange as SC},
    rulesets,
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

    fn reload(&self, want: Want) {
        let path = want.key();
        let n = self.count("GET", &path);
        self.engine.want(1, want, Priority::Now, 0);
        until("refetch", || self.count("GET", &path) > n);
    }

    fn set(&self, repo: &str, change: SC) {
        self.engine.create(1, Action::RepoSetting { repo: repo.into(), change }).unwrap();
    }

    fn sent(&self) {
        until("sent", || {
            let waiting = self.store.outbox(Some(1)).unwrap();
            let refused = waiting.iter().find(|e| e.state == OutboxState::Failed);
            assert!(refused.is_none(), "refused: {:?}", refused.and_then(|e| e.error.clone()));
            waiting.is_empty()
        });
    }

    fn failed(&self) -> String {
        until("refusal", || self.store.outbox(Some(1)).unwrap().iter().any(|e| e.state == OutboxState::Failed));
        self.store
            .outbox(Some(1))
            .unwrap()
            .into_iter()
            .find(|e| e.state == OutboxState::Failed)
            .and_then(|e| e.error)
            .unwrap_or_default()
    }

    fn count(&self, method: &str, path: &str) -> usize {
        self.github.requests().iter().filter(|r| r.method == method && r.path == path).count()
    }

    fn last_body(&self, method: &str, path: &str) -> Value {
        let req = self.github.requests().into_iter().rev().find(|r| r.method == method && r.path == path).unwrap();
        serde_json::from_str(&req.body).unwrap()
    }

    fn page<T: DeserializeOwned>(&self, want: &Want) -> T {
        self.store.page_as(1, &want.key()).unwrap().unwrap()
    }

    fn list<T: DeserializeOwned>(&self, want: &Want) -> Vec<T> {
        self.store.list(1, &want.key()).unwrap().unwrap()
    }

    fn decide(&self, repo: &str, fate: Fate) -> Outcome {
        self.engine.decide(1, repo, fate).recv_blocking().unwrap()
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

fn post_demo(gh: &FakeGitHub, path: &str, body: Value) {
    let a: ureq::Agent = ureq::Agent::config_builder().proxy(None).build().into();
    let r = a.post(format!("{}{path}", gh.url())).header("Authorization", "Bearer demo-1").send(body.to_string());
    assert_eq!(r.unwrap().status(), 201);
}

#[test]
fn boolean_fields_and_refusals() {
    let w = World::new();
    let repo_w = code::repository(REPO);
    w.load(repo_w.clone());
    let path = format!("/repos/{REPO}");
    let fields = [
        (Field::IsTemplate, "is_template"),
        (Field::HasIssues, "has_issues"),
        (Field::HasProjects, "has_projects"),
        (Field::HasWiki, "has_wiki"),
        (Field::HasPullRequests, "has_pull_requests"),
        (Field::AllowMergeCommit, "allow_merge_commit"),
        (Field::AllowSquashMerge, "allow_squash_merge"),
        (Field::AllowRebaseMerge, "allow_rebase_merge"),
        (Field::AllowAutoMerge, "allow_auto_merge"),
        (Field::AllowUpdateBranch, "allow_update_branch"),
        (Field::DeleteBranchOnMerge, "delete_branch_on_merge"),
    ];
    for (field, key) in fields {
        let initial = w.page::<Value>(&repo_w)[key].as_bool().unwrap();
        for target in [!initial, initial] {
            let held = w.github.hold();
            w.set(REPO, SC::field(field, target));
            assert_eq!(w.page::<Value>(&repo_w)[key], json!(target), "{key} optimistic");
            drop(held);
            w.sent();
            assert_eq!(w.last_body("PATCH", &path), json!({ key: target }));
            w.reload(repo_w.clone());
            until(key, || w.page::<Value>(&repo_w)[key] == json!(target));
        }
    }
    for (field, key, words) in [
        (Field::WebCommitSignoffRequired, "web_commit_signoff_required", "Commit signoff"),
        (Field::AllowForking, "allow_forking", "org-owned"),
    ] {
        let w = World::new();
        w.load(repo_w.clone());
        let old = w.page::<Value>(&repo_w)[key].clone();
        w.set(REPO, SC::field(field, false));
        assert!(w.failed().contains(words));
        w.reload(repo_w.clone());
        until(key, || w.page::<Value>(&repo_w)[key] == old);
    }
}

#[test]
fn merge_methods_pair_and_other_settings() {
    let w = World::new();
    let repo_w = code::repository(REPO);
    w.load(repo_w.clone());
    let pair = BTreeMap::from([
        (Field::SquashMergeCommitTitle, json!("PR_TITLE")),
        (Field::SquashMergeCommitMessage, json!("PR_BODY")),
    ]);
    w.set(REPO, SC::Fields(pair));
    w.sent();
    assert_eq!(
        w.last_body("PATCH", &format!("/repos/{REPO}")),
        json!({ "squash_merge_commit_title": "PR_TITLE", "squash_merge_commit_message": "PR_BODY" })
    );

    let id = w.page::<Value>(&repo_w)["node_id"].as_str().unwrap().to_string();
    w.set(REPO, SC::Discussions { id, on: true });
    w.sent();
    until("discussions", || w.page::<Value>(&repo_w)["has_discussions"] == json!(true));

    let imm = rs::immutable_releases(REPO);
    w.load(imm.clone());
    for on in [true, false] {
        w.set(REPO, SC::ImmutableReleases { on });
        w.sent();
        until("immutable", || w.page::<ImmutableReleases>(&imm).enabled == on);
    }

    let cap = rs::pull_cap(REPO);
    w.load(cap.clone());
    w.set(REPO, SC::PullCap { on: true, most: 12, drafts: true });
    w.sent();
    until("cap", || {
        w.page::<PullCap>(&cap) == PullCap { enabled: true, max_open_pull_requests: 12, include_drafts: true }
    });

    let lim = rs::interaction_limit(REPO);
    w.load(lim.clone());
    w.set(REPO, SC::Limit(Some(("existing_users".into(), "one_week".into()))));
    w.sent();
    until("limit", || w.page::<InteractionLimit>(&lim).limit.as_deref() == Some("existing_users"));
    w.set(REPO, SC::Limit(None));
    w.sent();
    until("lifted", || w.page::<InteractionLimit>(&lim) == InteractionLimit::default());

    for f in [Field::AllowMergeCommit, Field::AllowSquashMerge] {
        w.set(REPO, SC::field(f, false));
        w.sent();
    }
    w.set(REPO, SC::field(Field::AllowRebaseMerge, false));
    assert!(w.failed().contains("no_merge_method"));
}

#[test]
fn people_invitations_and_teams() {
    let w = World::new();
    let (ppl, invs) = (rs::people(REPO), rs::invitations(REPO));
    w.load(ppl.clone());
    w.load(invs.clone());

    w.set(REPO, SC::Person { login: "linus-k".into(), role: Some("write".into()) });
    w.sent();
    assert_eq!(w.last_body("PUT", &format!("/repos/{REPO}/collaborators/linus-k")), json!({ "permission": "push" }));
    w.set(REPO, SC::Person { login: "grace-h".into(), role: None });
    w.sent();
    until("removed", || !w.list::<Collaborator>(&ppl).iter().any(|c| c.login == "grace-h"));
    w.set(REPO, SC::Person { login: "ada".into(), role: Some("read".into()) });
    w.sent();
    until("invited", || {
        w.list::<RepoInvitation>(&invs).iter().any(|i| i.invitee.as_ref().is_some_and(|u| u.login == "ada"))
    });

    let id = w
        .list::<RepoInvitation>(&invs)
        .into_iter()
        .find(|i| i.invitee.as_ref().is_some_and(|u| u.login == "priya-ops"))
        .unwrap()
        .id;
    w.set(REPO, SC::Invitation { id, role: Some("maintain".into()) });
    w.sent();
    until("inv role", || w.list::<RepoInvitation>(&invs).iter().any(|i| i.id == id && i.permissions == "maintain"));
    w.set(REPO, SC::Invitation { id, role: None });
    w.sent();
    until("inv gone", || !w.list::<RepoInvitation>(&invs).iter().any(|i| i.id == id));

    post_demo(&w.github, "/orgs/acme/repos", json!({ "name": "ctrl" }));
    let teams = editing::teams("acme/ctrl");
    w.load(teams.clone());
    w.set("acme/ctrl", SC::Team { slug: "design".into(), role: Some("read".into()) });
    w.sent();
    assert_eq!(w.last_body("PUT", "/orgs/acme/teams/design/repos/acme/ctrl"), json!({ "permission": "pull" }));
    w.set("acme/ctrl", SC::Team { slug: "platform".into(), role: None });
    w.sent();
    until("team gone", || !w.list::<TeamAccess>(&teams).iter().any(|t| t.slug == "platform"));
}

#[test]
fn decide_fates_and_never_repeated() {
    let w = World::new();
    w.load(code::repository(REPO));
    post_demo(&w.github, "/user/repos", json!({ "name": "taken" }));
    assert!(matches!(w.decide(REPO, Fate::Rename { to: "taken".into() }), Outcome::Refused(_)));
    assert_eq!(w.decide(REPO, Fate::Rename { to: "home".into() }), Outcome::Done(Some("mona-dev/home".into())));
    assert!(w.store.page(1, &code::repository(REPO).key()).unwrap().is_none());
    let home = code::repository("mona-dev/home");
    assert!(w.store.page(1, &home.key()).unwrap().is_some());

    assert_eq!(w.decide("mona-dev/home", Fate::Show { public: false }), Outcome::Done(Some("mona-dev/home".into())));
    w.reload(home.clone());
    until("private", || w.page::<Repository>(&home).private);
    assert_eq!(w.decide("mona-dev/home", Fate::Archive { on: true }), Outcome::Done(Some("mona-dev/home".into())));
    let refresh = w.github.hold_answer("GET", &home.key());
    w.set("mona-dev/home", SC::field(Field::HasWiki, false));
    assert!(w.failed().contains("archived"));
    refresh.wait_until_made();
    assert_eq!(w.decide("mona-dev/home", Fate::Delete), Outcome::Done(None));
    drop(refresh);
    drop(w.engine); // Join the worker after it processes the pre-deletion answer.
    assert!(w.store.page(1, &home.key()).unwrap().is_none());

    let w = World::new();
    assert!(matches!(w.decide(REPO, Fate::Transfer { owner: "nobody".into() }), Outcome::Refused(_)));
    assert_eq!(
        w.decide(REPO, Fate::Transfer { owner: "moonbase".into() }),
        Outcome::Done(Some("moonbase/website".into()))
    );

    let w = World::new();
    w.github.set_offline(true);
    assert_eq!(w.decide(REPO, Fate::Delete), Outcome::Unknown);
    w.github.set_offline(false);
    w.load(code::repository(REPO));
    assert_eq!(w.count("DELETE", &format!("/repos/{REPO}")), 0);
    assert!(w.store.outbox(Some(1)).unwrap().is_empty());

    let w = World::new();
    w.github.fail_next("DELETE", &format!("/repos/{REPO}"), 500, &[], json!({ "message": "boom" }));
    assert_eq!(w.decide(REPO, Fate::Delete), Outcome::Unknown);
    assert_eq!(w.count("DELETE", &format!("/repos/{REPO}")), 1);
}

#[test]
fn a_rule_that_oxel_doesnt_know_survives_a_change() {
    let w = World::new();
    let want = rulesets::ruleset(REPO, 101);
    w.load(want.clone());
    let before: Value = w.page(&want);
    let odd = before["rules"].as_array().unwrap().iter().find(|r| r["type"] == "launch_window").unwrap().clone();

    let mut body = before.clone();
    body["name"] = json!("Protect main better");
    w.set(REPO, SC::Ruleset { before: Some(before.clone()), body });
    w.sent();
    w.reload(want.clone());
    let after: Value = w.page(&want);
    assert_eq!(after["name"], "Protect main better");
    assert_eq!(after["rules"], before["rules"]);
    assert!(after["rules"].as_array().unwrap().contains(&odd));

    // An earlier version comes back the same way.
    let first = rulesets::version(REPO, 101, 1);
    w.load(first.clone());
    let first: Value = w.page(&first);
    w.set(REPO, SC::Ruleset { before: Some(after), body: first["state"].clone() });
    w.sent();
    w.reload(want.clone());
    assert_eq!(w.page::<Value>(&want)["name"], "Main");
}

#[test]
fn a_ruleset_that_somebody_else_changed_isnt_overwritten() {
    let w = World::new();
    let want = rulesets::ruleset(REPO, 101);
    w.load(want.clone());
    let before: Value = w.page(&want);
    let named = |name: &str| {
        let mut body = before.clone();
        body["name"] = json!(name);
        SC::Ruleset { before: Some(before.clone()), body }
    };
    w.set(REPO, named("Theirs"));
    w.sent();
    // The same once more, as after an answer that got lost, is no conflict and isn't sent again.
    w.set(REPO, named("Theirs"));
    w.sent();
    assert_eq!(w.count("PUT", &want.key()), 1);
    w.set(REPO, named("Mine"));
    assert!(w.failed().contains("Somebody else changed this ruleset"));
    assert_eq!(w.count("PUT", &want.key()), 1);
}

#[test]
fn rulesets_are_made_and_deleted() {
    let w = World::new();
    let all = rulesets::rulesets(REPO);
    let mut body = rulesets::fresh_ruleset();
    body["name"] = json!("New");
    w.set(REPO, SC::Ruleset { before: None, body });
    w.sent();
    w.load(all.clone());
    let made = w.list::<Value>(&all).into_iter().find(|set| set["name"] == "New").unwrap();
    w.set(REPO, SC::DropRuleset { id: made["id"].as_u64().unwrap() });
    w.sent();
    w.reload(all.clone());
    assert!(w.list::<Value>(&all).iter().all(|set| set["name"] != "New"));
}

#[test]
fn one_field_of_an_older_rule_changes_and_the_others_stay() {
    let w = World::new();
    let want = rulesets::protections(REPO);
    let nodes = |w: &World| w.page::<Value>(&want)["repository"]["branchProtectionRules"]["nodes"].clone();
    w.load(want.clone());
    let mut expected = nodes(&w);
    expected[0]["allowsDeletions"] = json!(true);
    w.set(
        REPO,
        SC::Protection { id: "BPR_mona-dev/website".into(), field: Some(("allowsDeletions".into(), json!(true))) },
    );
    w.sent();
    w.engine.want(1, want.clone(), Priority::Now, 0);
    until("change", || nodes(&w) == expected);
    w.set(REPO, SC::Protection { id: "BPR_mona-dev/website".into(), field: None });
    w.sent();
    w.engine.want(1, want.clone(), Priority::Now, 0);
    until("deletion", || nodes(&w) == json!([]));
}
