//! Explore page: new and popular this month, topics of your stars, and featured topics.

pub mod topic;
pub mod trending;

pub use topic::TopicPage;
pub use trending::TrendingPage;

use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

use github::{
    find::{GraphAnswer, RepoHit, TopicHit},
    models::SearchPage,
    profile::ListAnswer,
};
use gpui_kit::{prelude::*, *};
use store::{Change, OutboxEntry, OutboxState};
use sync::{
    Action, Priority, Want,
    find::{self as wants, Since},
    profile::{self as profile_wants, List},
};
use ui::{ActiveLook, Octicon, color, octicon, time};

use crate::{
    Page, Route,
    bits::{counter, heading, hstack, leads_to, one_line, page_column, subheading, vstack},
    code::state_box,
    find_all::rows,
    hub, refused,
};

use trending::{MAX_AGE, trending_query_for};

const FEATURED_COUNT: usize = 12;
const STAR_TOPICS_COUNT: usize = 12;
const TRENDING_COUNT: usize = 5;

pub struct ExplorePage {
    account: u64,
    login: String,
    trending_query: String,
    trending_repos: Vec<RepoHit>,
    star_topics: Vec<(String, usize)>,
    featured_topics: Vec<TopicHit>,
    keys: HashSet<String>,
    starred: HashMap<String, bool>,
    refused: Vec<(OutboxEntry, String)>,
    focus: FocusHandle,
}

impl ExplorePage {
    pub fn new(account: u64, cx: &mut Context<Self>) -> Self {
        let login = hub(cx).read(cx).account(account).map(|a| a.login.clone()).unwrap_or_default();
        let trending_query = trending_query_for(Since::Weekly, "", time::now());

        let hub = hub(cx).clone();
        cx.subscribe(&hub, |this, _, change: &Change, cx| match change {
            Change::Page(acc, key) if *acc == this.account && this.keys.contains(key) => this.reload(cx),
            Change::Outbox(acc) if *acc == this.account => this.sync_outbox(cx),
            Change::Image(_) | Change::Status(_) => cx.notify(),
            _ => {}
        })
        .detach();

        let mut this = Self {
            account,
            login,
            trending_query,
            trending_repos: Vec::new(),
            star_topics: Vec::new(),
            featured_topics: Vec::new(),
            keys: HashSet::new(),
            starred: HashMap::new(),
            refused: Vec::new(),
            focus: cx.focus_handle(),
        };
        this.register_keys();
        this.reload(cx);
        this.sync_outbox(cx);
        this.ask_all(MAX_AGE, cx);
        this
    }

    fn trending_want(&self) -> Want {
        wants::repositories(&self.trending_query, None)
    }

    fn stars_want(&self) -> Option<Want> {
        (!self.login.is_empty()).then(|| profile_wants::list(&self.login, List::Stars, None))
    }

    fn featured_want(&self) -> Want {
        wants::featured_topics()
    }

    fn register_keys(&mut self) {
        self.keys.clear();
        self.keys.insert(self.trending_want().key());
        if let Some(w) = self.stars_want() {
            self.keys.insert(w.key());
        }
        self.keys.insert(self.featured_want().key());
    }

    fn fetch(&self, want: Want, max_age: u64, cx: &App) {
        let engine = &hub(cx).read(cx).engine;
        match max_age {
            0 => engine.renew(self.account, want),
            _ => engine.want(self.account, want, Priority::Now, max_age),
        }
    }

    fn ask_all(&mut self, max_age: u64, cx: &App) {
        self.fetch(self.trending_want(), max_age, cx);
        if let Some(stars) = self.stars_want() {
            self.fetch(stars, max_age, cx);
        }
        self.fetch(self.featured_want(), max_age, cx);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let store = hub(cx).read(cx).store.clone();

        if let Ok(Some(ans)) = store.page_as::<GraphAnswer<RepoHit>>(self.account, &self.trending_want().key()) {
            self.trending_repos = ans.search.nodes.into_iter().flatten().take(TRENDING_COUNT).collect();
        }

        if let Some(stars_want) = self.stars_want()
            && let Ok(Some(ans)) = store.page_as::<ListAnswer>(self.account, &stars_want.key())
        {
            let mut counts: HashMap<String, usize> = HashMap::new();
            if let Some(repos) = ans.owner.and_then(|o| o.repos) {
                for repo in repos.nodes.into_iter().flatten() {
                    for topic in repo.topics() {
                        *counts.entry(topic.to_ascii_lowercase()).or_default() += 1;
                    }
                }
            }
            let mut ranked: Vec<(String, usize)> = counts.into_iter().collect();
            ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            ranked.truncate(STAR_TOPICS_COUNT);
            self.star_topics = ranked;
        }

        if let Ok(Some(page)) = store.page_as::<SearchPage<TopicHit>>(self.account, &self.featured_want().key()) {
            self.featured_topics = page.items.into_iter().take(FEATURED_COUNT).collect();
        }

        self.sync_outbox(cx);
        cx.notify();
    }

    fn sync_outbox(&mut self, cx: &mut Context<Self>) {
        let store = &hub(cx).read(cx).store;
        let entries = store.outbox(Some(self.account)).unwrap_or_default();
        let mut refused_list = Vec::new();
        for entry in entries.into_iter().filter(|e| e.state == OutboxState::Failed) {
            let Ok(Action::Star { repo, starred }) = serde_json::from_str::<Action>(&entry.action) else { continue };
            let shown = self.trending_repos.iter().any(|r| r.card.name_with_owner.eq_ignore_ascii_case(&repo));
            let had = self.starred.keys().any(|k| k.eq_ignore_ascii_case(&repo));
            if shown || had {
                self.starred.retain(|k, _| !k.eq_ignore_ascii_case(&repo));
                let verb = if starred { "star" } else { "unstar" };
                refused_list.push((entry, format!("Couldn't {verb} {repo}")));
            }
        }
        self.refused = refused_list;
        cx.notify();
    }

    fn trending_section(&self, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let see_all = leads_to(
            hstack(4.)
                .id("explore-see-all-trending")
                .aria_label("See all new and popular repositories")
                .text_size(px(13.))
                .text_color(color(p.fg_accent))
                .hover(|s| s.underline())
                .child("See all")
                .child(octicon(Octicon::ChevronRight, p.fg_accent)),
            self.account,
            Route::Trending { language: String::new(), since: Since::Weekly },
        );

        let body: AnyElement = if self.trending_repos.is_empty() {
            let state = hub(cx).read(cx).engine.page_state(self.account, &self.trending_want().key());
            let view = cx.entity().downgrade();
            let retry: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| {
                let _ = view.update(cx, |this, cx| {
                    this.fetch(this.trending_want(), 0, cx);
                    cx.notify();
                });
            });
            boxed(state_box(self.account, &state, "No repositories found this month.", retry, cx), p).into_any_element()
        } else {
            let now = time::now();
            let total = self.trending_repos.len();
            let account = self.account;
            let list_rows = self.trending_repos.iter().enumerate().map(|(i, hit)| {
                let repo_name = hit.card.name_with_owner.clone();
                let weak_star = cx.entity().downgrade();
                rows::repo_list_row(
                    i,
                    total,
                    false,
                    hit,
                    account,
                    now,
                    &self.starred,
                    Box::new(move |_, bg, _, cx| {
                        if !repo_name.is_empty() {
                            let route = Route::Repo(repo_name.clone());
                            hub(cx).clone().update(cx, |h, cx| h.open(account, route, bg, cx));
                        }
                    }),
                    Box::new(move |repo, starred, cx| {
                        let _ = weak_star.update(cx, |this, cx| {
                            this.starred.insert(repo.clone(), starred);
                            rows::send_star(account, repo, starred, cx);
                            cx.notify();
                        });
                    }),
                    cx,
                )
            });
            div()
                .w_full()
                .rounded(px(6.))
                .border_1()
                .border_color(color(p.border_default))
                .overflow_hidden()
                .child(vstack(0.).mb(px(-1.)).children(list_rows))
                .into_any_element()
        };

        vstack(10.)
            .w_full()
            .child(
                hstack(12.)
                    .w_full()
                    .child(subheading("New and popular this month"))
                    .child(div().flex_1())
                    .child(see_all),
            )
            .child(body)
    }

    fn star_topics_section(&self, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let body: AnyElement = if self.star_topics.is_empty() {
            let state = self
                .stars_want()
                .map(|w| hub(cx).read(cx).engine.page_state(self.account, &w.key()))
                .unwrap_or_default();
            let view = cx.entity().downgrade();
            let retry: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| {
                let _ = view.update(cx, |this, cx| {
                    if let Some(w) = this.stars_want() {
                        this.fetch(w, 0, cx);
                        cx.notify();
                    }
                });
            });
            boxed(state_box(self.account, &state, "Star repositories with topics to see them here.", retry, cx), p)
                .into_any_element()
        } else {
            let chips = self.star_topics.iter().enumerate().map(|(i, (topic, count))| {
                let chip = hstack(6.)
                    .id(("explore-star-topic", i))
                    .aria_label(format!("Topic {topic}, {count} starred"))
                    .px(px(10.))
                    .py(px(4.))
                    .rounded_full()
                    .bg(color(p.bg_accent_muted))
                    .text_color(color(p.fg_accent))
                    .text_size(px(13.))
                    .hover(|s| s.underline())
                    .child(topic.clone())
                    .child(counter(*count as u64, p));
                leads_to(chip, self.account, Route::Topic(topic.clone()))
            });
            div().w_full().flex().flex_wrap().gap(px(8.)).children(chips).into_any_element()
        };

        vstack(10.).w_full().child(subheading("Topics of your stars")).child(body)
    }

    fn featured_topics_section(&self, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let body: AnyElement = if self.featured_topics.is_empty() {
            let state = hub(cx).read(cx).engine.page_state(self.account, &self.featured_want().key());
            let view = cx.entity().downgrade();
            let retry: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| {
                let _ = view.update(cx, |this, cx| {
                    this.fetch(this.featured_want(), 0, cx);
                    cx.notify();
                });
            });
            boxed(state_box(self.account, &state, "No featured topics available.", retry, cx), p).into_any_element()
        } else {
            let total = self.featured_topics.len();
            let rows = self.featured_topics.iter().enumerate().map(|(i, topic)| {
                let title = topic.title().to_string();
                let card = vstack(4.)
                    .id(("explore-featured-topic", i))
                    .aria_label(title.clone())
                    .w_full()
                    .px(px(16.))
                    .py(px(12.))
                    .when(i + 1 < total, |d| d.border_b_1())
                    .border_color(color(p.border_muted))
                    .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                    .child(
                        hstack(8.)
                            .child(octicon(Octicon::Tag, p.fg_accent))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(color(p.fg_accent))
                                    .child(title.clone()),
                            )
                            .when(title != topic.name && !topic.name.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(color(p.fg_muted))
                                        .child(format!("#{}", topic.name)),
                                )
                            }),
                    )
                    .children(topic.summary().map(|desc| {
                        div()
                            .text_size(px(13.))
                            .line_height(px(19.))
                            .text_color(color(p.fg_muted))
                            .truncate()
                            .child(one_line(desc))
                    }));
                leads_to(card, self.account, Route::Topic(topic.name.clone()))
            });
            div()
                .w_full()
                .rounded(px(6.))
                .border_1()
                .border_color(color(p.border_default))
                .overflow_hidden()
                .child(vstack(0.).mb(px(-1.)).children(rows))
                .into_any_element()
        };

        vstack(10.).w_full().child(subheading("Featured topics")).child(body)
    }
}

fn boxed(inner: impl IntoElement, p: &ui::Palette) -> Div {
    div()
        .w_full()
        .rounded(px(6.))
        .border_1()
        .border_color(color(p.border_default))
        .py(px(16.))
        .flex()
        .justify_center()
        .child(inner)
}

impl Focusable for ExplorePage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for ExplorePage {
    fn title(&self, _: &App) -> SharedString {
        "Explore".into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Telescope, cx.palette().fg_muted)
    }
}

impl Render for ExplorePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        div()
            .id("explore-page")
            .key_context("Explore")
            .track_focus(&self.focus)
            .size_full()
            .overflow_y_scroll()
            .bg(color(p.bg_default))
            .child(
                page_column(window)
                    .py(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(24.))
                    .child(heading("Explore"))
                    .children(refused::banners(&self.refused, cx))
                    .child(self.trending_section(cx))
                    .child(self.star_topics_section(cx))
                    .child(self.featured_topics_section(cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;
    use crate::code::testing::{demo, until};

    #[gpui_kit::test]
    fn explore_loads_all_three_parts_and_one_failure_keeps_the_others(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let github = demo(dir.path(), cx);

        // Fail featured topics while trending and starred repos succeed.
        github.fail_next(
            "GET",
            "/search/topics?q=is%3Afeatured&per_page=30&page=1",
            500,
            &[],
            serde_json::json!({ "message": "Featured topics unavailable" }),
        );

        let page = cx.add_window(|_, cx| ExplorePage::new(1, cx));
        until(cx, "trending and star topics load despite featured failure", |cx| {
            page.read_with(cx, |p, cx| {
                let feat_err = hub(cx).read(cx).engine.page_state(1, &p.featured_want().key()).error.is_some();
                !p.trending_repos.is_empty() && !p.star_topics.is_empty() && feat_err
            })
            .unwrap()
        });
        page.read_with(cx, |p, _| {
            assert!(p.trending_repos.len() <= TRENDING_COUNT);
            assert!(!p.star_topics.is_empty());
            assert!(p.featured_topics.is_empty());
        })
        .unwrap();
    }
}
