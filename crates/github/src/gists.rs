//! Models for gists.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::models::{User, null_default};

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Gist {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(deserialize_with = "null_default")]
    pub description: String,
    #[serde(deserialize_with = "null_default")]
    pub public: bool,
    /// By name. Lists leave out what is in them.
    #[serde(deserialize_with = "null_default")]
    pub files: BTreeMap<String, GistFile>,
    /// Missing if the account was deleted, or never was one.
    pub owner: Option<User>,
    #[serde(deserialize_with = "null_default")]
    pub comments: u64,
    #[serde(deserialize_with = "null_default")]
    pub created_at: String,
    #[serde(deserialize_with = "null_default")]
    pub updated_at: String,
    #[serde(deserialize_with = "null_default")]
    pub git_pull_url: String,
    /// Some files are missing.
    #[serde(deserialize_with = "null_default")]
    pub truncated: bool,
    /// Newest first. Only in the answer about one gist, as is what it was forked from.
    #[serde(deserialize_with = "null_default")]
    pub history: Vec<Revision>,
    pub fork_of: Option<Box<Gist>>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GistFile {
    #[serde(deserialize_with = "null_default")]
    pub filename: String,
    #[serde(rename = "type", deserialize_with = "null_default")]
    pub kind: String,
    pub language: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub raw_url: String,
    #[serde(deserialize_with = "null_default")]
    pub size: u64,
    /// `content` is only the beginning.
    #[serde(deserialize_with = "null_default")]
    pub truncated: bool,
    pub content: Option<String>,
    pub encoding: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Revision {
    pub user: Option<User>,
    #[serde(deserialize_with = "null_default")]
    pub version: String,
    #[serde(deserialize_with = "null_default")]
    pub committed_at: String,
    #[serde(deserialize_with = "null_default")]
    pub change_status: Changed,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Changed {
    #[serde(deserialize_with = "null_default")]
    pub additions: u64,
    #[serde(deserialize_with = "null_default")]
    pub deletions: u64,
}

/// What REST doesn't say about a gist.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GistStars {
    pub stargazer_count: u64,
    pub viewer_has_starred: bool,
}

impl GistStars {
    /// From the answer to the query for them.
    pub fn read(answer: &Value) -> Option<Self> {
        serde_json::from_value(answer.pointer("/user/gist").filter(|gist| gist.is_object())?.clone()).ok()
    }
}

impl GistFile {
    /// Whether this can't be shown as text.
    pub fn is_binary(&self) -> bool {
        let text = self.content.as_deref().unwrap_or_default();
        self.encoding.as_deref() == Some("base64")
            || (self.kind.starts_with("image/") && self.kind != "image/svg+xml")
            || ["audio/", "video/", "font/"].iter().any(|kind| self.kind.starts_with(kind))
            || matches!(self.kind.as_str(), "application/pdf" | "application/zip" | "application/gzip")
            || text.contains('\0')
    }
}

impl Gist {
    /// Gists have no name. GitHub shows their first file's.
    pub fn name(&self) -> &str {
        self.files.keys().next().map_or(&self.id, String::as_str)
    }

    pub fn owner_login(&self) -> &str {
        self.owner.as_ref().map_or("anonymous", |owner| &owner.login)
    }

    /// The description, or the name without one.
    pub fn title(&self) -> &str {
        if self.description.trim().is_empty() { self.name() } else { self.description.trim() }
    }

    /// Whether every word is in its description, its files' names, or its owner's.
    pub fn matches(&self, words: &[String], language: Option<&str>) -> bool {
        let about = std::iter::once(self.description.as_str()).chain([self.owner_login()]);
        let text = about.chain(self.files.keys().map(String::as_str)).collect::<Vec<_>>().join("\n").to_lowercase();
        words.iter().all(|word| text.contains(word))
            && language.is_none_or(|l| self.files.values().any(|f| f.language.as_deref() == Some(l)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_finds_a_gist() {
        let gist: Gist = serde_json::from_str(
            r#"{"id":"a1","description":null,"files":{"b.rs":{"language":"Rust","content":"x"},"a.png":{"type":"image/png"}},
                "owner":null,"history":[{"version":"f","change_status":{}}]}"#,
        )
        .unwrap();
        assert_eq!((gist.name(), gist.title(), gist.owner_login()), ("a.png", "a.png", "anonymous"));
        assert!(gist.files["a.png"].is_binary() && !gist.files["b.rs"].is_binary());
        assert!(gist.matches(&["b.rs".into()], Some("Rust")));
        assert!(!gist.matches(&[], Some("Go")) && !gist.matches(&["zzz".into()], None));
    }
}
