//! Publishing a folder and copying a repository, with bare repositories as the servers.

use std::{fs, path::Path, process::Command};

use git::{CommitOptions, PushOptions, Repo, look_at_folder};
use tempfile::TempDir;

fn git(dir: &Path, args: &[&str]) -> String {
    let mut git = Command::new("git");
    git.current_dir(dir).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
    let who = ["-c", "user.name=Test", "-c", "user.email=test@oxel.dev"];
    let out = git.args(who).args(args).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn server() -> TempDir {
    let dir = TempDir::new().unwrap();
    git(dir.path(), &["init", "-q", "--bare", "-b", "main"]);
    dir
}

#[test]
fn a_folder_without_git_is_published() {
    let (folder, scratch, server) = (TempDir::new().unwrap(), TempDir::new().unwrap(), server());
    let at = folder.path();
    fs::create_dir_all(at.join("src")).unwrap();
    fs::create_dir_all(at.join("target")).unwrap();
    for (path, text) in [
        ("src/main.rs", "fn main() {}\n"),
        (".env", "KEY=1"),
        ("target/a.o", "x"),
        (".gitignore", "/target"),
        ("a b.txt", ""),
    ] {
        fs::write(at.join(path), text).unwrap();
    }

    let first = look_at_folder(at, scratch.path()).unwrap();
    let names: Vec<_> = first.files.iter().map(|(path, _)| &**path).collect();
    assert_eq!(names, [".env", ".gitignore", "a b.txt", "src/main.rs"]);
    assert_eq!((first.size(), first.big().count()), (5 + 7 + 13, 0));
    assert_eq!(first.secret().map(|(path, _)| &**path).collect::<Vec<_>>(), [".env"]);
    assert!(!at.join(".git").exists(), "looking leaves the folder as it is");
    assert_eq!(fs::read_dir(scratch.path()).unwrap().count(), 0);

    let repo = Repo::init(at).unwrap();
    for (key, value) in [("user.name", "Test"), ("user.email", "test@oxel.dev"), ("commit.gpgsign", "false")] {
        git(at, &["config", key, value]);
    }
    repo.leave_out(&[".env".into(), "a b.txt".into()]).unwrap();
    assert_eq!(repo.first_commit().unwrap().files.len(), 2, "what is left out isn't in the way later either");
    repo.stage_all().unwrap();
    repo.commit(&CommitOptions { message: "First commit".into(), amend: false, all: false, sign: Some(false) })
        .unwrap();
    repo.add_remote("origin", server.path().to_str().unwrap()).unwrap();
    let push =
        PushOptions { remote: "origin".into(), branch: "main".into(), set_upstream: true, force_with_lease: false };
    repo.push(&push, &mut |_| {}).unwrap();

    assert_eq!(git(server.path(), &["ls-tree", "-r", "--name-only", "main"]), ".gitignore\nsrc/main.rs");
    assert_eq!(git(at, &["status", "--porcelain", "--branch"]), "## main...origin/main");
}

#[test]
fn a_repository_is_copied_with_its_branches_and_tags() {
    let (work, from, to, scratch) = (TempDir::new().unwrap(), server(), server(), TempDir::new().unwrap());
    let at = work.path();
    git(at, &["init", "-q", "-b", "trunk"]);
    git(at, &["commit", "-q", "--allow-empty", "-m", "one"]);
    git(at, &["tag", "v1"]);
    git(at, &["branch", "a/first"]);
    let old = from.path().to_str().unwrap();
    git(at, &["push", "-q", old, "trunk", "a/first", "v1", "trunk:refs/pull/1/head"]);
    git(from.path(), &["symbolic-ref", "HEAD", "refs/heads/trunk"]);

    let copy = Repo::copy_from(old, &scratch.path().join("copy"), &mut |_| {}).unwrap();
    copy.push_all(to.path().to_str().unwrap(), &mut |_| {}).unwrap();
    let refs = git(to.path(), &["for-each-ref", "--format=%(refname)"]);
    assert_eq!(refs, "refs/heads/a/first\nrefs/heads/trunk\nrefs/tags/v1");
}

#[test]
fn an_empty_repository_is_not_copied() {
    let (from, to, scratch) = (server(), server(), TempDir::new().unwrap());
    let copy = Repo::copy_from(from.path().to_str().unwrap(), &scratch.path().join("copy"), &mut |_| {}).unwrap();
    assert!(copy.push_all(to.path().to_str().unwrap(), &mut |_| {}).is_err());
}
