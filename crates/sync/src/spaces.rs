//! Copilot's spaces, of the user and of organizations.
//!
//! GitHub also has addresses for a single resource, but changing something there needs the permission
//! `write:user` or `write:org`. The space itself takes the same changes with what Oxel has.

use github::{ApiError, Client, Method, models::Repository, spaces::Space};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Want, patch::Pages, wants};

/// How long the instructions can be, in characters.
pub const INSTRUCTIONS: usize = 4000;

/// Whose a space is. GitHub has other addresses for people than for organizations.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Owner {
    pub login: String,
    pub org: bool,
}

fn root(owner: &Owner) -> String {
    let kind = if owner.org { "orgs" } else { "users" };
    format!("/{kind}/{}/copilot-spaces", wants::encode(&owner.login))
}

fn at(owner: &Owner, number: u64) -> String {
    format!("{}/{number}", root(owner))
}

/// The `Spaces` somebody has, as far as the user may see them.
pub fn list(owner: &Owner) -> Want {
    Want::One(format!("{}?per_page=100", root(owner)))
}

/// One `Space`.
pub fn one(owner: &Owner, number: u64) -> Want {
    Want::One(at(owner, number))
}

/// The `Resources` of a space.
pub fn resources(owner: &Owner, number: u64) -> Want {
    Want::One(format!("{}/resources", at(owner, number)))
}

/// The `Repository` behind a number, which is all that a resource says about it.
pub fn repository(id: u64) -> Want {
    Want::One(format!("/repositories/{id}"))
}

/// What to set on a space. Only what is given changes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(rename = "general_instructions", skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    #[serde(rename = "base_role", skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
}

impl Settings {
    pub fn of(space: &Space) -> Self {
        Self {
            name: Some(space.name.clone()),
            description: Some(space.description.clone()),
            instructions: Some(space.general_instructions.clone()),
            role: Some(space.base_role.clone()),
        }
    }

    /// Only what isn't the same on the space already. Changing the role needs more rights than the rest.
    pub fn changes(self, now: &Space) -> Self {
        let old = Self::of(now);
        let new = |new: Option<String>, old: &Option<String>| new.filter(|value| Some(value) != old.as_ref());
        Self {
            name: new(self.name, &old.name),
            description: new(self.description, &old.description),
            instructions: new(self.instructions, &old.instructions),
            role: new(self.role, &old.role),
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Something to put in a space.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NewResource {
    Repository { repo: String },
    File { repo: String, path: String },
    Issue { repo: String, number: u64 },
    Pull { repo: String, number: u64 },
    Text { name: String, text: String },
}

impl NewResource {
    fn body(&self, client: &Client) -> Result<Value, ApiError> {
        // GitHub wants the repository's number here.
        let id = |repo: &str| match client.get::<Repository>(&format!("/repos/{repo}")) {
            Err(ApiError::NotFound) => Err(ApiError::Gh(format!("there is no repository {repo} that you can see"))),
            answer => answer.map(|repo| repo.id),
        };
        let (kind, metadata) = match self {
            Self::Repository { repo } => ("repository", json!({ "repository_id": id(repo)? })),
            Self::File { repo, path } => ("github_file", json!({ "repository_id": id(repo)?, "file_path": path })),
            Self::Issue { repo, number } => ("github_issue", json!({ "repository_id": id(repo)?, "number": number })),
            Self::Pull { repo, number } => {
                ("github_pull_request", json!({ "repository_id": id(repo)?, "number": number }))
            }
            Self::Text { name, text } => ("free_text", json!({ "name": name, "text": text })),
        };
        Ok(json!({ "resource_type": kind, "metadata": metadata }))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpaceChange {
    Create(Settings),
    Set {
        number: u64,
        settings: Settings,
    },
    Delete {
        number: u64,
    },
    Add {
        number: u64,
        resource: NewResource,
    },
    /// Changes a text that is in the space itself.
    SetText {
        number: u64,
        id: u64,
        name: String,
        text: String,
    },
    Remove {
        number: u64,
        id: u64,
    },
}

impl SpaceChange {
    /// Which space it's about. A new one has no number.
    pub fn number(&self) -> Option<u64> {
        match self {
            Self::Create(_) => None,
            Self::Set { number, .. }
            | Self::Delete { number }
            | Self::Add { number, .. }
            | Self::SetText { number, .. }
            | Self::Remove { number, .. } => Some(*number),
        }
    }

    pub(crate) fn apply(&self, pages: &mut Pages, owner: &Owner) -> store::Result<()> {
        match self {
            Self::Set { number, settings } => {
                let settings = json!(settings);
                let set = |doc: &mut Value| {
                    for (key, value) in settings.as_object().into_iter().flatten() {
                        if doc.is_object() {
                            doc[key] = value.clone();
                        }
                    }
                };
                pages.patch(&list(owner), |doc| {
                    let all = doc["spaces"].as_array_mut().into_iter().flatten();
                    all.filter(|s| s["number"].as_u64() == Some(*number)).for_each(set);
                })?;
                pages.patch(&one(owner, *number), set)
            }
            Self::Delete { number } => pages.patch(&list(owner), |doc| {
                if let Some(all) = doc["spaces"].as_array_mut() {
                    all.retain(|s| s["number"].as_u64() != Some(*number));
                }
            }),
            Self::SetText { number, id, name, text } => pages.patch(&resources(owner, *number), |doc| {
                let all = doc["resources"].as_array_mut().into_iter().flatten();
                all.filter(|r| r["id"].as_u64() == Some(*id)).for_each(|r| {
                    r["metadata"]["name"] = json!(name);
                    r["metadata"]["text"] = json!(text);
                });
            }),
            Self::Remove { number, id } => pages.patch(&resources(owner, *number), |doc| {
                if let Some(all) = doc["resources"].as_array_mut() {
                    all.retain(|r| r["id"].as_u64() != Some(*id));
                }
            }),
            // GitHub gives both a number first.
            Self::Create(_) | Self::Add { .. } => Ok(()),
        }
    }

    pub(crate) fn send(&self, owner: &Owner, client: &Client) -> Result<(), ApiError> {
        let with = |number: u64, resource: Value| {
            let body = json!({ "resources_attributes": [resource] });
            client.write(Method::PUT, &at(owner, number), Some(&body)).map(drop)
        };
        match self {
            Self::Create(settings) => client.write(Method::POST, &root(owner), Some(&json!(settings))).map(drop),
            Self::Set { number, settings } => {
                client.write(Method::PUT, &at(owner, *number), Some(&json!(settings))).map(drop)
            }
            // GitHub says "not found" as well to those who may not delete it.
            Self::Delete { number } => match client.write(Method::DELETE, &at(owner, *number), None) {
                Err(ApiError::NotFound) => match client.get::<Value>(&at(owner, *number)) {
                    Err(ApiError::NotFound) => Ok(()),
                    Ok(_) => Err(ApiError::Gh("GitHub doesn't let you delete this space from here".into())),
                    Err(e) => Err(e),
                },
                answer => answer.map(drop),
            },
            Self::Add { number, resource } => with(*number, resource.body(client)?),
            Self::SetText { number, id, name, text } => with(
                *number,
                json!({ "id": id, "resource_type": "free_text", "metadata": { "name": name, "text": text } }),
            ),
            Self::Remove { number, id } => with(*number, json!({ "id": id, "_destroy": true })),
        }
    }

    /// The others would happen twice.
    pub(crate) fn repeatable(&self) -> bool {
        !matches!(self, Self::Create(_) | Self::Add { .. })
    }

    /// Saved answers that are out of date once this is done.
    pub(crate) fn touches(&self, owner: &Owner) -> Vec<Want> {
        match self {
            Self::Create(_) | Self::Delete { .. } => vec![list(owner)],
            Self::Set { number, .. } => vec![list(owner), one(owner, *number)],
            Self::Add { number, .. } | Self::SetText { number, .. } | Self::Remove { number, .. } => {
                vec![resources(owner, *number), one(owner, *number)]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sends_only_what_is_new() {
        let now = Space { name: "Planning".into(), base_role: "reader".into(), ..Default::default() };
        assert!(Settings::of(&now).changes(&now).is_empty());
        let new = Settings { instructions: Some("Be brief".into()), ..Settings::of(&now) };
        assert_eq!(json!(new.changes(&now)), json!({ "general_instructions": "Be brief" }));
    }

    #[test]
    fn names_its_addresses() {
        let acme = Owner { login: "acme".into(), org: true };
        let mona = Owner { login: "mona".into(), org: false };
        assert_eq!(list(&acme), Want::One("/orgs/acme/copilot-spaces?per_page=100".into()));
        assert_eq!(resources(&mona, 3), Want::One("/users/mona/copilot-spaces/3/resources".into()));
    }
}
