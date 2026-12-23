//! Copilot's automations: tasks that start by themselves, on a schedule or when something happens.

use github::{ApiError, Client, Method, automations::Automation};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::{Want, agents, patch::Pages, wants};

/// How many of its earlier versions a page shows.
pub const VERSIONS: usize = 30;
/// How much can be said for a single run, in characters.
pub const CONTEXT: usize = 10_000;

fn root(repo: &str) -> String {
    format!("/agents/repos/{repo}/automations")
}

fn at(repo: &str, id: &str) -> String {
    format!("{}/{}", root(repo), wants::encode(id))
}

/// `Automations`, without what they ask Copilot to do.
pub fn list(repo: &str) -> Want {
    Want::One(format!("{}?per_page=100", root(repo)))
}

/// One `Automation` with all there is.
pub fn one(repo: &str, id: &str) -> Want {
    Want::One(at(repo, id))
}

/// Every `TriggerKind` there is.
pub fn trigger_kinds(repo: &str) -> Want {
    Want::One(format!("{}/available-triggers", root(repo)))
}

/// The `ToolCatalog`.
pub fn tools(repo: &str) -> Want {
    Want::One(format!("{}/available-tools", root(repo)))
}

/// The repository's `Configuration`.
pub fn configuration(repo: &str) -> Want {
    Want::One(format!("{}/configuration", root(repo)))
}

/// The `Tasks` it started.
pub fn tasks(repo: &str, id: &str) -> Want {
    Want::One(format!("{}/tasks?per_page={VERSIONS}", at(repo, id)))
}

/// Its `Revisions`, the newest first.
pub fn revisions(repo: &str, id: &str) -> Want {
    Want::One(format!("{}/revisions?per_page={VERSIONS}", at(repo, id)))
}

/// The `User` behind a number. GitHub only tells the number of who changed an automation.
pub fn user(id: u64) -> Want {
    Want::One(format!("/user/{id}"))
}

/// What to set on an automation. Only what is given changes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// `personal` or `shared`, which can't change later.
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub triggers: Option<Map<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<String>>,
    /// Empty lets GitHub choose.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
}

impl Settings {
    /// Everything an automation has, except whether it is on.
    pub fn of(automation: &Automation) -> Self {
        let Automation { name, kind, triggers, prompt, tools, model, reasoning_effort, .. } = automation.clone();
        Self {
            name: Some(name),
            enabled: None,
            kind: (!kind.is_empty()).then_some(kind),
            triggers: Some(triggers),
            prompt: Some(prompt),
            tools: Some(tools),
            model: Some(model),
            reasoning_effort: Some(reasoning_effort),
        }
    }

    /// Only what isn't the same on the automation already.
    pub fn changes(self, now: &Automation) -> Self {
        let enabled = self.enabled.filter(|on| *on != now.is_on());
        Self { enabled, kind: None, ..self.since(&Self::of(now)) }
    }

    /// Only what isn't the same in `old`. What `old` doesn't have counts as new.
    pub fn since(self, old: &Self) -> Self {
        fn new<T: PartialEq>(new: Option<T>, old: &Option<T>) -> Option<T> {
            new.filter(|value| Some(value) != old.as_ref())
        }
        Self {
            name: new(self.name, &old.name),
            enabled: new(self.enabled, &old.enabled),
            kind: new(self.kind, &old.kind),
            triggers: new(self.triggers, &old.triggers),
            prompt: new(self.prompt, &old.prompt),
            tools: new(self.tools, &old.tools),
            model: new(self.model, &old.model),
            reasoning_effort: new(self.reasoning_effort, &old.reasoning_effort),
        }
    }

    /// This, and what `other` has where this has nothing.
    pub fn or(self, other: Self) -> Self {
        Self {
            name: self.name.or(other.name),
            enabled: self.enabled.or(other.enabled),
            kind: self.kind.or(other.kind),
            triggers: self.triggers.or(other.triggers),
            prompt: self.prompt.or(other.prompt),
            tools: self.tools.or(other.tools),
            model: self.model.or(other.model),
            reasoning_effort: self.reasoning_effort.or(other.reasoning_effort),
        }
    }

    /// This, except for what `other` has too.
    pub fn without(self, other: &Self) -> Self {
        Self {
            name: self.name.filter(|_| other.name.is_none()),
            enabled: self.enabled.filter(|_| other.enabled.is_none()),
            kind: self.kind.filter(|_| other.kind.is_none()),
            triggers: self.triggers.filter(|_| other.triggers.is_none()),
            prompt: self.prompt.filter(|_| other.prompt.is_none()),
            tools: self.tools.filter(|_| other.tools.is_none()),
            model: self.model.filter(|_| other.model.is_none()),
            reasoning_effort: self.reasoning_effort.filter(|_| other.reasoning_effort.is_none()),
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    fn body(&self) -> Value {
        json!(self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutomationChange {
    Create(Settings),
    Set {
        id: String,
        settings: Settings,
    },
    /// Starts it now. This costs credits of the user's plan.
    Run {
        id: String,
        /// What Copilot should know this time.
        context: String,
    },
    Delete {
        id: String,
    },
}

impl AutomationChange {
    pub(crate) fn apply(&self, pages: &mut Pages, repo: &str) -> store::Result<()> {
        match self {
            Self::Set { id, settings } => {
                let set = |doc: &mut Value, all: bool| {
                    for (key, value) in settings.body().as_object().into_iter().flatten() {
                        // The list has no prompts.
                        if doc.is_object() && (all || key != "prompt") {
                            doc[key] = value.clone();
                        }
                    }
                };
                pages.patch(&list(repo), |doc| {
                    let all = doc["automations"].as_array_mut().into_iter().flatten();
                    all.filter(|a| a["id"].as_str() == Some(id)).for_each(|a| set(a, false));
                })?;
                pages.patch(&one(repo, id), |doc| set(doc, true))
            }
            Self::Delete { id } => pages.patch(&list(repo), |doc| {
                if let Some(all) = doc["automations"].as_array_mut() {
                    all.retain(|a| a["id"].as_str() != Some(id));
                }
            }),
            // GitHub gives both a number first.
            Self::Create(_) | Self::Run { .. } => Ok(()),
        }
    }

    pub(crate) fn send(&self, repo: &str, client: &Client) -> Result<(), ApiError> {
        let (method, path, body) = match self {
            Self::Create(settings) => (Method::POST, root(repo), Some(settings.body())),
            Self::Set { id, settings } => (Method::PATCH, at(repo, id), Some(settings.body())),
            Self::Delete { id } => (Method::DELETE, at(repo, id), None),
            Self::Run { id, context } => {
                let mut body = json!({ "event": "manual" });
                if !context.is_empty() {
                    body["context"] = context.as_str().into();
                }
                (Method::POST, format!("{}/tasks", at(repo, id)), Some(body))
            }
        };
        match client.write(method, &path, body.as_ref()) {
            Err(ApiError::Status { status: 409, .. }) if matches!(self, Self::Run { .. }) => {
                Err(ApiError::Gh("this automation has used up what it may use for now".into()))
            }
            answer => answer.map(drop),
        }
    }

    /// The others would happen twice.
    pub(crate) fn repeatable(&self) -> bool {
        matches!(self, Self::Set { .. } | Self::Delete { .. })
    }

    pub(crate) fn fine_if_gone(&self) -> bool {
        matches!(self, Self::Delete { .. })
    }

    /// Saved answers that are out of date once this is done.
    pub(crate) fn touches(&self, repo: &str) -> Vec<Want> {
        match self {
            Self::Create(_) | Self::Delete { .. } => vec![list(repo)],
            Self::Set { id, .. } => vec![list(repo), one(repo, id), revisions(repo, id)],
            Self::Run { id, .. } => vec![tasks(repo, id), agents::tasks(Some(repo), ""), agents::tasks(None, "")],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sends_only_what_is_new() {
        let now = Automation {
            id: "a".into(),
            name: "Triage".into(),
            kind: "shared".into(),
            tools: vec!["github/issue_read".into()],
            ..Default::default()
        };
        assert!(Settings::of(&now).changes(&now).is_empty());
        let mut new = Settings::of(&now);
        (new.tools, new.model) = (Some(vec![]), Some("gpt-5.4".into()));
        assert_eq!(new.changes(&now).body(), json!({ "tools": [], "model": "gpt-5.4" }));
        let off = Settings { enabled: Some(false), ..Default::default() };
        assert_eq!(off.clone().changes(&now).body(), json!({ "enabled": false }));
        assert_eq!(serde_json::from_value::<Settings>(off.body()).unwrap(), off);
    }

    #[test]
    fn an_edit_keeps_what_somebody_else_changed_meanwhile() {
        let opened = Automation { name: "Triage".into(), prompt: "Look".into(), ..Default::default() };
        let now = Automation { prompt: "Look twice".into(), ..opened.clone() };
        let old = Settings::of(&opened);
        let typed = Settings { name: Some("Sort".into()), ..old.clone() };
        assert_eq!(typed.since(&old).changes(&now).body(), json!({ "name": "Sort" }));
        // A name that GitHub refused is sent again, also if the form still opens with it.
        let refused = Settings { name: Some("Sort".into()), ..Default::default() };
        let (old, form) = (old.clone().without(&refused), refused.or(old));
        assert_eq!(form.since(&old).changes(&now).body(), json!({ "name": "Sort" }));
    }

    #[test]
    fn names_its_addresses() {
        assert_eq!(one("o/r", "a/b"), Want::One("/agents/repos/o/r/automations/a%2Fb".into()));
        assert_eq!(tasks("o/r", "a"), Want::One("/agents/repos/o/r/automations/a/tasks?per_page=30".into()));
    }
}
