//! Tests for saving files and whole repositories.

use std::{sync::Arc, time::Duration};

use github::{
    auth::{Tokens, now},
    models::User,
    vault::{MemoryVault, Vault},
};
use serde_json::json;
use store::Store;
use sync::{Config, Engine, saving::Saved};
use testkit::FakeGitHub;

#[test]
fn files_and_repositories_are_saved_and_refusals_leave_nothing() {
    let github = FakeGitHub::start();
    let vault = Arc::new(MemoryVault::default());
    let access = github.add_user(1, "ana");
    vault.save(1, &Tokens { access, refresh: None, expires_at: Some(now() + 9999), scopes: String::new() }).unwrap();
    github.set("/notifications", json!([]));
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
    store.save_account(&User { id: 1, login: "ana".into(), ..Default::default() }).unwrap();
    let mut config = Config::new(dir.path().into());
    (config.web, config.api) = (github.url(), github.url());
    let engine = Engine::start(store, vault, config);

    // As GitHub sends it, with line breaks. The bytes aren't text.
    github.set("/repos/acme/rocket/git/blobs/abc", json!({ "encoding": "base64", "content": "AP8B\nAg==\n" }));
    github.set("/repos/acme/rocket/zipball/feat/a", json!("zip"));
    let folder = dir.path().join("Downloads");
    std::fs::create_dir(&folder).unwrap();
    let save = |what, name: &str| {
        let answer = engine.save(1, what, folder.clone(), name);
        for _ in 0..800 {
            if let Ok(answer) = answer.try_recv() {
                return answer;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("no answer");
    };
    let blob = |sha: &str| Saved::Blob { repo: "acme/rocket".into(), sha: sha.into() };
    assert_eq!(std::fs::read(save(blob("abc"), "logo.bin").unwrap()).unwrap(), [0, 255, 1, 2]);
    assert_eq!(save(blob("abc"), "logo.bin").unwrap(), folder.join("logo 2.bin"));
    let zip = Saved::Zip { repo: "acme/rocket".into(), rev: "feat/a".into() };
    assert_eq!(std::fs::read_to_string(save(zip, "rocket.zip").unwrap()).unwrap(), "\"zip\"");

    assert!(save(blob("gone"), "gone.bin").is_err());
    let zip = Saved::Zip { repo: "acme/rocket".into(), rev: "gone".into() };
    assert!(save(zip, "gone.zip").is_err());
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 3);
}
