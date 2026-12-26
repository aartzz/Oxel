use git::{Commit, LogOptions, Repo, graph, graph_following};
use std::cell::Cell;
use std::collections::HashSet;
use std::process::Command;
use tempfile::TempDir;

struct World {
    dir: TempDir,
    repo: Repo,
    time: Cell<u64>,
}

impl World {
    #[track_caller]
    fn git(&self, args: &[&str]) -> String {
        let time = self.time.get();
        self.time.set(time + 1);
        let date = format!("{time} +0000");
        let out = Command::new("git")
            .current_dir(self.dir.path())
            .args(args)
            .env("GIT_COMMITTER_DATE", &date)
            .env("GIT_AUTHOR_DATE", &date)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn commit(&self, name: &str) -> String {
        self.git(&["commit", "--allow-empty", "-qm", name]);
        self.git(&["rev-parse", "HEAD"])
    }

    fn merge(&self, branch: &str) -> String {
        self.git(&["merge", "--no-ff", "-qm", &format!("merge {branch}"), branch]);
        self.git(&["rev-parse", "HEAD"])
    }

    fn list(&self, opts: &LogOptions) -> Vec<Commit> {
        self.repo.log(opts).unwrap()
    }

    fn subjects(&self, opts: &LogOptions) -> Vec<String> {
        self.list(opts).into_iter().map(|c| c.subject).collect()
    }
}

fn world() -> World {
    let dir = TempDir::new().unwrap();
    assert!(Command::new("git").current_dir(dir.path()).args(["init", "-qb", "main"]).status().unwrap().success());
    let repo = Repo::open(dir.path()).unwrap();
    let w = World { dir, repo, time: Cell::new(1700000000) };
    for (key, value) in [
        ("user.name", "Ann"),
        ("user.email", "ann@oxel.dev"),
        ("commit.gpgsign", "false"),
        ("core.hooksPath", ".git/hooks"),
    ] {
        w.git(&["config", key, value]);
    }
    w.commit("base");
    w
}

fn all() -> LogOptions {
    LogOptions { all: true, ..Default::default() }
}

fn collapse() -> LogOptions {
    LogOptions { collapse: Some(HashSet::new()), ..all() }
}

#[test]
fn hidden_refs_drop_only_their_own_history_and_labels() {
    let w = world();
    w.git(&["checkout", "-qb", "topic"]);
    w.commit("local");
    w.git(&["checkout", "-q", "main"]);
    w.git(&["checkout", "--detach", "-q"]);
    w.commit("remote");
    w.git(&["update-ref", "refs/remotes/origin/topic", "HEAD"]);
    w.git(&["checkout", "-q", "main"]);
    w.commit("current");
    w.git(&["tag", "release"]);
    let opts = LogOptions { hidden: vec!["topic".into(), "main".into(), "release".into()], ..all() };
    assert_eq!(w.subjects(&opts), ["current", "remote", "base"]);
    let rows = w.list(&opts);
    assert_eq!(rows[0].refs, ["HEAD"]);
    assert_eq!(rows[1].refs, ["origin/topic"]);
    let opts = LogOptions { hidden: vec!["origin/topic".into()], ..all() };
    assert_eq!(w.subjects(&opts), ["current", "local", "base"]);
    assert_eq!(w.list(&opts)[1].refs, ["topic"]);
    w.git(&["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/topic"]);
    assert_eq!(w.subjects(&opts), ["current", "local", "base"], "origin/HEAD doesn't bring it back");
    w.merge("topic");
    let opts = LogOptions { hidden: vec!["topic".into()], ..all() };
    assert!(w.list(&opts).iter().find(|c| c.subject == "local").unwrap().refs.is_empty());
}

fn nested() -> (World, String, String) {
    let w = world();
    w.git(&["checkout", "-qb", "topic"]);
    w.commit("topic");
    w.git(&["checkout", "-qb", "inner"]);
    w.commit("inside");
    w.git(&["checkout", "-q", "topic"]);
    let inner = w.merge("inner");
    w.git(&["branch", "-d", "inner"]);
    w.git(&["checkout", "-q", "main"]);
    w.commit("main");
    let outer = w.merge("topic");
    (w, outer, inner)
}

#[test]
fn first_parent_keeps_tips_and_collapse_opens_individual_merges() {
    let (w, outer, inner) = nested();
    let first = LogOptions { first_parent: true, ..all() };
    assert_eq!(w.subjects(&first), ["merge topic", "main", "merge inner", "topic", "base"]);
    let mut opts = collapse();
    let rows = w.list(&opts);
    assert_eq!(w.subjects(&opts), ["merge topic", "main", "base"]);
    assert_eq!(rows[0].parents.len(), 2);
    assert_eq!(graph(&rows)[0].lanes.len(), 2);
    let layout = graph_following(&rows, |_| false);
    assert_eq!(layout.iter().map(|r| r.lanes.len()).collect::<Vec<_>>(), [1, 1, 0]);
    opts.collapse.as_mut().unwrap().insert(outer);
    assert_eq!(w.subjects(&opts), w.subjects(&first));
    opts.collapse.as_mut().unwrap().insert(inner);
    assert_eq!(w.list(&opts), w.list(&all()));
    opts.first_parent = true;
    assert_eq!(w.list(&opts), w.list(&first));
}

#[test]
fn protected_tips_survive_a_merge_into_an_unmerged_topic() {
    let w = world();
    w.git(&["branch", "topic"]);
    w.commit("main");
    w.git(&["checkout", "-qb", "master"]);
    w.commit("master");
    w.commit("upstream");
    w.git(&["update-ref", "refs/remotes/origin/trunk", "HEAD"]);
    w.git(&["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/trunk"]);
    w.git(&["checkout", "-q", "topic"]);
    w.commit("topic");
    w.merge("main");
    w.merge("master");
    w.merge("origin/trunk");
    assert_eq!(w.list(&collapse()), w.list(&all()));
}

fn pages(w: &World, opts: LogOptions) {
    let full = w.list(&opts);
    assert_eq!(full.iter().map(|c| &c.oid).collect::<HashSet<_>>().len(), full.len());
    let mut paged = Vec::new();
    for skip in (0..=full.len()).step_by(2) {
        paged.extend(w.list(&LogOptions { skip, limit: 2, ..opts.clone() }));
    }
    assert_eq!(paged, full);
}

#[test]
fn pages_match_whole_walk() {
    let (w, outer, _) = nested();
    w.git(&["commit-graph", "write", "--reachable"]);
    for opts in [
        all(),
        collapse(),
        LogOptions { first_parent: true, ..all() },
        LogOptions { hidden: vec!["topic".into()], ..all() },
        LogOptions { collapse: Some(HashSet::from([outer])), ..all() },
        LogOptions { search: Some("merge".into()), ..all() },
    ] {
        pages(&w, opts);
    }
}

#[test]
fn equal_times_are_stable() {
    let w = world();
    w.git(&["checkout", "-qb", "side"]);
    let time = w.time.get();
    w.git(&["branch", "other", "main"]);
    w.time.set(time);
    w.commit("side");
    w.git(&["checkout", "-q", "other"]);
    w.time.set(time);
    w.merge("side");
    w.git(&["checkout", "-q", "main"]);
    assert_eq!(w.subjects(&collapse()), ["merge side", "base"]);
    for opts in [all(), collapse(), LogOptions { first_parent: true, ..all() }] {
        pages(&w, opts);
    }
}

#[test]
fn unpushed_tracks_branches_and_detached_and_unborn_head() {
    let w = world();
    assert_eq!(w.repo.unpushed(5).unwrap(), None);
    let remote = TempDir::new().unwrap();
    let path = remote.path().to_str().unwrap();
    w.git(&["init", "--bare", "-q", path]);
    w.git(&["remote", "add", "origin", path]);
    w.git(&["push", "origin", "main"]);
    let pending = |n| w.repo.unpushed(n).unwrap().unwrap();
    assert!(pending(0).all && pending(0).oids.is_empty());
    let one = w.commit("one");
    let two = w.commit("two");
    assert_eq!(pending(2).oids, HashSet::from([one.clone(), two.clone()]));
    assert!(pending(2).all);
    assert!(!pending(1).all);
    assert_eq!(pending(1).oids, HashSet::from([two.clone()]));
    w.git(&["checkout", "--detach", "origin/main"]);
    let detached = w.commit("detached");
    assert_eq!(pending(3).oids, HashSet::from([one.clone(), two.clone(), detached]));
    w.git(&["checkout", "--orphan", "empty"]);
    assert_eq!(pending(3).oids, HashSet::from([one, two]));
}

#[test]
fn collapsed_merge_hides_skewed_side_branch() {
    let w = world();
    let base_time = w.time.get();
    w.git(&["checkout", "-qb", "side"]);
    w.time.set(base_time + 100);
    w.commit("side-old");
    w.commit("side-tip");
    w.git(&["checkout", "-q", "main"]);
    w.time.set(base_time + 10);
    w.commit("main-before");
    let merge = w.merge("side");
    w.commit("main-after");
    assert_eq!(w.subjects(&collapse()), ["main-after", "merge side", "main-before", "base"]);
    pages(&w, collapse());
    let mut opened = collapse();
    opened.collapse.as_mut().unwrap().insert(merge);
    assert_eq!(w.list(&opened), w.list(&all()));
    w.git(&["commit-graph", "write", "--reachable"]);
    assert_eq!(w.subjects(&collapse()), ["main-after", "merge side", "main-before", "base"]);
    pages(&w, collapse());
}

#[test]
fn hidden_full_refs_do_not_collide_across_namespaces() {
    let w = world();
    w.git(&["checkout", "-qb", "v1"]);
    w.commit("branch-v1");
    w.git(&["checkout", "--detach", "-q", "main"]);
    w.commit("tag-v1");
    w.git(&["tag", "v1"]);
    w.git(&["checkout", "-qb", "origin/topic", "main"]);
    w.commit("local-origin-topic");
    w.git(&["checkout", "--detach", "-q", "main"]);
    w.commit("remote-origin-topic");
    w.git(&["update-ref", "refs/remotes/origin/topic", "HEAD"]);
    w.git(&["symbolic-ref", "refs/remotes/origin/HEAD", "refs/remotes/origin/topic"]);
    w.git(&["checkout", "-q", "main"]);

    let hide = |r: &str| LogOptions { hidden: vec![r.into()], ..all() };

    let subjects = w.subjects(&hide("refs/heads/v1"));
    assert!(!subjects.contains(&"branch-v1".into()));
    assert!(subjects.contains(&"tag-v1".into()));

    let subjects = w.subjects(&hide("refs/tags/v1"));
    assert!(subjects.contains(&"branch-v1".into()));
    assert!(!subjects.contains(&"tag-v1".into()));

    let subjects = w.subjects(&hide("refs/heads/origin/topic"));
    assert!(!subjects.contains(&"local-origin-topic".into()));
    assert!(subjects.contains(&"remote-origin-topic".into()));

    let subjects = w.subjects(&hide("refs/remotes/origin/topic"));
    assert!(subjects.contains(&"local-origin-topic".into()));
    assert!(!subjects.contains(&"remote-origin-topic".into()));
}
