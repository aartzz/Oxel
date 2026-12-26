//! People and teams of an organization, from GraphQL and REST.

use serde::Deserialize;

use crate::{
    models::User,
    profile::{PageInfo, or_default},
};

/// Whatever was asked for is there, the rest is empty.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct OrgAnswer {
    pub organization: Option<Org>,
}

impl OrgAnswer {
    pub fn team(&self) -> Option<&Team> {
        self.organization.as_ref()?.team.as_ref()
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Org {
    #[serde(deserialize_with = "or_default")]
    pub viewer_can_administer: bool,
    #[serde(deserialize_with = "or_default")]
    pub viewer_is_a_member: bool,
    #[serde(deserialize_with = "or_default")]
    pub members_with_role: Part<Member>,
    #[serde(deserialize_with = "or_default")]
    pub teams: Part<Team>,
    pub team: Option<Team>,
}

/// One page of a list. GitHub calls the rows `edges` where it says something about how they belong here.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Part<T> {
    pub total_count: Option<u64>,
    #[serde(deserialize_with = "or_default")]
    pub page_info: PageInfo,
    #[serde(alias = "edges", deserialize_with = "or_default", bound(deserialize = "T: Deserialize<'de>"))]
    pub nodes: Vec<Option<T>>,
}

impl<T> Default for Part<T> {
    fn default() -> Self {
        Self { total_count: None, page_info: PageInfo::default(), nodes: vec![] }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Face {
    #[serde(deserialize_with = "or_default")]
    pub login: String,
    pub name: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub avatar_url: String,
}

/// Someone in an organization or a team.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Member {
    /// `ADMIN` or `MEMBER` in an organization, `MAINTAINER` or `MEMBER` in a team. GitHub tells members only.
    pub role: Option<String>,
    /// GitHub tells owners only.
    pub has_two_factor_enabled: Option<bool>,
    #[serde(deserialize_with = "or_default")]
    pub node: Face,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct TeamName {
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    #[serde(deserialize_with = "or_default")]
    pub slug: String,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Team {
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    #[serde(deserialize_with = "or_default")]
    pub slug: String,
    pub description: Option<String>,
    /// `SECRET` or `VISIBLE`.
    pub privacy: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub avatar_url: String,
    pub parent_team: Option<TeamName>,
    #[serde(deserialize_with = "or_default")]
    pub members: Part<Member>,
    #[serde(deserialize_with = "or_default")]
    pub child_teams: Part<Team>,
    #[serde(deserialize_with = "or_default")]
    pub repositories: Part<TeamRepo>,
}

/// A repository a team can reach.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct TeamRepo {
    #[serde(deserialize_with = "or_default")]
    pub permission: String,
    #[serde(deserialize_with = "or_default")]
    pub node: RepoLine,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RepoLine {
    #[serde(deserialize_with = "or_default")]
    pub name_with_owner: String,
    pub description: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub is_private: bool,
    #[serde(deserialize_with = "or_default")]
    pub is_archived: bool,
    #[serde(deserialize_with = "or_default")]
    pub updated_at: String,
}

/// Someone who was asked to join. Without a login GitHub knows only the address the invitation went to.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Invitation {
    #[serde(deserialize_with = "or_default")]
    pub id: u64,
    pub login: Option<String>,
    pub email: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub role: String,
    #[serde(deserialize_with = "or_default")]
    pub created_at: String,
    pub inviter: Option<User>,
}

/// A team in the list of all teams the signed-in user is in.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct MyTeam {
    #[serde(deserialize_with = "or_default")]
    pub slug: String,
    #[serde(deserialize_with = "or_default")]
    pub organization: MyTeamOrg,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct MyTeamOrg {
    #[serde(deserialize_with = "or_default")]
    pub login: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn someone_outside_gets_no_roles_and_nulls_cost_nothing() {
        let answer: OrgAnswer = serde_json::from_str(
            r#"{"organization": {"viewerCanAdminister": false, "membersWithRole": {"totalCount": 2, "pageInfo": null,
                "edges": [{"role": null, "hasTwoFactorEnabled": null, "node": {"login": "ada", "name": null}}, null]},
                "teams": null, "team": {"name": "Core", "members": {"totalCount": 4}, "repositories": null}}}"#,
        )
        .unwrap();
        let org = answer.organization.as_ref().unwrap();
        assert_eq!(org.members_with_role.total_count, Some(2));
        let ada = org.members_with_role.nodes[0].as_ref().unwrap();
        assert_eq!((ada.node.login.as_str(), &ada.role), ("ada", &None));
        let team = answer.team().unwrap();
        assert_eq!((team.members.total_count, team.repositories.total_count), (Some(4), None));
    }
}
