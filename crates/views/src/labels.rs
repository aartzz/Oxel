//! A repository's labels and how often they're used.

#[cfg(test)]
mod checks;
mod copy;
mod form;

use std::{collections::HashMap, rc::Rc};

use github::{
    labels::{LabelsAnswer, UsedLabel},
    models::Label,
};
use gpui_kit::{prelude::*, *};
use store::{Change, OutboxEntry, OutboxState};
use sync::{
    Action, Priority,
    labels::{self, LabelChange},
};
use ui::{
    ActiveLook, Button, ButtonVariant, ButtonVariants, DropdownMenu, Input, InputEvent, InputState, Octicon,
    PopupMenuItem, Scrollbar, WindowExt, color, octicon,
};

use crate::{
    Page, Route,
    bits::{hstack, label_chip, leads_to, list_box, page_column, vstack},
    code::state_box,
    hub, refused,
};
pub(crate) use form::random_color;

gpui_kit::actions!(labels_page, [Refresh]);
pub(crate) fn keys() -> Vec<crate::keys::Key> {
    use crate::keys::key;
    vec![key("cmd-r", Refresh, Some("Labels"), "Refresh", "Labels")]
}

const SORTS: [&str; 4] = ["Alphabetically", "Reverse alphabetically", "Most issues", "Fewest issues"];

pub struct LabelsPage {
    account: u64,
    repo: String,
    focus: FocusHandle,
    search: Entity<InputState>,
    keys: HashMap<String, sync::Want>,
    last: String,
    write: bool,
    rows: Vec<UsedLabel>,
    shown: Vec<usize>,
    list: ListState,
    sort: usize,
    form: Option<form::Form>,
    failed: Vec<(OutboxEntry, String)>,
}

fn queue(account: u64, repo: &str, change: LabelChange, cx: &App) {
    let _ = hub(cx).read(cx).engine.act(account, Action::Label { repo: repo.into(), change });
}

impl LabelsPage {
    pub fn new(account: u64, repo: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search all labels"));
        cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.filter(cx)
            }
        })
        .detach();
        cx.subscribe(&hub(cx).clone(), |this, _, change: &Change, cx| match change {
            Change::Page(a, key) if *a == this.account && this.keys.contains_key(key) => this.reload(cx),
            Change::Outbox(a) if *a == this.account => this.reload(cx),
            _ => {}
        })
        .detach();
        let mut this = Self {
            account,
            repo,
            focus: cx.focus_handle(),
            search,
            keys: HashMap::new(),
            last: String::new(),
            write: false,
            rows: vec![],
            shown: vec![],
            list: ListState::new(0, ListAlignment::Top, px(500.)),
            sort: 0,
            form: None,
            failed: vec![],
        };
        this.reload(cx);
        this
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let h = hub(cx).read(cx);
        let mut want = labels::page(&self.repo, None);
        self.rows.clear();
        self.write = false;
        let mut keys = HashMap::new();
        while keys.insert(want.key(), want.clone()).is_none() {
            self.last = want.key();
            if !self.keys.contains_key(&self.last) {
                h.engine.want(self.account, want.clone(), Priority::Now, 15)
            }
            let Some(answer) = h.saved::<LabelsAnswer>(self.account, &want) else { break };
            let Some(repo) = &answer.repository else { break };
            self.write = repo.can_write();
            self.rows.extend(repo.labels.nodes.iter().cloned());
            let info = &repo.labels.page_info;
            let Some(after) = info.end_cursor.as_deref().filter(|_| info.has_next_page) else { break };
            want = labels::page(&self.repo, Some(after));
        }
        self.keys = keys;
        self.failed = h
            .store
            .outbox(Some(self.account))
            .unwrap_or_default()
            .into_iter()
            .filter(|e| {
                e.state == OutboxState::Failed
                    && matches!(serde_json::from_str(&e.action), Ok(Action::Label { repo, .. }) if repo == self.repo)
            })
            .map(|e| (e, "GitHub refused this label change".into()))
            .collect();
        self.filter(cx);
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        for want in self.keys.values() {
            hub(cx).read(cx).engine.want(self.account, want.clone(), Priority::Now, 0);
        }
        self.reload(cx);
    }

    fn filter(&mut self, cx: &mut Context<Self>) {
        let q = self.search.read(cx).value().trim().to_lowercase();
        let rows = &self.rows;
        self.shown = (0..rows.len()).filter(|&i| rows[i].label.name.to_lowercase().contains(&q)).collect();
        self.shown.sort_by_cached_key(|&i| rows[i].label.name.to_lowercase());
        match self.sort {
            1 => self.shown.reverse(),
            2 => self.shown.sort_by_key(|&i| std::cmp::Reverse(rows[i].open())),
            3 => self.shown.sort_by_key(|&i| rows[i].open()),
            _ => {}
        }
        if self.list.item_count() != self.shown.len() {
            self.list.splice(0..self.list.item_count(), self.shown.len());
        } else {
            self.list.remeasure();
        }
        cx.notify();
    }

    fn delete(&self, row: &UsedLabel, window: &mut Window, cx: &mut Context<Self>) {
        let name = row.label.name.clone();
        let text = match row.everywhere() {
            0 => "No issue has it.".into(),
            1 => "It will be removed from 1 issue or pull request. This can't be undone.".into(),
            n => {
                format!("It will be removed from {n} issues and pull requests, also closed ones. This can't be undone.")
            }
        };
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (name, view) = (name.clone(), view.clone());
            dialog
                .title(format!("Delete the label \"{name}\"?"))
                .description(text.clone())
                .show_cancel(true)
                .ok_text("Delete label")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if this.write {
                            queue(this.account, &this.repo, LabelChange::Delete { name: name.clone() }, cx)
                        }
                    });
                    true
                })
        });
    }

    fn tools(&self, cx: &mut Context<Self>) -> Div {
        let view = cx.weak_entity();
        hstack(8.)
            .flex_none()
            .child(
                div().flex_1().min_w_0().max_w(px(480.)).child(
                    Input::new(&self.search)
                        .aria_label("Search all labels")
                        .prefix(octicon(Octicon::Search, cx.palette().fg_muted)),
                ),
            )
            .child(div().ml_auto())
            .when(self.write, |d| {
                d.child(
                    Button::new("new-label")
                        .primary()
                        .label("New label")
                        .on_click(cx.listener(|this, _, window, cx| this.edit(None, window, cx))),
                )
                .child(
                    Button::new("label-options")
                        .icon(Octicon::KebabHorizontal)
                        .accessibility_label("Label options")
                        .dropdown_menu(move |menu, _, _| {
                            let view = view.clone();
                            menu.item(PopupMenuItem::new("Copy labels from another repository…").on_click(
                                move |_, window, cx| {
                                    let _ = view
                                        .update(cx, |this, cx| copy::open(this.account, this.repo.clone(), window, cx));
                                },
                            ))
                        }),
                )
            })
    }

    fn header(&self, cx: &mut Context<Self>) -> Div {
        let (sort, view) = (self.sort, cx.weak_entity());
        let n = self.shown.len();
        hstack(8.)
            .flex_none()
            .bg(color(cx.palette().bg_muted))
            .px(px(16.))
            .h(px(48.))
            .justify_between()
            .child(div().font_weight(FontWeight::MEDIUM).child(if n == 1 {
                "1 label".into()
            } else {
                format!("{n} labels")
            }))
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

    fn row(&self, i: usize, narrow: bool, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let row = &self.rows[i];
        let label = &row.label;
        let line = hstack(12.).w_full().border_t_1().border_color(color(p.border_muted)).px(px(16.)).py(px(12.));
        if self.write && self.form.as_ref().and_then(|f| f.old.as_ref()).is_some_and(|old| old.name == label.name) {
            return line.child(self.draw_form(cx));
        }
        let route =
            Route::Issues(format!("repo:{} state:open label:\"{}\"", self.repo, label.name.replace('"', "\\\"")));
        let chip =
            leads_to(label_chip(label, p).id(("label", i)).aria_label(label.name.clone()), self.account, route.clone());
        let description =
            div().min_w_0().text_color(color(p.fg_muted)).child(label.description.clone().unwrap_or_default());
        let mut line = if narrow {
            line.child(vstack(4.).items_start().flex_1().min_w_0().child(chip).child(description))
        } else {
            line.child(div().flex().w(relative(0.25)).child(chip)).child(description.flex_1())
        };
        let count = row.open();
        line = line.child(div().w(px(if narrow { 52. } else { 100. })).when(count > 0, |d| {
            d.child(leads_to(
                hstack(6.)
                    .id(("open", i))
                    .aria_label(format!("{count} open issues and pull requests"))
                    .text_color(color(p.fg_muted))
                    .child(octicon(Octicon::IssueOpened, p.fg_muted))
                    .child(count.to_string()),
                self.account,
                route,
            ))
        }));
        if !self.write {
            return line;
        }
        let (old, used) = (label.clone(), row.clone());
        if narrow {
            let view = cx.weak_entity();
            line.child(
                Button::new(("actions", i))
                    .small()
                    .ghost()
                    .icon(Octicon::KebabHorizontal)
                    .accessibility_label("Label actions")
                    .dropdown_menu(move |menu, _, _| {
                        let (edit, delete, old, used) = (view.clone(), view.clone(), old.clone(), used.clone());
                        menu.item(PopupMenuItem::new("Edit").on_click(move |_, window, cx| {
                            let _ = edit.update(cx, |this, cx| this.edit(Some(old.clone()), window, cx));
                        }))
                        .item(PopupMenuItem::new("Delete").on_click(move |_, window, cx| {
                            let _ = delete.update(cx, |this, cx| this.delete(&used, window, cx));
                        }))
                    }),
            )
        } else {
            line.child(
                Button::new(("edit", i))
                    .small()
                    .ghost()
                    .label("Edit")
                    .on_click(cx.listener(move |this, _, window, cx| this.edit(Some(old.clone()), window, cx))),
            )
            .child(
                Button::new(("delete", i))
                    .small()
                    .ghost()
                    .label("Delete")
                    .on_click(cx.listener(move |this, _, window, cx| this.delete(&used, window, cx))),
            )
        }
    }
}

impl Focusable for LabelsPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Page for LabelsPage {
    fn title(&self, _: &App) -> SharedString {
        self.route().unwrap().title().into()
    }
    fn heading(&self, _: &App) -> SharedString {
        format!("{} · Issues", self.repo.replace('/', " / ")).into()
    }
    fn route(&self) -> Option<Route> {
        Some(Route::Labels { repo: self.repo.clone() })
    }
    fn icon(&self, cx: &App) -> (Octicon, u32) {
        (Octicon::Tag, cx.palette().fg_muted)
    }
}

impl Render for LabelsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let narrow = window.viewport_size().width < px(700.);
        let state = hub(cx).read(cx).engine.page_state(self.account, &self.last);
        let view = cx.weak_entity();
        let retry = Rc::new(move |cx: &mut App| {
            let _ = view.update(cx, |this, cx| this.refresh(cx));
        });
        let height = f32::from(window.viewport_size().height);
        let scroll_rows = self.shown.len() as f32 * 53. > height;
        let mut body = list_box(height, p).child(self.header(cx));
        if scroll_rows {
            let view = cx.entity();
            let rows = list(self.list.clone(), move |index, _, cx| {
                view.update(cx, |this, cx| {
                    let Some(&i) = this.shown.get(index) else { return Empty.into_any_element() };
                    this.row(i, narrow, cx).into_any_element()
                })
            })
            .size_full();
            body = body
                .min_h(px(240.))
                .child(div().relative().flex_1().min_h_0().child(rows).child(Scrollbar::vertical(&self.list)));
        } else {
            body = body.flex_none().max_h(auto()).children(self.shown.iter().map(|&i| self.row(i, narrow, cx)));
        }
        let body = body.when(self.shown.is_empty() || state.loading || state.error.is_some(), |d| {
            d.child(vstack(0.).h(px(160.)).child(state_box(self.account, &state, "No labels match", retry, cx)))
        });
        div()
            .id("labels-page")
            .key_context("Labels")
            .track_focus(&self.focus)
            .size_full()
            .overflow_y_scroll()
            .bg(color(p.bg_default))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.refresh(cx)))
            .child(
                page_column(window)
                    .when(scroll_rows, |d| d.h_full())
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .py(px(16.))
                    .children(refused::banners(&self.failed, cx))
                    .child(self.tools(cx))
                    .when(self.write && self.form.as_ref().is_some_and(|f| f.old.is_none()), |d| {
                        d.child(self.draw_form(cx).flex_none())
                    })
                    .child(body),
            )
    }
}
