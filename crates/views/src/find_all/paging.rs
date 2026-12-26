//! Shared paging state for GitHub Search API lists (GraphQL cursor and REST page).

use std::collections::HashSet;

use github::{find::GraphAnswer, models::SearchPage};
use gpui_kit::{prelude::*, *};
use serde::de::DeserializeOwned;
use store::Store;
use sync::{
    Want,
    find::{MAX_RESULTS, PER_PAGE, has_rest_page},
};
use ui::{ActiveLook, Button, Spinner, color};

use crate::{bits::hstack, hub};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EndRow {
    Loading,
    Failed(String),
    Limit,
}

pub(crate) struct PageLoad<Item> {
    pub items: Vec<Item>,
    pub total_count: Option<u64>,
    pub incomplete: bool,
    pub loaded_pages: u64,
    pub exhausted: bool,
    pub next_cursor: Option<String>,
    pub hit_limit: bool,
}

/// Tracks requested pages/cursors, the end-of-list row, and the scrolling `ListState`.
pub(crate) struct Paging {
    /// GraphQL cursors requested so far (`None` for the first page).
    pub cursors: Vec<Option<String>>,
    /// Next cursor reported by the last loaded GraphQL page.
    pub next_cursor: Option<String>,
    /// REST pages (1..=pages) requested so far.
    pub pages: u64,
    pub loaded_pages: u64,
    pub exhausted: bool,
    pub hit_limit: bool,
    pub end_row: Option<EndRow>,
    pub scroll: ListState,
}

impl Paging {
    pub fn new() -> Self {
        Self {
            cursors: vec![None],
            next_cursor: None,
            pages: 1,
            loaded_pages: 0,
            exhausted: false,
            hit_limit: false,
            end_row: None,
            scroll: ListState::new(0, ListAlignment::Top, px(400.)),
        }
    }

    /// Resets paging and scroll position when switching to a brand new query.
    pub fn reset(&mut self) {
        self.cursors = vec![None];
        self.next_cursor = None;
        self.pages = 1;
        self.loaded_pages = 0;
        self.exhausted = false;
        self.hit_limit = false;
        self.end_row = None;
        self.scroll.reset(0);
    }

    /// Resets requested pages for an in-place refresh while keeping current rows on screen.
    pub fn reset_for_refresh(&mut self) {
        self.cursors = vec![None];
        self.next_cursor = None;
        self.pages = 1;
        self.exhausted = false;
        self.hit_limit = false;
    }

    pub fn list_len(&self, items_len: usize) -> usize {
        items_len + usize::from(self.end_row.is_some())
    }

    pub fn requested_pages(&self, is_graph: bool) -> u64 {
        if is_graph { self.cursors.len() as u64 } else { self.pages }
    }

    pub fn last_cursor(&self) -> Option<&str> {
        (self.cursors.len() > 1).then(|| self.cursors.last().and_then(|c| c.as_deref())).flatten()
    }

    pub fn apply_meta(&mut self, loaded_pages: u64, exhausted: bool, next_cursor: Option<String>, hit_limit: bool) {
        self.loaded_pages = loaded_pages;
        self.exhausted = exhausted;
        self.next_cursor = next_cursor;
        self.hit_limit = hit_limit;
    }

    pub fn load_graph<T, Item>(
        &self,
        store: &Store,
        account: u64,
        want: impl Fn(Option<&str>) -> Want,
        wrap: impl Fn(T) -> Item,
        dedup: impl Fn(&Item) -> String,
    ) -> PageLoad<Item>
    where
        T: Default + DeserializeOwned,
    {
        let mut items = Vec::new();
        let mut seen = HashSet::new();
        let mut total_count = None;
        let mut loaded_pages = 0u64;
        let mut exhausted = false;
        let mut next_cursor = None;
        let mut hit_limit = false;

        for cursor in &self.cursors {
            let key = want(cursor.as_deref()).key();
            let Some(ans) = store.page_as::<GraphAnswer<T>>(account, &key).ok().flatten() else {
                break;
            };
            loaded_pages += 1;
            if total_count.is_none() {
                total_count = Some(ans.search.total_count());
            }
            for node in ans.search.nodes.into_iter().flatten() {
                let row = wrap(node);
                if seen.insert(dedup(&row)) {
                    items.push(row);
                }
            }
            if ans.search.page_info.has_next_page && ans.search.page_info.end_cursor.is_some() {
                next_cursor = ans.search.page_info.end_cursor;
            } else {
                next_cursor = None;
                exhausted = true;
            }
        }
        if items.len() as u64 >= MAX_RESULTS {
            items.truncate(MAX_RESULTS as usize);
            hit_limit = next_cursor.is_some() || total_count.is_some_and(|t| t > MAX_RESULTS);
            exhausted = true;
            next_cursor = None;
        }
        PageLoad { items, total_count, incomplete: false, loaded_pages, exhausted, next_cursor, hit_limit }
    }

    pub fn load_rest<T, Item>(
        &self,
        store: &Store,
        account: u64,
        want: impl Fn(u64) -> Want,
        wrap: impl Fn(T) -> Item,
        dedup: impl Fn(&Item) -> String,
    ) -> PageLoad<Item>
    where
        T: Default + DeserializeOwned,
    {
        let mut items = Vec::new();
        let mut seen = HashSet::new();
        let mut total_count = None;
        let mut incomplete = false;
        let mut loaded_pages = 0u64;
        let mut exhausted = false;

        for page in 1..=self.pages {
            let key = want(page).key();
            let Some(ans) = store.page_as::<SearchPage<T>>(account, &key).ok().flatten() else {
                break;
            };
            loaded_pages = page;
            incomplete |= ans.incomplete_results;
            if total_count.is_none() {
                total_count = Some(ans.total_count);
            }
            if (ans.items.len() as u64) < PER_PAGE {
                exhausted = true;
            }
            for item in ans.items {
                let row = wrap(item);
                if seen.insert(dedup(&row)) {
                    items.push(row);
                }
            }
        }
        let capped = !has_rest_page(self.pages + 1) && !exhausted;
        let hit_limit =
            (capped || items.len() as u64 >= MAX_RESULTS) && total_count.is_some_and(|t| t > items.len() as u64);
        if items.len() as u64 >= MAX_RESULTS || capped {
            items.truncate(MAX_RESULTS as usize);
            exhausted = true;
        }
        PageLoad { items, total_count, incomplete, loaded_pages, exhausted, next_cursor: None, hit_limit }
    }

    pub fn sync_list_len(&mut self, old_len: usize, new_len: usize) {
        if new_len > old_len {
            self.scroll.splice(old_len..old_len, new_len - old_len);
        } else if new_len < old_len {
            // Remove trailing rows without resetting scroll position to the top.
            self.scroll.splice(new_len..old_len, 0);
        }
        self.scroll.remeasure();
    }

    pub fn compute_end_row(
        &self,
        items_len: usize,
        account: u64,
        later_want: Option<Want>,
        is_graph: bool,
        cx: &App,
    ) -> Option<EndRow> {
        if items_len == 0 {
            return None;
        }
        if let Some(want) = later_want {
            let state = hub(cx).read(cx).engine.page_state(account, &want.key());
            if let Some(err) = state.error {
                return Some(EndRow::Failed(err.to_string()));
            }
            if state.loading || self.loaded_pages < self.requested_pages(is_graph) {
                return Some(EndRow::Loading);
            }
        }
        self.hit_limit.then_some(EndRow::Limit)
    }

    pub fn update_end_row(
        &mut self,
        items_len: usize,
        account: u64,
        later_want: Option<Want>,
        is_graph: bool,
        cx: &App,
    ) {
        let old_len = self.list_len(items_len);
        self.end_row = self.compute_end_row(items_len, account, later_want, is_graph, cx);
        let new_len = self.list_len(items_len);
        self.sync_list_len(old_len, new_len);
    }

    pub fn can_load_more(&self, items_len: usize, total_count: Option<u64>, is_graph: bool) -> bool {
        if self.exhausted || items_len == 0 || (items_len as u64) >= MAX_RESULTS {
            return false;
        }
        if let Some(total) = total_count
            && (items_len as u64) >= total.min(MAX_RESULTS)
        {
            return false;
        }
        if is_graph {
            self.loaded_pages == self.cursors.len() as u64 && self.next_cursor.is_some()
        } else {
            self.loaded_pages == self.pages && has_rest_page(self.pages + 1)
        }
    }

    pub fn take_next_graph(&mut self) -> Option<String> {
        let cursor = self.next_cursor.take()?;
        self.cursors.push(Some(cursor.clone()));
        Some(cursor)
    }

    pub fn take_next_rest(&mut self) -> Option<u64> {
        let next = self.pages + 1;
        if !has_rest_page(next) {
            return None;
        }
        self.pages = next;
        Some(next)
    }

    pub fn render_end_row(&self, on_retry: impl Fn(&mut App) + 'static, cx: &App) -> AnyElement {
        let p = cx.palette();
        let Some(end) = &self.end_row else {
            return Empty.into_any_element();
        };
        let inner = match end {
            EndRow::Loading => hstack(8.)
                .justify_center()
                .text_size(px(13.))
                .text_color(color(p.fg_muted))
                .child(Spinner::new())
                .child("Loading…")
                .into_any_element(),
            EndRow::Failed(why) => hstack(10.)
                .justify_center()
                .child(div().text_size(px(13.)).text_color(color(p.fg_danger)).child(why.clone()))
                .child(Button::new("paging-retry-more").small().label("Try again").on_click(move |_, _, cx| {
                    on_retry(cx);
                }))
                .into_any_element(),
            EndRow::Limit => div()
                .text_size(px(13.))
                .text_color(color(p.fg_muted))
                .child("GitHub only gives the first 1,000 results.")
                .into_any_element(),
        };
        div().w_full().py(px(14.)).px(px(16.)).flex().justify_center().child(inner).into_any_element()
    }
}
