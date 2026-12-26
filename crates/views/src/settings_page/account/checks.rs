//! Window tests for the Account settings page: delete confirmations, private-key refusal,
//! email privacy in refused outbox banners, and independent per-section scope checks.

use core::prelude::v1::test;
use std::{process::Command, sync::Arc};

use github::{
    auth::{Tokens, now},
    models::User,
    vault::{MemoryVault, Vault},
};
use gpui_kit::*;
use serde_json::json;
use store::Store;
use sync::{
    Action, Config, Engine,
    account::{self, AccountChange, SCOPE_GPG, SCOPE_SIGNING, SCOPE_SSH, SCOPE_USER},
    me::MeChange,
};

use super::*;

fn setup(scopes: &str, cx: &mut TestAppContext) -> (Arc<Store>, tempfile::TempDir) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
    store.save_account(&User { id: 1, login: "mona-dev".into(), ..Default::default() }).unwrap();
    let vault = Arc::new(MemoryVault::default());
    vault
        .save(
            1,
            &Tokens { access: "demo-1".into(), refresh: None, expires_at: Some(now() + 9999), scopes: scopes.into() },
        )
        .unwrap();
    let mut cfg = Config::new(dir.path().into());
    cfg.hold_changes = true;
    cfg.api = "http://127.0.0.1:1".into();
    cfg.web = "http://127.0.0.1:1".into();
    cfg.gh = Some("/nowhere/gh".into());
    let engine = Arc::new(Engine::start(store.clone(), vault, cfg));
    let start = std::time::Instant::now();
    while engine.has_scope(1, "repo").is_none() {
        assert!(start.elapsed() < std::time::Duration::from_secs(5), "timed out waiting for scopes");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let file = settings::SettingsFile::open(dir.path().join("settings.toml"));
    cx.update(|cx| {
        gpui_kit::init(cx);
        ui::theme::apply(ui::Look::default(), WindowAppearance::Light, cx);
        crate::Hub::install(store.clone(), engine, file, cx);
    });
    (store, dir)
}

fn open_account(
    ssh_dir: &std::path::Path,
    cx: &mut TestAppContext,
) -> (WindowHandle<gpui_kit::component::Root>, Entity<Account>) {
    let dir = ssh_dir.to_path_buf();
    let mut view = None;
    let window = cx.add_window(|window, cx| {
        let made = cx.new(|cx| Account::with_ssh_dir(Some(dir), window, cx));
        view = Some(made.clone());
        gpui_kit::component::Root::new(made, window, cx)
    });
    cx.run_until_parked();
    (window, view.unwrap())
}

#[gpui_kit::test]
fn deleting_keys_and_emails_asks_first_with_title_and_last_use(cx: &mut TestAppContext) {
    let (store, _dir) = setup("repo,user,admin:public_key,admin:ssh_signing_key,admin:gpg_key", cx);
    store
        .save_page(
            1,
            &account::emails().key(),
            &json!([
                {"email": "mona@acme.example", "primary": true, "verified": true, "visibility": "private"},
                {"email": "alt@acme.example", "primary": false, "verified": true, "visibility": null}
            ])
            .to_string(),
            None,
            None,
        )
        .unwrap();
    store
        .save_page(
            1,
            &account::ssh_keys().key(),
            &json!([
                {"id": 10, "key": "ssh-ed25519 AAAA", "title": "Work MacBook", "created_at": "2026-01-01T00:00:00Z", "last_used": "2026-12-20T00:00:00Z"},
                {"id": 11, "key": "ssh-ed25519 BBBB", "title": "Spare Key", "created_at": "2026-01-01T00:00:00Z", "last_used": null}
            ])
            .to_string(),
            None,
            None,
        )
        .unwrap();

    let ssh_dir = tempfile::tempdir().unwrap();
    let (window, view) = open_account(ssh_dir.path(), cx);

    // Deleting an SSH key with last_used asks and names title + "Last used", without queuing yet.
    window
        .update(cx, |_, window, cx| {
            view.update(cx, |this, cx| {
                this.confirm_delete_ssh_key(10, "Work MacBook".into(), Some("2026-12-20T00:00:00Z"), false, window, cx);
                let prompt = this.last_prompt.as_ref().expect("confirmation prompt must be opened");
                assert!(prompt.title.contains("Work MacBook"));
                assert!(prompt.body.contains("Work MacBook"));
                assert!(prompt.body.contains("Last used"));
            });
        })
        .unwrap();
    assert!(store.outbox(Some(1)).unwrap().is_empty(), "deleting must wait for confirmation");

    // GitHub saying nothing about the last use must not read as "never used".
    window
        .update(cx, |_, window, cx| {
            view.update(cx, |this, cx| {
                this.confirm_delete_ssh_key(11, "Spare Key".into(), None, false, window, cx);
                let prompt = this.last_prompt.as_ref().unwrap();
                assert!(prompt.title.contains("Spare Key"));
                assert!(prompt.body.contains("doesn't say when it was last used"));
                assert!(!prompt.body.to_lowercase().contains("never"));
            });
        })
        .unwrap();
    assert!(store.outbox(Some(1)).unwrap().is_empty());

    // Attempting to delete the primary email does nothing and opens no prompt.
    window
        .update(cx, |_, window, cx| {
            view.update(cx, |this, cx| {
                this.last_prompt = None;
                this.confirm_delete_email("mona@acme.example".into(), window, cx);
                assert!(this.last_prompt.is_none(), "primary email must never be deletable");
            });
        })
        .unwrap();

    // Deleting a non-primary email asks first and does not leak the email address in the prompt.
    window
        .update(cx, |_, window, cx| {
            view.update(cx, |this, cx| {
                this.confirm_delete_email("alt@acme.example".into(), window, cx);
                let prompt = this.last_prompt.as_ref().expect("email delete confirmation must open");
                assert!(!prompt.title.contains("alt@acme.example"));
                assert!(!prompt.body.contains("alt@acme.example"));
            });
        })
        .unwrap();
    assert!(store.outbox(Some(1)).unwrap().is_empty());
}

#[gpui_kit::test]
fn private_key_named_x_pub_is_refused_and_never_sent(cx: &mut TestAppContext) {
    let (store, _dir) = setup("repo,admin:public_key", cx);
    let ssh_dir = tempfile::tempdir().unwrap();
    let key_path = ssh_dir.path().join("id_ed25519");
    assert!(
        Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-C", "mona@temp.example", "-f"])
            .arg(&key_path)
            .status()
            .unwrap()
            .success()
    );
    let private_text = std::fs::read_to_string(&key_path).unwrap();
    std::fs::write(ssh_dir.path().join("x.pub"), &private_text).unwrap();

    let (window, view) = open_account(ssh_dir.path(), cx);

    window
        .update(cx, |_, _, cx| {
            view.update(cx, |this, cx| {
                // Only the real id_ed25519.pub is listed; x.pub (containing a private key) is refused.
                let names: Vec<&str> = this.local_keys.iter().map(|k| k.file_name.as_str()).collect();
                assert_eq!(names, vec!["id_ed25519.pub"]);

                // Even if someone tried to submit the private key content directly, it is refused and never queued.
                this.add_local_pub_key("evil".into(), private_text.clone(), false, cx);
            });
        })
        .unwrap();
    assert!(store.outbox(Some(1)).unwrap().is_empty(), "private key must never be queued or sent");
}

#[gpui_kit::test]
fn refused_email_error_redacts_address_and_missing_scope_isolates_section(cx: &mut TestAppContext) {
    // Missing `admin:gpg_key` while `user`, `admin:public_key`, `admin:ssh_signing_key` are granted.
    let (store, _dir) = setup("repo,user,admin:public_key,admin:ssh_signing_key", cx);
    let action =
        Action::Me { change: MeChange::Account(AccountChange::AddEmail { email: "secret@acme.example".into() }) };
    let id = store.queue(1, &serde_json::to_string(&action).unwrap()).unwrap();
    store.fail(1, id, "GitHub answered 422: secret@acme.example is already in use").unwrap();

    let ssh_dir = tempfile::tempdir().unwrap();
    let (window, view) = open_account(ssh_dir.path(), cx);

    window
        .update(cx, |_, _, cx| {
            view.read_with(cx, |this, cx| {
                assert!(this.has_scope(SCOPE_USER, cx));
                assert!(this.has_scope(SCOPE_SSH, cx));
                assert!(this.has_scope(SCOPE_SIGNING, cx));
                assert!(!this.has_scope(SCOPE_GPG, cx));

                assert_eq!(this.failed.len(), 1);
                let (entry, label) = &this.failed[0];
                assert!(!label.contains("secret@acme.example"), "outbox label must not contain email");
                assert!(
                    !entry.error.as_deref().unwrap_or_default().contains("secret@acme.example"),
                    "shown error text must not contain email"
                );
            });
        })
        .unwrap();
}
