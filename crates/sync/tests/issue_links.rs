//! Issue links (blocked by, blocking, related, duplicate, linked PRs/branches) and issue subscriptions
//! against the demo server on `acme/rocket#38`.

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    graph::{IssueExtra, IssueExtraAnswer, LinkedIssue, LinkedPull, RepoName},
    issue_fields::{IssueFieldsAnswer, STATUS},
    models::{Issue, User},
    projects::InProject,
    vault::{MemoryVault, Vault},
};
use serde_json::{Value, json};
use store::{OutboxState, Store};
use sync::{Action, Config, Edit, Engine, Priority, issue_links::LinkChange, projects::NewValue, wants};
use testkit::FakeGitHub;

const REPO: &str = "acme/rocket";
const NUMBER: u64 = 38;
const ISSUE_38_ID: &str = "I_acme_rocket_38";

struct World {
    /// First, so it is dropped before the server it still asks things.
    engine: Engine,
    github: FakeGitHub,
    store: Arc<Store>,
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
        // Let the initial inbox poll finish so stray `issueOrPullRequest` requests don't race `fail_next`.
        until("initial inbox poll", || github.requests().iter().any(|r| r.body.contains("issueOrPullRequest")));
        Self { github, store, engine, _dir: dir }
    }

    fn load(&self, want: &sync::Want) {
        self.engine.want(1, want.clone(), Priority::Now, 0);
        until("loaded", || self.store.page(1, &want.key()).unwrap().is_some());
    }

    fn act(&self, edit: Edit) {
        self.engine.act(1, Action::edit(REPO, NUMBER, edit)).unwrap();
    }

    fn extra(&self) -> IssueExtra {
        let ans: IssueExtraAnswer = self.store.page_as(1, &wants::issue_extra(REPO, NUMBER).key()).unwrap().unwrap();
        ans.repository.unwrap().issue.unwrap()
    }

    fn extra_answer(&self) -> IssueExtraAnswer {
        self.store.page_as(1, &wants::issue_extra(REPO, NUMBER).key()).unwrap().unwrap()
    }

    fn issue(&self) -> Issue {
        self.store.page_as(1, &wants::issue(REPO, NUMBER).key()).unwrap().unwrap()
    }

    fn mutations(&self) -> Vec<(String, Value)> {
        self.github
            .requests()
            .into_iter()
            .filter(|r| r.method == "POST" && r.path == "/graphql")
            .filter_map(|r| serde_json::from_str::<Value>(&r.body).ok())
            .filter(|v| v["query"].as_str().is_some_and(|q| q.trim_start().starts_with("mutation")))
            .map(|v| (v["query"].as_str().unwrap_or("").to_string(), v["variables"]["input"].clone()))
            .collect()
    }
}

#[track_caller]
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(15), "waited too long: {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn linked_issue(id: &str, number: u64, title: &str, state: &str, repo: &str) -> LinkedIssue {
    LinkedIssue {
        id: id.into(),
        number,
        title: title.into(),
        state: state.into(),
        state_reason: None,
        repository: RepoName { name_with_owner: repo.into(), is_private: false },
    }
}

fn linked_pull(id: &str, number: u64, title: &str, repo: &str) -> LinkedPull {
    LinkedPull {
        id: id.into(),
        number,
        title: title.into(),
        state: "OPEN".into(),
        is_draft: false,
        repository: RepoName { name_with_owner: repo.into(), is_private: false },
    }
}

fn issue_rocket_39() -> LinkedIssue {
    linked_issue("I_acme_rocket_39", 39, "Add cold-chamber regression test for telemetry ring", "OPEN", REPO)
}
fn issue_website_3() -> LinkedIssue {
    linked_issue("I_acme_website_3", 3, "Support Internet Explorer 11 flexbox fallback", "CLOSED", "acme/website")
}
fn issue_website_9() -> LinkedIssue {
    linked_issue("I_acme_website_9", 9, "Launch plan", "OPEN", "acme/website")
}
fn issue_website_10() -> LinkedIssue {
    linked_issue("I_acme_website_10", 10, "Landing site", "OPEN", "acme/website")
}
fn pull_rocket_40() -> LinkedPull {
    linked_pull("PR_acme_rocket_40", 40, "Throttle curve clamping", REPO)
}
fn pull_rocket_42() -> LinkedPull {
    linked_pull("PR_acme_rocket_42", 42, "Stream thruster telemetry instead of polling", REPO)
}

struct Case {
    label: &'static str,
    setup_duplicate: bool,
    change: LinkChange,
    mutation: &'static str,
    input: Value,
    check: fn(&IssueExtra, &Issue),
}

fn all_cases(repo_id: &str, oid: &str) -> Vec<Case> {
    vec![
        Case {
            label: "blocked_by_on",
            setup_duplicate: false,
            change: LinkChange::BlockedBy { other: issue_website_3(), on: true },
            mutation: "addBlockedBy",
            input: json!({ "issueId": ISSUE_38_ID, "blockingIssueId": "I_acme_website_3" }),
            check: |ex, _| {
                assert_eq!(ex.blocked_by.total_count, 3);
                assert!(ex.blocked_by.iter().any(|i| i.id == "I_acme_website_3"));
            },
        },
        Case {
            label: "blocked_by_off",
            setup_duplicate: false,
            change: LinkChange::BlockedBy { other: issue_rocket_39(), on: false },
            mutation: "removeBlockedBy",
            input: json!({ "issueId": ISSUE_38_ID, "blockingIssueId": "I_acme_rocket_39" }),
            check: |ex, _| {
                assert_eq!(ex.blocked_by.total_count, 1);
                assert!(ex.blocked_by.iter().all(|i| i.id != "I_acme_rocket_39"));
            },
        },
        Case {
            label: "blocking_on",
            setup_duplicate: false,
            change: LinkChange::Blocking { other: issue_website_3(), on: true },
            mutation: "addBlockedBy",
            input: json!({ "issueId": "I_acme_website_3", "blockingIssueId": ISSUE_38_ID }),
            check: |ex, _| {
                assert_eq!(ex.blocking.total_count, 2);
                assert!(ex.blocking.iter().any(|i| i.id == "I_acme_website_3"));
            },
        },
        Case {
            label: "blocking_off",
            setup_duplicate: false,
            change: LinkChange::Blocking { other: issue_website_10(), on: false },
            mutation: "removeBlockedBy",
            input: json!({ "issueId": "I_acme_website_10", "blockingIssueId": ISSUE_38_ID }),
            check: |ex, _| {
                assert_eq!(ex.blocking.total_count, 0);
                assert!(ex.blocking.iter().all(|i| i.id != "I_acme_website_10"));
            },
        },
        Case {
            label: "related_on",
            setup_duplicate: false,
            change: LinkChange::Related { other: issue_website_3(), on: true },
            mutation: "addRelatesTo",
            input: json!({ "issueId": ISSUE_38_ID, "relatedIssueId": "I_acme_website_3" }),
            check: |ex, _| {
                assert_eq!(ex.relates_to.total_count, 2);
                assert!(ex.relates_to.iter().any(|i| i.id == "I_acme_website_3"));
            },
        },
        Case {
            label: "related_off",
            setup_duplicate: false,
            change: LinkChange::Related { other: issue_website_9(), on: false },
            mutation: "removeRelatesTo",
            input: json!({ "issueId": ISSUE_38_ID, "relatedIssueId": "I_acme_website_9" }),
            check: |ex, _| {
                assert_eq!(ex.relates_to.total_count, 0);
                assert!(ex.relates_to.iter().all(|i| i.id != "I_acme_website_9"));
            },
        },
        Case {
            label: "duplicate_on",
            setup_duplicate: false,
            change: LinkChange::Duplicate { other: issue_rocket_39(), on: true },
            mutation: "closeIssue",
            input: json!({ "issueId": ISSUE_38_ID, "stateReason": "DUPLICATE", "duplicateIssueId": "I_acme_rocket_39" }),
            check: |ex, issue| {
                assert_eq!(ex.duplicate_of.as_ref().map(|d| d.id.as_str()), Some("I_acme_rocket_39"));
                assert_eq!(ex.state_reason.as_deref(), Some("DUPLICATE"));
                assert_eq!(issue.state, "closed");
                assert_eq!(issue.state_reason.as_deref(), Some("duplicate"));
            },
        },
        Case {
            label: "duplicate_off",
            setup_duplicate: true,
            change: LinkChange::Duplicate { other: issue_rocket_39(), on: false },
            mutation: "unmarkIssueAsDuplicate",
            input: json!({ "duplicateId": ISSUE_38_ID, "canonicalId": "I_acme_rocket_39" }),
            check: |ex, _| {
                assert!(ex.duplicate_of.is_none());
            },
        },
        Case {
            label: "pull_on",
            setup_duplicate: false,
            change: LinkChange::Pull { other: pull_rocket_40(), on: true },
            mutation: "addCloseIssueReferences",
            input: json!({ "issueId": ISSUE_38_ID, "pullRequestIds": ["PR_acme_rocket_40"] }),
            check: |ex, _| {
                let pulls: Vec<_> = ex.closed_by_pull_requests_references.as_ref().unwrap().iter().collect();
                assert_eq!(pulls.len(), 2);
                assert!(pulls.iter().any(|p| p.id == "PR_acme_rocket_40"));
            },
        },
        Case {
            label: "pull_off",
            setup_duplicate: false,
            change: LinkChange::Pull { other: pull_rocket_42(), on: false },
            mutation: "removeCloseIssueReferences",
            input: json!({ "issueId": ISSUE_38_ID, "pullRequestIds": ["PR_acme_rocket_42"] }),
            check: |ex, _| {
                let pulls: Vec<_> = ex.closed_by_pull_requests_references.as_ref().unwrap().iter().collect();
                assert!(pulls.is_empty());
            },
        },
        Case {
            label: "branch_create",
            setup_duplicate: false,
            change: LinkChange::Branch {
                name: "38-cold-start".into(),
                oid: oid.into(),
                repo: REPO.into(),
                repo_id: repo_id.into(),
            },
            mutation: "createLinkedBranch",
            input: json!({ "issueId": ISSUE_38_ID, "name": "38-cold-start", "oid": oid, "repositoryId": repo_id }),
            check: |ex, _| {
                let names: Vec<_> =
                    ex.linked_branches.iter().filter_map(|b| b.r#ref.as_ref().map(|r| r.name.as_str())).collect();
                assert_eq!(names.len(), 2);
                assert!(names.contains(&"38-cold-start"));
            },
        },
        Case {
            label: "branch_unlink",
            setup_duplicate: false,
            change: LinkChange::UnlinkBranch { id: "LB_38".into() },
            mutation: "deleteLinkedBranch",
            input: json!({ "linkedBranchId": "LB_38" }),
            check: |ex, _| {
                assert_eq!(ex.linked_branches.iter().count(), 0);
            },
        },
    ]
}

fn mark_duplicate_first(world: &World) {
    world.act(Edit::Link(LinkChange::Duplicate { other: issue_rocket_39(), on: true }));
    until("setup duplicate sent", || world.store.outbox(None).unwrap().is_empty());
    until("setup duplicate refetched", || {
        world.extra().duplicate_of.as_ref().is_some_and(|d| d.id == "I_acme_rocket_39")
    });
}

#[test]
fn every_link_change_shows_at_once_sends_once_and_matches_refetch() {
    let probe = World::new();
    probe.load(&wants::issue_extra(REPO, NUMBER));
    let repo = probe.extra_answer().repository.unwrap();
    let oid = repo.default_branch_ref.unwrap().target.unwrap().oid;
    let cases = all_cases(&repo.id, &oid);
    drop(probe);

    thread::scope(|scope| {
        for case in &cases {
            scope.spawn(move || {
                let world = World::new();
                world.load(&wants::issue_extra(REPO, NUMBER));
                world.load(&wants::issue(REPO, NUMBER));
                if case.setup_duplicate {
                    mark_duplicate_first(&world);
                }
                world.github.clear_requests();

                // (a) Shown at once while the server is held back.
                let held = world.github.hold();
                world.act(Edit::Link(case.change.clone()));
                (case.check)(&world.extra(), &world.issue());
                assert!(world.mutations().is_empty(), "{}: sent before release", case.label);
                drop(held);

                // (b) Sent exactly once with the right mutation name and input.
                until(case.label, || world.store.outbox(None).unwrap().is_empty());
                let sent = world.mutations();
                assert_eq!(sent.len(), 1, "{}: {sent:?}", case.label);
                assert!(sent[0].0.contains(case.mutation), "{}: {}", case.label, sent[0].0);
                assert_eq!(sent[0].1, case.input, "{}", case.label);

                // (c) Still right after the server's answer was fetched again.
                until(&format!("{} refetched", case.label), || {
                    world.github.requests().iter().any(|r| r.body.contains("IssueExtra"))
                        && !world.engine.page_state(1, &wants::issue_extra(REPO, NUMBER).key()).loading
                });
                if matches!(case.change, LinkChange::Duplicate { on: true, .. }) {
                    until("issue refetched", || {
                        world
                            .github
                            .requests()
                            .iter()
                            .any(|r| r.method == "GET" && r.path == "/repos/acme/rocket/issues/38")
                            && !world.engine.page_state(1, &wants::issue(REPO, NUMBER).key()).loading
                    });
                }
                (case.check)(&world.extra(), &world.issue());
            });
        }
    });
}

#[test]
fn refused_link_changes_fail_and_restore_page() {
    let probe = World::new();
    probe.load(&wants::issue_extra(REPO, NUMBER));
    let repo = probe.extra_answer().repository.unwrap();
    let oid = repo.default_branch_ref.unwrap().target.unwrap().oid;
    let repo_id = repo.id;
    drop(probe);

    struct RefusalCase {
        label: &'static str,
        setup_duplicate: bool,
        change: LinkChange,
        server_refusal: Option<&'static str>,
        expected_error: &'static str,
    }

    let cases = [
        // Real demo refusal: #38 already blocks website#10, so BlockedBy website#10 makes a circle.
        RefusalCase {
            label: "blocked_by_cycle",
            setup_duplicate: false,
            change: LinkChange::BlockedBy { other: issue_website_10(), on: true },
            server_refusal: None,
            expected_error: "Dependency would create a cycle",
        },
        // Real demo refusal: 38-telemetry-stalls already exists.
        RefusalCase {
            label: "branch_exists",
            setup_duplicate: false,
            change: LinkChange::Branch {
                name: "38-telemetry-stalls".into(),
                oid: oid.clone(),
                repo: REPO.into(),
                repo_id: repo_id.clone(),
            },
            server_refusal: None,
            expected_error: "A ref with that name already exists",
        },
        RefusalCase {
            label: "blocked_by_off_refused",
            setup_duplicate: false,
            change: LinkChange::BlockedBy { other: issue_rocket_39(), on: false },
            server_refusal: Some("Permission denied"),
            expected_error: "Permission denied",
        },
        RefusalCase {
            label: "blocking_on_refused",
            setup_duplicate: false,
            change: LinkChange::Blocking { other: issue_website_3(), on: true },
            server_refusal: Some("Permission denied"),
            expected_error: "Permission denied",
        },
        RefusalCase {
            label: "blocking_off_refused",
            setup_duplicate: false,
            change: LinkChange::Blocking { other: issue_website_10(), on: false },
            server_refusal: Some("Permission denied"),
            expected_error: "Permission denied",
        },
        RefusalCase {
            label: "related_on_refused",
            setup_duplicate: false,
            change: LinkChange::Related { other: issue_website_3(), on: true },
            server_refusal: Some("Permission denied"),
            expected_error: "Permission denied",
        },
        RefusalCase {
            label: "related_off_refused",
            setup_duplicate: false,
            change: LinkChange::Related { other: issue_website_9(), on: false },
            server_refusal: Some("Permission denied"),
            expected_error: "Permission denied",
        },
        RefusalCase {
            label: "duplicate_on_refused",
            setup_duplicate: false,
            change: LinkChange::Duplicate { other: issue_rocket_39(), on: true },
            server_refusal: Some("Permission denied"),
            expected_error: "Permission denied",
        },
        RefusalCase {
            label: "duplicate_off_refused",
            setup_duplicate: true,
            change: LinkChange::Duplicate { other: issue_rocket_39(), on: false },
            server_refusal: Some("Permission denied"),
            expected_error: "Permission denied",
        },
        RefusalCase {
            label: "pull_on_refused",
            setup_duplicate: false,
            change: LinkChange::Pull { other: pull_rocket_40(), on: true },
            server_refusal: Some("Permission denied"),
            expected_error: "Permission denied",
        },
        RefusalCase {
            label: "pull_off_refused",
            setup_duplicate: false,
            change: LinkChange::Pull { other: pull_rocket_42(), on: false },
            server_refusal: Some("Permission denied"),
            expected_error: "Permission denied",
        },
        RefusalCase {
            label: "branch_unlink_refused",
            setup_duplicate: false,
            change: LinkChange::UnlinkBranch { id: "LB_38".into() },
            server_refusal: Some("Permission denied"),
            expected_error: "Permission denied",
        },
    ];

    thread::scope(|scope| {
        for case in &cases {
            scope.spawn(move || {
                let world = World::new();
                world.load(&wants::issue_extra(REPO, NUMBER));
                world.load(&wants::issue(REPO, NUMBER));
                if case.setup_duplicate {
                    mark_duplicate_first(&world);
                }
                let before_extra = world.extra();
                let before_issue = world.issue();

                let held = world.github.hold();
                if let Some(msg) = case.server_refusal {
                    world.github.refuse_next_change(msg);
                }
                world.act(Edit::Link(case.change.clone()));
                assert_ne!(world.extra(), before_extra, "{}: should show optimistically", case.label);
                drop(held);

                until(&format!("{} failed", case.label), || {
                    world.store.outbox(None).unwrap().iter().any(|e| e.state == OutboxState::Failed)
                });
                let outbox = world.store.outbox(None).unwrap();
                assert_eq!(outbox.len(), 1, "{}: {outbox:?}", case.label);
                assert_eq!(outbox[0].state, OutboxState::Failed, "{}", case.label);
                assert!(
                    outbox[0].error.as_deref().is_some_and(|e| e.contains(case.expected_error)),
                    "{}: {:?}",
                    case.label,
                    outbox[0].error
                );

                until(&format!("{} restored", case.label), || {
                    world.extra() == before_extra && world.issue() == before_issue
                });
            });
        }
    });
}

#[test]
fn hidden_blocker_count_stays_one_while_blockers_come_and_go() {
    let world = World::new();
    world.load(&wants::issue_extra(REPO, NUMBER));
    assert_eq!(world.extra().blocked_by.hidden(), 1);
    assert_eq!(world.extra().blocked_by.total_count, 2);

    let steps = [
        (LinkChange::BlockedBy { other: issue_website_3(), on: true }, 3, 2),
        (LinkChange::BlockedBy { other: issue_rocket_39(), on: false }, 2, 1),
        (LinkChange::BlockedBy { other: issue_website_3(), on: false }, 1, 0),
    ];
    for (change, want_total, want_visible) in steps {
        world.github.clear_requests();
        let held = world.github.hold();
        world.act(Edit::Link(change));
        let immediate = world.extra().blocked_by;
        assert_eq!(immediate.hidden(), 1);
        assert_eq!(immediate.total_count, want_total);
        assert_eq!(immediate.iter().count(), want_visible);
        drop(held);

        until("blocker change sent", || world.store.outbox(None).unwrap().is_empty());
        until("issue_extra refetched", || {
            world.github.requests().iter().any(|r| r.body.contains("IssueExtra"))
                && !world.engine.page_state(1, &wants::issue_extra(REPO, NUMBER).key()).loading
        });
        let refreshed = world.extra().blocked_by;
        assert_eq!(refreshed.hidden(), 1);
        assert_eq!(refreshed.total_count, want_total);
        assert_eq!(refreshed.iter().count(), want_visible);
    }
}

#[test]
fn subscribe_on_issue_updates_issue_extra_at_once_and_after_sending() {
    let world = World::new();
    world.load(&wants::issue_extra(REPO, NUMBER));
    assert_eq!(world.extra().viewer_subscription.as_deref(), Some("SUBSCRIBED"));

    for (subscribed, expected) in [(false, "UNSUBSCRIBED"), (true, "SUBSCRIBED")] {
        world.github.clear_requests();
        let held = world.github.hold();
        world.act(Edit::Subscribe { subscribed });
        assert_eq!(world.extra().viewer_subscription.as_deref(), Some(expected));
        drop(held);

        until("subscription sent", || world.store.outbox(None).unwrap().is_empty());
        let sent = world.mutations();
        assert_eq!(sent.len(), 1);
        assert!(sent[0].0.contains("updateSubscription"));
        until("issue_extra refetched", || {
            world.github.requests().iter().any(|r| r.body.contains("IssueExtra"))
                && !world.engine.page_state(1, &wants::issue_extra(REPO, NUMBER).key()).loading
        });
        assert_eq!(world.extra().viewer_subscription.as_deref(), Some(expected));
    }
}

#[test]
fn a_parent_shows_at_once_is_sent_to_the_parent_and_goes_when_refused() {
    let world = World::new();
    world.load(&wants::issue_extra(REPO, NUMBER));
    world.load(&wants::issue(REPO, NUMBER));
    let id = world.issue().id;
    let change = |on| Edit::Link(LinkChange::Parent { id, parent: issue_website_9(), on });
    let writes = |method: &str| {
        let sent = world.github.requests().into_iter().filter(|r| r.method == method && r.path.contains("/sub_issue"));
        sent.map(|r| (r.path, serde_json::from_str::<Value>(&r.body).unwrap())).collect::<Vec<_>>()
    };
    let parent = || world.extra().parent.map(|parent| parent.number);
    for (on, method, path, body) in [
        (true, "POST", "sub_issues", json!({ "sub_issue_id": id, "replace_parent": true })),
        (false, "DELETE", "sub_issue", json!({ "sub_issue_id": id })),
    ] {
        let held = world.github.hold();
        world.act(change(on));
        assert_eq!(parent(), on.then_some(9));
        assert!(writes(method).is_empty());
        drop(held);
        until("sent", || world.store.outbox(None).unwrap().is_empty());
        assert_eq!(writes(method), [(format!("/repos/acme/website/issues/9/{path}"), body)]);
        world.load(&wants::issue_extra(REPO, NUMBER));
        until("GitHub says the same", || parent() == on.then_some(9));
    }

    let why = json!({ "message": "Parent issue has too many sub-issues" });
    world.github.fail_next("POST", "/repos/acme/website/issues/9/sub_issues", 422, &[], why);
    world.act(change(true));
    until("refused", || world.store.outbox(None).unwrap().iter().any(|e| e.state == OutboxState::Failed));
    until("taken back", || parent().is_none());
}

#[test]
fn fields_and_status_show_at_once_are_sent_once_and_go_back_when_refused() {
    let world = World::new();
    let want = wants::issue_fields(REPO, NUMBER);
    world.load(&want);
    let read = || {
        let answer: IssueFieldsAnswer = world.store.page_as(1, &want.key()).unwrap().unwrap();
        answer.read("issue").unwrap().values
    };
    let field = |id: &str, value| LinkChange::Field { id: id.into(), value };
    let choices = ["IFO_engine".to_string(), "IFO_avionics".into()];
    let steps = [
        (field("IF_priority", Some(NewValue::Choice("IFO_low".into()))), "singleSelectOptionId", json!("IFO_low")),
        (field("IF_effort", Some(NewValue::Number("2.5".into()))), "numberValue", json!(2.5)),
        (field("IF_target", Some(NewValue::Date("2027-01-31".into()))), "dateValue", json!("2027-01-31")),
        (field("IF_customer", Some(NewValue::Text("Mars".into()))), "textValue", json!("Mars")),
        (field("IF_parts", Some(NewValue::Choices(choices.to_vec()))), "multiSelectOptionIds", json!(choices)),
        (field("IF_effort", None), "delete", json!(true)),
        (LinkChange::Status { id: "PS_review".into() }, "", Value::Null),
    ];
    for (change, name, value) in steps {
        let before = read();
        world.github.refuse_next_change("Not allowed");
        let held = world.github.hold();
        world.act(Edit::Link(change.clone()));
        let shown = read();
        assert_ne!(shown, before, "{change:?}");
        drop(held);
        until("refused", || world.store.outbox(None).unwrap().iter().any(|e| e.state == OutboxState::Failed));
        until("taken back", || read() == before);
        let failed = world.store.outbox(None).unwrap().remove(0);
        world.engine.discard(&failed).unwrap();

        world.github.clear_requests();
        world.act(Edit::Link(change.clone()));
        until("sent", || world.store.outbox(None).unwrap().is_empty());
        let sent = world.mutations();
        assert_eq!(sent.len(), 1, "{sent:?}");
        match &change {
            LinkChange::Field { id, .. } => {
                assert_eq!(sent[0].1["issueFields"], json!([{ "fieldId": id, name: value }]))
            }
            _ => assert_eq!(sent[0].1, json!({ "issueId": ISSUE_38_ID, "statusId": "PS_review" })),
        }
        until("asked again", || {
            world.github.requests().iter().any(|r| r.body.contains("query IssueFields"))
                && !world.engine.page_state(1, &want.key()).loading
        });
        let same = |fields: &InProject| {
            let ids = ["IF_priority", "IF_effort", "IF_target", "IF_customer", "IF_parts", STATUS];
            ids.map(|id| fields.value(id))
        };
        assert_eq!(same(&read()), same(&shown), "{change:?}: GitHub says the same");
    }
}

#[test]
fn sub_issues_change_places_at_once_and_go_back_when_refused() {
    let world = World::new();
    let want = sync::editing::sub_issues(REPO, NUMBER);
    world.load(&want);
    world.load(&wants::issue(REPO, NUMBER));
    let order = || -> Vec<u64> {
        let list: Vec<Issue> = world.store.list(1, &want.key()).unwrap().unwrap();
        list.iter().map(|issue| issue.number).collect()
    };
    for number in [9, 10] {
        let issue = wants::issue("acme/website", number);
        world.load(&issue);
        let id = world.store.page_as::<Issue>(1, &issue.key()).unwrap().unwrap().id;
        world.act(Edit::AddSubIssue { id });
        until("added", || world.store.outbox(None).unwrap().is_empty() && order().last() == Some(&number));
    }
    assert_eq!(order(), [39, 9, 10]);
    let (first, second, third) = ("I_acme_rocket_39", "I_acme_website_9", "I_acme_website_10");
    let steps = [
        (first, third, true, [9, 10, 39], "afterId"),
        (first, second, false, [39, 9, 10], "beforeId"),
        (third, second, false, [39, 10, 9], "beforeId"),
    ];
    for (child, next_to, after, expected, place) in steps {
        let change = Edit::Link(LinkChange::Order { child: child.into(), next_to: next_to.into(), after });
        let before = order();
        world.github.refuse_next_change("Not allowed");
        let held = world.github.hold();
        world.act(change.clone());
        assert_eq!(order(), expected);
        drop(held);
        until("refused", || world.store.outbox(None).unwrap().iter().any(|e| e.state == OutboxState::Failed));
        until("taken back", || order() == before);
        let failed = world.store.outbox(None).unwrap().remove(0);
        world.engine.discard(&failed).unwrap();

        world.github.clear_requests();
        world.act(change);
        until("sent", || world.store.outbox(None).unwrap().is_empty());
        let sent: Vec<_> = world.mutations().into_iter().map(|(_, input)| input).collect();
        assert_eq!(sent, [json!({ "issueId": ISSUE_38_ID, "subIssueId": child, place: next_to })]);
        until("asked again", || {
            world.github.requests().iter().any(|r| r.method == "GET" && r.path.contains("/sub_issues"))
                && !world.engine.page_state(1, &want.key()).loading
        });
        assert_eq!(order(), expected);
    }
}

#[test]
fn suggestions_leave_at_once_and_return_on_refusal() {
    for (accept, mutation) in [(true, "applyPendingIssueSuggestions"), (false, "rejectPendingIssueSuggestions")] {
        for refuse in [false, true] {
            let world = World::new();
            let want = wants::issue_suggestions(REPO, NUMBER);
            world.load(&wants::issue(REPO, NUMBER));
            world.load(&want);
            let read = || {
                let answer: github::issue_suggestions::IssueSuggestionsAnswer =
                    world.store.page_as(1, &want.key()).unwrap().unwrap();
                answer.read()
            };
            let before = read();
            let first = &before[0];
            let held = world.github.hold();
            if refuse {
                world.github.refuse_next_change("Suggestion expired");
            }
            world.act(Edit::Link(LinkChange::Suggestion {
                id: first.id.clone(),
                actor: first.actor_id.clone(),
                input: first.input(),
                accept,
            }));
            assert_eq!(read(), before[1..]);
            drop(held);
            if refuse {
                until("refused", || world.store.outbox(None).unwrap().iter().any(|e| e.state == OutboxState::Failed));
                until("restored", || read() == before);
            } else {
                until("sent", || world.store.outbox(None).unwrap().is_empty());
            }
            let sent = world.mutations();
            assert_eq!(sent.len(), 1);
            assert!(sent[0].0.contains(mutation));
            assert_eq!(
                sent[0].1,
                json!({"issueId":ISSUE_38_ID,"actorId":"B_triage",
                "suggestions":[{"kind":"LABEL","labelId":"L_telemetry"}]})
            );
        }
    }
}
