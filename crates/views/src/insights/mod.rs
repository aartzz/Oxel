//! The tab "Insights" of a repository: its numbers, drawn as charts.
//!
//! The page around them is here. Each entry at the left is a [`Part`] with a file of its own.

mod community;
mod contributors;
mod dependencies;
mod frequency;
mod performance;
mod pulse;
mod stars;
mod traffic;

use std::{collections::HashMap, rc::Rc, time::Duration};

use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{Priority, Want, insights::is_counting};
use ui::{ActiveLook, Octicon, color, octicon, time};

use crate::{
    Page, Route,
    bits::{counter, hstack, leads_to, page_column, strong, vstack},
    code::{Refresh, page_heading, state_box},
    hub,
    route::InsightsTab,
};

/// The numbers change slowly, and GitHub counts them anew at most once an hour.
const FRESH: u64 = 60 * 60;
const SIDEBAR_WIDTH: f32 = 220.;
const NARROW_AT: f32 = 900.;

/// When to ask again for an answer that GitHub still counts, in seconds.
const AGAIN: [u64; 3] = [3, 10, 30];

/// How often each answer was asked for again.
pub(crate) type Tries = HashMap<String, usize>;

/// One of the pages of this tab.
pub(crate) trait Part: Render + Sized {
    fn account(&self) -> u64;
    /// How old an answer may be, in seconds, before opening the page asks again.
    fn fresh(&self) -> u64 {
        FRESH
    }
    /// Everything it shows, the most important answer first. Called again after each answer, so
    /// one answer can lead to the next.
    fn wants(&self, cx: &App) -> Vec<Want>;
    /// Reads the saved answers.
    fn reload(&mut self, cx: &mut Context<Self>);
    fn tries(&mut self) -> &mut Tries;
}

fn ask<P: Part>(part: &P, max_age: u64, cx: &App) {
    let engine = &hub(cx).read(cx).engine;
    for want in part.wants(cx) {
        engine.want(part.account(), want, Priority::Now, max_age);
    }
}

/// Fills a new part, and keeps it up to date.
pub(crate) fn start<P: Part>(part: &mut P, cx: &mut Context<P>) {
    cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| {
        let Change::Page(account, key) = change else { return };
        if *account != this.account() {
            return;
        }
        let Some(want) = this.wants(cx).into_iter().find(|w| w.key() == *key) else { return };
        again(this, want, cx);
        this.reload(cx);
        ask_new(this, cx);
        cx.notify();
    })
    .detach();
    part.reload(cx);
    ask(part, part.fresh(), cx);
}

/// Asks for what an answer led to. What already failed isn't asked for in circles.
fn ask_new<P: Part>(part: &P, cx: &App) {
    let engine = &hub(cx).read(cx).engine;
    for want in part.wants(cx) {
        if engine.page_state(part.account(), &want.key()).error.is_none() {
            engine.want(part.account(), want, Priority::Now, part.fresh());
        }
    }
}

/// Asks again a little later if GitHub still counts.
fn again<P: Part>(part: &mut P, want: Want, cx: &mut Context<P>) {
    let (account, key) = (part.account(), want.key());
    let state = hub(cx).read(cx).engine.page_state(account, &key);
    if state.loading || !is_counting(&state) {
        return;
    }
    let tries = part.tries().entry(key).or_default();
    let Some(&pause) = AGAIN.get(*tries) else { return };
    *tries += 1;
    cx.spawn(async move |this, cx| {
        cx.background_executor().timer(Duration::from_secs(pause)).await;
        let _ = this.update(cx, |_, cx| hub(cx).read(cx).engine.want(account, want, Priority::Now, 0));
    })
    .detach();
}

/// What a part shows in place of an answer that isn't there: that it loads or is being counted, or
/// what went wrong.
pub(crate) fn missing<P: Part>(part: &P, want: &Want, empty: &'static str, cx: &Context<P>) -> AnyElement {
    let (account, key) = (part.account(), want.key());
    let mut state = hub(cx).read(cx).engine.page_state(account, &key);
    if is_counting(&state) {
        state.error = None;
        state.loading = true;
    }
    let view = cx.weak_entity();
    let retry = move |cx: &mut App| {
        let _ = view.update(cx, |this, cx| {
            this.tries().clear();
            ask(this, 0, cx);
            cx.notify();
        });
    };
    let inner = state_box(account, &state, empty, Rc::new(retry), cx);
    boxed(cx).min_h(px(240.)).flex().child(inner).into_any_element()
}

/// Whether GitHub still counts after the last try.
pub(crate) fn takes_longer<P: Part>(part: &mut P, want: &Want) -> bool {
    part.tries().get(&want.key()).is_some_and(|n| *n >= AGAIN.len())
}

/// Whether days so far apart need their year.
pub(crate) fn over_a_year(from: i64, to: i64) -> bool {
    to - from > 365 * 86_400
}

/// "Dec 3", or "Dec 3, 2024" in a chart of several years.
pub(crate) fn day_label(ts: i64, with_year: bool) -> SharedString {
    let full = || time::day(&format!("{}T00:00:00Z", time::iso_day(ts)));
    with_year.then(full).flatten().unwrap_or_else(|| time::short_day(ts)).into()
}

pub(crate) fn boxed(cx: &App) -> Div {
    vstack(0.).rounded(px(6.)).border_1().border_color(color(cx.palette().border_default)).overflow_hidden()
}

/// A box with a title and what is in it, as most charts have.
pub(crate) fn card(title: impl Into<SharedString>, about: impl Into<SharedString>, cx: &App) -> Div {
    let p = cx.palette();
    let about = div().text_size(px(12.)).text_color(color(p.fg_muted)).child(about.into());
    let head = vstack(2.).child(strong(title)).child(about);
    boxed(cx).p(px(16.)).gap(px(12.)).child(head)
}

/// A part that scrolls as a whole.
pub(crate) fn scrolled(id: &'static str, content: impl IntoElement) -> AnyElement {
    div().id(id).size_full().overflow_y_scroll().child(vstack(16.).pb(px(24.)).child(content)).into_any_element()
}

/// An entry in the column at the left.
pub(crate) struct Entry {
    pub name: &'static str,
    pub icon: Octicon,
    pub count: Option<usize>,
    pub active: bool,
    pub route: Route,
}

/// Pages of a tab at the left, or above in a narrow window, and the open one beside them.
pub(crate) fn beside(account: u64, entries: Vec<Entry>, body: AnyElement, window: &Window, cx: &App) -> Div {
    let p = cx.palette();
    let narrow = window.viewport_size().width < px(NARROW_AT);
    let entries = entries.into_iter().map(|e| {
        let row = hstack(8.)
            .id(e.name)
            .aria_label(e.name)
            .px(px(10.))
            .py(px(6.))
            .rounded(px(6.))
            .when(!narrow, |d| d.w_full())
            .when(e.active, |d| d.bg(color(p.control_transparent_bg_selected)).font_weight(FontWeight::SEMIBOLD))
            .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
            .child(octicon(e.icon, p.fg_muted).flex_none())
            .child(div().flex_1().min_w_0().truncate().child(e.name))
            .children(e.count.filter(|n| *n > 0).map(|n| counter(n, p)));
        leads_to(row, account, e.route)
    });
    let column = page_column(window).flex_1().min_h_0().flex();
    let body = div().flex_1().min_w_0().min_h_0().child(body);
    if narrow {
        let above = div().flex().flex_wrap().flex_none().gap(px(4.)).pb(px(12.)).children(entries);
        column.flex_col().child(above).child(body)
    } else {
        column.gap(px(24.)).child(vstack(2.).flex_none().w(px(SIDEBAR_WIDTH)).children(entries)).child(body.h_full())
    }
}

/// Asks GitHub again for everything a part shows.
pub(crate) type Refresher = Rc<dyn Fn(&mut App)>;

pub struct InsightsPage {
    account: u64,
    repo: String,
    tab: InsightsTab,
    period: String,
    part: AnyView,
    refresh: Refresher,
    focus: FocusHandle,
}

pub(crate) fn made<P: Part>(part: Entity<P>) -> (AnyView, Refresher) {
    let view = part.clone().into();
    let refresh = move |cx: &mut App| {
        part.update(cx, |part, cx| {
            part.tries().clear();
            ask(part, 0, cx);
            cx.notify();
        });
    };
    (view, Rc::new(refresh))
}

impl InsightsPage {
    pub fn new(
        account: u64,
        repo: String,
        tab: InsightsTab,
        period: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let of = repo.clone();
        let (part, refresh) = match tab {
            InsightsTab::Pulse => made(cx.new(|cx| pulse::Pulse::new(account, of, period.clone(), cx))),
            InsightsTab::Contributors => made(cx.new(|cx| contributors::Contributors::new(account, of, cx))),
            InsightsTab::Community => made(cx.new(|cx| community::CommunityPart::new(account, of, cx))),
            InsightsTab::Traffic => made(cx.new(|cx| traffic::TrafficPart::new(account, of, cx))),
            InsightsTab::Commits => made(cx.new(|cx| frequency::Commits::new(account, of, cx))),
            InsightsTab::CodeFrequency => made(cx.new(|cx| frequency::Frequency::new(account, of, cx))),
            InsightsTab::Stars => made(cx.new(|cx| stars::Stars::new(account, of, cx))),
            InsightsTab::Dependencies => made(cx.new(|cx| dependencies::Dependencies::new(account, of, window, cx))),
            InsightsTab::ActionsPerformance => made(cx.new(|cx| performance::Performance::new(account, of, cx))),
        };
        Self { account, repo, tab, period, part, refresh, focus: cx.focus_handle() }
    }

    fn place(&self) -> Route {
        Route::Insights { repo: self.repo.clone(), page: self.tab, period: self.period.clone() }
    }
}

fn icon_of(tab: InsightsTab) -> Octicon {
    match tab {
        InsightsTab::Pulse => Octicon::Pulse,
        InsightsTab::Contributors => Octicon::People,
        InsightsTab::Community => Octicon::CodeOfConduct,
        InsightsTab::Traffic => Octicon::Eye,
        InsightsTab::Commits => Octicon::GitCommit,
        InsightsTab::CodeFrequency => Octicon::Diff,
        InsightsTab::Stars => Octicon::Star,
        InsightsTab::Dependencies => Octicon::Package,
        InsightsTab::ActionsPerformance => Octicon::Stopwatch,
    }
}

impl Focusable for InsightsPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for InsightsPage {
    fn title(&self, _: &App) -> SharedString {
        self.place().title().into()
    }

    fn heading(&self, _: &App) -> SharedString {
        format!("{} · {}", self.repo.replace('/', " / "), self.tab.name()).into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (self.place().icon(), cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(self.place())
    }
}

impl Render for InsightsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entries = InsightsTab::ALL.map(|tab| Entry {
            name: tab.name(),
            icon: icon_of(tab),
            count: None,
            active: tab == self.tab,
            route: Route::insights(&self.repo, tab),
        });
        let forks = Entry {
            name: "Forks",
            icon: Octicon::RepoForked,
            count: None,
            active: false,
            route: Route::Forks(self.repo.clone()),
        };
        let entries = entries.into_iter().chain([forks]).collect();
        div()
            .id("insights-page")
            .key_context("Code")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(cx.palette().bg_default))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.refresh.clone()(cx)))
            .child(page_heading("Insights", self.tab.name(), window, cx))
            .child(beside(self.account, entries, self.part.clone().into_any_element(), window, cx))
    }
}
