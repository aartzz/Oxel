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

/// A commit on `parent` with the files of "Has it".
fn has_it_on(dir: &Path, parent: &str) -> String {
    git(dir, &["commit-tree", "HEAD~2^{tree}", "-p", parent, "-m", "Theirs"])
}

/// `run` is refused, and nothing has moved.
fn stays<T: std::fmt::Debug>(repo: &Repo, mine: &str, what: &str, run: impl FnOnce() -> git::Result<T>) {
    let dir = repo.path();
    let state = || (git(dir, &["for-each-ref", "refs/heads"]), git(dir, &["symbolic-ref", "HEAD"]));
    let before = state();
    refused(run(), mine);
    assert_eq!(state(), before, "{what}: {mine}");
    assert_eq!(git(dir, &["status", "--porcelain"]), "", "{what}: {mine}");
    assert_eq!(repo.operation().expect("known"), None, "{what}: {mine}");
    assert_eq!(fs::read_to_string(dir.join(mine)).expect("there"), "mine\n", "{what}: {mine}");
}

#[test]
fn switching() {
    for (_folder, repo, mine) in worlds() {
        let dir = repo.path();
        git(dir, &["branch", "old", "HEAD~2"]);
        let old = git(dir, &["rev-parse", "old"]);
        git(dir, &["update-ref", "refs/remotes/origin/far", "old"]);
        stays(&repo, mine, "a branch", || repo.switch("old"));
        stays(&repo, mine, "a remote's", || repo.switch("far"));
        stays(&repo, mine, "a commit", || repo.switch_detached(&old));
        stays(&repo, mine, "a new branch", || repo.create_branch("new", Some("old"), true));
        stays(&repo, mine, "a new one from a remote", || repo.switch_to_remote("origin", "far"));
        // The local branch hasn't the file yet, and would be brought up to date after switching.
        git(dir, &["branch", "far", "HEAD~3"]);
        stays(&repo, mine, "one behind its remote", || repo.switch_to_remote("origin", "far"));
        stays(&repo, mine, "a hard reset", || repo.reset(&old, git::ResetMode::Hard));
        repo.create_branch("same", None, true).expect("nothing is written");
        repo.switch("main").expect("back");
    }
}

#[test]
fn merging_and_picking() {
    for (_folder, repo, mine) in worlds() {
        let dir = repo.path();
        let theirs = has_it_on(dir, "HEAD~3");
        let (last, takes_out, has_it) =
            (git(dir, &["rev-parse", "HEAD"]), git(dir, &["rev-parse", "HEAD~1"]), git(dir, &["rev-parse", "HEAD~2"]));
        stays(&repo, mine, "merge", || repo.merge(&theirs, false));
        stays(&repo, mine, "fast-forward", || repo.merge(&has_it_on(dir, "HEAD"), false));
        stays(&repo, mine, "rebase", || repo.rebase(&theirs));
        stays(&repo, mine, "cherry-pick", || repo.cherry_pick(&[&has_it]));
        stays(&repo, mine, "several", || repo.cherry_pick(&[&last, &has_it]));
        stays(&repo, mine, "revert", || repo.revert(&takes_out));
    }
}

#[test]
fn a_merge_that_leaves_the_file_out_is_none_of_our_business() {
    for (_folder, repo, mine) in worlds() {
        let dir = repo.path();
        // Theirs still has the file, unchanged since, and it was taken out here: it stays out.
        let index = dir.join(".git/other");
        let run = |args: &[&str]| {
            let out =
                Command::new("git").current_dir(dir).env("GIT_INDEX_FILE", &index).args(args).output().expect("runs");
            assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        };
        run(&["read-tree", "HEAD~2"]);
        let blob = git(dir, &["rev-parse", "HEAD:.gitignore"]);
        run(&["update-index", "--add", "--cacheinfo", &format!("100644,{blob},new.txt")]);
        let tree = run(&["write-tree"]);
        let theirs = git(dir, &["commit-tree", &tree, "-p", "HEAD~2", "-m", "Something else"]);
        repo.merge(&theirs, false).expect("merged");
        assert!(dir.join("new.txt").exists());
        assert_eq!(fs::read_to_string(dir.join(mine)).expect("there"), "mine\n");
    }
}

#[test]
fn a_folder_that_was_renamed_here() {
    let (_folder, repo) = world("other", "new/mine");
    let dir = repo.path();
    git(dir, &["switch", "-qc", "theirs"]);
    write(dir, "old/one", "one\n");
    write(dir, "old/two", "two\n");
    git(dir, &["add", "old"]);
    git(dir, &["commit", "-qm", "A folder"]);
    git(dir, &["branch", "-f", "main"]);
    write(dir, "old/mine", "theirs\n");
    git(dir, &["add", "old"]);
    git(dir, &["commit", "-qm", "One more"]);
    git(dir, &["switch", "-q", "main"]);
    git(dir, &["mv", "old/one", "new/one"]);
    git(dir, &["mv", "old/two", "new/two"]);
    git(dir, &["commit", "-qm", "Renamed"]);
    // Git puts their new file into the renamed folder.
    stays(&repo, "new/mine", "merge", || repo.merge("theirs", false));
    stays(&repo, "new/mine", "cherry-pick", || repo.cherry_pick(&["theirs"]));
}

#[test]
fn a_stash() {
    for (_folder, repo, mine) in worlds() {
        let dir = repo.path();
        let index = git(dir, &["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "index on main"]);
        let stash = git(dir, &["commit-tree", "HEAD~2^{tree}", "-p", "HEAD", "-p", &index, "-m", "On main: it"]);
        git(dir, &["stash", "store", "-m", "it", &stash]);
        let file = repo.stash_files_in(&stash).expect("listed").into_iter().find(|f| f.kind == git::Kind::Added);
        let file = file.expect("has it").path;
        stays(&repo, mine, "apply", || repo.stash_apply(&stash, false));
        stays(&repo, mine, "one file", || repo.stash_apply_files(&stash, &[&file]));
        stays(&repo, mine, "a branch of it", || repo.stash_branch(&stash, "new"));
        assert_eq!(repo.stashes().expect("listed").len(), 1);
        repo.stash_apply_files(&stash, &["a.txt"]).expect("this one is free");
    }
}

#[test]
fn pulling() {
    for (_folder, repo, mine) in worlds() {
        let dir = repo.path();
        let remote = TempDir::new().expect("a folder");
        git(remote.path(), &["init", "-q", "--bare", "-b", "main"]);
        git(dir, &["remote", "add", "origin", &remote.path().display().to_string()]);
        git(dir, &["push", "-qu", "origin", "main"]);
        let progress = &mut |_: git::Progress| {};
        for parent in ["HEAD", "HEAD~3"] {
            git(dir, &["push", "-qf", "origin", &format!("{}:main", has_it_on(dir, parent))]);
            git(dir, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
            stays(&repo, mine, "merge", || repo.pull(false, progress));
            stays(&repo, mine, "rebase", || repo.pull(true, progress));
            stays(&repo, mine, "only forward", || repo.pull_ff_only(progress));
        }
    }
}

#[test]
fn a_submodule_that_comes_back() {
    let (_folder, repo) = world("other", "ignored");
    let dir = repo.path();
    let head = git(dir, &["rev-parse", "HEAD"]);
    git(dir, &["switch", "-qc", "with"]);
    git(dir, &["update-index", "--add", "--cacheinfo", &format!("160000,{head},sub")]);
    git(dir, &["commit", "-qm", "A submodule"]);
    // Git leaves its folder there when it switches away.
    write(dir, "sub/file", "of the submodule");
    git(&dir.join("sub"), &["init", "-q"]);
    repo.switch("main").expect("away");
    assert!(dir.join("sub/file").exists());
    repo.switch("with").expect("and back");
}

#[test]
fn a_submodule_that_becomes_a_file() {
    let (_folder, repo) = world("other", "ignored");
    let dir = repo.path();
    let head = git(dir, &["rev-parse", "HEAD"]);
    write(dir, "sub", "a file");
    git(dir, &["add", "sub"]);
    git(dir, &["commit", "-qm", "A file"]);
    git(dir, &["switch", "-qc", "with", "HEAD~1"]);
    git(dir, &["update-index", "--add", "--cacheinfo", &format!("160000,{head},sub")]);
    git(dir, &["commit", "-qm", "A submodule"]);
    write(dir, "sub/mine", "mine");
    refused(repo.switch("main"), "sub/mine");
    refused(repo.reset("main", git::ResetMode::Hard), "sub/mine");
    assert_eq!(fs::read_to_string(dir.join("sub/mine")).expect("there"), "mine");
}

#[test]
fn a_file_that_was_only_taken_out_of_the_index() {
    let (_folder, repo) = world("other", "ignored");
    let dir = repo.path();
    fs::write(dir.join(".git/info/exclude"), "a.txt\n").expect("write");
    git(dir, &["rm", "-q", "--cached", "a.txt"]);
    write(dir, "a.txt", "mine");
    refused(repo.reset("HEAD", git::ResetMode::Hard), "a.txt");
    assert_eq!(fs::read_to_string(dir.join("a.txt")).expect("there"), "mine");
}
