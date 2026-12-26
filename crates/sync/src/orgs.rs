//! People and teams of an organization.

use serde_json::{Value, json};

use crate::Want;

/// What a row about a team says.
const TEAM: &str = "name slug description privacy avatarUrl parentTeam { name slug } \
                    members { totalCount } childTeams { totalCount } repositories { totalCount }";
const PAGE: &str = "totalCount pageInfo { hasNextPage endCursor }";
const FACE: &str = "node { login name avatarUrl }";

fn graph(name: &str, query: String, variables: &Value) -> Want {
    Want::Graph { name: name.into(), query, variables: variables.to_string() }
}

/// Members, fifty at a time. Who isn't a member gets the public ones, without roles.
pub fn members(org: &str, after: Option<&str>) -> Want {
    let query = format!(
        "query OrgMembers($org: String!, $after: String) {{ organization(login: $org) {{ \
         viewerCanAdminister viewerIsAMember \
         membersWithRole(first: 50, after: $after) {{ {PAGE} edges {{ role hasTwoFactorEnabled {FACE} }} }} }} }}"
    );
    graph("OrgMembers", query, &json!({ "org": org, "after": after }))
}

/// Members who show it on their profile.
pub fn public_members(org: &str) -> Want {
    Want::rest(format!("/orgs/{org}/public_members?per_page=100"))
}

/// People with a repository but without membership. For owners.
pub fn outside_collaborators(org: &str) -> Want {
    Want::rest(format!("/orgs/{org}/outside_collaborators?per_page=100"))
}

/// Invitations nobody answered yet. For owners.
pub fn invitations(org: &str) -> Want {
    Want::rest(format!("/orgs/{org}/invitations?per_page=100"))
}

/// The teams at the top of the tree, or with `search` those with such a name wherever they are.
pub fn teams(org: &str, search: &str, after: Option<&str>) -> Want {
    let search = search.trim();
    let query = format!(
        "query OrgTeams($org: String!, $search: String, $roots: Boolean!, $after: String) {{ \
         organization(login: $org) {{ viewerCanAdminister viewerIsAMember \
         teams(first: 50, after: $after, query: $search, rootTeamsOnly: $roots, \
         orderBy: {{ field: NAME, direction: ASC }}) {{ {PAGE} nodes {{ {TEAM} }} }} }} }}"
    );
    let words = (!search.is_empty()).then_some(search);
    graph("OrgTeams", query, &json!({ "org": org, "search": words, "roots": search.is_empty(), "after": after }))
}

pub fn team(org: &str, slug: &str) -> Want {
    let query = format!(
        "query OrgTeam($org: String!, $slug: String!) {{ organization(login: $org) {{ \
         viewerCanAdminister viewerIsAMember team(slug: $slug) {{ {TEAM} }} }} }}"
    );
    graph("OrgTeam", query, &json!({ "org": org, "slug": slug }))
}

fn of_team(name: &str, field: &str, org: &str, slug: &str, after: Option<&str>) -> Want {
    let query = format!(
        "query {name}($org: String!, $slug: String!, $after: String) {{ organization(login: $org) {{ \
         team(slug: $slug) {{ {field} }} }} }}"
    );
    graph(name, query, &json!({ "org": org, "slug": slug, "after": after }))
}

pub fn team_members(org: &str, slug: &str, after: Option<&str>) -> Want {
    let field = format!("members(first: 50, after: $after) {{ {PAGE} edges {{ role {FACE} }} }}");
    of_team("TeamMembers", &field, org, slug, after)
}

pub fn team_repositories(org: &str, slug: &str, after: Option<&str>) -> Want {
    let field = format!(
        "repositories(first: 50, after: $after, orderBy: {{ field: NAME, direction: ASC }}) {{ {PAGE} \
         edges {{ permission node {{ nameWithOwner description isPrivate isArchived updatedAt }} }} }}"
    );
    of_team("TeamRepositories", &field, org, slug, after)
}

/// The teams right below one.
pub fn child_teams(org: &str, slug: &str, after: Option<&str>) -> Want {
    let field = format!(
        "childTeams(first: 50, after: $after, immediateOnly: true, orderBy: {{ field: NAME, direction: ASC }}) {{ \
         {PAGE} nodes {{ {TEAM} }} }}"
    );
    of_team("ChildTeams", &field, org, slug, after)
}
