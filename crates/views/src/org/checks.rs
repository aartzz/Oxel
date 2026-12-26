use core::prelude::v1::test;

use github::orgs::{Face, Member};
use gpui_kit::*;

use super::{
    OrgPeople, OrgTeams, TeamPage,
    people::{Filter, Shown, matches},
    permission_word,
    teams::Row,
};
use crate::{
    code::testing::{self, Opened},
    hub,
    route::TeamTab,
};

#[test]
fn what_github_does_not_tell_matches_no_filter() {
    let member = |role: Option<&str>, two_factor| Member {
        role: role.map(String::from),
        has_two_factor_enabled: two_factor,
        node: Face { login: "ada".into(), name: Some("Ada Lin".into()), ..Default::default() },
    };
    let owners = Filter { owner: Some(true), ..Default::default() };
    let others = Filter { owner: Some(false), ..Default::default() };
    let off = Filter { two_factor: Some(false), ..Default::default() };
    let unknown = member(None, None);
    assert!(matches(&unknown, "LIN ad", Filter::default()) && !matches(&unknown, "bob", Filter::default()));
    assert!(!matches(&unknown, "", owners) && !matches(&unknown, "", others) && !matches(&unknown, "", off));
    let known = member(Some("ADMIN"), Some(false));
    assert!(matches(&known, "", owners) && !matches(&known, "", others) && matches(&known, "", off));
}

#[test]
fn permissions_are_said_in_words() {
    assert_eq!(["READ", "MAINTAIN", "Release manager"].map(permission_word), ["Read", "Maintain", "Release manager"]);
}

fn names(teams: &OrgTeams) -> Vec<(String, usize)> {
    let team = |row: &Row| match row {
        Row::Team { team, depth } => Some((team.slug.clone(), *depth)),
        Row::More(_) => None,
    };
    teams.rows.iter().filter_map(team).collect()
}

#[gpui_kit::test]
fn an_owner_sees_everybody_and_a_refused_list_hides_nobody(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let _github = testing::demo(dir.path(), cx);
    let window = Opened::new(cx, |window, cx| OrgPeople::new(1, "acme".into(), window, cx));
    // The second page comes when the list is drawn to its end.
    testing::until(cx, "both pages of members", |cx| {
        window.update(cx, |page, _, cx| {
            page.members.more(cx);
            page.members.loaded && page.members.next.is_none()
        })
    });
    window.update(cx, |page, window, cx| {
        assert!(page.owner && page.member);
        assert_eq!((page.members.items.len(), page.members.total), (8, Some(8)));
        page.filter.two_factor = Some(false);
        page.arrange(cx);
        let shown: Vec<_> = page.rows.iter().map(|i| page.members.items[*i].node.login.as_str()).collect();
        assert_eq!(shown, ["omar-ui"]);
        page.filter = Filter::default();
        page.words.update(cx, |words, cx| words.set_value("ada", window, cx));
        page.arrange(cx);
        assert_eq!(page.rows.len(), 1);
        page.show(Shown::Outside, cx);
    });
    testing::until(cx, "outside collaborators", |cx| window.update(cx, |page, _, _| page.outside.is_some()));
    // Without the permission nobody asks GitHub, and the members stay.
    window.update(cx, |page, _, cx| {
        page.show(Shown::Invited, cx);
        let allowed = hub(cx).read(cx).engine.has_scope(1, "admin:org") == Some(true);
        assert!(allowed || page.invited.is_none());
        page.show(Shown::Members, cx);
        assert_eq!(page.members.items.len(), 8);
    });
}

#[gpui_kit::test]
fn teams_unfold_and_a_search_finds_nested_ones(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let _github = testing::demo(dir.path(), cx);
    let window = Opened::new(cx, |window, cx| OrgTeams::new(1, "acme".into(), window, cx));
    testing::until(cx, "the teams", |cx| window.update(cx, |page, _, _| !page.rows.is_empty()));
    window.update(cx, |page, _, cx| {
        assert_eq!(names(page), [("docs", 0), ("propulsion", 0), ("security-response", 0)].map(|(s, d)| (s.into(), d)));
        page.fold("propulsion", cx);
    });
    testing::until(cx, "the team below", |cx| window.update(cx, |page, _, _| names(page).len() == 4));
    window.update(cx, |page, _, cx| {
        assert_eq!(names(page)[2], ("flight-software".into(), 1));
        page.fold("propulsion", cx);
        assert_eq!(names(page).len(), 3);
        page.search("flight", cx);
    });
    testing::until(cx, "what the search finds", |cx| {
        window.update(cx, |page, _, _| names(page) == [("flight-software".to_string(), 0)])
    });
}

#[gpui_kit::test]
fn a_team_lists_its_people_and_one_that_is_not_shown_says_so(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let _github = testing::demo(dir.path(), cx);
    let open = |org: &'static str, slug: &'static str, tab, cx: &mut TestAppContext| {
        Opened::new(cx, move |_, cx| TeamPage::new(1, org.into(), slug.into(), tab, cx))
    };
    let window = open("acme", "propulsion", TeamTab::Members, cx);
    testing::until(cx, "the members", |cx| window.update(cx, |page, _, _| page.members.loaded && page.team.is_some()));
    window.update(cx, |page, _, _| {
        assert_eq!(page.members.items.len(), 5);
        assert_eq!(page.members.items[0].role.as_deref(), Some("MAINTAINER"));
    });
    let window = open("acme", "propulsion", TeamTab::Repositories, cx);
    testing::until(cx, "the repositories", |cx| window.update(cx, |page, _, _| page.repos.loaded));
    window.update(cx, |page, _, _| assert_eq!(page.repos.items[0].permission, "ADMIN"));
    let window = open("moonbase", "core", TeamTab::Members, cx);
    testing::until(cx, "no team", |cx| window.update(cx, |page, _, _| page.hidden));
    window.update(cx, |page, _, _| assert!(page.team.is_none()));
}
