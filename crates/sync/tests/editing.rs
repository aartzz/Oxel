//! Tests for creating and editing issues and pull requests.

use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    editing::{Branch, BranchComparison, OrgIssueType, RepoTemplatesAnswer},
    graph::PullExtraAnswer,
    models::{Issue, Label, Milestone, PullRequest, SearchPage, Team, User},
    vault::{MemoryVault, Vault},
};
use serde_json::{Value, json};
use store::{Change, OutboxState, Store};
use sync::{Action, Config, Created, Edit, Engine, Priority, editing, wants};
use testkit::FakeGitHub;

struct World {
    github: FakeGitHub,
    vault: Arc<MemoryVault>,
    dir: tempfile::TempDir,
}

impl World {
    fn signed_in() -> Self {
        let github = FakeGitHub::start();
        github.on_graphql("issueOrPullRequest", json!({ "data": {} }));
        let vault = Arc::new(MemoryVault::default());
        let access = github.add_user(1, "ana");
        vault.save(1, &tokens(&access)).unwrap();
        github.set("/notifications", json!([]));
        Self { github, vault, dir: tempfile::tempdir().unwrap() }
    }

    fn store(&self) -> Arc<Store> {
        let store = Arc::new(Store::open(&self.dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "ana".into(), ..Default::default() }).unwrap();
        store
    }

    fn engine(&self, store: &Arc<Store>, edit: impl FnOnce(&mut Config)) -> Arc<Engine> {
        let mut config = Config::new(self.dir.path().into());
        config.web = self.github.url();
        config.api = self.github.url();
        config.poll_every = Duration::from_secs(60);
        edit(&mut config);
        Arc::new(Engine::start(store.clone(), self.vault.clone(), config))
    }

    fn requests(&self, method: &str, path: &str) -> Vec<testkit::Recorded> {
        self.github.requests().into_iter().filter(|r| r.method == method && r.path == path).collect()
    }
}

fn tokens(access: &str) -> Tokens {
    Tokens { access: access.into(), refresh: None, expires_at: Some(now() + 9999), scopes: String::new() }
}

#[track_caller]
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(8), "waited too long for: {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn seed_issue_and_pull(store: &Store, repo: &str, number: u64) {
    let issue = json!({
        "id": 700, "node_id": "I_node_7", "number": number,
        "title": "Sample", "state": "open",
        "labels": [], "assignees": [], "milestone": null,
        "locked": false, "pinned": false, "type": null,
        "sub_issues_summary": {"total": 0, "completed": 0, "percent_completed": 0}
    });
    let pull = json!({
        "id": 700, "node_id": "PR_node_7", "number": number,
        "title": "Sample", "state": "open",
        "labels": [], "assignees": [],
        "requested_reviewers": [], "requested_teams": [],
        "milestone": null, "locked": false,
        "head": {"ref": "feat/x", "sha": "aaa111"},
        "base": {"ref": "main", "sha": "000000"}
    });
    let extra = json!({
        "repository": {
            "viewerPermission": "WRITE",
            "pullRequest": {
                "id": "PR_node_7",
                "headRefOid": "aaa111",
                "mergeable": "MERGEABLE",
                "mergeStateStatus": "BEHIND",
                "viewerSubscription": "SUBSCRIBED"
            }
        }
    });
    store.save_page(1, &wants::issue(repo, number).key(), &issue.to_string(), None, None).unwrap();
    store.save_page(1, &wants::pull(repo, number).key(), &pull.to_string(), None, None).unwrap();
    store.save_page(1, &wants::pull_extra(repo, number).key(), &extra.to_string(), None, None).unwrap();
}

#[test]
fn editing_wants_and_404_defaults() {
    let world = World::signed_in();
    world.github.set("/repos/o/r/labels", json!([{"name": "bug", "color": "d73a4a"}]));
    world.github.set("/repos/o/r/milestones", json!([{"number": 2, "title": "v2", "state": "open"}]));
    world.github.set("/repos/o/r/assignees", json!([{"id": 1, "login": "ana"}]));
    world.github.set("/repos/o/r/collaborators", json!([{"id": 2, "login": "ben"}]));
    world.github.set("/repos/o/r/teams", json!([{"id": 10, "name": "Core", "slug": "core"}]));
    world.github.set("/orgs/o/issue-types", json!([{"id": 1, "name": "Bug", "color": "red", "is_enabled": true}]));
    world
        .github
        .set("/repos/o/r/issues/7/sub_issues", json!([{"id": 800, "number": 8, "title": "Child", "state": "open"}]));
    world.github.set("/repos/o/r/issues/8/parent", json!({"id": 700, "number": 7, "title": "Parent", "state": "open"}));
    world.github.set(
        "/repos/o/r/compare/main...feat/x",
        json!({"status": "ahead", "ahead_by": 2, "behind_by": 0, "total_commits": 2, "commits": [], "files": []}),
    );
    world.github.set("/repos/o/r/branches", json!([{"name": "main", "commit": {"sha": "abc"}, "protected": true}]));
    world.github.on_graphql(
        "RepoTemplates",
        json!({
            "data": {
                "repository": {
                    "viewerPermission": "WRITE",
                    "hasIssuesEnabled": true,
                    "isArchived": false,
                    "defaultBranchRef": {"name": "main"},
                    "issueTemplates": [{"name": "Bug", "about": "Broken", "title": "[Bug] ", "body": "Steps", "filename": "bug.md"}],
                    "pullRequestTemplates": [{"filename": "pr.md", "body": "Summary"}]
                }
            }
        }),
    );

    let store = world.store();
    let engine = world.engine(&store, |_| {});
    let all = [
        editing::labels("o/r"),
        editing::milestones("o/r"),
        editing::assignees("o/r"),
        editing::collaborators("o/r"),
        editing::teams("o/r"),
        editing::issue_types("o"),
        editing::issue_types("no-types-org"),
        editing::templates("o/r"),
        editing::sub_issues("o/r", 7),
        editing::parent_issue("o/r", 8),
        editing::parent_issue("o/r", 7),
        editing::branch_comparison("o/r", "main", "feat/x"),
        editing::branches("o/r"),
    ];
    for w in &all {
        engine.want(1, w.clone(), Priority::Now, 0);
    }
    until("all editing wants fetched", || all.iter().all(|w| store.page(1, &w.key()).unwrap().is_some()));

    assert_eq!(store.list::<Label>(1, &editing::labels("o/r").key()).unwrap().unwrap()[0].name, "bug");
    assert_eq!(store.list::<Milestone>(1, &editing::milestones("o/r").key()).unwrap().unwrap()[0].number, 2);
    assert_eq!(store.list::<User>(1, &editing::assignees("o/r").key()).unwrap().unwrap()[0].login, "ana");
    assert_eq!(store.list::<User>(1, &editing::collaborators("o/r").key()).unwrap().unwrap()[0].login, "ben");
    assert_eq!(store.list::<Team>(1, &editing::teams("o/r").key()).unwrap().unwrap()[0].slug, "core");
    assert_eq!(
        store.page_as::<Vec<OrgIssueType>>(1, &editing::issue_types("o").key()).unwrap().unwrap()[0].name,
        "Bug"
    );
    assert!(
        store.page_as::<Vec<OrgIssueType>>(1, &editing::issue_types("no-types-org").key()).unwrap().unwrap().is_empty()
    );
    let tmpl =
        store.page_as::<RepoTemplatesAnswer>(1, &editing::templates("o/r").key()).unwrap().unwrap().repository.unwrap();
    assert!(tmpl.can_push());
    assert_eq!(tmpl.issue_templates.len(), 1);
    assert_eq!(tmpl.pull_request_templates.len(), 1);
    assert_eq!(store.list::<Issue>(1, &editing::sub_issues("o/r", 7).key()).unwrap().unwrap()[0].number, 8);
    assert_eq!(
        store.page_as::<Option<Issue>>(1, &editing::parent_issue("o/r", 8).key()).unwrap().unwrap().unwrap().number,
        7
    );
    assert!(store.page_as::<Option<Issue>>(1, &editing::parent_issue("o/r", 7).key()).unwrap().unwrap().is_none());
    assert_eq!(
        store
            .page_as::<BranchComparison>(1, &editing::branch_comparison("o/r", "main", "feat/x").key())
            .unwrap()
            .unwrap()
            .ahead_by,
        2
    );
    assert_eq!(store.list::<Branch>(1, &editing::branches("o/r").key()).unwrap().unwrap()[0].name, "main");
}

#[test]
fn edit_labels_optimistic_and_sends_put_once() {
    let world = World::signed_in();
    world.github.on_write("PUT", "/repos/o/r/issues/7/labels", 200, json!([{"name": "bug", "color": "d73a4a"}]));
    let store = world.store();
    seed_issue_and_pull(&store, "o/r", 7);
    store.save_page(1, &editing::labels("o/r").key(), r#"[{"name":"bug","color":"d73a4a"}]"#, None, None).unwrap();
    let engine = world.engine(&store, |_| {});

    engine.act(1, Action::edit("o/r", 7, Edit::Labels { names: vec!["bug".into()] })).unwrap();
    let issue: Issue = store.page_as(1, &wants::issue("o/r", 7).key()).unwrap().unwrap();
    let pull: PullRequest = store.page_as(1, &wants::pull("o/r", 7).key()).unwrap().unwrap();
    assert_eq!(issue.labels[0].name, "bug");
    assert_eq!(issue.labels[0].color, "d73a4a");
    assert_eq!(pull.labels[0].name, "bug");

    until("labels sent", || store.outbox(None).unwrap().is_empty());
    let reqs = world.requests("PUT", "/repos/o/r/issues/7/labels");
    assert_eq!(reqs.len(), 1);
    assert_eq!(serde_json::from_str::<Value>(&reqs[0].body).unwrap(), json!({"labels": ["bug"]}));
}

#[test]
fn edit_assignees_optimistic_and_sends_post_and_delete_once() {
    let world = World::signed_in();
    world.github.on_write("POST", "/repos/o/r/issues/7/assignees", 201, json!({}));
    world.github.on_write("DELETE", "/repos/o/r/issues/7/assignees", 200, json!({}));
    let store = world.store();
    seed_issue_and_pull(&store, "o/r", 7);
    // Pre-populate assignee "old" so remove is verified optimistically.
    let mut doc: Value =
        serde_json::from_str(&store.page(1, &wants::issue("o/r", 7).key()).unwrap().unwrap().body).unwrap();
    doc["assignees"] = json!([{"login": "old"}]);
    store.save_page(1, &wants::issue("o/r", 7).key(), &doc.to_string(), None, None).unwrap();
    let engine = world.engine(&store, |_| {});

    engine
        .act(1, Action::edit("o/r", 7, Edit::Assignees { add: vec!["ana".into()], remove: vec!["old".into()] }))
        .unwrap();
    let issue: Issue = store.page_as(1, &wants::issue("o/r", 7).key()).unwrap().unwrap();
    assert_eq!(issue.assignees.iter().map(|u| u.login.as_str()).collect::<Vec<_>>(), vec!["ana"]);

    until("assignees sent", || store.outbox(None).unwrap().is_empty());
    let posts = world.requests("POST", "/repos/o/r/issues/7/assignees");
    let dels = world.requests("DELETE", "/repos/o/r/issues/7/assignees");
    assert_eq!(posts.len(), 1);
    assert_eq!(dels.len(), 1);
    assert_eq!(serde_json::from_str::<Value>(&posts[0].body).unwrap(), json!({"assignees": ["ana"]}));
    assert_eq!(serde_json::from_str::<Value>(&dels[0].body).unwrap(), json!({"assignees": ["old"]}));
}

#[test]
fn edit_milestone_and_type_optimistic_and_send_patch_once() {
    let world = World::signed_in();
    world.github.on_write("PATCH", "/repos/o/r/issues/7", 200, json!({}));
    let store = world.store();
    seed_issue_and_pull(&store, "o/r", 7);
    store
        .save_page(1, &editing::milestones("o/r").key(), r#"[{"number":5,"title":"v2.5","state":"open"}]"#, None, None)
        .unwrap();
    store
        .save_page(
            1,
            &editing::issue_types("o").key(),
            r#"[{"id":1,"name":"Bug","color":"red","is_enabled":true}]"#,
            None,
            None,
        )
        .unwrap();
    let engine = world.engine(&store, |_| {});

    engine.act(1, Action::edit("o/r", 7, Edit::Milestone { number: Some(5) })).unwrap();
    let issue: Issue = store.page_as(1, &wants::issue("o/r", 7).key()).unwrap().unwrap();
    assert_eq!(issue.milestone.unwrap().title, "v2.5");

    engine.act(1, Action::edit("o/r", 7, Edit::Type { name: Some("Bug".into()) })).unwrap();
    let issue: Issue = store.page_as(1, &wants::issue("o/r", 7).key()).unwrap().unwrap();
    assert_eq!(issue.kind_name(), Some("Bug"));

    until("milestone and type sent", || store.outbox(None).unwrap().is_empty());
    let patches = world.requests("PATCH", "/repos/o/r/issues/7");
    assert_eq!(patches.len(), 2);
    assert_eq!(serde_json::from_str::<Value>(&patches[0].body).unwrap(), json!({"milestone": 5}));
    assert_eq!(serde_json::from_str::<Value>(&patches[1].body).unwrap(), json!({"type": "Bug"}));
}

#[test]
fn edit_reviewers_optimistic_and_sends_post_and_delete_once() {
    let world = World::signed_in();
    world.github.on_write("POST", "/repos/o/r/pulls/7/requested_reviewers", 201, json!({}));
    world.github.on_write("DELETE", "/repos/o/r/pulls/7/requested_reviewers", 200, json!({}));
    let store = world.store();
    seed_issue_and_pull(&store, "o/r", 7);
    let mut pr: Value =
        serde_json::from_str(&store.page(1, &wants::pull("o/r", 7).key()).unwrap().unwrap().body).unwrap();
    pr["requested_reviewers"] = json!([{"login": "old-rev"}]);
    pr["requested_teams"] = json!([{"slug": "old-team", "name": "Old"}]);
    store.save_page(1, &wants::pull("o/r", 7).key(), &pr.to_string(), None, None).unwrap();
    let engine = world.engine(&store, |_| {});

    engine
        .act(
            1,
            Action::edit(
                "o/r",
                7,
                Edit::Reviewers {
                    add_users: vec!["ben".into()],
                    add_teams: vec!["core".into()],
                    remove_users: vec!["old-rev".into()],
                    remove_teams: vec!["old-team".into()],
                },
            ),
        )
        .unwrap();
    let pull: PullRequest = store.page_as(1, &wants::pull("o/r", 7).key()).unwrap().unwrap();
    assert_eq!(pull.requested_reviewers.iter().map(|u| u.login.as_str()).collect::<Vec<_>>(), vec!["ben"]);
    assert_eq!(pull.requested_teams.iter().map(|t| t.slug.as_str()).collect::<Vec<_>>(), vec!["core"]);

    until("reviewers sent", || store.outbox(None).unwrap().is_empty());
    let posts = world.requests("POST", "/repos/o/r/pulls/7/requested_reviewers");
    let dels = world.requests("DELETE", "/repos/o/r/pulls/7/requested_reviewers");
    assert_eq!(posts.len(), 1);
    assert_eq!(dels.len(), 1);
    assert_eq!(
        serde_json::from_str::<Value>(&posts[0].body).unwrap(),
        json!({"reviewers": ["ben"], "team_reviewers": ["core"]})
    );
    assert_eq!(
        serde_json::from_str::<Value>(&dels[0].body).unwrap(),
        json!({"reviewers": ["old-rev"], "team_reviewers": ["old-team"]})
    );
}

#[test]
fn edit_lock_and_unlock_optimistic_and_send_once() {
    let world = World::signed_in();
    world.github.on_write("PUT", "/repos/o/r/issues/7/lock", 204, json!({}));
    world.github.on_write("DELETE", "/repos/o/r/issues/7/lock", 204, json!({}));
    let store = world.store();
    seed_issue_and_pull(&store, "o/r", 7);
    let engine = world.engine(&store, |_| {});

    engine.act(1, Action::edit("o/r", 7, Edit::Lock { locked: true, reason: Some("resolved".into()) })).unwrap();
    let issue: Issue = store.page_as(1, &wants::issue("o/r", 7).key()).unwrap().unwrap();
    assert!(issue.locked);

    engine.act(1, Action::edit("o/r", 7, Edit::Lock { locked: false, reason: None })).unwrap();
    let issue: Issue = store.page_as(1, &wants::issue("o/r", 7).key()).unwrap().unwrap();
    assert!(!issue.locked);

    until("lock and unlock sent", || store.outbox(None).unwrap().is_empty());
    let puts = world.requests("PUT", "/repos/o/r/issues/7/lock");
    let dels = world.requests("DELETE", "/repos/o/r/issues/7/lock");
    assert_eq!(puts.len(), 1);
    assert_eq!(dels.len(), 1);
    assert_eq!(serde_json::from_str::<Value>(&puts[0].body).unwrap(), json!({"lock_reason": "resolved"}));
}

/// The inbox puts back its own changes after every check. It once did so with all of them, and a
/// change the user had just taken back showed up again.
#[test]
fn news_in_the_inbox_leaves_other_changes_alone() {
    let world = World::signed_in();
    let checks = Arc::new(AtomicU32::new(0));
    let count = checks.clone();
    // Always something new, so every check is saved.
    world.github.on_any(move |request| {
        let new = || format!("2026-01-01T00:00:{:02}Z", count.fetch_add(1, Ordering::SeqCst) % 60);
        let subject = json!({ "title": "News", "type": "Issue", "url": null });
        let thread = |at: String| {
            json!([{ "id": "1", "unread": true, "reason": "mention", "updated_at": at,
                "subject": subject, "repository": { "id": 1, "full_name": "o/r" } }])
        };
        request.path.starts_with("/notifications").then(|| (200, thread(new())))
    });
    world.github.on_write("PUT", "/repos/o/r/issues/7/lock", 204, json!({}));
    world.github.on_write("DELETE", "/repos/o/r/issues/7/lock", 204, json!({}));
    let store = world.store();
    seed_issue_and_pull(&store, "o/r", 7);
    let engine = world.engine(&store, |c| c.poll_every = Duration::from_millis(1));
    until("a few checks", || checks.load(Ordering::SeqCst) > 3);

    for n in 0..200 {
        let locked = n % 2 == 0;
        engine.act(1, Action::edit("o/r", 7, Edit::Lock { locked, reason: None })).unwrap();
        thread::sleep(Duration::from_millis(1));
        let issue: Issue = store.page_as(1, &wants::issue("o/r", 7).key()).unwrap().unwrap();
        assert_eq!(issue.locked, locked, "change {n}");
    }
    assert!(checks.load(Ordering::SeqCst) > 10, "the inbox kept checking");
}

#[test]
fn edit_subscribe_and_pin_optimistic_and_send_graphql_once() {
    let world = World::signed_in();
    world.github.on_graphql("updateSubscription", json!({"data": {"updateSubscription": {"clientMutationId": null}}}));
    world.github.on_graphql("pinIssue", json!({"data": {"pinIssue": {"clientMutationId": null}}}));
    let store = world.store();
    seed_issue_and_pull(&store, "o/r", 7);
    let engine = world.engine(&store, |_| {});

    engine.act(1, Action::edit("o/r", 7, Edit::Subscribe { subscribed: false })).unwrap();
    let extra: PullExtraAnswer = store.page_as(1, &wants::pull_extra("o/r", 7).key()).unwrap().unwrap();
    assert_eq!(extra.repository.unwrap().pull_request.unwrap().viewer_subscription.as_deref(), Some("UNSUBSCRIBED"));

    engine.act(1, Action::edit("o/r", 7, Edit::Pin { pinned: true })).unwrap();
    let issue: Issue = store.page_as(1, &wants::issue("o/r", 7).key()).unwrap().unwrap();
    assert!(issue.pinned);

    until("graphql mutations sent", || store.outbox(None).unwrap().is_empty());
    let gqls = world.requests("POST", "/graphql");
    let sub: Vec<_> = gqls.iter().filter(|r| r.body.contains("updateSubscription")).collect();
    let pin: Vec<_> = gqls.iter().filter(|r| r.body.contains("pinIssue")).collect();
    assert_eq!(sub.len(), 1);
    assert_eq!(pin.len(), 1);
    let sub_body: Value = serde_json::from_str(&sub[0].body).unwrap();
    assert_eq!(sub_body["variables"]["input"], json!({"subscribableId": "I_node_7", "state": "UNSUBSCRIBED"}));
    let pin_body: Value = serde_json::from_str(&pin[0].body).unwrap();
    assert_eq!(pin_body["variables"]["input"], json!({"issueId": "I_node_7"}));
}

#[test]
fn edit_sub_issues_optimistic_and_send_once() {
    let world = World::signed_in();
    world.github.on_write("POST", "/repos/o/r/issues/7/sub_issues", 201, json!({"id": 900}));
    world.github.on_write("DELETE", "/repos/o/r/issues/7/sub_issue", 200, json!({"id": 900}));
    let store = world.store();
    seed_issue_and_pull(&store, "o/r", 7);
    store.save_page(1, &editing::sub_issues("o/r", 7).key(), "[]", None, None).unwrap();
    let engine = world.engine(&store, |_| {});

    engine.act(1, Action::edit("o/r", 7, Edit::AddSubIssue { id: 900 })).unwrap();
    assert_eq!(store.list::<Issue>(1, &editing::sub_issues("o/r", 7).key()).unwrap().unwrap().len(), 1);
    let issue: Issue = store.page_as(1, &wants::issue("o/r", 7).key()).unwrap().unwrap();
    assert_eq!(issue.sub_issues_summary.unwrap().total, 1);

    engine.act(1, Action::edit("o/r", 7, Edit::RemoveSubIssue { id: 900 })).unwrap();
    assert!(store.list::<Issue>(1, &editing::sub_issues("o/r", 7).key()).unwrap().unwrap().is_empty());
    let issue: Issue = store.page_as(1, &wants::issue("o/r", 7).key()).unwrap().unwrap();
    assert_eq!(issue.sub_issues_summary.unwrap().total, 0);

    until("sub_issues edits sent", || store.outbox(None).unwrap().is_empty());
    let posts = world.requests("POST", "/repos/o/r/issues/7/sub_issues");
    let dels = world.requests("DELETE", "/repos/o/r/issues/7/sub_issue");
    assert_eq!(posts.len(), 1);
    assert_eq!(dels.len(), 1);
    assert_eq!(serde_json::from_str::<Value>(&posts[0].body).unwrap(), json!({"sub_issue_id": 900}));
    assert_eq!(serde_json::from_str::<Value>(&dels[0].body).unwrap(), json!({"sub_issue_id": 900}));
}

#[test]
fn edit_change_base_and_update_branch_optimistic_and_send_once() {
    let world = World::signed_in();
    world.github.on_write("PATCH", "/repos/o/r/pulls/7", 200, json!({}));
    world.github.on_write("PUT", "/repos/o/r/pulls/7/update-branch", 202, json!({"message": "Updating"}));
    let store = world.store();
    seed_issue_and_pull(&store, "o/r", 7);
    let engine = world.engine(&store, |_| {});

    engine.act(1, Action::edit("o/r", 7, Edit::ChangeBase { branch: "release".into() })).unwrap();
    let pull: PullRequest = store.page_as(1, &wants::pull("o/r", 7).key()).unwrap().unwrap();
    assert_eq!(pull.base.name, "release");

    engine.act(1, Action::edit("o/r", 7, Edit::UpdateBranch { expected_head: "aaa111".into() })).unwrap();
    let extra: PullExtraAnswer = store.page_as(1, &wants::pull_extra("o/r", 7).key()).unwrap().unwrap();
    assert_eq!(extra.repository.unwrap().pull_request.unwrap().merge_state_status, "UNKNOWN");

    until("base and update-branch sent", || store.outbox(None).unwrap().is_empty());
    let patches = world.requests("PATCH", "/repos/o/r/pulls/7");
    let puts = world.requests("PUT", "/repos/o/r/pulls/7/update-branch");
    assert_eq!(patches.len(), 1);
    assert_eq!(puts.len(), 1);
    assert_eq!(serde_json::from_str::<Value>(&patches[0].body).unwrap(), json!({"base": "release"}));
    assert_eq!(serde_json::from_str::<Value>(&puts[0].body).unwrap(), json!({"expected_head_sha": "aaa111"}));
}

#[test]
fn edit_delete_branch_checks_sha_and_restore_branch_sends_once() {
    let world = World::signed_in();
    world
        .github
        .set("/repos/o/r/git/ref/heads/feat/x", json!({"ref": "refs/heads/feat/x", "object": {"sha": "aaa111"}}));
    world.github.on_write("DELETE", "/repos/o/r/git/refs/heads/feat/x", 204, json!({}));
    world.github.on_write(
        "POST",
        "/repos/o/r/git/refs",
        201,
        json!({"ref": "refs/heads/feat/x", "object": {"sha": "aaa111"}}),
    );
    let store = world.store();
    store
        .save_page(
            1,
            &editing::branches("o/r").key(),
            r#"[{"name":"feat/x","commit":{"sha":"aaa111"},"protected":false}]"#,
            None,
            None,
        )
        .unwrap();
    let engine = world.engine(&store, |_| {});

    // Mismatched sha fails without sending DELETE.
    engine.act(1, Action::edit("o/r", 7, Edit::DeleteBranch { name: "feat/x".into(), sha: "stale".into() })).unwrap();
    until("stale delete fails", || store.outbox(None).unwrap().first().is_some_and(|e| e.state == OutboxState::Failed));
    assert_eq!(world.requests("DELETE", "/repos/o/r/git/refs/heads/feat/x").len(), 0);
    let failed = store.outbox(None).unwrap().remove(0);
    engine.discard(&failed).unwrap();

    // Matching sha deletes, then restore recreates.
    engine.act(1, Action::edit("o/r", 7, Edit::DeleteBranch { name: "feat/x".into(), sha: "aaa111".into() })).unwrap();
    assert!(store.list::<Branch>(1, &editing::branches("o/r").key()).unwrap().unwrap().is_empty());

    engine.act(1, Action::edit("o/r", 7, Edit::RestoreBranch { name: "feat/x".into(), sha: "aaa111".into() })).unwrap();
    assert_eq!(store.list::<Branch>(1, &editing::branches("o/r").key()).unwrap().unwrap()[0].name, "feat/x");

    until("delete and restore sent", || store.outbox(None).unwrap().is_empty());
    assert_eq!(world.requests("DELETE", "/repos/o/r/git/refs/heads/feat/x").len(), 1);
    let posts = world.requests("POST", "/repos/o/r/git/refs");
    assert_eq!(posts.len(), 1);
    assert_eq!(
        serde_json::from_str::<Value>(&posts[0].body).unwrap(),
        json!({"ref": "refs/heads/feat/x", "sha": "aaa111"})
    );
}

#[test]
fn create_saves_setting_before_announcing_outbox() {
    let world = World::signed_in();
    world.github.on_write("POST", "/repos/o/r/pulls", 201, json!({"number": 55}));
    world.github.on_write("POST", "/repos/o/r/pulls/55/requested_reviewers", 201, json!({}));
    let store = world.store();
    let changes = store.changes();
    let engine = world.engine(&store, |_| {});

    let id = engine
        .create(
            1,
            Action::CreatePull {
                on_top: None,
                repo: "o/r".into(),
                head: "feat/x".into(),
                base: "main".into(),
                title: "Ship x".into(),
                body: "Details".into(),
                draft: true,
                reviewers: vec!["ben".into()],
                projects: vec![],
            },
        )
        .unwrap();

    // Wait for Outbox(1) where the entry is gone; the setting must already be saved when announced.
    let mut saw_created_on_announce = false;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(5) {
        if let Ok(Change::Outbox(1)) = changes.try_recv()
            && store.outbox(None).unwrap().is_empty()
        {
            let saved: Option<Created> = store.setting(&format!("created:{id}")).unwrap();
            assert_eq!(saved, Some(Created { number: 55, repo: "o/r".into(), is_pr: true }));
            saw_created_on_announce = true;
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert!(saw_created_on_announce, "did not observe created:{id} when Outbox(1) announced");
    assert_eq!(world.requests("POST", "/repos/o/r/pulls").len(), 1);
    let rev = world.requests("POST", "/repos/o/r/pulls/55/requested_reviewers");
    assert_eq!(rev.len(), 1);
    assert_eq!(serde_json::from_str::<Value>(&rev[0].body).unwrap(), json!({"reviewers": ["ben"]}));
}

#[test]
fn create_422_keeps_reason_and_take_back_allows_resend() {
    let world = World::signed_in();
    world.github.fail_next(
        "POST",
        "/repos/o/r/issues",
        422,
        &[],
        json!({"message": "Validation Failed", "errors": [{"message": "title can't be blank"}]}),
    );
    world.github.on_write("POST", "/repos/o/r/issues", 201, json!({"number": 99}));
    let store = world.store();
    let engine = world.engine(&store, |_| {});

    let _ = engine
        .create(
            1,
            Action::CreateIssue {
                repo: "o/r".into(),
                title: "".into(),
                body: "Body".into(),
                labels: vec!["bug".into()],
                assignees: vec![],
                milestone: None,
                kind: None,
                projects: vec![],
            },
        )
        .unwrap();

    until("create fails with 422", || {
        store.outbox(None).unwrap().first().is_some_and(|e| e.state == OutboxState::Failed)
    });
    let failed = store.outbox(None).unwrap().remove(0);
    let err = failed.error.as_deref().unwrap();
    assert!(err.contains("Validation Failed") && err.contains("title can't be blank"), "unexpected error: {err}");

    let mut action = engine.take_back(&failed).expect("take_back returns failed action");
    assert!(store.outbox(None).unwrap().is_empty());
    if let Action::CreateIssue { title, .. } = &mut action {
        *title = "Fixed title".into();
    }
    let id2 = engine.create(1, action).unwrap();
    until("resent create succeeds", || store.outbox(None).unwrap().is_empty());
    assert_eq!(
        store.setting::<Created>(&format!("created:{id2}")).unwrap(),
        Some(Created { number: 99, repo: "o/r".into(), is_pr: false })
    );
    assert_eq!(world.requests("POST", "/repos/o/r/issues").len(), 2);
}

#[test]
fn create_unknown_outcome_recovers_single_match_without_sending_twice() {
    let world = World::signed_in();
    let created_at = testkit::demo::now_iso();
    world.github.on_write("POST", "/repos/o/r/issues", 502, json!({"message": "Bad Gateway"}));
    world.github.set(
        "/repos/o/r/issues",
        json!([{
            "id": 123, "number": 77, "title": "Lost response", "state": "open",
            "user": {"id": 1, "login": "ana"},
            "created_at": created_at, "pull_request": null
        }]),
    );
    let store = world.store();
    let engine = world.engine(&store, |_| {});

    let id = engine
        .create(
            1,
            Action::CreateIssue {
                repo: "o/r".into(),
                title: "Lost response".into(),
                body: "body".into(),
                labels: vec![],
                assignees: vec![],
                milestone: None,
                kind: None,
                projects: vec![],
            },
        )
        .unwrap();

    until("recovered issue unqueued", || store.outbox(None).unwrap().is_empty());
    assert_eq!(world.requests("POST", "/repos/o/r/issues").len(), 1);
    assert_eq!(
        store.setting::<Created>(&format!("created:{id}")).unwrap(),
        Some(Created { number: 77, repo: "o/r".into(), is_pr: false })
    );
}

#[test]
fn read_only_blocks_all_new_edits_and_creates() {
    let world = World::signed_in();
    let store = world.store();
    let engine = world.engine(&store, |c| c.read_only = true);

    let actions = vec![
        Action::edit("o/r", 7, Edit::Labels { names: vec!["bug".into()] }),
        Action::edit("o/r", 7, Edit::Assignees { add: vec!["ana".into()], remove: vec![] }),
        Action::edit("o/r", 7, Edit::Milestone { number: Some(1) }),
        Action::edit(
            "o/r",
            7,
            Edit::Reviewers {
                add_users: vec!["ben".into()],
                add_teams: vec![],
                remove_users: vec![],
                remove_teams: vec![],
            },
        ),
        Action::edit("o/r", 7, Edit::Type { name: Some("Bug".into()) }),
        Action::edit("o/r", 7, Edit::Lock { locked: true, reason: None }),
        Action::edit("o/r", 7, Edit::Subscribe { subscribed: false }),
        Action::edit("o/r", 7, Edit::AddSubIssue { id: 10 }),
        Action::edit("o/r", 7, Edit::RemoveSubIssue { id: 10 }),
        Action::edit("o/r", 7, Edit::ChangeBase { branch: "dev".into() }),
        Action::edit("o/r", 7, Edit::UpdateBranch { expected_head: "abc".into() }),
        Action::edit("o/r", 7, Edit::DeleteBranch { name: "feat/x".into(), sha: "abc".into() }),
        Action::edit("o/r", 7, Edit::RestoreBranch { name: "feat/x".into(), sha: "abc".into() }),
        Action::edit("o/r", 7, Edit::Pin { pinned: true }),
        Action::CreateIssue {
            repo: "o/r".into(),
            title: "t".into(),
            body: "b".into(),
            labels: vec![],
            assignees: vec![],
            milestone: None,
            kind: None,
            projects: vec![],
        },
        Action::CreatePull {
            on_top: None,
            repo: "o/r".into(),
            head: "feat/x".into(),
            base: "main".into(),
            title: "t".into(),
            body: "b".into(),
            draft: false,
            reviewers: vec![],
            projects: vec![],
        },
    ];
    let total = actions.len();
    for action in actions {
        engine.create(1, action).unwrap();
    }
    until("all read-only actions fail", || {
        let outbox = store.outbox(None).unwrap();
        outbox.len() == total && outbox.iter().all(|e| e.state == OutboxState::Failed)
    });
    let non_poll: Vec<_> =
        world.github.requests().into_iter().filter(|r| !r.path.starts_with("/notifications")).collect();
    assert!(non_poll.is_empty(), "read-only mode sent requests: {non_poll:?}");
}

#[test]
fn demo_server_supports_wants_edits_and_creating_issue_and_pr() {
    let gh = testkit::demo::start_on(0);
    let dir = tempfile::tempdir().unwrap();
    let vault = Arc::new(MemoryVault::default());
    vault.save(1, &tokens("demo-1")).unwrap();
    let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
    store.save_account(&User { id: 1, login: "mona-dev".into(), ..Default::default() }).unwrap();

    let mut config = Config::new(dir.path().into());
    config.web = gh.url();
    config.api = gh.url();
    config.poll_every = Duration::from_secs(60);
    let engine = Arc::new(Engine::start(store.clone(), vault, config));

    // Fetch wants from demo server.
    let w_labels = editing::labels("acme/rocket");
    let w_types = editing::issue_types("acme");
    let w_no_types = editing::issue_types("moonbase");
    let w_tmpl = editing::templates("acme/rocket");
    let w_subs = editing::sub_issues("acme/rocket", 38);
    let w_parent = editing::parent_issue("acme/rocket", 39);
    let w_cmp = editing::branch_comparison("acme/rocket", "main", "feat/gimbal-v2");
    for w in [&w_labels, &w_types, &w_no_types, &w_tmpl, &w_subs, &w_parent, &w_cmp] {
        engine.want(1, w.clone(), Priority::Now, 0);
    }
    until("demo wants loaded", || {
        [&w_labels, &w_types, &w_no_types, &w_tmpl, &w_subs, &w_parent, &w_cmp]
            .iter()
            .all(|w| store.page(1, &w.key()).unwrap().is_some())
    });
    assert!(!store.list::<Label>(1, &w_labels.key()).unwrap().unwrap().is_empty());
    assert!(!store.page_as::<Vec<OrgIssueType>>(1, &w_types.key()).unwrap().unwrap().is_empty());
    assert!(store.page_as::<Vec<OrgIssueType>>(1, &w_no_types.key()).unwrap().unwrap().is_empty());
    assert_eq!(store.list::<Issue>(1, &w_subs.key()).unwrap().unwrap()[0].number, 39);
    assert_eq!(store.page_as::<Option<Issue>>(1, &w_parent.key()).unwrap().unwrap().unwrap().number, 38);
    assert_eq!(store.page_as::<BranchComparison>(1, &w_cmp.key()).unwrap().unwrap().status, "diverged");

    // Create an issue and a pull request, then check they show up in pages and search.
    let issue_entry = engine
        .create(
            1,
            Action::CreateIssue {
                repo: "acme/rocket".into(),
                title: "Calibrate thrust sensor".into(),
                body: "Check zero offset".into(),
                labels: vec!["bug".into()],
                assignees: vec!["mona-dev".into()],
                milestone: Some(5),
                kind: Some("Bug".into()),
                projects: vec![],
            },
        )
        .unwrap();
    let pr_entry = engine
        .create(
            1,
            Action::CreatePull {
                on_top: None,
                repo: "acme/rocket".into(),
                head: "feat/gimbal-v2".into(),
                base: "main".into(),
                title: "Tune gimbal damping".into(),
                body: "Reduces overshoot".into(),
                draft: false,
                reviewers: vec!["ada".into()],
                projects: vec![],
            },
        )
        .unwrap();
    until("demo creates sent", || store.outbox(None).unwrap().is_empty());

    let c_issue: Created = store.setting(&format!("created:{issue_entry}")).unwrap().unwrap();
    let c_pr: Created = store.setting(&format!("created:{pr_entry}")).unwrap().unwrap();
    assert!(!c_issue.is_pr);
    assert!(c_pr.is_pr);

    let w_new_issue = wants::issue("acme/rocket", c_issue.number);
    let w_new_pr = wants::pull("acme/rocket", c_pr.number);
    let w_search = wants::search("repo:acme/rocket Calibrate", "updated", 1);
    for w in [&w_new_issue, &w_new_pr, &w_search] {
        engine.want(1, w.clone(), Priority::Now, 0);
    }
    until("created items fetched", || {
        [&w_new_issue, &w_new_pr, &w_search].iter().all(|w| store.page(1, &w.key()).unwrap().is_some())
    });
    let fetched_issue: Issue = store.page_as(1, &w_new_issue.key()).unwrap().unwrap();
    assert_eq!(fetched_issue.title, "Calibrate thrust sensor");
    assert_eq!(fetched_issue.kind_name(), Some("Bug"));
    let fetched_pr: PullRequest = store.page_as(1, &w_new_pr.key()).unwrap().unwrap();
    assert_eq!(fetched_pr.title, "Tune gimbal damping");
    assert_eq!(fetched_pr.requested_reviewers[0].login, "ada");
    let found: SearchPage<Issue> = store.page_as(1, &w_search.key()).unwrap().unwrap();
    assert_eq!(found.items.len(), 1);
    assert_eq!(found.items[0].number, c_issue.number);
}
