//! Sync tests for `Action::Me { change: MeChange::Status(..) }`.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    models::User,
    profile::{ProfileAnswer, parse_iso_unix},
    vault::{MemoryVault, Vault},
};
use serde_json::{Value, json};
use store::{OutboxState, Store};
use sync::{
    Action, Config, Engine, Priority, Want,
    me::{Expiry, MeChange, StatusInput, expires_at},
    profile,
};
use testkit::FakeGitHub;

struct World {
    engine: Engine,
    store: Arc<Store>,
    github: FakeGitHub,
    _dir: tempfile::TempDir,
}

impl World {
    fn demo() -> Self {
        let github = testkit::demo::start_on(0);
        Self::with_github(github)
    }

    fn with_github(github: FakeGitHub) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(MemoryVault::default());
        let tokens = Tokens {
            access: "demo-1".into(),
            refresh: None,
            expires_at: Some(now() + 9999),
            scopes: "repo,read:org,notifications,gist,user".into(),
        };
        vault.save(1, &tokens).unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "mona-dev".into(), ..Default::default() }).unwrap();
        let mut config = Config::new(dir.path().into());
        config.web = github.url();
        config.api = github.url();
        config.poll_every = Duration::from_millis(40);
        config.pause = Duration::from_millis(20);
        let engine = Engine::start(store.clone(), vault, config);
        Self { engine, store, github, _dir: dir }
    }

    fn fetch(&self, want: Want) {
        let key = want.key();
        self.engine.want(1, want, Priority::Now, 0);
        until("page", || self.store.page(1, &key).unwrap().is_some() && !self.engine.page_state(1, &key).loading);
        assert_eq!(self.engine.page_state(1, &key).error, None);
    }

    fn profile(&self) -> ProfileAnswer {
        self.store.page_as(1, &profile::profile("mona-dev").key()).unwrap().unwrap()
    }

    fn status_requests(&self) -> Vec<Value> {
        self.github
            .requests()
            .into_iter()
            .filter(|r| r.method == "POST" && r.path == "/graphql" && r.body.contains("changeUserStatus"))
            .filter_map(|r| serde_json::from_str::<Value>(&r.body).ok())
            .map(|v| v["variables"]["input"].clone())
            .collect()
    }

    fn outbox_count(&self) -> usize {
        self.store.outbox(Some(1)).unwrap().len()
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10), "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn set_and_clear_status_send_expected_graphql_input_for_each_expiry() {
    let world = World::demo();
    world.fetch(profile::profile("mona-dev"));

    let base_time = parse_iso_unix("2026-12-23T14:30:00Z").unwrap();
    for expiry in Expiry::ALL {
        let exp = expires_at(expiry, base_time, |_| 0);
        let input = StatusInput {
            emoji: Some(":dart:".into()),
            emoji_glyph: Some("🎯".into()),
            message: Some(format!("Focus {}", expiry.label())),
            limited_availability: true,
            expires_at: exp.clone(),
            organization_id: Some("O_acme".into()),
            organization_login: Some("acme".into()),
            organization_name: Some("Acme Propulsion".into()),
        };
        world.engine.act(1, Action::Me { change: MeChange::Status(input) }).unwrap();
        // Optimistic update shows immediately on the profile.
        let optimistic = world.profile().repository_owner.unwrap().status.unwrap();
        assert_eq!(optimistic.message.as_deref(), Some(format!("Focus {}", expiry.label()).as_str()));
        assert!(optimistic.indicates_limited_availability);
        assert_eq!(optimistic.organization.as_ref().map(|o| o.shown_name()), Some("Acme Propulsion"));

        until("status landed", || world.outbox_count() == 0);
        let sent = world.status_requests().pop().unwrap();
        assert_eq!(sent["emoji"], ":dart:");
        assert_eq!(sent["message"], format!("Focus {}", expiry.label()));
        assert_eq!(sent["limitedAvailability"], true);
        assert_eq!(sent["organizationId"], "O_acme");
        match exp {
            Some(at) => assert_eq!(sent["expiresAt"], at),
            None => assert!(sent.get("expiresAt").is_none()),
        }
    }

    // Clearing omits emoji and message (empty input object).
    world.engine.act(1, Action::Me { change: MeChange::Status(StatusInput::clear()) }).unwrap();
    assert!(world.profile().repository_owner.unwrap().status.is_none());
    until("clear landed", || world.outbox_count() == 0);
    let sent = world.status_requests().pop().unwrap();
    assert_eq!(sent, json!({}));
    assert!(world.profile().repository_owner.unwrap().status.is_none());
}

#[test]
fn refused_status_is_taken_back_and_recorded_as_failed() {
    let world = World::demo();
    world.fetch(profile::profile("mona-dev"));
    let before = world.profile().repository_owner.unwrap().status.unwrap();
    assert_eq!(before.message.as_deref(), Some("Preparing the next launch"));

    let bad = StatusInput {
        emoji: Some(":rocket:".into()),
        emoji_glyph: Some("🚀".into()),
        message: Some("refuse me".into()),
        ..Default::default()
    };
    world.engine.act(1, Action::Me { change: MeChange::Status(bad) }).unwrap();

    // Wait for outbox entry to fail.
    until("status refused", || world.store.outbox(Some(1)).unwrap().iter().any(|e| e.state == OutboxState::Failed));
    // Profile is refetched and reverted back to the prior server state.
    until("profile reverted", || {
        world.profile().repository_owner.and_then(|o| o.status).and_then(|s| s.message).as_deref()
            == Some("Preparing the next launch")
    });
}

#[test]
fn offline_status_waits_and_later_one_wins() {
    let offline = Arc::new(AtomicBool::new(true));
    let github = FakeGitHub::start();
    github.add_user_with_token(1, "mona-dev", "demo-1");
    github.set("/notifications", json!([]));
    let offline_flag = offline.clone();
    let stored = Arc::new(std::sync::Mutex::new(Value::Null));
    let stored_clone = stored.clone();
    github.on_any(move |rec| {
        if rec.method == "POST" && rec.path == "/graphql" {
            if rec.body.contains("changeUserStatus") {
                if offline_flag.load(Ordering::SeqCst) {
                    return Some((503, json!({"message": "offline"})));
                }
                let req: Value = serde_json::from_str(&rec.body).ok()?;
                let input = &req["variables"]["input"];
                let status = json!({
                    "emoji": input.get("emoji").cloned().unwrap_or(Value::Null),
                    "emojiHTML": Value::Null,
                    "message": input.get("message").cloned().unwrap_or(Value::Null),
                    "indicatesLimitedAvailability": input.get("limitedAvailability").and_then(Value::as_bool).unwrap_or(false),
                    "expiresAt": input.get("expiresAt").cloned().unwrap_or(Value::Null),
                    "organization": Value::Null,
                });
                *stored_clone.lock().unwrap() = status.clone();
                return Some((200, json!({"data": {"changeUserStatus": {"status": status}}})));
            }
            if rec.body.contains("query Profile") {
                let status = stored_clone.lock().unwrap().clone();
                return Some((
                    200,
                    json!({
                        "data": {
                            "repositoryOwner": {
                                "__typename": "User",
                                "login": "mona-dev",
                                "avatarUrl": "",
                                "isViewer": true,
                                "status": status,
                            }
                        }
                    }),
                ));
            }
        }
        None
    });

    let world = World::with_github(github);
    world.fetch(profile::profile("mona-dev"));

    // Queue two status changes while offline: the second supersedes the first.
    let first = StatusInput { message: Some("First".into()), ..Default::default() };
    let second = StatusInput { message: Some("Second".into()), ..Default::default() };
    world.engine.act(1, Action::Me { change: MeChange::Status(first) }).unwrap();
    world.engine.act(1, Action::Me { change: MeChange::Status(second) }).unwrap();

    // Only one waiting entry should remain, holding "Second".
    let entries = world.store.outbox(Some(1)).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].state, OutboxState::Waiting);
    assert!(entries[0].action.contains("Second"));
    assert_eq!(world.profile().repository_owner.unwrap().status.unwrap().message.as_deref(), Some("Second"));

    // Bring GitHub back online: "Second" lands and wins.
    offline.store(false, Ordering::SeqCst);
    until("second status sent", || world.outbox_count() == 0);
    assert_eq!(world.profile().repository_owner.unwrap().status.unwrap().message.as_deref(), Some("Second"));
    let sent_messages: Vec<_> =
        world.status_requests().into_iter().filter_map(|v| v["message"].as_str().map(str::to_string)).collect();
    assert!(sent_messages.last().map(String::as_str) == Some("Second"));
}
