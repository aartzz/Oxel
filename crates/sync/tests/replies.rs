//! Saved replies from the demo server.

use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    models::User,
    vault::{MemoryVault, Vault},
};
use store::Store;
use sync::{Config, Engine, Priority, replies};

#[test]
fn saved_replies_are_read_from_github() {
    let github = testkit::demo::start_on(0);
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
    store.save_account(&User { id: 1, login: "mona-dev".into(), ..Default::default() }).unwrap();
    let vault = Arc::new(MemoryVault::default());
    let tokens =
        Tokens { access: "demo-1".into(), refresh: None, expires_at: Some(now() + 9999), scopes: "repo".into() };
    vault.save(1, &tokens).unwrap();
    let mut config = Config::new(dir.path().into());
    (config.web, config.api) = (github.url(), github.url());
    let engine = Engine::start(store.clone(), vault, config);

    let want = replies::saved_replies();
    engine.want(1, want.clone(), Priority::Now, 0);
    let start = Instant::now();
    let answer = loop {
        if let Some(answer) = store.page_as(1, &want.key()).unwrap() {
            break answer;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "{:?}", engine.page_state(1, &want.key()).error);
        thread::sleep(Duration::from_millis(10));
    };
    let found = replies::read(&answer);
    assert_eq!(found.len(), 3);
    assert_eq!(found[0].0, "Thanks for the report");
    assert!(replies::read(&serde_json::json!({"viewer": null})).is_empty());
}
