//! Tags here and on a remote, and notes.

use git::{GitError, NewTag, Repo, Tag};
use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").current_dir(dir).args(args).output().expect("git runs");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// A clone with two commits, and its bare remote.
fn world() -> (TempDir, Repo) {
    let folder = TempDir::new().expect("a folder");
    let mine = folder.path().join("mine");
    fs::create_dir(&mine).expect("make it");
    git(folder.path(), &["init", "-q", "--bare", "-b", "main", "bare"]);
    git(&mine, &["init", "-qb", "main"]);
    for (key, value) in [("user.name", "Me"), ("user.email", "me@oxel.dev"), ("commit.gpgsign", "false")] {
        git(&mine, &["config", key, value]);
    }
    git(&mine, &["remote", "add", "origin", "../bare"]);
    git(&mine, &["commit", "-q", "--allow-empty", "-m", "One"]);
    git(&mine, &["commit", "-q", "--allow-empty", "-m", "Two"]);
    let repo = Repo::open(&mine).expect("open");
    (folder, repo)
}

fn make(repo: &Repo, name: &str, message: Option<&str>) -> Tag {
    let tag = NewTag { name: name.into(), at: "HEAD~1".into(), message: message.map(Into::into), signed: false };
    repo.new_tag(&tag).expect("made");
    repo.tags().expect("listed").into_iter().find(|t| t.name == name).expect("there")
}

fn refused<T: std::fmt::Debug>(result: git::Result<T>) -> String {
    match result.expect_err("refused") {
        GitError::InvalidInput(why) | GitError::UndoBlocked(why) => why,
        other => panic!("{other:?}"),
    }
}

fn on_remote(folder: &TempDir) -> String {
    git(&folder.path().join("bare"), &["for-each-ref", "--format=%(refname) %(objectname)"])
}

#[test]
fn names_and_messages() {
    let (_folder, repo) = world();
    git(repo.path(), &["config", "tag.gpgSign", "true"]);
    let light = make(&repo, "light", None);
    assert_eq!((light.message, light.signed), (None, false));
    assert_eq!(light.oid, light.object);
    let full = make(&repo, "v1", Some("First\n\n# not a comment\n"));
    assert_eq!(full.message.as_deref(), Some("First\n\n# not a comment"));
    assert_ne!(full.oid, full.object);
    let again = NewTag { name: "v1".into(), at: "HEAD".into(), ..NewTag::default() };
    assert!(refused(repo.new_tag(&again)).contains("already"));
    let odd = NewTag { name: "a..b".into(), at: "HEAD".into(), ..NewTag::default() };
    assert!(refused(repo.new_tag(&odd)).contains("doesn't take"));
    let empty = NewTag { name: "s".into(), at: "HEAD".into(), message: Some(" ".into()), signed: true };
    assert!(refused(repo.new_tag(&empty)).contains("needs a message"));
}

#[test]
fn a_signed_one() {
    let (folder, repo) = world();
    let key = folder.path().join("key");
    let made = Command::new("ssh-keygen").args(["-q", "-t", "ed25519", "-N", "", "-f"]).arg(&key).status();
    assert!(made.expect("ssh-keygen runs").success());
    git(repo.path(), &["config", "gpg.format", "ssh"]);
    git(repo.path(), &["config", "user.signingKey", &key.display().to_string()]);
    let tag = NewTag { name: "v1".into(), at: "HEAD".into(), message: Some("Signed".into()), signed: true };
    repo.new_tag(&tag).expect("made");
    let tag = &repo.tags().expect("listed")[0];
    assert!(tag.signed);
    assert_eq!(tag.message.as_deref(), Some("Signed"));
}

#[test]
fn one_push_with_one_tag() {
    let (folder, repo) = world();
    git(repo.path(), &["config", "push.followTags", "true"]);
    let (v1, _other) = (make(&repo, "v1", Some("First")), make(&repo, "v2", Some("Second")));
    repo.push_tag("origin", "v1").expect("pushed");
    assert_eq!(on_remote(&folder), format!("refs/tags/v1 {}", v1.object));
    let there = repo.remote_tags("origin").expect("asked");
    assert_eq!((there.len(), there[0].name.as_str(), &there[0].object), (1, "v1", &v1.object));
    assert!(refused(repo.push_tag("origin", "v*")).contains("doesn't take"));
    // Another one with the same name stays as it is.
    repo.remove_tag(&v1).expect("removed");
    make(&repo, "v1", Some("Not the first"));
    assert!(refused(repo.push_tag("origin", "v1")).contains("another tag v1"));
    assert_eq!(on_remote(&folder), format!("refs/tags/v1 {}", v1.object));
}

#[test]
fn deleting_on_the_remote_only_what_was_seen() {
    let (folder, repo) = world();
    git(repo.path(), &["branch", "v1"]);
    git(repo.path(), &["push", "-q", "origin", "refs/heads/v1"]);
    make(&repo, "v1", Some("First"));
    repo.push_tag("origin", "v1").expect("pushed");
    let seen = repo.remote_tags("origin").expect("asked").remove(0);
    let bare = folder.path().join("bare");
    git(&bare, &["update-ref", "refs/tags/v1", "refs/heads/v1"]);
    assert!(refused(repo.delete_remote_tag("origin", &seen)).contains("changed meanwhile"));
    let now = repo.remote_tags("origin").expect("asked").remove(0);
    repo.delete_remote_tag("origin", &now).expect("deleted");
    // The branch with the same name is still there, and so is the tag here.
    assert!(on_remote(&folder).starts_with("refs/heads/v1 "));
    assert_eq!(on_remote(&folder).lines().count(), 1);
    assert_eq!(repo.tags().expect("listed").len(), 1);
    assert!(refused(repo.delete_remote_tag("origin", &now)).contains("gone"));
}

#[test]
fn a_deleted_one_comes_back() {
    let (_folder, repo) = world();
    let tag = make(&repo, "v1", Some("First"));
    repo.remove_tag(&tag).expect("removed");
    assert!(repo.tags().expect("listed").is_empty());
    repo.restore_tag(&tag).expect("back");
    assert_eq!(repo.tags().expect("listed"), std::slice::from_ref(&tag));
    assert!(refused(repo.restore_tag(&tag)).contains("new tag v1"));
}

#[test]
fn notes_of_every_list() {
    let (_folder, repo) = world();
    let dir = repo.path();
    assert!(repo.notes("HEAD").expect("read").is_empty());
    git(dir, &["notes", "add", "-m", "Tested by hand", "HEAD"]);
    git(dir, &["notes", "--ref=review", "add", "-m", "Looks good", "HEAD"]);
    let notes = repo.notes("HEAD").expect("read");
    let notes: Vec<_> = notes.iter().map(|n| (n.list.as_str(), n.text.as_str())).collect();
    assert_eq!(notes, [("commits", "Tested by hand"), ("review", "Looks good")]);
    assert!(repo.notes("HEAD~1").expect("read").is_empty());
}
