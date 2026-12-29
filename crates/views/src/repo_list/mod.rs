//! The pull requests or issues of one repository, laid out as on github.com.
//! The lists across repositories are in `search.rs`.

mod draw;
mod filters;

use std::{
    collections::{HashMap, HashSet},
    time::Instant,
};

use github::lists::{CheckCount, ChecksAnswer, ListAnswer, ListItem, ListRepo, PullChecks, StackEntry};
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{
    Priority, Want,
    lists::{self, Search},
};
use ui::{ActiveLook, InputEvent, InputState, Octicon};

use crate::{
    Page, Route, SettingsChanged,
    ahead::Ahead,
    export::Export,
    hub,
    many::{Finished, Many, plan::Target},
    picker::Picker,
    route::{OPEN, PullTab, single_repo},
    shape::{self, Facts, Foot, Heads, Shape},
    similar::Similar,
    terms,
    thread::peek::Peeking,
};
use filters::Filter;

/// Saved answers younger than this are shown without asking again.
const FRESH: u64 = 30;
/// Where the choice between one and two lines per row is kept, and whether the sidebar shows.
const DENSITY: &str = "lists.compact";
const SIDEBAR: &str = "lists.sidebar";

/// What the second query says about a pull request.
#[derive(Clone, Copy)]
struct Extra {
    checks: Option<CheckCount>,
    lines: Option<(u64, u64)>,
    tasks: Option<(u64, u64)>,
    stack: Option<StackEntry>,
}

impl From<&PullChecks> for Extra {
    fn from(pull: &PullChecks) -> Self {
        Self {
            checks: pull.checks(),
            lines: pull.additions.zip(pull.deletions),
            tasks: pull.tasks(),
            stack: pull.stack_entry,
        }
    }
}

#[derive(Default, serde::Deserialize)]
struct ItemKinds {
    list: github::graph::Nodes<ItemKind>,
}

#[derive(Default, serde::Deserialize)]
struct ItemKind {
    number: u64,
    #[serde(default, rename = "__typename")]
    kind: String,
    #[serde(default)]
    pull: bool,
}

pub struct RepoList {
    account: u64,
    repo: String,
    embedded: bool,
    pull_numbers: HashSet<u64>,
    pulls: bool,
    /// The search, without `repo:` and `is:pr`.
    query: String,
    input: Entity<InputState>,
    /// Asks for the name of a search that is about to be saved.
    naming: Option<Entity<crate::saved::Naming>>,
    /// In the order of the groups, if there are any.
    items: Vec<ListItem>,
    shape: Shape,
    local: crate::local_search::Matches,
    pub(super) similar: Similar,
    /// GitHub looked for the exact words after all.
    exact: bool,
    heads: Heads,
    /// How many different ones are here, and how many GitHub found.
    here: usize,
    total: Option<u64>,
    extras: HashMap<u64, Extra>,
    /// How many are open and closed, whatever state the list shows.
    open: Option<u64>,
    closed: Option<u64>,
    active: Option<u64>,
    export: Entity<Export>,
    /// Labels, milestones and pinned issues.
    above: Option<ListRepo>,
    /// True when `above` was already cached on open, so pinned issues never push the search bar down mid-load.
    allow_pinned: bool,
    /// Pages wanted, and how many of them are here.
    pages: usize,
    loaded: usize,
    more: bool,
    /// The saved answers this page is drawn from.
    keys: HashSet<String>,
    first_key: String,
    last_key: String,
    many: Entity<Many>,
    selected: Option<usize>,
    peek: Peeking,
    ahead: Ahead,
    /// One line per row. `None` follows the app's density.
    compact: Option<bool>,
    sidebar: bool,
    list: ListState,
    has_list_head: bool,
    picker: Option<(Filter, Entity<Picker>)>,
    focus: FocusHandle,
    /// When this was last on screen.
    seen: Instant,
    /// Something was changed on GitHub since the list was asked for.
    stale: bool,
    /// Where something is written and not sent, and when that was looked up.
    drafts: (HashSet<u64>, Option<Instant>),
}

impl RepoList {
    pub fn new(
        account: u64,
        repo: String,
        query: &str,
        pulls: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::build(account, repo, query, pulls, false, window, cx)
    }

    pub(crate) fn milestone(
        account: u64,
        repo: String,
        title: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = format!("state:open milestone:\"{}\"", title.replace('"', "\\\""));
        Self::build(account, repo, &query, false, true, window, cx)
    }

    fn build(
        account: u64,
        repo: String,
        query: &str,
        pulls: bool,
        embedded: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = if pulls { "Search pull requests" } else { "Search issues" };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        cx.subscribe_in(&input, window, |this, input, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } => {
                let typed = input.read(cx).value().trim().to_string();
                this.focus.clone().focus(window, cx);
                this.submit(&typed, window, cx);
            }
            // Its text is drawn in color while nobody types.
            InputEvent::Focus | InputEvent::Blur => cx.notify(),
            _ => {}
        })
        .detach();
        let focus = cx.focus_handle();
        let many = cx.new(|cx| Many::new(account, focus.clone(), false, cx));
        cx.observe(&many, |this, _, cx| {
            this.list.remeasure();
            cx.notify();
        })
        .detach();
        cx.subscribe(&many, |this, _, _: &Finished, cx| {
            this.stale = false;
            this.load(Some(0), cx);
        })
        .detach();
        let hub = hub(cx).clone();
        cx.subscribe(&hub, |this, _, change: &Change, cx| match change {
            Change::Page(account, key) if *account == this.account && this.keys.contains(key) => {
                if this.is_similar() && this.similar.gave_up(&this.query, this.account, &this.first_key, cx) {
                    this.start(cx);
                }
                this.load(None, cx);
                this.refresh_picker(cx);
            }
            Change::Outbox(account) if *account == this.account => {
                if !this.many.read(cx).busy() {
                    this.stale = true;
                }
            }
            Change::Image(_) => cx.notify(),
            _ => {}
        })
        .detach();
        cx.subscribe(&hub, |this, _, _: &SettingsChanged, cx| {
            this.list.remeasure();
            cx.notify();
        })
        .detach();
        crate::pace::keep_looking(
            |_, _| crate::pace::Pace::Quiet,
            |this, cx| {
                if !this.many.read(cx).busy() {
                    this.load(Some(FRESH), cx)
                }
            },
            cx,
        );
        crate::saved_news::follow(cx);
        let store = hub.read(cx).store.clone();
        let mut this = Self {
            account,
            repo: repo.clone(),
            embedded,
            pull_numbers: HashSet::new(),
            pulls,
            query: String::new(),
            input,
            naming: None,
            items: vec![],
            local: Default::default(),
            similar: Default::default(),
            exact: false,
            shape: Shape::saved(&store, account, Some(&repo), kind_name(pulls, embedded)),
            heads: Heads::new(),
            here: 0,
            total: None,
            extras: HashMap::new(),
            open: None,
            closed: None,
            active: None,
            export: cx.new(|cx| Export::new(account, cx)),
            above: None,
            pages: 1,
            loaded: 0,
            more: false,
            keys: HashSet::new(),
            first_key: String::new(),
            last_key: String::new(),
            selected: None,
            peek: Default::default(),
            ahead: Default::default(),
            compact: store.setting(DENSITY).ok().flatten(),
            sidebar: store.setting(SIDEBAR).ok().flatten().unwrap_or(true),
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            has_list_head: false,
            picker: None,
            focus,
            many,
            seen: Instant::now(),
            stale: false,
            drafts: Default::default(),
            allow_pinned: false,
        };
        this.show(terms::without_repo(query), window, cx);
        this.allow_pinned = this.above.is_some();
        this
    }

    // The search

    /// The form for a new issue or pull request here.
    fn new_item(&self) -> Route {
        match self.pulls {
            true => Route::NewPull { repo: self.repo.clone(), range: String::new() },
            false => Route::NewIssue(self.repo.clone()),
        }
    }

    fn kind(&self) -> &'static str {
        if self.embedded {
            ""
        } else if self.pulls {
            "is:pr"
        } else {
            "is:issue"
        }
    }

    /// The search as the field shows it.
    fn shown(&self) -> String {
        format!("{} {}", self.kind(), self.query).trim().into()
    }

    /// What GitHub is asked. It would put the best match first if nothing said otherwise.
    fn search(&self) -> Search {
        let about = |text: &str| {
            if self.embedded {
                format!("repo:{} {text}", self.repo)
            } else {
                format!("repo:{} {} {text}", self.repo, self.kind())
            }
        };
        let unsorted = terms::guarded(&terms::without_sort(&self.query));
        let order = match terms::values(&self.query, "sort").pop() {
            // GitHub puts the best match first, and takes no other order.
            _ if self.is_similar() => String::new(),
            Some(best) if best.starts_with("relevance") => String::new(),
            Some(order) => format!(" sort:{order}"),
            None => " sort:created-desc".into(),
        };
        let active = if self.pulls || self.embedded { String::new() } else { terms::with_state(&unsorted, "active") };
        Search {
            text: about(&format!("{unsorted}{order}")),
            open: about(&terms::with_state(&unsorted, "open")),
            closed: about(&terms::with_state(&unsorted, "closed")),
            active: if active.is_empty() { active } else { about(&active) },
        }
    }

    /// Shows what another search finds.
    fn show(&mut self, query: String, window: &mut Window, cx: &mut Context<Self>) {
        self.similar.searching(&self.query, &query);
        self.query = query;
        self.naming = None;
        self.picker = None;
        let shown = self.shown();
        self.input.update(cx, |input, cx| input.set_value(shown, window, cx));
        let rest = terms::guarded(&terms::without_sort(&self.query));
        let sort = terms::values(&self.query, "sort").pop().unwrap_or("created".into());
        let text = format!("repo:{} {} {rest}", self.repo, self.kind());
        self.export.update(cx, |export, cx| export.about(text, sort.trim_end_matches("-desc").into(), cx));
        self.start(cx);
    }

    /// Asks for the list from its first page.
    fn start(&mut self, cx: &mut Context<Self>) {
        if !self.embedded {
            self.local.load(self.account, &self.query, self.pulls, Some(&self.repo), |v| &mut v.local, cx);
        }
        self.pages = 1;
        self.exact = false;
        self.keys.clear();
        self.many.update(cx, |m, _| m.clear());
        self.selected = None;
        self.list.reset(usize::from(self.has_list_head));
        self.items.clear();
        self.load(Some(FRESH), cx);
    }

    /// The search of a route, if it is this page's list.
    fn query_in(&self, route: &Route) -> Option<String> {
        let query = match route {
            Route::Pulls(query) if self.pulls => query,
            Route::Issues(query) if !self.pulls => query,
            _ => return None,
        };
        single_repo(query).filter(|repo| repo.eq_ignore_ascii_case(&self.repo)).map(|_| terms::without_repo(query))
    }

    /// Follows what was typed, which may be about another repository or the other list.
    fn submit(&mut self, typed: &str, window: &mut Window, cx: &mut Context<Self>) {
        let elsewhere = !terms::values(typed, "repo").is_empty();
        let text = if elsewhere { typed.into() } else { format!("repo:{} {typed}", self.repo) };
        let route = Route::list(&text, self.pulls);
        match self.query_in(&route) {
            Some(query) => self.show(query, window, cx),
            None => {
                let account = self.account;
                hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, false, cx));
            }
        }
    }

    // Loading

    fn ask(&mut self, want: Want, max_age: Option<u64>, cx: &App) {
        let new = self.keys.insert(want.key());
        if let Some(max_age) = max_age.or(new.then_some(FRESH)) {
            let engine = &hub(cx).read(cx).engine;
            match max_age {
                // After a change and for a refresh: an answer that is on its way may be from before that.
                0 => engine.renew(self.account, want),
                _ => engine.want(self.account, want, Priority::Now, max_age),
            }
        }
    }

    pub(super) fn is_similar(&self) -> bool {
        !self.pulls && !self.embedded && self.similar.applies(&self.query)
    }

    fn list_page(&self, search: &Search, after: Option<&str>) -> Want {
        if self.is_similar() {
            return lists::similar(&self.repo, search, after);
        }
        let mut want = lists::page(&self.repo, self.pulls, search, after);
        if self.embedded
            && let Want::Graph { name, query, .. } = &mut want
        {
            *name = "MilestoneItems".into();
            *query = include_str!("milestone.graphql").into();
        }
        want
    }

    /// Reads the saved pages, and asks for those that weren't asked for yet. With `max_age`
    /// also for those that are older.
    fn load(&mut self, max_age: Option<u64>, cx: &mut Context<Self>) {
        let search = self.search();
        let (mut items, mut seen, mut cursor) = (vec![], HashSet::new(), None::<String>);
        self.pull_numbers.clear();
        self.loaded = 0;
        self.more = false;
        for page in 0..self.pages {
            if self.pulls {
                let want = lists::checks(&search, cursor.as_deref());
                self.ask(want.clone(), max_age, cx);
                if let Some(answer) = hub(cx).read(cx).saved::<ChecksAnswer>(self.account, &want) {
                    self.extras.extend(answer.list.iter().map(|pull| (pull.number, Extra::from(pull))));
                }
            }
            // The one asked for last is fetched first.
            let want = self.list_page(&search, cursor.as_deref());
            self.ask(want.clone(), max_age, cx);
            self.last_key = want.key();
            if page == 0 {
                self.first_key = want.key();
            }
            let Some(answer) = hub(cx).read(cx).saved::<ListAnswer>(self.account, &want) else { break };
            if self.embedded
                && let Ok(Some(kinds)) = hub(cx).read(cx).store.page_as::<ItemKinds>(self.account, &want.key())
            {
                self.pull_numbers.extend(
                    kinds.list.iter().filter(|row| row.pull || row.kind == "PullRequest").map(|row| row.number),
                );
            }
            self.loaded = page + 1;
            if page == 0 {
                self.open = answer.open.map(|n| n.issue_count);
                self.closed = answer.closed.map(|n| n.issue_count);
                self.active = answer.active.map(|n| n.issue_count);
                self.above = answer.repository.clone();
                self.total = Some(answer.list.issue_count);
                self.exact = !answer.list.lexical_fallback_reason.is_empty();
            }
            // Rows move to the next page when something new comes in.
            items.extend(answer.list.nodes.iter().flatten().filter(|item| seen.insert(item.number)).cloned());
            cursor = answer.list.page_info.end_cursor.clone().filter(|_| answer.list.page_info.has_next_page);
            self.more = cursor.is_some();
            if !self.more {
                break;
            }
        }
        self.here = items.len();
        let (items, heads) = shape::arrange(items, self.shape.by, |item| Facts {
            repo: None,
            milestone: item.milestone.as_ref().map(|m| (m.due_on.clone(), m.title.clone())),
            assignees: item.assignees.iter().map(|a| a.login.clone()).collect(),
            labels: item.labels.iter().map(|l| l.name.clone()).collect(),
            review: Some(item.review_decision.clone()),
        });
        // Rows may come in above what someone reads, or above the row the keys are on.
        let head = usize::from(self.has_list_head);
        let top = self.list.logical_scroll_top();
        let top_item = ListOffset {
            item_ix: top.item_ix.saturating_sub(head),
            offset_in_item: if top.item_ix >= head { top.offset_in_item } else { px(0.) },
        };
        let find = |at: usize| {
            let spot = shape::spot(&self.heads, at, self.items.get(at)?.number);
            shape::find(&heads, &spot, items.iter().map(|i| i.number))
        };
        let reading = shape::stay(top_item, &self.heads, &heads, find(top_item.item_ix));
        // Of one that is gone, the keys go on from its place.
        let last = items.len().checked_sub(1);
        let selected = self.selected.and_then(|at| find(at).or(last.map(|last| at.min(last))));
        let same = self.items.iter().zip(&items).take_while(|(a, b)| a.number == b.number).count();
        self.list.splice((same + head)..(self.items.len() + head), items.len() - same);
        self.list.remeasure();
        if let Some(place) = reading {
            self.list.scroll_to(ListOffset { item_ix: place.item_ix + head, offset_in_item: place.offset_in_item });
        }
        let rows = items
            .iter()
            .map(|item| Target {
                repo: self.repo.clone(),
                number: item.number,
                pull: self.is_pull(item.number),
                open: item.is_open(),
                merged: item.state == "MERGED",
                labels: item.labels.iter().map(|l| l.name.clone()).collect(),
                assignees: item.assignees.iter().map(|a| a.login.clone()).collect(),
                milestone: item.milestone.as_ref().map(|m| m.number),
            })
            .collect();
        self.many.update(cx, |m, _| m.set_rows(rows));
        self.items = items;
        self.heads = heads;
        self.selected = selected;
        cx.notify();
    }

    /// Asks for the next page once the end is near.
    fn load_more(&mut self, drawn: usize, cx: &mut Context<Self>) {
        if self.shape.by.is_none() && self.more && self.loaded == self.pages && drawn + 8 >= self.items.len() {
            self.pages += 1;
            // The list is being drawn right now, and can't change until that's over.
            let view = cx.entity();
            cx.defer(move |cx| view.update(cx, |this, cx| this.load(None, cx)));
        }
    }

    fn set_shape(&mut self, new: Shape, cx: &mut Context<Self>) {
        let regrouped = new.by != self.shape.by;
        new.save(&hub(cx).read(cx).store, self.account, Some(&self.repo), kind_name(self.pulls, self.embedded));
        self.shape = new;
        // A page that failed would keep the list from going on by itself.
        self.pages = self.pages.min(self.loaded.max(1));
        self.load(None, cx);
        if regrouped {
            self.list.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.) });
        }
    }

    /// Whether the groups aren't complete. GitHub's search ends after 1,000.
    fn grows(&self) -> bool {
        self.more || self.loaded < self.pages || self.total.is_some_and(|all| all > 1_000 && all > self.here as u64)
    }

    /// The end of a list in groups, while GitHub has more.
    fn foot(&self, cx: &Context<Self>) -> Option<Div> {
        if self.shape.by.is_none() || !self.grows() {
            return None;
        }
        let state = hub(cx).read(cx).engine.page_state(self.account, &self.last_key);
        let state = match state.error.filter(|_| self.loaded < self.pages) {
            Some(why) => Foot::Failed(why.to_string()),
            None if self.loaded < self.pages => Foot::Loading,
            None if !self.more => Foot::Full,
            None => Foot::Ready,
        };
        let view = cx.weak_entity();
        let more = move |_: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |this, cx| {
                let again = this.loaded < this.pages;
                if !again {
                    this.pages += 1;
                }
                this.load(again.then_some(FRESH), cx);
            });
        };
        Some(shape::foot(self.here as u64, self.total, state, more, cx.palette()))
    }

    // Moving around

    fn step(&mut self, by: crate::keys::Movement, cx: &mut Context<Self>) {
        let Some(next) = by.index(self.selected, self.items.len()) else { return };
        self.selected = Some(next);
        self.list.scroll_to_reveal_item(next + usize::from(self.has_list_head));
        if let Some(route) = self.route_of(next, PullTab::Conversation) {
            let account = self.account;
            hub(cx).clone().update(cx, |hub, cx| hub.preload(account, &route, cx));
            self.peek.follow(account, Some(route), cx);
        }
        cx.notify();
    }

    fn look_ahead(&mut self, cx: &mut Context<Self>) {
        let head = usize::from(self.has_list_head);
        let mut ahead = std::mem::take(&mut self.ahead);
        ahead.look(
            self.account,
            &self.list,
            |at| at.checked_sub(head).and_then(|i| self.route_of(i, PullTab::Conversation)),
            cx,
        );
        self.ahead = ahead;
    }

    pub(super) fn sync_list_head(&mut self, want: bool) {
        crate::bits::sync_list_head(&self.list, &mut self.has_list_head, want);
    }

    fn is_pull(&self, number: u64) -> bool {
        self.pulls || self.pull_numbers.contains(&number)
    }

    fn route_of(&self, index: usize, tab: PullTab) -> Option<Route> {
        let (repo, number) = (self.repo.clone(), self.items.get(index)?.number);
        Some(if self.is_pull(number) { Route::Pull { repo, number, tab } } else { Route::Issue { repo, number } })
    }

    fn open_item(&mut self, index: usize, tab: PullTab, background: bool, cx: &mut Context<Self>) {
        let Some(route) = self.route_of(index, tab) else { return };
        self.selected = Some(index);
        let account = self.account;
        hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, background, cx));
        cx.notify();
    }

    fn is_compact(&self, cx: &App) -> bool {
        self.compact.unwrap_or(cx.look().compact)
    }

    fn set_compact(&mut self, compact: bool, cx: &mut Context<Self>) {
        self.compact = Some(compact);
        let _ = hub(cx).read(cx).store.set_setting(DENSITY, &compact);
        self.list.remeasure();
        cx.notify();
    }

    fn set_sidebar(&mut self, shown: bool, cx: &mut Context<Self>) {
        self.sidebar = shown;
        let _ = hub(cx).read(cx).store.set_setting(SIDEBAR, &shown);
        self.list.remeasure();
        cx.notify();
    }

    // Saved searches

    /// As it goes into the settings: complete, so that it can be opened from any list.
    fn whole_search(&self) -> String {
        format!("{} repo:{} {}", self.kind(), self.repo, self.query).trim().into()
    }

    fn name_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.naming = Some(crate::saved::Naming::save(self.whole_search(), Self::stop_typing, window, cx));
        cx.notify();
    }

    fn stop_typing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.naming = None;
        self.focus.clone().focus(window, cx);
        cx.notify();
    }
}

impl Focusable for RepoList {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for RepoList {
    fn actions(&self, cx: &mut Context<Self>) -> Vec<crate::PageAction> {
        let (account, new) = (self.account, self.new_item());
        let name = if self.pulls { "New pull request here" } else { "New issue here" };
        vec![
            crate::PageAction::new("new-item", name, Octicon::Plus, move |_, cx| {
                hub(cx).clone().update(cx, |hub, cx| hub.open(account, new.clone(), false, cx));
            }),
            crate::page::action("search", "Search this list", Octicon::Search, cx, |this, window, cx| {
                this.input.update(cx, |input, cx| input.focus(window, cx));
            }),
        ]
    }

    fn route(&self) -> Option<Route> {
        let query = format!("repo:{} {}", self.repo, self.query).trim().to_string();
        Some(if self.pulls { Route::Pulls(query) } else { Route::Issues(query) })
    }

    fn go(&mut self, route: &Route, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.query_in(route).map(|query| self.show(query, window, cx)).is_some()
    }

    fn scroll_top(&self, _: &App) -> Option<Pixels> {
        Some(crate::bits::list_scroll_top(&self.list))
    }

    fn title(&self, _: &App) -> SharedString {
        self.route().map_or_else(SharedString::default, |route| route.title().into())
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        let icon = if self.pulls { Octicon::GitPullRequest } else { Octicon::IssueOpened };
        (icon, cx.palette().fg_muted)
    }
}

/// The name under which the layout of this kind of list is kept.
fn kind_name(pulls: bool, embedded: bool) -> &'static str {
    match (embedded, pulls) {
        (true, _) => "milestone",
        (_, true) => "pulls",
        _ => "issues",
    }
}

/// The views in the sidebar of the issues, and the first filters for pull requests.
struct View {
    icon: Octicon,
    name: &'static str,
    query: String,
}

fn views(pulls: bool) -> Vec<View> {
    let view = |icon, name, more: &str| View { icon, name, query: format!("{OPEN} {more}").trim().into() };
    let mut views = if pulls {
        vec![
            view(Octicon::GitPullRequest, "All pull requests", ""),
            view(Octicon::Smiley, "Your pull requests", "author:@me"),
            view(Octicon::CodeReview, "Waiting for your review", "review-requested:@me"),
            view(Octicon::People, "Assigned to you", "assignee:@me"),
            view(Octicon::Mention, "Mentioning you", "mentions:@me"),
        ]
    } else {
        vec![
            view(Octicon::IssueOpened, "Issues", ""),
            view(Octicon::People, "Assigned to me", "assignee:@me"),
            view(Octicon::Smiley, "Created by me", "author:@me"),
            view(Octicon::Mention, "Mentioned", "mentions:@me"),
        ]
    };
    if !pulls {
        let query = "updated:>@today-1w sort:updated-desc".into();
        views.push(View { icon: Octicon::Clock, name: "Recent activity", query });
    }
    views
}

#[cfg(test)]
impl RepoList {
    pub(crate) fn peek(&self) -> Option<Entity<crate::thread::peek::Peek>> {
        self.peek.view()
    }

    pub(crate) fn list(&self) -> &ListState {
        &self.list
    }

    pub(crate) fn many(&self) -> &Entity<Many> {
        &self.many
    }

    pub(crate) fn input(&self) -> &Entity<InputState> {
        &self.input
    }

    pub(crate) fn shape(&self) -> &Shape {
        &self.shape
    }

    pub(crate) fn apply_shape(&mut self, new: Shape, cx: &mut Context<Self>) {
        self.set_shape(new, cx);
    }

    pub(crate) fn heads(&self) -> &Heads {
        &self.heads
    }

    pub(crate) fn item_numbers(&self) -> Vec<u64> {
        self.items.iter().map(|i| i.number).collect()
    }

    pub(crate) fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub(crate) fn pages(&self) -> (usize, usize, bool) {
        (self.pages, self.loaded, self.more)
    }

    pub(crate) fn has_key(&self, key: &str) -> bool {
        self.keys.contains(key)
    }

    pub(crate) fn last_key(&self) -> &str {
        &self.last_key
    }

    pub(crate) fn first_key(&self) -> &str {
        &self.first_key
    }

    pub(crate) fn set_similar(&mut self, on: bool, cx: &mut Context<Self>) {
        self.similar.set(on);
        self.start(cx);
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

    pub(crate) fn submit_query(&mut self, typed: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.submit(typed, window, cx);
    }

    pub(crate) fn has_foot(&self, cx: &Context<Self>) -> bool {
        self.foot(cx).is_some()
    }

    pub(crate) fn run_foot(&mut self, cx: &mut Context<Self>) {
        let again = self.loaded < self.pages;
        if !again {
            self.pages += 1;
        }
        self.load(again.then_some(FRESH), cx);
    }
}

#[cfg(test)]
mod milestone_checks {
    use super::*;
    use core::prelude::v1::test;

    /// Pinned repositories fetch these lists before anyone opens them.
    #[gpui_kit::test]
    fn the_first_list_is_the_one_that_is_kept_offline(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        crate::code::testing::install(dir.path(), cx);
        for (pulls, state) in [(false, "open"), (true, "open"), (false, "closed"), (true, "closed")] {
            let page = cx.add_window(move |window, cx| {
                RepoList::new(1, "acme/rocket".into(), &format!("state:{state}"), pulls, window, cx)
            });
            let search = page.update(cx, |this, _, _| this.search()).unwrap();
            assert_eq!(search, Search::usual("acme/rocket", pulls, state));
        }
    }

    #[gpui_kit::test]
    fn opens_issues_and_pulls_from_one_search(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        crate::code::testing::install(dir.path(), cx);
        let page = cx.add_window(|window, cx| RepoList::milestone(1, "acme/rocket".into(), "First flight", window, cx));
        page.update(cx, |this, _, cx| {
            this.query = terms::with_state(&this.query, "closed");
            let search = this.search();
            assert!(search.text.contains("milestone:\"First flight\""));
            assert!(!search.text.contains("is:issue"));
            assert_eq!(terms::state(&search.closed), Some("closed"));
            let data = serde_json::json!({"list":{"nodes":[
                {"number":1,"__typename":"Issue"},
                {"number":2,"__typename":"PullRequest"}
            ]}});
            let key = this.list_page(&search, None).key();
            hub(cx).read(cx).store.save_page(1, &key, &data.to_string(), None, None).unwrap();
            this.load(None, cx);
            assert!(matches!(this.route_of(0, PullTab::Conversation), Some(Route::Issue { number: 1, .. })));
            assert!(matches!(this.route_of(1, PullTab::Conversation), Some(Route::Pull { number: 2, .. })));
        })
        .unwrap();
    }
}
