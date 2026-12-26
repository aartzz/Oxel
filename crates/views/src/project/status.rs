//! Project status badge and slide-over list/form for status updates.

use std::{collections::HashSet, rc::Rc};

use github::projects::{StatusUpdate, StatusUpdatesAnswer};
use gpui_kit::{prelude::*, *};
use store::{Change, OutboxEntry, OutboxState};
use sync::{
    Action, Priority, Want,
    projects::{self as wants, FieldUpdate, ProjectChange, StatusChange},
};
use ui::{
    ActiveLook, Button, ButtonVariant, ButtonVariants, Disableable, Input, InputEvent, InputState, Octicon, Palette,
    Small, Spinner, WindowExt, color, octicon, time,
};

use super::{
    cells::{self, format_date},
    dates::parse_day,
    ops::is_pending,
};
use crate::{
    avatar,
    bits::{hstack, icon_button, strong, vstack},
    content::{Draw, Fold, OnFold},
    editor::{EditorEvent, MarkdownEditor},
    hub, refused,
};

const FRESH: u64 = 30;

pub(super) const STATUSES: [(&str, &str, &str); 5] = [
    ("ON_TRACK", "On track", "GREEN"),
    ("AT_RISK", "At risk", "YELLOW"),
    ("OFF_TRACK", "Off track", "RED"),
    ("COMPLETE", "Complete", "PURPLE"),
    ("INACTIVE", "Inactive", "GRAY"),
];

/// Colored status label; unknown values are shown as they are, neutral.
pub(super) fn status_pill(status: &str, p: &Palette) -> Div {
    let (label, color_name) =
        STATUSES.iter().find(|(code, _, _)| *code == status).map_or((status, "GRAY"), |(_, label, c)| (*label, *c));
    cells::tinted_pill(label, color_name, p)
}

/// Validates optional `YYYY-MM-DD` start and target dates, ensuring target is not before start.
pub(super) fn validate_dates(start: &str, target: &str) -> Result<(Option<String>, Option<String>), &'static str> {
    let start = start.trim();
    let target = target.trim();
    let s = if start.is_empty() {
        None
    } else {
        let day = parse_day(start).ok_or("Use YYYY-MM-DD for the start date.")?;
        Some((start.to_string(), day))
    };
    let t = if target.is_empty() {
        None
    } else {
        let day = parse_day(target).ok_or("Use YYYY-MM-DD for the target date.")?;
        Some((target.to_string(), day))
    };
    if let (Some((_, sd)), Some((_, td))) = (&s, &t)
        && td < sd
    {
        return Err("Target date can't be before start date.");
    }
    Ok((s.map(|(v, _)| v), t.map(|(v, _)| v)))
}

/// Builds an `Edit` change containing only what changed; clearing a date sends `FieldUpdate::Clear` (JSON `null`).
pub(super) fn build_edit(
    orig: &StatusUpdate,
    status: Option<String>,
    start_date: Option<String>,
    target_date: Option<String>,
    body: String,
) -> Option<StatusChange> {
    let status = FieldUpdate::from_diff(orig.status.as_deref(), status);
    let start_date = FieldUpdate::from_diff(orig.start_date.as_deref(), start_date);
    let target_date = FieldUpdate::from_diff(orig.target_date.as_deref(), target_date);
    let orig_body = orig.body.as_deref().unwrap_or("");
    let body = (body != orig_body).then_some(body);
    if status.is_keep() && start_date.is_keep() && target_date.is_keep() && body.is_none() {
        return None;
    }
    Some(StatusChange::Edit { id: orig.id.clone(), status, start_date, target_date, body })
}

pub(super) fn refused_label(change: &StatusChange) -> String {
    match change {
        StatusChange::Create { .. } => "Couldn't post status update".into(),
        StatusChange::Edit { .. } => "Couldn't save status update".into(),
        StatusChange::Delete { .. } => "Couldn't delete status update".into(),
    }
}

pub enum StatusPanelEvent {
    Close,
    Act(ProjectChange),
}

impl EventEmitter<StatusPanelEvent> for StatusPanel {}

struct StatusForm {
    editing: Option<StatusUpdate>,
    status: Option<String>,
    start_input: Entity<InputState>,
    target_input: Entity<InputState>,
    body_editor: Entity<MarkdownEditor>,
    preview: bool,
    error: Option<&'static str>,
}

pub struct StatusPanel {
    account: u64,
    owner: String,
    number: u64,
    can_update: bool,
    default_repo: String,
    updates: Vec<StatusUpdate>,
    pages: usize,
    loaded: usize,
    more: bool,
    keys: HashSet<String>,
    first_key: String,
    form: Option<StatusForm>,
    folds: HashSet<Fold>,
    focus: FocusHandle,
}

impl StatusPanel {
    pub fn new(
        account: u64,
        owner: String,
        number: u64,
        can_update: bool,
        default_repo: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let shared = hub(cx).clone();
        cx.subscribe(&shared, |this, _, change: &Change, cx| match change {
            Change::Page(acc, key) if *acc == this.account && this.keys.contains(key) => {
                this.reload(None, cx);
            }
            Change::Outbox(acc) if *acc == this.account => cx.notify(),
            Change::Image(_) => cx.notify(),
            _ => {}
        })
        .detach();

        let mut this = Self {
            account,
            owner,
            number,
            can_update,
            default_repo,
            updates: Vec::new(),
            pages: 1,
            loaded: 0,
            more: false,
            keys: HashSet::new(),
            first_key: String::new(),
            form: None,
            folds: HashSet::new(),
            focus: cx.focus_handle(),
        };
        this.reload(Some(FRESH), cx);
        let _ = window;
        this
    }

    fn ask(&mut self, want: Want, max_age: Option<u64>, cx: &App) {
        let new = self.keys.insert(want.key());
        if let Some(max_age) = max_age.or(new.then_some(FRESH)) {
            hub(cx).read(cx).engine.want(self.account, want, Priority::Now, max_age);
        }
    }

    fn reload(&mut self, max_age: Option<u64>, cx: &mut Context<Self>) {
        let (mut list, mut seen, mut cursor) = (Vec::new(), HashSet::new(), None::<String>);
        self.loaded = 0;
        self.more = false;
        for page in 0..self.pages {
            let want = wants::status_updates(&self.owner, self.number, cursor.as_deref());
            self.ask(want.clone(), max_age, cx);
            if page == 0 {
                self.first_key = want.key();
            }
            let Some(answer) = hub(cx).read(cx).saved::<StatusUpdatesAnswer>(self.account, &want) else { break };
            self.loaded = page + 1;
            let Some(data) = answer.updates() else { break };
            for u in data.nodes.iter().flatten() {
                if seen.insert(u.id.clone()) {
                    list.push(u.clone());
                }
            }
            cursor = data.page_info.end_cursor.clone().filter(|_| data.page_info.has_next_page);
            self.more = cursor.is_some();
            if !self.more {
                break;
            }
        }
        self.updates = list;
        cx.notify();
    }

    pub fn has_unsaved_changes(&self, cx: &App) -> bool {
        let Some(form) = &self.form else { return false };
        let start = form.start_input.read(cx).value().trim().to_string();
        let target = form.target_input.read(cx).value().trim().to_string();
        let body = form.body_editor.read(cx).value(cx).to_string();
        match &form.editing {
            Some(orig) => {
                form.status != orig.status
                    || start != orig.start_date.as_deref().unwrap_or("")
                    || target != orig.target_date.as_deref().unwrap_or("")
                    || body != orig.body.as_deref().unwrap_or("")
            }
            None => !body.trim().is_empty() || !start.is_empty() || !target.is_empty(),
        }
    }

    fn open_form(&mut self, editing: Option<StatusUpdate>, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_update {
            return;
        }
        let status = editing.as_ref().map_or_else(|| Some("ON_TRACK".into()), |u| u.status.clone());
        let start_val = editing.as_ref().and_then(|u| u.start_date.clone()).unwrap_or_default();
        let target_val = editing.as_ref().and_then(|u| u.target_date.clone()).unwrap_or_default();
        let body_val = editing.as_ref().and_then(|u| u.body.clone()).unwrap_or_default();

        let start_input = cx.new(|cx| InputState::new(window, cx).placeholder("YYYY-MM-DD").default_value(start_val));
        let target_input = cx.new(|cx| InputState::new(window, cx).placeholder("YYYY-MM-DD").default_value(target_val));
        for inp in [&start_input, &target_input] {
            cx.subscribe(inp, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    if let Some(f) = &mut this.form {
                        f.error = None;
                    }
                    cx.notify();
                }
            })
            .detach();
        }
        let default_repo = self.default_repo.clone();
        let account = self.account;
        let body_editor = cx.new(|cx| {
            let mut ed = MarkdownEditor::new(
                account,
                default_repo,
                "Share an update on this project…",
                &body_val,
                (6, 18),
                window,
                cx,
            );
            ed.refuse_files("to project status updates", String::new());
            ed
        });
        cx.subscribe(&body_editor, |_, _, event: &EditorEvent, cx| {
            if matches!(event, EditorEvent::Change) {
                cx.notify();
            }
        })
        .detach();

        self.form =
            Some(StatusForm { editing, status, start_input, target_input, body_editor, preview: false, error: None });
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &mut self.form else { return };
        let start_raw = form.start_input.read(cx).value().to_string();
        let target_raw = form.target_input.read(cx).value().to_string();
        let (start_date, target_date) = match validate_dates(&start_raw, &target_raw) {
            Ok(dates) => dates,
            Err(why) => {
                form.error = Some(why);
                cx.notify();
                return;
            }
        };
        let body = form.body_editor.read(cx).value(cx).to_string();
        let status = form.status.clone();
        let change = match &form.editing {
            Some(orig) => {
                let Some(edit) = build_edit(orig, status, start_date, target_date, body) else {
                    self.form = None;
                    cx.notify();
                    return;
                };
                edit
            }
            None => StatusChange::Create { status, start_date, target_date, body },
        };
        self.form = None;
        cx.emit(StatusPanelEvent::Act(ProjectChange::Status(change)));
        cx.notify();
    }

    fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.has_unsaved_changes(cx) {
            cx.emit(StatusPanelEvent::Close);
            return;
        }
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .title("Discard status update?")
                .description("You have unsaved text in this status update.")
                .show_cancel(true)
                .ok_text("Discard")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |_, cx| cx.emit(StatusPanelEvent::Close));
                    true
                })
        });
    }

    fn confirm_delete(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            let id = id.clone();
            dialog
                .title("Delete status update?")
                .description("This removes the status update from the project.")
                .show_cancel(true)
                .ok_text("Delete")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    let _ = view.update(cx, |_, cx| {
                        cx.emit(StatusPanelEvent::Act(ProjectChange::Status(StatusChange::Delete { id: id.clone() })));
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
                let Action::Project { owner, number, change: ProjectChange::Status(change), .. } =
                    serde_json::from_str(&entry.action).ok()?
                else {
                    return None;
                };
                if !owner.eq_ignore_ascii_case(&self.owner) || number != self.number {
                    return None;
                }
                Some((entry, refused_label(&change)))
            })
            .collect()
    }

    fn render_form(&self, form: &StatusForm, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = cx.palette();
        let is_edit = form.editing.is_some();
        let status_row = hstack(6.).flex_wrap().children(STATUSES.iter().map(|&(code, label, _)| {
            let active = form.status.as_deref() == Some(code);
            let code_str = code.to_string();
            div()
                .id(SharedString::from(format!("status-opt-{code}")))
                .role(Role::Button)
                .aria_label(label)
                .aria_selected(active)
                .cursor_pointer()
                .rounded(px(999.))
                .when(active, |d| d.border_2().border_color(color(p.border_accent_emphasis)))
                .when(!active, |d| d.opacity(0.65).hover(|s| s.opacity(1.0)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(f) = &mut this.form {
                        f.status = if f.status.as_deref() == Some(code) { None } else { Some(code_str.clone()) };
                        cx.notify();
                    }
                }))
                .child(status_pill(code, p))
        }));

        let dates_row = hstack(8.)
            .w_full()
            .child(
                vstack(4.)
                    .flex_1()
                    .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child("Start date"))
                    .child(Input::new(&form.start_input).small().cleanable(true).aria_label("Start date")),
            )
            .child(
                vstack(4.)
                    .flex_1()
                    .child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child("Target date"))
                    .child(Input::new(&form.target_input).small().cleanable(true).aria_label("Target date")),
            );

        let tab = |id: &'static str, label: &'static str, is_preview: bool| {
            let on = form.preview == is_preview;
            div()
                .id(id)
                .role(Role::Tab)
                .aria_label(label)
                .aria_selected(on)
                .px(px(12.))
                .py(px(6.))
                .rounded_t(px(6.))
                .cursor_pointer()
                .text_size(px(12.))
                .text_color(color(if on { p.fg_default } else { p.fg_muted }))
                .when(on, |d| {
                    d.bg(color(p.bg_default))
                        .border_t_1()
                        .border_x_1()
                        .border_color(color(p.border_default))
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(f) = &mut this.form {
                        f.preview = is_preview;
                        cx.notify();
                    }
                }))
                .child(label)
        };

        let editor_el: AnyElement = if form.preview {
            let text = form.body_editor.read(cx).value(cx).to_string();
            let html = if text.trim().is_empty() {
                "<p><em>Nothing to preview.</em></p>".into()
            } else {
                crate::editor::simple::html(&text)
            };
            let blocks = render::html::parse(&html);
            let view = cx.weak_entity();
            let on_fold: OnFold = Rc::new(move |fold, _, cx| {
                let _ = view.update(cx, |this, cx| {
                    if !this.folds.remove(&fold) {
                        this.folds.insert(fold);
                    }
                    cx.notify();
                });
            });
            vstack(8.)
                .p(px(12.))
                .min_h(px(120.))
                .rounded_b(px(6.))
                .border_1()
                .border_color(color(p.border_default))
                .children(blocks.iter().enumerate().map(|(i, b)| {
                    Draw::new(self.account, 1, &self.folds, on_fold.clone(), 420.).at(i, i as u64).block(
                        b,
                        Some(window),
                        cx,
                    )
                }))
                .into_any_element()
        } else {
            div().w_full().child(form.body_editor.clone()).into_any_element()
        };

        let title = if is_edit { "Edit status update" } else { "New status update" };
        let submit_label = if is_edit { "Save" } else { "Post update" };
        let can_submit = if is_edit {
            self.has_unsaved_changes(cx)
        } else {
            form.status.is_some() || !form.body_editor.read(cx).value(cx).trim().is_empty()
        };

        vstack(12.)
            .w_full()
            .p(px(12.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_default))
            .bg(color(p.bg_muted))
            .child(strong(title))
            .child(status_row)
            .child(dates_row)
            .children(form.error.map(|e| div().text_size(px(12.)).text_color(color(p.fg_danger)).child(e)))
            .child(
                vstack(0.)
                    .w_full()
                    .child(hstack(4.).child(tab("status-write", "Write", false)).child(tab(
                        "status-preview",
                        "Preview",
                        true,
                    )))
                    .child(editor_el),
            )
            .child(
                hstack(8.)
                    .justify_end()
                    .child(Button::new("status-cancel").small().label("Cancel").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.form = None;
                            cx.notify();
                        },
                    )))
                    .child(
                        Button::new("status-submit")
                            .primary()
                            .small()
                            .label(submit_label)
                            .disabled(!can_submit)
                            .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                    ),
            )
    }

    fn render_update(
        &self,
        index: usize,
        u: &StatusUpdate,
        now: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = cx.palette();
        let pending = is_pending(&u.id);
        let who = u.creator.as_ref().map_or("Someone", |c| c.login.as_str());
        let when = time::ago(&u.created_at, now);
        let dates = match (&u.start_date, &u.target_date) {
            (Some(s), Some(t)) => Some(format!("{} → {}", format_date(s), format_date(t))),
            (Some(s), None) => Some(format!("Starts {}", format_date(s))),
            (None, Some(t)) => Some(format!("Target {}", format_date(t))),
            (None, None) => None,
        };
        let html = match (&u.body_html, &u.body) {
            (Some(h), _) if !h.trim().is_empty() => Some(h.clone()),
            (_, Some(b)) if !b.trim().is_empty() => Some(crate::editor::simple::html(b)),
            _ => None,
        };
        let body_el =
            html.map(|h| {
                let blocks = render::html::parse(&h);
                let view = cx.weak_entity();
                let on_fold: OnFold = Rc::new(move |fold, _, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if !this.folds.remove(&fold) {
                            this.folds.insert(fold);
                        }
                        cx.notify();
                    });
                });
                vstack(6.).children(blocks.iter().enumerate().map(|(i, b)| {
                    Draw::new(self.account, (index + 1) as u64, &self.folds, on_fold.clone(), 420.)
                        .at(i, i as u64)
                        .block(b, Some(window), cx)
                }))
            });

        let edit_copy = u.clone();
        let del_id = u.id.clone();
        let actions = (self.can_update && !pending).then(|| {
            hstack(4.)
                .flex_none()
                .child(icon_button(("edit-status", index), Octicon::Pencil, "Edit status update", p).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.open_form(Some(edit_copy.clone()), window, cx);
                    }),
                ))
                .child(icon_button(("delete-status", index), Octicon::Trash, "Delete status update", p).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.confirm_delete(del_id.clone(), window, cx);
                    }),
                ))
        });

        vstack(8.)
            .id(("status-update", index))
            .w_full()
            .p(px(12.))
            .rounded(px(6.))
            .border_1()
            .border_color(color(p.border_muted))
            .when(pending, |d| d.opacity(0.6))
            .child(
                hstack(8.)
                    .w_full()
                    .children(u.status.as_deref().map(|s| status_pill(s, p)))
                    .children(dates.map(|d| div().text_size(px(12.)).text_color(color(p.fg_muted)).child(d)))
                    .child(div().flex_1())
                    .children(actions),
            )
            .child(
                hstack(6.)
                    .children(u.creator.as_ref().map(|c| avatar(self.account, &c.avatar_url, 18., cx)))
                    .child(div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).child(who.to_string()))
                    .when(!when.is_empty(), |d| {
                        d.child(div().text_size(px(12.)).text_color(color(p.fg_muted)).child(when))
                    }),
            )
            .children(body_el)
    }
}

impl Focusable for StatusPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for StatusPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let now = time::now();
        let state = hub(cx).read(cx).engine.page_state(self.account, &self.first_key);

        let head = hstack(8.)
            .flex_none()
            .px(px(16.))
            .py(px(12.))
            .border_b_1()
            .border_color(color(p.border_muted))
            .child(octicon(Octicon::Pulse, p.fg_muted))
            .child(
                div().flex_1().min_w_0().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child("Status updates"),
            )
            .when(self.can_update && self.form.is_none(), |d| {
                d.child(
                    Button::new("new-status-update")
                        .primary()
                        .small()
                        .label("New update")
                        .on_click(cx.listener(|this, _, window, cx| this.open_form(None, window, cx))),
                )
            })
            .child(
                icon_button("close-status-panel", Octicon::X, "Close status updates", p)
                    .on_click(cx.listener(|this, _, window, cx| this.request_close(window, cx))),
            );

        let refused_strip = refused::banners(&self.refused(cx), cx);
        let form_el = self.form.as_ref().map(|f| self.render_form(f, window, cx));

        let body: AnyElement = if !self.updates.is_empty() {
            let cards: Vec<_> =
                self.updates.iter().enumerate().map(|(i, u)| self.render_update(i, u, now, window, cx)).collect();
            let more_btn = self.more.then(|| {
                let loading = self.loaded < self.pages;
                div().w_full().py(px(8.)).flex().justify_center().child(if loading {
                    Spinner::new().into_any_element()
                } else {
                    Button::new("load-more-status")
                        .small()
                        .label("Load more")
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.more && this.loaded == this.pages {
                                this.pages += 1;
                                this.reload(None, cx);
                            }
                        }))
                        .into_any_element()
                })
            });
            vstack(10.).w_full().children(cards).children(more_btn).into_any_element()
        } else if let Some(error) = state.error {
            let again =
                Button::new("status-try-again").small().label("Try again").on_click(cx.listener(|this, _, _, cx| {
                    this.reload(Some(0), cx);
                }));
            vstack(10.)
                .py(px(24.))
                .items_center()
                .child(refused::failed(self.account, &error, Octicon::Alert, cx))
                .child(again)
                .into_any_element()
        } else if self.loaded == 0 || state.loading {
            div().py(px(24.)).flex().justify_center().child(Spinner::new()).into_any_element()
        } else {
            div()
                .py(px(24.))
                .text_center()
                .text_color(color(p.fg_muted))
                .child("No status updates yet.")
                .into_any_element()
        };

        vstack(0.)
            .id("status-panel")
            .key_context("StatusPanel")
            .track_focus(&self.focus)
            .occlude()
            .w(px(480.))
            .h_full()
            .bg(color(p.bg_default))
            .border_l_1()
            .border_color(color(p.border_default))
            .shadow_lg()
            .child(head)
            .child(
                vstack(12.)
                    .id("status-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .when_some(self.form.as_ref(), |d, form| d.track_scroll(form.body_editor.read(cx).scroll()))
                    .p(px(16.))
                    .children(refused_strip)
                    .children(form_el)
                    .child(body),
            )
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn validates_status_dates_and_rejects_target_before_start() {
        assert_eq!(validate_dates("", ""), Ok((None, None)));
        assert_eq!(
            validate_dates("2026-05-01", "2026-05-01"),
            Ok((Some("2026-05-01".into()), Some("2026-05-01".into())))
        );
        assert_eq!(
            validate_dates("2026-05-01", "2026-06-01"),
            Ok((Some("2026-05-01".into()), Some("2026-06-01".into())))
        );
        assert!(validate_dates("2026-06-01", "2026-05-01").is_err());
        assert!(validate_dates("not-a-date", "").is_err());
        assert!(validate_dates("", "2026-13-40").is_err());
    }

    #[test]
    fn edit_sends_only_changed_fields_and_null_when_clearing_date() {
        let orig = StatusUpdate {
            id: "SU_1".into(),
            status: Some("ON_TRACK".into()),
            body: Some("Initial".into()),
            start_date: Some("2026-05-01".into()),
            target_date: Some("2026-06-01".into()),
            ..Default::default()
        };
        assert_eq!(
            build_edit(
                &orig,
                Some("ON_TRACK".into()),
                Some("2026-05-01".into()),
                Some("2026-06-01".into()),
                "Initial".into()
            ),
            None
        );
        // Clearing target_date sends FieldUpdate::Clear; unchanged fields stay Keep (omitted).
        assert_eq!(
            build_edit(&orig, Some("ON_TRACK".into()), Some("2026-05-01".into()), None, "Initial".into()),
            Some(StatusChange::Edit {
                id: "SU_1".into(),
                status: FieldUpdate::Keep,
                start_date: FieldUpdate::Keep,
                target_date: FieldUpdate::Clear,
                body: None,
            })
        );
    }
}
