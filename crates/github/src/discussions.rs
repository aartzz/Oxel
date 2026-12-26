//! Discussions, from GitHub's GraphQL answers. `crates/sync/src/discussion*.graphql` asks for them.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    graph::Nodes,
    models::{Label, null_default},
};

macro_rules! answers {
    ($($(#[$d:meta])* $s:ident { $($(#[$fd:meta])* $f:ident: $t:ty),* $(,)? })*) => {
        $($(#[$d])*
        #[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
        #[serde(default, rename_all = "camelCase")]
        pub struct $s { $($(#[$fd])* #[serde(deserialize_with = "null_default")] pub $f: $t),* })*
    };
}

answers! {
    Author { login: String, avatar_url: String }
    Category {
        id: String,
        name: String,
        slug: String,
        #[serde(rename = "emojiHTML")]
        emoji_html: String,
        description: String,
        is_answerable: bool,
    }
    Total { total_count: u64 }
    ReactionCount { content: String, viewer_has_reacted: bool, reactors: Total }
    PollOption { id: String, option: String, total_vote_count: u64, viewer_has_voted: bool }
    Poll {
        question: String,
        total_vote_count: u64,
        viewer_can_vote: bool,
        viewer_has_voted: bool,
        options: Nodes<PollOption>,
    }
    PageInfo { has_next_page: bool, has_previous_page: bool, start_cursor: Option<String>, end_cursor: Option<String> }
    Comment {
        id: String,
        database_id: u64,
        url: String,
        body: String,
        #[serde(rename = "bodyHTML")]
        body_html: String,
        created_at: String,
        last_edited_at: Option<String>,
        /// Set when it was deleted but has replies.
        deleted_at: Option<String>,
        /// `None` for people who deleted their account.
        author: Option<Author>,
        author_association: String,
        is_answer: bool,
        is_minimized: bool,
        minimized_reason: Option<String>,
        upvote_count: u64,
        viewer_has_upvoted: bool,
        viewer_can_upvote: bool,
        viewer_can_update: bool,
        viewer_can_delete: bool,
        viewer_can_react: bool,
        viewer_can_minimize: bool,
        viewer_can_mark_as_answer: bool,
        viewer_can_unmark_as_answer: bool,
        reaction_groups: Vec<ReactionCount>,
        replies: Comments,
    }
    /// Some comments of a longer list.
    Comments { total_count: u64, page_info: PageInfo, nodes: Vec<Option<Comment>> }
    /// A discussion in a list.
    Row {
        id: String,
        number: u64,
        title: String,
        created_at: String,
        updated_at: String,
        author: Option<Author>,
        /// `None` where questions have no answers.
        is_answered: Option<bool>,
        closed: bool,
        state_reason: Option<String>,
        locked: bool,
        upvote_count: u64,
        viewer_has_upvoted: bool,
        viewer_can_upvote: bool,
        category: Category,
        labels: Nodes<Label>,
        comments: Total,
    }
    Pinned { gradient_stop_colors: Vec<String>, pinned_by: Option<Author>, discussion: Row }
    /// What a repository's list needs besides its rows.
    About {
        id: String,
        has_discussions_enabled: bool,
        viewer_permission: String,
        discussions: Total,
        discussion_categories: Nodes<Category>,
        pinned_discussions: Nodes<Pinned>,
    }
    Discussion {
        id: String,
        number: u64,
        title: String,
        body: String,
        #[serde(rename = "bodyHTML")]
        body_html: String,
        url: String,
        created_at: String,
        last_edited_at: Option<String>,
        closed: bool,
        state_reason: Option<String>,
        locked: bool,
        author: Option<Author>,
        author_association: String,
        category: Category,
        is_answered: Option<bool>,
        answer_chosen_by: Option<Author>,
        answer: Option<Comment>,
        poll: Option<Poll>,
        upvote_count: u64,
        viewer_has_upvoted: bool,
        viewer_can_upvote: bool,
        viewer_can_update: bool,
        viewer_can_delete: bool,
        viewer_can_close: bool,
        viewer_can_reopen: bool,
        viewer_can_label: bool,
        viewer_can_react: bool,
        /// `SUBSCRIBED`, `UNSUBSCRIBED` or `IGNORED`.
        viewer_subscription: String,
        labels: Nodes<Label>,
        reaction_groups: Vec<ReactionCount>,
        comments: Comments,
    }
}

impl Category {
    /// The emoji itself. Empty for a repository's own pictures.
    pub fn emoji(&self) -> String {
        let mut inside = false;
        let text = self.emoji_html.chars().filter(|c| {
            let tag = inside || *c == '<';
            inside = tag && *c != '>';
            !tag
        });
        text.collect::<String>().trim().into()
    }
}

impl About {
    pub fn read(answer: &Value) -> Option<Self> {
        Self::deserialize(answer.get("repository")?).ok()
    }

    pub fn can_write(&self) -> bool {
        matches!(self.viewer_permission.as_str(), "ADMIN" | "MAINTAIN" | "WRITE")
    }
}

impl Discussion {
    pub fn read(answer: &Value) -> Option<Self> {
        Self::deserialize(answer.pointer("/repository/discussion")?).ok()
    }
}

impl Comments {
    pub fn read(answer: &Value) -> Option<Self> {
        Self::deserialize(answer.pointer("/repository/discussion/comments")?).ok()
    }
}

/// A page of a list, from a repository or from a search.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct List {
    pub total: u64,
    /// The cursor of the page after it.
    pub next: Option<String>,
    pub rows: Vec<Row>,
}

impl List {
    pub fn read(answer: &Value) -> Option<Self> {
        let (list, total) = match answer.get("search") {
            Some(search) => (search, "discussionCount"),
            None => (answer.pointer("/repository/discussions")?, "totalCount"),
        };
        let info = list.get("pageInfo").and_then(|v| PageInfo::deserialize(v).ok()).unwrap_or_default();
        // Without them it would look as if there were none.
        let rows = list.get("nodes")?.as_array()?.iter().filter_map(|row| Row::deserialize(row).ok()).collect();
        let count = list.get(total).and_then(Value::as_u64).unwrap_or(0);
        Some(Self { total: count, next: info.end_cursor.filter(|_| info.has_next_page), rows })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn nulls_dont_lose_a_discussion() {
        let comment = json!({ "id": "C1", "author": null, "databaseId": null, "minimizedReason": null });
        let answer = json!({ "repository": { "discussion": {
            "number": 7, "author": null, "poll": null, "answer": null, "isAnswered": null, "category": null,
            "labels": null, "comments": { "totalCount": 2, "nodes": [null, comment], "pageInfo": { "endCursor": null } }
        } } });
        let found = Discussion::read(&answer).unwrap();
        assert_eq!((found.number, found.comments.nodes.iter().flatten().count()), (7, 1));
        assert_eq!(Comments::read(&answer).unwrap(), found.comments);
        assert_eq!(Discussion::read(&json!({ "repository": { "discussion": null } })), None);
    }

    #[test]
    fn lists_and_searches_read_the_same() {
        let rows = json!([{ "number": 1, "isAnswered": true }, null, { "number": 2 }]);
        let info = json!({ "hasNextPage": true, "endCursor": "x" });
        let of_repo = json!({ "repository": { "discussions": { "totalCount": 9, "pageInfo": info, "nodes": rows } } });
        let found = json!({ "search": { "discussionCount": 9, "pageInfo": info, "nodes": rows } });
        let list = List::read(&of_repo).unwrap();
        assert_eq!((list.total, list.next.as_deref(), list.rows.len()), (9, Some("x"), 2));
        assert_eq!(List::read(&found), Some(list));
    }

    #[test]
    fn lists_handle_missing_or_null_fields() {
        let answer = json!({ "repository": { "discussions": {
            "totalCount": null, "pageInfo": null, "nodes": [{ "number": 4 }]
        } } });
        let list = List::read(&answer).unwrap();
        assert_eq!((list.total, list.next, list.rows.len()), (0, None, 1));
        assert_eq!(List::read(&json!({ "repository": { "discussions": { "totalCount": 3 } } })), None);
        assert_eq!(List::read(&json!({ "repository": { "discussions": null } })), None);
    }

    #[test]
    fn an_emoji_comes_without_its_tags() {
        let emoji = |html: &str| Category { emoji_html: html.into(), ..Default::default() }.emoji();
        assert_eq!(emoji("<div>🚢</div>"), "🚢");
        assert_eq!(emoji("<div><img alt=\":own:\" src=\"x\"></div>"), "");
    }
}
