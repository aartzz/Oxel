//! Precomputed roadmap layout and timeline rendering.

use std::collections::HashSet;

use github::projects::{Field, Item, Project, View};
use gpui_kit::{prelude::*, *};
use serde::{Deserialize, Serialize};
use ui::{
    ActiveLook, Button, ButtonVariants, ContextMenuExt, DropdownMenu, Octicon, PopupMenuItem, Scrollbar, Tooltip,
    color, menu_item, octicon,
};

use super::{
    Layout, ProjectPage,
    actions::AddSlot,
    cells::{item_icon, option_colors, option_ring},
    dates::{
        BarPlacement, bar_geometry, days_to_ymd, guess_date_fields, is_weekend, item_dates, month_label, month_starts,
        short_month, today_day, weekday,
    },
    model::{self, Cell, ItemKind, format_number},
    ops::{BarPart, bar_changes, can_move_bar, can_pull, is_pending, moved_bar},
};
use crate::{
    Route,
    bits::{code_title, counter, grouped, hstack, icon_button, leads_to, vstack},
    hub,
};

const LEFT_WIDTH: f32 = 480.;
const NUM_WIDTH: f32 = 60.;
const HEAD_TOP: f32 = 32.;
const HEAD_DAYS: f32 = 24.;
const HEAD_HEIGHT: f32 = HEAD_TOP + HEAD_DAYS;
const ROW_HEIGHT: f32 = 40.;
const GROUP_HEIGHT: f32 = 44.;
const BAR_HEIGHT: f32 = 28.;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Zoom {
    #[default]
    Month,
    Quarter,
    Year,
}

impl Zoom {
    pub const ALL: [Self; 3] = [Self::Month, Self::Quarter, Self::Year];

    pub fn label(self) -> &'static str {
        match self {
            Self::Month => "Month",
            Self::Quarter => "Quarter",
            Self::Year => "Year",
        }
    }

    pub fn px_per_day(self) -> f32 {
        match self {
            Self::Month => 48.,
            Self::Quarter => 16.,
            Self::Year => 4.,
        }
    }

    pub fn step_days(self) -> f64 {
        match self {
            Self::Month => 14.0,
            Self::Quarter => 30.0,
            Self::Year => 90.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub(super) struct SavedDates {
    pub start: Option<String>,
    pub target: Option<String>,
}

pub(super) enum RoadmapRow {
    Group {
        key: Option<String>,
        name: String,
        color: Option<String>,
        count: usize,
        sums: Vec<(String, String)>,
        collapsed: bool,
        item_ids: Vec<String>,
    },
    Item {
        item_id: String,
        row_num: usize,
        title: String,
        number: Option<u64>,
        kind: ItemKind,
        state: Option<String>,
        state_reason: Option<String>,
        is_draft: bool,
        route: Option<Route>,
        /// Inclusive `(start_day, end_day)` in days since 1970-01-01.
        dates: Option<(i64, i64)>,
        /// Option color of the single-select group, used as a 3 px left accent on bars.
        group_color: Option<String>,
    },
    AddItem {
        group_key: Option<String>,
        grouped: bool,
    },
}

#[derive(Default)]
pub(super) struct RoadmapData {
    pub rows: Vec<RoadmapRow>,
    pub start_field: Option<String>,
    pub target_field: Option<String>,
    /// All DATE and ITERATION fields available in the Date fields menu.
    pub date_candidates: Vec<(String, String)>,
    pub item_count: usize,
}

impl RoadmapData {
    pub fn build(
        project: &Project,
        view: Option<&View>,
        items: &[Item],
        folded: &HashSet<Option<String>>,
        saved_dates: Option<&SavedDates>,
        can_update: bool,
    ) -> Self {
        let (start_id, target_id) = match saved_dates {
            Some(s) => (s.start.clone(), s.target.clone()),
            None => guess_date_fields(&project.fields),
        };
        let start_field = start_id.as_deref().and_then(|id| project.fields.iter().find(|f| f.id == id));
        let target_field = target_id.as_deref().and_then(|id| project.fields.iter().find(|f| f.id == id));
        let date_candidates: Vec<(String, String)> = project
            .fields
            .iter()
            .filter(|f| matches!(f.data_type.as_str(), "DATE" | "ITERATION"))
            .map(|f| (f.id.clone(), f.name.clone()))
            .collect();

        let mut indices: Vec<usize> = (0..items.len()).collect();
        if let Some(v) = view {
            model::sort(&mut indices, items, &v.sort_by, &project.fields);
        }

        let visible_fields: Vec<&Field> = match view {
            Some(v) if !v.fields.is_empty() => {
                v.fields.iter().filter_map(|id| project.fields.iter().find(|f| f.id == *id)).collect()
            }
            _ => project.fields.iter().collect(),
        };
        let number_cols: Vec<&Field> = visible_fields.into_iter().filter(|f| f.data_type == "NUMBER").collect();
        let group_field =
            view.and_then(|v| v.group_by.first()).and_then(|fid| project.fields.iter().find(|f| f.id == *fid));
        let single_select_group = group_field.is_some_and(|f| f.data_type == "SINGLE_SELECT");

        let mut rows = Vec::new();
        let mut row_num = 1usize;

        if let Some(gf) = group_field {
            let groups = model::group(items, &indices, gf, false);
            let empty_groups = groups.is_empty();
            for g in groups {
                let collapsed = folded.contains(&g.key);
                let sums: Vec<(String, String)> = number_cols
                    .iter()
                    .filter_map(|nf| Some((nf.name.clone(), format_number(model::sum(items, &g.items, nf)?))))
                    .collect();
                let count = g.items.len();
                let item_ids: Vec<String> = g.items.iter().map(|&idx| items[idx].id.clone()).collect();
                let bar_color = if single_select_group { g.color.clone() } else { None };
                let gkey = g.key.clone();
                rows.push(RoadmapRow::Group {
                    key: g.key,
                    name: g.name,
                    color: g.color,
                    count,
                    sums,
                    collapsed,
                    item_ids,
                });
                if !collapsed {
                    for idx in g.items {
                        rows.push(make_roadmap_item(
                            &items[idx],
                            row_num,
                            start_field,
                            target_field,
                            bar_color.clone(),
                        ));
                        row_num += 1;
                    }
                    if can_update {
                        rows.push(RoadmapRow::AddItem { group_key: gkey, grouped: true });
                    }
                }
            }
            if empty_groups && can_update {
                rows.push(RoadmapRow::AddItem { group_key: None, grouped: false });
            }
        } else {
            for idx in indices {
                rows.push(make_roadmap_item(&items[idx], row_num, start_field, target_field, None));
                row_num += 1;
            }
            if can_update {
                rows.push(RoadmapRow::AddItem { group_key: None, grouped: false });
            }
        }

        Self { rows, start_field: start_id, target_field: target_id, date_candidates, item_count: items.len() }
    }

    pub fn row_index_of(&self, item_id: &str) -> Option<usize> {
        self.rows.iter().position(|r| matches!(r, RoadmapRow::Item { item_id: id, .. } if id == item_id))
    }

    pub fn item_route(&self, item_id: &str) -> Option<Route> {
        self.rows.iter().find_map(|r| match r {
            RoadmapRow::Item { item_id: id, route, .. } if id == item_id => route.clone(),
            _ => None,
        })
    }
}

fn make_roadmap_item(
    item: &Item,
    row_num: usize,
    start_field: Option<&Field>,
    target_field: Option<&Field>,
    group_color: Option<String>,
) -> RoadmapRow {
    let (title, number, kind, state, state_reason, is_draft, repo) = match model::title_cell(item) {
        Cell::Title { title, number, kind, state, state_reason, is_draft, repo } => {
            (title, number, kind, state, state_reason, is_draft, repo)
        }
        _ => (String::new(), None, ItemKind::Redacted, None, None, false, None),
    };
    let route = match (kind, &repo, number) {
        (ItemKind::Issue, Some(r), Some(n)) => Some(Route::Issue { repo: r.clone(), number: n }),
        (ItemKind::PullRequest, Some(r), Some(n)) => Some(Route::pull(r.clone(), n)),
        _ => None,
    };
    let dates = if kind == ItemKind::Redacted { None } else { item_dates(item, start_field, target_field) };
    RoadmapRow::Item {
        item_id: item.id.clone(),
        row_num,
        title,
        number,
        kind,
        state,
        state_reason,
        is_draft,
        route,
        dates,
        group_color,
    }
}

/// A bar while it is held.
pub(super) struct BarDrag {
    pub item: String,
    pub dates: (i64, i64),
    pub part: BarPart,
    pub from_x: Pixels,
    /// Whole days so far.
    pub by: i64,
    /// Past the few points that a click may shake.
    pub moved: bool,
}

#[derive(Clone, Copy)]
struct TimelineCtx {
    width: f32,
    view_start: f64,
    today: i64,
    today_x: f32,
    today_visible: bool,
}

impl ProjectPage {
    pub(super) fn roadmap_dates_key(&self, vn: u64) -> String {
        format!("project.dates.{}/{}/{vn}", self.owner.to_ascii_lowercase(), self.number)
    }

    pub(super) fn roadmap_zoom_key(&self, vn: u64) -> String {
        format!("project.zoom.{}/{}/{vn}", self.owner.to_ascii_lowercase(), self.number)
    }

    pub(super) fn load_roadmap_prefs(&mut self, vn: u64, cx: &App) {
        let store = &hub(cx).read(cx).store;
        if let Ok(Some(zoom)) = store.setting::<Zoom>(&self.roadmap_zoom_key(vn)) {
            self.roadmap_zoom = zoom;
        } else {
            self.roadmap_zoom = Zoom::Month;
        }
    }

    pub(super) fn saved_roadmap_dates(&self, vn: u64, cx: &App) -> Option<SavedDates> {
        hub(cx).read(cx).store.setting::<SavedDates>(&self.roadmap_dates_key(vn)).ok().flatten()
    }

    fn set_roadmap_date_field(&mut self, is_start: bool, field_id: Option<String>, cx: &mut Context<Self>) {
        let vn = self.active_view_number();
        let (cur_start, cur_target) = match &self.layout {
            Layout::Roadmap(r) => (r.start_field.clone(), r.target_field.clone()),
            _ => (None, None),
        };
        let next = if is_start {
            SavedDates { start: field_id, target: cur_target }
        } else {
            SavedDates { start: cur_start, target: field_id }
        };
        let _ = hub(cx).read(cx).store.set_setting(&self.roadmap_dates_key(vn), &next);
        self.rebuild_layout(cx);
    }

    fn set_roadmap_zoom(&mut self, next: Zoom, timeline_w: f32, cx: &mut Context<Self>) {
        if self.roadmap_zoom == next {
            return;
        }
        let old_px = self.roadmap_zoom.px_per_day() as f64;
        let new_px = next.px_per_day() as f64;
        let start = self.roadmap_offset_days(timeline_w);
        let center = start + (timeline_w as f64) / (2.0 * old_px);
        self.roadmap_zoom = next;
        self.roadmap_day = Some(center - (timeline_w as f64) / (2.0 * new_px));
        let vn = self.active_view_number();
        let _ = hub(cx).read(cx).store.set_setting(&self.roadmap_zoom_key(vn), &next);
        cx.notify();
    }

    pub(super) fn roadmap_go_today(&mut self, timeline_w: f32, cx: &mut Context<Self>) {
        let px_per_day = self.roadmap_zoom.px_per_day() as f64;
        self.roadmap_day = Some(-(timeline_w as f64) / (3.0 * px_per_day));
        cx.notify();
    }

    pub(super) fn roadmap_pan_days(&mut self, delta: f64, timeline_w: f32, cx: &mut Context<Self>) {
        let cur = self.roadmap_offset_days(timeline_w);
        self.roadmap_day = Some(cur + delta);
        cx.notify();
    }

    fn roadmap_scroll_to_day(&mut self, day: i64, timeline_w: f32, cx: &mut Context<Self>) {
        let today = today_day();
        let px_per_day = self.roadmap_zoom.px_per_day() as f64;
        let margin = (timeline_w as f64 / (5.0 * px_per_day)).max(2.0);
        self.roadmap_day = Some((day - today) as f64 - margin);
        cx.notify();
    }

    /// Days from today at the left edge of the timeline. Defaults to placing today at 1/3 width.
    fn roadmap_offset_days(&self, timeline_w: f32) -> f64 {
        self.roadmap_day
            .unwrap_or_else(|| -(timeline_w.max(300.) as f64) / (3.0 * self.roadmap_zoom.px_per_day() as f64))
    }

    pub(super) fn timeline_width(&self, window: &Window) -> f32 {
        (f32::from(window.viewport_size().width) - LEFT_WIDTH).max(200.)
    }

    pub(super) fn render_roadmap(&self, roadmap: &RoadmapData, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let timeline_w = self.timeline_width(window);
        let today = today_day();
        let offset_days = self.roadmap_offset_days(timeline_w);
        let view_start = today as f64 + offset_days;
        let px_per_day = self.roadmap_zoom.px_per_day();
        let today_x = ((today as f64 - view_start) * px_per_day as f64) as f32;
        let today_visible = today_x >= 0.0 && today_x <= timeline_w;

        let tctx = TimelineCtx { width: timeline_w, view_start, today, today_x, today_visible };
        let head = self.roadmap_head(roadmap, tctx, cx);

        let view = cx.entity();
        let rows =
            list(self.list.clone(), move |ri, _, cx| view.update(cx, |this, cx| this.render_roadmap_row(ri, tctx, cx)))
                .size_full();

        let body = div()
            .id("roadmap-body")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .on_scroll(cx.listener(move |this, e: &ScrollEvent, window, cx| {
                if matches!(e.touch_phase, TouchPhase::Started | TouchPhase::Moved) && e.delta.precise() {
                    ui::note_horizontal_scroll(window, cx);
                }
                let delta = e.delta.pixel_delta(px(20.));
                let dx = f32::from(delta.x);
                if dx.abs() > 0.5 {
                    let px_per_day = this.roadmap_zoom.px_per_day() as f64;
                    this.roadmap_pan_days(-(dx as f64) / px_per_day, timeline_w, cx);
                }
            }))
            .child(rows)
            .child(Scrollbar::vertical(&self.list));

        vstack(0.)
            .id("project-roadmap")
            .role(Role::List)
            .aria_label("Project roadmap")
            .flex_1()
            .min_h_0()
            .w_full()
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                if e.pressed_button.is_none() && this.bar_drag.is_some() {
                    // It was let go outside of the window.
                    this.drop_bar(cx);
                }
                if let Some(drag) = &mut this.bar_drag {
                    let dx = f32::from(e.position.x - drag.from_x);
                    let by = (dx / this.roadmap_zoom.px_per_day()).round() as i64;
                    let moved = drag.moved || dx.abs() > 4.;
                    if (by, moved) != (drag.by, drag.moved) {
                        (drag.by, drag.moved) = (by, moved);
                        cx.notify();
                    }
                }
                if let Some((start_x, start_day)) = this.roadmap_drag {
                    let dx = f32::from(e.position.x - start_x) as f64;
                    let px_per_day = this.roadmap_zoom.px_per_day() as f64;
                    this.roadmap_day = Some(start_day - dx / px_per_day);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.drop_bar(cx);
                    if this.roadmap_drag.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .child(head)
            .child(body)
            .into_any_element()
    }

    /// The fields the bars come from: start and target.
    fn bar_fields(&self) -> (Option<&Field>, Option<&Field>) {
        let (Layout::Roadmap(roadmap), Some(project)) = (&self.layout, &self.project) else { return (None, None) };
        let find = |id: &Option<String>| id.as_deref().and_then(|id| project.fields.iter().find(|f| f.id == id));
        (find(&roadmap.start_field), find(&roadmap.target_field))
    }

    fn hold_bar(&mut self, item: String, dates: (i64, i64), part: BarPart, from_x: Pixels) {
        self.bar_drag = Some(BarDrag { item, dates, part, from_x, by: 0, moved: false });
    }

    fn drop_bar(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.bar_drag.take() else { return };
        cx.notify();
        let (start, target) = self.bar_fields();
        let Some(item) = self.item_by_id(&drag.item) else { return };
        for change in bar_changes(item, start, target, drag.dates, drag.part, drag.by) {
            self.act(change, cx);
        }
    }

    fn roadmap_head(&self, roadmap: &RoadmapData, tctx: TimelineCtx, cx: &mut Context<Self>) -> Div {
        let TimelineCtx { width: timeline_w, view_start, today, today_x, today_visible } = tctx;
        let p = cx.palette();
        let zoom = self.roadmap_zoom;
        let px_per_day = zoom.px_per_day();
        let first_day = view_start.floor() as i64;
        let last_day = (view_start + timeline_w as f64 / px_per_day as f64).ceil() as i64;

        // Left fixed header (480px)
        let left_head = div()
            .w(px(LEFT_WIDTH))
            .h(px(HEAD_HEIGHT))
            .flex_none()
            .flex()
            .items_end()
            .bg(color(p.bg_muted))
            .border_r_1()
            .border_b_1()
            .border_color(color(p.border_default))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color(p.fg_muted))
            .child(
                div()
                    .w(px(NUM_WIDTH))
                    .h(px(HEAD_DAYS))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_r_1()
                    .border_color(color(p.border_muted))
                    .child("#"),
            )
            .child(div().flex_1().h(px(HEAD_DAYS)).px(px(10.)).flex().items_center().child("Title"));

        // Sticky first label + further year/month starts across the top 32px bar.
        let (first_y, first_m, _) = days_to_ymd(first_day);
        let sticky_label = if zoom == Zoom::Year { first_y.to_string() } else { month_label(first_y, first_m, true) };
        let months = month_starts(first_day, last_day);
        let controls_reserve = 320.0;
        let month_labels: Vec<AnyElement> = months
            .iter()
            .filter_map(|&(day, y, m)| {
                if zoom == Zoom::Year && m != 1 {
                    return None;
                }
                let x = ((day as f64 - view_start) * px_per_day as f64) as f32;
                let min_x = if zoom == Zoom::Year { 60.0 } else { 140.0 };
                if x < min_x || x > timeline_w - controls_reserve {
                    return None;
                }
                let text = if zoom == Zoom::Year { y.to_string() } else { month_label(y, m, true) };
                Some(
                    div()
                        .absolute()
                        .left(px(x + 6.))
                        .top(px(7.))
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(p.fg_default))
                        .child(text)
                        .into_any_element(),
                )
            })
            .collect();

        // Date fields popup menu
        let candidates = roadmap.date_candidates.clone();
        let cur_start = roadmap.start_field.clone();
        let cur_target = roadmap.target_field.clone();
        let view_weak = cx.weak_entity();
        let date_menu = Button::new("roadmap-date-fields")
            .ghost()
            .xsmall()
            .label("Date fields")
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.label("Start date");
                for (id, name) in &candidates {
                    let v = view_weak.clone();
                    let fid = id.clone();
                    let on = cur_start.as_deref() == Some(id.as_str());
                    menu = menu.item(PopupMenuItem::new(name.clone()).checked(on).on_click(move |_, _, cx| {
                        let _ = v.update(cx, |this, cx| this.set_roadmap_date_field(true, Some(fid.clone()), cx));
                    }));
                }
                {
                    let v = view_weak.clone();
                    menu =
                        menu.item(PopupMenuItem::new("None").checked(cur_start.is_none()).on_click(move |_, _, cx| {
                            let _ = v.update(cx, |this, cx| this.set_roadmap_date_field(true, None, cx));
                        }));
                }
                menu = menu.separator().label("Target date");
                for (id, name) in &candidates {
                    let v = view_weak.clone();
                    let fid = id.clone();
                    let on = cur_target.as_deref() == Some(id.as_str());
                    menu = menu.item(PopupMenuItem::new(name.clone()).checked(on).on_click(move |_, _, cx| {
                        let _ = v.update(cx, |this, cx| this.set_roadmap_date_field(false, Some(fid.clone()), cx));
                    }));
                }
                {
                    let v = view_weak.clone();
                    menu = menu.item(PopupMenuItem::new("None").checked(cur_target.is_none()).on_click(
                        move |_, _, cx| {
                            let _ = v.update(cx, |this, cx| this.set_roadmap_date_field(false, None, cx));
                        },
                    ));
                }
                menu
            });

        // Zoom menu
        let view_weak = cx.weak_entity();
        let zoom_menu =
            Button::new("roadmap-zoom").ghost().xsmall().label(zoom.label()).dropdown_caret(true).dropdown_menu(
                move |mut menu, _, _| {
                    for z in Zoom::ALL {
                        let v = view_weak.clone();
                        menu = menu.item(PopupMenuItem::new(z.label()).checked(z == zoom).on_click(move |_, _, cx| {
                            let _ = v.update(cx, |this, cx| this.set_roadmap_zoom(z, timeline_w, cx));
                        }));
                    }
                    menu
                },
            );

        let today_btn = Button::new("roadmap-today")
            .ghost()
            .xsmall()
            .label("Today")
            .on_click(cx.listener(move |this, _, _, cx| this.roadmap_go_today(timeline_w, cx)));

        let step = zoom.step_days();
        let prev_btn = icon_button("roadmap-prev", Octicon::ChevronLeft, "Previous period", p)
            .size(px(24.))
            .on_click(cx.listener(move |this, _, _, cx| this.roadmap_pan_days(-step, timeline_w, cx)));
        let next_btn = icon_button("roadmap-next", Octicon::ChevronRight, "Next period", p)
            .size(px(24.))
            .on_click(cx.listener(move |this, _, _, cx| this.roadmap_pan_days(step, timeline_w, cx)));

        let top_bar = div()
            .relative()
            .w_full()
            .h(px(HEAD_TOP))
            .overflow_hidden()
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(
                div()
                    .absolute()
                    .left(px(10.))
                    .top(px(7.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(p.fg_default))
                    .child(sticky_label),
            )
            .children(month_labels)
            .child(
                hstack(4.)
                    .absolute()
                    .right(px(8.))
                    .top(px(4.))
                    .pl(px(8.))
                    .bg(color(p.bg_muted))
                    .text_size(px(12.))
                    .text_color(color(p.fg_muted))
                    .child(date_menu)
                    .child(zoom_menu)
                    .child(today_btn)
                    .child(prev_btn)
                    .child(next_btn),
            );

        // Bottom 24px row with days/weeks/months
        let mut ticks: Vec<AnyElement> = Vec::new();
        match zoom {
            Zoom::Month => {
                for day in first_day..=last_day {
                    let x = ((day as f64 - view_start) * px_per_day as f64) as f32;
                    if x + px_per_day < 0.0 || x > timeline_w {
                        continue;
                    }
                    let (_, _, d) = days_to_ymd(day);
                    let is_today = day == today;
                    ticks.push(
                        div()
                            .absolute()
                            .left(px(x))
                            .top_0()
                            .w(px(px_per_day))
                            .h(px(HEAD_DAYS))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.))
                            .text_color(color(if is_today { p.fg_danger } else { p.fg_muted }))
                            .when(is_today, |el| el.font_weight(FontWeight::SEMIBOLD))
                            .child(d.to_string())
                            .into_any_element(),
                    );
                }
            }
            Zoom::Quarter => {
                for day in first_day..=last_day {
                    if weekday(day) != 0 && day != today {
                        continue;
                    }
                    let x = ((day as f64 - view_start) * px_per_day as f64) as f32;
                    if x < -48.0 || x > timeline_w {
                        continue;
                    }
                    let (_, m, d) = days_to_ymd(day);
                    let is_today = day == today;
                    if is_today && weekday(day) != 0 {
                        continue;
                    }
                    ticks.push(
                        div()
                            .absolute()
                            .left(px(x + 2.))
                            .top(px(3.))
                            .text_size(px(12.))
                            .text_color(color(if is_today { p.fg_danger } else { p.fg_muted }))
                            .when(is_today, |el| el.font_weight(FontWeight::SEMIBOLD))
                            .child(format!("{} {d}", short_month(m)))
                            .into_any_element(),
                    );
                }
            }
            Zoom::Year => {
                for &(day, _, m) in &months {
                    let x = ((day as f64 - view_start) * px_per_day as f64) as f32;
                    if x < -32.0 || x > timeline_w {
                        continue;
                    }
                    ticks.push(
                        div()
                            .absolute()
                            .left(px(x + 4.))
                            .top(px(3.))
                            .text_size(px(12.))
                            .text_color(color(p.fg_muted))
                            .child(short_month(m))
                            .into_any_element(),
                    );
                }
            }
        }

        let days_row = div()
            .id("roadmap-days-head")
            .relative()
            .w_full()
            .h(px(HEAD_DAYS))
            .overflow_hidden()
            .cursor_grab()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _, _| {
                    let cur = this.roadmap_offset_days(timeline_w);
                    this.roadmap_drag = Some((e.position.x, cur));
                }),
            )
            .children(ticks)
            .when(today_visible, |d| {
                d.child(
                    div()
                        .absolute()
                        .left(px(today_x - 3.))
                        .bottom(px(1.))
                        .size(px(6.))
                        .rounded_full()
                        .bg(color(p.bg_danger_emphasis)),
                )
            });

        let right_head = vstack(0.)
            .flex_1()
            .min_w_0()
            .h(px(HEAD_HEIGHT))
            .bg(color(p.bg_muted))
            .border_b_1()
            .border_color(color(p.border_default))
            .child(top_bar)
            .child(days_row);

        div().flex_none().w_full().h(px(HEAD_HEIGHT)).flex().child(left_head).child(right_head)
    }

    fn render_roadmap_row(&mut self, index: usize, tctx: TimelineCtx, cx: &mut Context<Self>) -> AnyElement {
        let TimelineCtx { width: timeline_w, view_start, today_x, today_visible, .. } = tctx;
        let p = cx.palette();
        let Layout::Roadmap(roadmap) = &self.layout else { return Empty.into_any_element() };
        let Some(row) = roadmap.rows.get(index) else { return Empty.into_any_element() };
        let zoom = self.roadmap_zoom;
        let px_per_day = zoom.px_per_day();
        let first_day = view_start.floor() as i64;
        let last_day = (view_start + timeline_w as f64 / px_per_day as f64).ceil() as i64;
        let months = month_starts(first_day, last_day);

        match row {
            RoadmapRow::Group { key, name, color: opt_color, count, sums, collapsed, item_ids } => {
                let chevron = if *collapsed { Octicon::ChevronRight } else { Octicon::ChevronDown };
                let toggle_key = key.clone();
                let label = format!("{} group {name}", if *collapsed { "Expand" } else { "Collapse" });
                let ring = opt_color.as_deref().map(|c| option_ring(c, p));
                let menu_btn = (self.can_update() && !item_ids.is_empty()).then(|| {
                    let gname = name.clone();
                    let gids = item_ids.clone();
                    let view = cx.weak_entity();
                    Button::new(("rm-group-menu", index)).ghost().xsmall().icon(Octicon::KebabHorizontal).dropdown_menu(
                        move |menu, _, _| {
                            let ids = gids.clone();
                            let name = gname.clone();
                            let view = view.clone();
                            menu.item(menu_item("Archive all…", Octicon::Archive).on_click(move |_, window, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    this.confirm_archive_all(name.clone(), ids.clone(), window, cx);
                                });
                            }))
                        },
                    )
                });

                let left = hstack(8.)
                    .w(px(LEFT_WIDTH))
                    .h_full()
                    .flex_none()
                    .px(px(12.))
                    .border_r_1()
                    .border_color(color(p.border_default))
                    .child(icon_button(("rm-fold", index), chevron, "Toggle group", p).aria_label(label).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.toggle_group(toggle_key.clone(), cx);
                        }),
                    ))
                    .children(ring)
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(16.))
                            .line_height(px(24.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name.clone()),
                    )
                    .child(counter(grouped(*count as u64), p))
                    .children(sums.iter().map(|(fname, val)| {
                        div()
                            .pl(px(4.))
                            .flex_none()
                            .text_size(px(12.))
                            .text_color(color(p.fg_muted))
                            .child(format!("{fname}: {val}"))
                    }))
                    .child(div().flex_1())
                    .children(menu_btn);

                let right = div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .children(months.iter().map(|&(day, _, _)| {
                        let x = ((day as f64 - view_start) * px_per_day as f64) as f32;
                        div().absolute().left(px(x)).top_0().bottom_0().w(px(1.)).bg(color(p.border_muted))
                    }))
                    .when(today_visible, |d| {
                        d.child(div().absolute().left(px(today_x)).top_0().bottom_0().w(px(1.)).bg(color(p.fg_danger)))
                    });

                div()
                    .id(("rm-group", index))
                    .w_full()
                    .h(px(GROUP_HEIGHT))
                    .flex()
                    .bg(color(p.bg_muted))
                    .border_b_1()
                    .border_color(color(p.border_muted))
                    .child(left)
                    .child(right)
                    .into_any_element()
            }
            RoadmapRow::AddItem { group_key, grouped } => {
                let slot = if *grouped { AddSlot::Group(group_key.clone()) } else { AddSlot::Bottom };
                let is_adding = self.adding.as_ref().is_some_and(|a| a.slot == slot);
                let set = if *grouped { self.add_set_for_group(group_key) } else { Vec::new() };
                let left_inner: AnyElement = if is_adding && let Some(input_box) = self.render_add_input(cx) {
                    div().w_full().py(px(4.)).key_context("AddInput").child(input_box).into_any_element()
                } else {
                    hstack(6.)
                        .id(("rm-add", index))
                        .role(Role::Button)
                        .aria_label("Add item")
                        .w_full()
                        .h_full()
                        .cursor_pointer()
                        .text_size(px(14.))
                        .text_color(color(p.fg_muted))
                        .hover(|s| s.text_color(color(p.fg_default)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.start_add(slot.clone(), set.clone(), window, cx);
                        }))
                        .child(octicon(Octicon::Plus, p.fg_muted))
                        .child("Add item")
                        .into_any_element()
                };
                let left = div()
                    .w(px(LEFT_WIDTH))
                    .min_h(px(ROW_HEIGHT))
                    .flex_none()
                    .flex()
                    .items_center()
                    .pl(px(NUM_WIDTH + 10.))
                    .pr(px(10.))
                    .border_r_1()
                    .border_color(color(p.border_default))
                    .child(left_inner);
                let right = div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .min_h(px(ROW_HEIGHT))
                    .overflow_hidden()
                    .children(months.iter().map(|&(day, _, _)| {
                        let x = ((day as f64 - view_start) * px_per_day as f64) as f32;
                        div().absolute().left(px(x)).top_0().bottom_0().w(px(1.)).bg(color(p.border_muted))
                    }))
                    .when(today_visible, |d| {
                        d.child(div().absolute().left(px(today_x)).top_0().bottom_0().w(px(1.)).bg(color(p.fg_danger)))
                    });
                div()
                    .id(("rm-add-row", index))
                    .w_full()
                    .min_h(px(ROW_HEIGHT))
                    .flex()
                    .border_b_1()
                    .border_color(color(p.border_muted))
                    .child(left)
                    .child(right)
                    .into_any_element()
            }
            RoadmapRow::Item {
                item_id,
                row_num,
                title,
                number,
                kind,
                state,
                state_reason,
                is_draft,
                route,
                dates,
                group_color,
            } => {
                let selected = self.selected.as_deref() == Some(item_id.as_str());
                let pending = is_pending(item_id);
                let account = self.account;
                let (icon, tint) = item_icon(*kind, state.as_deref(), state_reason.as_deref(), *is_draft, p);
                let title_content: AnyElement = if *kind == ItemKind::Redacted {
                    hstack(8.)
                        .w_full()
                        .min_w_0()
                        .text_color(color(p.fg_muted))
                        .child(octicon(icon, tint))
                        .child(div().flex_1().min_w_0().truncate().child("You can't see this item"))
                        .into_any_element()
                } else {
                    let text = div().min_w_0().truncate().child(code_title(title, cx));
                    let title_el = if pending {
                        text.into_any_element()
                    } else if let Some(r) = route {
                        leads_to(
                            text.id(SharedString::from(format!("rmt-{index}"))).aria_label(title.clone()),
                            account,
                            r.clone(),
                        )
                        .hover(|s| s.text_color(color(p.fg_link)).underline())
                        .into_any_element()
                    } else if *kind == ItemKind::Draft {
                        let draft_id = item_id.clone();
                        text.id(SharedString::from(format!("rmt-{index}")))
                            .role(Role::Button)
                            .aria_label(title.clone())
                            .cursor_pointer()
                            .hover(|s| s.text_color(color(p.fg_link)).underline())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_item_by_id(&draft_id, false, window, cx);
                            }))
                            .into_any_element()
                    } else {
                        text.into_any_element()
                    };
                    hstack(8.)
                        .w_full()
                        .min_w_0()
                        .child(octicon(icon, tint))
                        .child(title_el)
                        .children(number.map(|n| {
                            div().flex_none().text_size(px(12.)).text_color(color(p.fg_muted)).child(format!("#{n}"))
                        }))
                        .into_any_element()
                };

                let click_id = item_id.clone();
                let left = div()
                    .id(("rm-left", index))
                    .w(px(LEFT_WIDTH))
                    .h_full()
                    .flex_none()
                    .flex()
                    .items_center()
                    .border_r_1()
                    .border_color(color(p.border_default))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.selected = Some(click_id.clone());
                        this.focus.clone().focus(window, cx);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .w(px(NUM_WIDTH))
                            .h_full()
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .border_r_1()
                            .border_color(color(p.border_muted))
                            .text_size(px(12.))
                            .text_color(color(p.fg_muted))
                            .child(row_num.to_string()),
                    )
                    .child(div().flex_1().min_w_0().px(px(10.)).child(title_content));

                // Background gridlines for this row's timeline
                let weekends: Vec<AnyElement> = if zoom == Zoom::Month {
                    (first_day..=last_day)
                        .filter(|&day| is_weekend(day))
                        .filter_map(|day| {
                            let x = ((day as f64 - view_start) * px_per_day as f64) as f32;
                            if x + px_per_day < 0.0 || x > timeline_w {
                                return None;
                            }
                            Some(
                                div()
                                    .absolute()
                                    .left(px(x))
                                    .top_0()
                                    .bottom_0()
                                    .w(px(px_per_day))
                                    .bg(color(p.bg_neutral_muted).opacity(0.4))
                                    .into_any_element(),
                            )
                        })
                        .collect()
                } else {
                    Vec::new()
                };

                let month_lines = months.iter().map(|&(day, _, _)| {
                    let x = ((day as f64 - view_start) * px_per_day as f64) as f32;
                    div().absolute().left(px(x)).top_0().bottom_0().w(px(1.)).bg(color(p.border_muted))
                });

                let real_dates = *dates;
                let held = self.bar_drag.as_ref().filter(|d| d.item == *item_id && d.moved);
                let dates = dates.map(|dates| held.map_or(dates, |d| moved_bar(dates, d.part, d.by)));
                let held = held.is_some();
                let free = self.can_update() && !pending && *kind != ItemKind::Redacted;
                let item = self.item_by_id(item_id).filter(|_| free);
                let (start_field, target_field) = self.bar_fields();
                let can_move = item.is_some_and(|item| can_move_bar(item, start_field, target_field));
                let pulls = [(BarPart::Start, start_field), (BarPart::End, target_field)]
                    .map(|(part, field)| (part, item.is_some_and(|item| can_pull(item, field))));
                let bar: Option<AnyElement> = dates.map(|(s_day, e_day)| {
                    match bar_geometry(s_day, e_day, view_start, px_per_day, timeline_w) {
                        BarPlacement::OffLeft => {
                            let label = format!("Jump to {title}");
                            icon_button(("jump-l", index), Octicon::ChevronLeft, "Scroll to bar", p)
                                .aria_label(label)
                                .size(px(24.))
                                .bg(color(p.bg_muted))
                                .border_1()
                                .border_color(color(p.border_default))
                                .tooltip(|window, cx| Tooltip::new("Scroll to item").build(window, cx))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.roadmap_scroll_to_day(s_day, timeline_w, cx);
                                }))
                                .absolute()
                                .left(px(6.))
                                .top(px(8.))
                                .into_any_element()
                        }
                        BarPlacement::OffRight => {
                            let label = format!("Jump to {title}");
                            icon_button(("jump-r", index), Octicon::ChevronRight, "Scroll to bar", p)
                                .aria_label(label)
                                .size(px(24.))
                                .bg(color(p.bg_muted))
                                .border_1()
                                .border_color(color(p.border_default))
                                .tooltip(|window, cx| Tooltip::new("Scroll to item").build(window, cx))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.roadmap_scroll_to_day(s_day, timeline_w, cx);
                                }))
                                .absolute()
                                .right(px(6.))
                                .top(px(8.))
                                .into_any_element()
                        }
                        BarPlacement::Visible { left: bx, width: bw, clipped_left, clipped_right } => {
                            let accent = group_color.as_deref().map(|c| option_colors(c, p).2);
                            let clickable = !pending && (route.is_some() || *kind == ItemKind::Draft);
                            let bar_id = item_id.clone();
                            let tip = title.clone();
                            // Need room for icon (~20px) + padding (12px) + at least 60px of title.
                            let fits_title = bw >= 92.0;
                            let fits_icon = bw >= 24.0;
                            let bar_el = hstack(6.)
                                .id(("bar", index))
                                .role(if clickable { Role::Link } else { Role::ListItem })
                                .aria_label(title.clone())
                                .absolute()
                                .left(px(bx))
                                .top(px((ROW_HEIGHT - BAR_HEIGHT) / 2.0))
                                .w(px(bw))
                                .h(px(BAR_HEIGHT))
                                .rounded(px(6.))
                                .bg(color(p.bg_default))
                                .border_1()
                                .border_color(color(if selected || held {
                                    p.border_accent_emphasis
                                } else {
                                    p.border_default
                                }))
                                .overflow_hidden()
                                .when_some(real_dates.filter(|_| can_move), |d, dates| {
                                    let id = item_id.clone();
                                    d.on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, e: &MouseDownEvent, _, _| {
                                            this.hold_bar(id.clone(), dates, BarPart::Whole, e.position.x);
                                        }),
                                    )
                                })
                                .when(clickable, |d| {
                                    d.cursor_pointer().hover(|s| s.border_color(color(p.border_accent_muted)))
                                })
                                .when(!held, |d| {
                                    d.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                                })
                                .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                                    if this.bar_drag.as_ref().is_some_and(|d| d.moved) {
                                        // The end of a move, not a click.
                                        return;
                                    }
                                    this.selected = Some(bar_id.clone());
                                    this.focus.clone().focus(window, cx);
                                    this.open_item_by_id(&bar_id, e.modifiers().secondary(cx), window, cx);
                                    cx.notify();
                                }))
                                .children(accent.map(|fg| div().w(px(3.)).h_full().flex_none().bg(fg)))
                                .when(fits_title, |d| {
                                    d.child(
                                        hstack(6.)
                                            .flex_1()
                                            .min_w_0()
                                            .px(px(6.))
                                            .child(octicon(icon, tint).size(px(14.)))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(px(12.))
                                                    .child(code_title(title, cx)),
                                            ),
                                    )
                                })
                                .when(!fits_title && fits_icon, |d| {
                                    d.justify_center().child(octicon(icon, tint).size(px(14.)))
                                })
                                .children(pulls.into_iter().filter_map(|(part, can)| {
                                    let first = part == BarPart::Start;
                                    let cut = if first { clipped_left } else { clipped_right };
                                    let dates = real_dates.filter(|_| can && !cut)?;
                                    let id = item_id.clone();
                                    let handle = div().id((if first { "bar-start" } else { "bar-end" }, index));
                                    Some(
                                        handle
                                            .absolute()
                                            .top_0()
                                            .bottom_0()
                                            .w(px((bw / 4.).min(8.)))
                                            .map(|d| if first { d.left_0() } else { d.right_0() })
                                            .cursor_col_resize()
                                            .hover(|s| s.bg(color(p.border_accent_muted)))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                                                    cx.stop_propagation();
                                                    this.hold_bar(id.clone(), dates, part, e.position.x);
                                                }),
                                            ),
                                    )
                                }));
                            if fits_title {
                                bar_el.into_any_element()
                            } else {
                                let side_left = bx + bw + 6.0;
                                let side_w = (timeline_w - side_left - 8.0).max(0.0);
                                div()
                                    .absolute()
                                    .inset_0()
                                    .child(bar_el)
                                    .when(side_w > 20.0, |d| {
                                        d.child(
                                            div()
                                                .absolute()
                                                .left(px(side_left))
                                                .top(px(11.))
                                                .max_w(px(side_w))
                                                .truncate()
                                                .text_size(px(12.))
                                                .text_color(color(p.fg_muted))
                                                .child(title.clone()),
                                        )
                                    })
                                    .into_any_element()
                            }
                        }
                    }
                });

                let right = div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .children(weekends)
                    .children(month_lines)
                    .when(today_visible, |d| {
                        d.child(div().absolute().left(px(today_x)).top_0().bottom_0().w(px(1.)).bg(color(p.fg_danger)))
                    })
                    .children(bar);

                let menu_id = item_id.clone();
                let view = cx.weak_entity();
                let row_div = div()
                    .id(("rm-row", index))
                    .role(Role::ListItem)
                    .aria_label(format!("Row {row_num}"))
                    .aria_selected(selected)
                    .w_full()
                    .h(px(ROW_HEIGHT))
                    .flex()
                    .border_b_1()
                    .border_color(color(p.border_muted))
                    .when(pending, |d| d.opacity(0.6))
                    .when(selected, |d| d.bg(color(p.control_transparent_bg_selected)))
                    .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                    .child(left)
                    .child(right);
                if pending {
                    row_div.into_any_element()
                } else {
                    row_div
                        .context_menu(move |menu, _, cx| {
                            if let Some(ent) = view.upgrade() {
                                ent.read(cx).build_item_menu(menu_id.clone(), menu, view.clone())
                            } else {
                                menu
                            }
                        })
                        .into_any_element()
                }
            }
        }
    }

    pub(super) fn step_roadmap_row(&mut self, by: isize, cx: &mut Context<Self>) {
        let Layout::Roadmap(roadmap) = &self.layout else { return };
        let item_rows: Vec<(usize, String)> = roadmap
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| match r {
                RoadmapRow::Item { item_id, .. } => Some((i, item_id.clone())),
                RoadmapRow::Group { .. } | RoadmapRow::AddItem { .. } => None,
            })
            .collect();
        let Some(last) = item_rows.len().checked_sub(1) else { return };
        let current_pos = self.selected.as_deref().and_then(|id| item_rows.iter().position(|(_, rid)| rid == id));
        let next_pos = current_pos.map_or(0, |pos| pos.saturating_add_signed(by).min(last));
        let (row_idx, next_id) = item_rows[next_pos].clone();
        self.selected = Some(next_id);
        self.list.scroll_to_reveal_item(row_idx);
        cx.notify();
    }
}
