//! Comparing branches, tags, commits, stashes, and the working copy.

use git::{CommitOptions, Compared, GitError, Repo};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::TempDir;

struct World {
    _dir: TempDir,
    work: PathBuf,
    repo: Repo,
}

#[track_caller]
fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").current_dir(dir).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim_end().to_owned()
}

impl World {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let work = dir.path().join("work");
        fs::create_dir(&work).unwrap();
        git(&work, &["init", "-q", "-b", "main"]);
        for (key, value) in [("user.name", "Mona"), ("user.email", "mona@example.com"), ("commit.gpgsign", "false")] {
            git(&work, &["config", key, value]);
        }
        let repo = Repo::open(&work).unwrap();
        Self { _dir: dir, work, repo }
    }

    fn write(&self, file: &str, text: &str) {
        fs::write(self.work.join(file), text).unwrap();
    }

    fn git(&self, args: &[&str]) -> String {
        git(&self.work, args)
    }

    fn commit(&self, file: &str, text: &str, message: &str) -> String {
        self.write(file, text);
        self.git(&["add", file]);
        self.repo.commit(&CommitOptions { message: message.into(), amend: false, sign: None, all: false }).unwrap()
    }
}

fn paths(changes: Vec<(git::FileChange, String)>) -> Vec<String> {
    let mut out: Vec<String> = changes.into_iter().map(|(fc, _)| fc.path).collect();
    out.sort();
    out
}

#[test]
fn branch_against_branch_with_and_without_since_split() {
    let w = World::new();
    w.commit("base", "base\n", "base");
    w.git(&["switch", "-q", "-c", "topic"]);
    w.commit("topic_file", "topic\n", "topic change");
    w.git(&["switch", "-q", "main"]);
    w.commit("main_file", "main\n", "main change");

    let from = Compared::Commit("refs/heads/main".into());
    let to = Compared::Commit("refs/heads/topic".into());

    // Direct diff includes what main added (removed when going main -> topic) and what topic added.
    let direct = w.repo.compare(&from, &to, false).unwrap();
    assert_eq!(paths(direct), vec!["main_file", "topic_file"]);

    // since_split diffs from the merge-base, showing only what is new in topic.
    let split = w.repo.compare(&from, &to, true).unwrap();
    assert_eq!(paths(split), vec!["topic_file"]);
}

#[test]
fn tag_comparison() {
    let w = World::new();
    w.commit("a", "v1\n", "first");
    w.git(&["tag", "v1.0"]);
    w.commit("b", "v2\n", "second");

    let changes = w
        .repo
        .compare(&Compared::Commit("refs/tags/v1.0".into()), &Compared::Commit("refs/heads/main".into()), false)
        .unwrap();
    assert_eq!(paths(changes), vec!["b"]);
}

#[test]
fn working_copy_includes_staged_and_untracked_without_changing_status() {
    let w = World::new();
    w.commit("a", "one\n", "first");

    w.write("a", "staged\n");
    w.git(&["add", "a"]);
    w.write("untracked.txt", "hello\n");

    let before = w.git(&["status", "--porcelain"]);
    let changes = w.repo.compare(&Compared::Commit("refs/heads/main".into()), &Compared::Files, false).unwrap();
    let after = w.git(&["status", "--porcelain"]);

    assert_eq!(paths(changes), vec!["a", "untracked.txt"]);
    assert_eq!(before, after);
}

#[test]
fn stash_with_untracked_files() {
    let w = World::new();
    w.commit("a", "one\n", "first");

    w.write("a", "edited\n");
    w.write("extra.txt", "untracked\n");
    w.repo.stash(Some("wip with untracked"), true).unwrap();

    let stashes = w.repo.stashes().unwrap();
    assert_eq!(stashes.len(), 1);
    let changes = w
        .repo
        .compare(&Compared::Commit("refs/heads/main".into()), &Compared::Stash(stashes[0].oid.clone()), false)
        .unwrap();
    assert_eq!(paths(changes), vec!["a", "extra.txt"]);
}

#[test]
fn unrelated_histories_errors_with_since_split() {
    let w = World::new();
    w.commit("a", "one\n", "main");
    w.git(&["switch", "-q", "--orphan", "other"]);
    w.commit("b", "two\n", "orphan");

    let err = w
        .repo
        .compare(&Compared::Commit("refs/heads/main".into()), &Compared::Commit("refs/heads/other".into()), true)
        .unwrap_err();
    assert!(matches!(err, GitError::InvalidInput(_)), "{err:?}");
}

#[test]
fn name_starting_with_dash_is_rejected() {
    let w = World::new();
    w.commit("a", "one\n", "first");

    let err = w
        .repo
        .compare(&Compared::Commit("--bad".into()), &Compared::Commit("refs/heads/main".into()), false)
        .unwrap_err();
    assert!(matches!(err, GitError::InvalidInput(_)), "{err:?}");

    let err =
        w.repo.compare(&Compared::Commit("refs/heads/main".into()), &Compared::Commit("-x".into()), true).unwrap_err();
    assert!(matches!(err, GitError::InvalidInput(_)), "{err:?}");
}
