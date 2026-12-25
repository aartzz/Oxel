//! Finding what a notification is about, where GitHub doesn't give its address.

use serde_json::{Value, json};

use crate::{
    Want,
    actions::{self, RunFilter},
};

const BY_TITLE: &str = "\
query DiscussionByTitle($query: String!) {
  search(type: DISCUSSION, first: 50, query: $query) {
    discussionCount nodes { ... on Discussion { number title repository { nameWithOwner } } }
  }
}";

/// Discussions of a repository with these words in their title.
pub fn discussion(repo: &str, title: &str) -> Want {
    let words = title.replace(['"', '\\'], " ");
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    let variables = json!({ "query": format!("repo:{repo} in:title \"{words}\"") }).to_string();
    Want::Graph { name: "DiscussionByTitle".into(), query: BY_TITLE.into(), variables }
}

/// The number of the only discussion with exactly this title. `None` if there are several, or none.
pub fn the_discussion(answer: &Value, repo: &str, title: &str) -> Option<u64> {
    let answer = answer.get("data").unwrap_or(answer);
    let found = &answer["search"];
    let nodes = found["nodes"].as_array()?;
    // More of them may have the same title, further down.
    if found["discussionCount"].as_u64()? > nodes.len() as u64 {
        return None;
    }
    let fits = |d: &&Value| {
        d["title"].as_str().is_some_and(|t| t.trim() == title.trim())
            && d["repository"]["nameWithOwner"].as_str().is_some_and(|r| r.eq_ignore_ascii_case(repo))
    };
    let mut fitting = nodes.iter().filter(fits);
    let first = fitting.next()?["number"].as_u64();
    if fitting.next().is_some() { None } else { first }
}

/// A release by its number.
pub fn release(repo: &str, id: u64) -> Want {
    Want::One(format!("/repos/{repo}/releases/{id}"))
}

/// What a notification says about a run: "CI workflow run, Attempt #2 failed for main branch".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunNotice {
    pub workflow: String,
    pub branch: String,
    /// As filters call it, such as `failure`.
    pub end: String,
}

impl RunNotice {
    pub fn read(title: &str) -> Option<Self> {
        let (workflow, rest) = title.split_once(" workflow run")?;
        let (what, branch) = rest.split_once(" for ")?;
        let ends = [("failed", "failure"), ("succeeded", "success"), ("cancelled", "cancelled")];
        let (_, end) = ends.iter().find(|(word, _)| what.ends_with(word))?;
        let branch = branch.strip_suffix(" branch")?;
        Some(Self { workflow: workflow.into(), branch: branch.into(), end: (*end).into() })
    }

    pub fn want(&self, repo: &str) -> Want {
        let filter = RunFilter { branch: self.branch.clone(), status: self.end.clone(), ..Default::default() };
        actions::runs(repo, &filter, 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_discussion_with_the_title_counts() {
        let d = |number: u64, title: &str, repo: &str| json!({ "number": number, "title": title, "repository": { "nameWithOwner": repo } });
        let answer = |count: u64, nodes: Vec<Value>| json!({ "search": { "discussionCount": count, "nodes": nodes } });
        let find = |a: &Value| the_discussion(a, "o/r", "Who tests this?");
        let right = || d(4, "Who tests this?", "O/r");
        assert_eq!(find(&answer(2, vec![d(3, "Who tests this? Again", "o/r"), right()])), Some(4));
        assert_eq!(find(&answer(2, vec![right(), d(5, "Who tests this?", "o/r")])), None, "two with that title");
        assert_eq!(find(&answer(80, vec![right()])), None, "there may be more");
        assert_eq!(find(&answer(1, vec![d(4, "Who tests this?", "o/other")])), None);
        assert_eq!(find(&answer(1, vec![d(4, "Who tests that?", "o/r")])), None);
        assert_eq!(find(&answer(0, vec![])), None);
    }

    #[test]
    fn titles_with_quotes_stay_one_phrase() {
        let Want::Graph { variables, .. } = discussion("o/r", r#"Say "hi" repo:x/y"#) else { panic!() };
        assert_eq!(
            serde_json::from_str::<Value>(&variables).unwrap()["query"],
            r#"repo:o/r in:title "Say hi repo:x/y""#
        );
    }

    #[test]
    fn reads_what_happened_to_a_run() {
        let run = |workflow: &str, branch: &str, end: &str| {
            Some(RunNotice { workflow: workflow.into(), branch: branch.into(), end: end.into() })
        };
        assert_eq!(RunNotice::read("CI workflow run failed for main branch"), run("CI", "main", "failure"));
        assert_eq!(
            RunNotice::read("CI workflow run, Attempt #2 succeeded for a/b branch"),
            run("CI", "a/b", "success")
        );
        assert_eq!(RunNotice::read("ada requested your review to deploy to an environment"), None);
    }
}
