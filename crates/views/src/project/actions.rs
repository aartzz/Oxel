//! Editing, pickers, adding items, item menus, draft panel wiring, and refused changes.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

use github::projects::{Field, Item};
use gpui_kit::{prelude::*, *};
use store::{OutboxEntry, OutboxState};
use sync::{
    Action, Edit,
    issue_links::LinkChange,
    projects::{NewValue, ProjectChange, ViewChange},
};
use ui::{ActiveLook, ButtonVariant, Input, InputEvent, InputState, Octicon, Small, WindowExt, color};

use super::{
    Layout, ProjectPage,
    draft::{DraftInit, DraftPanel, DraftPanelEvent},
    edit::{chosen_change, chosen_ids, field_choices, parse_typed, typed_text},
    model::{self, Cell, ItemKind},
    ops::{AddTarget, field_new_value, is_pending, parse_add_input, single_project_repo},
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

impl ProjectPage {
    pub(super) fn can_update(&self) -> bool {
        self.project.as_ref().is_some_and(|p| p.viewer_can_update)
    }

    pub(super) fn is_sorted(&self) -> bool {
        self.active_view().is_some_and(|v| !v.sort_by.is_empty())
    }

    /// Whether this item can get a value in `field`, which for a field of the issues depends on the issue.
    pub(super) fn can_set(&self, item: &str, field: &Field) -> bool {
        self.can_update() && !is_pending(item) && self.item_by_id(item).is_some_and(|item| item.takes(field))
    }

    pub(super) fn act(&mut self, change: ProjectChange, cx: &mut Context<Self>) {
        let Some(project) = &self.project else { return };
        let action = self.on_issue(&change).unwrap_or_else(|| Action::Project {
            owner: self.owner.clone(),
            number: self.number,
            project: project.id.clone(),
            change,
        });
        let _ = hub(cx).read(cx).engine.act(self.account, action);
        self.reload(None, None, cx);
    }

    /// The same change made on the issue, if the field is one of the issues'. A project can't write those.
    fn on_issue(&self, change: &ProjectChange) -> Option<Action> {
        let (item, field, value) = match change {
            ProjectChange::Set { item, field, value } => (item, field, Some(value.clone())),
            ProjectChange::Clear { item, field } => (item, field, None),
            _ => return None,
        };
        let field = self.project.as_ref()?.fields.iter().find(|f| f.id == *field)?.issue_field.clone()?;
        let content = self.item_by_id(item)?.content.as_ref()?;
        let (repo, number) = (content.repository.as_ref()?.name_with_owner.clone(), content.number?);
        Some(Action::Edit { repo, number, edit: Edit::Link(LinkChange::Field { id: field, value }) })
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
        // The project's linked repositories come first.
        if let Some(project) = &self.project {
            for repo in project.repositories.iter() {
                if !repo.name_with_owner.is_empty() && seen.insert(repo.name_with_owner.to_ascii_lowercase()) {
                    out.push(repo.name_with_owner.clone());
                }
            }
        }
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

    pub(super) fn open_archive(&self, cx: &mut Context<Self>) {
        let route = crate::Route::ProjectArchive { owner: self.owner.clone(), org: self.org, number: self.number };
        let account = self.account;
        hub(cx).clone().update(cx, |hub, cx| hub.open(account, route, false, cx));
    }

    pub(super) fn toggle_status_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.status_panel.is_some() {
            self.confirm_leave_draft(window, cx, |this, window, cx| {
                this.status_panel = None;
                this.focus.clone().focus(window, cx);
                cx.notify();
            });
            return;
        }
        self.confirm_leave_draft(window, cx, |this, window, cx| {
            this.draft_panel = None;
            let default_repo = this.project_repos().into_iter().next().unwrap_or_default();
            let panel = cx.new(|cx| {
                super::status::StatusPanel::new(
                    this.account,
                    this.owner.clone(),
                    this.number,
                    this.can_update(),
                    default_repo,
                    window,
                    cx,
                )
            });
            cx.subscribe_in(
                &panel,
                window,
                |this, _, event: &super::status::StatusPanelEvent, window, cx| match event {
                    super::status::StatusPanelEvent::Close => {
                        this.status_panel = None;
                        this.focus.clone().focus(window, cx);
                        cx.notify();
                    }
                    super::status::StatusPanelEvent::Act(change) => {
                        this.act(change.clone(), cx);
                    }
                },
            )
            .detach();
            panel.focus_handle(cx).focus(window, cx);
            this.status_panel = Some(panel);
            cx.notify();
        });
    }

    /// Asks with the count before archiving every loaded item in a column or group, noting when not
    /// all items of the project are loaded. Sends each item as its own outbox entry so one refusal
    /// doesn't stop the rest.
    pub(super) fn confirm_archive_all(
        &mut self,
        group_name: String,
        item_ids: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_update() {
            return;
        }
        let ids: Vec<String> = item_ids.into_iter().filter(|id| !is_pending(id)).collect();
        if ids.is_empty() {
            return;
        }
        let count = ids.len();
        let noun = if count == 1 { "item" } else { "items" };
        let mut about = String::from("Archived items can be restored from the project's archive page.");
        if self.not_all_loaded() {
            about
                .push_str(" Not all items in this project are loaded, so only the loaded items here will be archived.");
        }
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            let ids = ids.clone();
            dialog
                .title(format!("Archive {count} {noun} in \"{group_name}\"?"))
                .description(about.clone())
                .show_cancel(true)
                .ok_text(format!("Archive {count} {noun}"))
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        for item in ids.clone() {
                            this.act(ProjectChange::Archive { item }, cx);
                        }
                    });
                    true
                })
        });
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
        let dirty = self.draft_panel.as_ref().is_some_and(|p| p.read(cx).has_unsaved_changes(cx))
            || self.status_panel.as_ref().is_some_and(|p| p.read(cx).has_unsaved_changes(cx));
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
                            this.status_panel = None;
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
        self.status_panel = None;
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
        if !self.can_set(&item_id, &field) {
            return;
        }
        let Some(item) = self.item_by_id(&item_id).cloned() else { return };
        match field.data_type.as_str() {
            "SINGLE_SELECT" | "MULTI_SELECT" | "ITERATION" => {
                self.open_field_picker(item_id, field, Some(px(col_width)), window, cx);
            }
            "TEXT" | "NUMBER" | "DATE" => {
                let original = typed_text(item.value(&field.id));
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

        let new_value = match parse_typed(&field, &typed) {
            Ok(value) => value,
            Err(why) => {
                if let Some(CellEdit::Text { error, .. }) = &mut self.cell_edit {
                    *error = Some(why);
                }
                cx.notify();
                return;
            }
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
        if !self.can_set(&item_id, &field) {
            return;
        }
        let Some(item) = self.item_by_id(&item_id) else { return };
        if model::cell(item, &field).is_empty() {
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
        if !self.can_set(&item_id, &field) {
            return;
        }
        // From a menu it opens where the menu was asked for: at the item.
        self.picker_at =
            if cell_width.is_none() { self.menu_at.take().or_else(|| Some(window.mouse_position())) } else { None };
        let Some(item) = self.item_by_id(&item_id) else { return };
        let p = cx.palette();
        let initial = chosen_ids(item.value(&field.id));
        let multi = field.data_type == "MULTI_SELECT";
        let items = field_choices(&field, p);
        if items.is_empty() {
            return;
        }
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
                    if let Some(change) = chosen_change(&target_item, &fid, &ftype, &initial, chosen) {
                        this.act(change, cx);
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
        let fields = self.project.iter().flat_map(|p| &p.fields);
        let behind: HashMap<_, _> = fields.filter_map(|f| Some((f.id.clone(), f.issue_field.clone()?))).collect();
        let (on_issue, set): (Vec<_>, Vec<_>) = add.set.clone().into_iter().partition(|(f, _)| behind.contains_key(f));
        let input = add.input.clone();
        match target {
            AddTarget::Issue { repo, number } => {
                self.act(ProjectChange::Add { repo: repo.clone(), item_number: number, set }, cx);
                for (field, value) in on_issue {
                    let change = LinkChange::Field { id: behind[&field].clone(), value: Some(value) };
                    let action = Action::Edit { repo: repo.clone(), number, edit: Edit::Link(change) };
                    let _ = hub(cx).read(cx).engine.act(self.account, action);
                }
                self.reload(None, None, cx);
            }
            // A draft has no fields of an issue.
            AddTarget::Draft { title } => self.act(ProjectChange::AddDraft { title, set }, cx),
        }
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

    pub(super) fn editable_picker_fields(&self, item: &Item) -> Vec<Field> {
        let Some(project) = &self.project else { return Vec::new() };
        let view_fields: Vec<&Field> = match self.active_view() {
            Some(v) if !v.fields.is_empty() => {
                v.fields.iter().filter_map(|id| project.fields.iter().find(|f| f.id == *id)).collect()
            }
            _ => project.fields.iter().collect(),
        };
        view_fields
            .into_iter()
            .filter(|f| item.takes(f) && matches!(f.data_type.as_str(), "SINGLE_SELECT" | "ITERATION"))
            .cloned()
            .collect()
    }

    pub(super) fn open_convert_for_item(&mut self, item_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_update() || is_pending(item_id) {
            return;
        }
        self.picker_at = self.menu_at.take().or_else(|| Some(window.mouse_position()));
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

    // Refused outbox changes for this project

    pub(super) fn refused_changes(&self, cx: &App) -> Vec<(OutboxEntry, String)> {
        let store = &hub(cx).read(cx).store;
        let entries = store.outbox(Some(self.account)).unwrap_or_default();
        entries
            .into_iter()
            .filter(|e| e.state == OutboxState::Failed)
            .filter_map(|entry| {
                let (owner, number, change) = match serde_json::from_str(&entry.action).ok()? {
                    Action::Project { owner, number, change, .. } => (owner, number, change),
                    Action::Edit { repo, number, edit: Edit::Link(LinkChange::Field { id, .. }) } => {
                        let field = self.project.as_ref()?.fields.iter().find(|f| f.issue_field == Some(id.clone()))?;
                        let here = self.items.iter().filter_map(|item| item.content.as_ref()).any(|c| {
                            c.number == Some(number) && c.repository.as_ref().is_some_and(|r| r.name_with_owner == repo)
                        });
                        return here.then(|| (entry, format!("Couldn't change {} of {repo}#{number}", field.name)));
                    }
                    _ => return None,
                };
                if !owner.eq_ignore_ascii_case(&self.owner) || number != self.number {
                    return None;
                }
                let label = match &change {
                    ProjectChange::SetAdded { field, .. } => {
                        let name = self
                            .project
                            .as_ref()
                            .and_then(|p| p.fields.iter().find(|f| f.id == *field))
                            .map_or("field", |f| f.name.as_str());
                        format!("Added, but GitHub refused {name}")
                    }
                    ProjectChange::Set { item, .. }
                    | ProjectChange::Clear { item, .. }
                    | ProjectChange::Move { item, .. }
                    | ProjectChange::EditDraft { item, .. }
                    | ProjectChange::Convert { item, .. }
                    | ProjectChange::Archive { item }
                    | ProjectChange::Unarchive { item }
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
                    ProjectChange::Settings(_) => "Couldn’t change project settings".into(),
                    ProjectChange::Status(change) => super::status::refused_label(change),
                    ProjectChange::Close { closed: true } => "Couldn't close project".into(),
                    ProjectChange::Close { closed: false } => "Couldn't reopen project".into(),
                };
                Some((entry, label))
            })
            .collect()
    }
}
