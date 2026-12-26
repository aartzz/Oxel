//! Fetching and joining are two commands here. What comes out is what `git pull` makes.

use git::{GitError, Progress, Repo};
use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").current_dir(dir).args(args).output().expect("git runs");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim_end().to_owned()
}

fn commit(dir: &Path, file: &str, message: &str) {
    fs::write(dir.join(file), message).expect("write");
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-qm", message]);
}

/// A bare remote, and two clones of it. The remote is one commit ahead of the second.
fn world() -> (TempDir, Repo) {
    let folder = TempDir::new().expect("a folder");
    let dir = folder.path();
    git(dir, &["init", "-q", "--bare", "-b", "main", "remote"]);
    for clone in ["theirs", "mine"] {
        git(dir, &["clone", "-q", "remote", clone]);
        let clone = dir.join(clone);
        for (key, value) in [("user.name", "Me"), ("user.email", "me@oxel.dev"), ("commit.gpgsign", "false")] {
            git(&clone, &["config", key, value]);
        }
        if !clone.join("a.txt").exists() {
            commit(&clone, "a.txt", "Start");
            git(&clone, &["push", "-q", "origin", "HEAD:main"]);
        }
    }
    commit(&dir.join("theirs"), "b.txt", "Theirs");
    git(&dir.join("theirs"), &["push", "-q", "origin", "HEAD:main"]);
    let repo = Repo::open(dir.join("mine")).expect("open");
    (folder, repo)
}

fn none(_: Progress) {}

#[test]
fn forward_and_nothing_new() {
    let (_folder, repo) = world();
    let dir = repo.path();
    for _ in 0..2 {
        repo.pull_ff_only(&mut none).expect("pulled");
        assert_eq!(git(dir, &["log", "--format=%s"]), "Theirs\nStart");
        repo.pull(false, &mut none).expect("nothing new");
        repo.pull(true, &mut none).expect("nothing new");
    }
    assert_eq!(git(dir, &["log", "-g", "--format=%gs", "-1", "main"]), "pull: Fast-forward");
    repo.undo_last().expect("undone");
    assert_eq!(git(dir, &["log", "--format=%s"]), "Start");
}

#[test]
fn a_merge_has_the_message_of_git() {
    let (_folder, repo) = world();
    let dir = repo.path();
    commit(dir, "c.txt", "Mine");
    let mine = git(dir, &["rev-parse", "HEAD"]);
    git(dir, &["pull", "-q", "--no-rebase", "--no-edit"]);
    let message = git(dir, &["log", "-1", "--format=%B"]);
    assert!(message.starts_with("Merge branch 'main' of "), "{message}");
    git(dir, &["reset", "-q", "--hard", &mine]);
    assert!(repo.pull_ff_only(&mut none).is_err());
    assert_eq!(git(dir, &["rev-parse", "HEAD"]), mine);
    repo.pull(false, &mut none).expect("pulled");
    assert_eq!(git(dir, &["log", "-1", "--format=%B"]), message);
    assert_eq!(git(dir, &["rev-list", "--count", "--merges", "HEAD"]), "1");
}

#[test]
fn rebasing_when_asked_or_set() {
    let (_folder, repo) = world();
    let dir = repo.path();
    commit(dir, "c.txt", "Mine");
    let mine = git(dir, &["rev-parse", "HEAD"]);
    repo.pull(true, &mut none).expect("pulled");
    assert_eq!(git(dir, &["log", "--format=%s"]), "Mine\nTheirs\nStart");
    for (key, value) in [("pull.rebase", "true"), ("branch.main.rebase", "true"), ("pull.rebase", "merges")] {
        git(dir, &["reset", "-q", "--hard", &mine]);
        git(dir, &["config", key, value]);
        repo.pull(false, &mut none).expect("pulled");
        assert_eq!(git(dir, &["log", "--format=%s"]), "Mine\nTheirs\nStart", "{key}");
        git(dir, &["config", "--unset", key]);
    }
}

#[test]
fn what_the_remote_dropped_does_not_come_back() {
    let (folder, repo) = world();
    let dir = repo.path();
    repo.pull(true, &mut none).expect("pulled");
    commit(dir, "c.txt", "Mine");
    let theirs = folder.path().join("theirs");
    git(&theirs, &["reset", "-q", "--hard", "HEAD~1"]);
    commit(&theirs, "d.txt", "Instead");
    git(&theirs, &["push", "-qf", "origin", "HEAD:main"]);
    repo.pull(true, &mut none).expect("pulled");
    assert_eq!(git(dir, &["log", "--format=%s"]), "Mine\nInstead\nStart");
}

#[test]
fn conflicts_and_nowhere_to_pull_from() {
    let (_folder, repo) = world();
    let dir = repo.path();
    commit(dir, "b.txt", "Mine");
    assert!(matches!(repo.pull(false, &mut none), Err(GitError::Conflict(_))));
    assert_eq!(repo.operation().expect("known"), Some(git::Operation::Merge));
    repo.abort_operation().expect("aborted");
    git(dir, &["switch", "-qc", "alone"]);
    let why = repo.pull(false, &mut none).expect_err("no upstream").to_string();
    assert!(why.contains("no tracking information"), "{why}");
}

#[test]
fn the_first_commits_of_an_empty_clone() {
    let (folder, _repo) = world();
    let dir = folder.path().join("empty");
    git(folder.path(), &["init", "-q", "-b", "main", "empty"]);
    git(&dir, &["remote", "add", "origin", "../remote"]);
    git(&dir, &["config", "branch.main.remote", "origin"]);
    git(&dir, &["config", "branch.main.merge", "refs/heads/main"]);
    fs::write(dir.join("a.txt"), "mine").expect("write");
    let repo = Repo::open(&dir).expect("open");
    assert!(repo.pull(false, &mut none).expect_err("in the way").to_string().contains("a.txt would be overwritten"));
    fs::remove_file(dir.join("a.txt")).expect("removed");
    repo.pull(false, &mut none).expect("pulled");
    assert_eq!(git(&dir, &["log", "--format=%s"]), "Theirs\nStart");
}

#[test]
fn the_settings_for_forwarding() {
    let (_folder, repo) = world();
    let dir = repo.path();
    let start = git(dir, &["rev-parse", "HEAD"]);
    git(dir, &["config", "merge.ff", "false"]);
    repo.pull(false, &mut none).expect("pulled");
    assert!(git(dir, &["log", "-1", "--format=%s"]).starts_with("Merge branch 'main' of "));
    git(dir, &["reset", "-q", "--hard", &start]);
    // What isn't committed is put aside and comes back, as with `git pull --rebase`.
    git(dir, &["config", "rebase.autoStash", "true"]);
    fs::write(dir.join("a.txt"), "changed").expect("write");
    repo.pull(true, &mut none).expect("pulled");
    assert_eq!(git(dir, &["log", "-1", "--format=%s"]), "Theirs");
    assert_eq!(git(dir, &["diff", "--name-only"]), "a.txt");
    git(dir, &["reset", "-q", "--hard", &start]);
    git(dir, &["config", "merge.ff", "only"]);
    git(dir, &["config", "pull.ff", "true"]);
    commit(dir, "c.txt", "Mine");
    repo.pull(false, &mut none).expect("merged");
}

#[test]
fn undo_puts_back_the_branches_that_moved_along() {
    let (_folder, repo) = world();
    let dir = repo.path();
    git(dir, &["config", "rebase.updateRefs", "true"]);
    commit(dir, "low.txt", "Low");
    git(dir, &["branch", "low"]);
    commit(dir, "top.txt", "Top");
    let before = git(dir, &["for-each-ref", "refs/heads"]);
    repo.pull(true, &mut none).expect("pulled");
    assert_eq!(git(dir, &["rev-parse", "low"]), git(dir, &["rev-parse", "main~1"]), "git moved it");
    repo.undo_last().expect("undone");
    assert_eq!(git(dir, &["for-each-ref", "refs/heads"]), before);
}
