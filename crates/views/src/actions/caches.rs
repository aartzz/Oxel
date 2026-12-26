//! What a repository's workflows keep between runs, and how much room is left for it.

use std::collections::HashSet;

use github::{
    actions::{Cache, CacheUsage, Caches},
    models::Repository,
};
use gpui_kit::{prelude::*, *};
use store::{Change, OutboxEntry, Store};
use sync::{
    Action, Priority, Want,
    actions::{self as wants, RunChange},
    code,
};
use ui::{
    ActiveLook, Button, ButtonVariant, Input, InputEvent, InputState, Octicon, Scrollbar, WindowExt, color, octicon,
    time,
};

use super::{Leave, Refresh, refusals, refused};
use crate::{
    Page, Route,
    bits::{EMPTY_LIST, heading, hstack, icon_button, leads_to, list_box, row_height, side_column, vstack},
    code::{format_bytes, state_box},
    hub,
};

/// What GitHub keeps for a repository, unless its owner pays for more.
const LIMIT: u64 = 10 << 30;
const HEAD: f32 = 41.;

pub struct CachesPage {
    account: u64,
    repo: String,
    keys: HashSet<String>,
    repo_info: Option<Repository>,
    caches: Vec<Cache>,
    usage: Option<CacheUsage>,
    /// Those that the typed words leave.
    shown: Vec<usize>,
    /// Some pages of the answer are still on their way.
    partly: bool,
    input: Entity<InputState>,
    list: ListState,
    refused: Vec<(OutboxEntry, RunChange)>,
    focus: FocusHandle,
}

/// All saved pages, and whether some are missing.
fn saved(store: &Store, account: u64, key: &str) -> (Vec<Cache>, bool) {
    let mut all = vec![];
    for n in 1.. {
        let key = if n == 1 { key.to_string() } else { format!("{key}#{n}") };
        let Ok(Some(page)) = store.page(account, &key) else { return (all, n > 1) };
        all.extend(serde_json::from_str::<Caches>(&page.body).unwrap_or_default().actions_caches);
        if page.next.is_none() {
            break;
        }
    }
    (all, false)
}

/// `main`, or `#42` for a pull request.
fn short_ref(reference: &str) -> String {
    if let Some(number) = reference.strip_prefix("refs/pull/").and_then(|r| r.split('/').next()) {
        return format!("#{number}");
    }
    let name = reference.strip_prefix("refs/heads/").or_else(|| reference.strip_prefix("refs/tags/"));
    name.unwrap_or(reference).to_string()
}

fn matches(cache: &Cache, words: &str) -> bool {
    let place = short_ref(&cache.reference).to_lowercase();
    let key = cache.key.to_lowercase();
    words.to_lowercase().split_whitespace().all(|w| match w.strip_prefix("branch:") {
        Some(branch) => place == branch,
        None => key.contains(w) || place.contains(w),
    })
}

impl CachesPage {
    pub fn new(account: u64, repo: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| match change {
            Change::Page(account, key) if *account == this.account && this.keys.contains(key) => this.reload(cx),
            Change::Outbox(account) if *account == this.account => this.reload(cx),
            _ => {}
        })
        .detach();
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Filter by key, or branch:main"));
        cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.filter(cx);
            }
        })
        .detach();
        let mut this = Self {
            account,
            repo,
            keys: HashSet::new(),
            repo_info: None,
            caches: vec![],
            usage: None,
            shown: vec![],
            partly: false,
            input,
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            refused: vec![],
            focus: cx.focus_handle(),
        };
        this.reload(cx);
        this.ask(15, cx);
        this
    }

    fn want(&mut self, want: Want, max_age: u64, cx: &App) {
        self.keys.insert(want.key());
        hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
    }

    fn ask(&mut self, max_age: u64, cx: &App) {
        self.want(code::repository(&self.repo), max_age.max(60), cx);
        self.want(wants::caches(&self.repo), max_age, cx);
        self.want(wants::cache_usage(&self.repo), max_age, cx);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let store = hub(cx).read(cx).store.clone();
        self.repo_info = store.page_as(self.account, &code::repository(&self.repo).key()).ok().flatten();
        self.usage = store.page_as(self.account, &wants::cache_usage(&self.repo).key()).ok().flatten();
        (self.caches, self.partly) = saved(&store, self.account, &wants::caches(&self.repo).key());
        self.refused =
            refused(&store, self.account, &self.repo, |change| matches!(change, RunChange::DeleteCache { .. }));
        self.filter(cx);
    }

    fn filter(&mut self, cx: &mut Context<Self>) {
        let words = self.input.read(cx).value().to_string();
        self.shown = (0..self.caches.len()).filter(|&i| matches(&self.caches[i], &words)).collect();
        if self.list.item_count() != self.shown.len() {
            self.list.splice(0..self.list.item_count(), self.shown.len());
        }
        cx.notify();
    }

    fn can_write(&self) -> bool {
        self.repo_info.as_ref().is_some_and(|r| r.permissions.push && !r.archived)
    }

    fn delete(&self, ids: Vec<u64>, title: String, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (view, ids) = (view.clone(), ids.clone());
            dialog
                .title(title.clone())
                .description("The next run that needs it takes longer, because it has to make it again.")
                .show_cancel(true)
                .ok_text(if ids.len() == 1 { "Delete cache" } else { "Delete caches" })
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        let engine = hub(cx).read(cx).engine.clone();
                        for &cache in &ids {
                            let change = RunChange::DeleteCache { cache };
                            let _ = engine.act(this.account, Action::Run { repo: this.repo.clone(), change });
                        }
                        this.reload(cx);
                    });
                    true
                })
        });
    }

    fn row(&self, index: usize, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let Some(cache) = self.shown.get(index).and_then(|&i| self.caches.get(i)) else {
            return div().into_any_element();
        };
        let (id, key) = (cache.id, cache.key.clone());
        let used = format!("Used {}", time::ago(&cache.last_accessed_at, now));
        let small = |text: String| div().flex_none().text_size(px(12.)).text_color(color(p.fg_muted)).child(text);
        hstack(12.)
            .id(("cache", id))
            .w_full()
            .h(row_height(54., 40., cx))
            .px(px(16.))
            .when(index + 1 < self.shown.len(), |d| d.border_b_1().border_color(color(p.border_muted)))
            .child(octicon(Octicon::Cache, p.fg_muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(cx.look().code_font.clone())
                    .text_size(px(12.))
                    .child(key.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .max_w(px(180.))
                    .truncate()
                    .px(px(7.))
                    .py(px(2.))
                    .rounded(px(6.))
                    .bg(color(p.bg_accent_muted))
                    .font_family(cx.look().code_font.clone())
                    .text_size(px(12.))
                    .text_color(color(p.fg_link))
                    .child(short_ref(&cache.reference)),
            )
            .child(small(used).w(px(130.)))
            .child(small(format_bytes(cache.size_in_bytes)).w(px(64.)))
            .when(self.can_write(), |d| {
                d.child(icon_button(("cache-delete", id), Octicon::Trash, "Delete cache", p).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.delete(vec![id], format!("Delete {key}?"), window, cx);
                    },
                )))
            })
            .into_any_element()
    }

    fn head(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let back = Route::Actions { repo: self.repo.clone(), workflow: String::new(), query: String::new() };
        let back = leads_to(div().id("caches-back").aria_label("All workflows"), self.account, back);
        let usage = self.usage.as_ref().map(|usage| {
            let used = usage.active_caches_size_in_bytes;
            let share = (used as f32 / LIMIT as f32).clamp(0., 1.);
            let tint = if share > 0.9 { p.fg_attention } else { p.fg_accent };
            let words = format!("{} of the usual {} used", format_bytes(used), format_bytes(LIMIT));
            let about =
                "GitHub deletes what wasn't used for 7 days, and the oldest when the room runs out. An owner can pay for more.";
            vstack(6.)
                .child(div().font_weight(FontWeight::MEDIUM).child(words))
                .child(
                    div()
                        .h(px(8.))
                        .w_full()
                        .rounded(px(4.))
                        .bg(color(p.border_muted))
                        .child(div().h_full().rounded(px(4.)).w(relative(share)).bg(color(tint))),
                )
                .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(about))
        });
        let search = div().w(px(320.)).flex_shrink(1.).child(
            Input::new(&self.input)
                .prefix(octicon(Octicon::Search, p.fg_muted))
                .aria_label("Filter caches")
                .cleanable(true),
        );
        vstack(16.)
            .flex_none()
            .child(
                vstack(4.)
                    .child(
                        hstack(4.)
                            .text_size(px(12.))
                            .child(octicon(Octicon::ArrowLeft, p.fg_muted).size(px(12.)))
                            .child(back.text_color(color(p.fg_link)).child("All workflows")),
                    )
                    .child(hstack(8.).child(heading("Caches")).child(div().flex_1()).child(search)),
            )
            .children(usage)
            .children(refusals(&self.refused, cx))
    }

    fn list_head(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let filtered = !self.input.read(cx).value().trim().is_empty();
        let size: u64 = self.shown.iter().map(|&i| self.caches[i].size_in_bytes).sum();
        let count = match self.shown.len() {
            1 => "1 cache".to_string(),
            n => format!("{n} caches"),
        };
        let more = if self.partly { ", more are loading" } else { "" };
        let ids: Vec<u64> = self.shown.iter().map(|&i| self.caches[i].id).collect();
        // Only what a filter picked out. Deleting everything takes one more step this way.
        let all = (filtered && self.can_write() && !ids.is_empty()).then(|| {
            let title = format!("Delete {count}?");
            Button::new("delete-shown").small().label(format!("Delete {count}…")).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.delete(ids.clone(), title.clone(), window, cx);
                },
            ))
        });
        hstack(8.)
            .flex_none()
            .h(px(HEAD))
            .pl(px(16.))
            .pr(px(8.))
            .bg(color(p.bg_muted))
            .border_b_1()
            .border_color(color(p.border_default))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(format!("{count}, {}{more}", format_bytes(size))))
            .child(div().flex_1())
            .children(all)
    }
}

impl Focusable for CachesPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for CachesPage {
    fn title(&self, _: &App) -> SharedString {
        format!("Caches · {}", self.repo.split('/').next_back().unwrap_or(&self.repo)).into()
    }

    fn heading(&self, _: &App) -> SharedString {
        format!("{} · Actions", self.repo.replace('/', " / ")).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Cache, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(Route::Caches(self.repo.clone()))
    }
}

impl Render for CachesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let (height, body) = if self.shown.is_empty() {
            let key = wants::caches(&self.repo).key();
            let state = hub(cx).read(cx).engine.page_state(self.account, &key);
            let view = cx.weak_entity();
            let empty = if self.caches.is_empty() { "No workflow keeps a cache here." } else { "No caches match." };
            let retry = std::rc::Rc::new(move |cx: &mut App| {
                let _ = view.update(cx, |this, cx| {
                    this.ask(0, cx);
                    cx.notify();
                });
            });
            (EMPTY_LIST, state_box(self.account, &state, empty, retry, cx))
        } else {
            let (now, view) = (time::now(), cx.entity());
            let rows =
                list(self.list.clone(), move |i, _, cx| view.update(cx, |this, cx| this.row(i, now, cx))).size_full();
            let body = div().relative().flex_1().min_h_0().child(rows).child(Scrollbar::vertical(&self.list));
            (f32::from(row_height(54., 40., cx)) * self.shown.len() as f32, body.into_any_element())
        };
        div()
            .id("caches-page")
            .key_context("Actions Findable")
            .track_focus(&self.focus)
            .size_full()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &crate::find::Open, window, cx| {
                this.input.read(cx).focus_handle(cx).focus(window, cx);
            }))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.ask(0, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Leave, window, cx| this.focus.clone().focus(window, cx)))
            .child(
                side_column(window)
                    .h_full()
                    .py(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(self.head(cx))
                    .child(list_box(HEAD + height, p).child(self.list_head(cx)).child(body)),
            )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn filters_by_key_and_branch() {
        let cache =
            |key: &str, reference: &str| Cache { key: key.into(), reference: reference.into(), ..Default::default() };
        let main = cache("Linux-cargo-9f", "refs/heads/main");
        let pull = cache("Linux-cargo-main", "refs/pull/42/merge");
        assert_eq!((short_ref(&main.reference), short_ref(&pull.reference)), ("main".into(), "#42".into()));
        assert!(matches(&main, "") && matches(&main, "linux CARGO") && !matches(&main, "macos"));
        assert!(matches(&main, "branch:main") && !matches(&pull, "branch:main"));
        assert!(matches(&pull, "#42"));
        // A part of a branch's name isn't the branch.
        assert!(!matches(&main, "branch:mai"));
    }
}
