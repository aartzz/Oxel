//! Open and closed milestones, and the work in one milestone.

#[cfg(test)]
mod checks;
mod form;
pub(crate) mod picker;

use crate::{
    Page, RepoList, Route,
    bits::{heading, hstack, leads_to, list_box, page_column, page_room, vstack},
    code::state_box,
    content::{Draw, Fold},
    hub, refused,
};
use github::{labels::LabelsAnswer, models::Milestone};
use gpui_kit::{prelude::*, *};
use std::{cmp::Reverse, collections::HashSet, rc::Rc};
use store::{Change, OutboxEntry, OutboxState};
use sync::{
    Action, Priority, Want, editing,
    labels::{self, MilestoneChange},
};
use ui::{
    ActiveLook, Button, ButtonVariant, ButtonVariants, DropdownMenu, Input, InputState, Octicon, PopupMenuItem,
    WindowExt, color, octicon, time,
};

gpui_kit::actions!(milestones_page, [Refresh]);
pub(crate) fn keys() -> Vec<crate::keys::Key> {
    use crate::keys::key;
    vec![key("cmd-r", Refresh, Some("Milestones"), "Refresh", "Milestones")]
}

const SORTS: [&str; 6] =
    ["Recently updated", "Furthest due date", "Closest due date", "Least complete", "Most complete", "Alphabetically"];

pub struct MilestonesPage {
    account: u64,
    repo: String,
    closed: bool,
    number: Option<u64>,
    focus: FocusHandle,
    wants: Vec<Want>,
    write: bool,
    rows: Vec<Milestone>,
    shown: Vec<usize>,
    sort: usize,
    form: Option<form::Form>,
    failed: Vec<(OutboxEntry, String)>,
    one: Option<Milestone>,
    issues: Option<(String, Entity<RepoList>)>,
    folds: HashSet<Fold>,
}

fn progress(m: &Milestone) -> f64 {
    m.closed_issues as f64 / (m.closed_issues + m.open_issues).max(1) as f64
}

fn can_write(account: u64, repo: &str, cx: &App) -> bool {
    hub(cx)
        .read(cx)
        .saved::<LabelsAnswer>(account, &labels::page(repo, None))
        .is_some_and(|a| a.repository.as_ref().is_some_and(|r| r.can_write()))
}

impl MilestonesPage {
    pub fn new(account: u64, repo: String, closed: bool, number: Option<u64>, cx: &mut Context<Self>) -> Self {
        let mut wants = vec![editing::milestones(&repo), labels::closed_milestones(&repo), labels::page(&repo, None)];
        if let Some(n) = number {
            wants.push(labels::milestone(&repo, n))
        }
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| match change {
            Change::Page(a, key) if *a == this.account && this.wants.iter().any(|w| w.key() == *key) => this.reload(cx),
            Change::Outbox(a) if *a == this.account => this.reload(cx),
            Change::Image(_) if this.number.is_some() => cx.notify(),
            _ => {}
        })
        .detach();
        let mut this = Self {
            account,
            repo,
            closed,
            number,
            focus: cx.focus_handle(),
            wants,
            write: false,
            rows: vec![],
            shown: vec![],
            sort: 2,
            form: None,
            failed: vec![],
            one: None,
            issues: None,
            folds: HashSet::new(),
        };
        this.refresh(15, cx);
        this
    }

    fn refresh(&mut self, age: u64, cx: &mut Context<Self>) {
        for want in &self.wants {
            hub(cx).read(cx).engine.want(self.account, want.clone(), Priority::Now, age)
        }
        self.reload(cx);
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let h = hub(cx).read(cx);
        self.write = can_write(self.account, &self.repo, cx);
        self.rows = self.wants[..2]
            .iter()
            .flat_map(|w| h.store.list::<Milestone>(self.account, &w.key()).ok().flatten().unwrap_or_default())
            .collect();
        if let Some(n) = self.number {
            self.one = h.saved::<Milestone>(self.account, &labels::milestone(&self.repo, n)).as_deref().cloned();
            let text = self.one.as_ref().and_then(|m| m.description.clone()).unwrap_or_default();
            let markdown = Want::Markdown { repo: self.repo.clone(), text: text.clone() };
            if !text.is_empty() && !self.wants.contains(&markdown) {
                self.wants.truncate(4);
                h.engine.want(self.account, markdown.clone(), Priority::Now, 86400);
                self.wants.push(markdown);
            }
        }
        self.failed = h
            .store
            .outbox(Some(self.account))
            .unwrap_or_default()
            .into_iter()
            .filter(|e| {
                e.state == OutboxState::Failed
                    && matches!(serde_json::from_str(&e.action), Ok(Action::Milestone { repo, .. }) if repo == self.repo)
            })
            .map(|e| (e, "GitHub refused this milestone change".into()))
            .collect();
        self.filter(cx);
    }

    fn filter(&mut self, cx: &mut Context<Self>) {
        let rows = &self.rows;
        self.shown = (0..rows.len()).filter(|&i| rows[i].is_open() != self.closed).collect();
        self.shown.sort_by_cached_key(|&i| rows[i].title.to_lowercase());
        match self.sort {
            0 => self.shown.sort_by_key(|&i| Reverse(&rows[i].updated_at)),
            1 => self.shown.sort_by_key(|&i| Reverse(&rows[i].due_on)),
            2 => self.shown.sort_by_key(|&i| (rows[i].due_on.is_none(), &rows[i].due_on)),
            3 | 4 => self.shown.sort_by(|&a, &b| {
                let order = progress(&rows[a]).total_cmp(&progress(&rows[b]));
                if self.sort == 3 { order } else { order.reverse() }
            }),
            _ => {}
        }
        cx.notify();
    }

    fn queue(&self, change: MilestoneChange, cx: &App) -> bool {
        self.write
            && hub(cx).read(cx).engine.act(self.account, Action::Milestone { repo: self.repo.clone(), change }).is_ok()
    }

    fn delete(&self, m: &Milestone, window: &mut Window, cx: &mut Context<Self>) {
        let (name, number, closed) = (m.title.clone(), m.number, !m.is_open());
        let n = m.open_issues + m.closed_issues;
        let text = match n {
            0 => "This can't be undone.".into(),
            1 => "Its issue or pull request stays, without a milestone. This can't be undone.".into(),
            _ => format!("Its {n} issues and pull requests stay, without a milestone. This can't be undone."),
        };
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .title(format!("Delete the milestone \"{name}\"?"))
                .description(text.clone())
                .show_cancel(true)
                .ok_text("Delete milestone")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if this.queue(MilestoneChange::Delete { number }, cx) && this.number.is_some() {
                            let route = Route::Milestones { repo: this.repo.clone(), closed };
                            hub(cx).clone().update(cx, |h, cx| h.open_as(crate::How::Replace, this.account, route, cx));
                        }
                    });
                    true
                })
        });
    }

    fn header(&self, cx: &mut Context<Self>) -> Div {
        let (sort, view) = (self.sort, cx.weak_entity());
        let switch = |closed: bool, label: &'static str, icon| {
            let count = self.rows.iter().filter(|m| m.is_open() != closed).count();
            let route = Route::Milestones { repo: self.repo.clone(), closed };
            let p = cx.palette();
            let tint = if self.closed == closed { p.fg_default } else { p.fg_muted };
            leads_to(
                hstack(6.)
                    .id(label)
                    .aria_label(label)
                    .aria_selected(self.closed == closed)
                    .text_color(color(tint))
                    .when(self.closed == closed, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .child(octicon(icon, tint))
                    .child(format!("{count} {label}")),
                self.account,
                route,
            )
        };
        hstack(16.)
            .flex_none()
            .bg(color(cx.palette().bg_muted))
            .px(px(16.))
            .h(px(48.))
            .child(switch(false, "Open", Octicon::Milestone))
            .child(switch(true, "Closed", Octicon::Check))
            .child(div().ml_auto())
            .child(Button::new("sort").ghost().label("Sort").dropdown_caret(true).dropdown_menu(
                move |mut menu, _, _| {
                    for (i, title) in SORTS.into_iter().enumerate() {
                        let view = view.clone();
                        menu = menu.item(PopupMenuItem::new(title).checked(sort == i).on_click(move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.sort = i;
                                this.filter(cx)
                            });
                        }));
                    }
                    menu
                },
            ))
    }

    fn row(&self, m: &Milestone, narrow: bool, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let number = m.number;
        let detail = self.number.is_some();
        let line = div()
            .flex()
            .gap(px(16.))
            .when(narrow, |d| d.flex_col())
            .when(!detail, |d| d.border_t_1().border_color(color(p.border_muted)).p(px(16.)));
        if self.write
            && number != 0
            && self.form.as_ref().and_then(|f| f.old.as_ref()).is_some_and(|old| old.number == number)
        {
            return line.child(self.draw_form(cx));
        }
        let mut left = vstack(6.).min_w_0().when(!narrow, |d| d.flex_1());
        let title = div().text_size(px(18.)).font_weight(FontWeight::MEDIUM).child(m.title.clone());
        left = if detail {
            left.child(heading(m.title.clone())).child(if m.is_open() { "Open" } else { "Closed" })
        } else if number == 0 {
            left.child(title)
        } else {
            left.child(leads_to(
                title.id(("milestone", number)).aria_label(m.title.clone()),
                self.account,
                Route::Milestone { repo: self.repo.clone(), number },
            ))
        };
        let now = time::now();
        let (icon, due, tint) = if let Some(at) = m.due_on.as_deref().and_then(time::parse) {
            let days = (now + time::local_offset()).div_euclid(86400) - at.div_euclid(86400);
            if days > 0 {
                (Octicon::Alert, format!("Past due by {days} day{}", if days == 1 { "" } else { "s" }), p.fg_danger)
            } else {
                let (year, month) = time::month_of(at);
                let name = time::month_name(year, month);
                let day = time::iso_day(at);
                (
                    Octicon::Calendar,
                    format!("Due by {} {}, {year}", name.split_once(' ').unwrap().0, day[8..].trim_start_matches('0')),
                    p.fg_muted,
                )
            }
        } else {
            (Octicon::Calendar, "No due date".into(), p.fg_muted)
        };
        left = left.child(
            hstack(8.)
                .flex_wrap()
                .child(hstack(4.).text_color(color(tint)).child(octicon(icon, tint)).child(due))
                .children(m.updated_at.as_ref().map(|at| {
                    div().text_color(color(p.fg_muted)).child(format!("Last updated {}", time::ago(at, now)))
                })),
        );
        if !detail && let Some(text) = &m.description {
            left = left.child(div().line_clamp(3).child(text.clone()))
        }
        let fraction = progress(m);
        let bar = div()
            .w_full()
            .h(px(8.))
            .rounded(px(6.))
            .overflow_hidden()
            .bg(color(p.bg_neutral_muted))
            .child(div().h_full().w(relative(fraction as f32)).bg(color(p.bg_success_emphasis)));
        let mut right = vstack(8.).min_w_0().when(!narrow, |d| d.flex_1()).child(bar).child(
            hstack(12.)
                .flex_wrap()
                .child(format!("{:.0}% complete", fraction * 100.))
                .child(format!("{} open", m.open_issues))
                .child(format!("{} closed", m.closed_issues)),
        );
        if self.write && number != 0 {
            let (old, row, open) = (m.clone(), m.clone(), !m.is_open());
            right =
                right.child(
                    hstack(4.)
                        .justify_end()
                        .child(
                            Button::new(("edit", number)).small().ghost().label("Edit").on_click(
                                cx.listener(move |this, _, window, cx| this.edit(Some(old.clone()), window, cx)),
                            ),
                        )
                        .child(
                            Button::new(("state", number))
                                .small()
                                .ghost()
                                .label(if open { "Reopen" } else { "Close" })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.queue(MilestoneChange::State { number, open }, cx);
                                })),
                        )
                        .child(
                            Button::new(("delete", number))
                                .small()
                                .ghost()
                                .child(div().text_color(color(p.fg_danger)).child("Delete"))
                                .accessibility_label("Delete")
                                .on_click(cx.listener(move |this, _, window, cx| this.delete(&row, window, cx))),
                        ),
                );
        }
        line.child(left).child(right)
    }
}
impl Focusable for MilestonesPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for MilestonesPage {
    fn title(&self, _: &App) -> SharedString {
        self.route().unwrap().title().into()
    }

    fn heading(&self, _: &App) -> SharedString {
        format!("{} · Issues", self.repo.replace('/', " / ")).into()
    }

    fn route(&self) -> Option<Route> {
        let repo = self.repo.clone();
        Some(match self.number {
            Some(number) => Route::Milestone { repo, number },
            None => Route::Milestones { repo, closed: self.closed },
        })
    }

    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Milestone, cx.palette().fg_muted)
    }
}

impl Render for MilestonesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let narrow = window.viewport_size().width < px(700.);
        let detail = self.number.is_some();
        let key = self.wants[if detail { 3 } else { usize::from(self.closed) }].key();
        let mut state = hub(cx).read(cx).engine.page_state(self.account, &key);
        let gone =
            detail && state.error.as_ref().is_some_and(|e| e.contains("404") || e.to_lowercase().contains("not found"));
        if gone {
            state.error = None
        }
        let view = cx.weak_entity();
        let retry = Rc::new(move |cx: &mut App| {
            let _ = view.update(cx, |this, cx| this.refresh(0, cx));
        });
        let empty = if detail {
            "This milestone is no longer here."
        } else if self.closed {
            "No closed milestones"
        } else {
            "No open milestones"
        };
        let mut column =
            page_column(window).flex().flex_col().gap(px(16.)).py(px(16.)).children(refused::banners(&self.failed, cx));
        let mut body = list_box(0., cx.palette()).flex_none().max_h(auto());
        let missing = if detail {
            if let Some(m) = self.one.as_ref().filter(|_| !gone) {
                column = column.child(self.row(m, narrow, cx));
                if self.form.is_none()
                    && let Some(text) = m.description.as_ref().filter(|s| !s.is_empty())
                {
                    let key = Want::Markdown { repo: self.repo.clone(), text: text.clone() }.key();
                    if let Ok(Some(page)) = hub(cx).read(cx).store.page(self.account, &key) {
                        let view = cx.weak_entity();
                        let mut draw = Draw::new(
                            self.account,
                            m.number,
                            &self.folds,
                            Rc::new(move |fold, _, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    if !this.folds.remove(&fold) {
                                        this.folds.insert(fold);
                                    }
                                    cx.notify();
                                });
                            }),
                            page_room(window),
                        );
                        column =
                            column.children(draw.blocks(&render::html::parse(&page.body), false, Some(window), cx));
                    } else {
                        column = column.child(text.clone())
                    }
                }
                if self.issues.as_ref().is_none_or(|(t, _)| t != &m.title) {
                    self.issues = Some((
                        m.title.clone(),
                        cx.new(|cx| RepoList::milestone(self.account, self.repo.clone(), &m.title, window, cx)),
                    ));
                }
                false
            } else {
                true
            }
        } else {
            if self.write {
                column = column.child(
                    hstack(0.).justify_end().child(
                        Button::new("new-milestone")
                            .primary()
                            .label("New milestone")
                            .on_click(cx.listener(|this, _, window, cx| this.edit(None, window, cx))),
                    ),
                );
                if self.form.as_ref().is_some_and(|f| f.old.is_none()) {
                    column = column.child(self.draw_form(cx))
                }
            }
            body =
                body.child(self.header(cx)).children(self.shown.iter().map(|&i| self.row(&self.rows[i], narrow, cx)));
            self.shown.is_empty()
        };
        if missing || state.loading || state.error.is_some() {
            body = body.child(vstack(0.).h(px(160.)).child(state_box(self.account, &state, empty, retry, cx)));
            column = column.child(body)
        } else if !detail {
            column = column.child(body)
        }
        div()
            .id("milestones-page")
            .key_context("Milestones")
            .track_focus(&self.focus)
            .size_full()
            .overflow_y_scroll()
            .when_some(self.form.as_ref(), |d, form| d.track_scroll(form.scroll(cx)))
            .bg(color(cx.palette().bg_default))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.issues = None;
                this.refresh(0, cx)
            }))
            .child(column)
            .when(detail && !missing, |d| {
                d.child(
                    div()
                        .h(px((f32::from(window.viewport_size().height) - 240.).max(400.)))
                        .child(self.issues.as_ref().unwrap().1.clone()),
                )
            })
    }
}
