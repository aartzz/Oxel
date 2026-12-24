//! Discussions of a repository.

mod change;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::Want;
pub use change::{DiscussionChange, PENDING};

const ABOUT: &str = include_str!("discussions_about.graphql");
const LIST: &str = include_str!("discussions.graphql");
const SEARCH: &str = include_str!("discussions_search.graphql");
const ONE: &str = include_str!("discussion.graphql");
const COMMENTS: &str = include_str!("discussion_comments.graphql");

fn graph(name: &str, query: &str, repo: &str, more: Value) -> Want {
    let (owner, repo) = repo.split_once('/').unwrap_or((repo, ""));
    let mut variables = json!({ "owner": owner, "name": repo });
    if let (Some(all), Value::Object(more)) = (variables.as_object_mut(), more) {
        all.extend(more);
    }
    Want::Graph { name: name.into(), query: query.into(), variables: variables.to_string() }
}

/// Categories, pinned discussions and how many there are.
pub fn about(repo: &str) -> Want {
    graph("DiscussionsAbout", ABOUT, repo, json!({}))
}

/// A discussion with its first 50 comments.
pub fn discussion(repo: &str, number: u64) -> Want {
    graph("Discussion", ONE, repo, json!({ "number": number }))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    /// The 50 after a cursor.
    After(String),
    /// The newest 50.
    Last,
}

pub fn comments(repo: &str, number: u64, part: &Part) -> Want {
    let more = match part {
        Part::After(cursor) => json!({ "number": number, "first": 50, "after": cursor }),
        Part::Last => json!({ "number": number, "last": 50 }),
    };
    graph("DiscussionComments", COMMENTS, repo, more)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    /// Latest activity first.
    #[default]
    Active,
    Newest,
    /// Most upvotes first.
    Top,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Filter {
    /// GraphQL's id and the name.
    pub category: Option<(String, String)>,
    pub words: String,
    pub answered: Option<bool>,
    pub open: Option<bool>,
    pub sort: Sort,
}

impl Filter {
    /// GitHub's search leaves out most older discussions: 2,451 of 119,719 in `community/community` on
    /// 24 December 2026. So it's only asked for what the plain list can't do.
    fn needs_search(&self) -> bool {
        !self.words.trim().is_empty() || self.sort == Sort::Top
    }

    fn search_text(&self, repo: &str) -> String {
        let mut text = format!("repo:{repo}");
        let mut add = |word: &str| {
            text.push(' ');
            text.push_str(word);
        };
        if !self.words.trim().is_empty() {
            add(self.words.trim());
        }
        if let Some((_, name)) = &self.category {
            add(&format!("category:\"{}\"", name.replace('"', "")));
        }
        if let Some(answered) = self.answered {
            add(if answered { "is:answered" } else { "is:unanswered" });
        }
        if let Some(open) = self.open {
            add(if open { "is:open" } else { "is:closed" });
        }
        add(match self.sort {
            Sort::Active => "sort:updated-desc",
            Sort::Newest => "sort:created-desc",
            Sort::Top => "sort:top",
        });
        text
    }
}

/// 25 discussions. `after` is the cursor of the page before.
pub fn list(repo: &str, filter: &Filter, after: Option<&str>) -> Want {
    if filter.needs_search() {
        let variables = json!({ "query": filter.search_text(repo), "after": after }).to_string();
        return Want::Graph { name: "DiscussionsSearch".into(), query: SEARCH.into(), variables };
    }
    let field = if filter.sort == Sort::Newest { "CREATED_AT" } else { "UPDATED_AT" };
    let more = json!({
        "category": filter.category.as_ref().map(|(id, _)| id),
        "answered": filter.answered,
        "states": filter.open.map(|open| [if open { "OPEN" } else { "CLOSED" }]),
        "order": { "field": field, "direction": "DESC" },
        "after": after,
    });
    graph("Discussions", LIST, repo, more)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_words_and_top_go_through_the_search() {
        let mut filter =
            Filter { category: Some(("C1".into(), "Q&A".into())), answered: Some(true), ..Default::default() };
        let key = list("a/b", &filter, None).key();
        assert!(
            key.starts_with("graphql:Discussions:") && key.contains("\"C1\"") && key.contains("UPDATED_AT"),
            "{key}"
        );
        filter.sort = Sort::Top;
        assert_eq!(filter.search_text("a/b"), "repo:a/b category:\"Q&A\" is:answered sort:top");
        assert!(list("a/b", &filter, None).key().starts_with("graphql:DiscussionsSearch:"));
        let words = Filter { words: " slow label:bug ".into(), open: Some(false), ..Default::default() };
        assert_eq!(words.search_text("a/b"), "repo:a/b slow label:bug is:closed sort:updated-desc");
    }
}
