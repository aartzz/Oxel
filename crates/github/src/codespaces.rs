//! Codespaces and the machines they run on.
pub use crate::models::Repository as Repo;
use crate::models::{User, null_default};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub enum State {
    Created,
    Queued,
    Provisioning,
    Available,
    Awaiting,
    Unavailable,
    Deleted,
    Moved,
    Shutdown,
    Archived,
    Starting,
    ShuttingDown,
    Failed,
    Exporting,
    Updating,
    Rebuilding,
    #[default]
    #[serde(other)]
    Unknown,
}
impl State {
    pub fn is_running(self) -> bool {
        self == Self::Available
    }
    pub fn is_moving(self) -> bool {
        matches!(
            self,
            Self::Created
                | Self::Queued
                | Self::Provisioning
                | Self::Awaiting
                | Self::Starting
                | Self::ShuttingDown
                | Self::Exporting
                | Self::Updating
                | Self::Rebuilding
        )
    }
    pub fn is_stopped(self) -> bool {
        matches!(self, Self::Shutdown | Self::Archived)
    }
    pub fn words(self) -> &'static str {
        match self {
            Self::Created => "Created",
            Self::Queued => "Queued",
            Self::Provisioning => "Setting up",
            Self::Available => "Active",
            Self::Awaiting => "Waiting",
            Self::Unavailable => "Unavailable",
            Self::Deleted => "Deleted",
            Self::Moved => "Moved",
            Self::Shutdown => "Stopped",
            Self::Archived => "Archived",
            Self::Starting => "Starting",
            Self::ShuttingDown => "Stopping",
            Self::Failed => "Failed",
            Self::Exporting => "Exporting",
            Self::Updating => "Updating",
            Self::Rebuilding => "Rebuilding",
            Self::Unknown => "Unknown",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Codespace {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    pub display_name: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub repository: Repo,
    #[serde(deserialize_with = "null_default")]
    pub owner: User,
    #[serde(deserialize_with = "null_default")]
    pub billable_owner: User,
    pub machine: Option<Machine>,
    pub devcontainer_path: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub created_at: String,
    #[serde(deserialize_with = "null_default")]
    pub updated_at: String,
    #[serde(deserialize_with = "null_default")]
    pub last_used_at: String,
    #[serde(deserialize_with = "null_default")]
    pub state: State,
    #[serde(deserialize_with = "null_default")]
    pub git_status: GitStatus,
    #[serde(deserialize_with = "null_default")]
    pub location: String,
    pub idle_timeout_minutes: Option<u32>,
    pub retention_period_minutes: Option<u32>,
    pub retention_expires_at: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub web_url: String,
    #[serde(deserialize_with = "null_default")]
    pub pending_operation: bool,
    pub pending_operation_disabled_reason: Option<String>,
    pub pulls_url: Option<String>,
    pub idle_timeout_notice: Option<String>,
    pub last_known_stop_notice: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct GitStatus {
    #[serde(deserialize_with = "null_default")]
    pub ahead: u64,
    #[serde(deserialize_with = "null_default")]
    pub behind: u64,
    #[serde(deserialize_with = "null_default")]
    pub has_unpushed_changes: bool,
    #[serde(deserialize_with = "null_default")]
    pub has_uncommitted_changes: bool,
    #[serde(rename = "ref")]
    pub branch: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Machine {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub display_name: String,
    #[serde(deserialize_with = "null_default")]
    pub operating_system: String,
    #[serde(deserialize_with = "null_default")]
    pub storage_in_bytes: u64,
    #[serde(deserialize_with = "null_default")]
    pub memory_in_bytes: u64,
    #[serde(deserialize_with = "null_default")]
    pub cpus: u32,
    pub prebuild_availability: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Devcontainer {
    #[serde(deserialize_with = "null_default")]
    pub path: String,
    pub name: Option<String>,
    pub display_name: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Defaults {
    pub billable_owner: Option<User>,
    #[serde(deserialize_with = "null_default")]
    pub defaults: Options,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Options {
    #[serde(deserialize_with = "null_default")]
    pub location: String,
    pub devcontainer_path: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Export {
    pub state: Option<String>,
    pub branch: Option<String>,
    pub sha: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    pub html_url: Option<String>,
}

impl Codespace {
    pub fn title(&self) -> &str {
        self.display_name.as_deref().filter(|s| !s.is_empty()).unwrap_or(&self.name)
    }
    pub fn pull_request(&self) -> Option<u64> {
        self.pulls_url.as_deref()?.trim_end_matches('/').rsplit_once("/pulls/")?.1.parse().ok()
    }
    pub fn unsaved(&self) -> Vec<String> {
        let git = &self.git_status;
        let mut work = vec![];
        if git.has_uncommitted_changes {
            work.push("changes that aren't committed".into());
        }
        match git.ahead {
            0 if git.has_unpushed_changes => work.push("commits that aren't pushed".into()),
            0 => {}
            1 => work.push("1 commit that isn't pushed".into()),
            n => work.push(format!("{n} commits that aren't pushed")),
        }
        work
    }
}

impl Machine {
    pub fn words(&self) -> String {
        let cores = if self.cpus == 1 { "core" } else { "cores" };
        format!(
            "{} {cores}, {} GB of memory, {} GB of storage",
            self.cpus,
            self.memory_in_bytes >> 30,
            self.storage_in_bytes >> 30
        )
    }
}

pub fn region(location: &str) -> &str {
    match location {
        "EastUs" => "East US",
        "WestUs2" => "West US 2",
        "WestEurope" => "West Europe",
        "SouthEastAsia" => "Southeast Asia",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn state_words() {
        for (name, words) in [
            ("Unknown", "Unknown"),
            ("Created", "Created"),
            ("Queued", "Queued"),
            ("Provisioning", "Setting up"),
            ("Available", "Active"),
            ("Awaiting", "Waiting"),
            ("Unavailable", "Unavailable"),
            ("Deleted", "Deleted"),
            ("Moved", "Moved"),
            ("Shutdown", "Stopped"),
            ("Archived", "Archived"),
            ("Starting", "Starting"),
            ("ShuttingDown", "Stopping"),
            ("Failed", "Failed"),
            ("Exporting", "Exporting"),
            ("Updating", "Updating"),
            ("Rebuilding", "Rebuilding"),
            ("Future", "Unknown"),
        ] {
            let state: State = serde_json::from_value(name.into()).unwrap();
            assert_eq!(state.words(), words);
        }
    }
    #[test]
    fn unsaved_work() {
        let mut c = Codespace::default();
        assert!(c.unsaved().is_empty());
        c.git_status.has_unpushed_changes = true;
        assert_eq!(c.unsaved(), ["commits that aren't pushed"]);
        c.git_status.ahead = 1;
        assert_eq!(c.unsaved(), ["1 commit that isn't pushed"]);
        c.git_status.has_uncommitted_changes = true;
        c.git_status.ahead = 2;
        assert_eq!(c.unsaved(), ["changes that aren't committed", "2 commits that aren't pushed"]);
    }
}
