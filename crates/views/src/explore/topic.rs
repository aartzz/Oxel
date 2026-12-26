//! Topic page: name, description, related topics, and repositories with that topic.

use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

use github::{
    find::{RepoHit, TopicAnswer, TopicHit, TopicInfo},
    models::SearchPage,
};
use gpui_kit::{prelude::*, *};
use store::{Change, OutboxEntry, OutboxState};
use sync::{
    Action, Health, Priority, Want,
    find::{self as wants, Kind},
};
use ui::{ActiveLook, Button, DropdownMenu, Octicon, PopupMenuItem, Scrollbar, color, octicon, time};

use crate::{
    Page, Route,
    bits::{grouped, heading, hstack, leads_to, page_column, vstack},
    code::{format_count, state_box},
    find_all::{REPO_SORTS, SortOption, paging::Paging, rows},
    hub, refused,
};

use super::trending::MAX_AGE;

fn topic_query(name: &str, sort_id: &str) -> String {
    if sort_id.is_empty() { format!("topic:{name}") } else { format!("topic:{name} sort:{sort_id}") }
}

fn sort_option(id: &str) -> &'static SortOption {
    REPO_SORTS.iter().find(|opt| opt.id == id).unwrap_or(&REPO_SORTS[1])
}

pub struct TopicPage {
    account: u64,
    name: String,
    sort_id: &'static str,
    query: String,
    info: Option<TopicInfo>,
    info_loaded: bool,
    hit: Option<TopicHit>,
    items: Vec<RepoHit>,
    total_count: Option<u64>,
    paging: Paging,
    keys: HashSet<String>,
    starred: HashMap<String, bool>,
    refused: Vec<(OutboxEntry, String)>,
    focus: FocusHandle,
}

impl TopicPage {
    pub fn new(account: u64, name: String, cx: &mut Context<Self>) -> Self {
        let name = name.trim().to_ascii_lowercase();
        let sort_id = "stars-desc";
        let query = topic_query(&name, sort_id);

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
            name,
            sort_id,
            query,
            info: None,
            info_loaded: false,
            hit: None,
            items: Vec::new(),
            total_count: None,
            paging: Paging::new(),
            keys: HashSet::new(),
            starred: HashMap::new(),
            refused: Vec::new(),
            focus: cx.focus_handle(),
        };
        this.reset_keys();
        this.reload(cx);
        this.sync_outbox(cx);
        this.ask_all(MAX_AGE, cx);
        this
    }

    fn info_want(&self) -> Want {
        wants::topic(&self.name)
    }

    fn text_want(&self) -> Want {
        wants::topics(&self.name, 1)
    }

    fn repos_want(&self, after: Option<&str>) -> Want {
        wants::repositories(&self.query, after)
    }

    fn later_page_want(&self) -> Option<Want> {
        self.paging.last_cursor().map(|c| self.repos_want(Some(c)))
    }

    fn reset_keys(&mut self) {
        self.keys.clear();
        self.keys.insert(self.info_want().key());
        self.keys.insert(self.text_want().key());
        for cursor in &self.paging.cursors {
            self.keys.insert(self.repos_want(cursor.as_deref()).key());
        }
    }

    fn fetch(&self, want: Want, max_age: u64, cx: &App) {
        let engine = &hub(cx).read(cx).engine;
        match max_age {
            0 => engine.renew(self.account, want),
            _ => engine.want(self.account, want, Priority::Now, max_age),
        }
    }

    fn ask_all(&mut self, max_age: u64, cx: &App) {
        let info = self.info_want();
        let text = self.text_want();
        let repos = self.repos_want(None);
        self.keys.insert(info.key());
        self.keys.insert(text.key());
        self.keys.insert(repos.key());
        self.fetch(info, max_age, cx);
        self.fetch(text, max_age, cx);
        self.fetch(repos, max_age, cx);
    }

    fn set_sort(&mut self, sort_id: &'static str, cx: &mut Context<Self>) {
        if self.sort_id == sort_id {
            return;
        }
        self.sort_id = sort_id;
        self.query = topic_query(&self.name, sort_id);
        self.items.clear();
        self.total_count = None;
        self.paging.reset();
        self.reset_keys();
        self.reload(cx);
        let first = self.repos_want(None);
        self.fetch(first, MAX_AGE, cx);
        cx.notify();
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let store = hub(cx).read(cx).store.clone();
        if let Ok(Some(ans)) = store.page_as::<TopicAnswer>(self.account, &self.info_want().key()) {
            self.info = ans.topic;
            self.info_loaded = true;
        }
        if let Ok(Some(page)) = store.page_as::<SearchPage<TopicHit>>(self.account, &self.text_want().key()) {
            self.hit = page.items.into_iter().find(|t| t.name.eq_ignore_ascii_case(&self.name));
        }

        let loaded = self.paging.load_graph::<RepoHit, _>(
            &store,
            self.account,
            |c| self.repos_want(c),
            |hit| hit,
            |r| r.card.name_with_owner.to_ascii_lowercase(),
        );
        let old_len = self.paging.list_len(self.items.len());
        if loaded.loaded_pages > 0 || self.items.is_empty() {
            self.items = loaded.items;
            self.total_count = loaded.total_count;
            self.paging.apply_meta(loaded.loaded_pages, loaded.exhausted, loaded.next_cursor, loaded.hit_limit);
        }
        let later = self.later_page_want();
        self.paging.end_row = self.paging.compute_end_row(self.items.len(), self.account, later, true, cx);
        let new_len = self.paging.list_len(self.items.len());
        self.paging.sync_list_len(old_len, new_len);
        self.sync_outbox(cx);
        cx.notify();
    }

    fn sync_outbox(&mut self, cx: &mut Context<Self>) {
        let store = &hub(cx).read(cx).store;
        let entries = store.outbox(Some(self.account)).unwrap_or_default();
        let mut refused_list = Vec::new();
        for entry in entries.into_iter().filter(|e| e.state == OutboxState::Failed) {
            let Ok(Action::Star { repo, starred }) = serde_json::from_str::<Action>(&entry.action) else { continue };
            let shown = self.items.iter().any(|r| r.card.name_with_owner.eq_ignore_ascii_case(&repo));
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

    fn maybe_load_more(&mut self, seen: usize, cx: &mut Context<Self>) {
        if seen + 5 < self.items.len() || !self.paging.can_load_more(self.items.len(), self.total_count, true) {
            return;
        }
        let view = cx.entity();
        cx.defer(move |cx| {
            view.update(cx, |this, cx| {
                if !this.paging.can_load_more(this.items.len(), this.total_count, true) {
                    return;
                }
                if let Some(cursor) = this.paging.take_next_graph() {
                    let want = this.repos_want(Some(&cursor));
                    this.keys.insert(want.key());
                    this.fetch(want, MAX_AGE, cx);
                    let later = this.later_page_want();
                    this.paging.update_end_row(this.items.len(), this.account, later, true, cx);
                    cx.notify();
                }
            });
        });
    }

    fn retry_later_page(&mut self, cx: &mut Context<Self>) {
        if let Some(want) = self.later_page_want() {
            self.keys.insert(want.key());
            self.fetch(want, 0, cx);
            let later = self.later_page_want();
            self.paging.update_end_row(self.items.len(), self.account, later, true, cx);
            cx.notify();
        }
    }

    /// True once GraphQL returned `topic: null`, REST had no matching topic, and no repos match it.
    pub(crate) fn is_unknown(&self, cx: &App) -> bool {
        if !self.info_loaded || self.info.is_some() || self.hit.is_some() || !self.items.is_empty() {
            return false;
        }
        let engine = &hub(cx).read(cx).engine;
        let info_state = engine.page_state(self.account, &self.info_want().key());
        let repos_state = engine.page_state(self.account, &self.repos_want(None).key());
        !info_state.loading && info_state.error.is_none() && !repos_state.loading && repos_state.error.is_none()
    }

    fn display_name(&self) -> String {
        self.hit.as_ref().map(|h| h.title().to_string()).unwrap_or_else(|| self.name.clone())
    }

    fn description(&self) -> Option<&str> {
        let hit = self.hit.as_ref()?;
        hit.description.as_deref().or(hit.short_description.as_deref()).map(str::trim).filter(|s| !s.is_empty())
    }

    fn list_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let first_key = self.repos_want(None).key();
        let state = hub(cx).read(cx).engine.page_state(self.account, &first_key);

        if self.items.is_empty() {
            if self.is_unknown(cx) {
                let p = cx.palette();
                let back = leads_to(
                    div()
                        .id("topic-back-explore")
                        .aria_label("Back to Explore")
                        .text_size(px(13.))
                        .text_color(color(p.fg_accent))
                        .hover(|s| s.underline())
                        .child("Back to Explore"),
                    self.account,
                    Route::Explore,
                );
                return div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .py(px(40.))
                    .child(
                        vstack(8.)
                            .items_center()
                            .child(octicon(Octicon::Tag, p.fg_muted))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .text_color(color(p.fg_muted))
                                    .child(format!("No topic named “{}” was found.", self.name)),
                            )
                            .child(back),
                    )
                    .into_any_element();
            }
            let view = cx.entity().downgrade();
            let retry: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| {
                let _ = view.update(cx, |this, cx| {
                    this.ask_all(0, cx);
                    cx.notify();
                });
            });
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(state_box(self.account, &state, "No repositories have this topic.", retry, cx))
                .into_any_element();
        }

        let now = time::now();
        let view = cx.entity();
        let total = self.items.len();
        let rows = list(self.paging.scroll.clone(), move |i, _, cx| {
            view.update(cx, |this, cx| {
                if i == this.items.len() {
                    let retry_view = cx.entity().downgrade();
                    return this.paging.render_end_row(
                        move |cx| {
                            let _ = retry_view.update(cx, |this, cx| this.retry_later_page(cx));
                        },
                        cx,
                    );
                }
                this.maybe_load_more(i + 1, cx);
                let Some(hit) = this.items.get(i) else {
                    return Empty.into_any_element();
                };
                let repo_name = hit.card.name_with_owner.clone();
                let account = this.account;
                let weak_star = cx.entity().downgrade();
                rows::repo_list_row(
                    i,
                    total,
                    false,
                    hit,
                    account,
                    now,
                    &this.starred,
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
            })
        })
        .size_full();

        div()
            .id("topic-repo-list")
            .role(Role::List)
            .aria_label(format!("Repositories for topic {}", self.name))
            .relative()
            .flex_1()
            .min_h_0()
            .child(rows)
            .child(Scrollbar::vertical(&self.paging.scroll))
            .into_any_element()
    }
}

impl Focusable for TopicPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for TopicPage {
    fn title(&self, _: &App) -> SharedString {
        match &self.hit {
            Some(hit) => hit.title().to_string().into(),
            None => format!("Topic · {}", self.name).into(),
        }
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Tag, cx.palette().fg_muted)
    }
}

impl Render for TopicPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let offline = !self.items.is_empty() && hub(cx).read(cx).engine.status(self.account).health == Health::Offline;
        let display = self.display_name();
        let stars = self.info.as_ref().map(|i| i.stargazer_count).filter(|&n| n > 0);
        let related: Vec<_> = self
            .info
            .as_ref()
            .map(|info| {
                info.related_topics
                    .iter()
                    .flatten()
                    .filter(|r| !r.name.is_empty())
                    .enumerate()
                    .map(|(i, rel)| {
                        let chip = div()
                            .id(("topic-related", i))
                            .aria_label(format!("Related topic {}", rel.name))
                            .px(px(10.))
                            .py(px(2.))
                            .rounded_full()
                            .bg(color(p.bg_accent_muted))
                            .text_color(color(p.fg_accent))
                            .text_size(px(12.))
                            .line_height(px(20.))
                            .hover(|s| s.underline())
                            .child(rel.name.clone());
                        leads_to(chip, self.account, Route::Topic(rel.name.clone()))
                    })
                    .collect()
            })
            .unwrap_or_default();

        let current_sort = sort_option(self.sort_id);
        let view = cx.entity().downgrade();
        let sort_btn = Button::new("topic-sort")
            .small()
            .child(
                hstack(4.)
                    .child(format!("Sort: {}", current_sort.label))
                    .child(octicon(Octicon::ChevronDown, p.fg_muted)),
            )
            .dropdown_menu(move |mut menu, _, _| {
                for opt in REPO_SORTS {
                    let view = view.clone();
                    let id = opt.id;
                    menu = menu.item(PopupMenuItem::new(opt.label).checked(opt.id == current_sort.id).on_click(
                        move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| this.set_sort(id, cx));
                        },
                    ));
                }
                menu
            });

        let open_search = leads_to(
            hstack(6.)
                .id("topic-open-search")
                .aria_label("Open in search")
                .text_size(px(13.))
                .text_color(color(p.fg_accent))
                .hover(|s| s.underline())
                .child(octicon(Octicon::Search, p.fg_accent))
                .child("Open in search"),
            self.account,
            Route::Search { kind: Kind::Repositories, query: self.query.clone() },
        );

        let header = vstack(8.)
            .w_full()
            .child(
                hstack(10.)
                    .child(octicon(Octicon::Tag, p.fg_accent))
                    .child(heading(display.clone()))
                    .when(display != self.name, |d| {
                        d.child(div().text_size(px(14.)).text_color(color(p.fg_muted)).child(format!("#{}", self.name)))
                    })
                    .children(stars.map(|n| {
                        hstack(4.)
                            .text_size(px(12.))
                            .text_color(color(p.fg_muted))
                            .child(octicon(Octicon::Star, p.fg_muted))
                            .child(format!("{} stars", format_count(n)))
                    })),
            )
            .children(self.description().map(|desc| {
                div().text_size(px(14.)).line_height(px(20.)).text_color(color(p.fg_muted)).child(desc.to_string())
            }))
            .when(!related.is_empty(), |d| {
                d.child(
                    hstack(8.)
                        .flex_wrap()
                        .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child("Related:"))
                        .children(related),
                )
            });

        let total = self
            .total_count
            .map(|n| if n == 1 { "1 repository".to_string() } else { format!("{} repositories", grouped(n)) });

        let toolbar = hstack(12.)
            .w_full()
            .pt(px(8.))
            .border_t_1()
            .border_color(color(p.border_muted))
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(p.fg_default))
                    .child(total.unwrap_or_else(|| "Repositories".into())),
            )
            .child(div().flex_1())
            .child(open_search)
            .child(sort_btn);

        div()
            .id("topic-page")
            .key_context("Topic")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .bg(color(p.bg_default))
            .child(
                page_column(window)
                    .h_full()
                    .py(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(header)
                    .when(!self.is_unknown(cx), |d| d.child(toolbar))
                    .children(refused::banners(&self.refused, cx))
                    .when(offline, |d| {
                        d.child(
                            div()
                                .text_size(px(12.))
                                .text_color(color(p.fg_muted))
                                .child("Offline — showing saved results."),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(color(p.border_default))
                            .overflow_hidden()
                            .child(self.list_body(cx)),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;
    use crate::code::testing::{demo, until};

    #[gpui_kit::test]
    fn known_topic_loads_details_related_and_repos(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let _github = demo(dir.path(), cx);

        let page = cx.add_window(|_, cx| TopicPage::new(1, "rocket".into(), cx));
        until(cx, "topic info and repos", |cx| {
            page.read_with(cx, |p, _| p.info.is_some() && p.hit.is_some() && !p.items.is_empty()).unwrap()
        });
        page.read_with(cx, |p, cx| {
            assert_eq!(p.display_name(), "Rocket");
            assert!(p.description().is_some());
            assert!(!p.info.as_ref().unwrap().related_topics.is_empty());
            assert!(!p.is_unknown(cx));
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn unknown_topic_says_so(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let _github = demo(dir.path(), cx);

        let page = cx.add_window(|_, cx| TopicPage::new(1, "no-such-topic-xyz".into(), cx));
        until(cx, "unknown topic loaded", |cx| page.read_with(cx, |p, cx| p.is_unknown(cx)).unwrap());
        page.read_with(cx, |p, _| {
            assert!(p.info.is_none());
            assert!(p.hit.is_none());
            assert!(p.items.is_empty());
        })
        .unwrap();
    }
}
