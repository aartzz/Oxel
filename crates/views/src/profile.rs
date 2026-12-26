//! People and organizations: who they are, what they pinned, and what they did.

mod calendar;
pub mod graph;
mod lists;

use std::{collections::HashSet, rc::Rc};

use github::profile::{Contributions, ContributionsAnswer, InRepo, NewRepo, Person, Profile, ProfileAnswer, RepoCard};
use gpui_kit::{prelude::*, *};
use render::{html::Block, links::FilePlace};
use store::{Change, OutboxEntry, OutboxState};
use sync::{Action, Priority, Want, code, profile as wants};
use ui::{
    ActiveLook, Button, InputEvent, InputState, Octicon, Scrollbar, TextBetween, Tooltip, color, keep_selection,
    octicon, time,
};

use crate::{
    Page, Route, avatar,
    bits::{has_profile, hstack, language_dot, leads_to, one_line, strong, tag, vstack},
    cards::{self, Subject},
    code::{format_count, state_box},
    content::{Draw, Fold, OnFold, text_between},
    hub, picture,
    project::ProjectList,
    refused,
    route::ProfileTab,
    sign_in::SignInAgain,
};
use calendar::CalendarView;
use lists::Kind;

gpui_kit::actions!(profile, [Refresh, Filter, Leave]);

pub(crate) fn keys() -> Vec<crate::keys::Key> {
    use crate::keys::key;
    vec![
        key("cmd-r", Refresh, Some("Profile"), "Refresh", "Profile"),
        key("cmd-f", Filter, Some("Profile"), "Filter", "Profile"),
        key("escape", Leave, Some("Profile > Input"), "Go back", "Profile"),
    ]
}

/// How old a saved answer may be before it's fetched again, in seconds.
const FRESH: u64 = 60;
const SIDE: f32 = 296.;

/// Beside the name of a repository that not everyone can see.
fn private_mark(cx: &App) -> Stateful<Div> {
    let lock = octicon(Octicon::Lock, cx.palette().fg_muted).size(px(12.));
    div().id("private").role(Role::Image).aria_label("Private").flex_none().child(lock)
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Row {
    ReadmeHead,
    ReadmeBlock(usize),
    /// The boxes of the first six repositories.
    Pinned,
    Calendar,
    /// What happened in one month, counted back from the newest one shown.
    Month(usize),
    MoreMonths,
    /// A heading above the list of an organization's repositories.
    ReposHead,
    Repo(usize),
    Person(usize),
    /// Fetches the rest of a list once it comes into view.
    More,
}

pub struct ProfilePage {
    account: u64,
    login: String,
    tab: ProfileTab,
    keys: HashSet<String>,
    profile: Option<Profile>,
    readme: Vec<Block>,
    folds: HashSet<Fold>,
    /// `None` is the last twelve months.
    year: Option<i32>,
    calendar: Entity<CalendarView>,
    months: Vec<Option<Contributions>>,
    /// The pages of the list asked for so far, by what they start after.
    cursors: Vec<Option<String>>,
    /// Where the list goes on. `None` once all of it is here.
    next: Option<String>,
    loaded: bool,
    repos: Vec<RepoCard>,
    people: Vec<Person>,
    filter: Entity<InputState>,
    kind: Kind,
    language: Option<String>,
    rows: Vec<Row>,
    list: ListState,
    packages: Option<Entity<crate::PackageList>>,
    projects: Option<Entity<ProjectList>>,
    focus: FocusHandle,
}

impl ProfilePage {
    pub fn new(account: u64, login: String, tab: ProfileTab, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Find a repository…"));
        cx.subscribe(&filter, |this: &mut Self, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.arrange(cx);
            }
        })
        .detach();
        let hub = hub(cx).clone();
        cx.subscribe(&hub, |this, _, change: &Change, cx| match change {
            Change::Page(account, key) if *account == this.account && this.keys.contains(key) => this.reload(cx),
            Change::Outbox(account) if *account == this.account => cx.notify(),
            Change::Image(_) => cx.notify(),
            _ => {}
        })
        .detach();
        let projects = (tab == ProfileTab::Projects)
            .then(|| cx.new(|cx| ProjectList::new_owner(account, login.clone(), false, window, cx)));
        let mut this = Self {
            account,
            login,
            tab,
            keys: HashSet::new(),
            profile: None,
            readme: vec![],
            folds: HashSet::new(),
            year: None,
            calendar: cx.new(|_| CalendarView::default()),
            months: vec![None],
            cursors: vec![None],
            next: None,
            loaded: false,
            repos: vec![],
            people: vec![],
            filter,
            kind: Kind::All,
            language: None,
            rows: vec![],
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            packages: None,
            projects,
            focus: cx.focus_handle(),
        };
        this.ask(FRESH, cx);
        this.reload(cx);
        this
    }

    fn want(&mut self, want: Want, max_age: u64, cx: &App) {
        self.keys.insert(want.key());
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
    }

    /// Which list this tab shows, if it shows one.
    fn listed(&self) -> Option<wants::List> {
        Some(match self.tab {
            ProfileTab::Repositories => wants::List::Repositories,
            ProfileTab::Stars => wants::List::Stars,
            ProfileTab::Followers => wants::List::Followers,
            ProfileTab::Following => wants::List::Following,
            ProfileTab::People => wants::List::Members,
            ProfileTab::Overview if self.is_org() => wants::List::Repositories,
            ProfileTab::Overview | ProfileTab::Packages | ProfileTab::Projects => return None,
        })
    }

    fn is_org(&self) -> bool {
        self.profile.as_ref().is_some_and(Profile::is_org)
    }

    /// The month that is `back` months before the newest one shown.
    fn month(&self, back: usize) -> (i32, u32) {
        let (this_year, this_month) = time::month_of(time::now());
        let (year, month) = match self.year {
            Some(year) if year != this_year => (year, 12),
            _ => (this_year, this_month),
        };
        let months = year * 12 + month as i32 - 1 - back as i32;
        (months.div_euclid(12), months.rem_euclid(12) as u32 + 1)
    }

    fn ask(&mut self, max_age: u64, cx: &App) {
        let login = self.login.clone();
        self.want(wants::profile(&login), max_age, cx);
        if self.tab == ProfileTab::Overview {
            // Until it's known which of the two this is, both are asked for. One of them won't exist.
            let org = self.profile.as_ref().map(Profile::is_org);
            if org != Some(true) {
                self.want(code::readme(&format!("{login}/{login}"), ""), max_age, cx);
                self.want(wants::calendar(&login, self.year), max_age, cx);
                for back in 0..self.months.len() {
                    let (year, month) = self.month(back);
                    self.want(wants::activity(&login, year, month), max_age, cx);
                }
            }
            if org == Some(true) {
                self.want(wants::org_readme(&login), max_age, cx);
            }
        }
        if let Some(list) = self.listed() {
            for cursor in self.cursors.clone() {
                self.want(wants::list(&login, list, cursor.as_deref()), max_age, cx);
            }
        }
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let hub = hub(cx).clone();
        let (account, login) = (self.account, self.login.clone());
        let was_org = self.profile.as_ref().map(Profile::is_org);
        let saved = hub.read(cx).saved::<ProfileAnswer>(account, &wants::profile(&login));
        self.profile = saved.and_then(|answer| answer.repository_owner.clone());
        if let Some(projects) = &self.projects {
            let is_org = self.is_org();
            projects.update(cx, |list, _| list.set_is_org(is_org));
        }
        if was_org != Some(true) && self.is_org() {
            self.ask(FRESH, cx);
        }
        let hub = hub.read(cx);
        if self.tab == ProfileTab::Overview {
            let (readme, place) = if self.is_org() {
                (wants::org_readme(&login), FilePlace::new(&format!("{login}/.github"), "", "profile/README.md"))
            } else {
                let repo = format!("{login}/{login}");
                (code::readme(&repo, ""), FilePlace::new(&repo, "", "README.md"))
            };
            let readme = hub.store.page(account, &readme.key()).ok().flatten();
            let readme = readme.map(|page| render::html::parse_at(&page.body, Some(&place)));
            self.readme = readme.unwrap_or_default();
            let months = (0..self.months.len()).map(|back| {
                let (year, month) = self.month(back);
                let answer = hub.saved::<ContributionsAnswer>(account, &wants::activity(&login, year, month))?;
                answer.user.as_ref().map(|u| u.contributions_collection.clone())
            });
            self.months = months.collect();
            let days = hub.saved::<ContributionsAnswer>(account, &wants::calendar(&login, self.year));
            let days =
                days.and_then(|a| a.user.as_ref().map(|u| u.contributions_collection.contribution_calendar.clone()));
            let year = self.year;
            self.calendar.clone().update(cx, |view, cx| view.set(days, year, cx));
        }
        self.read_list(cx);
        self.arrange(cx);
    }

    /// Shows the squares and activity of another year.
    fn set_year(&mut self, year: Option<i32>, cx: &mut Context<Self>) {
        self.year = year;
        self.months = vec![None];
        self.ask(FRESH, cx);
        self.reload(cx);
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let mut rows = vec![];
        if self.tab == ProfileTab::Overview
            && let Some(profile) = &self.profile
        {
            if !self.readme.is_empty() {
                rows.push(Row::ReadmeHead);
                rows.extend((0..self.readme.len()).map(Row::ReadmeBlock));
            }
            if profile.item_showcase.items.iter().any(|r| !r.name_with_owner.is_empty()) {
                rows.push(Row::Pinned);
            }
            if profile.is_org() {
                rows.push(Row::ReposHead);
            } else {
                rows.push(Row::Calendar);
                rows.extend((0..self.months.len()).map(Row::Month));
                rows.push(Row::MoreMonths);
            }
        }
        if self.listed().is_some_and(wants::List::is_people) {
            rows.extend((0..self.people.len()).map(Row::Person));
        } else if self.listed().is_some() {
            rows.extend(self.shown_repos(cx).into_iter().map(Row::Repo));
        }
        if self.next.is_some() {
            rows.push(Row::More);
        }
        // Something further down can change without moving what is being read.
        if rows != self.rows {
            let same = rows.iter().zip(&self.rows).take_while(|(a, b)| a == b).count();
            self.list.splice(same..self.rows.len(), rows.len() - same);
            self.rows = rows;
        }
        self.list.remeasure();
        cx.notify();
    }

    // Drawing

    fn box_label(text: impl Into<SharedString>) -> Div {
        div().text_size(px(16.)).child(text.into())
    }

    /// One line in the column about someone: an icon and what it says.
    fn fact(icon: Octicon, text: impl IntoElement, cx: &App) -> Div {
        let p = cx.palette();
        hstack(8.)
            .text_size(px(14.))
            .child(octicon(icon, p.fg_muted))
            .child(div().min_w_0().flex_1().truncate().child(text))
    }

    /// A web address someone put on their profile. Some write it without `https://`.
    fn link(&self, id: impl Into<ElementId>, icon: Octicon, text: String, url: String, cx: &App) -> AnyElement {
        let p = cx.palette();
        let url = if url.contains(':') { url } else { format!("https://{url}") };
        let account = self.account;
        Self::fact(icon, text.clone(), cx)
            .id(id)
            .role(Role::Link)
            .aria_label(text)
            .cursor_pointer()
            .hover(|s| s.text_color(color(p.fg_link)))
            .on_click(move |e, _, cx| {
                crate::open_link(account, &url, e.modifiers().platform, cx);
            })
            .into_any_element()
    }

    fn facts(&self, profile: &Profile, cx: &App) -> Vec<AnyElement> {
        let some = |text: &Option<String>| text.clone().filter(|t| !t.trim().is_empty());
        let mut out: Vec<AnyElement> = vec![];
        if let Some(company) = some(&profile.company) {
            // `@acme` is a link, as on github.com.
            let org = company.strip_prefix('@').filter(|rest| !rest.contains([' ', '@', '/']));
            out.push(match org {
                Some(org) => {
                    let line = Self::fact(Octicon::Organization, strong(company.clone()), cx).id("company");
                    leads_to(line.aria_label(company.clone()), self.account, Route::profile(org)).into_any_element()
                }
                None => Self::fact(Octicon::Organization, company.clone(), cx).into_any_element(),
            });
        }
        if let Some(location) = some(&profile.location) {
            out.push(Self::fact(Octicon::Location, location, cx).into_any_element());
        }
        if let Some(email) = some(&profile.email) {
            out.push(self.link("email", Octicon::Mail, email.clone(), format!("mailto:{email}"), cx));
        }
        if let Some(url) = some(&profile.website_url) {
            let short = url.trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/');
            out.push(self.link("website", Octicon::Link, short.into(), url.clone(), cx));
        }
        if let Some(name) = some(&profile.twitter_username) {
            out.push(self.link("x", Octicon::Mention, format!("@{name}"), format!("https://x.com/{name}"), cx));
        }
        for (i, social) in profile.social_accounts.iter().enumerate().filter(|(_, s)| s.provider != "TWITTER") {
            let text = if social.display_name.is_empty() { &social.url } else { &social.display_name };
            out.push(self.link(("social", i), Octicon::Link, text.clone(), social.url.clone(), cx));
        }
        out
    }

    fn follow_button(&self, profile: &Profile, full_width: bool, cx: &App) -> Button {
        let can_follow = hub(cx).read(cx).engine.has_scope(self.account, "user:follow") == Some(true);
        let button = Button::new("follow").when(full_width, |b| b.w_full());
        if can_follow {
            let following = profile.viewer_is_following;
            let (account, login) = (self.account, self.login.clone());
            button.label(if following { "Unfollow" } else { "Follow" }).on_click(move |_, _, cx| {
                let _ = hub(cx).read(cx).engine.act(account, Action::Follow { login: login.clone(), on: !following });
            })
        } else {
            button
                .label("Follow")
                .tooltip("Sign in again to give Oxel permission to follow")
                .on_click(|_, window, cx| window.dispatch_action(Box::new(SignInAgain::default()), cx))
        }
    }

    /// The column on the left of a person's profile.
    fn side(&self, profile: &Profile, cx: &App) -> AnyElement {
        let p = cx.palette();
        let small = self.tab != ProfileTab::Overview;
        let route = |tab| Route::Profile { login: self.login.clone(), tab };
        let people = |id: &'static str, count: u64, label: &'static str, tab| {
            let text = hstack(4.)
                .id(id)
                .aria_label(format!("{count} {label}"))
                .child(strong(format_count(count)))
                .child(div().text_color(color(p.fg_muted)).child(label))
                .hover(|s| s.text_color(color(p.fg_link)));
            leads_to(text, self.account, route(tab))
        };
        let status = profile.status.as_ref().filter(|s| s.message.is_some() || !s.emoji().is_empty());
        let status = status.map(|status| {
            let emoji = status.emoji();
            hstack(8.)
                .px(px(10.))
                .py(px(6.))
                .rounded(px(6.))
                .border_1()
                .border_color(color(p.border_default))
                .text_size(px(12.))
                .child(if emoji.is_empty() {
                    octicon(Octicon::Smiley, p.fg_muted).into_any_element()
                } else {
                    div().flex_none().text_size(px(14.)).child(emoji).into_any_element()
                })
                .child(div().min_w_0().child(status.message.clone().unwrap_or_default()))
                .when(status.indicates_limited_availability, |d| {
                    d.child(tag("Busy", p.fg_attention, p.border_attention_muted))
                })
        });
        let action = if profile.is_viewer {
            let page = "https://github.com/settings/profile";
            crate::outside("edit-profile", "Edit profile", crate::Gap::EditProfile, page).w_full()
        } else {
            self.follow_button(profile, true, cx)
        };
        let orgs: Vec<_> = profile
            .organizations
            .iter()
            .enumerate()
            .map(|(i, org)| {
                let name = org.name.clone().unwrap_or_else(|| org.login.clone());
                let tip = name.clone();
                let square = div()
                    .id(("org", i))
                    .aria_label(name)
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx));
                leads_to(square, self.account, Route::profile(&org.login)).child(picture(
                    self.account,
                    &org.avatar_url,
                    32.,
                    6.,
                    cx,
                ))
            })
            .collect();
        let size = if small { 96. } else { SIDE - 36. };
        vstack(16.)
            .id("about")
            .w(px(SIDE))
            .h_full()
            .flex_none()
            .overflow_y_scroll()
            .pt(px(24.))
            .pb(px(32.))
            .child(
                div()
                    .size(px(size))
                    .flex_none()
                    .rounded_full()
                    .border_1()
                    .border_color(color(p.border_default))
                    .child(avatar(self.account, &profile.avatar_url, size - 2., cx)),
            )
            .child(
                vstack(0.)
                    .child(
                        div()
                            .text_size(px(24.))
                            .line_height(px(30.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(profile.shown_name().to_string()),
                    )
                    .child(
                        hstack(6.)
                            .flex_wrap()
                            .text_size(px(20.))
                            .line_height(px(26.))
                            .font_weight(FontWeight::LIGHT)
                            .text_color(color(p.fg_muted))
                            .child(profile.login.clone())
                            .children(profile.pronouns.clone().filter(|t| !t.is_empty()).map(|t| format!("· {t}"))),
                    ),
            )
            .children(status)
            .children(profile.bio.clone().filter(|b| !b.trim().is_empty()).map(|bio| div().child(bio)))
            .child(action)
            .child(
                hstack(4.)
                    .text_size(px(14.))
                    .child(octicon(Octicon::People, p.fg_muted))
                    .child(people("followers", profile.followers.total_count, "followers", ProfileTab::Followers))
                    .child(div().text_color(color(p.fg_muted)).child("·"))
                    .child(people("following", profile.following.total_count, "following", ProfileTab::Following)),
            )
            .child(
                leads_to(
                    hstack(4.).id("gists").aria_label("Gists").hover(|s| s.text_color(color(p.fg_link))),
                    self.account,
                    Route::Gists {
                        // The user's own list has the secret ones too.
                        login: if profile.is_viewer { String::new() } else { self.login.clone() },
                        tab: Default::default(),
                    },
                )
                .child(octicon(Octicon::CodeSquare, p.fg_muted))
                .child("Gists"),
            )
            .child(vstack(4.).children(self.facts(profile, cx)).when(profile.is_following_viewer, |d| {
                d.child(div().pt(px(4.)).flex().child(tag("Follows you", p.fg_muted, p.border_default)))
            }))
            .when(!orgs.is_empty(), |d| {
                d.child(
                    vstack(8.)
                        .pt(px(16.))
                        .border_t_1()
                        .border_color(color(p.border_muted))
                        .child(strong("Organizations"))
                        .child(hstack(6.).flex_wrap().children(orgs)),
                )
            })
            .into_any_element()
    }

    /// What is above an organization's page.
    fn org_head(&self, profile: &Profile, cx: &App) -> AnyElement {
        let p = cx.palette();
        let facts = self.facts(profile, cx).into_iter().map(|fact| div().max_w(px(280.)).flex_none().child(fact));
        hstack(20.)
            .flex_none()
            .py(px(24.))
            .child(picture(self.account, &profile.avatar_url, 88., 8., cx))
            .child(
                vstack(4.)
                    .min_w_0()
                    .flex_1()
                    .child(
                        hstack(8.)
                            .child(
                                div()
                                    .text_size(px(24.))
                                    .line_height(px(30.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(profile.shown_name().to_string()),
                            )
                            .when(profile.is_verified, |d| {
                                d.child(tag("Verified", p.fg_success, p.border_success_muted))
                            })
                            .child(div().flex_1())
                            .child(self.follow_button(profile, false, cx)),
                    )
                    .children(
                        profile
                            .description
                            .clone()
                            .filter(|t| !t.is_empty())
                            .map(|t| div().text_color(color(p.fg_muted)).child(t)),
                    )
                    .child(hstack(16.).flex_wrap().pt(px(4.)).children(facts)),
            )
            .into_any_element()
    }

    /// Who works there, and in which languages.
    fn org_side(&self, profile: &Profile, cx: &App) -> AnyElement {
        let p = cx.palette();
        let faces = profile.members_with_role.nodes.iter().flatten().enumerate().map(|(i, person)| {
            let tip = person.login.clone();
            let face = div().id(("member", i)).aria_label(person.login.clone());
            let face = face.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx));
            let face = leads_to(face, self.account, Route::profile(&person.login)).child(avatar(
                self.account,
                &person.avatar_url,
                35.,
                cx,
            ));
            if has_profile(&person.login) {
                cards::pointed(face, self.account, Subject::Person { login: person.login.clone() })
            } else {
                face
            }
        });
        let mut languages: Vec<(String, u32, usize)> = vec![];
        for language in self.repos.iter().filter_map(|r| r.primary_language.as_ref()) {
            match languages.iter_mut().find(|l| l.0 == language.name) {
                Some(known) => known.2 += 1,
                None => languages.push((language.name.clone(), language.hex().unwrap_or(p.fg_muted), 1)),
            }
        }
        languages.sort_by_key(|l| std::cmp::Reverse(l.2));
        let people = hstack(6.).id("all-people").aria_label("People").child(strong("People"));
        let people =
            leads_to(people, self.account, Route::Profile { login: self.login.clone(), tab: ProfileTab::People })
                .child(crate::bits::counter(profile.members_with_role.total_count, p))
                .hover(|s| s.text_color(color(p.fg_link)));
        let any = profile.members_with_role.total_count > 0;
        vstack(20.)
            .w(px(SIDE))
            .flex_none()
            .pt(px(4.))
            .when(any, |d| {
                d.child(
                    vstack(12.)
                        .pb(px(20.))
                        .border_b_1()
                        .border_color(color(p.border_muted))
                        .child(people)
                        .child(hstack(6.).flex_wrap().children(faces)),
                )
            })
            .when(!languages.is_empty(), |d| {
                let names = languages.into_iter().take(6).map(|(name, hex, _)| language_dot(&name, hex));
                d.child(
                    vstack(12.)
                        .child(strong("Top languages"))
                        .child(hstack(12.).flex_wrap().text_size(px(12.)).children(names)),
                )
            })
            .into_any_element()
    }

    /// The little boxes of pinned or popular repositories.
    fn pinned(&self, profile: &Profile, width: f32, cx: &App) -> AnyElement {
        let p = cx.palette();
        let showcase = &profile.item_showcase;
        let boxes = showcase.items.iter().filter(|r| !r.name_with_owner.is_empty()).enumerate().map(|(i, repo)| {
            let own = repo.name_with_owner.split('/').next() == Some(&*self.login);
            let name = if own { repo.name().to_string() } else { repo.name_with_owner.clone() };
            let link = div().id(("pin", i)).aria_label(repo.name_with_owner.clone()).min_w_0().truncate();
            let link = cards::pointed(
                leads_to(link, self.account, Route::Repo(repo.name_with_owner.clone()))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(p.fg_link))
                    .hover(|s| s.underline())
                    .child(name),
                self.account,
                Subject::Repo { repo: repo.name_with_owner.clone() },
            );
            vstack(8.)
                .min_w_0()
                .h(px(128.))
                .p(px(16.))
                .rounded(px(6.))
                .border_1()
                .border_color(color(p.border_default))
                .child(hstack(8.).child(octicon(Octicon::Repo, p.fg_muted)).child(link).child(tag(
                    repo.visibility(),
                    p.fg_muted,
                    p.border_default,
                )))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .line_clamp(2)
                        .text_ellipsis()
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(color(p.fg_muted))
                        .child(one_line(repo.description.as_deref().unwrap_or_default())),
                )
                .child(lists::numbers(repo, cx))
        });
        let heading = if showcase.has_pinned_items { "Pinned" } else { "Popular repositories" };
        vstack(8.)
            .pb(px(24.))
            .child(Self::box_label(heading))
            .child(div().grid().grid_cols(if width < 520. { 1 } else { 2 }).gap(px(16.)).children(boxes))
            .into_any_element()
    }

    fn calendar_row(&self, profile: &Profile, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let this_year = time::month_of(time::now()).0;
        let years: Vec<_> = profile
            .contributions_collection
            .contribution_years
            .iter()
            .map(|&year| {
                let on = self.year.unwrap_or(this_year) == year;
                div()
                    .id(("year", year as usize))
                    .role(Role::Button)
                    .aria_label(year.to_string())
                    .aria_selected(on)
                    .w(px(96.))
                    .px(px(16.))
                    .py(px(6.))
                    .rounded(px(6.))
                    .text_size(px(12.))
                    .cursor_pointer()
                    .map(|d| match on {
                        true => d.bg(color(p.bg_accent_emphasis)).text_color(color(p.fg_on_emphasis)),
                        false => d.text_color(color(p.fg_muted)).hover(|s| s.bg(color(p.control_transparent_bg_hover))),
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_year((year != this_year).then_some(year), cx);
                    }))
                    .child(year.to_string())
            })
            .collect();
        let beside = width > 700. && !years.is_empty();
        let room = if beside { width - 120. } else { width };
        self.calendar.update(cx, |view, _| view.width = room);
        div()
            .flex()
            .gap(px(24.))
            .pb(px(24.))
            .child(div().w(px(room)).flex_none().child(self.calendar.clone()))
            .when(beside, |d| d.child(vstack(4.).children(years)))
            .into_any_element()
    }

    /// A line of what happened in a month, with the repositories it happened in.
    fn event(&self, icon: Octicon, text: String, details: Vec<AnyElement>, cx: &App) -> AnyElement {
        let p = cx.palette();
        div()
            .relative()
            .flex()
            .gap(px(12.))
            .pb(px(20.))
            .child(div().absolute().left(px(15.)).top_0().bottom_0().w(px(2.)).bg(color(p.border_muted)))
            .child(
                div()
                    .size(px(32.))
                    .flex_none()
                    .rounded_full()
                    .border_2()
                    .border_color(color(p.bg_default))
                    .bg(color(p.timeline_badge_bg))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(octicon(icon, p.fg_muted)),
            )
            .child(
                vstack(8.).flex_1().min_w_0().pt(px(4.)).child(div().text_size(px(16.)).child(text)).children(details),
            )
            .into_any_element()
    }

    fn repo_link(&self, id: impl Into<ElementId>, repo: &str, cx: &App) -> Stateful<Div> {
        let p = cx.palette();
        let link = div().id(id).aria_label(repo.to_string()).min_w_0().truncate();
        cards::pointed(
            leads_to(link, self.account, Route::Repo(repo.into()))
                .text_color(color(p.fg_link))
                .hover(|s| s.underline())
                .child(repo.to_string()),
            self.account,
            Subject::Repo { repo: repo.into() },
        )
    }

    /// Whether to offer a new sign-in in this month: GitHub names the viewer's private repositories
    /// only with a permission that Oxel didn't ask for at first. Said once, in the newest month.
    fn names_need_sign_in(&self, back: usize, cx: &App) -> bool {
        let hides = |m: &Option<Contributions>| m.as_ref().is_some_and(|m| m.restricted_contributions_count > 0);
        self.profile.as_ref().is_some_and(|p| p.is_viewer)
            && self.months.iter().position(hides) == Some(back)
            && hub(cx).read(cx).engine.has_scope(self.account, "read:user") == Some(false)
    }

    fn month_row(&self, back: usize, cx: &App) -> AnyElement {
        let p = cx.palette();
        let (year, month) = self.month(back);
        let title = hstack(8.)
            .pb(px(16.))
            .text_size(px(12.))
            .child(strong(time::month_name(year, month)))
            .child(div().flex_1().h(px(1.)).bg(color(p.border_muted)));
        let plural = |n: u64, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
        let several = |n: u64, one: &str, many: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {many}") };
        let mut events = vec![];
        if let Some(did) = self.months.get(back).and_then(Option::as_ref) {
            let sum = |rows: &[InRepo]| rows.iter().map(|r| r.contributions.total_count).sum::<u64>();
            let rows = |kind: usize, rows: &[InRepo], one: &str, bar: bool| -> Vec<AnyElement> {
                let most = rows.iter().map(|r| r.contributions.total_count).max().unwrap_or(1).max(1);
                let line = |(i, row): (usize, &InRepo)| {
                    let n = row.contributions.total_count;
                    let id = SharedString::from(format!("did-{back}-{kind}-{i}"));
                    hstack(8.)
                        .text_size(px(14.))
                        .child(self.repo_link(id, &row.repository.name_with_owner, cx))
                        .when(row.repository.is_private, |d| d.child(private_mark(cx)))
                        .child(div().flex_none().text_size(px(12.)).text_color(color(p.fg_muted)).child(plural(n, one)))
                        .child(div().flex_1())
                        .when(bar, |d| {
                            let share = (n as f32 / most as f32).max(0.03);
                            let bar = div().h(px(8.)).rounded(px(2.)).w(px(160. * share));
                            d.child(div().flex_none().w(px(160.)).child(bar.bg(color(p.button_primary_bg_rest))))
                        })
                        .into_any_element()
                };
                rows.iter().enumerate().map(line).collect()
            };
            let commits = &did.commit_contributions_by_repository;
            if !commits.is_empty() {
                let text = format!(
                    "Created {} in {}",
                    plural(sum(commits), "commit"),
                    several(commits.len() as u64, "repository", "repositories")
                );
                events.push(self.event(Octicon::RepoPush, text, rows(0, commits, "commit", true), cx));
            }
            let made = &did.repository_contributions;
            if made.total_count > 0 {
                let line = |(i, new): (usize, &NewRepo)| {
                    let repo = &new.repository;
                    let id = SharedString::from(format!("made-{back}-{i}"));
                    let language = repo.primary_language.as_ref();
                    let when = time::day(&new.occurred_at).unwrap_or_default();
                    hstack(8.)
                        .text_size(px(14.))
                        .child(octicon(if repo.is_fork { Octicon::RepoForked } else { Octicon::Repo }, p.fg_muted))
                        .child(self.repo_link(id, &repo.name_with_owner, cx))
                        .when(repo.is_private, |d| d.child(private_mark(cx)))
                        .child(div().flex_1())
                        .children(
                            language.map(|l| language_dot(&l.name, l.hex().unwrap_or(p.fg_muted)).text_size(px(12.))),
                        )
                        .child(div().flex_none().text_size(px(12.)).text_color(color(p.fg_muted)).child(when))
                        .into_any_element()
                };
                let lines = made.nodes.iter().flatten().enumerate().map(line).collect();
                let text = format!("Created {}", several(made.total_count, "repository", "repositories"));
                events.push(self.event(Octicon::Repo, text, lines, cx));
            }
            let kinds = [
                (Octicon::GitPullRequest, "Opened", "pull request", &did.pull_request_contributions_by_repository),
                (Octicon::Eye, "Reviewed", "pull request", &did.pull_request_review_contributions_by_repository),
                (Octicon::IssueOpened, "Opened", "issue", &did.issue_contributions_by_repository),
            ];
            for (kind, (icon, verb, what, list)) in kinds.into_iter().enumerate().filter(|(_, k)| !k.3.is_empty()) {
                let repos = several(list.len() as u64, "repository", "repositories");
                let text = format!("{verb} {} in {repos}", plural(sum(list), what));
                events.push(self.event(icon, text, rows(kind + 1, list, what, false), cx));
            }
            let hidden = did.restricted_contributions_count;
            if hidden > 0 {
                let text = format!("{} in private repositories", plural(hidden, "contribution"));
                let hint = self.names_need_sign_in(back, cx).then(|| {
                    div()
                        .id("sign-in-again")
                        .role(Role::Button)
                        .aria_label("Sign in again")
                        .cursor_pointer()
                        .text_color(color(p.fg_link))
                        .hover(|s| s.underline())
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(SignInAgain::default()), cx))
                        .child("Sign in again to see which ones")
                        .into_any_element()
                });
                events.push(self.event(Octicon::Lock, text, hint.into_iter().collect(), cx));
            }
            if events.is_empty() {
                let text = format!("{} had no activity during this period.", self.login);
                let text = div().pb(px(20.)).text_center().text_color(color(p.fg_muted)).child(text);
                events.push(text.into_any_element());
            }
        } else {
            let text = div().pb(px(20.)).text_center().text_color(color(p.fg_muted)).child("Loading…");
            events.push(text.into_any_element());
        }
        let first = (back == 0).then(|| div().pb(px(12.)).child(Self::box_label("Contribution activity")));
        vstack(0.).children(first).child(title).children(events).into_any_element()
    }

    fn row(&mut self, index: usize, width: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let (Some(row), Some(profile)) = (self.rows.get(index).copied(), &self.profile) else {
            return div().into_any_element();
        };
        match row {
            Row::ReadmeHead => {
                let from = if profile.is_org() { "README.md".into() } else { format!("{} / README.md", self.login) };
                hstack(6.)
                    .px(px(24.))
                    .pt(px(16.))
                    .pb(px(12.))
                    .rounded_t(px(6.))
                    .border_1()
                    .border_b_0()
                    .border_color(color(p.border_default))
                    .text_size(px(12.))
                    .font_family(cx.look().code_font.clone())
                    .child(from)
                    .into_any_element()
            }
            Row::ReadmeBlock(b) => {
                let Some(block) = self.readme.get(b) else { return div().into_any_element() };
                let last = b + 1 == self.readme.len();
                let view = cx.weak_entity();
                let on_fold: OnFold = Rc::new(move |fold, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if !this.folds.remove(&fold) {
                            this.folds.insert(fold);
                        }
                        this.list.remeasure();
                        cx.notify();
                    });
                });
                let mut draw = Draw::new(self.account, 2, &self.folds, on_fold, width - 50.).document().at(b, b as u64);
                div()
                    .when(last, |d| d.pb(px(24.)))
                    .child(
                        div()
                            // Without this a heading's margin leaks out, and with it the border ends.
                            .flex()
                            .flex_col()
                            .px(px(24.))
                            .pb(px(16.))
                            .border_l_1()
                            .border_r_1()
                            .border_color(color(p.border_default))
                            .when(last, |d| d.border_b_1().rounded_b(px(6.)).pb(px(24.)))
                            .child(draw.block(block, Some(window), cx)),
                    )
                    .into_any_element()
            }
            Row::Pinned => self.pinned(profile, width, cx),
            Row::Calendar => self.calendar_row(profile, width, cx),
            Row::Month(back) => self.month_row(back, cx),
            Row::MoreMonths => div()
                .pb(px(32.))
                .child(Button::new("more-months").w_full().label("Show more activity").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.months.push(None);
                        this.ask(FRESH, cx);
                        this.reload(cx);
                    },
                )))
                .into_any_element(),
            Row::ReposHead => {
                let all = Route::Profile { login: self.login.clone(), tab: ProfileTab::Repositories };
                let link = hstack(6.).id("all-repos").aria_label("All repositories").text_color(color(p.fg_link));
                hstack(8.)
                    .pb(px(4.))
                    .child(Self::box_label("Repositories"))
                    .child(div().flex_1())
                    .child(leads_to(link, self.account, all).hover(|s| s.underline()).child("View all"))
                    .into_any_element()
            }
            Row::Repo(i) => self.repo_row(i, cx),
            Row::Person(i) => self.person_row(i, cx),
            Row::More => {
                self.load_more(cx);
                div().py(px(20.)).flex().justify_center().child(ui::Spinner::new()).into_any_element()
            }
        }
    }

    fn refused_follows(&self, cx: &App) -> Vec<(OutboxEntry, String)> {
        let store = &hub(cx).read(cx).store;
        let entries = store.outbox(Some(self.account)).unwrap_or_default();
        entries
            .into_iter()
            .filter(|e| e.state == OutboxState::Failed)
            .filter_map(|entry| {
                let Action::Follow { login, on } = serde_json::from_str(&entry.action).ok()? else {
                    return None;
                };
                if !login.eq_ignore_ascii_case(&self.login) {
                    return None;
                }
                let label = if on {
                    format!("Couldn't follow {}", self.login)
                } else {
                    format!("Couldn't unfollow {}", self.login)
                };
                Some((entry, label))
            })
            .collect()
    }

    fn nothing_yet(&self, cx: &mut Context<Self>) -> AnyElement {
        let hub = hub(cx).read(cx);
        let key = wants::profile(&self.login).key();
        let answered = hub.saved::<ProfileAnswer>(self.account, &wants::profile(&self.login)).is_some();
        let state = hub.engine.page_state(self.account, &key);
        let empty = if answered { "There is nobody with this name on GitHub." } else { "Nothing here yet." };
        let view = cx.weak_entity();
        let again = Rc::new(move |cx: &mut App| {
            let _ = view.update(cx, |this, cx| {
                this.ask(0, cx);
                cx.notify();
            });
        });
        state_box(self.account, &state, empty, again, cx)
    }
}

impl Focusable for ProfilePage {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        if self.profile.is_some()
            && let Some(projects) = &self.projects
        {
            return projects.focus_handle(cx);
        }
        self.focus.clone()
    }
}

impl Page for ProfilePage {
    fn route(&self) -> Option<Route> {
        Some(Route::Profile { login: self.login.clone(), tab: self.tab })
    }

    fn title(&self, _: &App) -> SharedString {
        match &self.profile {
            Some(profile) if profile.shown_name() != self.login => {
                format!("{} ({})", self.login, profile.shown_name()).into()
            }
            _ => self.login.clone().into(),
        }
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        let icon = if self.is_org() { Octicon::Organization } else { Octicon::Person };
        (icon, cx.palette().fg_muted)
    }

    fn picture(&self, _: &App) -> Option<(u64, String, bool)> {
        self.profile.as_ref().map(|p| (self.account, p.avatar_url.clone(), p.is_org()))
    }
}

impl Render for ProfilePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let page = div()
            .id("profile")
            .key_context("Profile")
            .track_focus(&self.focus)
            .size_full()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.ask(0, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Filter, window, cx| {
                if this.has_filter() {
                    this.filter.read(cx).focus_handle(cx).focus(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Leave, window, cx| this.focus.clone().focus(window, cx)));
        let Some(profile) = self.profile.clone() else {
            return page.flex().flex_col().child(self.nothing_yet(cx));
        };
        // The same sizes as github.com: at most 1280 wide, with a column on one side.
        let whole = (f32::from(window.viewport_size().width) - 64.).clamp(320., 1216.);
        let org = profile.is_org();
        let side = if org { self.tab == ProfileTab::Overview && whole > 900. } else { whole > 640. };
        let width = if side { whole - SIDE - 24. } else { whole };
        let view = cx.entity();
        let rows = list(self.list.clone(), move |i, window, cx| {
            view.update(cx, |this, cx| div().w(px(width)).child(this.row(i, width, window, cx)).into_any_element())
        })
        .size_full();
        let view = cx.entity();
        let between: TextBetween = Rc::new(move |from, to, cx| {
            let this = view.read(cx);
            text_between(from, to, cx, |b| {
                let draw = Draw::new(this.account, 2, &this.folds, Rc::new(|_, _, _| {}), 0.).document();
                Some((draw.at(b as usize, b), this.readme.get(b as usize)?))
            })
        });
        let rows = keep_selection(format!("profile {}", self.login), between, rows);
        let main = if self.tab == ProfileTab::Packages {
            let packages = self.packages.get_or_insert_with(|| {
                cx.new(|cx| crate::PackageList::new(self.account, self.login.clone(), None, Some(org), window, cx))
            });
            vstack(0.).w(px(width)).flex_none().h_full().min_h_0().pt(px(24.)).child(packages.clone())
        } else if let Some(projects) = &self.projects {
            vstack(0.).w(px(width)).flex_none().h_full().min_h_0().pt(px(24.)).child(projects.clone())
        } else {
            vstack(0.)
                .w(px(width))
                .flex_none()
                .h_full()
                .min_h_0()
                .when(self.tab != ProfileTab::Overview, |d| d.child(self.list_bar(cx)))
                .child(match self.empty_list(cx) {
                    Some(empty) => empty,
                    None => div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .when(self.tab == ProfileTab::Overview && !org, |d| d.pt(px(24.)))
                        .child(rows)
                        .into_any_element(),
                })
        };
        let refused_strip = refused::banners(&self.refused_follows(cx), cx)
            .map(|strip| div().flex_none().w(px(whole)).pt(px(16.)).child(strip));
        page.flex()
            .flex_col()
            .items_center()
            .relative()
            .when(org, |d| {
                let head = div().w_full().flex().justify_center().border_b_1().border_color(color(p.border_muted));
                d.child(head.child(div().w(px(whole)).child(self.org_head(&profile, cx))))
            })
            .children(refused_strip)
            .child(
                div()
                    .w(px(whole))
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .gap(px(24.))
                    .when(org && self.tab == ProfileTab::Overview, |d| d.pt(px(20.)))
                    .when(side && !org, |d| d.child(self.side(&profile, cx)))
                    .child(main)
                    .when(side && org, |d| d.child(self.org_side(&profile, cx))),
            )
            .child(div().absolute().inset_0().child(Scrollbar::vertical(&self.list)))
    }
}
