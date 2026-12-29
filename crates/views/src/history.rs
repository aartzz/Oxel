//! Browsing history: pages the user opened, grouped by day and kept locally in the store.

use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::Duration,
};

use gpui_kit::{prelude::*, *};
use serde::{Deserialize, Serialize};
use store::{Account, Change, Store};
use ui::{
    ActiveLook, Button, ButtonVariant, Input, InputEvent, InputState, Octicon, Scrollbar, Small, WindowExt, color,
    octicon, time,
};

use crate::{
    Page, Place, Route,
    bits::{EMPTY_LIST, counter, heading, hstack, list_box, page_column, row_height, strong, tag, vstack},
    hub,
};

gpui_kit::actions!(history, [Next, Previous, OpenEntry, FocusFilter, Leave]);

/// Shortcuts for the history page.
pub(crate) fn keys() -> Vec<crate::keys::Key> {
    use crate::keys::key;
    let nav = Some("History && !Input");
    let page = Some("History");
    vec![
        key("j", Next, nav, "Next item", "History"),
        key("down", Next, nav, "Next item", "History"),
        key("k", Previous, nav, "Previous item", "History"),
        key("up", Previous, nav, "Previous item", "History"),
        key("enter", OpenEntry, nav, "Open page", "History"),
        key("cmd-f", FocusFilter, page, "Filter history", "History"),
        key("/", FocusFilter, nav, "Filter history", "History"),
        key("escape", Leave, Some("History > Input"), "Back to list", "History"),
    ]
}

/// Key under which visit history is saved as JSON in the `setting` table.
pub const SETTING_KEY: &str = "history";

/// Most recent visits kept in history.
pub const MAX_ENTRIES: usize = 500;

/// Minimum wait between background saves of the history setting.
const SAVE_EVERY: Duration = Duration::from_secs(3);
/// After clearing it failed, for example because the disk is full.
const RETRY: Duration = Duration::from_secs(20);
const UNCLEARED: &str = "The history couldn't be cleared on the disk. Oxel keeps trying while it runs.";

const ROW_HEIGHT: f32 = 54.;
const COMPACT_ROW: f32 = 44.;
const DAY_HEIGHT: f32 = 34.;

/// One visited page kept in history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub place: Place,
    pub title: String,
    /// Unix seconds when this page was last opened.
    pub visited_at: i64,
}

/// Saved visit list. Unreadable entries from another version are skipped rather than losing the rest.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct History {
    #[serde(default, deserialize_with = "readable")]
    pub entries: Vec<Entry>,
}

fn readable<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Vec<Entry>, D::Error> {
    let values = Vec::<serde_json::Value>::deserialize(from)?;
    Ok(values.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect())
}

/// Whether visiting `route` belongs in history.
/// Exhaustive without a catch-all so every new `Route` variant has to decide.
pub fn should_record(route: &Route) -> bool {
    match route {
        Route::History
        | Route::Settings(_)
        | Route::RepoSettings { .. }
        | Route::Ruleset { .. }
        | Route::Environment { .. }
        | Route::Webhook { .. }
        | Route::ProjectFields { .. }
        | Route::ProjectSettings { .. }
        | Route::ProjectArchive { .. }
        | Route::InboxRules
        | Route::InboxRule { .. }
        | Route::Seek { .. }
        | Route::Comment { .. }
        | Route::NewIssue(_)
        | Route::NewPull { .. }
        | Route::NewRepo { .. }
        | Route::Import
        | Route::Publish { .. }
        | Route::NewAdvisory { .. }
        | Route::NewDiscussion { .. }
        | Route::WikiEdit { .. }
        | Route::EditFile { .. }
        | Route::NewFile { .. }
        | Route::UploadFiles { .. }
        | Route::DeleteFile { .. }
        | Route::EditRelease { .. }
        | Route::NewWorkflow(_)
        | Route::NewAutomation(_)
        | Route::NewSpace
        | Route::NewGist
        | Route::EditGist { .. } => false,

        Route::Home
        | Route::Explore
        | Route::Topic(_)
        | Route::Trending { .. }
        | Route::Inbox
        | Route::Profile { .. }
        | Route::StarList { .. }
        | Route::Team { .. }
        | Route::Pulls(_)
        | Route::Issues(_)
        | Route::Milestones { .. }
        | Route::Milestone { .. }
        | Route::Labels { .. }
        | Route::Pull { .. }
        | Route::Issue { .. }
        | Route::IssueDocument { .. }
        | Route::Activity { .. }
        | Route::Insights { .. }
        | Route::Security { .. }
        | Route::Alert { .. }
        | Route::Advisory { .. }
        | Route::Advisories { .. }
        | Route::KnownAdvisory { .. }
        | Route::MyAlerts
        | Route::Deployments { .. }
        | Route::Discussions { .. }
        | Route::Discussion { .. }
        | Route::Wiki { .. }
        | Route::WikiHistory { .. }
        | Route::Forks(_)
        | Route::Stargazers(_)
        | Route::Watchers(_)
        | Route::Repo(_)
        | Route::Code { .. }
        | Route::Blame { .. }
        | Route::Commits { .. }
        | Route::CommitsBy { .. }
        | Route::Commit { .. }
        | Route::MergeQueue { .. }
        | Route::Branches(_)
        | Route::Tags(_)
        | Route::Releases(_)
        | Route::Release { .. }
        | Route::Compare { .. }
        | Route::CodeSearch { .. }
        | Route::Search { .. }
        | Route::Lines { .. }
        | Route::Actions { .. }
        | Route::Run { .. }
        | Route::Caches(_)
        | Route::CompareRuns { .. }
        | Route::Artifact { .. }
        | Route::Package { .. }
        | Route::RepoPackages { .. }
        | Route::Projects { .. }
        | Route::Project { .. }
        | Route::Agents { .. }
        | Route::Automations(_)
        | Route::Automation { .. }
        | Route::Spaces
        | Route::Space { .. }
        | Route::AgentTask { .. }
        | Route::Gists { .. }
        | Route::Gist { .. }
        | Route::Drafts
        | Route::Waiting
        | Route::Help(_)
        | Route::Watching
        | Route::Codespaces
        | Route::Clones
        | Route::Local { .. } => true,
    }
}

/// An address with only a number may open as an issue, and then turns out to be a pull request.
fn same_thread(a: &Place, b: &Place) -> bool {
    let of = |place: &Place| match &place.route {
        Route::Issue { repo, number } => Some((place.account, repo.to_lowercase(), *number, false)),
        Route::Pull { repo, number, .. } => Some((place.account, repo.to_lowercase(), *number, true)),
        _ => None,
    };
    matches!((of(a), of(b)), (Some(a), Some(b)) if a.3 != b.3 && (a.0, &a.1, a.2) == (b.0, &b.1, b.2))
}

impl History {
    /// Reads the saved history from `store`, returning an empty list if absent or unreadable.
    pub fn load(store: &Store) -> Self {
        store.setting(SETTING_KEY).ok().flatten().unwrap_or_default()
    }

    /// Writes the history list to `store`.
    pub fn save(&self, store: &Store) -> store::Result<()> {
        store.set_places(SETTING_KEY, self)
    }

    /// Records a visit to `place`, moving an existing entry for the same place to the top.
    /// Returns `true` if the list changed.
    pub fn record(&mut self, place: Place, title: String, now: i64) -> bool {
        if !should_record(&place.route) {
            return false;
        }
        let title = if title.trim().is_empty() { place.route.title() } else { title };
        self.entries.retain(|entry| entry.place != place && !same_thread(&entry.place, &place));
        self.entries.insert(0, Entry { place, title, visited_at: now });
        self.entries.truncate(MAX_ENTRIES);
        true
    }

    /// Updates the stored title for `place` when a page learns its real title after opening.
    /// Returns `true` if an entry was updated.
    pub fn update_title(&mut self, place: &Place, title: &str) -> bool {
        let title = title.trim();
        if title.is_empty() {
            return false;
        }
        if let Some(entry) = self.entries.iter_mut().find(|entry| &entry.place == place)
            && entry.title != title
        {
            entry.title = title.to_string();
            return true;
        }
        false
    }

    /// Entries whose account is still signed in (or local pages with account 0).
    pub fn visible(&self, accounts: &[Account]) -> Vec<Entry> {
        let signed_in: HashSet<u64> = accounts.iter().map(|a| a.id).collect();
        self.entries
            .iter()
            .filter(|entry| entry.place.account == 0 || signed_in.contains(&entry.place.account))
            .cloned()
            .collect()
    }

    /// Removes all entries.
    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Serializes background history writes and drops stale snapshots so an older save
/// in flight can never overwrite a newer clear or visit.
#[derive(Default)]
struct SaveGate {
    written: Mutex<u64>,
}

impl SaveGate {
    /// Writes `history` to `store` only if `generation` is newer than what was last written.
    /// One that fails counts as not written, so it can be tried again.
    fn write_if_newer(&self, store: &Store, generation: u64, history: &History) -> store::Result<bool> {
        let mut last = self.written.lock().unwrap_or_else(|e| e.into_inner());
        if generation <= *last {
            return Ok(false);
        }
        history.save(store)?;
        *last = generation;
        Ok(true)
    }
}

/// Live in-memory history shared by `Workspace`, `HistoryPage`, and app quit.
struct HistoryState {
    history: History,
    loaded: bool,
    loading: bool,
    cleared: bool,
    dirty: bool,
    saving: bool,
    /// Monotonic counter incremented on every change and on initial load.
    version: u64,
    /// Generation counter for persisted writes (only incremented on mutations to save).
    save_gen: u64,
    gate: Arc<SaveGate>,
    /// Clearing it didn't reach the disk, where the old visits still are.
    uncleared: bool,
}

impl Global for HistoryState {}

impl HistoryState {
    /// Whether this holds all there is, so that it may take the place of what is saved.
    fn is_whole(&self) -> bool {
        self.loaded || self.cleared
    }
}

/// Initializes `HistoryState` and kicks off a single background load from SQLite.
fn ensure_loaded(cx: &mut App) {
    if !cx.has_global::<HistoryState>() {
        cx.set_global(HistoryState {
            history: History::default(),
            loaded: false,
            loading: false,
            cleared: false,
            dirty: false,
            saving: false,
            version: 0,
            save_gen: 0,
            gate: Arc::new(SaveGate::default()),
            uncleared: false,
        });
    }
    let should_load = {
        let state = cx.global_mut::<HistoryState>();
        if !state.loaded && !state.loading {
            state.loading = true;
            true
        } else {
            false
        }
    };
    if should_load {
        let store = hub(cx).read(cx).store.clone();
        cx.spawn(async move |cx| {
            let mut disk = cx.background_executor().spawn(async move { History::load(&store) }).await;
            cx.update(|cx| {
                // It may have been read just before somebody signed out.
                disk.entries = disk.visible(&hub(cx).read(cx).accounts);
                if !cx.has_global::<HistoryState>() {
                    return;
                }
                let state = cx.global_mut::<HistoryState>();
                state.loaded = true;
                state.loading = false;
                if !state.cleared && !disk.entries.is_empty() {
                    for entry in disk.entries {
                        if !state.history.entries.iter().any(|e| e.place == entry.place) {
                            state.history.entries.push(entry);
                        }
                    }
                    state.history.entries.truncate(MAX_ENTRIES);
                    state.version += 1;
                }
                if state.dirty {
                    schedule_save(cx);
                }
                cx.refresh_windows();
            });
        })
        .detach();
    }
}

/// Drops the visits of accounts that are signed out. The store has done the same with what is saved.
pub fn forget_signed_out(cx: &mut App) {
    if !cx.has_global::<HistoryState>() {
        return;
    }
    let accounts = hub(cx).read(cx).accounts.clone();
    let state = cx.global_mut::<HistoryState>();
    let left = state.history.visible(&accounts);
    if left.len() != state.history.entries.len() {
        state.history.entries = left;
        state.version += 1;
        state.save_gen += 1;
    }
}

pub fn capture(cx: &App) -> Option<u64> {
    let hub = hub(cx).read(cx);
    hub.settings.history.record.then_some(hub.history_generation)
}

pub fn palette_action(cx: &App) -> crate::PageAction {
    let recording = capture(cx).is_some();
    let label = if recording { "Pause history" } else { "Resume history" };
    crate::PageAction::new("toggle-history", label, Octicon::History, move |_, cx| {
        if recording == capture(cx).is_some() {
            toggle(cx);
        }
    })
}

fn toggle(cx: &mut App) {
    let record = capture(cx).is_none();
    hub(cx).clone().update(cx, |hub, cx| hub.set(&["history", "record"], record, cx));
}

/// Records a page visit and schedules a background save at most once every few seconds.
pub fn record(place: Place, title: String, cx: &mut App) {
    if capture(cx).is_none() {
        return;
    }
    ensure_loaded(cx);
    let changed = {
        let state = cx.global_mut::<HistoryState>();
        if state.history.record(place, title, time::now()) {
            state.dirty = true;
            state.version += 1;
            state.save_gen += 1;
            true
        } else {
            false
        }
    };
    if changed {
        schedule_save(cx);
    }
}

/// Updates the recorded title of a page once the page finishes loading it.
/// Requires the capture generation from when the visit began so late titles for paused
/// or superseded visits are rejected even after recording resumes.
pub fn update_title(generation: Option<u64>, place: &Place, title: &str, cx: &mut App) {
    if generation.is_none() || capture(cx) != generation {
        return;
    }
    ensure_loaded(cx);
    let changed = {
        let state = cx.global_mut::<HistoryState>();
        if state.history.update_title(place, title) {
            state.dirty = true;
            state.version += 1;
            state.save_gen += 1;
            true
        } else {
            false
        }
    };
    if changed {
        schedule_save(cx);
    }
}

fn schedule_save(cx: &mut App) {
    if cx.global::<HistoryState>().saving {
        return;
    }
    cx.global_mut::<HistoryState>().saving = true;
    cx.spawn(async move |cx| {
        let wait = cx.update(|cx| if cx.global::<HistoryState>().uncleared { RETRY } else { SAVE_EVERY });
        cx.background_executor().timer(wait).await;
        let next = cx.update(|cx| {
            let state = cx.global_mut::<HistoryState>();
            state.saving = false;
            // What was saved before isn't read yet, and would be lost. Reading it saves again.
            if !state.dirty || !state.is_whole() {
                return None;
            }
            state.dirty = false;
            let snapshot = state.history.clone();
            let generation = state.save_gen;
            let gate = state.gate.clone();
            Some((hub(cx).read(cx).store.clone(), gate, generation, snapshot))
        });
        if let Some((store, gate, generation, snapshot)) = next {
            let written = cx
                .background_executor()
                .spawn(async move { gate.write_if_newer(&store, generation, &snapshot).is_ok() })
                .await;
            cx.update(|cx| saved(written, false, cx));
        }
    })
    .detach();
}

/// A save ended. One that failed is tried again, and the page says so if it was to clear the history.
fn saved(written: bool, clearing: bool, cx: &mut App) {
    let state = cx.global_mut::<HistoryState>();
    if written {
        if std::mem::take(&mut state.uncleared) {
            cx.refresh_windows();
        }
        return;
    }
    state.dirty = true;
    if clearing {
        state.uncleared = true;
        cx.refresh_windows();
        schedule_save(cx);
    } else if state.uncleared {
        schedule_save(cx);
    }
}

/// Writes the newest history state off the main thread and waits for any in-flight write
/// to finish before returning. Called when the app quits.
pub fn flush(cx: &mut App) -> Task<()> {
    if !cx.has_global::<HistoryState>() {
        return Task::ready(());
    }
    let (generation, snapshot, gate) = {
        let state = cx.global_mut::<HistoryState>();
        if state.save_gen == 0 || !state.is_whole() {
            return Task::ready(());
        }
        state.dirty = false;
        (state.save_gen, state.history.clone(), state.gate.clone())
    };
    let store = hub(cx).read(cx).store.clone();
    cx.background_executor().spawn(async move {
        let _ = gate.write_if_newer(&store, generation, &snapshot);
    })
}

/// Clears all saved visits in memory and persists the empty list in the background.
pub fn clear_all(cx: &mut App) {
    ensure_loaded(cx);
    let (generation, gate) = {
        let state = cx.global_mut::<HistoryState>();
        state.history.clear();
        state.cleared = true;
        state.dirty = false;
        state.version += 1;
        state.save_gen += 1;
        (state.save_gen, state.gate.clone())
    };
    let store = hub(cx).read(cx).store.clone();
    cx.spawn(async move |cx| {
        let written = cx
            .background_executor()
            .spawn(async move { gate.write_if_newer(&store, generation, &History::default()).is_ok() })
            .await;
        cx.update(|cx| saved(written, true, cx));
    })
    .detach();
}

fn current_history(cx: &App) -> (History, u64) {
    if let Some(state) = cx.try_global::<HistoryState>() {
        (state.history.clone(), state.version)
    } else {
        (History::default(), 0)
    }
}

/// Day heading for a visit: "Today", "Yesterday", "Dec 3", or "Dec 3, 2024".
fn day_heading(visited_at: i64, now: i64, offset: i64) -> String {
    let local_visit = visited_at.saturating_add(offset);
    let local_now = now.saturating_add(offset);
    let diff = local_now.div_euclid(86_400).saturating_sub(local_visit.div_euclid(86_400));
    match diff {
        ..=0 => "Today".into(),
        1 => "Yesterday".into(),
        _ => {
            let day = time::short_day(local_visit);
            let (visit_year, _) = time::month_of(local_visit);
            let (now_year, _) = time::month_of(local_now);
            if visit_year == now_year { day } else { format!("{day}, {visit_year}") }
        }
    }
}

/// Local clock time as "HH:MM".
fn clock_time(visited_at: i64, offset: i64) -> String {
    let minutes = visited_at.saturating_add(offset).rem_euclid(86_400) / 60;
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// Searchable address text for a route.
fn address_of(route: &Route) -> String {
    match route {
        Route::Local { path } => path.to_string_lossy().into_owned(),
        _ => route.url(),
    }
}

/// True when every whitespace-separated word in `query` matches either the title or the address.
fn matches_query(entry: &Entry, words: &[String]) -> bool {
    if words.is_empty() {
        return true;
    }
    let title = entry.title.to_lowercase();
    let address = address_of(&entry.place.route).to_lowercase();
    words.iter().all(|word| title.contains(word) || address.contains(word))
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Row {
    Day(String),
    Visit(Entry),
}

fn group_by_day(entries: &[Entry], query: &str, now: i64, offset: i64) -> Vec<Row> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let mut rows = Vec::new();
    let mut current_day = String::new();
    for entry in entries {
        if !matches_query(entry, &words) {
            continue;
        }
        let heading = day_heading(entry.visited_at, now, offset);
        if heading != current_day {
            rows.push(Row::Day(heading.clone()));
            current_day = heading;
        }
        rows.push(Row::Visit(entry.clone()));
    }
    rows
}

/// The History page: lists recently opened pages grouped by day with search and clearing.
pub struct HistoryPage {
    all: Vec<Entry>,
    rows: Vec<Row>,
    selected: Option<Place>,
    query: Entity<InputState>,
    last_query: SharedString,
    list: ListState,
    has_list_head: bool,
    version: u64,
    day: i64,
    focus: FocusHandle,
}

fn local_day(now: i64, offset: i64) -> i64 {
    now.saturating_add(offset).div_euclid(86_400)
}

impl HistoryPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        ensure_loaded(cx);
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Filter history…"));
        cx.observe(&query, |this, query, cx| {
            let value = query.read(cx).value();
            if value != this.last_query {
                this.last_query = value;
                this.rebuild_rows(cx);
                cx.notify();
            }
        })
        .detach();
        cx.subscribe_in(&query, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.focus.focus(window, cx);
            }
        })
        .detach();
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| {
            if matches!(change, Change::Accounts) {
                this.reload(cx);
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&hub(cx).clone(), |_, _, _: &crate::SettingsChanged, cx| {
            cx.notify();
        })
        .detach();
        let mut this = Self {
            all: vec![],
            rows: vec![],
            selected: None,
            query,
            last_query: SharedString::default(),
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            has_list_head: false,
            version: u64::MAX,
            day: local_day(time::now(), time::local_offset()),
            focus: cx.focus_handle(),
        };
        this.reload(cx);
        this
    }

    fn reload(&mut self, cx: &App) {
        let (history, version) = current_history(cx);
        self.version = version;
        self.day = local_day(time::now(), time::local_offset());
        self.all = history.visible(&hub(cx).read(cx).accounts);
        self.rebuild_rows(cx);
    }

    fn rebuild_rows(&mut self, cx: &App) {
        let query = self.query.read(cx).value();
        let rows = group_by_day(&self.all, &query, time::now(), time::local_offset());
        let changed = rows != self.rows;
        let same_len = rows.len() == self.rows.len();
        self.rows = rows;
        if let Some(place) = &self.selected
            && !self.rows.iter().any(|row| matches!(row, Row::Visit(e) if &e.place == place))
        {
            self.selected = None;
        }
        if changed {
            if same_len {
                self.list.remeasure();
            } else {
                self.list.reset(self.rows.len() + usize::from(self.has_list_head));
            }
        }
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let visits: Vec<usize> =
            self.rows.iter().enumerate().filter_map(|(i, row)| matches!(row, Row::Visit(_)).then_some(i)).collect();
        let Some(last) = visits.len().checked_sub(1) else { return };
        let current = self
            .selected
            .as_ref()
            .and_then(|place| visits.iter().position(|&i| matches!(&self.rows[i], Row::Visit(e) if &e.place == place)));
        let next = current.map_or(0, |i| i.saturating_add_signed(by).min(last));
        let row_index = visits[next];
        if let Row::Visit(entry) = &self.rows[row_index] {
            self.selected = Some(entry.place.clone());
            self.list.scroll_to_reveal_item(row_index + usize::from(self.has_list_head));
            cx.notify();
        }
    }

    fn open(&self, place: &Place, background: bool, cx: &mut App) {
        hub(cx).clone().update(cx, |h, cx| h.open(place.account, place.route.clone(), background, cx));
    }

    fn ask_clear(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.all.is_empty() {
            return;
        }
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .title("Clear history?")
                .description("All saved visits will be removed. Open tabs stay.")
                .show_cancel(true)
                .ok_text("Clear history")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.clear(cx));
                    true
                })
        });
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        clear_all(cx);
        self.reload(cx);
        cx.notify();
    }

    fn row(&self, index: usize, count: usize, multi_account: bool, offset: i64, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.rows.get(index) else { return div().into_any_element() };
        let p = cx.palette();
        match row {
            Row::Day(label) => div()
                .id(("history-day", index))
                .w_full()
                .h(px(DAY_HEIGHT))
                .px(px(16.))
                .flex()
                .items_center()
                .bg(color(p.bg_muted))
                .when(index > 0, |d| d.border_t_1().border_color(color(p.border_muted)))
                .border_b_1()
                .border_color(color(p.border_muted))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(p.fg_muted))
                .child(label.clone())
                .into_any_element(),
            Row::Visit(entry) => {
                let place = entry.place.clone();
                let selected = self.selected.as_ref() == Some(&place);
                let repo = entry.place.route.section().map(|(repo, _)| repo);
                let login = (multi_account && entry.place.account != 0)
                    .then(|| {
                        hub(cx).read(cx).accounts.iter().find(|a| a.id == entry.place.account).map(|a| a.login.clone())
                    })
                    .flatten();
                let when = clock_time(entry.visited_at, offset);
                let next_is_visit = matches!(self.rows.get(index + 1), Some(Row::Visit(_)));
                let aria = match &repo {
                    Some(repo) => format!("{}, {repo}, {when}", entry.title),
                    None => format!("{}, {when}", entry.title),
                };

                hstack(12.)
                    .id(("history-row", index))
                    .role(Role::ListItem)
                    .aria_label(aria)
                    .aria_selected(selected)
                    .w_full()
                    .h(row_height(ROW_HEIGHT, COMPACT_ROW, cx))
                    .px(px(16.))
                    .when(index + 1 < count && next_is_visit, |d| d.border_b_1().border_color(color(p.border_muted)))
                    .when(selected, |d| d.bg(color(p.bg_accent_muted)))
                    .cursor_pointer()
                    .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                    .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                        this.selected = Some(place.clone());
                        this.open(&place, e.modifiers().secondary(cx), cx);
                    }))
                    .child(octicon(entry.place.route.icon(), p.fg_muted).size(px(16.)))
                    .child(
                        vstack(2.)
                            .flex_1()
                            .min_w_0()
                            .child(
                                hstack(8.)
                                    .min_w_0()
                                    .child(div().flex_1().min_w_0().truncate().child(strong(entry.title.clone())))
                                    .children(login.map(|l| tag(l, p.fg_muted, p.border_muted))),
                            )
                            .when_some(repo, |d, repo| {
                                d.child(div().truncate().text_size(px(12.)).text_color(color(p.fg_muted)).child(repo))
                            }),
                    )
                    .child(div().flex_none().text_size(px(12.)).text_color(color(p.fg_muted)).child(when))
                    .into_any_element()
            }
        }
    }
}

impl Focusable for HistoryPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for HistoryPage {
    fn scroll_top(&self, _: &App) -> Option<Pixels> {
        Some(crate::bits::list_scroll_top(&self.list))
    }

    fn title(&self, _: &App) -> SharedString {
        "History".into()
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::History, cx.palette().fg_muted)
    }

    fn route(&self) -> Option<Route> {
        Some(Route::History)
    }
}

impl Render for HistoryPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let offset = time::local_offset();
        let today = local_day(time::now(), offset);
        let current_version = cx.try_global::<HistoryState>().map_or(0, |s| s.version);
        if current_version != self.version || today != self.day {
            self.reload(cx);
        }

        let p = cx.palette();
        let total = self.all.len();
        let count = self.rows.len();
        let multi_account = hub(cx).read(cx).accounts.len() > 1;
        let uncleared = cx.try_global::<HistoryState>().is_some_and(|s| s.uncleared);
        let visit_h = f32::from(row_height(ROW_HEIGHT, COMPACT_ROW, cx));
        let rows_height: f32 = self
            .rows
            .iter()
            .map(|row| match row {
                Row::Day(_) => DAY_HEIGHT,
                Row::Visit(_) => visit_h,
            })
            .sum();

        let page_mode = crate::bits::lists_as_page(cx) && count > 0;
        crate::bits::sync_list_head(&self.list, &mut self.has_list_head, page_mode);
        let top_section = move |this: &Self, window: &Window, cx: &mut Context<Self>| {
            let p = cx.palette();
            page_column(window)
                .flex_none()
                .pt(px(16.))
                .when(!page_mode, |d| d.pb(px(16.)))
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(
                    hstack(12.)
                        .flex_none()
                        .justify_between()
                        .child(
                            hstack(12.)
                                .child(octicon(Octicon::History, p.fg_muted).size(px(20.)))
                                .child(heading("History"))
                                .child(
                                    Button::new("toggle-history")
                                        .small()
                                        .label(if capture(cx).is_some() { "Pause history" } else { "Resume history" })
                                        .on_click(|_, _, cx| toggle(cx)),
                                )
                                .when(total > 0, |d| d.child(counter(total, p))),
                        )
                        .when(total > 0, |d| {
                            d.child(
                                Button::new("clear-history")
                                    .small()
                                    .label("Clear history")
                                    .on_click(cx.listener(|this, _, window, cx| this.ask_clear(window, cx))),
                            )
                        }),
                )
                .child(
                    div()
                        .flex_none()
                        .child(Input::new(&this.query).small().cleanable(true).aria_label("Filter history")),
                )
                .when(capture(cx).is_none(), |d| {
                    d.child(
                        div()
                            .text_color(color(p.fg_muted))
                            .child("History paused. Open tabs, cached pages and recent searches are still saved."),
                    )
                })
                .when(uncleared, |d| {
                    d.child(
                        hstack(8.)
                            .flex_none()
                            .text_color(color(p.fg_danger))
                            .child(octicon(Octicon::Alert, p.fg_danger))
                            .child(div().flex_1().min_w_0().child(UNCLEARED))
                            .child(
                                Button::new("clear-again")
                                    .small()
                                    .label("Try again")
                                    .on_click(cx.listener(|this, _, _, cx| this.clear(cx))),
                            ),
                    )
                })
        };

        let body: AnyElement = if count == 0 {
            let message = if total == 0 {
                "No history yet. Pages you open are kept here."
            } else {
                "No pages match this filter."
            };
            vstack(10.)
                .flex_1()
                .items_center()
                .justify_center()
                .p(px(32.))
                .child(div().text_color(color(p.fg_muted)).child(message))
                .into_any_element()
        } else {
            let view = cx.entity();
            let head_flag = self.has_list_head;
            let rows = list(self.list.clone(), move |i, window, cx| {
                view.update(cx, |this, cx| {
                    if head_flag {
                        if i == 0 {
                            let header = top_section(this, window, cx);
                            return div().w_full().flex().flex_col().pb(px(16.)).child(header).into_any_element();
                        }
                        let idx = i - 1;
                        let first = idx == 0;
                        let last = idx + 1 == count;
                        let p = cx.palette();
                        let row = this.row(idx, count, multi_account, offset, cx);
                        return div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .when(last, |d| d.pb(px(16.)))
                            .child(
                                page_column(window)
                                    .flex()
                                    .flex_col()
                                    .child(crate::bits::list_frame_row(first, last, p).overflow_hidden().child(row)),
                            )
                            .into_any_element();
                    }
                    this.row(i, count, multi_account, offset, cx)
                })
            });
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(rows.size_full())
                .child(Scrollbar::vertical(&self.list))
                .into_any_element()
        };

        div()
            .id("history-page")
            .key_context("History")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Next, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &Previous, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &OpenEntry, _, cx| {
                if let Some(place) = this.selected.clone() {
                    this.open(&place, false, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &FocusFilter, window, cx| {
                this.query.update(cx, |input, cx| input.focus(window, cx));
            }))
            .on_action(cx.listener(|this, _: &Leave, window, cx| {
                this.focus.focus(window, cx);
            }))
            .child(if page_mode {
                body
            } else {
                page_column(window)
                    .flex_1()
                    .min_h_0()
                    .py(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(top_section(self, window, cx))
                    .child(list_box(if count == 0 { EMPTY_LIST } else { rows_height }, p).child(body))
                    .into_any_element()
            })
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;
    use std::{cell::RefCell, rc::Rc, sync::Arc};

    use github::models::User;

    use super::*;
    use crate::{AppSettings, How, Open, code::testing};

    fn place(account: u64, route: Route) -> Place {
        Place { account, route }
    }

    #[test]
    fn an_issue_that_was_a_pull_request_is_listed_once() {
        let at = |route| Place { account: 1, route };
        let mut history = History::default();
        history.record(at(Route::Issue { repo: "acme/rocket".into(), number: 42 }), String::new(), 1);
        history.record(at(Route::Issue { repo: "acme/rocket".into(), number: 38 }), String::new(), 2);
        history.record(at(Route::pull("acme/rocket", 42)), "Stream".into(), 3);
        let titles: Vec<_> = history.entries.iter().map(|entry| entry.title.as_str()).collect();
        assert_eq!((titles.len(), titles[0]), (2, "Stream"));
    }

    #[test]
    fn revisiting_same_place_moves_it_to_the_top() {
        let mut history = History::default();
        let a = place(1, Route::Repo("acme/rocket".into()));
        let b = place(1, Route::pull("acme/rocket", 7));
        assert!(history.record(a.clone(), "acme/rocket".into(), 100));
        assert!(history.record(b.clone(), "Fix launch".into(), 200));
        assert!(history.record(a.clone(), "acme/rocket".into(), 300));
        assert_eq!(history.entries.len(), 2);
        assert_eq!(history.entries[0].place, a);
        assert_eq!(history.entries[0].visited_at, 300);
        assert_eq!(history.entries[1].place, b);
        assert!(history.update_title(&b, "Fix launch sequence"));
        assert_eq!(history.entries[1].title, "Fix launch sequence");
    }

    #[test]
    fn history_keeps_at_most_five_hundred_entries() {
        let mut history = History::default();
        for n in 1..=520 {
            history.record(
                place(1, Route::Issue { repo: "acme/rocket".into(), number: n }),
                format!("Issue {n}"),
                n as i64,
            );
        }
        assert_eq!(history.entries.len(), MAX_ENTRIES);
        assert_eq!(history.entries[0].title, "Issue 520");
        assert_eq!(history.entries[MAX_ENTRIES - 1].title, "Issue 21");
    }

    #[test]
    fn unreadable_entries_are_skipped_without_losing_the_rest() {
        let json = r#"{"entries": [
            {"place": {"account": 1, "route": {"Repo": "acme/rocket"}}, "title": "acme/rocket", "visited_at": 100},
            {"place": {"account": 1, "route": {"FuturePage": 42}}, "title": "Unknown", "visited_at": 90},
            {"broken": true},
            {"place": {"account": 1, "route": {"Issue": {"repo": "acme/rocket", "number": 3}}}, "title": "Bug", "visited_at": 80}
        ]}"#;
        let history: History = serde_json::from_str(json).unwrap();
        assert_eq!(history.entries.len(), 2);
        assert_eq!(history.entries[0].title, "acme/rocket");
        assert_eq!(history.entries[1].title, "Bug");
    }

    #[test]
    fn hides_other_accounts_and_skips_unrecorded_routes() {
        let mut history = History::default();
        for route in [
            Route::History,
            Route::Settings(AppSettings::General),
            Route::RepoSettings { repo: "acme/rocket".into(), page: crate::SettingsTab::General },
            Route::Environment { repo: "acme/rocket".into(), id: 1 },
            Route::Ruleset { repo: "acme/rocket".into(), id: Some(2) },
            Route::Webhook { repo: "acme/rocket".into(), id: None },
            Route::ProjectFields { owner: "acme".into(), org: true, number: 1 },
            Route::NewIssue("acme/rocket".into()),
            Route::Seek { repo: "acme/rocket".into(), sought: crate::Sought::Release(1) },
        ] {
            assert!(!history.record(place(1, route), "Ignored".into(), 10));
        }
        assert!(history.entries.is_empty());

        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("oxel.db")).unwrap();
        store.save_account(&User { id: 1, login: "ana".into(), ..Default::default() }).unwrap();
        history.record(place(1, Route::Repo("acme/rocket".into())), "acme/rocket".into(), 100);
        history.record(place(2, Route::Repo("other/secret".into())), "other/secret".into(), 200);
        history.record(place(0, Route::Clones), "Local repositories".into(), 300);

        let visible = history.visible(&store.accounts().unwrap());
        let titles: Vec<&str> = visible.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, vec!["Local repositories", "acme/rocket"]);
    }

    #[test]
    fn groups_visits_by_local_day() {
        let now = time::parse("2026-12-26T15:00:00Z").unwrap();
        let today = time::parse("2026-12-26T10:30:00Z").unwrap();
        let yesterday = time::parse("2026-12-25T20:00:00Z").unwrap();
        let older = time::parse("2026-12-10T08:15:00Z").unwrap();
        let last_year = time::parse("2025-05-04T09:00:00Z").unwrap();
        assert_eq!(day_heading(today, now, 0), "Today");
        assert_eq!(day_heading(yesterday, now, 0), "Yesterday");
        assert_eq!(day_heading(older, now, 0), "Dec 10");
        assert_eq!(day_heading(last_year, now, 0), "May 4, 2025");
        assert_eq!(clock_time(today, 0), "10:30");
        assert_eq!(clock_time(today, 7200), "12:30");
        // Broken extreme timestamps from disk must not overflow.
        for extreme in [i64::MAX, i64::MIN] {
            for offset in [-7200, 0, 7200] {
                assert!(!day_heading(extreme, now, offset).is_empty());
                assert_eq!(clock_time(extreme, offset).len(), 5);
            }
        }
    }

    #[test]
    fn stale_snapshot_after_clear_leaves_history_empty() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("oxel.db")).unwrap();
        let gate = SaveGate::default();
        let mut old_snapshot = History::default();
        old_snapshot.record(place(1, Route::Repo("acme/rocket".into())), "acme/rocket".into(), 100);

        // Newer clear (generation 2) writes first, then an older in-flight snapshot (generation 1) arrives.
        assert!(gate.write_if_newer(&store, 2, &History::default()).unwrap());
        assert!(!gate.write_if_newer(&store, 1, &old_snapshot).unwrap());
        assert!(History::load(&store).entries.is_empty());
    }

    #[gpui_kit::test]
    fn pausing_prevents_visits_and_invalidates_late_titles(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "ana".into(), ..Default::default() }).unwrap();
        testing::start(store, dir.path(), cx);
        cx.update(|cx| {
            let first = place(1, Route::Repo("acme/rocket".into()));
            record(first.clone(), "First".into(), cx);
            let generation = capture(cx);
            toggle(cx);
            assert!(capture(cx).is_none());
            update_title(generation, &first, "Late", cx);
            record(place(1, Route::Repo("other/private".into())), "Hidden".into(), cx);
            toggle(cx);
            assert!(capture(cx).is_some());
            assert_ne!(generation, capture(cx));
            update_title(generation, &first, "StaleAfterResume", cx);
            record(place(1, Route::Repo("acme/new".into())), "Last".into(), cx);
            let history = current_history(cx).0;
            assert_eq!(history.entries.len(), 2);
            assert!(history.entries.iter().any(|entry| entry.title == "First"));
            assert!(!history.entries.iter().any(|entry| entry.title == "StaleAfterResume"));
        });
    }

    #[gpui_kit::test]
    fn pause_resume_sequence_rejects_late_titles_and_keeps_timestamps(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "ana".into(), ..Default::default() }).unwrap();
        testing::start(store, dir.path(), cx);
        cx.update(|cx| {
            let a = place(1, Route::Repo("acme/a".into()));
            let b = place(1, Route::Repo("acme/b".into()));
            let c = place(1, Route::Repo("acme/c".into()));

            // Record A, pause, open B (token None), return to A, resume, deliver late B title, open C.
            record(a.clone(), "A".into(), cx);
            let a_time = current_history(cx).0.entries.iter().find(|e| e.place == a).unwrap().visited_at;
            toggle(cx);
            let b_gen = capture(cx);
            assert!(b_gen.is_none());
            record(b.clone(), "B".into(), cx);
            record(a.clone(), "A again".into(), cx);
            toggle(cx);
            update_title(b_gen, &b, "Late B", cx);
            record(c.clone(), "C".into(), cx);

            let history = current_history(cx).0;
            let titles: Vec<&str> = history.entries.iter().map(|e| e.title.as_str()).collect();
            assert_eq!(titles.len(), 2);
            assert!(titles.contains(&"A"));
            assert!(titles.contains(&"C"));
            assert!(!titles.contains(&"B") && !titles.contains(&"Late B"));
            assert_eq!(history.entries.iter().find(|e| e.place == a).unwrap().visited_at, a_time);
        });
    }

    #[gpui_kit::test]
    fn startup_paused_suppresses_visits_and_failed_write_keeps_state_in_sync(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let settings_path = dir.path().join("settings.toml");
        std::fs::write(&settings_path, "[history]\nrecord = false\n").unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "ana".into(), ..Default::default() }).unwrap();
        testing::start(store.clone(), dir.path(), cx);
        cx.update(|cx| {
            assert!(capture(cx).is_none());
            record(place(1, Route::Repo("acme/startup".into())), "Suppressed".into(), cx);
            assert!(current_history(cx).0.entries.is_empty());

            // A broken settings file causes hub.set to fail; applied state stays paused.
            std::fs::write(&settings_path, "not = === toml").unwrap();
            toggle(cx);
            assert!(capture(cx).is_none());
        });
    }

    #[gpui_kit::test]
    fn clear_and_sign_out_still_work_while_paused(cx: &mut TestAppContext) {
        let (dir, store, window) = page_of_two(cx);
        cx.update(|cx| {
            toggle(cx);
            assert!(capture(cx).is_none());
        });
        // Sign out account 1 while paused: its entries disappear.
        store.remove_account(1).unwrap();
        testing::until(cx, "account removed", |cx| cx.update(|cx| hub(cx).read(cx).accounts.len() == 1));
        cx.update(forget_signed_out);
        assert_eq!(History::load(&store).entries.len(), 1);
        assert_eq!(History::load(&store).entries[0].title, "bo-stays");

        // Clear under pause with a stale pending snapshot: restart sees empty history.
        let mut stale = History::default();
        stale.record(place(2, Route::Repo("bo/stale".into())), "stale".into(), time::now());
        window.update(cx, |page, _, cx| page.clear(cx));
        let flushed = cx.update(flush);
        cx.foreground_executor().block_test(flushed);
        let (gate, save_gen) = cx.update(|cx| {
            let state = cx.global::<HistoryState>();
            (state.gate.clone(), state.save_gen)
        });
        assert!(!gate.write_if_newer(&store, save_gen.saturating_sub(1), &stale).unwrap());
        let reopened = Store::open(&dir.path().join("oxel.db")).unwrap();
        assert!(History::load(&reopened).entries.is_empty());
    }

    #[gpui_kit::test]
    fn page_filters_opens_and_clears_with_dialog(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        store.save_account(&User { id: 1, login: "ana".into(), ..Default::default() }).unwrap();
        let now = time::now();
        let mut initial = History::default();
        let repo_place = place(1, Route::Repo("acme/rocket".into()));
        let issue_place = place(1, Route::Issue { repo: "moon/lander".into(), number: 42 });
        initial.record(repo_place.clone(), "Rocket repo".into(), now - 3600);
        initial.record(issue_place.clone(), "Fix landing gear".into(), now - 60);
        initial.save(&store).unwrap();

        testing::start(store.clone(), dir.path(), cx);
        cx.update(crate::bind_keys);

        let opened: Rc<RefCell<Vec<(Place, How)>>> = Rc::new(RefCell::new(vec![]));
        let sink = opened.clone();
        cx.update(|cx| {
            let h = hub(cx).clone();
            cx.subscribe(&h, move |_, open: &Open, _| {
                sink.borrow_mut().push((open.place.clone(), open.how));
            })
            .detach();
        });

        let window = testing::Opened::new(cx, HistoryPage::new);
        testing::until(cx, "history load", |cx| {
            window.update(cx, |page, _, _| page.rows.iter().filter(|r| matches!(r, Row::Visit(_))).count() == 2)
        });

        // Filter by words across title and address.
        let count = window.update(cx, |page, _, _| page.rows.iter().filter(|r| matches!(r, Row::Visit(_))).count());
        assert_eq!(count, 2);

        window.update(cx, |page, window, cx| {
            page.query.update(cx, |input, cx| input.set_value("lander gear", window, cx));
        });
        cx.run_until_parked();
        let matched: Vec<String> = window.update(cx, |page, _, _| {
            page.rows
                .iter()
                .filter_map(|r| match r {
                    Row::Visit(e) => Some(e.title.clone()),
                    Row::Day(_) => None,
                })
                .collect()
        });
        assert_eq!(matched, vec!["Fix landing gear"]);

        // Clear filter, navigate with j and Enter to open in this tab.
        window.update(cx, |page, window, cx| {
            page.query.update(cx, |input, cx| input.set_value("", window, cx));
            page.focus.focus(window, cx);
        });
        cx.run_until_parked();
        window.keys(cx, "j enter");
        assert_eq!(opened.borrow().as_slice(), &[(issue_place.clone(), How::Here)]);

        // Background open (Cmd-click behavior).
        window.update(cx, |page, _, cx| page.open(&repo_place, true, cx));
        cx.run_until_parked();
        assert_eq!(opened.borrow().last(), Some(&(repo_place.clone(), How::Background)));

        // Clear history dialog: Cancel has focus so Enter does not clear.
        window.update(cx, |page, window, cx| page.ask_clear(window, cx));
        cx.run_until_parked();
        assert!(window.asks(cx));
        window.keys(cx, "enter");
        assert!(!window.asks(cx));
        assert_eq!(window.update(cx, |page, _, _| page.all.len()), 2);
        assert_eq!(History::load(&store).entries.len(), 2);

        // Confirm with OK (Tab to OK, then Enter) clears both page and store.
        window.update(cx, |page, window, cx| page.ask_clear(window, cx));
        cx.run_until_parked();
        assert!(window.asks(cx));
        window.keys(cx, "tab enter");
        assert!(!window.asks(cx));
        assert_eq!(window.update(cx, |page, _, _| page.all.len()), 0);
        let flushed = cx.update(flush);
        cx.foreground_executor().block_test(flushed);
        assert!(History::load(&store).entries.is_empty());
    }

    /// A window with the history page, after two accounts opened a page each.
    fn page_of_two(cx: &mut TestAppContext) -> (tempfile::TempDir, Arc<Store>, testing::Opened<HistoryPage>) {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("oxel.db")).unwrap());
        for (id, login) in [(1, "ana"), (2, "bo")] {
            store.save_account(&User { id, login: login.into(), ..Default::default() }).unwrap();
        }
        let mut initial = History::default();
        initial.record(place(1, Route::Repo("acme/secret".into())), "secret-plan".into(), time::now() - 60);
        initial.record(place(2, Route::Repo("bo/other".into())), "bo-stays".into(), time::now() - 50);
        initial.save(&store).unwrap();
        testing::start(store.clone(), dir.path(), cx);
        let window = testing::Opened::new(cx, HistoryPage::new);
        testing::until(cx, "history load", |cx| window.update(cx, |page, _, _| page.all.len() == 2));
        (dir, store, window)
    }

    #[gpui_kit::test]
    fn clearing_that_fails_says_so_and_is_tried_again(cx: &mut TestAppContext) {
        let (dir, store, window) = page_of_two(cx);
        let other = rusqlite::Connection::open(dir.path().join("oxel.db")).unwrap();
        let refuse = "CREATE TRIGGER full BEFORE INSERT ON setting BEGIN SELECT RAISE(ABORT, 'full'); END";
        other.execute_batch(refuse).unwrap();

        window.update(cx, |page, _, cx| page.clear(cx));
        let uncleared = |cx: &mut TestAppContext| cx.update(|cx| cx.global::<HistoryState>().uncleared);
        testing::until(cx, "the refusal", uncleared);
        assert_eq!(History::load(&store).entries.len(), 2);

        other.execute_batch("DROP TRIGGER full").unwrap();
        cx.executor().advance_clock(RETRY);
        testing::until(cx, "the second try", |cx| !uncleared(cx));
        assert!(History::load(&store).entries.is_empty());
    }

    #[gpui_kit::test]
    fn signing_out_takes_visits_out_of_memory_and_off_the_disk(cx: &mut TestAppContext) {
        let (_dir, store, window) = page_of_two(cx);
        store.remove_account(1).unwrap();
        testing::until(cx, "the accounts", |cx| cx.update(|cx| hub(cx).read(cx).accounts.len() == 1));
        cx.update(forget_signed_out);
        let titles = |history: &History| history.entries.iter().map(|e| e.title.clone()).collect::<Vec<_>>();
        assert_eq!(cx.update(|cx| titles(&cx.global::<HistoryState>().history)), ["bo-stays"]);
        assert_eq!(titles(&History::load(&store)), ["bo-stays"]);
        // The same account again doesn't bring them back.
        store.save_account(&User { id: 1, login: "ana".into(), ..Default::default() }).unwrap();
        testing::until(cx, "the account again", |cx| cx.update(|cx| hub(cx).read(cx).accounts.len() == 2));
        assert_eq!(
            window.update(cx, |page, _, cx| {
                page.reload(cx);
                page.all.len()
            }),
            1
        );
    }
}
