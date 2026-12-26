//! General GitHub search page for repositories, people, commits, topics and discussions.

mod filters;
mod kinds;
mod rows;
mod suggest;
mod words;

use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

use github::{
    find::{CommitHit, CountsAnswer, DiscussionHit, GraphAnswer, PersonHit, RepoHit, TopicHit},
    models::SearchPage,
};
use gpui_kit::{prelude::*, *};
use serde::de::DeserializeOwned;
use store::{Change, OutboxEntry, OutboxState, Store};
use sync::{
    Action, Health, Priority, Want,
    find::{self as wants, Kind, MAX_RESULTS, PER_PAGE, has_rest_page},
};
use ui::{
    ActiveLook, Button, ButtonVariants, DropdownMenu, Input, InputEvent, InputState, Octicon, PopupMenuItem, Scrollbar,
    Spinner, color, octicon, time,
};

use crate::{
    Page, Route,
    bits::{grouped, hstack, page_column, side_column, vstack},
    code::state_box,
    hub, refused,
    search::incomplete_notice,
};

use filters::{FilterActions, Filters};
use kinds::Counts;
use rows::{RowActions, RowItem};
use suggest::{Suggest, Suggestion};

gpui_kit::actions!(
    find_all,
    [
        Next,
        Previous,
        Open,
        OpenBackground,
        FocusSearch,
        FocusList,
        Refresh,
        SuggestNext,
        SuggestPrevious,
        SuggestAccept,
    ]
);

pub(crate) fn keys() -> Vec<crate::keys::Key> {
    use crate::keys::key;
    let nav = Some("FindAll && !Input");
    let field = Some("FindAll > Input");
    vec![
        key("home", crate::keys::FirstRow, nav, "First row", "Search"),
        key("end", crate::keys::LastRow, nav, "Last loaded row", "Search"),
        key("j", Next, nav, "Next result", "Search"),
        key("down", Next, nav, "Next result", "Search"),
        key("k", Previous, nav, "Previous result", "Search"),
        key("up", Previous, nav, "Previous result", "Search"),
        key("enter", Open, nav, "Open", "Search"),
        key("cmd-enter", OpenBackground, nav, "Open in background", "Search"),
        key("/", FocusSearch, nav, "Focus search", "Search"),
        key("cmd-r", Refresh, Some("FindAll"), "Refresh", "Search"),
        key("down", SuggestNext, field, "Next suggestion", "Search"),
        key("up", SuggestPrevious, field, "Previous suggestion", "Search"),
        key("tab", SuggestAccept, field, "Accept suggestion", "Search"),
        key("escape", FocusList, field, "Focus list", "Search"),
    ]
}

const FRESH: u64 = 30;
const NARROW_AT: f32 = 900.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SortOption {
    id: &'static str,
    label: &'static str,
}

const REPO_SORTS: &[SortOption] = &[
    SortOption { id: "", label: "Best match" },
    SortOption { id: "stars-desc", label: "Most stars" },
    SortOption { id: "stars-asc", label: "Fewest stars" },
    SortOption { id: "forks-desc", label: "Most forks" },
    SortOption { id: "forks-asc", label: "Fewest forks" },
    SortOption { id: "updated-desc", label: "Recently updated" },
    SortOption { id: "updated-asc", label: "Least recently updated" },
];

const PEOPLE_SORTS: &[SortOption] = &[
    SortOption { id: "", label: "Best match" },
    SortOption { id: "followers-desc", label: "Most followers" },
    SortOption { id: "followers-asc", label: "Fewest followers" },
    SortOption { id: "repositories-desc", label: "Most repositories" },
    SortOption { id: "repositories-asc", label: "Fewest repositories" },
    SortOption { id: "joined-desc", label: "Most recently joined" },
    SortOption { id: "joined-asc", label: "Least recently joined" },
];

const COMMIT_SORTS: &[SortOption] = &[
    SortOption { id: "", label: "Best match" },
    SortOption { id: "author-date-desc", label: "Recently authored" },
    SortOption { id: "author-date-asc", label: "Least recently authored" },
    SortOption { id: "committer-date-desc", label: "Recently committed" },
    SortOption { id: "committer-date-asc", label: "Least recently committed" },
];

fn sorts_for(kind: Kind) -> &'static [SortOption] {
    match kind {
        Kind::Repositories => REPO_SORTS,
        Kind::People => PEOPLE_SORTS,
        Kind::Commits => COMMIT_SORTS,
        Kind::Topics | Kind::Discussions => &[],
    }
}

fn split_sort(kind: Kind, query: &str) -> (String, &'static SortOption) {
    let options = sorts_for(kind);
    let Some(default) = options.first() else {
        return (wants::strip_sort(query), &REPO_SORTS[0]);
    };
    let mut chosen = default;
    let mut kept = Vec::new();
    for word in query.split_whitespace() {
        let lower = word.to_ascii_lowercase();
        if let Some(val) = lower.strip_prefix("sort:") {
            let normalized =
                if val.ends_with("-asc") || val.ends_with("-desc") { val.to_string() } else { format!("{val}-desc") };
            if let Some(opt) = options.iter().find(|s| s.id == normalized) {
                chosen = opt;
            }
        } else {
            kept.push(word);
        }
    }
    (kept.join(" "), chosen)
}

fn with_sort(kind: Kind, query: &str, sort_id: &str) -> String {
    let (clean, _) = split_sort(kind, query);
    if sort_id.is_empty() {
        clean
    } else if clean.is_empty() {
        format!("sort:{sort_id}")
    } else {
        format!("{clean} sort:{sort_id}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum EndRow {
    Loading,
    Failed(String),
    Limit,
}

struct PageLoad {
    items: Vec<RowItem>,
    total_count: Option<u64>,
    incomplete: bool,
    loaded_pages: u64,
    exhausted: bool,
    next_cursor: Option<String>,
    hit_limit: bool,
}

pub struct FindPage {
    account: u64,
    kind: Kind,
    query: String,
    input: Entity<InputState>,
    items: Vec<RowItem>,
    total_count: Option<u64>,
    incomplete: bool,
    counts: Counts,
    /// GraphQL cursors requested so far (`None` for the first page).
    cursors: Vec<Option<String>>,
    /// Next cursor reported by the last loaded GraphQL page.
    next_cursor: Option<String>,
    /// REST pages (1..=pages) requested so far.
    pages: u64,
    loaded_pages: u64,
    exhausted: bool,
    hit_limit: bool,
    end_row: Option<EndRow>,
    /// Store keys belonging to the current `(kind, query)` and counts. Old answers are ignored.
    keys: HashSet<String>,
    /// Optimistic local star / follow overrides while the outbox sends.
    starred: HashMap<String, bool>,
    following: HashMap<String, bool>,
    /// Refused star / follow changes for rows on this page.
    refused: Vec<(OutboxEntry, String)>,
    filters: Filters,
    suggest: Suggest,
    selected: Option<usize>,
    scroll: ListState,
    focus: FocusHandle,
}

impl FindPage {
    pub fn new(account: u64, kind: Kind, query: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let initial = query.clone();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search repositories, people, commits, topics, discussions…")
                .default_value(initial)
        });
        cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::Focus | InputEvent::Change => this.refresh_suggestions(cx),
            InputEvent::Blur => {
                this.suggest.close();
                cx.notify();
            }
            InputEvent::PressEnter { .. } => {
                if let Some(picked) = this.suggest.chosen() {
                    this.accept_suggestion(picked, window, cx);
                } else {
                    this.suggest.close();
                    let next = this.input.read(cx).value().trim().to_string();
                    this.apply(this.kind, next, window, cx);
                    this.focus.clone().focus(window, cx);
                }
            }
        })
        .detach();

        let filters = Filters::new(&query, window, cx, |this, key, val, window, cx| {
            let next = words::set_text(&this.query, key, &val);
            this.apply(this.kind, next, window, cx);
        });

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
            kind,
            query,
            input,
            items: Vec::new(),
            total_count: None,
            incomplete: false,
            counts: Counts::default(),
            cursors: vec![None],
            next_cursor: None,
            pages: 1,
            loaded_pages: 0,
            exhausted: false,
            hit_limit: false,
            end_row: None,
            keys: HashSet::new(),
            starred: HashMap::new(),
            following: HashMap::new(),
            refused: Vec::new(),
            filters,
            suggest: Suggest::default(),
            selected: None,
            scroll: ListState::new(0, ListAlignment::Top, px(400.)),
            focus: cx.focus_handle(),
        };
        this.reset_keys();
        this.reload(cx);
        this.sync_outbox(cx);
        if !this.query.trim().is_empty() {
            this.ask_first(FRESH, cx);
        }
        this
    }

    fn is_graph(&self) -> bool {
        matches!(self.kind, Kind::Repositories | Kind::People | Kind::Discussions)
    }

    fn want_for_graph(&self, after: Option<&str>) -> Want {
        match self.kind {
            Kind::Repositories => wants::repositories(&self.query, after),
            Kind::People => wants::people(&self.query, after),
            Kind::Discussions => wants::discussions(&self.query, after),
            Kind::Commits | Kind::Topics => unreachable!(),
        }
    }

    fn want_for_rest(&self, page: u64) -> Want {
        match self.kind {
            Kind::Commits => wants::commits(&self.query, page),
            Kind::Topics => wants::topics(&self.query, page),
            _ => unreachable!(),
        }
    }

    fn first_want(&self) -> Want {
        if self.is_graph() { self.want_for_graph(None) } else { self.want_for_rest(1) }
    }

    /// The want of the last requested later page (page 2+), if one was requested.
    fn later_page_want(&self) -> Option<Want> {
        if self.is_graph() {
            (self.cursors.len() > 1).then(|| self.want_for_graph(self.cursors.last().and_then(|c| c.as_deref())))
        } else {
            (self.pages > 1).then(|| self.want_for_rest(self.pages))
        }
    }

    fn requested_pages(&self) -> u64 {
        if self.is_graph() { self.cursors.len() as u64 } else { self.pages }
    }

    fn reset_keys(&mut self) {
        self.keys.clear();
        if self.query.trim().is_empty() {
            return;
        }
        self.keys.insert(wants::counts(&self.query).key());
        if self.is_graph() {
            for cursor in &self.cursors {
                self.keys.insert(self.want_for_graph(cursor.as_deref()).key());
            }
        } else {
            for page in 1..=self.pages {
                self.keys.insert(self.want_for_rest(page).key());
            }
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
        if self.query.trim().is_empty() {
            return;
        }
        let counts = wants::counts(&self.query);
        self.keys.insert(counts.key());
        self.fetch(counts, max_age, cx);
        let first = self.first_want();
        self.keys.insert(first.key());
        self.fetch(first, max_age, cx);
    }

    /// Refreshes from page 1 while keeping the current rows visible until the new answer arrives.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.query.trim().is_empty() {
            return;
        }
        self.cursors = vec![None];
        self.next_cursor = None;
        self.pages = 1;
        self.exhausted = false;
        self.hit_limit = false;
        self.reset_keys();
        self.ask_first(0, cx);
        self.update_end_row(cx);
        cx.notify();
    }

    /// Switches kind, words or sort in place, resetting selection and discarding old results immediately.
    fn apply(&mut self, kind: Kind, query: String, window: &mut Window, cx: &mut Context<Self>) {
        let words_changed = wants::strip_sort(&self.query) != wants::strip_sort(&query);
        let query = if kind != self.kind {
            // Drop any filter or sort qualifier that the new kind does not know.
            words::drop_unknown(&query, kind)
        } else {
            query
        };
        if self.kind == kind && self.query == query {
            return;
        }
        self.kind = kind;
        self.query = query.clone();
        self.suggest.close();
        self.suggest.help_open = false;
        self.input.update(cx, |input, cx| {
            if input.value().as_ref() != query {
                input.set_value(query.clone(), window, cx);
            }
        });
        self.filters.sync_inputs(&self.query, window, cx);
        if !self.query.trim().is_empty() {
            let store = hub(cx).read(cx).store.clone();
            suggest::record_recent(&store, self.account, &self.query);
        }
        if words_changed {
            self.counts = Counts::default();
        }
        self.items.clear();
        self.total_count = None;
        self.incomplete = false;
        self.cursors = vec![None];
        self.next_cursor = None;
        self.pages = 1;
        self.loaded_pages = 0;
        self.exhausted = false;
        self.hit_limit = false;
        self.end_row = None;
        self.selected = None;
        self.scroll.reset(0);
        self.reset_keys();
        self.reload(cx);
        self.sync_outbox(cx);
        if !self.query.trim().is_empty() {
            self.ask_first(FRESH, cx);
        }
        cx.notify();
    }

    fn load_graph<T: Default + DeserializeOwned>(&self, store: &Store, wrap: impl Fn(T) -> RowItem) -> PageLoad {
        let mut items = Vec::new();
        let mut seen = HashSet::new();
        let mut total_count = None;
        let mut loaded_pages = 0u64;
        let mut exhausted = false;
        let mut next_cursor = None;
        let mut hit_limit = false;

        for cursor in &self.cursors {
            let key = self.want_for_graph(cursor.as_deref()).key();
            let Some(ans) = store.page_as::<GraphAnswer<T>>(self.account, &key).ok().flatten() else {
                break;
            };
            loaded_pages += 1;
            if total_count.is_none() {
                total_count = Some(ans.search.total_count());
            }
            for node in ans.search.nodes.into_iter().flatten() {
                let row = wrap(node);
                if seen.insert(row.dedup_key()) {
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

    fn load_rest<T: Default + DeserializeOwned>(&self, store: &Store, wrap: impl Fn(T) -> RowItem) -> PageLoad {
        let mut items = Vec::new();
        let mut seen = HashSet::new();
        let mut total_count = None;
        let mut incomplete = false;
        let mut loaded_pages = 0u64;
        let mut exhausted = false;

        for page in 1..=self.pages {
            let key = self.want_for_rest(page).key();
            let Some(ans) = store.page_as::<SearchPage<T>>(self.account, &key).ok().flatten() else {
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
                if seen.insert(row.dedup_key()) {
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

    fn reload(&mut self, cx: &mut Context<Self>) {
        if self.query.trim().is_empty() {
            self.items.clear();
            self.total_count = None;
            self.incomplete = false;
            self.counts = Counts::default();
            self.end_row = None;
            self.scroll.reset(0);
            cx.notify();
            return;
        }

        let store = hub(cx).read(cx).store.clone();
        let counts_key = wants::counts(&self.query).key();
        if let Ok(Some(c)) = store.page_as::<CountsAnswer>(self.account, &counts_key) {
            self.counts.repositories = Some(c.repositories.repository_count);
            self.counts.people = Some(c.users.user_count);
            self.counts.discussions = Some(c.discussions.discussion_count);
            self.counts.issues = Some(c.issues.issue_count);
            self.counts.pulls = Some(c.pulls.issue_count);
        }

        let loaded = match self.kind {
            Kind::Repositories => self.load_graph::<RepoHit>(&store, RowItem::Repo),
            Kind::People => self.load_graph::<PersonHit>(&store, RowItem::Person),
            Kind::Discussions => self.load_graph::<DiscussionHit>(&store, RowItem::Discussion),
            Kind::Commits => self.load_rest::<CommitHit>(&store, RowItem::Commit),
            Kind::Topics => self.load_rest::<TopicHit>(&store, RowItem::Topic),
        };

        if let Some(n) = loaded.total_count {
            match self.kind {
                Kind::Repositories => self.counts.repositories = Some(n),
                Kind::People => self.counts.people = Some(n),
                Kind::Discussions => self.counts.discussions = Some(n),
                Kind::Commits => self.counts.commits = Some(n),
                Kind::Topics => self.counts.topics = Some(n),
            }
        }

        let old_list_len = self.items.len() + usize::from(self.end_row.is_some());
        // On Cmd-R refresh, keep the previous rows on screen until page 1 arrives.
        if loaded.loaded_pages > 0 || self.items.is_empty() {
            self.items = loaded.items;
            self.total_count = loaded.total_count;
            self.incomplete = loaded.incomplete;
            self.loaded_pages = loaded.loaded_pages;
            self.exhausted = loaded.exhausted;
            self.next_cursor = loaded.next_cursor;
            self.hit_limit = loaded.hit_limit;
            if let Some(sel) = self.selected {
                self.selected = self.items.len().checked_sub(1).map(|last| sel.min(last));
            }
        }
        self.end_row = self.compute_end_row(cx);
        let new_list_len = self.items.len() + usize::from(self.end_row.is_some());
        self.sync_list_len(old_list_len, new_list_len);
        self.sync_outbox(cx);
        cx.notify();
    }

    fn sync_list_len(&mut self, old_len: usize, new_len: usize) {
        if new_len > old_len {
            self.scroll.splice(old_len..old_len, new_len - old_len);
        } else if new_len < old_len {
            // Remove trailing rows without resetting scroll position to the top.
            self.scroll.splice(new_len..old_len, 0);
        }
        self.scroll.remeasure();
    }

    fn compute_end_row(&self, cx: &App) -> Option<EndRow> {
        if self.items.is_empty() {
            return None;
        }
        if let Some(want) = self.later_page_want() {
            let state = hub(cx).read(cx).engine.page_state(self.account, &want.key());
            if let Some(err) = state.error {
                return Some(EndRow::Failed(err.to_string()));
            }
            if state.loading || self.loaded_pages < self.requested_pages() {
                return Some(EndRow::Loading);
            }
        }
        self.hit_limit.then_some(EndRow::Limit)
    }

    fn update_end_row(&mut self, cx: &App) {
        let old_len = self.items.len() + usize::from(self.end_row.is_some());
        self.end_row = self.compute_end_row(cx);
        let new_len = self.items.len() + usize::from(self.end_row.is_some());
        self.sync_list_len(old_len, new_len);
    }

    /// Reads failed Star / Follow outbox entries for rows on this page and drops refused overrides.
    fn sync_outbox(&mut self, cx: &mut Context<Self>) {
        let store = &hub(cx).read(cx).store;
        let entries = store.outbox(Some(self.account)).unwrap_or_default();
        let mut refused_list = Vec::new();

        for entry in entries.into_iter().filter(|e| e.state == OutboxState::Failed) {
            let Ok(action) = serde_json::from_str::<Action>(&entry.action) else { continue };
            match action {
                Action::Star { repo, starred } => {
                    let shown = self.items.iter().any(
                        |item| matches!(item, RowItem::Repo(r) if r.card.name_with_owner.eq_ignore_ascii_case(&repo)),
                    );
                    let had = self.starred.keys().any(|k| k.eq_ignore_ascii_case(&repo));
                    if shown || had {
                        self.starred.retain(|k, _| !k.eq_ignore_ascii_case(&repo));
                        let verb = if starred { "star" } else { "unstar" };
                        refused_list.push((entry, format!("Couldn't {verb} {repo}")));
                    }
                }
                Action::Follow { login, on } => {
                    let shown = self
                        .items
                        .iter()
                        .any(|item| matches!(item, RowItem::Person(u) if u.login.eq_ignore_ascii_case(&login)));
                    let had = self.following.keys().any(|k| k.eq_ignore_ascii_case(&login));
                    if shown || had {
                        self.following.retain(|k, _| !k.eq_ignore_ascii_case(&login));
                        let verb = if on { "follow" } else { "unfollow" };
                        refused_list.push((entry, format!("Couldn't {verb} {login}")));
                    }
                }
                _ => {}
            }
        }
        self.refused = refused_list;
        cx.notify();
    }

    fn can_load_more(&self) -> bool {
        if self.exhausted || self.items.is_empty() || (self.items.len() as u64) >= MAX_RESULTS {
            return false;
        }
        if let Some(total) = self.total_count
            && (self.items.len() as u64) >= total.min(MAX_RESULTS)
        {
            return false;
        }
        if self.is_graph() {
            self.loaded_pages == self.cursors.len() as u64 && self.next_cursor.is_some()
        } else {
            self.loaded_pages == self.pages && has_rest_page(self.pages + 1)
        }
    }

    fn maybe_load_more(&mut self, seen: usize, cx: &mut Context<Self>) {
        if seen + 5 < self.items.len() || !self.can_load_more() {
            return;
        }
        // Defer outside list row rendering so we never mutate ListState while it is borrowed.
        let view = cx.entity();
        cx.defer(move |cx| {
            view.update(cx, |this, cx| {
                if !this.can_load_more() {
                    return;
                }
                if this.is_graph() {
                    if let Some(cursor) = this.next_cursor.take() {
                        let want = this.want_for_graph(Some(&cursor));
                        this.cursors.push(Some(cursor));
                        this.keys.insert(want.key());
                        this.fetch(want, FRESH, cx);
                    }
                } else {
                    let next = this.pages + 1;
                    if !has_rest_page(next) {
                        return;
                    }
                    this.pages = next;
                    let want = this.want_for_rest(this.pages);
                    this.keys.insert(want.key());
                    this.fetch(want, FRESH, cx);
                }
                this.update_end_row(cx);
                cx.notify();
            });
        });
    }

    fn retry_later_page(&mut self, cx: &mut Context<Self>) {
        if let Some(want) = self.later_page_want() {
            self.keys.insert(want.key());
            self.fetch(want, 0, cx);
            self.update_end_row(cx);
            cx.notify();
        }
    }

    fn refresh_suggestions(&mut self, cx: &mut Context<Self>) {
        let store = hub(cx).read(cx).store.clone();
        let recent = suggest::load_recent(&store, self.account);
        let text = self.input.read(cx).value().to_string();
        self.suggest.refresh(self.kind, &text, &recent);
        cx.notify();
    }

    fn accept_suggestion(&mut self, item: Suggestion, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.input.read(cx).value().to_string();
        let next = suggest::apply_suggestion(&current, &item);
        if item.is_recent {
            self.suggest.close();
            self.apply(self.kind, next, window, cx);
            self.focus.clone().focus(window, cx);
        } else {
            self.input.update(cx, |input, cx| input.set_value(next, window, cx));
            self.refresh_suggestions(cx);
        }
    }

    fn open_language_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.query.clone();
        self.filters.open_language_picker(&query, window, cx, |this, picked, window, cx| {
            this.filters.lang_picker = None;
            if !picked.is_empty() {
                let next = words::toggle_key(&this.query, "language", &picked);
                this.apply(this.kind, next, window, cx);
            }
            this.focus.clone().focus(window, cx);
            cx.notify();
        });
        cx.notify();
    }

    fn open_item(&mut self, index: usize, background: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(route) = self.items.get(index).and_then(RowItem::route) else { return };
        if !background && let Route::Search { kind, query } = route {
            self.apply(kind, query, window, cx);
            return;
        }
        let account = self.account;
        hub(cx).clone().update(cx, |h, cx| h.open(account, route, background, cx));
    }

    fn step(&mut self, by: crate::keys::Movement, cx: &mut Context<Self>) {
        let Some(next) = by.index(self.selected, self.items.len()) else { return };
        self.selected = Some(next);
        self.scroll.scroll_to_reveal_item(next);
        cx.notify();
    }

    fn render_end_row(&self, cx: &mut Context<Self>) -> AnyElement {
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
                .child(
                    Button::new("find-retry-more")
                        .small()
                        .label("Try again")
                        .on_click(cx.listener(|this, _, _, cx| this.retry_later_page(cx))),
                )
                .into_any_element(),
            EndRow::Limit => div()
                .text_size(px(13.))
                .text_color(color(p.fg_muted))
                .child("GitHub only gives the first 1,000 results.")
                .into_any_element(),
        };
        div().w_full().py(px(14.)).px(px(16.)).flex().justify_center().child(inner).into_any_element()
    }

    fn header_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let total =
            self.total_count.map(|n| if n == 1 { "1 result".to_string() } else { format!("{} results", grouped(n)) });
        let options = sorts_for(self.kind);
        let (_, current_sort) = split_sort(self.kind, &self.query);
        let kind = self.kind;
        let view = cx.entity().downgrade();

        hstack(12.)
            .w_full()
            .pb(px(8.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(p.fg_default))
                    .child(total.unwrap_or_else(|| self.kind.label().to_string())),
            )
            .child(div().flex_1())
            .when(!options.is_empty(), |d| {
                d.child(
                    Button::new("find-sort")
                        .small()
                        .ghost()
                        .child(
                            hstack(4.)
                                .child(format!("Sort: {}", current_sort.label))
                                .child(octicon(Octicon::ChevronDown, p.fg_muted)),
                        )
                        .dropdown_menu(move |mut menu, _, _| {
                            for opt in options {
                                let view = view.clone();
                                let id = opt.id;
                                menu = menu.item(
                                    PopupMenuItem::new(opt.label).checked(opt.id == current_sort.id).on_click(
                                        move |_, window, cx| {
                                            let _ = view.update(cx, |this, cx| {
                                                let next = with_sort(kind, &this.query, id);
                                                this.apply(kind, next, window, cx);
                                            });
                                        },
                                    ),
                                );
                            }
                            menu
                        }),
                )
            })
    }

    fn list_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        if self.query.trim().is_empty() {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .py(px(48.))
                .child(
                    vstack(6.).items_center().child(octicon(Octicon::Search, p.fg_muted)).child(
                        div()
                            .text_size(px(14.))
                            .text_color(color(p.fg_muted))
                            .child("Type a search and press Enter to search GitHub."),
                    ),
                )
                .into_any_element();
        }

        let first_key = self.first_want().key();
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
                .child(state_box(self.account, &state, "Nothing matches this search.", retry, cx))
                .into_any_element();
        }

        let now = time::now();
        let view = cx.entity();
        let total = self.items.len();
        let rows = list(self.scroll.clone(), move |i, _, cx| {
            view.update(cx, |this, cx| {
                if i == this.items.len() {
                    return this.render_end_row(cx);
                }
                this.maybe_load_more(i + 1, cx);
                let Some(item) = this.items.get(i) else {
                    return Empty.into_any_element();
                };
                let weak_open = cx.entity().downgrade();
                let weak_star = cx.entity().downgrade();
                let weak_follow = cx.entity().downgrade();
                let account = this.account;
                rows::render(
                    i,
                    total,
                    this.selected == Some(i),
                    item,
                    RowActions {
                        account,
                        now,
                        starred: &this.starred,
                        following: &this.following,
                        on_open: Box::new(move |idx, bg, window, cx| {
                            let _ = weak_open.update(cx, |this, cx| {
                                this.focus.clone().focus(window, cx);
                                this.open_item(idx, bg, window, cx);
                            });
                        }),
                        on_star: Box::new(move |repo, starred, cx| {
                            let _ = weak_star.update(cx, |this, cx| {
                                this.starred.insert(repo.clone(), starred);
                                rows::send_star(account, repo, starred, cx);
                                cx.notify();
                            });
                        }),
                        on_follow: Box::new(move |login, on, cx| {
                            let _ = weak_follow.update(cx, |this, cx| {
                                this.following.insert(login.clone(), on);
                                rows::send_follow(account, login, on, cx);
                                cx.notify();
                            });
                        }),
                    },
                    cx,
                )
            })
        })
        .size_full();

        div()
            .id("find-list")
            .role(Role::List)
            .aria_label(self.kind.label())
            .relative()
            .flex_1()
            .min_h_0()
            .child(rows)
            .child(Scrollbar::vertical(&self.scroll))
            .into_any_element()
    }
}

impl Focusable for FindPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for FindPage {
    fn route(&self) -> Option<Route> {
        Some(Route::Search { kind: self.kind, query: self.query.clone() })
    }

    fn go(&mut self, route: &Route, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Route::Search { kind, query } = route else { return false };
        self.apply(*kind, query.clone(), window, cx);
        true
    }

    fn title(&self, _: &App) -> SharedString {
        Route::Search { kind: self.kind, query: self.query.clone() }.title().into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Search, cx.palette().fg_muted)
    }
}

impl Render for FindPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let narrow = window.viewport_size().width < px(NARROW_AT);
        let offline = !self.items.is_empty() && hub(cx).read(cx).engine.status(self.account).health == Health::Offline;
        let clean = wants::strip_sort(&self.query);
        let kind_view = cx.entity().downgrade();
        let kinds_el = kinds::render(
            self.account,
            self.kind,
            &clean,
            &self.counts,
            narrow,
            move |kind, window, cx| {
                let _ = kind_view.update(cx, |this, cx| {
                    let q = this.query.clone();
                    this.apply(kind, q, window, cx);
                });
            },
            cx,
        );

        let filter_q = cx.entity().downgrade();
        let filter_more = cx.entity().downgrade();
        let filter_toggle = cx.entity().downgrade();
        let filters_el = self.filters.render(
            self.kind,
            &self.query,
            narrow,
            FilterActions {
                on_query: Rc::new(move |next, window, cx| {
                    let _ = filter_q.update(cx, |this, cx| this.apply(this.kind, next, window, cx));
                }),
                on_more_langs: Rc::new(move |window, cx| {
                    let _ = filter_more.update(cx, |this, cx| this.open_language_picker(window, cx));
                }),
                on_toggle_open: Rc::new(move |_, cx| {
                    let _ = filter_toggle.update(cx, |this, cx| {
                        this.filters.open = !this.filters.open;
                        cx.notify();
                    });
                }),
            },
            cx,
        );

        let pick_view = cx.entity().downgrade();
        let suggest_popup = self.suggest.render_popup(
            move |item, window, cx| {
                let _ = pick_view.update(cx, |this, cx| this.accept_suggestion(item, window, cx));
            },
            cx,
        );
        let help_view = cx.entity().downgrade();
        let help_popup = self.suggest.render_help(
            self.kind,
            move |example, window, cx| {
                let _ = help_view.update(cx, |this, cx| {
                    let cur = this.input.read(cx).value().trim().to_string();
                    let next = if cur.is_empty() { example } else { format!("{cur} {example}") };
                    this.suggest.help_open = false;
                    this.input.update(cx, |input, cx| {
                        input.set_value(next, window, cx);
                        input.focus(window, cx);
                    });
                    cx.notify();
                });
            },
            cx,
        );

        let search_bar = hstack(8.)
            .w_full()
            .child(div().relative().flex_1().child(Input::new(&self.input)).children(suggest_popup))
            .child(Button::new("find-submit").primary().label("Search").on_click(cx.listener(|this, _, window, cx| {
                this.suggest.close();
                let next = this.input.read(cx).value().trim().to_string();
                this.apply(this.kind, next, window, cx);
                this.focus.clone().focus(window, cx);
            })))
            .child(
                div()
                    .relative()
                    .child(
                        div()
                            .id("find-syntax-help")
                            .role(Role::Button)
                            .aria_label("Search syntax")
                            .px(px(6.))
                            .py(px(4.))
                            .rounded(px(4.))
                            .text_size(px(12.))
                            .text_color(color(p.fg_accent))
                            .cursor_pointer()
                            .hover(|s| s.underline())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.suggest.help_open = !this.suggest.help_open;
                                cx.notify();
                            }))
                            .child("Search syntax"),
                    )
                    .children(help_popup),
            );

        let picker_overlay = self.filters.lang_picker.as_ref().map(|picker| {
            let place = side_column(window).flex().justify_start().child(picker.clone());
            deferred(div().absolute().top(px(80.)).left_0().right_0().child(place)).with_priority(4)
        });

        let results = vstack(10.)
            .flex_1()
            .min_w_0()
            .h_full()
            .when(!self.query.trim().is_empty(), |d| d.child(self.header_bar(cx)))
            .children(refused::banners(&self.refused, cx))
            .when(self.incomplete, |d| d.child(incomplete_notice(cx)))
            .when(offline, |d| {
                d.child(
                    div().text_size(px(12.)).text_color(color(p.fg_muted)).child("Offline — showing saved results."),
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
            );

        let container = if narrow { page_column(window) } else { side_column(window) };
        let body = if narrow {
            vstack(12.).flex_1().min_h_0().child(kinds_el).child(filters_el).child(results).into_any_element()
        } else {
            let side = vstack(12.)
                .id("find-sidebar")
                .w(px(232.))
                .flex_none()
                .h_full()
                .overflow_y_scroll()
                .child(kinds_el)
                .child(filters_el);
            div().flex().flex_1().min_h_0().gap(px(24.)).child(side).child(results).into_any_element()
        };

        div()
            .id("find-all")
            .key_context("FindAll")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &crate::keys::FirstRow, _, cx| {
                this.step(crate::keys::Movement::First, cx);
            }))
            .on_action(cx.listener(|this, _: &crate::keys::LastRow, _, cx| {
                this.step(crate::keys::Movement::Last, cx);
            }))
            .on_action(cx.listener(|this, _: &Next, _, cx| this.step(crate::keys::Movement::Step(1), cx)))
            .on_action(cx.listener(|this, _: &Previous, _, cx| this.step(crate::keys::Movement::Step(-1), cx)))
            .on_action(cx.listener(|this, _: &Open, window, cx| {
                if let Some(i) = this.selected {
                    this.open_item(i, false, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenBackground, window, cx| {
                if let Some(i) = this.selected {
                    this.open_item(i, true, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                this.input.read(cx).focus_handle(cx).focus(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SuggestNext, _, cx| {
                if this.suggest.step(true) {
                    cx.notify();
                } else {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &SuggestPrevious, _, cx| {
                if this.suggest.step(false) {
                    cx.notify();
                } else {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &SuggestAccept, window, cx| {
                if let Some(item) = this.suggest.first_or_chosen() {
                    this.accept_suggestion(item, window, cx);
                } else {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &FocusList, window, cx| {
                if this.suggest.open || this.suggest.help_open {
                    this.suggest.close();
                    this.suggest.help_open = false;
                    cx.notify();
                } else {
                    this.focus.clone().focus(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.refresh(cx)))
            .child(container.h_full().py(px(16.)).flex().flex_col().gap(px(16.)).child(search_bar).child(body))
            .children(picker_overlay)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::{
        Open as OpenEvent,
        code::testing::{demo, until},
    };

    #[test]
    fn sort_lives_in_query_text() {
        assert_eq!(with_sort(Kind::Repositories, "rocket", "stars-desc"), "rocket sort:stars-desc");
        assert_eq!(with_sort(Kind::Repositories, "rocket sort:stars-desc", "forks-asc"), "rocket sort:forks-asc");
        assert_eq!(with_sort(Kind::Repositories, "rocket sort:stars-desc", ""), "rocket");
        let (clean, opt) = split_sort(Kind::People, "mona sort:followers-desc");
        assert_eq!((clean.as_str(), opt.id), ("mona", "followers-desc"));
    }

    #[gpui_kit::test]
    fn rows_show_new_search_never_shows_old_rows_and_enter_opens_route(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let _github = demo(dir.path(), cx);
        cx.update(crate::bind_keys);
        let opened: Arc<Mutex<Vec<Route>>> = Arc::new(Mutex::new(Vec::new()));
        let seen = opened.clone();
        cx.update(|cx| {
            let hub = crate::hub(cx).clone();
            cx.subscribe(&hub, move |_, event: &OpenEvent, _| {
                seen.lock().unwrap().push(event.place.route.clone());
            })
            .detach();
        });

        let page = cx.add_window(|window, cx| FindPage::new(1, Kind::Repositories, "rocket".into(), window, cx));
        until(cx, "first search results", |cx| page.read_with(cx, |p, _| !p.items.is_empty()).unwrap());
        let first_route = page.read_with(cx, |p, _| p.items[0].route().unwrap()).unwrap();

        // Select the first row and press Enter: opens its route.
        page.update(cx, |p, window, cx| {
            p.focus.clone().focus(window, cx);
            p.step(crate::keys::Movement::First, cx);
        })
        .unwrap();
        cx.simulate_keystrokes(page.into(), "enter");
        cx.run_until_parked();
        assert_eq!(opened.lock().unwrap().as_slice(), &[first_route]);

        // Switching to a new query immediately clears old rows and never shows them under the new query.
        page.update(cx, |p, window, cx| {
            p.apply(Kind::Repositories, "nonexistent-xyz-999".into(), window, cx);
            assert!(p.items.is_empty());
            assert_eq!(p.selected, None);
        })
        .unwrap();
        until(cx, "empty search answer", |cx| page.read_with(cx, |p, _| p.total_count == Some(0)).unwrap());
        page.read_with(cx, |p, _| assert!(p.items.is_empty())).unwrap();
    }

    #[gpui_kit::test]
    fn refused_star_reverts_row_and_shows_banner(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let github = demo(dir.path(), cx);
        let page = cx.add_window(|window, cx| FindPage::new(1, Kind::Repositories, "rocket".into(), window, cx));
        until(cx, "rocket results", |cx| page.read_with(cx, |p, _| !p.items.is_empty()).unwrap());

        github.fail_next(
            "PUT",
            "/user/starred/acme/rocket",
            422,
            &[],
            serde_json::json!({ "message": "Star refused" }),
        );
        page.update(cx, |p, _, cx| {
            p.starred.insert("acme/rocket".into(), true);
            rows::send_star(p.account, "acme/rocket".into(), true, cx);
            cx.notify();
        })
        .unwrap();

        until(cx, "refused star banner", |cx| page.read_with(cx, |p, _| !p.refused.is_empty()).unwrap());
        page.read_with(cx, |p, cx| {
            assert!(!p.starred.contains_key("acme/rocket"));
            assert!(p.refused.iter().any(|(_, label)| label.contains("acme/rocket")));
            assert!(refused::banners(&p.refused, cx).is_some());
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn clicking_language_filter_asks_github_and_second_click_removes_it(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let github = demo(dir.path(), cx);
        let page = cx.add_window(|window, cx| FindPage::new(1, Kind::Repositories, "rocket".into(), window, cx));
        until(cx, "initial rocket results", |cx| page.read_with(cx, |p, _| !p.items.is_empty()).unwrap());

        github.clear_requests();
        // First click on Rust filter adds `language:Rust` and asks GitHub for it.
        page.update(cx, |p, window, cx| {
            let next = words::toggle_key(&p.query, "language", "Rust");
            p.apply(p.kind, next, window, cx);
        })
        .unwrap();
        until(cx, "rust filtered results", |cx| {
            page.read_with(cx, |p, _| p.query == "rocket language:Rust" && !p.items.is_empty()).unwrap()
        });
        assert!(github.requests().iter().any(|r| r.body.contains("rocket language:Rust")));

        // Second click on Rust filter removes `language:Rust`.
        page.update(cx, |p, window, cx| {
            let next = words::toggle_key(&p.query, "language", "Rust");
            p.apply(p.kind, next, window, cx);
        })
        .unwrap();
        page.read_with(cx, |p, _| assert_eq!(p.query, "rocket")).unwrap();
    }
}
