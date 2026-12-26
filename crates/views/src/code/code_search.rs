//! Code search page: results grouped by file with matched lines highlighted.

use std::{collections::HashSet, ops::Range, rc::Rc};

use github::{code::CodeSearchItem, models::SearchPage};
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{Priority, Want, code as wants};
use ui::{ActiveLook, Button, Disableable, Input, InputEvent, InputState, Octicon, Scrollbar, color, octicon};

use super::{
    FRESH, Leave, Next, Open, Previous, Refresh,
    clone_search::Running,
    mac_results::{MacResults, Options},
    state_box,
};
use crate::{
    ClonesChanged, Page, Route,
    bits::{hstack, page_row, vstack},
    hub,
};

/// GitHub hands out 30 at a time, and no more than the first 1,000.
const PER_PAGE: u64 = 30;
const REACHABLE: u64 = 1_000;

/// GitHub counts characters, text styles count bytes.
fn bytes(text: &str, from: usize, to: usize) -> Option<Range<usize>> {
    let at = |n: usize| text.char_indices().map(|(i, _)| i).chain([text.len()]).nth(n);
    let range = at(from)?..at(to)?;
    (!range.is_empty()).then_some(range)
}

pub struct CodeSearchPage {
    pub(super) account: u64,
    pub(super) repo: Option<String>,
    pub(super) query: String,
    page: u64,
    keys: HashSet<String>,
    pub(super) input: Entity<InputState>,
    items: Vec<CodeSearchItem>,
    incomplete: bool,
    pub(super) total_count: Option<u64>,
    pub(super) selected: Option<usize>,
    pub(super) list: ListState,
    focus: FocusHandle,
    /// Searches the clones on this Mac instead of GitHub.
    pub(super) on_mac: bool,
    pub(super) options: Options,
    pub(super) mac: MacResults,
    /// The search that goes on right now.
    pub(super) running: Option<Running>,
    pub(super) mac_news: Option<Task<()>>,
    /// Waits until the user stops typing.
    pub(super) typing: Option<Task<()>>,
}

impl CodeSearchPage {
    pub fn new(account: u64, repo: Option<String>, query: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let initial = query.clone();
        let placeholder = match &repo {
            Some(r) => format!("Search code in {r}…"),
            None => "Search code…".into(),
        };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(initial));
        cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } => {
                let next = this.input.read(cx).value().trim().to_string();
                this.run_query(next, window, cx);
            }
            InputEvent::Change if this.on_mac => this.search_soon(cx),
            _ => {}
        })
        .detach();

        let hub = hub(cx).clone();
        cx.subscribe(&hub, |this, _, _: &ClonesChanged, cx| this.clones_came(cx)).detach();
        cx.subscribe(&hub, |this, _, change: &Change, cx| match change {
            Change::Page(acc, key) if *acc == this.account && this.keys.contains(key) => this.reload(cx),
            _ => {}
        })
        .detach();

        let mut this = Self {
            account,
            repo,
            query,
            page: 1,
            keys: HashSet::new(),
            input,
            items: vec![],
            incomplete: false,
            total_count: None,
            selected: None,
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            focus: cx.focus_handle(),
            on_mac: false,
            options: Options::default(),
            mac: MacResults::default(),
            running: None,
            mac_news: None,
            typing: None,
        };
        this.start_on_mac(cx);
        this.reload(cx);
        if !this.query.is_empty() {
            this.ask(FRESH, cx);
        }
        this
    }

    fn want(&mut self, want: Want, max_age: u64, cx: &App) {
        self.keys.insert(want.key());
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
    }

    fn ask(&mut self, max_age: u64, cx: &App) {
        if self.on_mac || self.query.trim().is_empty() {
            return;
        }
        self.want(wants::code_search(self.repo.as_deref(), &self.query, self.page), max_age, cx);
    }

    pub(super) fn run_query(&mut self, query: String, window: &mut Window, cx: &mut Context<Self>) {
        self.query = query;
        self.page = 1;
        self.items.clear();
        self.total_count = None;
        self.selected = None;
        self.list.reset(0);
        self.reload(cx);
        self.ask(FRESH, cx);
        self.search_mac(cx);
        self.focus.clone().focus(window, cx);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        if self.on_mac || self.query.trim().is_empty() {
            return;
        }
        let store = hub(cx).read(cx).store.clone();
        self.incomplete = false;
        let key = wants::code_search(self.repo.as_deref(), &self.query, self.page).key();
        if let Ok(Some(page)) = store.page_as::<SearchPage<CodeSearchItem>>(self.account, &key) {
            self.incomplete = page.incomplete_results;
            self.total_count = Some(page.total_count);
            self.items = page.items;
            self.list.reset(self.items.len() + usize::from(self.pages() > 1));
        }
        cx.notify();
    }

    fn pages(&self) -> u64 {
        self.total_count.unwrap_or_default().min(REACHABLE).div_ceil(PER_PAGE)
    }

    fn set_page(&mut self, page: u64, cx: &mut Context<Self>) {
        (self.page, self.selected) = (page.clamp(1, self.pages().max(1)), None);
        self.items.clear();
        self.list.reset(0);
        self.reload(cx);
        self.ask(FRESH, cx);
    }

    fn pager(&self, cx: &mut Context<Self>) -> AnyElement {
        let (page, pages) = (self.page, self.pages());
        hstack(8.)
            .py(px(16.))
            .justify_center()
            .child(
                Button::new("code-previous")
                    .label("Previous")
                    .disabled(page <= 1)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_page(page - 1, cx))),
            )
            .child(div().text_color(color(cx.palette().fg_muted)).child(format!("Page {page} of {pages}")))
            .child(
                Button::new("code-next")
                    .label("Next")
                    .disabled(page >= pages)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_page(page + 1, cx))),
            )
            .into_any_element()
    }

    fn open_item(&self, index: usize, background: bool, cx: &mut App) {
        if self.on_mac {
            return self.open_found(index, background, cx);
        }
        let Some(item) = self.items.get(index) else { return };
        let repo = if !item.repository.full_name.is_empty() {
            item.repository.full_name.clone()
        } else {
            self.repo.clone().unwrap_or_default()
        };
        if repo.is_empty() {
            return;
        }
        let route = Route::Code { repo, rev: String::new(), path: item.path.clone() };
        let account = self.account;
        hub(cx).clone().update(cx, |h, cx| h.open(account, route, background, cx));
    }

    fn step(&mut self, by: crate::keys::Movement, cx: &mut Context<Self>) {
        let count = if self.on_mac { self.mac.files.len() } else { self.items.len() };
        let Some(next) = by.index(self.selected, count) else { return };
        self.selected = Some(next);
        self.list.scroll_to_reveal_item(next);
        cx.notify();
    }

    fn row(&self, index: usize, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(item) = self.items.get(index) else { return self.pager(cx) };
        let p = cx.palette();
        let look = cx.look().clone();
        let selected = self.selected == Some(index);
        let repo = &item.repository.full_name;

        let fragments: Vec<AnyElement> = item
            .text_matches
            .iter()
            .map(|tm| {
                let text = SharedString::from(tm.fragment.clone());
                let mark = HighlightStyle {
                    background_color: Some(color(p.bg_attention_muted)),
                    font_weight: Some(FontWeight::SEMIBOLD),
                    ..Default::default()
                };
                let mut found: Vec<Range<usize>> = tm
                    .matches
                    .iter()
                    .filter_map(|m| match m.indices[..] {
                        [from, to] => bytes(&tm.fragment, from, to),
                        _ => None,
                    })
                    .collect();
                // Text styles must be in order and not overlap.
                found.sort_by_key(|r| r.start);
                found.dedup_by(|next, kept| next.start < kept.end);
                let marks: Vec<_> = found.into_iter().map(|r| (r, mark)).collect();
                div()
                    .w_full()
                    .px(px(12.))
                    .py(px(8.))
                    .border_t_1()
                    .border_color(color(p.border_muted))
                    .font_family(look.code_font.clone())
                    .font_features(look.code_features())
                    .text_size(look.code_size)
                    .line_height(look.code_size * 1.55)
                    .child(StyledText::new(text).with_highlights(marks))
                    .into_any_element()
            })
            .collect();

        page_row(
            window,
            vstack(0.)
                .w_full()
                .mt(px(16.))
                .rounded(px(6.))
                .border_1()
                .border_color(color(if selected { p.border_accent_emphasis } else { p.border_default }))
                .overflow_hidden()
                .child(
                    hstack(8.)
                        .id(("code-hit-head", index))
                        .role(Role::Link)
                        .aria_label(format!("{repo} {}", item.path))
                        .px(px(16.))
                        .py(px(8.))
                        .bg(color(p.bg_muted))
                        .cursor_pointer()
                        .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                        .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                            this.open_item(index, e.modifiers().secondary(cx), cx);
                        }))
                        .child(octicon(Octicon::FileCode, p.fg_muted))
                        .when(!repo.is_empty(), |d| {
                            d.child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(repo.clone()))
                        })
                        .child(
                            div()
                                .font_family(look.code_font.clone())
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(p.fg_link))
                                .child(item.path.clone()),
                        ),
                )
                .children(fragments),
        )
        .id(("code-hit", index))
        .into_any_element()
    }
}

impl Focusable for CodeSearchPage {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        // Nothing to look at yet, so start typing.
        if self.query.is_empty() { self.input.focus_handle(cx) } else { self.focus.clone() }
    }
}

impl Page for CodeSearchPage {
    fn title(&self, _: &App) -> SharedString {
        if self.query.is_empty() { "Code search".into() } else { format!("Search: {}", self.query).into() }
    }

    fn heading(&self, _: &App) -> SharedString {
        match &self.repo {
            Some(r) => format!("{} · Code search", r.replace('/', " / ")).into(),
            None => "Code search".into(),
        }
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Search, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(Route::CodeSearch { repo: self.repo.clone(), query: self.query.clone() })
    }
}

impl Render for CodeSearchPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();

        let body: AnyElement = if self.query.trim().is_empty() {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(div().text_color(color(p.fg_muted)).child("Type a query and press Enter to search code."))
                .into_any_element()
        } else if self.on_mac && self.mac.files.is_empty() {
            self.nothing_on_mac(cx)
        } else if !self.on_mac && self.items.is_empty() {
            let key = wants::code_search(self.repo.as_deref(), &self.query, self.page).key();
            let state = hub(cx).read(cx).engine.page_state(self.account, &key);
            let view = cx.weak_entity();
            state_box(
                self.account,
                &state,
                "No code matched that search.",
                Rc::new(move |cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.ask(0, cx);
                        cx.notify();
                    });
                }),
                cx,
            )
        } else {
            let view = cx.entity();
            let rows = list(self.list.clone(), move |i, window, cx| {
                view.update(
                    cx,
                    |this, cx| if this.on_mac { this.found_row(i, window, cx) } else { this.row(i, window, cx) },
                )
            })
            .size_full();
            div().relative().flex_1().min_h_0().child(rows).child(Scrollbar::vertical(&self.list)).into_any_element()
        };

        div()
            .id("code-search-page")
            .key_context("Code CodeSearchList")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(
                cx.listener(|this, _: &crate::keys::FirstRow, _, cx| this.step(crate::keys::Movement::First, cx)),
            )
            .on_action(cx.listener(|this, _: &crate::keys::LastRow, _, cx| this.step(crate::keys::Movement::Last, cx)))
            .on_action(cx.listener(|this, _: &Next, _, cx| this.step(crate::keys::Movement::Step(1), cx)))
            .on_action(cx.listener(|this, _: &Previous, _, cx| this.step(crate::keys::Movement::Step(-1), cx)))
            .on_action(cx.listener(|this, _: &Open, _, cx| {
                if let Some(i) = this.selected {
                    this.open_item(i, false, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Leave, window, cx| this.focus.clone().focus(window, cx)))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.ask(0, cx);
                this.search_mac(cx);
                cx.notify();
            }))
            .child(
                page_row(
                    window,
                    vstack(8.)
                        .flex_none()
                        .pt(px(16.))
                        .child(
                            hstack(8.)
                                .child(
                                    div().flex_1().child(
                                        Input::new(&self.input)
                                            .prefix(octicon(Octicon::Search, p.fg_muted))
                                            .aria_label("Search code")
                                            .cleanable(true),
                                    ),
                                )
                                .child(Button::new("run-code-search").label("Search").on_click(cx.listener(
                                    |this, _, window, cx| {
                                        let next = this.input.read(cx).value().trim().to_string();
                                        this.run_query(next, window, cx);
                                    },
                                ))),
                        )
                        .child(self.below_field(cx))
                        .when(self.incomplete && !self.on_mac && !self.query.trim().is_empty(), |d| {
                            d.child(crate::search::incomplete_notice(cx))
                        }),
                )
                .flex_none(),
            )
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn matches_are_counted_in_characters() {
        assert_eq!(bytes("// größe = x", 3, 8), Some(3..10));
        assert_eq!(bytes("abc", 1, 3), Some(1..3));
        assert_eq!(bytes("abc", 1, 9), None);
        assert_eq!(bytes("abc", 2, 2), None);
    }
}
