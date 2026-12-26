//! GitHub Projects (v2): project lists and the project page (table, board, roadmap).

mod actions;
mod archive;
mod board;
pub(crate) mod cells;
mod charts;
pub(crate) mod dates;
mod draft;
pub(crate) mod edit;
mod fields;
mod iterations;
mod list;
mod local;
mod model;
mod offers;
pub(crate) mod ops;
mod roadmap;
mod rows;
mod settings;
mod status;
mod table;
mod views;

use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use github::projects::{Item, ItemsAnswer, Project, ProjectAnswer, View};
use gpui_kit::{prelude::*, *};
use store::Change;
use sync::{PageState, Priority, Want, projects as wants};
use ui::{
    ActiveLook, Button, ButtonVariants, DropdownMenu, Input, InputEvent, InputState, Octicon, Spinner, Tooltip,
    WindowExt, color, octicon,
};

use crate::{
    Page, Route, SettingsChanged,
    bits::{counter, grouped, gutter, heading, hstack, icon_button, tag, vstack},
    hub,
    page::CloseTab,
    refused,
    sign_in::SignInAgain,
    terms,
};
use actions::{AddState, CellEdit};
use board::{BoardData, BoardDropTarget, INITIAL_SWIMLANE_CARDS, SWIMLANE_MORE_STEP};
use draft::DraftPanel;
use local::LocalView;
use roadmap::{RoadmapData, Zoom};
use status::StatusPanel;
use table::TableData;

pub use archive::ProjectArchivePage;
pub use fields::ProjectFieldsPage;
pub use list::ProjectList;
pub use settings::ProjectSettingsPage;

gpui_kit::actions!(
    project,
    [
        Next,
        Previous,
        Left,
        Right,
        Open,
        OpenBackground,
        ClearCell,
        AddItem,
        MoveUp,
        MoveDown,
        MoveLeft,
        MoveRight,
        TabNext,
        CancelEdit,
        FocusFilter,
        LeaveFilter,
        Refresh,
        GoToday
    ]
);

pub(crate) fn keys() -> Vec<crate::keys::Key> {
    use crate::keys::key;
    let nav = Some("Project && !Input && !DraftPanel && !Picker");
    let page = Some("Project");
    let filter_ctx = Some("Project && !DraftPanel && !Picker");
    let mut keys = vec![
        key("down", Next, nav, "Next row", "Projects"),
        key("j", Next, nav, "Next row", "Projects"),
        key("up", Previous, nav, "Previous row", "Projects"),
        key("k", Previous, nav, "Previous row", "Projects"),
        key("left", Left, nav, "Left", "Projects"),
        key("h", Left, nav, "Left", "Projects"),
        key("right", Right, nav, "Right", "Projects"),
        key("l", Right, nav, "Right", "Projects"),
        key("enter", Open, nav, "Open", "Projects"),
        key("cmd-enter", OpenBackground, nav, "Open in background", "Projects"),
        key("backspace", ClearCell, nav, "Clear cell", "Projects"),
        key("delete", ClearCell, nav, "Clear cell", "Projects"),
        key("n", AddItem, nav, "Add item", "Projects"),
        key("cmd-shift-up", MoveUp, nav, "Move up", "Projects"),
        key("cmd-shift-down", MoveDown, nav, "Move down", "Projects"),
        key("cmd-shift-left", MoveLeft, nav, "Move left", "Projects"),
        key("cmd-shift-right", MoveRight, nav, "Move right", "Projects"),
        key("tab", TabNext, Some("CellInput > Input"), "Next cell", "Projects"),
        // Only for these fields: a menu or the draft's panel has an Escape of its own.
        key("escape", CancelEdit, Some("CellInput > Input"), "Cancel edit", "Projects"),
        key("escape", CancelEdit, Some("AddInput > Input"), "Cancel edit", "Projects"),
        key("t", GoToday, nav, "Go to today", "Projects"),
        key("cmd-f", FocusFilter, filter_ctx, "Focus filter", "Projects"),
        key("/", FocusFilter, nav, "Focus filter", "Projects"),
        key("escape", LeaveFilter, Some("ProjectFilter > Input"), "Leave filter", "Projects"),
        key("cmd-r", Refresh, page, "Refresh", "Projects"),
    ];
    keys.extend(draft::keys());
    keys
}

/// Saved answers younger than this are shown without asking again.
const FRESH: u64 = 30;
/// Cap at 20 pages (2,000 items).
const MAX_ITEM_PAGES: usize = 20;

/// True when the account lacks the `project` scope or GitHub reported an insufficient scope error.
pub(super) fn needs_project_scope(account: u64, state: &PageState, cx: &App) -> bool {
    state.needs_scope || hub(cx).read(cx).engine.has_scope(account, "project") == Some(false)
}

/// Shown in place of a project or project list when the account needs the `project` scope.
pub(super) fn permission_box(github_url: String, cx: &App) -> AnyElement {
    let p = cx.palette();
    vstack(12.)
        .items_center()
        .max_w(px(440.))
        .child(octicon(Octicon::Lock, p.fg_muted).size(px(24.)))
        .child(heading("Oxel needs your permission to show projects"))
        .child(
            div()
                .text_center()
                .text_color(color(p.fg_muted))
                .child("Sign in again and GitHub asks for it. Nothing else changes."),
        )
        .child(
            hstack(8.)
                .pt(px(4.))
                .child(
                    Button::new("project-sign-in-again")
                        .primary()
                        .label("Sign in again")
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(SignInAgain::default()), cx)),
                )
                .child(crate::outside(
                    "project-open-github",
                    "Open on github.com",
                    crate::Gap::ProjectScope,
                    github_url,
                )),
        )
        .into_any_element()
}

enum Layout {
    Table(TableData),
    Board(BoardData),
    Roadmap(RoadmapData),
}

impl Layout {
    fn item_count(&self) -> usize {
        match self {
            Self::Table(t) => t.item_count,
            Self::Board(b) => b.item_count,
            Self::Roadmap(r) => r.item_count,
        }
    }

    fn main_list_len(&self) -> usize {
        match self {
            Self::Table(t) => t.rows.len(),
            Self::Board(b) => b.lanes.as_ref().map_or(0, Vec::len),
            Self::Roadmap(r) => r.rows.len(),
        }
    }

    fn has_item(&self, item_id: &str) -> bool {
        match self {
            Self::Table(t) => t.row_index_of(item_id).is_some(),
            Self::Board(b) => b.has_item(item_id),
            Self::Roadmap(r) => r.row_index_of(item_id).is_some(),
        }
    }

    fn item_route(&self, item_id: &str) -> Option<Route> {
        match self {
            Self::Table(t) => t.item_route(item_id),
            Self::Board(b) => b.item_route(item_id),
            Self::Roadmap(r) => r.item_route(item_id),
        }
    }
}

#[derive(Clone, Default)]
struct ViewScroll {
    list: ListOffset,
    h_x: Pixels,
    col_lists: Vec<ListOffset>,
    roadmap_day: Option<f64>,
}

type CellLimits = HashMap<(Option<String>, Option<String>), usize>;

pub struct ProjectPage {
    account: u64,
    owner: String,
    org: bool,
    number: u64,
    /// The view in the address. `None` is the first one, and stays `None`: a page that changes its
    /// own address adds a step to Back.
    view_number: Option<u64>,
    project: Option<Project>,
    items: Vec<Item>,
    report: Option<charts::Report>,
    last_items_key: String,
    items_loaded: usize,
    items_total: Option<u64>,
    capped: bool,
    keys: HashSet<String>,
    project_key: String,
    first_items_key: String,
    filter_overrides: HashMap<u64, String>,
    filter_input: Entity<InputState>,
    folded: HashMap<u64, HashSet<Option<String>>>,
    cell_limits: HashMap<u64, CellLimits>,
    scrolls: HashMap<u64, ViewScroll>,
    h_scroll: ScrollHandle,
    tab_scroll: ScrollHandle,
    list: ListState,
    column_lists: Vec<ListState>,
    layout: Layout,
    /// Selected item id across all layouts; `selected_col` is the focused column in table view.
    selected: Option<String>,
    selected_col: usize,
    roadmap_zoom: Zoom,
    /// Days from today at the left edge of the roadmap timeline. `None` puts today at 1/3 width.
    roadmap_day: Option<f64>,
    roadmap_drag: Option<(Pixels, f64)>,
    /// A bar of the roadmap that is being moved or made longer.
    bar_drag: Option<roadmap::BarDrag>,
    /// Where a dragged row of the table would land: at this row, and whether below it.
    row_target: Option<(usize, bool)>,
    /// A column being made wider: its field, where the pointer began, and how wide it was.
    col_drag: Option<(String, Pixels, f32)>,
    /// The views as GitHub has them, without what is kept on this Mac.
    github_views: Vec<View>,
    /// By the id of a view.
    local_views: HashMap<String, LocalView>,
    /// Copies GitHub hasn't given an id yet, and how they are to look.
    copied: Vec<(String, LocalView)>,
    /// A view the user just made, to stay on it once GitHub has numbered it.
    follow_view: Option<String>,
    /// Where the last right click was, and where the open picker belongs.
    menu_at: Option<Point<Pixels>>,
    picker_at: Option<Point<Pixels>>,
    adding: Option<AddState>,
    cell_edit: Option<CellEdit>,
    draft_panel: Option<Entity<DraftPanel>>,
    status_panel: Option<Entity<StatusPanel>>,
    drag_target: Option<BoardDropTarget>,
    dragging_item: Option<String>,
    /// Where the pointer is while a card is dragged, on the board and in a column.
    drag_board: Option<(Pixels, Bounds<Pixels>)>,
    drag_list: Option<(ListState, Pixels, Bounds<Pixels>)>,
    drag_scroll: Task<()>,
    focus: FocusHandle,
    seen: Instant,
    stale: bool,
}

impl ProjectPage {
    pub fn new(
        account: u64,
        owner: String,
        org: bool,
        number: u64,
        view: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter_input = cx.new(|cx| InputState::new(window, cx).placeholder("Filter by keyword or by field"));
        cx.subscribe_in(&filter_input, window, |this, input, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } => {
                let text = input.read(cx).value().trim().to_string();
                this.focus.clone().focus(window, cx);
                this.apply_filter(text, cx);
            }
            InputEvent::Focus | InputEvent::Blur => cx.notify(),
            _ => {}
        })
        .detach();
        let hub = hub(cx).clone();
        cx.subscribe_in(&hub, window, |this, _, change: &Change, window, cx| match change {
            Change::Page(account, key) if *account == this.account && this.keys.contains(key) => {
                this.reload(None, Some(window), cx);
                this.follow_new_view(window, cx);
            }
            Change::Outbox(account) if *account == this.account => {
                this.stale = true;
                cx.notify();
            }
            Change::Image(_) => cx.notify(),
            _ => {}
        })
        .detach();
        crate::pace::keep_looking(|_, _| crate::pace::Pace::Open, |this, cx| this.look(cx), cx);
        cx.subscribe(&hub, |this, _, _: &SettingsChanged, cx| {
            this.list.remeasure();
            for ls in &this.column_lists {
                ls.remeasure();
            }
            cx.notify();
        })
        .detach();

        let mut this = Self {
            account,
            owner,
            org,
            number,
            view_number: view,
            project: None,
            items: vec![],
            report: None,
            last_items_key: String::new(),
            items_loaded: 0,
            items_total: None,
            capped: false,
            keys: HashSet::new(),
            project_key: String::new(),
            first_items_key: String::new(),
            filter_overrides: HashMap::new(),
            filter_input,
            folded: HashMap::new(),
            cell_limits: HashMap::new(),
            scrolls: HashMap::new(),
            h_scroll: ScrollHandle::new(),
            tab_scroll: ScrollHandle::new(),
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            column_lists: vec![],
            layout: Layout::Table(TableData::default()),
            selected: None,
            selected_col: 0,
            roadmap_zoom: Zoom::Month,
            roadmap_day: None,
            roadmap_drag: None,
            bar_drag: None,
            row_target: None,
            col_drag: None,
            github_views: vec![],
            local_views: HashMap::new(),
            copied: vec![],
            follow_view: None,
            menu_at: None,
            picker_at: None,
            adding: None,
            cell_edit: None,
            draft_panel: None,
            status_panel: None,
            drag_target: None,
            dragging_item: None,
            drag_board: None,
            drag_list: None,
            drag_scroll: Task::ready(()),
            focus: cx.focus_handle(),
            seen: Instant::now(),
            stale: false,
        };
        this.reload(Some(FRESH), Some(window), cx);
        this
    }

    fn github_url(&self) -> String {
        if let Some(p) = &self.project
            && !p.url.is_empty()
        {
            return p.url.clone();
        }
        Route::Project { owner: self.owner.clone(), org: self.org, number: self.number, view: self.view_number }.url()
    }

    fn active_view(&self) -> Option<&View> {
        let project = self.project.as_ref()?;
        self.view_number.and_then(|n| project.views.iter().find(|v| v.number == n)).or_else(|| project.views.first())
    }

    pub(super) fn active_view_number(&self) -> u64 {
        self.active_view().map_or(self.view_number.unwrap_or(0), |v| v.number)
    }

    fn active_filter(&self) -> String {
        let vn = self.active_view_number();
        if let Some(over) = self.filter_overrides.get(&vn) {
            return over.clone();
        }
        self.active_view().and_then(|v| v.filter.clone()).unwrap_or_default()
    }

    fn filter_is_modified(&self) -> bool {
        let vn = self.active_view_number();
        let Some(over) = self.filter_overrides.get(&vn) else { return false };
        let base = self.active_view().and_then(|v| v.filter.as_deref()).unwrap_or("");
        over.trim() != base.trim()
    }

    fn ask(&mut self, want: Want, max_age: Option<u64>, cx: &App) {
        let new = self.keys.insert(want.key());
        if let Some(max_age) = max_age.or(new.then_some(FRESH)) {
            hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
        }
    }

    /// Looks for news, but never moves a card away from under the pointer.
    fn look(&mut self, cx: &mut Context<Self>) {
        if self.drag_target.is_none() && self.dragging_item.is_none() {
            self.reload(Some(FRESH), None, cx);
        }
    }

    fn reload(&mut self, max_age: Option<u64>, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let had_project = self.project.is_some();
        let pwant = wants::project(&self.owner, self.number);
        self.project_key = pwant.key();
        self.ask(pwant.clone(), max_age, cx);
        if let Some(answer) = hub(cx).read(cx).saved::<ProjectAnswer>(self.account, &pwant) {
            self.project = answer.project().cloned();
            self.apply_local_views(cx);
        }
        if !had_project && self.project.is_some() {
            let vn = self.active_view_number();
            self.load_roadmap_prefs(vn, cx);
            if let Some(window) = window {
                let filter = self.active_filter();
                self.filter_input.update(cx, |input, cx| input.set_value(filter, window, cx));
            }
        }

        let filter = self.active_filter();
        let (mut items, mut seen, mut cursor) = (Vec::new(), HashSet::new(), None::<String>);
        self.items_loaded = 0;
        self.items_total = None;
        self.capped = false;
        for page in 0..MAX_ITEM_PAGES {
            let want = wants::items(&self.owner, self.number, &filter, cursor.as_deref());
            self.ask(want.clone(), max_age, cx);
            if page == 0 {
                self.first_items_key = want.key();
            }
            self.last_items_key = want.key();
            let Some(answer) = hub(cx).read(cx).saved::<ItemsAnswer>(self.account, &want) else { break };
            self.items_loaded = page + 1;
            let Some(page_data) = answer.items() else { break };
            if page == 0 {
                self.items_total = Some(page_data.total_count);
            }
            for item in page_data.nodes.iter().flatten() {
                if !item.is_archived && seen.insert(item.id.clone()) {
                    items.push(item.clone());
                }
            }
            cursor = page_data.page_info.end_cursor.clone().filter(|_| page_data.page_info.has_next_page);
            if cursor.is_none() {
                break;
            }
            if page + 1 == MAX_ITEM_PAGES {
                self.capped = true;
            }
        }
        self.items = items;
        self.refresh_report(max_age, cx);
        self.rebuild_layout(cx);
    }

    pub(super) fn rebuild_layout(&mut self, cx: &mut Context<Self>) {
        let Some(project) = &self.project else {
            self.layout = Layout::Table(TableData::default());
            self.list.reset(0);
            self.column_lists.clear();
            cx.notify();
            return;
        };
        let vn = self.active_view_number();
        let empty_folded = HashSet::new();
        let folded = self.folded.get(&vn).unwrap_or(&empty_folded);
        let view = self.active_view();
        let kind = view.map_or("TABLE_LAYOUT", |v| v.layout.as_str());

        let can_update = self.can_update();
        let old_len = self.list.item_count();
        let next = match kind {
            "BOARD_LAYOUT" => {
                let empty_limits = HashMap::new();
                let limits = self.cell_limits.get(&vn).unwrap_or(&empty_limits);
                Layout::Board(BoardData::build(project, view, &self.items, folded, limits))
            }
            "ROADMAP_LAYOUT" => {
                let saved = self.saved_roadmap_dates(vn, cx);
                Layout::Roadmap(RoadmapData::build(project, view, &self.items, folded, saved.as_ref(), can_update))
            }
            _ => {
                let mut table = TableData::build(project, view, &self.items, folded, can_update);
                if let Some(mine) = view.and_then(|v| self.local_views.get(&v.id)) {
                    table.widths.clone_from(&mine.widths);
                }
                Layout::Table(table)
            }
        };

        let new_len = next.main_list_len();
        self.layout = next;

        if old_len != new_len {
            let keep = old_len.min(new_len);
            self.list.splice(keep..old_len, new_len - keep);
        }
        // Groups, swimlanes and items differ in height, and a row may have changed kind.
        self.list.remeasure();

        if let Layout::Board(board) = &self.layout
            && board.lanes.is_none()
        {
            let col_count = board.columns.len();
            if self.column_lists.len() != col_count {
                self.column_lists =
                    board.columns.iter().map(|c| ListState::new(c.cards.len(), ListAlignment::Top, px(600.))).collect();
            } else {
                for (ls, col) in self.column_lists.iter().zip(&board.columns) {
                    let prev = ls.item_count();
                    let now = col.cards.len();
                    if prev != now {
                        let keep = prev.min(now);
                        ls.splice(keep..prev, now - keep);
                    }
                    ls.remeasure();
                }
            }
        } else {
            self.column_lists.clear();
        }

        if let Some(id) = &self.selected
            && !self.layout.has_item(id)
        {
            self.selected = None;
        }
        if let Layout::Table(table) = &self.layout {
            self.selected_col = self.selected_col.min(table.columns.len().saturating_sub(1));
        }
        cx.notify();
    }

    fn resolve_view_number(&self, view: Option<u64>) -> u64 {
        let Some(project) = &self.project else { return view.unwrap_or(0) };
        view.and_then(|n| project.views.iter().find(|v| v.number == n))
            .or_else(|| project.views.first())
            .map_or(view.unwrap_or(0), |v| v.number)
    }

    fn switch_view(&mut self, view: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.active_view_number();
        let next = self.resolve_view_number(view);
        if current == next {
            return;
        }
        self.confirm_leave_draft(window, cx, move |this, window, cx| {
            this.switch_view_now(view, window, cx);
        });
    }

    fn switch_view_now(&mut self, view: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.active_view_number();
        self.view_number = view;
        let next = self.active_view_number();
        if current == next {
            return;
        }
        self.scrolls.insert(
            current,
            ViewScroll {
                list: self.list.logical_scroll_top(),
                h_x: self.h_scroll.offset().x,
                col_lists: self.column_lists.iter().map(ListState::logical_scroll_top).collect(),
                roadmap_day: self.roadmap_day,
            },
        );
        self.selected = None;
        self.selected_col = 0;
        self.roadmap_drag = None;
        self.bar_drag = None;
        self.col_drag = None;
        self.adding = None;
        self.cell_edit = None;
        self.draft_panel = None;
        self.status_panel = None;
        self.end_drag();
        self.load_roadmap_prefs(next, cx);
        let saved_scroll = self.scrolls.get(&next).cloned().unwrap_or_default();
        self.roadmap_day = saved_scroll.roadmap_day;
        let filter = self.active_filter();
        self.filter_input.update(cx, |input, cx| input.set_value(filter, window, cx));
        self.reload(None, None, cx);
        self.list.scroll_to(saved_scroll.list);
        self.h_scroll.set_offset(point(saved_scroll.h_x, px(0.)));
        for (ls, off) in self.column_lists.iter().zip(saved_scroll.col_lists) {
            ls.scroll_to(off);
        }
        cx.notify();
    }

    fn apply_filter(&mut self, text: String, cx: &mut Context<Self>) {
        let vn = self.active_view_number();
        let base = self.active_view().and_then(|v| v.filter.as_deref()).unwrap_or("").trim();
        if text.trim() == base {
            self.filter_overrides.remove(&vn);
        } else {
            self.filter_overrides.insert(vn, text);
        }
        self.reload(None, None, cx);
    }

    fn discard_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let vn = self.active_view_number();
        self.filter_overrides.remove(&vn);
        let base = self.active_filter();
        self.filter_input.update(cx, |input, cx| input.set_value(base, window, cx));
        self.reload(None, None, cx);
    }

    pub(super) fn toggle_group(&mut self, key: Option<String>, cx: &mut Context<Self>) {
        let vn = self.active_view_number();
        let set = self.folded.entry(vn).or_default();
        if !set.remove(&key) {
            set.insert(key);
        }
        self.rebuild_layout(cx);
    }

    pub(super) fn show_more_in_cell(
        &mut self,
        lane_key: Option<String>,
        col_key: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let vn = self.active_view_number();
        let map = self.cell_limits.entry(vn).or_default();
        let entry = map.entry((lane_key, col_key)).or_insert(INITIAL_SWIMLANE_CARDS);
        *entry += SWIMLANE_MORE_STEP;
        self.rebuild_layout(cx);
    }

    fn overlay_open(&self, window: &mut Window, cx: &mut App) -> bool {
        self.draft_panel.is_some()
            || self.status_panel.is_some()
            || self.cell_edit.is_some()
            || window.has_active_dialog(cx)
    }

    pub(super) fn not_all_loaded(&self) -> bool {
        self.capped || self.items_total.is_some_and(|total| (self.items.len() as u64) < total)
    }

    fn step_vertical(&mut self, by: isize, cx: &mut Context<Self>) {
        match &self.layout {
            Layout::Table(_) => self.step_table_row(by, cx),
            Layout::Board(_) => self.step_board_vertical(by, cx),
            Layout::Roadmap(_) => self.step_roadmap_row(by, cx),
        }
    }

    fn step_horizontal(&mut self, by: isize, window: &Window, cx: &mut Context<Self>) {
        match &self.layout {
            Layout::Table(_) => self.step_table_col(by, window, cx),
            Layout::Board(_) => self.step_board_horizontal(by, cx),
            Layout::Roadmap(_) => {
                let w = self.timeline_width(window);
                self.roadmap_pan_days(by as f64 * 7.0, w, cx);
            }
        }
    }

    fn open_selected(&mut self, background: bool, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.layout, Layout::Table(_)) {
            self.activate_table_cell(background, window, cx);
            return;
        }
        let Some(id) = self.selected.clone() else { return };
        self.open_item_by_id(&id, background, window, cx);
    }

    // Drawing

    fn head(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let side = gutter(window);
        let title =
            self.project.as_ref().map_or_else(|| format!("{}/#{}", self.owner, self.number), |pr| pr.title.clone());
        let public = self.project.as_ref().is_none_or(|pr| pr.public);
        let closed = self.project.as_ref().is_some_and(|pr| pr.closed);
        let desc =
            self.project.as_ref().and_then(|pr| pr.short_description.as_deref()).filter(|s| !s.trim().is_empty());
        let offers = self.offers(None);
        let view = cx.weak_entity();
        let menu_items = offers.iter().filter(|o| o.menu).cloned().collect::<Vec<_>>();
        let more_menu = (!menu_items.is_empty()).then(|| {
            Button::new("project-more")
                .ghost()
                .small()
                .accessibility_label("Project menu")
                .icon(Octicon::KebabHorizontal)
                .dropdown_menu(move |menu, _, _| Self::offer_menu(menu, &menu_items, &view))
        });
        let latest_status = self.project.as_ref().and_then(Project::status);
        let status_badge: Option<AnyElement> = if let Some(s) = latest_status {
            Some(
                div()
                    .id("project-status-badge")
                    .role(Role::Button)
                    .aria_label(format!("Project status: {s}"))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_status_panel(window, cx)))
                    .child(status::status_pill(s, p))
                    .into_any_element(),
            )
        } else if self.can_update() {
            Some(
                Button::new("project-set-status")
                    .ghost()
                    .small()
                    .icon(Octicon::Pulse)
                    .label("Set status")
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_status_panel(window, cx)))
                    .into_any_element(),
            )
        } else {
            None
        };
        let row1 = hstack(8.)
            .w_full()
            .px(side)
            .pt(px(16.))
            .child(octicon(if public { Octicon::Globe } else { Octicon::Lock }, p.fg_muted))
            .child(div().min_w_0().truncate().child(heading(title)))
            .children(status_badge)
            .when(closed, |d| d.child(tag("Closed", p.fg_done, p.border_done_emphasis)))
            .child(div().flex_1())
            .children(offers.into_iter().find(|o| o.id == "open-project-github").map(|o| {
                icon_button(o.id, o.icon, "Open on github.com", p)
                    .tooltip(|window, cx| Tooltip::new("Open on github.com").build(window, cx))
                    .on_click(cx.listener(move |this, _, w, cx| this.take(&o, false, false, w, cx)))
            }))
            .children(more_menu);

        let desc_row = desc.map(|d| {
            div()
                .w_full()
                .px(side)
                .pt(px(4.))
                .text_size(px(14.))
                .text_color(color(p.fg_muted))
                .truncate()
                .child(d.to_string())
        });

        let tabs = self.view_tabs(window, cx);

        // Draw the bottom border as an absolute first child so the active tab covers it seamlessly.
        div()
            .relative()
            .flex_none()
            .w_full()
            .bg(color(p.bg_muted))
            .child(div().absolute().left_0().right_0().bottom_0().h(px(1.)).bg(color(p.border_default)))
            .child(vstack(0.).w_full().child(row1).children(desc_row).child(tabs))
    }

    fn filter_row(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let side = gutter(window);
        let text = self.filter_input.read(cx).value();
        let focused = self.filter_input.focus_handle(cx).is_focused(window);
        let count_badge = counter(grouped(self.layout.item_count() as u64), p);

        let field: AnyElement = if text.is_empty() || focused {
            Input::new(&self.filter_input)
                .aria_label("Filter items")
                .prefix(octicon(Octicon::Filter, p.fg_muted))
                .suffix(count_badge)
                .into_any_element()
        } else {
            let blue = HighlightStyle {
                color: Some(color(p.fg_accent)),
                background_color: Some(color(p.bg_accent_muted)),
                ..Default::default()
            };
            let marks: Vec<_> = terms::colored(&text).into_iter().map(|at| (at, blue)).collect();
            let input = self.filter_input.clone();
            hstack(8.)
                .id("project-filter-text")
                .role(Role::TextInput)
                .aria_label("Filter items")
                .w_full()
                .h(px(32.))
                .px(px(11.))
                .rounded(px(6.))
                .border_1()
                .border_color(color(p.border_default))
                .bg(color(p.bg_default))
                .cursor_text()
                .on_click(move |_, window, cx| input.update(cx, |input, cx| input.focus(window, cx)))
                .child(octicon(Octicon::Filter, p.fg_muted))
                .child(div().flex_1().min_w_0().truncate().child(StyledText::new(text).with_highlights(marks)))
                .child(count_badge)
                .into_any_element()
        };

        let controls =
            self.offers(None).into_iter().filter(|o| matches!(o.id, "discard-filter" | "save-filter")).map(|o| {
                Button::new(o.id)
                    .label(o.name.clone())
                    .on_click(cx.listener(move |this, _, w, cx| this.take(&o, false, false, w, cx)))
            });
        let capped_note = self.capped.then(|| {
            div().flex_none().text_size(px(12.)).text_color(color(p.fg_muted)).child("Showing the first 2,000 items")
        });

        hstack(8.)
            .flex_none()
            .w_full()
            .px(side)
            .py(px(10.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(div().key_context("ProjectFilter").flex_1().min_w_0().child(field))
            .children(controls)
            .children(capped_note)
    }

    fn body(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let center = |inner: AnyElement| {
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .p(px(32.))
                .child(inner)
                .into_any_element()
        };

        if self.project.is_none() {
            let state = hub(cx).read(cx).engine.page_state(self.account, &self.project_key);
            if needs_project_scope(self.account, &state, cx) {
                return center(permission_box(self.github_url(), cx));
            }
            if let Some(error) = state.error {
                let again = Button::new("project-try-again").small().label("Try again");
                return center(
                    vstack(10.)
                        .items_center()
                        .child(crate::refused::failed(self.account, &error, Octicon::Alert, cx))
                        .child(again.on_click(cx.listener(|this, _, _, cx| this.reload(Some(0), None, cx))))
                        .into_any_element(),
                );
            }
            if state.loading {
                return center(Spinner::new().into_any_element());
            }
            return center(
                vstack(4.)
                    .items_center()
                    .child(heading("Project not found"))
                    .child(
                        div()
                            .text_color(color(p.fg_muted))
                            .child("This project doesn't exist or you don't have access."),
                    )
                    .into_any_element(),
            );
        }

        if self.items.is_empty() {
            let state = hub(cx).read(cx).engine.page_state(self.account, &self.first_items_key);
            if needs_project_scope(self.account, &state, cx) {
                return center(permission_box(self.github_url(), cx));
            }
            if let Some(error) = state.error {
                let again = Button::new("items-try-again").small().label("Try again");
                return center(
                    vstack(10.)
                        .items_center()
                        .child(crate::refused::failed(self.account, &error, Octicon::Alert, cx))
                        .child(again.on_click(cx.listener(|this, _, _, cx| this.reload(Some(0), None, cx))))
                        .into_any_element(),
                );
            }
            if self.items_loaded == 0 || state.loading {
                return center(Spinner::new().into_any_element());
            }
            let empty_filter = self.active_filter().trim().is_empty();
            if !empty_filter || !self.can_update() {
                let msg = if empty_filter { "No items in this project yet." } else { "No items match this filter." };
                return center(div().text_color(color(p.fg_muted)).child(msg).into_any_element());
            }
        }

        match &self.layout {
            Layout::Table(table) => self.render_table(table, window, cx),
            Layout::Board(board) => self.render_board(board, window, cx),
            Layout::Roadmap(roadmap) => self.render_roadmap(roadmap, window, cx),
        }
    }
}

impl Focusable for ProjectPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for ProjectPage {
    fn actions(&self, cx: &mut Context<Self>) -> Vec<crate::PageAction> {
        self.page_actions(cx)
    }

    fn ask_before_closing(&self, window: &mut Window, cx: &mut Context<Self>, close: CloseTab) -> bool {
        let draft_dirty = self.draft_panel.as_ref().is_some_and(|p| p.read(cx).has_unsaved_changes(cx));
        let status_dirty = self.status_panel.as_ref().is_some_and(|p| p.read(cx).has_unsaved_changes(cx));
        if !draft_dirty && !status_dirty {
            return false;
        }
        let view = cx.weak_entity();
        let desc = if draft_dirty {
            "You have unsaved edits to this draft."
        } else {
            "You have unsaved text in this status update."
        };
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let close = close.clone();
            let view = view.clone();
            dialog
                .title("Discard changes?")
                .description(desc)
                .show_cancel(true)
                .ok_text("Discard")
                .ok_variant(ui::ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let _ = view.update(cx, |this, _| {
                        this.draft_panel = None;
                        this.status_panel = None;
                    });
                    close(window, cx);
                    true
                })
        });
        true
    }

    fn route(&self) -> Option<Route> {
        Some(Route::Project { owner: self.owner.clone(), org: self.org, number: self.number, view: self.view_number })
    }

    fn go(&mut self, route: &Route, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Route::Project { owner, org, number, view } = route else { return false };
        if !owner.eq_ignore_ascii_case(&self.owner) || *org != self.org || *number != self.number {
            return false;
        }
        self.report = None;
        self.switch_view(*view, window, cx);
        true
    }

    fn title(&self, _: &App) -> SharedString {
        match &self.project {
            Some(p) if !p.title.is_empty() => p.title.clone().into(),
            _ => format!("{}/#{}", self.owner, self.number).into(),
        }
    }

    fn heading(&self, _: &App) -> SharedString {
        match &self.project {
            Some(p) if !p.title.is_empty() => p.title.clone().into(),
            _ => format!("#{}", self.number).into(),
        }
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Project, cx.palette().fg_muted)
    }
}

impl Render for ProjectPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let away = self.seen.elapsed() > Duration::from_secs(FRESH);
        self.seen = Instant::now();
        if std::mem::take(&mut self.stale) || away {
            cx.defer_in(window, |this, _, cx| this.reload(Some(FRESH), None, cx));
        }
        if let Some(report) = &self.report
            && self.project.is_some()
        {
            return self.report_body(report, window, cx).into_any_element();
        }
        if (self.drag_target.is_some() || self.dragging_item.is_some()) && !cx.has_active_drag() {
            self.end_drag();
        }
        let p = cx.palette();
        let side = gutter(window);
        let refused_strip = refused::banners(&self.refused_changes(cx), cx)
            .map(|strip| div().flex_none().w_full().px(side).py(px(8.)).child(strip));
        let floating_picker = match &self.cell_edit {
            Some(CellEdit::Picker { picker, cell_width: None, .. }) => Some(
                deferred(
                    div()
                        .id("project-floating-picker-bg")
                        .absolute()
                        .inset_0()
                        // Without a place it's in the middle.
                        .when(self.picker_at.is_none(), |d| d.flex().items_start().justify_center().pt(px(80.)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.cell_edit = None;
                                this.focus.clone().focus(window, cx);
                                cx.notify();
                            }),
                        )
                        .map(|d| {
                            let inner = div()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .child(picker.clone());
                            match self.picker_at {
                                Some(at) => {
                                    d.child(anchored().position(at).snap_to_window_with_margin(px(8.)).child(inner))
                                }
                                None => d.child(inner),
                            }
                        }),
                )
                .with_priority(3),
            ),
            _ => None,
        };
        let draft_overlay =
            self.draft_panel.clone().map(|panel| div().absolute().top_0().bottom_0().right_0().child(panel));
        let status_overlay =
            self.status_panel.clone().map(|panel| div().absolute().top_0().bottom_0().right_0().child(panel));

        let content_area = div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .when(self.project.is_some(), |d| d.child(self.filter_row(window, cx)))
            .children(refused_strip)
            .child(self.body(window, cx))
            .children(draft_overlay)
            .children(status_overlay)
            .children(floating_picker);

        div()
            .id("project-page")
            .key_context("Project")
            .track_focus(&self.focus)
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .capture_any_mouse_down(cx.listener(|this, e: &MouseDownEvent, _, _| {
                if e.button == MouseButton::Right {
                    this.menu_at = Some(e.position);
                }
            }))
            .on_action(cx.listener(|this, _: &Next, window, cx| {
                if !this.overlay_open(window, cx) {
                    this.step_vertical(1, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Previous, window, cx| {
                if !this.overlay_open(window, cx) {
                    this.step_vertical(-1, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Left, window, cx| {
                if !this.overlay_open(window, cx) {
                    this.step_horizontal(-1, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Right, window, cx| {
                if !this.overlay_open(window, cx) {
                    this.step_horizontal(1, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Open, window, cx| {
                if !this.overlay_open(window, cx) {
                    this.open_selected(false, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenBackground, window, cx| {
                if !this.overlay_open(window, cx) {
                    this.open_selected(true, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ClearCell, window, cx| {
                if !this.overlay_open(window, cx) {
                    this.clear_selected_cell(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &AddItem, window, cx| {
                if !this.overlay_open(window, cx) {
                    this.start_add_shortcut(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &MoveUp, window, cx| {
                if !this.overlay_open(window, cx) {
                    this.move_board_card_vertical(-1, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &MoveDown, window, cx| {
                if !this.overlay_open(window, cx) {
                    this.move_board_card_vertical(1, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &MoveLeft, window, cx| {
                if !this.overlay_open(window, cx) {
                    this.move_board_card_horizontal(-1, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &MoveRight, window, cx| {
                if !this.overlay_open(window, cx) {
                    this.move_board_card_horizontal(1, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &TabNext, window, cx| this.commit_text_edit(true, window, cx)))
            .on_action(cx.listener(|this, _: &CancelEdit, window, cx| {
                this.cancel_text_edit(window, cx);
                this.cancel_add(window, cx);
            }))
            .on_action(cx.listener(|this, _: &GoToday, window, cx| {
                if !this.overlay_open(window, cx) && matches!(this.layout, Layout::Roadmap(_)) {
                    let w = this.timeline_width(window);
                    this.roadmap_go_today(w, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &FocusFilter, window, cx| {
                if !this.overlay_open(window, cx) {
                    this.filter_input.update(cx, |input, cx| input.focus(window, cx));
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &LeaveFilter, window, cx| {
                this.focus.clone().focus(window, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.reload(Some(0), None, cx)))
            .child(self.head(window, cx))
            .child(content_area)
            .into_any_element()
    }
}
