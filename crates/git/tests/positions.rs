use git::{Repo, Stash, Stop, move_words};
use std::{fs, path::Path, process::Command};
use tempfile::TempDir;

#[track_caller]
fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_COMMITTER_DATE", "1709380800 +0000")
        .env("GIT_AUTHOR_NAME", "Ann [A]")
        .env("GIT_AUTHOR_EMAIL", "ann@example.org")
        .env("GIT_COMMITTER_NAME", "Ann")
        .env("GIT_COMMITTER_EMAIL", "ann@example.org")
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim_end().into()
}

fn world() -> (TempDir, Repo) {
    let dir = TempDir::new().unwrap();
    let p = dir.path();
    git(p, &["init", "-qb", "main"]);
    let repo = Repo::open(p).unwrap();
    assert!(repo.positions("", 10).unwrap().is_empty());
    fs::write(p.join("a"), "base").unwrap();
    git(p, &["add", "."]);
    git(p, &["commit", "-qm", "base"]);
    (dir, repo)
}

#[test]
fn moves_and_missing_commits() {
    let (dir, repo) = world();
    let p = dir.path();
    git(p, &["commit", "--allow-empty", "-qm", "gone"]);
    let oid = git(p, &["rev-parse", "HEAD"]);
    git(p, &["reset", "--hard", "HEAD~"]);
    git(p, &["reset", "--hard", "HEAD"]);
    fs::remove_file(repo.git_dir().join("objects").join(&oid[..2]).join(&oid[2..])).unwrap();
    let moves = repo.positions("main", 10).unwrap();
    assert_eq!(moves.len(), 3);
    assert_eq!(moves[0].time, 1709380800);
    assert_eq!(moves[0].subject, "base");
    assert_eq!(moves[0].left, None);
    assert_eq!(moves[1].left.as_deref(), Some("the reset to HEAD~"));
    assert!(!moves[1].there);
    assert!(moves[1].subject.is_empty());
    assert_eq!(moves[2].came, "the first commit");
    assert_eq!(repo.positions("", 1).unwrap(), moves[..1]);
    assert!(repo.positions("../HEAD", 1).is_err());
    let other = p.join("other");
    git(p, &["worktree", "add", "-b", "side", "other"]);
    let side = Repo::open(other).unwrap();
    assert_eq!(side.positions("main", 10).unwrap(), moves);
    assert_ne!(side.positions("", 10).unwrap(), moves);
    git(p, &["switch", "--orphan", "empty"]);
    assert!(repo.positions("", 10).unwrap().is_empty());
}

#[test]
fn words() {
    assert_eq!(move_words("clone: from https://secret@example.org"), "the clone");
    assert_eq!(
        move_words(&format!("checkout: moving from {} to {}", "a".repeat(40), "b".repeat(64))),
        "the switch from aaaaaaa to bbbbbbb"
    );
    assert_eq!(move_words("merge side: Fast-forward"), "the merge of side");
    assert_eq!(move_words("commit (amend): title"), "the amend");
    assert_eq!(move_words("rebase (finish): refs/heads/main onto abc"), "the rebase");
    assert_eq!(move_words(""), "a change by another program");
    assert_eq!(move_words(&"é".repeat(100)).chars().count(), 80);
}

#[test]
fn dropped_stash() {
    let (dir, repo) = world();
    let p = dir.path();
    for name in ["one", "two"] {
        fs::write(p.join("a"), name).unwrap();
        git(p, &["stash", "push", "-m", name]);
    }
    let first = repo.stashes().unwrap().remove(1);
    git(p, &["stash", "drop", "stash@{1}"]);
    let plain = git(p, &["commit-tree", "HEAD^{tree}", "-m", "plain"]);
    let lost = repo.lost_commits(10, &Stop::default()).unwrap().unwrap();
    assert!(lost.iter().any(|c| c.oid == plain && !c.stash));
    let c = lost.iter().find(|c| c.oid == first.oid).unwrap();
    assert!(c.stash);
    repo.stash_restore(&Stash { index: 0, oid: c.oid.clone(), message: c.subject.clone(), time: c.time }).unwrap();
    let restored = repo.stashes().unwrap().remove(0);
    assert_eq!(restored.oid, first.oid);
    assert_eq!(restored.message, first.message);
}
