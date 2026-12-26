//! Archived items of a GitHub Project (v2): search, restore, delete, scroll paging.

use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use github::projects::{Item, ItemsAnswer, Project, ProjectAnswer};
use gpui_kit::{prelude::*, *};
use store::{Change, OutboxEntry, OutboxState};
use sync::{
    Action, Priority, Want,
    projects::{self as wants, ProjectChange},
};
use ui::{
    ActiveLook, Button, ButtonVariant, Input, InputEvent, InputState, Octicon, Scrollbar, Small, Spinner, WindowExt,
    color, octicon, time,
};

use super::{
    cells::item_icon,
    model::{self, Cell, ItemKind},
    needs_project_scope,
    ops::is_pending,
    permission_box,
};
use crate::{
    Page, Route, SettingsChanged,
    bits::{counter, grouped, heading, hstack, icon_button, leads_to, page_column, vstack},
    hub, refused,
};

const FRESH: u64 = 30;
const HEAD: f32 = 44.;

pub struct ProjectArchivePage {
    account: u64,
    owner: String,
    org: bool,
    number: u64,
    project: Option<Project>,
    query: String,
    input: Entity<InputState>,
    items: Vec<Item>,
    total: Option<u64>,
    pages: usize,
    loaded: usize,
    more: bool,
    keys: HashSet<String>,
    project_key: String,
    first_key: String,
    last_key: String,
    list: ListState,
    focus: FocusHandle,
    seen: Instant,
    stale: bool,
}

impl ProjectArchivePage {
    pub fn new(
        account: u64,
        owner: String,
        org: bool,
        number: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search archived items"));
        cx.subscribe_in(&input, window, |this, input, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } => {
                let typed = input.read(cx).value().trim().to_string();
                this.focus.clone().focus(window, cx);
                this.search(typed, cx);
            }
            InputEvent::Change if input.read(cx).value().trim().is_empty() && !this.query.is_empty() => {
                this.search(String::new(), cx);
            }
            _ => {}
        })
        .detach();

        let shared = hub(cx).clone();
        cx.subscribe(&shared, |this, _, change: &Change, cx| match change {
            Change::Page(acc, key) if *acc == this.account && this.keys.contains(key) => {
                this.reload(None, cx);
            }
            Change::Outbox(acc) if *acc == this.account => {
                this.stale = true;
                cx.notify();
            }
            _ => {}
        })
        .detach();
        cx.subscribe(&shared, |this, _, _: &SettingsChanged, cx| {
            this.list.remeasure();
            cx.notify();
        })
        .detach();

        let mut this = Self {
            account,
            owner,
            org,
            number,
            project: None,
            query: String::new(),
            input,
            items: Vec::new(),
            total: None,
            pages: 1,
            loaded: 0,
            more: false,
            keys: HashSet::new(),
            project_key: String::new(),
            first_key: String::new(),
            last_key: String::new(),
            list: ListState::new(0, ListAlignment::Top, px(600.)),
            focus: cx.focus_handle(),
            seen: Instant::now(),
            stale: false,
        };
        this.reload(Some(FRESH), cx);
        this
    }

    fn github_url(&self) -> String {
        Route::ProjectArchive { owner: self.owner.clone(), org: self.org, number: self.number }.url()
    }

    fn can_update(&self) -> bool {
        self.project.as_ref().is_some_and(|p| p.viewer_can_update)
    }

    fn search(&mut self, query: String, cx: &mut Context<Self>) {
        self.query = query;
        self.pages = 1;
        self.keys.clear();
        self.items.clear();
        self.total = None;
        self.list.reset(0);
        self.reload(Some(FRESH), cx);
    }

    fn ask(&mut self, want: Want, max_age: Option<u64>, cx: &App) {
        let new = self.keys.insert(want.key());
        if let Some(max_age) = max_age.or(new.then_some(FRESH)) {
            hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
        }
    }

    fn reload(&mut self, max_age: Option<u64>, cx: &mut Context<Self>) {
        let pwant = wants::project(&self.owner, self.number);
        self.project_key = pwant.key();
        self.ask(pwant.clone(), max_age, cx);
        if let Some(answer) = hub(cx).read(cx).saved::<ProjectAnswer>(self.account, &pwant) {
            self.project = answer.project().cloned();
        }

        let (mut items, mut seen, mut cursor) = (Vec::new(), HashSet::new(), None::<String>);
        self.loaded = 0;
        self.more = false;
        for page in 0..self.pages {
            let want = wants::archived_items(&self.owner, self.number, &self.query, cursor.as_deref());
            self.ask(want.clone(), max_age, cx);
            if page == 0 {
                self.first_key = want.key();
            }
            self.last_key = want.key();
            let Some(answer) = hub(cx).read(cx).saved::<ItemsAnswer>(self.account, &want) else { break };
            self.loaded = page + 1;
            let Some(data) = answer.items() else { break };
            if page == 0 {
                self.total = Some(data.total_count);
            }
            items.extend(data.nodes.iter().flatten().filter(|i| seen.insert(i.id.clone())).cloned());
            cursor = data.page_info.end_cursor.clone().filter(|_| data.page_info.has_next_page);
            self.more = cursor.is_some();
            if !self.more {
                break;
            }
        }
        let prev_rows = self.list.item_count();
        let same = self.items.iter().zip(&items).take_while(|(a, b)| a.id == b.id).count().min(prev_rows);
        self.items = items;
        let next_rows = self.row_count();
        self.list.splice(same..prev_rows, next_rows.saturating_sub(same));
        self.list.remeasure();
        cx.notify();
    }

    fn row_count(&self) -> usize {
        self.items.len() + usize::from(self.more)
    }

    fn maybe_load_more(&mut self, seen_index: usize, cx: &mut Context<Self>) {
        if !self.more || self.loaded < self.pages || seen_index + 5 < self.items.len() {
            return;
        }
        let state = hub(cx).read(cx).engine.page_state(self.account, &self.last_key);
        if state.loading || state.error.is_some() {
            return;
        }
        let view = cx.entity();
        cx.defer(move |cx| {
            view.update(cx, |this, cx| {
                if this.more && this.loaded == this.pages {
                    this.pages += 1;
                    this.reload(None, cx);
                }
            });
        });
    }

    fn act(&mut self, change: ProjectChange, cx: &mut Context<Self>) {
        let Some(project) = &self.project else { return };
        let action =
            Action::Project { owner: self.owner.clone(), number: self.number, project: project.id.clone(), change };
        let _ = hub(cx).read(cx).engine.act(self.account, action);
        self.reload(None, cx);
    }

    fn confirm_delete(
        &mut self,
        item_id: String,
        title: String,
        is_draft: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.weak_entity();
        let about = if is_draft {
            "The draft is only in this project, so it's gone for good."
        } else {
            "This removes it from the project. The issue or pull request itself stays."
        };
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            let item_id = item_id.clone();
            dialog
                .title(format!("Delete \"{title}\" from project?"))
                .description(about)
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

    fn refused(&self, cx: &App) -> Vec<(OutboxEntry, String)> {
        let store = &hub(cx).read(cx).store;
        store
            .outbox(Some(self.account))
            .unwrap_or_default()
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
                    ProjectChange::Unarchive { .. } => "Couldn't restore item".into(),
                    ProjectChange::Delete { .. } => "Couldn't delete item".into(),
                    _ => return None,
                };
                Some((entry, label))
            })
            .collect()
    }

    fn row(&mut self, index: usize, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        self.maybe_load_more(index, cx);
        if index == self.items.len() {
            let state = hub(cx).read(cx).engine.page_state(self.account, &self.last_key);
            let loading = self.loaded < self.pages || state.loading;
            let inner = if let Some(err) = state.error {
                hstack(8.)
                    .justify_center()
                    .child(div().text_size(px(12.)).text_color(color(p.fg_danger)).child(refused::sentence(&err)))
                    .child(
                        Button::new("retry-more-archived")
                            .small()
                            .label("Try again")
                            .on_click(cx.listener(|this, _, _, cx| this.reload(Some(0), cx))),
                    )
                    .into_any_element()
            } else if loading {
                hstack(8.)
                    .justify_center()
                    .child(Spinner::new().small())
                    .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child("Loading more…"))
                    .into_any_element()
            } else {
                Button::new("load-more-archived")
                    .small()
                    .label("Load more")
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.more && this.loaded == this.pages {
                            this.pages += 1;
                            this.reload(None, cx);
                        }
                    }))
                    .into_any_element()
            };
            return div()
                .w_full()
                .px(px(1.))
                .pb(px(1.))
                .child(div().w_full().py(px(14.)).flex().justify_center().child(inner))
                .into_any_element();
        }

        let Some(item) = self.items.get(index) else { return Empty.into_any_element() };
        let last = index + 1 == self.row_count();
        let pending = is_pending(&item.id);
        let title_cell = model::title_cell(item);
        let (kind, title, repo, number, state_str, state_reason, is_draft) = match title_cell {
            Cell::Title { kind, title, repo, number, state, state_reason, is_draft } => {
                (kind, title, repo, number, state, state_reason, is_draft)
            }
            _ => (ItemKind::Redacted, "You can't see this item".into(), None, None, None, None, false),
        };
        let (icon, tint) = item_icon(kind, state_str.as_deref(), state_reason.as_deref(), is_draft, p);
        let route = match (kind, repo.clone(), number) {
            (ItemKind::Issue, Some(r), Some(n)) => Some(Route::Issue { repo: r, number: n }),
            (ItemKind::PullRequest, Some(r), Some(n)) => Some(Route::pull(r, n)),
            _ => None,
        };
        let kind_label = match kind {
            ItemKind::Issue => "Issue",
            ItemKind::PullRequest => "Pull request",
            ItemKind::Draft => "Draft",
            ItemKind::Redacted => "Redacted",
        };
        let ago = time::ago(&item.updated_at, now);
        let mut parts = vec![kind_label.to_string()];
        if let Some(r) = &repo {
            match number {
                Some(n) => parts.push(format!("{r}#{n}")),
                None => parts.push(r.clone()),
            }
        }
        if !ago.is_empty() {
            parts.push(format!("updated {ago}"));
        }
        let meta = parts.join(" · ");

        let title_el: AnyElement = match route {
            Some(r) => leads_to(
                div()
                    .id(("arch-open", index))
                    .min_w_0()
                    .truncate()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .hover(|s| s.text_color(color(p.fg_accent)))
                    .child(title.clone()),
                self.account,
                r,
            )
            .into_any_element(),
            None => div()
                .min_w_0()
                .truncate()
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.clone())
                .into_any_element(),
        };

        let item_id = item.id.clone();
        let del_id = item.id.clone();
        let del_title = title.clone();
        let draft = kind == ItemKind::Draft;
        let actions = (self.can_update() && !pending).then(|| {
            hstack(6.)
                .flex_none()
                .child(Button::new(("arch-restore", index)).small().label("Restore").on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.act(ProjectChange::Unarchive { item: item_id.clone() }, cx);
                    },
                )))
                .child(icon_button(("arch-delete", index), Octicon::Trash, "Delete from project", p).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.confirm_delete(del_id.clone(), del_title.clone(), draft, window, cx);
                    }),
                ))
        });

        let row = hstack(12.)
            .id(("arch-row", index))
            .role(Role::ListItem)
            .aria_label(title)
            .w_full()
            .px(px(16.))
            .py(px(12.))
            .when(!last, |d| d.border_b_1().border_color(color(p.border_muted)))
            .when(pending, |d| d.opacity(0.6))
            .child(div().flex_none().child(octicon(icon, tint)))
            .child(
                vstack(2.)
                    .flex_1()
                    .min_w_0()
                    .child(title_el)
                    .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).truncate().child(meta)),
            )
            .children(actions);

        div().w_full().px(px(1.)).when(last, |d| d.pb(px(1.))).child(row).into_any_element()
    }

    fn frame(&self, line: Hsla) -> impl IntoElement + use<> {
        let (list, last) = (self.list.clone(), self.row_count().saturating_sub(1));
        let draw = move |mut bounds: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
            if list.max_offset_for_scrollbar().y <= px(0.)
                && let Some(row) = list.bounds_for_item(last)
            {
                bounds.size.height = (row.bottom() - bounds.top()).min(bounds.size.height);
            }
            let round = Corners { bottom_left: px(6.), bottom_right: px(6.), ..Default::default() };
            let sides = Edges { top: px(0.), left: px(1.), right: px(1.), bottom: px(1.) };
            window.paint_quad(quad(bounds, round, transparent_black(), sides, line, BorderStyle::Solid));
        };
        canvas(|_, _, _| (), draw).absolute().inset_0()
    }

    fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = cx.palette();
        if !self.items.is_empty() {
            let (now, view) = (time::now(), cx.entity());
            let rows = list(self.list.clone(), move |i, _, cx| view.update(cx, |this, cx| this.row(i, now, cx)));
            return div()
                .id("archived-items")
                .role(Role::List)
                .aria_label("Archived items")
                .relative()
                .flex_1()
                .min_h_0()
                .rounded_b(px(6.))
                .overflow_hidden()
                .child(rows.size_full())
                .child(self.frame(color(p.border_default)))
                .child(Scrollbar::vertical(&self.list))
                .into_any_element();
        }
        let state = hub(cx).read(cx).engine.page_state(self.account, &self.first_key);
        let inner = if needs_project_scope(self.account, &state, cx) {
            permission_box(self.github_url(), cx)
        } else if let Some(error) = state.error {
            let again = Button::new("arch-try-again").small().label("Try again");
            vstack(10.)
                .items_center()
                .child(refused::failed(self.account, &error, Octicon::Alert, cx))
                .child(again.on_click(cx.listener(|this, _, _, cx| this.reload(Some(0), cx))))
                .into_any_element()
        } else if self.loaded == 0 || state.loading {
            Spinner::new().into_any_element()
        } else if !self.query.trim().is_empty() {
            vstack(4.)
                .items_center()
                .child(heading("No matching archived items"))
                .child(div().text_color(color(p.fg_muted)).child("Try a different search."))
                .into_any_element()
        } else {
            vstack(4.)
                .items_center()
                .child(octicon(Octicon::Archive, p.fg_muted).size(px(24.)))
                .child(heading("No archived items"))
                .into_any_element()
        };
        div()
            .flex_none()
            .min_h(px(240.))
            .py(px(32.))
            .px(px(24.))
            .flex()
            .items_center()
            .justify_center()
            .border_x_1()
            .border_b_1()
            .border_color(color(p.border_default))
            .rounded_b(px(6.))
            .child(inner)
            .into_any_element()
    }
}

impl Focusable for ProjectArchivePage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for ProjectArchivePage {
    fn route(&self) -> Option<Route> {
        Some(Route::ProjectArchive { owner: self.owner.clone(), org: self.org, number: self.number })
    }

    fn title(&self, _: &App) -> SharedString {
        match &self.project {
            Some(p) if !p.title.is_empty() => format!("Archive · {}", p.title).into(),
            _ => format!("Archive · {}/#{}", self.owner, self.number).into(),
        }
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Archive, cx.palette().fg_muted)
    }
}

impl Render for ProjectArchivePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let away = self.seen.elapsed() > Duration::from_secs(FRESH);
        self.seen = Instant::now();
        if std::mem::take(&mut self.stale) || away {
            cx.defer_in(window, |this, _, cx| this.reload(Some(FRESH), cx));
        }
        let p = cx.palette();
        let back = Route::Project { owner: self.owner.clone(), org: self.org, number: self.number, view: None };
        let project_title =
            self.project.as_ref().map_or_else(|| format!("{}/#{}", self.owner, self.number), |pr| pr.title.clone());
        let refused_strip = refused::banners(&self.refused(cx), cx);

        let box_head = hstack(8.)
            .flex_none()
            .h(px(HEAD))
            .px(px(16.))
            .bg(color(p.bg_muted))
            .border_1()
            .border_color(color(p.border_default))
            .rounded_t(px(6.))
            .child(octicon(Octicon::Archive, p.fg_muted))
            .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child("Archived items"))
            .children(self.total.map(|n| counter(grouped(n), p)));

        let top = vstack(12.)
            .flex_none()
            .pt(px(24.))
            .child(
                hstack(8.).child(leads_to(
                    hstack(4.)
                        .id("archive-back")
                        .text_size(px(13.))
                        .text_color(color(p.fg_muted))
                        .hover(|s| s.text_color(color(p.fg_accent)))
                        .child(octicon(Octicon::ArrowLeft, p.fg_muted).size(px(14.)))
                        .child(project_title),
                    self.account,
                    back,
                )),
            )
            .child(heading("Archived items"))
            .children(refused_strip)
            .child(
                Input::new(&self.input)
                    .cleanable(true)
                    .aria_label("Search archived items")
                    .suffix(octicon(Octicon::Search, p.fg_muted)),
            )
            .child(box_head);

        div()
            .id("project-archive-page")
            .key_context("ProjectArchive")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_default))
            .child(page_column(window).flex_none().flex().flex_col().child(top))
            .child(page_column(window).flex_1().min_h_0().pb(px(24.)).flex().flex_col().child(self.body(cx)))
    }
}
