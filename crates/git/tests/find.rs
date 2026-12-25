use git::{Commit, GitError, HistorySearch, InChanges, Repo, SearchEnd, Stop};
use std::{fs, path::Path, process::Command};
use tempfile::TempDir;

#[track_caller]
fn git(dir: &Path, args: &[&str]) -> String {
    let date = args.iter().find_map(|a| a.strip_prefix("--date=")).unwrap_or("2024-03-02T12:00:00");
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_COMMITTER_DATE", date)
        .env("GIT_AUTHOR_NAME", "Ann [A]")
        .env("GIT_AUTHOR_EMAIL", "ann@example.org")
        .env("GIT_COMMITTER_NAME", "Ann")
        .env("GIT_COMMITTER_EMAIL", "ann@example.org")
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim_end().into()
}

fn history() -> (TempDir, Repo) {
    let dir = TempDir::new().unwrap();
    let p = dir.path();
    git(p, &["init", "-qb", "main"]);
    fs::write(p.join("--output=x"), "--all\n").unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-qm", "First [test]\n\nTwo lines\nhere", "--date=2024-02-29T00:00:00"]);
    fs::write(p.join("other"), "more\n").unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-qm", "Second --output=x", "--author=-Bob <bob@example.org>", "--date=2024-03-01T23:59:59"]);
    let repo = Repo::open(p).unwrap();
    (dir, repo)
}

fn search(repo: &Repo, what: HistorySearch) -> Vec<Commit> {
    let mut results = Vec::new();
    assert_eq!(
        repo.search_history(&what, 100, &Stop::default(), &mut |c| results.push(c)).unwrap(),
        SearchEnd::Complete
    );
    results
}

#[test]
fn filters() {
    let (dir, repo) = history();
    let all = search(&repo, HistorySearch::default());
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].subject, "Second --output=x");
    assert_eq!(all[1].body, "Two lines\nhere");
    assert_eq!(all[0].parents, [all[1].oid.clone()]);
    assert!(all[0].refs.contains(&"main".into()));
    assert_eq!(all[1].email, "ann@example.org");
    for (what, i) in [
        (HistorySearch { words: "FiRST HERE [".into(), ..Default::default() }, 1),
        (HistorySearch { words: "--output=x".into(), ..Default::default() }, 0),
        (HistorySearch { person: "[a]".into(), ..Default::default() }, 1),
        (HistorySearch { person: "-Bob".into(), ..Default::default() }, 0),
        (HistorySearch { path: "--output=x".into(), ..Default::default() }, 1),
        (HistorySearch { path: "/other".into(), ..Default::default() }, 0),
        (HistorySearch { changes: Some(InChanges::Count("--all".into())), ..Default::default() }, 1),
        (HistorySearch { changes: Some(InChanges::Lines("^mo.e".into())), ..Default::default() }, 0),
        (HistorySearch { words: "lines".into(), person: "ann".into(), ..Default::default() }, 1),
    ] {
        assert_eq!(search(&repo, what), all[i..=i]);
    }
    assert!(
        search(&repo, HistorySearch { words: "first".into(), person: "Bob".into(), ..Default::default() }).is_empty()
    );
    assert!(search(&repo, HistorySearch { person: "--output=x".into(), ..Default::default() }).is_empty());
    assert!(
        search(&repo, HistorySearch { changes: Some(InChanges::Lines("--output=x".into())), ..Default::default() })
            .is_empty()
    );
    for words in [".", "first second"] {
        assert!(search(&repo, HistorySearch { words: words.into(), ..Default::default() }).is_empty());
    }
    assert!(!dir.path().join("x").exists());
}

#[test]
fn dates_and_bad_input() {
    let (_dir, repo) = history();
    let since = HistorySearch { since: "2024-03-01".into(), ..Default::default() };
    let until = HistorySearch { until: "2024-02-29".into(), ..Default::default() };
    assert_eq!(search(&repo, since).len(), 1);
    assert_eq!(search(&repo, until).len(), 1);
    let both = HistorySearch { since: "2024-02-29".into(), until: "2024-03-01".into(), ..Default::default() };
    assert_eq!(search(&repo, both).len(), 2);
    for what in [
        HistorySearch { since: "2023-02-29".into(), ..Default::default() },
        HistorySearch { until: "yesterday".into(), ..Default::default() },
        HistorySearch { changes: Some(InChanges::Lines("[".into())), ..Default::default() },
        HistorySearch { words: "two\nlines".into(), ..Default::default() },
        HistorySearch { path: "a\0".into(), ..Default::default() },
    ] {
        assert!(matches!(
            repo.search_history(&what, 10, &Stop::default(), &mut |_| {}),
            Err(GitError::InvalidInput(_))
        ));
    }
}

#[test]
fn limits_and_stops() {
    let (_dir, repo) = history();
    let stop = Stop::default();
    let mut n = 0;
    let what = HistorySearch::default();
    assert_eq!(repo.search_history(&what, 1, &stop, &mut |_| n += 1).unwrap(), SearchEnd::Limit);
    assert_eq!(n, 1);
    assert_eq!(
        repo.search_history(&what, 10, &stop, &mut |_| {
            n += 1;
            stop.stop()
        })
        .unwrap(),
        SearchEnd::Stopped
    );
    assert_eq!(n, 2);
    assert_eq!(repo.search_history(&what, 10, &stop, &mut |_| panic!()).unwrap(), SearchEnd::Stopped);
}

#[test]
fn all_skips_private_refs() {
    let (dir, repo) = history();
    let p = dir.path();
    for name in ["refs/oxel/snapshots/one", "refs/stash", "refs/heads/side"] {
        let id = git(p, &["commit-tree", "HEAD^{tree}", "-m", name]);
        git(p, &["update-ref", name, &id]);
    }
    let what = HistorySearch { all: true, ..Default::default() };
    assert!(what.is_empty());
    let commits = search(&repo, what);
    assert_eq!(commits.len(), 3);
    assert!(commits.iter().any(|c| c.subject == "refs/heads/side"));
    git(p, &["switch", "--orphan", "empty"]);
    assert!(search(&repo, HistorySearch::default()).is_empty());
}
