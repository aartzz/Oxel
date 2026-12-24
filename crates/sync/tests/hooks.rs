//! Integration tests for webhooks, deliveries and deploy keys in `hooks`.

use std::{
    path::Path,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use github::{
    auth::{Tokens, now},
    hooks::{Delivery, DeployKey, Hook},
    models::User,
    vault::{MemoryVault, Vault},
};
use serde_json::Value;
use store::Store;
use sync::{
    Config, Engine, Priority, Want,
    automation::Change,
    hooks::{self, HookChange, Secret, Setup},
};
use testkit::FakeGitHub;

const REPO: &str = "mona-dev/website";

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
        let tok =
            Tokens { access: "demo-1".into(), refresh: None, expires_at: Some(now() + 9999), scopes: String::new() };
        vault.save(1, &tok).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "mona-dev".into(), ..Default::default() }).unwrap();
        let mut cfg = Config::new(dir.path().into());
        (cfg.web, cfg.api) = (github.url(), github.url());
        let engine = Engine::start(store.clone(), vault, cfg);
        Self { engine, github, store, dir }
    }

    fn load(&self, want: Want) {
        let key = want.key();
        self.engine.want(1, want, Priority::Now, 0);
        until("page", || self.store.page(1, &key).unwrap().is_some());
    }

    fn hook(&self, repo: &str, change: HookChange) -> Result<Option<u64>, String> {
        self.engine.automate(1, Change::Hook { repo: repo.into(), change }).recv_blocking().unwrap()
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

fn dir_contains(path: &Path, needle: &[u8]) -> bool {
    std::fs::read_dir(path).unwrap().any(|entry| {
        let path = entry.unwrap().path();
        if path.is_dir() {
            dir_contains(&path, needle)
        } else {
            std::fs::read(&path).unwrap().windows(needle.len()).any(|w| w == needle)
        }
    })
}

#[test]
fn deploy_keys_are_listed_added_read_only_refused_again_and_dropped() {
    let w = World::new();
    let want = hooks::keys(REPO);
    w.load(want.clone());
    let keys = || w.store.list::<DeployKey>(1, &want.key()).unwrap().unwrap();
    assert_eq!(keys().len(), 2);

    let key = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAINewDeployKeyForSyncTest0000001 ci@oxel";
    let add = |title: &str| HookChange::AddKey { title: title.into(), key: key.into(), writes: false };
    assert_eq!(w.hook(REPO, add("Read mirror")), Ok(None));

    let reqs = w.github.requests();
    let post = reqs.iter().find(|r| r.method == "POST" && r.path == format!("/repos/{REPO}/keys")).unwrap();
    let body: Value = serde_json::from_str(&post.body).unwrap();
    assert_eq!(body["read_only"], true);

    w.engine.want(1, want.clone(), Priority::Now, 0);
    until("key added", || keys().len() == 3);
    let list = keys();
    let added = list.iter().find(|k| k.title == "Read mirror").unwrap();
    assert!(added.read_only);
    assert!(!w.hook(REPO, add("Again")).unwrap_err().is_empty());

    assert_eq!(w.hook(REPO, HookChange::DropKey(added.id)), Ok(None));
    w.engine.want(1, want.clone(), Priority::Now, 0);
    until("key dropped", || keys().len() == 2);
}

#[test]
fn a_webhook_patches_only_what_changed_checks_before_and_drops() {
    let w = World::new();
    let want = hooks::hooks(REPO);
    w.load(want.clone());
    let list: Vec<Hook> = w.store.list(1, &want.key()).unwrap().unwrap();
    let before = Setup::of(list.iter().find(|h| h.id == 801).unwrap());
    let path = format!("/repos/{REPO}/hooks/801");
    let cfg = format!("{path}/config");

    let paused = Setup { active: false, ..before.clone() };
    let save = |was, setup| HookChange::Save { id: Some(801), before: Some(was), setup, secret: Secret::Keep };
    assert_eq!(w.hook(REPO, save(before.clone(), paused.clone())), Ok(None));
    assert_eq!((w.count("PATCH", &path), w.count("PATCH", &cfg)), (1, 0));

    let moved = Setup { url: "https://hooks.example.com/v2".into(), ..paused.clone() };
    assert_eq!(w.hook(REPO, save(paused.clone(), moved)), Ok(None));
    assert_eq!((w.count("PATCH", &path), w.count("PATCH", &cfg)), (1, 1));

    let stale = w.hook(REPO, save(before, paused)).unwrap_err();
    assert!(stale.contains("meanwhile"));
    assert_eq!((w.count("PATCH", &path), w.count("PATCH", &cfg)), (1, 1));

    assert_eq!(w.hook(REPO, HookChange::Drop(801)), Ok(None));
    w.engine.want(1, want.clone(), Priority::Now, 0);
    until("hook dropped", || !w.store.list::<Hook>(1, &want.key()).unwrap().unwrap().iter().any(|h| h.id == 801));
}

#[test]
fn ping_and_redelivery_add_rows_while_payloads_stay_off_disk() {
    let w = World::new();
    let want = hooks::deliveries(REPO, 801);
    w.load(want.clone());
    let rows = || w.store.page_as::<Vec<Delivery>>(1, &want.key()).unwrap().unwrap();

    assert_eq!(w.hook(REPO, HookChange::Ping(801)), Ok(None));
    w.engine.want(1, want.clone(), Priority::Now, 0);
    until("ping delivery", || rows().len() == 5 && rows()[0].event == "ping");

    assert_eq!(w.hook(REPO, HookChange::Again { hook: 801, delivery: 8104 }), Ok(None));
    w.engine.want(1, want.clone(), Priority::Now, 0);
    until("redelivery", || rows().len() == 6 && rows()[0].redelivery);

    let page = w.store.page(1, &want.key()).unwrap().unwrap();
    assert!(!page.body.contains("payload"));

    let full = w.engine.delivery(1, REPO, 801, 8104).recv_blocking().unwrap().unwrap();
    assert!(full["request"]["payload"].is_object());
    assert!(full["request"]["headers"]["X-GitHub-Delivery"].is_string());

    assert!(w.store.pages_under(1, "").unwrap().iter().all(|p| !p.page.body.contains("X-GitHub-Delivery")));
    assert!(!dir_contains(w.dir.path(), b"X-GitHub-Delivery"));
}

#[test]
fn refused_repo_changes_return_words_and_never_hit_the_outbox() {
    let w = World::new();
    let key = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIRefusedKey000000000000000000001".into();
    let add = HookChange::AddKey { title: "CI".into(), key, writes: false };

    assert!(!w.hook("acme/rocket", HookChange::Ping(801)).unwrap_err().is_empty());
    assert!(!w.hook("acme/rocket", add).unwrap_err().is_empty());
    assert!(w.store.outbox(None).unwrap().is_empty());
    assert!(w.store.outbox(Some(1)).unwrap().is_empty());
}

#[test]
fn permissions_change_together_or_not_at_all() {
    use github::hooks::{ActionsPermissions, SelectedActions, WorkflowPermissions};
    use sync::permits::Permit;

    let world = World::new();
    let token = |writes: bool| {
        Permit::Token(WorkflowPermissions {
            default_workflow_permissions: if writes { "write" } else { "read" }.into(),
            can_approve_pull_request_reviews: false,
        })
    };
    let send = |steps| world.hook(REPO, HookChange::Permits(steps));
    // Somebody changed the days meanwhile, so the token stays as it was too.
    let why = send(vec![(Some(token(false)), token(true)), (Some(Permit::Days(12)), Permit::Days(5))]).unwrap_err();
    assert!(why.contains("nothing was saved"), "{why}");
    assert!(send(vec![(Some(token(true)), token(false))]).is_err(), "it can still only read");
    send(vec![(Some(token(false)), token(true)), (Some(Permit::Days(30)), Permit::Days(5))]).unwrap();
    send(vec![(Some(token(true)), token(false)), (Some(Permit::Days(5)), Permit::Days(6))]).unwrap();

    let allowed = |which: &str| {
        Permit::Allowed(ActionsPermissions {
            enabled: true,
            allowed_actions: Some(which.into()),
            sha_pinning_required: Some(false),
        })
    };
    send(vec![(Some(allowed("selected")), allowed("all"))]).unwrap();
    let picked = Permit::Picked(SelectedActions { patterns_allowed: vec!["acme/*".into()], ..Default::default() });
    send(vec![(Some(allowed("all")), allowed("selected")), (None, picked.clone())]).unwrap();
    send(vec![(Some(picked.clone()), picked)]).unwrap();
}

#[test]
fn a_runner_goes_and_the_token_for_a_new_one_stays_in_memory() {
    let world = World::new();
    world.load(sync::permits::runners(REPO));
    let list = || sync::permits::saved_runners(&world.store, 1, REPO).unwrap();
    let (first, count) = (list()[0].id, list().len());
    world.hook(REPO, HookChange::DropRunner(first)).unwrap();
    world.engine.want(1, sync::permits::runners(REPO), Priority::Now, 0);
    until("the runner to go", || list().len() + 1 == count);

    let invitation = world.engine.invite_runner(1, REPO).recv_blocking().unwrap().unwrap();
    assert_eq!(invitation.token.reveal(), "DEMO-REGISTRATION-TOKEN");
    assert!(!format!("{invitation:?}").contains("REGISTRATION"));
    assert!(!dir_contains(world.dir.path(), b"DEMO-REGISTRATION"));
}

#[test]
fn a_site_is_published_changed_and_unpublished() {
    use github::site::{Site, Source};
    use sync::site::{From, Setup, SiteChange, site};

    let world = World::new();
    let pages = format!("/repos/{REPO}/pages");
    let send = |change| world.hook(REPO, HookChange::Site(change));
    let read = || world.store.page(1, &site(REPO).key()).unwrap().unwrap().body;
    world.load(site(REPO));
    assert_eq!(read(), "null", "GitHub's 404 means that there is none");

    let docs = From::Branch(Source { branch: "main".into(), path: "/docs".into() });
    send(SiteChange::Publish(docs.clone())).unwrap();
    assert!(send(SiteChange::Publish(docs.clone())).is_err(), "it is already published");
    let is = |text: &str| Setup::of(&serde_json::from_str::<Site>(text).unwrap());
    world.engine.want(1, site(REPO), Priority::Now, 0);
    until("the site", || read() != "null");
    let first = is(&read());
    assert_eq!(first, Setup { from: docs, domain: None, https: true });

    let taken = Setup { domain: Some("taken.example.com".into()), ..first.clone() };
    let why = send(SiteChange::Save { before: first.clone(), after: taken }).unwrap_err();
    assert!(why.contains("already taken"), "{why}");
    let named = Setup { domain: Some("docs.example.com".into()), ..first.clone() };
    send(SiteChange::Save { before: first.clone(), after: named }).unwrap();
    // The domain came meanwhile, so what is based on the time before isn't sent.
    let puts = world.count("PUT", &pages);
    let loose = Setup { https: false, ..first.clone() };
    let why = send(SiteChange::Save { before: first, after: loose }).unwrap_err();
    assert!(why.contains("nothing was saved") && world.count("PUT", &pages) == puts, "{why}");

    send(SiteChange::Build).unwrap();
    send(SiteChange::Unpublish).unwrap();
    assert_eq!(world.count("DELETE", &pages), 1);
    assert!(send(SiteChange::Unpublish).is_err(), "there is none any more");
    let stranger = world.hook("acme/rocket", HookChange::Site(SiteChange::Publish(From::Workflow)));
    assert!(stranger.unwrap_err().contains("admin"));
}

#[test]
fn autolinks_are_listed_added_refused_and_deleted() {
    use github::site::Autolink;
    use sync::site::{SiteChange, autolinks};

    let world = World::new();
    let send = |change| world.hook(REPO, HookChange::Site(change));
    let add = |url: &str| SiteChange::AddLink { prefix: "BUG-".into(), url: url.into(), letters: true };
    assert!(send(add("https://bugs.example.com/")).is_err(), "without <num>");
    send(add("https://bugs.example.com/<num>")).unwrap();
    assert!(send(add("https://bugs.example.com/<num>")).is_err(), "twice");
    world.load(autolinks(REPO));
    let list = world.store.list::<Autolink>(1, &autolinks(REPO).key()).unwrap().unwrap();
    assert_eq!(list.iter().map(|link| link.key_prefix.as_str()).collect::<Vec<_>>(), ["TICKET-", "BUG-"]);
    send(SiteChange::DropLink(list[1].id)).unwrap();
    assert!(send(SiteChange::DropLink(list[1].id)).is_err());
}

#[test]
fn properties_are_checked_and_saved_together() {
    use github::properties::Value::{Many, None, One};
    use sync::properties::PropertyChange;
    let world = World::new();
    let path = "/repos/moonbase/cli/properties/values";
    let save = |changes| world.hook("moonbase/cli", HookChange::Properties(PropertyChange { changes }));
    let team = |from: &str, to: &str| ("team".into(), One(from.into()), One(to.into()));
    let old = Many(vec!["Mac".into(), "Linux".into()]);
    let new = Many(vec!["Linux".into(), "Mac".into()]);
    save(vec![team("core", "tools"), ("platforms".into(), old, new)]).unwrap();
    assert_eq!(world.count("PATCH", path), 1);
    let patch = world.github.requests().into_iter().find(|r| r.method == "PATCH").unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&patch.body).unwrap(),
        serde_json::json!({"properties":[{"property_name":"team","value":"tools"}]})
    );
    let why = save(vec![team("tools", "forbidden")]).unwrap_err();
    assert!(why.contains("not allowed"), "{why}");
    let why = save(vec![("stage".into(), None, One("stable".into())), team("core", "other")]).unwrap_err();
    assert!(why.contains("meanwhile"), "{why}");
    assert_eq!(world.count("PATCH", path), 2);
}

#[test]
fn replacing_runner_labels_keeps_the_machine_labels() {
    use sync::permits::{runners, saved_runners};
    let w = World::new();
    w.load(runners(REPO));
    let first = || saved_runners(&w.store, 1, REPO).unwrap().remove(0);
    let id = first().id;
    let path = format!("/repos/{REPO}/actions/runners/{id}/labels");
    for names in [vec!["gpu", "fast"], vec![]] {
        let change = Change::Hook {
            repo: REPO.into(),
            change: HookChange::SetRunnerLabels(id, names.iter().map(|s| s.to_string()).collect()),
        };
        assert_eq!(change.touches(), vec![runners(REPO)]);
        let before = w.count("PUT", &path);
        w.engine.automate(1, change).recv_blocking().unwrap().unwrap();
        assert_eq!(w.count("PUT", &path), before + 1);
        let put = w.github.requests().into_iter().rev().find(|r| r.method == "PUT" && r.path == path).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&put.body).unwrap(), serde_json::json!({"labels":names}));
        w.engine.renew(1, runners(REPO));
        let mut expected = vec!["self-hosted", "Linux", "X64"];
        expected.extend(names);
        until("the new labels", || first().labels.iter().map(|l| l.name.as_str()).eq(expected.iter().copied()));
    }
    assert!(w.hook(REPO, HookChange::SetRunnerLabels(id, vec!["a,b".into()])).unwrap_err().contains("422"));
}

#[test]
fn cache_limits_are_saved_and_refusals_reach_the_page() {
    use sync::permits::Permit::{CacheDays, CacheSize};
    let w = World::new();
    for (suffix, key, old, new, bad, n) in [
        ("retention-limit", "max_cache_retention_days", CacheDays(7), CacheDays(20), CacheDays(91), 20),
        ("storage-limit", "max_cache_size_gb", CacheSize(10), CacheSize(15), CacheSize(10001), 15),
    ] {
        let path = format!("/repos/{REPO}/actions/cache/{suffix}");
        let want = new.part().want(REPO);
        w.load(want.clone());
        let change = Change::Hook { repo: REPO.into(), change: HookChange::Permits(vec![(Some(old), new.clone())]) };
        assert_eq!(change.touches(), vec![want.clone()]);
        w.engine.automate(1, change).recv_blocking().unwrap().unwrap();
        assert_eq!(w.count("PUT", &path), 1);
        let put = w.github.requests().into_iter().find(|r| r.method == "PUT" && r.path == path).unwrap();
        let expected = serde_json::json!({(key):n});
        assert_eq!(serde_json::from_str::<Value>(&put.body).unwrap(), expected);
        w.engine.renew(1, want.clone());
        until("the new cache limit", || {
            serde_json::from_str::<Value>(&w.store.page(1, &want.key()).unwrap().unwrap().body).unwrap() == expected
        });
        let why = w.hook(REPO, HookChange::Permits(vec![(Some(new), bad)])).unwrap_err();
        assert!(why.contains("422") && why.contains(key), "{why}");
    }
}
