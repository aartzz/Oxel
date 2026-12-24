//! Tests for changing wikis through `sync::Engine` against `FakeGitHub`.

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
use store::{OutboxState, Store};
use sync::{
    Action, Config, Engine, Priority, Want,
    wiki::{self, Index, Old, Picture, Text, WikiChange},
};
use testkit::FakeGitHub;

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
        let tokens =
            Tokens { access: "demo-1".into(), refresh: None, expires_at: Some(now() + 9999), scopes: String::new() };
        vault.save(1, &tokens).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "mona-dev".into(), ..Default::default() }).unwrap();
        let mut config = Config::new(dir.path().into());
        config.web = github.url();
        config.api = github.url();
        let engine = Engine::start(store.clone(), vault, config);
        Self { github, store, engine, _dir: dir }
    }

    fn load(&self, want: Want) {
        let key = want.key();
        self.engine.want(1, want, Priority::Now, 0);
        until("a page", || self.store.page(1, &key).unwrap().is_some());
    }

    fn load_markdown(&self, repo: &str, path: &str) -> Text {
        let want = wiki::page(repo, path, None);
        let key = want.key();
        self.engine.want(1, want, Priority::Now, 0);
        // Markdown pages are saved once as a preview without HTML, then again with rendered HTML.
        until("markdown html", || self.store.page_as::<Text>(1, &key).unwrap().and_then(|p| p.html).is_some());
        self.store.page_as(1, &key).unwrap().unwrap()
    }

    fn index(&self, repo: &str) -> Index {
        self.store.page_as(1, &wiki::index(repo).key()).unwrap().unwrap()
    }

    fn page(&self, repo: &str, path: &str) -> Text {
        self.store.page_as(1, &wiki::page(repo, path, None).key()).unwrap().unwrap()
    }

    fn act(&self, repo: &str, change: WikiChange) -> u64 {
        self.engine.create(1, Action::Wiki { repo: repo.into(), change }).unwrap()
    }

    fn sent(&self) {
        until("the change to be sent", || self.store.outbox(Some(1)).unwrap().is_empty());
    }

    fn refused(&self) -> String {
        until("a refusal", || self.store.outbox(Some(1)).unwrap().iter().any(|e| e.state == OutboxState::Failed));
        self.store
            .outbox(Some(1))
            .unwrap()
            .into_iter()
            .find(|e| e.state == OutboxState::Failed)
            .and_then(|e| e.error)
            .unwrap_or_default()
    }

    fn discard_failed(&self) {
        for entry in self.store.outbox(Some(1)).unwrap() {
            if entry.state == OutboxState::Failed {
                self.engine.discard(&entry).unwrap();
            }
        }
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

fn save(path: &str, was: Option<Old>, text: &str, message: &str, pictures: Vec<Picture>) -> WikiChange {
    WikiChange::Save { path: path.into(), was, text: text.into(), message: message.into(), pictures }
}

fn old(path: &str, base: &str) -> Old {
    Old { path: path.into(), base: base.into() }
}

#[test]
fn edit_updates_server_author_and_cached_index_and_page() {
    let world = World::new();
    let repo = "acme/notes";
    world.github.wikis().add(repo, &[("Home.md", b"# Old\n")]);

    world.load(wiki::index(repo));
    let before_idx = world.index(repo);
    let before_page = world.load_markdown(repo, "Home.md");

    world.act(repo, save("Home.md", Some(old("Home.md", &before_page.blob)), "# New\n", "Edit home", vec![]));
    world.sent();

    assert_eq!(world.github.wikis().text(repo, "Home.md").as_deref(), Some("# New\n"));
    assert_eq!(world.github.wikis().log(repo)[0], "Edit home");

    // Cached index and page already reflect the new commit once the outbox entry is gone.
    let after_idx = world.index(repo);
    assert_ne!(after_idx.head, before_idx.head);
    let after_page = world.page(repo, "Home.md");
    assert_eq!(after_page.text, "# New\n");
    let last = after_page.last.expect("last commit on Home.md");
    assert_eq!(
        (last.author.as_str(), last.login(), last.message.as_str()),
        ("mona-dev", Some("mona-dev"), "Edit home")
    );
}

#[test]
fn new_page_rename_and_delete() {
    let world = World::new();
    let repo = "acme/notes";
    world.github.wikis().add(repo, &[("Home.md", b"# Home\n")]);

    // New page.
    world.act(repo, save("Draft.md", None, "first draft\n", "Add draft", vec![]));
    world.sent();
    assert_eq!(world.github.wikis().text(repo, "Draft.md").as_deref(), Some("first draft\n"));
    assert_eq!(world.github.wikis().log(repo).len(), 2);

    // Rename: old path disappears, new path appears, all in one commit.
    let draft = world.load_markdown(repo, "Draft.md");
    world.act(repo, save("Guide.md", Some(old("Draft.md", &draft.blob)), "final guide\n", "Rename draft", vec![]));
    world.sent();
    assert_eq!(world.github.wikis().text(repo, "Draft.md"), None);
    assert_eq!(world.github.wikis().text(repo, "Guide.md").as_deref(), Some("final guide\n"));
    assert_eq!(world.github.wikis().log(repo).len(), 3);
    assert_eq!(world.github.wikis().log(repo)[0], "Rename draft");

    // Delete.
    let guide = world.load_markdown(repo, "Guide.md");
    world.act(repo, WikiChange::Delete { page: old("Guide.md", &guide.blob), message: "Delete guide".into() });
    world.sent();
    assert_eq!(world.github.wikis().text(repo, "Guide.md"), None);
    assert_eq!(world.github.wikis().log(repo)[0], "Delete guide");
}

#[test]
fn concurrent_edit_of_another_page_succeeds_and_keeps_both() {
    let world = World::new();
    let repo = "acme/notes";
    world.github.wikis().add(repo, &[("Home.md", b"home v1\n"), ("Other.md", b"other v1\n")]);

    let home = world.load_markdown(repo, "Home.md");
    world.github.wikis().commit(repo, "Ada Lin", "Their edit", &[("Other.md", Some(b"other v2\n"))]);

    world.act(repo, save("Home.md", Some(old("Home.md", &home.blob)), "home v2\n", "Our edit", vec![]));
    world.sent();

    assert_eq!(world.github.wikis().text(repo, "Home.md").as_deref(), Some("home v2\n"));
    assert_eq!(world.github.wikis().text(repo, "Other.md").as_deref(), Some("other v2\n"));
}

#[test]
fn concurrent_edit_of_same_page_fails_as_conflict() {
    let world = World::new();
    let repo = "acme/notes";
    world.github.wikis().add(repo, &[("Home.md", b"v1\n")]);

    let home = world.load_markdown(repo, "Home.md");
    world.github.wikis().commit(repo, "Ada Lin", "Their edit", &[("Home.md", Some(b"theirs\n"))]);

    world.act(repo, save("Home.md", Some(old("Home.md", &home.blob)), "ours\n", "Our edit", vec![]));
    let err = world.refused();

    assert!(wiki::is_conflict(&err), "expected conflict error, got: {err}");
    assert_eq!(world.github.wikis().text(repo, "Home.md").as_deref(), Some("theirs\n"));
    assert_eq!(world.github.wikis().log(repo).len(), 2);
}

#[test]
fn new_page_with_existing_title_is_refused() {
    let world = World::new();
    let repo = "acme/notes";
    world.github.wikis().add(repo, &[("Home.md", b"# Home\n"), ("guides/Deploy.md", b"# Deploy\n")]);

    for duplicate in ["Home.md", "home.md", "Deploy.md", "sub/Home.md"] {
        world.act(repo, save(duplicate, None, "dup\n", "Duplicate", vec![]));
        let err = world.refused();
        assert!(!err.is_empty(), "expected refusal for {duplicate}");
        assert_eq!(world.github.wikis().log(repo).len(), 1, "nothing should be pushed for {duplicate}");
        world.discard_failed();
    }
}

#[test]
fn duplicate_save_delete_and_revert_push_only_once() {
    let world = World::new();
    let repo = "acme/notes";
    let c1 = world.github.wikis().add(repo, &[("Home.md", b"v1\n"), ("Drop.md", b"bye\n")]);

    // Save queued twice -> one new commit.
    let home = world.load_markdown(repo, "Home.md");
    let edit = save("Home.md", Some(old("Home.md", &home.blob)), "v2\n", "Edit once", vec![]);
    world.act(repo, edit.clone());
    world.act(repo, edit);
    world.sent();
    assert_eq!(world.github.wikis().text(repo, "Home.md").as_deref(), Some("v2\n"));
    assert_eq!(world.github.wikis().log(repo).len(), 2);

    // Delete queued twice -> one new commit.
    let drop_page = world.load_markdown(repo, "Drop.md");
    let delete = WikiChange::Delete { page: old("Drop.md", &drop_page.blob), message: "Delete once".into() };
    world.act(repo, delete.clone());
    world.act(repo, delete);
    world.sent();
    assert_eq!(world.github.wikis().text(repo, "Drop.md"), None);
    assert_eq!(world.github.wikis().log(repo).len(), 3);

    // Revert queued twice -> one new commit.
    world.load(wiki::index(repo));
    let c_after_edit = world.index(repo).head;
    let rev = WikiChange::Revert {
        from: Some(c1),
        to: c_after_edit,
        path: Some("Home.md".into()),
        message: "Revert once".into(),
    };
    world.act(repo, rev.clone());
    world.act(repo, rev);
    world.sent();
    assert_eq!(world.github.wikis().text(repo, "Home.md").as_deref(), Some("v1\n"));
    assert_eq!(world.github.wikis().log(repo).len(), 4);
}

#[test]
fn revert_newest_older_clean_conflict_and_all_files() {
    // 1. Revert of the newest change of a page.
    let world = World::new();
    let repo = "acme/notes";
    let _ = world.github.wikis().add(repo, &[("Home.md", b"v1\n")]);
    let c2 = world.github.wikis().commit(repo, "Ada Lin", "v2", &[("Home.md", Some(b"v2\n"))]);

    world.act(
        repo,
        WikiChange::Revert { from: None, to: c2, path: Some("Home.md".into()), message: "Revert latest".into() },
    );
    world.sent();
    assert_eq!(world.github.wikis().text(repo, "Home.md").as_deref(), Some("v1\n"));
    assert_eq!(world.github.wikis().log(repo).len(), 3);

    // 2. Revert of an older change where a later edit touched other lines -> both kept in one commit.
    let merge_repo = "acme/merge-revert";
    let m1 = world.github.wikis().add(merge_repo, &[("Page.md", b"a\nb\nc\nd\ne\n")]);
    let m2 = world.github.wikis().commit(merge_repo, "Ada Lin", "Top", &[("Page.md", Some(b"A\nb\nc\nd\ne\n"))]);
    world.github.wikis().commit(merge_repo, "Sam", "Bottom", &[("Page.md", Some(b"A\nb\nc\nd\nE\n"))]);

    world.act(
        merge_repo,
        WikiChange::Revert { from: Some(m1), to: m2, path: Some("Page.md".into()), message: "Revert top".into() },
    );
    world.sent();
    assert_eq!(world.github.wikis().text(merge_repo, "Page.md").as_deref(), Some("a\nb\nc\nd\nE\n"));
    assert_eq!(world.github.wikis().log(merge_repo).len(), 4);

    // 3. Revert where the same lines changed later -> fails as a conflict.
    let conflict_repo = "acme/conflict-revert";
    let k1 = world.github.wikis().add(conflict_repo, &[("Page.md", b"line 1\n")]);
    let k2 = world.github.wikis().commit(conflict_repo, "Ada Lin", "v2", &[("Page.md", Some(b"line 1 v2\n"))]);
    world.github.wikis().commit(conflict_repo, "Sam", "v3", &[("Page.md", Some(b"line 1 v3\n"))]);

    world.act(
        conflict_repo,
        WikiChange::Revert { from: Some(k1), to: k2, path: Some("Page.md".into()), message: "Revert conflict".into() },
    );
    let err = world.refused();
    assert!(wiki::is_conflict(&err), "expected conflict error, got: {err}");
    assert_eq!(world.github.wikis().text(conflict_repo, "Page.md").as_deref(), Some("line 1 v3\n"));
    world.discard_failed();

    // 4. Revert of all files (path None): added file goes, deleted file comes back.
    let all_repo = "acme/all-revert";
    let a1 = world.github.wikis().add(all_repo, &[("Keep.md", b"keep v1\n"), ("Gone.md", b"was here\n")]);
    let a2 = world.github.wikis().commit(
        all_repo,
        "Ada Lin",
        "Big change",
        &[("Keep.md", Some(b"keep v2\n")), ("Added.md", Some(b"new\n")), ("Gone.md", None)],
    );

    world.act(all_repo, WikiChange::Revert { from: Some(a1), to: a2, path: None, message: "Revert all".into() });
    world.sent();
    assert_eq!(world.github.wikis().text(all_repo, "Keep.md").as_deref(), Some("keep v1\n"));
    assert_eq!(world.github.wikis().text(all_repo, "Added.md"), None);
    assert_eq!(world.github.wikis().text(all_repo, "Gone.md").as_deref(), Some("was here\n"));
    assert_eq!(world.github.wikis().log(all_repo).len(), 3);
}

#[test]
fn pictures_saved_in_one_commit_and_bad_endings_refused() {
    let world = World::new();
    let repo = "acme/notes";
    world.github.wikis().add(repo, &[("Home.md", b"# Home\n")]);
    world.load(wiki::index(repo));

    let png = b"\x89PNG\r\n\x1a\nfake-png-bytes";
    let pic = world.engine.keep_wiki_picture(1, repo, "Screen Shot.png", png).unwrap();
    assert!(pic.path.starts_with("images/"), "unexpected path: {}", pic.path);
    assert!(pic.path.ends_with(".png"), "unexpected path: {}", pic.path);

    // Unsupported endings are refused.
    assert!(world.engine.keep_wiki_picture(1, repo, "tool.exe", b"nope").is_err());

    // Saving a page with the picture puts both into one commit.
    let home = world.load_markdown(repo, "Home.md");
    let text = format!("# Home\n\n![shot]({})\n", pic.path);
    world.act(repo, save("Home.md", Some(old("Home.md", &home.blob)), &text, "Add picture", vec![pic.clone()]));
    world.sent();

    assert_eq!(world.github.wikis().log(repo).len(), 2);
    assert_eq!(world.github.wikis().text(repo, "Home.md").as_deref(), Some(text.as_str()));
    assert!(world.index(repo).files.contains(&pic.path));

    let url = format!("https://github.com/{repo}/wiki/{}", pic.path);
    let mut fetched = None;
    until("saved picture bytes", || {
        fetched = world.engine.image(1, &url);
        fetched.is_some()
    });
    assert_eq!(std::fs::read(&fetched.unwrap().file).unwrap(), png);
}

#[test]
fn crlf_is_preserved_and_non_utf8_is_refused() {
    let world = World::new();
    let repo = "acme/notes";
    world.github.wikis().add(repo, &[("Win.md", b"one\r\ntwo\r\n"), ("Bad.md", b"not utf8 \xff\xfe\n")]);

    // CRLF endings stay CRLF after editing with LF text.
    let win = world.load_markdown(repo, "Win.md");
    world.act(repo, save("Win.md", Some(old("Win.md", &win.blob)), "one\ntwo edited\n", "Edit win", vec![]));
    world.sent();
    assert_eq!(world.github.wikis().text(repo, "Win.md").as_deref(), Some("one\r\ntwo edited\r\n"));

    // Non-UTF-8 page is refused without pushing.
    let bad = world.load_markdown(repo, "Bad.md");
    let commits_before = world.github.wikis().log(repo).len();
    world.act(repo, save("Bad.md", Some(old("Bad.md", &bad.blob)), "fixed\n", "Overwrite bad", vec![]));
    let err = world.refused();
    assert!(!err.is_empty());
    assert_eq!(world.github.wikis().log(repo).len(), commits_before);
}

#[test]
fn refused_push_fails_clearly_and_private_wiki_saves_with_login() {
    let world = World::new();

    // Server refuses push (403): fails with words about not being allowed, nothing changed.
    let locked = "acme/locked";
    world.github.wikis().add(locked, &[("Home.md", b"stay\n")]);
    world.github.wikis().refuse_push(locked);
    let home = world.load_markdown(locked, "Home.md");
    world.act(locked, save("Home.md", Some(old("Home.md", &home.blob)), "changed\n", "Blocked", vec![]));
    let err = world.refused();
    assert!(err.contains("may not change"), "expected permission refusal, got: {err}");
    assert_eq!(world.github.wikis().text(locked, "Home.md").as_deref(), Some("stay\n"));
    assert_eq!(world.github.wikis().log(locked).len(), 1);
    world.discard_failed();

    // Private wiki: saving works with the account's login.
    let secret = "acme/secret";
    world.github.wikis().add(secret, &[("Home.md", b"secret v1\n")]);
    world.github.wikis().private(secret);
    let secret_home = world.load_markdown(secret, "Home.md");
    world.act(secret, save("Home.md", Some(old("Home.md", &secret_home.blob)), "secret v2\n", "Private edit", vec![]));
    world.sent();
    assert_eq!(world.github.wikis().text(secret, "Home.md").as_deref(), Some("secret v2\n"));
}

#[test]
fn wiki_without_pages_fails_without_hanging() {
    let world = World::new();
    // acme/website exists in the demo repo list but has no wiki git repository (404).
    world.act("acme/website", save("Home.md", None, "# First\n", "First page", vec![]));
    let err = world.refused();
    assert!(!err.is_empty());
}
