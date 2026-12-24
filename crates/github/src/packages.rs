//! Packages on GitHub Packages and their versions.

use serde::{Deserialize, Serialize};

use crate::models::{User, null_default};

/// What kind of package it is. GitHub lists only one kind at a time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PackageKind {
    Npm,
    Maven,
    RubyGems,
    Docker,
    NuGet,
    #[default]
    Container,
}

impl PackageKind {
    pub const ALL: [Self; 6] = [Self::Container, Self::Npm, Self::Maven, Self::RubyGems, Self::NuGet, Self::Docker];

    /// As it is written in addresses.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Npm => "npm",
            Self::Maven => "maven",
            Self::RubyGems => "rubygems",
            Self::Docker => "docker",
            Self::NuGet => "nuget",
            Self::Container => "container",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Npm => "npm",
            Self::Maven => "Maven",
            Self::RubyGems => "RubyGems",
            Self::Docker => "Docker",
            Self::NuGet => "NuGet",
            Self::Container => "Container",
        }
    }

    pub fn parse(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.slug() == slug)
    }
}

/// The repository that a package belongs to.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct PackageRepo {
    #[serde(deserialize_with = "null_default")]
    pub full_name: String,
    #[serde(deserialize_with = "null_default")]
    pub private: bool,
    pub description: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Package {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    pub package_type: PackageKind,
    #[serde(deserialize_with = "null_default")]
    pub version_count: u64,
    /// `public`, `private` or `internal`.
    #[serde(deserialize_with = "null_default")]
    pub visibility: String,
    #[serde(deserialize_with = "null_default")]
    pub html_url: String,
    #[serde(deserialize_with = "null_default")]
    pub created_at: String,
    #[serde(deserialize_with = "null_default")]
    pub updated_at: String,
    pub owner: Option<User>,
    pub repository: Option<PackageRepo>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Tags {
    #[serde(deserialize_with = "null_default")]
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct VersionMetadata {
    pub package_type: Option<PackageKind>,
    pub container: Option<Tags>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct PackageVersion {
    #[serde(deserialize_with = "null_default")]
    pub id: u64,
    /// The version, or the digest of a container.
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    pub description: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub html_url: String,
    #[serde(deserialize_with = "null_default")]
    pub created_at: String,
    #[serde(deserialize_with = "null_default")]
    pub updated_at: String,
    pub deleted_at: Option<String>,
    pub metadata: Option<VersionMetadata>,
}

impl PackageVersion {
    /// The tags of a container's version. `None` if GitHub didn't say, which isn't the same as none.
    pub fn tags(&self) -> Option<&[String]> {
        Some(&self.metadata.as_ref()?.container.as_ref()?.tags)
    }
}
