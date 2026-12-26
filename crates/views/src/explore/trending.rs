//! "New and popular" (Trending) repositories by language and time window.

use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

use github::find::RepoHit;
use gpui_kit::{prelude::*, *};
use store::{Change, OutboxEntry, OutboxState};
use sync::{
    Action, Health, Priority, Want,
    find::{self as wants, Since},
};
use ui::{ActiveLook, Button, DropdownMenu, Octicon, PopupMenuItem, Scrollbar, color, octicon, time};

use crate::{
    Page, Route,
    bits::{grouped, heading, hstack, page_column, vstack},
    code::{language_color, state_box},
    find_all::{paging::Paging, rows, words::MORE_LANGUAGES},
    hub,
    picker::{Picker, PickerEvent, PickerItem, PickerVisual},
    refused,
};

/// Repository search counts against 30 searches/min, so cache answers for an hour.
pub(crate) const MAX_AGE: u64 = 3600;

/// Converts a display language name (e.g. "Jupyter Notebook", "C++") to github.com's URL slug.
pub(crate) fn language_slug(display: &str) -> String {
    display.trim().to_ascii_lowercase().replace(' ', "-")
}

/// Converts a URL language slug back to a display / GitHub search language name.
pub(crate) fn language_display(slug: &str) -> Option<String> {
    let trimmed = slug.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(&known) = MORE_LANGUAGES.iter().find(|lang| language_slug(lang) == lower) {
        return Some(known.to_string());
    }
    Some(trimmed.replace('-', " "))
}

pub(crate) fn trending_query_for(since: Since, language_slug: &str, now: i64) -> String {
    let day = time::iso_day(now - since.days() * 86_400);
    let display = language_display(language_slug);
    wants::trending_query(&day, display.as_deref())
}

pub struct TrendingPage {
    account: u64,
    language: String,
    since: Since,
    query: String,
    items: Vec<RepoHit>,
    total_count: Option<u64>,
    paging: Paging,
    keys: HashSet<String>,
    starred: HashMap<String, bool>,
    refused: Vec<(OutboxEntry, String)>,
    lang_picker: Option<Entity<Picker>>,
    focus: FocusHandle,
}

impl TrendingPage {
    pub fn new(account: u64, language: String, since: Since, cx: &mut Context<Self>) -> Self {
        let language = language.trim().to_ascii_lowercase();
        let query = trending_query_for(since, &language, time::now());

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
            language,
            since,
            query,
            items: Vec::new(),
            total_count: None,
            paging: Paging::new(),
            keys: HashSet::new(),
            starred: HashMap::new(),
            refused: Vec::new(),
            lang_picker: None,
            focus: cx.focus_handle(),
        };
        this.reset_keys();
        this.reload(cx);
        this.sync_outbox(cx);
        this.ask_first(MAX_AGE, cx);
        this
    }

    fn want_for(&self, after: Option<&str>) -> Want {
        wants::repositories(&self.query, after)
    }

    fn later_page_want(&self) -> Option<Want> {
        self.paging.last_cursor().map(|c| self.want_for(Some(c)))
    }

    fn reset_keys(&mut self) {
        self.keys.clear();
        for cursor in &self.paging.cursors {
            self.keys.insert(self.want_for(cursor.as_deref()).key());
        }
    }

    fn fetch(&self, want: Want, max_age: u64, cx: &App) {
        let engine = &hub(cx).read(cx).engine;
        match max_age {
            0 => engine.renew(self.account, want),
            _ => engine.want(self.account, want, Priority::Now, max_age),
        }
    }

    fn ask_first(&mut self, max_age: u64, cx: &App) {
        let first = self.want_for(None);
        self.keys.insert(first.key());
        self.fetch(first, max_age, cx);
    }

    /// Switches language or time window, immediately clearing old rows so they never show under the new filter.
    pub(crate) fn apply(&mut self, language: String, since: Since, cx: &mut Context<Self>) {
        let language = language.trim().to_ascii_lowercase();
        if self.language == language && self.since == since {
            return;
        }
        self.language = language;
        self.since = since;
        self.query = trending_query_for(self.since, &self.language, time::now());
        self.lang_picker = None;
        self.items.clear();
        self.total_count = None;
        self.paging.reset();
        self.reset_keys();
        self.reload(cx);
        self.sync_outbox(cx);
        self.ask_first(MAX_AGE, cx);
        cx.notify();
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let store = hub(cx).read(cx).store.clone();
        let loaded = self.paging.load_graph::<RepoHit, _>(
            &store,
            self.account,
            |c| self.want_for(c),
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
                    let want = this.want_for(Some(&cursor));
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

    fn open_language_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut items = Vec::with_capacity(MORE_LANGUAGES.len() + 1);
        items.push(PickerItem {
            id: String::new(),
            title: "Any language".into(),
            detail: None,
            visual: PickerVisual::Icon(Octicon::Code),
        });
        for &lang in MORE_LANGUAGES {
            items.push(PickerItem {
                id: language_slug(lang),
                title: lang.into(),
                detail: None,
                visual: PickerVisual::Color(language_color(lang) >> 8),
            });
        }
        let selected = vec![self.language.clone()];
        let picker = cx.new(|cx| Picker::new("Language", "Filter languages…", false, items, selected, window, cx));
        cx.subscribe_in(&picker, window, |this, _, event: &PickerEvent, window, cx| {
            if let PickerEvent::Close(chosen) = event {
                let picked = chosen.first().cloned().unwrap_or_default();
                let since = this.since;
                this.lang_picker = None;
                this.apply(picked, since, cx);
                this.focus.clone().focus(window, cx);
                cx.notify();
            }
        })
        .detach();
        self.lang_picker = Some(picker);
        cx.notify();
    }

    fn list_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let first_key = self.want_for(None).key();
        let state = hub(cx).read(cx).engine.page_state(self.account, &first_key);

        if self.items.is_empty() {
            let view = cx.entity().downgrade();
            let retry: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| {
                let _ = view.update(cx, |this, cx| {
                    this.ask_first(0, cx);
                    cx.notify();
                });
            });
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(state_box(self.account, &state, "No repositories found for this filter.", retry, cx))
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
            .id("trending-list")
            .role(Role::List)
            .aria_label("New and popular repositories")
            .relative()
            .flex_1()
            .min_h_0()
            .child(rows)
            .child(Scrollbar::vertical(&self.paging.scroll))
            .into_any_element()
    }
}

impl Focusable for TrendingPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for TrendingPage {
    fn route(&self) -> Option<Route> {
        Some(Route::Trending { language: self.language.clone(), since: self.since })
    }

    fn go(&mut self, route: &Route, _: &mut Window, cx: &mut Context<Self>) -> bool {
        let Route::Trending { language, since } = route else { return false };
        self.apply(language.clone(), *since, cx);
        true
    }

    fn title(&self, _: &App) -> SharedString {
        match language_display(&self.language) {
            Some(lang) => format!("New and popular · {lang}").into(),
            None => "New and popular".into(),
        }
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Flame, cx.palette().fg_muted)
    }
}

impl Render for TrendingPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let offline = !self.items.is_empty() && hub(cx).read(cx).engine.status(self.account).health == Health::Offline;
        let lang_label = language_display(&self.language).unwrap_or_else(|| "Any".into());
        let since = self.since;
        let view = cx.entity().downgrade();

        let lang_btn = Button::new("trending-language")
            .small()
            .child(hstack(4.).child(format!("Language: {lang_label}")).child(octicon(Octicon::ChevronDown, p.fg_muted)))
            .on_click(cx.listener(|this, _, window, cx| this.open_language_picker(window, cx)));

        let since_btn = Button::new("trending-since")
            .small()
            .child(
                hstack(4.)
                    .child(format!("Date range: {}", since.label()))
                    .child(octicon(Octicon::ChevronDown, p.fg_muted)),
            )
            .dropdown_menu(move |mut menu, _, _| {
                for opt in Since::ALL {
                    let view = view.clone();
                    menu =
                        menu.item(PopupMenuItem::new(opt.label()).checked(opt == since).on_click(move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| {
                                let lang = this.language.clone();
                                this.apply(lang, opt, cx);
                            });
                        }));
                }
                menu
            });

        let total = self.total_count.map(|n| format!("{} repositories", grouped(n)));

        let header = vstack(6.)
            .w_full()
            .child(
                hstack(12.)
                    .w_full()
                    .child(heading("New and popular"))
                    .child(div().flex_1())
                    .child(lang_btn)
                    .child(since_btn),
            )
            .child(
                hstack(12.)
                    .w_full()
                    .child(div().text_size(px(13.)).text_color(color(p.fg_muted)).child(self.since.explanation()))
                    .child(div().flex_1())
                    .children(total.map(|t| div().text_size(px(12.)).text_color(color(p.fg_muted)).child(t))),
            );

        let picker_overlay = self.lang_picker.as_ref().map(|picker| {
            let place = page_column(window).flex().justify_end().child(picker.clone());
            deferred(div().absolute().top(px(64.)).left_0().right_0().child(place)).with_priority(4)
        });

        div()
            .id("trending-page")
            .key_context("Trending")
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
            .children(picker_overlay)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;
    use crate::code::testing::{demo, until};

    #[test]
    fn language_slug_and_display_match_github_conventions() {
        assert_eq!(language_slug("C++"), "c++");
        assert_eq!(language_slug("Jupyter Notebook"), "jupyter-notebook");
        assert_eq!(language_display("c++").as_deref(), Some("C++"));
        assert_eq!(language_display("jupyter-notebook").as_deref(), Some("Jupyter Notebook"));
        assert_eq!(language_display(""), None);
    }

    #[gpui_kit::test]
    fn second_look_within_an_hour_asks_nothing_and_changing_language_clears_old_rows(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let github = demo(dir.path(), cx);

        let page = cx.add_window(|_, cx| TrendingPage::new(1, String::new(), Since::Weekly, cx));
        until(cx, "initial trending results", |cx| page.read_with(cx, |p, _| !p.items.is_empty()).unwrap());

        // Opening a second TrendingPage with the same filter within an hour hits the cache and asks nothing.
        github.clear_requests();
        let second = cx.add_window(|_, cx| TrendingPage::new(1, String::new(), Since::Weekly, cx));
        cx.run_until_parked();
        second.read_with(cx, |p, _| assert!(!p.items.is_empty())).unwrap();

        // Changing the language clears old rows immediately and never shows them under the new language.
        page.update(cx, |p, _, cx| {
            p.apply("cobol".into(), Since::Weekly, cx);
            assert!(p.items.is_empty(), "old rows must be cleared immediately on language change");
        })
        .unwrap();
        until(cx, "empty cobol answer", |cx| page.read_with(cx, |p, _| p.total_count == Some(0)).unwrap());
        page.read_with(cx, |p, _| assert!(p.items.is_empty())).unwrap();
        // The new language's answer is here, so a request of the second page would have arrived before it.
        let asked = github.requests().iter().filter(|r| r.body.contains("FindRepositories")).count();
        assert_eq!(asked, 1, "only the new language is asked for");
    }
}
