//! Security advisories: a repository's own, GitHub's database of all, and what the user does with them.

use github::{ApiError, Client, Method};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Created, Want, patch::Pages, security, wants::encode};

pub fn one(repo: &str, ghsa: &str) -> Want {
    Want::One(format!("/repos/{repo}/security-advisories/{ghsa}"))
}

pub fn comments(repo: &str, ghsa: &str) -> Want {
    Want::rest(format!("/repos/{repo}/security-advisories/{ghsa}/comments?per_page=100"))
}

/// An advisory of GitHub's database.
pub fn known(ghsa: &str) -> Want {
    Want::One(format!("/advisories/{ghsa}"))
}

/// The database, with what is typed in its search: `ecosystem:npm severity:high type:malware`, and
/// a package, a GHSA or a CVE as a word of its own.
pub fn database(query: &str) -> Want {
    let mut path = String::from("/advisories?per_page=100");
    for word in query.split_whitespace() {
        let upper = word.to_ascii_uppercase();
        let (name, value) = match word.split_once(':') {
            Some((name @ ("ecosystem" | "severity" | "type"), value)) => (name, value.to_ascii_lowercase()),
            Some(("package" | "affects", value)) => ("affects", value.into()),
            _ if upper.starts_with("GHSA-") => ("ghsa_id", format!("GHSA-{}", word[5..].to_ascii_lowercase())),
            _ if upper.starts_with("CVE-") => ("cve_id", upper),
            _ => ("affects", word.into()),
        };
        if !value.is_empty() {
            path.push_str(&format!("&{name}={}", encode(&value)));
        }
    }
    Want::One(path)
}

/// Something that is vulnerable, as it's typed.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Affected {
    pub ecosystem: String,
    pub package: String,
    pub range: String,
    pub patched: String,
}

/// What an advisory says.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Draft {
    pub summary: String,
    pub description: String,
    /// `low` to `critical`, for one without a vector.
    pub severity: String,
    /// `CVSS:3.1/AV:N/…`. GitHub works out the severity from it.
    pub vector: String,
    pub cwes: Vec<String>,
    /// `None` leaves them as they are. GitHub keeps more about them than the form shows.
    pub affected: Option<Vec<Affected>>,
}

impl Draft {
    fn body(&self) -> Value {
        let text = |s: &str| if s.is_empty() { Value::Null } else { json!(s) };
        let affected = |a: &Affected| {
            json!({
                "package": { "ecosystem": a.ecosystem, "name": text(&a.package) },
                "vulnerable_version_range": text(&a.range),
                "patched_versions": text(&a.patched),
            })
        };
        let mut body = json!({
            "summary": self.summary,
            "description": self.description,
            "cwe_ids": self.cwes,
        });
        if let Some(all) = &self.affected {
            body["vulnerabilities"] = all.iter().map(affected).collect();
        }
        // GitHub takes only one of the two.
        if !self.vector.is_empty() {
            body["cvss_vector_string"] = json!(self.vector);
        } else if !self.severity.is_empty() {
            body["severity"] = json!(self.severity);
        }
        body
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdvisoryChange {
    /// A draft that only the repository's people see.
    Create(Draft),
    /// Tells the people of a repository in private, from outside.
    Report(Draft),
    Edit(Draft),
    /// `published`, `closed` or `draft`.
    State(String),
    /// Everyone who may see and edit a draft from now on.
    People(Vec<String>),
    AskForCve,
    PrivateFork,
    Comment(String),
}

impl AdvisoryChange {
    pub(crate) fn apply(&self, pages: &mut Pages, repo: &str, ghsa: &str) -> store::Result<()> {
        let change = |doc: &mut Value| match self {
            Self::Edit(draft) if doc.is_object() => {
                doc["summary"] = json!(draft.summary);
                doc["description"] = json!(draft.description);
            }
            Self::State(state) if doc.is_object() => doc["state"] = json!(state),
            Self::People(logins) if doc.is_object() => {
                doc["collaborating_users"] = logins.iter().map(|login| json!({ "login": login })).collect();
            }
            _ => {}
        };
        pages.patch(&one(repo, ghsa), change)?;
        pages.patch(&security::advisories(repo), |list| {
            let rows = list.as_array_mut().into_iter().flatten();
            rows.filter(|a| a["ghsa_id"] == ghsa).for_each(change);
        })
    }

    pub(crate) fn send(&self, client: &Client, repo: &str, ghsa: &str) -> Result<Option<Created>, ApiError> {
        let all = format!("/repos/{repo}/security-advisories");
        let at = format!("{all}/{ghsa}");
        let (method, path, body) = match self {
            Self::Create(draft) => (Method::POST, all, Some(draft.body())),
            Self::Report(draft) => (Method::POST, format!("{all}/reports"), Some(draft.body())),
            Self::Edit(draft) => (Method::PATCH, at, Some(draft.body())),
            Self::State(state) => (Method::PATCH, at, Some(json!({ "state": state }))),
            Self::People(logins) => (Method::PATCH, at, Some(json!({ "collaborating_users": logins }))),
            Self::AskForCve => (Method::POST, format!("{at}/cve"), None),
            Self::PrivateFork => (Method::POST, format!("{at}/forks"), None),
            Self::Comment(text) => (Method::POST, format!("{at}/comments"), Some(json!({ "body": text }))),
        };
        client.write(method, &path, body.as_ref())?;
        let new = matches!(self, Self::Create(_) | Self::Report(_));
        Ok(new.then(|| Created { number: 0, repo: repo.into(), is_pr: false }))
    }

    pub(crate) fn touches(&self, repo: &str, ghsa: &str) -> Vec<Want> {
        match self {
            Self::Create(_) | Self::Report(_) => vec![security::advisories(repo)],
            Self::Comment(_) => vec![comments(repo, ghsa)],
            _ => vec![one(repo, ghsa), security::advisories(repo)],
        }
    }

    pub(crate) fn repeatable(&self) -> bool {
        matches!(self, Self::Edit(_) | Self::State(_) | Self::People(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_search_becomes_githubs_filters() {
        let path = |query| database(query).key().replace("/advisories?per_page=100", "");
        assert_eq!(path(""), "");
        assert_eq!(path("ecosystem:npm severity:High left-pad"), "&ecosystem=npm&severity=high&affects=left-pad");
        assert_eq!(path("ghsa-AB12-cd34-ef56"), "&ghsa_id=GHSA-ab12-cd34-ef56");
        assert_eq!(path("cve-2026-1"), "&cve_id=CVE-2026-1");
        assert_eq!(path("severity: package:"), "");
    }

    #[test]
    fn a_draft_has_a_vector_or_a_severity() {
        let mut draft = Draft { summary: "a".into(), severity: "high".into(), ..Default::default() };
        assert_eq!(draft.body()["severity"], "high");
        draft.vector = "CVSS:3.1/AV:N".into();
        assert_eq!(draft.body()["cvss_vector_string"], "CVSS:3.1/AV:N");
        assert!(draft.body().get("severity").is_none());
        assert!(draft.body().get("vulnerabilities").is_none());
        draft.affected = Some(vec![]);
        assert_eq!(draft.body()["vulnerabilities"], json!([]));
    }
}
