//! Reading packages: the lists, one package and its versions.

use github::packages::PackageKind;
use serde::{Deserialize, Serialize};

use crate::{Want, wants::encode};

/// Whose packages, as GitHub's addresses tell them apart.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Owner {
    /// The account that asks. Only this address also lists what was deleted.
    Me,
    User(String),
    Org(String),
}

impl Owner {
    pub fn new(login: &str, is_org: bool, viewer: &str) -> Self {
        match is_org {
            true => Self::Org(login.into()),
            false if login.eq_ignore_ascii_case(viewer) => Self::Me,
            false => Self::User(login.into()),
        }
    }

    fn path(&self) -> String {
        match self {
            Self::Me => "/user/packages".into(),
            Self::User(login) => format!("/users/{login}/packages"),
            Self::Org(login) => format!("/orgs/{login}/packages"),
        }
    }
}

/// One package.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PackageAt {
    pub owner: Owner,
    pub kind: PackageKind,
    pub name: String,
}

impl PackageAt {
    pub(crate) fn path(&self) -> String {
        format!("{}/{}/{}", self.owner.path(), self.kind.slug(), encode(&self.name))
    }
}

/// The packages of one kind. GitHub has no list of all kinds.
pub fn list(owner: &Owner, kind: PackageKind) -> Want {
    Want::rest(format!("{}?package_type={}&per_page=100", owner.path(), kind.slug()))
}

pub fn package(at: &PackageAt) -> Want {
    Want::One(at.path())
}

pub fn versions(at: &PackageAt) -> Want {
    Want::rest(format!("{}/versions?per_page=100", at.path()))
}

/// Versions that can still be restored. GitHub doesn't list them for somebody else's account.
pub fn deleted_versions(at: &PackageAt) -> Option<Want> {
    (!matches!(at.owner, Owner::User(_)))
        .then(|| Want::rest(format!("{}/versions?state=deleted&per_page=100", at.path())))
}

/// Whether an account is a person or an organization: a `User`, whose `kind` says it.
pub fn account(login: &str) -> Want {
    Want::One(format!("/users/{login}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_with_a_slash_is_one_part_of_the_address() {
        let at = PackageAt {
            owner: Owner::new("moonbase", true, "mona-dev"),
            kind: PackageKind::Container,
            name: "cli/base".into(),
        };
        assert_eq!(package(&at).key(), "/orgs/moonbase/packages/container/cli%2Fbase");
    }

    #[test]
    fn deleted_versions_of_somebody_else_are_not_asked_for() {
        let at = |login| PackageAt {
            owner: Owner::new(login, false, "mona-dev"),
            kind: PackageKind::Npm,
            name: "x".into(),
        };
        assert_eq!(deleted_versions(&at("hubot")), None);
        assert_eq!(
            deleted_versions(&at("Mona-Dev")).unwrap().key(),
            "/user/packages/npm/x/versions?state=deleted&per_page=100"
        );
    }
}
