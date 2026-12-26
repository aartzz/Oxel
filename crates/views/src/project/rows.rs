//! Dragging in the table: rows to another place or group, and columns to another width.

use gpui_kit::{prelude::*, *};
use ui::{ActiveLook, color};

use super::{
    Layout, ProjectPage,
    model::Cell,
    ops::{self, DropSpec, is_pending},
    table::{ROW_HEIGHT, TableData, TableRow},
};
use crate::bits::hstack;

const NARROWEST: f32 = 80.;
const WIDEST: f32 = 1200.;

#[derive(Clone)]
pub(super) struct DraggedRow {
    pub item_id: String,
    pub group: Option<String>,
    pub title: String,
}

impl Render for DraggedRow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        hstack(8.)
            .w(px(420.))
            .h(px(ROW_HEIGHT))
            .px(px(12.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_accent_emphasis))
            .bg(color(p.bg_default))
            // It's drawn outside of the page, so nothing gives it the text's color.
            .text_color(color(p.fg_default))
            .opacity(0.9)
            .shadow_md()
            .child(div().min_w_0().truncate().child(self.title.clone()))
    }
}

/// Where a row was dropped: in which group, among which items, and before which of them.
#[derive(Debug, PartialEq)]
pub(super) struct RowPlace {
    pub group: Option<String>,
    pub items: Vec<String>,
    pub at: usize,
}

impl TableData {
    fn group_of(&self, index: usize) -> Option<(usize, Option<String>)> {
        self.rows.get(..=index)?.iter().enumerate().rev().find_map(|(i, row)| match row {
            TableRow::Group { key, .. } => Some((i, key.clone())),
            _ => None,
        })
    }

    /// The place at a row, or below it with `after`.
    pub(super) fn place(&self, index: usize, after: bool) -> RowPlace {
        let group = self.group_of(index);
        let first = group.as_ref().map_or(0, |(head, _)| head + 1);
        let (mut items, mut at) = (vec![], 0);
        for (i, row) in self.rows.iter().enumerate().skip(first) {
            let TableRow::Item { item_id, .. } = row else { break };
            items.push(item_id.clone());
            if i < index || i == index && after {
                at = items.len();
            }
        }
        RowPlace { group: group.and_then(|(_, key)| key), items, at }
    }
}

impl ProjectPage {
    fn group_field(&self) -> Option<&github::projects::Field> {
        let id = self.active_view()?.group_by.first()?;
        self.project.as_ref()?.fields.iter().find(|f| f.id == *id)
    }

    /// What a row takes along when it's dragged. A sorted table has no order to change, only groups.
    pub(super) fn row_drag(&self, index: usize, _: &App) -> Option<DraggedRow> {
        let Layout::Table(table) = &self.layout else { return None };
        let TableRow::Item { item_id, cells, .. } = table.rows.get(index)? else { return None };
        let regroup = self.group_field().is_some_and(|f| self.can_set(item_id, f));
        if !self.can_update() || is_pending(item_id) || self.is_sorted() && !regroup {
            return None;
        }
        let title = cells.iter().find_map(|c| match c {
            Cell::Title { title, .. } => Some(title.clone()),
            _ => None,
        });
        let group = table.group_of(index).and_then(|(_, key)| key);
        Some(DraggedRow { item_id: item_id.clone(), group, title: title.unwrap_or_default() })
    }

    /// Lets rows be dropped on this one, with a line where they'd land.
    pub(super) fn row_drop(&self, index: usize, row: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = cx.palette();
        let line = self.row_target.filter(|(at, _)| *at == index).map(|(_, after)| {
            let line = div().absolute().left_0().right_0().h(px(2.)).bg(color(p.border_accent_emphasis));
            if after { line.bottom_0() } else { line.top_0() }
        });
        let item = matches!(&self.layout, Layout::Table(t) if matches!(t.rows.get(index), Some(TableRow::Item { .. })));
        let head =
            matches!(&self.layout, Layout::Table(t) if matches!(t.rows.get(index), Some(TableRow::Group { .. })));
        row.relative()
            .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<DraggedRow>, _, cx| {
                if !e.bounds.contains(&e.event.position) {
                    return;
                }
                let after = head || item && e.event.position.y >= e.bounds.center().y;
                let next = this.can_drop_row(e.drag(cx), index, after).then_some((index, after));
                if this.row_target != next {
                    this.row_target = next;
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(move |this, dragged: &DraggedRow, _, cx| this.drop_row(dragged, cx)))
            .children(line)
    }

    fn can_drop_row(&self, dragged: &DraggedRow, index: usize, after: bool) -> bool {
        let Layout::Table(table) = &self.layout else { return false };
        let place = table.place(index, after);
        let same = place.group == dragged.group;
        if same { !self.is_sorted() } else { self.group_field().is_some_and(|f| self.can_set(&dragged.item_id, f)) }
    }

    fn drop_row(&mut self, dragged: &DraggedRow, cx: &mut Context<Self>) {
        let target = self.row_target.take();
        self.end_drag();
        cx.notify();
        let (Some((index, after)), Layout::Table(table)) = (target, &self.layout) else { return };
        let place = table.place(index, after);
        let order: Vec<String> = self.items.iter().map(|i| i.id.clone()).collect();
        let changes = ops::drop_changes(&DropSpec {
            item_id: &dragged.item_id,
            project_order: &order,
            col_field: self.group_field(),
            from_col: &dragged.group,
            to_col: &place.group,
            lane_field: None,
            from_lane: &None,
            to_lane: &None,
            target_col_items: &place.items,
            drop_index: place.at,
            sorted: self.is_sorted(),
        });
        for change in changes {
            self.act(change, cx);
        }
    }

    pub(super) fn pull_column(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some((field, from, width)) = &self.col_drag else { return };
        if e.pressed_button.is_none() {
            self.drop_column(cx);
            return;
        }
        let wide = (width + f32::from(e.position.x - *from)).clamp(NARROWEST, WIDEST).round();
        if let Layout::Table(table) = &mut self.layout {
            table.widths.insert(field.clone(), wide);
            cx.notify();
        }
    }

    pub(super) fn drop_column(&mut self, cx: &mut Context<Self>) {
        let Some((field, _, before)) = self.col_drag.take() else { return };
        let Layout::Table(table) = &self.layout else { return };
        let Some(&wide) = table.widths.get(&field).filter(|w| **w != before) else { return };
        let Some(view) = self.active_view().map(|v| v.id.clone()) else { return };
        let set = |mine: &mut super::LocalView| {
            mine.widths.insert(field, wide);
        };
        self.change_local(&view, set, cx);
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn group(key: &str) -> TableRow {
        let (key, name) = (Some(key.to_string()), key.to_string());
        TableRow::Group { key, name, color: None, count: 0, sums: vec![], collapsed: false, item_ids: vec![] }
    }

    fn item(id: &str) -> TableRow {
        TableRow::Item { item_id: id.into(), row_num: 1, cells: vec![], route: None, is_draft: false }
    }

    #[test]
    fn rows_land_in_the_group_they_are_dropped_on() {
        let add = || TableRow::AddItem { group_key: None };
        let table =
            TableData { rows: vec![group("X"), item("A"), item("B"), add(), group("Y"), add()], ..Default::default() };
        let place = |index, after| table.place(index, after);
        let at = |group: &str, items: &[&str], at| RowPlace {
            group: Some(group.into()),
            items: items.iter().map(|i| i.to_string()).collect(),
            at,
        };
        assert_eq!(place(0, true), at("X", &["A", "B"], 0));
        assert_eq!(place(1, false), at("X", &["A", "B"], 0));
        assert_eq!(place(1, true), at("X", &["A", "B"], 1));
        assert_eq!(place(3, false), at("X", &["A", "B"], 2));
        assert_eq!(place(5, false), at("Y", &[], 0), "an empty group takes one too");

        let plain = TableData { rows: vec![item("A"), item("B"), add()], ..Default::default() };
        assert_eq!(plain.place(2, false), RowPlace { group: None, items: vec!["A".into(), "B".into()], at: 2 });
    }
}
