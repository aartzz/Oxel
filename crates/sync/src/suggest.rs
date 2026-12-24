//! Changes that a review comment suggests, in a block of code marked `suggestion`.

use base64::{Engine as _, prelude::BASE64_STANDARD};
use github::http::{ApiError, Client};
use serde_json::{Value, json};

use crate::Suggestion;

/// The text of each suggestion in a comment, in order. None is `None` if the lines should go.
pub fn suggestions(comment: &str) -> Vec<Option<String>> {
    let mut found = vec![];
    let mut lines = comment.lines();
    while let Some(line) = lines.next() {
        let Some((mark, count, info)) = fence(line) else { continue };
        let closes = |line: &str| fence(line).is_some_and(|(m, n, info)| m == mark && n >= count && info.is_empty());
        let inside: Vec<&str> = lines.by_ref().take_while(|line| !closes(line)).collect();
        if info.split_whitespace().next() == Some("suggestion") {
            found.push((!inside.is_empty()).then(|| inside.join("\n")));
        }
    }
    found
}

/// What marks the start or end of a block of code: which character, how many, and what follows.
fn fence(line: &str) -> Option<(char, usize, &str)> {
    let text = line.trim_start_matches(' ');
    let mark = text.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let rest = text.trim_start_matches(mark);
    let count = text.len() - rest.len();
    let valid = line.len() - text.len() < 4 && count >= 3 && !(mark == '`' && rest.contains('`'));
    valid.then(|| (mark, count, rest.trim()))
}

/// Puts `new` in place of the lines `from` to `to`, counted from 1. `None` if the file is shorter.
pub fn replace_lines(file: &str, from: u32, to: u32, new: Option<&str>) -> Option<String> {
    let lines: Vec<&str> = file.split_inclusive('\n').collect();
    let (from, to) = (from.checked_sub(1)? as usize, to as usize);
    let old = lines.get(from..to).filter(|old| !old.is_empty())?;
    let ending = if old[0].ends_with("\r\n") || lines[0].ends_with("\r\n") { "\r\n" } else { "\n" };
    let mut out = lines[..from].concat();
    if let Some(new) = new {
        // Not `lines()`: it would drop an empty line at the end.
        let new: Vec<&str> = new.split('\n').map(|line| line.trim_end_matches('\r')).collect();
        out.push_str(&new.join(ending));
        if old[old.len() - 1].ends_with('\n') {
            out.push_str(ending);
        }
    }
    out.extend(lines[to..].iter().copied());
    Some(out)
}

/// The commit that makes all these changes. Refuses if one of them is about something else by now.
pub(crate) fn commit_input(client: &Client, items: &[Suggestion], head: &str) -> Result<Value, ApiError> {
    let first = items.first().ok_or_else(|| refuse("there is nothing to commit"))?;
    let mut paths: Vec<&str> = items.iter().map(|item| item.path.as_str()).collect();
    paths.sort_unstable();
    paths.dedup();
    let mut additions = vec![];
    for path in paths {
        let address = format!("/repos/{}/contents/{}", first.repo, crate::code::encode_path(path));
        let read = |commit: &str| client.get::<Value>(&format!("{address}?ref={commit}"));
        let file = read(head)?;
        let here: Vec<&Suggestion> = items.iter().filter(|item| item.path == path).collect();
        let mut commits: Vec<&str> = here.iter().map(|item| item.commit.as_str()).filter(|c| *c != head).collect();
        commits.sort_unstable();
        commits.dedup();
        for commit in commits {
            if read(commit)?["sha"] != file["sha"] {
                return Err(refuse(&format!("{path} changed since these suggestions were made")));
            }
        }
        let text = text_of(&file).ok_or_else(|| refuse("this file can't be edited here"))?;
        let new = replace_all(&text, &here).map_err(refuse)?;
        additions.push(json!({ "path": path, "contents": BASE64_STANDARD.encode(new) }));
    }
    // Everybody who suggested something gets the credit.
    let mut credits: Vec<&str> = items
        .iter()
        .flat_map(|item| item.message.lines().filter(|line| line.starts_with("Co-authored-by: ")))
        .collect();
    credits.sort_unstable();
    credits.dedup();
    let (headline, body) = match items {
        [one] => one.message.split_once("\n\n").unwrap_or((&one.message, "")),
        _ => ("Apply suggestions from code review", &*credits.join("\n")),
    };
    Ok(json!({
        "branch": { "repositoryNameWithOwner": first.repo, "branchName": first.branch },
        "message": { "headline": headline, "body": body },
        "expectedHeadOid": head,
        "fileChanges": { "additions": additions },
    }))
}

pub(crate) fn refuse(message: &str) -> ApiError {
    ApiError::Status { status: 409, message: message.into() }
}

/// The text in GitHub's answer about a file.
pub(crate) fn text_of(file: &Value) -> Option<String> {
    let content = file["content"].as_str().filter(|_| file["encoding"] == "base64")?;
    String::from_utf8(BASE64_STANDARD.decode(content.replace(['\n', '\r'], "")).ok()?).ok()
}

fn replace_all(text: &str, items: &[&Suggestion]) -> Result<String, &'static str> {
    let mut items = items.to_vec();
    // From the end, so that the numbers of the lines before stay right.
    items.sort_by_key(|item| std::cmp::Reverse(item.from));
    if items.windows(2).any(|pair| pair[1].to >= pair[0].from) {
        return Err("two of these suggestions change the same lines");
    }
    items.iter().try_fold(text.to_string(), |text, item| {
        replace_lines(&text, item.from, item.to, item.text.as_deref()).ok_or("the lines of this suggestion are gone")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn several_suggestions_change_their_own_lines() {
        let item = |from, to, text: Option<&str>| Suggestion {
            comment: 1,
            thread: None,
            repo: "o/r".into(),
            branch: "b".into(),
            path: "a".into(),
            commit: "c".into(),
            from,
            to,
            text: text.map(String::from),
            message: String::new(),
        };
        // The first one makes more lines, and the second one takes some away.
        let (first, second) = (item(1, 1, Some("A\nB")), item(3, 4, None));
        assert_eq!(replace_all("a\nb\nc\nd\ne\n", &[&first, &second]).unwrap(), "A\nB\nb\ne\n");
        assert_eq!(replace_all("a\nb\nc\nd\ne\n", &[&second, &first]).unwrap(), "A\nB\nb\ne\n");
        assert!(replace_all("a\nb\nc\nd\n", &[&second, &item(4, 4, Some("x"))]).is_err());
        assert!(replace_all("a\n", &[&second]).is_err());
    }

    #[test]
    fn finds_suggestions_only_in_their_own_blocks() {
        let comment = "Isn't it more like\r\n```suggestion\r\n    let a = 1;\r\n\r\n```\r\nor nothing:\n````suggestion\n````\n\
                       ```rust\n```suggestion\nlet b;\n```\n> ```suggestion\n> no\n> ```\n~~~ suggestion x\n```\n~~~";
        let found = suggestions(comment);
        assert_eq!(found, [Some("    let a = 1;\n".into()), None, Some("```".into())]);
    }

    #[test]
    fn a_block_that_never_ends_goes_to_the_end() {
        assert_eq!(suggestions("```suggestion\na\nb"), [Some("a\nb".into())]);
    }

    #[test]
    fn replaces_only_the_lines_meant() {
        let file = "one\ntwo\nthree\nfour\n";
        assert_eq!(replace_lines(file, 2, 3, Some("2\n\n3")).unwrap(), "one\n2\n\n3\nfour\n");
        assert_eq!(replace_lines(file, 4, 4, Some("4")).unwrap(), "one\ntwo\nthree\n4\n");
        assert_eq!(replace_lines(file, 1, 2, None).unwrap(), "three\nfour\n");
        assert_eq!(replace_lines(file, 5, 5, Some("5")), None);
        assert_eq!(replace_lines(file, 0, 1, Some("5")), None);
        assert_eq!(replace_lines(file, 3, 2, Some("5")), None);
    }

    #[test]
    fn keeps_line_endings_as_they_are() {
        assert_eq!(replace_lines("a\r\nb\r\nc", 2, 2, Some("x\ny")).unwrap(), "a\r\nx\r\ny\r\nc");
        assert_eq!(replace_lines("a\r\nb\r\nc", 3, 3, Some("x\ny")).unwrap(), "a\r\nb\r\nx\r\ny");
        assert_eq!(replace_lines("a\nb", 2, 2, Some("x")).unwrap(), "a\nx");
    }
}
