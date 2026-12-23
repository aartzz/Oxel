//! What a repository says about itself: its description, link and topics.

use github::{ApiError, Client, Method};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{Want, code, patch::Pages, wants::encode};

/// GitHub takes no more of them.
pub const MAX_TOPICS: usize = 20;

/// Only what the user changed. An empty text takes it away.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AboutChange {
    pub description: Option<String>,
    pub homepage: Option<String>,
    pub topics: Option<Vec<String>>,
}

/// A topic as GitHub writes it: small letters, digits and dashes. `None` if nothing is left, or too much.
pub fn clean_topic(typed: &str) -> Option<String> {
    let dash = |c: char| if c == ' ' || c == '_' { '-' } else { c };
    let small = typed.trim().trim_start_matches('#').to_lowercase();
    let topic: String = small.chars().map(dash).filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    let topic = topic.trim_matches('-').to_string();
    (!topic.is_empty() && topic.len() <= 50).then_some(topic)
}

/// Topics that others use, for a word the user is typing.
pub fn topics_like(typed: &str) -> Want {
    Want::One(format!("/search/topics?q={}&per_page=6", encode(typed)))
}

impl AboutChange {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub(crate) fn apply(&self, pages: &mut Pages, repo: &str) -> store::Result<()> {
        pages.patch(&code::repository(repo), |doc| {
            if !doc.is_object() {
                return;
            }
            for (key, value) in [("description", &self.description), ("homepage", &self.homepage)] {
                if let Some(value) = value {
                    doc[key] = json!(value);
                }
            }
            if let Some(topics) = &self.topics {
                doc["topics"] = json!(topics);
            }
        })
    }

    pub(crate) fn send(&self, repo: &str, client: &Client) -> Result<(), ApiError> {
        let mut body = json!({});
        for (key, value) in [("description", &self.description), ("homepage", &self.homepage)] {
            if let Some(value) = value {
                body[key] = json!(value);
            }
        }
        if body != json!({}) {
            client.write(Method::PATCH, &format!("/repos/{repo}"), Some(&body))?;
        }
        if let Some(topics) = &self.topics {
            client.write(Method::PUT, &format!("/repos/{repo}/topics"), Some(&json!({ "names": topics })))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn topics_as_github_writes_them() {
        for (typed, topic) in
            [("Rust", Some("rust")), (" #git hub_app ", Some("git-hub-app")), ("C++", Some("c")), ("--", None)]
        {
            assert_eq!(clean_topic(typed).as_deref(), topic, "{typed}");
        }
        assert_eq!(clean_topic(&"a".repeat(51)), None);
    }
}
