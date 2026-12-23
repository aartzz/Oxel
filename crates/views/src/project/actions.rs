//! Editing, pickers, adding items, item menus, draft panel wiring, and refused changes.

use std::{cell::RefCell, collections::HashSet, rc::Rc};

use github::projects::{Field, Item, Value as FieldVal};
use gpui_kit::{prelude::*, *};
use store::{OutboxEntry, OutboxState};
use sync::{
    Action,
    projects::{NewValue, ProjectChange, ViewChange},
};
use ui::{
    ActiveLook, ButtonVariant, Input, InputEvent, InputState, Octicon, Palette, PopupMenu, Small, WindowExt, color,
    menu_item,
};

use super::{
    Layout, ProjectPage,
    cells::{format_date, option_colors},
    dates::{format_iso_day, parse_day, parse_user_date, today_day},
    draft::{DraftInit, DraftPanel, DraftPanelEvent},
    model::{self, Cell, ItemKind},
    ops::{
        AddTarget, field_new_value, is_pending, move_to_end, parse_add_input, parse_number_input, single_project_repo,
    },
};
use crate::{
    bits::vstack,
    hub,
    picker::{Picker, PickerEvent, PickerFooter, PickerItem, PickerVisual},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum AddSlot {
    BoardColumn { col: Option<String>, lane: Option<Option<String>> },
    Group(Option<String>),
    Bottom,
}

pub(super) struct AddState {
    pub slot: AddSlot,
    pub set: Vec<(String, NewValue)>,
    pub input: Entity<InputState>,
}

pub(super) enum CellEdit {
    Text {
        item_id: String,
        field: Field,
        original: String,
        input: Entity<InputState>,
        error: Option<&'static str>,
    },
    Picker {
        item_id: String,
        field: Field,
        picker: Entity<Picker>,
        /// `Some(width)` when anchored inside a table cell; `None` when opened from a menu.
        cell_width: Option<Pixels>,
    },
}

fn option_rgb(color_name: &str, p: &Palette) -> u32 {
    let (_, _, fg) = option_colors(color_name, p);
    let rgba: Rgba = fg.into();
    let r = (rgba.r.clamp(0.0, 1.0) * 255.0) as u32;
    let g = (rgba.g.clamp(0.0, 1.0) * 255.0) as u32;
    let b = (rgba.b.clamp(0.0, 1.0) * 255.0) as u32;
    (r << 16) | (g << 8) | b
}

fn iteration_range_label(start_date: &str, duration: u32) -> String {
    let start_label = format_date(start_date);
    if let Some(s) = parse_day(start_date) {
        let end = s + i64::from(duration.max(1)) - 1;
        let end_label = format_date(&format_iso_day(end));
        format!("{start_label} – {end_label}")
    } else {
        start_label
    }
}

fn initial_text_value(item: &Item, field: &Field) -> String {
    match model::cell(item, field) {
        Cell::Text(s) => s,
        Cell::Number(n) => model::format_number(n),
        Cell::Date(d) => d.get(0..10).unwrap_or(&d).to_string(),
        _ => String::new(),
    }
}

fn initial_picker_ids(item: &Item, field: &Field) -> Vec<String> {
    match item.value(&field.id) {
        Some(FieldVal::Choice { id, .. }) | Some(FieldVal::Iteration { id, .. }) => vec![id],
        Some(FieldVal::Choices(list)) => list.into_iter().map(|c| c.id).collect(),
        _ => Vec::new(),
    }
}

fn same_id_set(a: &[String], b: &[String]) -> bool {
    let sa: HashSet<&str> = a.iter().map(String::as_str).collect();
    let sb: HashSet<&str> = b.iter().map(String::as_str).collect();
    sa == sb
}

impl ProjectPage {
    pub(super) fn can_update(&self) -> bool {
        self.project.as_ref().is_some_and(|p| p.viewer_can_update)
    }

    pub(super) fn is_sorted(&self) -> bool {
        self.active_view().is_some_and(|v| !v.sort_by.is_empty())
    }

    pub(super) fn act(&mut self, change: ProjectChange, cx: &mut Context<Self>) {
        let Some(project) = &self.project else { return };
        let action =
            Action::Project { owner: self.owner.clone(), number: self.number, project: project.id.clone(), change };
        let _ = hub(cx).read(cx).engine.act(self.account, action);
        self.reload(None, None, cx);
    }

    pub(super) fn item_by_id(&self, item_id: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.id == item_id)
    }

    pub(super) fn item_title(&self, item_id: &str) -> String {
        self.item_by_id(item_id)
            .and_then(|i| i.content.as_ref())
            .map(|c| c.title.clone())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "item".into())
    }

    pub(super) fn project_repos(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for item in &self.items {
            if let Some(repo) = item.content.as_ref().and_then(|c| c.repository.as_ref())
                && !repo.name_with_owner.is_empty()
                && seen.insert(repo.name_with_owner.to_ascii_lowercase())
            {
                out.push(repo.name_with_owner.clone());
            }
        }
        out
    }

    pub(super) fn open_item_by_id(
        &mut self,
        item_id: &str,
        background: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if is_pending(item_id) {
            return;
        }
        if let Some(route) = self.layout.item_route(item_id) {
            let account = self.account;
            hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, background, cx));
            return;
        }
        if let Some(item) = self.item_by_id(item_id).cloned()
            && let Cell::Title { kind: ItemKind::Draft, title, .. } = model::title_cell(&item)
            && let Some(draft_id) = item.content.as_ref().map(|c| c.id.clone()).filter(|id| !id.is_empty())
        {
            self.open_draft_panel(item.id, draft_id, title, window, cx);
        }
    }

    /// Runs `then` immediately unless the open draft panel has unsaved changes, in which case it
    /// asks for confirmation first and only runs `then` if the user chooses to discard.
    pub(super) fn confirm_leave_draft(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let dirty = self.draft_panel.as_ref().is_some_and(|p| p.read(cx).has_unsaved_changes(cx));
        if !dirty {
            then(self, window, cx);
            return;
        }
        let view = cx.weak_entity();
        let next =
            Rc::new(RefCell::new(Some(Box::new(then) as Box<dyn FnOnce(&mut Self, &mut Window, &mut Context<Self>)>)));
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            let next = next.clone();
            dialog
                .title("Discard changes?")
                .description("You have unsaved edits to this draft.")
                .show_cancel(true)
                .ok_text("Discard")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    if let Some(f) = next.borrow_mut().take() {
                        let _ = view.update(cx, |this, cx| {
                            this.draft_panel = None;
                            f(this, window, cx);
                        });
                    }
                    true
                })
        });
    }

    pub(super) fn open_draft_panel(
        &mut self,
        item_id: String,
        draft_id: String,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(panel) = &self.draft_panel
            && panel.read(cx).draft_id() == draft_id
        {
            panel.focus_handle(cx).focus(window, cx);
            return;
        }
        self.confirm_leave_draft(window, cx, move |this, window, cx| {
            this.open_draft_panel_now(item_id, draft_id, title, window, cx);
        });
    }

    fn open_draft_panel_now(
        &mut self,
        item_id: String,
        draft_id: String,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let init = DraftInit {
            account: self.account,
            item_id,
            draft_id,
            initial_title: title,
            can_update: self.can_update(),
            project_repos: self.project_repos(),
        };
        let panel = cx.new(|cx| DraftPanel::new(init, window, cx));
        cx.subscribe_in(&panel, window, |this, _, event: &DraftPanelEvent, window, cx| match event {
            DraftPanelEvent::Close => {
                this.draft_panel = None;
                this.focus.clone().focus(window, cx);
                cx.notify();
            }
            DraftPanelEvent::Act(change) => {
                this.act(change.clone(), cx);
            }
        })
        .detach();
        panel.focus_handle(cx).focus(window, cx);
        self.draft_panel = Some(panel);
        cx.notify();
    }

    // Inline cell editing & field pickers

    pub(super) fn start_edit_table_cell(
        &mut self,
        item_id: String,
        col: usize,
        col_width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_update() || is_pending(&item_id) {
            return;
        }
        let Layout::Table(table) = &self.layout else { return };
        let Some(field) = table.columns.get(col).cloned() else { return };
        if field.data_type == "TITLE" {
            self.open_item_by_id(&item_id, false, window, cx);
            return;
        }
        if !field.editable() {
            return;
        }
        let Some(item) = self.item_by_id(&item_id).cloned() else { return };
        if item.kind == "REDACTED" {
            return;
        }
        match field.data_type.as_str() {
            "SINGLE_SELECT" | "MULTI_SELECT" | "ITERATION" => {
                self.open_field_picker(item_id, field, Some(px(col_width)), window, cx);
            }
            "TEXT" | "NUMBER" | "DATE" => {
                let original = initial_text_value(&item, &field);
                let placeholder = if field.data_type == "DATE" { "2026-12-31 or +7" } else { "" };
                let init_val = original.clone();
                let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(init_val));
                input.update(cx, |inp, cx| inp.focus(window, cx));
                cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        if let Some(CellEdit::Text { error, .. }) = &mut this.cell_edit
                            && error.take().is_some()
                        {
                            cx.notify();
                        }
                    }
                    InputEvent::PressEnter { .. } => {
                        this.commit_text_edit(false, window, cx);
                    }
                    InputEvent::Blur => {
                        this.commit_text_edit(false, window, cx);
                    }
                    _ => {}
                })
                .detach();
                self.cell_edit = Some(CellEdit::Text { item_id, field, original, input, error: None });
                cx.notify();
            }
            _ => {}
        }
    }

    pub(super) fn commit_text_edit(&mut self, move_right: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(CellEdit::Text { item_id, field, original, input, .. }) = &self.cell_edit else { return };
        let typed = input.read(cx).value().trim().to_string();
        let (item_id, field, original) = (item_id.clone(), field.clone(), original.clone());

        if typed.is_empty() {
            self.cell_edit = None;
            if !original.is_empty() {
                self.act(ProjectChange::Clear { item: item_id, field: field.id }, cx);
            }
            self.focus.clone().focus(window, cx);
            if move_right {
                self.step_table_col(1, window, cx);
            }
            cx.notify();
            return;
        }

        if typed == original {
            self.cell_edit = None;
            self.focus.clone().focus(window, cx);
            if move_right {
                self.step_table_col(1, window, cx);
            }
            cx.notify();
            return;
        }

        let new_value = match field.data_type.as_str() {
            "NUMBER" => match parse_number_input(&typed) {
                Some(n) => NewValue::Number(n),
                None => {
                    if let Some(CellEdit::Text { error, .. }) = &mut self.cell_edit {
                        *error = Some("Not a number");
                    }
                    cx.notify();
                    return;
                }
            },
            "DATE" => match parse_user_date(&typed, today_day()) {
                Some(iso) => NewValue::Date(iso),
                None => {
                    if let Some(CellEdit::Text { error, .. }) = &mut self.cell_edit {
                        *error = Some("Not a date");
                    }
                    cx.notify();
                    return;
                }
            },
            _ => NewValue::Text(typed),
        };

        self.cell_edit = None;
        self.act(ProjectChange::Set { item: item_id, field: field.id, value: new_value }, cx);
        self.focus.clone().focus(window, cx);
        if move_right {
            self.step_table_col(1, window, cx);
        }
        cx.notify();
    }

    pub(super) fn cancel_text_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.cell_edit.take().is_some() {
            self.focus.clone().focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn clear_selected_cell(&mut self, cx: &mut Context<Self>) {
        if !self.can_update() {
            return;
        }
        let Layout::Table(table) = &self.layout else { return };
        let Some(item_id) = self.selected.clone() else { return };
        if is_pending(&item_id) {
            return;
        }
        let Some(field) = table.columns.get(self.selected_col).cloned() else { return };
        if !field.editable() {
            return;
        }
        let Some(item) = self.item_by_id(&item_id) else { return };
        if item.kind == "REDACTED" || model::cell(item, &field).is_empty() {
            return;
        }
        self.act(ProjectChange::Clear { item: item_id, field: field.id }, cx);
    }

    pub(super) fn open_field_picker(
        &mut self,
        item_id: String,
        field: Field,
        cell_width: Option<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_update() || !field.editable() || is_pending(&item_id) {
            return;
        }
        let Some(item) = self.item_by_id(&item_id) else { return };
        if item.kind == "REDACTED" {
            return;
        }
        // From a menu it opens where the menu was asked for: at the item.
        self.picker_at = self.menu_at.take().filter(|_| cell_width.is_none());
        let Some(item) = self.item_by_id(&item_id) else { return };
        let p = cx.palette();
        let initial = initial_picker_ids(item, &field);
        let multi = field.data_type == "MULTI_SELECT";
        let items: Vec<PickerItem> = match field.data_type.as_str() {
            "SINGLE_SELECT" | "MULTI_SELECT" => field
                .options
                .iter()
                .map(|opt| PickerItem {
                    id: opt.id.clone(),
                    title: opt.name.clone(),
                    detail: opt.description.clone().filter(|d| !d.is_empty()),
                    visual: PickerVisual::Color(option_rgb(&opt.color, p)),
                })
                .collect(),
            "ITERATION" => {
                let mut active = field.iterations.clone();
                active.sort_by(|a, b| a.start_date.cmp(&b.start_date));
                let mut completed = field.completed.clone();
                completed.sort_by(|a, b| a.start_date.cmp(&b.start_date));
                active
                    .into_iter()
                    .chain(completed)
                    .map(|it| PickerItem {
                        id: it.id,
                        title: it.title,
                        detail: Some(iteration_range_label(&it.start_date, it.duration)),
                        visual: PickerVisual::Icon(Octicon::Iterations),
                    })
                    .collect()
            }
            _ => return,
        };
        let footer = (!initial.is_empty()).then(|| PickerFooter { label: "Clear".into(), icon: Some(Octicon::X) });
        let init_sel = initial.clone();
        let title = field.name.clone();
        let placeholder = format!("Filter {}", field.name.to_lowercase());
        let picker =
            cx.new(|cx| Picker::new(title, placeholder, multi, items, init_sel, window, cx).with_footer(footer));
        let fid = field.id.clone();
        let ftype = field.data_type.clone();
        let target_item = item_id.clone();
        cx.subscribe_in(&picker, window, move |this, _, event: &PickerEvent, window, cx| {
            this.cell_edit = None;
            this.focus.clone().focus(window, cx);
            match event {
                PickerEvent::Footer => {
                    this.act(ProjectChange::Clear { item: target_item.clone(), field: fid.clone() }, cx);
                }
                PickerEvent::Close(chosen) => {
                    if !same_id_set(&initial, chosen) {
                        if chosen.is_empty() {
                            this.act(ProjectChange::Clear { item: target_item.clone(), field: fid.clone() }, cx);
                        } else {
                            let val = match ftype.as_str() {
                                "SINGLE_SELECT" => chosen.first().cloned().map(NewValue::Choice),
                                "MULTI_SELECT" => Some(NewValue::Choices(chosen.clone())),
                                "ITERATION" => chosen.first().cloned().map(NewValue::Iteration),
                                _ => None,
                            };
                            if let Some(value) = val {
                                this.act(
                                    ProjectChange::Set { item: target_item.clone(), field: fid.clone(), value },
                                    cx,
                                );
                            }
                        }
                    }
                }
            }
            cx.notify();
        })
        .detach();
        self.cell_edit = Some(CellEdit::Picker { item_id, field, picker, cell_width });
        cx.notify();
    }

    // Adding items

    pub(super) fn start_add(
        &mut self,
        slot: AddSlot,
        set: Vec<(String, NewValue)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_update() {
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Title, owner/repo#123 or a link"));
        input.update(cx, |inp, cx| inp.focus(window, cx));
        cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => {
                this.submit_add(window, cx);
            }
            InputEvent::Blur => {
                let empty = this.adding.as_ref().is_some_and(|a| a.input.read(cx).value().trim().is_empty());
                if empty {
                    this.adding = None;
                    cx.notify();
                }
            }
            _ => {}
        })
        .detach();
        self.adding = Some(AddState { slot, set, input });
        cx.notify();
    }

    pub(super) fn submit_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(add) = &self.adding else { return };
        let text = add.input.read(cx).value().to_string();
        let single_repo = single_project_repo(&self.items);
        let Some(target) = parse_add_input(&text, single_repo.as_deref()) else { return };
        let set = add.set.clone();
        let input = add.input.clone();
        let change = match target {
            AddTarget::Issue { repo, number } => ProjectChange::Add { repo, item_number: number, set },
            AddTarget::Draft { title } => ProjectChange::AddDraft { title, set },
        };
        self.act(change, cx);
        // Clear and keep open for the next item via defer so we never update InputState inside its own subscriber.
        cx.defer_in(window, move |_, window, cx| {
            input.update(cx, |inp, cx| {
                inp.set_value("", window, cx);
                inp.focus(window, cx);
            });
        });
    }

    pub(super) fn cancel_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.adding.take().is_some() {
            self.focus.clone().focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn start_add_shortcut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_update() {
            return;
        }
        enum Pick {
            Ready(AddSlot, Vec<(String, NewValue)>),
            UnfoldGroup(Option<String>),
            UnfoldLane { col: Option<String>, lane: Option<String> },
        }
        let pick = match &self.layout {
            Layout::Board(board) => {
                let col_key = board.columns.first().and_then(|c| c.key.clone());
                if let Some(lanes) = &board.lanes {
                    let open = lanes.iter().find_map(|r| match r {
                        super::board::LaneRow::GroupHead { key, collapsed: false, .. } => Some(key.clone()),
                        _ => None,
                    });
                    if let Some(lane_key) = open {
                        let set = self.add_set_for_swimlane(&col_key, &lane_key);
                        Pick::Ready(AddSlot::BoardColumn { col: col_key, lane: Some(lane_key) }, set)
                    } else if let Some(first_folded) = lanes.iter().find_map(|r| match r {
                        super::board::LaneRow::GroupHead { key, collapsed: true, .. } => Some(key.clone()),
                        _ => None,
                    }) {
                        Pick::UnfoldLane { col: col_key, lane: first_folded }
                    } else {
                        let set = self.add_set_for_board_col(&col_key);
                        Pick::Ready(AddSlot::BoardColumn { col: col_key, lane: None }, set)
                    }
                } else {
                    let set = self.add_set_for_board_col(&col_key);
                    Pick::Ready(AddSlot::BoardColumn { col: col_key, lane: None }, set)
                }
            }
            Layout::Table(table) => {
                let open = table.rows.iter().find_map(|r| match r {
                    super::table::TableRow::Group { key, collapsed: false, .. } => Some(key.clone()),
                    _ => None,
                });
                if let Some(gk) = open {
                    let set = self.add_set_for_group(&gk);
                    Pick::Ready(AddSlot::Group(gk), set)
                } else if let Some(first_folded) = table.rows.iter().find_map(|r| match r {
                    super::table::TableRow::Group { key, collapsed: true, .. } => Some(key.clone()),
                    _ => None,
                }) {
                    Pick::UnfoldGroup(first_folded)
                } else {
                    Pick::Ready(AddSlot::Bottom, Vec::new())
                }
            }
            Layout::Roadmap(roadmap) => {
                let open = roadmap.rows.iter().find_map(|r| match r {
                    super::roadmap::RoadmapRow::Group { key, collapsed: false, .. } => Some(key.clone()),
                    _ => None,
                });
                if let Some(gk) = open {
                    let set = self.add_set_for_group(&gk);
                    Pick::Ready(AddSlot::Group(gk), set)
                } else if let Some(first_folded) = roadmap.rows.iter().find_map(|r| match r {
                    super::roadmap::RoadmapRow::Group { key, collapsed: true, .. } => Some(key.clone()),
                    _ => None,
                }) {
                    Pick::UnfoldGroup(first_folded)
                } else {
                    Pick::Ready(AddSlot::Bottom, Vec::new())
                }
            }
        };
        let (slot, set) = match pick {
            Pick::Ready(slot, set) => (slot, set),
            Pick::UnfoldGroup(gk) => {
                self.toggle_group(gk.clone(), cx);
                let set = self.add_set_for_group(&gk);
                (AddSlot::Group(gk), set)
            }
            Pick::UnfoldLane { col, lane } => {
                self.toggle_group(lane.clone(), cx);
                let set = self.add_set_for_swimlane(&col, &lane);
                (AddSlot::BoardColumn { col, lane: Some(lane) }, set)
            }
        };
        self.start_add(slot, set, window, cx);
    }

    pub(super) fn add_set_for_board_col(&self, col_key: &Option<String>) -> Vec<(String, NewValue)> {
        let Some(project) = self.project.as_ref() else { return Vec::new() };
        let Some(cf) = super::board::resolve_column_field(project, self.active_view()) else { return Vec::new() };
        if !cf.editable() {
            return Vec::new();
        }
        let Some(val_id) = col_key.as_deref() else { return Vec::new() };
        field_new_value(cf, val_id).map(|v| vec![(cf.id.clone(), v)]).unwrap_or_default()
    }

    pub(super) fn add_set_for_group(&self, group_key: &Option<String>) -> Vec<(String, NewValue)> {
        let Some(project) = self.project.as_ref() else { return Vec::new() };
        let Some(fid) = self.active_view().and_then(|v| v.group_by.first()) else { return Vec::new() };
        let Some(gf) = project.fields.iter().find(|f| f.id == *fid) else { return Vec::new() };
        if !gf.editable() {
            return Vec::new();
        }
        let Some(val_id) = group_key.as_deref() else { return Vec::new() };
        field_new_value(gf, val_id).map(|v| vec![(gf.id.clone(), v)]).unwrap_or_default()
    }

    pub(super) fn add_set_for_swimlane(
        &self,
        col_key: &Option<String>,
        lane_key: &Option<String>,
    ) -> Vec<(String, NewValue)> {
        let mut out = self.add_set_for_board_col(col_key);
        for (fid, val) in self.add_set_for_group(lane_key) {
            if !out.iter().any(|(existing, _)| existing == &fid) {
                out.push((fid, val));
            }
        }
        out
    }

    pub(super) fn render_add_input(&self, cx: &App) -> Option<Div> {
        let add = self.adding.as_ref()?;
        let p = cx.palette();
        let text = add.input.read(cx).value();
        let hint = match parse_add_input(&text, single_project_repo(&self.items).as_deref()) {
            Some(AddTarget::Issue { repo, number }) => Some(format!("Adds {repo}#{number}")),
            _ => None,
        };
        Some(
            vstack(4.)
                .w_full()
                .child(Input::new(&add.input).small().aria_label("Add item"))
                .children(hint.map(|h| div().px(px(4.)).text_size(px(12.)).text_color(color(p.fg_accent)).child(h))),
        )
    }

    // Item context menu (shared across table, board, roadmap)

    pub(super) fn editable_picker_fields(&self) -> Vec<Field> {
        let Some(project) = &self.project else { return Vec::new() };
        let view_fields: Vec<&Field> = match self.active_view() {
            Some(v) if !v.fields.is_empty() => {
                v.fields.iter().filter_map(|id| project.fields.iter().find(|f| f.id == *id)).collect()
            }
            _ => project.fields.iter().collect(),
        };
        view_fields
            .into_iter()
            .filter(|f| f.editable() && matches!(f.data_type.as_str(), "SINGLE_SELECT" | "ITERATION"))
            .cloned()
            .collect()
    }

    pub(super) fn build_item_menu(&self, item_id: String, mut menu: PopupMenu, view: WeakEntity<Self>) -> PopupMenu {
        if is_pending(&item_id) {
            return menu;
        }
        let Some(item) = self.item_by_id(&item_id) else { return menu };
        let redacted = item.kind == "REDACTED";
        let is_draft = matches!(model::title_cell(item), Cell::Title { kind: ItemKind::Draft, .. });
        let route = self.layout.item_route(&item_id);
        let can_update = self.can_update();
        let free_order = !self.is_sorted();

        if route.is_some() || is_draft {
            let v = view.clone();
            let id = item_id.clone();
            menu = menu.item(menu_item("Open", Octicon::LinkExternal).on_click(move |_, window, cx| {
                let _ = v.update(cx, |this, cx| this.open_item_by_id(&id, false, window, cx));
            }));
        }
        if let Some(r) = route.clone() {
            let v = view.clone();
            let id = item_id.clone();
            menu = menu.item(menu_item("Open in new tab", Octicon::TabExternal).on_click(move |_, window, cx| {
                let _ = v.update(cx, |this, cx| this.open_item_by_id(&id, true, window, cx));
            }));
            let url = r.url();
            menu = menu.item(menu_item("Copy link", Octicon::Copy).on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(url.clone()));
            }));
        }

        if can_update {
            let fields = if redacted { Vec::new() } else { self.editable_picker_fields() };
            if !fields.is_empty() {
                menu = menu.separator();
                for f in fields {
                    let v = view.clone();
                    let id = item_id.clone();
                    let label = format!("Set {}…", f.name);
                    let icon = if f.data_type == "ITERATION" { Octicon::Iterations } else { Octicon::SingleSelect };
                    menu = menu.item(menu_item(label, icon).on_click(move |_, window, cx| {
                        let field = f.clone();
                        let id = id.clone();
                        let _ = v.update(cx, |this, cx| this.open_field_picker(id, field, None, window, cx));
                    }));
                }
            }

            let order: Vec<String> = self.items.iter().map(|i| i.id.clone()).collect();
            let can_top = move_to_end(&item_id, &order, true).is_some();
            let can_bottom = move_to_end(&item_id, &order, false).is_some();
            if free_order && (can_top || can_bottom) {
                menu = menu.separator();
                let v = view.clone();
                let id = item_id.clone();
                menu = menu.item(menu_item("Move to top", Octicon::MoveToTop).disabled(!can_top).on_click(
                    move |_, _, cx| {
                        let _ = v.update(cx, |this, cx| {
                            let order: Vec<String> = this.items.iter().map(|i| i.id.clone()).collect();
                            if let Some(change) = move_to_end(&id, &order, true) {
                                this.act(change, cx);
                            }
                        });
                    },
                ));
                let v = view.clone();
                let id = item_id.clone();
                menu = menu.item(menu_item("Move to bottom", Octicon::MoveToBottom).disabled(!can_bottom).on_click(
                    move |_, _, cx| {
                        let _ = v.update(cx, |this, cx| {
                            let order: Vec<String> = this.items.iter().map(|i| i.id.clone()).collect();
                            if let Some(change) = move_to_end(&id, &order, false) {
                                this.act(change, cx);
                            }
                        });
                    },
                ));
            }

            menu = menu.separator();
            if is_draft {
                let v = view.clone();
                let id = item_id.clone();
                menu =
                    menu.item(menu_item("Convert to issue…", Octicon::IssueOpened).on_click(move |_, window, cx| {
                        let _ = v.update(cx, |this, cx| this.open_convert_for_item(&id, window, cx));
                    }));
            }
            {
                let v = view.clone();
                let id = item_id.clone();
                menu = menu.item(menu_item("Archive", Octicon::Archive).on_click(move |_, _, cx| {
                    let _ = v.update(cx, |this, cx| this.act(ProjectChange::Archive { item: id.clone() }, cx));
                }));
            }
            {
                let v = view.clone();
                let id = item_id.clone();
                menu = menu.item(menu_item("Delete from project", Octicon::Trash).danger().on_click(
                    move |_, window, cx| {
                        let _ = v.update(cx, |this, cx| this.confirm_delete_item(id.clone(), window, cx));
                    },
                ));
            }
        }
        menu
    }

    pub(super) fn open_convert_for_item(&mut self, item_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_update() || is_pending(item_id) {
            return;
        }
        self.picker_at = self.menu_at.take();
        let mut repos = self.project_repos();
        let mut seen: HashSet<String> = repos.iter().map(|r| r.to_ascii_lowercase()).collect();
        if let Some(mine) = hub(cx).read(cx).my_repos(self.account) {
            for r in mine.iter() {
                if seen.insert(r.full_name.to_ascii_lowercase()) {
                    repos.push(r.full_name.clone());
                }
            }
        }
        let items: Vec<PickerItem> = repos
            .into_iter()
            .map(|r| PickerItem { id: r.clone(), title: r, detail: None, visual: PickerVisual::Icon(Octicon::Repo) })
            .collect();
        let picker =
            cx.new(|cx| Picker::new("Convert to issue", "Choose a repository", false, items, vec![], window, cx));
        let id = item_id.to_string();
        cx.subscribe_in(&picker, window, move |this, _, event: &PickerEvent, window, cx| {
            this.cell_edit = None;
            this.focus.clone().focus(window, cx);
            if let PickerEvent::Close(chosen) = event
                && let Some(repo) = chosen.first()
            {
                this.act(ProjectChange::Convert { item: id.clone(), repo: repo.clone() }, cx);
            }
            cx.notify();
        })
        .detach();
        let dummy = Field { id: "CONVERT".into(), name: "Convert".into(), ..Default::default() };
        self.cell_edit = Some(CellEdit::Picker { item_id: item_id.into(), field: dummy, picker, cell_width: None });
        cx.notify();
    }

    pub(super) fn confirm_delete_item(&mut self, item_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.item_title(&item_id);
        let draft = self.items.iter().any(|item| item.id == item_id && item.kind == "DRAFT_ISSUE");
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            let item_id = item_id.clone();
            dialog
                .title(format!("Delete \"{title}\" from project?"))
                .description(if draft {
                    "The draft is only in this project, so it's gone for good."
                } else {
                    "This removes it from the project. The issue or pull request itself stays."
                })
                .show_cancel(true)
                .ok_text("Delete")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        this.act(ProjectChange::Delete { item: item_id.clone() }, cx);
                    });
                    true
                })
        });
    }

    // Project close / reopen

    pub(super) fn confirm_close_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.project.as_ref().map(|p| p.title.clone()).unwrap_or_default();
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .title(format!("Close \"{title}\"?"))
                .description("Closed projects can be reopened at any time.")
                .show_cancel(true)
                .ok_text("Close project")
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.act(ProjectChange::Close { closed: true }, cx));
                    true
                })
        });
    }

    // Refused outbox changes for this project

    pub(super) fn refused_changes(&self, cx: &App) -> Vec<(OutboxEntry, String)> {
        let store = &hub(cx).read(cx).store;
        let entries = store.outbox(Some(self.account)).unwrap_or_default();
        entries
            .into_iter()
            .filter(|e| e.state == OutboxState::Failed)
            .filter_map(|entry| {
                let Action::Project { owner, number, change, .. } = serde_json::from_str(&entry.action).ok()? else {
                    return None;
                };
                if !owner.eq_ignore_ascii_case(&self.owner) || number != self.number {
                    return None;
                }
                let label = match &change {
                    ProjectChange::Set { item, .. }
                    | ProjectChange::Clear { item, .. }
                    | ProjectChange::Move { item, .. }
                    | ProjectChange::EditDraft { item, .. }
                    | ProjectChange::Convert { item, .. }
                    | ProjectChange::Archive { item }
                    | ProjectChange::Delete { item } => format!("Couldn't change {}", self.item_title(item)),
                    ProjectChange::AddDraft { title, .. } => format!("Couldn't add {title}"),
                    ProjectChange::Add { repo, item_number, .. } => format!("Couldn't add {repo}#{item_number}"),
                    ProjectChange::View(ViewChange::New { name, .. }) => format!("Couldn't add the view {name}"),
                    ProjectChange::View(ViewChange::Edit { view, .. }) => {
                        let name = self.github_views.iter().find(|v| v.id == *view).map_or("", |v| v.name.as_str());
                        format!("Couldn't change the view {name}")
                    }
                    ProjectChange::View(ViewChange::Delete { name, .. }) => format!("Couldn't delete the view {name}"),
                    ProjectChange::Field(change) => super::fields::refused_label(change),
                    ProjectChange::Close { closed: true } => "Couldn't close project".into(),
                    ProjectChange::Close { closed: false } => "Couldn't reopen project".into(),
                };
                Some((entry, label))
            })
            .collect()
    }
}
