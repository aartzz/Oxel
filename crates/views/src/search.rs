//! Pull requests and issues found with GitHub's search syntax.

use std::collections::{HashMap, HashSet};

use github::{
    lists::{DetailsAnswer, PullChecks},
    models::{Issue, SearchPage},
};
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{Priority, Want, lists, wants};
use ui::{
    ActiveLook, Button, ButtonVariants, DropdownMenu, Input, InputEvent, InputState, Octicon, Palette, PopupMenuItem,
    Scrollbar, Spinner, color, octicon, time,
};

use crate::{
    Page, Route, SettingsChanged,
    ahead::Ahead,
    avatar,
    bits::{counter, grouped, has_profile, heading, hstack, label_chip, page_column, row_height, vstack},
    cards::{self, Subject},
    export::Export,
    hub,
    many::{Finished, Many, plan::Target},
    picker::{Picker, PickerEvent, PickerItem, PickerVisual},
    route::single_repo,
    saved, saved_news,
    shape::{self, By, Column, Facts, Foot, Heads, Shape},
    similar::Similar,
    terms,
    thread::peek::{ClosePeek, PeekDown, PeekUp, Peeking, TogglePeek},
};

gpui_kit::actions!(search, [Next, Previous, Open, OpenBackground, FocusSearch, FocusList, Refresh]);

pub(crate) fn keys() -> Vec<crate::keys::Key> {
    use crate::keys::key;
    let nav = Some("Search && !Input");
    vec![
        key("home", crate::keys::FirstRow, nav, "First row", "Search"),
        key("end", crate::keys::LastRow, nav, "Last loaded row", "Search"),
        key("j", Next, nav, "Next result", "Search"),
        key("down", Next, nav, "Next result", "Search"),
        key("k", Previous, nav, "Previous result", "Search"),
        key("up", Previous, nav, "Previous result", "Search"),
        key("enter", Open, nav, "Open", "Search"),
        key("o", Open, nav, "Open", "Search"),
        key("cmd-enter", OpenBackground, nav, "Open in background", "Search"),
        key("/", FocusSearch, nav, "Focus search", "Search"),
        key("cmd-f", FocusSearch, Some("Filterable"), "Focus search", "Search"),
        key("cmd-r", Refresh, Some("Search"), "Refresh", "Search"),
        key("escape", FocusList, Some("Search > Input"), "Focus list", "Search"),
    ]
}

/// Saved answers younger than this are shown without asking again.
const FRESH: u64 = 30;
const PER_PAGE: u64 = 50;
/// GitHub's Search API stops at 1,000 results.
const MAX_RESULTS: u64 = 1_000;
const ROW_HEIGHT: f32 = 65.;
const HEAD_HEIGHT: f32 = 49.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Preset {
    label: &'static str,
    query: &'static str,
}

const PULL_PRESETS: &[Preset] = &[
    Preset { label: "Created", query: "is:open author:@me" },
    Preset { label: "Assigned", query: "is:open assignee:@me" },
    Preset { label: "Mentioned", query: "is:open mentions:@me" },
    Preset { label: "Review requests", query: "is:open review-requested:@me" },
];

const ISSUE_PRESETS: &[Preset] = &[
    Preset { label: "Created", query: "is:open author:@me" },
    Preset { label: "Assigned", query: "is:open assignee:@me" },
    Preset { label: "Mentioned", query: "is:open mentions:@me" },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SortOption {
    id: &'static str,
    label: &'static str,
}

const SORTS: &[SortOption] = &[
    SortOption { id: "created", label: "Newest" },
    SortOption { id: "created-asc", label: "Oldest" },
    SortOption { id: "updated", label: "Recently updated" },
    SortOption { id: "updated-asc", label: "Least recently updated" },
    SortOption { id: "comments", label: "Most commented" },
    SortOption { id: "comments-asc", label: "Least commented" },
    SortOption { id: "relevance", label: "Best match" },
];

fn presets_for(pulls: bool) -> &'static [Preset] {
    if pulls { PULL_PRESETS } else { ISSUE_PRESETS }
}

/// Replaces what the search says about the state, or adds it.
fn with_state(query: &str, state: &str) -> String {
    terms::replace(query, |term| terms::state_of(term).is_some(), &[format!("is:{state}")])
}

/// The search without its `sort:`, and what that asks for. Newest first when there is none.
fn split_sort(query: &str) -> (String, &'static str) {
    let wanted = terms::values(query, "sort").pop().unwrap_or_default();
    let sort = SORTS.iter().find(|s| s.id == wanted.trim_end_matches("-desc")).unwrap_or(&SORTS[0]);
    (terms::without_sort(query), sort.id)
}

/// Puts the order into the search, the way github.com writes it.
fn with_sort(query: &str, sort: &str) -> String {
    let (rest, _) = split_sort(query);
    match sort {
        _ if sort == SORTS[0].id => rest,
        _ if sort.ends_with("-asc") || sort == "relevance" => format!("{rest} sort:{sort}").trim().into(),
        _ => format!("{rest} sort:{sort}-desc").trim().into(),
    }
}

/// Which state filter (`"open"` or `"closed"`) is active in `query`, if any.
fn query_state(query: &str) -> Option<&'static str> {
    match terms::state(query)? {
        "open" => Some("open"),
        "closed" | "merged" => Some("closed"),
        _ => None,
    }
}

/// Repository `"owner/name"` from a GitHub API `repository_url`.
pub fn repo_of(repository_url: &str) -> &str {
    repository_url.split_once("/repos/").map_or("", |(_, rest)| rest.trim_end_matches('/'))
}

/// Prepends `is:pr ` or `is:issue ` before sending the query to GitHub.
pub fn api_query(query: &str, pulls: bool) -> String {
    let prefix = if pulls { "is:pr" } else { "is:issue" };
    let text = terms::guarded(&split_sort(query).0);
    if text.is_empty() { prefix.into() } else { format!("{prefix} {text}") }
}

pub fn item_icon(issue: &Issue, pulls: bool, p: &Palette) -> (Octicon, u32) {
    if issue.is_pull_request() || pulls {
        if issue.pull_request.as_ref().and_then(|pr| pr.merged_at.as_deref()).is_some() {
            (Octicon::GitMerge, p.fg_done)
        } else if !issue.is_open() {
            (Octicon::GitPullRequestClosed, p.fg_closed)
        } else if issue.draft {
            (Octicon::GitPullRequestDraft, p.fg_muted)
        } else {
            (Octicon::GitPullRequest, p.fg_open)
        }
    } else if issue.is_open() {
        (Octicon::IssueOpened, p.fg_open)
    } else if matches!(issue.state_reason.as_deref(), Some("not_planned" | "duplicate")) {
        (Octicon::Skip, p.fg_muted)
    } else {
        (Octicon::IssueClosed, p.fg_done)
    }
}

fn item_subtitle(issue: &Issue, now: i64) -> String {
    let (verb, when) = if let Some(merged) = issue.pull_request.as_ref().and_then(|pr| pr.merged_at.as_deref()) {
        ("merged", merged)
    } else if !issue.is_open() {
        ("closed", issue.closed_at.as_deref().unwrap_or(&issue.updated_at))
    } else {
        ("opened", issue.created_at.as_str())
    };
    let ago = time::ago(when, now);
    let author = issue.user.as_ref().map(|u| u.login.as_str()).filter(|s| !s.is_empty());
    match (ago.is_empty(), author) {
        (false, Some(by)) => format!("#{} {verb} {ago} by {by}", issue.number),
        (false, None) => format!("#{} {verb} {ago}", issue.number),
        (true, Some(by)) => format!("#{} {verb} by {by}", issue.number),
        (true, None) => format!("#{} {verb}", issue.number),
    }
}

fn kind_name(pulls: bool) -> &'static str {
    if pulls { "pulls" } else { "issues" }
}

pub struct SearchView {
    account: u64,
    query: String,
    pulls: bool,
    input: Entity<InputState>,
    /// Asks for the name of a search that is about to be saved.
    naming: Option<Entity<saved::Naming>>,
    /// In the order of the groups, if there are any.
    items: Vec<Issue>,
    shape: Shape,
    local: crate::local_search::Matches,
    similar: Similar,
    /// GitHub looked for the exact words after all.
    incomplete: bool,
    exact: bool,
    heads: Heads,
    /// How many different ones are here.
    here: usize,
    /// Reviews, checks and lines by node id, only asked for when they show.
    details: HashMap<String, PullChecks>,
    /// The node ids of each page.
    node_ids: Vec<Vec<String>>,
    total_count: Option<u64>,
    /// Number of pages (1..=pages) currently requested for this query and sort.
    pages: u64,
    /// Number of consecutive pages actually loaded from the store.
    loaded_pages: u64,
    /// True once a loaded page returned fewer than `PER_PAGE` items.
    exhausted: bool,
    /// Keys of the pages currently requested, for filtering `Change::Page`.
    keys: Vec<String>,
    pub(crate) many: Entity<Many>,
    selected: Option<usize>,
    peek: Peeking,
    ahead: Ahead,
    scroll: ListState,
    export: Entity<Export>,
    repo_picker: Option<Entity<Picker>>,
    focus: FocusHandle,
}

impl SearchView {
    pub fn new(account: u64, query: String, pulls: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = if pulls { "Search pull requests" } else { "Search issues" };
        let initial = query.clone();
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(initial));
        cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                let next = this.input.read(cx).value().trim().to_string();
                this.run_query(next, false, window, cx);
                this.focus.clone().focus(window, cx);
            }
        })
        .detach();

        let focus = cx.focus_handle();
        let many = cx.new(|cx| Many::new(account, focus.clone(), true, cx));
        cx.observe(&many, |this, _, cx| {
            this.scroll.remeasure();
            cx.notify();
        })
        .detach();
        cx.subscribe(&many, |this, _, _: &Finished, cx| {
            for page in 1..=this.pages {
                this.ask_page(page, 0, cx);
            }
            let ids = this.node_ids.clone();
            this.load_details(&ids, Some(0), cx);
        })
        .detach();
        let hub = hub(cx).clone();
        cx.subscribe(&hub, |this, _, change: &Change, cx| match change {
            Change::Page(acc, key) if *acc == this.account && this.keys.contains(key) => {
                let first = this.want_for(1).key();
                match this.is_similar() && this.similar.gave_up(&this.query, this.account, &first, cx) {
                    true => this.restart(cx),
                    false => this.reload(cx),
                }
            }
            Change::Image(_) => cx.notify(),
            _ => {}
        })
        .detach();
        cx.subscribe(&hub, |this, _, _: &SettingsChanged, cx| {
            this.scroll.remeasure();
            cx.notify();
        })
        .detach();

        saved_news::follow(cx);
        let mut this = Self {
            account,
            query,
            pulls,
            input,
            naming: None,
            items: Vec::new(),
            local: Default::default(),
            similar: Default::default(),
            incomplete: false,
            exact: false,
            shape: Shape::saved(&hub.read(cx).store, account, None, kind_name(pulls)),
            heads: Heads::new(),
            here: 0,
            details: HashMap::new(),
            node_ids: vec![],
            total_count: None,
            pages: 1,
            loaded_pages: 0,
            exhausted: false,
            keys: Vec::new(),
            selected: None,
            peek: Default::default(),
            ahead: Default::default(),
            scroll: ListState::new(0, ListAlignment::Top, px(400.)),
            repo_picker: None,
            export: cx.new(|cx| Export::new(account, cx)),
            focus,
            many,
        };
        this.local.load(this.account, &this.query, this.pulls, None, |v| &mut v.local, cx);
        this.reset_keys(cx);
        this.reload(cx);
        this.ask_page(1, FRESH, cx);
        this
    }

    fn is_similar(&self) -> bool {
        !self.pulls && self.similar.applies(&self.query)
    }

    fn want_for(&self, page: u64) -> Want {
        if self.is_similar() {
            return wants::search_similar(&api_query(&self.query, false), page);
        }
        wants::search(&api_query(&self.query, self.pulls), split_sort(&self.query).1, page)
    }

    fn reset_keys(&mut self, cx: &mut Context<Self>) {
        let (text, sort) = (api_query(&self.query, self.pulls), split_sort(&self.query).1);
        self.export.update(cx, |export, cx| export.about(text, sort.into(), cx));
        self.keys = (1..=self.pages).map(|p| self.want_for(p).key()).collect();
    }

    fn ask_page(&mut self, page: u64, max_age: u64, cx: &App) {
        let want = self.want_for(page);
        let key = want.key();
        if !self.keys.contains(&key) {
            self.keys.push(key);
        }
        self.fetch(want, max_age, cx);
    }

    /// `max_age` is 0 after a change and for a refresh. An answer that is on its way may be from before that.
    fn fetch(&self, want: Want, max_age: u64, cx: &App) {
        let engine = &hub(cx).read(cx).engine;
        match max_age {
            0 => engine.renew(self.account, want),
            _ => engine.want(self.account, want, Priority::Now, max_age),
        }
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let store = hub(cx).read(cx).store.clone();
        let mut items = Vec::new();
        let mut seen = HashSet::new();
        let mut total_count = None;
        let mut loaded_pages = 0;
        let mut exhausted = false;
        self.incomplete = false;
        let mut exact = false;
        let mut ids = vec![];
        for page in 1..=self.pages {
            let key = self.want_for(page).key();
            let saved = store.page_as::<SearchPage<Issue>>(self.account, &key).ok().flatten();
            let Some(saved) = saved else { break };
            self.incomplete |= saved.incomplete_results;
            loaded_pages = page;
            if total_count.is_none() {
                total_count = Some(saved.total_count);
                exact = !saved.lexical_fallback_reason.is_empty();
            }
            if (saved.items.len() as u64) < PER_PAGE {
                exhausted = true;
            }
            // Whole pages, so that the next one doesn't change what was asked for this one.
            ids.push(saved.items.iter().map(|i| i.node_id.clone()).filter(|id| !id.is_empty()).collect::<Vec<_>>());
            for item in saved.items {
                if seen.insert(item.id) {
                    items.push(item);
                }
            }
        }
        self.load_details(&ids, None, cx);
        self.node_ids = ids;
        self.here = items.len();
        let (items, heads) = shape::arrange(items, self.shape.by, |item| Facts {
            repo: Some(repo_of(&item.repository_url).to_string()).filter(|repo| !repo.is_empty()),
            milestone: item.milestone.as_ref().map(|m| (m.due_on.clone(), m.title.clone())),
            assignees: item.assignees.iter().map(|a| a.login.clone()).collect(),
            labels: item.labels.iter().map(|l| l.name.clone()).collect(),
            review: self.details.get(&item.node_id).map(|d| d.review_decision.clone()),
        });
        // Rows may come in above what someone reads, or above the row the keys are on.
        let top = self.scroll.logical_scroll_top();
        let find = |at: usize| {
            let spot = shape::spot(&self.heads, at, self.items.get(at)?.id);
            shape::find(&heads, &spot, items.iter().map(|i| i.id))
        };
        let reading = shape::stay(top, &self.heads, &heads, find(top.item_ix));
        // Of one that is gone, the keys go on from its place.
        let last = items.len().checked_sub(1);
        let selected = self.selected.and_then(|at| find(at).or(last.map(|last| at.min(last))));
        let rows = items
            .iter()
            .map(|item| Target {
                repo: repo_of(&item.repository_url).into(),
                number: item.number,
                pull: self.pulls || item.pull_request.is_some(),
                open: item.state == "open",
                merged: item.pull_request.as_ref().is_some_and(|pr| pr.merged_at.is_some()),
                labels: item.labels.iter().map(|l| l.name.clone()).collect(),
                assignees: item.assignees.iter().map(|a| a.login.clone()).collect(),
                milestone: item.milestone.as_ref().map(|m| m.number),
            })
            .collect();
        self.many.update(cx, |m, _| m.set_rows(rows));
        let same = self.items.iter().zip(&items).take_while(|(a, b)| a.id == b.id).count();
        self.scroll.splice(same..self.items.len(), items.len() - same);
        self.scroll.remeasure();
        if let Some(place) = reading {
            self.scroll.scroll_to(place);
        }
        self.items = items;
        self.heads = heads;
        self.total_count = total_count;
        self.loaded_pages = loaded_pages;
        self.exhausted = exhausted;
        self.exact = exact;
        self.selected = selected;
        cx.notify();
    }

    fn needs_details(&self) -> bool {
        self.pulls
            && (self.shape.by == Some(By::Review) || self.shape.has(Column::Checks) || self.shape.has(Column::Lines))
    }

    /// REST's search doesn't say how reviews and checks stand, nor how many lines change.
    fn load_details(&mut self, pages: &[Vec<String>], max_age: Option<u64>, cx: &mut Context<Self>) {
        if !self.needs_details() {
            return;
        }
        for ids in pages.iter().flat_map(|page| page.chunks(25)) {
            let want = lists::details(ids);
            let key = want.key();
            let new = !self.keys.contains(&key);
            if let Some(answer) = hub(cx).read(cx).saved::<DetailsAnswer>(self.account, &want) {
                self.details.extend(answer.nodes.iter().flatten().map(|pull| (pull.id.clone(), pull.clone())));
            }
            if let Some(max_age) = max_age.or(new.then_some(FRESH)) {
                self.fetch(want, max_age, cx);
            }
            if new {
                self.keys.push(key);
            }
        }
    }

    fn set_shape(&mut self, new: Shape, cx: &mut Context<Self>) {
        let regrouped = new.by != self.shape.by;
        new.save(&hub(cx).read(cx).store, self.account, None, kind_name(self.pulls));
        self.shape = new;
        // A page that failed would keep the list from going on by itself.
        self.pages = self.pages.min(self.loaded_pages.max(1));
        let ids = self.node_ids.clone();
        self.load_details(&ids, Some(FRESH), cx);
        self.reload(cx);
        if regrouped {
            self.scroll.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.) });
        }
    }

    /// Whether the groups aren't complete. GitHub's search ends after 1,000.
    fn grows(&self) -> bool {
        let capped = self.total_count.is_some_and(|all| all > MAX_RESULTS && all > self.here as u64);
        self.loaded_pages < self.pages || self.has_more() || capped
    }

    /// The end of a list in groups, while GitHub has more.
    fn foot(&self, cx: &Context<Self>) -> Option<Div> {
        if self.shape.by.is_none() || !self.grows() {
            return None;
        }
        let waits = self.loaded_pages < self.pages;
        let state = hub(cx).read(cx).engine.page_state(self.account, &self.want_for(self.pages).key());
        let state = match state.error.filter(|_| waits) {
            Some(why) => Foot::Failed(why.to_string()),
            None if waits => Foot::Loading,
            None if !self.has_more() => Foot::Full,
            None => Foot::Ready,
        };
        let view = cx.weak_entity();
        let more = move |_: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |this, cx| {
                if this.loaded_pages == this.pages {
                    this.pages += 1;
                }
                this.ask_page(this.pages, FRESH, cx);
                this.reload(cx);
            });
        };
        Some(shape::foot(self.here as u64, self.total_count, state, more, cx.palette()))
    }

    fn run_query(&mut self, query: String, sync_input: bool, window: &mut Window, cx: &mut Context<Self>) {
        // One repository's list is a page of its own, and so is the other kind's.
        let route = Route::list(&query, self.pulls);
        if single_repo(&query).is_some() || matches!(route, Route::Pulls(_)) != self.pulls {
            let account = self.account;
            hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, false, cx));
            return;
        }
        self.similar.searching(&self.query, &query);
        self.query = query;
        self.naming = None;
        if sync_input {
            let text = self.query.clone();
            self.input.update(cx, |input, cx| input.set_value(text, window, cx));
        }
        self.restart(cx);
    }

    fn set_sort(&mut self, sort: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        self.run_query(with_sort(&self.query, sort), true, window, cx);
    }

    /// Asks for a name, then keeps the search as a tab.
    fn name_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // With its kind, so that it means the same from any list.
        let kind = if self.pulls { "is:pr" } else { "is:issue" };
        let query = format!("{kind} {}", terms::split_kind(&self.query).0);
        self.naming = Some(saved::Naming::save(query, Self::stop_naming, window, cx));
        cx.notify();
    }

    /// A saved search as this list writes it. One for the other list keeps its kind.
    fn as_here(&self, saved: &str) -> String {
        match (Route::list(saved, self.pulls), self.pulls) {
            (Route::Pulls(text), true) | (Route::Issues(text), false) => text,
            _ => saved.into(),
        }
    }

    fn stop_naming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.naming = None;
        self.focus.clone().focus(window, cx);
        cx.notify();
    }

    fn restart(&mut self, cx: &mut Context<Self>) {
        self.items.clear();
        self.total_count = None;
        self.local.load(self.account, &self.query, self.pulls, None, |v| &mut v.local, cx);
        self.pages = 1;
        self.loaded_pages = 0;
        self.exhausted = false;
        self.many.update(cx, |m, _| m.clear());
        self.selected = None;
        self.reset_keys(cx);
        self.scroll.reset(0);
        self.reload(cx);
        self.ask_page(1, FRESH, cx);
    }

    fn has_more(&self) -> bool {
        if self.exhausted || self.loaded_pages < self.pages {
            return false;
        }
        let Some(total) = self.total_count else { return false };
        let cap = total.min(MAX_RESULTS);
        (self.here as u64) < cap && self.pages * PER_PAGE < cap
    }

    fn maybe_load_more(&mut self, visible_end: usize, cx: &mut Context<Self>) {
        if self.shape.by.is_some() || !self.has_more() || visible_end + 10 < self.items.len() {
            return;
        }
        let last_key = self.want_for(self.pages).key();
        let state = hub(cx).read(cx).engine.page_state(self.account, &last_key);
        if state.loading || state.error.is_some() {
            return;
        }
        let next_page = self.pages + 1;
        self.pages = next_page;
        self.ask_page(next_page, FRESH, cx);
        let view = cx.entity();
        cx.defer(move |cx| view.update(cx, |this, cx| this.reload(cx)));
    }

    fn step(&mut self, by: crate::keys::Movement, cx: &mut Context<Self>) {
        let Some(next) = by.index(self.selected, self.items.len()) else { return };
        self.selected = Some(next);
        self.preload(next, cx);
        self.peek.follow(self.account, self.route_of(next), cx);
        self.scroll.scroll_to_reveal_item(next);
        cx.notify();
    }

    fn route_of(&self, index: usize) -> Option<Route> {
        let issue = self.items.get(index)?;
        let repo = repo_of(&issue.repository_url).to_string();
        let number = issue.number;
        (!repo.is_empty()).then(|| match issue.is_pull_request() || self.pulls {
            true => Route::pull(repo, number),
            false => Route::Issue { repo, number },
        })
    }

    fn look_ahead(&mut self, cx: &mut Context<Self>) {
        let mut ahead = std::mem::take(&mut self.ahead);
        ahead.look(self.account, &self.scroll, |at| self.route_of(at), cx);
        self.ahead = ahead;
    }

    fn preload(&self, index: usize, cx: &mut Context<Self>) {
        if let Some(route) = self.route_of(index) {
            let account = self.account;
            hub(cx).clone().update(cx, |hub, cx| hub.preload(account, &route, cx));
        }
    }

    fn open_item(&mut self, index: usize, background: bool, cx: &mut Context<Self>) {
        let Some(route) = self.route_of(index) else { return };
        self.selected = Some(index);
        let account = self.account;
        hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, background, cx));
        cx.notify();
    }

    fn presets_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let own = hub(cx).read(cx).settings.searches.clone();
        let mut searches: Vec<(SharedString, String)> =
            presets_for(self.pulls).iter().map(|p| (p.label.into(), p.query.into())).collect();
        let count = searches.len();
        searches.extend(own.iter().map(|(name, search)| (name.clone().into(), self.as_here(&search.query))));
        let tabs: Vec<_> = searches
            .into_iter()
            .enumerate()
            .map(|(i, (label, query))| {
                let on = query == self.query.trim();
                let tab = div()
                    .gap(px(6.))
                    .id(("preset", i))
                    .role(Role::Tab)
                    .aria_label(label.clone())
                    .aria_selected(on)
                    .h(px(32.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .border_1()
                    .cursor_pointer()
                    .font_weight(FontWeight::MEDIUM)
                    .map(|d| {
                        if on {
                            d.bg(color(p.bg_accent_emphasis))
                                .border_color(color(p.border_accent_emphasis))
                                .text_color(color(p.fg_on_emphasis))
                        } else {
                            d.bg(color(p.control_bg_rest))
                                .border_color(color(p.border_default))
                                .text_color(color(p.fg_default))
                                .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                        }
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.run_query(query.clone(), true, window, cx);
                    }));
                if i < count {
                    return tab.child(label).into_any_element();
                }
                let j = i - count;
                let (icon, tint) = saved::look(&own[j].1, p);
                let tab = tab
                    .child(octicon(icon, if on { p.fg_on_emphasis } else { tint }))
                    .max_w_full()
                    .child(div().min_w_0().truncate().child(label))
                    .children(saved_news::count(self.account, &own[j].1.query, self.pulls, cx).map(|n| {
                        // The usual counter is grey, which the chosen tab's color swallows.
                        if on { div().child(grouped(n)) } else { counter(grouped(n), p) }
                    }));
                saved::controls(tab, &own, j, on, true)
            })
            .collect();
        let new = Button::new("search-new-item")
            .primary()
            .label(if self.pulls { "New pull request" } else { "New issue" })
            .on_click(cx.listener(|this, _, window, cx| this.open_new(window, cx)));
        hstack(8.)
            .flex_none()
            .child(heading(if self.pulls { "Pull requests" } else { "Issues" }).mr(px(8.)))
            .flex_wrap()
            .children(tabs)
            .children(self.keep_search(cx))
            .child(div().flex_1())
            .child(new)
    }

    /// Keeps the search as a tab, or takes it away again.
    fn keep_search(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some(form) = &self.naming {
            return Some(form.clone().into_any_element());
        }
        let query = self.query.trim().to_string();
        if query.is_empty() || presets_for(self.pulls).iter().any(|p| p.query == query) {
            return None;
        }
        let saved = hub(cx)
            .read(cx)
            .settings
            .searches
            .iter()
            .find(|(_, search)| self.as_here(&search.query) == query)
            .map(|(name, _)| name.clone());
        let button = Button::new("keep-search").ghost();
        let button = match saved {
            Some(name) => button
                .icon(Octicon::BookmarkSlash)
                .label("Remove search")
                .on_click(move |_, window, cx| saved::delete(name.clone(), window, cx)),
            None => button.icon(Octicon::Bookmark).label("Save search").on_click(cx.listener(|this, _, window, cx| {
                this.name_search(window, cx);
            })),
        };
        Some(button.into_any_element())
    }

    fn open_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.repo_picker.take().is_some() {
            cx.notify();
            return;
        }
        let repos = hub(cx).read(cx).store.known_repos(self.account).unwrap_or_default();
        let items: Vec<PickerItem> = repos
            .into_iter()
            .map(|r| PickerItem { id: r.clone(), title: r, detail: None, visual: PickerVisual::Icon(Octicon::Repo) })
            .collect();
        let title = if self.pulls { "New pull request in…" } else { "New issue in…" };
        let picker = cx.new(|cx| Picker::new(title, "Filter repositories", false, items, vec![], window, cx));
        let pulls = self.pulls;
        let account = self.account;
        cx.subscribe_in(&picker, window, move |this, _, event: &PickerEvent, window, cx| {
            this.repo_picker = None;
            if let PickerEvent::Close(chosen) = event
                && let Some(repo) = chosen.first().cloned()
            {
                let route = if pulls { Route::NewPull { repo, range: String::new() } } else { Route::NewIssue(repo) };
                hub(cx).clone().update(cx, |h, cx| h.open(account, route, false, cx));
            }
            this.focus.clone().focus(window, cx);
            cx.notify();
        })
        .detach();
        self.repo_picker = Some(picker);
        cx.notify();
    }

    fn search_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let current_sort = split_sort(&self.query).1;
        let sort_label = SORTS.iter().find(|s| s.id == current_sort).map_or("Sort", |s| s.label);
        let view = cx.weak_entity();
        let sort_menu = Button::new("sort-menu")
            .label(format!("Sort: {sort_label}"))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for option in SORTS {
                    let view = view.clone();
                    let id = option.id;
                    let item = PopupMenuItem::new(option.label).checked(id == current_sort);
                    menu = menu.item(item.on_click(move |_, window, cx| {
                        let _ = view.update(cx, |this, cx| this.set_sort(id, window, cx));
                    }));
                }
                menu
            });

        hstack(8.)
            .flex_none()
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.input)
                        .prefix(octicon(Octicon::Search, p.fg_muted))
                        .aria_label(if self.pulls { "Search pull requests" } else { "Search issues" })
                        .cleanable(true),
                ),
            )
            .when(!self.pulls, |d| {
                let view = cx.weak_entity();
                d.children(self.similar.switch(&self.query, move |on, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.similar.set(*on);
                        this.restart(cx);
                    });
                }))
            })
            .when(!self.is_similar(), |d| d.child(sort_menu))
            .child({
                let view = cx.weak_entity();
                shape::menu(&self.shape, self.pulls, true, move |new, _, cx| {
                    let _ = view.update(cx, |this, cx| this.set_shape(new, cx));
                })
            })
            // The file would hold what the usual search finds.
            .when(!self.is_similar(), |d| d.child(self.export.clone()))
    }

    fn box_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let state = query_state(&self.query);
        let open_active = state == Some("open");
        let closed_active = state == Some("closed");
        let open_icon = if self.pulls { Octicon::GitPullRequest } else { Octicon::IssueOpened };
        let state_btn = |id: &'static str, icon: Octicon, label: &'static str, active: bool, target: &'static str| {
            hstack(6.)
                .id(id)
                .role(Role::Button)
                .aria_label(label)
                .aria_selected(active)
                .px(px(8.))
                .h(px(28.))
                .rounded(px(6.))
                .cursor_pointer()
                .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                .when(active, |d| d.font_weight(FontWeight::SEMIBOLD).text_color(color(p.fg_default)))
                .when(!active, |d| d.text_color(color(p.fg_muted)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let next = with_state(&this.query, target);
                    this.run_query(next, true, window, cx);
                }))
                .child(octicon(icon, if active { p.fg_default } else { p.fg_muted }))
                .child(label)
        };

        let total =
            self.total_count.map(|n| if n == 1 { "1 result".to_string() } else { format!("{} results", grouped(n)) });

        hstack(8.)
            .flex_none()
            .h(px(HEAD_HEIGHT))
            .px(px(16.))
            .bg(color(p.bg_muted))
            .border_b_1()
            .border_color(color(p.border_default))
            .child(Many::checkbox(&self.many, None, "", true, cx))
            .child(state_btn("state-open", open_icon, "Open", open_active, "open"))
            .child(state_btn("state-closed", Octicon::Check, "Closed", closed_active, "closed"))
            .child(div().flex_1())
            .children(total.map(|text| div().text_size(px(12.)).text_color(color(p.fg_muted)).child(text)))
    }

    fn row(&self, index: usize, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let Some(issue) = self.items.get(index) else {
            return Empty.into_any_element();
        };
        let p = cx.palette();
        let selected = self.selected == Some(index);
        let (glyph, tint) = item_icon(issue, self.pulls, p);
        let repo = repo_of(&issue.repository_url);
        let subtitle = item_subtitle(issue, now);
        let has = |column| self.shape.has(column);
        let details = self.details.get(&issue.node_id).filter(|_| self.pulls);
        let most = if has(Column::Labels) { 4 } else { 0 };
        let shown_labels: Vec<_> = issue
            .labels
            .iter()
            .take(most)
            .map(|l| {
                let chip = label_chip(l, p);
                if repo.is_empty() {
                    chip
                } else {
                    cards::pointed(chip, self.account, Subject::Label { repo: repo.into(), name: l.name.clone() })
                }
            })
            .collect();
        let extra_labels = if most > 0 { issue.labels.len().saturating_sub(most) } else { 0 };
        let assignees: Vec<_> = issue
            .assignees
            .iter()
            .take(if has(Column::Assignees) { 3 } else { 0 })
            .map(|u| {
                let pic = div().flex_none().child(avatar(self.account, &u.avatar_url, 20., cx));
                if has_profile(&u.login) {
                    cards::pointed(pic, self.account, Subject::Person { login: u.login.clone() })
                } else {
                    pic
                }
            })
            .collect();
        let comments = issue.comments;
        // As wide in every row, so that the columns stand below each other.
        let widest = self.items.iter().map(|i| i.assignees.len().min(3)).max().unwrap_or(0);
        let widest = if has(Column::Assignees) { widest } else { 0 };
        let aria = if repo.is_empty() {
            format!("{} {}", issue.title, subtitle)
        } else {
            format!("{} {} {}", repo, issue.title, subtitle)
        };

        let last = index + 1 == self.items.len();
        let head = self.heads.get(&index).map(|head| shape::head_line(head, self.grows(), p));
        let row = div()
            .id(("search-row", index))
            .role(Role::ListItem)
            .aria_label(aria)
            .aria_selected(selected)
            .relative()
            .w_full()
            .min_h(row_height(ROW_HEIGHT, 46., cx))
            .py(px(4.))
            .px(px(16.))
            .flex()
            .items_center()
            .gap(px(12.))
            .when(index + 1 < self.items.len(), |d| d.border_b_1())
            .border_color(color(p.border_muted))
            .bg(color(if selected { p.control_transparent_bg_selected } else { p.bg_default }))
            .group("many-row")
            .when(self.many.read(cx).chosen(index), |d| d.bg(color(p.bg_accent_muted)))
            .when(self.many.read(cx).faded(index, query_state(&self.query)), |d| d.opacity(0.5))
            .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
            .when(selected, |d| {
                d.child(div().absolute().left_0().top_0().bottom_0().w(px(2.)).bg(color(p.border_accent_emphasis)))
            })
            .cursor_pointer()
            .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                this.focus.clone().focus(window, cx);
                this.open_item(index, e.modifiers().secondary(cx), cx);
            }))
            .child(Many::checkbox(&self.many, Some(index), &issue.title, selected, cx))
            .child(div().flex_none().child(octicon(glyph, tint)))
            .child(
                vstack(if cx.look().compact { 0. } else { 2. })
                    .flex_1()
                    .min_w_0()
                    .child(
                        hstack(6.)
                            .min_w_0()
                            .overflow_hidden()
                            .when(!repo.is_empty(), |d| {
                                d.child(cards::pointed(
                                    div()
                                        .flex_none()
                                        .max_w(px(220.))
                                        .truncate()
                                        .text_color(color(p.fg_muted))
                                        .child(repo.to_string()),
                                    self.account,
                                    Subject::Repo { repo: repo.into() },
                                ))
                            })
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .when(!cx.look().compact, |d| d.text_size(px(16.)).line_height(px(24.)))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(issue.title.clone()),
                            )
                            .children(self.many.read(cx).clock(index, cx))
                            .children(shown_labels)
                            .when(extra_labels > 0, |d| {
                                d.child(
                                    div()
                                        .flex_none()
                                        .text_size(px(12.))
                                        .text_color(color(p.fg_muted))
                                        .child(format!("+{extra_labels}")),
                                )
                            }),
                    )
                    .children(self.many.read(cx).refusal(index, cx))
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .text_color(color(p.fg_muted))
                            .truncate()
                            .child(subtitle),
                    ),
            )
            .child(
                hstack(12.)
                    .flex_none()
                    .when(self.pulls && has(Column::Checks), |d| {
                        let mark = details.and_then(|d| d.checks()).map(|checks| {
                            let (icon, tint, says) = crate::bits::check_mark(checks.state, p);
                            let text = checks.total.map(|all| format!("{}/{all}", checks.passed));
                            hstack(4.).id(("checks", index)).aria_label(says).child(octicon(icon, tint)).children(text)
                        });
                        let cell = div().w(px(64.)).flex_none().text_size(px(12.)).text_color(color(p.fg_muted));
                        d.child(cell.children(mark))
                    })
                    .when(self.pulls && has(Column::Lines), |d| {
                        d.child(shape::lines(details.and_then(|d| d.additions.zip(d.deletions)), p))
                    })
                    .when(has(Column::Changed), |d| d.child(shape::changed(&issue.updated_at, now, p)))
                    .when(has(Column::Comments), |d| {
                        let cell = hstack(4.).w(px(40.)).flex_none().text_size(px(12.)).text_color(color(p.fg_muted));
                        d.child(cell.when(comments > 0, |d| {
                            d.child(octicon(Octicon::Comment, p.fg_muted)).child(comments.to_string())
                        }))
                    })
                    .when(widest > 0, |d| {
                        let cell = hstack(4.).w(px(widest as f32 * 24. - 4.)).flex_none().justify_end();
                        d.child(cell.children(assignees))
                    }),
            );
        div().w_full().children(head).child(row).children(self.foot(cx).filter(|_| last)).into_any_element()
    }

    fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let first_key = self.want_for(1).key();
        let state = hub(cx).read(cx).engine.page_state(self.account, &first_key);

        if self.items.is_empty() {
            if let Some(error) = state.error {
                return div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        vstack(10.)
                            .items_center()
                            .child(crate::refused::failed(self.account, &error, Octicon::Alert, cx))
                            .child(Button::new("try-again").small().label("Try again").on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.ask_page(1, 0, cx);
                                    cx.notify();
                                },
                            ))),
                    )
                    .into_any_element();
            }
            if self.total_count.is_none() || state.loading {
                return div().flex_1().flex().items_center().justify_center().child(Spinner::new()).into_any_element();
            }
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(div().text_color(color(p.fg_muted)).child("Nothing matches this search."))
                .into_any_element();
        }

        let (now, view) = (time::now(), cx.entity());
        let rows = list(self.scroll.clone(), move |i, _, cx| {
            view.update(cx, |this, cx| {
                this.maybe_load_more(i + 1, cx);
                this.row(i, now, cx)
            })
        })
        .size_full();

        div()
            .id("search-list")
            .role(Role::List)
            .aria_label(if self.pulls { "Pull requests" } else { "Issues" })
            .relative()
            .flex_1()
            .min_h_0()
            .child(rows)
            .child(Scrollbar::vertical(&self.scroll))
            .into_any_element()
    }
}

impl Focusable for SearchView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for SearchView {
    fn route(&self) -> Option<Route> {
        let query = self.query.clone();
        Some(if self.pulls { Route::Pulls(query) } else { Route::Issues(query) })
    }

    fn title(&self, _: &App) -> SharedString {
        self.route().map_or_else(SharedString::default, |route| route.title().into())
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        let icon = if self.pulls { Octicon::GitPullRequest } else { Octicon::IssueOpened };
        (icon, cx.palette().fg_muted)
    }
}

pub(crate) fn incomplete_notice(cx: &App) -> Div {
    div()
        .text_size(px(13.))
        .text_color(color(cx.palette().fg_muted))
        .child("GitHub stopped searching early. Some results may be missing.")
}

impl Render for SearchView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.look_ahead(cx);
        let p = cx.palette();
        let picker_overlay = self.repo_picker.as_ref().map(|picker| {
            let place = page_column(window).flex().justify_end().child(picker.clone());
            deferred(div().absolute().top(px(52.)).left_0().right_0().child(place)).with_priority(2)
        });
        // The box ends where the list does.
        let rows = row_height(ROW_HEIGHT, 46., cx) * self.items.len() as f32;
        let rows = rows + px(shape::HEAD * self.heads.len() as f32);
        let rows = if self.foot(cx).is_some() { rows + px(shape::FOOT) } else { rows };
        let tallest = px(HEAD_HEIGHT + 2.) + if self.items.is_empty() { px(240.) } else { rows };
        Many::keys(&self.many, div().id("search"), self.selected, cx)
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &TogglePeek, window, cx| {
                if !this.focus.is_focused(window) {
                    return cx.propagate();
                }
                this.selected = this.selected.or((!this.items.is_empty()).then_some(0));
                let at = this.selected.map(|at| (this.account, this.route_of(at)));
                this.peek.toggle(at, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ClosePeek, _, cx| match this.peek.close() {
                true => cx.notify(),
                false => cx.propagate(),
            }))
            .on_action(cx.listener(|this, _: &PeekDown, _, cx| {
                if !this.peek.scroll(true, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &PeekUp, _, cx| {
                if !this.peek.scroll(false, cx) {
                    cx.propagate();
                }
            }))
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
            .on_action(cx.listener(|this, _: &OpenBackground, _, cx| {
                if let Some(i) = this.selected {
                    this.open_item(i, true, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                this.input.read(cx).focus_handle(cx).focus(window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusList, window, cx| this.stop_naming(window, cx)))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.ask_page(1, 0, cx);
                let ids = this.node_ids.clone();
                this.load_details(&ids, Some(0), cx);
                cx.notify();
            }))
            .child(
                page_column(window)
                    .h_full()
                    .py(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(self.presets_bar(cx))
                    .child(self.search_bar(cx))
                    .when(self.incomplete, |d| d.child(incomplete_notice(cx)))
                    .children(self.local.panel(self.account, cx))
                    .children(self.similar.note(&self.query, self.exact, cx))
                    .children(self.many.read(cx).bar(cx))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .max_h(tallest + self.many.read(cx).extra_height(cx))
                            .flex()
                            .flex_col()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(color(p.border_default))
                            .overflow_hidden()
                            .child(if self.many.read(cx).any() {
                                self.many.clone().into_any_element()
                            } else {
                                self.box_header(cx).into_any_element()
                            })
                            .child(self.body(cx)),
                    ),
            )
            .children(picker_overlay)
            .children(self.peek.view())
    }
}

#[cfg(test)]
impl SearchView {
    pub(crate) fn shape(&self) -> &Shape {
        &self.shape
    }

    pub(crate) fn apply_shape(&mut self, new: Shape, cx: &mut Context<Self>) {
        self.set_shape(new, cx);
    }

    pub(crate) fn heads(&self) -> &Heads {
        &self.heads
    }

    pub(crate) fn keys(&self) -> &[String] {
        &self.keys
    }

    pub(crate) fn loaded_pages(&self) -> u64 {
        self.loaded_pages
    }

    pub(crate) fn set_similar(&mut self, on: bool, cx: &mut Context<Self>) {
        self.similar.set(on);
        self.restart(cx);
    }

    pub(crate) fn similar_on(&self) -> bool {
        self.is_similar()
    }

    pub(crate) fn exact(&self) -> bool {
        self.exact
    }

    pub(crate) fn has_similar_switch(&self) -> bool {
        !self.pulls && self.similar.switch(&self.query, |_, _, _| {}).is_some()
    }

    pub(crate) fn has_similar_note(&self, cx: &App) -> bool {
        self.similar.note(&self.query, self.exact, cx).is_some()
    }

    pub(crate) fn search_for(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.run_query(query.into(), true, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[gpui_kit::test]
    fn typing_resets_replace(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.toml");
        let before = "# keep this\n[searches]\na = 'old'\n";
        std::fs::write(&file, before).unwrap();
        crate::code::testing::install(dir.path(), cx);
        cx.update(crate::bind_keys);
        let page = cx.add_window(|window, cx| SearchView::new(1, "three".into(), false, window, cx));
        page.update(cx, |page, window, cx| page.name_search(window, cx)).unwrap();
        cx.run_until_parked();
        cx.simulate_keystrokes(page.into(), "a enter");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
        cx.simulate_keystrokes(page.into(), "escape");
        page.update(cx, |page, _, _| assert!(page.naming.is_none())).unwrap();
        page.update(cx, |page, window, cx| page.name_search(window, cx)).unwrap();
        cx.run_until_parked();
        cx.simulate_keystrokes(page.into(), "a enter");
        cx.simulate_keystrokes(page.into(), "b backspace enter");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
        cx.simulate_keystrokes(page.into(), "enter");
        assert_eq!(std::fs::read_to_string(file).unwrap(), before.replace("'old'", "\"is:issue three\""));
    }

    #[test]
    fn swaps_or_adds_state_token() {
        assert_eq!(with_state("is:open author:@me", "closed"), "is:closed author:@me");
        assert_eq!(with_state("is:closed author:@me", "open"), "is:open author:@me");
        assert_eq!(with_state("state:open label:bug", "closed"), "is:closed label:bug");
        assert_eq!(with_state("state:closed", "open"), "is:open");
        assert_eq!(with_state("author:@me", "open"), "author:@me is:open");
        assert_eq!(with_state("", "closed"), "is:closed");
        assert_eq!(with_state("is:open is:closed foo", "open"), "is:open foo");
        assert_eq!(query_state("is:open author:@me"), Some("open"));
        assert_eq!(query_state("state:closed author:@me"), Some("closed"));
        assert_eq!(query_state("author:@me"), None);
    }

    #[test]
    fn the_order_is_part_of_the_search() {
        assert_eq!(split_sort("is:open sort:updated-desc bug"), ("is:open bug".into(), "updated"));
        assert_eq!(split_sort("is:open"), ("is:open".into(), "created"));
        assert_eq!(split_sort("sort:sideways é"), ("é".into(), "created"));
        assert_eq!(with_sort("is:open sort:created-asc", "comments"), "is:open sort:comments-desc");
        assert_eq!(with_sort("is:open", "created-asc"), "is:open sort:created-asc");
        assert_eq!(with_sort("is:open sort:updated-desc", "created"), "is:open");
        assert_eq!(api_query("is:open sort:updated-desc", true), "is:pr is:open");
        assert_eq!(api_query("a OR b sort:updated-desc", false), "is:issue (a OR b)");
        assert_eq!(with_sort("a OR label:\"b  c\"", "relevance"), "a OR label:\"b  c\" sort:relevance");
        assert!(SORTS.iter().all(|s| split_sort(&with_sort("a", s.id)) == ("a".into(), s.id)));
    }

    #[test]
    fn extracts_repo_from_url() {
        assert_eq!(repo_of("https://api.github.com/repos/rust-lang/rust"), "rust-lang/rust");
        assert_eq!(repo_of("https://api.github.com/repos/acme/oxel/"), "acme/oxel");
        assert_eq!(repo_of("https://github.com/acme/oxel"), "");
        assert_eq!(repo_of(""), "");
    }
}
