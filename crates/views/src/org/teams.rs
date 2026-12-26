//! The Teams tab of an organization: a tree, or what a search finds.

use std::{collections::HashMap, rc::Rc, time::Duration};

use github::orgs::{OrgAnswer, Team};
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{PageState, Priority, orgs as wants, wants::my_teams as my_teams_want};
use ui::{ActiveLook, Input, InputEvent, InputState, Octicon, Scrollbar, color, octicon};

use super::{FRESH, Paged, end_row, line, my_teams, team_text};
use crate::{
    bits::{hstack, icon_button, vstack},
    code::state_box,
    hub,
};

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Row {
    Team {
        team: Box<Team>,
        depth: usize,
    },
    /// The rest of the teams below this one, or of the whole list.
    More(Option<String>),
}

pub struct OrgTeams {
    account: u64,
    org: String,
    teams: Paged<Team>,
    /// Unfolded teams, by slug.
    below: HashMap<String, Paged<Team>>,
    mine: Vec<String>,
    /// `None` until GitHub said so.
    member: Option<bool>,
    pub(super) words: Entity<InputState>,
    /// What the list was asked for.
    asked: String,
    pub(super) rows: Vec<Row>,
    list: ListState,
}

fn all_teams(account: u64, org: &str, search: &str) -> Paged<Team> {
    let (org, search) = (org.to_string(), search.to_string());
    Paged::new(account, |a| a.organization.as_ref().map(|o| &o.teams), move |after| wants::teams(&org, &search, after))
}

impl OrgTeams {
    pub fn new(account: u64, org: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| match change {
            Change::Page(account, key) if *account == this.account && this.owns(key) => this.reload(cx),
            Change::Image(_) | Change::Status(..) => cx.notify(),
            _ => {}
        })
        .detach();
        let words = cx.new(|cx| InputState::new(window, cx).placeholder("Find a team…"));
        cx.subscribe(&words, |_: &mut Self, words, event: &InputEvent, cx| {
            if !matches!(event, InputEvent::Change) {
                return;
            }
            let typed = words.read(cx).value().to_string();
            // GitHub searches, so wait until the typing rests.
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(300)).await;
                let _ = this.update(cx, |this, cx| {
                    if this.words.read(cx).value().as_ref() == typed {
                        this.search(typed.trim(), cx);
                    }
                });
            })
            .detach();
        })
        .detach();
        let mut this = Self {
            account,
            teams: all_teams(account, &org, ""),
            org,
            below: HashMap::new(),
            mine: vec![],
            member: None,
            words,
            asked: String::new(),
            rows: vec![],
            list: ListState::new(0, ListAlignment::Top, px(600.)),
        };
        this.refresh(FRESH, cx);
        this.reload(cx);
        this
    }

    pub fn refresh(&self, max_age: u64, cx: &App) {
        self.teams.ask(max_age, cx);
        for teams in self.below.values() {
            teams.ask(max_age, cx);
        }
        hub(cx).read(cx).engine.want(self.account, my_teams_want(), Priority::Now, max_age);
    }

    pub fn focus_words(&self, window: &mut Window, cx: &mut App) {
        self.words.read(cx).focus_handle(cx).focus(window, cx);
    }

    fn owns(&self, key: &str) -> bool {
        self.teams.owns(key)
            || self.below.values().any(|teams| teams.owns(key))
            || key.split('#').next() == Some(my_teams_want().key().as_str())
    }

    pub(super) fn search(&mut self, words: &str, cx: &mut Context<Self>) {
        if words == self.asked {
            return;
        }
        self.asked = words.into();
        self.teams = all_teams(self.account, &self.org, words);
        self.teams.ask(FRESH, cx);
        self.reload(cx);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.teams.read(cx);
        for teams in self.below.values_mut() {
            teams.read(cx);
        }
        let first = wants::teams(&self.org, &self.asked, None);
        if let Some(answer) = hub(cx).read(cx).saved::<OrgAnswer>(self.account, &first)
            && let Some(org) = &answer.organization
        {
            self.member = Some(org.viewer_is_a_member);
        }
        self.mine = my_teams(self.account, &self.org, cx);
        self.arrange(cx);
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let mut rows = vec![];
        self.add(&self.teams, None, 0, &mut rows);
        if rows != self.rows {
            let same = rows.iter().zip(&self.rows).take_while(|(a, b)| a == b).count();
            self.list.splice(same..self.rows.len(), rows.len() - same);
            self.rows = rows;
        }
        cx.notify();
    }

    fn add(&self, teams: &Paged<Team>, of: Option<&str>, depth: usize, rows: &mut Vec<Row>) {
        for team in &teams.items {
            rows.push(Row::Team { team: Box::new(team.clone()), depth });
            // A tree can't have a circle, but nobody promised that.
            if let Some(below) = self.below.get(&team.slug).filter(|_| depth < 20 && self.asked.is_empty()) {
                self.add(below, Some(&team.slug), depth + 1, rows);
            }
        }
        if teams.next.is_some() || (of.is_some() && !teams.loaded) {
            rows.push(Row::More(of.map(String::from)));
        }
    }

    pub(super) fn fold(&mut self, slug: &str, cx: &mut Context<Self>) {
        if self.below.remove(slug).is_none() {
            let (org, of) = (self.org.clone(), slug.to_string());
            let mut teams = Paged::new(
                self.account,
                |a| a.team().map(|t| &t.child_teams),
                move |after| wants::child_teams(&org, &of, after),
            );
            teams.ask(FRESH, cx);
            teams.read(cx);
            self.below.insert(slug.into(), teams);
        }
        self.arrange(cx);
    }

    fn row(&mut self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        match self.rows.get(i) {
            Some(Row::Team { team, depth }) => {
                let can_fold = self.asked.is_empty() && team.child_teams.total_count.is_some_and(|n| n > 0);
                let open = self.below.contains_key(&team.slug);
                let (icon, name) = if open {
                    (Octicon::ChevronDown, "Hide the teams below")
                } else {
                    (Octicon::ChevronRight, "Show the teams below")
                };
                let slug = team.slug.clone();
                let fold = icon_button(SharedString::from(format!("fold-{slug}")), icon, name, p)
                    .on_click(cx.listener(move |this, _, _, cx| this.fold(&slug, cx)));
                let mine = self.mine.contains(&team.slug.to_lowercase());
                line(cx)
                    .pl(px(16. + 28. * *depth as f32))
                    .child(div().w(px(28.)).flex_none().when(can_fold, |d| d.child(fold)))
                    .child(team_text(self.account, &self.org, team, mine, cx))
                    .into_any_element()
            }
            Some(Row::More(of)) => {
                let of = of.clone();
                let state = match &of {
                    Some(slug) => self.below.get(slug).map(|t| t.state(cx)).unwrap_or_default(),
                    None => self.teams.state(cx),
                };
                let view = cx.weak_entity();
                cx.defer(move |cx| {
                    let _ = view.update(cx, |this, cx| {
                        let asked = match &of {
                            Some(slug) => this.below.get_mut(slug).is_some_and(|teams| teams.more(cx)),
                            None => this.teams.more(cx),
                        };
                        if asked {
                            this.arrange(cx);
                        }
                    });
                });
                end_row(self.account, &state, cx)
            }
            None => div().into_any_element(),
        }
    }
}

impl Render for OrgTeams {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let field = Input::new(&self.words).prefix(octicon(Octicon::Search, p.fg_muted)).aria_label("Find a team");
        let bar = hstack(8.).flex_none().pt(px(24.)).pb(px(16.)).child(div().flex_1().min_w_0().child(field));
        let page = vstack(0.).size_full().min_h_0().child(bar);
        if self.rows.is_empty() {
            let mut state = self.teams.state(cx);
            if self.teams.loaded {
                state = PageState::default();
            } else {
                state.loading |= state.error.is_none() && !self.teams.hidden;
            }
            let says = match self.member {
                // GitHub answers with an empty list instead of saying so.
                Some(false) | None => "Teams are only visible to members of the organization.",
                Some(true) if self.asked.is_empty() => "No teams yet.",
                Some(true) => "No team matches.",
            };
            let view = cx.weak_entity();
            let again = Rc::new(move |cx: &mut App| {
                let _ = view.update(cx, |this, cx| this.refresh(0, cx));
            });
            return page.child(state_box(self.account, &state, says, again, cx));
        }
        let view = cx.entity();
        let rows = list(self.list.clone(), move |i, _, cx| view.update(cx, |this, cx| this.row(i, cx))).size_full();
        page.child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .border_t_1()
                .border_color(color(p.border_default))
                .child(rows)
                .child(Scrollbar::vertical(&self.list)),
        )
    }
}
