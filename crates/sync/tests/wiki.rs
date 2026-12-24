//! Tests for reading wikis through `sync::Engine` on the demo GitHub.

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
use sync::{
    Config, Engine, Priority, Want,
    wiki::{self, Index, Text, Version},
};
use testkit::FakeGitHub;

struct World {
    /// First, so it is dropped before the server it still asks things.
    engine: Engine,
    github: FakeGitHub,
    store: Arc<Store>,
    dir: tempfile::TempDir,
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
        Self { github, store, engine, dir }
    }

    fn load(&self, want: Want) {
        let key = want.key();
        self.engine.want(1, want, Priority::Now, 0);
        until("a page", || self.store.page(1, &key).unwrap().is_some());
    }

    fn load_markdown(&self, repo: &str, path: &str, rev: Option<&str>) -> Text {
        let want = wiki::page(repo, path, rev);
        let key = want.key();
        self.engine.want(1, want, Priority::Now, 0);
        // Markdown pages are saved once as a preview without HTML, then again with rendered HTML.
        until("markdown html", || self.store.page_as::<Text>(1, &key).unwrap().and_then(|p| p.html).is_some());
        self.store.page_as(1, &key).unwrap().unwrap()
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
fn index_pages_links_rst_and_empty_wiki() {
    let world = World::new();

    let idx_want = wiki::index("acme/rocket");
    world.load(idx_want.clone());
    let idx: Index = world.store.page_as(1, &idx_want.key()).unwrap().unwrap();
    assert!(!idx.is_empty());
    assert!(!idx.head.is_empty());
    for page in [
        "Home.md",
        "Getting-started.md",
        "Architecture.md",
        "Release-checklist.md",
        "FAQ.rst",
        "_Sidebar.md",
        "_Footer.md",
        "guides/Deploying.md",
    ] {
        assert!(idx.pages.iter().any(|p| p == page), "missing page {page} in {:?}", idx.pages);
    }
    assert!(idx.files.iter().any(|f| f == "images/diagram.png"), "missing diagram in {:?}", idx.files);

    // Markdown page gets text, rendered HTML with rewritten wiki/relative links and image, and its last commit.
    let home = world.load_markdown("acme/rocket", "Home.md", None);
    assert!(home.text.contains("# Rocket Wiki"));
    let html = home.html.as_deref().unwrap();
    assert!(html.contains("href=\"https://github.com/acme/rocket/wiki/Getting-started\""), "html: {html}");
    assert!(html.contains("href=\"https://github.com/acme/rocket/wiki/Architecture\""), "html: {html}");
    assert!(html.contains("href=\"https://github.com/acme/rocket/wiki/Deploying\""), "html: {html}");
    assert!(html.contains("<img src=\"https://github.com/acme/rocket/wiki/images/diagram.png\""), "html: {html}");
    let last = home.last.expect("last commit on Home.md");
    assert_eq!(last.author, "Linus K");

    // Non-Markdown (.rst) page has text but no HTML.
    let rst_want = wiki::page("acme/rocket", "FAQ.rst", None);
    world.load(rst_want.clone());
    let rst: Text = world.store.page_as(1, &rst_want.key()).unwrap().unwrap();
    assert!(rst.text.contains("Frequently Asked Questions"));
    assert!(rst.html.is_none());

    // Repository with has_wiki=true but no wiki repository (404) gives Index::default().
    let empty_want = wiki::index("acme/website");
    world.load(empty_want.clone());
    let empty: Index = world.store.page_as(1, &empty_want.key()).unwrap().unwrap();
    assert_eq!(empty, Index::default());
}

#[test]
fn history_old_revision_and_changes() {
    let world = World::new();
    world.load(wiki::index("acme/rocket"));

    let home_hist_want = wiki::history("acme/rocket", Some("Home.md"));
    world.load(home_hist_want.clone());
    let home_hist: Vec<Version> = world.store.page_as(1, &home_hist_want.key()).unwrap().unwrap();
    assert_eq!(home_hist.len(), 4);

    let all_hist_want = wiki::history("acme/rocket", None);
    world.load(all_hist_want.clone());
    let all_hist: Vec<Version> = world.store.page_as(1, &all_hist_want.key()).unwrap().unwrap();
    assert_eq!(all_hist.len(), 5);

    // Old version of Home.md via rev.
    let oldest = &home_hist.last().unwrap().sha;
    let old_home = world.load_markdown("acme/rocket", "Home.md", Some(oldest));
    assert!(old_home.text.contains("Start with [[Getting started]]."));
    assert!(!old_home.text.contains("Subsystems"));

    // Diff between two commits and from None (previous commit).
    let newest = &home_hist[0].sha;
    let prev = &home_hist[1].sha;
    let diff_pair = wiki::changes("acme/rocket", Some(prev), newest, Some("Home.md"));
    world.load(diff_pair.clone());
    let diff_text: String = world.store.page_as(1, &diff_pair.key()).unwrap().unwrap();
    assert!(diff_text.contains("Valve driver"), "diff: {diff_text}");

    let diff_prev = wiki::changes("acme/rocket", None, newest, Some("Home.md"));
    world.load(diff_prev.clone());
    let diff_prev_text: String = world.store.page_as(1, &diff_prev.key()).unwrap().unwrap();
    assert_eq!(diff_prev_text, diff_text);
}

#[test]
fn fresh_index_and_page_pick_up_new_server_commit() {
    let world = World::new();
    let idx_want = wiki::index("acme/rocket");
    world.load(idx_want.clone());
    let old_idx: Index = world.store.page_as(1, &idx_want.key()).unwrap().unwrap();

    let new_sha = world.github.wikis().commit(
        "acme/rocket",
        "Mona Dev",
        "Fresh server edit",
        &[("Home.md", Some(b"# Updated On Server\n"))],
    );
    assert_ne!(old_idx.head, new_sha);

    world.engine.want(1, idx_want.clone(), Priority::Now, 0);
    until("fresh index head", || {
        world.store.page_as::<Index>(1, &idx_want.key()).unwrap().is_some_and(|i| i.head == new_sha)
    });

    let page_want = wiki::page("acme/rocket", "Home.md", None);
    world.engine.want(1, page_want.clone(), Priority::Now, 0);
    until("fresh page text", || {
        world.store.page_as::<Text>(1, &page_want.key()).unwrap().is_some_and(|p| p.text == "# Updated On Server\n")
    });
}

#[test]
fn private_wiki_image_sign_out_and_missing_page_error() {
    let world = World::new();
    world.github.wikis().private("acme/rocket");
    world.load(wiki::index("acme/rocket"));

    // Picture arrives through engine.image() even when the wiki is private.
    let url = "https://github.com/acme/rocket/wiki/images/diagram.png";
    let mut picture = None;
    until("wiki picture", || {
        picture = world.engine.image(1, url);
        picture.is_some()
    });
    let bytes = std::fs::read(&picture.unwrap().file).unwrap();
    assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));

    // Missing page records an error in page_state and stores no page.
    let missing = wiki::page("acme/rocket", "DoesNotExist.md", None);
    world.engine.want(1, missing.clone(), Priority::Now, 0);
    until("missing page error", || world.engine.page_state(1, &missing.key()).error.is_some());
    assert!(world.store.page(1, &missing.key()).unwrap().is_none());

    // Signing out removes the account's wikis folder asynchronously.
    let wikis_dir = world.dir.path().join("wikis").join("1");
    assert!(wikis_dir.exists());
    world.engine.sign_out(1);
    until("wikis folder deleted", || !wikis_dir.exists());
}
