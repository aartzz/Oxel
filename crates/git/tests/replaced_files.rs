//! Files that git ignores are in no commit and no snapshot. Nothing that moves the clone may replace them.

use git::{GitError, RebaseAction, Repo};
use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").current_dir(dir).args(args).output().expect("git runs");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim_end().to_owned()
}

fn write(dir: &Path, file: &str, text: &str) {
    let path = dir.join(file);
    fs::create_dir_all(path.parent().expect("a folder")).expect("made");
    fs::write(path, text).expect("write");
}

/// Oldest first: "Start", "Has it" with `file`, "Takes it out" without it, "Last". `mine` is ignored and on disk.
fn world(file: &str, mine: &str) -> (TempDir, Repo) {
    let folder = TempDir::new().expect("a folder");
    let dir = folder.path();
    git(dir, &["init", "-qb", "main"]);
    for (key, value) in [("user.name", "Me"), ("user.email", "me@oxel.dev"), ("commit.gpgsign", "false")] {
        git(dir, &["config", key, value]);
    }
    let commit = |message: &str| {
        write(dir, "a.txt", message);
        git(dir, &["add", "-A"]);
        git(dir, &["commit", "-qm", message]);
    };
    commit("Start");
    write(dir, file, "a commit's\n");
    commit("Has it");
    git(dir, &["rm", "-q", file]);
    write(dir, ".gitignore", &format!("{mine}\n"));
    commit("Takes it out");
    commit("Last");
    write(dir, mine, "mine\n");
    assert_eq!(git(dir, &["status", "--porcelain"]), "");
    let repo = Repo::open(dir).expect("open");
    (folder, repo)
}

/// A folder where a commit has a file, a file where it has a folder, and another spelling of the same name.
fn worlds() -> Vec<(TempDir, Repo, &'static str)> {
    let mut all = Vec::new();
    for (file, mine) in [("foo", "foo/deep/bar"), ("foo/bar", "foo"), ("Foo", "foo"), ("foo", "foo")] {
        let (folder, repo) = world(file, mine);
        // On a disk that tells them apart, both have their place.
        if file == "Foo" && !folder.path().join("FOO").exists() {
            continue;
        }
        all.push((folder, repo, mine));
    }
    all
}

fn refused<T: std::fmt::Debug>(result: git::Result<T>, mine: &str) {
    match result.expect_err(mine) {
        GitError::InvalidInput(why) | GitError::UndoBlocked(why) => {
            assert!(why.to_lowercase().contains(mine) && why.contains("overwritten"), "{mine}: {why}");
        }
        other => panic!("{mine}: {other:?}"),
    }
}

#[test]
fn going_back_and_undo() {
    for (_folder, repo, mine) in worlds() {
        let dir = repo.path();
        let (now, has_it) = (git(dir, &["rev-parse", "HEAD"]), git(dir, &["rev-parse", "HEAD~2"]));
        refused(repo.go_back("main", &now, &has_it), mine);
        // Undo of a move that left the commit with the file.
        fs::rename(dir.join(mine), dir.join(".git/aside")).expect("aside");
        let _ = fs::remove_dir_all(dir.join("foo"));
        repo.go_back("main", &now, &has_it).expect("went back");
        repo.go_back("main", &has_it, &now).expect("and forth");
        fs::create_dir_all(dir.join(mine).parent().expect("a folder")).expect("made");
        fs::rename(dir.join(".git/aside"), dir.join(mine)).expect("back");
        refused(repo.undo_last(), mine);
        assert_eq!(fs::read_to_string(dir.join(mine)).expect("there"), "mine\n");
    }
}

#[test]
fn a_bisect_on_its_way_and_at_its_end() {
    for (_folder, repo, mine) in worlds() {
        let dir = repo.path();
        refused(repo.bisect_start("HEAD", "HEAD~3"), mine);
        assert_eq!(repo.operation().expect("known"), None);
        // It began where the file is, and the ignored one came during the bisect.
        fs::rename(dir.join(mine), dir.join(".git/aside")).expect("aside");
        let _ = fs::remove_dir_all(dir.join("foo"));
        git(dir, &["switch", "-qc", "old", "HEAD~2"]);
        repo.bisect_start("main", "main~3").expect("started");
        git(dir, &["checkout", "-q", "main"]);
        git(dir, &["checkout", "-q", "--detach"]);
        fs::create_dir_all(dir.join(mine).parent().expect("a folder")).expect("made");
        fs::rename(dir.join(".git/aside"), dir.join(mine)).expect("back");
        refused(repo.bisect_end(), mine);
        assert_eq!(fs::read_to_string(dir.join(mine)).expect("there"), "mine\n");
    }
}

#[test]
fn rewriting_commits() {
    for (_folder, repo, mine) in worlds() {
        let dir = repo.path();
        let before = git(dir, &["rev-parse", "HEAD"]);
        // Starts from the commit that has it, which is no commit of the range.
        for onto in ["HEAD~2", "HEAD~3"] {
            let mut steps = repo.rebase_plan(onto).expect("planned");
            steps[0].action = RebaseAction::Reword("Other words".into());
            refused(repo.run_rebase(onto, &steps), mine);
        }
        write(dir, "a.txt", "staged");
        git(dir, &["add", "a.txt"]);
        refused(repo.add_to_commit("HEAD~1"), mine);
        assert_eq!(git(dir, &["rev-parse", "HEAD"]), before);
        assert_eq!(git(dir, &["status", "--porcelain"]), "M  a.txt");
        assert_eq!(fs::read_to_string(dir.join(mine)).expect("there"), "mine\n");
    }
}

#[test]
fn a_patch() {
    for (_folder, repo, mine) in worlds() {
        let has_it = git(repo.path(), &["rev-parse", "HEAD~2"]);
        let patch = repo.read_patch(&repo.patch_of_commits(&[&has_it]).expect("made")).expect("read");
        refused(repo.apply_as_commits(&patch), mine);
        refused(repo.apply_as_changes(&patch), mine);
        assert_eq!(fs::read_to_string(repo.path().join(mine)).expect("there"), "mine\n");
    }
}

#[test]
fn a_tracked_file_that_changes_its_case_is_not_in_the_way() {
    let (_folder, repo) = world("other", "ignored");
    let dir = repo.path();
    let before = git(dir, &["rev-parse", "HEAD"]);
    git(dir, &["mv", "a.txt", "A.txt"]);
    git(dir, &["commit", "-qm", "Louder"]);
    repo.go_back("main", &git(dir, &["rev-parse", "HEAD"]), &before).expect("went back");
    assert_eq!(git(dir, &["ls-files", "a.txt"]), "a.txt");
}
