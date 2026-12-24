//! Searching in a repository, with git itself.

use std::{fs, path::Path, process::Command};

use git::{FoundLine, Repo, Search};
use tempfile::TempDir;

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(["-c", "user.name=Test", "-c", "user.email=test@oxel.dev", "-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

fn write(dir: &Path, path: &str, content: impl AsRef<[u8]>) {
    let file = dir.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, content).unwrap();
}

fn repo() -> (TempDir, Repo) {
    let dir = TempDir::new().unwrap();
    let at = dir.path();
    git(at, &["init", "-q", "-b", "main"]);
    write(at, ".gitignore", "ignored.txt\n");
    write(at, "src/a.rs", "fn rocket() {\n    launch();\n}\n\nfn rockets() {}\n// Rocket\n");
    write(at, "docs/two words ü.md", "A rocket.\n");
    write(at, "logo.bin", b"rocket\0\x01");
    git(at, &["add", "."]);
    git(at, &["commit", "-qm", "One"]);
    git(at, &["checkout", "-qb", "side"]);
    write(at, "src/side.rs", "// rocket on the side\n");
    git(at, &["add", "."]);
    git(at, &["commit", "-qm", "Two"]);
    git(at, &["checkout", "-q", "main"]);
    write(at, "new.txt", "a new rocket\n");
    write(at, "ignored.txt", "an ignored rocket\n");
    write(at, "big.txt", "rocket\n".repeat(800_000));
    let repo = Repo::open(at).unwrap();
    (dir, repo)
}

fn look(repo: &Repo, search: Search) -> Vec<FoundLine> {
    let (mut lines, _stop) = repo.search(&search).unwrap();
    let mut found: Vec<_> = lines.by_ref().collect();
    assert!(lines.problem().is_none());
    found.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
    found
}

fn places(repo: &Repo, search: Search) -> Vec<String> {
    look(repo, search).iter().map(|l| format!("{}:{}", l.path, l.line)).collect()
}

fn text(text: &str) -> Search {
    Search { text: text.into(), ..Search::default() }
}

#[test]
fn the_files_on_disk_are_searched() {
    let (_dir, repo) = repo();
    let all = ["docs/two words ü.md:1", "new.txt:1", "src/a.rs:1", "src/a.rs:5", "src/a.rs:6"];
    assert_eq!(places(&repo, text("rocket")), all);
    assert_eq!(places(&repo, Search { case: true, ..text("Rocket") }), ["src/a.rs:6"]);
    assert_eq!(
        places(&repo, Search { words: true, paths: vec!["*.rs".into()], ..text("rocket") }),
        ["src/a.rs:1", "src/a.rs:6"]
    );
    assert_eq!(places(&repo, Search { without: vec!["*.rs".into()], ..text("rocket") }), all[..2]);
    assert_eq!(places(&repo, Search { regex: true, ..text(r"fn \w+s\(") }), ["src/a.rs:5"]);
    // Letters that mean something in a regular expression are only letters without it.
    assert_eq!(places(&repo, text("rocket()")), ["src/a.rs:1"]);
    assert!(places(&repo, text("nowhere")).is_empty());
}

#[test]
fn another_branch_is_searched_without_checking_it_out() {
    let (_dir, repo) = repo();
    let found = look(&repo, Search { rev: Some("side".into()), ..text("side") });
    assert_eq!(found.len(), 1);
    assert_eq!((&*found[0].path, &*found[0].text), ("src/side.rs", "// rocket on the side"));
    assert_eq!((found[0].hits.len(), found[0].hits.first()), (1, Some(&(17..21))));
    assert!(repo.search(&Search { rev: Some("--output=x".into()), ..text("side") }).is_err());
}

#[test]
fn lines_around_a_match_have_no_hits() {
    let (_dir, repo) = repo();
    let found = look(&repo, Search { context: 1, ..text("launch") });
    let hits: Vec<_> = found.iter().map(|l| (l.line, l.hits.len())).collect();
    assert_eq!(hits, [(1, 0), (2, 1), (3, 0)]);
}

#[test]
fn a_wrong_expression_is_explained() {
    let (_dir, repo) = repo();
    let (mut lines, _stop) = repo.search(&Search { regex: true, ..text("(") }).unwrap();
    assert!(lines.next().is_none());
    assert!(!lines.problem().unwrap().to_string().is_empty());
}

#[test]
fn a_search_can_be_stopped() {
    let (dir, repo) = repo();
    for i in 0..40 {
        write(dir.path(), &format!("many/{i}.txt"), "rocket\n".repeat(20_000));
    }
    let (mut lines, stop) = repo.search(&text("rocket")).unwrap();
    assert!(lines.next().is_some());
    drop(stop);
    assert!(lines.by_ref().count() < 800_000);
    assert!(lines.problem().is_none());
}
