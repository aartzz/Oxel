//! What a text file is like, so that saving it changes only what the user changed.

use std::time::Duration;

use github::models::PullFile;

/// The text without the carriage returns of Windows, and whether it had them. A file that mixes both
/// kinds of line ends stays as it is, or every line would change.
pub fn without_returns(text: &str) -> (String, bool) {
    let lines = text.matches('\n').count();
    let all = lines > 0 && text.matches("\r\n").count() == lines;
    (if all { text.replace("\r\n", "\n") } else { text.into() }, all)
}

pub fn with_returns(text: &str, returns: bool) -> String {
    if returns { text.replace("\r\n", "\n").replace('\n', "\r\n") } else { text.into() }
}

/// How the file indents its lines: how wide, and whether with tabs.
pub fn indentation(path: &str, text: &str) -> (usize, bool) {
    let (mut tabs, mut spaces) = (0, 0);
    // How often a line is indented this much more than the one before.
    let mut steps = [0_usize; 9];
    let mut before = 0;
    for line in text.lines().filter(|line| !line.trim().is_empty()).take(5000) {
        if line.starts_with('\t') {
            tabs += 1;
            continue;
        }
        let depth = line.len() - line.trim_start_matches(' ').len();
        spaces += usize::from(depth > 1);
        if let Some(step @ 2..=8) = depth.checked_sub(before) {
            steps[step] += 1;
        }
        before = depth;
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
    if tabs + spaces == 0 {
        return match ending {
            "go" => (8, true),
            _ if name.ends_with("Makefile") => (8, true),
            "rs" | "py" | "java" | "kt" | "swift" | "cs" | "c" | "h" | "cpp" | "php" => (4, false),
            _ => (2, false),
        };
    }
    if tabs > spaces {
        return (if ending == "go" { 8 } else { 4 }, true);
    }
    let usual = [2, 4, 8, 3].into_iter().max_by_key(|n| (steps[*n], 8 - n));
    (usual.filter(|n| steps[*n] > 0).unwrap_or(4), false)
}

/// The path as it will be saved, or why it can't be.
pub fn check_path(typed: &str) -> Result<String, &'static str> {
    let path = typed.trim();
    if path.is_empty() || path.ends_with('/') {
        return Err("Give the file a name.");
    }
    for part in path.split('/') {
        match part {
            "" => return Err("There is an empty folder name in this path."),
            "." | ".." => return Err("A path can't have . or .. in it."),
            _ if part.eq_ignore_ascii_case(".git") => return Err("Git keeps the name .git for itself."),
            _ if part.trim() != part => return Err("A name can't start or end with a space."),
            _ => {}
        }
    }
    if path.chars().any(char::is_control) {
        Err("This name has a character in it that can't be seen.")
    } else {
        Ok(path.into())
    }
}

pub fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

pub fn name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// A change as GitHub describes one, to show it like any other. `None` for a file that isn't there.
pub fn change(path: &str, was: Option<(&str, &str)>, now: Option<&str>) -> PullFile {
    let (before, after) = (was.map_or("", |(_, text)| text), now.unwrap_or_default());
    let mut set_up = similar::TextDiff::configure();
    // A rough answer for a file that changed all over, instead of a long wait.
    let diff = set_up.timeout(Duration::from_millis(500)).diff_lines(before, after);
    let count = |tag| diff.iter_all_changes().filter(|c| c.tag() == tag).count() as u64;
    let (additions, deletions) = (count(similar::ChangeTag::Insert), count(similar::ChangeTag::Delete));
    let patch = diff.unified_diff().context_radius(3).to_string();
    let moved = was.map(|(old, _)| old).filter(|old| *old != path && now.is_some());
    let status = match (was, now) {
        (None, _) => "added",
        (_, None) => "removed",
        _ if moved.is_some() => "renamed",
        _ => "modified",
    };
    PullFile {
        filename: path.into(),
        previous_filename: moved.map(String::from),
        status: status.into(),
        additions,
        deletions,
        changes: additions + deletions,
        patch: Some(patch.trim_end_matches('\n').into()).filter(|patch: &String| !patch.is_empty()),
        ..PullFile::default()
    }
}

/// The first of `ana-patch-1`, `ana-patch-2` and so on that isn't taken, as github.com names them.
pub fn free_branch(login: &str, taken: &[String]) -> String {
    let name = |n: usize| format!("{login}-patch-{n}");
    (1..=taken.len() + 1).map(name).find(|name| !taken.contains(name)).unwrap_or_else(|| name(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_ends_come_back() {
        assert_eq!(without_returns("a\r\nb\r\n"), ("a\nb\n".into(), true));
        assert_eq!(with_returns("a\nb\r\nc", true), "a\r\nb\r\nc");
        // Mixed ones stay as they are.
        assert_eq!(without_returns("a\r\nb\n"), ("a\r\nb\n".into(), false));
        assert_eq!(with_returns("a\r\nb\n", false), "a\r\nb\n");
        assert_eq!(without_returns("a"), ("a".into(), false));
    }

    #[test]
    fn indents_as_the_file_does() {
        assert_eq!(indentation("a.js", "a {\n  b {\n    c\n  }\n}\n"), (2, false));
        assert_eq!(indentation("a.js", "a {\n    b {\n        c\n    }\n}\n"), (4, false));
        assert_eq!(indentation("main.go", "func a() {\n\tb()\n}\n"), (8, true));
        assert_eq!(indentation("a.c", "a {\n\tb;\n}\n"), (4, true));
        // Nothing to go by.
        assert_eq!(indentation("Makefile", ""), (8, true));
        assert_eq!(indentation("a.rs", "use b;\n"), (4, false));
        assert_eq!(indentation("a.yml", ""), (2, false));
    }

    #[test]
    fn paths_that_git_takes() {
        assert_eq!(check_path(" docs/new/a.md "), Ok("docs/new/a.md".into()));
        for wrong in ["", "docs/", "/a", "a//b", "../a", ".git/config", "a/ b", "a\u{7}"] {
            assert!(check_path(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn describes_a_change_like_github() {
        let edited = change("a", Some(("a", "one\ntwo\n")), Some("one\n2\n"));
        assert_eq!((&*edited.status, edited.additions, edited.deletions), ("modified", 1, 1));
        assert!(edited.patch.unwrap().starts_with("@@ -1,2 +1,2 @@\n one\n-two\n+2"));
        let moved = change("b", Some(("a", "one\n")), Some("one\n"));
        assert_eq!((&*moved.status, moved.previous_filename.as_deref(), moved.patch), ("renamed", Some("a"), None));
        assert_eq!(change("a", None, Some("one\n")).status, "added");
        assert_eq!(change("a", Some(("a", "one\n")), None).status, "removed");
    }

    #[test]
    fn a_branch_nobody_has() {
        assert_eq!(free_branch("ana", &[]), "ana-patch-1");
        assert_eq!(free_branch("ana", &["main".into(), "ana-patch-1".into()]), "ana-patch-2");
    }
}
