//! Models for Copilot's spaces: collections of code, issues and notes that Copilot answers from.
//! Every field may be missing, and a resource may be of a kind that nobody has heard of.

use serde::Deserialize;

use crate::models::{User, null_default};

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Spaces {
    #[serde(deserialize_with = "null_default")]
    pub spaces: Vec<Space>,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Space {
    /// Counts the spaces of its owner.
    #[serde(deserialize_with = "null_default")]
    pub number: u64,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub description: String,
    /// What Copilot should know for every question.
    #[serde(deserialize_with = "null_default")]
    pub general_instructions: String,
    /// What people have who weren't invited: `no_access`, `reader`, `writer` or `admin`.
    #[serde(deserialize_with = "null_default")]
    pub base_role: String,
    #[serde(deserialize_with = "null_default")]
    pub owner: User,
    pub creator: Option<User>,
    #[serde(deserialize_with = "null_default")]
    pub updated_at: String,
    #[serde(deserialize_with = "null_default")]
    pub html_url: String,
}

impl Space {
    pub fn title(&self) -> &str {
        if self.name.trim().is_empty() { "Untitled space" } else { &self.name }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Resources {
    #[serde(deserialize_with = "null_default")]
    pub resources: Vec<Resource>,
}

/// Something in a space.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Resource {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    /// `repository`, `github_file`, `free_text`, `github_issue`, `github_pull_request`,
    /// `media_content` or `uploaded_text_file`.
    #[serde(rename = "resource_type", deserialize_with = "null_default")]
    pub kind: String,
    #[serde(deserialize_with = "null_default")]
    pub metadata: Metadata,
}

/// Which of these there are depends on the kind.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Metadata {
    pub repository_id: Option<u64>,
    #[serde(deserialize_with = "null_default")]
    pub file_path: String,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub text: String,
    pub number: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_github_documents_and_less() {
        let all: Spaces = serde_json::from_str(
            r#"{"spaces":[{"id":9,"number":2,"name":"Planning","description":null,"general_instructions":null,
                "base_role":"reader","owner":{"login":"acme","id":1000},"creator":{"login":"ada"}},{"name":" "}]}"#,
        )
        .unwrap();
        assert_eq!((all.spaces[0].number, all.spaces[0].owner.login.as_str()), (2, "acme"));
        assert_eq!((all.spaces[0].description.as_str(), all.spaces[1].title()), ("", "Untitled space"));

        let all: Resources = serde_json::from_str(
            r#"{"resources":[{"id":1,"resource_type":"github_file","metadata":{"repository_id":7,"file_path":"a.md",
                "sha":"x"}},{"id":2,"resource_type":"moon_rock","metadata":null},{"id":3}]}"#,
        )
        .unwrap();
        assert_eq!((all.resources[0].metadata.repository_id, all.resources.len()), (Some(7), 3));
    }
}
