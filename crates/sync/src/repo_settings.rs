//! Settings of a repository. Each change goes out by itself, as on github.com.

use github::{ApiError, Client, Method};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Want, code, patch::Pages, security, security::AlertKind};

/// What GitHub watches over in a repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Guard {
    PrivateReports,
    DependabotAlerts,
    DependabotFixes,
    CodeScanning,
    Secrets,
    PushProtection,
    Quality,
}

impl Guard {
    pub const ALL: [Self; 7] = [
        Self::PrivateReports,
        Self::DependabotAlerts,
        Self::DependabotFixes,
        Self::CodeScanning,
        Self::Secrets,
        Self::PushProtection,
        Self::Quality,
    ];

    /// Its name in `security_and_analysis`, for those that are there.
    fn field(self) -> Option<&'static str> {
        match self {
            Self::Secrets => Some("secret_scanning"),
            Self::PushProtection => Some("secret_scanning_push_protection"),
            _ => None,
        }
    }

    /// The answer that says whether it's on.
    pub fn want(self, repo: &str) -> Want {
        let part = match self {
            Self::PrivateReports => "private-vulnerability-reporting",
            Self::DependabotAlerts => "vulnerability-alerts",
            Self::DependabotFixes => "automated-security-fixes",
            Self::CodeScanning => "code-scanning/default-setup",
            Self::Quality => "code-quality/setup",
            Self::Secrets | Self::PushProtection => return code::repository(repo),
        };
        Want::One(format!("/repos/{repo}/{part}"))
    }

    /// Whether it's on, by the answer to `want`. `None` if the answer doesn't say so.
    pub fn is_on(self, answer: &Value) -> Option<bool> {
        match self {
            Self::DependabotAlerts => answer.as_bool(),
            Self::PrivateReports | Self::DependabotFixes => answer["enabled"].as_bool(),
            Self::CodeScanning | Self::Quality => answer["state"].as_str().map(|state| state == "configured"),
            Self::Secrets | Self::PushProtection => {
                answer["security_and_analysis"][self.field()?]["status"].as_str().map(|status| status == "enabled")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingChange {
    Guard { guard: Guard, on: bool },
}

impl SettingChange {
    pub(crate) fn apply(&self, pages: &mut Pages, repo: &str) -> store::Result<()> {
        let Self::Guard { guard, on } = self;
        pages.patch(&guard.want(repo), |doc| match guard {
            Guard::DependabotAlerts => *doc = json!(on),
            Guard::PrivateReports | Guard::DependabotFixes => doc["enabled"] = json!(on),
            Guard::CodeScanning | Guard::Quality => doc["state"] = json!(setup(*on)),
            Guard::Secrets | Guard::PushProtection => {
                if let Some(field) = guard.field()
                    && doc["security_and_analysis"].is_object()
                {
                    doc["security_and_analysis"][field] = json!({ "status": status(*on) });
                }
            }
        })
    }

    pub(crate) fn send(&self, client: &Client, repo: &str) -> Result<(), ApiError> {
        let Self::Guard { guard, on } = self;
        let path = guard.want(repo).key();
        let (method, body) = match guard {
            Guard::CodeScanning | Guard::Quality => (Method::PATCH, Some(json!({ "state": setup(*on) }))),
            Guard::Secrets | Guard::PushProtection => {
                let mut switches = json!({});
                switches[guard.field().unwrap_or_default()] = json!({ "status": status(*on) });
                (Method::PATCH, Some(json!({ "security_and_analysis": switches })))
            }
            _ if *on => (Method::PUT, None),
            _ => (Method::DELETE, None),
        };
        client.write(method, &path, body.as_ref()).map(drop)
    }

    /// One switch can turn another off, and the lists of alerts come and go with them.
    pub(crate) fn touches(&self, repo: &str) -> Vec<Want> {
        let Self::Guard { guard, .. } = self;
        let mut all = vec![guard.want(repo)];
        match guard {
            Guard::DependabotAlerts => {
                all.extend([Guard::DependabotFixes.want(repo), security::alerts(repo, AlertKind::Dependabot, true)]);
            }
            Guard::CodeScanning => all.push(security::alerts(repo, AlertKind::Code, true)),
            Guard::Secrets => all.push(security::alerts(repo, AlertKind::Secret, true)),
            Guard::Quality => all.push(security::quality(repo)),
            _ => {}
        }
        all
    }
}

fn setup(on: bool) -> &'static str {
    if on { "configured" } else { "not-configured" }
}

fn status(on: bool) -> &'static str {
    if on { "enabled" } else { "disabled" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_answer_says_whether_its_guard_is_on() {
        let repo = json!({ "security_and_analysis": { "secret_scanning": { "status": "enabled" },
            "secret_scanning_push_protection": { "status": "disabled" } } });
        assert_eq!(Guard::Secrets.is_on(&repo), Some(true));
        assert_eq!(Guard::PushProtection.is_on(&repo), Some(false));
        assert_eq!(Guard::Secrets.is_on(&json!({})), None);
        assert_eq!(Guard::DependabotAlerts.is_on(&json!(false)), Some(false));
        assert_eq!(Guard::CodeScanning.is_on(&json!({ "state": "configured" })), Some(true));
        assert_eq!(Guard::PrivateReports.is_on(&json!({ "enabled": true })), Some(true));
    }
}
