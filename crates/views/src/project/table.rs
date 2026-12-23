//! Precomputed table layout and rendering for a project view.

use std::collections::HashSet;

use github::projects::{Field, Item, Project, View};
use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, Octicon, Scrollbar, color};

use super::{
    ProjectPage,
    cells::{draw_cell, option_ring},
    model::{self, Cell, ItemKind, format_number},
};
use crate::{
    Route,
    bits::{counter, grouped, hstack, icon_button},
};

pub(super) const HEADER_HEIGHT: f32 = 34.;
pub(super) const ROW_HEIGHT: f32 = 37.;
pub(super) const GROUP_HEIGHT: f32 = 44.;
const NUM_COL_WIDTH: f32 = 60.;
const TITLE_COL_WIDTH: f32 = 480.;
const LABELS_COL_WIDTH: f32 = 300.;
const DEFAULT_COL_WIDTH: f32 = 200.;

pub(super) enum TableRow {
    Group {
        key: Option<String>,
        name: String,
        color: Option<String>,
        count: usize,
        sums: Vec<(String, String)>,
        collapsed: bool,
    },
    Item {
        item_id: String,
        row_num: usize,
        cells: Vec<Cell>,
        route: Option<Route>,
    },
}

#[derive(Default)]
pub(super) struct TableData {
    pub columns: Vec<Field>,
    pub rows: Vec<TableRow>,
    pub item_count: usize,
}

impl TableData {
    /// Recomputes visible columns, sorting, grouping, sums and cell values from `project`, `view`,
    /// `items` and `folded`. Called only when data, view, filter or folding change.
    pub fn build(project: &Project, view: Option<&View>, items: &[Item], folded: &HashSet<Option<String>>) -> Self {
        let columns = visible_columns(project, view);
        let mut indices: Vec<usize> = (0..items.len()).collect();
        if let Some(v) = view {
            model::sort(&mut indices, items, &v.sort_by, &project.fields);
        }
        let group_field =
            view.and_then(|v| v.group_by.first()).and_then(|fid| project.fields.iter().find(|f| f.id == *fid));

        let mut rows = Vec::new();
        let mut row_num = 1usize;

        if let Some(gf) = group_field {
            let number_cols: Vec<&Field> = columns.iter().filter(|f| f.data_type == "NUMBER").collect();
            let groups = model::group(items, &indices, gf, false);
            for g in groups {
                let collapsed = folded.contains(&g.key);
                let sums: Vec<(String, String)> = number_cols
                    .iter()
                    .filter_map(|nf| {
                        let total = model::sum(items, &g.items, nf)?;
                        Some((nf.name.clone(), format_number(total)))
                    })
                    .collect();
                let count = g.items.len();
                rows.push(TableRow::Group { key: g.key, name: g.name, color: g.color, count, sums, collapsed });
                if !collapsed {
                    for idx in g.items {
                        rows.push(make_item_row(&items[idx], row_num, &columns));
                        row_num += 1;
                    }
                }
            }
        } else {
            for idx in indices {
                rows.push(make_item_row(&items[idx], row_num, &columns));
                row_num += 1;
            }
        }

        Self { columns, rows, item_count: items.len() }
    }

    pub fn row_index_of(&self, item_id: &str) -> Option<usize> {
        self.rows.iter().position(|r| matches!(r, TableRow::Item { item_id: id, .. } if id == item_id))
    }

    pub fn item_route(&self, item_id: &str) -> Option<Route> {
        self.rows.iter().find_map(|r| match r {
            TableRow::Item { item_id: id, route, .. } if id == item_id => route.clone(),
            _ => None,
        })
    }

    /// Column widths for the current viewport width. If the window has extra room, Title takes it.
    pub fn column_widths(&self, viewport: f32) -> (Vec<f32>, f32) {
        let mut widths: Vec<f32> = self
            .columns
            .iter()
            .map(|f| match f.data_type.as_str() {
                "TITLE" => TITLE_COL_WIDTH,
                "LABELS" => LABELS_COL_WIDTH,
                _ => DEFAULT_COL_WIDTH,
            })
            .collect();
        let base_total = NUM_COL_WIDTH + widths.iter().sum::<f32>();
        if viewport > base_total
            && let Some(title_col) = self.columns.iter().position(|f| f.data_type == "TITLE")
        {
            widths[title_col] += viewport - base_total;
        }
        let total = NUM_COL_WIDTH + widths.iter().sum::<f32>();
        (widths, total)
    }
}

fn visible_columns(project: &Project, view: Option<&View>) -> Vec<Field> {
    let mut cols: Vec<Field> = match view {
        Some(v) if !v.fields.is_empty() => {
            v.fields.iter().filter_map(|id| project.fields.iter().find(|f| f.id == *id).cloned()).collect()
        }
        _ => project.fields.clone(),
    };
    // Ensure a Title column is present so rows always show something meaningful.
    if !cols.iter().any(|f| f.data_type == "TITLE") {
        if let Some(title) = project.fields.iter().find(|f| f.data_type == "TITLE") {
            cols.insert(0, title.clone());
        } else {
            cols.insert(
                0,
                Field { id: "TITLE".into(), name: "Title".into(), data_type: "TITLE".into(), ..Default::default() },
            );
        }
    }
    cols
}

fn make_item_row(item: &Item, row_num: usize, columns: &[Field]) -> TableRow {
    let cells: Vec<Cell> = columns.iter().map(|f| model::cell(item, f)).collect();
    let route = match model::title_cell(item) {
        Cell::Title { kind: ItemKind::Issue, repo: Some(repo), number: Some(number), .. } => {
            Some(Route::Issue { repo, number })
        }
        Cell::Title { kind: ItemKind::PullRequest, repo: Some(repo), number: Some(number), .. } => {
            Some(Route::pull(repo, number))
        }
        _ => None,
    };
    TableRow::Item { item_id: item.id.clone(), row_num, cells, route }
}

impl ProjectPage {
    pub(super) fn render_table(&self, table: &TableData, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        let viewport = f32::from(window.viewport_size().width);
        let (col_widths, total_width) = table.column_widths(viewport);

        let header = div()
            .flex_none()
            .w(px(total_width))
            .h(px(HEADER_HEIGHT))
            .flex()
            .items_center()
            .bg(color(p.bg_muted))
            .border_b_1()
            .border_color(color(p.border_default))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color(p.fg_muted))
            .child(
                div()
                    .w(px(NUM_COL_WIDTH))
                    .h_full()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_r_1()
                    .border_color(color(p.border_muted))
                    .child("#"),
            )
            .children(table.columns.iter().enumerate().map(|(i, col)| {
                let w = col_widths[i];
                let last = i + 1 == table.columns.len();
                let is_num = col.data_type == "NUMBER";
                div()
                    .w(px(w))
                    .h_full()
                    .flex_none()
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .when(is_num, |d| d.justify_end())
                    .when(!last, |d| d.border_r_1().border_color(color(p.border_muted)))
                    .child(div().min_w_0().truncate().child(col.name.clone()))
            }));

        let view = cx.entity();
        let widths_for_rows = col_widths.clone();
        let rows = list(self.list.clone(), move |i, _, cx| {
            view.update(cx, |this, cx| this.render_table_row(i, &widths_for_rows, total_width, cx))
        })
        .size_full();

        let table_column = div()
            .w(px(total_width))
            .h_full()
            .flex()
            .flex_col()
            .child(header)
            .child(div().flex_1().min_h_0().w_full().child(rows));

        let horizontal = div()
            .id("project-table-x")
            .size_full()
            .overflow_x_scroll()
            .track_scroll(&self.h_scroll)
            .child(table_column);

        div()
            .id("project-table")
            .role(Role::List)
            .aria_label("Project items")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(horizontal)
            .child(Scrollbar::vertical(&self.list))
            .child(Scrollbar::horizontal(&self.h_scroll))
            .into_any_element()
    }

    fn render_table_row(
        &mut self,
        index: usize,
        col_widths: &[f32],
        total_width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = cx.palette();
        let super::Layout::Table(table) = &self.layout else { return Empty.into_any_element() };
        let Some(row) = table.rows.get(index) else { return Empty.into_any_element() };
        match row {
            TableRow::Group { key, name, color: opt_color, count, sums, collapsed } => {
                let chevron = if *collapsed { Octicon::ChevronRight } else { Octicon::ChevronDown };
                let toggle_key = key.clone();
                let label = format!("{} group {name}", if *collapsed { "Expand" } else { "Collapse" });
                let ring = opt_color.as_deref().map(|c| option_ring(c, p));
                let shift_x = (-self.h_scroll.offset().x).max(px(0.));
                div()
                    .id(("group", index))
                    .w(px(total_width))
                    .h(px(GROUP_HEIGHT))
                    .flex()
                    .items_center()
                    .bg(color(p.bg_muted))
                    .border_b_1()
                    .border_color(color(p.border_muted))
                    .child(
                        hstack(8.)
                            .pl(px(12.) + shift_x)
                            .pr(px(12.))
                            .child(icon_button(("fold", index), chevron, "Toggle group", p).aria_label(label).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.toggle_group(toggle_key.clone(), cx);
                                }),
                            ))
                            .children(ring)
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(16.))
                                    .line_height(px(24.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(name.clone()),
                            )
                            .child(counter(grouped(*count as u64), p))
                            .children(sums.iter().map(|(fname, val)| {
                                div()
                                    .pl(px(8.))
                                    .flex_none()
                                    .text_size(px(12.))
                                    .text_color(color(p.fg_muted))
                                    .child(format!("{fname}: {val}"))
                            })),
                    )
                    .into_any_element()
            }
            TableRow::Item { item_id, row_num, cells, .. } => {
                let row_selected = self.selected.as_deref() == Some(item_id.as_str());
                let selected_col = row_selected.then_some(self.selected_col);
                let account = self.account;
                div()
                    .id(("row", index))
                    .role(Role::ListItem)
                    .aria_label(format!("Row {row_num}"))
                    .aria_selected(row_selected)
                    .w(px(total_width))
                    .h(px(ROW_HEIGHT))
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(color(p.border_muted))
                    .when(row_selected, |d| d.bg(color(p.control_transparent_bg_selected)))
                    .hover(|s| s.bg(color(p.control_transparent_bg_hover)))
                    .child(
                        div()
                            .w(px(NUM_COL_WIDTH))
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
                    .children(cells.iter().enumerate().map(|(col, cell)| {
                        let w = col_widths[col];
                        let last = col + 1 == cells.len();
                        let cell_selected = selected_col == Some(col);
                        let click_id = item_id.clone();
                        div()
                            .id(SharedString::from(format!("cell-{index}-{col}")))
                            .w(px(w))
                            .h_full()
                            .flex_none()
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .overflow_hidden()
                            .when(!last, |d| d.border_r_1().border_color(color(p.border_muted)))
                            .when(cell_selected, |d| d.border_1().border_color(color(p.border_accent_emphasis)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.selected = Some(click_id.clone());
                                this.selected_col = col;
                                this.focus.clone().focus(window, cx);
                                cx.notify();
                            }))
                            .child(draw_cell(account, index, col, cell, cx))
                    }))
                    .into_any_element()
            }
        }
    }

    pub(super) fn step_table_row(&mut self, by: isize, cx: &mut Context<Self>) {
        let super::Layout::Table(table) = &self.layout else { return };
        let item_rows: Vec<(usize, String)> = table
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| match r {
                TableRow::Item { item_id, .. } => Some((i, item_id.clone())),
                TableRow::Group { .. } => None,
            })
            .collect();
        let Some(last) = item_rows.len().checked_sub(1) else { return };
        let current_pos = self.selected.as_deref().and_then(|id| item_rows.iter().position(|(_, rid)| rid == id));
        let next_pos = current_pos.map_or(0, |pos| pos.saturating_add_signed(by).min(last));
        let max_col = table.columns.len().saturating_sub(1);
        let (row_idx, next_id) = item_rows[next_pos].clone();
        self.selected = Some(next_id);
        self.selected_col = self.selected_col.min(max_col);
        self.list.scroll_to_reveal_item(row_idx);
        cx.notify();
    }

    pub(super) fn step_table_col(&mut self, by: isize, cx: &mut Context<Self>) {
        let super::Layout::Table(table) = &self.layout else { return };
        let Some(last_col) = table.columns.len().checked_sub(1) else { return };
        if self.selected.is_some() {
            self.selected_col = self.selected_col.saturating_add_signed(by).min(last_col);
            cx.notify();
        } else {
            self.step_table_row(0, cx);
        }
    }
}

/// Icon for a project view layout.
pub(super) fn layout_icon(layout: &str) -> Octicon {
    match layout {
        "BOARD_LAYOUT" => Octicon::Project,
        "ROADMAP_LAYOUT" => Octicon::ProjectRoadmap,
        _ => Octicon::Table,
    }
}
